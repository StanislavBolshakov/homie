//! The target of an Exposure: a Service or an address, and never both.

use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};

use kube::Resource;

use crate::api::convert::{ConvertError, to_model};
use crate::api::{Exposure, ExposureSpec, Publication, ServiceRef, SpecAddress, SpecHostname};
use crate::model::Target;

fn publication(enabled: bool, hostnames: &[&str]) -> Publication {
    Publication {
        enabled,
        hostnames: hostnames
            .iter()
            .map(|hostname| SpecHostname::new(*hostname))
            .collect(),
    }
}

fn service() -> ServiceRef {
    ServiceRef {
        name: "forgejo".to_owned(),
        port: 3000,
    }
}

/// An Exposure of the namespace `git`: the target `target`, published as told.
fn with_target(
    target: (Option<ServiceRef>, Option<SpecAddress>),
    internal: Publication,
    external: Publication,
) -> Exposure {
    let mut exposure = Exposure::new(
        "git",
        ExposureSpec {
            service_ref: target.0,
            address: target.1,
            addresses: None,
            routes: None,
            internal,
            external,
        },
    );
    exposure.meta_mut().namespace = Some("git".to_owned());
    exposure.meta_mut().uid = Some("uid-1".to_owned());
    exposure
}

fn inside() -> Publication {
    publication(true, &["host-01.example.com"])
}

fn off() -> Publication {
    publication(false, &[])
}

#[test]
fn an_address_is_the_target_and_needs_no_service() {
    let exposure = with_target(
        (None, Some(SpecAddress::new("192.0.2.10"))),
        inside(),
        off(),
    );
    let model = to_model(&exposure, "home-1").expect("the model is built");
    assert_eq!(
        model.target,
        Target::Addresses(vec![IpAddr::V4(Ipv4Addr::new(192, 0, 2, 10))])
    );
    assert_eq!(model.target.service(), None);
}

#[test]
fn an_ipv6_address_is_the_target_as_it_is_written() {
    for (written, parsed) in [
        ("2001:db8::1", "2001:db8::1"),
        ("::1", "::1"),
        ("fd00::116", "fd00::116"),
    ] {
        let exposure = with_target((None, Some(SpecAddress::new(written))), inside(), off());
        assert_eq!(
            to_model(&exposure, "home-1")
                .expect("the model is built")
                .target,
            Target::Addresses(vec![parsed.parse::<IpAddr>().unwrap()]),
            "{written}"
        );
    }
}

#[test]
fn an_address_that_is_not_one_is_refused() {
    // No prefix, no zone, no port, no name.
    for written in [
        "192.0.2.10/24",
        "fe80::1%eth0",
        "192.0.2.10:53",
        "[2001:db8::1]",
        "host-01.example.com",
        "",
        " 192.0.2.10",
    ] {
        let exposure = with_target((None, Some(SpecAddress::new(written))), inside(), off());
        assert_eq!(
            to_model(&exposure, "home-1"),
            Err(ConvertError::InvalidAddress(written.to_owned())),
            "{written:?}"
        );
    }
}

#[test]
fn an_address_is_what_the_std_parser_takes_and_nothing_else() {
    // An IPv4 or an IPv6 address, and nothing else: no prefix, no zone, no
    // port. An IPv4-mapped IPv6 address is an IPv6 address; upper-case
    // hexadecimal is how an IPv6 address may be written; `0.0.0.0` and
    // loopback are IPv4 addresses. All of them are taken.
    for written in [
        "::ffff:192.0.2.10",
        "::FFFF:192.0.2.10",
        "2001:DB8::1",
        "2001:0db8:0000::1",
        "0.0.0.0",
        "127.0.0.1",
    ] {
        let exposure = with_target((None, Some(SpecAddress::new(written))), inside(), off());
        let model = to_model(&exposure, "home-1").expect("the address is one");
        assert!(model.target.service().is_none(), "{written}");
    }

    // And what is not one, although it looks close: a part of an IPv4 with
    // a leading zero, and an address followed by a line break or a NUL.
    for written in [
        "0192.0.2.10",
        "192.0.02.10",
        "192.0.2.10\n",
        "192.0.2.10\0",
        "192.0.2.10 ",
        "::ffff:192.0.2.10%eth0",
    ] {
        let exposure = with_target((None, Some(SpecAddress::new(written))), inside(), off());
        assert_eq!(
            to_model(&exposure, "home-1"),
            Err(ConvertError::InvalidAddress(written.to_owned())),
            "{written:?}"
        );
    }
}

