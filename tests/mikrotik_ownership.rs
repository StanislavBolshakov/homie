//! The provider of MikroTik against the stand-in for its REST API: what of a
//! name is homie's and what is not. A record without the marker of this
//! Exposure is foreign and blocks the write; a record of ours that was
//! disabled by hand is the one exception, and the family of the record
//! decides which one it is.

mod common;

use common::mikrotik::{Lab, OTHER, VIP, hostname, owner, reconcile};
use common::router::Router;
use homie::planner::dns::Decision;
use serde_json::{Value, json};

const NAME: &str = "git.home.example.com";

fn marker(uid: &str) -> String {
    owner(uid).marker()
}

/// The text of a conflict. Anything else fails the test.
fn conflict(decision: Decision) -> String {
    match decision {
        Decision::Conflict(text) => text,
        other => panic!("a conflict: {other:?}"),
    }
}

#[tokio::test]
async fn nothing_that_is_not_marked_as_ours_is_touched() {
    let lab = Lab::shared();
    let router = lab.router().await;
    let provider = lab.provider(&router, 5);
    let name = |label: &str| format!("{label}.home.example.com");

    // A record an administrator made: a conflict, and no write.
    router.seed(&name("taken"), "192.0.2.11", "");
    let (decision, changed) = reconcile(&provider, "taken", "uid-1", Some(VIP))
        .await
        .unwrap();
    assert!(conflict(decision).contains("without a marker of homie"));
    assert!(!changed);
    assert_eq!(router.writes(), 0);
    assert_eq!(
        router.records(&name("taken")),
        [("192.0.2.11".to_owned(), String::new())]
    );

    // A marker of another owner.
    router.seed(
        &name("theirs"),
        "192.0.2.11",
        "homie/owner=home-2/git/git/uid-9",
    );
    let decision = reconcile(&provider, "theirs", "uid-1", Some(VIP))
        .await
        .unwrap()
        .0;
    assert!(conflict(decision).contains("marked for another owner"));
    assert_eq!(router.writes(), 0);

    // A marker of this Exposure under an old UID: adopted. A PATCH for the
    // marker, and one for the address, which is not ours yet.
    router.seed(&name("old"), "192.0.2.11", &marker("uid-0"));
    assert_eq!(
        reconcile(&provider, "old", "uid-1", Some(VIP))
            .await
            .unwrap(),
        (Decision::InSync, true)
    );
    assert_eq!(
        router.records(&name("old")),
        [(VIP.to_string(), marker("uid-1"))]
    );
    assert_eq!(router.writes(), 2);

    // A record of the DHCP server with the same name: not there, and it stays.
    router.seed_dynamic(&name("lease"), "192.0.2.99");
    assert_eq!(
        reconcile(&provider, "lease", "uid-1", Some(VIP))
            .await
            .unwrap(),
        (Decision::InSync, true)
    );
    assert_eq!(
        router.records(&name("lease")),
        [(VIP.to_string(), marker("uid-1"))]
    );
    assert_eq!(router.count(&name("lease")), 2);

    // A record of somebody else's next to ours: the address is not changed,
    // and nothing is deleted.
    reconcile(&provider, "next", "uid-1", Some(VIP))
        .await
        .unwrap();
    router.seed(&name("next"), "192.0.2.12", "");
    let decision = reconcile(&provider, "next", "uid-1", Some(OTHER))
        .await
        .unwrap()
        .0;
    assert!(conflict(decision).contains("next to the record of homie"),);
    assert_eq!(
        router.records(&name("next")),
        [
            (VIP.to_string(), marker("uid-1")),
            ("192.0.2.12".to_owned(), String::new())
        ]
    );
    // Removing ours leaves theirs.
    assert_eq!(
        reconcile(&provider, "next", "uid-1", None).await.unwrap(),
        (Decision::InSync, true)
    );
    assert_eq!(
        router.records(&name("next")),
        [("192.0.2.12".to_owned(), String::new())]
    );

    // A record of ours that was disabled by hand: enabled again.
    reconcile(&provider, "off", "uid-1", Some(VIP))
        .await
        .unwrap();
    router.disable(&name("off"));
    assert_eq!(
        reconcile(&provider, "off", "uid-1", Some(VIP))
            .await
            .unwrap(),
        (Decision::InSync, true)
    );
    assert_eq!(router.disabled(&name("off")), 0);

    // A disabled record of somebody else's does not answer: no obstacle.
    router.seed(&name("aside"), "192.0.2.13", "");
    router.disable(&name("aside"));
    assert_eq!(
        reconcile(&provider, "aside", "uid-1", Some(VIP))
            .await
            .unwrap(),
        (Decision::InSync, true)
    );
    assert_eq!(router.disabled(&name("aside")), 1);
}

