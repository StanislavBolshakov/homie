use kube::CustomResourceExt;
use serde_json::{Value, json};

use crate::api::{Exposure, HOSTNAME_PATTERN};

/// The CRD as the API server will see it.
fn crd() -> Value {
    serde_json::to_value(Exposure::crd()).expect("the CRD serializes")
}

fn pointer<'a>(value: &'a Value, path: &str) -> &'a Value {
    value
        .pointer(path)
        .unwrap_or_else(|| panic!("{path} is missing from the CRD: {value:#}"))
}

/// A number of the schema, whatever its JSON type.
fn number(value: &Value) -> f64 {
    value
        .as_f64()
        .unwrap_or_else(|| panic!("not a number: {value}"))
}

fn spec_schema(crd: &Value) -> &Value {
    pointer(
        crd,
        "/spec/versions/0/schema/openAPIV3Schema/properties/spec",
    )
}

#[test]
fn the_crd_is_named_after_the_resource() {
    let crd = crd();
    assert_eq!(pointer(&crd, "/apiVersion"), "apiextensions.k8s.io/v1");
    assert_eq!(pointer(&crd, "/kind"), "CustomResourceDefinition");
    assert_eq!(
        pointer(&crd, "/metadata/name"),
        "exposures.homie.twistedminds.ru"
    );
    assert_eq!(pointer(&crd, "/spec/group"), "homie.twistedminds.ru");
    assert_eq!(pointer(&crd, "/spec/scope"), "Namespaced");
    assert_eq!(pointer(&crd, "/spec/names/kind"), "Exposure");
    assert_eq!(pointer(&crd, "/spec/names/plural"), "exposures");
    assert_eq!(pointer(&crd, "/spec/names/singular"), "exposure");
    assert_eq!(pointer(&crd, "/spec/names/shortNames"), &json!(["exp"]));
}

#[test]
fn the_crd_serves_v1alpha1_with_a_status() {
    let crd = crd();
    let versions = pointer(&crd, "/spec/versions").as_array().unwrap();
    assert_eq!(versions.len(), 1, "one version: nothing to convert between");
    assert_eq!(pointer(&crd, "/spec/versions/0/name"), "v1alpha1");
    assert_eq!(pointer(&crd, "/spec/versions/0/served"), true);
    assert_eq!(pointer(&crd, "/spec/versions/0/storage"), true);
    // A status is written by HOMIE only: the subresource is there.
    assert_eq!(
        pointer(&crd, "/spec/versions/0/subresources/status"),
        &json!({})
    );
    assert_eq!(
        pointer(
            &crd,
            "/spec/versions/0/schema/openAPIV3Schema/properties/status/type"
        ),
        "object"
    );
    // No scale subresource.
    assert!(crd.pointer("/spec/versions/0/subresources/scale").is_none());
}

#[test]
fn the_target_is_a_service_or_an_address_and_neither_is_required_alone() {
    let crd = crd();
    let spec = spec_schema(&crd);
    // The rule between them is a CEL rule, not a required field: an Exposure
    // that names an address has no `serviceRef`.
    assert!(spec.get("required").is_none(), "{spec:#}");
    let name = pointer(spec, "/properties/serviceRef/properties/name");
    assert_eq!(pointer(name, "/type"), "string");
    assert_eq!(number(pointer(name, "/minLength")), 1.0);
    assert_eq!(number(pointer(name, "/maxLength")), 63.0);
    // A DNS label: the schema refuses what the model would refuse.
    assert_eq!(
        pointer(name, "/pattern").as_str().unwrap(),
        crate::api::SERVICE_NAME_PATTERN
    );
    let port = pointer(spec, "/properties/serviceRef/properties/port");
    assert_eq!(pointer(port, "/type"), "integer");
    assert_eq!(number(pointer(port, "/minimum")), 1.0);
    assert_eq!(number(pointer(port, "/maximum")), 65535.0);

    let address = pointer(spec, "/properties/address");
    assert_eq!(pointer(address, "/type"), "string");
    // Said, and said again by a rule: the API server checks no `format`.
    assert_eq!(pointer(address, "/format"), "ip");
    assert_eq!(
        number(pointer(address, "/maxLength")),
        crate::api::MAX_ADDRESS_LEN as f64
    );
}

#[test]
fn the_addresses_are_a_bounded_set_of_addresses() {
    let crd = crd();
    let spec = spec_schema(&crd);
    // Absent by default, and nothing of the list is required: an Exposure
    // that names a Service has none.
    assert!(spec.get("required").is_none(), "{spec:#}");
    let addresses = pointer(spec, "/properties/addresses");
    assert_eq!(pointer(addresses, "/type"), "array");
    assert_eq!(number(pointer(addresses, "/minItems")), 1.0);
    assert_eq!(
        number(pointer(addresses, "/maxItems")),
        crate::api::MAX_ADDRESSES as f64
    );
    // Unique elements: the API server rejects a duplicate.
    assert_eq!(pointer(addresses, "/x-kubernetes-list-type"), "set");
    // Every element is said to be what `spec.address` is.
    let item = pointer(addresses, "/items");
    for of_one in ["/type", "/format"] {
        assert_eq!(
            pointer(item, of_one),
            pointer(spec, &format!("/properties/address{of_one}"))
        );
    }
    assert_eq!(
        number(pointer(item, "/maxLength")),
        crate::api::MAX_ADDRESS_LEN as f64
    );
}

