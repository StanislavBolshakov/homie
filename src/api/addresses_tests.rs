//! `spec.addresses`: several addresses, each one as `spec.address` is.

use std::net::IpAddr;

use kube::Resource;

use crate::api::convert::{ConvertError, to_model};
use crate::api::{
    Exposure, ExposureSpec, MAX_ADDRESSES, Publication, ServiceRef, SpecAddress, SpecHostname,
};
use crate::model::Target;

const HOST: &str = "host-01.example.com";
const V4: &str = "192.0.2.10";
const V6: &str = "2001:db8::10";

fn publication(enabled: bool) -> Publication {
    Publication {
        enabled,
        hostnames: vec![SpecHostname::new(HOST)],
    }
}

/// An Exposure of the namespace `git` with this spec.
fn exposure(spec: ExposureSpec) -> Exposure {
    let mut exposure = Exposure::new("git", spec);
    exposure.meta_mut().namespace = Some("git".to_owned());
    exposure.meta_mut().uid = Some("uid-1".to_owned());
    exposure
}

/// A spec that names what is given: the Service, the address and the
/// addresses, published inside, and outside when `external` is set.
fn spec(
    service: Option<ServiceRef>,
    address: Option<&str>,
    addresses: Option<&[&str]>,
    external: bool,
) -> ExposureSpec {
    ExposureSpec {
        service_ref: service,
        address: address.map(SpecAddress::new),
        addresses: addresses.map(|list| {
            list.iter()
                .map(|address| SpecAddress::new(*address))
                .collect()
        }),
        routes: None,
        internal: publication(true),
        external: publication(external),
    }
}

/// An Exposure that names these addresses.
fn listed(addresses: &[&str]) -> Exposure {
    exposure(spec(None, None, Some(addresses), false))
}

fn parsed(texts: &[&str]) -> Vec<IpAddr> {
    texts.iter().map(|text| text.parse().unwrap()).collect()
}

#[test]
fn several_addresses_are_the_target_in_the_order_of_the_spec() {
    for addresses in [
        vec!["192.0.2.10", "192.0.2.11", "192.0.2.12"],
        vec![V4, V6],
        vec![V6, V4],
        vec!["2001:DB8::10"],
    ] {
        let model = to_model(&listed(&addresses), "home-1").expect("the model is built");
        assert_eq!(
            model.target,
            Target::Addresses(parsed(&addresses)),
            "{addresses:?}"
        );
        assert_eq!(model.target.service(), None, "{addresses:?}");
    }
}

#[test]
fn the_service_the_address_and_the_addresses_are_exclusive_and_one_is_needed() {
    let service = || {
        Some(ServiceRef {
            name: "forgejo".to_owned(),
            port: 3000,
        })
    };
    // Two of them.
    for spec in [
        spec(service(), Some(V4), None, false),
        spec(service(), None, Some(&[V4]), false),
        spec(None, Some(V4), Some(&[V4]), false),
    ] {
        assert_eq!(
            to_model(&exposure(spec.clone()), "home-1"),
            Err(ConvertError::SeveralTargets),
            "{spec:?}"
        );
    }
    // All three.
    assert_eq!(
        to_model(
            &exposure(spec(service(), Some(V4), Some(&[V4]), false)),
            "home-1"
        ),
        Err(ConvertError::SeveralTargets)
    );
    // None.
    assert_eq!(
        to_model(&exposure(spec(None, None, None, false)), "home-1"),
        Err(ConvertError::NoTarget)
    );
}

#[test]
fn an_address_of_the_list_that_is_not_one_is_refused_by_its_place() {
    // No prefix, no zone, no name, and nothing empty.
    for (addresses, index, address) in [
        (vec!["192.0.2.10/24"], 0, "192.0.2.10/24"),
        (vec![V4, "fe80::1%eth0", V6], 1, "fe80::1%eth0"),
        (vec![V4, "host-01.example.com"], 1, "host-01.example.com"),
        (vec![V4, ""], 1, ""),
        (vec![V4, " 192.0.2.11"], 1, " 192.0.2.11"),
    ] {
        assert_eq!(
            to_model(&listed(&addresses), "home-1"),
            Err(ConvertError::InvalidListedAddress {
                index,
                address: address.to_owned()
            }),
            "{addresses:?}"
        );
    }
}

#[test]
fn an_address_twice_is_refused_by_what_it_means() {
    // The API server compares the texts; the model compares the addresses,
    // and says the second way of writing the one it met.
    assert_eq!(
        to_model(&listed(&[V4, "192.0.2.11", V4]), "home-1"),
        Err(ConvertError::DuplicateAddress(V4.to_owned()))
    );
    for twice in ["2001:0db8:0:0:0:0:0:10", "2001:DB8::10"] {
        assert_eq!(
            to_model(&listed(&[V6, twice]), "home-1"),
            Err(ConvertError::DuplicateAddress(twice.to_owned())),
            "{twice}"
        );
    }
}

