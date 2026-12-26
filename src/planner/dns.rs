//! What has to change at one hostname, in one DNS provider. Pure.
//!
//! CoreDNS and the router share this planner. They differ in the client and
//! in where the marker lives: a TXT record next to the record of the address,
//! or the comment of the record.
//!
//! HOMIE never takes a name over: a record without its marker is foreign,
//! and nothing is sent for it.

use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};

use crate::model::{Hostname, Owner};

/// What is at a hostname, as a provider observed it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Observed {
    /// The addresses of the A records at the name.
    pub addresses: Vec<Ipv4Addr>,
    /// The addresses of the AAAA records at the name.
    pub addresses_v6: Vec<Ipv6Addr>,
    /// The markers found there: the data of the TXT records, or the comments.
    /// Text that carries no marker of HOMIE is not among them.
    pub markers: Vec<String>,
    /// A CNAME record is at the name.
    pub taken: bool,
}

impl Observed {
    /// Nothing is at the name.
    pub fn free() -> Self {
        Self::default()
    }

    /// The marker of this Exposure, when one is there.
    fn own(&self, owner: &Owner) -> Option<&str> {
        self.markers
            .iter()
            .find(|marker| owner.claims(marker))
            .map(String::as_str)
    }
}

/// One change at a hostname.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Change {
    /// The name is free: the record of the desired address, A or AAAA, and
    /// the marker go in.
    Create,
    /// The A records become what they must be: the desired address when it
    /// is an IPv4 one, and nothing when the name changed to IPv6. What is at
    /// the name under another marker stays.
    Address {
        /// The addresses to remove: every A record at the name.
        remove: Vec<Ipv4Addr>,
    },
    /// The AAAA records become what they must be: the desired address when it
    /// is an IPv6 one, and nothing when the name changed to IPv4.
    Address6 {
        /// The addresses to remove: every AAAA record at the name.
        remove: Vec<Ipv6Addr>,
    },
    /// The marker names this Exposure under another UID: a re-creation of
    /// the object. Ours is written in its place.
    Adopt {
        /// The marker that is there.
        previous: String,
    },
    /// Our records and our marker go: the name left the spec, or the
    /// Exposure goes. The markers are those of this Exposure found there.
    Remove {
        /// The markers to delete, by their data.
        markers: Vec<String>,
    },
}

/// What the planner came to for one hostname.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Decision {
    /// The records are as they must be. Nothing is sent.
    InSync,
    /// These changes, in this order.
    Change(Vec<Change>),
    /// A record, or a marker, of someone else is at the name. Nothing is
    /// sent. The text says what is there.
    Conflict(String),
    /// The provider has no zone for the name. Nothing is sent, and the name
    /// is not this provider's to deliver.
    NotManaged,
}

/// Decides, from what is at the name and what must be there.
///
/// `desired` is the address the name must resolve to, or `None` when the
/// name must no longer be published.
pub fn plan(
    owner: &Owner,
    hostname: &Hostname,
    desired: Option<IpAddr>,
    observed: &Observed,
) -> Decision {
    let Some(address) = desired else {
        let markers = observed
            .markers
            .iter()
            .filter(|marker| owner.claims(marker))
            .cloned()
            .collect::<Vec<_>>();
        return if markers.is_empty() {
            Decision::InSync
        } else {
            Decision::Change(vec![Change::Remove { markers }])
        };
    };
    let own = observed.own(owner);
    let foreign = || {
        observed
            .markers
            .iter()
            .find(|marker| Owner::is_marker(marker))
            .map(|marker| {
                Decision::Conflict(format!("{hostname} is marked for another owner: {marker}"))
            })
    };
    if own.is_none() {
        if let Some(conflict) = foreign() {
            return conflict;
        }
        if let Some(address) = observed.addresses.first() {
            return Decision::Conflict(format!(
                "{hostname} has an A record {address} without a marker of homie"
            ));
        }
        if let Some(address) = observed.addresses_v6.first() {
            return Decision::Conflict(format!(
                "{hostname} has an AAAA record {address} without a marker of homie"
            ));
        }
        if observed.taken {
            return Decision::Conflict(format!(
                "{hostname} has a CNAME record without a marker of homie"
            ));
        }
        return Decision::Change(vec![Change::Create]);
    }
    if observed.taken {
        // A CNAME is at the name, and the marker is ours. HOMIE writes no
        // CNAME: the name answers as somebody else's alias, and in DNS a
        // name with a CNAME holds no address record beside it. Not ours to
        // remove, so nothing is sent, in sync or not.
        return Decision::Conflict(format!(
            "{hostname} has a CNAME record under the marker of homie"
        ));
    }
    let mut changes = Vec::new();
    let stale = observed
        .markers
        .iter()
        .filter(|marker| owner.claims(marker) && marker.as_str() != owner.marker())
        .cloned()
        .collect::<Vec<_>>();
    if !stale.is_empty() {
        // A re-creation, or a left-over of one: every marker of this Exposure
        // gives way to the one of the current object.
        changes.extend(stale.into_iter().map(|previous| Change::Adopt { previous }));
    }
    // One address family at a time: the records of the other family are ours
    // under the marker, and they go: the name changed from IPv4 to IPv6, or
    // back.
    match address {
        IpAddr::V4(wanted) => {
            if !observed.addresses_v6.is_empty() {
                changes.push(Change::Address6 {
                    remove: observed.addresses_v6.clone(),
                });
            }
            if observed.addresses != [wanted] {
                changes.push(Change::Address {
                    remove: observed.addresses.clone(),
                });
            }
        }
        IpAddr::V6(wanted) => {
            if !observed.addresses.is_empty() {
                changes.push(Change::Address {
                    remove: observed.addresses.clone(),
                });
            }
            if observed.addresses_v6 != [wanted] {
                changes.push(Change::Address6 {
                    remove: observed.addresses_v6.clone(),
                });
            }
        }
    }
    if changes.is_empty() {
        Decision::InSync
    } else {
        Decision::Change(changes)
    }
}
