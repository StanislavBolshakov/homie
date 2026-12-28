//! The `readiness` section: where and how the active check of the routes runs.
//!
//! ```yaml
//! readiness:
//!   resolver: 192.0.2.53:53
//!   port: 443
//!   caFiles: [/secrets/internal-ca/ca.crt]
//!   insecureTLS: false            # off. On: every certificate of the entry point is accepted
//!   timeouts: { dns: 5, tcp: 5, tls: 10, http: 10, endpoints: 5 }
//!   schedule: { interval: 300, minInterval: 30, backoff: 5, maxBackoff: 120 }
//! ```

use std::net::SocketAddr;
use std::path::PathBuf;
use std::time::Duration;

use serde::Deserialize;
use thiserror::Error;

use crate::readiness::Stage;

/// The port of the HTTPS entry points when no check asks for it.
pub const DEFAULT_PORT: u16 = 443;

/// The `readiness` section. Absent: no active check.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ReadinessConfig {
    /// The DNS server the hostnames are resolved against: the one the clients use.
    pub resolver: SocketAddr,
    /// The port of the HTTPS entry points, and the one an HTTPS route of
    /// `spec.routes` names.
    #[serde(default = "default_port")]
    pub port: u16,
    /// More CAs to trust, on top of the system store. For a private CA.
    #[serde(default)]
    pub ca_files: Vec<PathBuf>,
    /// Accepts every certificate of the entry point: no chain, no name, no
    /// validity is looked at. Off. A route found ready with it says so.
    #[serde(default, rename = "insecureTLS")]
    pub insecure_tls: bool,
    /// A bound on every stage.
    #[serde(default)]
    pub timeouts: Timeouts,
    /// How often a healthy route is checked, and how a failing one is retried.
    #[serde(default)]
    pub schedule: Schedule,
}

fn default_port() -> u16 {
    DEFAULT_PORT
}

/// The bound of every stage, in seconds.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields, default)]
pub struct Timeouts {
    /// Resolution of the hostname.
    pub dns: u64,
    /// TCP connection to the entry point.
    pub tcp: u64,
    /// TLS handshake.
    pub tls: u64,
    /// The HTTP request and its answer.
    pub http: u64,
    /// The read of the endpoints of a TCP route.
    pub endpoints: u64,
}

impl Default for Timeouts {
    fn default() -> Self {
        Self {
            dns: 5,
            tcp: 5,
            tls: 10,
            http: 10,
            endpoints: 5,
        }
    }
}

impl Timeouts {
    /// The bound of a stage.
    pub fn get(&self, stage: Stage) -> Duration {
        Duration::from_secs(match stage {
            Stage::Dns => self.dns,
            Stage::Tcp => self.tcp,
            Stage::Tls => self.tls,
            Stage::Http => self.http,
            Stage::Endpoints => self.endpoints,
        })
    }
}

/// The frequency of the check, in seconds.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields, default)]
pub struct Schedule {
    /// A healthy route is checked this often.
    pub interval: u64,
    /// No route is checked more often than this, whatever wakes the queue.
    pub min_interval: u64,
    /// The wait after the first failure.
    pub backoff: u64,
    /// The wait after many failures: `backoff`, doubled per failure, up to this.
    pub max_backoff: u64,
}

impl Default for Schedule {
    fn default() -> Self {
        Self {
            interval: 300,
            min_interval: 30,
            backoff: 5,
            max_backoff: 120,
        }
    }
}

impl Schedule {
    /// How often a healthy route is checked.
    pub fn interval(&self) -> Duration {
        Duration::from_secs(self.interval)
    }

    /// The least wait between two checks of one route.
    pub fn min_interval(&self) -> Duration {
        Duration::from_secs(self.min_interval)
    }

    /// The wait before the first retry.
    pub fn backoff_base(&self) -> Duration {
        Duration::from_secs(self.backoff)
    }

    /// The wait before a retry after many failures.
    pub fn backoff_max(&self) -> Duration {
        Duration::from_secs(self.max_backoff)
    }
}

/// Why the `readiness` section contradicts itself.
#[derive(Debug, Error)]
pub enum ReadinessError {
    /// Port 0 is no port.
    #[error("readiness.port is 0")]
    PortZero,
    /// The check would ask a port that no server ever listens on.
    #[error("readiness.resolver is on port 0")]
    ResolverPortZero,
    /// A duration of zero cannot be told from a failure.
    #[error("readiness.timeouts.{0} is zero")]
    ZeroTimeout(&'static str),
    /// The retry schedule would spin or never progress.
    #[error(
        "readiness.schedule needs 0 < backoff <= maxBackoff, minInterval > 0 and interval >= minInterval"
    )]
    InvalidSchedule,
    /// CAs to trust in a section that verifies nothing.
    #[error(
        "readiness.caFiles is set while readiness.insecureTLS accepts every certificate: remove one of the two"
    )]
    CaFilesWithInsecureTls,
}

impl ReadinessConfig {
    /// The rules of the section. The controller refuses to start on an error.
    pub fn validate(&self) -> Result<(), ReadinessError> {
        if self.insecure_tls && !self.ca_files.is_empty() {
            return Err(ReadinessError::CaFilesWithInsecureTls);
        }
        if self.port == 0 {
            return Err(ReadinessError::PortZero);
        }
        if self.resolver.port() == 0 {
            return Err(ReadinessError::ResolverPortZero);
        }
        let timeouts = [
            ("dns", self.timeouts.dns),
            ("tcp", self.timeouts.tcp),
            ("tls", self.timeouts.tls),
            ("http", self.timeouts.http),
            ("endpoints", self.timeouts.endpoints),
        ];
        if let Some((name, _)) = timeouts.iter().find(|(_, seconds)| *seconds == 0) {
            return Err(ReadinessError::ZeroTimeout(name));
        }
        let schedule = &self.schedule;
        if schedule.backoff == 0
            || schedule.backoff > schedule.max_backoff
            || schedule.min_interval == 0
            || schedule.interval < schedule.min_interval
        {
            return Err(ReadinessError::InvalidSchedule);
        }
        Ok(())
    }
}
