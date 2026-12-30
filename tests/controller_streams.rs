//! The watches of the controller when the API server cannot be reached: a
//! stream that failed is asked again after a wait that doubles, from 800 ms
//! to 30 s, and never at once.
//!
//! The test runs against a port of the loopback that takes every connection
//! and closes it at once, and counts them.

mod common;

use std::net::{Ipv4Addr, SocketAddr};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use common::pass::config;
use tokio::net::TcpListener;

/// A port of the loopback that takes every connection and closes it at
/// once, and the count of the connections it took.
async fn closing_port() -> (SocketAddr, Arc<AtomicUsize>) {
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))
        .await
        .expect("a port for the server that closes");
    let address = listener.local_addr().expect("the address of the server");
    let taken = Arc::new(AtomicUsize::new(0));
    let counted = Arc::clone(&taken);
    tokio::spawn(async move {
        while let Ok((stream, _)) = listener.accept().await {
            counted.fetch_add(1, Ordering::SeqCst);
            drop(stream);
        }
    });
    (address, taken)
}

#[tokio::test]
async fn a_watch_that_fails_is_not_asked_again_at_once() {
    let (address, taken) = closing_port().await;
    let uri = format!("http://{address}")
        .parse()
        .expect("an address of the API server");
    let client = kube::Client::try_from(kube::Config::new(uri)).expect("the client");
    // 300 ms is less than the first wait, 800 ms: every watch is asked once.
    let controller = tokio::spawn(homie::controller::run_until(config(None), client, async {
        tokio::time::sleep(Duration::from_millis(300)).await;
    }));
    let ended = controller
        .await
        .expect("the task of the controller ended")
        .is_ok();
    assert!(ended, "the controller ended well");

    let asked = taken.load(Ordering::SeqCst);
    assert!(
        asked > 0,
        "nothing reached the port: the test proves nothing"
    );
    assert!(
        asked < 100,
        "the watches were asked {asked} times in 300 ms"
    );
}
