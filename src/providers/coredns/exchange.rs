//! One exchange with CoreDNS: a connection, a message, its answer.
//!
//! Every exchange opens a connection of its own and closes it with the
//! answer; nothing has to be kept alive or brought back.

use std::net::SocketAddr;
use std::time::Duration;

use hickory_net::NetError;
use hickory_net::proto::op::{DnsRequest, DnsRequestOptions, DnsResponse, Message, ResponseCode};
use hickory_net::proto::rr::{Name, TSigner, rdata::tsig::TsigAlgorithm};
use hickory_net::runtime::{RuntimeProvider, Spawn, TokioRuntimeProvider};
use hickory_net::tcp::TcpClientStream;
use hickory_net::xfer::dns_multiplexer::DnsMultiplexer;
use hickory_net::xfer::{DnsExchange, DnsHandle, FirstAnswer};

use crate::api::conditions::reason;
use crate::providers::{Applied, ProviderError};

/// How far apart the clocks may be, in seconds: the `fudge` of TSIG.
const FUDGE: u16 = 300;

/// The key every UPDATE is signed with. It holds a secret: no `Debug`.
#[derive(Clone)]
pub struct Key {
    name: Name,
    secret: Vec<u8>,
}

impl Key {
    /// The key from the bytes of the secret and the name it has on the server.
    pub fn new(name: &str, secret: Vec<u8>) -> Self {
        Self {
            name: Name::from_ascii(format!("{name}.")).expect("a validated name is a DNS name"),
            secret,
        }
    }

    /// The signer of TSIG for the messages of this key: HMAC-SHA256, the
    /// name of the key on the server, and the fudge of [`FUDGE`].
    pub(crate) fn signer(&self) -> TSigner {
        TSigner::new(
            self.secret.clone(),
            TsigAlgorithm::HmacSha256,
            self.name.clone(),
            FUDGE,
        )
        .expect("HMAC-SHA256 is a supported algorithm")
    }
}

/// Asks, and waits for the answer. `key` signs the message with TSIG and
/// verifies the signature of the answer; `None` for a plain query.
pub async fn ask(
    runtime: &TokioRuntimeProvider,
    server: SocketAddr,
    timeout: Duration,
    key: Option<&Key>,
    message: Message,
) -> Result<Message, ProviderError> {
    let (connection, sender) =
        TcpClientStream::<<TokioRuntimeProvider as RuntimeProvider>::Tcp>::new(
            server,
            None,
            Some(timeout),
            runtime.clone(),
        );
    let connection = connection
        .await
        .map_err(|error| retryable("connecting", &error.to_string()))?;
    let mut multiplexer = DnsMultiplexer::new(connection, sender).with_timeout(timeout);
    if let Some(key) = key {
        multiplexer = multiplexer.with_signer(key.signer());
    }
    let (exchange, background): (DnsExchange<TokioRuntimeProvider>, _) =
        DnsExchange::from_stream(multiplexer);
    runtime.create_handle().spawn_bg(background);
    let request = DnsRequest::new(message, DnsRequestOptions::default());
    exchange
        .send(request)
        .first_answer()
        .await
        .map(DnsResponse::into_message)
        .map_err(|error| refused(key.is_some(), error))
}

/// Reads the code of the answer to an UPDATE.
pub fn applied(answer: &Message) -> Result<Applied, ProviderError> {
    match answer.metadata.response_code {
        ResponseCode::NoError => Ok(Applied::Done),
        ResponseCode::YXRRSet | ResponseCode::NXRRSet => Ok(Applied::Raced),
        ResponseCode::Refused => Err(ProviderError::permanent(
            reason::PERMISSION_DENIED,
            "CoreDNS refused the UPDATE: its `allow` rule does not admit the key, the name or the type",
        )),
        ResponseCode::NotAuth => Err(ProviderError::permanent(
            reason::AUTHENTICATION_FAILED,
            "CoreDNS did not authenticate the UPDATE: the key is not the one of the server",
        )),
        code => Err(retryable(
            "an UPDATE",
            &format!("CoreDNS answered {code:?}"),
        )),
    }
}

/// The error of an exchange. A signed answer that cannot be read: the
/// server answers with an error that carries no signature, which the
/// verifier refuses. That does not mend with a retry.
fn refused(signed: bool, error: NetError) -> ProviderError {
    let timed_out = match &error {
        NetError::Timeout => true,
        NetError::Io(source) => source.kind() == std::io::ErrorKind::TimedOut,
        _ => false,
    };
    if timed_out {
        return retryable("waiting for the answer", "CoreDNS did not answer in time");
    }
    if signed && !matches!(error, NetError::Io(_)) {
        return ProviderError::permanent(
            reason::AUTHENTICATION_FAILED,
            format!(
                "the signed answer of CoreDNS could not be read: {error}. Is the key the one of the server?"
            ),
        );
    }
    retryable("reading the answer", &error.to_string())
}

fn retryable(doing: &str, why: &str) -> ProviderError {
    ProviderError::Retryable(format!("CoreDNS: {doing}: {why}"))
}
