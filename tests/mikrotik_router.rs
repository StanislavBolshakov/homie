//! The provider of MikroTik against a real router. Ignored by default: it
//! writes records on the router it is told of, under one name of a test.
//!
//! The router needs the HTTPS service of its REST API, a certificate the test
//! is told to trust, and the user of HOMIE, limited to the address this runs
//! from. The name of the test must be nobody's: a record is created, changed,
//! adopted, disabled and removed under it, and what a run before left there
//! with the marker of HOMIE goes first.
//!
//! ```sh
//! HOMIE_ROUTER_URL=https://192.0.2.254:8443 \
//! HOMIE_ROUTER_CA=/path/to/the-ca.crt \
//! HOMIE_ROUTER_USERNAME_FILE=/path/to/username \
//! HOMIE_ROUTER_PASSWORD_FILE=/path/to/password \
//! HOMIE_ROUTER_TEST_NAME=homie-test.home.example.com \
//! cargo test --test mikrotik_router -- --ignored --nocapture
//! ```

use std::net::{Ipv4Addr, Ipv6Addr};
use std::time::Duration;

use base64::Engine;
use homie::config::{MAX_CLUSTER_ID, MikroTikConfig};
use homie::model::{Hostname, Owner};
use homie::planner::dns::{Decision, Observed};
use homie::providers::mikrotik::{MikroTik, rest::Rest};
use homie::readiness::tls;
use reqwest::Url;
use reqwest::header::{AUTHORIZATION, HeaderMap, HeaderValue};
use serde_json::{Value, json};

/// The address the name must resolve to.
const VIP: Ipv4Addr = Ipv4Addr::new(192, 0, 2, 10);
/// Another one, for a replacement.
const OTHER: Ipv4Addr = Ipv4Addr::new(192, 0, 2, 11);
/// The address of a record of somebody else.
const FOREIGN: Ipv4Addr = Ipv4Addr::new(192, 0, 2, 99);

/// What the run is told of the router.
struct Told {
    section: MikroTikConfig,
    name: Hostname,
}

fn told() -> Told {
    let text = |key: &str| {
        std::env::var(key)
            .unwrap_or_else(|_| panic!("{key} is not set: the head of this file says how"))
    };
    let ca = std::env::var("HOMIE_ROUTER_CA")
        .map(|ca| format!("caFile: '{ca}'\n"))
        .unwrap_or_default();
    let section = serde_saphyr::from_str::<MikroTikConfig>(&format!(
        "url: '{}'\n{ca}usernameFile: '{}'\npasswordFile: '{}'\ntimeoutSeconds: 15\n",
        text("HOMIE_ROUTER_URL"),
        text("HOMIE_ROUTER_USERNAME_FILE"),
        text("HOMIE_ROUTER_PASSWORD_FILE"),
    ))
    .expect("the section of the router parses");
    let name = Hostname::parse(&text("HOMIE_ROUTER_TEST_NAME"))
        .expect("the name of the test is a hostname");
    Told { section, name }
}

/// The Exposure of the test, by the UID of its object.
fn owner(uid: &str) -> Owner {
    Owner {
        cluster: "homie-test".to_owned(),
        namespace: "homie-test".to_owned(),
        name: "router-test".to_owned(),
        uid: uid.to_owned(),
    }
}

/// The menu of the router, with the credential of the test, for what the
/// test does by hand: a record of somebody else, a record disabled.
fn by_hand(section: &MikroTikConfig) -> Rest {
    let roots = tls::load_trust_store(&section.ca_file.iter().cloned().collect::<Vec<_>>())
        .expect("the trust store loads");
    let user = std::fs::read_to_string(&section.username_file).expect("the file of the user");
    let password =
        std::fs::read_to_string(&section.password_file).expect("the file of the password");
    let mut authorization = HeaderValue::from_str(&format!(
        "Basic {}",
        base64::engine::general_purpose::STANDARD.encode(format!(
            "{}:{}",
            user.trim(),
            password.trim()
        ))
    ))
    .expect("the header of the credential");
    authorization.set_sensitive(true);
    let mut headers = HeaderMap::new();
    headers.insert(AUTHORIZATION, authorization);
    let client = reqwest::Client::builder()
        .use_preconfigured_tls(tls::client_config(roots))
        .default_headers(headers)
        .timeout(Duration::from_secs(section.timeout_seconds))
        .http1_only()
        .build()
        .expect("the client builds");
    let menu = Url::parse(&format!(
        "{}/rest/ip/dns/static",
        section.url.trim_end_matches('/')
    ))
    .expect("the menu of the records");
    Rest::new(client, menu)
}

async fn reconcile(
    provider: &MikroTik,
    name: &Hostname,
    owner: &Owner,
    desired: Option<Ipv4Addr>,
) -> (Decision, bool) {
    provider
        .reconcile(
            owner,
            name,
            desired
                .map(|address| vec![std::net::IpAddr::V4(address)])
                .as_deref(),
        )
        .await
        .expect("the provider answers")
}

async fn seen(provider: &MikroTik, name: &Hostname) -> Observed {
    provider.observe(name).await.expect("the provider observes")
}

