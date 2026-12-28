//! Events mark a change of state, and nothing else. The status carries
//! the rest: what a pass found is in the conditions, and an event is written
//! when a condition turns, not while it holds.
//!
//! Which events a change of the status asks for is pure. Writing them is
//! best effort: an event that cannot be written is logged, and a pass never
//! fails for it.

use k8s_openapi::api::core::v1::ObjectReference;
use kube::runtime::events::{Event, EventType, Recorder, Reporter};
use kube::{Resource, ResourceExt};

use crate::api::conditions::reason;
use crate::api::{Exposure, ExposureStatus};

/// Every requested part became ready.
pub const PUBLISHED: &str = "Published";
/// The cleanup after a deletion finished.
pub const UNPUBLISHED: &str = "Unpublished";
/// A retryable error keeps failing.
pub const PROVIDER_FAILED: &str = "ProviderFailed";

/// The failures in a row at which `ProviderFailed` is written, once.
pub const KEPT_FAILING: u32 = 3;

/// The note of an event may be 1024 bytes long, and the API server counts
/// bytes. The cut is on a character boundary.
pub fn clipped(note: &str) -> String {
    const MAX_NOTE: usize = 1024;
    if note.len() <= MAX_NOTE {
        return note.to_owned();
    }
    let mut end = MAX_NOTE;
    while !note.is_char_boundary(end) {
        end -= 1;
    }
    note[..end].to_owned()
}

/// The reasons of the conditions that are written as a warning when they
/// turn, and not before: the message of the condition is the note.
const WARNINGS: [&str; 4] = [
    reason::HOSTNAME_CONFLICT,
    reason::PORT_CONFLICT,
    reason::CONFLICTING_RECORD,
    reason::EXTERNAL_UNAVAILABLE,
];

/// An event a change asks for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Change {
    /// Normal or Warning.
    pub kind: EventType,
    /// The reason.
    pub reason: &'static str,
    /// The note.
    pub note: String,
}

/// The condition of a kind in a status.
fn condition<'a>(
    status: &'a ExposureStatus,
    kind: &str,
) -> Option<&'a k8s_openapi::apimachinery::pkg::apis::meta::v1::Condition> {
    status
        .conditions
        .iter()
        .find(|condition| condition.type_ == kind)
}

/// The status is there and says ready.
fn says_ready(status: Option<&ExposureStatus>) -> bool {
    status
        .and_then(|status| condition(status, "Ready"))
        .is_some_and(|ready| ready.status == "True")
}

/// What became of the status, as events: none while nothing turned.
pub fn transitions(previous: Option<&ExposureStatus>, next: &ExposureStatus) -> Vec<Change> {
    let mut changes = Vec::new();
    if !says_ready(previous)
        && let Some(now) = condition(next, "Ready").filter(|ready| ready.status == "True")
    {
        changes.push(Change {
            kind: EventType::Normal,
            reason: PUBLISHED,
            note: now.message.clone(),
        });
    }
    for warning in WARNINGS {
        // Every part that turned to it, not only the first: two providers
        // can start saying the same thing in one pass.
        for now in next
            .conditions
            .iter()
            .filter(|condition| condition.reason == *warning && condition.status == "False")
        {
            // `Ready` and `Degraded` carry the reason of a part: their turn
            // is the part's to say, not a second one.
            if now.type_ == "Ready" || now.type_ == "Degraded" {
                continue;
            }
            let before = previous.and_then(|status| condition(status, &now.type_));
            let turned = before.is_none_or(|before| before.reason != warning);
            if turned {
                changes.push(Change {
                    kind: EventType::Warning,
                    reason: warning,
                    note: now.message.clone(),
                });
            }
        }
    }
    changes
}

/// Writes the events of an Exposure. Off: nothing is written, and nothing
/// is collected anywhere.
#[derive(Clone)]
pub struct Emitter {
    recorder: Option<Recorder>,
}

impl Emitter {
    /// An emitter that writes nothing.
    pub fn off() -> Self {
        Self { recorder: None }
    }

    /// An emitter for the controller `homie`, on the pod `instance` when
    /// there is a name for it.
    pub fn new(client: kube::Client, instance: Option<String>) -> Self {
        Self {
            recorder: Some(Recorder::new(
                client,
                Reporter {
                    controller: "homie".to_owned(),
                    instance,
                },
            )),
        }
    }

    /// Whether events are written.
    pub fn is_on(&self) -> bool {
        self.recorder.is_some()
    }

    /// An event of what went right.
    pub async fn normal(&self, exposure: &Exposure, reason: &str, note: impl Into<String>) {
        self.emit(exposure, EventType::Normal, reason, note).await;
    }

    /// An event of what went wrong.
    pub async fn warning(&self, exposure: &Exposure, reason: &str, note: impl Into<String>) {
        self.emit(exposure, EventType::Warning, reason, note).await;
    }

    async fn emit(
        &self,
        exposure: &Exposure,
        kind: EventType,
        reason: &str,
        note: impl Into<String>,
    ) {
        let Some(recorder) = &self.recorder else {
            return;
        };
        let reference = ObjectReference {
            api_version: Some(Exposure::api_version(&()).to_string()),
            kind: Some("Exposure".to_owned()),
            name: Some(exposure.name_any()),
            namespace: exposure.namespace(),
            uid: exposure.uid(),
            ..Default::default()
        };
        let event = Event {
            type_: kind,
            reason: reason.to_owned(),
            note: Some(clipped(&note.into())),
            action: "Reconcile".to_owned(),
            secondary: None,
        };
        if let Err(error) = recorder.publish(&event, &reference).await {
            tracing::warn!(
                exposure = %format!("{}/{}", exposure.namespace().unwrap_or_default(), exposure.name_any()),
                reason,
                %error,
                "an event could not be written"
            );
        }
    }
}
