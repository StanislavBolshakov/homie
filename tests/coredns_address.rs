//! The provider of CoreDNS against the real server ([`common::coredns`]) for
//! an Exposure that names an address: an `AAAA` record, the change of
//! family, a key that may not write `AAAA`, and several addresses. Not part
//! of `cargo test`: it needs Docker.

mod common;

use std::net::{IpAddr, Ipv6Addr};

use common::coredns::{OTHER, Server, VIP, owner, raw_update, record, records_at, until_up};
use hickory_net::proto::rr::Name;
use hickory_net::proto::rr::RData;
use hickory_net::proto::rr::RecordType;
use hickory_net::proto::rr::rdata::CNAME;
use hickory_net::proto::rr::rdata::aaaa::AAAA;
use homie::planner::dns::{Decision, Observed};
use homie::providers::ProviderError;

const V6: Ipv6Addr = Ipv6Addr::new(0x2001, 0xdb8, 0, 0, 0, 0, 0, 10);
const OTHER_V6: Ipv6Addr = Ipv6Addr::new(0x2001, 0xdb8, 0, 0, 0, 0, 0, 11);

#[tokio::test]
#[ignore = "needs Docker and the image coredns/coredns:1.15.0"]
async fn against_a_real_coredns_an_ipv6_address_is_an_aaaa_record_and_the_family_can_change() {
    let server = Server::start("address");
    until_up(&server).await;
    let provider = server.provider(5);
    let name = common::coredns::hostname("git");
    let marker = [owner("uid-1").marker()];

    // Create: an AAAA record and the marker, and no A record.
    assert_eq!(
        provider
            .reconcile(&owner("uid-1"), &name, Some(&[V6.into()]))
            .await
            .unwrap(),
        (Decision::InSync, true)
    );
    let git = records_at(&provider, "git").await;
    assert!(git.addresses.is_empty(), "{git:?}");
    assert_eq!(git.addresses_v6, [V6]);
    assert_eq!(git.markers, marker);

    // Again: nothing is sent.
    assert_eq!(
        provider
            .reconcile(&owner("uid-1"), &name, Some(&[V6.into()]))
            .await
            .unwrap(),
        (Decision::InSync, false)
    );

    // Another address of the same family: the AAAA RRset is replaced.
    assert_eq!(
        provider
            .reconcile(&owner("uid-1"), &name, Some(&[OTHER_V6.into()]))
            .await
            .unwrap(),
        (Decision::InSync, true)
    );
    let git = records_at(&provider, "git").await;
    assert_eq!(git.addresses_v6, [OTHER_V6]);
    assert!(git.addresses.is_empty());

    // To IPv4: the AAAA RRset goes, an A record comes, the marker stays.
    assert_eq!(
        provider
            .reconcile(&owner("uid-1"), &name, Some(&[VIP.into()]))
            .await
            .unwrap(),
        (Decision::InSync, true)
    );
    let git = records_at(&provider, "git").await;
    assert_eq!(git.addresses, [VIP]);
    assert!(git.addresses_v6.is_empty(), "{git:?}");
    assert_eq!(git.markers, marker);

    // And back: the A RRset goes, an AAAA record comes.
    assert_eq!(
        provider
            .reconcile(&owner("uid-1"), &name, Some(&[V6.into()]))
            .await
            .unwrap(),
        (Decision::InSync, true)
    );
    let git = records_at(&provider, "git").await;
    assert!(git.addresses.is_empty(), "{git:?}");
    assert_eq!(git.addresses_v6, [V6]);

    // Remove: everything of ours goes.
    assert_eq!(
        provider
            .reconcile(&owner("uid-1"), &name, None)
            .await
            .unwrap(),
        (Decision::InSync, true)
    );
    assert_eq!(records_at(&provider, "git").await, Observed::free());
}

