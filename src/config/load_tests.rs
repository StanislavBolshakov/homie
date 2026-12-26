use std::path::{Path, PathBuf};

use crate::config::Config;
use crate::config::load::{LoadError, load, path};

const VALID: &str = "
clusterId: home-1
internalVip: 192.0.2.10
routes: { entryPoints: { internal: private, external: public } }
";

fn given(arguments: &[&str]) -> Option<PathBuf> {
    path(arguments.iter().map(|argument| argument.to_string()))
}

#[test]
fn the_config_flag_names_the_file() {
    assert_eq!(
        given(&["--config", "homie.yaml"]),
        Some(PathBuf::from("homie.yaml"))
    );
    assert_eq!(
        given(&["--verbose", "--config", "/etc/homie/config.yaml"]),
        Some(PathBuf::from("/etc/homie/config.yaml"))
    );
}

#[test]
fn without_the_flag_and_a_file_there_is_no_path() {
    assert_eq!(given(&[]), None);
    assert_eq!(given(&["homie.yaml"]), None);
    assert_eq!(given(&["--config"]), None);
    assert_eq!(given(&["-c", "homie.yaml"]), None);
}

/// A file of this test. It is removed when the test ends.
struct Scratch(PathBuf);

impl Scratch {
    fn new(name: &str, text: &str) -> Self {
        let dir =
            std::env::var_os("CARGO_TARGET_TMPDIR").map_or_else(std::env::temp_dir, PathBuf::from);
        std::fs::create_dir_all(&dir).expect("the directory for temporary files");
        let file = dir.join(name);
        std::fs::write(&file, text).expect("the file is written");
        Self(file)
    }

    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

#[test]
fn a_valid_file_is_read_and_checked() {
    let file = Scratch::new("homie-load-valid.yaml", VALID);
    let config = load(file.path()).expect("the file is read");
    assert_eq!(config.cluster_id, "home-1");
}

#[test]
fn a_missing_file_says_which() {
    let missing = std::env::temp_dir().join("homie-load-missing.yaml");
    match load(&missing) {
        Err(LoadError::Read { path, .. }) => assert_eq!(path, missing.display().to_string()),
        other => panic!("expected a read error, got {other:?}"),
    }
    let error = load(&missing).expect_err("the file does not exist");
    assert!(
        error.to_string().contains("homie-load-missing.yaml"),
        "{error}"
    );
}

#[test]
fn a_file_that_is_not_yaml_or_not_the_configuration_does_not_parse() {
    let file = Scratch::new("homie-load-parse.yaml", "clusterId: [unclosed");
    match load(file.path()) {
        Err(LoadError::Parse { path, .. }) => assert!(path.ends_with("homie-load-parse.yaml")),
        other => panic!("expected a parse error, got {other:?}"),
    }
    let file = Scratch::new(
        "homie-load-unknown.yaml",
        &format!("{VALID}\nsidecar: true\n"),
    );
    assert!(matches!(load(file.path()), Err(LoadError::Parse { .. })));
}

#[test]
fn a_key_written_twice_is_refused() {
    let file = Scratch::new(
        "homie-load-duplicate.yaml",
        &format!("{VALID}concurrency: 4\nconcurrency: 8\n"),
    );
    assert!(matches!(load(file.path()), Err(LoadError::Parse { .. })));
}

#[test]
fn a_file_that_breaks_a_rule_is_refused_with_the_rule() {
    let file = Scratch::new(
        "homie-load-invalid.yaml",
        &VALID.replace("home-1", "eu/home-1"),
    );
    match load(file.path()) {
        Err(LoadError::Invalid { source, .. }) => {
            assert!(matches!(*source, crate::config::ConfigError::ClusterId(_)));
        }
        other => panic!("expected an invalid configuration, got {other:?}"),
    }
}

#[test]
fn a_parsed_configuration_is_checked_before_it_is_run() {
    let mut config: Config = serde_saphyr::from_str(VALID).expect("the configuration parses");
    config.validate().expect("the example is valid");
    config.cluster_id = String::new();
    assert!(config.validate().is_err());
}