#[test]
fn a_service_and_an_address_together_are_refused() {
    let exposure = with_target(
        (Some(service()), Some(SpecAddress::new("192.0.2.10"))),
        inside(),
        off(),
    );
    assert_eq!(
        to_model(&exposure, "home-1"),
        Err(ConvertError::SeveralTargets)
    );
}

#[test]
fn neither_a_service_nor_an_address_is_refused() {
    let exposure = with_target((None, None), inside(), off());
    assert_eq!(to_model(&exposure, "home-1"), Err(ConvertError::NoTarget));
}

#[test]
fn an_address_publishes_inside_only() {
    let exposure = with_target(
        (None, Some(SpecAddress::new("192.0.2.10"))),
        inside(),
        publication(true, &["www.example.com"]),
    );
    assert_eq!(
        to_model(&exposure, "home-1"),
        Err(ConvertError::ExternalWithAddress)
    );
    // The external publication there, but off, is as good as absent.
    let off = with_target(
        (None, Some(SpecAddress::new("192.0.2.10"))),
        inside(),
        publication(false, &["www.example.com"]),
    );
    assert_eq!(to_model(&off, "home-1").unwrap().publications.len(), 1);
    // The refusal of the address wins over the refusal of an enabled
    // publication without a hostname: the combination is refused altogether.
    let empty = with_target(
        (None, Some(SpecAddress::new("192.0.2.10"))),
        inside(),
        publication(true, &[]),
    );
    assert_eq!(
        to_model(&empty, "home-1"),
        Err(ConvertError::ExternalWithAddress)
    );
}

#[test]
fn an_exposure_with_a_service_and_the_publication_on_outside_is_still_valid() {
    let exposure = with_target(
        (Some(service()), None),
        inside(),
        publication(true, &["www.example.com"]),
    );
    assert_eq!(to_model(&exposure, "home-1").unwrap().publications.len(), 2);
}

#[test]
fn the_example_of_the_task_deserializes() {
    let yaml = "
apiVersion: homie.twistedminds.ru/v1alpha1
kind: Exposure
metadata:
  name: proxmox
  namespace: infra
  uid: uid-1
spec:
  address: 192.0.2.10
  internal:
    enabled: true
    hostnames:
      - host-01.example.com
  external:
    enabled: false
";
    let exposure: Exposure = serde_saphyr::from_str(yaml).unwrap();
    let model = to_model(&exposure, "home-1").unwrap();
    assert_eq!(
        model.target,
        Target::Addresses(vec![IpAddr::V4(Ipv4Addr::new(192, 0, 2, 10))])
    );
    assert!(exposure.spec.service_ref.is_none(), "no Service is named");
    // Nothing of it is written back as a null.
    let json = serde_json::to_value(&exposure).unwrap();
    assert!(json["spec"].get("serviceRef").is_none());
}

#[test]
fn an_exposure_of_before_has_no_address_and_still_reads() {
    let yaml = "
apiVersion: homie.twistedminds.ru/v1alpha1
kind: Exposure
metadata: { name: git, namespace: git, uid: uid-1 }
spec:
  serviceRef: { name: forgejo, port: 3000 }
  internal: { enabled: true, hostnames: [git.home.example.com] }
";
    let exposure: Exposure = serde_saphyr::from_str(yaml).unwrap();
    assert!(exposure.spec.address.is_none());
    assert_eq!(
        to_model(&exposure, "home-1").unwrap().target,
        Target::Service(crate::model::Service {
            name: "forgejo".to_owned(),
            port: 3000
        })
    );
}

