//! Every Exposure as the pages show it: its target, its routes, its
//! conditions and its records. Pure: a function of the configuration and of
//! the objects of the store.

use std::net::IpAddr;
use std::sync::Arc;

use k8s_openapi::apimachinery::pkg::apis::meta::v1::{Condition, Time};
use kube::Resource;
use kube::ResourceExt;
use serde::Serialize;

use crate::api::{Exposure, ExposureSpec, ExposureStatus};
use crate::config::{Config, Zone};
use crate::model::Hostname;
use crate::ui::routes;
use crate::ui::states::{self, State};
/// The answer of `/api/v1/state`.
#[derive(Debug, Serialize)]
pub struct StateView<'a> {
    /// Whether the page of the configuration is served.
    pub settings: bool,
    /// Every Exposure, by namespace, then by name.
    pub exposures: Vec<ExposureView<'a>>,
}

/// One Exposure as the pages show it.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ExposureView<'a> {
    pub namespace: String,
    pub name: String,
    pub state: State,
    /// `metadata.generation`.
    pub generation: i64,
    /// The generation its status describes.
    pub observed: i64,
    /// When the object was created, as RFC 3339. Empty when it does not say.
    pub created: String,
    pub target: TargetView,
    /// The spec as the object carries it.
    pub spec: &'a ExposureSpec,
    pub routes: Vec<routes::RouteView>,
    pub conditions: Vec<ConditionView>,
    /// One per published name, provider that is on, and family of an address.
    pub records: Vec<RecordView>,
}

/// Where the names of an Exposure lead.
#[derive(Debug, Serialize)]
#[serde(untagged)]
pub enum TargetView {
    /// A Service, by its name and its port.
    Service { service: String, port: i32 },
    /// Addresses, as written: records alone.
    Addresses { addresses: Vec<String> },
    /// Several routes, each behind its own Service.
    Routes { routes: usize },
}

/// One of the seven conditions of the status.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ConditionView {
    #[serde(rename = "type")]
    pub kind: String,
    pub status: String,
    pub reason: String,
    pub message: String,
    /// When the condition last changed, as RFC 3339.
    pub since: String,
    pub state: State,
}

/// A record a provider that is on has for a published name.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RecordView {
    /// `CoreDNS` or `MikroTik`.
    pub provider: &'static str,
    pub name: String,
    /// `A` or `AAAA`.
    #[serde(rename = "type")]
    pub kind: &'static str,
    /// The addresses the name leads to, of the family of the record.
    pub value: String,
    pub ttl: u32,
    /// The state of the condition of the provider; not known yet while the
    /// status has none.
    pub state: State,
    /// The reason of the condition of the provider. Empty while the status
    /// has none.
    pub reason: String,
}

/// The state of every Exposure, by namespace, then by name.
pub fn state<'a>(config: &Config, exposures: &'a [Arc<Exposure>]) -> StateView<'a> {
    let mut exposures = exposures
        .iter()
        .map(|object| exposure(config, object))
        .collect::<Vec<_>>();
    exposures.sort_by(|a, b| (&a.namespace, &a.name).cmp(&(&b.namespace, &b.name)));
    StateView {
        settings: config.ui.as_ref().is_some_and(|ui| ui.settings),
        exposures,
    }
}

/// One Exposure as the pages show it.
pub fn exposure<'a>(config: &Config, object: &'a Exposure) -> ExposureView<'a> {
    let spec = &object.spec;
    let status = object.status.as_ref();
    let state = states::exposure(status);
    let target = target(spec);
    ExposureView {
        namespace: object.namespace().unwrap_or_default(),
        name: object.name_any(),
        state,
        generation: object.meta().generation.unwrap_or_default(),
        observed: status
            .and_then(|status| status.observed_generation)
            .unwrap_or_default(),
        created: stamp(object.meta().creation_timestamp.as_ref()),
        records: records(config, &target, status),
        target,
        spec,
        routes: routes::routes(config, spec, status),
        conditions: status
            .map(|status| {
                status
                    .conditions
                    .iter()
                    .map(|held| condition(held, state))
                    .collect()
            })
            .unwrap_or_default(),
    }
}

