//! The `IngressRouteTCP` of a TCP route, the `IngressRoute` of an HTTPS
//! route of `spec.routes`, and the names of their objects.

use serde_json::{Value, json};

use crate::config::{EntryPoints, Renderer, RoutesConfig, TlsConfig, TlsMode};
use crate::model::{
    ExposureModel, Hostname, Owner, Protocol, Publication, Route, Scope, Service, Target,
};
use crate::renderer::traefik;
use crate::renderer::{ANNOTATION_OWNER, LABEL_MANAGED_BY, LABEL_SCOPE, MANAGED_BY};

const HOSTS: [&str; 2] = ["git.example.com", "git.home.example.com"];

fn owner() -> Owner {
    Owner {
        cluster: "home-1".to_owned(),
        namespace: "git".to_owned(),
        name: "git".to_owned(),
        uid: "5d5a".to_owned(),
    }
}

fn web() -> Route {
    Route {
        name: "web".to_owned(),
        protocol: Protocol::Https,
        port: 443,
        service: Service::new("forgejo", 3000).unwrap(),
    }
}

fn ssh() -> Route {
    Route {
        name: "ssh".to_owned(),
        protocol: Protocol::Tcp,
        port: 22,
        service: Service::new("forgejo-ssh", 22).unwrap(),
    }
}

fn publication() -> Publication {
    Publication {
        scope: Scope::Internal,
        hostnames: HOSTS
            .iter()
            .map(|hostname| Hostname::parse(hostname).unwrap())
            .collect(),
    }
}

fn model(target: Target) -> ExposureModel {
    ExposureModel {
        owner: owner(),
        target,
        publications: vec![publication()],
    }
}

fn routes() -> RoutesConfig {
    RoutesConfig {
        renderer: Renderer::Traefik,
        entry_points: EntryPoints {
            internal: "private".to_owned(),
            external: "public".to_owned(),
        },
        tls: TlsConfig {
            internal: Some(TlsMode::resolver("internal-ca")),
            external: None,
        },
        tcp: Default::default(),
    }
}

fn rendered(object: impl serde::Serialize) -> Value {
    serde_json::to_value(object).expect("the object serializes")
}

#[test]
fn a_tcp_route_is_an_ingressroutetcp_that_takes_every_connection() {
    let model = model(Target::Routes(vec![web(), ssh()]));
    let route = rendered(traefik::render_tcp(&model, &ssh(), Scope::Internal, "ssh"));

    assert_eq!(route["apiVersion"], "traefik.io/v1alpha1");
    assert_eq!(route["kind"], "IngressRouteTCP");
    assert_eq!(route["metadata"]["name"], "git-ssh-internal");
    assert_eq!(route["metadata"]["namespace"], "git");
    assert_eq!(route["metadata"]["labels"][LABEL_MANAGED_BY], MANAGED_BY);
    assert_eq!(route["metadata"]["labels"][LABEL_SCOPE], "internal");
    assert_eq!(
        route["metadata"]["annotations"][ANNOTATION_OWNER],
        "home-1/git/git/5d5a"
    );
    assert_eq!(
        route["metadata"]["ownerReferences"][0]["name"], "git",
        "the object is collected with its Exposure"
    );
    assert_eq!(
        route["spec"],
        json!({
            "entryPoints": ["ssh"],
            "routes": [{
                "match": "HostSNI(`*`)",
                "services": [{ "name": "forgejo-ssh", "port": 22 }],
            }],
        })
    );
    // No `kind` in a TCP route or in its Service: the CRD declares none.
    assert!(
        route["spec"]["routes"][0].get("kind").is_none(),
        "{route:#}"
    );
    assert!(
        route["spec"]["routes"][0]["services"][0]
            .get("kind")
            .is_none()
    );
    // No TLS: the connection passes through as it is.
    assert!(route["spec"].get("tls").is_none(), "{route:#}");
    // No hostname in the rule: a plain connection offers none.
    assert!(!route.to_string().contains(HOSTS[0]));
}

