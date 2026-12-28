//! The DNS records: after the internal route, CoreDNS, then MikroTik.
//!
//! The records follow the route. The route says which names this Exposure
//! publishes; a name it publishes no longer loses its records. When the
//! route could not be made, the records stay and nothing is sent. An
//! Exposure that names an address has no route: its names are those of its
//! internal publication that nobody older claims.
//!
//! What is pure is in this file, apart from the calls to the providers:
//! what to ask of them for each name, what their answers mean for the
//! conditions, and what stays in `status.published`.

use std::collections::{BTreeMap, BTreeSet};
use std::net::IpAddr;

use crate::api::PartState;
use crate::api::conditions::Parts;
use crate::api::conditions::reason;
use crate::api::{Exposure, PublishedName, to_model};
use crate::controller::context::Context;
use crate::controller::routes::Outcome;
use crate::model::{ExposureModel, Hostname, Owner, Scope};
use crate::observability::metrics::{self, Ended, Operation, Provider};
use crate::planner::dns::Decision;
use crate::providers::{Dns, ProviderError};

/// What the route of the internal publication says about its hostnames.
#[derive(Debug)]
pub enum Names {
    /// The route publishes these, and only these.
    Follows(Vec<Hostname>),
    /// The route is gone, off or lost to a conflict. Every record goes.
    Gone,
    /// The route could not be made. The records stay, nothing is sent.
    Held,
}

impl Names {
    /// From the outcome of the route. The hostnames a route publishes in
    /// spite of a conflict are followed like any other: they resolve, and
    /// the conflict is the condition of the route.
    pub fn from(outcome: &Outcome) -> Self {
        match outcome {
            Outcome::Applied { hostnames, .. } | Outcome::Partly { hostnames, .. } => {
                Self::Follows(hostnames.clone())
            }
            Outcome::Disabled => Self::Gone,
            Outcome::Settled { retry: false, .. } => Self::Gone,
            Outcome::Settled { retry: true, .. } => Self::Held,
        }
    }

    fn kept(&self) -> bool {
        matches!(self, Self::Held)
    }
}

/// What one provider came to for one name.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Seen {
    /// The records are there, as they must be.
    There,
    /// None of ours is there, as it must be.
    Gone,
    /// The provider has no zone for the name. Nothing is written, and it is
    /// no failure: another provider may deliver the name. When none does,
    /// [`Seen::Unserved`] takes its place.
    NotApplicable,
    /// Asked for, and no provider that is on has a zone for the name:
    /// nobody writes it.
    Unserved(String),
    /// A record, or a marker, of somebody else is there. Nothing is written.
    Conflict(String),
    /// The provider could not tell.
    Unknown {
        /// The reason for the condition.
        reason: &'static str,
        /// What was found.
        message: String,
        /// Whether the next pass may succeed.
        retry: bool,
    },
}

impl Seen {
    /// From the answer of a provider that was asked for `desired`.
    pub fn from(
        desired: Option<&[IpAddr]>,
        answer: Result<(Decision, bool), ProviderError>,
    ) -> Self {
        match answer {
            Ok((Decision::InSync, _)) if desired.is_some() => Self::There,
            Ok((Decision::InSync, _)) => Self::Gone,
            Ok((Decision::NotManaged, _)) => Self::NotApplicable,
            Ok((Decision::Conflict(text), _)) => Self::Conflict(text),
            Ok((Decision::Change(_), _)) => Self::Unknown {
                reason: reason::FAILED,
                message: "the provider stopped before the records were as desired".to_owned(),
                retry: true,
            },
            Err(error) => Self::Unknown {
                reason: error.reason(),
                message: error.message(),
                retry: error.is_retryable(),
            },
        }
    }

