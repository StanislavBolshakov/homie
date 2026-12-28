use kube::Resource;
use kube::core::DynamicObject;
use serde_json::{Value, json};

use crate::api::{
    Exposure, ExposureSpec, Protocol, Publication, ServiceRef, SpecHostname, SpecRoute,
};
use crate::config::{EntryPoints, Renderer, RoutesConfig, TcpConfig, TcpPort};
use crate::controller::triggers::Affected;
use crate::renderer::{ANNOTATION_OWNER, LABEL_MANAGED_BY, LABEL_SCOPE, MANAGED_BY};

const HOST: &str = "git.example.com";

fn entry_points() -> EntryPoints {
    EntryPoints {
        internal: "private".to_owned(),
        external: "public".to_owned(),
    }
}

fn object(value: Value) -> DynamicObject {
    serde_json::from_value(value).expect("a dynamic object")
}

/// An Exposure that publishes `internal` inside and `external` outside.
fn exposure(name: &str, internal: &[&str], external: &[&str]) -> Exposure {
    let publication = |names: &[&str]| Publication {
        enabled: !names.is_empty(),
        hostnames: names
            .iter()
            .map(|hostname| SpecHostname::new(*hostname))
            .collect(),
    };
    let mut exposure = Exposure::new(
        name,
        ExposureSpec {
            service_ref: Some(ServiceRef {
                name: "forgejo".to_owned(),
                port: 3000,
            }),
            address: None,
            addresses: None,
            routes: None,
            internal: publication(internal),
            external: publication(external),
        },
    );
    exposure.meta_mut().namespace = Some("git".to_owned());
    exposure
}

