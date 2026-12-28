use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};

use crate::model::{
    ExposureModel, Hostname, Owner, Protocol, Publication, Route, Scope, Service, ServiceError,
    Target,
};

fn owner() -> Owner {
    Owner {
        cluster: "home-1".to_owned(),
        namespace: "git".to_owned(),
        name: "git".to_owned(),
        uid: "uid-1".to_owned(),
    }
}

fn publication(scope: Scope, hostnames: &[&str]) -> Publication {
    Publication {
        scope,
        hostnames: hostnames
            .iter()
            .map(|hostname| Hostname::parse(hostname).unwrap())
            .collect(),
    }
}

#[test]
fn identity_is_cluster_namespace_name_and_uid() {
    let owner = owner();
    assert_eq!(owner.identity(), "home-1/git/git/uid-1");
    assert_eq!(owner.marker(), "homie/owner=home-1/git/git/uid-1");
}

#[test]
fn claims_its_own_marker_whatever_the_uid() {
    let owner = owner();
    assert!(owner.claims("homie/owner=home-1/git/git/uid-1"));
    // A re-created Exposure: same cluster, namespace and name. Adopted.
    assert!(owner.claims("homie/owner=home-1/git/git/uid-2"));
}

#[test]
fn claims_nothing_else() {
    let owner = owner();
    for marker in [
        "homie/owner=home-2/git/git/uid-1",
        "homie/owner=home-1/other/git/uid-1",
        "homie/owner=home-1/git/other/uid-1",
        "homie/owner=home-10/git/git/uid-1",
        "homie/owner=home-1/git",
        "homie/owner=",
        "homie/owner",
        "",
        "homie/owner=home-1/git/git/",
        "homie/owner=home-1/git/git/uid-1/extra",
    ] {
        assert!(!owner.claims(marker), "{marker:?}");
    }
}

#[test]
fn a_marker_with_whitespace_at_its_end_is_not_ours() {
    // HOMIE writes the marker as it is, without whitespace around any
    // part: a UID part that carries a space or a line break was written
    // by somebody else.
    let owner = owner();
    assert!(!owner.claims("homie/owner=home-1/git/git/uid-1\n"));
    assert!(!owner.claims("homie/owner=home-1/git/git/uid-1 "));
    assert!(!owner.claims("homie/owner=home-1/git/git/uid-1\t"));
    assert!(!owner.claims("homie/owner=home-1/git/git/uid 1"));
    assert!(owner.claims("homie/owner=home-1/git/git/uid-1"));
}

#[test]
fn the_longest_marker_is_430_characters() {
    // clusterId 63, namespace 63, name 253, UID 36: the bound of the parts.
    let owner = Owner {
        cluster: "c".repeat(63),
        namespace: "n".repeat(63),
        name: "e".repeat(253),
        uid: "0e620439-853d-4a21-8f9d-6d1d34293a1f".to_owned(),
    };
    assert_eq!(owner.identity().len(), 418);
    assert_eq!(owner.marker().len(), 430);
    assert!(Owner::is_marker(owner.marker().as_str()));
    assert!(owner.claims(owner.marker().as_str()));
}

#[test]
fn service_name_is_a_dns_label_and_port_a_port() {
    assert_eq!(
        Service::new("forgejo", 3000).unwrap(),
        Service {
            name: "forgejo".to_owned(),
            port: 3000
        }
    );
    assert_eq!(Service::new("a-b-1", 1).unwrap().port, 1);
    assert_eq!(Service::new("x", 65535).unwrap().port, 65535);
}

#[test]
fn service_refuses_what_kubernetes_refuses() {
    for name in [
        "",
        "Forgejo",
        "-forgejo",
        "forgejo-",
        "forgejo.svc",
        "forgejo_1",
        "fo rgejo",
    ] {
        assert_eq!(
            Service::new(name, 3000),
            Err(ServiceError::InvalidName(name.to_owned())),
            "{name:?}"
        );
    }
    assert_eq!(
        Service::new("a".repeat(64), 3000),
        Err(ServiceError::InvalidName("a".repeat(64)))
    );
    for port in [0, -1, 65536] {
        assert_eq!(
            Service::new("forgejo", port),
            Err(ServiceError::InvalidPort(port))
        );
    }
}

