//! The active check that a published route really answers.
//!
//! HOMIE asks as a client does, in stages, and stops at the first that fails:
//!
//! 1. **DNS.** The hostname resolves, through the resolver the clients use,
//!    to the expected address.
//! 2. **TCP.** The entry point accepts a connection.
//! 3. **TLS.** The handshake succeeds against the trusted CAs, for this
//!    hostname. For a TCP route there is no TLS: the stage is replaced by
//!    the read of the endpoints of its Service, which must have one that is
//!    ready ([`endpoints`]).
//! 4. **HTTP.** Something answers. The answer the ingress gives when no
//!    route matched is recognised and refused.
//!
//! Every stage has its own bound and its own error. The certificate is
//! verified against the trusted CAs. One opt-in turns that off,
//! `readiness.insecureTLS` ([`insecure`]): it is off by default, and a route
//! found ready with it says so.

use std::time::Duration;

pub mod backoff;
pub mod dns;
pub mod endpoints;
pub mod http;
pub mod insecure;
pub mod schedule;
pub mod tcp;
pub mod tls;
pub mod verdict;

mod prober;

#[cfg(test)]
mod backoff_tests;

#[cfg(test)]
mod endpoints_tests;

#[cfg(test)]
mod prober_tests;

#[cfg(test)]
mod report_tests;

#[cfg(test)]
mod schedule_tests;

#[cfg(test)]
mod tls_tests;

#[cfg(test)]
mod verdict_tests;

pub use prober::Prober;
pub use tls::TrustStoreError;
pub use verdict::ProbeOutcome;

/// One stage of the check, in order.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Stage {
    /// The hostname resolves to the expected address.
    Dns,
    /// The entry point accepts a TCP connection.
    Tcp,
    /// The TLS handshake succeeds against the trusted CAs and the hostname.
    Tls,
    /// Something answers over HTTP.
    Http,
    /// The Service behind a TCP route has an endpoint that is ready. It
    /// stands in for TLS and HTTP, which a TCP route has neither.
    Endpoints,
}

impl Stage {
    /// The name of the stage in messages.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Dns => "dns",
            Self::Tcp => "tcp",
            Self::Tls => "tls",
            Self::Http => "http",
            Self::Endpoints => "endpoints",
        }
    }
}

use dns::DnsFailure;
use endpoints::EndpointFailure;
use http::HttpFailure;
use tcp::TcpFailure;
use tls::TlsFailure;

/// Why the check stopped. The variant is the stage, the cause is inside.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum Failure {
    /// The hostname does not resolve to the expected address.
    #[error("dns: {0}")]
    Dns(#[source] DnsFailure),
    /// The entry point does not accept a connection.
    #[error("tcp: {0}")]
    Tcp(#[source] TcpFailure),
    /// The handshake failed, or the certificate was not accepted.
    #[error("tls: {0}")]
    Tls(#[source] TlsFailure),
    /// Nothing answered, or the answer could not be read.
    #[error("http: {0}")]
    Http(#[source] HttpFailure),
    /// The Service behind a TCP route has no endpoint that is ready.
    #[error("endpoints: {0}")]
    Endpoints(#[source] EndpointFailure),
}

impl Failure {
    /// The check stopped at this stage.
    pub fn stage(&self) -> Stage {
        match self {
            Self::Dns(_) => Stage::Dns,
            Self::Tcp(_) => Stage::Tcp,
            Self::Tls(_) => Stage::Tls,
            Self::Http(_) => Stage::Http,
            Self::Endpoints(_) => Stage::Endpoints,
        }
    }

    /// The reason for the condition. A fixed set, for tooling.
    pub fn reason(&self) -> &'static str {
        match self {
            Self::Dns(source) => match source {
                DnsFailure::NotFound => "DnsNotResolved",
                DnsFailure::Mismatch { .. } => "DnsMismatch",
                DnsFailure::Unavailable(_) => "DnsUnavailable",
            },
            Self::Tcp(source) => match source {
                TcpFailure::Refused => "TcpRefused",
                TcpFailure::Timeout => "TcpTimeout",
                TcpFailure::Other(_) => "TcpUnreachable",
            },
            Self::Tls(source) => match source {
                TlsFailure::Untrusted => "TlsUntrusted",
                TlsFailure::Expired => "TlsExpired",
                TlsFailure::NotYetValid => "TlsNotYetValid",
                TlsFailure::HostnameMismatch => "TlsHostnameMismatch",
                TlsFailure::Rejected(_) => "TlsRejected",
                TlsFailure::Handshake(_) => "TlsHandshakeFailed",
                TlsFailure::Timeout => "TlsTimeout",
            },
            Self::Http(source) => match source {
                HttpFailure::Timeout => "HttpTimeout",
                HttpFailure::Protocol(_) => "HttpFailed",
            },
            Self::Endpoints(source) => match source {
                EndpointFailure::NotReady { .. } | EndpointFailure::None { .. } => {
                    "NoReadyEndpoints"
                }
                EndpointFailure::Unavailable { .. } => "EndpointsUnavailable",
            },
        }
    }
}

/// The result of one check.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Report {
    /// How long the check took, until it stopped.
    pub elapsed: Duration,
    /// What the last stage found, or the failure that stopped the check.
    pub result: Result<ProbeOutcome, Failure>,
    /// Whether the certificate of the entry point was verified on the way.
    /// `false` with `readiness.insecureTLS`. `true` for a TCP route, which
    /// has no certificate.
    pub certificate_verified: bool,
}

impl Report {
    /// The report of a check that looked at no certificate: one of a TCP
    /// route.
    pub fn plain(elapsed: Duration, result: Result<ProbeOutcome, Failure>) -> Self {
        Self {
            elapsed,
            result,
            certificate_verified: true,
        }
    }

    /// Whether the route is served: a Service answered over HTTPS, or the
    /// entry point of a TCP route took the connection and a backend is ready.
    pub fn ready(&self) -> bool {
        matches!(
            self.result,
            Ok(ProbeOutcome::Served { .. } | ProbeOutcome::Connected { .. })
        )
    }

    /// The reason for the condition. A fixed set, for tooling.
    pub fn reason(&self) -> &'static str {
        match &self.result {
            Ok(outcome) => outcome.reason(),
            Err(failure) => failure.reason(),
        }
    }

    /// The message for the condition: what was found, in one line. A route
    /// found ready without its certificate verified says so.
    pub fn message(&self) -> String {
        let mut message = match &self.result {
            Ok(outcome) => outcome.to_string(),
            Err(failure) => failure.to_string(),
        };
        if !self.certificate_verified && self.ready() {
            message.push_str(" (the certificate was not verified: readiness.insecureTLS)");
        }
        message
    }
}
