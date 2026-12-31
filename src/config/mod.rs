//! What the operator is told about the site. A YAML file, durations in whole
//! seconds, unknown keys refused.

pub mod app;
pub mod coredns;
pub mod dns;
pub mod load;
pub mod log;
pub mod mikrotik;
pub mod readiness;
pub mod routes;
pub mod ui;

#[cfg(test)]
mod app_tests;

#[cfg(test)]
mod coredns_tests;

#[cfg(test)]
mod dns_tests;

#[cfg(test)]
mod load_tests;

#[cfg(test)]
mod log_tests;

#[cfg(test)]
mod mikrotik_tests;

#[cfg(test)]
mod readiness_tests;

#[cfg(test)]
mod routes_tests;

#[cfg(test)]
mod tcp_tests;

#[cfg(test)]
mod ui_tests;

pub use app::{Config, ConfigError, MAX_CLUSTER_ID};
pub use coredns::{CoreDnsConfig, CoreDnsError, TsigConfig, Zone};
pub use dns::{DnsConfig, DnsError};
pub use load::LoadError;
pub use log::{Format, Level, LogConfig};
pub use mikrotik::{MikroTikConfig, MikroTikError};
pub use readiness::{DEFAULT_PORT, ReadinessConfig, ReadinessError, Schedule, Timeouts};
pub use routes::{
    EntryPoints, Renderer, RoutesConfig, RoutesError, TcpConfig, TcpPort, TlsConfig, TlsMode,
};
pub use ui::{UiConfig, UiError};
