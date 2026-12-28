//! The UPDATE of every change of the planner: its prerequisites, its
//! records and its marker, and the query of an observation.

use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};

use hickory_net::proto::op::{OpCode, UpdateMessage};
use hickory_net::proto::rr::RecordType;
use hickory_net::proto::rr::rdata::CNAME;
use hickory_net::proto::rr::rdata::a::A;
use hickory_net::proto::rr::rdata::aaaa::AAAA;
use hickory_net::proto::rr::{DNSClass, Name, RData, Record};

use crate::config::Zone;
use crate::model::{Hostname, Owner};
use crate::planner::dns::Change;
use crate::providers::coredns::message;

const VIP: Ipv4Addr = Ipv4Addr::new(192, 0, 2, 10);
/// The same, as what a name must resolve to.
const WANTED: IpAddr = IpAddr::V4(VIP);
const TTL: u32 = 300;

fn owner() -> Owner {
    Owner {
        cluster: "home-1".to_owned(),
        namespace: "git".to_owned(),
        name: "git".to_owned(),
        uid: "uid-1".to_owned(),
    }
}

fn hostname() -> Hostname {
    Hostname::parse("git.home.example.com").unwrap()
}

fn zone() -> Zone {
    Zone::parse("home.example.com").unwrap()
}

fn name(text: &str) -> Name {
    Name::from_ascii(text).unwrap()
}

fn record(name: &str, _record_type: RecordType, data: RData) -> Record {
    Record::from_rdata(Name::from_ascii(name).unwrap(), TTL, data)
}

fn txt(text: &str) -> RData {
    RData::TXT(
        hickory_net::proto::rr::rdata::txt::TXT::try_new([text.as_bytes()].into_iter()).unwrap(),
    )
}

/// `(class, type)` of a record of a section.
fn shape(record: &Record) -> (DNSClass, RecordType) {
    (record.dns_class, record.record_type())
}

fn text_of(record: &Record) -> String {
    let RData::TXT(txt) = &record.data else {
        panic!("a TXT record")
    };
    txt.txt_data
        .iter()
        .flat_map(|part| part.iter().copied())
        .map(char::from)
        .collect()
}

#[test]
fn a_creation_is_one_update_that_requires_the_name_to_be_free() {
    let message = message::update(
        &zone(),
        &owner(),
        &hostname(),
        &[WANTED],
        &[Change::Create],
        TTL,
    );
    assert_eq!(message.metadata.op_code, OpCode::Update);
    assert!(!message.metadata.recursion_desired);
    assert_eq!(message.queries[0].name(), &name("home.example.com."));
    assert_eq!(message.queries[0].query_type(), RecordType::SOA);
    // Free: no A record and no AAAA record may have appeared since.
    assert_eq!(message.answers.len(), 2);
    assert_eq!(shape(&message.answers[0]), (DNSClass::NONE, RecordType::A));
    assert_eq!(message.answers[0].name, name("git.home.example.com."));
    assert_eq!(
        shape(&message.answers[1]),
        (DNSClass::NONE, RecordType::AAAA)
    );
    assert_eq!(message.answers[1].name, name("git.home.example.com."));
    assert_eq!(message.updates().len(), 2);
    let address = &message.updates()[0];
    assert_eq!(shape(address), (DNSClass::IN, RecordType::A));
    assert_eq!(address.ttl, TTL);
    assert_eq!(address.data, RData::A(A(VIP)));
    let marker = &message.updates()[1];
    assert_eq!(shape(marker), (DNSClass::IN, RecordType::TXT));
    assert_eq!(marker.ttl, TTL, "the marker carries the TTL of the records");
    assert_eq!(text_of(marker), "homie/owner=home-1/git/git/uid-1");
}

#[test]
fn an_ipv6_address_is_one_aaaa_record_next_to_the_marker() {
    let wanted = IpAddr::V6(Ipv6Addr::new(0x2001, 0xdb8, 0, 0, 0, 0, 0, 0x10));
    let message = message::update(
        &zone(),
        &owner(),
        &hostname(),
        &[wanted],
        &[Change::Create],
        TTL,
    );
    assert_eq!(message.answers.len(), 2);
    assert_eq!(message.updates().len(), 2);
    assert_eq!(
        shape(&message.updates()[0]),
        (DNSClass::IN, RecordType::AAAA)
    );
    assert_eq!(
        message.updates()[0].data,
        RData::AAAA(AAAA(Ipv6Addr::new(0x2001, 0xdb8, 0, 0, 0, 0, 0, 0x10)))
    );
    assert_eq!(
        shape(&message.updates()[1]),
        (DNSClass::IN, RecordType::TXT)
    );
}

