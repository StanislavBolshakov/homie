//! One Exposure, from the spec to the status, in this order.
//!
//! 1. Deletion: the routes go, then the records, then the finalizer. While
//!    one cannot go, the finalizer stays, the object stays, and the status
//!    says which part and why.
//! 2. The finalizer is ensured.
//! 3. The Service and its port are checked. Nothing is published when they
//!    are not there. An Exposure that names an address has no Service: for
//!    it the step is empty. An Exposure with several routes checks the
//!    Service of each route in step 4.
//! 4. One route per publication: the conflicts, then the apply. For an
//!    Exposure that names an address no route is made; one that was there
//!    goes, and the names are its own. An Exposure with several routes makes
//!    each one its own way (`multi`), and what no spec names any more goes.
//! 5. The DNS records of the internal names: CoreDNS, then MikroTik.
//! 6. The active check of the internal publication, after its records and
//!    when it is configured: the name resolves when the check asks for it.
//!    An Exposure that names an address has no route: nothing is checked.
//!    An Exposure with several routes has each one asked its own way.
//! 7. The status, when it changed, then the events of what turned.
//!
//! When the pass comes back: a pass that failed in a provider waits its
//! retry backoff, and the check it skipped is late by that much; a pass that
//! did not comes back when the active check is due, or after the drift
//! interval, whichever is first.

use std::collections::BTreeSet;
use std::sync::Arc;
use std::time::{Duration, Instant};

use kube::runtime::controller::Action;
use kube::runtime::events::EventType;
use kube::{Resource, ResourceExt};

use crate::api::{
    ConvertError, Exposure, PartState, PublishedName, RouteStatus, conditions, conditions::reason,
    to_model,
};
use crate::controller::context::Context;
use crate::controller::{
    check, deletion, dns, events, finalizer, multi, multi_check,
    routes::{self, Outcome},
    service, status,
};
use crate::model::{ExposureModel, Hostname, Scope, Target};
use crate::observability::metrics::{self, Provider};
use crate::readiness::backoff;

/// The wait before the first retry of a failed pass.
const RETRY_BASE: Duration = Duration::from_secs(5);
/// The longest wait between two retries of a failed pass.
const RETRY_MAX: Duration = Duration::from_secs(300);

/// Why a pass failed: the finalizer or the status could not be written.
pub type ReconcileError = kube::Error;

/// Whether a failed pass failed because the Exposure is gone: the API
/// server answered `404` to a write on the object itself.
pub fn is_gone(error: &ReconcileError) -> bool {
    matches!(error, kube::Error::Api(status) if status.code == 404)
}

/// When the controller comes back for an Exposure when nothing changes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Again {
    /// How long to wait. `None`: only a change brings the controller back.
    pub after: Option<Duration>,
    /// Whether the pass ended in a failure that the next one may mend.
    pub retry: bool,
}

impl From<Again> for Action {
    fn from(again: Again) -> Self {
        again.after.map_or(Self::await_change(), Self::requeue)
    }
}

/// What publishing came to.
#[derive(Default)]
struct Progress {
    /// A failure that the next pass may mend.
    retry: bool,
    /// When the active check wants the Exposure again.
    due: Option<Duration>,
    /// What the providers have records for, as this pass found.
    published: Vec<PublishedName>,
    /// The providers that wrote something.
    wrote: BTreeSet<Provider>,
}

impl Progress {
    fn sooner(&mut self, due: Duration) {
        self.due = Some(self.due.map_or(due, |soonest| soonest.min(due)));
    }
}

