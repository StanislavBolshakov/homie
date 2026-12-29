//! The HTTP of the REST API: JSON over one keep-alive connection, and what
//! every answer means for the next pass.
//!
//! The router answers `404` when no record has an id: for a `PATCH` or a
//! `DELETE`, the record went away since it was read. Its error bodies are
//! JSON objects with the reason in `detail`.

use reqwest::header::{CONTENT_TYPE, HeaderValue};
use reqwest::{Client, RequestBuilder, StatusCode, Url};
use serde_json::Value;

use crate::api::conditions::reason;
use crate::providers::ProviderError;
use crate::readiness::tls::TlsFailure;

use super::record;

/// The longest piece of an answer that goes into a message.
const SHOWN: usize = 200;

/// The client of the provider. It carries the credentials of the router in
/// its headers: no `Debug`.
pub struct Rest {
    client: Client,
    menu: Url,
}

/// An answer of the router.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Reply {
    /// The status.
    pub status: StatusCode,
    /// The body, as text.
    pub body: String,
}

/// What an answer says.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Judged {
    /// Success.
    Done,
    /// No record has this id: it went away since it was read.
    Gone,
    /// The next pass may succeed: a 5xx, or a request that waited too long
    /// behind another of the same user.
    Retryable(String),
    /// `401`: the user was not accepted. Nothing to retry.
    AuthenticationFailed(String),
    /// The group of the user lacks a policy, or the REST API is off.
    PermissionDenied(String),
    /// The router refused the request.
    Refused(String),
}

impl Judged {
    /// The failure, unless the answer is [`Done`](Self::Done) or
    /// [`Gone`](Self::Gone).
    pub fn failure(self) -> Option<ProviderError> {
        match self {
            Self::Done | Self::Gone => None,
            Self::Retryable(why) => Some(ProviderError::Retryable(format!("MikroTik: {why}"))),
            Self::AuthenticationFailed(detail) => Some(ProviderError::permanent(
                reason::AUTHENTICATION_FAILED,
                format!(
                    "the router refused the user of homie: a wrong name or password, a group without `rest-api`, or an address the user may not come from ({detail})"
                ),
            )),
            Self::PermissionDenied(detail) => Some(ProviderError::permanent(
                reason::PERMISSION_DENIED,
                format!(
                    "the group of the user lacks a policy, `api` or `write`, or the REST API is off for HTTPS ({detail})"
                ),
            )),
            Self::Refused(detail) => Some(ProviderError::permanent(
                "Failed",
                format!("the router refused the request: {detail}"),
            )),
        }
    }
}

/// Reads the status, and the body where the status alone does not say
/// enough. Two answers of the router are not what they look like: a `5xx`
/// whose `detail` says `not allowed` or `not enough permissions`, in
/// `std failure: not allowed (9)` for instance, is a missing policy, and a
/// `400` with `Session closed` is a request that waited behind another of
/// the same user.
pub fn judge(reply: &Reply) -> Judged {
    let status = reply.status.as_u16();
    let detail = detail(&reply.body);
    let detail = if detail.is_empty() {
        "no reason in the answer".to_owned()
    } else {
        detail
    };
    match status {
        200..=299 => Judged::Done,
        401 => Judged::AuthenticationFailed(detail),
        403 => Judged::PermissionDenied(format!("403: {detail}")),
        404 => Judged::Gone,
        400 if detail.contains("Session closed") => Judged::Retryable(
            "the router closed the session: the request ran for a minute or waited behind another"
                .to_owned(),
        ),
        400..=499 => Judged::Refused(format!("{status}: {detail}")),
        500..=599
            if detail.contains("not allowed") || detail.contains("not enough permissions") =>
        {
            Judged::PermissionDenied(format!("{status}: {detail}"))
        }
        500..=599 => Judged::Retryable(format!("the router answered {status}: {detail}")),
        _ => Judged::Refused(format!("{status}: {detail}")),
    }
}

/// The reason in the body of an error: `detail`, else `message`, else the
/// body as it is, cut to what a condition can hold.
pub fn detail(body: &str) -> String {
    if let Ok(Value::Object(object)) = serde_json::from_str::<Value>(body) {
        for key in ["detail", "message", "error"] {
            match object.get(key) {
                Some(Value::String(text)) if !text.is_empty() => return text.clone(),
                Some(Value::Number(number)) => return number.to_string(),
                _ => {}
            }
        }
    }
    let text = body
        .chars()
        .map(|character| {
            if character.is_control() {
                ' '
            } else {
                character
            }
        })
        .collect::<String>();
    let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
    text.chars().take(SHOWN).collect()
}

impl Rest {
    /// The client, for the menu at `menu`: `https://<router>/rest/ip/dns/static`.
    pub fn new(client: Client, menu: Url) -> Self {
        Self { client, menu }
    }

    /// Every record of the menu, as the router answered them:
    /// `GET /rest/ip/dns/static`. Not a list asked for a name: the router
    /// compares the name of a query as it is written and keeps the name of a
    /// record in the case it was made in, while it matches names without
    /// regard to case all the same. The whole menu is read, and the caller
    /// picks.
    pub async fn list(&self) -> Result<Vec<Value>, ProviderError> {
        let reply = self.send(self.client.get(self.menu.clone())).await?;
        match judge(&reply) {
            Judged::Done => {}
            Judged::Gone => return Err(no_menu()),
            other => return Err(other.failure().expect("a failure")),
        }
        serde_json::from_str(&reply.body).map_err(|error| {
            ProviderError::permanent(
                "Failed",
                format!("MikroTik: the list of records is not JSON: {error}"),
            )
        })
    }

