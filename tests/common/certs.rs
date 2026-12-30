//! The certificates of the tests: a CA of the house, certificates it issued,
//! and one of a stranger. Made with the `openssl` of the host, once per test
//! binary.
#![allow(dead_code)]

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Arc, OnceLock};
use std::time::{SystemTime, UNIX_EPOCH};

use rustls::ServerConfig;
use rustls::crypto::CryptoProvider;
use rustls::pki_types::{CertificateDer, PrivateKeyDer, pem::PemObject};

use super::{HOSTNAME, OTHER_HOSTNAME};

/// A private CA and certificates it issued.
pub struct Fixture {
    dir: PathBuf,
    /// The CA the check is told to trust.
    pub ca: PathBuf,
    /// A certificate for [`HOSTNAME`], signed by `ca`.
    pub cert: (PathBuf, PathBuf),
    /// A certificate for [`HOSTNAME`], signed by a CA nobody is told to trust.
    pub untrusted_cert: (PathBuf, PathBuf),
    /// A certificate for [`OTHER_HOSTNAME`], signed by `ca`.
    pub other_cert: (PathBuf, PathBuf),
    /// A certificate for `*.<domain of HOSTNAME>`, signed by `ca`.
    pub wildcard_cert: (PathBuf, PathBuf),
    /// A certificate for [`HOSTNAME`] whose validity is over, signed by `ca`.
    pub expired_cert: (PathBuf, PathBuf),
}

impl Fixture {
    /// Creates the CA and the certificates with the `openssl` of the host.
    /// Once per test binary: [`fixture`] keeps it.
    pub fn new() -> Self {
        let dir = scratch_dir();
        // What a former run left is replaced.
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("a directory for the certificates");
        create_ca(&dir, "ca");
        create_ca(&dir, "stranger");
        let domain = HOSTNAME
            .split_once('.')
            .map_or(HOSTNAME.to_owned(), |(_, rest)| format!("*.{rest}"));
        Self {
            dir: dir.clone(),
            cert: issue(&dir, "ca", HOSTNAME, &format!("DNS:{HOSTNAME}")),
            untrusted_cert: issue(&dir, "stranger", HOSTNAME, &format!("DNS:{HOSTNAME}")),
            other_cert: issue(&dir, "ca", OTHER_HOSTNAME, &format!("DNS:{OTHER_HOSTNAME}")),
            wildcard_cert: issue(&dir, "ca", "wildcard", &format!("DNS:{domain}")),
            expired_cert: issue_expired(&dir, "ca", HOSTNAME),
            ca: dir.join("ca.pem"),
        }
    }

    /// The directory of the fixture, for files a test wants to be wrong.
    pub fn dir(&self) -> &Path {
        &self.dir
    }
}

/// The fixture of this test binary, made once and shared by every test and
/// by the stand-ins: two fixtures made at once would write the same files.
pub fn fixture() -> &'static Fixture {
    static FIXTURE: OnceLock<Fixture> = OnceLock::new();
    FIXTURE.get_or_init(Fixture::new)
}

/// One directory for the files of the fixture of this test binary, used
/// again by every run: in the build directory, the one Cargo names or `target`
/// of the repository, so that nothing is left outside of it. Every test binary
/// has its own: Cargo runs them at once.
fn scratch_dir() -> PathBuf {
    let target = std::env::var_os("CARGO_TARGET_DIR").map_or_else(
        || PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("target"),
        PathBuf::from,
    );
    target
        .join("homie-readiness-tests")
        .join(env!("CARGO_CRATE_NAME"))
}

