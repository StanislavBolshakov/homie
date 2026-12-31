use std::net::Ipv4Addr;
use std::time::Duration;

use crate::config::{Config, ConfigError, DnsError, MAX_CLUSTER_ID, RoutesConfig, RoutesError};

fn parse(yaml: &str) -> Config {
    serde_saphyr::from_str(yaml).expect("the configuration parses")
}

fn refused(yaml: &str) -> String {
    serde_saphyr::from_str::<Config>(yaml)
        .expect_err("must not parse")
        .to_string()
}

const BASE: &str = "clusterId: home-1\ninternalVip: 192.0.2.10\nroutes: { entryPoints: { internal: private, external: public } }\n";

const EXAMPLE: &str = "
clusterId: home-1
internalVip: 192.0.2.10
routes:
  entryPoints: { internal: private, external: public }
  tls: { internal: { resolver: internal-ca } }
";

fn example() -> Config {
    Config {
        cluster_id: "home-1".to_owned(),
        drift_interval_seconds: 600,
        concurrency: 4,
        internal_vip: Ipv4Addr::new(192, 0, 2, 10),
        routes: RoutesConfig {
            renderer: crate::config::Renderer::Traefik,
            entry_points: crate::config::EntryPoints {
                internal: "private".to_owned(),
                external: "public".to_owned(),
            },
            tls: crate::config::TlsConfig {
                internal: Some(crate::config::TlsMode::resolver("internal-ca")),
                external: None,
            },
            tcp: Default::default(),
        },
        readiness: None,
        log: crate::config::LogConfig::default(),
        dns: crate::config::DnsConfig::default(),
        coredns: None,
        mikrotik: None,
        ui: None,
    }
}

#[test]
fn the_example_configuration_parses_with_its_defaults() {
    let config = parse(EXAMPLE);
    assert_eq!(config, example());
    config.validate().expect("the example is valid");
}

#[test]
fn the_optional_parts_have_defaults() {
    assert_eq!(example().drift_interval_seconds, 600);
    assert_eq!(example().concurrency, 4);
    assert!(example().readiness.is_none());
    assert!(example().coredns.is_none());
    assert!(example().mikrotik.is_none());
    assert!(example().ui.is_none());
    assert_eq!(example().dns.ttl_seconds, 300);
    assert_eq!(example().log.level, crate::config::Level::Info);
    assert_eq!(example().log.format, crate::config::Format::Text);
}

#[test]
fn the_ui_section_is_read_and_its_rules_are_the_rules_of_the_whole() {
    let config = parse(&format!("{BASE}ui: {{ settings: true }}\n"));
    assert_eq!(
        config.ui,
        Some(crate::config::UiConfig {
            settings: true,
            ..crate::config::UiConfig::default()
        })
    );
    config.validate().expect("valid");
    let refused = parse(&format!("{BASE}ui: {{ path: homie }}\n")).validate();
    assert!(matches!(
        refused,
        Err(ConfigError::Ui(crate::config::UiError::BadPath(_)))
    ));
}

#[test]
fn every_section_can_be_written() {
    let config = parse(
        "
clusterId: home-1
driftIntervalSeconds: 120
concurrency: 8
internalVip: 192.0.2.10
log: { level: debug, format: json }
routes: { entryPoints: { internal: private, external: public } }
readiness: { resolver: '192.0.2.53:53', insecureTLS: false }
dns: { ttlSeconds: 60 }
coredns:
  server: '192.0.2.53:1053'
  zones: [home.example.com]
  tsig: { keyName: homie-key.example.com, secretFile: /secrets/coredns/tsig.key }
mikrotik:
  url: https://203.0.113.254
  usernameFile: /secrets/mikrotik/username
  passwordFile: /secrets/mikrotik/password
",
    );
    assert_eq!(config.drift_interval_seconds, 120);
    assert_eq!(config.concurrency, 8);
    assert!(!config.readiness.as_ref().unwrap().insecure_tls);
    assert_eq!(config.dns.ttl_seconds, 60);
    assert_eq!(config.coredns_timeout(), Duration::from_secs(10));
    assert_eq!(config.mikrotik_timeout(), Duration::from_secs(15));
    config.validate().expect("valid");
}

