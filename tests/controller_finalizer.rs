//! The finalizer of the Exposure against an API server that is not one: the
//! finalizers of others survive, and the event of a deletion says "over"
//! only when the cleanup is. While the cleanup cannot finish, the finalizer
//! stays and the status says which part cannot go. A route that is not ours
//! is left alone, and the deletion goes on.

mod common;

use common::fake_api::{FakeApi, Kind};
use common::pass::{
    HOST, condition, config, context_with_events, exposure, held, pass, requests, route, service,
    status, stored,
};
use common::records::Rig;
use homie::api::conditions::reason;
use homie::controller::finalizer::FINALIZER;
use kube::{Resource, ResourceExt};
use serde_json::json;

const EXPOSURE: &str = "/apis/homie.twistedminds.ru/v1alpha1/namespaces/git/exposures/git";
const OTHER_FINALIZER: &str = "other.example.com/cleanup";

#[tokio::test]
async fn the_finalizer_is_added_next_to_the_ones_the_object_already_carries() {
    let api = FakeApi::start().await;
    let mut exposure = exposure(&[HOST], &[]);
    exposure.meta_mut().finalizers = Some(vec![OTHER_FINALIZER.to_owned()]);
    stored(&api, &exposure);
    let ctx = context_with_events(config(None), &api, Some(service())).await;

    pass(&ctx, &exposure).await;
    // A merge patch replaces the whole list: the finalizer of the other
    // controller is not HOMIE's to drop.
    let patch = &api.sent()[0];
    assert_eq!(patch.path, EXPOSURE);
    assert_eq!(
        patch.body,
        json!({ "metadata": { "finalizers": [OTHER_FINALIZER, FINALIZER] } })
    );
}

#[tokio::test]
async fn the_unpublished_event_is_written_when_the_cleanup_is_over() {
    let api = FakeApi::start().await;
    let exposure = exposure(&[HOST], &[]);
    stored(&api, &exposure);
    let ctx = context_with_events(config(None), &api, Some(service())).await;
    pass(&ctx, &exposure).await;
    let mut deleting = held(&api);
    deleting.meta_mut().deletion_timestamp =
        Some(serde_json::from_value(json!("2026-01-01T00:00:01Z")).expect("a time"));
    deleting.meta_mut().finalizers = Some(vec![FINALIZER.to_owned()]);
    stored(&api, &deleting);
    api.clear_sent();

    pass(&ctx, &deleting).await;
    let sent = api.sent();
    // The event says the cleanup finished: it follows the removal of the
    // finalizer.
    let last_finalizer = sent
        .iter()
        .rposition(|sent| sent.method == "PATCH" && sent.path == EXPOSURE);
    let event = sent
        .iter()
        .position(|sent| sent.method == "POST" && sent.path.contains("/events"));
    assert!(
        event.is_some(),
        "the event was written: {:?}",
        requests(&sent)
    );
    assert!(
        last_finalizer.is_some(),
        "the finalizer was removed: {:?}",
        requests(&sent)
    );
    assert!(
        event > last_finalizer,
        "the event came after the finalizer was gone: {:?}",
        requests(&sent)
    );
}

#[tokio::test]
async fn a_pass_over_an_object_the_server_does_not_hold_is_over() {
    use common::fake_api::Kind;
    use std::sync::Arc;

    let api = FakeApi::start().await;
    let ctx = context_with_events(config(None), &api, Some(service())).await;
    // The Exposure is not on the server: it was deleted, or the queue is
    // behind. The finalizer patch answers 404, and the pass is not a
    // failure: nothing is written for an object that is gone.
    let outcome =
        homie::controller::reconcile::reconcile(Arc::new(exposure(&[HOST], &[])), ctx).await;

    outcome.expect("a 404 on the object is the end of the pass, not an error");
    assert!(
        api.writes(Kind::Route).is_empty(),
        "no route for an object the server does not hold"
    );
    assert!(
        api.get(Kind::Exposure, "git", "git").is_none(),
        "the 404 made no object"
    );
}

/// The Exposure on the server, with a deletion under way and the finalizer
/// of HOMIE on it.
fn deleting(api: &FakeApi) -> homie::api::Exposure {
    let mut deleting = held(api);
    deleting.meta_mut().deletion_timestamp =
        Some(serde_json::from_value(json!("2026-01-01T00:00:01Z")).expect("a time"));
    deleting.meta_mut().finalizers = Some(vec![FINALIZER.to_owned()]);
    stored(api, &deleting);
    api.clear_sent();
    deleting
}

