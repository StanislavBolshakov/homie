//! An API server that is not one: it answers what HOMIE sends, from memory.
//!
//! This one keeps three kinds of object, answers the requests HOMIE makes,
//! and records every request: a test can tell what was sent, and what was
//! not. It is no API server: no defaulting beyond the fields HOMIE reads, no
//! validation, one field manager.
//!
//! It lists what it holds, and its watches stay open and say nothing: enough
//! for the controller to start. A test can hold back the requests it names:
//! one that is held is answered when the guard is dropped.

use std::collections::BTreeMap;
use std::error::Error;
use std::sync::{Arc, Mutex, PoisonError};
use std::task::Poll;

use bytes::Bytes;
use futures::stream;
use http_body_util::BodyExt;
use http_body_util::combinators::BoxBody;
use http_body_util::{Full, StreamBody};
use hyper::body::Frame;
use hyper::body::Incoming;
use hyper::server::conn::http1;
use hyper::service::service_fn;
use hyper::{Request, Response, StatusCode};
use hyper_util::rt::TokioIo;
use serde_json::{Value, json};
use tokio::net::TcpListener;
use tokio::sync::{Mutex as Gate, OwnedMutexGuard};
use tokio::task::JoinHandle;

/// The requests a test holds back: those this says yes to.
type Held = Arc<dyn Fn(&Sent) -> bool + Send + Sync>;

/// A kind of object the server keeps.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Kind {
    /// The `Exposure` of HOMIE.
    Exposure,
    /// The `IngressRoute` of Traefik.
    Route,
    /// The `Service` of Kubernetes.
    Service,
}

