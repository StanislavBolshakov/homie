//! The `coredns` section: where HOMIE sends its DNS UPDATE, and what it may
//! write. Absent: the provider is off.
//!
//! ```yaml
//! coredns:
//!   server: 192.0.2.53:1053
//!   zones: [home.example.com]
//!   tsig: { keyName: homie-key.example.com, secretFile: /secrets/coredns/tsig.key }
//!   timeoutSeconds: 10
//! ```

use std::net::SocketAddr;
use std::path::PathBuf;

use serde::Deserialize;
use thiserror::Error;

use crate::model::{Hostname, HostnameError};

/// The `coredns` section.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CoreDnsConfig {
    /// The listener of CoreDNS, over TCP: `dns.server` of its server block.
    pub server: SocketAddr,
    /// The only zones HOMIE may write. Each is a `dynupdate` zone.
    pub zones: Vec<Zone>,
    /// The key every UPDATE is signed with.
    pub tsig: TsigConfig,
    /// A bound on every exchange with the server.
    #[serde(default = "default_timeout")]
    pub timeout_seconds: u64,
}

/// The timeout when `timeoutSeconds` is absent: what the serde default and
/// the fallback of `Config::coredns_timeout` both read.
pub(crate) fn default_timeout() -> u64 {
    10
}

/// The TSIG key: its name on the server, and the file that holds the secret.
/// The file is read at the start and never logged.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct TsigConfig {
    /// The name of the key, as the `tsig` plugin of CoreDNS knows it. A
    /// trailing dot is accepted and dropped.
    pub key_name: Zone,
    /// A file with the secret, base64.
    pub secret_file: PathBuf,
}

/// A zone HOMIE may write, or the name of a key: a plain DNS name without
/// its trailing dot.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Zone(String);

impl Zone {
    /// Reads a zone. A trailing dot is accepted and dropped.
    pub fn parse(text: &str) -> Result<Self, HostnameError> {
        Hostname::parse(text.strip_suffix('.').unwrap_or(text))
            .map(|zone| Self(zone.as_str().to_owned()))
    }

    /// The zone as it is written in the configuration.
    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// Whether `hostname` is the zone or a name under it.
    pub fn contains(&self, hostname: &Hostname) -> bool {
        within(hostname.as_str(), &self.0)
    }

    /// The zone of `hostname`: the longest configured zone that contains it.
    /// `None`: no configured zone contains the name, and nothing is sent.
    pub fn of<'a>(hostname: &Hostname, zones: &'a [Zone]) -> Option<&'a Zone> {
        zones
            .iter()
            .filter(|zone| zone.contains(hostname))
            .max_by_key(|zone| zone.0.len())
    }
}

/// Whether `name` is `zone` or a name under it.
fn within(name: &str, zone: &str) -> bool {
    name == zone || name.ends_with(&format!(".{zone}"))
}

impl std::fmt::Display for Zone {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl<'de> Deserialize<'de> for Zone {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let text = String::deserialize(deserializer)?;
        Zone::parse(&text).map_err(serde::de::Error::custom)
    }
}

/// Why the `coredns` section contradicts itself.
#[derive(Debug, Error)]
pub enum CoreDnsError {
    /// Nothing could be published.
    #[error("coredns.zones is empty")]
    NoZones,
    /// The longest match decides the zone; two zones of which one is the
    /// suffix of the other are a mistake of the configuration.
    #[error("coredns.zones: {0} is a suffix of {1}: keep the longest alone")]
    ZoneInsideZone(Zone, Zone),
    /// The server would be asked forever.
    #[error("coredns.timeoutSeconds is zero")]
    ZeroTimeout,
    /// No server ever listens on port 0: every exchange would fail.
    #[error("coredns.server is on port 0")]
    ZeroServerPort,
}

impl CoreDnsConfig {
    /// The rules of the section. The controller refuses to start on an error.
    pub fn validate(&self) -> Result<(), CoreDnsError> {
        if self.zones.is_empty() {
            return Err(CoreDnsError::NoZones);
        }
        for (index, first) in self.zones.iter().enumerate() {
            let nested = self.zones[index + 1..]
                .iter()
                .find(|second| within(&first.0, &second.0) || within(&second.0, &first.0));
            if let Some(second) = nested {
                return Err(CoreDnsError::ZoneInsideZone(first.clone(), second.clone()));
            }
        }
        if self.timeout_seconds == 0 {
            return Err(CoreDnsError::ZeroTimeout);
        }
        if self.server.port() == 0 {
            return Err(CoreDnsError::ZeroServerPort);
        }
        Ok(())
    }
}