fn route(entry_points: Option<Vec<&str>>, r#match: &str) -> Value {
    let mut route = json!({
        "apiVersion": "traefik.io/v1alpha1",
        "kind": "IngressRoute",
        "metadata": { "name": "x", "namespace": "git" },
        "spec": { "routes": [{ "match": r#match }] },
    });
    if let Some(entry_points) = entry_points {
        route["spec"]["entryPoints"] = json!(entry_points);
    }
    route
}

fn ours(entry_points: Option<Vec<&str>>, identity: &str) -> Value {
    let mut route = route(entry_points, "Host(`git.example.com`)");
    route["metadata"]["labels"] = json!({ LABEL_MANAGED_BY: MANAGED_BY, LABEL_SCOPE: "internal" });
    route["metadata"]["annotations"] = json!({ ANNOTATION_OWNER: identity });
    route
}

fn git() -> Affected {
    Affected {
        namespace: "git".to_owned(),
        name: "git".to_owned(),
    }
}

/// The Exposures a route that reads as JSON concerns.
fn affected(
    route: &DynamicObject,
    cluster: &str,
    entry_points: &EntryPoints,
    exposures: &[&Exposure],
) -> Vec<Affected> {
    crate::controller::triggers::affected(route, cluster, entry_points, exposures)
        .expect("a route reads as JSON")
}

#[test]
fn a_route_of_homie_triggers_its_exposure() {
    let route = ours(Some(vec!["private"]), "home-1/git/git/uid-1");
    assert_eq!(
        affected(&object(route), "home-1", &entry_points(), &[]),
        vec![git()]
    );
}

#[test]
fn the_owner_identity_must_be_complete_and_of_this_cluster() {
    for identity in [
        "home-2/git/git/uid-1",
        "home-1/git/git",
        "home-1/git/git/",
        "git",
    ] {
        let route = ours(Some(vec!["private"]), identity);
        assert!(
            affected(&object(route), "home-1", &entry_points(), &[]).is_empty(),
            "{identity}"
        );
    }
}

#[test]
fn a_foreign_route_triggers_every_exposure_whose_hostname_it_answers() {
    let inside = exposure("inside", &[HOST], &[]);
    let other = exposure("other", &["ci.example.com"], &[]);
    let exposures = [&inside, &other];
    let foreign = route(
        Some(vec!["private"]),
        "Host(`git.example.com`) || Host(`else.example.com`)",
    );
    assert_eq!(
        affected(&object(foreign), "home-1", &entry_points(), &exposures),
        vec![Affected {
            namespace: "git".to_owned(),
            name: "inside".to_owned()
        }]
    );
}

#[test]
fn only_the_entry_point_of_the_publication_counts() {
    let inside = exposure("git", &[HOST], &[]);
    let outside = exposure("git", &[], &[HOST]);
    let public = route(Some(vec!["public"]), "Host(`git.example.com`)");
    assert!(
        affected(
            &object(public.clone()),
            "home-1",
            &entry_points(),
            &[&inside]
        )
        .is_empty()
    );
    assert_eq!(
        affected(&object(public), "home-1", &entry_points(), &[&outside]),
        vec![git()]
    );
    let every = route(None, "Host(`git.example.com`)");
    assert_eq!(
        affected(
            &object(every.clone()),
            "home-1",
            &entry_points(),
            &[&inside]
        ),
        vec![git()]
    );
    assert_eq!(
        affected(&object(every), "home-1", &entry_points(), &[&outside]),
        vec![git()]
    );
}

#[test]
fn a_route_that_names_nothing_of_ours_triggers_nobody() {
    let inside = exposure("git", &[HOST], &[]);
    let foreign = route(Some(vec!["private"]), "Host(`other.example.com`)");
    assert!(affected(&object(foreign), "home-1", &entry_points(), &[&inside]).is_empty());
    // A wildcard claims names HOMIE cannot enumerate: nobody is woken for it.
    let wildcard = route(Some(vec!["private"]), "Host(`*.example.com`)");
    assert!(affected(&object(wildcard), "home-1", &entry_points(), &[&inside]).is_empty());
}

#[test]
fn a_publication_that_is_off_is_not_triggered() {
    let off = exposure("git", &[], &[]);
    let foreign = route(Some(vec!["private"]), "Host(`git.example.com`)");
    assert!(affected(&object(foreign), "home-1", &entry_points(), &[&off]).is_empty());
}

#[test]
fn an_exposure_that_names_an_address_is_triggered_like_any_other() {
    // The hostname of a records-only Exposure is claimed and skipped as any
    // other: a foreign route that takes it must wake the Exposure.
    let mut addressed = exposure("prx", &[HOST], &[]);
    addressed.spec.service_ref = None;
    addressed.spec.address = Some(crate::api::SpecAddress::new("192.0.2.10"));
    let foreign = route(Some(vec!["private"]), "Host(`git.example.com`)");
    assert_eq!(
        affected(&object(foreign), "home-1", &entry_points(), &[&addressed]),
        vec![Affected {
            namespace: "git".to_owned(),
            name: "prx".to_owned()
        }]
    );

    // The route of HOMIE over such an Exposure wakes it by its owner too.
    let own = ours(Some(vec!["private"]), "home-1/git/prx/uid-2");
    assert_eq!(
        affected(&object(own), "home-1", &entry_points(), &[&addressed]),
        vec![Affected {
            namespace: "git".to_owned(),
            name: "prx".to_owned()
        }]
    );
}

/// The site: TCP on 22 through `ssh`, and on 2222 through `other`.
fn site() -> RoutesConfig {
    RoutesConfig {
        renderer: Renderer::Traefik,
        entry_points: entry_points(),
        tls: Default::default(),
        tcp: TcpConfig {
            internal: vec![
                TcpPort {
                    port: 22,
                    entry_point: "ssh".to_owned(),
                },
                TcpPort {
                    port: 2222,
                    entry_point: "other".to_owned(),
                },
            ],
            external: Vec::new(),
        },
    }
}

/// The Exposure with a TCP route on each port given, in place of its one
/// Service.
fn tcp(exposure: &mut Exposure, ports: &[i32]) {
    exposure.spec.service_ref = None;
    exposure.spec.routes = Some(
        ports
            .iter()
            .map(|port| SpecRoute {
                name: format!("tcp-{port}"),
                protocol: Protocol::Tcp,
                port: *port,
                service_ref: ServiceRef {
                    name: "forgejo-ssh".to_owned(),
                    port: 22,
                },
            })
            .collect(),
    );
}

/// An `IngressRouteTCP`. With an identity, it is one of HOMIE's, made for
/// that Exposure.
fn tcp_route(entry_points: Option<Vec<&str>>, identity: Option<&str>) -> Value {
    let mut route = json!({
        "apiVersion": "traefik.io/v1alpha1",
        "kind": "IngressRouteTCP",
        "metadata": { "name": "x", "namespace": "tools" },
        "spec": { "routes": [{ "match": "HostSNI(`*`)" }] },
    });
    if let Some(entry_points) = entry_points {
        route["spec"]["entryPoints"] = json!(entry_points);
    }
    if let Some(identity) = identity {
        route["metadata"]["labels"] =
            json!({ LABEL_MANAGED_BY: MANAGED_BY, LABEL_SCOPE: "internal" });
        route["metadata"]["annotations"] = json!({ ANNOTATION_OWNER: identity });
    }
    route
}

fn tcp_affected(route: Value, exposures: &[&Exposure]) -> Vec<Affected> {
    crate::controller::triggers::tcp_affected(&object(route), "home-1", &site(), exposures)
        .expect("a route reads as JSON")
}

#[test]
fn a_tcp_route_of_homie_triggers_its_exposure() {
    let route = tcp_route(Some(vec!["ssh"]), Some("home-1/git/git/uid-1"));
    assert_eq!(tcp_affected(route, &[]), vec![git()]);
}

#[test]
fn a_foreign_tcp_route_triggers_the_exposures_on_the_port_its_entry_point_serves() {
    let mut git = exposure("git", &[HOST], &[]);
    tcp(&mut git, &[22]);
    let mut ci = exposure("ci", &[HOST], &[]);
    tcp(&mut ci, &[2222]);
    let web = exposure("web", &[HOST], &[]);
    let known = [&git, &ci, &web];
    let named = |name: &str| Affected {
        namespace: "git".to_owned(),
        name: name.to_owned(),
    };

    assert_eq!(
        tcp_affected(tcp_route(Some(vec!["ssh"]), None), &known),
        vec![named("git")]
    );
    assert_eq!(
        tcp_affected(tcp_route(Some(vec!["other"]), None), &known),
        vec![named("ci")]
    );
    assert_eq!(
        tcp_affected(tcp_route(Some(vec!["ssh", "other"]), None), &known),
        vec![named("git"), named("ci")]
    );
    // An HTTPS entry point serves no TCP port, and nobody wakes.
    assert!(tcp_affected(tcp_route(Some(vec!["private"]), None), &known).is_empty());
    // Without entry points the route binds all of them.
    assert_eq!(
        tcp_affected(tcp_route(None, None), &known),
        vec![named("git"), named("ci")]
    );
    // Only a publication inside takes a port.
    let mut outside = exposure("out", &[], &[HOST]);
    tcp(&mut outside, &[22]);
    assert_eq!(
        tcp_affected(tcp_route(Some(vec!["ssh"]), None), &[&outside, &web]),
        vec![]
    );
}
