//! MikroTik: the internal records on the router, through its REST
//! API over HTTPS.
//!
//! One connection, one request at a time. Observing is a `GET` of the whole
//! menu, read for one name; a change is a `PUT`, a `PATCH` or a `DELETE` by
//! the id of the record. The router has no prerequisite as DNS has: between
//! the read and the write a record may have gone, which its `404` tells.

pub mod record;
pub mod rest;

#[cfg(test)]
mod record_tests;

#[cfg(test)]
mod rest_tests;

#[cfg(test)]
mod start_tests;

use std::net::IpAddr;
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use base64::Engine;
use reqwest::Url;
use reqwest::header::{AUTHORIZATION, HeaderMap, HeaderValue};
use thiserror::Error;
use tokio::sync::Mutex;

use crate::config::MikroTikConfig;
use crate::model::{Hostname, Owner};
use crate::planner::dns::{self, Decision};
use crate::providers::{Applied, ProviderError};
use crate::readiness::tls::{self, TrustStoreError};

use record::Record;

/// How many times a pass reads the records and plans again when they went
/// away in between. Then it is a conflict.
const ATTEMPTS: usize = 3;

/// What writing the changes came to.
enum Written {
    /// The writes went through, or the records went away under them.
    Applied(Applied),
    /// A record of somebody else's is next to ours. Nothing is written.
    Conflict(String),
}

/// The provider of MikroTik. Its client carries the credentials of the
/// router in its headers: no `Debug`.
pub struct MikroTik {
    rest: rest::Rest,
    ttl: u32,
    /// One request at a time: the router runs the requests of one user one
    /// after the other anyway, and nothing queues on the router.
    turn: Arc<Mutex<()>>,
}

/// Why the provider cannot start. Never names what the files hold.
#[derive(Debug, Error)]
pub enum StartError {
    /// A file of the credentials cannot be read.
    #[error("mikrotik.{which}File {path}: {source}")]
    Read {
        /// `username` or `password`.
        which: &'static str,
        /// The file.
        path: String,
        /// What went wrong.
        #[source]
        source: std::io::Error,
    },
    /// A file of the credentials holds nothing.
    #[error("mikrotik.{which}File {path} is empty")]
    Empty {
        /// `username` or `password`.
        which: &'static str,
        /// The file.
        path: String,
    },
    /// The URL is not one HOMIE calls.
    #[error("mikrotik.url {url:?}: {why}")]
    Url {
        /// The URL as it was written.
        url: String,
        /// What is wrong with it.
        why: String,
    },
    /// The certificates to trust.
    #[error(transparent)]
    Trust(#[from] TrustStoreError),
    /// The HTTP client could not be built.
    #[error("the HTTP client for the router: {0}")]
    Client(String),
}

impl MikroTik {
    /// The provider, with the credentials read from their files and the
    /// certificate of the router verified against the system roots and the
    /// CA of `caFile`. Inside a tokio runtime.
    pub fn new(config: &MikroTikConfig, ttl: u32) -> Result<Self, StartError> {
        let username = read_credential("username", &config.username_file)?;
        let password = read_credential("password", &config.password_file)?;
        let origin = config.url.trim_end_matches('/');
        // The scheme as the configuration reads it: in any case.
        if !origin
            .get(..8)
            .is_some_and(|scheme| scheme.eq_ignore_ascii_case("https://"))
        {
            return Err(StartError::Url {
                url: config.url.clone(),
                why: "homie speaks to the router over HTTPS only".to_owned(),
            });
        }
        let menu = Url::parse(&format!("{origin}/rest/ip/dns/static")).map_err(|error| {
            StartError::Url {
                url: config.url.clone(),
                why: error.to_string(),
            }
        })?;
        let ca_files = config.ca_file.iter().cloned().collect::<Vec<_>>();
        let roots = tls::load_trust_store(&ca_files)?;
        let client = reqwest::Client::builder()
            .use_preconfigured_tls(tls::client_config(roots))
            .default_headers(headers(&username, &password))
            .user_agent(concat!("homie/", env!("CARGO_PKG_VERSION")))
            .timeout(Duration::from_secs(config.timeout_seconds))
            .connect_timeout(Duration::from_secs(config.timeout_seconds))
            .http1_only()
            .pool_max_idle_per_host(1)
            .build()
            .map_err(|error| StartError::Client(error.without_url().to_string()))?;
        Ok(Self {
            rest: rest::Rest::new(client, menu),
            ttl,
            turn: Arc::new(Mutex::new(())),
        })
    }