#[tokio::test]
async fn a_lease_or_a_txt_record_next_to_ours_is_no_conflict() {
    let lab = Lab::shared();
    let router = lab.router().await;
    let provider = lab.provider(&router, 5);
    assert_eq!(
        reconcile(&provider, "git", "uid-1", Some(VIP))
            .await
            .unwrap(),
        (Decision::InSync, true)
    );

    // A lease of the DHCP server with the same name: not there as far as
    // homie is concerned, and the address changes all the same.
    router.seed_dynamic(NAME, "192.0.2.99");
    assert_eq!(
        reconcile(&provider, "git", "uid-1", Some(OTHER))
            .await
            .unwrap(),
        (Decision::InSync, true)
    );
    assert_eq!(router.records(NAME), [(OTHER.to_string(), marker("uid-1"))]);
    assert_eq!(router.count(NAME), 2, "the lease of the router stays");

    // A verification record of somebody else at the same name: it is not an
    // A, an AAAA or a CNAME, and it is not touched either.
    router.seed_txt(NAME, "some-verification=abc");
    assert_eq!(
        reconcile(&provider, "git", "uid-1", Some(VIP))
            .await
            .unwrap(),
        (Decision::InSync, true)
    );
    assert_eq!(router.count(NAME), 3);
    assert_eq!(
        router.records(NAME),
        [
            (VIP.to_string(), marker("uid-1")),
            (String::new(), String::new())
        ],
        "the TXT record of somebody else stays"
    );
}

#[tokio::test]
async fn an_aaaa_record_of_somebody_else_next_to_ours_is_a_conflict() {
    let lab = Lab::shared();
    let router = lab.router().await;
    let provider = lab.provider(&router, 5);
    let v6 = "2001:db8::11";

    // The name answers over IPv4 as it must, and an administrator adds an
    // AAAA record beside it. Its comment is not the marker of this
    // Exposure: a conflict, and nothing is written, pass after pass.
    assert_eq!(
        reconcile(&provider, "git", "uid-1", Some(VIP))
            .await
            .unwrap(),
        (Decision::InSync, true)
    );
    router.seed(NAME, v6, "");
    for _ in 0..2 {
        let (decision, changed) = reconcile(&provider, "git", "uid-1", Some(VIP))
            .await
            .unwrap();
        let text = conflict(decision);
        assert!(text.contains("next to the record of homie"), "{text}");
        assert!(!changed);
    }
    assert_eq!(router.writes(), 1, "only the first creation wrote");
    assert_eq!(
        router.records(NAME),
        [
            (VIP.to_string(), marker("uid-1")),
            (v6.to_owned(), String::new()),
        ],
        "the record of the administrator stays"
    );
}

