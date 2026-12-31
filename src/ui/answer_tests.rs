use bytes::Bytes;
use http_body_util::BodyExt;
use hyper::http::HeaderMap;
use hyper::http::{Method, Request, StatusCode};
use kube::runtime::reflector::store::Writer;

use crate::api::Exposure;
use crate::config::Config;
use crate::controller::events::Ring;
use crate::ui::Site;
use crate::ui::answer::{self, Ask, POLICY};
use crate::ui::pages;

fn served(path: &str, settings: bool) -> Site {
    let config: Config = serde_saphyr::from_str(&format!(
        "clusterId: home-1\ninternalVip: 192.0.2.10\nroutes: {{ entryPoints: {{ internal: private, external: public }} }}\nui: {{ path: {path}, settings: {settings} }}\n"
    ))
    .expect("the configuration parses");
    let store = Writer::<Exposure>::new(()).as_reader();
    Site::new(config, store, Ring::default())
}

/// Asks, and reads the status, the headers and the body.
async fn sent(
    site: &Site,
    path: &str,
    headers: &[(&'static str, &str)],
) -> (StatusCode, HeaderMap, Bytes) {
    let mut request = Request::builder().uri(path);
    for (name, value) in headers {
        request = request.header(*name, *value);
    }
    let response = answer::answer(site, &request.body(()).expect("a request"));
    let status = response.status();
    let headers = response.headers().clone();
    let body = response.into_body().collect().await.expect("the body");
    (status, headers, body.to_bytes())
}

fn etag(headers: &HeaderMap) -> String {
    headers
        .get("etag")
        .and_then(|value| value.to_str().ok())
        .expect("a tag")
        .to_owned()
}

/// The headers of every answer: the policy, no referrer, no sniffing, no
/// frame, and nothing used without asking.
fn secured(headers: &HeaderMap) {
    let get = |name: &str| {
        headers
            .get(name)
            .and_then(|value| value.to_str().ok())
            .map(str::to_owned)
    };
    assert_eq!(get("content-security-policy").as_deref(), Some(POLICY));
    assert_eq!(get("referrer-policy").as_deref(), Some("no-referrer"));
    assert_eq!(get("x-content-type-options").as_deref(), Some("nosniff"));
    assert_eq!(get("x-frame-options").as_deref(), Some("DENY"));
    assert_eq!(get("cache-control").as_deref(), Some("no-cache"));
    assert!(
        headers
            .keys()
            .all(|name| !name.as_str().starts_with("access-control-")),
        "{headers:?}"
    );
}

#[test]
fn a_path_under_the_folder_asks_for_its_part() {
    use Ask::*;
    for (path, ask) in [
        ("/", Page),
        ("/app.js", Script),
        ("/app.css", Style),
        ("/api/v1/state", State),
        ("/api/v1/events", Events),
        ("/api/v1/config", Config),
        ("/ui", Nothing),
        ("/api", Nothing),
        ("/api/v1", Nothing),
        ("/api/v1/state/", Nothing),
        ("/app.js/", Nothing),
        ("/homie/", Nothing),
    ] {
        assert_eq!(answer::ask("/", path), ask, "{path} under /");
    }
    for (path, ask) in [
        ("/homie", Moved),
        ("/homie/", Page),
        ("/homie/app.js", Script),
        ("/homie/app.css", Style),
        ("/homie/api/v1/state", State),
        ("/homie/api/v1/events", Events),
        ("/homie/api/v1/config", Config),
        ("/", Nothing),
        ("/homies/", Nothing),
        ("/homie/x", Nothing),
        ("/homie/api/v1/config/x", Nothing),
    ] {
        assert_eq!(answer::ask("/homie/", path), ask, "{path} under /homie/");
    }
}

#[tokio::test]
async fn the_page_its_code_and_its_style_are_answered_as_they_are_built() {
    let site = served("/homie/", true);
    for (path, content_type, body) in [
        ("/homie/", "text/html; charset=utf-8", &site.page),
        (
            "/homie/app.js",
            "text/javascript; charset=utf-8",
            &site.script,
        ),
        ("/homie/app.css", "text/css; charset=utf-8", &site.style),
    ] {
        let (status, headers, bytes) = sent(&site, path, &[]).await;
        assert_eq!(status, StatusCode::OK, "{path}");
        assert_eq!(
            headers
                .get("content-type")
                .and_then(|value| value.to_str().ok()),
            Some(content_type)
        );
        assert_eq!(etag(&headers), body.etag, "{path}");
        assert_eq!(bytes.as_ref(), body.bytes.as_ref(), "{path}");
        secured(&headers);
    }
    assert_eq!(site.page.bytes.as_ref(), pages::INDEX);
    assert_eq!(site.script.bytes.as_ref(), pages::SCRIPT);
    assert_eq!(site.style.bytes.as_ref(), pages::STYLE);
}

#[tokio::test]
async fn the_api_answers_json_and_a_tag_the_client_holds_makes_a_304() {
    let site = served("/homie/", true);
    let json = |bytes: &Bytes| serde_json::from_slice::<serde_json::Value>(bytes).expect("JSON");

    let (status, headers, bytes) = sent(&site, "/homie/api/v1/state", &[]).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        headers
            .get("content-type")
            .and_then(|value| value.to_str().ok()),
        Some("application/json")
    );
    assert_eq!(
        json(&bytes),
        serde_json::json!({ "settings": true, "exposures": [] })
    );
    secured(&headers);
    let tag = etag(&headers);

    // A tag the client holds: nothing is sent again.
    let weak = format!("W/{tag}");
    let list = format!("\"other\", {tag}");
    for asked in [tag.as_str(), weak.as_str(), list.as_str(), "*"] {
        let (status, headers, bytes) =
            sent(&site, "/homie/api/v1/state", &[("if-none-match", asked)]).await;
        assert_eq!(status, StatusCode::NOT_MODIFIED, "{asked}");
        assert!(bytes.is_empty());
        assert!(headers.get("content-type").is_none());
        assert_eq!(etag(&headers), tag);
        secured(&headers);
    }
    // Another tag: the body again.
    let (status, _, bytes) = sent(
        &site,
        "/homie/api/v1/state",
        &[("if-none-match", "\"other\"")],
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert!(!bytes.is_empty());

    let (_, _, bytes) = sent(&site, "/homie/api/v1/events", &[]).await;
    assert_eq!(json(&bytes), serde_json::json!({ "events": [] }));

    // The configuration, when the section says its page is served.
    let (status, _, bytes) = sent(&site, "/homie/api/v1/config", &[]).await;
    assert_eq!(status, StatusCode::OK);
    let rows = json(&bytes)["config"].as_array().expect("rows").clone();
    assert!(
        rows.contains(&serde_json::json!(["clusterId", "home-1"])),
        "{rows:?}"
    );
    assert!(
        rows.contains(&serde_json::json!(["ui.path", "/homie/"])),
        "{rows:?}"
    );

    // A 404 when it does not; the state says so.
    let bare = served("/homie/", false);
    let (status, headers, _) = sent(&bare, "/homie/api/v1/config", &[]).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    secured(&headers);
    let (_, _, bytes) = sent(&bare, "/homie/api/v1/state", &[]).await;
    assert_eq!(json(&bytes)["settings"], false);
}

#[tokio::test]
async fn the_folder_without_its_slash_moves_and_the_rest_is_not_found() {
    let site = served("/homie/", false);
    let (status, headers, bytes) = sent(&site, "/homie", &[]).await;
    assert_eq!(status, StatusCode::MOVED_PERMANENTLY);
    assert_eq!(
        headers
            .get("location")
            .and_then(|value| value.to_str().ok()),
        Some("/homie/")
    );
    assert!(bytes.is_empty());
    secured(&headers);
    for path in ["/", "/homies/", "/homie/nope", "/homie/api/v1"] {
        let (status, headers, bytes) = sent(&site, path, &[]).await;
        assert_eq!(status, StatusCode::NOT_FOUND, "{path}");
        assert_eq!(bytes.as_ref(), b"not found\n");
        secured(&headers);
    }
}

#[tokio::test]
async fn only_get_and_head_are_answered_and_no_origin_is_allowed() {
    let site = served("/", true);
    for method in [
        Method::POST,
        Method::PUT,
        Method::DELETE,
        Method::OPTIONS,
        Method::PATCH,
    ] {
        let request = Request::builder()
            .method(method)
            .uri("/api/v1/state")
            .header("origin", "https://example.com")
            .body(())
            .expect("a request");
        let response = answer::answer(&site, &request);
        assert_eq!(response.status(), StatusCode::METHOD_NOT_ALLOWED);
        assert_eq!(
            response
                .headers()
                .get("allow")
                .and_then(|value| value.to_str().ok()),
            Some("GET, HEAD")
        );
        secured(response.headers());
    }
    // A request with an `Origin` is answered like any other, and says
    // nothing of CORS.
    let (status, headers, _) =
        sent(&site, "/api/v1/state", &[("origin", "https://example.com")]).await;
    assert_eq!(status, StatusCode::OK);
    secured(&headers);

    // `HEAD` is answered like `GET`.
    let request = Request::builder()
        .method(Method::HEAD)
        .uri("/")
        .body(())
        .expect("a request");
    assert_eq!(answer::answer(&site, &request).status(), StatusCode::OK);
}