#[test]
fn the_https_route_of_a_list_is_the_route_of_the_shorthand_under_another_name() {
    let listed = model(Target::Routes(vec![web(), ssh()]));
    let shorthand = model(Target::Service(Service::new("forgejo", 3000).unwrap()));
    let of_list =
        traefik::render_https_route(&listed, &web(), &publication(), "private", &routes());
    let of_shorthand = traefik::render_route(&shorthand, &publication(), &routes());
    assert_eq!(
        rendered(&of_list)["spec"],
        rendered(&of_shorthand)["spec"],
        "the same rule, the same entry point, the same TLS"
    );
    assert_eq!(
        rendered(&of_list)["spec"]["routes"][0]["match"],
        json!("Host(`git.example.com`) || Host(`git.home.example.com`)")
    );
    assert_eq!(of_list.metadata.name, Some("git-web-internal".to_owned()));
    assert_eq!(
        of_shorthand.metadata.name,
        Some("git-internal".to_owned()),
        "the names of before are not changed"
    );
}

#[test]
fn the_same_route_renders_the_same_object() {
    let model = model(Target::Routes(vec![web(), ssh()]));
    let first = rendered(traefik::render_tcp(&model, &ssh(), Scope::Internal, "ssh"));
    let second = rendered(traefik::render_tcp(&model, &ssh(), Scope::Internal, "ssh"));
    assert_eq!(first, second);
    // The scope is in the name and in the labels.
    let outside = rendered(traefik::render_tcp(
        &model,
        &ssh(),
        Scope::External,
        "ssh-public",
    ));
    assert_eq!(outside["metadata"]["name"], "git-ssh-external");
    assert_eq!(outside["metadata"]["labels"][LABEL_SCOPE], "external");
    assert_eq!(outside["spec"]["entryPoints"], json!(["ssh-public"]));
}

#[test]
fn the_name_of_the_object_of_a_route_is_its_route_and_its_scope() {
    assert_eq!(
        traefik::route_object_name("git", "ssh", Scope::Internal),
        "git-ssh-internal"
    );
    assert_eq!(
        traefik::route_object_name("git", "ssh", Scope::External),
        "git-ssh-external"
    );
    // Two routes, two objects.
    assert_ne!(
        traefik::route_object_name("git", "web", Scope::Internal),
        traefik::route_object_name("git", "ssh", Scope::Internal)
    );
    // The shorthand keeps its names.
    assert_eq!(traefik::object_name("git", Scope::Internal), "git-internal");
}

#[test]
fn a_long_name_keeps_its_head_and_a_digest_of_the_whole() {
    let long = "a".repeat(250);
    let name = traefik::route_object_name(&long, "ssh", Scope::Internal);
    assert_eq!(name.len(), 253);
    assert!(name.ends_with("-internal"), "{name}");
    assert!(name.starts_with("aaaa"), "{name}");
    assert_eq!(
        name,
        traefik::route_object_name(&long, "ssh", Scope::Internal),
        "stable: the same inputs give the same name"
    );
    // Two long names that share their head stay apart.
    let other = format!("{}b", "a".repeat(249));
    assert_ne!(
        name,
        traefik::route_object_name(&other, "ssh", Scope::Internal)
    );
    // And two routes of one long name.
    assert_ne!(
        name,
        traefik::route_object_name(&long, "web", Scope::Internal)
    );
}

#[test]
fn the_kinds_and_the_plurals_are_those_of_traefik() {
    assert_eq!(traefik::KIND, "IngressRoute");
    assert_eq!(traefik::PLURAL, "ingressroutes");
    assert_eq!(traefik::TCP_KIND, "IngressRouteTCP");
    assert_eq!(traefik::TCP_PLURAL, "ingressroutetcps");
    assert_eq!(traefik::API_VERSION, "traefik.io/v1alpha1");
    assert_eq!(traefik::TCP_MATCH, "HostSNI(`*`)");
}
