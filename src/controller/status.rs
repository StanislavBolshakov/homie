//! Step 7: the status is written, and only when it changed. It comes back as
//! it was computed, for the events that follow a change.

use std::time::{SystemTime, UNIX_EPOCH};

use k8s_openapi::apimachinery::pkg::apis::meta::v1::Time;
use kube::Resource;
use kube::ResourceExt;
use kube::api::{Patch, PatchParams};

use crate::api::{Exposure, ExposureStatus, PublishedName, RouteStatus, conditions};
use crate::controller::context::Context;

/// The status as this pass computed it.
pub fn computed(
    exposure: &Exposure,
    parts: &conditions::Parts,
    published: Vec<PublishedName>,
    routes: Vec<RouteStatus>,
) -> ExposureStatus {
    conditions::status(
        exposure.meta().generation.unwrap_or_default(),
        parts,
        published,
        routes,
        exposure.status.as_ref(),
        now(),
    )
}

/// The time of the system clock: seconds since the epoch, in UTC. It is the
/// time the conditions of the status carry.
pub fn now() -> Time {
    let seconds = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |since| since.as_secs() as i64);
    Time(
        k8s_openapi::jiff::Timestamp::from_second(seconds)
            .expect("the time of the system clock is a timestamp"),
    )
}

/// The status of the pass, and whether it was patched: it is, when it
/// differs from the one on the object.
pub async fn write(
    ctx: &Context,
    exposure: &Exposure,
    parts: &conditions::Parts,
    published: Vec<PublishedName>,
    routes: Vec<RouteStatus>,
) -> Result<(ExposureStatus, bool), kube::Error> {
    let status = computed(exposure, parts, published, routes);
    if conditions::unchanged(&status, exposure.status.as_ref()) {
        return Ok((status, false));
    }
    ctx.exposure_api(&exposure.namespace().unwrap_or_default())
        .patch_status(
            exposure.name_any().as_str(),
            &PatchParams::default(),
            &Patch::Merge(patch_of(&status)),
        )
        .await?;
    Ok((status, true))
}

/// What goes into the merge patch. Every list is named, an empty one too: a
/// merge patch leaves what it does not name, and the serialization of the
/// status leaves an empty `published` out.
fn patch_of(status: &ExposureStatus) -> serde_json::Value {
    serde_json::json!({
        "status": {
            "observedGeneration": status.observed_generation,
            "internal": status.internal,
            "external": status.external,
            "published": status.published,
            "routes": status.routes,
            "conditions": status.conditions,
        }
    })
}

/// The lines of the routes as the status holds them.
pub fn routes_of(exposure: &Exposure) -> Vec<RouteStatus> {
    exposure
        .status
        .as_ref()
        .map_or_else(Vec::new, |status| status.routes.clone())
}