#[test]
fn the_records_of_the_other_family_go_when_the_name_changes_family() {
    // The name resolved to IPv4 and resolves to IPv6 now: the A records go,
    // and no AAAA record is written by that change.
    let wanted = IpAddr::V6(Ipv6Addr::new(0x2001, 0xdb8, 0, 0, 0, 0, 0, 0x10));
    let message = message::update(
        &zone(),
        &owner(),
        &hostname(),
        &[wanted],
        &[
            Change::Address { remove: vec![VIP] },
            Change::Address6 { remove: vec![] },
        ],
        TTL,
    );
    assert_eq!(message.answers.len(), 2);
    assert_eq!(shape(&message.answers[0]), (DNSClass::ANY, RecordType::A));
    assert_eq!(
        shape(&message.answers[1]),
        (DNSClass::NONE, RecordType::AAAA)
    );
    assert_eq!(message.updates().len(), 2);
    assert_eq!(shape(&message.updates()[0]), (DNSClass::ANY, RecordType::A));
    assert_eq!(
        shape(&message.updates()[1]),
        (DNSClass::IN, RecordType::AAAA)
    );
}

#[test]
fn replacing_the_address_requires_our_record_and_deletes_the_rrset_first() {
    let message = message::update(
        &zone(),
        &owner(),
        &hostname(),
        &[WANTED],
        &[Change::Address {
            remove: vec![Ipv4Addr::new(192, 0, 2, 11)],
        }],
        TTL,
    );
    assert_eq!(shape(&message.answers[0]), (DNSClass::ANY, RecordType::A));
    assert_eq!(shape(&message.updates()[0]), (DNSClass::ANY, RecordType::A));
    assert_eq!(message.updates()[0].ttl, 0);
    assert_eq!(message.updates()[1].data, RData::A(A(VIP)));
}

#[test]
fn a_record_gone_under_our_marker_is_created_like_on_a_free_name() {
    let message = message::update(
        &zone(),
        &owner(),
        &hostname(),
        &[WANTED],
        &[Change::Address { remove: vec![] }],
        TTL,
    );
    assert_eq!(shape(&message.answers[0]), (DNSClass::NONE, RecordType::A));
    assert_eq!(message.updates().len(), 1, "nothing to delete");
}

#[test]
fn an_adoption_replaces_the_old_marker_by_its_data_and_leaves_other_records() {
    let message = message::update(
        &zone(),
        &owner(),
        &hostname(),
        &[],
        &[Change::Adopt {
            previous: "homie/owner=home-1/git/git/uid-0".to_owned(),
        }],
        TTL,
    );
    assert!(message.answers.is_empty());
    assert_eq!(
        shape(&message.updates()[0]),
        (DNSClass::NONE, RecordType::TXT)
    );
    assert_eq!(
        text_of(&message.updates()[0]),
        "homie/owner=home-1/git/git/uid-0"
    );
    assert_eq!(
        shape(&message.updates()[1]),
        (DNSClass::IN, RecordType::TXT)
    );
    assert_eq!(
        text_of(&message.updates()[1]),
        "homie/owner=home-1/git/git/uid-1"
    );
}

#[test]
fn a_removal_deletes_the_address_and_our_markers_and_no_other_txt() {
    let message = message::update(
        &zone(),
        &owner(),
        &hostname(),
        &[],
        &[Change::Remove {
            markers: vec!["homie/owner=home-1/git/git/uid-1".to_owned()],
        }],
        TTL,
    );
    assert_eq!(shape(&message.updates()[0]), (DNSClass::ANY, RecordType::A));
    assert_eq!(
        message.updates().len(),
        3,
        "the TXT RRset is never deleted as a whole"
    );
    assert_eq!(shape(&message.updates()[0]), (DNSClass::ANY, RecordType::A));
    // The records of the other family go too: a name that changed family
    // leaves nothing behind.
    assert_eq!(
        shape(&message.updates()[1]),
        (DNSClass::ANY, RecordType::AAAA)
    );
    assert_eq!(
        shape(&message.updates()[2]),
        (DNSClass::NONE, RecordType::TXT)
    );
}

