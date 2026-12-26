//! The static DNS records of the router as HOMIE reads and writes them.
//! Pure.
//!
//! Every value of the REST API is a JSON string, `disabled` and `dynamic`
//! included. The marker of an owner is the comment of the record.

use std::net::IpAddr;

use serde::Deserialize;
use serde_json::{Value, json};

use crate::model::{Hostname, Owner};
use crate::planner::dns::Observed;
use crate::providers::ProviderError;

/// The kind of the record of an address, as the router names it: `A` for an
/// IPv4 address, `AAAA` for an IPv6 one.
pub fn kind(address: IpAddr) -> &'static str {
    match address {
        IpAddr::V4(_) => "A",
        IpAddr::V6(_) => "AAAA",
    }
}

/// A record of the menu `/rest/ip/dns/static`.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Record {
    /// The id of the record on the router: `*` and hexadecimal digits.
    #[serde(rename = ".id")]
    pub id: String,
    /// The name, as the router keeps it.
    pub name: String,
    /// `A`, `AAAA`, `CNAME`...
    #[serde(rename = "type")]
    pub kind: String,
    /// The address, for an `A` record and for an `AAAA` record alike. A
    /// record of another kind has something else or nothing in the field,
    /// which reads as `None`.
    #[serde(default, deserialize_with = "address")]
    pub address: Option<IpAddr>,
    /// Where the marker of an owner lives.
    #[serde(default)]
    pub comment: String,
    /// Added by another service, the DHCP server for example. Never touched.
    #[serde(default)]
    pub dynamic: Flag,
    /// The record is there and does not answer.
    #[serde(default)]
    pub disabled: Flag,
}

/// A boolean of the REST API: `"true"`, `"false"`, and the `yes` of older
/// versions. A request with `.json` keeps the type, so a real one is read too.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Flag {
    /// False.
    #[default]
    No,
    /// True.
    Yes,
}

impl<'de> Deserialize<'de> for Flag {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        use serde::de::Error;
        let unknown =
            |value: &Value| D::Error::custom(format!("not a boolean of the router: {value}"));
        let text = match Value::deserialize(deserializer)? {
            Value::String(text) => text,
            Value::Bool(set) => return Ok(if set { Self::Yes } else { Self::No }),
            other => return Err(unknown(&other)),
        };
        match text.as_str() {
            "true" | "yes" => Ok(Self::Yes),
            "false" | "no" => Ok(Self::No),
            _ => Err(unknown(&Value::String(text))),
        }
    }
}

/// The `address` of a record when it is an IP address.
fn address<'de, D: serde::Deserializer<'de>>(deserializer: D) -> Result<Option<IpAddr>, D::Error> {
    let text = match Value::deserialize(deserializer)? {
        Value::Null => return Ok(None),
        Value::String(text) => text,
        other => {
            return Err(serde::de::Error::custom(format!(
                "not an address of a record: {other}"
            )));
        }
    };
    Ok(text.parse().ok())
}

/// The records of a reply to a `GET`. What is not a record is an error: a
/// record HOMIE cannot read is not guessed at.
pub fn parse(reply: &[Value]) -> Result<Vec<Record>, ProviderError> {
    reply
        .iter()
        .map(|value| {
            serde_json::from_value::<Record>(value.clone()).map_err(|error| {
                ProviderError::permanent(
                    "Failed",
                    format!("MikroTik answered a record homie cannot read: {error}"),
                )
            })
        })
        .collect()
}

/// Whether a record of the router is at the hostname. The router keeps the
/// name without a final dot and matches it without regard to case.
pub fn same_name(record: &str, hostname: &Hostname) -> bool {
    record
        .trim_end_matches('.')
        .eq_ignore_ascii_case(hostname.as_str())
}

/// What the records say is at the hostname. A dynamic record is not there as
/// far as HOMIE is concerned.
pub fn observed(hostname: &Hostname, records: &[Record]) -> Observed {
    let mut observed = Observed::free();
    for record in records {
        if record.dynamic == Flag::Yes || !same_name(&record.name, hostname) {
            continue;
        }
        if Owner::is_marker(&record.comment) {
            observed.markers.push(record.comment.clone());
        }
        // A disabled record does not answer: as good as absent, but a marker
        // of ours was seen above, and the record is enabled again.
        if record.disabled == Flag::Yes {
            continue;
        }
        match record.kind.as_str() {
            "A" => match record.address {
                Some(IpAddr::V4(address)) => observed.addresses.push(address),
                // An A record whose address cannot be read is there all the
                // same, and it is not ours to create a record beside.
                _ => observed.taken = true,
            },
            "AAAA" => match record.address {
                // An AAAA record whose address cannot be read is there all
                // the same, and it is not ours to replace.
                Some(IpAddr::V6(address)) => observed.addresses_v6.push(address),
                _ => observed.taken = true,
            },
            "CNAME" => observed.taken = true,
            _ => {}
        }
    }
    observed.addresses.sort_unstable();
    observed.addresses_v6.sort_unstable();
    observed.markers.sort();
    observed.markers.dedup();
    observed
}

/// The body of the `PUT` that creates the record of a hostname: an `A`
/// record for an IPv4 address, an `AAAA` record for an IPv6 one.
pub fn create(hostname: &Hostname, address: IpAddr, marker: &str, ttl: u32) -> Value {
    json!({
        "name": hostname.as_str(),
        "type": kind(address),
        "address": address.to_string(),
        "ttl": ttl.to_string(),
        "disabled": "false",
        "comment": marker,
    })
}

/// The body of the `PATCH` that gives a record of homie its address. The
/// kind goes with it: a name that changed from IPv4 to IPv6 changes its
/// record from `A` to `AAAA`.
pub fn set_address(address: IpAddr, marker: &str) -> Value {
    json!({
        "type": kind(address),
        "address": address.to_string(),
        "disabled": "false",
        "comment": marker,
    })
}

/// The body of the `PATCH` that writes the marker of the current object onto
/// a record of the same Exposure.
pub fn set_comment(marker: &str) -> Value {
    json!({ "comment": marker })
}

/// Whether an id can go into a URL as it is: `*` and hexadecimal digits,
/// as the router names its records.
pub fn is_id(text: &str) -> bool {
    let Some(digits) = text.strip_prefix('*') else {
        return false;
    };
    !digits.is_empty() && digits.bytes().all(|byte| byte.is_ascii_hexdigit())
}