/// Reconciles one Exposure: the pass, and the bookkeeping of its failures
/// and of its next turn.
pub async fn reconcile(
    exposure: Arc<Exposure>,
    ctx: Arc<Context>,
) -> Result<Action, ReconcileError> {
    let id = id(&exposure);
    let by_clock = ctx.woken_by_clock(&id);
    let started = Instant::now();
    let outcome = pass_woken(&exposure, &ctx, by_clock).await;
    metrics::reconcile_duration(started.elapsed());
    // Deleted while the pass ran: a pass that began on the event of the
    // deletion, after another had removed the finalizer already. It is over,
    // and nothing failed: not an error to log.
    if let Err(error) = &outcome
        && is_gone(error)
    {
        tracing::debug!(exposure = %id, "the object was deleted during the pass");
        ctx.forget(
            exposure.namespace().as_deref().unwrap_or_default(),
            exposure.name_any().as_str(),
        );
        return Ok(Action::await_change());
    }
    match &outcome {
        Ok(again) => {
            ctx.due_again(&id, again.after);
            metrics::reconciled(if again.retry {
                metrics::Verdict::Retry
            } else {
                metrics::Verdict::Ok
            });
            if again.retry {
                kept_failing(&exposure, &ctx, &id).await;
            } else {
                ctx.succeeded(&id);
            }
        }
        Err(error) => {
            // `error_policy` reads the same count for its requeue: one
            // failure, however many hooks see it.
            let failures = ctx.failed(&id);
            ctx.due_again(&id, Some(delay(failures)));
            metrics::reconciled(metrics::Verdict::Error);
            metrics::reconcile_error(metrics::error_kind(error));
        }
    }
    outcome.map(Into::into)
}

/// A failure that keeps failing is said once, as `ProviderFailed`.
async fn kept_failing(exposure: &Exposure, ctx: &Context, id: &str) {
    let failures = ctx.failures(id);
    if failures == events::KEPT_FAILING {
        ctx.events
            .warning(
                exposure,
                events::PROVIDER_FAILED,
                format!("{failures} passes in a row failed; homie keeps trying"),
            )
            .await;
    }
}

/// A failed pass is retried after a growing wait, from seconds to minutes.
pub fn error_policy(exposure: Arc<Exposure>, error: &ReconcileError, ctx: Arc<Context>) -> Action {
    // `reconcile` counted the failure; the wait is the one it asked for.
    let failures = ctx.failures(&id(&exposure));
    tracing::error!(exposure = %id(&exposure), %error, failures, "reconciliation failed");
    Action::requeue(delay(failures))
}

/// One pass: the Exposure from the spec to the status, in the order of the
/// module.
pub async fn pass(exposure: &Exposure, ctx: &Context) -> Result<Again, ReconcileError> {
    pass_woken(exposure, ctx, false).await
}

/// A pass. `by_clock`: nothing changed since the pass before, the clock
/// asked for the Exposure again. What such a pass writes is drift.
async fn pass_woken(
    exposure: &Exposure,
    ctx: &Context,
    by_clock: bool,
) -> Result<Again, ReconcileError> {
    let namespace = exposure.namespace().unwrap_or_default();
    let name = exposure.name_any();
    let api = ctx.exposure_api(&namespace);
    if exposure.meta().deletion_timestamp.is_some() {
        return deletion::pass(exposure, ctx, &api, &namespace, &name).await;
    }
    finalizer::ensure(&api, exposure).await?;
    let generation = exposure.meta().generation.unwrap_or_default();
    let mut parts = conditions::Parts::nothing_requested();
    let mut progress = Progress::default();
    // One line per route of `spec.routes`; nothing for any other Exposure.
    let mut routes = Vec::new();
    match to_model(exposure, &ctx.config.cluster_id) {
        Err(error) => {
            invalid(exposure, &error, &mut parts);
            // Nothing is touched outside: the names stay as they were.
            progress.published = published_of(exposure);
        }
        Ok(model) => {
            publish_all(
                ctx,
                exposure,
                &model,
                generation,
                &mut parts,
                &mut progress,
                &mut routes,
            )
            .await
        }
    }
    let published = std::mem::take(&mut progress.published);
    let (status, _) = status::write(ctx, exposure, &parts, published, routes).await?;
    announce(ctx, exposure, &status).await;
    if by_clock {
        for provider in &progress.wrote {
            metrics::drift(*provider);
        }
    }
    let drift = Duration::from_secs(ctx.config.drift_interval_seconds);
    let after = if progress.retry {
        Some(delay(ctx.failed(&format!("{namespace}/{name}"))))
    } else {
        Some(progress.due.map_or(drift, |due| due.min(drift)))
    };
    Ok(Again {
        after,
        retry: progress.retry,
    })
}

/// The events of a pass: those the change of the status asks for.
pub(crate) async fn announce(
    ctx: &Context,
    exposure: &Exposure,
    status: &crate::api::ExposureStatus,
) {
    for change in events::transitions(exposure.status.as_ref(), status) {
        match change.kind {
            EventType::Normal => {
                ctx.events
                    .normal(exposure, change.reason, change.note)
                    .await
            }
            EventType::Warning => {
                ctx.events
                    .warning(exposure, change.reason, change.note)
                    .await
            }
        }
    }
}

