//! The metrics, through the `metrics` facade to the Prometheus exporter,
//! which renders them in text for `/metrics`.
//!
//! Labels come from fixed sets, the enums of this file. No name, namespace
//! or hostname is ever a label.
//!
//! Without a recorder installed the facade drops everything.

use std::future::Future;
use std::time::{Duration, Instant};

use kube::runtime::reflector::Store;

use crate::api::Exposure;
use crate::providers::Dns;

/// The buckets of the two histograms, in seconds.
const BUCKETS: [f64; 13] = [
    0.001, 0.0025, 0.005, 0.01, 0.025, 0.05, 0.1, 0.25, 0.5, 1.0, 2.5, 5.0, 10.0,
];

/// Who did the work.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Provider {
    /// The routes, through the Kubernetes API.
    Traefik,
    /// The records, through RFC 2136.
    CoreDns,
    /// The records, through the REST API of the router.
    MikroTik,
}

impl Provider {
    /// The label.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Traefik => "traefik",
            Self::CoreDns => "coredns",
            Self::MikroTik => "mikrotik",
        }
    }

    /// The provider behind a DNS provider of the controller.
    pub fn of(dns: &Dns) -> Self {
        match dns {
            Dns::CoreDns(_) => Self::CoreDns,
            Dns::MikroTik(_) => Self::MikroTik,
        }
    }
}

/// What was done.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Operation {
    /// The route of one publication: read, planned, written.
    Route,
    /// The route of one publication, removed.
    RouteRemoval,
    /// The records of one name: read, planned, written.
    Records,
    /// The records of one name, removed.
    RecordsRemoval,
}

impl Operation {
    /// The label.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Route => "route",
            Self::RouteRemoval => "route_removal",
            Self::Records => "records",
            Self::RecordsRemoval => "records_removal",
        }
    }
}

/// How the work of a provider ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Ended {
    /// Nothing had to change.
    InSync,
    /// Something was written.
    Changed,
    /// Somebody else's object or record is there. Nothing was written.
    Conflict,
    /// The provider does not manage the name. Nothing was written.
    NotManaged,
    /// A failure the next pass may mend.
    Retryable,
    /// A failure that stays.
    Permanent,
}

impl Ended {
    /// The label.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::InSync => "in_sync",
            Self::Changed => "changed",
            Self::Conflict => "conflict",
            Self::NotManaged => "not_managed",
            Self::Retryable => "retryable_error",
            Self::Permanent => "permanent_error",
        }
    }

    /// From the answer of a DNS provider.
    pub fn of(
        answer: &Result<(crate::planner::dns::Decision, bool), crate::providers::ProviderError>,
    ) -> Self {
        use crate::planner::dns::Decision;
        match answer {
            Ok((Decision::InSync, false)) => Self::InSync,
            Ok((Decision::InSync, true)) => Self::Changed,
            Ok((Decision::NotManaged, _)) => Self::NotManaged,
            Ok((Decision::Conflict(_), _)) => Self::Conflict,
            // Changes still planned when the work ended.
            Ok((Decision::Change(_), _)) => Self::Retryable,
            Err(error) if error.is_retryable() => Self::Retryable,
            Err(_) => Self::Permanent,
        }
    }

    /// From the outcome of the route provider.
    pub fn of_route(
        outcome: &Result<crate::providers::route::plan::Change, crate::providers::ProviderError>,
    ) -> Self {
        use crate::providers::route::plan::Change;
        match outcome {
            Ok(Change::InSync) => Self::InSync,
            Ok(_) => Self::Changed,
            Err(error) => match error.reason() {
                crate::api::conditions::reason::HOSTNAME_CONFLICT
                | crate::api::conditions::reason::OBJECT_NAME_CONFLICT => Self::Conflict,
                _ if error.is_retryable() => Self::Retryable,
                _ => Self::Permanent,
            },
        }
    }

    /// From the answer to a removal. Nothing to remove is in sync, not
    /// a change. An object that is not ours is a conflict, as at an apply.
    pub fn of_removal(
        outcome: Result<crate::providers::route::Removed, &crate::providers::ProviderError>,
    ) -> Self {
        use crate::providers::route::Removed;
        match outcome {
            Ok(Removed::Deleted) => Self::Changed,
            Ok(Removed::Absent) => Self::InSync,
            Err(error)
                if error.reason() == crate::api::conditions::reason::OBJECT_NAME_CONFLICT =>
            {
                Self::Conflict
            }
            Err(error) if error.is_retryable() => Self::Retryable,
            Err(_) => Self::Permanent,
        }
    }
}

/// How a pass ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Verdict {
    /// The pass succeeded, and nothing is retried.
    Ok,
    /// The pass succeeded, and a provider failed in a way the next may mend.
    Retry,
    /// The pass failed: the finalizer or the status could not be written.
    Error,
}

impl Verdict {
    /// The label.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Ok => "ok",
            Self::Retry => "retry",
            Self::Error => "error",
        }
    }
}

/// What HOMIE manages, for the gauge.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Kind {
    /// A route object.
    Route,
    /// A DNS record, with its marker.
    Record,
}

