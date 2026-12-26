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
    // Said, not checked: the API server does not check a `format`. The model parses it.
    assert_eq!(pointer(address, "/format"), "ip");
    assert_eq!(
        number(pointer(address, "/maxLength")),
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
fn four_cel_rules_guard_the_publications_and_the_target() {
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
        // A Service or an address: the two are exclusive, and one is needed.
        // A field that is there as `null` counts as one that is not.
        (
            "has(self.spec.serviceRef) != has(self.spec.address)".to_owned(),
            "FieldValueRequired".to_owned(),
        ),
        // An address publishes inside only.
        (
            "!has(self.spec.address) || !(has(self.spec.external) && self.spec.external.enabled)".to_owned(),
            "FieldValueForbidden".to_owned(),
        ),
    ]);
    let last = rules.last().expect("the rule of the address");
    assert_eq!(
        last["message"],
        "an Exposure with spec.address publishes inside only: the external publication is not allowed with it"
    );
    for rule in rules {
        assert!(!rule["message"].as_str().unwrap().is_empty(), "{rule}");
    }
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