#[tokio::test]
#[ignore = "needs Docker and the image coredns/coredns:1.15.0"]
async fn against_a_real_coredns_an_aaaa_record_of_somebody_else_is_a_conflict() {
    // The `allow` rule of the server names `CNAME` too: the key of the tests
    // stands in for the key of an administrator that may write one.
    let server = Server::start_with("taken6", "A AAAA TXT CNAME");
    until_up(&server).await;
    let provider = server.provider(5);
    let name = common::coredns::hostname("taken");

    // A record an administrator made: an AAAA record without a marker.
    raw_update(
        &server,
        vec![record(
            "taken",
            RecordType::AAAA,
            RData::AAAA(AAAA(OTHER_V6)),
        )],
    )
    .await;

    // A conflict, whichever family the Exposure asks for, and nothing is sent.
    for wanted in [IpAddr::V4(VIP), IpAddr::V4(OTHER), IpAddr::V6(V6)] {
        let (decision, changed) = provider
            .reconcile(&owner("uid-1"), &name, Some(&[wanted]))
            .await
            .unwrap();
        assert!(
            matches!(decision, Decision::Conflict(_)),
            "{wanted}: {decision:?}"
        );
        assert!(!changed);
    }
    let taken = records_at(&provider, "taken").await;
    assert_eq!(taken.addresses_v6, [OTHER_V6]);
    assert!(taken.markers.is_empty(), "{taken:?}");

    // A CNAME record an administrator made: the name is an alias of another
    // name, and it is a conflict for it, whichever family is wanted. Nothing
    // is sent, and the alias stays.
    raw_update(
        &server,
        vec![record(
            "aliased",
            RecordType::CNAME,
            RData::CNAME(CNAME(Name::from_ascii("elsewhere.example.com.").unwrap())),
        )],
    )
    .await;
    let name = common::coredns::hostname("aliased");
    for wanted in [IpAddr::V6(V6), IpAddr::V4(VIP)] {
        let (decision, changed) = provider
            .reconcile(&owner("uid-1"), &name, Some(&[wanted]))
            .await
            .unwrap();
        let Decision::Conflict(message) = decision else {
            panic!("a conflict was said: {wanted}")
        };
        assert!(
            message.contains("CNAME record without a marker of homie"),
            "{message}"
        );
        assert!(!changed);
    }
    let aliased = records_at(&provider, "aliased").await;
    assert!(
        aliased.taken && aliased.addresses.is_empty() && aliased.markers.is_empty(),
        "{aliased:?}"
    );
}

#[tokio::test]
#[ignore = "needs Docker and the image coredns/coredns:1.15.0"]
async fn against_a_real_coredns_a_key_without_aaaa_in_its_rule_refuses_an_ipv6_name() {
    // A zone whose `allow` rule for the key names `A` and `TXT` alone: it
    // cannot write an `AAAA` record.
    let server = Server::start_with("no-aaaa", "A TXT");
    until_up(&server).await;
    let provider = server.provider(2);

    // An IPv4 name: as ever.
    assert_eq!(
        provider
            .reconcile(
                &owner("uid-1"),
                &common::coredns::hostname("git"),
                Some(&[VIP.into()])
            )
            .await
            .unwrap(),
        (Decision::InSync, true)
    );

    // An IPv6 name: refused for good, and nothing of it is written.
    let error = match provider
        .reconcile(
            &owner("uid-1"),
            &common::coredns::hostname("v6"),
            Some(&[V6.into()]),
        )
        .await
    {
        Err(error) => error,
        Ok((decision, _)) => panic!("the AAAA record is refused: {decision:?}"),
    };
    assert!(
        matches!(
            &error,
            ProviderError::Permanent {
                reason: "PermissionDenied",
                ..
            }
        ),
        "{error}"
    );
    assert_eq!(records_at(&provider, "v6").await, Observed::free());
}