#[test]
fn publications_are_off_by_default_and_hostnames_are_a_bounded_set() {
    let crd = crd();
    let spec = spec_schema(&crd);
    for part in ["internal", "external"] {
        let publication = pointer(spec, &format!("/properties/{part}"));
        assert_eq!(pointer(publication, "/type"), "object", "{part}");
        assert_eq!(
            pointer(publication, "/properties/enabled/type"),
            "boolean",
            "{part}"
        );
        assert_eq!(
            pointer(publication, "/properties/enabled/default"),
            false,
            "{part}: off by default"
        );
        let hostnames = pointer(publication, "/properties/hostnames");
        assert_eq!(pointer(hostnames, "/type"), "array", "{part}");
        assert_eq!(pointer(hostnames, "/default"), &json!([]), "{part}");
        assert_eq!(number(pointer(hostnames, "/maxItems")), 32.0, "{part}");
        // Unique elements: the API server rejects a duplicate.
        assert_eq!(
            pointer(hostnames, "/x-kubernetes-list-type"),
            "set",
            "{part}"
        );
        assert_eq!(pointer(hostnames, "/items/type"), "string", "{part}");
        assert_eq!(
            number(pointer(hostnames, "/items/maxLength")),
            253.0,
            "{part}"
        );
    }
}

#[test]
fn a_hostname_follows_one_pattern_in_the_crd() {
    let crd = crd();
    let spec = spec_schema(&crd);
    // The same expression for both publications, and the one pinned here.
    let internal = pointer(
        spec,
        "/properties/internal/properties/hostnames/items/pattern",
    );
    let external = pointer(
        spec,
        "/properties/external/properties/hostnames/items/pattern",
    );
    assert_eq!(internal.as_str().unwrap(), HOSTNAME_PATTERN);
    assert_eq!(external, internal);
}

#[test]
fn six_cel_rules_guard_the_publications_the_target_the_addresses_and_the_routes() {
    let crd = crd();
    let rules = pointer(
        &crd,
        "/spec/versions/0/schema/openAPIV3Schema/x-kubernetes-validations",
    )
    .as_array()
    .unwrap();
    let rules_of = || {
        rules
            .iter()
            .map(|rule| {
                (
                    rule["rule"].as_str().unwrap().to_owned(),
                    rule["reason"].as_str().unwrap().to_owned(),
                )
            })
            .collect::<Vec<_>>()
    };
    assert_eq!(rules_of(), [
        (
            "(has(self.spec.internal) && self.spec.internal.enabled) || (has(self.spec.external) && self.spec.external.enabled)".to_owned(),
            "FieldValueRequired".to_owned(),
        ),
        (
            "(!has(self.spec.internal) || !self.spec.internal.enabled || (has(self.spec.internal.hostnames) && self.spec.internal.hostnames.size() >= 1)) && (!has(self.spec.external) || !self.spec.external.enabled || (has(self.spec.external.hostnames) && self.spec.external.hostnames.size() >= 1))".to_owned(),
            "FieldValueRequired".to_owned(),
        ),
        // A Service, addresses or routes: they are exclusive, and one field
        // is needed. A field that is there as `null` counts as one that is not.
        (
            "(has(self.spec.serviceRef) ? 1 : 0) + (has(self.spec.address) ? 1 : 0) + (has(self.spec.addresses) ? 1 : 0) + (has(self.spec.routes) ? 1 : 0) == 1".to_owned(),
            "FieldValueRequired".to_owned(),
        ),
        // A port of the routes leads to one Service.
        (
            "!has(self.spec.routes) || self.spec.routes.all(a, self.spec.routes.all(b, a.name == b.name || a.port != b.port))".to_owned(),
            "FieldValueInvalid".to_owned(),
        ),
        // Addresses publish inside only.
        (
            "(!has(self.spec.address) && !has(self.spec.addresses)) || !(has(self.spec.external) && self.spec.external.enabled)".to_owned(),
            "FieldValueForbidden".to_owned(),
        ),
        // Every address is an IP address: the API server checks no `format`.
        (
            "(!has(self.spec.address) || isIP(self.spec.address)) && (!has(self.spec.addresses) || self.spec.addresses.all(a, isIP(a)))".to_owned(),
            "FieldValueInvalid".to_owned(),
        ),
    ]);
    // The schema sorts the rules by their reason; the code lists them in
    // the order of the spec.
    let [_, _, target, one_port, inside_only, is_ip] = rules.as_slice() else {
        panic!("six rules: {rules:?}")
    };
    assert_eq!(
        target["message"],
        "exactly one of spec.serviceRef, spec.address, spec.addresses and spec.routes is required"
    );
    assert_eq!(
        inside_only["message"],
        "an Exposure with spec.address or spec.addresses publishes inside only: the external publication is not allowed with it"
    );
    assert_eq!(
        is_ip["message"],
        "every address of the spec is an IPv4 or an IPv6 address, and nothing else: no prefix, no zone, no port"
    );
    assert_eq!(
        one_port["message"],
        "no two routes of spec.routes share a port"
    );
    for rule in rules {
        assert!(!rule["message"].as_str().unwrap().is_empty(), "{rule}");
    }
}

