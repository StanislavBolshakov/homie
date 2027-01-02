//! The routes of an Exposure as the pages show them. Pure: for a Service,
//! its HTTPS route and one TCP route per port of each publication, read from
//! the conditions of the routes; for `spec.routes`, its lines in the status.

use k8s_openapi::apimachinery::pkg::apis::meta::v1::Condition;
use serde::Serialize;

use crate::api::{ExposureSpec, ExposureStatus, Protocol, Publication, ServiceRef, SpecRoute};
use crate::config::Config;
use crate::model::Scope;
use crate::ui::states::{self, State};
use crate::ui::view::stamp;

/// One route of an Exposure: a port of its names, and the Service behind it.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RouteView {
    /// The name of a route of `spec.routes`. Empty for the route of a Service.
    pub name: String,
    /// `HTTPS` or `TCP`.
    pub protocol: &'static str,
    pub port: i32,
    pub service: String,
    pub service_port: i32,
    /// The names of the publications the route is made for.
    pub hostnames: Vec<String>,
    /// The publications the route is made for: `internal`, `external`.
    pub scopes: Vec<&'static str>,
    /// The entry points the route listens on, one per publication it is made
    /// for, in the order of `scopes`. Empty when none serves its port.
    pub entry_points: Vec<String>,
    pub state: State,
    pub reason: String,
    pub message: String,
    /// When the route came to its state, as RFC 3339. Empty when the status
    /// does not say.
    pub since: String,
}

/// What the status says of a route.
#[derive(Debug, Clone)]
struct Told {
    state: State,
    reason: String,
    message: String,
    since: String,
}

impl Told {
    /// The status says nothing yet.
    fn unknown() -> Self {
        Self {
            state: State::Unknown,
            reason: String::new(),
            message: String::new(),
            since: String::new(),
        }
    }
}

/// The routes: one line per route of `spec.routes`; for a Service, its
/// HTTPS route and one TCP route per port of each publication. Nothing for
/// addresses.
pub fn routes(
    config: &Config,
    spec: &ExposureSpec,
    status: Option<&ExposureStatus>,
) -> Vec<RouteView> {
    let Some(service) = &spec.service_ref else {
        return spec
            .routes
            .iter()
            .flatten()
            .map(|route| listed(config, spec, route, status))
            .collect();
    };
    let scopes = enabled(spec);
    let mut routes = Vec::new();
    if !scopes.is_empty() {
        let of = told(
            scopes
                .iter()
                .map(|scope| route_condition(status, *scope))
                .collect(),
        );
        routes.push(line(
            String::new(),
            "HTTPS",
            i32::from(config.https_port()),
            service,
            Made::of(config, spec, &scopes, Protocol::Https, config.https_port()),
            of,
        ));
    }
    for scope in &scopes {
        let of = told(vec![route_condition(status, *scope)]);
        for entry in config.routes.tcp.get(*scope) {
            let made = Made::of(
                config,
                spec,
                std::slice::from_ref(scope),
                Protocol::Tcp,
                entry.port,
            );
            routes.push(line(
                String::new(),
                "TCP",
                i32::from(entry.port),
                service,
                made,
                of.clone(),
            ));
        }
    }
    routes
}

/// A route of `spec.routes`: its line in the status says whether it is
/// delivered. It is made for every publication the spec enables.
fn listed(
    config: &Config,
    spec: &ExposureSpec,
    route: &SpecRoute,
    status: Option<&ExposureStatus>,
) -> RouteView {
    let scopes = enabled(spec);
    let of = status
        .and_then(|status| status.routes.iter().find(|line| line.name == route.name))
        .map_or_else(Told::unknown, |line| Told {
            state: if line.ready {
                State::Ready
            } else {
                states::route(&line.reason)
            },
            reason: line.reason.clone(),
            message: line.message.clone(),
            since: String::new(),
        });
    line(
        route.name.clone(),
        route.protocol.as_str(),
        route.port,
        &route.service_ref,
        Made::of(
            config,
            spec,
            &scopes,
            route.protocol,
            u16::try_from(route.port).unwrap_or_default(),
        ),
        of,
    )
}

