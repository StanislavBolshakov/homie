//! The routes of an Exposure as the pages show them. Pure: for a Service,
//! its HTTPS route and one TCP route per port of each publication, read from
//! the conditions of the routes; for `spec.routes`, its lines in the status.

use k8s_openapi::apimachinery::pkg::apis::meta::v1::Condition;
use serde::Serialize;

use crate::api::conditions::reason;
use crate::api::{ExposureSpec, ExposureStatus, Publication, ServiceRef, SpecRoute};
use crate::config::Config;
use crate::model::Scope;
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
    /// `ready`, `degraded`, `pending` or `disabled`.
    pub state: &'static str,
    pub reason: String,
    pub message: String,
    /// When the route came to its state, as RFC 3339. Empty when the status
    /// does not say.
    pub since: String,
}

/// What the status says of a route.
#[derive(Debug, Clone)]
struct Told {
    state: &'static str,
    reason: String,
    message: String,
    since: String,
}

impl Told {
    /// The status says nothing yet.
    fn pending() -> Self {
        Self {
            state: "pending",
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
            .map(|route| listed(spec, route, status))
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
            scopes
                .iter()
                .flat_map(|scope| names(spec, *scope))
                .collect(),
            scopes.iter().map(|scope| scope.as_str()).collect(),
            of,
        ));
    }
    for scope in &scopes {
        let of = told(vec![route_condition(status, *scope)]);
        for entry in config.routes.tcp.get(*scope) {
            routes.push(line(
                String::new(),
                "TCP",
                i32::from(entry.port),
                service,
                names(spec, *scope),
                vec![scope.as_str()],
                of.clone(),
            ));
        }
    }
    routes
}

/// A route of `spec.routes`: its line in the status says whether it is
/// delivered. It is made for every publication the spec enables.
fn listed(spec: &ExposureSpec, route: &SpecRoute, status: Option<&ExposureStatus>) -> RouteView {
    let scopes = enabled(spec);
    let of = status
        .and_then(|status| status.routes.iter().find(|line| line.name == route.name))
        .map_or_else(Told::pending, |line| Told {
            state: if line.ready {
                "ready"
            } else {
                by_reason(&line.reason)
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
        scopes
            .iter()
            .flat_map(|scope| names(spec, *scope))
            .collect(),
        scopes.iter().map(|scope| scope.as_str()).collect(),
        of,
    )
}

fn line(
    name: String,
    protocol: &'static str,
    port: i32,
    service: &ServiceRef,
    hostnames: Vec<String>,
    scopes: Vec<&'static str>,
    of: Told,
) -> RouteView {
    RouteView {
        name,
        protocol,
        port,
        service: service.name.clone(),
        service_port: service.port,
        hostnames,
        scopes,
        state: of.state,
        reason: of.reason,
        message: of.message,
        since: of.since,
    }
}

/// What the conditions of the publications say of a route: ready when every
/// one is; otherwise the first that is not says why and since when. Nothing
/// is known while one of them is missing.
fn told(conditions: Vec<Option<&Condition>>) -> Told {
    let Some(all) = conditions.iter().copied().collect::<Option<Vec<_>>>() else {
        return Told::pending();
    };
    match all.iter().find(|condition| condition.status != "True") {
        Some(condition) => Told {
            state: by_reason(&condition.reason),
            reason: condition.reason.clone(),
            message: condition.message.clone(),
            since: stamp(Some(&condition.last_transition_time)),
        },
        None => Told {
            state: "ready",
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

/// The state of a route that is not delivered: what is not asked for, or
/// not its provider's to do, is off; the rest is degraded.
fn by_reason(reason: &str) -> &'static str {
    match reason {
        reason::DISABLED | reason::PROVIDER_OFF | reason::NOT_APPLICABLE => "disabled",
        _ => "degraded",
    }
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
