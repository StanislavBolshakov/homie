//! The watches of the controller against the API server: one is kept open per
//! kind it watches, the Exposures, the HTTPS routes and the TCP routes, and
//! none more for the triggers; every one is let go when the controller ends.

mod common;

use std::time::{Duration, Instant};

use common::fake_api::FakeApi;
use common::pass::config;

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
async fn one_watch_is_kept_open_per_kind_the_controller_watches() {
    let api = FakeApi::start().await;
    let (stop, stopped) = tokio::sync::oneshot::channel::<()>();
    let controller = tokio::spawn(homie::controller::run_until(
        config(None),
        api.client(),
        async {
            let _ = stopped.await;
        },
    ));

    // Three watches: no more come once the three are open.
    assert!(
        until(|| api.watches_open() >= 3).await,
        "{} watches open",
        api.watches_open()
    );
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert_eq!(api.watches_open(), 3, "a watch per kind, and no more");

    stop.send(())
        .expect("the controller is there to be stopped");
    let ended = tokio::time::timeout(Duration::from_secs(10), controller)
        .await
        .expect("the controller ends with the signal")
        .expect("the task of the controller is not panicked");
    assert!(ended.is_ok(), "the controller ends well");
    assert!(
        until(|| api.watches_open() == 0).await,
        "every watch was let go"
    );
}
