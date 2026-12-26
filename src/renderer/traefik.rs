//! Traefik `IngressRoute`: the domain model rendered for the CRD provider of
//! Traefik. The only file that knows the types of Traefik.
//!
//! One `IngressRoute` per publication, in the namespace of the Exposure. TLS
//! names a Secret, a resolver or nothing: ACME stays with Traefik.

use k8s_openapi::apimachinery::pkg::apis::meta::v1::ObjectMeta;
use serde::Serialize;

use crate::config::{RoutesConfig, TlsMode};
use crate::model::{ExposureModel, Hostname, Publication, Scope};
use crate::renderer::{MAX_NAME_LEN, UnroutedAnswer, metadata};

/// `traefik.io/v1alpha1`.
pub const API_VERSION: &str = "traefik.io/v1alpha1";
/// `IngressRoute`.
pub const KIND: &str = "IngressRoute";
/// `ingressroutes`.
pub const PLURAL: &str = "ingressroutes";

/// What Traefik answers when no route matched, for every hostname and every
/// path: the 404 of Go's `http.NotFoundHandler()`
/// (`pkg/server/router/router.go`, Traefik 3.8).
pub const UNROUTED: UnroutedAnswer = UnroutedAnswer {
    status: 404,
    body: "404 page not found",
};

/// An `IngressRoute` as HOMIE writes it.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct IngressRoute {
    /// Always [`API_VERSION`].
    pub api_version: &'static str,
    /// Always [`KIND`].
    pub kind: &'static str,
    /// Name, namespace, labels, owner.
    pub metadata: ObjectMeta,
    /// What the route does.
    pub spec: IngressRouteSpec,
}

/// The `spec` of an `IngressRoute`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct IngressRouteSpec {
    /// Exactly one entry point. Without entry points a route binds to all of them.
    pub entry_points: Vec<String>,
    /// One rule: the hostnames of the publication, and the Service.
    pub routes: Vec<Route>,
    /// Absent: plain HTTP.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tls: Option<RouteTLS>,
}

/// One rule of the route.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Route {
    /// Always `Rule`.
    pub kind: &'static str,
    /// ``Host(`a`) || Host(`b`)``.
    pub r#match: String,
    /// The published Service.
    pub services: Vec<Service>,
}

/// The Service behind the route.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Service {
    /// Always `Service`.
    pub kind: &'static str,
    /// Name of the Service.
    pub name: String,
    /// `spec.ports[].port` of the Service.
    pub port: i32,
}

/// The `tls` block of a route. An empty block means the default certificate.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RouteTLS {
    /// A Secret of the namespace.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub secret_name: Option<String>,
    /// A `certResolver` of the Traefik configuration.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cert_resolver: Option<String>,
}

impl RouteTLS {
    /// The block as the configuration prescribes it.
    pub fn from_mode(mode: Option<&TlsMode>) -> Option<Self> {
        match mode {
            None => None,
            Some(TlsMode::SecretName { secret_name }) => Some(Self {
                secret_name: Some(secret_name.clone()),
                cert_resolver: None,
            }),
            Some(TlsMode::Resolver { resolver }) => Some(Self {
                secret_name: None,
                cert_resolver: Some(resolver.clone()),
            }),
            Some(TlsMode::Default) => Some(Self {
                secret_name: None,
                cert_resolver: None,
            }),
        }
    }
}

/// Renders the route of one publication.
pub fn render_route(
    model: &ExposureModel,
    publication: &Publication,
    routes: &RoutesConfig,
) -> IngressRoute {
    let scope = publication.scope;
    // An Exposure that names an address has no route, and none is rendered.
    let service = model
        .target
        .service()
        .expect("a route is rendered for a Service");
    IngressRoute {
        api_version: API_VERSION,
        kind: KIND,
        metadata: metadata(model, scope, object_name(&model.owner.name, scope)),
        spec: IngressRouteSpec {
            entry_points: vec![routes.entry_points.get(scope).to_owned()],
            routes: vec![Route {
                kind: "Rule",
                r#match: host_rule(&publication.hostnames),
                services: vec![Service {
                    kind: "Service",
                    name: service.name.clone(),
                    port: service.port,
                }],
            }],
            tls: RouteTLS::from_mode(routes.tls.get(scope)),
        },
    }
}

/// The name of the object: `<name>-internal` or `<name>-external`. A name
/// that would be too long keeps its head and gets a digest of the whole name,
/// so two long names stay apart.
pub fn object_name(exposure: &str, scope: Scope) -> String {
    let suffix = name_suffix(scope);
    let full = format!("{exposure}{suffix}");
    if full.len() <= MAX_NAME_LEN {
        return full;
    }
    const DIGEST_LEN: usize = 9;
    let budget = MAX_NAME_LEN - suffix.len() - DIGEST_LEN;
    let mut name = String::new();
    name.push_str(utf8_prefix(exposure, budget).trim_end_matches(['-', '.']));
    name.push_str(&format!("-{:08x}{suffix}", fnv1a(exposure)));
    name
}

fn name_suffix(scope: Scope) -> &'static str {
    match scope {
        Scope::Internal => "-internal",
        Scope::External => "-external",
    }
}

/// ``Host(`a`) || Host(`b`)``. Every hostname is a validated plain DNS name,
/// so nothing but a hostname can enter the rule syntax.
pub fn host_rule(hostnames: &[Hostname]) -> String {
    hostnames
        .iter()
        .map(|hostname| format!("Host(`{hostname}`)"))
        .collect::<Vec<_>>()
        .join(" || ")
}

/// The beginning of `text`, cut at a character boundary.
fn utf8_prefix(text: &str, max_bytes: usize) -> &str {
    let mut end = max_bytes.min(text.len());
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    &text[..end]
}

/// FNV-1a, 32 bits of it. Stable, and enough to tell two names apart.
fn fnv1a(text: &str) -> u32 {
    text.bytes().fold(0xcbf2_9ce4_8422_2325, |hash, byte| {
        (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3)
    }) as u32
}
