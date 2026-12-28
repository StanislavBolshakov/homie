//! Hostnames and TCP ports that another Exposure publishes in the same
//! scope. Pure.
//!
//! Two Exposures that name the same hostname cannot both have it. The older
//! Exposure keeps the name; the other one skips it, and both show it. A
//! hostname in both scopes of one Exposure is no conflict: it resolves
//! inside to one address and outside to another.
//!
//! A TCP port inside is like a hostname: the route on it takes every
//! connection, so two cannot share it. The older Exposure keeps the port.

use k8s_openapi::apimachinery::pkg::apis::meta::v1::Time;
use kube::{Resource, ResourceExt};

use crate::api::{Exposure, Protocol, SpecRoute};
use crate::model::{Hostname, Scope};

/// What tells which of two Exposures is the older.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct Seniority {
    /// The older, the smaller. An object without a time is the oldest.
    pub created: Option<Time>,
    /// Namespace, then name: two objects created at the same second.
    pub namespace: String,
    /// Name of the Exposure.
    pub name: String,
}

/// The seniority of an Exposure.
pub fn seniority(exposure: &Exposure) -> Seniority {
    Seniority {
        created: exposure.meta().creation_timestamp.clone(),
        namespace: exposure.namespace().unwrap_or_default(),
        name: exposure.name_any(),
    }
}

/// The hostnames of `mine` that an older Exposure publishes in `scope`.
pub fn claimed_by_neighbours(
    mine: &[Hostname],
    scope: Scope,
    myself: &Seniority,
    exposures: &[&Exposure],
) -> Vec<Hostname> {
    let claimed = exposures
        .iter()
        .filter(|other| seniority(other) < *myself)
        .filter_map(|other| publication(other, scope))
        .flat_map(|publication| {
            publication
                .hostnames
                .iter()
                .map(|hostname| hostname.as_str())
        })
        .collect::<Vec<_>>();
    mine.iter()
        .filter(|hostname| claimed.contains(&hostname.as_str()))
        .cloned()
        .collect()
}

/// The hostnames of the publication of `exposure` in `scope`, when enabled.
pub fn publication(exposure: &Exposure, scope: Scope) -> Option<&crate::api::Publication> {
    let publication = match scope {
        Scope::Internal => &exposure.spec.internal,
        Scope::External => &exposure.spec.external,
    };
    publication.enabled.then_some(publication)
}

/// An Exposure that publishes a TCP port inside, and the route that does.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PortOwner {
    /// The namespace of the Exposure.
    pub namespace: String,
    /// The name of the Exposure.
    pub name: String,
    /// The name of its route on the port.
    pub route: String,
}

/// The oldest Exposure that publishes the TCP `port` inside, when it is
/// older than `myself`.
pub fn claimed_tcp_port(
    port: i32,
    myself: &Seniority,
    exposures: &[&Exposure],
) -> Option<PortOwner> {
    exposures
        .iter()
        .filter(|other| seniority(other) < *myself)
        .filter(|other| other.spec.internal.enabled)
        .filter_map(|other| tcp_route(other, port).map(|route| (seniority(other), other, route)))
        .min_by_key(|(senior, _, _)| senior.clone())
        .map(|(_, other, route)| PortOwner {
            namespace: other.namespace().unwrap_or_default(),
            name: other.name_any(),
            route: route.name.clone(),
        })
}

/// The route of `exposure` that publishes the TCP `port`.
fn tcp_route(exposure: &Exposure, port: i32) -> Option<&SpecRoute> {
    exposure
        .spec
        .routes
        .as_ref()?
        .iter()
        .find(|route| route.protocol == Protocol::Tcp && route.port == port)
}

/// Whether `exposure` publishes the TCP `port` inside.
pub fn publishes_tcp_port(exposure: &Exposure, port: i32) -> bool {
    exposure.spec.internal.enabled && tcp_route(exposure, port).is_some()
}
