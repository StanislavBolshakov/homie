use std::time::Duration;

use crate::config::{ReadinessConfig, ReadinessError, Schedule, Timeouts};
use crate::readiness::Stage;

fn parse(yaml: &str) -> ReadinessConfig {
    serde_saphyr::from_str(yaml).expect("the readiness section parses")
}

fn with(schedule: Schedule) -> ReadinessConfig {
    let mut config = parse("resolver: 192.0.2.53:53");
    config.schedule = schedule;
    config
}

const EXAMPLE: &str = "
resolver: 192.0.2.53:53
port: 443
caFiles: [/secrets/internal-ca/ca.crt]
timeouts: { dns: 5, tcp: 5, tls: 10, http: 10 }
schedule: { interval: 300, minInterval: 30, backoff: 5, maxBackoff: 120 }
";

#[test]
fn the_example_section_parses() {
    let config = parse(EXAMPLE);
    assert_eq!(config.resolver.to_string(), "192.0.2.53:53");
    assert_eq!(config.port, 443);
    assert_eq!(
        config.ca_files,
        [std::path::PathBuf::from("/secrets/internal-ca/ca.crt")]
    );
    assert_eq!(
        config.timeouts,
        Timeouts {
            dns: 5,
            tcp: 5,
            tls: 10,
            http: 10,
            endpoints: 5,
        }
    );
    assert_eq!(
        config.schedule,
        Schedule {
            interval: 300,
            min_interval: 30,
            backoff: 5,
            max_backoff: 120
        }
    );
    config.validate().expect("the example is valid");
}

#[test]
fn insecure_tls_is_off_unless_written() {
    assert!(!parse("resolver: 192.0.2.53:53").insecure_tls);
    let mut config = parse("resolver: 192.0.2.53:53\ninsecureTLS: true");
    assert!(config.insecure_tls);
    config.validate().expect("valid on its own");
    // CAs to trust in a section that verifies nothing is a contradiction.
    config.ca_files.push("ca.crt".into());
    assert_eq!(
        config.validate().unwrap_err().to_string(),
        ReadinessError::CaFilesWithInsecureTls.to_string()
    );
}

#[test]
fn a_bare_section_gets_the_defaults() {
    // An IPv6 address is a flow sequence to YAML unless it is quoted.
    let config = parse("resolver: \"[2001:db8::53]:53\"");
    assert_eq!(config.resolver.to_string(), "[2001:db8::53]:53");
    assert_eq!(config.port, 443);
    assert!(config.ca_files.is_empty());
    assert_eq!(config.timeouts, Timeouts::default());
    assert_eq!(config.schedule, Schedule::default());
    config.validate().expect("the defaults are valid");
}

#[test]
fn timeouts_are_per_stage() {
    let timeouts = Timeouts {
        dns: 1,
        tcp: 2,
        tls: 3,
        http: 4,
        endpoints: 5,
    };
    assert_eq!(timeouts.get(Stage::Dns), Duration::from_secs(1));
    assert_eq!(timeouts.get(Stage::Tcp), Duration::from_secs(2));
    assert_eq!(timeouts.get(Stage::Tls), Duration::from_secs(3));
    assert_eq!(timeouts.get(Stage::Http), Duration::from_secs(4));
    assert_eq!(timeouts.get(Stage::Endpoints), Duration::from_secs(5));
    assert_eq!(Stage::Dns.as_str(), "dns");
}

#[test]
fn schedule_converts_to_durations() {
    let schedule = with(Schedule {
        interval: 600,
        min_interval: 60,
        backoff: 5,
        max_backoff: 300,
    })
    .schedule;
    assert_eq!(schedule.interval(), Duration::from_secs(600));
    assert_eq!(schedule.min_interval(), Duration::from_secs(60));
    assert_eq!(schedule.backoff_base(), Duration::from_secs(5));
    assert_eq!(schedule.backoff_max(), Duration::from_secs(300));
}

#[test]
fn the_stages_are_ordered() {
    assert!(Stage::Dns < Stage::Tcp && Stage::Tcp < Stage::Tls && Stage::Tls < Stage::Http);
}

#[test]
fn an_unknown_key_is_refused() {
    for yaml in [
        "resolver: 192.0.2.53:53\ninterval: 300",
        "resolver: 192.0.2.53:53\ntimeouts: { dns: 5, handshake: 5 }",
        "resolver: 192.0.2.53:53\nschedule: { backoff: 5, jitter: true }",
        "port: 443",
        "resolver: 192.0.2.53",
    ] {
        assert!(
            serde_saphyr::from_str::<ReadinessConfig>(yaml).is_err(),
            "{yaml}"
        );
    }
}

#[test]
fn port_zero_is_refused() {
    assert_eq!(
        parse("resolver: 192.0.2.53:53\nport: 0")
            .validate()
            .unwrap_err()
            .to_string(),
        ReadinessError::PortZero.to_string()
    );
    // No server ever listens on port 0: the check would fail on every stage.
    assert_eq!(
        parse("resolver: 192.0.2.53:0")
            .validate()
            .unwrap_err()
            .to_string(),
        ReadinessError::ResolverPortZero.to_string()
    );
}

#[test]
fn a_zero_timeout_is_refused() {
    assert_eq!(
        parse("resolver: 192.0.2.53:53\ntimeouts: { tls: 0 }")
            .validate()
            .unwrap_err()
            .to_string(),
        ReadinessError::ZeroTimeout("tls").to_string()
    );
}

#[test]
fn a_zero_bound_on_the_endpoints_is_refused_too() {
    // The read of the endpoints of a TCP route is a stage, bounded like the others.
    assert_eq!(
        parse(
            "resolver: 192.0.2.53:53
timeouts: { endpoints: 0 }"
        )
        .validate()
        .unwrap_err()
        .to_string(),
        ReadinessError::ZeroTimeout("endpoints").to_string()
    );
}

#[test]
fn a_schedule_that_spins_or_stalls_is_refused() {
    let valid = Schedule {
        interval: 300,
        min_interval: 30,
        backoff: 5,
        max_backoff: 120,
    };
    with(valid.clone()).validate().expect("valid");
    for schedule in [
        Schedule {
            backoff: 0,
            ..valid.clone()
        },
        Schedule {
            backoff: 121,
            ..valid.clone()
        },
        Schedule {
            min_interval: 0,
            ..valid.clone()
        },
        Schedule {
            interval: 29,
            ..valid.clone()
        },
    ] {
        assert_eq!(
            with(schedule.clone()).validate().unwrap_err().to_string(),
            ReadinessError::InvalidSchedule.to_string(),
            "{schedule:?}"
        );
    }
}
