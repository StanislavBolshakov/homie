//! The controller: the loop that reconciles Exposures, and the caches it reads.
//!
//! The controller watches the Exposures and feeds its own store. The routes
//! are watched twice, once for the triggers and once for the cache that the
//! conflict check reads, and so are the TCP routes. The Services are watched
//! for the cache alone. The live route of a publication is never read from a
//! cache: it is read from the API server, one `GET` per pass. A watch that
//! failed is asked again after a wait, from 800 ms to 30 s.

pub mod check;
pub mod context;
mod deletion;
pub mod dns;
pub mod events;
pub mod finalizer;
pub mod multi;
pub mod multi_check;
pub mod reconcile;
pub mod routes;
pub mod service;
mod shutdown;

#[cfg(test)]
mod service_tests;
pub mod status;
pub mod triggers;

#[cfg(test)]
mod context_tests;

#[cfg(test)]
mod dns_tests;

#[cfg(test)]
mod events_tests;

#[cfg(test)]
mod finalizer_tests;

#[cfg(test)]
mod reconcile_tests;

#[cfg(test)]
mod shutdown_tests;

#[cfg(test)]
mod triggers_tests;

pub use context::Context;
pub use reconcile::{Again, ReconcileError, error_policy, reconcile};
pub use routes::Outcome;

use std::future::Future;
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::sync::Arc;

use futures::StreamExt;
use k8s_openapi::api::core::v1::Service;
use kube::core::DynamicObject;
use kube::runtime::WatchStreamExt;
use kube::runtime::controller::{Config as ControllerConfig, Controller, Error as ControllerError};
use kube::runtime::reflector::ObjectRef;
use kube::runtime::reflector::reflector;
use kube::runtime::reflector::store::Writer;
use kube::runtime::watcher;
use kube::{Api, Client};

use crate::api::Exposure;
use crate::config::Config;
use crate::providers::{self, StartError as ProviderStartError, route};
use crate::readiness::{Prober, TrustStoreError};
use crate::renderer::traefik;

