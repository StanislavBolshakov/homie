//! The provider of MikroTik against the stand-in for its REST API: what it
//! creates, what it replaces, what it removes, and what it puts on the wire.
//! A run against a real router is a step of its own.

mod common;

use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};

use common::mikrotik::{Lab, OTHER, VIP, hostname, owner, reconcile};
use common::router::{MENU, Router};
use homie::planner::dns::{Decision, Observed};
use serde_json::json;

const NAME: &str = "git.home.example.com";

fn marker(uid: &str) -> String {
    owner(uid).marker()
}

#[tokio::test]
async fn against_the_stand_in_the_provider_creates_replaces_and_removes() {
    let lab = Lab::shared();
    let router = lab.router().await;
    let provider = lab.provider(&router, 5);
    assert_eq!(
        provider.observe(&hostname("git")).await.unwrap(),
        Observed::free()
    );

    // Create: one read, then one PUT.
    assert_eq!(
        reconcile(&provider, "git", "uid-1", Some(VIP))
            .await
            .unwrap(),
        (Decision::InSync, true)
    );
    assert_eq!(router.records(NAME), [(VIP.to_string(), marker("uid-1"))]);

    // In sync: nothing is written.
    assert_eq!(
        reconcile(&provider, "git", "uid-1", Some(VIP))
            .await
            .unwrap(),
        (Decision::InSync, false)
    );
    assert_eq!(router.writes(), 1);

    // Replace: the same record, with another address.
    assert_eq!(
        reconcile(&provider, "git", "uid-1", Some(OTHER))
            .await
            .unwrap(),
        (Decision::InSync, true)
    );
    assert_eq!(router.records(NAME), [(OTHER.to_string(), marker("uid-1"))]);
    assert_eq!(router.count(NAME), 1, "no second record");

    // Remove: the record goes.
    assert_eq!(
        reconcile(&provider, "git", "uid-1", None).await.unwrap(),
        (Decision::InSync, true)
    );
    assert!(router.records(NAME).is_empty());
    assert_eq!(
        reconcile(&provider, "git", "uid-1", None).await.unwrap(),
        (Decision::InSync, false)
    );
}

#[tokio::test]
async fn the_requests_are_those_of_the_manual() {
    let lab = Lab::shared();
    let router = lab.router().await;
    let provider = lab.provider(&router, 5);
    for desired in [Some(VIP), Some(OTHER), None] {
        reconcile(&provider, "git", "uid-1", desired).await.unwrap();
    }

    let requests = router.requests();
    let read = format!("GET {MENU}");
    assert_eq!(
        requests
            .iter()
            .map(|request| format!("{} {}", request.method, request.target))
            .collect::<Vec<_>>(),
        [
            read.clone(),
            format!("PUT {MENU}"),
            read.clone(),
            format!("PATCH {MENU}/*1"),
            read,
            format!("DELETE {MENU}/*1"),
        ],
        "the asterisk of the id is sent as it is"
    );

    // Every request carries the user. A body says what it is.
    let authorization = Lab::authorization();
    assert!(
        requests
            .iter()
            .all(|request| { request.authorization.as_deref() == Some(authorization.as_str()) })
    );
    assert_eq!(requests[0].content_type, None);
    assert_eq!(
        requests[1].content_type.as_deref(),
        Some("application/json")
    );
    let body = |number: usize| serde_json::from_str::<serde_json::Value>(&requests[number].body);
    assert_eq!(
        body(1).unwrap(),
        json!({
            "name": NAME,
            "type": "A",
            "address": "192.0.2.10",
            "ttl": "300",
            "disabled": "false",
            "comment": marker("uid-1"),
        })
    );
    assert_eq!(
        body(3).unwrap(),
        json!({
            // The kind goes with the address: a name that changed from IPv6
            // to IPv4 changes its record.
            "type": "A",
            "address": "192.0.2.11",
            "disabled": "false",
            "comment": marker("uid-1"),
        })
    );
    assert_eq!(requests[5].body, "");
}

