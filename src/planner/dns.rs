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
    /// The name is free: a record for every desired address, A or AAAA, and
    /// the marker go in.
    Create,
    /// The A records become what is wanted of that family: every IPv4
    /// address desired, and none when the list holds no IPv4 address. What
    /// is at the name under another marker stays.
    Address {
        /// The addresses to remove: every A record at the name.
        remove: Vec<Ipv4Addr>,
    },
    /// The AAAA records become what is wanted of that family: every IPv6
    /// address desired, and none when the list holds no IPv6 address.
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
/// `desired` is the addresses the name must resolve to, or `None` when the
/// name must no longer be published. A record is wanted for each: an A
/// record for an IPv4 address, an AAAA record for an IPv6 one. Under the
/// marker of the Exposure, each family holds what is wanted of it, and
/// nothing else.
pub fn plan(
    owner: &Owner,
    hostname: &Hostname,
    desired: Option<&[IpAddr]>,
    observed: &Observed,
) -> Decision {
    let Some(desired) = desired else {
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
    // One address family at a time: under the marker, the records of a
    // family are those of the addresses desired, or nothing when none of
    // them is of that family. The family that is left goes first: a name
    // that changes family loses the records of the old one before it gets
    // those of the new.
    let (v4, v6) = by_family(desired);
    let address = (observed.addresses != v4).then(|| Change::Address {
        remove: observed.addresses.clone(),
    });
    let address6 = (observed.addresses_v6 != v6).then(|| Change::Address6 {
        remove: observed.addresses_v6.clone(),
    });
    let in_order = if v4.is_empty() {
        [address, address6]
    } else {
        [address6, address]
    };
    changes.extend(in_order.into_iter().flatten());
    if changes.is_empty() {
        Decision::InSync
    } else {
        Decision::Change(changes)
    }
}

/// What is wanted of each family: sorted as an observation sorts it, and
/// without doubles.
fn by_family(desired: &[IpAddr]) -> (Vec<Ipv4Addr>, Vec<Ipv6Addr>) {
    let mut v4 = Vec::new();
    let mut v6 = Vec::new();
    for address in desired {
        match address {
            IpAddr::V4(address) => v4.push(*address),
            IpAddr::V6(address) => v6.push(*address),
        }
    }
    v4.sort_unstable();
    v6.sort_unstable();
    v4.dedup();
    v6.dedup();
    (v4, v6)
}
