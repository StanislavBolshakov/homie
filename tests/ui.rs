//! The web interface over a wire: the pages of the binary, the API under the
//! folder of the configuration, the tag that makes a 304, `HEAD`, the
//! refusal of every other method, and the headers of every answer.

mod common;

use std::net::{Ipv4Addr, SocketAddr};
use std::time::Duration;

use bytes::Bytes;
use common::fake_api::FakeApi;
use common::pass::{config, exposure};
use http_body_util::{BodyExt, Full};
use hyper::Request;
use hyper::http::HeaderMap;
use hyper::http::{Method, StatusCode};
use hyper_util::rt::TokioIo;
use kube::Resource;
use kube::runtime::reflector::store::Writer;
use kube::runtime::watcher::Event;
use tokio::net::{TcpListener, TcpStream};

use homie::api::Exposure;
use homie::api::conditions::{self, PartState, Parts, reason};
use homie::config::UiConfig;
use homie::controller::events::{Emitter, PUBLISHED};
use homie::ui::{self, Site};

/// A listener of the loopback, and where it listens.
async fn listener() -> (TcpListener, SocketAddr) {
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))
        .await
        .expect("a port for the interface");
    let address = listener.local_addr().expect("the address");
    (listener, address)
}

/// Asks over the wire, and reads the status, the headers and the body.
async fn ask(
    address: SocketAddr,
    method: Method,
    path: &str,
    headers: &[(&str, &str)],
) -> (StatusCode, HeaderMap, Bytes) {
    let stream = TcpStream::connect(address).await.expect("the interface");
    let (mut sender, connection) = hyper::client::conn::http1::handshake(TokioIo::new(stream))
        .await
        .expect("a connection");
    tokio::spawn(connection);
    let mut request = Request::builder().method(method).uri(path);
    for (name, value) in headers {
        request = request.header(*name, *value);
    }
    let response = sender
        .send_request(request.body(Full::new(Bytes::new())).expect("a request"))
        .await
        .expect("an answer");
    let status = response.status();
    let headers = response.headers().clone();
    let body = response
        .into_body()
        .collect()
        .await
        .expect("the body")
        .to_bytes();
    (status, headers, body)
}

async fn get(address: SocketAddr, path: &str) -> (StatusCode, HeaderMap, Bytes) {
    ask(address, Method::GET, path, &[]).await
}

fn header<'a>(headers: &'a HeaderMap, name: &str) -> Option<&'a str> {
    headers.get(name).and_then(|value| value.to_str().ok())
}

/// The headers of every answer, as the interface sends them.
fn secured(headers: &HeaderMap) {
    assert_eq!(
        header(headers, "content-security-policy"),
        Some(ui::answer::POLICY)
    );
    assert_eq!(header(headers, "referrer-policy"), Some("no-referrer"));
    assert_eq!(header(headers, "x-content-type-options"), Some("nosniff"));
    assert_eq!(header(headers, "x-frame-options"), Some("DENY"));
    assert_eq!(header(headers, "cache-control"), Some("no-cache"));
    assert!(
        headers
            .keys()
            .all(|name| !name.as_str().starts_with("access-control-")),
        "{headers:?}"
    );
}

fn json(bytes: &Bytes) -> serde_json::Value {
    serde_json::from_slice(bytes).expect("JSON")
}

