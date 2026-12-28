//! The check as a whole: the stages in order, each with its bound.

use std::net::{Ipv4Addr, SocketAddr};
use std::sync::Arc;
use std::time::{Duration, Instant};

use rustls::ClientConfig;

use crate::config::{ReadinessConfig, Timeouts};
use crate::model::Hostname;
use crate::readiness::tls::{self, TrustStoreError};
use crate::readiness::{Failure, ProbeOutcome, Report, Stage, dns, http, insecure, tcp, verdict};
use crate::renderer::UnroutedAnswer;

/// Runs the check. One TLS configuration and no connection of its own. Every
/// check opens what it needs and closes it.
#[derive(Debug)]
pub struct Prober {
    resolver: SocketAddr,
    port: u16,
    timeouts: Timeouts,
    tls: Arc<ClientConfig>,
    unrouted: UnroutedAnswer,
    certificate_verified: bool,
}

impl Prober {
    /// Builds the check. With `insecureTLS` it accepts every certificate and
    /// loads no trust store. Otherwise it loads the trust store, the CAs of
    /// the system and those of `caFiles`, and fails when there is nothing to
    /// trust. `unrouted` is the answer of the ingress when no route matched,
    /// as its renderer names it.
    pub fn new(
        config: &ReadinessConfig,
        unrouted: UnroutedAnswer,
    ) -> Result<Self, TrustStoreError> {
        let (tls, certificate_verified) = if config.insecure_tls {
            // The warning of the process is said once, at its start, by the
            // announce of the configuration.
            (Arc::new(insecure::client_config()), false)
        } else {
            let roots = tls::load_trust_store(&config.ca_files)?;
            (Arc::new(tls::client_config(roots)), true)
        };
        Ok(Self {
            resolver: config.resolver,
            port: config.port,
            timeouts: config.timeouts.clone(),
            tls,
            unrouted,
            certificate_verified,
        })
    }

    /// Checks one hostname: does it resolve to `expected`, and does the route
    /// answer over TLS on this address?
    pub async fn check(&self, hostname: &Hostname, expected: Ipv4Addr) -> Report {
        let start = Instant::now();
        let result = self.run(hostname, expected).await;
        Report {
            elapsed: start.elapsed(),
            result,
            certificate_verified: self.certificate_verified,
        }
    }

    /// Checks one hostname for a TCP route: does it resolve to `expected`,
    /// and does the entry point accept a connection on `port`? What is behind
    /// the route is not looked at here: the caller reads the endpoints. Says
    /// how long it took, whether it stopped or not.
    pub async fn connect(
        &self,
        hostname: &Hostname,
        expected: Ipv4Addr,
        port: u16,
    ) -> (Duration, Result<(), Failure>) {
        let start = Instant::now();
        let reached = self.reach(hostname, expected, port).await;
        (start.elapsed(), reached)
    }

    /// The bound of a stage.
    pub fn timeout(&self, stage: Stage) -> Duration {
        self.timeouts.get(stage)
    }

    async fn reach(
        &self,
        hostname: &Hostname,
        expected: Ipv4Addr,
        port: u16,
    ) -> Result<(), Failure> {
        let timeouts = &self.timeouts;
        dns::resolve(self.resolver, hostname, expected, timeouts.get(Stage::Dns))
            .await
            .map_err(Failure::Dns)?;
        tcp::connect(expected, port, timeouts.get(Stage::Tcp))
            .await
            .map_err(Failure::Tcp)?;
        Ok(())
    }

    async fn run(&self, hostname: &Hostname, expected: Ipv4Addr) -> Result<ProbeOutcome, Failure> {
        let timeouts = &self.timeouts;
        dns::resolve(self.resolver, hostname, expected, timeouts.get(Stage::Dns))
            .await
            .map_err(Failure::Dns)?;
        let stream = tcp::connect(expected, self.port, timeouts.get(Stage::Tcp))
            .await
            .map_err(Failure::Tcp)?;
        let stream = tls::connect(
            hostname,
            stream,
            Arc::clone(&self.tls),
            timeouts.get(Stage::Tls),
        )
        .await
        .map_err(Failure::Tls)?;
        let response = http::get_root(stream, hostname, timeouts.get(Stage::Http))
            .await
            .map_err(Failure::Http)?;
        Ok(verdict::classify(
            response.status,
            &response.body,
            self.unrouted,
        ))
    }
}