#[tokio::test]
async fn a_cname_record_of_somebody_else_at_a_marked_name_is_a_conflict() {
    let lab = Lab::shared();
    let router = lab.router().await;
    let provider = lab.provider(&router, 5);

    // The record of homie answers as it must, and an administrator puts a
    // CNAME record at the name. The name now answers as that alias, and
    // HOMIE writes no CNAME: a conflict, and nothing is written, in sync or
    // not.
    assert_eq!(
        reconcile(&provider, "git", "uid-1", Some(VIP))
            .await
            .unwrap(),
        (Decision::InSync, true)
    );
    router.seed_record(NAME, "CNAME", Some("elsewhere.example.com"), "", false);
    for wanted in [Some(VIP), Some(OTHER)] {
        let (decision, changed) = reconcile(&provider, "git", "uid-1", wanted).await.unwrap();
        let text = conflict(decision);
        assert!(
            text.contains("CNAME record under the marker of homie"),
            "{text}"
        );
        assert!(!changed);
    }
    assert_eq!(router.writes(), 1, "only the first creation wrote");
    assert_eq!(router.count(NAME), 2, "the CNAME record stays");
}

#[tokio::test]
async fn a_record_of_ours_that_was_disabled_is_enabled_even_when_another_answers() {
    let lab = Lab::shared();
    let router = lab.router().await;
    let provider = lab.provider(&router, 5);

    // Two records of ours, both disabled by hand, the first enabled again:
    // the name already answers as it must, and the second stays disabled.
    router.seed(NAME, &VIP.to_string(), &marker("uid-1"));
    router.seed(NAME, &VIP.to_string(), &marker("uid-1"));
    router.disable(NAME);
    router.enable_first(NAME);

    assert_eq!(
        reconcile(&provider, "git", "uid-1", Some(VIP))
            .await
            .unwrap(),
        (Decision::InSync, true),
        "the disabled record of ours is dealt with"
    );
    assert_eq!(router.disabled(NAME), 0, "nothing of ours stays disabled");
    assert_eq!(router.count(NAME), 1, "two records of ours are merged");
    assert_eq!(router.records(NAME), [(VIP.to_string(), marker("uid-1"))]);
}

/// A record of the menu, as the stand-in answers it.
fn menu_record(id: &str, address: &str, comment: &str, disabled: bool) -> Value {
    let mut value = json!({
        ".id": id,
        "name": NAME,
        "type": "A",
        "address": address,
        "ttl": "1d",
        "dynamic": "false",
        "disabled": if disabled { "true" } else { "false" },
    });
    if !comment.is_empty() {
        value["comment"] = json!(comment);
    }
    value
}

#[tokio::test]
async fn a_disabled_record_of_ours_is_renewed_alike_in_whatever_order_the_reply_names_them() {
    let lab = Lab::shared();
    let vip = VIP.to_string();
    let other = OTHER.to_string();

    // Two records of ours: one answers as the name must, one was disabled by
    // hand and holds another address of the same family. Two routers hold
    // the same records, and one is made to answer the menu in the other
    // order.
    let seeded = |router: &Router| {
        router.seed_record(NAME, "A", Some(&vip), &marker("uid-1"), false);
        router.seed_record(NAME, "A", Some(&other), &marker("uid-1"), true);
    };
    let plain = lab.router().await;
    seeded(&plain);
    let reversed = lab.router().await;
    seeded(&reversed);
    reversed.fail(
        1,
        "200 OK",
        &json!([
            menu_record("*2", &other, &marker("uid-1"), true),
            menu_record("*1", &vip, &marker("uid-1"), false),
        ])
        .to_string(),
    );

    for router in [&plain, &reversed] {
        let provider = lab.provider(router, 5);
        assert_eq!(
            reconcile(&provider, "git", "uid-1", Some(VIP))
                .await
                .unwrap(),
            (Decision::InSync, true),
            "the disabled record of ours is dealt with"
        );
    }

    // The same records in the other order, the same requests to the router,
    // and the same record left on it.
    assert_eq!(
        plain.requests(),
        reversed.requests(),
        "the order of the reply decides nothing"
    );
    let left = [(vip.clone(), marker("uid-1"))];
    assert_eq!(plain.records(NAME), left);
    assert_eq!(reversed.records(NAME), left);
    assert_eq!(plain.count(NAME), 1);
    assert_eq!(reversed.count(NAME), 1);
}

