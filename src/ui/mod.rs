//! The web interface: the pages built into the binary and the API the pages
//! read, on a listener of their own over plain HTTP. It reads the store of
//! the controller and the ring of its events, and writes nothing: whoever
//! reaches the port reads everything.

pub mod answer;
pub mod events;
pub mod pages;
pub mod routes;
pub mod rows;
pub mod state;
pub mod states;
pub mod view;

#[cfg(test)]
mod answer_tests;

#[cfg(test)]
mod events_tests;

#[cfg(test)]
mod pages_tests;

#[cfg(test)]
mod rows_tests;

#[cfg(test)]
mod state_tests;

#[cfg(test)]
mod states_tests;

#[cfg(test)]
mod view_tests;

use std::convert::Infallible;
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::sync::Arc;

use hyper::Request;
use hyper::body::Incoming;
use hyper::service::service_fn;
use hyper_util::rt::TokioIo;
use kube::runtime::reflector::Store;
use tokio::net::{TcpListener, TcpStream};

use crate::api::Exposure;
use crate::config::Config;
use crate::controller::events::Ring;
use state::{Body, Events, Snapshot};

/// Why the web interface cannot run.
#[derive(Debug, thiserror::Error)]
pub enum StartError {
    /// The port cannot be bound.
    #[error("the web interface cannot listen on port {port}: {source}")]
    Listen {
        /// The port of the section.
        port: u16,
        /// What went wrong.
        #[source]
        source: std::io::Error,
    },
}

/// Binds every address on the port of the section: a pod is reached through
/// it, or is not.
pub async fn listen(port: u16) -> Result<TcpListener, StartError> {
    let address = SocketAddr::new(IpAddr::V4(Ipv4Addr::UNSPECIFIED), port);
    TcpListener::bind(address)
        .await
        .map_err(|source| StartError::Listen { port, source })
}

/// What a connection reads to answer: the folder, the bodies, and what
/// builds them.
pub struct Site {
    /// The folder the pages are served from, ending with a slash.
    folder: Arc<str>,
    page: Body,
    script: Body,
    style: Body,
    /// The configuration as rows. `None`: its page is not served.
    settings: Option<Body>,
    config: Arc<Config>,
    exposures: Store<Exposure>,
    state: Snapshot,
    /// The events the controller wrote.
    ring: Ring,
    /// The events as one body, built again when one is written.
    events: Events,
}

impl Site {
    /// The site of a configuration. The configuration has the `ui` section:
    /// the listener is bound only then.
    pub fn new(config: Config, exposures: Store<Exposure>, ring: Ring) -> Self {
        let ui = config
            .ui
            .as_ref()
            .expect("the configuration has the ui section");
        Self {
            folder: ui.path.clone().into(),
            page: Body::fixed(pages::INDEX),
            script: Body::fixed(pages::SCRIPT),
            style: Body::fixed(pages::STYLE),
            settings: ui.settings.then(|| Body::json(&rows::config(&config))),
            config: Arc::new(config),
            exposures,
            state: Snapshot::default(),
            ring,
            events: Events::default(),
        }
    }
}

/// Serves the site on the listener, for as long as the runtime lives: one
/// task per connection.
pub fn start(site: Site, listener: TcpListener) {
    let site = Arc::new(site);
    tokio::spawn(crate::http::serve(
        listener,
        "web interface",
        move |stream| connected(stream, Arc::clone(&site)),
    ));
}

/// One connection: HTTP/1.1, kept alive.
async fn connected(stream: TcpStream, site: Arc<Site>) -> hyper::Result<()> {
    crate::http::server(crate::http::HEADER_READ)
        .serve_connection(
            TokioIo::new(stream),
            service_fn(move |request: Request<Incoming>| {
                let response = answer::answer(site.as_ref(), &request);
                async move { Ok::<_, Infallible>(response) }
            }),
        )
        .await
}