#[test]
fn publication_is_found_by_scope() {
    let internal = publication(Scope::Internal, &["git.example.com"]);
    let model = ExposureModel {
        owner: owner(),
        target: Target::Service(Service::new("forgejo", 3000).unwrap()),
        publications: vec![internal.clone()],
    };
    assert_eq!(model.publication(Scope::Internal), Some(&internal));
    assert_eq!(model.publication(Scope::External), None);
}

#[test]
fn the_target_is_a_service_or_addresses() {
    let vip = Ipv4Addr::new(192, 0, 2, 10);
    let service = Target::Service(Service::new("forgejo", 3000).unwrap());
    assert_eq!(service.service().map(|service| service.port), Some(3000));
    assert_eq!(
        service.addresses(vip),
        [IpAddr::V4(vip)],
        "a Service is the VIP"
    );

    let v6 = Target::Addresses(vec![IpAddr::V6(Ipv6Addr::LOCALHOST)]);
    assert_eq!(v6.service(), None, "an address is no Service");
    assert_eq!(v6.addresses(vip), [IpAddr::V6(Ipv6Addr::LOCALHOST)]);
    let v4 = Target::Addresses(vec![IpAddr::V4(vip)]);
    assert_eq!(v4.addresses(Ipv4Addr::LOCALHOST), [IpAddr::V4(vip)]);
    // Several, of both families: what the spec says, in its order, whatever
    // the VIP is.
    let both = Target::Addresses(vec![IpAddr::V6(Ipv6Addr::LOCALHOST), IpAddr::V4(vip)]);
    assert_eq!(
        both.addresses(Ipv4Addr::LOCALHOST),
        [IpAddr::V6(Ipv6Addr::LOCALHOST), IpAddr::V4(vip)]
    );
}

#[test]
fn scope_has_fixed_names() {
    assert_eq!(Scope::Internal.as_str(), "internal");
    assert_eq!(Scope::External.as_str(), "external");
    assert_eq!(Scope::Internal.to_string(), "internal");
    assert_ne!(Scope::Internal, Scope::External);
}

#[test]
fn an_identity_names_the_exposure_or_somebody_else() {
    let owner = owner();
    assert!(owner.owns("home-1/git/git/uid-1"));
    assert!(
        owner.owns("home-1/git/git/uid-0"),
        "the predecessor is the same Exposure"
    );
    for other in [
        "home-2/git/git/uid-1",
        "home-1/tools/git/uid-1",
        "home-1/git/other/uid-1",
        "home-1/git/git/",
        "home-1/git/git/uid 1",
        "home-1/git/git/uid-1/extra",
        "",
        "git",
    ] {
        assert!(!owner.owns(other), "{other:?}");
    }
    // The annotation of a route object is an identity, not a marker: a
    // marker has the prefix, and only a marker is claimed through `claims`.
    assert!(!owner.claims("home-1/git/git/uid-1"));
    assert!(owner.claims("homie/owner=home-1/git/git/uid-1"));
}

#[test]
fn routes_are_a_target_with_a_service_each() {
    let vip = Ipv4Addr::new(192, 0, 2, 10);
    let web = Route {
        name: "web".to_owned(),
        protocol: Protocol::Https,
        port: 443,
        service: Service::new("forgejo", 3000).unwrap(),
    };
    let ssh = Route {
        name: "ssh".to_owned(),
        protocol: Protocol::Tcp,
        port: 22,
        service: Service::new("forgejo-ssh", 22).unwrap(),
    };
    let target = Target::Routes(vec![web.clone(), ssh.clone()]);
    assert_eq!(target.routes(), [web.clone(), ssh.clone()]);
    // Not the one Service of the shorthand.
    assert!(target.service().is_none());
    // The names resolve to the VIP, as for a Service.
    assert_eq!(target.addresses(vip), [IpAddr::V4(vip)]);
    let shorthand = Target::Service(Service::new("forgejo", 3000).unwrap());
    assert!(shorthand.routes().is_empty());
    assert_eq!(
        (Protocol::Https.as_str(), Protocol::Tcp.as_str()),
        ("HTTPS", "TCP")
    );
    assert_eq!(Protocol::Tcp.to_string(), "TCP");
}
