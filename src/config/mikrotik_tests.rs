use crate::config::{MikroTikConfig, MikroTikError};

fn parse(yaml: &str) -> MikroTikConfig {
    serde_saphyr::from_str(yaml).expect("the mikrotik section parses")
}

fn router(url: &str) -> MikroTikConfig {
    parse(&format!(
        "url: '{url}'\nusernameFile: /secrets/mikrotik/username\npasswordFile: /secrets/mikrotik/password\n"
    ))
}

const EXAMPLE: &str = "
url: https://203.0.113.254
caFile: /secrets/mikrotik/ca.crt
usernameFile: /secrets/mikrotik/username
passwordFile: /secrets/mikrotik/password
timeoutSeconds: 15
";

#[test]
fn the_example_section_parses() {
    let config = parse(EXAMPLE);
    assert_eq!(config.url, "https://203.0.113.254");
    assert_eq!(
        config.ca_file,
        Some(std::path::PathBuf::from("/secrets/mikrotik/ca.crt"))
    );
    assert_eq!(config.timeout_seconds, 15);
    config.validate().expect("the example is valid");
    let config = router("https://192.0.2.1");
    assert_eq!(config.ca_file, None);
    assert_eq!(config.timeout_seconds, 15);
}

#[test]
fn the_router_is_reached_over_https_alone() {
    for url in ["http://192.0.2.1", "192.0.2.1", "https:/192.0.2.1"] {
        assert!(
            matches!(router(url).validate(), Err(MikroTikError::NotHttps(_))),
            "{url}"
        );
    }
    router("https://192.0.2.1:8443")
        .validate()
        .expect("a port is fine");
    router("https://router.example.com")
        .validate()
        .expect("a name is fine");
}

#[test]
fn the_scheme_is_read_in_any_case() {
    for url in ["HTTPS://192.0.2.1", "hTTps://192.0.2.1"] {
        router(url)
            .validate()
            .unwrap_or_else(|error| panic!("{url}: {error}"));
    }
}

#[test]
fn the_host_may_be_a_name_an_ipv4_or_an_ipv6_in_brackets() {
    for url in [
        "https://router.example.com",
        "https://router",
        "https://192.0.2.1",
        "https://[2001:db8::1]",
        "https://[2001:db8::1]:8729",
    ] {
        router(url)
            .validate()
            .unwrap_or_else(|error| panic!("{url}: {error}"));
    }
}

#[test]
fn a_host_that_is_neither_a_name_nor_an_address_is_refused() {
    for url in [
        "https://192.0.2.1 ",
        "https://ro uter.example.com",
        "https://router_room.example.com",
        "https://router.example.com.",
        "https://[2001:db8::1",
        "https://[192.0.2.1]",
        "https://[2001:db8::1]8729",
    ] {
        assert!(
            matches!(router(url).validate(), Err(MikroTikError::BadHost(_))),
            "{url}"
        );
    }
}

#[test]
fn a_port_that_is_not_a_number_from_1_to_65535_is_refused() {
    for url in [
        "https://192.0.2.1:",
        "https://192.0.2.1:rest",
        "https://192.0.2.1:8443:9",
        "https://192.0.2.1:0",
        "https://192.0.2.1:+8",
        "https://192.0.2.1:65536",
        "https://[2001:db8::1]:0",
    ] {
        assert!(
            matches!(router(url).validate(), Err(MikroTikError::BadPort(_))),
            "{url}"
        );
    }
}

#[test]
fn an_ipv6_literal_without_its_brackets_is_refused() {
    // The colons of the literal are read as the separator of a port, and the
    // rest of the literal is no port.
    assert!(matches!(
        router("https://2001:db8::1").validate(),
        Err(MikroTikError::BadPort(_))
    ));
}

#[test]
fn the_url_is_an_origin_and_holds_no_path() {
    for url in [
        "https://192.0.2.1/rest",
        "https://192.0.2.1/",
        "https://192.0.2.1?x=1",
        "https://192.0.2.1#x",
    ] {
        assert!(
            matches!(router(url).validate(), Err(MikroTikError::NotAnOrigin(_))),
            "{url}"
        );
    }
    assert!(matches!(
        router("https://").validate(),
        Err(MikroTikError::NoHost(_))
    ));
    assert!(matches!(
        router("https://:8443").validate(),
        Err(MikroTikError::NoHost(_))
    ));
}

#[test]
fn credentials_do_not_ride_in_the_url() {
    // A user in the URL is a credential: it is refused before any error that
    // names the URL, and the error that refuses it names none of it.
    for url in [
        "https://admin:secret@192.0.2.1",
        "https://admin@192.0.2.1",
        "https://@192.0.2.1",
        "http://admin:secret@192.0.2.1",
        "https://admin:secret@192.0.2.1/rest",
    ] {
        let error = router(url)
            .validate()
            .expect_err("a user in the URL is refused");
        assert!(
            matches!(error, MikroTikError::CredentialsInUrl),
            "{url}: {error}"
        );
        assert!(!error.to_string().contains("secret"), "{url}");
    }
}

#[test]
fn a_router_waited_on_forever_is_refused() {
    let config = MikroTikConfig {
        timeout_seconds: 0,
        ..router("https://192.0.2.1")
    };
    assert!(matches!(config.validate(), Err(MikroTikError::ZeroTimeout)));
}
