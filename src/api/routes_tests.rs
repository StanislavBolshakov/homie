//! `spec.routes` as the target of an Exposure: what the model makes of it,
//! and what it refuses.

use kube::Resource;
use serde_json::json;

use crate::api::{
    ConvertError, Exposure, ExposureSpec, Protocol, Publication, ServiceRef, SpecHostname,
    SpecRoute, to_model,
};
use crate::model::{Protocol as Model, Scope, Service, Target};

fn route(name: &str, protocol: Protocol, port: i32, service: &str, service_port: i32) -> SpecRoute {
    SpecRoute {
        name: name.to_owned(),
        protocol,
        port,
        service_ref: ServiceRef {
            name: service.to_owned(),
            port: service_port,
        },
    }
}

fn exposure(routes: Option<Vec<SpecRoute>>, external: bool) -> Exposure {
    let mut exposure = Exposure::new(
        "git",
        ExposureSpec {
            service_ref: None,
            address: None,
            addresses: None,
            routes,
            internal: Publication {
                enabled: true,
                hostnames: vec![SpecHostname::new("git.example.com")],
            },
            external: Publication {
                enabled: external,
                hostnames: vec![SpecHostname::new("git.example.com")],
            },
        },
    );
    exposure.meta_mut().namespace = Some("git".to_owned());
    exposure.meta_mut().uid = Some("uid-1".to_owned());
    exposure
}

/// Forgejo over HTTPS and over SSH, as the owner would write it.
fn forgejo() -> Vec<SpecRoute> {
    vec![
        route("web", Protocol::Https, 443, "forgejo", 3000),
        route("ssh", Protocol::Tcp, 22, "forgejo-ssh", 22),
    ]
}

#[test]
fn the_routes_become_the_target_in_the_order_of_the_spec() {
    let model = to_model(&exposure(Some(forgejo()), false), "home-1").expect("a model");
    let Target::Routes(routes) = &model.target else {
        panic!(
            "several routes are a target of their own: {:?}",
            model.target
        )
    };
    assert_eq!(routes.len(), 2);
    assert_eq!(routes[0].name, "web");
    assert_eq!(routes[0].protocol, Model::Https);
    assert_eq!(routes[0].port, 443);
    assert_eq!(routes[0].service, Service::new("forgejo", 3000).unwrap());
    assert_eq!(routes[1].name, "ssh");
    assert_eq!(routes[1].protocol, Model::Tcp);
    assert_eq!(routes[1].port, 22);
    assert_eq!(routes[1].service, Service::new("forgejo-ssh", 22).unwrap());
    // Not the one Service of the shorthand: nothing for the steps of before.
    assert!(model.target.service().is_none());
    // The names resolve to the VIP, as for a Service.
    assert_eq!(
        model.target.addresses("192.0.2.10".parse().unwrap()),
        vec!["192.0.2.10".parse::<std::net::IpAddr>().unwrap()]
    );
    assert_eq!(
        model.publication(Scope::Internal).unwrap().hostnames.len(),
        1
    );
    assert!(model.publication(Scope::External).is_none());
}

#[test]
fn the_routes_may_publish_outside_as_a_service_may() {
    // Only an address publishes inside only.
    assert!(to_model(&exposure(Some(forgejo()), true), "home-1").is_ok());
}

#[test]
fn a_route_reads_back_as_it_was_written() {
    let written = json!({
        "apiVersion": "homie.twistedminds.ru/v1alpha1",
        "kind": "Exposure",
        "metadata": { "name": "git", "namespace": "git", "uid": "uid-1" },
        "spec": {
            "routes": [
                { "name": "web", "protocol": "HTTPS", "port": 443, "serviceRef": { "name": "forgejo", "port": 3000 } },
                { "name": "ssh", "protocol": "TCP", "port": 22, "serviceRef": { "name": "forgejo-ssh", "port": 22 } }
            ],
            "internal": { "enabled": true, "hostnames": ["git.example.com"] },
            "external": { "enabled": false, "hostnames": [] }
        }
    });
    let exposure: Exposure = serde_json::from_value(written.clone()).expect("the Exposure reads");
    assert_eq!(exposure.spec.routes, Some(forgejo()));
    // And as the shorthand wrote nothing of routes, nothing is written of
    // them for an Exposure that has none.
    let plain = json!({
        "apiVersion": "homie.twistedminds.ru/v1alpha1",
        "kind": "Exposure",
        "metadata": { "name": "git", "namespace": "git", "uid": "uid-1" },
        "spec": {
            "serviceRef": { "name": "forgejo", "port": 3000 },
            "internal": { "enabled": true, "hostnames": ["git.example.com"] }
        }
    });
    let exposure: Exposure = serde_json::from_value(plain).expect("the Exposure reads");
    assert!(exposure.spec.routes.is_none());
    let back = serde_json::to_value(&exposure).expect("the Exposure writes");
    assert!(back["spec"].get("routes").is_none());
}