#[test]
fn an_empty_list_and_a_list_too_long_are_refused() {
    assert_eq!(
        to_model(&listed(&[]), "home-1"),
        Err(ConvertError::NoAddresses)
    );
    let many = (0..=32)
        .map(|number| format!("192.0.2.{number}"))
        .collect::<Vec<_>>();
    let texts = many.iter().map(String::as_str).collect::<Vec<_>>();
    assert_eq!(
        to_model(&listed(&texts), "home-1"),
        Err(ConvertError::TooManyAddresses {
            count: 33,
            max: MAX_ADDRESSES
        })
    );
    // The bound itself is taken.
    let bound = &texts[..MAX_ADDRESSES];
    assert_eq!(
        to_model(&listed(bound), "home-1")
            .expect("the bound is taken")
            .target,
        Target::Addresses(parsed(bound))
    );
}

#[test]
fn addresses_publish_inside_only() {
    assert_eq!(
        to_model(&exposure(spec(None, None, Some(&[V4]), true)), "home-1"),
        Err(ConvertError::ExternalWithAddress)
    );
    // The refusal of the addresses wins over what is wrong with a publication.
    let mut both = spec(None, None, Some(&[V4]), true);
    both.external.hostnames.clear();
    assert_eq!(
        to_model(&exposure(both), "home-1"),
        Err(ConvertError::ExternalWithAddress)
    );
}

#[test]
fn the_list_reads_from_yaml_and_json_and_a_null_is_as_good_as_absent() {
    let yaml = "
apiVersion: homie.twistedminds.ru/v1alpha1
kind: Exposure
metadata: { name: git, namespace: git, uid: uid-1 }
spec:
  addresses:
    - 192.0.2.10
    - 2001:db8::10
  internal: { enabled: true, hostnames: [host-01.example.com] }
";
    let exposure: Exposure = serde_saphyr::from_str(yaml).unwrap();
    assert_eq!(
        to_model(&exposure, "home-1").unwrap().target,
        Target::Addresses(parsed(&[V4, V6]))
    );
    // The short way of writing the list reads the same.
    let short = "
apiVersion: homie.twistedminds.ru/v1alpha1
kind: Exposure
metadata: { name: git, namespace: git, uid: uid-1 }
spec:
  addresses: [192.0.2.10, 2001:db8::10]
  internal: { enabled: true, hostnames: [host-01.example.com] }
";
    let exposure: Exposure = serde_saphyr::from_str(short).unwrap();
    assert_eq!(
        to_model(&exposure, "home-1").unwrap().target,
        Target::Addresses(parsed(&[V4, V6]))
    );

    // `kubectl apply` without `--server-side` removes a field by setting it
    // to `null`: an Exposure that turns from addresses to a Service arrives
    // with `addresses: null`, through YAML and through JSON alike.
    let turned = "
apiVersion: homie.twistedminds.ru/v1alpha1
kind: Exposure
metadata: { name: git, namespace: git, uid: uid-1 }
spec:
  serviceRef: { name: forgejo, port: 3000 }
  addresses: null
  internal: { enabled: true, hostnames: [host-01.example.com] }
";
    let exposure: Exposure = serde_saphyr::from_str(turned).unwrap();
    assert!(exposure.spec.addresses.is_none());
    assert!(exposure.spec.service_ref.is_some());
    let json = serde_json::json!({
        "apiVersion": "homie.twistedminds.ru/v1alpha1",
        "kind": "Exposure",
        "metadata": { "name": "git", "namespace": "git", "uid": "uid-1" },
        "spec": {
            "serviceRef": null,
            "addresses": ["192.0.2.10", "2001:db8::10"],
            "internal": { "enabled": true, "hostnames": ["host-01.example.com"] }
        }
    });
    let exposure: Exposure = serde_json::from_value(json).unwrap();
    assert!(exposure.spec.service_ref.is_none());
    assert_eq!(
        to_model(&exposure, "home-1").unwrap().target,
        Target::Addresses(parsed(&[V4, V6]))
    );
    let back = serde_json::json!({
        "apiVersion": "homie.twistedminds.ru/v1alpha1",
        "kind": "Exposure",
        "metadata": { "name": "git", "namespace": "git", "uid": "uid-1" },
        "spec": {
            "serviceRef": { "name": "forgejo", "port": 3000 },
            "addresses": null,
            "internal": { "enabled": true, "hostnames": ["host-01.example.com"] }
        }
    });
    let exposure: Exposure = serde_json::from_value(back).unwrap();
    assert!(exposure.spec.addresses.is_none());
    assert!(exposure.spec.service_ref.is_some());
}

#[test]
fn the_list_round_trips_as_it_was_written() {
    let addresses = vec![SpecAddress::new(V4), SpecAddress::new("2001:DB8::10")];
    assert_eq!(
        serde_json::to_string(&addresses).unwrap(),
        "[\"192.0.2.10\",\"2001:DB8::10\"]"
    );
    // An Exposure without the field does not get one back as a null.
    let without = exposure(spec(None, Some(V4), None, false));
    let json = serde_json::to_value(&without).unwrap();
    assert!(json["spec"].get("addresses").is_none(), "{json}");
    let with = serde_json::to_value(listed(&[V4, V6])).unwrap();
    assert_eq!(
        with["spec"]["addresses"],
        serde_json::json!(["192.0.2.10", "2001:db8::10"])
    );
}
