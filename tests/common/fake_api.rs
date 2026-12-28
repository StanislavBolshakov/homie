//! An API server that is not one: it answers what HOMIE sends, from memory.
//!
//! This one keeps five kinds of object, answers the requests HOMIE makes,
//! and records every request: a test can tell what was sent, and what was
//! not. It is no API server: no defaulting beyond the fields HOMIE reads, no
//! validation, one field manager.
//!
//! It lists what it holds, and its watches stay open and say nothing: enough
//! for the controller to start. A test can hold back the requests it names:
//! one that is held is answered when the guard is dropped. How a request is
//! answered is in [`super::fake_serve`].

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, PoisonError};

use serde_json::Value;
use tokio::net::TcpListener;
use tokio::sync::{Mutex as Gate, OwnedMutexGuard};
use tokio::task::JoinHandle;

use super::fake_serve::serve;

/// The requests a test holds back: those this says yes to.
pub(crate) type Held = Arc<dyn Fn(&Sent) -> bool + Send + Sync>;

/// A kind of object the server keeps.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Kind {
    /// The `Exposure` of HOMIE.
    Exposure,
    /// The `IngressRoute` of Traefik.
    Route,
    /// The `IngressRouteTCP` of Traefik.
    TcpRoute,
    /// The `Service` of Kubernetes.
    Service,
    /// The `EndpointSlice` of Kubernetes.
    EndpointSlice,
}

impl Kind {
    pub(crate) fn plural(self) -> &'static str {
        match self {
            Self::Exposure => "exposures",
            Self::Route => "ingressroutes",
            Self::TcpRoute => "ingressroutetcps",
            Self::Service => "services",
            Self::EndpointSlice => "endpointslices",
        }
    }

    pub(crate) fn from_plural(plural: &str) -> Option<Self> {
        [
            Self::Exposure,
            Self::Route,
            Self::TcpRoute,
            Self::Service,
            Self::EndpointSlice,
        ]
        .into_iter()
        .find(|kind| kind.plural() == plural)
    }

    /// A route of Traefik: an `IngressRoute` or an `IngressRouteTCP`.
    pub(crate) fn is_route(self) -> bool {
        matches!(self, Self::Route | Self::TcpRoute)
    }
}

/// A request as it arrived.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Sent {
    /// The method as sent: `GET`, `PATCH`, `POST`, `DELETE`.
    pub method: String,
    /// The path, without the query.
    pub path: String,
    /// The query, as sent.
    pub query: String,
    /// The `Content-Type`, as sent.
    pub content_type: String,
    /// The body, read as JSON. `Null` when there was none.
    pub body: Value,
}

/// What the server holds, and what it is told to do.
#[derive(Default)]
pub(crate) struct World {
    pub(crate) objects: BTreeMap<(Kind, String, String), Value>,
    pub(crate) sent: Vec<Sent>,
    /// Answer every write to a route with this status code.
    pub(crate) refuse_routes: Option<u16>,
    /// Answer every patch of a status subresource with this status code.
    pub(crate) refuse_status: Option<u16>,
    /// Answer every delete of a route with 404, whatever it holds.
    pub(crate) routes_vanish_on_delete: bool,
    pub(crate) version: u64,
    /// The requests to hold back, and what they wait for.
    pub(crate) hold: Option<Held>,
    pub(crate) gate: Arc<Gate<()>>,
    /// A count of the watches that are open: each one holds a reference.
    pub(crate) watches: Arc<()>,
}

/// The server, and what it holds.
pub struct FakeApi {
    client: kube::Client,
    world: Arc<Mutex<World>>,
    accept: JoinHandle<()>,
}

