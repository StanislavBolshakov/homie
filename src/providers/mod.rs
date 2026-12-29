//! Providers: the I/O for one external system each.
//!
//! A provider reads the world, a pure function decides what changes, and the
//! provider writes. The decision of the routes is in `route::plan` and
//! `route::conflicts`; the decision of the DNS records is in `planner::dns`,
//! shared by `coredns` and `mikrotik`. None of them does I/O.

use std::net::IpAddr;

use crate::model::{Hostname, Owner};
use crate::planner::dns::Decision;

pub mod coredns;
pub mod mikrotik;
pub mod route;

#[cfg(test)]
mod error_tests;

#[cfg(test)]
mod start_tests;

/// What an answer to a write says, where the server can refuse the write
/// because the records changed since they were read.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Applied {
    /// Written.
    Done,
    /// The records are not as they were read. Nothing was written.
    Raced,
}

/// The DNS providers of the internal names: what the controller calls. One
/// enum, wired explicitly.
#[derive(Clone)]
pub enum Dns {
    /// CoreDNS, through RFC 2136 over TCP, signed with TSIG.
    CoreDns(std::sync::Arc<coredns::CoreDns>),
    /// MikroTik, through its REST API over HTTPS.
    MikroTik(std::sync::Arc<mikrotik::MikroTik>),
}

impl Dns {
    /// The name of the provider, as the conditions and the events say it.
    pub fn name(&self) -> &'static str {
        match self {
            Self::CoreDns(_) => "CoreDNS",
            Self::MikroTik(_) => "MikroTik",
        }
    }

    /// Makes the records of one hostname what they must be: `desired`, or
    /// nothing. Tells what it came to, and whether it changed anything.
    pub async fn reconcile(
        &self,
        owner: &Owner,
        hostname: &Hostname,
        desired: Option<&[IpAddr]>,
    ) -> Result<(Decision, bool), ProviderError> {
        match self {
            Self::CoreDns(provider) => provider.reconcile(owner, hostname, desired).await,
            Self::MikroTik(provider) => provider.reconcile(owner, hostname, desired).await,
        }
    }
}

/// Why a DNS provider cannot start. Never names a secret.
#[derive(Debug, thiserror::Error)]
pub enum StartError {
    /// CoreDNS: the key of TSIG.
    #[error(transparent)]
    CoreDns(#[from] coredns::StartError),
    /// MikroTik: the credentials, the CA, the client.
    #[error(transparent)]
    MikroTik(#[from] mikrotik::StartError),
}

/// The DNS providers the configuration asks for: CoreDNS, then MikroTik. A
/// section that is absent is a provider that is off. Inside a tokio runtime.
pub fn start(config: &crate::config::Config) -> Result<Vec<Dns>, StartError> {
    let ttl = config.dns.ttl_seconds;
    let mut dns = Vec::new();
    if let Some(coredns) = &config.coredns {
        dns.push(Dns::CoreDns(std::sync::Arc::new(coredns::CoreDns::new(
            coredns, ttl,
        )?)));
    }
    if let Some(mikrotik) = &config.mikrotik {
        dns.push(Dns::MikroTik(std::sync::Arc::new(mikrotik::MikroTik::new(
            mikrotik, ttl,
        )?)));
    }
    Ok(dns)
}

/// Why a provider could not do its work.
#[derive(Debug, thiserror::Error)]
pub enum ProviderError {
    /// The call failed in a way the next pass may mend: a timeout, a refused
    /// connection, a 5xx.
    #[error("{0}")]
    Retryable(String),
    /// The state contradicts the configuration or another object. Retrying
    /// changes nothing. The reason goes into the condition.
    #[error("{reason}: {message}")]
    Permanent {
        /// The reason for the condition: one of a fixed set.
        reason: &'static str,
        /// What was found.
        message: String,
    },
}

impl ProviderError {
    /// A permanent failure, with the reason of the condition.
    pub fn permanent(reason: &'static str, message: impl Into<String>) -> Self {
        Self::Permanent {
            reason,
            message: message.into(),
        }
    }

    /// The reason for the condition. A retryable failure has no specific one.
    pub fn reason(&self) -> &'static str {
        match self {
            Self::Retryable(_) => "Failed",
            Self::Permanent { reason, .. } => reason,
        }
    }

    /// What was found.
    pub fn message(&self) -> String {
        match self {
            Self::Retryable(message) => message.clone(),
            Self::Permanent { message, .. } => message.clone(),
        }
    }

    /// Whether the next pass may succeed.
    pub fn is_retryable(&self) -> bool {
        matches!(self, Self::Retryable(_))
    }
}

/// What an error of the Kubernetes API means for the next pass.
pub fn from_kube(error: kube::Error) -> ProviderError {
    use kube::Error;
    match error {
        Error::Api(status)
            if status.code == 401
                || status.code == 403
                || status.code == 404
                || status.code == 422
                || status.code == 409 =>
        {
            ProviderError::permanent(
                "Failed",
                format!("the API server refused the request: {status:?}"),
            )
        }
        other => ProviderError::Retryable(other.to_string()),
    }
}
