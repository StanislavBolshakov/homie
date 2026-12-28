use serde_json::{Value, json};

use crate::config::{EntryPoints, Renderer, RoutesConfig, TlsConfig, TlsMode};
use crate::model::{ExposureModel, Hostname, Owner, Publication, Scope, Service, Target};
use crate::renderer::traefik::{self, IngressRoute};
use crate::renderer::{ANNOTATION_OWNER, LABEL_MANAGED_BY, LABEL_SCOPE};

const HOST: &str = "git.home.example.com";
const OTHER: &str = "git.example.com";

fn model() -> ExposureModel {
    ExposureModel {
        owner: Owner {
            cluster: "home-1".to_owned(),
            namespace: "git".to_owned(),
            name: "git".to_owned(),
            uid: "5d5a".to_owned(),
        },
        target: Target::Service(Service::new("forgejo", 3000).unwrap()),
        publications: vec![
            Publication {
                scope: Scope::Internal,
                hostnames: [HOST, OTHER]
                    .iter()
                    .map(|hostname| Hostname::parse(hostname).unwrap())
                    .collect(),
            },
            Publication {
                scope: Scope::External,
                hostnames: vec![Hostname::parse(OTHER).unwrap()],
            },
        ],
    }
}

fn routes(tls: TlsConfig) -> RoutesConfig {
    RoutesConfig {
        renderer: Renderer::Traefik,
        entry_points: EntryPoints {
            internal: "private".to_owned(),
            external: "public".to_owned(),
        },
        tls,
        tcp: Default::default(),
    }
}

fn json(route: &IngressRoute) -> Value {
    serde_json::to_value(route).expect("the route serializes")
}

fn the_example() -> RoutesConfig {
    routes(TlsConfig {
        internal: Some(TlsMode::SecretName {
            secret_name: "wildcard-home-example-com".to_owned(),
        }),
        external: Some(TlsMode::Resolver {
            resolver: "letsencrypt".to_owned(),
        }),
    })
}

#[test]
fn the_internal_route_of_the_providers_doc() {
    let model = model();
    let route = traefik::render_route(&model, &model.publications[0], &the_example());
    assert_eq!(
        json(&route),
        json!({
            "apiVersion": "traefik.io/v1alpha1",
            "kind": "IngressRoute",
            "metadata": {
                "name": "git-internal",
                "namespace": "git",
                "labels": {
                    "app.kubernetes.io/managed-by": "homie",
                    "homie.twistedminds.ru/scope": "internal"
                },
                "annotations": {
                    "homie.twistedminds.ru/owner": "home-1/git/git/5d5a"
                },
                "ownerReferences": [{
                    "apiVersion": "homie.twistedminds.ru/v1alpha1",
                    "kind": "Exposure",
                    "name": "git",
                    "uid": "5d5a",
                    "controller": true,
                    "blockOwnerDeletion": true
                }]
            },
            "spec": {
                "entryPoints": ["private"],
                "routes": [{
                    "kind": "Rule",
                    "match": "Host(`git.home.example.com`) || Host(`git.example.com`)",
                    "services": [{ "kind": "Service", "name": "forgejo", "port": 3000 }]
                }],
                "tls": { "secretName": "wildcard-home-example-com" }
            }
        })
    );
}

#[test]
fn the_external_route_binds_to_the_external_entry_point_only() {
    let model = model();
    let route = traefik::render_route(&model, &model.publications[1], &the_example());
    let json = json(&route);
    assert_eq!(json["metadata"]["name"], "git-external");
    assert_eq!(json["metadata"]["labels"][LABEL_SCOPE], "external");
    assert_eq!(json["spec"]["entryPoints"], json!(["public"]));
    assert_eq!(
        json["spec"]["routes"][0]["match"],
        "Host(`git.example.com`)"
    );
    assert_eq!(
        json["spec"]["tls"],
        json!({ "certResolver": "letsencrypt" })
    );
}

#[test]
fn every_object_carries_the_labels_that_make_it_ours() {
    let model = model();
    for publication in &model.publications {
        let metadata =
            json(&traefik::render_route(&model, publication, &the_example()))["metadata"].clone();
        assert_eq!(metadata["labels"][LABEL_MANAGED_BY], "homie");
        assert_eq!(
            metadata["annotations"][ANNOTATION_OWNER],
            "home-1/git/git/5d5a"
        );
        assert_eq!(metadata["namespace"], "git");
    }
}

