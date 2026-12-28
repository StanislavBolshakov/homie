//! Which Exposures a changed route concerns. Pure.
//!
//! A route of HOMIE concerns its Exposure. A route of someone else concerns
//! every Exposure whose hostnames it answers: one of them may be published
//! now, or may have been taken. A TCP route of someone else concerns every
//! Exposure with a TCP route on a port its entry point serves.

use kube::ResourceExt;
use kube::core::DynamicObject;
use serde_json::Value;

use crate::api::{Exposure, Protocol};
use crate::config::{EntryPoints, RoutesConfig};
use crate::model::Scope;
use crate::planner::conflicts;
use crate::providers::route::{plan, rules};
use crate::renderer::ANNOTATION_OWNER;

/// An Exposure to reconcile again.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Affected {
    /// The namespace of the Exposure.
    pub namespace: String,
    /// The name of the Exposure.
    pub name: String,
}

/// The Exposures a changed HTTPS route concerns. `Err` when the route does
/// not read as JSON.
pub fn affected(
    route: &DynamicObject,
    cluster: &str,
    entry_points: &EntryPoints,
    exposures: &[&Exposure],
) -> Result<Vec<Affected>, serde_json::Error> {
    let value = serde_json::to_value(route)?;
    let spec = value.get("spec").cloned().unwrap_or_default();
    if plan::is_ours(&value) {
        return Ok(owner_of(&value, cluster).into_iter().collect());
    }
    let hostnames = rules::rules(&spec)
        .into_iter()
        .flat_map(rules::hostnames)
        .collect::<Vec<_>>();
    Ok(exposures
        .iter()
        .filter(|exposure| answers(exposure, &hostnames, &rules::binds(&spec), entry_points))
        .map(|exposure| of(exposure))
        .collect())
}

/// The Exposures a changed TCP route concerns. `Err` when the route does not
/// read as JSON. A TCP route without entry points binds all of them, and
/// concerns every Exposure with a TCP route inside.
pub fn tcp_affected(
    route: &DynamicObject,
    cluster: &str,
    routes: &RoutesConfig,
    exposures: &[&Exposure],
) -> Result<Vec<Affected>, serde_json::Error> {
    let value = serde_json::to_value(route)?;
    if plan::is_ours(&value) {
        return Ok(owner_of(&value, cluster).into_iter().collect());
    }
    let spec = value.get("spec").cloned().unwrap_or_default();
    let ports = match rules::binds(&spec) {
        rules::Binds::All => None,
        rules::Binds::Only(entry_points) => Some(
            entry_points
                .iter()
                .flat_map(|entry_point| routes.tcp_ports(Scope::Internal, entry_point))
                .map(i32::from)
                .collect::<Vec<_>>(),
        ),
    };
    let concerns = |port: i32| ports.as_ref().is_none_or(|ports| ports.contains(&port));
    Ok(exposures
        .iter()
        .filter(|exposure| tcp_ports(exposure).iter().any(|port| concerns(*port)))
        .map(|exposure| of(exposure))
        .collect())
}

/// The Exposure an object of HOMIE was made for, when it is of this cluster.
pub fn owner_of(object: &Value, cluster: &str) -> Option<Affected> {
    let owner = object
        .pointer("/metadata/annotations")
        .and_then(|annotations| annotations.get(ANNOTATION_OWNER))
        .and_then(Value::as_str);
    owner.and_then(|owner| owned(owner, cluster))
}

/// The Exposure an owner identity names, when it is of this cluster.
fn owned(identity: &str, cluster: &str) -> Option<Affected> {
    let mut parts = identity.split('/');
    match (
        parts.next(),
        parts.next(),
        parts.next(),
        parts.next(),
        parts.next(),
    ) {
        (Some(head), Some(namespace), Some(name), Some(uid), None)
            if head == cluster && !uid.is_empty() =>
        {
            Some(Affected {
                namespace: namespace.to_owned(),
                name: name.to_owned(),
            })
        }
        _ => None,
    }
}

fn of(exposure: &Exposure) -> Affected {
    Affected {
        namespace: exposure.namespace().unwrap_or_default(),
        name: exposure.name_any(),
    }
}

/// Whether a foreign route answers a hostname of an enabled publication.
fn answers(
    exposure: &Exposure,
    hostnames: &[String],
    binds: &rules::Binds<'_>,
    entry_points: &EntryPoints,
) -> bool {
    [Scope::Internal, Scope::External].into_iter().any(|scope| {
        let publication = conflicts::publication(exposure, scope);
        publication.is_some_and(|publication| {
            let binds_scope = match binds {
                rules::Binds::All => true,
                rules::Binds::Only(only) => only.contains(&entry_points.get(scope)),
            };
            binds_scope
                && publication
                    .hostnames
                    .iter()
                    .any(|hostname| hostnames.iter().any(|name| name == hostname.as_str()))
        })
    })
}

/// The TCP ports an Exposure publishes inside.
fn tcp_ports(exposure: &Exposure) -> Vec<i32> {
    exposure
        .spec
        .routes
        .iter()
        .flatten()
        .filter(|route| exposure.spec.internal.enabled && route.protocol == Protocol::Tcp)
        .map(|route| route.port)
        .collect()
}
