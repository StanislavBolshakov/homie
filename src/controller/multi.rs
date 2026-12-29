//! Step 4 for an Exposure with several routes.
//!
//! The internal publication of `spec.routes` is made route by route. Each
//! route has its own object, its own entry point, its own Service and its
//! own fate: a route that cannot be made says so, and the others are
//! published. A route is in place when its object is as desired, and the
//! names resolve while one is. The active check of each one is in
//! [`super::multi_check`].
//!
//! The external publication is that of any Exposure: no route while no public
//! DNS provider is configured.
//!
//! What no spec names any more goes ([`sweep`], for every Exposure): the
//! objects of an Exposure, of either kind, that its spec does not name. A
//! route taken out of the spec, an Exposure that went from routes to
//! `serviceRef` or back: the objects of before are found in the caches and
//! removed.

use std::sync::Arc;

use kube::core::ApiResource;
use serde_json::Value;

use crate::api::{
    Exposure, PartState,
    conditions::{Parts, reason},
};
use crate::controller::context::{self, Context};
use crate::controller::routes;
use crate::controller::{dns, service};
use crate::model::{ExposureModel, Hostname, Owner, Protocol, Publication, Route, Scope, Target};
use crate::observability::metrics::{self, Ended, Operation, Provider};
use crate::planner::conflicts as neighbours;
use crate::providers::ProviderError;
use crate::providers::route::{self, Removed, conflicts, plan, plan::Change};
use crate::renderer::traefik;

/// What became of one route of the spec.
#[derive(Debug)]
pub struct Listed {
    /// The route.
    pub route: Route,
    /// What says of it: the condition of the route, and its line in the status.
    pub state: PartState,
    /// Its object is as desired. The active check says the rest.
    pub in_place: bool,
}

/// What the internal publication of several routes came to.
#[derive(Debug)]
pub struct Published {
    /// The hostnames the routes publish: those of the spec that nobody older
    /// claims.
    pub hostnames: Vec<Hostname>,
    /// The hostnames of the spec that someone older claims, when some are
    /// and not all: the message of the conflict, for every route in place.
    pub claimed: Option<String>,
    /// A failure that the next pass may mend.
    pub retry: bool,
    /// A pass had to write a route object, or to remove one. A write is what
    /// the drift counts.
    pub changed: bool,
    /// The routes, in the order of the spec.
    pub routes: Vec<Listed>,
    /// Why an object no route names any more could not be removed. `None`
    /// when none is left.
    pub leftover: Option<PartState>,
}

impl Published {
    /// A route object is in place: the names resolve to it.
    pub fn in_place(&self) -> bool {
        self.routes.iter().any(|listed| listed.in_place)
    }
}

/// What the records follow, from what became of the routes. A route object in
/// place: the hostnames it publishes. None, and a failure the next pass may
/// mend: the records stay. None, and nothing to mend: every record goes.
pub fn names(published: &Published) -> dns::Names {
    if published.in_place() {
        dns::Names::Follows(published.hostnames.clone())
    } else if published.retry {
        dns::Names::Held
    } else {
        dns::Names::Gone
    }
}

/// The kind of object a route is made into.
pub fn resource(ctx: &Context, protocol: Protocol) -> &ApiResource {
    match protocol {
        Protocol::Https => &ctx.routes,
        Protocol::Tcp => &ctx.tcp_routes,
    }
}

