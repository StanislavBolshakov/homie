//! The controller as a process ends: the reconciliation in flight finishes
//! first, then the caches end with the signal. The watches of the server stay
//! open and never end by themselves, as those of an API server do.

mod common;

use std::time::{Duration, Instant};

use common::fake_api::{FakeApi, Kind};
use common::pass::{HOST, config, exposure, service, stored};
use serde_json::to_value;

/// Whether the status of the Exposure was asked for.
fn status_asked(api: &FakeApi) -> bool {
    api.sent()
        .iter()
        .any(|sent| sent.method == "PATCH" && sent.path.ends_with("/exposures/git/status"))
}

/// Waits until `so` holds. Says whether it did.
async fn until(so: impl Fn() -> bool) -> bool {
    let deadline = Instant::now() + Duration::from_secs(20);
    while !so() {
        if Instant::now() > deadline {
            return false;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    true
}

#[tokio::test]
async fn on_the_signal_the_pass_in_flight_finishes_then_the_caches_end() {
    let api = FakeApi::start().await;
    stored(&api, &exposure(&[HOST], &[]));
    api.put(
        Kind::Service,
        "git",
        "forgejo",
        to_value(service()).expect("the Service is JSON"),
    );
    // The status of the first pass is held back: the pass stays in flight.
    let held = api
        .hold(|sent| sent.method == "PATCH" && sent.path.ends_with("/exposures/git/status"))
        .await;
    let (stop, stopped) = tokio::sync::oneshot::channel::<()>();
    let controller = tokio::spawn(homie::controller::run_until(
        config(None),
        api.client(),
        async {
            let _ = stopped.await;
        },
    ));

    assert!(
        until(|| status_asked(&api)).await,
        "the first pass reached its status"
    );
    let open = api.watches_open();
    assert!(open >= 2, "the controller and a cache watch: {open} open");

    stop.send(())
        .expect("the controller is there to be stopped");
    let signalled = Instant::now();
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert!(
        !controller.is_finished(),
        "the pass in flight was cut short"
    );
    assert_eq!(api.watches_open(), open, "and the watches are still held");

    drop(held);
    let ended = tokio::time::timeout(Duration::from_secs(10), controller)
        .await
        .expect("the caches end with the signal: a watch never ends by itself")
        .expect("the task of the controller is not panicked");
    ended.expect("the controller ends well");
    assert!(
        signalled.elapsed() < Duration::from_secs(5),
        "it ended {} s after the signal",
        signalled.elapsed().as_secs_f64()
    );

    let exposure = api.get(Kind::Exposure, "git", "git").expect("held");
    assert!(
        exposure["status"]["conditions"].is_array(),
        "the pass in flight wrote its status: {exposure}"
    );
    assert!(
        until(|| api.watches_open() == 0).await,
        "every watch was let go"
    );
}
