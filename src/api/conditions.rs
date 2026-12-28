//! The seven conditions of the status, and what they say. Pure.
//!
//! Five of them tell the state of one part: `Disabled` when the spec does not
//! ask for it, `Off` when the provider of the part is off in the
//! configuration, `Ready`, `NotConfigured` when it is asked for and no
//! provider that is on can deliver it, or `Failed` with the reason. `Ready`
//! sums up the parts that count, `Degraded` says whether one of them is not
//! delivered. A provider that is off counts for neither.

use k8s_openapi::apimachinery::pkg::apis::meta::v1::{Condition, Time};

use crate::api::{ExposureStatus, PublishedName, RouteStatus};

/// The reasons of the conditions. A fixed set, for tooling.
pub mod reason {
    /// Not requested by the spec. A state, not a failure.
    pub const DISABLED: &str = "Disabled";
    /// Its provider is off in the configuration. A state, not a
    /// failure: nothing is asked of it.
    pub const PROVIDER_OFF: &str = "ProviderOff";
    /// Asked for, and not this part's to do: a name under no zone of its
    /// DNS provider, or no route to make for an Exposure that names an
    /// address. A state, not a failure: nothing is asked of it.
    pub const NOT_APPLICABLE: &str = "NotApplicable";
    /// Requested, and no provider that is on can deliver it.
    pub const NOT_CONFIGURED: &str = "NotConfigured";
    /// The Service of `spec.serviceRef` does not exist.
    pub const SERVICE_NOT_FOUND: &str = "ServiceNotFound";
    /// The Service has no such port.
    pub const PORT_NOT_FOUND: &str = "PortNotFound";
    /// A hostname is claimed by another Exposure or by a foreign route.
    pub const HOSTNAME_CONFLICT: &str = "HostnameConflict";
    /// A TCP port is claimed by another Exposure or by a foreign route.
    pub const PORT_CONFLICT: &str = "PortConflict";
    /// A route of that name exists that was not made by HOMIE.
    pub const OBJECT_NAME_CONFLICT: &str = "ObjectNameConflict";
    /// `external.enabled` without a public DNS provider.
    pub const EXTERNAL_UNAVAILABLE: &str = "ExternalUnavailable";
    /// The route the records depend on is not in place.
    pub const ROUTE_NOT_READY: &str = "RouteNotReady";
    /// The name is under no zone of any DNS provider that is on.
    pub const ZONE_NOT_MANAGED: &str = "ZoneNotManaged";
    /// A DNS record exists at the name without the marker of this Exposure.
    pub const CONFLICTING_RECORD: &str = "ConflictingRecord";
    /// The DNS provider did not accept the credentials of HOMIE.
    pub const AUTHENTICATION_FAILED: &str = "AuthenticationFailed";
    /// The DNS provider did not let HOMIE write there.
    pub const PERMISSION_DENIED: &str = "PermissionDenied";
    /// Any other failure.
    pub const FAILED: &str = "Failed";
    /// The route answers over HTTPS: the active check passed.
    pub const SERVED: &str = "Served";
    /// The route object is as desired, and no active check is configured.
    pub const APPLIED: &str = "Applied";
    /// Every requested part is ready.
    pub const ALL_READY: &str = "AllReady";
    /// No part that was asked for is undelivered.
    pub const NOT_DEGRADED: &str = "NotDegraded";
}

/// The state of one part.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PartState {
    /// Not requested by the spec.
    Disabled,
    /// The provider of the part is off in the configuration. Nothing is
    /// asked of it, and the part counts for neither `Ready` nor `Degraded`.
    Off(String),
    /// Asked for, and not this part's to do: none of its names is under a
    /// zone of its DNS provider, or the Exposure names an address and there
    /// is no route to make. Nothing is asked of it, and the part counts for
    /// neither `Ready` nor `Degraded`.
    NotApplicable(String),
    /// Requested and delivered.
    Ready {
        /// What makes it ready.
        reason: &'static str,
        /// What was found.
        message: String,
    },
    /// Requested, and no provider that is on can deliver it.
    NotConfigured(String),
    /// Requested and not delivered.
    Failed {
        /// The reason for the condition.
        reason: &'static str,
        /// What was found.
        message: String,
    },
}

