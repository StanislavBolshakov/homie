//! The objects the renderer makes against the fields the CRD of Traefik
//! declares, in `tests/fixtures/traefik-v3.8.3-fields.txt`. The API server
//! refuses an apply that names a field its schema does not declare: a route
//! made of such a field is never made. The tests of the renderer pin the
//! objects; what they are pinned to is held to Traefik here.

mod common;

use std::collections::BTreeSet;

use common::pass::{CLUSTER, exposure, exposure_with_routes};
use homie::api::convert::to_model;
use homie::config::Config;
use homie::model::Scope;
use homie::renderer::traefik;
use serde_json::{Value, json};

const FIELDS: &str = include_str!("fixtures/traefik-v3.8.3-fields.txt");

/// The file, as `(kind, path)`.
fn declared() -> BTreeSet<(&'static str, &'static str)> {
    FIELDS
        .lines()
        .filter(|line| !line.starts_with('#'))
        .map(|line| {
            let (kind, path) = line.split_once(' ').expect("a kind and a path");
            (kind, path)
        })
        .collect()
}

/// Every field of `value` in the form of the file: the path of each key,
/// with `@` for an element of a list.
fn fields<'a>(kind: &'a str, value: &Value, path: &str, found: &mut BTreeSet<(&'a str, String)>) {
    match value {
        Value::Object(map) => {
            for (key, value) in map {
                let at = format!("{path}/{key}");
                found.insert((kind, at.clone()));
                fields(kind, value, &at, found);
            }
        }
        Value::Array(items) => {
            for item in items {
                fields(kind, item, &format!("{path}/@"), found);
            }
        }
        _ => {}
    }
}

/// The configuration with `tls` as the part of the TLS of the internal
/// publication.
fn config(tls: &str) -> Config {
    let text = format!(
        "clusterId: {CLUSTER}\ndriftIntervalSeconds: 600\ninternalVip: 127.0.0.1\nroutes:\n  entryPoints: {{ internal: private, external: public }}\n{tls}"
    );
    serde_saphyr::from_str(&text).expect("the configuration parses")
}

/// Every object the renderer makes, with its kind: each shape of an
/// Exposure, in both scopes, under each mode of TLS.
fn objects() -> Vec<(&'static str, Value)> {
    const TLS: [(&str, &str); 4] = [
        ("", ""),
        (
            "resolver",
            "  tls: { internal: { resolver: internal-ca } }\n",
        ),
        (
            "secretName",
            "  tls: { internal: { secretName: wildcard } }\n",
        ),
        ("default", "  tls: { internal: { default: true } }\n"),
    ];
    const NAME: &str = "git.example.com";
    let shorthand = to_model(&exposure(&[NAME], &[NAME]), CLUSTER).expect("the model");
    let listed = to_model(&exposure_with_routes(&[NAME], &[NAME]), CLUSTER).expect("the model");
    let mut objects = Vec::new();
    for (_, tls) in TLS {
        let config = config(tls);
        for scope in [Scope::Internal, Scope::External] {
            let one = shorthand.publication(scope).expect("the publication is on");
            objects.push((
                traefik::KIND,
                json!(traefik::render_route(&shorthand, one, &config.routes)),
            ));
            let one = listed.publication(scope).expect("the publication is on");
            let (https, tcp) = (&listed.target.routes()[0], &listed.target.routes()[1]);
            objects.push((
                traefik::KIND,
                json!(traefik::render_https_route(
                    &listed,
                    https,
                    one,
                    "private",
                    &config.routes
                )),
            ));
            objects.push((
                traefik::TCP_KIND,
                json!(traefik::render_tcp(&listed, tcp, scope, "ssh")),
            ));
        }
    }
    objects
}

#[test]
fn every_object_the_renderer_makes_names_fields_the_crd_of_traefik_declares() {
    let declared = declared();
    let mut undeclared = BTreeSet::new();
    let mut read = 0;
    for (kind, object) in objects() {
        let mut found = BTreeSet::new();
        fields(kind, &object["spec"], "/spec", &mut found);
        assert!(
            found.len() >= 6,
            "{kind}: {} fields were read from the object",
            found.len()
        );
        read += found.len();
        undeclared.extend(
            found
                .into_iter()
                .filter(|(kind, path)| !declared.contains(&(*kind, path.as_str()))),
        );
    }
    assert!(
        declared.len() >= 100,
        "{} fields in the file",
        declared.len()
    );
    assert!(read >= 150, "{} fields were read from the objects", read);
    assert!(
        undeclared.is_empty(),
        "not declared in the CRD of Traefik: {undeclared:?}"
    );
}
