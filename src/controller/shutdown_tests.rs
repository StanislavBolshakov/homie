//! `until_the_end`: the caches end with the signal, the controller after
//! what it had in flight, and nothing ends before the signal.

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use futures::stream;
use futures::stream::StreamExt;
use tokio::sync::oneshot;
use tokio::time::timeout;

use super::shutdown::until_the_end;

const STEP: Result<(), String> = Ok(());
const NEVER: Duration = Duration::from_secs(5);

/// A stream that says `steps` steps, one every `pace`, and counts them.
fn counting(
    steps: usize,
    pace: Duration,
    seen: Arc<AtomicUsize>,
) -> impl futures::Stream<Item = Result<(), String>> {
    stream::iter(0..steps).then(move |_| {
        let seen = Arc::clone(&seen);
        async move {
            tokio::time::sleep(pace).await;
            seen.fetch_add(1, Ordering::SeqCst);
            STEP
        }
    })
}

/// `stopped` after the delay.
fn signal_after(delay: Duration) -> impl Future<Output = ()> {
    let (tell, heard) = oneshot::channel::<()>();
    tokio::spawn(async move {
        tokio::time::sleep(delay).await;
        let _ = tell.send(());
    });
    async {
        let _ = heard.await;
    }
}

#[tokio::test]
async fn the_caches_end_with_the_signal_though_a_watch_never_ends() {
    let seen = Arc::new(AtomicUsize::new(0));
    let controller = counting(1, Duration::ZERO, Arc::clone(&seen));
    let caches = stream::pending::<Result<(), String>>();
    let start = Instant::now();

    timeout(
        NEVER,
        until_the_end(controller, caches, signal_after(Duration::from_millis(120))),
    )
    .await
    .expect("the caches end with the signal");

    assert_eq!(seen.load(Ordering::SeqCst), 1);
    assert!(
        start.elapsed() >= Duration::from_millis(110),
        "ended before the signal"
    );
}

#[tokio::test]
async fn the_controller_finishes_what_it_had_in_flight_after_the_signal() {
    let seen = Arc::new(AtomicUsize::new(0));
    let controller = counting(6, Duration::from_millis(30), Arc::clone(&seen));
    let caches = stream::pending::<Result<(), String>>();
    let start = Instant::now();

    timeout(
        NEVER,
        until_the_end(controller, caches, signal_after(Duration::from_millis(20))),
    )
    .await
    .expect("it ends once the controller is done");

    assert_eq!(seen.load(Ordering::SeqCst), 6, "a step in flight was cut");
    assert!(
        start.elapsed() >= Duration::from_millis(170),
        "ended before the last step"
    );
}

#[tokio::test]
async fn the_caches_are_read_until_the_signal() {
    // The controller goes on after the signal, as it does while what it had
    // in flight is not over: the caches are read until the signal, and no
    // step of them is lost.
    let seen = Arc::new(AtomicUsize::new(0));
    let controller = counting(5, Duration::from_millis(40), Arc::new(AtomicUsize::new(0)));
    let said = counting(3, Duration::from_millis(10), Arc::clone(&seen));
    let caches = said.chain(stream::pending::<Result<(), String>>());

    timeout(
        NEVER,
        until_the_end(controller, caches, signal_after(Duration::from_millis(150))),
    )
    .await
    .expect("the caches end with the signal");

    assert_eq!(
        seen.load(Ordering::SeqCst),
        3,
        "a step of the caches was lost"
    );
}

#[tokio::test]
async fn nothing_ends_before_the_signal() {
    let seen = Arc::new(AtomicUsize::new(0));
    let controller = counting(4, Duration::from_millis(40), Arc::clone(&seen));
    let caches = stream::pending::<Result<(), String>>();
    let start = Instant::now();

    timeout(
        NEVER,
        until_the_end(controller, caches, signal_after(Duration::from_millis(400))),
    )
    .await
    .expect("it ends");

    assert!(
        start.elapsed() >= Duration::from_millis(390),
        "ended before the signal"
    );
    assert_eq!(seen.load(Ordering::SeqCst), 4);
}
