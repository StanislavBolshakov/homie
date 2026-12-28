//! The route of one publication: observed, planned, applied.
//!
//! The live object is read from the API server: one `GET` per route and per
//! reconciliation. Nothing is applied over an object that is not the
//! Exposure's own.

use kube::Client;
use kube::core::ApiResource;
use serde_json::Value;

use super::plan::Change;
use super::{kube as requests, plan};
use crate::config::RoutesConfig;
use crate::model::{ExposureModel, Owner, Protocol, Publication, Route, Scope};
use crate::providers::ProviderError;
use crate::renderer::traefik;

/// Makes the route of one publication what the spec says: the one Service of
/// the Exposure, over HTTPS. The publication is the one to publish: its
/// hostnames are the ones nobody else claims.
pub async fn reconcile(
    client: &Client,
    resource: &ApiResource,
    model: &ExposureModel,
    publication: &Publication,
    routes: &RoutesConfig,
) -> Result<Change, ProviderError> {
    let desired = rendered(traefik::render_route(model, publication, routes))?;
    apply_planned(client, resource, &model.owner.namespace, &desired).await
}

/// Makes one route of `spec.routes` what the spec says, on the entry point
/// the site names for its port: an `IngressRoute` over HTTPS, an
/// `IngressRouteTCP` over TCP.
pub async fn reconcile_route(
    client: &Client,
    model: &ExposureModel,
    publication: &Publication,
    route: &Route,
    entry_point: &str,
    routes: &RoutesConfig,
) -> Result<Change, ProviderError> {
    let namespace = &model.owner.namespace;
    match route.protocol {
        Protocol::Https => {
            let desired = rendered(traefik::render_https_route(
                model,
                route,
                publication,
                entry_point,
                routes,
            ))?;
            apply_planned(client, &requests::api_resource(), namespace, &desired).await
        }
        Protocol::Tcp => {
            let desired = rendered(traefik::render_tcp(
                model,
                route,
                publication.scope,
                entry_point,
            ))?;
            apply_planned(client, &requests::tcp_api_resource(), namespace, &desired).await
        }
    }
}

/// Reads the live object of the rendered one, plans, and applies what differs.
async fn apply_planned(
    client: &Client,
    resource: &ApiResource,
    namespace: &str,
    desired: &Value,
) -> Result<Change, ProviderError> {
    let name = desired
        .pointer("/metadata/name")
        .and_then(Value::as_str)
        .unwrap_or_default();
    match plan::plan(
        desired,
        requests::get(client, resource, namespace, name)
            .await?
            .as_ref(),
    ) {
        Change::InSync => Ok(Change::InSync),
        Change::Foreign => Err(ProviderError::permanent(
            "ObjectNameConflict",
            format!(
                "the route {namespace}/{name} was not made for this Exposure: it is left alone"
            ),
        )),
        change => {
            requests::apply(client, resource, namespace, desired).await?;
            Ok(change)
        }
    }
}

fn rendered<T: serde::Serialize>(object: T) -> Result<Value, ProviderError> {
    serde_json::to_value(object).map_err(|error| ProviderError::Retryable(error.to_string()))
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
    remove_named(
        client,
        resource,
        owner,
        &traefik::object_name(&owner.name, scope),
    )
    .await
}

/// Removes the object of one name, when it is the owner's: the route of a
/// route that is gone from the spec, or one that no longer has an entry point.
pub async fn remove_named(
    client: &Client,
    resource: &ApiResource,
    owner: &Owner,
    name: &str,
) -> Result<Removed, ProviderError> {
    requests::delete_if_ours(client, resource, &owner.namespace, name, owner).await
}
