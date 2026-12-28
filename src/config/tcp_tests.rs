//! The `tcp` part of the `routes` section: the ports the site serves, and
//! the entry point of a route chosen from them.

use crate::config::{EntryPoints, Renderer, RoutesConfig, RoutesError, TcpConfig, TcpPort};
use crate::model::{Protocol, Scope};

fn entry(port: u16, entry_point: &str) -> TcpPort {
    TcpPort {
        port,
        entry_point: entry_point.to_owned(),
    }
}

fn parse(yaml: &str) -> RoutesConfig {
    serde_saphyr::from_str(yaml).expect("the routes section parses")
}

fn config(tcp: TcpConfig) -> RoutesConfig {
    RoutesConfig {
        renderer: Renderer::Traefik,
        entry_points: EntryPoints {
            internal: "private".to_owned(),
            external: "public".to_owned(),
        },
        tls: Default::default(),
        tcp,
    }
}

#[test]
fn the_tcp_ports_are_listed_per_publication() {
    let parsed = parse(
        "
entryPoints: { internal: private, external: public }
tcp:
  internal:
    - { port: 22, entryPoint: ssh }
    - { port: 2222, entryPoint: ssh-other }
  external:
    - { port: 22, entryPoint: ssh-public }
",
    );
    assert_eq!(
        parsed.tcp.get(Scope::Internal),
        [entry(22, "ssh"), entry(2222, "ssh-other")]
    );
    assert_eq!(parsed.tcp.get(Scope::External), [entry(22, "ssh-public")]);
    parsed.validate().expect("valid");
    // The same, in the flow style.
    let flow = parse(
        "
{ entryPoints: { internal: private, external: public }, tcp: { internal: [{ port: 22, entryPoint: ssh }, { port: 2222, entryPoint: ssh-other }], external: [{ port: 22, entryPoint: ssh-public }] } }
",
    );
    assert_eq!(flow, parsed);
    // Absent: no port serves TCP.
    let none = parse("entryPoints: { internal: private, external: public }");
    assert_eq!(none.tcp, TcpConfig::default());
    assert!(none.tcp.get(Scope::Internal).is_empty());
    none.validate().expect("valid without TCP");
}

#[test]
fn a_tcp_port_without_its_entry_point_or_with_an_unknown_key_does_not_parse() {
    assert!(
        serde_saphyr::from_str::<RoutesConfig>(
            "entryPoints: { internal: private, external: public }\ntcp: { internal: [{ port: 22 }] }"
        )
        .is_err()
    );
    assert!(
        serde_saphyr::from_str::<RoutesConfig>(
            "entryPoints: { internal: private, external: public }\ntcp: { internal: [{ port: 22, entryPoint: ssh, tls: true }] }"
        )
        .is_err()
    );
    assert!(
        serde_saphyr::from_str::<RoutesConfig>(
            "entryPoints: { internal: private, external: public }\ntcp: { everywhere: [] }"
        )
        .is_err()
    );
}

#[test]
fn the_entry_point_of_a_route_is_chosen_by_protocol_port_and_publication() {
    let site = config(TcpConfig {
        internal: vec![entry(22, "ssh")],
        external: vec![entry(22, "ssh-public")],
    });
    // HTTPS: the entry point of the publication, on the HTTPS port alone.
    assert_eq!(
        site.entry_point(Scope::Internal, Protocol::Https, 443, 443),
        Some("private")
    );
    assert_eq!(
        site.entry_point(Scope::External, Protocol::Https, 443, 443),
        Some("public")
    );
    assert_eq!(
        site.entry_point(Scope::Internal, Protocol::Https, 8443, 443),
        None,
        "no HTTPS entry point listens on 8443 here"
    );
    assert_eq!(
        site.entry_point(Scope::Internal, Protocol::Https, 8443, 8443),
        Some("private"),
        "the HTTPS port is the one the site names"
    );
    // TCP: the port listed, in its publication.
    assert_eq!(
        site.entry_point(Scope::Internal, Protocol::Tcp, 22, 443),
        Some("ssh")
    );
    assert_eq!(
        site.entry_point(Scope::External, Protocol::Tcp, 22, 443),
        Some("ssh-public")
    );
    assert_eq!(
        site.entry_point(Scope::Internal, Protocol::Tcp, 23, 443),
        None,
        "no entry point serves 23 inside"
    );
    // And the other way round: the ports an entry point serves.
    assert_eq!(site.tcp_ports(Scope::Internal, "ssh"), [22]);
    assert!(site.tcp_ports(Scope::Internal, "private").is_empty());
    assert!(site.tcp_ports(Scope::Internal, "ssh-public").is_empty());
}

#[test]
fn what_the_tcp_ports_refuse() {
    let refused = |internal: Vec<TcpPort>, external: Vec<TcpPort>| {
        config(TcpConfig { internal, external })
            .validate()
            .expect_err("contradictory")
            .to_string()
    };
    assert_eq!(
        refused(vec![entry(0, "ssh")], Vec::new()),
        RoutesError::ZeroTcpPort.to_string()
    );
    assert_eq!(
        refused(vec![entry(22, "ssh"), entry(22, "other")], Vec::new()),
        RoutesError::TcpPortTwice(22).to_string()
    );
    assert_eq!(
        refused(
            Vec::new(),
            vec![entry(22, "ssh-public"), entry(22, "other")]
        ),
        RoutesError::TcpPortTwice(22).to_string(),
        "a port is listed once per publication"
    );
    assert_eq!(
        refused(vec![entry(22, "ssh"), entry(2222, "ssh")], Vec::new()),
        RoutesError::TcpEntryPointTwice("ssh".to_owned()).to_string()
    );
    assert_eq!(
        refused(vec![entry(22, "ssh")], vec![entry(2222, "ssh")]),
        RoutesError::TcpEntryPointTwice("ssh".to_owned()).to_string(),
        "an entry point listens on one port, in one publication"
    );
    assert_eq!(
        refused(vec![entry(443, "private")], Vec::new()),
        RoutesError::TcpOnHttpsEntryPoint("private".to_owned()).to_string()
    );
    assert_eq!(
        refused(Vec::new(), vec![entry(22, "public")]),
        RoutesError::TcpOnHttpsEntryPoint("public".to_owned()).to_string()
    );
    assert_eq!(
        refused(vec![entry(22, "ssh entry")], Vec::new()),
        RoutesError::InvalidEntryPoint("ssh entry".to_owned()).to_string()
    );
    assert_eq!(
        refused(vec![entry(22, "")], Vec::new()),
        RoutesError::InvalidEntryPoint(String::new()).to_string()
    );
    // A port may serve the two publications through two entry points.
    config(TcpConfig {
        internal: vec![entry(22, "ssh")],
        external: vec![entry(22, "ssh-public")],
    })
    .validate()
    .expect("valid");
}