fn carries_the_finalizer(api: &FakeApi) -> bool {
    held(api)
        .finalizers()
        .iter()
        .any(|finalizer| finalizer == FINALIZER)
}

#[tokio::test]
async fn a_route_that_is_not_ours_is_left_alone_and_the_deletion_goes_on() {
    let api = FakeApi::start().await;
    let exposure = exposure(&[HOST], &[]);
    stored(&api, &exposure);
    let ctx = context_with_events(config(None), &api, Some(service())).await;
    pass(&ctx, &exposure).await;
    // The labels of HOMIE are gone from the route: it is not ours any more.
    let mut foreign = route(&api).expect("the route was made");
    foreign["metadata"]["labels"] = json!({});
    api.put(Kind::Route, "git", "git-internal", foreign);
    let deleting = deleting(&api);

    let again = pass(&ctx, &deleting).await;

    assert_eq!(again.after, None);
    assert!(!again.retry);
    assert!(route(&api).is_some(), "the route that is not ours stays");
    assert!(
        !carries_the_finalizer(&api),
        "the finalizer was removed: {:?}",
        requests(&api.sent())
    );
    let events: Vec<(String, String, String)> = api
        .sent()
        .iter()
        .filter(|sent| sent.method == "POST")
        .map(|sent| {
            (
                sent.body["type"].as_str().unwrap_or_default().to_owned(),
                sent.body["reason"].as_str().unwrap_or_default().to_owned(),
                sent.body["note"].as_str().unwrap_or_default().to_owned(),
            )
        })
        .collect();
    assert_eq!(
        events,
        [
            (
                "Normal".to_owned(),
                "Unpublished".to_owned(),
                "the routes and the records are gone".to_owned()
            ),
            (
                "Warning".to_owned(),
                reason::OBJECT_NAME_CONFLICT.to_owned(),
                "the route git/git-internal was not made for this Exposure: it is left alone"
                    .to_owned()
            ),
        ]
    );
}

#[tokio::test]
async fn while_a_route_cannot_go_the_status_says_it_and_the_finalizer_stays() {
    let api = FakeApi::start().await;
    let exposure = exposure(&[HOST], &[]);
    stored(&api, &exposure);
    let ctx = context_with_events(config(None), &api, Some(service())).await;
    pass(&ctx, &exposure).await;
    let deleting = deleting(&api);
    api.refuse_routes(Some(500));

    let again = pass(&ctx, &deleting).await;

    assert!(again.retry, "the next pass may mend it");
    assert!(carries_the_finalizer(&api), "the finalizer stays");
    let status = status(&api);
    let route = condition(&status, "InternalRouteReady");
    assert_eq!(route.status, "False");
    assert_eq!(route.reason, reason::FAILED);
    assert!(
        route.message.starts_with("the route could not be removed:"),
        "{}",
        route.message
    );
    let ready = condition(&status, "Ready");
    assert_eq!(ready.status, "False");
    assert_eq!(ready.reason, reason::FAILED);
    // The other parts are not requested: the Exposure is being deleted.
    assert_eq!(
        condition(&status, "ExternalRouteReady").reason,
        reason::DISABLED
    );
}

#[tokio::test]
async fn while_records_cannot_go_the_status_says_it_and_the_finalizer_stays() {
    let rig = Rig::start(true, false, None).await;
    let exposure = exposure(&[HOST], &[]);
    stored(&rig.api, &exposure);
    pass(&rig.ctx, &exposure).await;
    assert_eq!(rig.router.count(HOST), 1, "the record was written");
    let deleting = deleting(&rig.api);
    // The password of the user of homie changed: the router answers 401.
    rig.router.change_password();

    let again = pass(&rig.ctx, &deleting).await;

    assert!(again.retry, "the next pass may mend it");
    assert!(carries_the_finalizer(&rig.api), "the finalizer stays");
    let status = status(&rig.api);
    let mikrotik = condition(&status, "MikroTikReady");
    assert_eq!(mikrotik.status, "False");
    assert_eq!(mikrotik.reason, reason::AUTHENTICATION_FAILED);
    assert!(
        mikrotik
            .message
            .starts_with("the records could not be removed:"),
        "{}",
        mikrotik.message
    );
    assert_eq!(
        condition(&status, "Ready").reason,
        reason::AUTHENTICATION_FAILED
    );
    assert_eq!(rig.router.count(HOST), 1, "the record is still there");
}
