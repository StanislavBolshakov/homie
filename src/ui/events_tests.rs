use kube::Resource;

use crate::api::{Exposure, ExposureSpec, ServiceRef};
use crate::controller::events::{self, PROVIDER_FAILED, PUBLISHED};
use crate::ui::events as listed;

/// An emitter whose server is not there: every event fails to be written
/// and is logged, and the ring holds it all the same. Its Exposure is
/// `tools/git`.
fn emitter() -> events::Emitter {
    let client = kube::Client::try_from(kube::Config::new(
        "http://127.0.0.1:9".parse().expect("an address"),
    ))
    .expect("a client");
    events::Emitter::new(client, None, true)
}

fn exposure() -> Exposure {
    let mut exposure = Exposure::new(
        "git",
        ExposureSpec {
            service_ref: Some(ServiceRef {
                name: "forgejo".to_owned(),
                port: 3000,
            }),
            address: None,
            addresses: None,
            routes: None,
            internal: Default::default(),
            external: Default::default(),
        },
    );
    exposure.meta_mut().namespace = Some("tools".to_owned());
    exposure
}

#[tokio::test]
async fn the_events_come_newest_first_with_their_type_and_their_time() {
    let emitter = emitter();
    let exposure = exposure();
    emitter
        .normal(&exposure, PUBLISHED, "every requested part is ready")
        .await;
    emitter
        .warning(&exposure, PROVIDER_FAILED, "CoreDNS: no answer")
        .await;
    let events = listed::events(&emitter.ring());
    assert_eq!(events.events.len(), 2);
    let newest = &events.events[0];
    assert_eq!(
        (
            newest.id,
            newest.kind,
            newest.reason.as_str(),
            newest.message.as_str(),
            newest.object.as_str(),
        ),
        (
            2,
            "Warning",
            PROVIDER_FAILED,
            "CoreDNS: no answer",
            "tools/git"
        )
    );
    assert_eq!(events.events[1].kind, "Normal");
    assert_eq!(events.events[1].at.len(), 20);
    assert!(events.events[1].at.ends_with('Z'));

    // As JSON: the keys the pages read.
    let json = serde_json::to_value(&events).expect("plain data");
    assert_eq!(json["events"][0]["type"], "Warning");
    assert_eq!(json["events"][0]["object"], "tools/git");
    assert_eq!(json["events"][0]["id"], 2);
    assert_eq!(
        json["events"][1]["message"],
        "every requested part is ready"
    );
}

#[tokio::test]
async fn a_ring_nobody_wrote_to_lists_nothing() {
    let events = listed::events(&crate::controller::events::Ring::default());
    assert!(events.events.is_empty());
    assert_eq!(
        serde_json::to_value(&events).expect("plain data"),
        serde_json::json!({ "events": [] })
    );
}
