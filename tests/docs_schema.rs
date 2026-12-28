//! The schema table of the API document, against the CRD of the code: the
//! bounds, the pattern of a hostname, the kind of the lists, and the six
//! rules of CEL.

use std::path::Path;

use serde_json::{Value, json};

const ROOT: &str = env!("CARGO_MANIFEST_DIR");

fn read(relative: &str) -> String {
    let path = Path::new(ROOT).join(relative);
    std::fs::read_to_string(&path).unwrap_or_else(|error| panic!("{}: {error}", path.display()))
}

/// The whole text of a section: from the heading to the next one of the same
/// or higher level.
fn section(text: &str, heading: &str) -> String {
    let level = heading.chars().take_while(|c| *c == '#').count();
    let from = text
        .find(heading)
        .unwrap_or_else(|| panic!("{heading}: no such heading"));
    let rest = &text[from + heading.len()..];
    let until = ["\n#"]
        .iter()
        .filter_map(|marker| rest.find(marker))
        .filter(|at| {
            // A heading of the same level or higher: `###` ends a `##`.
            rest[at + 1..]
                .lines()
                .next()
                .is_some_and(|line| line.chars().take_while(|c| *c == '#').count() <= level)
        })
        .min();
    let mut taken = text[from..].to_owned();
    if let Some(at) = until {
        taken.truncate(heading.len() + at);
    }
    taken
}

/// The rows of the first table of `text`, split into trimmed cells without
/// their backticks. Prose before the table is skipped.
fn table(text: &str) -> Vec<Vec<String>> {
    let mut rows = Vec::new();
    let mut in_table = false;
    for line in text.lines().map(str::trim) {
        if line.starts_with('|') {
            in_table = true;
            if line.contains("---") {
                continue;
            }
            rows.push(
                line.trim_matches('|')
                    .split('|')
                    .map(|cell| cell.trim().replace('`', ""))
                    .collect::<Vec<_>>(),
            );
        } else if in_table {
            break;
        }
    }
    assert!(
        !rows.is_empty(),
        "no table in: {}",
        &text[..200.min(text.len())]
    );
    rows
}