#[test]
fn unknown_keys_are_refused_at_every_level() {
    assert!(refused(&format!("{BASE}extra: 1\n")).contains("extra"));
    assert!(
        refused(&format!(
            "{BASE}routes: {{ entryPoints: {{ internal: a, external: b }}, sidecar: true }}\n"
        ))
        .contains("sidecar")
    );
    assert!(
        refused(&format!(
            "{BASE}readiness: {{ resolver: '192.0.2.53:53', disableTLSVerify: true }}\n"
        ))
        .contains("disableTLSVerify")
    );
    assert!(refused(&format!("{BASE}log: {{ level: info, colour: true }}\n")).contains("colour"));
    assert!(refused(&format!("{BASE}dns: {{ ttl: 60 }}\n")).contains("ttl"));
    assert!(refused(&format!("{BASE}coredns: {{ server: '192.0.2.53:1053', zones: [home.example.com], tsig: {{ keyName: k, secretFile: /k, algorithm: hmac-sha512 }} }}\n")).contains("algorithm"));
    // A credential in the configuration, instead of a file, is refused.
    let router = format!(
        "{BASE}mikrotik: {{ url: 'https://192.0.2.1', username: admin, usernameFile: /u, passwordFile: /p }}\n"
    );
    assert!(refused(&router).contains("username"));
    assert!(
        refused(&format!(
            "{BASE}mikrotik: {{ url: 'https://192.0.2.1', usernameFile: /u, password: x }}\n"
        ))
        .contains("password")
    );
    assert!(refused(&format!("{BASE}coredns: {{ server: '192.0.2.53:1053', zones: [home.example.com], tsig: {{ keyName: k, secret: x }} }}\n")).contains("secret"));
}

#[test]
fn a_missing_key_is_refused() {
    assert!(refused("clusterId: home-1").contains("internalVip"));
    assert!(
        refused("internalVip: 192.0.2.10\nroutes: { entryPoints: { internal: a, external: b } }")
            .contains("clusterId")
    );
}

#[test]
fn the_cluster_id_names_the_owner_in_every_marker() {
    let mut config = example();
    config.cluster_id = String::new();
    assert!(matches!(config.validate(), Err(ConfigError::ClusterId(_))));
    config.cluster_id = "eu/home".to_owned();
    assert!(matches!(config.validate(), Err(ConfigError::ClusterId(_))));
    config.cluster_id = "home 1".to_owned();
    config.validate().expect("a space is allowed");
    // Every marker of every record carries it, and a marker has a bound:
    // 63 characters, as a label of DNS.
    config.cluster_id = "c".repeat(MAX_CLUSTER_ID + 1);
    assert!(matches!(config.validate(), Err(ConfigError::ClusterId(_))));
    config.cluster_id = "c".repeat(MAX_CLUSTER_ID);
    config.validate().expect("the bound itself is allowed");
}

#[test]
fn a_controller_that_would_never_run_again_is_refused() {
    let mut config = example();
    config.drift_interval_seconds = 0;
    assert!(matches!(
        config.validate(),
        Err(ConfigError::ZeroDriftInterval)
    ));
    config.drift_interval_seconds = 600;
    config.concurrency = 0;
    assert!(matches!(
        config.validate(),
        Err(ConfigError::ZeroConcurrency)
    ));
}

#[test]
fn the_sections_are_checked_with_the_whole() {
    let mut config = example();
    config.routes.entry_points.external = "private".to_owned();
    assert!(matches!(
        config.validate(),
        Err(ConfigError::Routes(
            crate::config::RoutesError::EqualEntryPoints(_)
        ))
    ));
    config = example();
    config.dns.ttl_seconds = 0;
    assert!(matches!(
        config.validate(),
        Err(ConfigError::Dns(DnsError::ZeroTtl))
    ));
    config = example();
    config.readiness = Some(crate::config::ReadinessConfig {
        resolver: "192.0.2.53:53".parse().expect("an address"),
        port: 0,
        ca_files: Vec::new(),
        insecure_tls: false,
        timeouts: crate::config::Timeouts::default(),
        schedule: crate::config::Schedule::default(),
    });
    assert!(matches!(
        config.validate(),
        Err(ConfigError::Readiness(
            crate::config::ReadinessError::PortZero
        ))
    ));
}

