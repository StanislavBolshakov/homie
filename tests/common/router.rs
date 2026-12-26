//! A stand-in for RouterOS: its REST API over TLS, with HTTP Basic
//! authentication, JSON of string values, and one menu, the static DNS
//! records. It does what the router does with a request. It is not a router:
//! a run against a real one is its own step.

use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use base64::Engine;
use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::net::TcpStream;
use tokio_rustls::TlsAcceptor;
use tokio_rustls::server::TlsStream;

use super::{accept_loop, issue, listen, response, server_config};

/// The user of the tests, and its password.
pub const USER: &str = "homie";
/// The password the stand-in accepts, until [`Router::change_password`].
pub const PASSWORD: &str = "a-password-of-the-test";

/// The menu of the static records, under `/rest`.
pub const MENU: &str = "/rest/ip/dns/static";
const JSON: &str = "Content-Type: application/json";

/// A certificate for `127.0.0.1`, signed by the CA `ca` of the fixture.
pub fn certificate(dir: &Path) -> (PathBuf, PathBuf) {
    issue(dir, "ca", "router", "IP:127.0.0.1")
}

/// What came in.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Request {
    /// `GET`, `PUT`, `PATCH` or `DELETE`.
    pub method: String,
    /// The path, with its query.
    pub target: String,
    /// The value of `Authorization`, when there is one.
    pub authorization: Option<String>,
    /// The value of `Content-Type`, when there is one.
    pub content_type: Option<String>,
    /// The body, as text.
    pub body: String,
}

#[derive(Default)]
struct State {
    /// The menu, as the router answers it.
    records: Vec<Value>,
    /// The next id: `*` and a hexadecimal number.
    next: u32,
    /// Everything that came in, in order.
    requests: Vec<Request>,
    /// What some requests are answered with, whatever they ask: the number
    /// of the request, counted from the first, with the status line and the
    /// body.
    failures: Vec<(usize, &'static str, String)>,
    /// The password the router accepts.
    password: &'static str,
    /// Read the requests and never answer.
    stall: bool,
}

/// The router. A test seeds it, reads it, and reads what came in.
#[derive(Clone)]
pub struct Router {
    address: SocketAddr,
    state: Arc<Mutex<State>>,
}

impl Router {
    /// Starts the router, with the certificate.
    pub async fn start(cert: &(PathBuf, PathBuf)) -> Self {
        let (listener, address) = listen().await;
        let config = server_config(cert);
        let state = Arc::new(Mutex::new(State {
            password: PASSWORD,
            next: 1,
            ..State::default()
        }));
        let shared = Arc::clone(&state);
        accept_loop(listener, move |stream| {
            serve(
                stream,
                TlsAcceptor::from(Arc::clone(&config)),
                Arc::clone(&shared),
            )
        })
        .await;
        Self { address, state }
    }

    /// Where the REST API is, as `mikrotik.url` wants it.
    pub fn url(&self) -> String {
        format!("https://{}", self.address)
    }

    /// A static record an administrator made, or homie did in the past: an
    /// `A` record for an IPv4 address, an `AAAA` record for an IPv6 one, as
    /// the router keeps them.
    pub fn seed(&self, name: &str, address: &str, comment: &str) {
        let mut state = self.state.lock().unwrap();
        let id = format!("*{:X}", state.next);
        state.next += 1;
        state.records.push(json!({
            ".id": id,
            "name": name,
            "type": if address.contains(':') { "AAAA" } else { "A" },
            "address": address,
            "ttl": "1d",
            "dynamic": "false",
            "disabled": "false",
            "comment": comment,
        }));
    }

    /// A record of the same name that another service made.
    pub fn seed_dynamic(&self, name: &str, address: &str) {
        self.seed(name, address, "");
        let mut state = self.state.lock().unwrap();
        let record = state.records.last_mut().expect("just seeded");
        record["dynamic"] = json!("true");
    }

    /// A static record of a kind of its own, as an administrator made it: a
    /// `CNAME` that takes the name, a `TXT`, whatever the menu serves.
    /// `disabled` is the `disabled` of the record.
    pub fn seed_record(
        &self,
        name: &str,
        kind: &str,
        address: Option<&str>,
        comment: &str,
        disabled: bool,
    ) {
        let mut state = self.state.lock().unwrap();
        let id = format!("*{:X}", state.next);
        state.next += 1;
        let mut record = json!({
            ".id": id,
            "name": name,
            "type": kind,
            "ttl": "1d",
            "dynamic": "false",
            "disabled": if disabled { "true" } else { "false" },
        });
        if let Some(address) = address {
            record["address"] = json!(address);
        }
        if !comment.is_empty() {
            record["comment"] = json!(comment);
        }
        state.records.push(record);
    }

