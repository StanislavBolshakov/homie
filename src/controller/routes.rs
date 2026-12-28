//! Step 4 for the routes: the conflicts, then one route per publication.
//!
//! A hostname is skipped when someone older publishes it: another Exposure,
//! or a route that is not ours. When every hostname is skipped, nothing is
//! published and a route that was there is removed.
//!
//! An Exposure that names an address has no route to make. The step is the
//! same without the route: a route that was there goes, and the hostnames
//! nobody older claims are the ones whose records are written.

use std::sync::Arc;

use kube::core::ApiResource;

use crate::api::Exposure;
use crate::api::PartState;
use crate::api::conditions::reason;
use crate::controller::context::{self, Context};
use crate::model::{ExposureModel, Hostname, Owner, Publication, Scope};
use crate::observability::metrics::{self, Ended, Operation, Provider};
use crate::planner::conflicts as neighbours;
use crate::providers::ProviderError;
use crate::providers::route::{self, Removed, conflicts, plan::Change};
use crate::renderer::traefik;

/// What the route part says of an Exposure that names an address.
pub const NO_ROUTE: &str =
    "the Exposure names an address: there is no route to make, and nothing is checked";

/// What became of the route of one publication.
#[derive(Debug)]
pub enum Outcome {
    /// The spec does not ask for it. A route that was there is removed.
    Disabled,
    /// The route object is as desired. The active check says the rest.
    Applied {
        /// The hostnames the route publishes: those of the spec that nobody
        /// older claims.
        hostnames: Vec<Hostname>,
        /// Whether the pass had to write the route. A write is what the
        /// drift counts.
        changed: bool,
    },
    /// The route is as desired for these hostnames, and for them only: the
    /// others are claimed by someone older. The condition says the conflict,
    /// and the records follow the hostnames that are published: without
    /// them the route is there, under a name that does not resolve.
    Partly {
        /// The hostnames the route publishes: those that nobody older claims.
        hostnames: Vec<Hostname>,
        /// Whether the pass had to write the route. A write is what the
        /// drift counts.
        changed: bool,
        /// The message of the conflict, for the condition of the route.
        message: String,
    },
    /// Settled here, without the active check: a conflict, or a failure.
    /// `state` is the condition the route part shows, `retry` whether the
    /// next pass may mend it.
    Settled { state: PartState, retry: bool },
}

impl Outcome {
    fn settled(error: &ProviderError) -> Self {
        Self::Settled {
            state: PartState::failed(error.reason(), error.message()),
            retry: error.is_retryable(),
        }
    }

    fn conflict(message: String) -> Self {
        Self::Settled {
            state: PartState::failed(reason::HOSTNAME_CONFLICT, message),
            retry: false,
        }
    }
}

/// Makes the route of one publication what the spec says.
pub async fn publish(
    ctx: &Context,
    exposure: &Exposure,
    model: &ExposureModel,
    scope: Scope,
) -> Outcome {
    let Some(publication) = model.publication(scope) else {
        return match withdraw(ctx, &model.owner, scope).await {
            Ok(_) => Outcome::Disabled,
            Err(error) => Outcome::settled(&error),
        };
    };
    if scope == Scope::External {
        return match withdraw(ctx, &model.owner, scope).await {
            Ok(_) => Outcome::Settled {
                state: PartState::failed(
                    reason::EXTERNAL_UNAVAILABLE,
                    "external.enabled needs a public DNS provider, and none is configured: no route is published",
                ),
                retry: false,
            },
            Err(error) => Outcome::settled(&error),
        };
    }
    let skipped = claimed(ctx, exposure, publication, scope);
    let names = skipped
        .iter()
        .map(|hostname| hostname.as_str())
        .collect::<Vec<_>>()
        .join(", ");
    if skipped.len() == publication.hostnames.len() {
        return match withdraw(ctx, &model.owner, scope).await {
            Ok(_) => Outcome::conflict(format!(
                "every hostname is claimed elsewhere: {names}; nothing is published"
            )),
            Err(error) => Outcome::settled(&error),
        };
    }
    let free = Publication {
        scope,
        hostnames: publication
            .hostnames
            .iter()
            .filter(|hostname| !skipped.contains(hostname))
            .cloned()
            .collect(),
    };
    let work = route::reconcile(&ctx.client, &ctx.routes, model, &free, &ctx.config.routes);
    let outcome = metrics::timed(Provider::Traefik, Operation::Route, work, Ended::of_route).await;
    let changed = |change: &Change| !matches!(change, Change::InSync);
    match outcome {
        Ok(change) if !skipped.is_empty() => Outcome::Partly {
            hostnames: free.hostnames,
            changed: changed(&change),
            message: format!("{names} are claimed elsewhere; the other hostnames are published"),
        },
        Ok(change) => Outcome::Applied {
            hostnames: free.hostnames,
            changed: changed(&change),
        },
        Err(error) => Outcome::settled(&error),
    }
}

