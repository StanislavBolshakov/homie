//! How the controller comes to its end.
//!
//! Three streams are read until the process is told to stop: what the
//! controller did, and the two caches. The controller ends by itself when
//! the signal comes, after what it had in flight. A watch never ends by
//! itself: the caches are ended by the signal.

use std::future::Future;
use std::pin::pin;

use futures::stream::select;
use futures::{Stream, StreamExt};

/// What a stream says of a step: an error, to be said and nothing more.
type Step = Result<(), String>;

/// Reads the controller and the caches until both are over: the caches when
/// `stopped` says so, the controller when what it had in flight is done.
pub async fn until_the_end<C, W, S>(controller: C, caches: W, stopped: S)
where
    C: Stream<Item = Step>,
    W: Stream<Item = Step>,
    S: Future<Output = ()>,
{
    let mut controller = pin!(controller);
    let mut caches = pin!(caches.take_until(stopped));
    let mut steps = pin!(select(controller.as_mut(), caches.as_mut()));
    while let Some(step) = steps.next().await {
        if let Err(error) = step {
            tracing::error!(%error, "a watch or a reconciliation stream failed");
        }
    }
}
