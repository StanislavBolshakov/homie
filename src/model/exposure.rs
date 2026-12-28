//! The exposure of one target: who owns it, where it is published and under which names.
//! The target is a Service of the cluster, addresses that only DNS records lead to,
//! or several routes, each behind its own Service.

use std::fmt;
use std::net::{IpAddr, Ipv4Addr};

use crate::model::Hostname;

/// The marker every DNS record of HOMIE carries: this and the identity of
/// the Exposure.
pub const MARKER_PREFIX: &str = "homie/owner=";

/// One way of publishing a Service.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Scope {
    /// Inside: the internal entry point and the internal VIP.
    Internal,
    /// Outside: the external entry point and the public DNS.
    External,
}

impl Scope {
    /// The name of the scope.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Internal => "internal",
            Self::External => "external",
        }
    }
}

impl fmt::Display for Scope {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// The identity of the Exposure that owns a resource.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Owner {
    /// `clusterId` of the controller configuration.
    pub cluster: String,
    /// Namespace of the Exposure.
    pub namespace: String,
    /// Name of the Exposure.
    pub name: String,
    /// UID of the current object.
    pub uid: String,
}

impl Owner {
    /// `<cluster>/<namespace>/<name>/<uid>`.
    pub fn identity(&self) -> String {
        format!(
            "{}/{}/{}/{}",
            self.cluster, self.namespace, self.name, self.uid
        )
    }

    /// The marker of a DNS record: `homie/owner=` and the identity.
    pub fn marker(&self) -> String {
        format!("{MARKER_PREFIX}{}", self.identity())
    }

    /// Whether a text is a marker of HOMIE at all: a TXT record or a comment
    /// without the prefix belongs to somebody else, whatever the rest of it
    /// says.
    pub fn is_marker(text: &str) -> bool {
        text.starts_with(MARKER_PREFIX)
    }

    /// Whether a marker was written for the same cluster, namespace and
    /// name. The UID may differ: it tells a re-creation of the object,
    /// which is adopted. Anything that is not a complete marker of four
    /// parts is not ours, and neither is one with whitespace in its UID.
    pub fn claims(&self, marker: &str) -> bool {
        marker
            .strip_prefix(MARKER_PREFIX)
            .is_some_and(|identity| self.owns(identity))
    }

    /// Whether an identity, the annotation of a route object or the part of
    /// a marker after the prefix, names the same cluster, namespace and
    /// name, with a UID. See [`claims`](Self::claims) for what is refused.
    pub fn owns(&self, identity: &str) -> bool {
        let mut parts = identity.split('/');
        parts.next() == Some(self.cluster.as_str())
            && parts.next() == Some(self.namespace.as_str())
            && parts.next() == Some(self.name.as_str())
            && parts
                .next()
                .is_some_and(|uid| !uid.is_empty() && !uid.chars().any(char::is_whitespace))
            && parts.next().is_none()
    }
}

/// The Service an Exposure publishes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Service {
    /// Name of the Service, a DNS label.
    pub name: String,
    /// `spec.ports[].port` of the Service.
    pub port: i32,
}

/// Why a Service reference was refused.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ServiceError {
    /// The name is not a DNS label.
    #[error("{0:?} is not a DNS label")]
    InvalidName(String),
    /// The port is not between 1 and 65535.
    #[error("port {0} is not between 1 and 65535")]
    InvalidPort(i32),
}

impl Service {
    /// Validates the reference. The port is the one the Service listens on, not `targetPort`.
    pub fn new(name: impl Into<String>, port: i32) -> Result<Self, ServiceError> {
        let name = name.into();
        if !is_dns_label(&name) {
            return Err(ServiceError::InvalidName(name));
        }
        if !(1..=65535).contains(&port) {
            return Err(ServiceError::InvalidPort(port));
        }
        Ok(Self { name, port })
    }
}

pub(crate) fn is_dns_label(text: &str) -> bool {
    !text.is_empty()
        && text.len() <= Hostname::MAX_LABEL_LEN
        && text
            .chars()
            .all(|c| matches!(c, 'a'..='z' | '0'..='9' | '-'))
        && !text.starts_with('-')
        && !text.ends_with('-')
}

/// A publication of the target under a list of names.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Publication {
    /// Where the names are published.
    pub scope: Scope,
    /// The names, in the order of the spec.
    pub hostnames: Vec<Hostname>,
}

/// The protocol of a route: what the clients speak to its port.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Protocol {
    /// HTTPS: the entry point terminates TLS and routes by hostname.
    Https,
    /// TCP: the entry point passes the connection through, with no TLS.
    Tcp,
}

impl Protocol {
    /// `HTTPS` or `TCP`, as the spec and the status spell it.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Https => "HTTPS",
            Self::Tcp => "TCP",
        }
    }
}

impl fmt::Display for Protocol {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// One route of an Exposure with several: a port of its names, and the
/// Service behind it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Route {
    /// The name of the route, a DNS label. It names the objects of the route.
    pub name: String,
    /// What the clients speak to the port.
    pub protocol: Protocol,
    /// The port the clients connect to, on the address the names resolve to.
    pub port: u16,
    /// The Service behind the route.
    pub service: Service,
}

/// Where the names of an Exposure lead.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Target {
    /// A Service of the cluster: the internal VIP answers the names, and a
    /// route on the internal entry point leads to the Service.
    Service(Service),
    /// Addresses, in the cluster or out of it, in the order of the spec and
    /// without doubles: the names have DNS records only, and nothing is
    /// routed. An IPv4 address gives an A record, an IPv6 one an AAAA record,
    /// and every name answers with all of them.
    Addresses(Vec<IpAddr>),
    /// Several routes, in the order of the spec, each on its own port: the
    /// internal VIP answers the names, and one route object per route leads
    /// to its Service.
    Routes(Vec<Route>),
}

impl Target {
    /// The Service, when the names lead to one.
    pub fn service(&self) -> Option<&Service> {
        match self {
            Self::Service(service) => Some(service),
            Self::Addresses(_) | Self::Routes(_) => None,
        }
    }

    /// The routes, when the names lead to several.
    pub fn routes(&self) -> &[Route] {
        match self {
            Self::Routes(routes) => routes,
            Self::Service(_) | Self::Addresses(_) => &[],
        }
    }

    /// The addresses the internal names must resolve to: those of the spec,
    /// or the internal VIP alone for a Service, or for routes.
    pub fn addresses(&self, internal_vip: Ipv4Addr) -> Vec<IpAddr> {
        match self {
            Self::Service(_) | Self::Routes(_) => vec![IpAddr::V4(internal_vip)],
            Self::Addresses(addresses) => addresses.clone(),
        }
    }
}

/// The exposure of a target, free of every Kubernetes and ingress type.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExposureModel {
    /// Who owns what is derived from this model.
    pub owner: Owner,
    /// What the names lead to.
    pub target: Target,
    /// The enabled publications, internal first.
    pub publications: Vec<Publication>,
}

impl ExposureModel {
    /// The publication of a scope, when it is enabled.
    pub fn publication(&self, scope: Scope) -> Option<&Publication> {
        self.publications.iter().find(|p| p.scope == scope)
    }
}
