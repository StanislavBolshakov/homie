//! The `routes` section: which renderer turns an Exposure into a route, and
//! with what. The entry point names and the TLS modes are consumed by the
//! renderer alone.

use serde::{Deserialize, Deserializer};
use thiserror::Error;

use crate::model::{Protocol, Scope};

/// Which renderer produces the routes.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Renderer {
    /// Traefik `IngressRoute`.
    #[default]
    Traefik,
}

/// The `routes` section.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct RoutesConfig {
    /// The renderer. Absent: `traefik`.
    #[serde(default)]
    pub renderer: Renderer,
    /// One HTTPS entry point per publication. They must differ.
    pub entry_points: EntryPoints,
    /// TLS per publication. An absent part is plain HTTP.
    #[serde(default)]
    pub tls: TlsConfig,
    /// The TCP ports per publication. Absent: no port serves TCP.
    #[serde(default)]
    pub tcp: TcpConfig,
}

/// The entry points a publication binds to.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct EntryPoints {
    /// The entry point of the internal publication.
    pub internal: String,
    /// The entry point of the external publication.
    pub external: String,
}

impl EntryPoints {
    /// The entry point of a publication.
    pub fn get(&self, scope: Scope) -> &str {
        match scope {
            Scope::Internal => &self.internal,
            Scope::External => &self.external,
        }
    }
}

/// The TCP ports of the publications.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields, default)]
pub struct TcpConfig {
    /// The TCP ports of the internal publication.
    #[serde(default)]
    pub internal: Vec<TcpPort>,
    /// The TCP ports of the external publication.
    #[serde(default)]
    pub external: Vec<TcpPort>,
}

impl TcpConfig {
    /// The TCP ports of a publication.
    pub fn get(&self, scope: Scope) -> &[TcpPort] {
        match scope {
            Scope::Internal => &self.internal,
            Scope::External => &self.external,
        }
    }
}

/// A port a publication serves over TCP: the entry point that listens on it.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct TcpPort {
    /// The port, on the address the names resolve to.
    pub port: u16,
    /// The entry point that listens on the port. It passes the connection
    /// through: it terminates no TLS.
    pub entry_point: String,
}

/// TLS per publication.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct TlsConfig {
    /// TLS of the internal publication. Absent: plain HTTP.
    #[serde(default, deserialize_with = "read_tls_mode")]
    pub internal: Option<TlsMode>,
    /// TLS of the external publication. Absent: plain HTTP.
    #[serde(default, deserialize_with = "read_tls_mode")]
    pub external: Option<TlsMode>,
}

impl TlsConfig {
    /// The TLS mode of a publication, when it has TLS.
    pub fn get(&self, scope: Scope) -> Option<&TlsMode> {
        match scope {
            Scope::Internal => self.internal.as_ref(),
            Scope::External => self.external.as_ref(),
        }
    }
}

/// Where the certificate of a route comes from. ACME stays with the ingress.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TlsMode {
    /// A Secret of the namespace with the certificate and the key.
    SecretName {
        /// Name of the Secret.
        secret_name: String,
    },
    /// A certificate resolver of the ingress configuration.
    Resolver {
        /// Name of the resolver.
        resolver: String,
    },
    /// The default certificate of the ingress.
    Default,
}

impl TlsMode {
    /// A Secret of the namespace.
    pub fn secret_name(secret_name: impl Into<String>) -> Self {
        Self::SecretName {
            secret_name: secret_name.into(),
        }
    }

    /// A certificate resolver.
    pub fn resolver(resolver: impl Into<String>) -> Self {
        Self::Resolver {
            resolver: resolver.into(),
        }
    }
}

/// A TLS mode as it is written: one key, `secretName`, `resolver` or `default`.
///
/// It is read as a structure and not as [`TlsMode`] itself: the YAML reader
/// of the binary, `serde-saphyr`, reads no enum variant that has fields, in
/// block or in flow style. [`read_tls_mode`] turns it into [`TlsMode`] while
/// reading, and refuses anything but exactly one key.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct TlsModeYaml {
    secret_name: Option<String>,
    resolver: Option<String>,
    default: Option<bool>,
}

impl TlsModeYaml {
    fn into_mode(self) -> Result<TlsMode, RoutesError> {
        let Self {
            secret_name,
            resolver,
            default,
        } = self;
        let keys = usize::from(secret_name.is_some())
            + usize::from(resolver.is_some())
            + usize::from(default.is_some());
        if keys != 1 {
            return Err(RoutesError::AmbiguousTlsMode);
        }
        if let Some(secret_name) = secret_name {
            if secret_name.is_empty() {
                return Err(RoutesError::EmptyTlsName("secretName"));
            }
            return Ok(TlsMode::SecretName { secret_name });
        }
        if let Some(resolver) = resolver {
            if resolver.is_empty() {
                return Err(RoutesError::EmptyTlsName("resolver"));
            }
            return Ok(TlsMode::Resolver { resolver });
        }
        match default {
            Some(true) => Ok(TlsMode::Default),
            _ => Err(RoutesError::DefaultMustBeTrue),
        }
    }
}

fn read_tls_mode<'de, D>(deserializer: D) -> Result<Option<TlsMode>, D::Error>
where
    D: Deserializer<'de>,
{
    match Option::<TlsModeYaml>::deserialize(deserializer)? {
        None => Ok(None),
        Some(yaml) => yaml.into_mode().map(Some).map_err(serde::de::Error::custom),
    }
}

