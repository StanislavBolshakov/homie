//! What `reconcile` refuses to send: a removal of one address family that
//! the pass does not write.

use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};

use crate::planner::dns::Change;
use crate::providers::coredns::family_removal_alone;

const VIP: Ipv4Addr = Ipv4Addr::new(192, 0, 2, 10);
const V6: Ipv6Addr = Ipv6Addr::new(0x2001, 0xdb8, 0, 0, 0, 0, 0, 0x10);
const OTHER_V6: Ipv6Addr = Ipv6Addr::new(0x2001, 0xdb8, 0, 0, 0, 0, 0, 0x11);

#[test]
fn a_change_of_family_writes_the_wanted_family_and_its_removal_rides_along() {
    // To IPv6: the A records go in the same message that writes the AAAA one.
    let change_of_family = vec![
        Change::Address { remove: vec![VIP] },
        Change::Address6 { remove: Vec::new() },
    ];
    assert!(
        !family_removal_alone(Some(&[IpAddr::V6(V6)]), &change_of_family),
        "the pass writes the family it asks for"
    );
    // And back to IPv4, with an AAAA record of the old life in the way.
    let change_of_family = vec![
        Change::Address6 { remove: vec![V6] },
        Change::Address { remove: Vec::new() },
    ];
    assert!(
        !family_removal_alone(Some(&[IpAddr::V4(VIP)]), &change_of_family),
        "{change_of_family:?}"
    );
}

#[test]
fn a_removal_of_the_other_family_alone_is_refused() {
    // The name answers over IPv4 as it must, and an AAAA record is under the
    // marker: the planner plans its removal, and the pass would write
    // nothing of the wanted family.
    let alone = vec![Change::Address6 { remove: vec![V6] }];
    assert!(family_removal_alone(Some(&[IpAddr::V4(VIP)]), &alone));
    // The same, the other way round.
    let alone = vec![Change::Address { remove: vec![VIP] }];
    assert!(family_removal_alone(Some(&[IpAddr::V6(V6)]), &alone));

    // An adoption next to it does not write the family either.
    let with_adopt = vec![
        Change::Adopt {
            previous: "homie/owner=home-1/git/git/uid-0".to_owned(),
        },
        Change::Address6 { remove: vec![V6] },
    ];
    assert!(family_removal_alone(Some(&[IpAddr::V4(VIP)]), &with_adopt));
}

#[test]
fn with_addresses_of_both_families_no_family_is_the_other_one() {
    let both = [IpAddr::V4(VIP), IpAddr::V6(V6)];
    // The AAAA records are to change: the pass writes a family it wants.
    let aaaa = vec![Change::Address6 {
        remove: vec![OTHER_V6],
    }];
    assert!(!family_removal_alone(Some(&both), &aaaa));
    // The list keeps its IPv4 address and loses its IPv6 one: the A records
    // answer as they must, and the AAAA records are to go alone. Under the
    // marker they cannot be told from the administrator's: refused, as ever.
    assert!(family_removal_alone(Some(&[IpAddr::V4(VIP)]), &aaaa));
}

#[test]
fn a_removal_that_leaves_the_name_or_rewrites_a_marker_is_no_refusal() {
    // The name left the spec: the removal of everything of ours is its own
    // change, and no address family is written by any pass of it.
    let removal = vec![Change::Remove {
        markers: vec!["homie/owner=home-1/git/git/uid-0".to_owned()],
    }];
    assert!(!family_removal_alone(None, &removal));

    // A re-created Exposure whose address already answers: the marker is
    // rewritten, and no address record is touched.
    let adoption = vec![Change::Adopt {
        previous: "homie/owner=home-1/git/git/uid-0".to_owned(),
    }];
    assert!(!family_removal_alone(Some(&[IpAddr::V4(VIP)]), &adoption));
}
