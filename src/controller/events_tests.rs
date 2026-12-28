use kube::runtime::events::EventType;

use crate::api::conditions::reason;
use crate::api::conditions::{self, Parts};
use crate::api::{ExposureStatus, PartState};
use crate::controller::events::{self, PROVIDER_FAILED, PUBLISHED, UNPUBLISHED};
use crate::controller::status;

fn ready_parts() -> Parts {
    let mut parts = Parts::nothing_requested();
    parts.internal_route = PartState::ready(reason::SERVED, "the route answers");
    parts.coredns = PartState::ready(reason::APPLIED, "1 hostname has its records");
    parts.mikrotik = PartState::ready(reason::APPLIED, "1 hostname has its records");
    parts
}

fn failing(part: impl FnOnce(&mut Parts)) -> Parts {
    let mut parts = ready_parts();
    part(&mut parts);
    parts
}

fn status(parts: &Parts, previous: Option<&ExposureStatus>) -> ExposureStatus {
    conditions::status(1, parts, Vec::new(), Vec::new(), previous, status::now())
}

#[test]
fn nothing_turns_nothing_is_written() {
    let before = status(&failing(|parts| parts.coredns = PartState::Disabled), None);
    let after = status(
        &failing(|parts| parts.coredns = PartState::Disabled),
        Some(&before),
    );
    assert!(events::transitions(Some(&before), &after).is_empty());
}

#[test]
fn becoming_ready_is_published_once() {
    let not_ready = |parts: &mut Parts| {
        parts.coredns = PartState::failed(reason::FAILED, "no answer within the timeout")
    };
    let before = status(&failing(not_ready), None);
    let after = status(&ready_parts(), Some(&before));
    let changes = events::transitions(Some(&before), &after);
    assert_eq!(changes.len(), 1);
    assert_eq!(changes[0].kind, EventType::Normal);
    assert_eq!(changes[0].reason, PUBLISHED);
    assert!(changes[0].note.contains("every requested part is ready"));

    // Ready again: nothing.
    let again = status(&ready_parts(), Some(&after));
    assert!(events::transitions(Some(&after), &again).is_empty());

    // An object that is ready on its first pass is published too.
    let first = status(&ready_parts(), None);
    assert_eq!(events::transitions(None, &first).len(), 1);
}

#[test]
fn a_warning_is_written_when_a_condition_turns_to_it_and_not_while_it_holds() {
    let conflict = |parts: &mut Parts| {
        parts.internal_route = PartState::failed(reason::HOSTNAME_CONFLICT, "claimed elsewhere")
    };
    let before = status(&ready_parts(), None);
    let after = status(&failing(conflict), Some(&before));
    let changes = events::transitions(Some(&before), &after);
    assert_eq!(changes.len(), 1);
    assert_eq!(changes[0].kind, EventType::Warning);
    assert_eq!(changes[0].reason, reason::HOSTNAME_CONFLICT);
    assert_eq!(changes[0].note, "claimed elsewhere");

    // While it holds, nothing.
    let held = status(&failing(conflict), Some(&after));
    assert!(events::transitions(Some(&after), &held).is_empty());

    // Another reason of the same condition turns.
    let record = |parts: &mut Parts| {
        parts.coredns = PartState::failed(reason::CONFLICTING_RECORD, "a record without a marker")
    };
    let turned = status(&failing(record), Some(&after));
    let changes = events::transitions(Some(&after), &turned);
    assert_eq!(changes.len(), 1);
    assert_eq!(changes[0].reason, reason::CONFLICTING_RECORD);

    // A failure that is not of the list is in the status alone.
    let error = |parts: &mut Parts| parts.mikrotik = PartState::failed(reason::FAILED, "timeout");
    let failed = status(&failing(error), Some(&turned));
    assert!(events::transitions(Some(&turned), &failed).is_empty());
}

#[test]
fn the_note_is_cut_by_bytes_not_by_characters() {
    // The API server refuses a note above 1024 bytes, and a character can be
    // more than one byte.
    let two_bytes = "ё".repeat(1024);
    let cut = events::clipped(&two_bytes);
    assert_eq!(cut.len(), 1024);
    assert_eq!(cut.chars().count(), 512);
    assert!(cut.chars().all(|c| c == 'ё'));

    let four_bytes = "😀".repeat(1000);
    assert_eq!(events::clipped(&four_bytes).len(), 1024);
    assert_eq!(events::clipped("short enough"), "short enough");
}

#[test]
fn the_same_warning_on_two_conditions_is_written_twice() {
    let before = status(&ready_parts(), None);
    let after = status(
        &failing(|parts| {
            parts.internal_route = PartState::failed(reason::HOSTNAME_CONFLICT, "the route");
            parts.coredns = PartState::failed(reason::CONFLICTING_RECORD, "the records");
            parts.external_route = PartState::failed(reason::EXTERNAL_UNAVAILABLE, "outside");
        }),
        Some(&before),
    );
    let reasons = events::transitions(Some(&before), &after)
        .into_iter()
        .map(|change| change.reason)
        .collect::<Vec<_>>();
    assert_eq!(
        reasons,
        [
            reason::HOSTNAME_CONFLICT,
            reason::CONFLICTING_RECORD,
            reason::EXTERNAL_UNAVAILABLE
        ]
    );
}

#[test]
fn the_same_warning_turning_on_two_conditions_at_once_is_written_twice() {
    let before = status(&ready_parts(), None);
    // Both providers find a record of somebody else in the same pass: each
    // condition turned to it, and each turn says so.
    let after = status(
        &failing(|parts| {
            parts.coredns = PartState::failed(reason::CONFLICTING_RECORD, "in CoreDNS");
            parts.mikrotik = PartState::failed(reason::CONFLICTING_RECORD, "on the router");
        }),
        Some(&before),
    );
    let changes = events::transitions(Some(&before), &after);
    let notes = changes
        .iter()
        .filter(|change| change.reason == reason::CONFLICTING_RECORD)
        .map(|change| change.note.as_str())
        .collect::<Vec<_>>();
    assert_eq!(notes, ["in CoreDNS", "on the router"]);
    assert!(
        changes
            .iter()
            .all(|change| change.kind == EventType::Warning),
        "{changes:?}"
    );
}

#[tokio::test]
async fn an_emitter_that_is_off_writes_nothing_and_one_that_is_on_is_ready() {
    let exposure = Exposure::new(
        "git",
        ExposureSpec {
            service_ref: Some(ServiceRef {
                name: "forgejo".to_owned(),
                port: 3000,
            }),
            address: None,
            addresses: None,
            routes: None,
            internal: Publication {
                enabled: true,
                hostnames: vec![SpecHostname::new("git.example.com")],
            },
            external: Publication {
                enabled: false,
                hostnames: Vec::new(),
            },
        },
    );
    let off = events::Emitter::off();
    assert!(!off.is_on());
    off.warning(&exposure, PROVIDER_FAILED, "nothing").await;
    off.normal(&exposure, UNPUBLISHED, "nothing").await;
    off.normal(&exposure, PUBLISHED, "nothing").await;

    let client = kube::Client::try_from(kube::Config::new(
        "http://127.0.0.1:9".parse().expect("an address"),
    ))
    .expect("a client");
    assert!(events::Emitter::new(client, Some("homie-abc".to_owned())).is_on());
}

use crate::api::{Exposure, ExposureSpec, Publication, ServiceRef, SpecHostname};
