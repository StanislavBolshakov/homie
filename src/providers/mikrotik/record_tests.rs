//! The records of the router: how an answer of the menu is read, what a
//! name is taken by, and the bodies of the writes.

use std::net::{Ipv4Addr, Ipv6Addr};

use serde_json::{Value, json};

use crate::model::Hostname;
use crate::planner::dns::Observed;
use crate::providers::mikrotik::record::{self, Flag, Record};

const VIP: Ipv4Addr = Ipv4Addr::new(192, 0, 2, 10);
const OTHER: Ipv4Addr = Ipv4Addr::new(192, 0, 2, 11);
const MARKER: &str = "homie/owner=home-1/git/git/uid-1";
const THEIRS: &str = "homie/owner=home-2/git/git/uid-9";

fn hostname() -> Hostname {
    Hostname::parse("git.home.example.com").unwrap()
}

/// A record as the router answers it: every value a string.
fn answer(id: &str, name: &str, kind: &str, fields: Value) -> Value {
    let mut value = json!({
        ".id": id,
        "name": name,
        "type": kind,
        "dynamic": "false",
        "disabled": "false",
    });
    for (key, field) in fields.as_object().expect("an object of fields") {
        value[key.as_str()] = field.clone();
    }
    value
}

fn parse(reply: &[Value]) -> Vec<Record> {
    record::parse(reply).expect("the records are read")
}

#[test]
fn a_reply_is_read_with_its_strings_and_its_booleans() {
    let records = parse(&[
        answer(
            "*1",
            "git.home.example.com",
            "A",
            json!({ "address": "192.0.2.10", "ttl": "1d", "comment": MARKER }),
        ),
        answer(
            "*2",
            "other.home.example.com",
            "A",
            json!({ "address": "192.0.2.11", "dynamic": true }),
        ),
        answer(
            "*3",
            "git.home.example.com",
            "AAAA",
            json!({ "address": "2001:db8::1", "dynamic": "yes" }),
        ),
    ]);
    assert_eq!(records[0].id, "*1");
    assert_eq!(records[0].address, Some(std::net::IpAddr::V4(VIP)));
    assert_eq!(records[0].comment, MARKER);
    assert_eq!(records[0].dynamic, Flag::No);
    assert_eq!(records[0].disabled, Flag::No);
    assert_eq!(records[1].comment, "", "a record without a comment");
    assert_eq!(
        records[1].dynamic,
        Flag::Yes,
        "a request with `.json` keeps the type"
    );
    assert_eq!(
        records[2].address,
        Some(std::net::IpAddr::V6(Ipv6Addr::new(
            0x2001, 0xdb8, 0, 0, 0, 0, 0, 1
        ))),
        "an AAAA record has its address in the same field"
    );
    assert_eq!(records[2].dynamic, Flag::Yes, "as an older version says it");
}

#[test]
fn a_reply_that_is_not_a_record_is_an_error_and_not_a_guess() {
    let missing = record::parse(&[json!({ "name": "git.home.example.com" })]).expect_err("no id");
    assert_eq!(missing.reason(), "Failed");
    assert!(missing.message().contains("homie cannot read"), "{missing}");

    let list = record::parse(&[json!("*1")]).expect_err("a string is not a record");
    assert_eq!(list.reason(), "Failed");

    let flag = record::parse(&[answer(
        "*1",
        "git.home.example.com",
        "A",
        json!({ "dynamic": "maybe" }),
    )])
    .expect_err("not a boolean of the router");
    assert!(
        flag.message().contains("not a boolean of the router"),
        "{flag}"
    );
}

#[test]
fn what_is_observed_ignores_dynamic_records_and_reads_the_comment_as_the_marker() {
    let records = parse(&[
        answer(
            "*1",
            "git.home.example.com",
            "A",
            json!({ "address": "192.0.2.10", "comment": MARKER }),
        ),
        answer(
            "*2",
            "git.home.example.com",
            "A",
            json!({ "address": "192.0.2.11", "comment": "made by hand" }),
        ),
        answer(
            "*3",
            "GIT.HOME.EXAMPLE.COM.",
            "A",
            json!({ "address": "192.0.2.12", "dynamic": "true", "comment": THEIRS }),
        ),
        answer(
            "*4",
            "other.home.example.com",
            "A",
            json!({ "address": "192.0.2.13", "comment": THEIRS }),
        ),
    ]);
    assert_eq!(
        record::observed(&hostname(), &records),
        Observed {
            addresses: vec![VIP, OTHER],
            addresses_v6: Vec::new(),
            markers: vec![MARKER.to_owned()],
            taken: false,
        },
        "a dynamic record is not there, another name is not there, and a comment without a marker is not a marker"
    );
    assert_eq!(record::observed(&hostname(), &[]), Observed::free());
}

#[test]
fn a_disabled_record_shows_its_marker_and_no_address() {
    let records = parse(&[
        answer(
            "*1",
            "git.home.example.com",
            "A",
            json!({ "address": "192.0.2.10", "comment": MARKER, "disabled": "true" }),
        ),
        answer(
            "*2",
            "git.home.example.com",
            "A",
            json!({ "address": "192.0.2.11", "disabled": "yes" }),
        ),
    ]);
    // The planner then asks for the address, and the record is enabled again.
    let observed = record::observed(&hostname(), &records);
    assert_eq!(observed.markers, [MARKER.to_owned()]);
    assert!(observed.addresses.is_empty());
}