#[test]
fn observing_reads_the_addresses_of_both_families_the_markers_and_what_takes_the_name() {
    let hostname = hostname();
    let answers = vec![
        record("git.home.example.com.", RecordType::A, RData::A(A(VIP))),
        record(
            "git.home.example.com.",
            RecordType::TXT,
            txt("homie/owner=home-1/git/git/uid-1"),
        ),
        record(
            "git.home.example.com.",
            RecordType::TXT,
            txt("some-verification=abc"),
        ),
        record(
            "other.home.example.com.",
            RecordType::A,
            RData::A(A(Ipv4Addr::new(192, 0, 2, 99))),
        ),
    ];
    let observed = message::observed(&hostname, &answers);
    assert_eq!(observed.addresses, [VIP]);
    assert!(observed.addresses_v6.is_empty());
    assert_eq!(observed.markers, ["homie/owner=home-1/git/git/uid-1"]);
    assert!(!observed.taken);

    let v6 = Ipv6Addr::new(0x2001, 0xdb8, 0, 0, 0, 0, 0, 0x10);
    let observed = message::observed(
        &hostname,
        &[record(
            "git.home.example.com.",
            RecordType::AAAA,
            RData::AAAA(AAAA(v6)),
        )],
    );
    assert_eq!(observed.addresses_v6, [v6]);
    assert!(observed.addresses.is_empty());
    assert!(!observed.taken, "an address is not a CNAME");

    let taken = message::observed(
        &hostname,
        &[record(
            "git.home.example.com.",
            RecordType::CNAME,
            RData::CNAME(CNAME(name("elsewhere.example.com."))),
        )],
    );
    assert!(taken.taken && taken.addresses.is_empty());
}

#[test]
fn a_cname_beside_the_marker_and_the_address_is_read_with_them() {
    // The marker and the address of homie are at the name, and a CNAME
    // record is there besides: all three are read, and the name is taken.
    let answers = vec![
        record("git.home.example.com.", RecordType::A, RData::A(A(VIP))),
        record(
            "git.home.example.com.",
            RecordType::TXT,
            txt("homie/owner=home-1/git/git/uid-1"),
        ),
        record(
            "git.home.example.com.",
            RecordType::CNAME,
            RData::CNAME(CNAME(name("elsewhere.example.com."))),
        ),
    ];
    let observed = message::observed(&hostname(), &answers);
    assert_eq!(observed.addresses, [VIP]);
    assert_eq!(observed.markers, ["homie/owner=home-1/git/git/uid-1"]);
    assert!(observed.taken);
}

#[test]
fn the_queries_ask_for_one_type_at_the_name_without_recursion() {
    let query = message::query(&hostname(), RecordType::TXT);
    assert_eq!(query.metadata.op_code, OpCode::Query);
    assert!(!query.metadata.recursion_desired);
    assert_eq!(query.queries[0].name(), &name("git.home.example.com."));
    assert_eq!(query.queries[0].query_type(), RecordType::TXT);
}

#[test]
fn a_marker_longer_than_one_character_string_is_split_and_read_back() {
    // A name of the API server may be 253 characters long: the marker of
    // such an Exposure does not fit into one character-string.
    let owner = Owner {
        cluster: "home-1".to_owned(),
        namespace: "git".to_owned(),
        name: "a".repeat(253),
        uid: "5d5a8f2e-1c3b-4a2d-9e6f-0b7c8d1e2f3a".to_owned(),
    };
    let marker = owner.marker();
    assert!(marker.len() > 255, "{}", marker.len());

    let created = message::update(
        &zone(),
        &owner,
        &hostname(),
        &[WANTED],
        &[Change::Create],
        TTL,
    );
    let marker_record = &created.updates()[1];
    assert_eq!(shape(marker_record), (DNSClass::IN, RecordType::TXT));
    let RData::TXT(txt) = &marker_record.data else {
        panic!("a TXT record")
    };
    assert!(
        txt.txt_data.iter().all(|part| part.len() <= 255),
        "every character-string holds at most 255 octets"
    );
    let read_back = message::observed(&hostname(), std::slice::from_ref(marker_record));
    assert_eq!(
        read_back.markers,
        [marker.as_str()],
        "the parts are read as one text"
    );

    // The deletion of that marker, when the object is adopted, carries the
    // data of the record as it was written.
    let adopted = message::update(
        &zone(),
        &owner,
        &hostname(),
        &[],
        &[Change::Adopt {
            previous: marker.clone(),
        }],
        TTL,
    );
    assert_eq!(
        shape(&adopted.updates()[0]),
        (DNSClass::NONE, RecordType::TXT)
    );
    assert_eq!(adopted.updates()[0].ttl, 0);
    assert_eq!(
        adopted.updates()[0].data,
        marker_record.data,
        "the deletion matches the record that was written"
    );
}