    /// Why the name is not delivered, with the hostname in front. A name
    /// that is not the provider's to write is delivered as far as it goes.
    fn undelivered(&self, hostname: &Hostname) -> Option<(bool, &'static str, String)> {
        match self {
            Self::There | Self::Gone | Self::NotApplicable => None,
            Self::Unserved(message) => Some((false, reason::ZONE_NOT_MANAGED, message.clone())),
            Self::Conflict(text) => Some((false, reason::CONFLICTING_RECORD, text.clone())),
            Self::Unknown {
                reason,
                message,
                retry,
            } => Some((*retry, *reason, format!("{hostname}: {message}"))),
        }
    }
}

/// What the pass asks of every provider for each name: the addresses the
/// name must resolve to, or `None` to remove the records. The names are
/// those of the route, those of the spec and those the status says are
/// published, without doubles.
pub fn wanted(
    names: &Names,
    spec: &[Hostname],
    previous: &[PublishedName],
    addresses: &[IpAddr],
) -> Vec<(Hostname, Option<Vec<IpAddr>>)> {
    if names.kept() {
        return Vec::new();
    }
    let mut wanted = BTreeMap::new();
    for hostname in spec {
        wanted.insert(hostname.clone(), None);
    }
    for name in previous.iter().filter(|name| name.is_internal()) {
        if let Ok(hostname) = Hostname::parse(&name.hostname) {
            wanted.insert(hostname, None);
        }
    }
    if let Names::Follows(set) = names {
        for hostname in set {
            wanted.insert(hostname.clone(), Some(addresses.to_vec()));
        }
    }
    wanted.into_iter().collect()
}

/// The condition of one provider from what it saw, and whether the next
/// pass may succeed. The first name, in order, that is not delivered says
/// why; a failure that passes is never hidden by one that stays.
pub fn settled(seen: &BTreeMap<Hostname, Seen>) -> (PartState, bool) {
    let retry = seen
        .values()
        .any(|seen| matches!(seen, Seen::Unknown { retry: true, .. }));
    let undelivered = seen
        .iter()
        .filter_map(|(hostname, seen)| seen.undelivered(hostname))
        .collect::<Vec<_>>();
    if let Some((_, why, message)) = undelivered.first() {
        let more = undelivered.len() - 1;
        return (
            PartState::failed(
                why,
                format!(
                    "{message}{}",
                    if more == 0 {
                        ""
                    } else {
                        "; and more hostnames"
                    }
                ),
            ),
            retry,
        );
    }
    let there = seen.values().filter(|seen| **seen == Seen::There).count();
    let aside = seen
        .values()
        .filter(|seen| matches!(seen, Seen::NotApplicable))
        .count();
    // None of these names is the provider's to write: its part says so, and
    // counts for nothing.
    if there == 0 && aside > 0 {
        return (
            PartState::NotApplicable(NO_NAME_OF_THIS_PROVIDER.to_owned()),
            retry,
        );
    }
    let records = match there {
        0 => "no hostname is published; no record is left".to_owned(),
        1 => "1 hostname has its records".to_owned(),
        many => format!("{many} hostnames have their records"),
    };
    let message = if aside == 0 {
        records
    } else if aside == 1 {
        format!("{records}; 1 is under no zone of this provider")
    } else {
        format!("{records}; {aside} are under no zone of this provider")
    };
    (PartState::ready(reason::APPLIED, message), retry)
}

/// The message of a part none of whose names is under a zone of its provider.
const NO_NAME_OF_THIS_PROVIDER: &str =
    "no hostname is under a zone of this provider: nothing is written";

/// A name that is asked for and that no provider that is on has a zone for
/// is nobody's to deliver: every provider that is on says so from then on.
/// A name that another provider delivers is not the affair of the one that
/// has no zone for it; a name on its way out has nothing left to deliver.
pub fn unserved(seen: &mut [BTreeMap<Hostname, Seen>], wanted: &[(Hostname, Option<Vec<IpAddr>>)]) {
    if seen.is_empty() {
        return;
    }
    for (hostname, desired) in wanted {
        let nobody = desired.is_some()
            && seen
                .iter()
                .all(|answers| matches!(answers.get(hostname), None | Some(Seen::NotApplicable)));
        if !nobody {
            continue;
        }
        let unserved = Seen::Unserved(format!(
            "{hostname} is under no zone of any DNS provider that is on: nothing is written"
        ));
        for answers in seen.iter_mut() {
            answers.insert(hostname.clone(), unserved.clone());
        }
    }
}