#[test]
fn a_route_has_exactly_one_entry_point() {
    // Without entry points a route binds to all of them.
    let model = model();
    for tls in [TlsConfig::default(), the_example().tls] {
        for publication in &model.publications {
            let entry_points = traefik::render_route(&model, publication, &routes(tls.clone()))
                .spec
                .entry_points;
            assert_eq!(entry_points.len(), 1, "for {:?}", publication.scope);
            assert!(!entry_points[0].is_empty());
        }
    }
}

#[test]
fn tls_follows_the_configuration() {
    let model = model();
    let publication = &model.publications[0];
    let tls_of = |internal: Option<TlsMode>| {
        let route = traefik::render_route(
            &model,
            publication,
            &routes(TlsConfig {
                internal,
                external: None,
            }),
        );
        json(&route)["spec"]["tls"].clone()
    };
    // An absent section is plain HTTP: no tls block at all, not an empty one.
    assert_eq!(tls_of(None), Value::Null);
    assert_eq!(
        tls_of(Some(TlsMode::SecretName {
            secret_name: "cert".to_owned()
        })),
        json!({ "secretName": "cert" })
    );
    assert_eq!(
        tls_of(Some(TlsMode::Resolver {
            resolver: "le".to_owned()
        })),
        json!({ "certResolver": "le" })
    );
    // The default certificate of Traefik is an empty block.
    assert_eq!(tls_of(Some(TlsMode::Default)), json!({}));
}

#[test]
fn the_same_input_gives_the_same_bytes() {
    let model = model();
    let routes = the_example();
    let first = serde_json::to_vec(&traefik::render_route(
        &model,
        &model.publications[0],
        &routes,
    ))
    .unwrap();
    let second = serde_json::to_vec(&traefik::render_route(
        &model,
        &model.publications[0],
        &routes,
    ))
    .unwrap();
    assert_eq!(first, second);
    // The configuration decides: another entry point, another object.
    let mut other = the_example();
    other.entry_points.internal = "web".to_owned();
    let third = serde_json::to_vec(&traefik::render_route(
        &model,
        &model.publications[0],
        &other,
    ))
    .unwrap();
    assert_ne!(first, third);
}

#[test]
fn the_host_rule_lists_the_names_in_the_order_of_the_spec() {
    let hostnames = |names: &[&str]| {
        names
            .iter()
            .map(|name| Hostname::parse(name).unwrap())
            .collect::<Vec<_>>()
    };
    assert_eq!(
        traefik::host_rule(&hostnames(&["a.example.com"])),
        "Host(`a.example.com`)"
    );
    assert_eq!(
        traefik::host_rule(&hostnames(&[
            "b.example.com",
            "a.example.com",
            "c.example.com"
        ])),
        "Host(`b.example.com`) || Host(`a.example.com`) || Host(`c.example.com`)"
    );
}

#[test]
fn object_names_are_the_exposure_and_the_scope() {
    assert_eq!(traefik::object_name("git", Scope::Internal), "git-internal");
    assert_eq!(traefik::object_name("git", Scope::External), "git-external");
    let longest = "a".repeat(crate::renderer::MAX_NAME_LEN - "-internal".len());
    assert_eq!(traefik::object_name(&longest, Scope::Internal).len(), 253);
}

#[test]
#[should_panic(expected = "a route is rendered for a Service")]
fn a_route_is_rendered_for_a_service_alone() {
    // An Exposure that names an address has no route, and none is rendered.
    // The controller never asks for one: it takes `records_only` for an
    // address. The panic is the guard of the contract, and says so.
    let mut model = model();
    model.target = Target::Addresses(vec![std::net::IpAddr::V4(std::net::Ipv4Addr::new(
        192, 0, 2, 10,
    ))]);
    let _ = traefik::render_route(&model, &model.publications[0], &the_example());
}

#[test]
fn a_long_name_is_shortened_apart_from_its_neighbours() {
    let long = "a".repeat(253);
    for (scope, suffix) in [
        (Scope::Internal, "-internal"),
        (Scope::External, "-external"),
    ] {
        let name = traefik::object_name(&long, scope);
        assert_eq!(name.len(), 253);
        assert!(name.ends_with(suffix), "{name}");
        assert!(
            name.chars()
                .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-' || c == '.')
        );
    }
    // Two names that differ only after the cut stay apart.
    let first = traefik::object_name(&format!("{long}1"), Scope::Internal);
    let second = traefik::object_name(&format!("{long}2"), Scope::Internal);
    assert_ne!(first, second);
    assert_eq!(
        traefik::object_name(&format!("{long}1"), Scope::Internal),
        first
    );
}