#[tokio::test]
async fn a_conflict_next_to_ours_names_the_same_record_in_whatever_order_the_reply_says_them() {
    let lab = Lab::shared();
    let vip = VIP.to_string();

    // The record of homie answers with another address, and two records of
    // somebody else's are at the name. The pass plans the address and
    // refuses: what the conflict says it found must not follow the order of
    // the reply. One router answers the menu in the other order.
    let seeded = |router: &Router| {
        router.seed_record(NAME, "A", Some(&vip), &marker("uid-1"), false);
        router.seed_record(NAME, "A", Some("192.0.2.12"), "", false);
        router.seed_record(NAME, "A", Some("192.0.2.13"), "", false);
    };
    let plain = lab.router().await;
    seeded(&plain);
    let reversed = lab.router().await;
    seeded(&reversed);
    reversed.fail(
        1,
        "200 OK",
        &json!([
            menu_record("*3", "192.0.2.13", "", false),
            menu_record("*2", "192.0.2.12", "", false),
            menu_record("*1", &vip, &marker("uid-1"), false),
        ])
        .to_string(),
    );

    let mut said = Vec::new();
    for router in [&plain, &reversed] {
        let provider = lab.provider(router, 5);
        let (decision, changed) = reconcile(&provider, "git", "uid-1", Some(OTHER))
            .await
            .unwrap();
        assert!(!changed);
        match decision {
            Decision::Conflict(text) => said.push(text),
            other => panic!("a conflict: {other:?}"),
        }
    }
    assert_eq!(said[0], said[1], "the same record is named");
    assert!(
        said[0].contains("an A record 192.0.2.12 next to the record of homie"),
        "{}",
        said[0]
    );
    assert_eq!(plain.writes(), 0);
    assert_eq!(reversed.writes(), 0);
    assert_eq!(plain.requests(), reversed.requests());
}

#[tokio::test]
async fn a_disabled_record_of_the_other_family_is_left_alone_and_writes_nothing() {
    let lab = Lab::shared();
    let router = lab.router().await;
    let provider = lab.provider(&router, 5);
    let v6 = "2001:db8::10";

    // The Exposure answered over IPv6 once, and an administrator disabled
    // that record; now an A record answers as it must.
    assert_eq!(
        reconcile(&provider, "git", "uid-1", Some(VIP))
            .await
            .unwrap(),
        (Decision::InSync, true)
    );
    router.seed_record(NAME, "AAAA", Some(v6), &marker("uid-1"), true);
    assert_eq!(
        reconcile(&provider, "git", "uid-1", Some(VIP))
            .await
            .unwrap(),
        (Decision::InSync, false),
        "the name answers as it must, and the disabled record stays"
    );
    assert_eq!(router.writes(), 1, "only the first creation wrote");
    assert_eq!(router.disabled(NAME), 1, "the AAAA record stays disabled");
    assert_eq!(
        router.records(NAME),
        [
            (VIP.to_string(), marker("uid-1")),
            (v6.to_owned(), marker("uid-1")),
        ]
    );
}

#[tokio::test]
async fn a_record_under_the_name_in_another_case_is_seen_and_blocks() {
    let lab = Lab::shared();
    let router = lab.router().await;
    let provider = lab.provider(&router, 5);

    // The router keeps the name of a record in the case it was made in, and
    // a list asked for a name answers only what is written the same way. Its
    // DNS matches names without regard to case all the same, so the record
    // answers for the hostname: it is at it, as far as homie is concerned.
    let upper = "CASE.HOME.EXAMPLE.COM";
    router.seed(upper, "192.0.2.11", "");
    assert_eq!(
        provider.observe(&hostname("case")).await.unwrap().addresses,
        [OTHER]
    );
    let (decision, changed) = reconcile(&provider, "case", "uid-1", Some(VIP))
        .await
        .unwrap();
    assert!(conflict(decision).contains("without a marker of homie"));
    assert!(!changed);
    assert_eq!(router.writes(), 0, "nothing is created next to it");
    assert_eq!(
        router.records(upper),
        [("192.0.2.11".to_owned(), String::new())]
    );
}
