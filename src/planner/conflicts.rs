//! Hostnames that another Exposure publishes in the same scope. Pure.
//!
//! Two Exposures that name the same hostname cannot both have it. The older
//! Exposure keeps the name; the other one skips it, and both show it. A
//! hostname in both scopes of one Exposure is no conflict: it resolves
//! inside to one address and outside to another.

use k8s_openapi::apimachinery::pkg::apis::meta::v1::Time;
use kube::{Resource, ResourceExt};

use crate::api::Exposure;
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
