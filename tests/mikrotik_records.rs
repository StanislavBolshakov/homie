//! The provider of MikroTik against the stand-in for its REST API: what it
//! creates, what it replaces, what it removes, and what it puts on the wire.
//! A run against a real router is a step of its own.

mod common;

use std::net::{IpAddr, Ipv6Addr};

use common::mikrotik::{Lab, OTHER, VIP, hostname, owner, reconcile};
use common::router::MENU;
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
            .reconcile(&owner("uid-1"), &name, Some(v6))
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
                .reconcile(&owner("uid-1"), &name, Some(wanted))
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