fn line(
    name: String,
    protocol: &'static str,
    port: i32,
    service: &ServiceRef,
    made: Made,
    of: Told,
) -> RouteView {
    RouteView {
        name,
        protocol,
        port,
        service: service.name.clone(),
        service_port: service.port,
        hostnames: made.hostnames,
        scopes: made.scopes,
        entry_points: made.entry_points,
        state: of.state,
        reason: of.reason,
        message: of.message,
        since: of.since,
    }
}

/// Where a route is made for: the names of its publications, the
/// publications, and the entry points that serve it, one per publication.
struct Made {
    hostnames: Vec<String>,
    scopes: Vec<&'static str>,
    entry_points: Vec<String>,
}

impl Made {
    /// A route of `protocol` on `port`, made for the publications in `scopes`:
    /// the entry points are where the HTTPS entry points do for HTTPS, and
    /// where the port is listed for TCP.
    fn of(
        config: &Config,
        spec: &ExposureSpec,
        scopes: &[Scope],
        protocol: Protocol,
        port: u16,
    ) -> Self {
        let model = match protocol {
            Protocol::Https => crate::model::Protocol::Https,
            Protocol::Tcp => crate::model::Protocol::Tcp,
        };
        Self {
            hostnames: scopes
                .iter()
                .flat_map(|scope| names(spec, *scope))
                .collect(),
            scopes: scopes.iter().map(|scope| scope.as_str()).collect(),
            entry_points: scopes
                .iter()
                .filter_map(|scope| {
                    config
                        .routes
                        .entry_point(*scope, model, port, config.https_port())
                })
                .map(str::to_owned)
                .collect(),
        }
    }
}

/// What the conditions of the publications say of a route: ready when every
/// one is; otherwise the first that is not says why and since when. Nothing
/// is known while one of them is missing.
fn told(conditions: Vec<Option<&Condition>>) -> Told {
    let Some(all) = conditions.iter().copied().collect::<Option<Vec<_>>>() else {
        return Told::unknown();
    };
    match all.iter().find(|condition| condition.status != "True") {
        Some(condition) => Told {
            state: states::route(&condition.reason),
            reason: condition.reason.clone(),
            message: condition.message.clone(),
            since: stamp(Some(&condition.last_transition_time)),
        },
        None => Told {
            state: State::Ready,
            reason: all[0].reason.clone(),
            message: all[0].message.clone(),
            since: all
                .iter()
                .map(|condition| &condition.last_transition_time)
                .max()
                .map(|time| stamp(Some(time)))
                .unwrap_or_default(),
        },
    }
}

/// The condition of the route of a publication.
fn route_condition(status: Option<&ExposureStatus>, scope: Scope) -> Option<&Condition> {
    let kind = match scope {
        Scope::Internal => "InternalRouteReady",
        Scope::External => "ExternalRouteReady",
    };
    status.and_then(|status| {
        status
            .conditions
            .iter()
            .find(|condition| condition.type_ == kind)
    })
}

/// The publications the spec enables.
fn enabled(spec: &ExposureSpec) -> Vec<Scope> {
    [Scope::Internal, Scope::External]
        .into_iter()
        .filter(|scope| publication(spec, *scope).enabled)
        .collect()
}

/// The names of a publication, as written.
fn names(spec: &ExposureSpec, scope: Scope) -> Vec<String> {
    publication(spec, scope)
        .hostnames
        .iter()
        .map(|hostname| hostname.as_str().to_owned())
        .collect()
}

fn publication(spec: &ExposureSpec, scope: Scope) -> &Publication {
    match scope {
        Scope::Internal => &spec.internal,
        Scope::External => &spec.external,
    }
}
