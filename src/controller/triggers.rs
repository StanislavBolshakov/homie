//! Which Exposures a changed route concerns. Pure.
//!
//! A route of HOMIE concerns its Exposure. A route of someone else concerns
//! every Exposure whose hostnames it answers: one of them may be published
//! now, or may have been taken.

use kube::ResourceExt;
use kube::core::DynamicObject;

use crate::api::Exposure;
use crate::config::EntryPoints;
use crate::model::Scope;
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

/// The Exposures a changed route concerns. `Err` when the route does not
/// read as JSON.
pub fn affected(
    route: &DynamicObject,
    cluster: &str,
    entry_points: &EntryPoints,
    exposures: &[&Exposure],
) -> Result<Vec<Affected>, serde_json::Error> {
    let value = serde_json::to_value(route)?;
    let spec = value.get("spec").cloned().unwrap_or_default();
    if plan::is_ours(&value) {
        let owner = value
            .pointer("/metadata/annotations")
            .and_then(|annotations| annotations.get(ANNOTATION_OWNER))
            .and_then(serde_json::Value::as_str);
        return Ok(owner
            .and_then(|owner| owned(owner, cluster))
            .into_iter()
            .collect());
    }
    let hostnames = rules::rules(&spec)
        .into_iter()
        .flat_map(rules::hostnames)
        .collect::<Vec<_>>();
    Ok(exposures
        .iter()
        .filter(|exposure| answers(exposure, &hostnames, &rules::binds(&spec), entry_points))
        .map(|exposure| Affected {
            namespace: exposure.namespace().unwrap_or_default(),
            name: exposure.name_any(),
        })
        .collect())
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

/// Whether a foreign route answers a hostname of an enabled publication.
fn answers(
    exposure: &Exposure,
    hostnames: &[String],
    binds: &rules::Binds<'_>,
    entry_points: &EntryPoints,
) -> bool {
    [Scope::Internal, Scope::External].into_iter().any(|scope| {
        let publication = crate::planner::conflicts::publication(exposure, scope);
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