/// The records the router keeps under a name written exactly so, picked from
/// the whole menu as the router tells it.
async fn kept(hand: &Rest, name: &str) -> Vec<Value> {
    hand.list()
        .await
        .expect("the router lists the menu")
        .into_iter()
        .filter(|record| record["name"] == name)
        .collect()
}

fn id(record: &Value) -> &str {
    record[".id"].as_str().expect("the router names an id")
}

fn is_free(observed: &Observed) -> bool {
    observed.addresses.is_empty()
        && observed.addresses_v6.is_empty()
        && observed.markers.is_empty()
        && !observed.taken
}

#[tokio::test]
#[ignore = "needs a real router: the head of this file says what it is told"]
async fn against_a_real_router_the_provider_creates_replaces_adopts_enables_and_removes() {
    let run = told();
    let name = &run.name;
    let provider = MikroTik::new(&run.section, 60).expect("the provider starts");
    let hand = by_hand(&run.section);

    // What a run before left under the name goes first.
    provider
        .reconcile(&owner("uid-before"), name, None)
        .await
        .expect("the provider answers");
    let free = seen(&provider, name).await;
    assert!(
        is_free(&free),
        "{} is not free on the router: {free:?}",
        name.as_str()
    );

    // Create.
    assert_eq!(
        reconcile(&provider, name, &owner("uid-1"), Some(VIP)).await,
        (Decision::InSync, true)
    );
    let created = Observed {
        addresses: vec![VIP],
        addresses_v6: Vec::new(),
        markers: vec![owner("uid-1").marker()],
        taken: false,
    };
    assert_eq!(seen(&provider, name).await, created);
    let records = kept(&hand, name.as_str()).await;
    assert_eq!(records.len(), 1, "one record: {records:?}");
    eprintln!(
        "the router keeps the name as {:?}, the ttl as {:?}, the id as {:?}, disabled as {:?}, dynamic as {:?}",
        records[0]["name"],
        records[0]["ttl"],
        records[0][".id"],
        records[0]["disabled"],
        records[0]["dynamic"]
    );

    // In sync: nothing is written.
    assert_eq!(
        reconcile(&provider, name, &owner("uid-1"), Some(VIP)).await,
        (Decision::InSync, false)
    );

    // Replace: the same record, with another address.
    assert_eq!(
        reconcile(&provider, name, &owner("uid-1"), Some(OTHER)).await,
        (Decision::InSync, true)
    );
    assert_eq!(seen(&provider, name).await.addresses, [OTHER]);
    assert_eq!(
        kept(&hand, name.as_str()).await.len(),
        1,
        "no second record"
    );

    // A re-creation of the Exposure: another UID adopts the record.
    assert_eq!(
        reconcile(&provider, name, &owner("uid-2"), Some(OTHER)).await,
        (Decision::InSync, true)
    );
    assert_eq!(
        seen(&provider, name).await.markers,
        [owner("uid-2").marker()]
    );

    // Disabled by hand: it answers no more, and it is enabled again.
    let ours = kept(&hand, name.as_str()).await;
    hand.patch(id(&ours[0]), &json!({ "disabled": true }))
        .await
        .expect("the record is disabled by hand");
    let disabled = Observed {
        addresses: Vec::new(),
        addresses_v6: Vec::new(),
        markers: vec![owner("uid-2").marker()],
        taken: false,
    };
    assert_eq!(seen(&provider, name).await, disabled);
    assert_eq!(
        reconcile(&provider, name, &owner("uid-2"), Some(OTHER)).await,
        (Decision::InSync, true)
    );
    assert_eq!(seen(&provider, name).await.addresses, [OTHER]);
    let enabled = kept(&hand, name.as_str()).await;
    assert_eq!(enabled.len(), 1, "still one record: {enabled:?}");
    eprintln!(
        "after the provider enabled it: disabled is {:?}",
        enabled[0]["disabled"]
    );

    // A record of somebody else next to ours: left alone, and it blocks a
    // change of the address.
    hand.put(&json!({
        "name": name.as_str(),
        "type": "A",
        "address": FOREIGN.to_string(),
        "ttl": "60",
    }))
    .await
    .expect("a record of somebody else is made by hand");
    assert_eq!(kept(&hand, name.as_str()).await.len(), 2);
    let blocked = provider
        .reconcile(&owner("uid-2"), name, Some(&[std::net::IpAddr::V4(OTHER)]))
        .await
        .expect("the provider answers");
    assert!(
        matches!(blocked, (Decision::Conflict(_), false)),
        "a record of somebody else at the name is a conflict: {blocked:?}"
    );
    let with_foreign = kept(&hand, name.as_str()).await;
    assert_eq!(with_foreign.len(), 2, "nothing was removed");
    let foreign = with_foreign
        .iter()
        .find(|record| record["address"] == FOREIGN.to_string())
        .expect("the foreign record");
    assert_eq!(foreign["comment"], Value::Null, "it carries no marker");
    hand.delete(id(foreign)).await.expect("it goes by hand");
    assert_eq!(
        kept(&hand, name.as_str()).await.len(),
        1,
        "the record of homie is as it was"
    );
    assert_eq!(seen(&provider, name).await.addresses, [OTHER]);

    // A record of somebody else under the name in upper case. The router
    // keeps a name in the case it was made in, answers a list asked for a
    // name as it is written, and matches names without regard to case all
    // the same: the record is at the name, and it blocks a change.
    let upper = name.as_str().to_ascii_uppercase();
    hand.put(&json!({
        "name": upper,
        "type": "A",
        "address": FOREIGN.to_string(),
        "ttl": "60",
    }))
    .await
    .expect("a record is made by hand under the name in upper case");
    let made = kept(&hand, &upper).await;
    assert_eq!(
        made.len(),
        1,
        "the router keeps the name in upper case: {made:?}"
    );
    let beside = Observed {
        addresses: vec![OTHER, FOREIGN],
        addresses_v6: Vec::new(),
        markers: vec![owner("uid-2").marker()],
        taken: false,
    };
    assert_eq!(
        seen(&provider, name).await,
        beside,
        "the provider sees the record, whatever the case of its name"
    );
    let refused = provider
        .reconcile(&owner("uid-2"), name, Some(&[std::net::IpAddr::V4(VIP)]))
        .await
        .expect("the provider answers");
    assert!(
        matches!(refused, (Decision::Conflict(_), false)),
        "a record of somebody else at the name, in upper case, is a conflict: {refused:?}"
    );
    let with_upper = kept(&hand, &upper).await;
    assert_eq!(with_upper.len(), 1, "nothing was touched: {with_upper:?}");
    hand.delete(id(&with_upper[0]))
        .await
        .expect("it goes by hand");
    assert_eq!(seen(&provider, name).await.addresses, [OTHER]);

    // The longest marker there can be: the cluster, the namespace and the
    // name at the bounds of the configuration and of the API, and a UID as
    // the API server gives them. The router takes it whole or refuses it.
    assert_eq!(
        reconcile(&provider, name, &owner("uid-2"), None).await,
        (Decision::InSync, true)
    );
    assert!(is_free(&seen(&provider, name).await));
    let long = Owner {
        cluster: "c".repeat(MAX_CLUSTER_ID),
        namespace: "n".repeat(63),
        name: "a".repeat(253),
        uid: "01234567-89ab-cdef-0123-456789abcdef".to_owned(),
    };
    assert_eq!(long.marker().len(), 430, "every part at its bound");
    assert_eq!(
        reconcile(&provider, name, &long, Some(VIP)).await,
        (Decision::InSync, true)
    );
    let marked = kept(&hand, name.as_str()).await;
    assert_eq!(marked.len(), 1);
    assert_eq!(
        marked[0]["comment"].as_str(),
        Some(long.marker().as_str()),
        "the router keeps the longest marker, {} characters, whole",
        long.marker().len()
    );
    assert_eq!(seen(&provider, name).await.markers, [long.marker()]);
    eprintln!(
        "the router keeps a marker of {} characters",
        long.marker().len()
    );

    // An IPv6 address: an AAAA record. The router keeps the kind with the
    // record, so a name that changes family loses its record and gets one of
    // the other kind: nothing of the old family may answer next to the new.
    const V6: Ipv6Addr = Ipv6Addr::new(0x2001, 0xdb8, 0, 0, 0, 0, 0, 10);
    assert_eq!(
        provider
            .reconcile(&long, name, Some(&[V6.into()]))
            .await
            .expect("the provider answers"),
        (Decision::InSync, true)
    );
    let aaaa = seen(&provider, name).await;
    assert!(
        aaaa.addresses.is_empty() && aaaa.addresses_v6 == [V6],
        "{aaaa:?}"
    );
    let of_v6 = kept(&hand, name.as_str()).await;
    assert_eq!(of_v6.len(), 1, "one record: {of_v6:?}");
    assert_eq!(of_v6[0]["type"], "AAAA");
    eprintln!(
        "the router keeps an AAAA record as type {:?}, address {:?}",
        of_v6[0]["type"], of_v6[0]["address"]
    );
    assert_eq!(
        provider
            .reconcile(&long, name, Some(&[V6.into()]))
            .await
            .expect("the provider answers"),
        (Decision::InSync, false),
        "in sync: nothing is written"
    );

    // Back to IPv4: the AAAA record goes, an A record comes.
    assert_eq!(
        provider
            .reconcile(&long, name, Some(&[VIP.into()]))
            .await
            .expect("the provider answers"),
        (Decision::InSync, true)
    );
    let back = seen(&provider, name).await;
    assert!(
        back.addresses == [VIP] && back.addresses_v6.is_empty(),
        "{back:?}"
    );
    assert_eq!(
        kept(&hand, name.as_str()).await.len(),
        1,
        "nothing of the other family is left"
    );

    // Remove: nothing of the test stays.
    assert_eq!(
        reconcile(&provider, name, &long, None).await,
        (Decision::InSync, true)
    );
    assert!(is_free(&seen(&provider, name).await));
    assert!(
        kept(&hand, name.as_str()).await.is_empty(),
        "nothing of the test stays on the router"
    );
}