impl PartState {
    /// Requested and delivered.
    pub fn ready(reason: &'static str, message: impl Into<String>) -> Self {
        Self::Ready {
            reason,
            message: message.into(),
        }
    }

    /// Requested and not delivered.
    pub fn failed(reason: &'static str, message: impl Into<String>) -> Self {
        Self::Failed {
            reason,
            message: message.into(),
        }
    }

    /// Its provider is off in the configuration.
    pub fn off(message: impl Into<String>) -> Self {
        Self::Off(message.into())
    }

    /// Whether the part counts for `Ready`: the spec asks for it, its
    /// provider is not off, and at least one of its names is its to write.
    pub fn is_requested(&self) -> bool {
        !matches!(self, Self::Disabled | Self::Off(_) | Self::NotApplicable(_))
    }

    /// Whether it is delivered. What is not requested is not ready.
    pub fn is_ready(&self) -> bool {
        matches!(self, Self::Ready { .. })
    }

    /// Asked for and not delivered: a state (`NotConfigured`) or a failure.
    pub fn is_degraded(&self) -> bool {
        matches!(self, Self::NotConfigured(_) | Self::Failed { .. })
    }

    /// The status of the condition: `True` when delivered.
    pub fn status(&self) -> &'static str {
        if self.is_ready() { "True" } else { "False" }
    }

    /// The reason of the condition.
    pub fn reason(&self) -> &'static str {
        match self {
            Self::Disabled => reason::DISABLED,
            Self::Off(_) => reason::PROVIDER_OFF,
            Self::NotApplicable(_) => reason::NOT_APPLICABLE,
            Self::Ready { reason, .. } | Self::Failed { reason, .. } => reason,
            Self::NotConfigured(_) => reason::NOT_CONFIGURED,
        }
    }

    /// The message of the condition.
    pub fn message(&self) -> String {
        match self {
            Self::Disabled => "not requested by the spec".to_owned(),
            Self::Off(message) | Self::NotApplicable(message) | Self::NotConfigured(message) => {
                message.clone()
            }
            Self::Ready { message, .. } | Self::Failed { message, .. } => message.clone(),
        }
    }
}

/// The five parts of an Exposure.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Parts {
    /// The route of the internal publication.
    pub internal_route: PartState,
    /// The route of the external publication.
    pub external_route: PartState,
    /// The records in CoreDNS.
    pub coredns: PartState,
    /// The records on the router.
    pub mikrotik: PartState,
    /// The public records.
    pub external_dns: PartState,
}

impl Parts {
    /// Nothing is requested: the state before the spec was read.
    pub fn nothing_requested() -> Self {
        Self {
            internal_route: PartState::Disabled,
            external_route: PartState::Disabled,
            coredns: PartState::Disabled,
            mikrotik: PartState::Disabled,
            external_dns: PartState::Disabled,
        }
    }