#[tokio::test]
async fn the_controller_serves_the_interface_on_the_listener_it_is_given() {
    let api = FakeApi::start().await;
    let (listener, address) = listener().await;
    let mut config = config(None);
    config.ui = Some(UiConfig {
        path: "/homie/".to_owned(),
        settings: true,
        ..UiConfig::default()
    });
    let controller = tokio::spawn(homie::controller::run_with(
        config,
        api.client(),
        Some(listener),
        async {
            tokio::time::sleep(Duration::from_millis(500)).await;
        },
    ));

    // The page, with its code and its style next to it.
    let (status, headers, body) = get(address, "/homie/").await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        header(&headers, "content-type"),
        Some("text/html; charset=utf-8")
    );
    assert_eq!(body.as_ref(), include_bytes!("../ui/dist/index.html"));
    let tag = header(&headers, "etag").expect("a tag").to_owned();
    secured(&headers);
    for (path, content_type) in [
        ("/homie/app.js", "text/javascript; charset=utf-8"),
        ("/homie/app.css", "text/css; charset=utf-8"),
    ] {
        let (status, headers, body) = get(address, path).await;
        assert_eq!(status, StatusCode::OK, "{path}");
        assert_eq!(header(&headers, "content-type"), Some(content_type));
        assert!(!body.is_empty(), "{path}");
        secured(&headers);
    }

    // The API.
    let (status, headers, body) = get(address, "/homie/api/v1/state").await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(header(&headers, "content-type"), Some("application/json"));
    assert_eq!(json(&body)["settings"], true);
    assert!(json(&body)["exposures"].is_array());
    secured(&headers);
    let (status, _, body) = get(address, "/homie/api/v1/events").await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(json(&body)["events"], serde_json::json!([]));
    let (status, _, body) = get(address, "/homie/api/v1/config").await;
    assert_eq!(status, StatusCode::OK);
    let rows = json(&body)["config"].as_array().expect("rows").clone();
    assert!(
        rows.contains(&serde_json::json!(["ui.path", "/homie/"])),
        "{rows:?}"
    );

    // The tag the client holds: 304, and no body.
    let (status, headers, body) = ask(
        address,
        Method::GET,
        "/homie/",
        &[("if-none-match", tag.as_str())],
    )
    .await;
    assert_eq!(status, StatusCode::NOT_MODIFIED);
    assert!(body.is_empty());
    assert_eq!(header(&headers, "etag"), Some(tag.as_str()));
    secured(&headers);

    // `HEAD`: the headers of `GET`, and no body.
    let (status, headers, body) = ask(address, Method::HEAD, "/homie/", &[]).await;
    assert_eq!(status, StatusCode::OK);
    assert!(body.is_empty());
    assert_eq!(header(&headers, "etag"), Some(tag.as_str()));
    secured(&headers);

    // The rest is refused, and nothing of CORS is ever said.
    let (status, headers, body) = ask(
        address,
        Method::POST,
        "/homie/api/v1/state",
        &[("origin", "https://example.com")],
    )
    .await;
    assert_eq!(status, StatusCode::METHOD_NOT_ALLOWED);
    assert_eq!(header(&headers, "allow"), Some("GET, HEAD"));
    assert_eq!(body.as_ref(), b"GET and HEAD alone\n");
    secured(&headers);

    // The folder without its slash moves to the folder; nothing else is.
    let (status, headers, _) = get(address, "/homie").await;
    assert_eq!(status, StatusCode::MOVED_PERMANENTLY);
    assert_eq!(header(&headers, "location"), Some("/homie/"));
    let (status, _, _) = get(address, "/").await;
    assert_eq!(status, StatusCode::NOT_FOUND);

    assert!(
        controller
            .await
            .expect("the task of the controller ended")
            .is_ok()
    );
}