impl Kind {
    /// The label.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Route => "route",
            Self::Record => "record",
        }
    }
}

/// A pass ended.
pub fn reconciled(verdict: Verdict) {
    metrics::counter!("homie_reconciliations_total", "result" => verdict.as_str()).increment(1);
}

/// How long a pass took.
pub fn reconcile_duration(took: Duration) {
    metrics::histogram!("homie_reconcile_duration_seconds").record(took.as_secs_f64());
}

/// A pass failed, and why, in a word of a fixed set.
pub fn reconcile_error(reason: &'static str) {
    metrics::counter!("homie_reconcile_errors_total", "reason" => reason).increment(1);
}

/// Why a pass failed, from the error of the API server.
pub fn error_kind(error: &kube::Error) -> &'static str {
    use kube::Error;
    match error {
        Error::Api(status) => match status.code {
            401 | 403 => "forbidden",
            404 => "not_found",
            409 => "conflict",
            422 => "invalid",
            408 | 504 => "timeout",
            500..=599 => "server",
            _ => "api",
        },
        Error::HyperError(source) if source.is_timeout() => "timeout",
        Error::HyperError(_) | Error::Service(_) | Error::ReadEvents(_) => "transport",
        Error::SerdeError(_) | Error::FromUtf8(_) | Error::LinesCodecMaxLineLengthExceeded => {
            "protocol"
        }
        Error::BuildRequest(_) | Error::HttpError(_) => "bug",
        _ => "other",
    }
}

/// A provider did one thing.
pub fn provider_operation(provider: Provider, operation: Operation, ended: Ended) {
    metrics::counter!(
        "homie_provider_operations_total",
        "provider" => provider.as_str(),
        "operation" => operation.as_str(),
        "result" => ended.as_str()
    )
    .increment(1);
}

/// How long the work of a provider took.
pub fn provider_operation_duration(provider: Provider, operation: Operation, took: Duration) {
    metrics::histogram!(
        "homie_provider_operation_duration_seconds",
        "provider" => provider.as_str(),
        "operation" => operation.as_str()
    )
    .record(took.as_secs_f64());
}

/// What HOMIE manages.
pub fn managed(kind: Kind, provider: Provider, count: u64) {
    metrics::gauge!(
        "homie_managed_resources",
        "kind" => kind.as_str(),
        "provider" => provider.as_str()
    )
    .set(count as f64);
}

/// A pass that nothing woke found something to change.
pub fn drift(provider: Provider) {
    metrics::counter!("homie_drift_detections_total", "provider" => provider.as_str()).increment(1);
}

/// Runs the work of a provider and counts it: once, with how it ended, and
/// how long it took.
pub async fn timed<T>(
    provider: Provider,
    operation: Operation,
    work: impl Future<Output = T>,
    ended: impl FnOnce(&T) -> Ended,
) -> T {
    let started = Instant::now();
    let value = work.await;
    provider_operation(provider, operation, ended(&value));
    provider_operation_duration(provider, operation, started.elapsed());
    value
}

/// What HOMIE manages, from what the controller knows, for
/// `homie_managed_resources`: a route per publication that is on and one
/// per route of `spec.routes`, none for an Exposure that names addresses,
/// and a record per published internal name, in every DNS provider that is
/// configured.
pub fn counted(store: &Store<Exposure>, providers: &[Provider]) -> Vec<(Kind, Provider, u64)> {
    let mut routes = 0;
    let mut records = 0;
    for exposure in store.state() {
        // An Exposure that names an address makes no route: its
        // publications write records alone.
        let listed = exposure
            .spec
            .routes
            .as_ref()
            .map_or(0, |routes| routes.len() as u64);
        let objects = |scope_on: bool| {
            if listed > 0 {
                u64::from(scope_on) * listed
            } else if exposure.spec.service_ref.is_some() {
                u64::from(scope_on)
            } else {
                0
            }
        };
        routes += objects(exposure.spec.internal.enabled);
        routes += objects(exposure.spec.external.enabled);
        records += exposure.status.as_ref().map_or(0, |status| {
            status
                .published
                .iter()
                .filter(|name| name.is_internal())
                .count() as u64
        });
    }
    let mut counts = vec![(Kind::Route, Provider::Traefik, routes)];
    counts.extend(
        providers
            .iter()
            .filter(|provider| **provider != Provider::Traefik)
            .map(|provider| (Kind::Record, *provider, records)),
    );
    counts
}

/// Counts again, every `every`, until the task is dropped.
pub async fn recount(store: Store<Exposure>, providers: Vec<Provider>, every: Duration) {
    loop {
        for (kind, provider, count) in counted(&store, &providers) {
            managed(kind, provider, count);
        }
        tokio::time::sleep(every).await;
    }
}

/// Installs the Prometheus exporter, and hands back what renders it.
pub fn install() -> Result<metrics_exporter_prometheus::PrometheusHandle, String> {
    metrics_exporter_prometheus::PrometheusBuilder::new()
        .set_buckets(&BUCKETS)
        .map_err(|error| format!("the buckets of the histograms: {error}"))?
        .install_recorder()
        .map_err(|error| format!("the exporter of the metrics: {error}"))
}
