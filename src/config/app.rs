//! The configuration file of the controller, as a whole.
//!
//! A YAML file. Unknown keys are an error. A provider whose section is
//! absent is off, and none of its keys may be written outside its section.

use std::net::Ipv4Addr;
use std::time::Duration;

use serde::Deserialize;
use thiserror::Error;

use crate::config::{
    CoreDnsConfig, CoreDnsError, DnsConfig, DnsError, LogConfig, MikroTikConfig, MikroTikError,
    ReadinessConfig, ReadinessError, RoutesConfig, RoutesError, UiConfig, UiError,
};

/// How long `clusterId` may be. Every marker of every record carries it, and
/// a marker is one bounded text: 63 characters, as a label of DNS.
pub const MAX_CLUSTER_ID: usize = 63;

/// The configuration of the controller.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Config {
    /// The owner identity in markers, one per cluster. No `/`: it separates
    /// the parts of an identity. At most [`MAX_CLUSTER_ID`] characters.
    pub cluster_id: String,
    /// Every Exposure is reconciled again after this many seconds.
    #[serde(default = "default_drift_interval")]
    pub drift_interval_seconds: u64,
    /// How many Exposures reconcile at once.
    #[serde(default = "default_concurrency")]
    pub concurrency: u16,
    /// The target of the internal A records, and the address the active
    /// check connects to.
    pub internal_vip: Ipv4Addr,
    /// The renderer of the routes and its settings.
    pub routes: RoutesConfig,
    /// The active check of the routes. Absent: off.
    #[serde(default)]
    pub readiness: Option<ReadinessConfig>,
    /// What the log prints.
    #[serde(default)]
    pub log: LogConfig,
    /// What every DNS provider writes.
    #[serde(default)]
    pub dns: DnsConfig,
    /// The records in CoreDNS. Absent: the provider is off.
    #[serde(default)]
    pub coredns: Option<CoreDnsConfig>,
    /// The records on the router. Absent: the provider is off.
    #[serde(default)]
    pub mikrotik: Option<MikroTikConfig>,
    /// The web interface. Absent: off, and nothing of it runs.
    #[serde(default)]
    pub ui: Option<UiConfig>,
}

fn default_drift_interval() -> u64 {
    600
}

fn default_concurrency() -> u16 {
    4
}

/// Why the configuration cannot be run with.
#[derive(Debug, Error)]
pub enum ConfigError {
    /// `clusterId` is empty, contains the separator of an identity, or is
    /// longer than [`MAX_CLUSTER_ID`].
    #[error(
        "clusterId {0:?} is empty, contains `/` or is longer than {MAX_CLUSTER_ID} characters: it is the first part of every owner identity"
    )]
    ClusterId(String),
    /// Nothing would ever be reconciled again.
    #[error("driftIntervalSeconds is zero")]
    ZeroDriftInterval,
    /// Nothing would ever reconcile.
    #[error("concurrency is zero")]
    ZeroConcurrency,
    /// The target of the records is the address that every host reads as
    /// "no host here".
    #[error("internalVip {0} is the unspecified address: it names no host")]
    UnspecifiedVip(Ipv4Addr),
    /// The target of the records is an address of a multicast group, and no
    /// host has it.
    #[error("internalVip {0} is a multicast address: it names no host")]
    MulticastVip(Ipv4Addr),
    /// The target of the records is the address a link sends to all its
    /// hosts with, and no host has it.
    #[error("internalVip {0} is the broadcast address: it names no host")]
    BroadcastVip(Ipv4Addr),
    /// The `routes` section contradicts itself.
    #[error("{0}")]
    Routes(#[source] RoutesError),
    /// The `readiness` section contradicts itself.
    #[error("{0}")]
    Readiness(#[source] ReadinessError),
    /// The `dns` section contradicts itself.
    #[error("{0}")]
    Dns(#[source] DnsError),
    /// The `coredns` section contradicts itself.
    #[error("{0}")]
    CoreDns(#[source] CoreDnsError),
    /// The `mikrotik` section contradicts itself.
    #[error("{0}")]
    MikroTik(#[source] MikroTikError),
    /// The `ui` section contradicts itself.
    #[error("{0}")]
    Ui(#[source] UiError),
}

impl Config {
    /// The rules of the whole file. The controller refuses to start on an error.
    pub fn validate(&self) -> Result<(), ConfigError> {
        if self.cluster_id.is_empty()
            || self.cluster_id.contains('/')
            || self.cluster_id.len() > MAX_CLUSTER_ID
        {
            return Err(ConfigError::ClusterId(self.cluster_id.clone()));
        }
        if self.drift_interval_seconds == 0 {
            return Err(ConfigError::ZeroDriftInterval);
        }
        if self.concurrency == 0 {
            return Err(ConfigError::ZeroConcurrency);
        }
        if self.internal_vip.is_unspecified() {
            return Err(ConfigError::UnspecifiedVip(self.internal_vip));
        }
        if self.internal_vip.is_multicast() {
            return Err(ConfigError::MulticastVip(self.internal_vip));
        }
        if self.internal_vip.is_broadcast() {
            return Err(ConfigError::BroadcastVip(self.internal_vip));
        }
        self.routes.validate().map_err(ConfigError::Routes)?;
        if let Some(readiness) = &self.readiness {
            readiness.validate().map_err(ConfigError::Readiness)?;
        }
        // The HTTPS entry points own their port: no TCP entry point can
        // listen there too.
        let https_port = self.https_port();
        for scope in [crate::model::Scope::Internal, crate::model::Scope::External] {
            if self
                .routes
                .tcp
                .get(scope)
                .iter()
                .any(|entry| entry.port == https_port)
            {
                return Err(ConfigError::Routes(RoutesError::HttpsPort(https_port)));
            }
        }
        self.dns.validate().map_err(ConfigError::Dns)?;
        if let Some(coredns) = &self.coredns {
            coredns.validate().map_err(ConfigError::CoreDns)?;
        }
        if let Some(mikrotik) = &self.mikrotik {
            mikrotik.validate().map_err(ConfigError::MikroTik)?;
        }
        if let Some(ui) = &self.ui {
            ui.validate().map_err(ConfigError::Ui)?;
        }
        Ok(())
    }

    /// The port the HTTPS entry points listen on: the one the active check
    /// connects to, and [`DEFAULT_PORT`](crate::config::DEFAULT_PORT) when
    /// no check is configured.
    pub fn https_port(&self) -> u16 {
        self.readiness
            .as_ref()
            .map_or(crate::config::DEFAULT_PORT, |readiness| readiness.port)
    }

    /// How long to wait for CoreDNS.
    pub fn coredns_timeout(&self) -> Duration {
        Duration::from_secs(
            self.coredns
                .as_ref()
                .map_or(crate::config::coredns::default_timeout(), |coredns| {
                    coredns.timeout_seconds
                }),
        )
    }

    /// How long to wait for the router.
    pub fn mikrotik_timeout(&self) -> Duration {
        Duration::from_secs(
            self.mikrotik
                .as_ref()
                .map_or(crate::config::mikrotik::default_timeout(), |mikrotik| {
                    mikrotik.timeout_seconds
                }),
        )
    }
}
