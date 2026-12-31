//! The logs: structured, text or JSON, as the `log` section says. Installed
//! once, at the start of the process.
//!
//! The events of the code carry the namespace and the name of the Exposure
//! as fields; the controller runtime wraps every pass in a span with the
//! reference of the object and why it was woken.

use crate::config::{Config, Format, LogConfig};

/// Why the logs cannot start.
#[derive(Debug, thiserror::Error)]
#[error("the log subscriber cannot start: {0}")]
pub struct InitError(String);

/// Installs the subscriber. Once: a second call is an error of the process.
pub fn init(config: &LogConfig) -> Result<(), InitError> {
    let level = config.level.filter();
    let installed = match config.format {
        Format::Text => tracing_subscriber::fmt()
            .with_max_level(level)
            .with_target(false)
            .compact()
            .try_init(),
        Format::Json => tracing_subscriber::fmt()
            .json()
            .flatten_event(true)
            .with_max_level(level)
            .with_target(false)
            .try_init(),
    };
    installed.map_err(|error| InitError(error.to_string()))
}

/// What the configuration has to say about itself, once, at the start.
pub fn announce(config: &Config) {
    tracing::info!(
        cluster = %config.cluster_id,
        coredns = config.coredns.is_some(),
        mikrotik = config.mikrotik.is_some(),
        readiness = config.readiness.is_some(),
        ui = config.ui.is_some(),
        version = env!("CARGO_PKG_VERSION"),
        "homie starts"
    );
    if config
        .readiness
        .as_ref()
        .is_some_and(|readiness| readiness.insecure_tls)
    {
        tracing::warn!(
            "readiness.insecureTLS is on: every certificate of the entry point is accepted by the active check"
        );
    }
}
