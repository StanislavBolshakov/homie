//! What the process says about itself: the logs, the metrics, the endpoints.
//!
//! The logs are installed by the process before anything else, by
//! [`log::init`]. The rest starts with [`start`]: the recorder of the
//! metrics, the endpoints of the pod, the count of what HOMIE manages, and
//! the readiness that waits for the Exposures to be listed.

pub mod endpoints;
pub mod log;
pub mod metrics;

#[cfg(test)]
mod endpoints_tests;

#[cfg(test)]
mod log_tests;

#[cfg(test)]
mod metrics_tests;

use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::time::Duration;

use kube::Client;
use kube::api::{Api, ListParams};
use kube::runtime::reflector::Store;

use crate::api::Exposure;
use crate::providers::Dns;
use endpoints::PORT;
pub use endpoints::Ready;

/// How often what HOMIE manages is counted again.
const COUNTED_AGAIN: Duration = Duration::from_secs(30);
/// How long to wait before the Exposures are listed again.
const LISTED_AGAIN: Duration = Duration::from_secs(5);

/// Why the process cannot say anything about itself.
#[derive(Debug, thiserror::Error)]
pub enum StartError {
    /// The recorder of the metrics is not installed.
    #[error("the metrics cannot start: {0}")]
    Metrics(String),
    /// The port of the endpoints cannot be bound.
    #[error("the endpoints cannot listen on port {port}: {source}")]
    Endpoints {
        port: u16,
        /// What went wrong.
        #[source]
        source: std::io::Error,
    },
}

/// Where the endpoints listen.
pub const ADDRESS: SocketAddr = SocketAddr::new(IpAddr::V4(Ipv4Addr::UNSPECIFIED), PORT);

/// Starts the metrics, the endpoints and the readiness, as tasks of the
/// runtime. The endpoints listen on `address`: [`ADDRESS`] in a pod, a port
/// of the loopback in a test. The readiness is told once the Exposures are
/// listed.
pub async fn start(
    client: Client,
    exposures: Store<Exposure>,
    dns: &[Dns],
    address: SocketAddr,
) -> Result<Ready, StartError> {
    let metrics = metrics::install().map_err(StartError::Metrics)?;
    let ready = Ready::default();
    let listener = tokio::net::TcpListener::bind(address)
        .await
        .map_err(|source| StartError::Endpoints {
            port: address.port(),
            source,
        })?;
    tokio::spawn(endpoints::serve(listener, ready.clone(), metrics));
    let mut providers = vec![metrics::Provider::Traefik];
    providers.extend(dns.iter().map(metrics::Provider::of));
    tokio::spawn(metrics::recount(exposures, providers, COUNTED_AGAIN));
    tokio::spawn(listed(client, ready.clone()));
    Ok(ready)
}

/// Tells the readiness once the Exposures were listed. Until the API server
/// answers, homie tries again.
async fn listed(client: Client, ready: Ready) {
    let api = Api::<Exposure>::all(client);
    loop {
        match api.list(&ListParams::default()).await {
            Ok(_) => return ready.set(),
            Err(error) => {
                tracing::warn!(%error, "the Exposures could not be listed; homie tries again");
                tokio::time::sleep(LISTED_AGAIN).await;
            }
        }
    }
}