    /// Creates a record.
    pub async fn put(&self, body: &Value) -> Result<(), ProviderError> {
        let reply = self
            .send(with_json(self.client.put(self.menu.clone()), body))
            .await?;
        checked(reply)
    }

    /// Changes a record. `Ok(false)`: no record has this id any more.
    pub async fn patch(&self, id: &str, body: &Value) -> Result<bool, ProviderError> {
        let reply = self
            .send(with_json(self.client.patch(url_of(&self.menu, id)?), body))
            .await?;
        written(reply)
    }

    /// Deletes a record. `Ok(false)`: it was gone already.
    pub async fn delete(&self, id: &str) -> Result<bool, ProviderError> {
        let reply = self
            .send(self.client.delete(url_of(&self.menu, id)?))
            .await?;
        written(reply)
    }

    async fn send(&self, request: RequestBuilder) -> Result<Reply, ProviderError> {
        let response = request.send().await.map_err(transport)?;
        let status = response.status();
        let body = response.text().await.map_err(transport)?;
        Ok(Reply { status, body })
    }
}

/// A request with a JSON body, as the router wants it: without the
/// `Content-Type` it answers `415`.
fn with_json(request: RequestBuilder, body: &Value) -> RequestBuilder {
    request
        .header(CONTENT_TYPE, HeaderValue::from_static("application/json"))
        .body(body.to_string())
}

/// For an answer that must be a success. A `404` is not a record that went
/// away here: the router has no such menu.
fn checked(reply: Reply) -> Result<(), ProviderError> {
    match judge(&reply) {
        Judged::Done => Ok(()),
        Judged::Gone => Err(no_menu()),
        other => Err(other.failure().expect("a failure")),
    }
}

/// For an answer to a `PATCH` or a `DELETE`: whether the record was there.
fn written(reply: Reply) -> Result<bool, ProviderError> {
    match judge(&reply) {
        Judged::Done => Ok(true),
        Judged::Gone => Ok(false),
        other => Err(other.failure().expect("a failure")),
    }
}

fn no_menu() -> ProviderError {
    ProviderError::permanent(
        "Failed",
        "the router has no menu /rest/ip/dns/static: is it RouterOS 7, with the REST API on?",
    )
}

/// The URL of one record. The `*` of an id goes into the path as it is: the
/// router does not decode `%2A`.
pub fn url_of(menu: &Url, id: &str) -> Result<Url, ProviderError> {
    if !record::is_id(id) {
        return Err(ProviderError::permanent(
            "Failed",
            "the router named a record by an id homie cannot put into a URL",
        ));
    }
    let text = format!("{}/{}", menu.as_str().trim_end_matches('/'), id);
    Url::parse(&text).map_err(|error| {
        ProviderError::permanent("Failed", format!("the URL of a record: {error}"))
    })
}

/// What a request that got no answer means: nothing that a retry cannot
/// mend, except a certificate HOMIE does not trust.
fn transport(error: reqwest::Error) -> ProviderError {
    unanswered(&causes(&error), error.is_timeout())
}

/// [`transport`], by what the client said and whether it gave up on time.
/// The client wraps the error of the handshake in its own types: the words
/// of the message are what there is to go by.
pub(crate) fn unanswered(said: &str, timed_out: bool) -> ProviderError {
    if let Some(failure) = defect(said) {
        return ProviderError::permanent("Failed", format!("the router: {failure}"));
    }
    if timed_out {
        return ProviderError::Retryable("MikroTik: no answer within the timeout".to_owned());
    }
    if said.contains(HANDSHAKE_CLOSED) {
        return ProviderError::Retryable(format!(
            "MikroTik: the router closed the connection in the TLS handshake. As a rule its HTTPS service, or the user of homie, does not accept the address this comes from (`address`). The client said: {said}"
        ));
    }
    ProviderError::Retryable(format!("MikroTik: {said}"))
}

/// The error and every error behind it: the client says "error sending
/// request" and leaves the reason to its sources. The URL of the router may
/// be among them; no credential is: those travel in a header.
pub fn causes(error: &reqwest::Error) -> String {
    let mut text = error.to_string();
    let mut source = std::error::Error::source(error);
    while let Some(current) = source {
        text.push_str(": ");
        text.push_str(&current.to_string());
        source = current.source();
    }
    text
}

/// A defect of a certificate, and how `rustls` words it: as the error says
/// it, and as the validator says it once it checked a time or a name.
struct Defect {
    /// The words, each enough to name the defect.
    said: [&'static str; 2],
    failure: fn() -> TlsFailure,
}

const DEFECTS: [Defect; 4] = [
    Defect {
        said: [
            "invalid peer certificate: UnknownIssuer",
            "invalid peer certificate: UnknownIssuer",
        ],
        failure: || TlsFailure::Untrusted,
    },
    Defect {
        said: [
            "invalid peer certificate: Expired",
            "invalid peer certificate: certificate expired",
        ],
        failure: || TlsFailure::Expired,
    },
    Defect {
        said: [
            "invalid peer certificate: NotValidYet",
            "invalid peer certificate: certificate not valid yet",
        ],
        failure: || TlsFailure::NotYetValid,
    },
    Defect {
        said: [
            "invalid peer certificate: NotValidForName",
            "invalid peer certificate: certificate not valid for name",
        ],
        failure: || TlsFailure::HostnameMismatch,
    },
];

/// What the client says when the router takes the connection and closes it
/// in the handshake.
const HANDSHAKE_CLOSED: &str = "tls handshake eof";

/// The defect of a certificate in a text, when the text names one.
pub fn defect(text: &str) -> Option<TlsFailure> {
    DEFECTS
        .iter()
        .find(|defect| defect.said.iter().any(|said| text.contains(said)))
        .map(|defect| (defect.failure)())
}