/// The state when the route is not in place and the records are left alone.
pub fn held() -> PartState {
    PartState::failed(
        reason::ROUTE_NOT_READY,
        "the internal route is not in place: the records are left as they are",
    )
}

/// What stays published inside: a name with records somewhere, a name that
/// was published when a provider could not tell until it can, and a name of
/// the status that is not a hostname, as it is written.
pub fn published(
    spec: &[Hostname],
    previous: &[PublishedName],
    seen: &[BTreeMap<Hostname, Seen>],
) -> Vec<PublishedName> {
    let mut kept = unparsable(previous);
    let mut names = BTreeSet::new();
    for name in previous.iter().filter(|name| name.is_internal()) {
        if let Ok(hostname) = Hostname::parse(&name.hostname) {
            names.insert(hostname);
        }
    }
    names.extend(spec.iter().cloned());
    kept.extend(
        names
            .into_iter()
            .filter(|hostname| {
                let answers = seen
                    .iter()
                    .filter_map(|map| map.get(hostname))
                    .collect::<Vec<_>>();
                let unknown = answers
                    .iter()
                    .any(|seen| matches!(seen, Seen::Unknown { .. }));
                let there = answers.iter().any(|seen| **seen == Seen::There);
                let before = previous
                    .iter()
                    .any(|name| name.is_internal() && name.hostname == hostname.as_str());
                there || (before && unknown)
            })
            .map(|hostname| PublishedName::internal(&hostname)),
    );
    kept.sort_by(|a, b| a.hostname.cmp(&b.hostname));
    kept
}

/// The names of the status that are not a hostname. They stay in the status
/// as they are written, and no provider is asked for them.
pub fn unparsable(previous: &[PublishedName]) -> Vec<PublishedName> {
    previous
        .iter()
        .filter(|name| name.is_internal() && Hostname::parse(&name.hostname).is_err())
        .cloned()
        .collect()
}

/// Writes a warning for every name of the status that is not a hostname.
pub fn say_unparsable(previous: &[PublishedName]) {
    for name in unparsable(previous) {
        tracing::warn!(
            hostname = %name.hostname,
            "a name of the status is not a hostname: no provider is asked for it, and it stays in the status"
        );
    }
}

/// The names of the status that are internal.
pub fn internal(previous: &[PublishedName]) -> Vec<PublishedName> {
    previous
        .iter()
        .filter(|name| name.is_internal())
        .cloned()
        .collect()
}

/// The names of the status that are not internal: a public provider is not
/// written, so they are left as they are.
pub fn others(previous: &[PublishedName]) -> Vec<PublishedName> {
    previous
        .iter()
        .filter(|name| !name.is_internal())
        .cloned()
        .collect()
}

/// The names whose records may exist for an Exposure: those of its internal
/// publication, and those the status says are published. For the cleanup
/// after a deletion.
pub fn recorded(exposure: &Exposure, cluster_id: &str) -> Vec<Hostname> {
    let mut names = BTreeSet::new();
    if let Some(status) = &exposure.status {
        for name in status.published.iter().filter(|name| name.is_internal()) {
            if let Ok(hostname) = Hostname::parse(&name.hostname) {
                names.insert(hostname);
            }
        }
    }
    if let Ok(model) = to_model(exposure, cluster_id)
        && let Some(publication) = model.publication(Scope::Internal)
    {
        names.extend(publication.hostnames.iter().cloned());
    }
    names.into_iter().collect()
}

/// What the DNS step came to.
#[derive(Debug, Default)]
pub struct Records {
    /// A provider failed in a way the next pass may mend.
    pub retry: bool,
    /// The internal names that stay in `status.published`.
    pub internal: Vec<PublishedName>,
    /// The providers that wrote something.
    pub wrote: BTreeSet<Provider>,
}

