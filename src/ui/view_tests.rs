use std::sync::Arc;

use k8s_openapi::apimachinery::pkg::apis::meta::v1::{Condition, Time};
use k8s_openapi::jiff::Timestamp;
use kube::Resource;
use kube::runtime::reflector::store::Writer;
use kube::runtime::watcher::Event;

use crate::api::conditions::reason;
use crate::api::{
    Exposure, ExposureSpec, ExposureStatus, Protocol, Publication, PublishedName, RouteStatus,
    ServiceRef, SpecAddress, SpecHostname, SpecRoute,
};
use crate::config::Config;
use crate::model::Hostname;
use crate::ui::states::State;
use crate::ui::view;

const PLAIN: &str = "{ entryPoints: { internal: private, external: public } }";

fn parsed(routes: &str, more: &str) -> Config {
    serde_saphyr::from_str(&format!(
        "clusterId: home-1\ninternalVip: 192.0.2.10\nroutes: {routes}\n{more}"
    ))
    .expect("the configuration parses")
}

fn publication(hostnames: &[&str]) -> Publication {
    Publication {
        enabled: !hostnames.is_empty(),
        hostnames: hostnames
            .iter()
            .map(|hostname| SpecHostname::new(*hostname))
            .collect(),
    }
}

fn time(seconds: i64) -> Time {
    Time(Timestamp::from_second(seconds).expect("a timestamp"))
}

fn condition(kind: &str, status: &str, reason: &str, message: &str, since: i64) -> Condition {
    Condition {
        type_: kind.to_owned(),
        status: status.to_owned(),
        reason: reason.to_owned(),
        message: message.to_owned(),
        last_transition_time: time(since),
        observed_generation: None,
    }
}