pub(crate) fn published_of(exposure: &Exposure) -> Vec<PublishedName> {
    exposure
        .status
        .as_ref()
        .map_or_else(Vec::new, |status| status.published.clone())
}

/// A spec the model refuses: every part asked for says so, and nothing is
/// touched outside.
fn invalid(exposure: &Exposure, error: &ConvertError, parts: &mut conditions::Parts) {
    let state = PartState::failed(reason::FAILED, format!("the spec is not valid: {error}"));
    if exposure.spec.internal.enabled {
        parts.internal_route = state.clone();
        parts.coredns = state.clone();
        parts.mikrotik = state.clone();
    }
    if exposure.spec.external.enabled {
        parts.external_route = state.clone();
        parts.external_dns = state;
    }
}

async fn publish_all(
    ctx: &Context,
    exposure: &Exposure,
    model: &ExposureModel,
    generation: i64,
    parts: &mut conditions::Parts,
    progress: &mut Progress,
    routes: &mut Vec<RouteStatus>,
) {
    let internal = model.publication(Scope::Internal).is_some();
    let external = model.publication(Scope::External).is_some();
    if external {
        parts.external_dns = PartState::NotConfigured(
            "no public DNS provider is configured: none is written yet".to_owned(),
        );
    }
    // Until a provider says otherwise, the names are those of the pass before.
    progress.published = published_of(exposure);
    // An Exposure that names an address has no Service to look for.
    if let Some(service) = model.target.service()
        && let Err(refused) = service::check(ctx, service, &model.owner.namespace).await
    {
        if internal {
            parts.internal_route = refused.state.clone();
            parts.coredns = refused.state.clone();
            parts.mikrotik = refused.state.clone();
        }
        if external {
            parts.external_route = refused.state.clone();
            parts.external_dns = refused.state.clone();
        }
        // A Service that could not be read may be there for the next pass:
        // that is a retry, and not a state to keep for a drift interval.
        progress.retry |= refused.retry;
        return;
    }
    // Several routes: the internal publication is made route by route, each
    // with its own Service, before the scopes come here.
    let mut listed = None;
    if let (Target::Routes(list), Some(publication)) =
        (&model.target, model.publication(Scope::Internal))
    {
        listed = Some(multi::publish(ctx, exposure, model, publication, list).await);
    }
    // Both scopes come here, published or not: a publication that was turned
    // off has its route removed.
    let mut names = listed.as_ref().map_or(dns::Names::Gone, multi::names);
    // The internal route is as desired: it is checked after its records.
    let mut to_check: Option<Vec<Hostname>> = None;
    for scope in [Scope::Internal, Scope::External] {
        if let Some(published) = &listed
            && scope == Scope::Internal
        {
            // Made above, route by route.
            progress.retry |= published.retry;
            if published.changed {
                progress.wrote.insert(Provider::Traefik);
            }
            continue;
        }
        // An address: no route for the internal publication. The names are
        // those of the publication, and a route that was there goes.
        let outcome = match (&model.target, model.publication(scope)) {
            (Target::Addresses(_), Some(publication)) if scope == Scope::Internal => {
                routes::records_only(ctx, exposure, model, publication).await
            }
            _ => routes::publish(ctx, exposure, model, scope).await,
        };
        if scope == Scope::Internal {
            names = match (&model.target, &outcome) {
                // The records of an address do not depend on a route: while
                // the route of before cannot go, for now or for good, they
                // stay, and the route condition says why. A
                // hostname claimed by someone else is another matter: its
                // records go, as for any Exposure.
                (
                    Target::Addresses(_),
                    Outcome::Settled {
                        state: PartState::Failed { reason, .. },
                        ..
                    },
                ) if *reason != reason::HOSTNAME_CONFLICT => dns::Names::Held,
                _ => dns::Names::from(&outcome),
            };
        }
        let state = match outcome {
            Outcome::Disabled => continue,
            Outcome::Applied { hostnames, changed } => {
                // An address makes no route: what may have changed is a
                // route of before, which is gone.
                let note = if matches!(model.target, Target::Addresses(_)) {
                    "the Exposure names an address: no route, and a route that was there is gone"
                } else {
                    "the route object is as desired"
                };
                tracing::debug!(route = scope.as_str(), changed, "{note}");
                if changed {
                    progress.wrote.insert(Provider::Traefik);
                }
                if scope == Scope::Internal {
                    match &model.target {
                        Target::Service(_) => to_check = Some(hostnames),
                        // Records only: there is no route, and nothing is checked.
                        Target::Addresses(_) => {
                            parts.internal_route =
                                PartState::NotApplicable(routes::NO_ROUTE.to_owned());
                        }
                        // Made route by route above, or off: never an outcome here.
                        Target::Routes(_) => unreachable!("several routes are made route by route"),
                    }
                    continue;
                }
                // Not checked: the publication is not delivered.
                PartState::failed(
                    reason::EXTERNAL_UNAVAILABLE,
                    "the public route is as desired, but no public DNS provider is configured: the publication is not delivered",
                )
            }
            Outcome::Partly {
                changed, message, ..
            } => {
                // The route of the other hostnames is as desired. The
                // condition says the conflict: there is nothing to check
                // until the names are all HOMIE's to publish.
                if changed {
                    progress.wrote.insert(Provider::Traefik);
                }
                PartState::failed(reason::HOSTNAME_CONFLICT, message)
            }
            Outcome::Settled { state, retry } => {
                progress.retry |= retry;
                state
            }
        };
        match scope {
            Scope::Internal => parts.internal_route = state,
            Scope::External => parts.external_route = state,
        }
    }
    // The records follow the internal route. They are looked after even when
    // the publication is off and the status still names some.
    if internal || !dns::internal(&progress.published).is_empty() {
        let spec = model
            .publication(Scope::Internal)
            .map_or(&[][..], |publication| publication.hostnames.as_slice());
        let records = dns::publish(
            ctx,
            model,
            names,
            spec,
            internal,
            &progress.published,
            parts,
        )
        .await;
        progress.retry |= records.retry;
        progress.wrote.extend(records.wrote);
        progress.published = records.internal;
        if !internal {
            // Off, and nothing is left behind: the part is not requested.
            for part in [&mut parts.coredns, &mut parts.mikrotik] {
                if !part.is_requested() || part.is_ready() {
                    *part = PartState::Disabled;
                }
            }
        }
    }
    // What no spec names any more goes: the objects of before, for an
    // Exposure whose spec changed shape. The caches say what there is. It
    // comes before the checks: a leftover is a state of the routes.
    let swept = multi::sweep(ctx, &model.owner, &multi::kept(model)).await;
    if swept.changed {
        progress.wrote.insert(Provider::Traefik);
    }
    progress.retry |= swept.failure.as_ref().is_some_and(|(_, retry)| *retry);
    if let Some(published) = &mut listed {
        published.leftover = swept.failure.as_ref().map(|(state, _)| state.clone());
    }
    // The check of the internal route comes after its records: the name
    // resolves when the check asks for it, and a new Exposure is `Ready` on
    // its first pass.
    if let Some(published) = &mut listed {
        let (state, lines, due) = multi_check::checked(ctx, exposure, published, generation).await;
        progress.sooner(due);
        parts.internal_route = state;
        *routes = lines;
    }
    if let Some(hostnames) = to_check {
        let checked = check::internal(
            ctx,
            &exposure.namespace().unwrap_or_default(),
            &exposure.name_any(),
            &exposure.uid().unwrap_or_default(),
            &hostnames,
            generation,
        )
        .await;
        progress.sooner(checked.due);
        parts.internal_route = checked.state;
    }
    // A leftover of the shorthand that did not go is the state of its
    // route, over what the check said.
    if listed.is_none() {
        swept.leftover_into(internal, parts);
    }
    progress
        .published
        .extend(dns::others(&published_of(exposure)));
}

/// The wait before the next try: `RETRY_BASE`, doubled per failure in a row,
/// up to `RETRY_MAX`.
pub(crate) fn delay(failures: u32) -> Duration {
    backoff::delay(failures, RETRY_BASE, RETRY_MAX)
}

fn id(exposure: &Exposure) -> String {
    format!(
        "{}/{}",
        exposure.namespace().unwrap_or_default(),
        exposure.name_any()
    )
}