#[tokio::test]
async fn a_name_that_changes_family_loses_its_record_and_gets_one_of_the_other_kind() {
    let lab = Lab::shared();
    let router = lab.router().await;
    let provider = lab.provider(&router, 5);
    let v6 = IpAddr::V6(Ipv6Addr::new(0x2001, 0xdb8, 0, 0, 0, 0, 0, 10));
    let v4 = IpAddr::V4(VIP);
    let name = hostname("git");
    assert_eq!(
        provider
            .reconcile(&owner("uid-1"), &name, Some(&[v6]))
            .await
            .unwrap(),
        (Decision::InSync, true)
    );
    assert_eq!(router.records(NAME), [(v6.to_string(), marker("uid-1"))]);

    // To IPv4: one read, the AAAA record goes, an A record comes. Nothing
    // else: the record that went is not asked for again.
    for (wanted, kind, gone) in [(v4, "A", "AAAA"), (v6, "AAAA", "A")] {
        let before = router.requests().len();
        assert_eq!(
            provider
                .reconcile(&owner("uid-1"), &name, Some(&[wanted]))
                .await
                .unwrap(),
            (Decision::InSync, true)
        );
        let requests = router.requests();
        let written = &requests[before..];
        assert_eq!(
            written
                .iter()
                .map(|request| request.method.as_str())
                .collect::<Vec<_>>(),
            ["GET", "DELETE", "PUT"],
            "{gone} gives way to {kind}"
        );
        assert!(
            written[1].target.contains("*"),
            "the {gone} record goes by its id: {}",
            written[1].target
        );
        let body = |number: usize| serde_json::from_str::<serde_json::Value>(&written[number].body);
        assert_eq!(body(2).unwrap()["type"], kind);
        assert_eq!(body(2).unwrap()["address"], wanted.to_string());
        assert_eq!(
            router.records(NAME),
            [(wanted.to_string(), marker("uid-1"))]
        );
        assert_eq!(router.count(NAME), 1, "nothing of the other family is left");
    }
}

#[tokio::test]
async fn two_reconciles_at_once_take_turns_on_the_router() {
    let lab = Lab::shared();
    let router = lab.router().await;
    let provider = std::sync::Arc::new(lab.provider(&router, 5));

    // One provider serves every pass, and the controller reconciles with a
    // concurrency of its own: the turn holds the read and the writes of one
    // reconcile together, so the two pass over the router one after the
    // other, and no request of the one meets the answer of the other.
    let first = {
        let provider = provider.clone();
        tokio::spawn(async move { reconcile(&provider, "one", "uid-1", Some(VIP)).await })
    };
    let second = {
        let provider = provider.clone();
        tokio::spawn(async move { reconcile(&provider, "two", "uid-1", Some(OTHER)).await })
    };
    for result in [first, second] {
        assert_eq!(result.await.unwrap().unwrap(), (Decision::InSync, true));
    }
    let requests = router.requests();
    let methods = requests
        .iter()
        .map(|request| request.method.as_str())
        .collect::<Vec<_>>();
    assert_eq!(
        methods,
        ["GET", "PUT", "GET", "PUT"],
        "each reconcile reads, then writes: {methods:?}"
    );
    assert_eq!(router.count("one.home.example.com"), 1);
    assert_eq!(router.count("two.home.example.com"), 1);
}

