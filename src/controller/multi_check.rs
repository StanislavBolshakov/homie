//! Step 6a for an Exposure with several routes: each one in place is asked
//! its own way, when the schedule allows it.
//!
//! An HTTPS route is asked as any route is: the name resolves, the entry
//! point answers over TLS. A TCP route is asked by a connection, and by the
//! endpoints of its Service: the entry point accepts a connection before it
//! knows whether a backend will take it, so the connection alone proves
//! nothing. Every route has its own schedule, and the route condition says
//! what the first one that is not delivered says.
//!
//! Not while a hostname of the spec is claimed elsewhere: every route in
//! place says the conflict then, and nothing is checked.

use std::time::Duration;

use crate::api::{Exposure, PartState, RouteStatus, conditions, spelled};
use crate::controller::check::{self, NEVER};
use crate::controller::context::{CheckKey, Context};
use crate::controller::multi::Published;
use crate::model::{Hostname, Protocol, Route, Service};
use crate::readiness::{Failure, ProbeOutcome, Report, Stage, endpoints};
use k8s_openapi::api::discovery::v1::EndpointSlice;
use kube::ResourceExt;
use kube::api::{Api, ListParams};

/// Step 6a for the routes: each one in place is asked, when the schedule
/// allows it. An HTTPS route is asked over TLS, as any route; a TCP route by
/// a connection, and by the endpoints of its Service, which must have one
/// that is ready. A route in place while a hostname is claimed elsewhere
/// says the conflict, and is not asked. Says what the route condition
/// shows, the lines of the status, and when the next check is due.
pub async fn checked(
    ctx: &Context,
    exposure: &Exposure,
    published: &mut Published,
    generation: i64,
) -> (PartState, Vec<RouteStatus>, Duration) {
    let namespace = exposure.namespace().unwrap_or_default();
    let name = exposure.name_any();
    let uid = exposure.uid().unwrap_or_default();
    let mut due = NEVER;
    for listed in &mut published.routes {
        if !listed.in_place {
            continue;
        }
        // Nothing is checked until the names are all HOMIE's to publish.
        if let Some(message) = &published.claimed {
            listed.state =
                PartState::failed(conditions::reason::HOSTNAME_CONFLICT, message.clone());
            continue;
        }
        let route = &listed.route;
        let key = CheckKey::of_route(&namespace, &name, &uid, &route.name);
        let hostnames = published.hostnames.clone();
        let answer = match route.protocol {
            Protocol::Https => {
                check::run(ctx, key, generation, &hostnames, |hostname| {
                    https(ctx, hostname)
                })
                .await
            }
            Protocol::Tcp => {
                check::run(ctx, key, generation, &hostnames, |hostname| {
                    tcp(ctx, &namespace, &route.service, hostname, route.port)
                })
                .await
            }
        };
        due = due.min(answer.due);
        listed.state = answer.state;
    }
    let mut states = published
        .routes
        .iter()
        .map(|listed| listed.state.clone())
        .collect::<Vec<_>>();
    states.extend(published.leftover.clone());
    let lines = published
        .routes
        .iter()
        .map(|listed| line(&listed.route, &listed.state))
        .collect();
    (conditions::routes(&states), lines, due)
}

/// The way an HTTPS route is asked: over TLS, on the port of the entry
/// points. The hostname is taken by value, so that the future owns it.
async fn https(ctx: &Context, hostname: Hostname) -> Report {
    ctx.prober
        .as_ref()
        .expect("a route is asked only with an active check")
        .check(&hostname, ctx.config.internal_vip)
        .await
}

/// Asks one hostname for a TCP route: the connection, then the endpoints.
async fn tcp(
    ctx: &Context,
    namespace: &str,
    service: &Service,
    hostname: Hostname,
    port: u16,
) -> Report {
    let prober = ctx
        .prober
        .as_ref()
        .expect("a route is asked only with an active check");
    let (elapsed, reached) = prober
        .connect(&hostname, ctx.config.internal_vip, port)
        .await;
    let result = match reached {
        Err(failure) => Err(failure),
        Ok(()) => slices(ctx, namespace, &service.name)
            .await
            .map(|ready| ProbeOutcome::Connected { port, ready })
            .map_err(Failure::Endpoints),
    };
    Report::plain(elapsed, result)
}

/// How many endpoints of the Service are ready, from its EndpointSlices. The
/// read is bounded like a stage.
async fn slices(
    ctx: &Context,
    namespace: &str,
    service: &str,
) -> Result<usize, endpoints::EndpointFailure> {
    let unreadable = |reason: String| endpoints::EndpointFailure::Unavailable {
        namespace: namespace.to_owned(),
        service: service.to_owned(),
        reason,
    };
    let prober = ctx
        .prober
        .as_ref()
        .expect("the endpoints are read only with an active check");
    let api = Api::<EndpointSlice>::namespaced(ctx.client.clone(), namespace);
    let selector = format!("kubernetes.io/service-name={service}");
    let list = ListParams::default().labels(&selector);
    let read = tokio::time::timeout(prober.timeout(Stage::Endpoints), api.list(&list)).await;
    match read {
        Err(_) => Err(unreadable("the read did not end in time".to_owned())),
        Ok(Err(error)) => Err(unreadable(error.to_string())),
        Ok(Ok(list)) => endpoints::ready(&list.items, namespace, service),
    }
}

/// The line of one route in the status.
pub fn line(route: &Route, state: &PartState) -> RouteStatus {
    RouteStatus {
        name: route.name.clone(),
        protocol: spelled(route.protocol),
        port: i32::from(route.port),
        ready: state.is_ready(),
        reason: state.reason().to_owned(),
        message: state.message(),
    }
}
