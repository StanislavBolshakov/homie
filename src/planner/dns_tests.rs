use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};

use crate::model::{Hostname, Owner};
use crate::planner::dns::{Change, Decision, Observed, plan};

const VIP: Ipv4Addr = Ipv4Addr::new(192, 0, 2, 10);
const OTHER: Ipv4Addr = Ipv4Addr::new(192, 0, 2, 11);
const THIRD: Ipv4Addr = Ipv4Addr::new(192, 0, 2, 12);
const V6: Ipv6Addr = Ipv6Addr::new(0x2001, 0xdb8, 0, 0, 0, 0, 0, 0x10);
const OTHER_V6: Ipv6Addr = Ipv6Addr::new(0x2001, 0xdb8, 0, 0, 0, 0, 0, 0x11);

fn owner(uid: &str) -> Owner {
    Owner {
        cluster: "home-1".to_owned(),
        namespace: "git".to_owned(),
        name: "git".to_owned(),
        uid: uid.to_owned(),
    }
}

fn hostname() -> Hostname {
    Hostname::parse("git.home.example.com").unwrap()
}

fn observed(addresses: &[Ipv4Addr], markers: &[&str]) -> Observed {
    Observed {
        addresses: addresses.to_vec(),
        addresses_v6: Vec::new(),
        markers: markers.iter().map(|marker| (*marker).to_owned()).collect(),
        taken: false,
    }
}

/// The same, with AAAA records instead of A records.
fn observed6(addresses: &[Ipv6Addr], markers: &[&str]) -> Observed {
    Observed {
        addresses: Vec::new(),
        addresses_v6: addresses.to_vec(),
        markers: markers.iter().map(|marker| (*marker).to_owned()).collect(),
        taken: false,
    }
}

fn decide(observed: &Observed) -> Decision {
    plan(
        &owner("uid-1"),
        &hostname(),
        Some(&[IpAddr::V4(VIP)]),
        observed,
    )
}

fn decide6(observed: &Observed) -> Decision {
    plan(
        &owner("uid-1"),
        &hostname(),
        Some(&[IpAddr::V6(V6)]),
        observed,
    )
}

#[test]
fn a_free_name_gets_its_record_and_its_marker() {
    assert_eq!(
        decide(&Observed::free()),
        Decision::Change(vec![Change::Create])
    );
}

#[test]
fn our_record_with_our_marker_is_left_alone() {
    let ours = observed(&[VIP], &[&owner("uid-1").marker()]);
    assert_eq!(decide(&ours), Decision::InSync);
    // A TXT record of someone else next to ours is no reason to touch anything.
    let with_acme = observed(
        &[VIP],
        &[
            &owner("uid-1").marker(),
            "_acme-challenge.example.com. verification",
        ],
    );
    assert_eq!(decide(&with_acme), Decision::InSync);
}

#[test]
fn our_marker_and_another_address_replaces_the_record() {
    let ours = observed(&[OTHER], &[&owner("uid-1").marker()]);
    assert_eq!(decide(&ours), replace(&[OTHER]));
    let missing = observed(&[], &[&owner("uid-1").marker()]);
    assert_eq!(decide(&missing), replace(&[]));
    let twice = observed(&[VIP, OTHER], &[&owner("uid-1").marker()]);
    assert_eq!(decide(&twice), replace(&[VIP, OTHER]));
}

fn replace(remove: &[Ipv4Addr]) -> Decision {
    Decision::Change(vec![Change::Address {
        remove: remove.to_vec(),
    }])
}

fn replace6(remove: &[Ipv6Addr]) -> Decision {
    Decision::Change(vec![Change::Address6 {
        remove: remove.to_vec(),
    }])
}

#[test]
fn a_recreated_exposure_adopts_its_records() {
    let old = owner("uid-0").marker();
    let adopted = observed(&[VIP], &[&old]);
    assert_eq!(
        decide(&adopted),
        Decision::Change(vec![Change::Adopt {
            previous: old.clone()
        }])
    );
    let moved = observed(&[OTHER], &[&old]);
    assert_eq!(
        decide(&moved),
        Decision::Change(vec![
            Change::Adopt {
                previous: old.clone()
            },
            Change::Address {
                remove: vec![OTHER]
            }
        ])
    );
}

#[test]
fn a_record_of_the_other_family_under_our_marker_is_handed_to_the_provider() {
    // At a marked name the planner cannot tell an AAAA record of homie from
    // one of the administrator: the marker of the name covers both. It plans
    // the removal either way, and the provider decides - CoreDNS, where the
    // whole RRset would go, refuses to send it unless the pass also writes
    // the wanted family; the router reads the comment of the record.
    let ours = Observed {
        addresses: vec![VIP],
        addresses_v6: vec![OTHER_V6],
        markers: vec![owner("uid-1").marker()],
        taken: false,
    };
    assert_eq!(
        decide(&ours),
        Decision::Change(vec![Change::Address6 {
            remove: vec![OTHER_V6]
        }])
    );
}

