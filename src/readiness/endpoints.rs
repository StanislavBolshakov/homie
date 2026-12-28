//! Stage 3 of the check of a TCP route: the Service behind it has an
//! endpoint that is ready.
//!
//! The entry point accepts a TCP connection before it knows whether a
//! backend will take it: a connection that was accepted says nothing about
//! the Service. The EndpointSlices of the Service do. An endpoint is ready
//! unless its slice says otherwise: a `ready` that is absent counts as
//! `true`, as the API defines it.

use k8s_openapi::api::discovery::v1::EndpointSlice;

/// Why the Service behind a TCP route takes no traffic.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum EndpointFailure {
    /// The Service has endpoints, and not one is ready.
    #[error("the Service {namespace}/{service} has not one endpoint ready out of {total}")]
    NotReady {
        /// The namespace of the Service.
        namespace: String,
        /// The name of the Service.
        service: String,
        /// How many endpoints the Service has.
        total: usize,
    },
    /// The Service has no endpoint at all.
    #[error("the Service {namespace}/{service} has no endpoint")]
    None {
        /// The namespace of the Service.
        namespace: String,
        /// The name of the Service.
        service: String,
    },
    /// The endpoints could not be read.
    #[error("the endpoints of the Service {namespace}/{service} could not be read: {reason}")]
    Unavailable {
        /// The namespace of the Service.
        namespace: String,
        /// The name of the Service.
        service: String,
        /// What went wrong.
        reason: String,
    },
}

/// How many endpoints the slices hold, and how many of them are ready.
pub fn counted(slices: &[EndpointSlice]) -> (usize, usize) {
    let mut total = 0;
    let mut ready = 0;
    for slice in slices {
        for endpoint in slice.endpoints.iter().flatten() {
            total += 1;
            if endpoint
                .conditions
                .as_ref()
                .is_none_or(|c| c.ready != Some(false))
            {
                ready += 1;
            }
        }
    }
    (total, ready)
}

/// Whether the slices say the Service has an endpoint that is ready. `Err`
/// when it has none.
pub fn ready(
    slices: &[EndpointSlice],
    namespace: &str,
    service: &str,
) -> Result<usize, EndpointFailure> {
    let (total, ready) = counted(slices);
    match (total, ready) {
        (0, _) => Err(EndpointFailure::None {
            namespace: namespace.to_owned(),
            service: service.to_owned(),
        }),
        (_, 0) => Err(EndpointFailure::NotReady {
            namespace: namespace.to_owned(),
            service: service.to_owned(),
            total,
        }),
        (_, ready) => Ok(ready),
    }
}
