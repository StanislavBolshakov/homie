//! The finalizer: what keeps an Exposure until its routes are gone.

use kube::ResourceExt;
use kube::api::{Api, Patch, PatchParams};
use serde_json::json;

use crate::api::Exposure;

/// The finalizer of HOMIE.
pub const FINALIZER: &str = "homie.twistedminds.ru/finalizer";

/// Whether the object carries the finalizer.
pub fn present(exposure: &Exposure) -> bool {
    exposure
        .finalizers()
        .iter()
        .any(|finalizer| finalizer.as_str() == FINALIZER)
}

/// Adds the finalizer when the object lacks it, next to the ones it already
/// carries: a merge patch replaces the whole list, and the finalizers of
/// another controller are not HOMIE's to drop.
pub async fn ensure(api: &Api<Exposure>, exposure: &Exposure) -> Result<(), kube::Error> {
    if present(exposure) {
        return Ok(());
    }
    let mut finalizers = exposure
        .finalizers()
        .iter()
        .filter(|finalizer| finalizer.as_str() != FINALIZER)
        .cloned()
        .collect::<Vec<_>>();
    finalizers.push(FINALIZER.to_owned());
    api.patch(
        exposure.name_any().as_str(),
        &PatchParams::default(),
        &Patch::Merge(json!({ "metadata": { "finalizers": finalizers } })),
    )
    .await
    .map(|_| ())
}

/// Removes the finalizer, and only that one: the others, if any, stay.
pub async fn remove(api: &Api<Exposure>, exposure: &Exposure) -> Result<(), kube::Error> {
    let others = exposure
        .finalizers()
        .iter()
        .filter(|finalizer| finalizer.as_str() != FINALIZER)
        .cloned()
        .collect::<Vec<_>>();
    api.patch(
        exposure.name_any().as_str(),
        &PatchParams::default(),
        &Patch::Merge(json!({ "metadata": { "finalizers": others } })),
    )
    .await
    .map(|_| ())
}
