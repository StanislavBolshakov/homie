use crate::config::{EntryPoints, Renderer, RoutesConfig, RoutesError, TlsConfig, TlsMode};
use crate::model::Scope;

fn parse(yaml: &str) -> RoutesConfig {
    serde_saphyr::from_str(yaml).expect("the routes section parses")
}

fn refused(yaml: &str) -> String {
    serde_saphyr::from_str::<RoutesConfig>(yaml)
        .expect_err("must not parse")
        .to_string()
}

const EXAMPLE: &str = "
entryPoints: { internal: private, external: public }
tls:
  internal: { secretName: wildcard-home-example-com }
  external: { resolver: letsencrypt }
";

fn example() -> RoutesConfig {
    RoutesConfig {
        renderer: Renderer::Traefik,
        entry_points: EntryPoints {
            internal: "private".to_owned(),
            external: "public".to_owned(),
        },
        tls: TlsConfig {
            internal: Some(TlsMode::secret_name("wildcard-home-example-com")),
            external: Some(TlsMode::resolver("letsencrypt")),
        },
        tcp: Default::default(),
    }
}

#[test]
fn the_example_section_parses() {
    assert_eq!(parse(EXAMPLE), example());
    parse(EXAMPLE).validate().expect("the example is valid");
}

#[test]
fn block_flow_or_mixed_it_is_the_same_configuration() {
    let block = "
entryPoints:
  internal: private
  external: public
tls:
  internal:
    secretName: wildcard-home-example-com
  external:
    resolver: letsencrypt
";
    let flow = "
{ entryPoints: { internal: private, external: public }, tls: { internal: { secretName: wildcard-home-example-com }, external: { resolver: letsencrypt } } }
";
    assert_eq!(parse(block), example());
    assert_eq!(parse(flow), example());
}

#[test]
fn the_renderer_defaults_to_traefik_and_tls_to_plain_http() {
    let config = parse("entryPoints: { internal: private, external: public }");
    assert_eq!(config.renderer, Renderer::Traefik);
    assert_eq!(config.tls, TlsConfig::default());
    assert_eq!(config.tls.get(Scope::Internal), None);
    assert_eq!(config.tls.get(Scope::External), None);
    assert_eq!(config.entry_points.get(Scope::Internal), "private");
    assert_eq!(config.entry_points.get(Scope::External), "public");
}

#[test]
fn the_only_renderer_is_traefik() {
    assert_eq!(Renderer::default(), Renderer::Traefik);
    let error = refused("renderer: gateway-api\nentryPoints: { internal: a, external: b }");
    assert!(error.contains("traefik"), "{error}");
}

#[test]
fn every_tls_mode_parses() {
    let config = parse(
        "entryPoints: { internal: a, external: b }\ntls:\n  internal: { default: true }\n  external: { secretName: cert }",
    );
    assert_eq!(config.tls.internal, Some(TlsMode::Default));
    assert_eq!(
        config.tls.external,
        Some(TlsMode::SecretName {
            secret_name: "cert".to_owned()
        })
    );
    // One publication with TLS, the other without.
    let config =
        parse("entryPoints: { internal: a, external: b }\ntls: { external: { resolver: le } }");
    assert_eq!(config.tls.internal, None);
    assert_eq!(config.tls.external, Some(TlsMode::resolver("le")));
}

#[test]
fn an_unknown_key_is_refused() {
    for yaml in [
        "entryPoints: { internal: a, external: b, extra: c }",
        "traefik: {}\nentryPoints: { internal: a, external: b }",
        "entryPoints: { internal: a, external: b }\ntls: { internal: { certResolver: le } }",
        "entryPoints: { internal: a, external: b }\ntls: { global: true }",
    ] {
        assert!(refused(yaml).contains("unknown field"), "{yaml}");
    }
}

#[test]
fn equal_entry_points_are_refused() {
    let config = parse("entryPoints: { internal: web, external: web }");
    assert_eq!(
        config.validate().unwrap_err().to_string(),
        RoutesError::EqualEntryPoints("web".to_owned()).to_string()
    );
    assert!(
        RoutesError::EqualEntryPoints("web".to_owned())
            .to_string()
            .contains("must differ")
    );
}

#[test]
fn an_entry_point_has_a_name() {
    for name in ["", "with space", "with.dot", "with/slash", "по-русски"] {
        let config = parse(&format!(
            "entryPoints: {{ internal: \"{name}\", external: b }}"
        ));
        assert_eq!(
            config.validate().unwrap_err().to_string(),
            RoutesError::InvalidEntryPoint(name.to_owned()).to_string(),
            "{name:?}"
        );
    }
    parse("entryPoints: { internal: web-secure_1, external: web }")
        .validate()
        .expect("letters, digits, `-` and `_`");
}

/// The message of a refused configuration. The YAML reader prefixes it with
/// the position; a TLS rule is reported without one, which is what the test is after.
fn refusal(yaml: &str) -> String {
    serde_saphyr::from_str::<RoutesConfig>(yaml)
        .expect_err("must not parse")
        .to_string()
}

fn refuses_with(yaml: &str, expected: &RoutesError) {
    let message = refusal(yaml);
    let wanted = expected.to_string();
    assert!(
        message.contains(&wanted),
        "{yaml}: expected {wanted:?}, got {message:?}"
    );
}

fn tls(internal_or_external: &str, mode: &str) -> String {
    format!(
        "entryPoints: {{ internal: a, external: b }}\ntls: {{ {internal_or_external}: {mode} }}"
    )
}

#[test]
fn a_tls_mode_is_exactly_one_key() {
    refuses_with(
        &tls("internal", "{ secretName: x, resolver: y }"),
        &RoutesError::AmbiguousTlsMode,
    );
    refuses_with(&tls("internal", "{}"), &RoutesError::AmbiguousTlsMode);
    let block = "entryPoints: { internal: a, external: b }\ntls:\n  internal:\n    resolver: le\n    default: true\n";
    refuses_with(block, &RoutesError::AmbiguousTlsMode);
}

#[test]
fn a_tls_mode_needs_its_name() {
    refuses_with(
        &tls("internal", "{ secretName: \"\" }"),
        &RoutesError::EmptyTlsName("secretName"),
    );
    let block =
        "entryPoints: { internal: a, external: b }\ntls:\n  external:\n    resolver: \"\"\n";
    refuses_with(block, &RoutesError::EmptyTlsName("resolver"));
}

#[test]
fn default_accepts_only_true() {
    refuses_with(
        &tls("external", "{ default: false }"),
        &RoutesError::DefaultMustBeTrue,
    );
}

#[test]
fn a_configuration_built_by_hand_is_validated_too() {
    let mut config = example();
    config.tls.internal = Some(TlsMode::secret_name(""));
    assert_eq!(
        config.validate().unwrap_err().to_string(),
        RoutesError::EmptyTlsName("secretName").to_string()
    );
    config.tls.internal = Some(TlsMode::resolver(""));
    assert_eq!(
        config.validate().unwrap_err().to_string(),
        RoutesError::EmptyTlsName("resolver").to_string()
    );
    config.tls.internal = Some(TlsMode::Default);
    config
        .validate()
        .expect("the default certificate needs no name");
}
