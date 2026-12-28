//! The requests for one route: apply, read, delete.
//!
//! Apply is server-side apply with the field manager `homie`, forced. An
//! identical object changes nothing in the API server. Nothing is ever sent
//! to an object that is not ours.

use kube::api::{Api, DeleteParams, Patch, PatchParams, Preconditions};
use kube::core::{ApiResource, DynamicObject, GroupVersionKind};
use kube::{Client, Error};
use serde_json::Value;

use super::plan;
use super::reconcile::Removed;
use crate::model::Owner;
use crate::providers::ProviderError;
use crate::providers::from_kube;
use crate::renderer::traefik;

/// The HTTPS routes as the API server knows them: `ingressroutes.traefik.io`.
pub fn api_resource() -> ApiResource {
    from_gvk(traefik::KIND, traefik::PLURAL)
}

/// The TCP routes as the API server knows them: `ingressroutetcps.traefik.io`.
pub fn tcp_api_resource() -> ApiResource {
    from_gvk(traefik::TCP_KIND, traefik::TCP_PLURAL)
}

fn from_gvk(kind: &str, plural: &str) -> ApiResource {
    let (group, version) = traefik::API_VERSION
        .split_once('/')
        .expect("api version is group/version");
    ApiResource::from_gvk_with_plural(
        &GroupVersionKind {
            group: group.to_owned(),
            version: version.to_owned(),
            kind: kind.to_owned(),
        },
        plural,
    )
}

/// The name of the field manager of HOMIE.
pub const MANAGER: &str = "homie";

/// The parameters of every apply: the manager of HOMIE, and forced.
pub fn patch_params() -> PatchParams {
    PatchParams::apply(MANAGER).force()
}

/// Applies `desired`. The object is the rendered one, nothing read from the
/// cluster is mixed into it.
pub async fn apply(
    client: &Client,
    resource: &ApiResource,
    namespace: &str,
    desired: &Value,
) -> Result<(), ProviderError> {
    let Some(name) = desired.pointer("/metadata/name").and_then(Value::as_str) else {
        return Err(ProviderError::permanent(
            "Failed",
            "the rendered route has no name",
        ));
    };
    let api = Api::<DynamicObject>::namespaced_with(client.clone(), namespace, resource);
    api.patch(name, &patch_params(), &Patch::Apply(desired))
        .await
        .map_err(from_kube)?;
    Ok(())
}

/// Reads the live object. `None` when there is none.
pub async fn get(
    client: &Client,
    resource: &ApiResource,
    namespace: &str,
    name: &str,
) -> Result<Option<Value>, ProviderError> {
    let api = Api::<DynamicObject>::namespaced_with(client.clone(), namespace, resource);
    match api.get_opt(name).await.map_err(from_kube)? {
        None => Ok(None),
        Some(live) => serde_json::to_value(&live)
            .map(Some)
            .map_err(|error| ProviderError::Retryable(error.to_string())),
    }
}

/// Deletes the object by name, only when it is the owner's: it carries the
/// label of HOMIE, and its annotation names the same Exposure. An object of
/// that name that is somebody else's, HOMIE's or not, is an error: it is left
/// alone. Says whether there was one to delete. The delete names the object
/// that was read: a route that went away while it was read is as good as
/// removed, and one that changed is read again by the next pass.
pub async fn delete_if_ours(
    client: &Client,
    resource: &ApiResource,
    namespace: &str,
    name: &str,
    owner: &Owner,
) -> Result<Removed, ProviderError> {
    let Some(live) = get(client, resource, namespace, name).await? else {
        return Ok(Removed::Absent);
    };
    if !plan::owned_by(&live, owner) {
        return Err(ProviderError::permanent(
            "ObjectNameConflict",
            format!(
                "the route {namespace}/{name} was not made for this Exposure: it is left alone"
            ),
        ));
    }
    let api = Api::<DynamicObject>::namespaced_with(client.clone(), namespace, resource);
    let params = DeleteParams {
        preconditions: Some(Preconditions {
            uid: live
                .pointer("/metadata/uid")
                .and_then(Value::as_str)
                .map(str::to_owned),
            resource_version: None,
        }),
        ..DeleteParams::default()
    };
    match api.delete(name, &params).await {
        Ok(_) => Ok(Removed::Deleted),
        // Gone since it was read: what was asked for came true.
        Err(Error::Api(status)) if status.is_not_found() => Ok(Removed::Absent),
        // Changed since it was read, and the precondition held the delete
        // back: the next pass reads it again.
        Err(Error::Api(status)) if status.code == 409 => Err(ProviderError::Retryable(format!(
            "the route {namespace}/{name} changed while it was deleted: {status:?}"
        ))),
        Err(error) => Err(from_kube(error)),
    }
}