#[test]
fn the_routes_are_a_bounded_map_by_name_and_no_two_share_a_port() {
    let crd = crd();
    let spec = spec_schema(&crd);
    // Absent by default, and nothing of the list is required: an Exposure
    // that names a Service has none.
    assert!(spec.get("required").is_none(), "{spec:#}");
    let routes = pointer(spec, "/properties/routes");
    assert_eq!(pointer(routes, "/type"), "array");
    assert_eq!(number(pointer(routes, "/minItems")), 1.0);
    assert_eq!(
        number(pointer(routes, "/maxItems")),
        crate::api::MAX_ROUTES as f64
    );
    // A map by name: the API server rejects a name twice, and a list merged
    // by `kubectl apply` keeps a route it does not name.
    assert_eq!(pointer(routes, "/x-kubernetes-list-type"), "map");
    assert_eq!(
        pointer(routes, "/x-kubernetes-list-map-keys"),
        &json!(["name"])
    );
    let item = pointer(routes, "/items/properties");
    // The name is a DNS label, as the name of a Service is.
    let name = pointer(item, "/name");
    assert_eq!(pointer(name, "/pattern"), crate::api::SERVICE_NAME_PATTERN);
    assert_eq!(number(pointer(name, "/minLength")), 1.0);
    assert_eq!(number(pointer(name, "/maxLength")), 63.0);
    // Two protocols, spelled as the spec spells them.
    let protocol = pointer(item, "/protocol");
    assert_eq!(pointer(protocol, "/type"), "string");
    assert_eq!(pointer(protocol, "/enum"), &json!(["HTTPS", "TCP"]));
    let port = pointer(item, "/port");
    assert_eq!(number(pointer(port, "/minimum")), 1.0);
    assert_eq!(number(pointer(port, "/maximum")), 65535.0);
    // The Service behind a route is what `spec.serviceRef` is.
    let service = pointer(item, "/serviceRef");
    let shorthand = pointer(spec, "/properties/serviceRef");
    for part in ["/type", "/required", "/properties"] {
        assert_eq!(pointer(service, part), pointer(shorthand, part), "{part}");
    }
    // Nothing of a route is optional. The schema sorts the names.
    assert_eq!(
        pointer(routes, "/items/required"),
        &json!(["name", "port", "protocol", "serviceRef"])
    );
}

#[test]
fn the_status_holds_a_line_per_route() {
    let crd = crd();
    let routes = pointer(
        &crd,
        "/spec/versions/0/schema/openAPIV3Schema/properties/status/properties/routes",
    );
    assert_eq!(pointer(routes, "/type"), "array");
    assert_eq!(pointer(routes, "/x-kubernetes-list-type"), "map");
    assert_eq!(
        pointer(routes, "/x-kubernetes-list-map-keys"),
        &json!(["name"])
    );
    assert_eq!(
        number(pointer(routes, "/maxItems")),
        crate::api::MAX_ROUTES as f64
    );
    let line = pointer(routes, "/items/required");
    assert_eq!(
        line,
        &json!(["message", "name", "port", "protocol", "ready", "reason"])
    );
    assert_eq!(pointer(routes, "/items/properties/ready/type"), "boolean");
    assert_eq!(
        pointer(routes, "/items/properties/protocol/enum"),
        &json!(["HTTPS", "TCP"])
    );
}

#[test]
fn the_hostnames_are_a_set_so_the_api_server_refuses_a_duplicate() {
    // Not a CEL rule: Kubernetes has no `unique()` in CEL, and the API
    // server refuses a CRD whose rules use it. A set is checked
    // structurally.
    let crd = crd();
    for publication in ["internal", "external"] {
        let hostnames = pointer(
            &crd,
            &format!(
                "/spec/versions/0/schema/openAPIV3Schema/properties/spec/properties/{publication}/properties/hostnames"
            ),
        );
        assert_eq!(hostnames["x-kubernetes-list-type"], json!("set"));
        assert_eq!(hostnames["maxItems"], json!(32));
    }
}

#[test]
fn printer_columns_read_the_status() {
    let crd = crd();
    let columns = pointer(&crd, "/spec/versions/0/additionalPrinterColumns")
        .as_array()
        .unwrap();
    let columns_of = || {
        columns
            .iter()
            .map(|column| {
                (
                    column["name"].as_str().unwrap(),
                    column["jsonPath"].as_str().unwrap(),
                )
            })
            .collect::<Vec<_>>()
    };
    assert_eq!(
        columns_of(),
        [
            ("Internal", ".status.internal"),
            ("External", ".status.external"),
            ("Ready", ".status.conditions[?(@.type==\"Ready\")].status"),
        ]
    );
}