    /// What is at the name.
    pub async fn observe(&self, hostname: &Hostname) -> Result<dns::Observed, ProviderError> {
        let _turn = self.turn.lock().await;
        Ok(record::observed(hostname, &self.read(hostname).await?))
    }

    /// Makes the records of one hostname what they must be. Tells what it
    /// came to, and whether it changed anything.
    pub async fn reconcile(
        &self,
        owner: &Owner,
        hostname: &Hostname,
        desired: Option<&[IpAddr]>,
    ) -> Result<(Decision, bool), ProviderError> {
        let _turn = self.turn.lock().await;
        for _ in 0..ATTEMPTS {
            let records = self.read(hostname).await?;
            let observed = record::observed(hostname, &records);
            let changes = match dns::plan(owner, hostname, desired, &observed) {
                Decision::Change(changes) => changes,
                // A record of ours that was disabled is enabled again, even
                // when another record of ours already answers as the name
                // must. One of a family that is not wanted is left alone: it
                // does not answer, and a renew of a wanted family never
                // reaches it.
                Decision::InSync => {
                    let renews = [false, true]
                        .into_iter()
                        .filter(|v6| {
                            family_is_wanted(desired, *v6) && disabled_of_ours(&records, owner, *v6)
                        })
                        .map(|v6| renew(&observed, v6))
                        .collect::<Vec<_>>();
                    if renews.is_empty() {
                        return Ok((Decision::InSync, false));
                    }
                    renews
                }
                other => return Ok((other, false)),
            };
            let addresses = desired.unwrap_or(&[]);
            match self
                .apply(owner, hostname, addresses, &records, &changes)
                .await?
            {
                Written::Applied(Applied::Done) => return Ok((Decision::InSync, true)),
                Written::Applied(Applied::Raced) => continue,
                Written::Conflict(text) => return Ok((Decision::Conflict(text), false)),
            }
        }
        Ok((
            Decision::Conflict(format!(
                "{hostname}: its records went away {ATTEMPTS} times while homie worked on them"
            )),
            false,
        ))
    }

    /// The static records of the menu that are at the name, in whatever case
    /// the router keeps it, by their id. Of the whole menu only those are
    /// read.
    async fn read(&self, hostname: &Hostname) -> Result<Vec<Record>, ProviderError> {
        let menu = self.rest.list().await?;
        let mine = menu
            .iter()
            .filter(|value| {
                value["name"]
                    .as_str()
                    .is_some_and(|name| record::same_name(name, hostname))
            })
            .cloned()
            .collect::<Vec<_>>();
        let mut records = record::parse(&mine)?;
        // Reconcile and apply take the first record that matches: the records
        // go out by their id, so what is chosen does not follow the order in
        // which the router answered the menu.
        records.sort_by(|one, other| one.id.cmp(&other.id));
        Ok(records)
    }

