use crate::config::Config;
use crate::ui::rows;

const PLAIN: &str = "{ entryPoints: { internal: private, external: public } }";

fn parsed(routes: &str, more: &str) -> Config {
    serde_saphyr::from_str(&format!(
        "clusterId: home-1\ninternalVip: 192.0.2.10\nroutes: {routes}\n{more}"
    ))
    .expect("the configuration parses")
}

fn keys(rows: &rows::ConfigView) -> Vec<&str> {
    rows.config.iter().map(|(key, _)| key.as_str()).collect()
}

#[test]
fn every_key_of_the_file_is_a_row_and_a_secret_is_set_not_shown() {
    let config = parsed(
        "{ entryPoints: { internal: private, external: public }, tls: { internal: { resolver: internal-ca } }, tcp: { internal: [{ port: 22, entryPoint: ssh }], external: [{ port: 22, entryPoint: ssh-public }] } }",
        "
driftIntervalSeconds: 120
concurrency: 8
readiness: { resolver: 192.0.2.53:53, port: 443, caFiles: [/secrets/internal-ca/ca.crt], insecureTLS: false, timeouts: { dns: 5, tcp: 5, tls: 10, http: 10, endpoints: 5 }, schedule: { interval: 300, minInterval: 30, backoff: 5, maxBackoff: 120 } }
log: { level: debug, format: json }
dns: { ttlSeconds: 60 }
coredns: { server: 192.0.2.53:1053, zones: [home.example.com], tsig: { keyName: homie-key.example.com, secretFile: /secrets/coredns/tsig.key } }
mikrotik: { url: https://192.0.2.1, caFile: /secrets/mikrotik/ca.crt, usernameFile: /secrets/mikrotik/username, passwordFile: /secrets/mikrotik/password, timeoutSeconds: 15 }
ui: { path: /homie/, settings: true }
",
    );
    let rows = rows::config(&config);
    let get = |key: &str| {
        rows.config
            .iter()
            .find(|(k, _)| k == key)
            .map(|(_, value)| value.as_str())
    };
    for (key, value) in [
        ("clusterId", "home-1"),
        ("driftIntervalSeconds", "120"),
        ("concurrency", "8"),
        ("internalVip", "192.0.2.10"),
        ("routes.renderer", "traefik"),
        ("routes.entryPoints.internal", "private"),
        ("routes.entryPoints.external", "public"),
        ("routes.tls.internal", "resolver internal-ca"),
        ("routes.tcp.internal", "22 on ssh"),
        ("routes.tcp.external", "22 on ssh-public"),
        ("readiness.resolver", "192.0.2.53:53"),
        ("readiness.port", "443"),
        ("readiness.caFiles", "/secrets/internal-ca/ca.crt"),
        ("readiness.insecureTLS", "false"),
        ("readiness.timeouts.tls", "10"),
        ("readiness.schedule.interval", "300"),
        ("readiness.schedule.maxBackoff", "120"),
        ("log.level", "debug"),
        ("log.format", "json"),
        ("dns.ttlSeconds", "60"),
        ("coredns.server", "192.0.2.53:1053"),
        ("coredns.zones", "home.example.com"),
        ("coredns.tsig.keyName", "homie-key.example.com"),
        ("coredns.tsig.secretFile", "/secrets/coredns/tsig.key (set)"),
        ("coredns.timeoutSeconds", "10"),
        ("mikrotik.url", "https://192.0.2.1"),
        ("mikrotik.caFile", "/secrets/mikrotik/ca.crt"),
        ("mikrotik.usernameFile", "/secrets/mikrotik/username (set)"),
        ("mikrotik.passwordFile", "/secrets/mikrotik/password (set)"),
        ("mikrotik.timeoutSeconds", "15"),
        ("ui.port", "8081"),
        ("ui.path", "/homie/"),
        ("ui.settings", "true"),
    ] {
        assert_eq!(get(key), Some(value), "{key}");
    }

    // In the order of the file.
    let keys = keys(&rows);
    let at = |key: &str| keys.iter().position(|k| *k == key).expect("a row");
    assert!(at("clusterId") < at("routes.renderer"));
    assert!(at("routes.tcp.external") < at("readiness.resolver"));
    assert!(at("readiness.schedule.maxBackoff") < at("log.level"));
    assert!(at("dns.ttlSeconds") < at("coredns.server"));
    assert!(at("coredns.timeoutSeconds") < at("mikrotik.url"));
    assert!(at("mikrotik.timeoutSeconds") < at("ui.port"));
}

#[test]
fn a_section_that_is_absent_has_no_row() {
    let rows = rows::config(&parsed(PLAIN, ""));
    assert_eq!(
        keys(&rows),
        [
            "clusterId",
            "driftIntervalSeconds",
            "concurrency",
            "internalVip",
            "routes.renderer",
            "routes.entryPoints.internal",
            "routes.entryPoints.external",
            "log.level",
            "log.format",
            "dns.ttlSeconds",
        ]
    );
}

#[test]
fn the_answer_is_an_object_of_pairs() {
    let json = serde_json::to_value(rows::config(&parsed(PLAIN, ""))).expect("plain data");
    assert_eq!(
        json["config"][0],
        serde_json::json!(["clusterId", "home-1"])
    );
    assert_eq!(
        json["config"][3],
        serde_json::json!(["internalVip", "192.0.2.10"])
    );
}
