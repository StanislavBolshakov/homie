use crate::config::{CoreDnsConfig, CoreDnsError, Zone};
use crate::model::Hostname;

fn parse(yaml: &str) -> CoreDnsConfig {
    serde_saphyr::from_str(yaml).expect("the coredns section parses")
}

const EXAMPLE: &str = "
server: 192.0.2.53:1053
zones: [home.example.com]
tsig: { keyName: homie-key.example.com, secretFile: /secrets/coredns/tsig.key }
";

#[test]
fn the_example_section_parses() {
    let config = parse(EXAMPLE);
    assert_eq!(config.server.to_string(), "192.0.2.53:1053");
    assert_eq!(config.zones, [Zone::parse("home.example.com").unwrap()]);
    assert_eq!(
        config.tsig.key_name,
        Zone::parse("homie-key.example.com").unwrap()
    );
    assert_eq!(
        config.tsig.secret_file,
        std::path::PathBuf::from("/secrets/coredns/tsig.key")
    );
    assert_eq!(config.timeout_seconds, 10);
    config.validate().expect("the example is valid");
}

#[test]
fn a_zone_is_a_plain_dns_name_with_or_without_its_dot() {
    assert_eq!(
        Zone::parse("home.example.com.").unwrap(),
        Zone::parse("home.example.com").unwrap()
    );
    assert_eq!(
        Zone::parse("home.example.com").unwrap().as_str(),
        "home.example.com"
    );
    assert!(Zone::parse("Home.example.com").is_err());
    assert!(Zone::parse("*.example.com").is_err());
    assert!(Zone::parse("").is_err());
    assert!(
        serde_saphyr::from_str::<Zone>("192.0.2.5").is_ok(),
        "a name of digits only is a name"
    );
    assert_eq!(Zone::parse("a.b").unwrap().to_string(), "a.b");
}

#[test]
fn the_longest_zone_that_contains_the_name_is_its_zone() {
    let zones = ["example.com", "home.example.com", "lab.home.example.com"]
        .map(|zone| Zone::parse(zone).unwrap());
    let zone = |name: &str| {
        Zone::of(&Hostname::parse(name).unwrap(), &zones).map(|zone| zone.as_str().to_owned())
    };
    assert_eq!(
        zone("git.home.example.com").as_deref(),
        Some("home.example.com")
    );
    assert_eq!(
        zone("git.lab.home.example.com").as_deref(),
        Some("lab.home.example.com")
    );
    assert_eq!(zone("example.com").as_deref(), Some("example.com"));
    assert_eq!(
        zone("home.example.com").as_deref(),
        Some("home.example.com")
    );
    assert_eq!(zone("nothome.example.com").as_deref(), Some("example.com"));
    assert_eq!(zone("git.example.org"), None);
    assert!(Zone::of(&Hostname::parse("git.example.com").unwrap(), &[]).is_none());
}

#[test]
fn a_zone_inside_another_is_a_mistake() {
    let config = |zones: &[&str]| CoreDnsConfig {
        zones: zones
            .iter()
            .map(|zone| Zone::parse(zone).unwrap())
            .collect(),
        ..parse(EXAMPLE)
    };
    assert!(
        matches!(config(&["b.example.com", "x.org", "example.com"]).validate(), Err(CoreDnsError::ZoneInsideZone(a, b)) if a.as_str() == "b.example.com" && b.as_str() == "example.com")
    );
    assert!(matches!(
        config(&["home.example.com", "home.example.com"]).validate(),
        Err(CoreDnsError::ZoneInsideZone(..))
    ));
    config(&["home.example.com", "lab.example.com"])
        .validate()
        .expect("two zones apart");
}

#[test]
fn a_provider_that_could_publish_nothing_or_wait_forever_is_refused() {
    let config = CoreDnsConfig {
        zones: Vec::new(),
        ..parse(EXAMPLE)
    };
    assert!(matches!(config.validate(), Err(CoreDnsError::NoZones)));
    let config = CoreDnsConfig {
        timeout_seconds: 0,
        ..parse(EXAMPLE)
    };
    assert!(matches!(config.validate(), Err(CoreDnsError::ZeroTimeout)));
    // Port 0 is no listener: every exchange would fail.
    let config = parse(&EXAMPLE.replace("192.0.2.53:1053", "192.0.2.53:0"));
    assert!(matches!(
        config.validate(),
        Err(CoreDnsError::ZeroServerPort)
    ));
}
