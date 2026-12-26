//! Reading the configuration file: the file, then the rules.

use std::path::{Path, PathBuf};

use thiserror::Error;

use crate::config::app::{Config, ConfigError};

/// Why the configuration could not be read.
#[derive(Debug, Error)]
pub enum LoadError {
    /// The file could not be read.
    #[error("configuration file {path}: {source}")]
    Read {
        /// The file.
        path: String,
        /// What went wrong.
        #[source]
        source: std::io::Error,
    },
    /// The file is not the configuration.
    #[error("configuration file {path}: {source}")]
    Parse {
        /// The file.
        path: String,
        /// What went wrong.
        #[source]
        source: Box<serde_saphyr::Error>,
    },
    /// The configuration contradicts itself.
    #[error("configuration file {path}: {source}")]
    Invalid {
        /// The file.
        path: String,
        /// The rule that is broken.
        #[source]
        source: Box<ConfigError>,
    },
}

/// Reads and checks the configuration file.
pub fn load(path: &Path) -> Result<Config, LoadError> {
    let name = path.display().to_string();
    let text = std::fs::read_to_string(path).map_err(|source| LoadError::Read {
        path: name.clone(),
        source,
    })?;
    let config: Config = serde_saphyr::from_str(&text).map_err(|source| LoadError::Parse {
        path: name.clone(),
        source: Box::new(source),
    })?;
    config.validate().map_err(|source| LoadError::Invalid {
        path: name,
        source: Box::new(source),
    })?;
    Ok(config)
}

/// The path of the configuration file from the arguments: `--config <file>`.
pub fn path(arguments: impl Iterator<Item = String>) -> Option<PathBuf> {
    let mut arguments = arguments;
    while let Some(argument) = arguments.next() {
        if argument == "--config" {
            return arguments.next().map(PathBuf::from);
        }
    }
    None
}
