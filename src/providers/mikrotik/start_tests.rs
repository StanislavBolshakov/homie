//! The start of the provider: the credentials and the URL, what is read
//! once, and what stops the start.

use std::path::{Path, PathBuf};

use crate::config::MikroTikConfig;
use crate::providers::mikrotik::{MikroTik, StartError};

/// A public example of credentials, for the files of the test.
const USER: &str = "homie";
const PASSWORD: &str = "a-password-of-the-test";

fn config(dir: &Path, url: &str) -> MikroTikConfig {
    serde_saphyr::from_str(&format!(
        "url: '{url}'\nusernameFile: '{}'\npasswordFile: '{}'\n",
        dir.join("username").display(),
        dir.join("password").display()
    ))
    .unwrap()
}

/// A directory of this run for the files of the test.
struct Scratch(PathBuf);

impl Scratch {
    fn new(name: &str) -> Self {
        let dir = std::env::var_os("CARGO_TARGET_TMPDIR")
            .map_or_else(std::env::temp_dir, PathBuf::from)
            .join(format!("homie-mikrotik-start-{name}"));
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

fn path(error: &StartError) -> &str {
    match error {
        StartError::Read { path, .. } | StartError::Empty { path, .. } => path,
        other => panic!("an error about a file: {other}"),
    }
}

#[tokio::test]
async fn the_credentials_are_read_from_their_files_once_each() {
    let scratch = Scratch::new("read");
    let config = config(&scratch.0, "https://192.0.2.1");
    let missing = match MikroTik::new(&config, 300) {
        Err(error @ StartError::Read { which, .. }) => {
            assert_eq!(which, "username");
            error
        }
        Err(other) => panic!("another error: {other}"),
        Ok(_) => panic!("the file is missing"),
    };
    assert!(path(&missing).ends_with("username"));

    scratch.write("username", &format!("{USER}\n"));
    assert!(matches!(
        MikroTik::new(&config, 300),
        Err(StartError::Read {
            which: "password",
            ..
        })
    ));
    scratch.write("password", &format!("{PASSWORD}\r\n"));
    assert!(MikroTik::new(&config, 300).is_ok());
}

#[tokio::test]
async fn an_empty_file_and_plain_http_stop_the_provider() {
    let scratch = Scratch::new("broken");
    let section = config(&scratch.0, "https://192.0.2.1");
    scratch.write("username", "\n");
    scratch.write("password", PASSWORD);
    assert!(matches!(
        MikroTik::new(&section, 300),
        Err(StartError::Empty {
            which: "username",
            ..
        })
    ));

    scratch.write("username", USER);
    let error = match MikroTik::new(&config(&scratch.0, "http://192.0.2.1"), 300) {
        Err(error @ StartError::Url { .. }) => error,
        Err(other) => panic!("another error: {other}"),
        Ok(_) => panic!("plain HTTP is refused"),
    };
    assert!(
        !error.to_string().contains(PASSWORD),
        "the message of an error never carries a credential"
    );
}

#[tokio::test]
async fn the_scheme_is_read_in_any_case_as_the_configuration_reads_it() {
    let scratch = Scratch::new("scheme");
    scratch.write("username", USER);
    scratch.write("password", PASSWORD);
    for url in ["HTTPS://192.0.2.1", "hTTps://192.0.2.1"] {
        let section = config(&scratch.0, url);
        section
            .validate()
            .unwrap_or_else(|error| panic!("the configuration accepts {url}: {error}"));
        MikroTik::new(&section, 300).unwrap_or_else(|error| panic!("{url}: {error}"));
    }
}

#[tokio::test]
async fn a_ca_file_that_is_missing_stops_the_provider() {
    let scratch = Scratch::new("ca");
    scratch.write("username", USER);
    scratch.write("password", PASSWORD);
    let section: MikroTikConfig = serde_saphyr::from_str(&format!(
        "url: 'https://192.0.2.1'\ncaFile: '{}'\nusernameFile: '{}'\npasswordFile: '{}'\n",
        scratch.0.join("ca.crt").display(),
        scratch.0.join("username").display(),
        scratch.0.join("password").display(),
    ))
    .unwrap();
    match MikroTik::new(&section, 300) {
        Err(StartError::Trust(_)) => {}
        Ok(_) => panic!("the CA cannot be read, and the provider started"),
        Err(other) => panic!("another error of the start: {other}"),
    }
}
