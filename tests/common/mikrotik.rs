//! A provider for the stand-in of RouterOS: the certificates of the fixture,
//! a router with a certificate the fixture signed, the files of the
//! credentials, the section of the configuration.

use std::net::Ipv4Addr;
use std::path::PathBuf;
use std::sync::OnceLock;

use base64::Engine;
use homie::config::MikroTikConfig;
use homie::model::{Hostname, Owner};
use homie::planner::dns::Decision;
use homie::providers::ProviderError;
use homie::providers::mikrotik::MikroTik;

use super::Fixture;
use super::router::{PASSWORD, Router, USER};

/// The internal VIP of the tests.
pub const VIP: Ipv4Addr = Ipv4Addr::new(192, 0, 2, 10);
/// Another address, for a replacement.
pub const OTHER: Ipv4Addr = Ipv4Addr::new(192, 0, 2, 11);

/// The certificates and the files of the credentials. One per test binary:
/// the files of the fixture have one place.
pub struct Lab {
    /// The fixture of certificates; its directory holds the files of the
    /// credentials.
    fixture: &'static Fixture,
    /// For `127.0.0.1`, signed by the CA of the fixture.
    router_cert: (PathBuf, PathBuf),
}

impl Lab {
    /// The lab of this test binary, made once: the fixture of certificates
    /// and the certificate of the router.
    pub fn shared() -> &'static Self {
        static LAB: OnceLock<Lab> = OnceLock::new();
        LAB.get_or_init(|| {
            let fixture = super::fixture();
            std::fs::write(fixture.dir().join("username"), format!("{USER}\n")).unwrap();
            std::fs::write(fixture.dir().join("password"), format!("{PASSWORD}\n")).unwrap();
            let router_cert = super::router::certificate(fixture.dir());
            Self {
                fixture,
                router_cert,
            }
        })
    }

    /// A router of this test, on a port of its own.
    pub async fn router(&self) -> Router {
        Router::start(&self.router_cert).await
    }

    /// The `mikrotik` section for a router at `url`. Without `ca_file`, only
    /// the system roots are trusted, and the certificate of the router is not.
    pub fn section(&self, url: &str, timeout: u64, ca_file: bool) -> MikroTikConfig {
        let dir = self.fixture.dir();
        let ca = if ca_file {
            format!("caFile: '{}'\n", self.fixture.ca.display())
        } else {
            String::new()
        };
        serde_saphyr::from_str(&format!(
            "url: '{url}'\n{ca}usernameFile: '{}'\npasswordFile: '{}'\ntimeoutSeconds: {timeout}\n",
            dir.join("username").display(),
            dir.join("password").display(),
        ))
        .unwrap()
    }

    /// A provider for the router.
    pub fn provider(&self, router: &Router, timeout: u64) -> MikroTik {
        MikroTik::new(&self.section(&router.url(), timeout, true), 300)
            .expect("the provider starts")
    }

    /// The `Authorization` the router must see: HTTP Basic of the user.
    pub fn authorization() -> String {
        format!(
            "Basic {}",
            base64::engine::general_purpose::STANDARD.encode(format!("{USER}:{PASSWORD}"))
        )
    }
}

/// An Exposure, by the UID of its object.
pub fn owner(uid: &str) -> Owner {
    Owner {
        cluster: "home-1".to_owned(),
        namespace: "git".to_owned(),
        name: "git".to_owned(),
        uid: uid.to_owned(),
    }
}

/// A name of the tests.
pub fn hostname(label: &str) -> Hostname {
    Hostname::parse(&format!("{label}.home.example.com")).unwrap()
}

/// Reconciles one name, as the controller does.
pub async fn reconcile(
    provider: &MikroTik,
    label: &str,
    uid: &str,
    desired: Option<Ipv4Addr>,
) -> Result<(Decision, bool), ProviderError> {
    provider
        .reconcile(
            &owner(uid),
            &hostname(label),
            desired
                .map(|address| vec![std::net::IpAddr::V4(address)])
                .as_deref(),
        )
        .await
}