/// The schema table of the API document says what the CRD of the code says:
/// the bounds, the pattern of a hostname, the kind of the lists, and the
/// six rules of CEL.
#[test]
fn the_schema_table_of_the_api_document_is_the_crd_of_the_code() {
    use homie::api::{MAX_ADDRESS_LEN, MAX_ADDRESSES, MAX_HOSTNAMES, MAX_ROUTES, crd_json};

    let crd: Value = serde_json::from_str(&crd_json().expect("the CRD prints")).expect("JSON");
    let spec = &crd["spec"]["versions"][0]["schema"]["openAPIV3Schema"]["properties"]["spec"]["properties"];

    let rows = table(&section(&read("docs/design/02-api.md"), "## 1. Schema"));
    let row = |path: &str| -> String {
        rows.iter()
            .find(|cells| cells[0] == path)
            .unwrap_or_else(|| panic!("{path}: no row of the schema"))
            .iter()
            .skip(1)
            .cloned()
            .collect::<Vec<_>>()
            .join(" | ")
    };

    let address = row("spec.address");
    assert_eq!(
        spec["address"]["maxLength"],
        json!(MAX_ADDRESS_LEN as u64),
        "the bound of an address"
    );
    assert!(address.contains(&MAX_ADDRESS_LEN.to_string()), "{address}");
    assert!(address.contains("format: ip"), "{address}");
    assert_eq!(spec["address"]["format"], json!("ip"));

    // The list of addresses: the bounds of the schema, and a set whose
    // elements are said to be what `spec.address` is.
    let addresses = row("spec.addresses");
    let list = &spec["addresses"];
    assert_eq!(list["type"], json!("array"));
    assert_eq!(list["minItems"], json!(1));
    assert_eq!(list["maxItems"], json!(MAX_ADDRESSES as u64));
    assert_eq!(list["x-kubernetes-list-type"], json!("set"));
    assert!(addresses.contains("1 to 32"), "{addresses}");
    assert!(
        addresses.contains("x-kubernetes-list-type: set"),
        "{addresses}"
    );
    for said in ["/type", "/format", "/maxLength"] {
        assert_eq!(list["items"][said], spec["address"][said], "{said}");
    }
    // The list of routes: a map by name, with the bounds of the schema,
    // whose Service is said to be what `spec.serviceRef` is.
    let routes = row("spec.routes");
    let list = &spec["routes"];
    assert_eq!(list["type"], json!("array"));
    assert_eq!(list["minItems"], json!(1));
    assert_eq!(list["maxItems"], json!(MAX_ROUTES as u64));
    assert_eq!(list["x-kubernetes-list-type"], json!("map"));
    assert_eq!(list["x-kubernetes-list-map-keys"], json!(["name"]));
    assert!(routes.contains("1 to 32"), "{routes}");
    assert!(routes.contains("x-kubernetes-list-type: map"), "{routes}");
    assert!(routes.contains("no two routes share a port"), "{routes}");
    for said in ["/type", "/required", "/properties"] {
        assert_eq!(
            list["items"]["properties"]["serviceRef"][said], spec["serviceRef"][said],
            "{said}"
        );
    }
    assert_eq!(
        list["items"]["properties"]["protocol"]["enum"],
        json!(["HTTPS", "TCP"])
    );
    // The four fields of the target are exclusive, in the document.
    for path in [
        "spec.serviceRef",
        "spec.address",
        "spec.addresses",
        "spec.routes",
    ] {
        assert!(row(path).contains("Exactly one of"), "{path}");
    }

    for path in ["spec.internal.hostnames", "spec.external.hostnames"] {
        let said = row(path);
        let key = path.split('.').nth(1).expect("internal or external");
        let hostnames = &spec[key]["properties"]["hostnames"];
        assert_eq!(hostnames["maxItems"], json!(MAX_HOSTNAMES as u64));
        assert_eq!(hostnames["x-kubernetes-list-type"], json!("set"));
        let item = &hostnames["items"];
        assert_eq!(item["maxLength"], json!(253), "the longest hostname");
        assert_eq!(
            item["pattern"],
            json!("^[a-z0-9]([a-z0-9-]{0,61}[a-z0-9])?(\\.[a-z0-9]([a-z0-9-]{0,61}[a-z0-9])?)*$")
        );
        if said.contains("same as internal") {
            // The row of the external list defers to the row of the internal
            // one: the bounds are said there, once.
            let internal = row("spec.internal.hostnames");
            assert!(internal.contains(&MAX_HOSTNAMES.to_string()), "{internal}");
            assert!(
                internal.contains("x-kubernetes-list-type: set"),
                "{internal}"
            );
        } else {
            assert!(said.contains(&MAX_HOSTNAMES.to_string()), "{said}");
            assert!(said.contains("x-kubernetes-list-type: set"), "{said}");
        }
    }

    // The text of a hostname, and the rule of the Service name.
    let schema_text = section(&read("docs/design/02-api.md"), "## 1. Schema");
    assert!(schema_text.contains("1 to 253 characters"));
    assert!(schema_text.contains("1 to 63 characters"));

    let port = row("spec.serviceRef");
    assert!(port.contains("from 1 to 65535"), "{port}");
    let service_ref = &spec["serviceRef"];
    assert_eq!(service_ref["properties"]["port"]["minimum"], json!(1.0));
    assert_eq!(service_ref["properties"]["port"]["maximum"], json!(65535.0));
    assert_eq!(service_ref["properties"]["name"]["maxLength"], json!(63));

    // Six rules of CEL, said and held: the last says that every address is
    // an IP address, as the document does, and one says that a port of the
    // routes leads to one Service.
    let validations =
        crd["spec"]["versions"][0]["schema"]["openAPIV3Schema"]["x-kubernetes-validations"]
            .as_array()
            .expect("the rules of CEL");
    assert_eq!(validations.len(), 6, "the rules of the CRD");
    assert!(schema_text.contains("Six CEL rules"));
    assert!(schema_text.contains("every address is an IPv4 or an IPv6 address"));
    assert!(
        schema_text.contains("no two routes of `spec.routes` share a port"),
        "{schema_text}"
    );
}