#[tokio::test]
async fn several_addresses_give_a_record_each_and_the_list_changes_one_record_at_a_time() {
    let lab = Lab::shared();
    let router = lab.router().await;
    let provider = lab.provider(&router, 5);
    let name = hostname("git");
    let third = Ipv4Addr::new(192, 0, 2, 12);
    let both: Vec<IpAddr> = [VIP, OTHER].into_iter().map(IpAddr::V4).collect();
    let one: Vec<IpAddr> = vec![IpAddr::V4(VIP)];
    let others: Vec<IpAddr> = [OTHER, third].into_iter().map(IpAddr::V4).collect();
    let said = [
        (VIP.to_string(), marker("uid-1")),
        (OTHER.to_string(), marker("uid-1")),
    ];

    // Create: a read and two PUTs.
    assert_eq!(
        provider
            .reconcile(&owner("uid-1"), &name, Some(&both))
            .await
            .unwrap(),
        (Decision::InSync, true)
    );
    assert_eq!(router.records(NAME), said);

    // In sync: nothing is written.
    assert_eq!(
        provider
            .reconcile(&owner("uid-1"), &name, Some(&both))
            .await
            .unwrap(),
        (Decision::InSync, false)
    );
    assert_eq!(router.writes(), 2, "only the two creations wrote");

    // One address leaves: a read and a DELETE, and the record that stays is
    // not asked for.
    let before = router.requests().len();
    assert_eq!(
        provider
            .reconcile(&owner("uid-1"), &name, Some(&one))
            .await
            .unwrap(),
        (Decision::InSync, true)
    );
    assert_eq!(methods_since(&router, before), ["GET", "DELETE"]);
    assert_eq!(router.records(NAME), said[..1]);

    // Two others are wanted: the record there is given one of them, and the
    // other is made.
    let before = router.requests().len();
    assert_eq!(
        provider
            .reconcile(&owner("uid-1"), &name, Some(&others))
            .await
            .unwrap(),
        (Decision::InSync, true)
    );
    assert_eq!(methods_since(&router, before), ["GET", "PATCH", "PUT"]);
    assert_eq!(
        router.records(NAME),
        [
            (OTHER.to_string(), marker("uid-1")),
            (third.to_string(), marker("uid-1"))
        ]
    );
}

#[tokio::test]
async fn addresses_of_both_families_give_an_a_and_an_aaaa_record_and_either_can_leave() {
    let lab = Lab::shared();
    let router = lab.router().await;
    let provider = lab.provider(&router, 5);
    let name = hostname("git");
    let v6 = IpAddr::V6(Ipv6Addr::new(0x2001, 0xdb8, 0, 0, 0, 0, 0, 10));
    let both = vec![IpAddr::V4(VIP), v6];
    let only4 = vec![IpAddr::V4(VIP)];
    let only6 = vec![v6];

    // Create: a read, an A record and an AAAA record.
    assert_eq!(
        provider
            .reconcile(&owner("uid-1"), &name, Some(&both))
            .await
            .unwrap(),
        (Decision::InSync, true)
    );
    assert_eq!(methods_since(&router, 0), ["GET", "PUT", "PUT"]);
    assert_eq!(
        router.records(NAME),
        [
            (VIP.to_string(), marker("uid-1")),
            (v6.to_string(), marker("uid-1"))
        ]
    );

    // The IPv6 address leaves: the AAAA record goes by its id, and the A
    // record is not touched.
    let before = router.requests().len();
    assert_eq!(
        provider
            .reconcile(&owner("uid-1"), &name, Some(&only4))
            .await
            .unwrap(),
        (Decision::InSync, true)
    );
    assert_eq!(methods_since(&router, before), ["GET", "DELETE"]);
    assert_eq!(router.records(NAME), [(VIP.to_string(), marker("uid-1"))]);

    // And the IPv4 one leaves.
    let before = router.requests().len();
    assert_eq!(
        provider
            .reconcile(&owner("uid-1"), &name, Some(&only6))
            .await
            .unwrap(),
        (Decision::InSync, true)
    );
    assert_eq!(methods_since(&router, before), ["GET", "DELETE", "PUT"]);
    assert_eq!(router.records(NAME), [(v6.to_string(), marker("uid-1"))]);
    assert_eq!(router.count(NAME), 1);
}

/// The methods of the requests the router had since `before`.
fn methods_since(router: &Router, before: usize) -> Vec<String> {
    router.requests()[before..]
        .iter()
        .map(|request| request.method.clone())
        .collect()
}