    /// A static TXT record an administrator made at a name: a verification
    /// record for example. The router serves every type of the menu.
    pub fn seed_txt(&self, name: &str, text: &str) {
        let mut state = self.state.lock().unwrap();
        let id = format!("*{:X}", state.next);
        state.next += 1;
        state.records.push(json!({
            ".id": id,
            "name": name,
            "type": "TXT",
            "text": text,
            "ttl": "1d",
            "dynamic": "false",
            "disabled": "false",
        }));
    }

    /// An administrator enables the first static record of a name again.
    pub fn enable_first(&self, name: &str) {
        let mut state = self.state.lock().unwrap();
        if let Some(record) = state
            .records
            .iter_mut()
            .find(|record| record["name"] == name)
        {
            record["disabled"] = json!("false");
        }
    }

    /// The static records of a name: their address and their comment.
    pub fn records(&self, name: &str) -> Vec<(String, String)> {
        self.state
            .lock()
            .unwrap()
            .records
            .iter()
            .filter(|record| record["name"] == name && record["dynamic"] == "false")
            .map(|record| {
                (
                    record["address"].as_str().unwrap_or("").to_owned(),
                    record["comment"].as_str().unwrap_or("").to_owned(),
                )
            })
            .collect()
    }

    /// Every record of a name, the dynamic ones included.
    pub fn count(&self, name: &str) -> usize {
        self.state
            .lock()
            .unwrap()
            .records
            .iter()
            .filter(|record| record["name"] == name)
            .count()
    }

    /// How many records of a name are disabled.
    pub fn disabled(&self, name: &str) -> usize {
        self.state
            .lock()
            .unwrap()
            .records
            .iter()
            .filter(|record| record["name"] == name && record["disabled"] == "true")
            .count()
    }

    /// An administrator disables every record of a name.
    pub fn disable(&self, name: &str) {
        for record in self
            .state
            .lock()
            .unwrap()
            .records
            .iter_mut()
            .filter(|record| record["name"] == name)
        {
            record["disabled"] = json!("true");
        }
    }

    /// Answers the request number `nth` of those still to come with this,
    /// whatever it asks. `nth` counts from one. A request a failure has
    /// taken already is not taken again: when the request of `nth` has one,
    /// the next still to come is taken instead, so two calls with the same
    /// `nth` answer two requests in a row. The entry is removed when its
    /// request is served.
    pub fn fail(&self, nth: usize, status: &'static str, body: &str) {
        let mut state = self.state.lock().unwrap();
        let mut number = state.requests.len() + nth.saturating_sub(1);
        while state.failures.iter().any(|(due, _, _)| *due == number) {
            number += 1;
        }
        state.failures.push((number, status, body.to_owned()));
    }

    /// The password changes: the user of homie is not accepted any more.
    pub fn change_password(&self) {
        self.state.lock().unwrap().password = "changed-on-the-router";
    }

    /// Reads the requests and never answers.
    pub fn stall(&self) {
        self.state.lock().unwrap().stall = true;
    }

    /// Everything that came in, in order.
    pub fn requests(&self) -> Vec<Request> {
        self.state.lock().unwrap().requests.clone()
    }

