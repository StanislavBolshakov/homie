//! Step 1 of a pass: the Exposure is being deleted. The routes go, all of
//! them, then the records, then the finalizer. One that cannot go keeps the
//! finalizer and the object, and the status says which part and why. A route
//! of that name that is not ours is left alone: it was never HOMIE's to
//! remove, and the deletion goes on.

use kube::core::ApiResource;
use kube::{Api, ResourceExt};

use crate::api::{Exposure, PartState, conditions, conditions::reason, to_model};
use crate::controller::context::Context;
use crate::controller::reconcile::{Again, ReconcileError, announce, delay, published_of};
use crate::controller::{dns, events, finalizer, multi, routes, status};
use crate::model::{Owner, Scope};
use crate::providers::{Dns, ProviderError};
use crate::renderer::traefik;

/// The routes go, all of them, then the records, then the finalizer.
pub(crate) async fn pass(
    exposure: &Exposure,
    ctx: &Context,
    api: &Api<Exposure>,
    namespace: &str,
    name: &str,
) -> Result<Again, ReconcileError> {
    let owner = Owner {
        cluster: ctx.config.cluster_id.clone(),
        namespace: namespace.to_owned(),
        name: name.to_owned(),
        uid: exposure.uid().unwrap_or_default(),
    };
    let published = published_of(exposure);
    dns::say_unparsable(&published);
    let mut parts = conditions::Parts::nothing_requested();
    let mut stuck = false;
    let mut left = Vec::new();
    for scope in [Scope::Internal, Scope::External] {
        let object = traefik::object_name(name, scope);
        let part = route_part(&mut parts, scope);
        stuck |= take(ctx, &ctx.routes, &owner, &object, part, &mut left).await;
    }
    // Several routes: the object of every route goes, by its name. A spec
    // that does not read names none: the caches say what is there.
    let listed = to_model(exposure, &ctx.config.cluster_id)
        .map(|model| model.target.routes().to_vec())
        .unwrap_or_default();
    for route in &listed {
        for scope in [Scope::Internal, Scope::External] {
            let object = traefik::route_object_name(name, &route.name, scope);
            let part = route_part(&mut parts, scope);
            stuck |= take(
                ctx,
                multi::resource(ctx, route.protocol),
                &owner,
                &object,
                part,
                &mut left,
            )
            .await;
        }
    }
    // And so does whatever of the Exposure the caches hold that no spec names.
    if let Some((state, _)) = multi::sweep(ctx, &owner, &[]).await.failure {
        tracing::error!(
            reason = state.reason(),
            "{}; the finalizer stays",
            state.message()
        );
        parts.internal_route = state;
        stuck = true;
    }
    // The records go after the routes: a name must stop being routed before
    // it stops resolving. A provider that is off is not asked.
    if !stuck {
        let names = dns::recorded(exposure, &ctx.config.cluster_id);
        if let dns::Withdrawn::Stuck { provider, error } = dns::withdraw(ctx, &owner, &names).await
        {
            tracing::error!(
                provider = provider.name(),
                %error,
                "the records could not be removed; the finalizer stays"
            );
            *records_part(&mut parts, &provider) = not_removed("the records", &error);
            stuck = true;
        }
    }
    if stuck {
        let (status, _) = status::write(
            ctx,
            exposure,
            &parts,
            published,
            status::routes_of(exposure),
        )
        .await?;
        announce(ctx, exposure, &status).await;
        let failures = ctx.failed(&format!("{namespace}/{name}"));
        return Ok(Again {
            after: Some(delay(failures)),
            retry: true,
        });
    }
    // The cleanup is over when the object can go: the event comes after the
    // removal.
    finalizer::remove(api, exposure).await?;
    ctx.events
        .normal(
            exposure,
            events::UNPUBLISHED,
            "the routes and the records are gone",
        )
        .await;
    for message in left {
        ctx.events
            .warning(exposure, reason::OBJECT_NAME_CONFLICT, message)
            .await;
    }
    ctx.forget(namespace, name);
    Ok(Again {
        after: None,
        retry: false,
    })
}

/// Removes one object and says whether its failure keeps the finalizer. A
/// route of somebody else is left alone, and said in an event.
async fn take(
    ctx: &Context,
    resource: &ApiResource,
    owner: &Owner,
    object: &str,
    part: &mut PartState,
    left: &mut Vec<String>,
) -> bool {
    match routes::withdraw_named(ctx, resource, owner, object).await {
        Ok(_) => false,
        Err(error) if routes::not_ours(&error) => {
            tracing::warn!(route = object, "{}", error.message());
            left.push(error.message());
            false
        }
        Err(error) => {
            tracing::error!(
                route = object,
                %error,
                "the route could not be removed; the finalizer stays"
            );
            *part = not_removed("the route", &error);
            true
        }
    }
}

/// The condition of a part whose route or records could not be removed.
fn not_removed(what: &str, error: &ProviderError) -> PartState {
    PartState::failed(
        error.reason(),
        format!("{what} could not be removed: {}", error.message()),
    )
}

/// The part of the route of one publication.
fn route_part(parts: &mut conditions::Parts, scope: Scope) -> &mut PartState {
    match scope {
        Scope::Internal => &mut parts.internal_route,
        Scope::External => &mut parts.external_route,
    }
}

/// The part of the records of one DNS provider.
fn records_part<'a>(parts: &'a mut conditions::Parts, provider: &Dns) -> &'a mut PartState {
    match provider {
        Dns::CoreDns(_) => &mut parts.coredns,
        Dns::MikroTik(_) => &mut parts.mikrotik,
    }
}
