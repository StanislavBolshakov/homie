//! The provider of CoreDNS against the real server ([`common::coredns`]):
//! what it creates, what it adopts, what it leaves alone, and how it tells
//! the errors of the server apart. Not part of `cargo test`: it needs Docker.

mod common;

use std::net::Ipv4Addr;
use std::time::Duration;

use base64::Engine;
use common::coredns::Server;
use common::coredns::{
    KEY, OTHER, SECRET, VIP, ZONE, owner, raw_update, reconcile, record, records_at, txt, until_up,
};
use hickory_net::proto::op::{Message, OpCode, Query, UpdateMessage};
use hickory_net::proto::rr::rdata::CNAME;
use hickory_net::proto::rr::rdata::MX;
use hickory_net::proto::rr::rdata::a::A;
use hickory_net::proto::rr::{Name, RData, RecordType};
use hickory_net::runtime::TokioRuntimeProvider;
use homie::model::Hostname;
use homie::planner::dns::{Decision, Observed};
use homie::providers::ProviderError;
use homie::providers::coredns::exchange;

#[tokio::test]
#[ignore = "needs Docker and the image coredns/coredns:1.15.0"]
async fn against_a_real_coredns_the_provider_creates_replaces_adopts_and_removes() {
    let server = Server::start("create");
    until_up(&server).await;
    let provider = server.provider(5);

    // A record of the seed file is served, and is not ours to touch.
    assert_eq!(
        records_at(&provider, "seed").await.addresses,
        [Ipv4Addr::new(192, 0, 2, 1)]
    );

    // Create: an A record and the marker.
    assert_eq!(
        reconcile(&provider, "git", "uid-1", Some(VIP))
            .await
            .unwrap(),
        (Decision::InSync, true)
    );
    let git = records_at(&provider, "git").await;
    assert_eq!(git.addresses, [VIP]);
    assert_eq!(git.markers, [owner("uid-1").marker()]);

    // Again: nothing is sent.
    assert_eq!(
        reconcile(&provider, "git", "uid-1", Some(VIP))
            .await
            .unwrap(),
        (Decision::InSync, false)
    );

    // Replace: another address.
    assert_eq!(
        reconcile(&provider, "git", "uid-1", Some(OTHER))
            .await
            .unwrap(),
        (Decision::InSync, true)
    );
    assert_eq!(records_at(&provider, "git").await.addresses, [OTHER]);

    // Remove: both go.
    assert_eq!(
        reconcile(&provider, "git", "uid-1", None).await.unwrap(),
        (Decision::InSync, true)
    );
    assert_eq!(records_at(&provider, "git").await, Observed::free());
}

#[tokio::test]
#[ignore = "needs Docker and the image coredns/coredns:1.15.0"]
async fn against_a_real_coredns_nothing_foreign_is_touched() {
    // The `allow` rule of the server names `CNAME` too: the key of the tests
    // stands in for the key of an administrator that may write one.
    let server = Server::start_with("foreign", "A AAAA TXT CNAME");
    until_up(&server).await;
    let provider = server.provider(5);

    // A record an administrator made: no marker. It is a conflict.
    raw_update(
        &server,
        vec![record("taken", RecordType::A, RData::A(A(OTHER)))],
    )
    .await;
    let (decision, changed) = reconcile(&provider, "taken", "uid-1", Some(VIP))
        .await
        .unwrap();
    assert!(matches!(decision, Decision::Conflict(_)), "{decision:?}");
    assert!(!changed);
    assert_eq!(records_at(&provider, "taken").await.addresses, [OTHER]);
    assert!(records_at(&provider, "taken").await.markers.is_empty());

    // A marker of the same Exposure under another UID: adopted.
    raw_update(
        &server,
        vec![
            record("old", RecordType::A, RData::A(A(OTHER))),
            txt("old", &owner("uid-0").marker()),
        ],
    )
    .await;
    assert_eq!(
        reconcile(&provider, "old", "uid-1", Some(VIP))
            .await
            .unwrap(),
        (Decision::InSync, true)
    );
    let old = records_at(&provider, "old").await;
    assert_eq!(old.addresses, [VIP]);
    assert_eq!(old.markers, [owner("uid-1").marker()]);

    // A marker of another owner: a conflict, and nothing is sent.
    raw_update(
        &server,
        vec![
            record("theirs", RecordType::A, RData::A(A(OTHER))),
            txt("theirs", "homie/owner=home-2/git/git/uid-9"),
        ],
    )
    .await;
    let (decision, _) = reconcile(&provider, "theirs", "uid-1", Some(VIP))
        .await
        .unwrap();
    assert!(matches!(decision, Decision::Conflict(_)), "{decision:?}");
    assert_eq!(
        records_at(&provider, "theirs").await.markers,
        ["homie/owner=home-2/git/git/uid-9"]
    );

    // A verification record of someone else next to ours: kept, through it all.
    raw_update(&server, vec![txt("acme", "some-verification=abc")]).await;
    assert_eq!(
        reconcile(&provider, "acme", "uid-1", Some(VIP))
            .await
            .unwrap(),
        (Decision::InSync, true)
    );
    assert_eq!(
        records_at(&provider, "acme").await.markers,
        [owner("uid-1").marker()]
    );
    assert_eq!(
        reconcile(&provider, "acme", "uid-1", None).await.unwrap(),
        (Decision::InSync, true)
    );
    let acme = records_at(&provider, "acme").await;
    assert!(
        acme.addresses.is_empty() && acme.markers.is_empty(),
        "the TXT of someone else is not a marker: {acme:?}"
    );

    // A CNAME record an administrator made at a name of its own: the name is
    // an alias of another name, and it is a conflict for it, whichever
    // address is wanted. Nothing is sent, and the alias stays.
    raw_update(
        &server,
        vec![record(
            "alias",
            RecordType::CNAME,
            RData::CNAME(CNAME(Name::from_ascii("elsewhere.example.com.").unwrap())),
        )],
    )
    .await;
    for wanted in [Some(VIP), Some(OTHER)] {
        let (decision, changed) = reconcile(&provider, "alias", "uid-1", wanted)
            .await
            .unwrap();
        let Decision::Conflict(message) = decision else {
            panic!("a conflict was said: {wanted:?}")
        };
        assert!(
            message.contains("CNAME record without a marker of homie"),
            "{message}"
        );
        assert!(!changed);
    }
    let alias = records_at(&provider, "alias").await;
    assert!(
        alias.taken && alias.addresses.is_empty() && alias.markers.is_empty(),
        "{alias:?}"
    );

    // A name outside the zone: nothing is sent.
    assert_eq!(
        provider
            .reconcile(
                &owner("uid-1"),
                &Hostname::parse("git.example.org").unwrap(),
                Some(&[std::net::IpAddr::V4(VIP)]),
            )
            .await
            .unwrap(),
        (Decision::NotManaged, false)
    );
}

