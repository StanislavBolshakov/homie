use crate::config::{UiConfig, UiError};

#[test]
fn the_defaults_are_the_port_8081_the_root_and_no_page_of_the_configuration() {
    assert_eq!(
        serde_saphyr::from_str::<UiConfig>("{}").unwrap(),
        UiConfig {
            port: 8081,
            path: "/".to_owned(),
            settings: false,
        }
    );
    assert_eq!(
        serde_saphyr::from_str::<UiConfig>("port: 9090\npath: /homie/\nsettings: true").unwrap(),
        UiConfig {
            port: 9090,
            path: "/homie/".to_owned(),
            settings: true,
        }
    );
    UiConfig::default()
        .validate()
        .expect("the defaults are valid");
}

#[test]
fn an_unknown_key_is_refused() {
    serde_saphyr::from_str::<UiConfig>("port: 8081\nsettingsPage: true")
        .expect_err("an unknown key does not parse");
}

#[test]
fn the_port_is_a_port_and_not_the_one_of_the_endpoints() {
    assert!(matches!(
        UiConfig {
            port: 0,
            ..UiConfig::default()
        }
        .validate(),
        Err(UiError::ZeroPort)
    ));
    assert!(matches!(
        UiConfig {
            port: 8080,
            ..UiConfig::default()
        }
        .validate(),
        Err(UiError::EndpointsPort(8080))
    ));
}

#[test]
fn the_path_is_the_root_or_a_folder_that_ends_with_a_slash() {
    for path in ["/", "/homie/", "/tools/homie/", "/a-b_c/"] {
        UiConfig {
            path: path.to_owned(),
            ..UiConfig::default()
        }
        .validate()
        .unwrap_or_else(|error| panic!("{path:?} is refused: {error}"));
    }
    for path in [
        "", "homie/", "/homie", "//", "/homie//", "/a/..", "/a b/", "/a?b/", "/a#b/", "/а/", "/a/b",
    ] {
        assert!(matches!(
            UiConfig {
                path: path.to_owned(),
                ..UiConfig::default()
            }
            .validate(),
            Err(UiError::BadPath(_))
        ));
    }
}
