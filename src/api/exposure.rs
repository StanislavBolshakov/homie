//! The `Exposure` custom resource and its status.

use k8s_openapi::apimachinery::pkg::apis::meta::v1::Condition;
use kube::CustomResource;
use kube::KubeSchema;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// The schema of a hostname in the CRD: lowercase, ASCII, a plain DNS name, no wildcard.
pub const HOSTNAME_PATTERN: &str =
    r"^[a-z0-9]([a-z0-9-]{0,61}[a-z0-9])?(\.[a-z0-9]([a-z0-9-]{0,61}[a-z0-9])?)*$";

/// The schema of a name of a Service: a DNS label. The bound of 63 is the
/// `maxLength` of the field.
pub const SERVICE_NAME_PATTERN: &str = r"^[a-z0-9]([-a-z0-9]*[a-z0-9])?$";

/// How many hostnames one publication may list.
pub const MAX_HOSTNAMES: usize = 32;

/// A hostname as it is written in the spec.
///
/// The API server checks it against the schema; [`to_model`](crate::api::to_model)
/// parses it into a [`Hostname`](crate::model::Hostname) of the domain model.
#[derive(
    Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, JsonSchema,
)]
#[serde(transparent)]
pub struct SpecHostname(
    /// One to 253 characters, one label of at most 63 between two dots.
    #[schemars(
        length(max = 253),
        pattern(r"^[a-z0-9]([a-z0-9-]{0,61}[a-z0-9])?(\.[a-z0-9]([a-z0-9-]{0,61}[a-z0-9])?)*$")
    )]
    String,
);

impl SpecHostname {
    /// Wraps a hostname. Nothing is checked here.
    pub fn new(text: impl Into<String>) -> Self {
        Self(text.into())
    }

    /// The hostname as it was written.
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl std::fmt::Display for SpecHostname {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

/// Reference to the Service an Exposure publishes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct ServiceRef {
    /// Name of a Service of the namespace of the Exposure.
    #[schemars(length(min = 1, max = 63), pattern(SERVICE_NAME_PATTERN))]
    pub name: String,
    /// `spec.ports[].port` of the Service, not `targetPort`.
    #[schemars(range(min = 1, max = 65535))]
    pub port: i32,
}

/// How many routes one Exposure may list.
pub const MAX_ROUTES: usize = 32;

/// The protocol of a route: what the clients speak to the port.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "UPPERCASE")]
pub enum Protocol {
    /// HTTPS: the entry point terminates TLS and routes by hostname.
    Https,
    /// TCP: the entry point passes the connection through, with no TLS.
    Tcp,
}

impl Protocol {
    /// `HTTPS` or `TCP`, as the spec and the status spell it.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Https => "HTTPS",
            Self::Tcp => "TCP",
        }
    }
}

/// One route of `spec.routes`: a port of the names, and the Service behind
/// it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct SpecRoute {
    /// The name of the route, a DNS label. It names the objects of the route
    /// and its line in the status.
    #[schemars(length(min = 1, max = 63), pattern(SERVICE_NAME_PATTERN))]
    pub name: String,
    /// `HTTPS` or `TCP`.
    pub protocol: Protocol,
    /// The port the clients connect to, on the address the names resolve to.
    #[schemars(range(min = 1, max = 65535))]
    pub port: i32,
    /// The Service behind the route.
    pub service_ref: ServiceRef,
}

/// The longest way to write an IPv6 address: the mixed notation, six groups
/// of four hexadecimal digits and a dotted IPv4 address, written out in full.
pub const MAX_ADDRESS_LEN: usize = 45;

/// How many addresses one Exposure may name.
pub const MAX_ADDRESSES: usize = 32;

/// An address as it is written in the spec: an IPv4 or an IPv6 address, and
/// nothing else: no prefix, no zone, no port.
///
/// The schema says `format: ip`, which the API server does not check: a
/// rule of the CRD does, with `isIP`. [`to_model`](crate::api::to_model)
/// parses the address all the same, and an Exposure whose address is not one
/// is refused there, in its conditions.
#[derive(
    Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, JsonSchema,
)]
#[serde(transparent)]
pub struct SpecAddress(
    /// As it was written.
    #[schemars(extend("format" = "ip"), length(max = 45))]
    String,
);