#[test]
fn the_unspecified_address_is_no_vip() {
    let mut config = example();
    config.internal_vip = Ipv4Addr::UNSPECIFIED;
    assert!(matches!(
        config.validate(),
        Err(ConfigError::UnspecifiedVip(Ipv4Addr::UNSPECIFIED))
    ));
}

#[test]
fn a_multicast_address_is_no_vip() {
    let mut config = example();
    // The first address of the range of multicast.
    config.internal_vip = Ipv4Addr::new(224, 0, 0, 1);
    assert!(matches!(
        config.validate(),
        Err(ConfigError::MulticastVip(address))
            if address == Ipv4Addr::new(224, 0, 0, 1)
    ));
}

#[test]
fn the_broadcast_address_is_no_vip() {
    let mut config = example();
    config.internal_vip = Ipv4Addr::BROADCAST;
    assert!(matches!(
        config.validate(),
        Err(ConfigError::BroadcastVip(Ipv4Addr::BROADCAST))
    ));
}

#[test]
fn a_unicast_address_still_loads_as_the_vip() {
    let config = parse(BASE);
    config
        .validate()
        .expect("a unicast address is the target of the records");
    assert_eq!(config.internal_vip, Ipv4Addr::new(192, 0, 2, 10));
}

/// The sections of the two providers, written without the key of the
/// timeout, so that the serde default of each is read.
const COREDNS_SECTION: &str = "
coredns:
  server: '192.0.2.53:1053'
  zones: [home.example.com]
  tsig: { keyName: homie-key.example.com, secretFile: /k }
";

const MIKROTIK_SECTION: &str = "
mikrotik: { url: 'https://203.0.113.254', usernameFile: /u, passwordFile: /p }
";

#[test]
fn the_fallback_of_the_timeouts_is_the_serde_default() {
    // Without the sections, the fallback of the Option is read.
    let config = parse(BASE);
    assert_eq!(
        config.coredns_timeout(),
        Duration::from_secs(crate::config::coredns::default_timeout()),
        "the fallback of coredns_timeout"
    );
    assert_eq!(
        config.mikrotik_timeout(),
        Duration::from_secs(crate::config::mikrotik::default_timeout()),
        "the fallback of mikrotik_timeout"
    );
    // With the section and without the key, the serde default is read: the
    // same value as the fallback.
    let coredns = parse(&format!("{BASE}{COREDNS_SECTION}"));
    assert_eq!(coredns.coredns_timeout(), config.coredns_timeout());
    let mikrotik = parse(&format!("{BASE}{MIKROTIK_SECTION}"));
    assert_eq!(mikrotik.mikrotik_timeout(), config.mikrotik_timeout());
}

#[test]
fn the_https_port_is_the_one_the_active_check_connects_to() {
    // 443 when no check is configured, as the check itself would assume.
    assert_eq!(parse(BASE).https_port(), 443);
    let other = parse(&format!(
        "{BASE}readiness: {{ resolver: 192.0.2.53:53, port: 8443 }}\n"
    ));
    assert_eq!(other.https_port(), 8443);
}

#[test]
fn no_tcp_entry_point_listens_on_the_https_port() {
    let routes = "routes: { entryPoints: { internal: private, external: public }, tcp: { internal: [{ port: 443, entryPoint: ssh }] } }\n";
    let yaml = format!("clusterId: home-1\ninternalVip: 192.0.2.10\n{routes}");
    assert_eq!(
        parse(&yaml).validate().unwrap_err().to_string(),
        ConfigError::Routes(RoutesError::HttpsPort(443)).to_string()
    );
    // With the check on another port, 443 is a port like any other.
    let yaml = format!("{yaml}readiness: {{ resolver: 192.0.2.53:53, port: 8443 }}\n");
    parse(&yaml).validate().expect("valid");
    // The section of the routes is validated as a whole, on the file.
    let routes = "routes: { entryPoints: { internal: private, external: public }, tcp: { internal: [{ port: 22, entryPoint: private }] } }\n";
    let yaml = format!("clusterId: home-1\ninternalVip: 192.0.2.10\n{routes}");
    assert_eq!(
        parse(&yaml).validate().unwrap_err().to_string(),
        ConfigError::Routes(RoutesError::TcpOnHttpsEntryPoint("private".to_owned())).to_string()
    );
}