fn openssl(dir: &Path, args: &[&str]) {
    let output = Command::new("openssl")
        .args(args)
        .current_dir(dir)
        .output()
        .expect("openssl runs");
    assert!(
        output.status.success(),
        "openssl {args:?}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
}

fn create_ca(dir: &Path, name: &str) {
    openssl(
        dir,
        &[
            "req",
            "-x509",
            "-newkey",
            "ec",
            "-pkeyopt",
            "ec_paramgen_curve:prime256v1",
            "-nodes",
            "-keyout",
            &format!("{name}.key"),
            "-out",
            &format!("{name}.pem"),
            "-days",
            "3650",
            "-subj",
            &format!("/CN=Homie Test {name}"),
            "-addext",
            "basicConstraints=critical,CA:TRUE",
            "-addext",
            "keyUsage=critical,keyCertSign,cRLSign",
        ],
    );
    // The database of the certificates it signs, and its file of attributes:
    // `unique_subject = no`, for the certificate in force and the expired
    // one share a subject.
    std::fs::write(dir.join(format!("{name}-index.txt")), "").unwrap();
    std::fs::write(
        dir.join(format!("{name}-index.attr")),
        "unique_subject = no\n",
    )
    .unwrap();
    std::fs::write(dir.join(format!("{name}-serial")), "1000\n").unwrap();
    std::fs::create_dir_all(dir.join(format!("{name}-signed"))).unwrap();
}

/// A certificate for `name`, signed by the CA `ca`, valid for `san`: the
/// `subjectAltName` of the certificate, for instance `DNS:host` or `IP:127.0.0.1`.
/// It begins an hour before and lasts ten years: a clock that steps
/// backwards between this and the first handshake makes nothing `NotValidYet`.
pub fn issue(dir: &Path, ca: &str, name: &str, san: &str) -> (PathBuf, PathBuf) {
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |since| since.as_secs() as i64);
    let date = |seconds: i64| {
        k8s_openapi::jiff::Timestamp::from_second(seconds)
            .expect("a time of the system clock is a timestamp")
            .strftime("%Y%m%d%H%M%SZ")
            .to_string()
    };
    signed(
        dir,
        ca,
        name,
        san,
        &date(now - 3600),
        &date(now + 3650 * 86_400),
    )
}

/// A certificate for `name`, signed by the CA `ca`, valid for `san` from
/// `not_before` to `not_after`, dates of `openssl`. `openssl ca` signs it:
/// `x509` begins every certificate at the moment it runs.
fn signed(
    dir: &Path,
    ca: &str,
    name: &str,
    san: &str,
    not_before: &str,
    not_after: &str,
) -> (PathBuf, PathBuf) {
    let (csr, conf) = (format!("{ca}-{name}.csr"), format!("{ca}-{name}.conf"));
    let (pem, key) = (format!("{ca}-{name}.pem"), format!("{ca}-{name}.key"));
    std::fs::write(
        dir.join(&conf),
        format!(
            "[ ca ]
default_ca = homie
[ homie ]
dir = .
database = {ca}-index.txt
serial = {ca}-serial
new_certs_dir = {ca}-signed
certificate = {ca}.pem
private_key = {ca}.key
default_md = sha256
policy = policy_any
x509_extensions = v3
[ policy_any ]
commonName = supplied
[ v3 ]
subjectAltName={san}
basicConstraints=CA:FALSE
keyUsage=digitalSignature
extendedKeyUsage=serverAuth
"
        ),
    )
    .unwrap();
    openssl(
        dir,
        &[
            "req",
            "-new",
            "-newkey",
            "ec",
            "-pkeyopt",
            "ec_paramgen_curve:prime256v1",
            "-nodes",
            "-keyout",
            &key,
            "-out",
            &csr,
            "-subj",
            &format!("/CN={name}"),
        ],
    );
    openssl(
        dir,
        &[
            "ca",
            "-config",
            &conf,
            "-batch",
            "-notext",
            "-in",
            &csr,
            "-out",
            &pem,
            "-startdate",
            not_before,
            "-enddate",
            not_after,
        ],
    );
    (dir.join(pem), dir.join(key))
}

/// A certificate for `name`, signed by the CA `ca`, whose validity is long
/// over: 2020, in both directions. A certificate issued and expired within
/// one second is valid within that second.
fn issue_expired(dir: &Path, ca: &str, name: &str) -> (PathBuf, PathBuf) {
    signed(
        dir,
        ca,
        &format!("expired-{name}"),
        &format!("DNS:{name}"),
        "20200101000000Z",
        "20200102000000Z",
    )
}

/// A TLS configuration for a server with `cert`.
pub fn server_config(cert: &(PathBuf, PathBuf)) -> Arc<ServerConfig> {
    server_config_with(cert, homie::crypto::provider())
}

/// The same, with a provider of the caller's: the groups of key exchange
/// the server accepts are those of the provider.
pub fn server_config_with(
    cert: &(PathBuf, PathBuf),
    provider: Arc<CryptoProvider>,
) -> Arc<ServerConfig> {
    let chain = CertificateDer::pem_file_iter(&cert.0)
        .unwrap()
        .collect::<Result<Vec<_>, _>>()
        .unwrap();
    let key = PrivateKeyDer::from_pem_file(&cert.1).unwrap();
    let config = ServerConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .unwrap()
        .with_no_client_auth()
        .with_single_cert(chain, key)
        .unwrap();
    Arc::new(config)
}
