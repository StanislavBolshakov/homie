//! What the tests of an Exposure that names an address share: the object,
//! its addresses, and what its status says.

use super::pass::{condition, stored};
use super::records::{Rig, marker, shape};
use homie::api::{
    Exposure, ExposureSpec, ExposureStatus, Publication, ServiceRef, SpecAddress, SpecHostname,
};
use kube::Resource;

/// A hostname of the Exposure.
pub const NAME: &str = "host-01.example.com";
/// A second hostname of the Exposure.
pub const OTHER: &str = "nas.example.com";
/// An IPv4 address, in the range of documentation.
pub const V4: &str = "192.0.2.10";
/// Another IPv4 address, for a replacement.
pub const OTHER_V4: &str = "192.0.2.11";
/// A third IPv4 address, for a list.
pub const THIRD_V4: &str = "192.0.2.12";
/// An IPv6 address, in the range of documentation.
pub const V6: &str = "2001:db8::10";
/// What the route part says of an Exposure that names an address.
pub const NO_ROUTE: &str =
    "the Exposure names an address: there is no route to make, and nothing is checked";

/// A publication of the given hostnames; off when there are none.
pub fn publication(hostnames: &[&str]) -> Publication {
    Publication {
        enabled: !hostnames.is_empty(),
        hostnames: hostnames
            .iter()
            .map(|hostname| SpecHostname::new(*hostname))
            .collect(),
    }
}

/// The addresses of a spec, as the spec writes them.
pub fn list(addresses: &[&str]) -> Vec<SpecAddress> {
    addresses
        .iter()
        .map(|address| SpecAddress::new(*address))
        .collect()
}

/// The Exposure `git/git`, published as told. It names `address`, or, when
/// there is none, the Service `forgejo` on port 3000.
pub fn with_target(address: Option<&str>, internal: &[&str], external: &[&str]) -> Exposure {
    the_exposure(ExposureSpec {
        service_ref: address.is_none().then(|| ServiceRef {
            name: "forgejo".to_owned(),
            port: 3000,
        }),
        address: address.map(SpecAddress::new),
        routes: None,
        addresses: None,
        internal: publication(internal),
        external: publication(external),
    })
}

/// The Exposure `git/git` that names `addresses`, published as told. No
/// Service is named.
pub fn with_addresses(addresses: &[&str], internal: &[&str], external: &[&str]) -> Exposure {
    the_exposure(ExposureSpec {
        service_ref: None,
        address: None,
        routes: None,
        addresses: Some(list(addresses)),
        internal: publication(internal),
        external: publication(external),
    })
}

/// An Exposure that names `address`, published inside under `hostnames`.
pub fn addressed(address: &str, hostnames: &[&str]) -> Exposure {
    with_target(Some(address), hostnames, &[])
}

/// An Exposure that names `addresses`, published inside under `hostnames`.
pub fn listed(addresses: &[&str], hostnames: &[&str]) -> Exposure {
    with_addresses(addresses, hostnames, &[])
}

/// The Exposure `git/git` of the namespace `git`, with this spec.
fn the_exposure(spec: ExposureSpec) -> Exposure {
    let mut exposure = Exposure::new("git", spec);
    exposure.meta_mut().namespace = Some("git".to_owned());
    exposure.meta_mut().uid = Some("uid-1".to_owned());
    exposure.meta_mut().generation = Some(1);
    exposure
}

/// Puts the Exposure on the server of the test, as the API server would hold
/// it, and gives it back for the pass. What the test changes afterwards starts
/// from what the server holds.
pub fn kept(rig: &Rig, exposure: &Exposure) -> Exposure {
    stored(&rig.api, exposure);
    exposure.clone()
}

/// The record of the Exposure on the router: its address and its marker.
pub fn record(address: &str) -> (String, String) {
    (address.to_owned(), marker())
}

/// The status and the reason of a condition.
pub fn verdict(status: &ExposureStatus, kind: &str) -> (String, String) {
    let found = condition(status, kind);
    (found.status.clone(), found.reason.clone())
}

/// What the route part says of an Exposure that names an address.
pub fn no_route(status: &ExposureStatus) -> (String, String, String) {
    shape(condition(status, "InternalRouteReady"))
}