    /// Writes the changes, in the order of the planner.
    async fn apply(
        &self,
        owner: &Owner,
        hostname: &Hostname,
        addresses: &[IpAddr],
        records: &[Record],
        changes: &[dns::Change],
    ) -> Result<Written, ProviderError> {
        let marker = owner.marker();
        if changes.iter().any(|change| {
            matches!(
                change,
                dns::Change::Address { .. } | dns::Change::Address6 { .. }
            )
        }) && let Some(foreign) = records.iter().find(|record| {
            // A dynamic record is not there as far as homie is concerned,
            // and only an A, an AAAA or a CNAME at the name is a conflict.
            record.dynamic == record::Flag::No
                && record.disabled == record::Flag::No
                && matches!(record.kind.as_str(), "A" | "AAAA" | "CNAME")
                && !owner.claims(&record.comment)
        }) {
            // Every record of the router has its own comment, so this one is
            // seen for what it is.
            let record = match (foreign.kind.as_str(), foreign.address) {
                ("A", Some(address)) => format!("an A record {address}"),
                ("AAAA", Some(address)) => format!("an AAAA record {address}"),
                (kind, _) => format!("a record of kind {kind}"),
            };
            return Ok(Written::Conflict(format!(
                "{hostname} has {record} next to the record of homie, and its comment is not the marker of this Exposure"
            )));
        }
        for change in changes {
            match change {
                dns::Change::Create => {
                    for address in addresses {
                        self.rest
                            .put(&record::create(hostname, *address, &marker, self.ttl))
                            .await?;
                    }
                }
                dns::Change::Adopt { previous } => {
                    for record in records.iter().filter(|record| record.comment == *previous) {
                        if !self
                            .rest
                            .patch(&record.id, &record::set_comment(&marker))
                            .await?
                        {
                            return Ok(Written::Applied(Applied::Raced));
                        }
                    }
                }
                dns::Change::Address { .. } | dns::Change::Address6 { .. } => {
                    // The AAAA records are the affair of `Address6`.
                    let v6 = matches!(change, dns::Change::Address6 { .. });
                    let kind = if v6 { "AAAA" } else { "A" };
                    let mine = || {
                        records
                            .iter()
                            .filter(|record| owner.claims(&record.comment) && record.kind == kind)
                    };
                    let wanted = addresses
                        .iter()
                        .copied()
                        .filter(|address| address.is_ipv6() == v6)
                        .collect::<Vec<_>>();
                    if wanted.is_empty() {
                        // The other family under our marker: its records go.
                        for record in mine() {
                            self.rest.delete(&record.id).await?;
                        }
                        continue;
                    }
                    // Of ours, the family ends as one record that answers
                    // for every address wanted, and nothing else. What does
                    // not answer as wanted is a record of ours that was
                    // disabled, or one whose address is not wanted any more:
                    // it is given an address wanted, or it goes.
                    let unclaimed = |record: &Record| {
                        record.disabled == record::Flag::Yes
                            || !record
                                .address
                                .is_some_and(|address| wanted.contains(&address))
                    };
                    let mut to_place: Vec<&Record> =
                        mine().filter(|record| unclaimed(record)).collect();
                    for address in &wanted {
                        if mine().any(|record| {
                            record.disabled == record::Flag::No && record.address == Some(*address)
                        }) {
                            continue;
                        }
                        match to_place.pop() {
                            Some(record) => {
                                if !self
                                    .rest
                                    .patch(&record.id, &record::set_address(*address, &marker))
                                    .await?
                                {
                                    return Ok(Written::Applied(Applied::Raced));
                                }
                            }
                            None => {
                                self.rest
                                    .put(&record::create(hostname, *address, &marker, self.ttl))
                                    .await?;
                            }
                        }
                    }
                    for extra in to_place {
                        if !self.rest.delete(&extra.id).await? {
                            return Ok(Written::Applied(Applied::Raced));
                        }
                    }
                }
                dns::Change::Remove { markers } => {
                    for record in records
                        .iter()
                        .filter(|record| markers.contains(&record.comment))
                    {
                        // Gone already is as good as deleted.
                        self.rest.delete(&record.id).await?;
                    }
                }
            }
        }
        Ok(Written::Applied(Applied::Done))
    }
}

/// Whether a family is wanted: `desired` holds an address of it.
fn family_is_wanted(desired: Option<&[IpAddr]>, v6: bool) -> bool {
    desired.is_some_and(|desired| desired.iter().any(|address| address.is_ipv6() == v6))
}

/// Whether a static record of ours of the family is disabled by hand.
fn disabled_of_ours(records: &[Record], owner: &Owner, v6: bool) -> bool {
    let kind = if v6 { "AAAA" } else { "A" };
    records.iter().any(|record| {
        record.dynamic == record::Flag::No
            && record.disabled == record::Flag::Yes
            && owner.claims(&record.comment)
            && record.kind == kind
    })
}

/// The change that writes the records of a family anew: for records of ours
/// that were disabled. `v6`: the family is IPv6.
fn renew(observed: &dns::Observed, v6: bool) -> dns::Change {
    if v6 {
        dns::Change::Address6 {
            remove: observed.addresses_v6.clone(),
        }
    } else {
        dns::Change::Address {
            remove: observed.addresses.clone(),
        }
    }
}

/// The headers every request carries. The value is base64 of the credentials,
/// which is ASCII; it is marked sensitive, so no log of headers shows it.
fn headers(username: &str, password: &str) -> HeaderMap {
    let credentials = format!("{username}:{password}");
    let mut value = HeaderValue::from_str(&format!(
        "Basic {}",
        base64::engine::general_purpose::STANDARD.encode(credentials)
    ))
    .expect("base64 is the text of a header");
    value.set_sensitive(true);
    let mut headers = HeaderMap::new();
    headers.insert(AUTHORIZATION, value);
    headers
}

/// The content of a file with a credential: its line, without the end of
/// line. The value goes into the client and nowhere else.
fn read_credential(which: &'static str, path: &Path) -> Result<String, StartError> {
    let text = std::fs::read_to_string(path).map_err(|source| StartError::Read {
        which,
        path: path.display().to_string(),
        source,
    })?;
    let text = text.trim_end_matches(['\r', '\n']);
    if text.is_empty() {
        return Err(StartError::Empty {
            which,
            path: path.display().to_string(),
        });
    }
    Ok(text.to_owned())
}