    /// The five parts with the type of their condition.
    pub fn parts(&self) -> [(&'static str, &PartState); 5] {
        [
            ("InternalRouteReady", &self.internal_route),
            ("ExternalRouteReady", &self.external_route),
            ("CoreDNSReady", &self.coredns),
            ("MikroTikReady", &self.mikrotik),
            ("ExternalDNSReady", &self.external_dns),
        ]
    }
}

/// `Ready`: every part that counts is ready. When not, it carries the reason
/// of the first one that is not.
pub fn ready(parts: &Parts) -> PartState {
    let requested = parts
        .parts()
        .into_iter()
        .map(|(_, part)| part)
        .filter(|part| part.is_requested())
        .collect::<Vec<_>>();
    if requested.is_empty() {
        return PartState::failed(reason::FAILED, "the spec asks for no publication");
    }
    match requested.iter().find(|part| !part.is_ready()) {
        Some(undelivered) => PartState::failed(undelivered.reason(), undelivered.message()),
        None => PartState::ready(
            reason::ALL_READY,
            format!("every requested part is ready: {}", requested[0].message()),
        ),
    }
}

/// Whether a part that counts is not delivered.
pub fn degraded(parts: &Parts) -> bool {
    parts.parts().iter().any(|(_, part)| part.is_degraded())
}

/// What the routes of `spec.routes` come to for the route condition: the
/// first that is not delivered says why, as the parts do for `Ready`. When
/// every one is delivered, the first says what it found.
pub fn routes(states: &[PartState]) -> PartState {
    match states.iter().find(|state| !state.is_ready()) {
        Some(undelivered) => PartState::failed(undelivered.reason(), undelivered.message()),
        None => states.first().map_or(
            PartState::failed(reason::FAILED, "the spec lists no route"),
            |first| {
                PartState::ready(
                    reason::ALL_READY,
                    format!("every route is ready: {}", first.message()),
                )
            },
        ),
    }
}

/// The seven conditions, in a fixed order. A condition keeps the time of its
/// last change while its status does not change.
pub fn conditions(parts: &Parts, previous: &[Condition], now: Time) -> Vec<Condition> {
    let mut conditions = Vec::with_capacity(7);
    for (kind, part) in parts.parts() {
        conditions.push(condition(
            kind,
            part.status(),
            part.reason(),
            &part.message(),
            previous,
            &now,
        ));
    }
    let ready = ready(parts);
    conditions.push(condition(
        "Ready",
        ready.status(),
        ready.reason(),
        &ready.message(),
        previous,
        &now,
    ));
    let first_degraded = parts
        .parts()
        .into_iter()
        .find(|(_, part)| part.is_degraded());
    conditions.push(match first_degraded {
        Some((_, part)) => condition(
            "Degraded",
            "True",
            part.reason(),
            &part.message(),
            previous,
            &now,
        ),
        None => condition(
            "Degraded",
            "False",
            reason::NOT_DEGRADED,
            "every requested part is delivered",
            previous,
            &now,
        ),
    });
    conditions
}

fn condition(
    kind: &str,
    status: &str,
    reason: &str,
    message: &str,
    previous: &[Condition],
    now: &Time,
) -> Condition {
    let last_transition_time = previous
        .iter()
        .find(|old| old.type_ == kind && old.status == status)
        .map(|old| old.last_transition_time.clone())
        .unwrap_or_else(|| now.clone());
    Condition {
        type_: kind.to_owned(),
        status: status.to_owned(),
        reason: reason.to_owned(),
        message: message.chars().take(1024).collect(),
        last_transition_time,
        observed_generation: None,
    }
}

/// The status as it is written. `published` is what this pass found: what the
/// providers have records for. `routes` is one line per route of
/// `spec.routes`; empty for every other Exposure.
pub fn status(
    generation: i64,
    parts: &Parts,
    published: Vec<PublishedName>,
    routes: Vec<RouteStatus>,
    previous: Option<&ExposureStatus>,
    now: Time,
) -> ExposureStatus {
    let previous_conditions = previous.map_or(<&[Condition]>::default(), |status| {
        status.conditions.as_slice()
    });
    let enabled = |part: &PartState| {
        // `Enabled` for what the spec asks for. The route part of an
        // Exposure that names an address says `NotApplicable`: there is no
        // route, and the publication is on all the same.
        let enabled = !matches!(part, PartState::Disabled | PartState::Off(_));
        Some(if enabled { "Enabled" } else { "Disabled" }.to_owned())
    };
    ExposureStatus {
        observed_generation: Some(generation),
        internal: enabled(&parts.internal_route),
        external: enabled(&parts.external_route),
        published,
        routes,
        conditions: conditions(parts, previous_conditions, now),
    }
}

/// Whether a status is the one already on the object: nothing is patched then.
pub fn unchanged(next: &ExposureStatus, current: Option<&ExposureStatus>) -> bool {
    current.is_some_and(|current| current == next)
}