/// Why the controller cannot run.
#[derive(Debug, thiserror::Error)]
pub enum RunError {
    /// The active check is configured and its trust store cannot be loaded.
    #[error("the active check cannot start: {0}")]
    Readiness(#[source] TrustStoreError),
    /// A DNS provider is configured and cannot start.
    #[error("a DNS provider cannot start: {0}")]
    Provider(#[from] ProviderStartError),
    /// The metrics, or the endpoints of the pod, cannot start.
    #[error(transparent)]
    Observability(#[from] crate::observability::StartError),
}

/// Runs until the process is stopped: Ctrl+C, or the `SIGTERM` a pod receives
/// when it is stopped. The reconciliations in flight finish.
pub async fn run(config: Config, client: Client) -> Result<(), RunError> {
    let stopped = async {
        tokio::select! {
            _ = tokio::signal::ctrl_c() => {}
            _ = terminated() => {}
        }
    };
    drive(config, client, crate::observability::ADDRESS, stopped).await
}

/// `SIGTERM`: what a pod receives when it is stopped.
#[cfg(unix)]
async fn terminated() {
    let mut signal = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())
        .expect("SIGTERM can be listened to");
    signal.recv().await;
}

#[cfg(not(unix))]
async fn terminated() {
    std::future::pending::<()>().await
}

/// Runs until `shutdown` resolves, for a test: the endpoints of the pod
/// listen on a port of the loopback. The reconciliations in flight finish,
/// and the caches end with the signal.
pub async fn run_until(
    config: Config,
    client: Client,
    shutdown: impl Future<Output = ()> + Send + Sync + 'static,
) -> Result<(), RunError> {
    let endpoints = SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 0);
    drive(config, client, endpoints, shutdown).await
}

async fn drive(
    config: Config,
    client: Client,
    endpoints: SocketAddr,
    shutdown: impl Future<Output = ()> + Send + Sync + 'static,
) -> Result<(), RunError> {
    let routes = route::kube::api_resource();
    let tcp_routes = route::kube::tcp_api_resource();
    let prober = match &config.readiness {
        Some(readiness) => {
            Some(Prober::new(readiness, traefik::UNROUTED).map_err(RunError::Readiness)?)
        }
        None => None,
    };
    let concurrency = config.concurrency;
    let dns = providers::start(&config)?;
    let emitter = events::Emitter::new(
        client.clone(),
        std::env::var("CONTROLLER_POD_NAME")
            .ok()
            .filter(|name| !name.is_empty()),
    );
    let controller = Controller::new(
        Api::<Exposure>::all(client.clone()),
        watcher::Config::default(),
    );
    let exposures = controller.store();
    // The endpoints of the pod, the metrics, and the readiness. The tasks
    // end with the runtime.
    crate::observability::start(client.clone(), exposures.clone(), &dns, endpoints).await?;
    let route_writer = Writer::<DynamicObject>::new(routes.clone());
    let tcp_route_writer = Writer::<DynamicObject>::new(tcp_routes.clone());
    let service_writer = Writer::<Service>::new(());
    let ctx = Arc::new(Context::new(
        config,
        client.clone(),
        routes.clone(),
        tcp_routes.clone(),
        exposures,
        route_writer.as_reader(),
        tcp_route_writer.as_reader(),
        service_writer.as_reader(),
        prober,
        dns,
        emitter,
    ));
    let mapper = Arc::clone(&ctx);
    let tcp_mapper = Arc::clone(&ctx);
    let routes_api = Api::<DynamicObject>::all_with(client.clone(), &routes);
    let tcp_routes_api = Api::<DynamicObject>::all_with(client.clone(), &tcp_routes);
    // The signal ends the caches, and the controller after what it has in
    // flight. A watch never ends by itself (shutdown.rs).
    let (tell, listen) = tokio::sync::watch::channel(false);
    let mut caches_listen = listen.clone();
    tokio::spawn(async move {
        shutdown.await;
        let _ = tell.send(true);
    });
    let controller_stops = async move {
        let mut listen = listen;
        let _ = listen.changed().await;
    };
    let caches_stops = async move {
        let _ = caches_listen.changed().await;
    };
    let stream = controller
        .watches_with(
            routes_api.clone(),
            routes.clone(),
            watcher::Config::default(),
            move |route| {
                let known = mapper.exposures.state();
                let exposures = known.iter().map(Arc::as_ref).collect::<Vec<_>>();
                woken(triggers::affected(
                    &route,
                    &mapper.config.cluster_id,
                    &mapper.config.routes.entry_points,
                    &exposures,
                ))
            },
        )
        .watches_with(
            tcp_routes_api.clone(),
            tcp_routes.clone(),
            watcher::Config::default(),
            move |route| {
                let known = tcp_mapper.exposures.state();
                let exposures = known.iter().map(Arc::as_ref).collect::<Vec<_>>();
                woken(triggers::tcp_affected(
                    &route,
                    &tcp_mapper.config.cluster_id,
                    &tcp_mapper.config.routes,
                    &exposures,
                ))
            },
        )
        .with_config(ControllerConfig::default().concurrency(concurrency))
        .graceful_shutdown_on(controller_stops)
        .run(reconcile, error_policy, Arc::clone(&ctx));

    // A cache that failed is asked again after a wait, from 800 ms to 30 s.
    let route_cache = reflector(
        route_writer,
        watcher::watcher(routes_api, watcher::Config::default()),
    )
    .default_backoff();
    let tcp_route_cache = reflector(
        tcp_route_writer,
        watcher::watcher(tcp_routes_api, watcher::Config::default()),
    )
    .default_backoff();
    let service_cache = reflector(
        service_writer,
        watcher::watcher(Api::<Service>::all(client), watcher::Config::default()),
    )
    .default_backoff();
    let passed = stream.map(|step| match step {
        // The object was deleted, or never reached the store: whatever the
        // pass before remembered of it, nothing will come for it again.
        Err(ControllerError::ObjectNotFound(reference)) => {
            ctx.forget(
                reference.namespace.as_deref().unwrap_or_default(),
                reference.name.as_str(),
            );
            tracing::debug!(%reference, "the object is gone before it was reconciled");
            Ok(())
        }
        // The error policy has said what to do, and logged the failure.
        Err(ControllerError::ReconcilerFailed(..)) => Ok(()),
        other => other.map(|_| ()).map_err(|error| error.to_string()),
    });
    let caches = route_cache.map(|step| step.map(|_| ()).map_err(|error| error.to_string()));
    let tcp_caches =
        tcp_route_cache.map(|step| step.map(|_| ()).map_err(|error| error.to_string()));
    let services = service_cache.map(|step| step.map(|_| ()).map_err(|error| error.to_string()));
    shutdown::until_the_end(
        passed,
        futures::stream::select(caches, futures::stream::select(tcp_caches, services)),
        caches_stops,
    )
    .await;
    Ok(())
}

/// The Exposures a changed route wakes. A route that does not read as JSON
/// wakes none, and says so.
fn woken(affected: Result<Vec<triggers::Affected>, serde_json::Error>) -> Vec<ObjectRef<Exposure>> {
    match affected {
        Ok(affected) => affected
            .into_iter()
            .map(|affected| ObjectRef::<Exposure>::new(&affected.name).within(&affected.namespace))
            .collect(),
        Err(error) => {
            tracing::warn!(
                %error,
                "a changed route does not read as JSON: no Exposure is woken for it"
            );
            Vec::new()
        }
    }
}