/// Makes the internal publication what the spec says, route by route. The
/// hostnames nobody older claims are the ones every route publishes; when
/// every hostname is claimed, no route is made and the objects go; when
/// some are, the conflict is said beside the routes ([`super::multi_check`]).
pub async fn publish(
    ctx: &Context,
    exposure: &Exposure,
    model: &ExposureModel,
    publication: &Publication,
    routes: &[Route],
) -> Published {
    let owner = &model.owner;
    let skipped = routes::claimed(ctx, exposure, publication, Scope::Internal);
    let taken = skipped
        .iter()
        .map(|hostname| hostname.as_str())
        .collect::<Vec<_>>()
        .join(", ");
    if skipped.len() == publication.hostnames.len() {
        let message = format!("every hostname is claimed elsewhere: {taken}; nothing is published");
        let mut published = Published {
            hostnames: Vec::new(),
            claimed: None,
            retry: false,
            changed: false,
            routes: Vec::with_capacity(routes.len()),
            leftover: None,
        };
        // The object of every route goes, as that of a publication which
        // lost every hostname.
        for route in routes {
            let name = traefik::route_object_name(&owner.name, &route.name, Scope::Internal);
            let one = match routes::withdraw_named(ctx, resource(ctx, route.protocol), owner, &name)
                .await
            {
                Ok(removed) => One {
                    listed: Listed {
                        route: route.clone(),
                        state: PartState::failed(reason::HOSTNAME_CONFLICT, &message),
                        in_place: false,
                    },
                    retry: false,
                    changed: removed == Removed::Deleted,
                },
                Err(error) => One::settled(route, &error),
            };
            published.retry |= one.retry;
            published.changed |= one.changed;
            published.routes.push(one.listed);
        }
        return published;
    }
    let free = Publication {
        scope: Scope::Internal,
        hostnames: publication
            .hostnames
            .iter()
            .filter(|hostname| !skipped.contains(hostname))
            .cloned()
            .collect(),
    };
    let known = ctx.exposures.state();
    let others = known.iter().map(Arc::as_ref).collect::<Vec<_>>();
    let seniority = neighbours::seniority(exposure);
    let mut published = Published {
        hostnames: free.hostnames.clone(),
        claimed: (!skipped.is_empty())
            .then(|| format!("{taken} are claimed elsewhere; the other hostnames are published")),
        retry: false,
        changed: false,
        routes: Vec::with_capacity(routes.len()),
        leftover: None,
    };
    for route in routes {
        let one = one(ctx, model, &free, route, &seniority, &others).await;
        published.retry |= one.retry;
        published.changed |= one.changed;
        published.routes.push(one.listed);
    }
    published
}

/// The objects the spec of an Exposure asks for, by name: what [`sweep`]
/// keeps. One per route of `spec.routes`, inside; for any other Exposure the
/// two of its one route, which the route step looks after itself.
pub fn kept(model: &ExposureModel) -> Vec<String> {
    let owner = &model.owner;
    match (&model.target, model.publication(Scope::Internal)) {
        (Target::Routes(routes), Some(_)) => routes
            .iter()
            .map(|route| traefik::route_object_name(&owner.name, &route.name, Scope::Internal))
            .collect(),
        (Target::Routes(_), None) => Vec::new(),
        _ => [Scope::Internal, Scope::External]
            .into_iter()
            .map(|scope| traefik::object_name(&owner.name, scope))
            .collect(),
    }
}

/// What one route came to.
struct One {
    listed: Listed,
    retry: bool,
    /// A pass had to write the route object.
    changed: bool,
}

impl One {
    fn settled(route: &Route, error: &ProviderError) -> Self {
        Self {
            listed: Listed {
                route: route.clone(),
                state: PartState::failed(error.reason(), error.message()),
                in_place: false,
            },
            retry: error.is_retryable(),
            changed: false,
        }
    }
}

/// Makes one route what the spec says: its entry point, its port, its
/// Service, then its object.
async fn one(
    ctx: &Context,
    model: &ExposureModel,
    publication: &Publication,
    route: &Route,
    seniority: &neighbours::Seniority,
    others: &[&Exposure],
) -> One {
    let owner = &model.owner;
    let site = &ctx.config.routes;
    let entry_point = site.entry_point(
        Scope::Internal,
        route.protocol,
        route.port,
        ctx.config.https_port(),
    );
    let refused = match entry_point {
        None => Some(PartState::NotConfigured(format!(
            "no entry point of the site serves {} port {}",
            route.protocol, route.port
        ))),
        Some(entry_point) if route.protocol == Protocol::Tcp => {
            port_taken(ctx, owner, route, entry_point, seniority, others)
        }
        Some(_) => None,
    };
    // The route cannot be made. Its object of before, if there is one, goes.
    if let Some(state) = refused {
        let name = traefik::route_object_name(&owner.name, &route.name, Scope::Internal);
        return match routes::withdraw_named(ctx, resource(ctx, route.protocol), owner, &name).await
        {
            Ok(removed) => One {
                listed: Listed {
                    route: route.clone(),
                    state,
                    in_place: false,
                },
                retry: false,
                // The removal of a route is a write, like its apply.
                changed: removed == Removed::Deleted,
            },
            Err(error) => One::settled(route, &error),
        };
    }
    if let Err(refused) = service::check(ctx, &route.service, &owner.namespace).await {
        return One {
            listed: Listed {
                route: route.clone(),
                state: refused.state,
                in_place: false,
            },
            retry: refused.retry,
            changed: false,
        };
    }
    let entry_point = entry_point.unwrap_or_default();
    let work = route::reconcile_route(&ctx.client, model, publication, route, entry_point, site);
    let outcome = metrics::timed(Provider::Traefik, Operation::Route, work, Ended::of_route).await;
    match outcome {
        Ok(change) => One {
            listed: Listed {
                route: route.clone(),
                state: PartState::ready(reason::APPLIED, "the route object is as desired"),
                in_place: true,
            },
            retry: false,
            changed: change != Change::InSync,
        },
        Err(error) => One::settled(route, &error),
    }
}

