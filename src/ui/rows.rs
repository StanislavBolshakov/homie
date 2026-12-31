//! The configuration as its page lists it: a key and a value per row, the
//! keys as in the file. A secret is its file and ` (set)`: its value is read
//! by the provider alone and is in no configuration.

use std::fmt::Display;
use std::path::Path;

use serde::Serialize;

use crate::config::{Config, Renderer, TlsMode};
use crate::model::Scope;

/// The answer of `/api/v1/config`.
#[derive(Debug, Serialize)]
pub struct ConfigView {
    /// The key of a value of the file, and the value as text.
    pub config: Vec<(String, String)>,
}

impl ConfigView {
    fn push(&mut self, key: &str, value: impl Display) {
        self.config.push((key.to_owned(), value.to_string()));
    }
}

/// The configuration as rows. A section that is absent has none.
pub fn config(config: &Config) -> ConfigView {
    let mut rows = ConfigView { config: Vec::new() };
    rows.push("clusterId", &config.cluster_id);
    rows.push("driftIntervalSeconds", config.drift_interval_seconds);
    rows.push("concurrency", config.concurrency);
    rows.push("internalVip", config.internal_vip);
    rows.push(
        "routes.renderer",
        match config.routes.renderer {
            Renderer::Traefik => "traefik",
        },
    );
    rows.push(
        "routes.entryPoints.internal",
        &config.routes.entry_points.internal,
    );
    rows.push(
        "routes.entryPoints.external",
        &config.routes.entry_points.external,
    );
    for scope in [Scope::Internal, Scope::External] {
        if let Some(mode) = config.routes.tls.get(scope) {
            rows.push(&format!("routes.tls.{scope}"), tls(mode));
        }
        let ports = config
            .routes
            .tcp
            .get(scope)
            .iter()
            .map(|entry| format!("{} on {}", entry.port, entry.entry_point))
            .collect::<Vec<_>>()
            .join(", ");
        if !ports.is_empty() {
            rows.push(&format!("routes.tcp.{scope}"), ports);
        }
    }
    if let Some(readiness) = &config.readiness {
        rows.push("readiness.resolver", readiness.resolver);
        rows.push("readiness.port", readiness.port);
        rows.push(
            "readiness.caFiles",
            joined(
                readiness
                    .ca_files
                    .iter()
                    .map(|file| file.display().to_string()),
            ),
        );
        rows.push("readiness.insecureTLS", readiness.insecure_tls);
        rows.push("readiness.timeouts.dns", readiness.timeouts.dns);
        rows.push("readiness.timeouts.tcp", readiness.timeouts.tcp);
        rows.push("readiness.timeouts.tls", readiness.timeouts.tls);
        rows.push("readiness.timeouts.http", readiness.timeouts.http);
        rows.push("readiness.timeouts.endpoints", readiness.timeouts.endpoints);
        rows.push("readiness.schedule.interval", readiness.schedule.interval);
        rows.push(
            "readiness.schedule.minInterval",
            readiness.schedule.min_interval,
        );
        rows.push("readiness.schedule.backoff", readiness.schedule.backoff);
        rows.push(
            "readiness.schedule.maxBackoff",
            readiness.schedule.max_backoff,
        );
    }
    rows.push(
        "log.level",
        format!("{:?}", config.log.level).to_lowercase(),
    );
    rows.push(
        "log.format",
        format!("{:?}", config.log.format).to_lowercase(),
    );
    rows.push("dns.ttlSeconds", config.dns.ttl_seconds);
    if let Some(coredns) = &config.coredns {
        rows.push("coredns.server", coredns.server);
        rows.push(
            "coredns.zones",
            joined(coredns.zones.iter().map(|zone| zone.to_string())),
        );
        rows.push("coredns.tsig.keyName", &coredns.tsig.key_name);
        rows.push("coredns.tsig.secretFile", secret(&coredns.tsig.secret_file));
        rows.push("coredns.timeoutSeconds", coredns.timeout_seconds);
    }
    if let Some(mikrotik) = &config.mikrotik {
        rows.push("mikrotik.url", &mikrotik.url);
        if let Some(ca_file) = &mikrotik.ca_file {
            rows.push("mikrotik.caFile", ca_file.display());
        }
        rows.push("mikrotik.usernameFile", secret(&mikrotik.username_file));
        rows.push("mikrotik.passwordFile", secret(&mikrotik.password_file));
        rows.push("mikrotik.timeoutSeconds", mikrotik.timeout_seconds);
    }
    if let Some(ui) = &config.ui {
        rows.push("ui.port", ui.port);
        rows.push("ui.path", &ui.path);
        rows.push("ui.settings", ui.settings);
    }
    rows
}

/// The TLS of a publication as it is written.
fn tls(mode: &TlsMode) -> String {
    match mode {
        TlsMode::SecretName { secret_name } => format!("secretName {secret_name}"),
        TlsMode::Resolver { resolver } => format!("resolver {resolver}"),
        TlsMode::Default => "default".to_owned(),
    }
}

/// A file that holds a secret: its path, and that it is set.
fn secret(file: &Path) -> String {
    format!("{} (set)", file.display())
}

/// The texts as a list between commas.
fn joined(items: impl IntoIterator<Item = String>) -> String {
    items.into_iter().collect::<Vec<_>>().join(", ")
}