    /// How many requests wrote: `PUT`, `PATCH` or `DELETE`.
    pub fn writes(&self) -> usize {
        self.state
            .lock()
            .unwrap()
            .requests
            .iter()
            .filter(|request| request.method != "GET")
            .count()
    }
}

/// One connection, as many requests as the client sends on it.
async fn serve(stream: TcpStream, acceptor: TlsAcceptor, state: Arc<Mutex<State>>) {
    let Ok(tls) = acceptor.accept(stream).await else {
        return;
    };
    let mut reader = BufReader::new(tls);
    while let Some(request) = read(&mut reader).await {
        let reply = {
            let mut state = state.lock().unwrap();
            state.requests.push(request.clone());
            answer(&mut state, &request)
        };
        let reply = match reply {
            Some(reply) => reply,
            None => {
                std::future::pending::<()>().await;
                return;
            }
        };
        if reader.get_mut().write_all(&reply).await.is_err() {
            return;
        }
    }
}

/// One request: its line, its headers, its body. `None` when the connection
/// is over or broken.
async fn read(reader: &mut BufReader<TlsStream<TcpStream>>) -> Option<Request> {
    let mut line = String::new();
    if reader.read_line(&mut line).await.ok()? == 0 {
        return None;
    }
    // The request line: `METHOD SP target SP HTTP/1.1`.
    let mut parts = line.trim_end().split(' ');
    let method = parts.next()?.to_owned();
    let target = parts.next()?.to_owned();
    if !parts.next()?.starts_with("HTTP/1.") {
        return None;
    }
    let mut length = 0usize;
    let (mut authorization, mut content_type) = (None, None);
    loop {
        let mut header = String::new();
        if reader.read_line(&mut header).await.ok()? == 0 {
            return None;
        }
        let header = header.trim_end();
        if header.is_empty() {
            break;
        }
        let (name, value) = header.split_once(':')?;
        let value = value.trim();
        match name.to_ascii_lowercase().as_str() {
            "content-length" => length = value.parse().ok()?,
            "authorization" => authorization = Some(value.to_owned()),
            "content-type" => content_type = Some(value.to_owned()),
            _ => {}
        }
    }
    let mut body = vec![0u8; length];
    reader.read_exact(&mut body).await.ok()?;
    Some(Request {
        method,
        target,
        authorization,
        content_type,
        body: String::from_utf8_lossy(&body).into_owned(),
    })
}

/// What the router answers. `None`: it holds the request.
fn answer(state: &mut State, request: &Request) -> Option<Vec<u8>> {
    use base64::engine::general_purpose::STANDARD;
    let number = state.requests.len().saturating_sub(1);
    if let Some(index) = state.failures.iter().position(|(due, _, _)| *due == number) {
        let (_, status, body) = state.failures.remove(index);
        return Some(response(status, &[JSON], &body));
    }
    let accepted = format!(
        "Basic {}",
        STANDARD.encode(format!("{}:{}", USER, state.password))
    );
    if request.authorization.as_deref() != Some(accepted.as_str()) {
        return Some(json_response(
            "401 Unauthorized",
            r#"{"error":401,"message":"Unauthorized"}"#,
        ));
    }
    if state.stall {
        return None;
    }
    let (path, query) = request
        .target
        .split_once('?')
        .unwrap_or((&request.target, ""));
    let Some(rest) = path.strip_prefix(MENU) else {
        return Some(failure(400, "no such command or directory"));
    };
    let id = rest.strip_prefix('/');
    match (request.method.as_str(), id) {
        ("GET", None) => {
            // As a real router does: a name in the query is compared as it
            // is written, and a record keeps the case its name was made in,
            // while the DNS of the router matches names without regard to
            // case.
            let wanted = query.strip_prefix("name=");
            let records = state
                .records
                .iter()
                .filter(|record| wanted.is_none_or(|name| record["name"] == name))
                .cloned()
                .collect::<Vec<_>>();
            Some(json_response("200 OK", &Value::Array(records).to_string()))
        }
        ("PUT", None) => {
            let Ok(mut record) = serde_json::from_str::<Value>(&request.body) else {
                return Some(failure(400, "Failed to parse json"));
            };
            let id = format!("*{:X}", state.next);
            state.next += 1;
            record[".id"] = json!(id);
            if record.get("dynamic").is_none() {
                record["dynamic"] = json!("false");
            }
            state.records.push(record.clone());
            let location = format!("Location: https://example.com{MENU}/{id}");
            Some(response(
                "201 Created",
                &[JSON, location.as_str()],
                &record.to_string(),
            ))
        }
        ("PATCH", Some(id)) => {
            let Ok(fields) = serde_json::from_str::<Value>(&request.body) else {
                return Some(failure(400, "Failed to parse json"));
            };
            let Some(record) = state.records.iter_mut().find(|record| record[".id"] == id) else {
                return Some(failure(404, ""));
            };
            for (key, value) in fields.as_object()? {
                record[key] = value.clone();
            }
            Some(json_response("200 OK", &record.to_string()))
        }
        ("DELETE", Some(id)) => {
            let Some(index) = state.records.iter().position(|record| record[".id"] == id) else {
                return Some(failure(404, ""));
            };
            state.records.remove(index);
            Some(response("204 No Content", &[], ""))
        }
        _ => Some(failure(400, "no such command")),
    }
}

fn json_response(status: &str, body: &str) -> Vec<u8> {
    response(status, &[JSON], body)
}

/// The error of the router: a JSON object with the reason in `detail`.
fn failure(status: u16, detail: &str) -> Vec<u8> {
    let (text, message) = match status {
        400 => ("Bad Request", "Bad Request"),
        404 => ("Not Found", "Not Found"),
        _ => ("Error", "Error"),
    };
    let mut body = json!({ "error": status, "message": message });
    if !detail.is_empty() {
        body["detail"] = json!(detail);
    }
    json_response(&format!("{status} {text}"), &body.to_string())
}