/// The internal publication of an Exposure that names an address: no route
/// to make. A route that was there goes: the Exposure named a Service
/// before. The outcome is the one the records follow: the hostnames nobody
/// older claims, or the conflict.
pub async fn records_only(
    ctx: &Context,
    exposure: &Exposure,
    model: &ExposureModel,
    publication: &Publication,
) -> Outcome {
    let removed = match withdraw(ctx, &model.owner, Scope::Internal).await {
        Ok(removed) => removed,
        Err(error) => return Outcome::settled(&error),
    };
    let skipped = claimed(ctx, exposure, publication, Scope::Internal);
    let names = skipped
        .iter()
        .map(|hostname| hostname.as_str())
        .collect::<Vec<_>>()
        .join(", ");
    if skipped.len() == publication.hostnames.len() {
        return Outcome::conflict(format!(
            "every hostname is claimed elsewhere: {names}; nothing is published"
        ));
    }
    let hostnames = publication
        .hostnames
        .iter()
        .filter(|hostname| !skipped.contains(hostname))
        .cloned()
        .collect();
    // The removal of a route is a write, like its apply.
    let changed = matches!(removed, Removed::Deleted);
    if skipped.is_empty() {
        Outcome::Applied { hostnames, changed }
    } else {
        Outcome::Partly {
            hostnames,
            changed,
            message: format!("{names} are claimed elsewhere; the other hostnames are published"),
        }
    }
}

/// Removes the route of one publication, when it is ours. Says whether there
/// was one: a publication that is off has its route looked for on every
/// pass, and most passes find nothing.
pub async fn withdraw(
    ctx: &Context,
    owner: &Owner,
    scope: Scope,
) -> Result<Removed, ProviderError> {
    withdraw_named(
        ctx,
        &ctx.routes,
        owner,
        &traefik::object_name(&owner.name, scope),
    )
    .await
}

/// Removes the object of one name on one kind of route, when it is the
/// Exposure's own.
pub async fn withdraw_named(
    ctx: &Context,
    resource: &ApiResource,
    owner: &Owner,
    name: &str,
) -> Result<Removed, ProviderError> {
    let work = route::remove_named(&ctx.client, resource, owner, name);
    metrics::timed(
        Provider::Traefik,
        Operation::RouteRemoval,
        work,
        |outcome: &Result<Removed, ProviderError>| Ended::of_removal(outcome.as_ref().copied()),
    )
    .await
}

/// Whether an error of a removal says that the object at the name is not
/// ours. It is left alone: it was never HOMIE's to remove.
pub fn not_ours(error: &ProviderError) -> bool {
    matches!(
        error,
        ProviderError::Permanent {
            reason: reason::OBJECT_NAME_CONFLICT,
            ..
        }
    )
}

/// The hostnames of the publication that someone older publishes.
pub fn claimed(
    ctx: &Context,
    exposure: &Exposure,
    publication: &Publication,
    scope: Scope,
) -> Vec<Hostname> {
    let known = ctx.exposures.state();
    let others = known.iter().map(Arc::as_ref).collect::<Vec<_>>();
    let mut taken = neighbours::claimed_by_neighbours(
        &publication.hostnames,
        scope,
        &neighbours::seniority(exposure),
        &others,
    )
    .into_iter()
    .map(|hostname| hostname.as_str().to_owned())
    .collect::<Vec<_>>();
    taken.extend(
        conflicts::claimed_by_foreign(
            &publication.hostnames,
            ctx.config.routes.entry_points.get(scope),
            &context::cached_routes(ctx),
        )
        .into_iter()
        .map(|hostname| hostname.as_str().to_owned()),
    );
    publication
        .hostnames
        .iter()
        .filter(|hostname| taken.contains(&hostname.as_str().to_owned()))
        .cloned()
        .collect()
}
