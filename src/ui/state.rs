//! The bodies as they are answered, each with the tag a client sends back
//! to ask whether it changed, and the state of the Exposures built again at
//! most once a second.

use std::hash::{DefaultHasher, Hash, Hasher};
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use bytes::Bytes;
use kube::runtime::reflector::Store;
use serde::Serialize;

use crate::api::Exposure;
use crate::config::Config;
use crate::ui::view;

/// How long a built state is answered as it is.
const FRESH: Duration = Duration::from_secs(1);

/// A body with its tag: the quoted hash of its bytes.
#[derive(Debug, Clone)]
pub struct Body {
    pub bytes: Bytes,
    pub etag: String,
}

impl Body {
    /// A body of bytes that live as long as the binary.
    pub fn fixed(bytes: &'static [u8]) -> Self {
        Self::of(Bytes::from_static(bytes))
    }

    /// A body of a value as JSON.
    pub fn json(value: &impl Serialize) -> Self {
        Self::of(Bytes::from(
            serde_json::to_vec(value).expect("the value is plain data"),
        ))
    }

    fn of(bytes: Bytes) -> Self {
        let etag = tag(&bytes);
        Self { bytes, etag }
    }
}

/// The quoted hash of the bytes.
fn tag(bytes: &[u8]) -> String {
    let mut hasher = DefaultHasher::new();
    bytes.hash(&mut hasher);
    format!("\"{:016x}\"", hasher.finish())
}

/// The state of every Exposure as one body, built again at most once a
/// second: the store is read then, and not once per reader.
#[derive(Debug, Default)]
pub struct Snapshot(Mutex<Option<(Instant, Body)>>);

impl Snapshot {
    /// The body. One built less than a second ago is answered as it is.
    pub fn get(&self, config: &Config, exposures: &Store<Exposure>) -> Body {
        let mut held = lock(&self.0);
        if let Some((built, body)) = held.as_ref()
            && built.elapsed() < FRESH
        {
            return body.clone();
        }
        let body = Body::json(&view::state(config, &exposures.state()));
        *held = Some((Instant::now(), body.clone()));
        body
    }
}

fn lock<T>(held: &Mutex<T>) -> MutexGuard<'_, T> {
    held.lock().unwrap_or_else(PoisonError::into_inner)
}
