//! The route of one publication: observed, planned, applied.
//!
//! The live object is read from the API server: one `GET` per publication and
//! per reconciliation. Nothing is applied over an object that is not ours.

use kube::Client;
use kube::core::ApiResource;

use super::plan::Change;
use super::{kube as requests, plan};
use crate::config::RoutesConfig;
use crate::model::{ExposureModel, Owner, Publication, Scope};
use crate::providers::ProviderError;
use crate::renderer::traefik;

/// Makes the route of one publication what the spec says. The publication
/// is the one to publish: its hostnames are the ones nobody else claims.
pub async fn reconcile(
    client: &Client,
    resource: &ApiResource,
    model: &ExposureModel,
    publication: &Publication,
    routes: &RoutesConfig,
) -> Result<Change, ProviderError> {
    let desired = serde_json::to_value(traefik::render_route(model, publication, routes))
        .map_err(|error| ProviderError::Retryable(error.to_string()))?;
    let namespace = &model.owner.namespace;
    let name = traefik::object_name(&model.owner.name, publication.scope);
    match plan::plan(
        &desired,
        requests::get(client, resource, namespace, &name)
            .await?
            .as_ref(),
    ) {
        Change::InSync => Ok(Change::InSync),
        Change::Foreign => Err(ProviderError::permanent(
            "ObjectNameConflict",
            format!("the route {namespace}/{name} was not made by homie: it is left alone"),
        )),
        change => {
            requests::apply(client, resource, namespace, &desired).await?;
            Ok(change)
        }
    }
}

/// What a removal found.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Removed {
    /// The route was there, and is gone.
    Deleted,
    /// There was no route to remove, or it was gone before the delete.
    Absent,
}

/// Removes the route of one publication: the publication was turned off, all
/// its hostnames are claimed elsewhere, or the Exposure is being deleted.
pub async fn remove(
    client: &Client,
    resource: &ApiResource,
    owner: &Owner,
    scope: Scope,
) -> Result<Removed, ProviderError> {
    requests::delete_if_ours(
        client,
        resource,
        &owner.namespace,
        &traefik::object_name(&owner.name, scope),
    )
    .await
}
