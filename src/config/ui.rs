//! The `ui` section: the web interface. Absent: off, and nothing of it runs.
//!
//! ```yaml
//! ui: { port: 8081, path: /, settings: false }
//! ```

use serde::Deserialize;
use thiserror::Error;

use crate::observability::endpoints::PORT as ENDPOINTS_PORT;

/// The `ui` section. Every key has a default.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields, default)]
pub struct UiConfig {
    /// The port of the listener, on every address of the pod.
    pub port: u16,
    /// The folder the pages are served from: `/`, or a folder that ends
    /// with a slash, as `/homie/`.
    pub path: String,
    /// Whether the page of the configuration is served.
    pub settings: bool,
}

impl Default for UiConfig {
    fn default() -> Self {
        Self {
            port: 8081,
            path: "/".to_owned(),
            settings: false,
        }
    }
}

/// Why the `ui` section contradicts itself.
#[derive(Debug, Error)]
pub enum UiError {
    /// Port 0 is no port.
    #[error("ui.port is 0")]
    ZeroPort,
    /// The endpoints of the pod listen there.
    #[error("ui.port is {0}, the port of the endpoints of the pod")]
    EndpointsPort(u16),
    /// Not `/`, and not a folder of letters, digits, `-` and `_` between
    /// slashes, ending with a slash.
    #[error("ui.path {0:?} is not `/` or a folder written as /name/")]
    BadPath(String),
}

impl UiConfig {
    /// The rules of the section. The controller refuses to start on an error.
    pub fn validate(&self) -> Result<(), UiError> {
        if self.port == 0 {
            return Err(UiError::ZeroPort);
        }
        if self.port == ENDPOINTS_PORT {
            return Err(UiError::EndpointsPort(self.port));
        }
        if !is_folder(&self.path) {
            return Err(UiError::BadPath(self.path.clone()));
        }
        Ok(())
    }
}

/// `/`, or `/` and folders between slashes, none empty, of ASCII letters,
/// digits, `-` and `_`, with a slash at the end.
fn is_folder(path: &str) -> bool {
    if path == "/" {
        return true;
    }
    path.strip_prefix('/')
        .and_then(|rest| rest.strip_suffix('/'))
        .is_some_and(|inner| {
            !inner.is_empty()
                && inner.split('/').all(|segment| {
                    !segment.is_empty()
                        && segment
                            .chars()
                            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
                })
        })
}
