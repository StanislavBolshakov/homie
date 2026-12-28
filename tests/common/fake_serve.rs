//! How the API server that is not one answers a request ([`serve`]). The
//! handle a test holds is in [`super::fake_api`].

use std::sync::{Arc, Mutex};
use std::task::Poll;

use bytes::Bytes;
use futures::stream;
use http_body_util::BodyExt;
use http_body_util::combinators::BoxBody;
use http_body_util::{Full, StreamBody};
use hyper::body::Frame;
use hyper::body::Incoming;
use hyper::{Request, Response, StatusCode};
use serde_json::{Value, json};

use super::fake_api::{Held, Kind, Sent, World, lock};

/// What can go wrong in the server of a test.
type Problem = Box<dyn std::error::Error + Send + Sync>;
/// The answer of the server: a body that is there, or one that streams.
type Reply = Response<BoxBody<Bytes, Problem>>;

/// Takes one request, remembers it, and answers it. A held request waits
/// first: the answer comes after, so that the world may have changed while
/// it waited.
pub(crate) async fn serve(
    request: Request<Incoming>,
    world: Arc<Mutex<World>>,
) -> Result<Reply, Problem> {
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
    let held = {
        let mut world = lock(&world);
        world.sent.push(sent.clone());
        world.hold.as_ref().is_some_and(|hold: &Held| hold(&sent))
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

/// The collection a path names: everything of one kind, or one namespace of it.
enum Listing {
    All(Kind),
    Of(Kind, String),
}

fn collection(path: &str) -> Option<Listing> {
    let parts = path.trim_start_matches('/').split('/').collect::<Vec<_>>();
    let rest = match parts.first().copied()? {
        "api" => parts.get(2..)?,
        "apis" => parts.get(3..)?,
        _ => return None,
    };
    if rest.len() == 1 {
        return Kind::from_plural(rest[0]).map(Listing::All);
    }
    // A namespaced list, as `Api::list` in a namespace asks for it. The
    // query, a label selector say, is not looked at.
    (rest.len() == 3 && rest[0] == "namespaces")
        .then(|| Kind::from_plural(rest[2]).map(|kind| Listing::Of(kind, rest[1].to_owned())))
        .flatten()
}

/// The status a test refuses with: a write to a route, a patch of a status.
fn refusal(world: &World, kind: Kind, subresource: Option<&str>) -> Option<u16> {
    if subresource == Some("status") {
        world.refuse_status
    } else if kind.is_route() {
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
    if let Some(listing) = collection(&sent.path) {
        if sent.query.split('&').any(|pair| pair == "watch=true") {
            return watch(world);
        }
        return match listing {
            Listing::All(kind) => listed(world, kind, None),
            Listing::Of(kind, namespace) => listed(world, kind, Some(&namespace)),
        };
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
            if kind.is_route() && world.routes_vanish_on_delete {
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

/// Everything of one kind, everywhere or in one namespace, as a list the way
/// the API server writes one.
fn listed(world: &World, kind: Kind, namespace: Option<&str>) -> Reply {
    let items = world
        .objects
        .iter()
        .filter(|((of_kind, of_namespace, _), _)| {
            *of_kind == kind && namespace.is_none_or(|namespace| of_namespace == namespace)
        })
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
