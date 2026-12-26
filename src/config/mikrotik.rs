//! The `mikrotik` section: the router, its REST API, and what HOMIE trusts.
//! Absent: the provider is off, no task, no traffic.
//!
//! ```yaml
//! mikrotik:
//!   url: https://203.0.113.254
//!   caFile: /secrets/mikrotik/ca.crt
//!   usernameFile: /secrets/mikrotik/username
//!   passwordFile: /secrets/mikrotik/password
//!   timeoutSeconds: 15
//! ```

use std::net::{Ipv4Addr, Ipv6Addr};
use std::path::PathBuf;

use serde::Deserialize;
use thiserror::Error;

/// The `mikrotik` section.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct MikroTikConfig {
    /// The router, over HTTPS only. The form
    /// [`validate`](MikroTikConfig::validate) reads: `https://` in any
    /// case, then a host — a name, an IPv4 literal, or an IPv6 literal in
    /// brackets —, then, when the service is not on 443, `:` and a port
    /// from 1 to 65535, then nothing. A name is labels of letters, digits
    /// and hyphens between dots, a label at most 63 characters. No user,
    /// no password, no path, no query, no fragment: the credentials are
    /// files.
    pub url: String,
    /// A CA to trust for the router, on top of the system roots.
    #[serde(default)]
    pub ca_file: Option<PathBuf>,
    /// A file with the name of the user.
    pub username_file: PathBuf,
    /// A file with its password.
    pub password_file: PathBuf,
    /// A bound on every request to the router.
    #[serde(default = "default_timeout")]
    pub timeout_seconds: u64,
}

/// The timeout when `timeoutSeconds` is absent: what the serde default and
/// the fallback of `Config::mikrotik_timeout` both read.
pub(crate) fn default_timeout() -> u64 {
    15
}

/// Why the `mikrotik` section contradicts itself.
#[derive(Debug, Error)]
pub enum MikroTikError {
    /// Credentials in the URL. They would ride in every error that names the
    /// URL: this one names none of it.
    #[error("mikrotik.url carries a user: the credentials go into usernameFile and passwordFile")]
    CredentialsInUrl,
    /// Plain HTTP, or another scheme: the verification of a certificate is
    /// not optional.
    #[error("mikrotik.url {0:?} does not start with https://")]
    NotHttps(String),
    /// The REST API lives at the root of the router.
    #[error("mikrotik.url {0:?} names a path, a query or a fragment: write the origin alone")]
    NotAnOrigin(String),
    /// No host in the URL.
    #[error("mikrotik.url {0:?} names no host")]
    NoHost(String),
    /// A host that is neither a name, nor an IPv4 literal, nor an IPv6
    /// literal in brackets.
    #[error(
        "mikrotik.url {0:?} names a host that is not a name, an IPv4 address \
         or an IPv6 address in brackets"
    )]
    BadHost(String),
    /// A port that is not a number from 1 to 65535.
    #[error("mikrotik.url {0:?} names a port that is not a number from 1 to 65535")]
    BadPort(String),
    /// A router would be waited on forever.
    #[error("mikrotik.timeoutSeconds is zero")]
    ZeroTimeout,
}

impl MikroTikConfig {
    /// The rules of the section. The controller refuses to start on an error.
    pub fn validate(&self) -> Result<(), MikroTikError> {
        // Before any error that names the URL: a user in it is a credential.
        if self.url.contains('@') {
            return Err(MikroTikError::CredentialsInUrl);
        }
        let Some(rest) = https_rest(&self.url) else {
            return Err(MikroTikError::NotHttps(self.url.clone()));
        };
        if rest.contains(['/', '?', '#']) {
            return Err(MikroTikError::NotAnOrigin(self.url.clone()));
        }
        if rest.is_empty() || rest.starts_with(':') {
            return Err(MikroTikError::NoHost(self.url.clone()));
        }
        check_authority(rest, &self.url)?;
        if self.timeout_seconds == 0 {
            return Err(MikroTikError::ZeroTimeout);
        }
        Ok(())
    }
}

/// The text after the scheme, when the URL starts with `https://`. The
/// letters of the scheme may be written in any case.
fn https_rest(url: &str) -> Option<&str> {
    let bytes = url.as_bytes();
    if bytes.len() < 8 {
        return None;
    }
    bytes[..8]
        .eq_ignore_ascii_case(b"https://")
        .then(|| &url[8..])
}

/// The authority behind the scheme: a host — a name, an IPv4 literal, or an
/// IPv6 literal in brackets —, then, when the service is not on 443, `:` and
/// a port from 1 to 65535, then nothing.
fn check_authority(rest: &str, url: &str) -> Result<(), MikroTikError> {
    if let Some(inner) = rest.strip_prefix('[') {
        // The colons of the literal are not the separator of the port: that
        // one follows the closing bracket, and nothing else may stand there.
        let Some((literal, after)) = inner.split_once(']') else {
            return Err(MikroTikError::BadHost(url.to_owned()));
        };
        if literal.parse::<Ipv6Addr>().is_err() {
            return Err(MikroTikError::BadHost(url.to_owned()));
        }
        let port = match after {
            "" => None,
            rest => match rest.strip_prefix(':') {
                Some(port) => Some(port),
                None => return Err(MikroTikError::BadHost(url.to_owned())),
            },
        };
        return check_port(port, url);
    }
    // A name and an IPv4 literal hold no colon: what follows the first one
    // is the port, or the attempt at one.
    let (host, port) = match rest.split_once(':') {
        Some((host, port)) => (host, Some(port)),
        None => (rest, None),
    };
    if host.parse::<Ipv4Addr>().is_err() && !is_name(host) {
        return Err(MikroTikError::BadHost(url.to_owned()));
    }
    check_port(port, url)
}

/// A name: labels of letters, digits and hyphens between dots. A label
/// starts and ends with a letter or a digit and is at most 63 characters;
/// the whole name is at most 253. A trailing dot empties the last label.
fn is_name(host: &str) -> bool {
    host.len() <= 253
        && host.split('.').all(|label| {
            !label.is_empty()
                && label.len() <= 63
                && !label.starts_with('-')
                && !label.ends_with('-')
                && label
                    .bytes()
                    .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-')
        })
}

/// The port, when one is written: digits alone, a number from 1 to 65535.
fn check_port(port: Option<&str>, url: &str) -> Result<(), MikroTikError> {
    let Some(port) = port else {
        return Ok(());
    };
    if !port.bytes().all(|byte| byte.is_ascii_digit())
        || !port.parse::<u16>().is_ok_and(|number| number != 0)
    {
        return Err(MikroTikError::BadPort(url.to_owned()));
    }
    Ok(())
}