#[test]
fn a_cname_at_a_marked_name_is_a_conflict_and_nothing_is_sent() {
    // The marker of the name is ours, and a CNAME record answers for it.
    // HOMIE writes no CNAME: the name is an alias of somebody else, and in
    // DNS a name with a CNAME holds no address record beside it. Not ours
    // to remove, so nothing is sent, in sync or not.
    let replaced = Observed {
        addresses: vec![OTHER],
        addresses_v6: Vec::new(),
        markers: vec![owner("uid-1").marker()],
        taken: true,
    };
    assert_eq!(
        decide(&replaced),
        Decision::Conflict(
            "git.home.example.com has a CNAME record under the marker of homie".to_owned()
        )
    );
    let answers = Observed {
        addresses: vec![VIP],
        addresses_v6: Vec::new(),
        markers: vec![owner("uid-1").marker()],
        taken: true,
    };
    assert_eq!(
        decide(&answers),
        Decision::Conflict(
            "git.home.example.com has a CNAME record under the marker of homie".to_owned()
        )
    );
}

#[test]
fn a_record_without_our_marker_is_a_conflict_and_nothing_is_sent() {
    let foreign = observed(&[OTHER], &[]);
    assert_eq!(
        decide(&foreign),
        Decision::Conflict(
            "git.home.example.com has an A record 192.0.2.11 without a marker of homie".to_owned()
        )
    );
    let marked_elsewhere = observed(&[VIP], &["homie/owner=home-2/git/git/uid-9"]);
    assert!(
        matches!(decide(&marked_elsewhere), Decision::Conflict(text) if text.contains("marked for another owner: homie/owner=home-2/git/git/uid-9"))
    );
    let same_name_other_namespace = observed(&[VIP], &["homie/owner=home-1/tools/git/uid-9"]);
    assert!(matches!(
        decide(&same_name_other_namespace),
        Decision::Conflict(_)
    ));
    let taken = Observed {
        taken: true,
        ..Observed::free()
    };
    assert_eq!(
        decide(&taken),
        Decision::Conflict(
            "git.home.example.com has a CNAME record without a marker of homie".to_owned()
        )
    );
}

#[test]
fn an_ipv6_address_gives_an_aaaa_record() {
    assert_eq!(
        decide6(&Observed::free()),
        Decision::Change(vec![Change::Create])
    );
    let ours = observed6(&[V6], &[&owner("uid-1").marker()]);
    assert_eq!(decide6(&ours), Decision::InSync);
    let other = observed6(&[OTHER_V6], &[&owner("uid-1").marker()]);
    assert_eq!(decide6(&other), replace6(&[OTHER_V6]));
    let missing = observed6(&[], &[&owner("uid-1").marker()]);
    assert_eq!(decide6(&missing), replace6(&[]));
}

#[test]
fn an_aaaa_record_without_our_marker_is_a_conflict() {
    let foreign = observed6(&[OTHER_V6], &[]);
    assert_eq!(
        decide(&foreign),
        Decision::Conflict(
            "git.home.example.com has an AAAA record 2001:db8::11 without a marker of homie"
                .to_owned()
        )
    );
    // For an IPv6 address of ours, an A record of somebody else is the same conflict.
    let foreign4 = observed(&[OTHER], &[]);
    assert_eq!(
        decide6(&foreign4),
        Decision::Conflict(
            "git.home.example.com has an A record 192.0.2.11 without a marker of homie".to_owned()
        )
    );
}

#[test]
fn a_name_that_changes_family_loses_the_records_of_the_other_one() {
    // IPv4, then IPv6: the A record of ours goes, the AAAA record comes.
    let was4 = observed(&[VIP], &[&owner("uid-1").marker()]);
    assert_eq!(
        decide6(&was4),
        Decision::Change(vec![
            Change::Address { remove: vec![VIP] },
            Change::Address6 { remove: Vec::new() }
        ])
    );
    // And back.
    let was6 = observed6(&[V6], &[&owner("uid-1").marker()]);
    assert_eq!(
        decide(&was6),
        Decision::Change(vec![
            Change::Address6 { remove: vec![V6] },
            Change::Address { remove: Vec::new() }
        ])
    );
}