#[tokio::test]
#[ignore = "needs Docker and the image coredns/coredns:1.15.0"]
async fn against_a_real_coredns_the_errors_are_told_apart() {
    let server = Server::start("errors");
    until_up(&server).await;
    let provider = server.provider(2);

    // A key the server does not know: permanent, and it says why.
    let wrong = server.provider_with(2, "AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8=");
    let error = match reconcile(&wrong, "git", "uid-1", Some(VIP)).await {
        Err(error) => error,
        Ok((decision, _)) => panic!("the key is refused: {decision:?}"),
    };
    assert!(
        matches!(
            &error,
            ProviderError::Permanent {
                reason: "AuthenticationFailed",
                ..
            }
        ),
        "{error}"
    );
    assert_eq!(
        records_at(&provider, "git").await,
        Observed::free(),
        "nothing was written"
    );

    // A type outside the `allow` rule of the server: refused.
    let runtime = TokioRuntimeProvider::default();
    let key = exchange::Key::new(
        KEY,
        base64::engine::general_purpose::STANDARD
            .decode(SECRET)
            .unwrap(),
    );
    let mut message = Message::query();
    message.metadata.op_code = OpCode::Update;
    message.add_zone(Query::query(
        Name::from_ascii(format!("{ZONE}.")).unwrap(),
        RecordType::SOA,
    ));
    message.add_update(record(
        "mx",
        RecordType::MX,
        RData::MX(MX::new(10, Name::from_ascii("mail.example.com.").unwrap())),
    ));
    let answer = exchange::ask(
        &runtime,
        server.address(),
        Duration::from_secs(2),
        Some(&key),
        message,
    )
    .await
    .unwrap();
    assert!(matches!(
        exchange::applied(&answer),
        Err(ProviderError::Permanent {
            reason: "PermissionDenied",
            ..
        })
    ));

    // Nobody listens there: retryable.
    let closed = server.provider_elsewhere(
        std::net::SocketAddr::from((std::net::Ipv4Addr::LOCALHOST, common::closed_port().await)),
        1,
    );
    assert!(matches!(
        reconcile(&closed, "git", "uid-1", Some(VIP)).await,
        Err(ProviderError::Retryable(_))
    ));

    // A server that accepts and never answers: retryable, after the bound.
    let stalled = server.provider_elsewhere(common::tcp_server_that_stalls().await, 1);
    let started = std::time::Instant::now();
    assert!(matches!(
        reconcile(&stalled, "git", "uid-1", Some(VIP)).await,
        Err(ProviderError::Retryable(_))
    ));
    assert!(
        started.elapsed() < Duration::from_secs(10),
        "the bound holds"
    );
}