#[test]
fn an_aaaa_record_is_read_as_such_and_a_cname_record_takes_the_name() {
    let v6 = Ipv6Addr::new(0x2001, 0xdb8, 0, 0, 0, 0, 0, 1);
    let observed = record::observed(
        &hostname(),
        &parse(&[answer(
            "*1",
            "git.home.example.com",
            "AAAA",
            json!({ "address": "2001:db8::1" }),
        )]),
    );
    assert_eq!(observed.addresses_v6, [v6]);
    assert!(!observed.taken && observed.addresses.is_empty());

    // A CNAME record leads elsewhere: the name is taken.
    let observed = record::observed(
        &hostname(),
        &parse(&[answer(
            "*2",
            "git.home.example.com",
            "CNAME",
            json!({ "address": "elsewhere.example.com" }),
        )]),
    );
    assert!(observed.taken);
    assert!(observed.addresses.is_empty() && observed.markers.is_empty());

    // An AAAA record whose address cannot be read is there all the same.
    let observed = record::observed(
        &hostname(),
        &parse(&[answer(
            "*3",
            "git.home.example.com",
            "AAAA",
            json!({ "address": "not an address" }),
        )]),
    );
    assert!(observed.taken);

    // An A record whose address cannot be read is there all the same: it
    // is not ours to create a record beside, whatever is in the field.
    for address in [Some("not an address"), Some("2001:db8::1"), None] {
        let fields = match address {
            Some(text) => json!({ "address": text }),
            None => json!({}),
        };
        let observed = record::observed(
            &hostname(),
            &parse(&[answer("*5", "git.home.example.com", "A", fields)]),
        );
        assert!(observed.taken, "{address:?}: the record is at the name");
        assert!(
            observed.addresses.is_empty() && observed.markers.is_empty(),
            "{address:?}"
        );
    }

    // A TXT record is neither: it is no conflict.
    let observed = record::observed(
        &hostname(),
        &parse(&[answer(
            "*4",
            "git.home.example.com",
            "TXT",
            json!({ "text": "some-verification=abc" }),
        )]),
    );
    assert_eq!(observed, Observed::free());

    // Nor is a record of another kind of the menu: an A, an AAAA and a
    // CNAME alone are the records that take a name.
    for kind in ["MX", "NS", "SRV", "FWD"] {
        let observed = record::observed(
            &hostname(),
            &parse(&[answer("*6", "git.home.example.com", kind, json!({}))]),
        );
        assert_eq!(observed, Observed::free(), "{kind}");
    }
}

#[test]
fn the_bodies_are_strings_as_the_router_reads_them() {
    let v6 = std::net::IpAddr::V6(Ipv6Addr::new(0x2001, 0xdb8, 0, 0, 0, 0, 0, 0x10));
    assert_eq!(
        record::create(&hostname(), std::net::IpAddr::V4(VIP), MARKER, 300),
        json!({
            "name": "git.home.example.com",
            "type": "A",
            "address": "192.0.2.10",
            "ttl": "300",
            "disabled": "false",
            "comment": MARKER,
        })
    );
    assert_eq!(
        record::create(&hostname(), v6, MARKER, 300),
        json!({
            "name": "git.home.example.com",
            "type": "AAAA",
            "address": "2001:db8::10",
            "ttl": "300",
            "disabled": "false",
            "comment": MARKER,
        })
    );
    // The kind goes with the address: a name that changed family changes its record.
    assert_eq!(
        record::set_address(std::net::IpAddr::V4(VIP), MARKER),
        json!({ "type": "A", "address": "192.0.2.10", "disabled": "false", "comment": MARKER })
    );
    assert_eq!(
        record::set_address(v6, MARKER),
        json!({ "type": "AAAA", "address": "2001:db8::10", "disabled": "false", "comment": MARKER })
    );
    assert_eq!(record::set_comment(MARKER), json!({ "comment": MARKER }));
    assert_eq!(record::kind(std::net::IpAddr::V4(VIP)), "A");
    assert_eq!(record::kind(v6), "AAAA");
}

#[test]
fn an_id_is_an_asterisk_and_hexadecimal_digits() {
    for id in ["*1", "*A", "*1F", "*ff"] {
        assert!(record::is_id(id), "{id}");
    }
    for id in ["", "1", "*", "*g", "*1 ", "a", "*1/2", "*%2A", "**"] {
        assert!(!record::is_id(id), "{id}");
    }
}

#[test]
fn a_name_matches_without_regard_to_case_or_a_final_dot() {
    let hostname = hostname();
    assert!(record::same_name("git.home.example.com", &hostname));
    assert!(record::same_name("Git.home.example.com.", &hostname));
    assert!(!record::same_name("xgit.home.example.com", &hostname));
    assert!(!record::same_name("git.home.example.com.x", &hostname));
}
