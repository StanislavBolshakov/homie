//! The messages of RFC 2136 as HOMIE writes them. Pure.
//!
//! Observing is a plain A query, a plain AAAA query, a plain TXT query and a
//! plain CNAME query at the name. A change is one UPDATE: its prerequisites
//! and its changes travel together, so a record that appeared since the
//! observation makes the server refuse the whole message.

use std::net::IpAddr;

use hickory_net::proto::op::{Message, OpCode, Query, UpdateMessage};
use hickory_net::proto::rr::rdata::{a::A, aaaa::AAAA, txt::TXT};
use hickory_net::proto::rr::{DNSClass, Name, RData, Record, RecordType};

use crate::config::Zone;
use crate::model::{Hostname, Owner};
use crate::planner::dns::{Change, Observed};

/// A query for every record of a type at the name.
pub fn query(hostname: &Hostname, record_type: RecordType) -> Message {
    let mut message = Message::query();
    message.metadata.recursion_desired = false;
    message.add_query(Query::query(name(hostname), record_type));
    message
}

/// The one UPDATE that applies `changes`: empty when there is nothing to send.
///
/// `address` is the address the name must resolve to, or `None` when it must
/// resolve to nothing. A change of one address family takes that address
/// when it is of the family, and takes nothing away otherwise.
pub fn update(
    zone: &Zone,
    owner: &Owner,
    hostname: &Hostname,
    address: Option<IpAddr>,
    changes: &[Change],
    ttl: u32,
) -> Message {
    let mut message = Message::query();
    message.metadata.op_code = OpCode::Update;
    message.metadata.recursion_desired = false;
    message.add_zone(Query::query(fqdn(zone.as_str()), RecordType::SOA));
    let name = name(hostname);
    let mut creates = false;
    for change in changes {
        match change {
            Change::Create => {
                // The name is free: nothing may have appeared since, of
                // either family.
                message.add_pre_requisite(absent(&name, RecordType::A));
                message.add_pre_requisite(absent(&name, RecordType::AAAA));
                creates = true;
                if let Some(address) = address {
                    message.add_update(Record::from_rdata(name.clone(), ttl, rdata(address)));
                }
            }
            Change::Address { remove } => set(
                &mut message,
                &name,
                RecordType::A,
                address.filter(|address| address.is_ipv4()),
                remove.is_empty(),
                ttl,
            ),
            Change::Address6 { remove } => set(
                &mut message,
                &name,
                RecordType::AAAA,
                address.filter(|address| address.is_ipv6()),
                remove.is_empty(),
                ttl,
            ),
            Change::Adopt { previous } => {
                message.add_update(delete_by_data(&name, marker(previous)));
                message.add_update(marker_record(&name, &owner.marker(), ttl));
            }
            Change::Remove { markers } => {
                message.add_update(delete_rrset(&name, RecordType::A));
                message.add_update(delete_rrset(&name, RecordType::AAAA));
                for stale in markers {
                    message.add_update(delete_by_data(&name, marker(stale)));
                }
            }
        }
    }
    if creates {
        message.add_update(marker_record(&name, &owner.marker(), ttl));
    }
    message
}

/// The records of one family at the name become `target`, or nothing when
/// it is `None`. `empty`: the observation found no record of the family.
fn set(
    message: &mut Message,
    name: &Name,
    record_type: RecordType,
    target: Option<IpAddr>,
    empty: bool,
    ttl: u32,
) {
    let Some(target) = target else {
        // The other family under our marker: it goes, and nothing takes its place.
        if !empty {
            message.add_pre_requisite(present(name, record_type));
            message.add_update(delete_rrset(name, record_type));
        }
        return;
    };
    if empty {
        // The marker is ours and the record is gone: as on creation.
        message.add_pre_requisite(absent(name, record_type));
    } else {
        message.add_pre_requisite(present(name, record_type));
        message.add_update(delete_rrset(name, record_type));
    }
    message.add_update(Record::from_rdata(name.clone(), ttl, rdata(target)));
}

/// The record data of an address: an A record or an AAAA record.
fn rdata(address: IpAddr) -> RData {
    match address {
        IpAddr::V4(address) => RData::A(A(address)),
        IpAddr::V6(address) => RData::AAAA(AAAA(address)),
    }
}

/// What the answers of the queries say is at the name. A record that is not
/// of the asked type is ignored, as a CNAME that leads elsewhere is not
/// followed.
pub fn observed(hostname: &Hostname, answers: &[Record]) -> Observed {
    let name = name(hostname);
    let mut observed = Observed::default();
    for record in answers {
        if record.name != name {
            continue;
        }
        match &record.data {
            RData::A(A(address)) => observed.addresses.push(*address),
            RData::AAAA(aaaa) => observed.addresses_v6.push(aaaa.0),
            RData::CNAME(_) => observed.taken = true,
            RData::TXT(txt) => {
                let text = txt
                    .txt_data
                    .iter()
                    .flat_map(|part| part.iter().copied())
                    .collect::<Vec<u8>>();
                if let Ok(text) = String::from_utf8(text)
                    && Owner::is_marker(&text)
                {
                    observed.markers.push(text);
                }
            }
            _ => {}
        }
    }
    observed.addresses.sort_unstable();
    observed.addresses_v6.sort_unstable();
    observed.markers.sort();
    observed.markers.dedup();
    observed
}

/// The name of an UPDATE is the zone with its dot, as the zone section wants it.
fn fqdn(text: &str) -> Name {
    Name::from_ascii(format!("{text}.")).expect("a validated name is a DNS name")
}

/// The name of a hostname with its dot.
fn name(hostname: &Hostname) -> Name {
    fqdn(hostname.as_str())
}

/// A prerequisite: no record of the type is at the name (class `NONE`).
fn absent(name: &Name, record_type: RecordType) -> Record {
    let mut record = Record::update0(name.clone(), 0, record_type);
    record.dns_class = DNSClass::NONE;
    record
}

/// A prerequisite: a record of the type is at the name (class `ANY`).
fn present(name: &Name, record_type: RecordType) -> Record {
    let mut record = Record::update0(name.clone(), 0, record_type);
    record.dns_class = DNSClass::ANY;
    record
}

/// Delete every record of the type at the name.
fn delete_rrset(name: &Name, record_type: RecordType) -> Record {
    let mut record = Record::update0(name.clone(), 0, record_type);
    record.dns_class = DNSClass::ANY;
    record
}

/// Delete the records with exactly this data at the name. What others wrote
/// at the same name stays.
fn delete_by_data(name: &Name, data: TXT) -> Record {
    let mut record = Record::from_rdata(name.clone(), 0, RData::TXT(data));
    record.dns_class = DNSClass::NONE;
    record
}

/// The marker as a TXT record, or as the data of one.
fn marker_record(name: &Name, text: &str, ttl: u32) -> Record {
    Record::from_rdata(name.clone(), ttl, RData::TXT(marker(text)))
}

fn marker(text: &str) -> TXT {
    // A character-string holds at most 255 octets. A marker of a long
    // Exposure name is longer, and readers read the parts as one text.
    let parts: Vec<&[u8]> = text.as_bytes().chunks(255).collect();
    TXT::try_new(parts.into_iter()).expect("a marker is shorter than 65535 octets")
}