#[test]
fn what_is_refused_of_the_routes() {
    let refused = |routes: Option<Vec<SpecRoute>>| {
        to_model(&exposure(routes, false), "home-1").expect_err("the spec is refused")
    };
    assert_eq!(refused(Some(Vec::new())), ConvertError::NoRoutes);
    assert_eq!(
        refused(Some(vec![route("a", Protocol::Tcp, 1, "s", 1); 33])),
        ConvertError::TooManyRoutes { count: 33, max: 32 }
    );
    assert_eq!(
        refused(Some(vec![
            route("ssh", Protocol::Tcp, 22, "forgejo-ssh", 22),
            route("ssh", Protocol::Tcp, 2222, "forgejo-ssh", 22),
        ])),
        ConvertError::DuplicateRoute("ssh".to_owned())
    );
    for name in ["Web", "a_b", "-ssh", ""] {
        assert_eq!(
            refused(Some(vec![route(
                name,
                Protocol::Tcp,
                22,
                "forgejo-ssh",
                22
            )])),
            ConvertError::InvalidRouteName {
                index: 0,
                name: name.to_owned()
            },
            "{name:?}"
        );
    }
    for port in [0, -1, 65536] {
        assert_eq!(
            refused(Some(vec![route(
                "ssh",
                Protocol::Tcp,
                port,
                "forgejo-ssh",
                22
            )])),
            ConvertError::InvalidRoutePort {
                index: 0,
                name: "ssh".to_owned(),
                port
            }
        );
    }
    assert_eq!(
        refused(Some(vec![route("ssh", Protocol::Tcp, 22, "Forgejo", 22)])),
        ConvertError::RouteService {
            index: 0,
            name: "ssh".to_owned(),
            source: crate::model::ServiceError::InvalidName("Forgejo".to_owned()),
        }
    );
    assert_eq!(
        refused(Some(vec![route(
            "ssh",
            Protocol::Tcp,
            22,
            "forgejo-ssh",
            0
        )])),
        ConvertError::RouteService {
            index: 0,
            name: "ssh".to_owned(),
            source: crate::model::ServiceError::InvalidPort(0),
        }
    );
}

#[test]
fn a_port_leads_to_one_service() {
    // Whatever the protocol: the HTTPS entry point and a TCP entry point
    // cannot both be the same port of the same address.
    let same = |first: Protocol, second: Protocol| {
        to_model(
            &exposure(
                Some(vec![
                    route("first", first, 443, "forgejo", 3000),
                    route("second", second, 443, "forgejo-ssh", 22),
                ]),
                false,
            ),
            "home-1",
        )
        .expect_err("two routes on one port")
    };
    for (first, second) in [
        (Protocol::Tcp, Protocol::Tcp),
        (Protocol::Https, Protocol::Https),
        (Protocol::Https, Protocol::Tcp),
        (Protocol::Tcp, Protocol::Https),
    ] {
        assert_eq!(
            same(first, second),
            ConvertError::SharedRoutePort {
                first: "first".to_owned(),
                second: "second".to_owned(),
                port: 443,
            }
        );
    }
}

#[test]
fn the_target_is_one_of_four_fields() {
    let mut both = exposure(Some(forgejo()), false);
    both.spec.service_ref = Some(ServiceRef {
        name: "forgejo".to_owned(),
        port: 3000,
    });
    assert_eq!(
        to_model(&both, "home-1").expect_err("two targets"),
        ConvertError::SeveralTargets
    );
    let mut again = exposure(Some(forgejo()), false);
    again.spec.address = Some(crate::api::SpecAddress::new("192.0.2.1"));
    assert_eq!(
        to_model(&again, "home-1").expect_err("routes and an address are two targets"),
        ConvertError::SeveralTargets
    );
    let mut none = exposure(None, false);
    none.spec.internal.enabled = true;
    assert_eq!(
        to_model(&none, "home-1").expect_err("no target"),
        ConvertError::NoTarget
    );
}

#[test]
fn the_protocol_is_spelled_as_the_spec_spells_it() {
    assert_eq!(
        (
            crate::api::spelled(Model::Https),
            crate::api::spelled(Model::Tcp)
        ),
        (Protocol::Https, Protocol::Tcp)
    );
}