/// Where the names lead: the one target field the spec names.
fn target(spec: &ExposureSpec) -> TargetView {
    if let Some(service) = &spec.service_ref {
        return TargetView::Service {
            service: service.name.clone(),
            port: service.port,
        };
    }
    if spec.address.is_some() || spec.addresses.is_some() {
        return TargetView::Addresses {
            addresses: spec
                .address
                .iter()
                .chain(spec.addresses.iter().flatten())
                .map(|address| address.as_str().to_owned())
                .collect(),
        };
    }
    TargetView::Routes {
        routes: spec.routes.as_ref().map_or(0, Vec::len),
    }
}

/// The records the providers that are on have for the published names: one
/// per name, provider and family of the addresses the names lead to, with the
/// addresses of that family and what the condition of the provider says of
/// them. CoreDNS has a record for a name under one of its zones alone.
fn records(
    config: &Config,
    target: &TargetView,
    status: Option<&ExposureStatus>,
) -> Vec<RecordView> {
    let addresses = match target {
        TargetView::Addresses { addresses } => addresses
            .iter()
            .filter_map(|address| address.parse::<IpAddr>().ok())
            .collect::<Vec<_>>(),
        TargetView::Service { .. } | TargetView::Routes { .. } => {
            vec![IpAddr::V4(config.internal_vip)]
        }
    };
    // The kind of the record and its addresses, one per family an address is of.
    let families = [("A", false), ("AAAA", true)]
        .into_iter()
        .map(|(kind, sixth)| {
            (
                kind,
                addresses
                    .iter()
                    .filter(|address| address.is_ipv6() == sixth)
                    .map(ToString::to_string)
                    .collect::<Vec<_>>()
                    .join(", "),
            )
        })
        .filter(|(_, value)| !value.is_empty())
        .collect::<Vec<_>>();
    let of = states::exposure(status);
    let mut records = Vec::new();
    for name in status.into_iter().flat_map(|status| &status.published) {
        let Ok(hostname) = Hostname::parse(&name.hostname) else {
            continue;
        };
        let in_coredns = config
            .coredns
            .as_ref()
            .is_some_and(|coredns| Zone::of(&hostname, &coredns.zones).is_some());
        for provider in [
            in_coredns.then_some("CoreDNS"),
            config.mikrotik.is_some().then_some("MikroTik"),
        ]
        .into_iter()
        .flatten()
        {
            let kind = format!("{provider}Ready");
            let told = status.and_then(|status| {
                status
                    .conditions
                    .iter()
                    .find(|condition| condition.type_ == kind)
            });
            records.extend(families.iter().map(|(kind, value)| RecordView {
                provider,
                name: name.hostname.clone(),
                kind,
                value: value.clone(),
                ttl: config.dns.ttl_seconds,
                state: told.map_or(State::Unknown, |told| states::condition(told, of)),
                reason: told.map(|told| told.reason.clone()).unwrap_or_default(),
            }));
        }
    }
    records
}

/// One condition with its state.
fn condition(condition: &Condition, of: State) -> ConditionView {
    let state = states::condition(condition, of);
    ConditionView {
        kind: condition.type_.clone(),
        status: condition.status.clone(),
        reason: condition.reason.clone(),
        message: condition.message.clone(),
        since: stamp(Some(&condition.last_transition_time)),
        state,
    }
}

/// The time as the API writes it: RFC 3339, to the second. Empty for none.
pub(crate) fn stamp(time: Option<&Time>) -> String {
    time.and_then(|time| serde_json::to_value(time).ok())
        .and_then(|value| value.as_str().map(str::to_owned))
        .unwrap_or_default()
}