/// Why a TCP route cannot be made: somebody else is on its port. A TCP route
/// takes every connection of its entry point. An older Exposure with a route
/// on the same port keeps it; a TCP route that is not this Exposure's on the
/// same entry point takes it, whoever made it.
fn port_taken(
    ctx: &Context,
    owner: &Owner,
    route: &Route,
    entry_point: &str,
    seniority: &neighbours::Seniority,
    others: &[&Exposure],
) -> Option<PartState> {
    let port = i32::from(route.port);
    if let Some(older) = neighbours::claimed_tcp_port(port, seniority, others) {
        return Some(PartState::failed(
            reason::PORT_CONFLICT,
            format!(
                "port {port} is published by the older Exposure {}/{}, route {}: nothing is published on it",
                older.namespace, older.name, older.route
            ),
        ));
    }
    conflicts::tcp_taken(entry_point, owner, &context::cached_tcp_routes(ctx)).map(|foreign| {
        PartState::failed(
            reason::PORT_CONFLICT,
            format!(
                "the TCP route {foreign} of someone else binds the entry point {entry_point}, which serves port {port}: nothing is published on it"
            ),
        )
    })
}

/// What a sweep came to.
pub struct Swept {
    /// An object was removed: a write, like an apply.
    pub changed: bool,
    /// Why an object could not be removed, and whether the next pass may
    /// mend it. `None` when none is left.
    pub failure: Option<(PartState, bool)>,
}

impl Swept {
    /// A leftover that did not go is the state of the route of the
    /// shorthand, in the part of the publication the pass looked after. An
    /// Exposure of several routes reads it in [`Published::leftover`].
    pub fn leftover_into(&self, internal: bool, parts: &mut Parts) {
        let Some((state, _)) = &self.failure else {
            return;
        };
        let part = if internal {
            &mut parts.internal_route
        } else {
            &mut parts.external_route
        };
        *part = state.clone();
    }
}

/// Removes every object of the Exposure, of either kind, that `keep` does not
/// name, from what the caches hold. A failure stops the sweep: the next pass
/// goes on.
pub async fn sweep(ctx: &Context, owner: &Owner, keep: &[String]) -> Swept {
    let mut changed = false;
    let caches = [
        (&ctx.routes, context::cached_routes(ctx)),
        (&ctx.tcp_routes, context::cached_tcp_routes(ctx)),
    ];
    for (resource, cache) in caches {
        for object in &cache {
            if !leftover(object, owner, keep) {
                continue;
            }
            let name = object
                .pointer("/metadata/name")
                .and_then(Value::as_str)
                .unwrap_or_default();
            match routes::withdraw_named(ctx, resource, owner, name).await {
                Ok(Removed::Deleted) => changed = true,
                Ok(Removed::Absent) => {}
                Err(error) if routes::not_ours(&error) => {
                    tracing::warn!(route = name, "{}", error.message());
                }
                Err(error) => {
                    let state = PartState::failed(
                        error.reason(),
                        format!("the route {name} could not be removed: {}", error.message()),
                    );
                    return Swept {
                        changed,
                        failure: Some((state, error.is_retryable())),
                    };
                }
            }
        }
    }
    Swept {
        changed,
        failure: None,
    }
}

/// Whether an object of the caches is the Exposure's and is named by no
/// route of its spec.
fn leftover(object: &Value, owner: &Owner, keep: &[String]) -> bool {
    let namespace = object
        .pointer("/metadata/namespace")
        .and_then(Value::as_str)
        .unwrap_or_default();
    let named = object
        .pointer("/metadata/name")
        .and_then(Value::as_str)
        .is_some_and(|name| keep.iter().any(|kept| kept == name));
    namespace == owner.namespace && !named && plan::owned_by(object, owner)
}