#[tokio::test]
#[ignore = "needs Docker and the image coredns/coredns:1.15.0"]
async fn against_a_real_coredns_an_aaaa_of_the_administrator_next_to_ours_is_left_alone() {
    let server = Server::start("handmade");
    until_up(&server).await;
    let provider = server.provider(5);
    let name = common::coredns::hostname("ours");
    assert_eq!(
        provider
            .reconcile(&owner("uid-1"), &name, Some(&[VIP.into()]))
            .await
            .unwrap(),
        (Decision::InSync, true)
    );

    // An administrator adds an AAAA record by hand, next to the record of
    // HOMIE. Nothing is deleted, and the decision says a conflict.
    raw_update(
        &server,
        vec![record(
            "ours",
            RecordType::AAAA,
            RData::AAAA(AAAA(OTHER_V6)),
        )],
    )
    .await;
    let (decision, changed) = provider
        .reconcile(&owner("uid-1"), &name, Some(&[VIP.into()]))
        .await
        .unwrap();
    assert!(matches!(decision, Decision::Conflict(_)), "{decision:?}");
    assert!(!changed);
    let ours = records_at(&provider, "ours").await;
    assert_eq!(ours.addresses, [VIP]);
    assert_eq!(
        ours.addresses_v6,
        [OTHER_V6],
        "the record of the administrator is there still"
    );

    // The Exposure changes family: the message writes the AAAA record of
    // HOMIE, and what is under the marker of the other family goes with it.
    assert_eq!(
        provider
            .reconcile(&owner("uid-1"), &name, Some(&[V6.into()]))
            .await
            .unwrap(),
        (Decision::InSync, true)
    );
    let ours = records_at(&provider, "ours").await;
    assert!(ours.addresses.is_empty(), "{ours:?}");
    assert_eq!(ours.addresses_v6, [V6]);
}

#[tokio::test]
#[ignore = "needs Docker and the image coredns/coredns:1.15.0"]
async fn against_a_real_coredns_several_addresses_give_a_record_each_and_a_family_that_leaves_stays()
 {
    let server = Server::start("several");
    until_up(&server).await;
    let provider = server.provider(5);
    let name = common::coredns::hostname("many");
    let marker = [owner("uid-1").marker()];
    let both4 = [IpAddr::V4(VIP), IpAddr::V4(OTHER)];
    let mixed = [IpAddr::V4(OTHER), IpAddr::V6(V6)];

    // Create: an A record for each address, and the marker.
    assert_eq!(
        provider
            .reconcile(&owner("uid-1"), &name, Some(&both4))
            .await
            .unwrap(),
        (Decision::InSync, true)
    );
    let many = records_at(&provider, "many").await;
    assert_eq!(many.addresses, [VIP, OTHER]);
    assert!(many.addresses_v6.is_empty(), "{many:?}");
    assert_eq!(many.markers, marker);

    // In sync: nothing is sent.
    assert_eq!(
        provider
            .reconcile(&owner("uid-1"), &name, Some(&both4))
            .await
            .unwrap(),
        (Decision::InSync, false)
    );

    // Both families: the IPv4 address changes and the IPv6 one comes, in one
    // message.
    assert_eq!(
        provider
            .reconcile(&owner("uid-1"), &name, Some(&mixed))
            .await
            .unwrap(),
        (Decision::InSync, true)
    );
    let many = records_at(&provider, "many").await;
    assert_eq!(many.addresses, [OTHER]);
    assert_eq!(many.addresses_v6, [V6]);
    assert_eq!(many.markers, marker);

    // The IPv6 address leaves the list while the A record answers as it must.
    // Under the marker the AAAA record cannot be told from one of the
    // administrator: it stays, and the part says a conflict.
    let (decision, changed) = provider
        .reconcile(&owner("uid-1"), &name, Some(&[IpAddr::V4(OTHER)]))
        .await
        .unwrap();
    let Decision::Conflict(message) = &decision else {
        panic!("a conflict was said: {decision:?}")
    };
    assert!(
        message.contains("AAAA records under the marker of homie"),
        "{message}"
    );
    assert!(!changed);
    let many = records_at(&provider, "many").await;
    assert_eq!(many.addresses_v6, [V6], "the record stays");

    // The A record changes too: the removal rides along.
    assert_eq!(
        provider
            .reconcile(&owner("uid-1"), &name, Some(&[IpAddr::V4(VIP)]))
            .await
            .unwrap(),
        (Decision::InSync, true)
    );
    let many = records_at(&provider, "many").await;
    assert_eq!(many.addresses, [VIP]);
    assert!(many.addresses_v6.is_empty(), "{many:?}");

    // Remove: everything of ours goes.
    assert_eq!(
        provider
            .reconcile(&owner("uid-1"), &name, None)
            .await
            .unwrap(),
        (Decision::InSync, true)
    );
    assert_eq!(records_at(&provider, "many").await, Observed::free());
}
