//! The events as the pages list them: the ring, the newest first.

use kube::runtime::events::EventType;
use serde::Serialize;

use crate::controller::events::Ring;
use crate::ui::view::stamp;

/// The answer of `/api/v1/events`.
#[derive(Debug, Serialize)]
pub struct EventsView {
    /// The last events written, the newest first.
    pub events: Vec<EventView>,
}

/// One event.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EventView {
    /// Counted from 1 over the run.
    pub id: u64,
    /// When it was written, as RFC 3339.
    pub at: String,
    /// `Normal` or `Warning`.
    #[serde(rename = "type")]
    pub kind: &'static str,
    pub reason: String,
    pub message: String,
    /// `namespace/name` of the Exposure.
    pub object: String,
}

/// The events of the ring, the newest first.
pub fn events(ring: &Ring) -> EventsView {
    EventsView {
        events: ring
            .entries()
            .into_iter()
            .map(|entry| EventView {
                id: entry.id,
                at: stamp(Some(&entry.at)),
                kind: match entry.kind {
                    EventType::Normal => "Normal",
                    EventType::Warning => "Warning",
                },
                reason: entry.reason,
                message: entry.note,
                object: entry.object,
            })
            .collect(),
    }
}
