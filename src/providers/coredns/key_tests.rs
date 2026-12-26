//! The file of the TSIG secret: what `CoreDns::new` accepts, and what stops
//! the start. No message of an error carries the secret.

use crate::config::{CoreDnsConfig, Zone};
use crate::providers::coredns::{CoreDns, StartError};

/// A public example of a key: 32 bytes, base64.
const SECRET: &str = "i9M+00yrECfVZG2qCjr4mPpaGim/Bq+IWMiNrLjUO4Y=";

fn config(dir: &std::path::Path) -> CoreDnsConfig {
    serde_saphyr::from_str(&format!(
        "server: '192.0.2.53:1053'\nzones: [home.example.com]\ntsig: {{ keyName: homie-key.example.com, secretFile: '{}' }}\n",
        dir.join("tsig.key").display()
    ))
    .unwrap()
}

/// A directory of this run for the files of the test.
struct Scratch(std::path::PathBuf);

impl Scratch {
    fn new(name: &str) -> Self {
        let dir = std::env::var_os("CARGO_TARGET_TMPDIR")
            .map_or_else(std::env::temp_dir, std::path::PathBuf::from)
            .join(format!("homie-coredns-key-{name}"));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }

    fn write(&self, text: &str) {
        std::fs::write(self.0.join("tsig.key"), text).unwrap();
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[tokio::test]
async fn the_key_is_read_from_its_file_once_decoded() {
    let scratch = Scratch::new("read");
    scratch.write(&format!("  {SECRET}\n"));
    let provider = CoreDns::new(&config(&scratch.0), 300).expect("the key is read");
    assert_eq!(
        provider.zone_of(&crate::model::Hostname::parse("git.home.example.com").unwrap()),
        Some(&Zone::parse("home.example.com").unwrap())
    );
    assert!(
        provider
            .zone_of(&crate::model::Hostname::parse("git.example.org").unwrap())
            .is_none()
    );
}

#[tokio::test]
async fn a_file_that_is_empty_or_not_base64_or_missing_stops_the_provider() {
    let scratch = Scratch::new("broken");
    assert!(matches!(
        CoreDns::new(&config(&scratch.0), 300),
        Err(StartError::Read { .. })
    ));
    scratch.write("   \n");
    assert!(matches!(
        CoreDns::new(&config(&scratch.0), 300),
        Err(StartError::Empty(_))
    ));
    scratch.write("not base64 at all!");
    // The provider holds a key: it has no `Debug`, so the error is matched.
    let error = match CoreDns::new(&config(&scratch.0), 300) {
        Err(error) => error,
        Ok(_) => panic!("the file is not base64"),
    };
    assert!(matches!(error, StartError::NotBase64(_)));
    // The message of an error never carries the secret.
    assert!(!error.to_string().contains("not base64 at all"));
}
