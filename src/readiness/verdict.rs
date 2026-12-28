//! What an answer means. Pure.
//!
//! An ingress that has no route for a hostname answers something of its own.
//! The renderer of the ingress names that answer ([`UnroutedAnswer`]), and it
//! is refused here. Everything else means the request reached a Service,
//! whatever the Service does with `/`.

use std::fmt;

use crate::renderer::UnroutedAnswer;

/// What the last stage found.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProbeOutcome {
    /// A Service answered. `status` is what it answered: 2xx, 3xx, 401, 403,
    /// a 404 of its own, anything but a 5xx.
    Served {
        /// The status code of the answer.
        status: u16,
    },
    /// The ingress answered as it does without a route: none matched the hostname.
    Unrouted,
    /// A 5xx.
    UnexpectedStatus(u16),
    /// The entry point of a TCP route accepted a connection on `port`, and
    /// `ready` endpoints of the Service behind it are ready.
    Connected {
        /// The port of the route.
        port: u16,
        /// How many endpoints are ready.
        ready: usize,
    },
}

impl ProbeOutcome {
    /// The reason for the condition. A fixed set, for tooling.
    pub fn reason(&self) -> &'static str {
        match self {
            Self::Served { .. } => "Served",
            Self::Unrouted => "Unrouted",
            Self::UnexpectedStatus(_) => "HttpStatus",
            Self::Connected { .. } => "Connected",
        }
    }
}

impl fmt::Display for ProbeOutcome {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Served { status } => write!(f, "the route answers with status {status}"),
            Self::Unrouted => write!(
                f,
                "the entry point answers as it does without a route: no route matched the hostname"
            ),
            Self::UnexpectedStatus(status) => write!(f, "the route answers with status {status}"),
            Self::Connected { port, ready } => write!(
                f,
                "the entry point accepts a connection on port {port}, and {ready} {} of the Service {} ready",
                if *ready == 1 { "endpoint" } else { "endpoints" },
                if *ready == 1 { "is" } else { "are" },
            ),
        }
    }
}

/// Decides what an answer means, from its status and the start of its body.
pub fn classify(status: u16, body: &[u8], unrouted: UnroutedAnswer) -> ProbeOutcome {
    if status == unrouted.status && body.trim_ascii() == unrouted.body.as_bytes() {
        return ProbeOutcome::Unrouted;
    }
    if (500..=599).contains(&status) {
        return ProbeOutcome::UnexpectedStatus(status);
    }
    ProbeOutcome::Served { status }
}
