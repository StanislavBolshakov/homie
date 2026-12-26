//! Stage 3: the TLS handshake succeeds against the trusted CAs, for this
//! hostname.
//!
//! The server name of the handshake is the hostname, so SNI is right and the
//! name on the certificate is checked against it. The trust store is the
//! system store plus the files of the configuration. Verification is on
//! unless `readiness.insecureTLS` turns it off
//! ([`crate::readiness::insecure`]).

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use rustls::pki_types::{CertificateDer, ServerName, pem::PemObject};
use rustls::{CertificateError, ClientConfig, RootCertStore};
use tokio::io;
use tokio::net::TcpStream;
use tokio_rustls::TlsConnector;
use tokio_rustls::client::TlsStream;

use crate::model::Hostname;

/// Why the trust store could not be built.
#[derive(Debug, thiserror::Error)]
pub enum TrustStoreError {
    /// No CA at all.
    #[error("no CA to trust: the system store is empty and caFiles is absent or empty")]
    Empty,
    /// A file of `caFiles` could not be read.
    #[error("certificate file {path}: {source}")]
    Read {
        /// The file.
        path: String,
        /// What went wrong.
        #[source]
        source: rustls::pki_types::pem::Error,
    },
    /// A file of `caFiles` holds no certificate.
    #[error("certificate file {0}: no certificate in the file")]
    NoCertificate(String),
    /// A file of `caFiles` is not PEM.
    #[error("certificate file {path}: {source}")]
    NotPem {
        /// The file.
        path: String,
        /// What went wrong.
        #[source]
        source: rustls::pki_types::pem::Error,
    },
    /// A file of `caFiles` holds a certificate that the trust store does not accept.
    #[error("certificate file {path}: {source}")]
    Rejected {
        /// The file.
        path: String,
        /// What went wrong.
        #[source]
        source: rustls::Error,
    },
}

/// The trust store of the check: the CAs of the system and those of `ca_files`.
pub fn load_trust_store(ca_files: &[PathBuf]) -> Result<RootCertStore, TrustStoreError> {
    let mut roots = RootCertStore::empty();
    let system = rustls_native_certs::load_native_certs();
    // The certificates that loaded are kept; only a store without a single
    // CA is an error.
    for error in &system.errors {
        tracing::warn!(%error, "a system certificate could not be read");
    }
    for certificate in system.certs {
        let _ = roots.add(certificate);
    }
    for file in ca_files {
        add_file(&mut roots, file)?;
    }
    if roots.is_empty() {
        return Err(TrustStoreError::Empty);
    }
    Ok(roots)
}

fn add_file(roots: &mut RootCertStore, file: &Path) -> Result<(), TrustStoreError> {
    let path = file.display().to_string();
    let certificates =
        CertificateDer::pem_file_iter(file).map_err(|source| TrustStoreError::Read {
            path: path.clone(),
            source,
        })?;
    let mut count = 0usize;
    for certificate in certificates {
        let certificate = certificate.map_err(|source| {
            // The file opened, but a read of it failed.
            if matches!(source, rustls::pki_types::pem::Error::Io(_)) {
                TrustStoreError::Read {
                    path: path.clone(),
                    source,
                }
            } else {
                TrustStoreError::NotPem {
                    path: path.clone(),
                    source,
                }
            }
        })?;
        roots
            .add(certificate)
            .map_err(|source| TrustStoreError::Rejected {
                path: path.clone(),
                source,
            })?;
        count += 1;
    }
    if count == 0 {
        return Err(TrustStoreError::NoCertificate(path));
    }
    Ok(())
}

/// A TLS configuration that verifies the server against the trust store.
pub fn client_config(roots: RootCertStore) -> ClientConfig {
    ClientConfig::builder_with_provider(crate::crypto::provider())
        .with_safe_default_protocol_versions()
        .expect("the protocol versions of the provider are valid")
        .with_root_certificates(roots)
        .with_no_client_auth()
}

/// Why the handshake failed, or why the certificate was not accepted.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum TlsFailure {
    /// The chain does not end in a trusted CA.
    #[error("the certificate is not signed by a trusted CA")]
    Untrusted,
    /// The certificate is past its validity.
    #[error("the certificate has expired")]
    Expired,
    /// The certificate is not valid yet.
    #[error("the certificate is not valid yet")]
    NotYetValid,
    /// The certificate is valid, but not for this hostname.
    #[error("the certificate is not valid for the hostname")]
    HostnameMismatch,
    /// Another defect of the certificate.
    #[error("the certificate was rejected: {0}")]
    Rejected(String),
    /// The server speaks no TLS we accept.
    #[error("the handshake failed: {0}")]
    Handshake(String),
    /// No handshake in time.
    #[error("no handshake within the timeout")]
    Timeout,
}

/// Performs the handshake on `stream`, for `hostname`. The handshake
/// itself is bounded.
pub async fn connect(
    hostname: &Hostname,
    stream: TcpStream,
    config: Arc<ClientConfig>,
    timeout: Duration,
) -> Result<TlsStream<TcpStream>, TlsFailure> {
    let name = ServerName::try_from(hostname.as_str().to_owned())
        .map_err(|_| TlsFailure::Handshake(format!("{} is not a server name", hostname)))?;
    let connector = TlsConnector::from(config);
    match tokio::time::timeout(timeout, connector.connect(name, stream)).await {
        Err(_) => Err(TlsFailure::Timeout),
        Ok(Ok(stream)) => Ok(stream),
        Ok(Err(error)) => Err(classify(&error)),
    }
}

/// Tells the failures of the certificate from the failures of the handshake.
/// `rustls` reports both as an `io::Error` that wraps its own error.
pub fn classify(error: &io::Error) -> TlsFailure {
    use rustls::Error as TlsError;
    let Some(inner) = error
        .get_ref()
        .and_then(|inner| inner.downcast_ref::<TlsError>())
    else {
        return match error.kind() {
            io::ErrorKind::TimedOut => TlsFailure::Timeout,
            _ => TlsFailure::Handshake(error.to_string()),
        };
    };
    match inner {
        TlsError::InvalidCertificate(
            CertificateError::Expired | CertificateError::ExpiredContext { .. },
        ) => TlsFailure::Expired,
        TlsError::InvalidCertificate(
            CertificateError::NotValidYet | CertificateError::NotValidYetContext { .. },
        ) => TlsFailure::NotYetValid,
        TlsError::InvalidCertificate(CertificateError::UnknownIssuer) => TlsFailure::Untrusted,
        TlsError::InvalidCertificate(
            CertificateError::NotValidForName | CertificateError::NotValidForNameContext { .. },
        ) => TlsFailure::HostnameMismatch,
        TlsError::InvalidCertificate(other) => TlsFailure::Rejected(other.to_string()),
        other => TlsFailure::Handshake(other.to_string()),
    }
}
