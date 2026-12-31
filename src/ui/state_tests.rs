use std::time::Duration;

use kube::runtime::reflector::store::Writer;
use kube::runtime::watcher::Event;

use crate::api::{Exposure, ExposureSpec, Publication, ServiceRef, SpecHostname};
use crate::config::Config;
use crate::ui::state::{Body, Snapshot};

fn config() -> Config {
    serde_saphyr::from_str(
        "clusterId: home-1\ninternalVip: 192.0.2.10\nroutes: { entryPoints: { internal: private, external: public } }\nui: {}\n",
    )
    .expect("the configuration parses")
}

/// The Exposure `git` of a Service, published inside, with no status.
fn exposure() -> Exposure {
    Exposure::new(
        "git",
        ExposureSpec {
            service_ref: Some(ServiceRef {
                name: "forgejo".to_owned(),
                port: 3000,
            }),
            address: None,
            addresses: None,
            routes: None,
            internal: Publication {
                enabled: true,
                hostnames: vec![SpecHostname::new("git.example.com")],
            },
            external: Default::default(),
        },
    )
}

#[test]
fn a_body_is_known_by_its_bytes() {
    let one = Body::json(&1);
    let same = Body::json(&1);
    let other = Body::json(&2);
    assert_eq!(one.etag, same.etag);
    assert_ne!(one.etag, other.etag);
    assert_eq!(one.bytes.as_ref(), b"1");
    // A quoted tag.
    assert_eq!(one.etag.len(), 18);
    assert!(one.etag.starts_with('"') && one.etag.ends_with('"'));
    let page = Body::fixed(b"<html></html>");
    assert_eq!(page.bytes.as_ref(), b"<html></html>");
    assert_ne!(page.etag, other.etag);
}

#[tokio::test]
async fn the_state_is_built_again_at_most_once_a_second() {
    let config = config();
    let mut writer = Writer::<Exposure>::new(());
    let store = writer.as_reader();
    let snapshot = Snapshot::default();

    let empty = snapshot.get(&config, &store);
    assert_eq!(
        empty.bytes.as_ref(),
        br#"{"settings":false,"exposures":[]}"#
    );

    // The store changes: less than a second after, the body built before is
    // answered.
    writer.apply_watcher_event(&Event::Apply(exposure()));
    let again = snapshot.get(&config, &store);
    assert_eq!(again.etag, empty.etag);

    tokio::time::sleep(Duration::from_millis(1100)).await;
    let built = snapshot.get(&config, &store);
    assert_ne!(built.etag, empty.etag);
    let text = String::from_utf8_lossy(&built.bytes).into_owned();
    assert!(text.contains(r#""name":"git""#), "{text}");
    assert!(text.contains(r#""state":"pending""#), "{text}");

    // And it holds for another second.
    let held = snapshot.get(&config, &store);
    assert_eq!(held.etag, built.etag);
}
