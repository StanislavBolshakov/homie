//! The `log` section: what is printed, and how.
//!
//! ```yaml
//! log: { level: info, format: text }
//! ```

use serde::Deserialize;
use tracing::level_filters::LevelFilter;

/// The `log` section. Both keys have defaults.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Default)]
#[serde(rename_all = "camelCase", deny_unknown_fields, default)]
pub struct LogConfig {
    /// What is printed, and everything more severe.
    pub level: Level,
    /// How a line looks.
    pub format: Format,
}

/// What is printed.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Level {
    /// What stopped something from working.
    Error,
    /// What works, but not as configured.
    Warn,
    /// A change of state.
    #[default]
    Info,
    /// Every pass.
    Debug,
    /// Everything.
    Trace,
}

impl Level {
    /// The filter of the subscriber.
    pub fn filter(self) -> LevelFilter {
        match self {
            Self::Error => LevelFilter::ERROR,
            Self::Warn => LevelFilter::WARN,
            Self::Info => LevelFilter::INFO,
            Self::Debug => LevelFilter::DEBUG,
            Self::Trace => LevelFilter::TRACE,
        }
    }
}

/// How a line looks.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Format {
    /// One line per event.
    #[default]
    Text,
    /// One object per line.
    Json,
}