impl Kind {
    fn plural(self) -> &'static str {
        match self {
            Self::Exposure => "exposures",
            Self::Route => "ingressroutes",
            Self::Service => "services",
        }
    }

    fn from_plural(plural: &str) -> Option<Self> {
        [Self::Exposure, Self::Route, Self::Service]
            .into_iter()
            .find(|kind| kind.plural() == plural)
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
struct World {
    objects: BTreeMap<(Kind, String, String), Value>,
    sent: Vec<Sent>,
    /// Answer every write to a route with this status code.
    refuse_routes: Option<u16>,
    /// Answer every patch of a status subresource with this status code.
    refuse_status: Option<u16>,
    /// Answer every delete of a route with 404, whatever it holds.
    routes_vanish_on_delete: bool,
    version: u64,
    /// The requests to hold back, and what they wait for.
    hold: Option<Held>,
    gate: Arc<Gate<()>>,
    /// A count of the watches that are open: each one holds a reference.
    watches: Arc<()>,
}

/// What can go wrong in the server of a test.
type Problem = Box<dyn Error + Send + Sync>;
/// The answer of the server: a body that is there, or one that streams.
type Reply = Response<BoxBody<Bytes, Problem>>;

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
                    let service = service_fn(move |request| serve(request, Arc::clone(&served)));
                    let _ = http1::Builder::new()
                        .keep_alive(true)
                        .serve_connection(TokioIo::new(stream), service)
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

    /// Makes every write to a route fail with `status`, until called again.
    pub fn refuse_routes(&self, status: Option<u16>) {
        lock(&self.world).refuse_routes = status;
    }

    /// Makes every patch of a status fail with `status`, until called again.
    pub fn refuse_status(&self, status: Option<u16>) {
        lock(&self.world).refuse_status = status;
    }

    /// Makes every delete of a route answer 404, until called again: the
    /// object went away between reading it and deleting it.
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

async fn serve(request: Request<Incoming>, world: Arc<Mutex<World>>) -> Result<Reply, Problem> {
    let (parts, body) = request.into_parts();
    let bytes = body.collect().await?.to_bytes();
    let sent = Sent {
        method: parts.method.as_str().to_owned(),
        path: parts.uri.path().to_owned(),
        query: parts.uri.query().unwrap_or_default().to_owned(),
        content_type: parts
            .headers
            .get("content-type")
            .and_then(|value| value.to_str().ok())
            .unwrap_or_default()
            .to_owned(),
        body: serde_json::from_slice(&bytes).unwrap_or(Value::Null),
    };
    // A held request waits here; the answer comes after, so that the world
    // may have changed while it waited.
    let held = {
        let mut world = lock(&world);
        world.sent.push(sent.clone());
        world.hold.as_ref().is_some_and(|hold| hold(&sent))
    };
    if held {
        let gate = Arc::clone(&lock(&world).gate);
        drop(gate.lock_owned().await);
    }
    Ok({
        let mut world = lock(&world);
        answer(&mut world, &sent)
    })
}

/// The path, read: `namespaces/<namespace>/<plural>/<name>[/status]`.
struct Target {
    namespace: String,
    plural: String,
    name: String,
    subresource: Option<String>,
}

fn target(path: &str) -> Option<Target> {
    let parts = path.trim_start_matches('/').split('/').collect::<Vec<_>>();
    let rest = match parts.first().copied()? {
        "api" => parts.get(2..)?,
        "apis" => parts.get(3..)?,
        _ => return None,
    };
    if rest.len() < 4 || rest[0] != "namespaces" {
        return None;
    }
    Some(Target {
        namespace: rest[1].to_owned(),
        plural: rest[2].to_owned(),
        name: rest[3].to_owned(),
        subresource: rest.get(4).map(|part| (*part).to_owned()),
    })
}

/// The kind of a path that names a collection and nothing below it.
fn collection(path: &str) -> Option<Kind> {
    let parts = path.trim_start_matches('/').split('/').collect::<Vec<_>>();
    let rest = match parts.first().copied()? {
        "api" => parts.get(2..)?,
        "apis" => parts.get(3..)?,
        _ => return None,
    };
    (rest.len() == 1)
        .then(|| rest[0])
        .and_then(Kind::from_plural)
}

/// The status a test refuses with: a write to a route, a patch of a status.
fn refusal(world: &World, kind: Kind, subresource: Option<&str>) -> Option<u16> {
    if subresource == Some("status") {
        world.refuse_status
    } else if kind == Kind::Route {
        world.refuse_routes
    } else {
        None
    }
}

fn answer(world: &mut World, sent: &Sent) -> Reply {
    if sent.method == "POST" {
        // An event: said created, and not stored.
        return created(&sent.body);
    }
    if let Some(kind) = collection(&sent.path) {
        if sent.query.split('&').any(|pair| pair == "watch=true") {
            return watch(world);
        }
        return listed(world, kind);
    }
    let Some(target) = target(&sent.path) else {
        return failure(StatusCode::NOT_FOUND, "no such resource");
    };
    let Some(kind) = Kind::from_plural(&target.plural) else {
        return failure(StatusCode::NOT_FOUND, "no such resource");
    };
    let key = (kind, target.namespace.clone(), target.name.clone());
    match sent.method.as_str() {
        "GET" => match world.objects.get(&key) {
            Some(object) => ok(object),
            None => failure(StatusCode::NOT_FOUND, "not found"),
        },
        "DELETE" => {
            if let Some(code) = refusal(world, kind, target.subresource.as_deref()) {
                return failure(
                    StatusCode::from_u16(code).unwrap_or(StatusCode::INTERNAL_SERVER_ERROR),
                    "refused by the test",
                );
            }
            if kind == Kind::Route && world.routes_vanish_on_delete {
                return failure(StatusCode::NOT_FOUND, "not found");
            }
            match world.objects.remove(&key) {
                Some(object) => ok(&object),
                None => failure(StatusCode::NOT_FOUND, "not found"),
            }
        }
        "PATCH" => {
            if let Some(code) = refusal(world, kind, target.subresource.as_deref()) {
                return failure(
                    StatusCode::from_u16(code).unwrap_or(StatusCode::INTERNAL_SERVER_ERROR),
                    "refused by the test",
                );
            }
            world.version += 1;
            let version = world.version;
            let apply = sent.content_type.starts_with("application/apply-patch");
            // An apply creates the object; a merge patch needs it there, as
            // the API server does: on a missing object it answers 404.
            if !apply && !world.objects.contains_key(&key) {
                return failure(StatusCode::NOT_FOUND, "not found");
            }
            let object = world.objects.entry(key).or_insert(Value::Null);
            if apply {
                // Server-side apply, forced: what the one manager sends is
                // what the object is, plus what the server adds.
                *object = sent.body.clone();
                server_fields(version, object);
            } else {
                merge(object, &sent.body);
                bump(version, object);
            }
            ok(object)
        }
        _ => failure(
            StatusCode::METHOD_NOT_ALLOWED,
            "the test server does not do that",
        ),
    }
}

/// Everything of one kind, as a list the way the API server writes one.
fn listed(world: &World, kind: Kind) -> Reply {
    let items = world
        .objects
        .iter()
        .filter(|((of_kind, _, _), _)| *of_kind == kind)
        .map(|(_, object)| object.clone())
        .collect::<Vec<_>>();
    ok(&json!({
        "apiVersion": "v1",
        "kind": "List",
        "metadata": { "resourceVersion": world.version.to_string() },
        "items": items,
    }))
}

/// A watch that stays open and says nothing, until the client lets it go.
fn watch(world: &World) -> Reply {
    let open = Arc::clone(&world.watches);
    let nothing = stream::poll_fn(
        move |_| -> Poll<Option<Result<Frame<Bytes>, std::convert::Infallible>>> {
            let _ = &open;
            Poll::Pending
        },
    );
    let body = StreamBody::new(nothing).map_err(Into::into).boxed();
    Response::builder()
        .status(StatusCode::OK)
        .header("content-type", "application/json")
        .body(body)
        .expect("a response")
}

/// What the API server adds to an object it stores.
fn server_fields(version: u64, object: &mut Value) {
    if !object["metadata"].is_object() {
        object["metadata"] = json!({});
    }
    let metadata = &mut object["metadata"];
    if metadata["uid"].is_null() {
        let name = metadata["name"].as_str().unwrap_or("object");
        metadata["uid"] = json!(format!("{name}-uid"));
    }
    if metadata["creationTimestamp"].is_null() {
        metadata["creationTimestamp"] = json!("2026-01-01T00:00:00Z");
    }
    if metadata["generation"].is_null() {
        metadata["generation"] = json!(1);
    }
    metadata["managedFields"] =
        json!([{ "manager": "homie", "operation": "Apply", "fieldsType": "FieldsV1" }]);
    bump(version, object);
}

fn bump(version: u64, object: &mut Value) {
    object["metadata"]["resourceVersion"] = json!(version.to_string());
}

/// A JSON merge patch, as RFC 7386 says: `null` removes, objects merge, the
/// rest replaces.
fn merge(target: &mut Value, patch: &Value) {
    match patch {
        Value::Object(fields) => {
            if !target.is_object() {
                *target = json!({});
            }
            let map = target.as_object_mut().expect("an object, as just made");
            for (key, value) in fields {
                if value.is_null() {
                    map.remove(key);
                } else {
                    merge(map.entry(key.clone()).or_insert(Value::Null), value);
                }
            }
        }
        other => *target = other.clone(),
    }
}

fn ok(object: &Value) -> Reply {
    json(StatusCode::OK, object)
}

fn created(object: &Value) -> Reply {
    json(StatusCode::CREATED, object)
}

/// The object, as the answer of the given status.
fn json(code: StatusCode, object: &Value) -> Reply {
    let body = Bytes::from(serde_json::to_vec(object).expect("the object is JSON"));
    Response::builder()
        .status(code)
        .header("content-type", "application/json")
        .body(Full::new(body).map_err(Into::into).boxed())
        .expect("a response")
}

fn failure(code: StatusCode, message: &str) -> Reply {
    let status = json!({
        "apiVersion": "v1",
        "kind": "Status",
        "metadata": {},
        "status": "Failure",
        "message": message,
        "code": code.as_u16(),
    });
    let body = Bytes::from(serde_json::to_vec(&status).expect("the status is JSON"));
    Response::builder()
        .status(code)
        .header("content-type", "application/json")
        .body(Full::new(body).map_err(Into::into).boxed())
        .expect("a response")
}

fn lock(world: &Mutex<World>) -> std::sync::MutexGuard<'_, World> {
    world.lock().unwrap_or_else(PoisonError::into_inner)
}