/// The Exposure of a Service `forgejo` on 3000, in `tools`, created at
/// 2023-11-14T22:13:20Z, of generation 3.
fn exposure(internal: &[&str], external: &[&str]) -> Exposure {
    let mut exposure = Exposure::new(
        "git",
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
    let meta = exposure.meta_mut();
    meta.namespace = Some("tools".to_owned());
    meta.generation = Some(3);
    meta.creation_timestamp = Some(time(1_700_000_000));
    exposure
}

#[test]
fn an_exposure_with_no_status_is_shown_with_its_spec_and_nothing_known() {
    let (config, object) = (parsed(PLAIN, ""), exposure(&["git.example.com"], &[]));
    let shown = view::exposure(&config, &object);
    assert_eq!(
        (shown.namespace.as_str(), shown.name.as_str()),
        ("tools", "git")
    );
    assert_eq!((shown.generation, shown.observed), (3, 0));
    assert_eq!(shown.created, "2023-11-14T22:13:20Z");
    assert!(matches!(
        &shown.target,
        view::TargetView::Service { service, port } if service.as_str() == "forgejo" && *port == 3000
    ));
    assert!(shown.conditions.is_empty());
    assert!(shown.records.is_empty());

    // The spec as the object carries it: a field that is absent stays absent.
    let spec = serde_json::to_value(shown.spec).expect("the spec is plain data");
    assert_eq!(spec["serviceRef"]["name"], "forgejo");
    assert_eq!(spec["internal"]["enabled"], true);
    assert_eq!(
        spec["internal"]["hostnames"],
        serde_json::json!(["git.example.com"])
    );
    for absent in ["address", "addresses", "routes"] {
        assert!(spec.get(absent).is_none(), "{absent}: {spec}");
    }

    // The route of the Service, on the port of the HTTPS entry points: known
    // by no status, it is pending.
    assert_eq!(shown.routes.len(), 1);
    let route = &shown.routes[0];
    assert_eq!(route.name, "");
    assert_eq!(route.protocol, "HTTPS");
    assert_eq!(route.port, 443);
    assert_eq!(route.service, "forgejo");
    assert_eq!(route.service_port, 3000);
    assert_eq!(route.hostnames, ["git.example.com"]);
    assert_eq!(route.scopes, ["internal"]);
    assert_eq!(
        (route.state, route.reason.as_str(), route.since.as_str()),
        (State::Unknown, "", "")
    );
}

#[test]
fn the_routes_of_a_service_are_one_https_route_per_publication_and_no_tcp_route() {
    let config = parsed(
        "{ entryPoints: { internal: private, external: public }, tcp: { internal: [{ port: 22, entryPoint: ssh }] } }",
        "readiness: { resolver: 192.0.2.53:53, port: 8443 }\n",
    );
    let mut exposure = exposure(&["git.example.com"], &["git.example.net"]);
    exposure.status = Some(ExposureStatus {
        observed_generation: Some(3),
        conditions: vec![
            condition(
                "InternalRouteReady",
                "True",
                reason::SERVED,
                "the route answers",
                1_700_000_100,
            ),
            condition(
                "ExternalRouteReady",
                "False",
                reason::EXTERNAL_UNAVAILABLE,
                "no public DNS provider",
                1_700_000_200,
            ),
        ],
        ..ExposureStatus::default()
    });
    let shown = view::exposure(&config, &exposure);
    assert_eq!(shown.observed, 3);
    // The TCP port the configuration lists makes no route: a Service has its
    // HTTPS route per publication, and nothing else.
    assert_eq!(shown.routes.len(), 2);
    assert!(
        shown.routes.iter().all(|route| route.protocol == "HTTPS"),
        "{:?}",
        shown.routes
    );

    // Each publication is a route of its own, on the state of its condition.
    let internal = &shown.routes[0];
    assert_eq!(internal.port, 8443);
    assert_eq!(internal.hostnames, ["git.example.com"]);
    assert_eq!(internal.scopes, ["internal"]);
    assert_eq!(internal.state, State::Ready);
    assert_eq!(internal.reason, reason::SERVED);
    assert_eq!(internal.since, "2023-11-14T22:15:00Z");
    assert_eq!(internal.entry_points, ["private"]);
    let external = &shown.routes[1];
    assert_eq!(external.port, 8443);
    assert_eq!(external.hostnames, ["git.example.net"]);
    assert_eq!(external.scopes, ["external"]);
    assert_eq!(external.state, State::Degraded);
    assert_eq!(external.reason, reason::EXTERNAL_UNAVAILABLE);
    assert_eq!(external.message, "no public DNS provider");
    assert_eq!(external.since, "2023-11-14T22:16:40Z");
    assert_eq!(external.entry_points, ["public"]);
    // Both lead to the Service.
    for route in &shown.routes {
        assert_eq!(
            (route.service.as_str(), route.service_port),
            ("forgejo", 3000)
        );
    }

    // The conditions, each with the time of its last change.
    assert_eq!(shown.conditions.len(), 2);
    assert_eq!(shown.conditions[0].kind, "InternalRouteReady");
    assert_eq!(shown.conditions[0].status, "True");
    assert_eq!(shown.conditions[0].since, "2023-11-14T22:15:00Z");
    assert_eq!(shown.conditions[1].since, "2023-11-14T22:16:40Z");
}

#[test]
fn a_service_on_one_publication_has_one_route_whatever_the_tcp_ports_list() {
    let config = parsed(
        "{ entryPoints: { internal: private, external: public }, tcp: { internal: [{ port: 22, entryPoint: ssh }] } }",
        "",
    );
    let exposure = exposure(&["git.example.com"], &[]);
    let shown = view::exposure(&config, &exposure);
    assert_eq!(shown.routes.len(), 1, "{:?}", shown.routes);
    assert_eq!(shown.routes[0].protocol, "HTTPS");
    assert_eq!(shown.routes[0].scopes, ["internal"]);
}

#[test]
fn the_routes_of_spec_routes_come_from_the_lines_of_the_status() {
    let config = parsed(
        "{ entryPoints: { internal: private, external: public }, tcp: { internal: [{ port: 22, entryPoint: ssh }] } }",
        "",
    );
    let mut exposure = Exposure::new(
        "git",
        ExposureSpec {
            service_ref: None,
            address: None,
            addresses: None,
            routes: Some(vec![
                SpecRoute {
                    name: "web".to_owned(),
                    protocol: Protocol::Https,
                    port: 443,
                    service_ref: ServiceRef {
                        name: "forgejo".to_owned(),
                        port: 3000,
                    },
                },
                SpecRoute {
                    name: "ssh".to_owned(),
                    protocol: Protocol::Tcp,
                    port: 22,
                    service_ref: ServiceRef {
                        name: "forgejo-ssh".to_owned(),
                        port: 22,
                    },
                },
                SpecRoute {
                    name: "new".to_owned(),
                    protocol: Protocol::Tcp,
                    port: 2222,
                    service_ref: ServiceRef {
                        name: "forgejo-new".to_owned(),
                        port: 2222,
                    },
                },
            ]),
            internal: publication(&["git.example.com"]),
            external: publication(&[]),
        },
    );
    exposure.status = Some(ExposureStatus {
        routes: vec![
            RouteStatus {
                name: "web".to_owned(),
                protocol: Protocol::Https,
                port: 443,
                ready: true,
                reason: reason::SERVED.to_owned(),
                message: "the route answers".to_owned(),
            },
            RouteStatus {
                name: "ssh".to_owned(),
                protocol: Protocol::Tcp,
                port: 22,
                ready: false,
                reason: reason::SERVICE_NOT_FOUND.to_owned(),
                message: "Service tools/forgejo-ssh not found".to_owned(),
            },
        ],
        ..ExposureStatus::default()
    });
    let shown = view::exposure(&config, &exposure);
    assert!(matches!(
        shown.target,
        view::TargetView::Routes { routes: 3 }
    ));
    let listed = shown
        .routes
        .iter()
        .map(|route| {
            (
                route.name.as_str(),
                route.protocol,
                route.port,
                route.service.as_str(),
                route.service_port,
                route.state,
            )
        })
        .collect::<Vec<_>>();
    assert_eq!(
        listed,
        [
            ("web", "HTTPS", 443, "forgejo", 3000, State::Ready),
            ("ssh", "TCP", 22, "forgejo-ssh", 22, State::Degraded),
            ("new", "TCP", 2222, "forgejo-new", 2222, State::Unknown),
        ]
    );
    // The entry points: of the publication for HTTPS, of the port for TCP,
    // and none for a port no entry point serves.
    assert_eq!(shown.routes[0].entry_points, ["private"]);
    assert_eq!(shown.routes[1].entry_points, ["ssh"]);
    assert!(shown.routes[2].entry_points.is_empty());
    assert_eq!(shown.routes[1].reason, reason::SERVICE_NOT_FOUND);
    assert_eq!(
        shown.routes[1].message,
        "Service tools/forgejo-ssh not found"
    );
    assert_eq!(shown.routes[0].scopes, ["internal"]);
    assert_eq!(shown.routes[0].hostnames, ["git.example.com"]);
    // A TCP route is made for the publication, and for no name.
    assert_eq!(shown.routes[1].scopes, ["internal"]);
    assert!(shown.routes[1].hostnames.is_empty());
}

#[test]
fn the_records_follow_the_published_names_the_zones_and_the_providers() {
    let config = parsed(
        PLAIN,
        "coredns: { server: 192.0.2.53:1053, zones: [home.example.com], tsig: { keyName: homie-key.example.com, secretFile: /secrets/coredns/tsig.key } }\nmikrotik: { url: https://192.0.2.1, usernameFile: /secrets/mikrotik/username, passwordFile: /secrets/mikrotik/password }\n",
    );
    let mut nas = Exposure::new(
        "nas",
        ExposureSpec {
            service_ref: None,
            address: None,
            addresses: Some(vec![
                SpecAddress::new("192.0.2.40"),
                SpecAddress::new("2001:db8::40"),
            ]),
            routes: None,
            internal: publication(&["nas.example.com"]),
            external: publication(&[]),
        },
    );
    nas.status = Some(ExposureStatus {
        published: vec![
            PublishedName::internal(&Hostname::parse("nas.home.example.com").expect("a hostname")),
            PublishedName {
                scope: "Internal".to_owned(),
                hostname: "nas.example.net".to_owned(),
            },
        ],
        ..ExposureStatus::default()
    });
    let shown = view::exposure(&config, &nas);
    let records = shown
        .records
        .iter()
        .map(|record| {
            (
                record.provider,
                record.name.as_str(),
                record.kind,
                record.ttl,
            )
        })
        .collect::<Vec<_>>();
    assert_eq!(
        records,
        [
            ("CoreDNS", "nas.home.example.com", "A", 300),
            ("CoreDNS", "nas.home.example.com", "AAAA", 300),
            ("MikroTik", "nas.home.example.com", "A", 300),
            ("MikroTik", "nas.home.example.com", "AAAA", 300),
            ("MikroTik", "nas.example.net", "A", 300),
            ("MikroTik", "nas.example.net", "AAAA", 300),
        ]
    );
    assert!(matches!(
        shown.target,
        view::TargetView::Addresses { ref addresses } if addresses.as_slice() == ["192.0.2.40", "2001:db8::40"]
    ));
    // The addresses of the family; and nothing known yet of the providers,
    // for the status says of none.
    assert_eq!(
        shown
            .records
            .iter()
            .map(|record| (record.kind, record.value.as_str()))
            .collect::<Vec<_>>(),
        [
            ("A", "192.0.2.40"),
            ("AAAA", "2001:db8::40"),
            ("A", "192.0.2.40"),
            ("AAAA", "2001:db8::40"),
            ("A", "192.0.2.40"),
            ("AAAA", "2001:db8::40"),
        ]
    );
    assert!(
        shown
            .records
            .iter()
            .all(|record| record.state == State::Unknown && record.reason.is_empty())
    );
    assert!(shown.routes.is_empty());

    // A Service has one A record, to the internal VIP, with the TTL of the
    // configuration; a provider that is off has none.
    let config = parsed(
        PLAIN,
        "dns: { ttlSeconds: 60 }\ncoredns: { server: 192.0.2.53:1053, zones: [example.com], tsig: { keyName: homie-key.example.com, secretFile: /secrets/coredns/tsig.key } }\n",
    );
    let mut git = exposure(&["git.example.com"], &[]);
    git.status = Some(ExposureStatus {
        published: vec![PublishedName::internal(
            &Hostname::parse("git.example.com").expect("a hostname"),
        )],
        conditions: vec![condition(
            "CoreDNSReady",
            "True",
            reason::APPLIED,
            "the records are in place",
            1,
        )],
        ..ExposureStatus::default()
    });
    let shown = view::exposure(&config, &git);
    let record = &shown.records[0];
    assert_eq!(
        (
            record.provider,
            record.name.as_str(),
            record.kind,
            record.ttl
        ),
        ("CoreDNS", "git.example.com", "A", 60)
    );
    // To the VIP, and what the condition of the provider says of it.
    assert_eq!(record.value, "192.0.2.10");
    assert_eq!(
        (record.state, record.reason.as_str()),
        (State::Ready, reason::APPLIED)
    );
    assert!(
        shown
            .records
            .iter()
            .all(|record| record.reason == reason::APPLIED)
    );
    assert!(view::exposure(&parsed(PLAIN, ""), &git).records.is_empty());
}

#[test]
fn the_state_lists_the_exposures_by_namespace_and_name_and_says_whether_the_settings_are_served() {
    let config = parsed(PLAIN, "ui: { settings: true }\n");
    let mut writer = Writer::<Exposure>::new(());
    for (name, namespace) in [("zeta", "alpha"), ("alpha", "beta"), ("mid", "alpha")] {
        let mut object = exposure(&["git.example.com"], &[]);
        object.meta_mut().name = Some(name.to_owned());
        object.meta_mut().namespace = Some(namespace.to_owned());
        writer.apply_watcher_event(&Event::Apply(object));
    }
    let store = writer.as_reader();
    let known = store.state();
    let state = view::state(&config, &known);
    let listed = state
        .exposures
        .iter()
        .map(|shown| (shown.namespace.as_str(), shown.name.as_str()))
        .collect::<Vec<_>>();
    assert_eq!(
        listed,
        [("alpha", "mid"), ("alpha", "zeta"), ("beta", "alpha")]
    );
    assert!(state.settings);
    let bare: Vec<Arc<Exposure>> = Vec::new();
    assert!(!view::state(&parsed(PLAIN, "ui: {}\n"), &bare).settings);
    assert!(view::state(&parsed(PLAIN, ""), &bare).exposures.is_empty());
}

#[test]
fn a_time_is_written_as_the_api_writes_it_and_nothing_is_empty() {
    assert_eq!(view::stamp(Some(&time(1))), "1970-01-01T00:00:01Z");
    assert_eq!(view::stamp(None), "");
}