#[tokio::test]
async fn the_state_and_the_events_carry_what_the_controller_knows() {
    let mut writer = Writer::<Exposure>::new(());
    let mut git = exposure(&["git.example.com"], &[]);
    let mut parts = Parts::nothing_requested();
    parts.internal_route = PartState::ready(reason::SERVED, "the route answers");
    parts.coredns = PartState::failed(reason::FAILED, "no answer within the timeout");
    git.status = Some(conditions::status(
        1,
        &parts,
        Vec::new(),
        Vec::new(),
        None,
        homie::controller::status::now(),
    ));
    writer.apply_watcher_event(&Event::Apply(git.clone()));
    let mut listed = exposure(&["other.example.com"], &[]);
    listed.meta_mut().name = Some("other".to_owned());
    writer.apply_watcher_event(&Event::Apply(listed));

    // An event, through the emitter: its server is not there.
    let emitter = Emitter::new(
        kube::Client::try_from(kube::Config::new(
            "http://127.0.0.1:9".parse().expect("an address"),
        ))
        .expect("a client"),
        None,
        true,
    );
    emitter
        .normal(&git, PUBLISHED, "every requested part is ready")
        .await;

    let mut config = config(None);
    config.ui = Some(UiConfig::default());
    let site = Site::new(config, writer.as_reader(), emitter.ring());
    let (listener, address) = listener().await;
    ui::start(site, listener);

    let (status, headers, body) = get(address, "/api/v1/state").await;
    assert_eq!(status, StatusCode::OK);
    secured(&headers);
    let state = json(&body);
    assert_eq!(state["settings"], false);
    let exposures = state["exposures"].as_array().expect("the Exposures");
    assert_eq!(exposures.len(), 2);
    let git = &exposures[0];
    assert_eq!(git["name"], "git");
    assert_eq!(git["namespace"], "git");
    assert_eq!(git["generation"], 1);
    assert_eq!(git["observed"], 1);
    assert_eq!(
        git["target"],
        serde_json::json!({ "service": "forgejo", "port": 3000 })
    );
    assert_eq!(git["spec"]["serviceRef"]["port"], 3000);
    let routes = git["routes"].as_array().expect("the routes");
    assert_eq!(routes.len(), 1);
    assert_eq!(routes[0]["protocol"], "HTTPS");
    assert_eq!(routes[0]["port"], 443);
    assert_eq!(routes[0]["state"], "ready");
    assert_eq!(routes[0]["scopes"], serde_json::json!(["internal"]));
    assert_eq!(routes[0]["entryPoints"], serde_json::json!(["private"]));
    let conditions = git["conditions"].as_array().expect("the conditions");
    assert_eq!(conditions.len(), 7);
    assert_eq!(conditions[0]["type"], "InternalRouteReady");
    assert_eq!(conditions[0]["status"], "True");
    assert_eq!(conditions[6]["type"], "Degraded");
    assert_eq!(conditions[6]["status"], "True");
    assert!(
        conditions[0]["since"]
            .as_str()
            .is_some_and(|since| since.ends_with('Z'))
    );

    // The states are the binary's: of the Exposure and of each condition.
    assert_eq!(git["state"], "degraded");
    assert_eq!(conditions[0]["state"], "ready");
    assert_eq!(conditions[6]["state"], "degraded");
    let coredns = conditions
        .iter()
        .find(|condition| condition["type"] == "CoreDNSReady")
        .expect("the condition of CoreDNS");
    assert_eq!(coredns["state"], "degraded");
    // An Exposure with no status yet is not known.
    assert_eq!(exposures[1]["state"], "unknown");
    assert_eq!(exposures[1]["routes"][0]["state"], "unknown");

    let (status, headers, body) = get(address, "/api/v1/events").await;
    assert_eq!(status, StatusCode::OK);
    secured(&headers);
    let events_tag = header(&headers, "etag")
        .expect("the tag of the events")
        .to_owned();
    let listed = json(&body);
    let events = listed["events"].as_array().expect("the events");
    assert_eq!(events.len(), 1);
    assert_eq!(events[0]["reason"], PUBLISHED);
    assert_eq!(events[0]["type"], "Normal");
    assert_eq!(events[0]["object"], "git/git");

    // One body while no event is written: the same tag, and a 304 for it.
    let (status, _, _) = get(address, "/api/v1/events").await;
    assert_eq!(status, StatusCode::OK);
    let (status, headers, body) = ask(
        address,
        Method::GET,
        "/api/v1/events",
        &[("if-none-match", events_tag.as_str())],
    )
    .await;
    assert_eq!(status, StatusCode::NOT_MODIFIED);
    assert!(body.is_empty());
    assert_eq!(header(&headers, "etag"), Some(events_tag.as_str()));

    // The page of the configuration is not served: a 404.
    let (status, _, _) = get(address, "/api/v1/config").await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}
