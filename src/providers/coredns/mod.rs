//! CoreDNS: the internal records, through RFC 2136 over TCP, signed with TSIG.
//!
//! One connection per exchange. Observing is four plain queries at the name
//! (A, AAAA, TXT, CNAME). A change is one signed UPDATE whose prerequisite
//! holds back what appeared since.

pub mod exchange;
pub mod message;

#[cfg(test)]
mod exchange_tests;

#[cfg(test)]
mod reconcile_tests;

#[cfg(test)]
mod key_tests;

#[cfg(test)]
mod message_tests;

use std::net::{IpAddr, SocketAddr};
use std::path::Path;
use std::time::Duration;

use base64::Engine;
use hickory_net::proto::rr::RecordType;
use hickory_net::runtime::TokioRuntimeProvider;
use thiserror::Error;

use crate::config::{CoreDnsConfig, Zone};
use crate::model::{Hostname, Owner};
use crate::planner::dns::{self, Decision, Observed};
use crate::providers::{Applied, ProviderError};
use exchange::Key;

/// How many times a pass reads the records and plans again when they changed
/// in between. Then it is a conflict.
const ATTEMPTS: usize = 3;

/// Whether `changes` remove the records of an address family that the pass
/// does not write: a family none of whose addresses is wanted. The marker is
/// one TXT for the whole name: an address record under it cannot be told
/// from one of homie's, and a record of the administrator is never deleted.
///
/// The removal goes only in the message that writes a wanted family, a
/// change of family by homie itself. While the wanted family answers as it
/// must, the removal stands alone, and the change is refused as a conflict.
fn family_removal_alone(desired: Option<&[IpAddr]>, changes: &[dns::Change]) -> bool {
    let Some(desired) = desired else {
        return false;
    };
    let wanted = |v6: bool| desired.iter().any(|address| address.is_ipv6() == v6);
    // A creation writes every family that is wanted.
    let writes = |change: &dns::Change| match change {
        dns::Change::Create => true,
        dns::Change::Address { .. } => wanted(false),
        dns::Change::Address6 { .. } => wanted(true),
        dns::Change::Adopt { .. } | dns::Change::Remove { .. } => false,
    };
    let removes_the_other = |change: &dns::Change| match change {
        dns::Change::Address { .. } => !wanted(false),
        dns::Change::Address6 { .. } => !wanted(true),
        dns::Change::Create | dns::Change::Adopt { .. } | dns::Change::Remove { .. } => false,
    };
    changes.iter().any(removes_the_other) && !changes.iter().any(writes)
}

/// Why a pass does not write what the planner planned: the records of the
/// other family cannot be told from those of the administrator.
fn family_removal_conflict(hostname: &Hostname, desired: Option<&[IpAddr]>) -> String {
    let other = if desired.is_some_and(|desired| desired.iter().any(IpAddr::is_ipv4)) {
        "AAAA"
    } else {
        "A"
    };
    format!(
        "{hostname} has {other} records under the marker of homie, and the pass does not write {other}: a record of the administrator cannot be told from one of homie, so it is left alone"
    )
}

/// The provider of CoreDNS.
pub struct CoreDns {
    server: SocketAddr,
    zones: Vec<Zone>,
    ttl: u32,
    timeout: Duration,
    key: Key,
    runtime: TokioRuntimeProvider,
}

/// Why the provider cannot start. Never names the secret.
#[derive(Debug, Error)]
pub enum StartError {
    /// The file cannot be read.
    #[error("coredns.tsig.secretFile {path}: {source}")]
    Read {
        /// The file.
        path: String,
        /// What went wrong.
        #[source]
        source: std::io::Error,
    },
    /// The file holds nothing.
    #[error("coredns.tsig.secretFile {0} is empty")]
    Empty(String),
    /// The file is not base64.
    #[error("coredns.tsig.secretFile {0} is not base64")]
    NotBase64(String),
}

impl CoreDns {
    /// The provider, with the key read from its file. Inside a tokio runtime.
    pub fn new(config: &CoreDnsConfig, ttl: u32) -> Result<Self, StartError> {
        let secret = read_secret(&config.tsig.secret_file)?;
        Ok(Self {
            server: config.server,
            zones: config.zones.clone(),
            ttl,
            timeout: Duration::from_secs(config.timeout_seconds),
            key: Key::new(config.tsig.key_name.as_str(), secret),
            runtime: TokioRuntimeProvider::default(),
        })
    }

    /// The zone of a hostname: `None` when no configured zone has it.
    pub fn zone_of(&self, hostname: &Hostname) -> Option<&Zone> {
        Zone::of(hostname, &self.zones)
    }

    /// What is at the name.
    pub async fn observe(&self, hostname: &Hostname) -> Result<Observed, ProviderError> {
        let mut answers = Vec::new();
        for record_type in [
            RecordType::A,
            RecordType::AAAA,
            RecordType::TXT,
            RecordType::CNAME,
        ] {
            let answer = exchange::ask(
                &self.runtime,
                self.server,
                self.timeout,
                None,
                message::query(hostname, record_type),
            )
            .await?;
            answers.extend(answer.answers);
        }
        Ok(message::observed(hostname, &answers))
    }

    async fn update(
        &self,
        zone: &Zone,
        owner: &Owner,
        hostname: &Hostname,
        addresses: &[IpAddr],
        changes: &[dns::Change],
    ) -> Result<Applied, ProviderError> {
        let update = message::update(zone, owner, hostname, addresses, changes, self.ttl);
        let answer = exchange::ask(
            &self.runtime,
            self.server,
            self.timeout,
            Some(&self.key),
            update,
        )
        .await?;
        exchange::applied(&answer)
    }

    /// Makes the records of one hostname what they must be. Tells what it
    /// came to, and whether it changed anything.
    pub async fn reconcile(
        &self,
        owner: &Owner,
        hostname: &Hostname,
        desired: Option<&[IpAddr]>,
    ) -> Result<(Decision, bool), ProviderError> {
        let Some(zone) = self.zone_of(hostname) else {
            return Ok((Decision::NotManaged, false));
        };
        for _ in 0..ATTEMPTS {
            let observed = self.observe(hostname).await?;
            let changes = match dns::plan(owner, hostname, desired, &observed) {
                Decision::Change(changes) => changes,
                other => return Ok((other, false)),
            };
            if family_removal_alone(desired, &changes) {
                return Ok((
                    Decision::Conflict(family_removal_conflict(hostname, desired)),
                    false,
                ));
            }
            match self
                .update(zone, owner, hostname, desired.unwrap_or(&[]), &changes)
                .await?
            {
                Applied::Done => return Ok((Decision::InSync, true)),
                Applied::Raced => continue,
            }
        }
        Ok((
            Decision::Conflict(format!(
                "{hostname}: its records changed {ATTEMPTS} times while homie read them"
            )),
            false,
        ))
    }
}

/// The secret of the key, decoded. The file holds it in base64, as CoreDNS does.
fn read_secret(path: &Path) -> Result<Vec<u8>, StartError> {
    let shown = path.display().to_string();
    let text = std::fs::read_to_string(path).map_err(|source| StartError::Read {
        path: shown.clone(),
        source,
    })?;
    let text = text.trim();
    if text.is_empty() {
        return Err(StartError::Empty(shown));
    }
    base64::engine::general_purpose::STANDARD
        .decode(text)
        .map_err(|_| StartError::NotBase64(shown))
}