#[test]
fn several_addresses_give_a_record_each_and_a_change_takes_its_family_alone() {
    let other = IpAddr::V4(Ipv4Addr::new(192, 0, 2, 11));
    let v6 = IpAddr::V6(Ipv6Addr::new(0x2001, 0xdb8, 0, 0, 0, 0, 0, 0x10));
    // The IPv6 address comes first in the list: the A records come first
    // all the same.
    let wanted = [v6, WANTED, other];
    let of = |message: &hickory_net::proto::op::Message| {
        message
            .updates()
            .iter()
            .map(|record| (shape(record).1, record.data.clone()))
            .collect::<Vec<_>>()
    };

    // A creation: a record for every address, and the marker.
    let created = message::update(
        &zone(),
        &owner(),
        &hostname(),
        &wanted,
        &[Change::Create],
        TTL,
    );
    assert_eq!(
        of(&created),
        [
            (RecordType::A, RData::A(A(VIP))),
            (RecordType::A, RData::A(A(Ipv4Addr::new(192, 0, 2, 11)))),
            (
                RecordType::AAAA,
                RData::AAAA(AAAA(Ipv6Addr::new(0x2001, 0xdb8, 0, 0, 0, 0, 0, 0x10)))
            ),
            (RecordType::TXT, txt(&owner().marker())),
        ]
    );

    // A change of the A records deletes the RRset and writes the two IPv4
    // addresses, and no AAAA.
    let replaced = message::update(
        &zone(),
        &owner(),
        &hostname(),
        &wanted,
        &[Change::Address { remove: vec![VIP] }],
        TTL,
    );
    assert_eq!(shape(&replaced.answers[0]), (DNSClass::ANY, RecordType::A));
    assert_eq!(replaced.updates().len(), 3);
    assert_eq!(
        shape(&replaced.updates()[0]),
        (DNSClass::ANY, RecordType::A)
    );
    assert_eq!(
        of(&replaced)[1..],
        [
            (RecordType::A, RData::A(A(VIP))),
            (RecordType::A, RData::A(A(Ipv4Addr::new(192, 0, 2, 11)))),
        ]
    );

    // A change of the AAAA records writes the IPv6 address and no A record.
    let replaced6 = message::update(
        &zone(),
        &owner(),
        &hostname(),
        &wanted,
        &[Change::Address6 { remove: vec![] }],
        TTL,
    );
    assert_eq!(
        shape(&replaced6.answers[0]),
        (DNSClass::NONE, RecordType::AAAA)
    );
    assert_eq!(of(&replaced6).len(), 1);
    assert_eq!(shape(&replaced6.updates()[0]).1, RecordType::AAAA);

    // The list lost its IPv6 address: the AAAA records go, and nothing takes
    // their place.
    let gone = message::update(
        &zone(),
        &owner(),
        &hostname(),
        &[WANTED, other],
        &[Change::Address6 {
            remove: vec![Ipv6Addr::new(0x2001, 0xdb8, 0, 0, 0, 0, 0, 0x10)],
        }],
        TTL,
    );
    assert_eq!(shape(&gone.answers[0]), (DNSClass::ANY, RecordType::AAAA));
    assert_eq!(gone.updates().len(), 1);
    assert_eq!(shape(&gone.updates()[0]), (DNSClass::ANY, RecordType::AAAA));
}