#[test]
fn a_name_that_leaves_the_spec_loses_our_records_and_only_ours() {
    let ours = observed(&[VIP], &[&owner("uid-0").marker()]);
    assert_eq!(
        plan(&owner("uid-1"), &hostname(), None, &ours),
        Decision::Change(vec![Change::Remove {
            markers: vec![owner("uid-0").marker()]
        }])
    );
    let ours6 = observed6(&[V6], &[&owner("uid-0").marker()]);
    assert_eq!(
        plan(&owner("uid-1"), &hostname(), None, &ours6),
        Decision::Change(vec![Change::Remove {
            markers: vec![owner("uid-0").marker()]
        }])
    );
    let foreign = observed(&[OTHER], &["homie/owner=home-2/git/git/uid-9"]);
    assert_eq!(
        plan(&owner("uid-1"), &hostname(), None, &foreign),
        Decision::InSync
    );
    assert_eq!(
        plan(&owner("uid-1"), &hostname(), None, &Observed::free()),
        Decision::InSync
    );
}

#[test]
fn several_addresses_give_a_record_each_and_the_order_of_the_spec_counts_for_nothing() {
    let both = [IpAddr::V4(VIP), IpAddr::V4(OTHER)];
    let ours = || observed(&[VIP, OTHER], &[&owner("uid-1").marker()]);
    // A free name: everything goes in, as one change.
    assert_eq!(
        plan(&owner("uid-1"), &hostname(), Some(&both), &Observed::free()),
        Decision::Change(vec![Change::Create])
    );
    // Both are there: in sync, whichever way round the spec lists them.
    for wanted in [both, [IpAddr::V4(OTHER), IpAddr::V4(VIP)]] {
        assert_eq!(
            plan(&owner("uid-1"), &hostname(), Some(&wanted), &ours()),
            Decision::InSync
        );
    }
    // One is missing, or one more is there: the A records become the two.
    for there in [
        observed(&[VIP], &[&owner("uid-1").marker()]),
        observed(&[VIP, OTHER, THIRD], &[&owner("uid-1").marker()]),
        observed(&[], &[&owner("uid-1").marker()]),
    ] {
        assert_eq!(
            plan(&owner("uid-1"), &hostname(), Some(&both), &there),
            replace(&there.addresses),
            "{there:?}"
        );
    }
}

#[test]
fn an_address_that_leaves_the_list_or_joins_it_changes_the_records_of_the_name() {
    let both = [IpAddr::V4(VIP), IpAddr::V4(OTHER)];
    // One of the two leaves: the RRset becomes the one that stays.
    let ours = observed(&[VIP, OTHER], &[&owner("uid-1").marker()]);
    assert_eq!(
        plan(
            &owner("uid-1"),
            &hostname(),
            Some(&[IpAddr::V4(VIP)]),
            &ours
        ),
        replace(&[VIP, OTHER])
    );
    // One joins.
    let one = observed(&[VIP], &[&owner("uid-1").marker()]);
    assert_eq!(
        plan(&owner("uid-1"), &hostname(), Some(&both), &one),
        replace(&[VIP])
    );
    // An address twice in what is wanted is wanted once.
    let twice = [IpAddr::V4(VIP), IpAddr::V4(VIP)];
    assert_eq!(
        plan(&owner("uid-1"), &hostname(), Some(&twice), &one),
        Decision::InSync
    );
}

#[test]
fn addresses_of_both_families_give_records_of_both_and_a_family_that_leaves_goes() {
    let both = [IpAddr::V4(VIP), IpAddr::V6(V6)];
    let ours = Observed {
        addresses: vec![VIP],
        addresses_v6: vec![V6],
        markers: vec![owner("uid-1").marker()],
        taken: false,
    };
    // A free name: one change, and the provider writes both families.
    assert_eq!(
        plan(&owner("uid-1"), &hostname(), Some(&both), &Observed::free()),
        Decision::Change(vec![Change::Create])
    );
    assert_eq!(
        plan(&owner("uid-1"), &hostname(), Some(&both), &ours),
        Decision::InSync
    );
    // Only the IPv4 address was there: the AAAA record comes, and nothing
    // else is touched.
    let was4 = observed(&[VIP], &[&owner("uid-1").marker()]);
    assert_eq!(
        plan(&owner("uid-1"), &hostname(), Some(&both), &was4),
        replace6(&[])
    );
    // The IPv6 address leaves the list: its records go, and the A records
    // stay as they are.
    assert_eq!(
        plan(
            &owner("uid-1"),
            &hostname(),
            Some(&[IpAddr::V4(VIP)]),
            &ours
        ),
        replace6(&[V6])
    );
    // The IPv4 address leaves: the A records go, and no AAAA record is
    // written by that.
    assert_eq!(
        plan(&owner("uid-1"), &hostname(), Some(&[IpAddr::V6(V6)]), &ours),
        replace(&[VIP])
    );
    // From IPv4 alone to IPv6 alone: the family that is left goes first.
    assert_eq!(
        plan(&owner("uid-1"), &hostname(), Some(&[IpAddr::V6(V6)]), &was4),
        Decision::Change(vec![
            Change::Address { remove: vec![VIP] },
            Change::Address6 { remove: Vec::new() }
        ])
    );
}
