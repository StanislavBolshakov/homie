//! What the interface answers to a request. Pure: a function of the site and
//! of the request. Every answer carries the headers that say what the pages
//! may run and load, and that keep them to their reader; none carries one of
//! CORS.

use bytes::Bytes;
use http_body_util::Full;
use hyper::http::header::{ALLOW, CACHE_CONTROL, CONTENT_TYPE, ETAG, IF_NONE_MATCH, LOCATION};
use hyper::http::response::Builder;
use hyper::http::{HeaderMap, Method, Request, Response, StatusCode};

use crate::ui::Site;
use crate::ui::events;
use crate::ui::state::Body;

const HTML: &str = "text/html; charset=utf-8";
const SCRIPT: &str = "text/javascript; charset=utf-8";
const STYLE: &str = "text/css; charset=utf-8";
const JSON: &str = "application/json";
const TEXT: &str = "text/plain; charset=utf-8";

/// What the pages may run and load: from next to the page alone, and never
/// in the frame of another page.
pub const POLICY: &str = "default-src 'none'; script-src 'self'; style-src 'self'; img-src 'self' data:; connect-src 'self'; base-uri 'none'; form-action 'none'; frame-ancestors 'none'";

/// What a path asks for under the folder of the pages.
#[derive(Debug, PartialEq, Eq)]
pub enum Ask {
    /// The page.
    Page,
    /// The code of the pages.
    Script,
    /// The style of the pages.
    Style,
    /// `/api/v1/state`.
    State,
    /// `/api/v1/events`.
    Events,
    /// `/api/v1/config`.
    Config,
    /// The folder without its last slash.
    Moved,
    /// Nothing of the interface.
    Nothing,
}

/// What `path` asks for under `folder`, which ends with a slash.
pub fn ask(folder: &str, path: &str) -> Ask {
    let root = folder.trim_end_matches('/');
    let Some(rest) = path.strip_prefix(root) else {
        return Ask::Nothing;
    };
    match rest {
        "" => Ask::Moved,
        "/" => Ask::Page,
        "/app.js" => Ask::Script,
        "/app.css" => Ask::Style,
        "/api/v1/state" => Ask::State,
        "/api/v1/events" => Ask::Events,
        "/api/v1/config" => Ask::Config,
        _ => Ask::Nothing,
    }
}

/// The answer to a request. `GET` and `HEAD` alone: the rest is refused.
pub fn answer<B>(site: &Site, request: &Request<B>) -> Response<Full<Bytes>> {
    if !matches!(*request.method(), Method::GET | Method::HEAD) {
        return refused(
            StatusCode::METHOD_NOT_ALLOWED,
            "GET and HEAD alone\n",
            Some("GET, HEAD"),
        );
    }
    match ask(&site.folder, request.uri().path()) {
        Ask::Moved => secured(StatusCode::MOVED_PERMANENTLY)
            .header(LOCATION, site.folder.as_ref())
            .body(Full::new(Bytes::new()))
            .expect("a response of a status and headers"),
        Ask::Page => fresh(&site.page, HTML, request.headers()),
        Ask::Script => fresh(&site.script, SCRIPT, request.headers()),
        Ask::Style => fresh(&site.style, STYLE, request.headers()),
        Ask::State => fresh(
            &site.state.get(&site.config, &site.exposures),
            JSON,
            request.headers(),
        ),
        Ask::Events => fresh(
            &Body::json(&events::events(&site.events)),
            JSON,
            request.headers(),
        ),
        Ask::Config => match &site.settings {
            Some(body) => fresh(body, JSON, request.headers()),
            None => refused(StatusCode::NOT_FOUND, "not found\n", None),
        },
        Ask::Nothing => refused(StatusCode::NOT_FOUND, "not found\n", None),
    }
}

/// The body, or nothing at all when the client says it holds it.
fn fresh(body: &Body, content_type: &'static str, headers: &HeaderMap) -> Response<Full<Bytes>> {
    if holds(headers, &body.etag) {
        return secured(StatusCode::NOT_MODIFIED)
            .header(ETAG, &body.etag)
            .body(Full::new(Bytes::new()))
            .expect("a response of a status and headers");
    }
    secured(StatusCode::OK)
        .header(CONTENT_TYPE, content_type)
        .header(ETAG, &body.etag)
        .body(Full::new(body.bytes.clone()))
        .expect("a response of a status and a body")
}

/// Whether the client says it holds the body of this tag.
fn holds(headers: &HeaderMap, etag: &str) -> bool {
    headers
        .get_all(IF_NONE_MATCH)
        .iter()
        .filter_map(|value| value.to_str().ok())
        .flat_map(|asked| asked.split(','))
        .any(|asked| {
            let asked = asked.trim();
            asked == "*" || asked.trim_start_matches("W/") == etag
        })
}

/// An answer with a line of text and nothing else.
fn refused(
    status: StatusCode,
    text: &'static str,
    allow: Option<&'static str>,
) -> Response<Full<Bytes>> {
    let mut response = secured(status).header(CONTENT_TYPE, TEXT);
    if let Some(allow) = allow {
        response = response.header(ALLOW, allow);
    }
    response
        .body(Full::new(Bytes::from_static(text.as_bytes())))
        .expect("a response of a status and a text")
}

/// A response of a status, with the headers of every answer.
fn secured(status: StatusCode) -> Builder {
    Response::builder()
        .status(status)
        .header("content-security-policy", POLICY)
        .header("referrer-policy", "no-referrer")
        .header("x-content-type-options", "nosniff")
        .header("x-frame-options", "DENY")
        .header(CACHE_CONTROL, "no-cache")
}