impl FakeApi {
    /// Starts the server on a port of the loopback address, and a client
    /// that talks to it.
    pub async fn start() -> Self {
        let listener = TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, 0))
            .await
            .expect("a port for the fake API server");
        let address = listener.local_addr().expect("the address of the server");
        let world = Arc::new(Mutex::new(World::default()));
        let served = Arc::clone(&world);
        let accept = tokio::spawn(async move {
            while let Ok((stream, _)) = listener.accept().await {
                let served = Arc::clone(&served);
                tokio::spawn(async move {
                    let service = hyper::service::service_fn(move |request| {
                        serve(request, Arc::clone(&served))
                    });
                    let _ = hyper::server::conn::http1::Builder::new()
                        .keep_alive(true)
                        .serve_connection(hyper_util::rt::TokioIo::new(stream), service)
                        .await;
                });
            }
        });
        let uri = format!("http://{address}")
            .parse()
            .expect("an address of the API server");
        let client = kube::Client::try_from(kube::Config::new(uri)).expect("the client");
        Self {
            client,
            world,
            accept,
        }
    }

    /// The client that talks to this server.
    pub fn client(&self) -> kube::Client {
        self.client.clone()
    }

    /// Puts an object there, as if it had always been.
    pub fn put(&self, kind: Kind, namespace: &str, name: &str, object: Value) {
        lock(&self.world)
            .objects
            .insert((kind, namespace.to_owned(), name.to_owned()), object);
    }

    /// An object as the server holds it.
    pub fn get(&self, kind: Kind, namespace: &str, name: &str) -> Option<Value> {
        lock(&self.world)
            .objects
            .get(&(kind, namespace.to_owned(), name.to_owned()))
            .cloned()
    }

    /// Takes an object away, as a delete by hand would.
    pub fn remove(&self, kind: Kind, namespace: &str, name: &str) {
        lock(&self.world)
            .objects
            .remove(&(kind, namespace.to_owned(), name.to_owned()));
    }

    /// Every request since the last [`Self::clear_sent`]. A request that is
    /// held back is among them from the moment it arrived.
    pub fn sent(&self) -> Vec<Sent> {
        lock(&self.world).sent.clone()
    }

    /// Every request but reads, for one kind of object.
    pub fn writes(&self, kind: Kind) -> Vec<Sent> {
        let plural = format!("/{}/", kind.plural());
        lock(&self.world)
            .sent
            .iter()
            .filter(|sent| sent.method != "GET" && sent.path.contains(&plural))
            .cloned()
            .collect()
    }

    /// Forgets the requests that came.
    pub fn clear_sent(&self) {
        lock(&self.world).sent.clear();
    }

    /// Makes every write to a route, of either kind, fail with `status`,
    /// until called again.
    pub fn refuse_routes(&self, status: Option<u16>) {
        lock(&self.world).refuse_routes = status;
    }

    /// Makes every patch of a status fail with `status`, until called again.
    pub fn refuse_status(&self, status: Option<u16>) {
        lock(&self.world).refuse_status = status;
    }

    /// Makes every delete of a route, of either kind, answer 404, until
    /// called again: the object went away between reading it and deleting it.
    pub fn routes_vanish_on_delete(&self, vanish: bool) {
        lock(&self.world).routes_vanish_on_delete = vanish;
    }

    /// Holds back every request `requests` says yes to, while the guard is
    /// kept.
    pub async fn hold(
        &self,
        requests: impl Fn(&Sent) -> bool + Send + Sync + 'static,
    ) -> OwnedMutexGuard<()> {
        lock(&self.world).hold = Some(Arc::new(requests));
        let gate = Arc::clone(&lock(&self.world).gate);
        gate.lock_owned().await
    }

    /// How many watches are open: started by the client and not let go.
    pub fn watches_open(&self) -> usize {
        Arc::strong_count(&lock(&self.world).watches) - 1
    }
}

impl Drop for FakeApi {
    fn drop(&mut self) {
        self.accept.abort();
    }
}

pub(crate) fn lock(world: &Mutex<World>) -> std::sync::MutexGuard<'_, World> {
    world.lock().unwrap_or_else(PoisonError::into_inner)
}