/// Whether an entry point can have this name.
fn check_entry_point(name: &str) -> Result<(), RoutesError> {
    let valid = !name.is_empty()
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_');
    if valid {
        Ok(())
    } else {
        Err(RoutesError::InvalidEntryPoint(name.to_owned()))
    }
}

/// Why the `routes` section contradicts itself.
#[derive(Debug, Error)]
pub enum RoutesError {
    /// A private route would reach the public entry point.
    #[error(
        "routes.entryPoints.internal and routes.entryPoints.external are both {0:?}: they must differ"
    )]
    EqualEntryPoints(String),
    /// Not a name an entry point can have.
    #[error("entry point {0:?} is empty or has characters other than letters, digits, `-` and `_`")]
    InvalidEntryPoint(String),
    /// Not one TLS mode, but none or several.
    #[error("routes.tls: set exactly one of secretName, resolver or default")]
    AmbiguousTlsMode,
    /// An empty name where a name is needed.
    #[error("routes.tls: {0} is empty")]
    EmptyTlsName(&'static str),
    /// `default` was written with `false`.
    #[error("routes.tls: `default` accepts only true; remove the part for plain HTTP")]
    DefaultMustBeTrue,
    /// Port 0 is no port.
    #[error("routes.tcp: port 0 is no port")]
    ZeroTcpPort,
    /// A port serves one entry point.
    #[error("routes.tcp: port {0} is listed twice for one publication")]
    TcpPortTwice(u16),
    /// An entry point listens on one port.
    #[error("routes.tcp: the entry point {0:?} is listed twice")]
    TcpEntryPointTwice(String),
    /// An HTTPS entry point terminates TLS: it passes nothing through.
    #[error("routes.tcp: the entry point {0:?} is the HTTPS entry point of a publication")]
    TcpOnHttpsEntryPoint(String),
    /// The port where the HTTPS entry points listen.
    #[error("routes.tcp: port {0} is the port of the HTTPS entry points")]
    HttpsPort(u16),
}

impl RoutesConfig {
    /// The rules of the section. The controller refuses to start on an error.
    /// The TLS modes were checked while reading; what is built by hand is
    /// checked here.
    pub fn validate(&self) -> Result<(), RoutesError> {
        let entry_points = [&self.entry_points.internal, &self.entry_points.external];
        for entry_point in &entry_points {
            check_entry_point(entry_point)?;
        }
        if self.entry_points.internal == self.entry_points.external {
            return Err(RoutesError::EqualEntryPoints(
                self.entry_points.internal.clone(),
            ));
        }
        for scope in [Scope::Internal, Scope::External] {
            match self.tls.get(scope) {
                Some(TlsMode::SecretName { secret_name }) if secret_name.is_empty() => {
                    return Err(RoutesError::EmptyTlsName("secretName"));
                }
                Some(TlsMode::Resolver { resolver }) if resolver.is_empty() => {
                    return Err(RoutesError::EmptyTlsName("resolver"));
                }
                _ => {}
            }
        }
        self.validate_tcp(&entry_points)
    }

    /// The TCP ports: a port once, an entry point once, and never one of the
    /// HTTPS entry points.
    fn validate_tcp(&self, https: &[&String; 2]) -> Result<(), RoutesError> {
        let mut ports = Vec::new();
        let mut names = Vec::new();
        for scope in [Scope::Internal, Scope::External] {
            for entry in self.tcp.get(scope) {
                if entry.port == 0 {
                    return Err(RoutesError::ZeroTcpPort);
                }
                let name = &entry.entry_point;
                check_entry_point(name)?;
                if ports.contains(&(scope, entry.port)) {
                    return Err(RoutesError::TcpPortTwice(entry.port));
                }
                if names.contains(name) {
                    return Err(RoutesError::TcpEntryPointTwice(name.clone()));
                }
                if https.contains(&name) {
                    return Err(RoutesError::TcpOnHttpsEntryPoint(name.clone()));
                }
                ports.push((scope, entry.port));
                names.push(name.clone());
            }
        }
        Ok(())
    }

    /// The entry point a route of `protocol` listens on for `scope`, on the
    /// port the clients connect to. An HTTPS route listens where the HTTPS
    /// entry points do, on `https_port`; a TCP route where its port is listed.
    /// `None`: no entry point serves that port, and the route cannot be made.
    pub fn entry_point(
        &self,
        scope: Scope,
        protocol: Protocol,
        port: u16,
        https_port: u16,
    ) -> Option<&str> {
        match protocol {
            Protocol::Https => (port == https_port).then(|| self.entry_points.get(scope)),
            Protocol::Tcp => Some(
                self.tcp
                    .get(scope)
                    .iter()
                    .find(|entry| entry.port == port)?
                    .entry_point
                    .as_str(),
            ),
        }
    }

    /// The TCP ports of `scope` that `entry_point` listens on.
    pub fn tcp_ports(&self, scope: Scope, entry_point: &str) -> Vec<u16> {
        self.tcp
            .get(scope)
            .iter()
            .filter(|entry| entry.entry_point == entry_point)
            .map(|entry| entry.port)
            .collect()
    }
}
