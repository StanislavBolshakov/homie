//! The `dns` section: what every DNS provider writes.
//!
//! ```yaml
//! dns: { ttlSeconds: 300 }
//! ```

use serde::Deserialize;
use thiserror::Error;

/// The `dns` section. Its one key has a default.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields, default)]
pub struct DnsConfig {
    /// Time to live of the records HOMIE writes, in seconds.
    pub ttl_seconds: u32,
}

impl Default for DnsConfig {
    fn default() -> Self {
        Self { ttl_seconds: 300 }
    }
}

/// Why the `dns` section contradicts itself.
#[derive(Debug, Error)]
pub enum DnsError {
    /// A record that never expires outlives its Exposure.
    #[error("dns.ttlSeconds is zero")]
    ZeroTtl,
}

impl DnsConfig {
    /// The rules of the section. The controller refuses to start on an error.
    pub fn validate(&self) -> Result<(), DnsError> {
        if self.ttl_seconds == 0 {
            return Err(DnsError::ZeroTtl);
        }
        Ok(())
    }
}