impl SpecAddress {
    /// Wraps an address. Nothing is checked here.
    pub fn new(text: impl Into<String>) -> Self {
        Self(text.into())
    }

    /// The address as it was written.
    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// The address, when it is an IPv4 or an IPv6 address and nothing else.
    pub fn parse(&self) -> Option<std::net::IpAddr> {
        self.0.parse().ok()
    }
}

impl std::fmt::Display for SpecAddress {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

/// One way of publishing the target. Both are off by default.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", default)]
pub struct Publication {
    /// Whether the publication is wanted.
    pub enabled: bool,
    /// The names the target answers under. Unique, at most 32.
    #[schemars(
        length(max = MAX_HOSTNAMES),
        extend("x-kubernetes-list-type" = "set")
    )]
    pub hostnames: Vec<SpecHostname>,
}

#[derive(CustomResource, KubeSchema, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[kube(
    group = "homie.twistedminds.ru",
    version = "v1alpha1",
    kind = "Exposure",
    plural = "exposures",
    shortname = "exp",
    namespaced,
    status = "ExposureStatus",
    printcolumn(name = "Internal", type_ = "string", json_path = ".status.internal"),
    printcolumn(name = "External", type_ = "string", json_path = ".status.external"),
    printcolumn(name = "Ready", type_ = "string", json_path = ".status.conditions[?(@.type==\"Ready\")].status"),
    validation = Rule::new(
        "(has(self.spec.internal) && self.spec.internal.enabled) || (has(self.spec.external) && self.spec.external.enabled)"
    )
    .message("at least one publication must be enabled: internal or external")
    .reason(Reason::FieldValueRequired),
    validation = Rule::new(
        "(!has(self.spec.internal) || !self.spec.internal.enabled || (has(self.spec.internal.hostnames) && self.spec.internal.hostnames.size() >= 1)) \
         && (!has(self.spec.external) || !self.spec.external.enabled || (has(self.spec.external.hostnames) && self.spec.external.hostnames.size() >= 1))"
    )
    .message("an enabled publication needs at least one hostname")
    .reason(Reason::FieldValueRequired),
    // There is no rule for the uniqueness of the hostnames: Kubernetes has
    // no `unique()` in CEL, and the API server refuses a CRD whose rules
    // use it. The list is a set: the API server rejects a
    // duplicate by itself, and says which one.
    //
    // A Service, addresses or routes: the four are exclusive, and one of the
    // four fields is needed. `kubectl apply` without `--server-side` removes
    // a field by setting it to `null`: the API server treats a null value as
    // an absent field in a rule. A rule does not compare a string with
    // `null`: the API server refuses to compile that.
    validation = Rule::new(
        "(has(self.spec.serviceRef) ? 1 : 0) \
         + (has(self.spec.address) ? 1 : 0) \
         + (has(self.spec.addresses) ? 1 : 0) \
         + (has(self.spec.routes) ? 1 : 0) == 1"
    )
    .message("exactly one of spec.serviceRef, spec.address, spec.addresses and spec.routes is required")
    .reason(Reason::FieldValueRequired),
    // The routes are a map by name: the API server refuses a name twice by
    // itself. A port leads to one Service: no two routes share one.
    validation = Rule::new(
        "!has(self.spec.routes) \
         || self.spec.routes.all(a, self.spec.routes.all(b, a.name == b.name || a.port != b.port))"
    )
    .message("no two routes of spec.routes share a port")
    .reason(Reason::FieldValueInvalid),
    // Addresses publish inside only.
    validation = Rule::new(
        "(!has(self.spec.address) && !has(self.spec.addresses)) \
         || !(has(self.spec.external) && self.spec.external.enabled)"
    )
    .message("an Exposure with spec.address or spec.addresses publishes inside only: the external publication is not allowed with it")
    .reason(Reason::FieldValueForbidden),
    // Every address is an IP address. The `format` of the schema says it,
    // and the API server checks no format: this rule does. The list is a set,
    // and the API server refuses a duplicate by itself.
    validation = Rule::new(
        "(!has(self.spec.address) || isIP(self.spec.address)) \
         && (!has(self.spec.addresses) || self.spec.addresses.all(a, isIP(a)))"
    )
    .message("every address of the spec is an IPv4 or an IPv6 address, and nothing else: no prefix, no zone, no port")
    .reason(Reason::FieldValueInvalid),
)]
pub struct ExposureSpec {
    /// The Service to publish over HTTPS. Exactly one of `serviceRef`,
    /// `address`, `addresses` and `routes`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub service_ref: Option<ServiceRef>,
    /// An address the names resolve to, in the cluster or out of it: DNS
    /// records only, no Service to look for, no route. IPv4 or IPv6. Exactly
    /// one of `serviceRef`, `address`, `addresses` and `routes`; `external`
    /// stays off with it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub address: Option<SpecAddress>,
    /// Several addresses the names resolve to, each as `address`: an `A`
    /// record for every IPv4 address of the list and an `AAAA` record for
    /// every IPv6 one, at each hostname of the publication. Unique, at most
    /// 32. Exactly one of `serviceRef`, `address`, `addresses` and `routes`;
    /// `external` stays off with it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(length(min = 1, max = MAX_ADDRESSES), extend("x-kubernetes-list-type" = "set"))]
    pub addresses: Option<Vec<SpecAddress>>,
    /// Several routes, one per port: HTTPS and TCP, each behind its own
    /// Service. Unique by `name`, at most 32, and no two on one port. Exactly
    /// one of `serviceRef`, `address`, `addresses` and `routes`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(
        length(min = 1, max = MAX_ROUTES),
        extend("x-kubernetes-list-type" = "map"),
        extend("x-kubernetes-list-map-keys" = ["name"])
    )]
    pub routes: Option<Vec<SpecRoute>>,
    /// Inside: the internal entry point and the internal address.
    #[serde(default, deserialize_with = "null_is_absent")]
    pub internal: Publication,
    /// Outside: the external entry point and the public DNS.
    #[serde(default, deserialize_with = "null_is_absent")]
    pub external: Publication,
}

