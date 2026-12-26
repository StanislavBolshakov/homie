//! `providers::start`: what the sections construct, and what an error of the
//! start means for the provider behind it and for the other one.

use std::path::{Path, PathBuf};

use crate::config::Config;
use crate::providers::{Dns, StartError};

const BASE: &str = "clusterId: home-1\ninternalVip: 192.0.2.10\nroutes: { entryPoints: { internal: private, external: public } }\n";

/// A directory of this run for the files of the test.
struct Scratch(PathBuf);

impl Scratch {
    fn new(name: &str) -> Self {
        let dir = std::env::var_os("CARGO_TARGET_TMPDIR")
            .map_or_else(std::env::temp_dir, PathBuf::from)
            .join(format!("homie-providers-start-{name}"));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }

    fn write(&self, file: &str, text: &str) {
        std::fs::write(self.0.join(file), text).unwrap();
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn config(dir: &Path, coredns: bool, mikrotik: bool) -> Config {
    let mut yaml = BASE.to_owned();
    if coredns {
        yaml.push_str(&format!(
            "coredns:\n  server: '192.0.2.53:1053'\n  zones: [home.example.com]\n  tsig: {{ keyName: homie-key.example.com, secretFile: '{}' }}\n",
            dir.join("tsig.key").display()
        ));
    }
    if mikrotik {
        yaml.push_str(&format!(
            "mikrotik:\n  url: https://192.0.2.254\n  usernameFile: '{}'\n  passwordFile: '{}'\n",
            dir.join("username").display(),
            dir.join("password").display()
        ));
    }
    serde_saphyr::from_str(&yaml).unwrap()
}

/// Credentials for the router that every test of the file can use.
fn credentials(scratch: &Scratch) {
    scratch.write("username", "homie\n");
    scratch.write("password", "a-password-of-the-test\n");
}

#[tokio::test]
async fn a_section_that_is_absent_constructs_no_provider() {
    let scratch = Scratch::new("absent");
    let config = config(&scratch.0, false, false);
    let dns = crate::providers::start(&config).expect("nothing to start");
    assert!(
        dns.is_empty(),
        "a provider that is off starts no task and sends no packet"
    );
}

#[tokio::test]
async fn coredns_is_started_before_mikrotik() {
    let scratch = Scratch::new("both");
    scratch.write("tsig.key", "i9M+00yrECfVZG2qCjr4mPpaGim/Bq+IWMiNrLjUO4Y=\n");
    credentials(&scratch);
    let config = config(&scratch.0, true, true);
    let dns = crate::providers::start(&config).expect("both start");
    assert_eq!(dns.len(), 2);
    assert!(matches!(dns[0], Dns::CoreDns(_)), "CoreDNS first");
    assert!(matches!(dns[1], Dns::MikroTik(_)), "MikroTik second");
}

#[tokio::test]
async fn an_error_of_the_start_stops_the_controller_and_names_no_secret() {
    let scratch = Scratch::new("broken");
    credentials(&scratch);
    // The file of the key holds nothing readable as base64.
    scratch.write("tsig.key", "this-is-not-the-secret-it-holds\n");
    let section = config(&scratch.0, true, true);
    let error = match crate::providers::start(&section) {
        Err(error) => error,
        Ok(_) => panic!("the key is not base64"),
    };
    assert!(matches!(error, StartError::CoreDns(_)), "{error}");
    assert!(
        !error
            .to_string()
            .contains("this-is-not-the-secret-it-holds"),
        "the message of an error never carries what a secret file holds"
    );

    // A file of the credentials that is missing stops the start as well.
    let scratch = Scratch::new("missing");
    scratch.write("tsig.key", "i9M+00yrECfVZG2qCjr4mPpaGim/Bq+IWMiNrLjUO4Y=\n");
    scratch.write("password", "a-password-of-the-test\n");
    let section = config(&scratch.0, true, true);
    let error = match crate::providers::start(&section) {
        Err(error) => error,
        Ok(_) => panic!("the file of the username is missing"),
    };
    assert!(matches!(error, StartError::MikroTik(_)), "{error}");
    assert!(
        !error.to_string().contains("a-password-of-the-test"),
        "the message of an error never carries a credential"
    );
}