#[test]
fn a_field_that_is_there_as_null_is_as_good_as_one_that_is_not_there() {
    // `kubectl apply` without `--server-side` removes a field by setting it
    // to `null`: an Exposure that turns from a Service to an address arrives
    // with `serviceRef: null`.
    let turned = "
apiVersion: homie.twistedminds.ru/v1alpha1
kind: Exposure
metadata: { name: git, namespace: git, uid: uid-1 }
spec:
  serviceRef: null
  address: 192.0.2.10
  internal: { enabled: true, hostnames: [git.home.example.com] }
";
    let exposure: Exposure = serde_saphyr::from_str(turned).unwrap();
    assert!(exposure.spec.service_ref.is_none());
    assert_eq!(
        to_model(&exposure, "home-1").unwrap().target,
        Target::Addresses(vec![IpAddr::V4(Ipv4Addr::new(192, 0, 2, 10))])
    );

    // And the other way round.
    let back = "
apiVersion: homie.twistedminds.ru/v1alpha1
kind: Exposure
metadata: { name: git, namespace: git, uid: uid-1 }
spec:
  serviceRef: { name: forgejo, port: 3000 }
  address: null
  internal: { enabled: true, hostnames: [git.home.example.com] }
";
    let exposure: Exposure = serde_saphyr::from_str(back).unwrap();
    assert!(exposure.spec.address.is_none());
    assert_eq!(
        to_model(&exposure, "home-1").unwrap().target,
        Target::Service(crate::model::Service {
            name: "forgejo".to_owned(),
            port: 3000
        })
    );

    // And through JSON, as the controller reads the cluster: the same rule.
    let json = serde_json::json!({
        "apiVersion": "homie.twistedminds.ru/v1alpha1",
        "kind": "Exposure",
        "metadata": { "name": "git", "namespace": "git", "uid": "uid-1" },
        "spec": {
            "serviceRef": { "name": "forgejo", "port": 3000 },
            "address": null,
            "internal": { "enabled": true, "hostnames": ["git.home.example.com"] }
        }
    });
    let exposure: Exposure = serde_json::from_value(json).unwrap();
    assert!(exposure.spec.address.is_none());
    assert!(exposure.spec.service_ref.is_some());
    let turned = serde_json::json!({
        "apiVersion": "homie.twistedminds.ru/v1alpha1",
        "kind": "Exposure",
        "metadata": { "name": "git", "namespace": "git", "uid": "uid-1" },
        "spec": {
            "serviceRef": null,
            "address": "192.0.2.10",
            "internal": { "enabled": true, "hostnames": ["git.home.example.com"] }
        }
    });
    let exposure: Exposure = serde_json::from_value(turned).unwrap();
    assert!(exposure.spec.service_ref.is_none());
    assert_eq!(
        to_model(&exposure, "home-1").unwrap().target,
        Target::Addresses(vec![IpAddr::V4(Ipv4Addr::new(192, 0, 2, 10))])
    );
}

#[test]
fn a_publication_that_is_there_as_null_is_as_good_as_one_that_is_not_there() {
    // The rule holds for every field: `kubectl apply` without
    // `--server-side` removes a field by setting it to `null`, and a
    // publication removed that way is a publication that is off.
    let yaml = "
apiVersion: homie.twistedminds.ru/v1alpha1
kind: Exposure
metadata: { name: git, namespace: git, uid: uid-1 }
spec:
  serviceRef: { name: forgejo, port: 3000 }
  internal: null
  external: null
";
    let exposure: Exposure = serde_saphyr::from_str(yaml).unwrap();
    assert!(!exposure.spec.internal.enabled);
    assert!(exposure.spec.internal.hostnames.is_empty());
    assert!(!exposure.spec.external.enabled);
    let model = to_model(&exposure, "home-1").unwrap();
    assert!(model.publications.is_empty(), "nothing is published");

    // And the same through JSON, as the controller reads the cluster.
    let json = serde_json::json!({
        "apiVersion": "homie.twistedminds.ru/v1alpha1",
        "kind": "Exposure",
        "metadata": { "name": "git", "namespace": "git", "uid": "uid-1" },
        "spec": {
            "serviceRef": { "name": "forgejo", "port": 3000 },
            "internal": null,
            "external": null
        }
    });
    let exposure: Exposure = serde_json::from_value(json).unwrap();
    assert!(!exposure.spec.internal.enabled);
    assert!(!exposure.spec.external.enabled);
}

#[test]
fn an_address_round_trips_through_json_as_it_was_written() {
    let written = "2001:db8::10";
    let address = SpecAddress::new(written);
    assert_eq!(serde_json::to_string(&address).unwrap(), "\"2001:db8::10\"");
    let back: SpecAddress = serde_json::from_str("\"2001:db8::10\"").unwrap();
    assert_eq!(back, address);
    assert_eq!(back.as_str(), written);
    assert_eq!(back.to_string(), written);
    assert_eq!(
        SpecAddress::new("::1").parse(),
        Some(IpAddr::V6(Ipv6Addr::LOCALHOST))
    );
    assert_eq!(SpecAddress::new("192.0.2.10/24").parse(), None);
}
