//! What the provider of CoreDNS does with a record it did not write, at a
//! name HOMIE holds: nothing is sent. Against a server of this process
//! ([`common::coredns::table_server`]) that answers from a table and counts
//! what is sent to it. The same against the real server is in
//! `coredns_address.rs`.

mod common;

use std::net::{Ipv6Addr, SocketAddr};
use std::sync::atomic::Ordering;

use common::coredns::{KEY, VIP, ZONE, hostname, owner, record, table_server, txt};
use hickory_net::proto::rr::Name;
use hickory_net::proto::rr::RData;
use hickory_net::proto::rr::RecordType;
use hickory_net::proto::rr::rdata::CNAME;
use hickory_net::proto::rr::rdata::a::A;
use hickory_net::proto::rr::rdata::aaaa::AAAA;
use homie::config::CoreDnsConfig;
use homie::planner::dns::Decision;
use homie::providers::coredns::CoreDns;

/// An address the administrator gave by hand.
const V6: Ipv6Addr = Ipv6Addr::new(0x2001, 0xdb8, 0, 0, 0, 0, 0, 99);

/// A provider that speaks to the server of the table. Every test gets a
/// key file of its own: the tests of a binary run at the same time, and a
/// file written again while another test reads it is empty for a moment.
fn pointed_at(address: SocketAddr) -> CoreDns {
    let key = common::fixture().dir().join(format!(
        "tsig-of-the-table-{:?}.key",
        std::thread::current().id()
    ));
    std::fs::write(&key, "a2V5LW9mLWEtc2VydmVyLXRoYXQtaXMtbm90LXRoZXJlCg==").unwrap();
    let config: CoreDnsConfig = serde_saphyr::from_str(&format!(
        "server: '{}'\nzones: [{ZONE}]\ntsig: {{ keyName: {KEY}, secretFile: '{}' }}\ntimeoutSeconds: 2\n",
        address,
        key.display(),
    ))
    .unwrap();
    CoreDns::new(&config, 300).expect("the provider starts")
}

#[tokio::test]
async fn an_aaaa_of_the_administrator_next_to_ours_is_left_alone_and_nothing_is_sent() {
    // HOMIE holds the name with an A record, and an administrator added an
    // AAAA record by hand. The marker is one TXT for the whole name, and
    // HOMIE never wrote an AAAA record there. While the wanted family
    // answers as it must, nothing is sent: what is under the marker is left
    // as it is, and it is a conflict.
    let table = table_server(vec![
        record("ours", RecordType::A, RData::A(A(VIP))),
        record("ours", RecordType::AAAA, RData::AAAA(AAAA(V6))),
        txt("ours", &owner("uid-1").marker()),
    ])
    .await;
    let provider = pointed_at(table.address);

    let (decision, changed) = provider
        .reconcile(&owner("uid-1"), &hostname("ours"), Some(&[VIP.into()]))
        .await
        .expect("the provider answers: nothing was sent to the server");

    assert!(matches!(decision, Decision::Conflict(_)), "{decision:?}");
    assert!(!changed);
    assert_eq!(table.updates.load(Ordering::SeqCst), 0);
    let Decision::Conflict(message) = decision else {
        unreachable!("a conflict was said")
    };
    assert!(
        message.contains("AAAA records under the marker of homie"),
        "{message}"
    );
}

#[tokio::test]
async fn a_change_of_family_is_sent_with_what_is_under_the_marker() {
    // The Exposure changes family: the message writes the family it asks
    // for, and the records of the other family under the marker go with it.
    let table = table_server(vec![
        record("ours", RecordType::A, RData::A(A(VIP))),
        txt("ours", &owner("uid-1").marker()),
    ])
    .await;
    let provider = pointed_at(table.address);

    let result = provider
        .reconcile(&owner("uid-1"), &hostname("ours"), Some(&[V6.into()]))
        .await;

    // The server of the table signs nothing, so the provider refuses its
    // answer: that is the proof that an UPDATE was sent.
    assert!(result.is_err(), "{result:?}");
    assert_eq!(table.updates.load(Ordering::SeqCst), 1);
}

#[tokio::test]
async fn a_cname_beside_our_marker_and_our_record_is_a_conflict_and_nothing_is_sent() {
    // HOMIE holds the name with its record and its marker, and a CNAME
    // record is at the name besides them. The name answers as that alias:
    // a conflict, and nothing is sent, although the record answers as the
    // name must.
    let table = table_server(vec![
        record("ours", RecordType::A, RData::A(A(VIP))),
        txt("ours", &owner("uid-1").marker()),
        record(
            "ours",
            RecordType::CNAME,
            RData::CNAME(CNAME(Name::from_ascii("elsewhere.example.com.").unwrap())),
        ),
    ])
    .await;
    let provider = pointed_at(table.address);

    let (decision, changed) = provider
        .reconcile(&owner("uid-1"), &hostname("ours"), Some(&[VIP.into()]))
        .await
        .expect("the provider answers: nothing was sent to the server");

    let Decision::Conflict(message) = decision else {
        unreachable!("a conflict was said")
    };
    assert!(
        message.contains("CNAME record under the marker of homie"),
        "{message}"
    );
    assert!(!changed);
    assert_eq!(table.updates.load(Ordering::SeqCst), 0);
}