/// Reads a publication that is there as `null` as its default: `kubectl
/// apply` without `--server-side` removes a field by setting it to `null`,
/// and a field that is there as `null` counts as one that is not there.
/// Both publications are read through it.
fn null_is_absent<'de, D>(deserializer: D) -> Result<Publication, D::Error>
where
    D: serde::Deserializer<'de>,
{
    Option::<Publication>::deserialize(deserializer)
        .map(|publication| publication.unwrap_or_default())
}

/// The scope of a published name, as the status spells it: inside.
pub const INTERNAL: &str = "Internal";
/// The scope of a published name, as the status spells it: outside.
pub const EXTERNAL: &str = "External";

/// A hostname the providers have records for.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct PublishedName {
    /// `Internal` or `External`.
    pub scope: String,
    /// The hostname.
    pub hostname: String,
}

impl PublishedName {
    /// An internal name.
    pub fn internal(hostname: &crate::model::Hostname) -> Self {
        Self {
            scope: INTERNAL.to_owned(),
            hostname: hostname.as_str().to_owned(),
        }
    }

    /// Whether the name is internal.
    pub fn is_internal(&self) -> bool {
        self.scope == INTERNAL
    }
}

/// One route of `spec.routes`: whether it is delivered, and why.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct RouteStatus {
    /// The name of the route, as in the spec.
    pub name: String,
    /// `HTTPS` or `TCP`, as in the spec.
    pub protocol: Protocol,
    /// The port of the route, as in the spec.
    pub port: i32,
    /// Whether the route is delivered.
    pub ready: bool,
    /// The reason. A fixed set, the reasons of the conditions.
    pub reason: String,
    /// What was found.
    pub message: String,
}

/// The status of an Exposure. Written by HOMIE, read by people and tooling.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct ExposureStatus {
    /// The `metadata.generation` this status describes.
    pub observed_generation: Option<i64>,
    /// `Enabled` or `Disabled`, for `kubectl get`.
    pub internal: Option<String>,
    /// `Enabled` or `Disabled`, for `kubectl get`.
    pub external: Option<String>,
    /// What the providers have records for.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub published: Vec<PublishedName>,
    /// One line per route of `spec.routes`, in the order of the spec. Empty
    /// for every other Exposure.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[schemars(
        length(max = MAX_ROUTES),
        extend("x-kubernetes-list-type" = "map"),
        extend("x-kubernetes-list-map-keys" = ["name"])
    )]
    pub routes: Vec<RouteStatus>,
    /// Always the same seven, in a fixed order.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub conditions: Vec<Condition>,
}