/// Makes the records of the Exposure what they must be, provider by
/// provider, and sets the conditions of CoreDNS and of MikroTik. The names
/// resolve to what the target of `model` leads to: the internal VIP for a
/// Service, or the addresses the Exposure names. A provider that is off is
/// not asked, and its part does not count. `asked`: the spec asks for the
/// internal publication; its names need one provider that is on, and with
/// none the parts say `NotConfigured`.
pub async fn publish(
    ctx: &Context,
    model: &ExposureModel,
    names: Names,
    spec: &[Hostname],
    asked: bool,
    previous: &[PublishedName],
    parts: &mut Parts,
) -> Records {
    let owner = &model.owner;
    let addresses = model.target.addresses(ctx.config.internal_vip);
    parts.coredns = PartState::off(off("CoreDNS"));
    parts.mikrotik = PartState::off(off("MikroTik"));
    if ctx.dns.is_empty() {
        if asked {
            parts.coredns = PartState::NotConfigured(NO_DNS_PROVIDER.to_owned());
            parts.mikrotik = PartState::NotConfigured(NO_DNS_PROVIDER.to_owned());
        }
        return Records {
            retry: false,
            internal: internal(previous),
            wrote: BTreeSet::new(),
        };
    }
    let wanted = wanted(&names, spec, previous, &addresses);
    let mut seen = Vec::with_capacity(ctx.dns.len());
    let (mut retry, mut wrote) = (false, BTreeSet::new());
    for provider in &ctx.dns {
        let who = Provider::of(provider);
        let mut answers = BTreeMap::new();
        for (hostname, desired) in &wanted {
            let desired = desired.as_deref();
            let work = provider.reconcile(owner, hostname, desired);
            let answer = metrics::timed(who, Operation::Records, work, Ended::of).await;
            if answer.as_ref().is_ok_and(|(_, changed)| *changed) {
                wrote.insert(who);
            }
            answers.insert(hostname.clone(), Seen::from(desired, answer));
        }
        seen.push(answers);
    }
    // Every provider has answered: the names nobody can deliver are known.
    unserved(&mut seen, &wanted);
    for (provider, answers) in ctx.dns.iter().zip(&seen) {
        let (state, again) = settled(answers);
        retry |= again;
        let part = match provider {
            Dns::CoreDns(_) => &mut parts.coredns,
            Dns::MikroTik(_) => &mut parts.mikrotik,
        };
        *part = if names.kept() { held() } else { state };
    }
    Records {
        retry,
        internal: if names.kept() {
            internal(previous)
        } else {
            published(spec, previous, &seen)
        },
        wrote,
    }
}

/// How the removal of the records ended.
pub enum Withdrawn {
    /// Every record is gone, as far as a provider that is on can tell.
    Done,
    /// A record could not be removed. The finalizer stays.
    Stuck {
        /// The provider that could not remove a record.
        provider: Dns,
        /// What it found.
        error: ProviderError,
    },
}

/// Removes every record of the Exposure from every provider that is on. A
/// provider that is off is not asked.
pub async fn withdraw(ctx: &Context, owner: &Owner, names: &[Hostname]) -> Withdrawn {
    if names.is_empty() {
        return Withdrawn::Done;
    }
    for provider in &ctx.dns {
        let who = Provider::of(provider);
        for hostname in names {
            let work = provider.reconcile(owner, hostname, None);
            // The same reading as for a publication: a name that has no
            // record left is in sync, not changed.
            let removed = metrics::timed(who, Operation::RecordsRemoval, work, Ended::of).await;
            if let Err(error) = removed {
                return Withdrawn::Stuck {
                    provider: provider.clone(),
                    error,
                };
            }
        }
    }
    Withdrawn::Done
}

/// The message of the part of a DNS provider that is off.
fn off(provider: &str) -> String {
    format!("no {provider} provider is configured: nothing is asked of it")
}

/// What both parts say when the internal names are asked for and no DNS
/// provider is on.
const NO_DNS_PROVIDER: &str =
    "no DNS provider is configured for the internal names: nothing is written";
