//! Step 1 of a pass: the Exposure is being deleted. The routes go, both of
//! them, then the records, then the finalizer. One that cannot go keeps the
//! finalizer and the object, and the status says which part and why. A route
//! of that name that is not ours is left alone: it was never HOMIE's to
//! remove, and the deletion goes on.

use kube::{Api, ResourceExt};

use crate::api::{Exposure, PartState, conditions, conditions::reason};
use crate::controller::context::Context;
use crate::controller::reconcile::{Again, ReconcileError, announce, delay, published_of};
use crate::controller::{dns, events, finalizer, routes, status};
use crate::model::{Owner, Scope};
use crate::providers::{Dns, ProviderError};

/// The routes go, both of them, then the records, then the finalizer.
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
        match routes::withdraw(ctx, &owner, scope).await {
            Ok(_) => {}
            Err(error) if routes::not_ours(&error) => {
                tracing::warn!(route = scope.as_str(), "{}", error.message());
                left.push(error.message());
            }
            Err(error) => {
                tracing::error!(
                    route = scope.as_str(),
                    %error,
                    "the route could not be removed; the finalizer stays"
                );
                *route_part(&mut parts, scope) = not_removed("the route", &error);
                stuck = true;
            }
        }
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
        let (status, _) = status::write(ctx, exposure, &parts, published).await?;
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
