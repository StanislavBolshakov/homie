//! The plan for one route: what makes HOMIE write, and what leaves the live
//! object alone.

use kube::Resource;
use serde_json::{Value, json};

use crate::api::{Exposure, ExposureSpec, Publication, ServiceRef, SpecHostname, to_model};
use crate::config::{EntryPoints, Renderer, RoutesConfig, TlsConfig, TlsMode};
use crate::model::{ExposureModel, Scope};
use crate::providers::route::plan::{Change, is_ours, mismatch, owned_by, plan};
use crate::renderer::traefik;
use crate::renderer::{ANNOTATION_OWNER, LABEL_MANAGED_BY, LABEL_SCOPE};

const HOSTS: [&str; 2] = ["git.example.com", "git.home.example.com"];

fn routes() -> RoutesConfig {
    RoutesConfig {
        renderer: Renderer::Traefik,
        entry_points: EntryPoints {
            internal: "private".to_owned(),
            external: "public".to_owned(),
        },
        tls: TlsConfig {
            internal: Some(TlsMode::resolver("internal-ca")),
            external: None,
        },
        tcp: Default::default(),
    }
}

fn model(hostnames: &[&str]) -> ExposureModel {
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
            internal: Publication {
                enabled: true,
                hostnames: hostnames
                    .iter()
                    .map(|hostname| SpecHostname::new(*hostname))
                    .collect(),
            },
            external: Publication {
                enabled: false,
                hostnames: Vec::new(),
            },
        },
    );
    exposure.meta_mut().namespace = Some("git".to_owned());
    exposure.meta_mut().uid = Some("uid-1".to_owned());
    to_model(&exposure, "home-1").unwrap()
}

fn desired(hostnames: &[&str]) -> Value {
    let model = model(hostnames);
    let publication = model.publication(Scope::Internal).unwrap();
    serde_json::to_value(traefik::render_route(&model, publication, &routes())).unwrap()
}

/// What the API server returns for an applied object: the object, and what
/// the server adds.
fn live(desired: &Value) -> Value {
    let mut live = desired.clone();
    live["metadata"]["uid"] = json!("route-uid");
    live["metadata"]["resourceVersion"] = json!("12");
    live["metadata"]["creationTimestamp"] = json!("2026-01-01T00:00:00Z");
    live["status"] = json!({});
    live["metadata"]["managedFields"] = json!([{ "manager": "homie", "operation": "Update" }]);
    live
}

#[test]
fn without_a_live_object_the_route_is_created() {
    assert_eq!(plan(&desired(&HOSTS), None), Change::Create);
}

#[test]
fn the_same_object_is_in_sync() {
    let desired = desired(&HOSTS);
    assert_eq!(plan(&desired, Some(&live(&desired))), Change::InSync);
    assert_eq!(mismatch(&desired, &live(&desired)), None);
}

#[test]
fn a_spec_that_drifted_is_updated() {
    let wanted = desired(&HOSTS);
    let mut changed = live(&wanted);
    changed["spec"]["routes"][0]["match"] = json!("Host(`other.example.com`)");
    assert_eq!(plan(&wanted, Some(&changed)), Change::Update);
    assert_eq!(mismatch(&wanted, &changed), Some("/spec/routes"));

    let mut changed = live(&wanted);
    changed["spec"]["entryPoints"] = json!(["public"]);
    assert_eq!(mismatch(&wanted, &changed), Some("/spec/entryPoints"));

    let mut changed = live(&wanted);
    changed["spec"]["tls"] = Value::Null;
    assert_eq!(mismatch(&wanted, &changed), Some("/spec/tls"));

    assert_eq!(
        plan(&wanted, Some(&live(&desired(&["git.example.com"])))),
        Change::Update
    );
}

#[test]
fn what_others_wrote_outside_our_fields_makes_no_work() {
    let wanted = desired(&HOSTS);
    let mut touched = live(&wanted);
    touched["metadata"]["annotations"]["kubectl.kubernetes.io/last-applied-configuration"] =
        json!("{}");
    touched["metadata"]["labels"]["team"] = json!("home");
    touched["status"]["loadBalancer"] = json!({});
    assert_eq!(plan(&wanted, Some(&touched)), Change::InSync);
}

#[test]
fn an_object_that_is_not_ours_is_foreign_and_never_touched() {
    let desired = desired(&HOSTS);
    let mut foreign = live(&desired);
    foreign["metadata"]["labels"]
        .as_object_mut()
        .unwrap()
        .remove(LABEL_MANAGED_BY);
    assert!(!is_ours(&foreign));
    assert_eq!(plan(&desired, Some(&foreign)), Change::Foreign);

    let mut theirs = live(&desired);
    theirs["metadata"]["labels"][LABEL_MANAGED_BY] = json!("someone-else");
    assert!(!is_ours(&theirs));
    assert_eq!(plan(&desired, Some(&theirs)), Change::Foreign);
}

#[test]
fn our_labels_and_the_owner_must_be_ours() {
    let desired = desired(&HOSTS);
    let mut other_owner = live(&desired);
    other_owner["metadata"]["annotations"][ANNOTATION_OWNER] = json!("home-1/git/other/uid-2");
    assert_eq!(
        mismatch(&desired, &other_owner),
        Some("the owner annotation")
    );

    let mut recreated = live(&desired);
    recreated["metadata"]["ownerReferences"][0]["uid"] = json!("uid-recreated");
    assert_eq!(mismatch(&desired, &recreated), Some("the owner reference"));

    let mut relabelled = live(&desired);
    relabelled["metadata"]["labels"][LABEL_SCOPE] = json!("external");
    assert_eq!(mismatch(&desired, &relabelled), Some("the labels"));

    // The owner annotation gone is as wrong as one of somebody else.
    let mut unowned = live(&desired);
    unowned["metadata"]["annotations"]
        .as_object_mut()
        .unwrap()
        .remove(ANNOTATION_OWNER);
    assert_eq!(mismatch(&desired, &unowned), Some("the owner annotation"));
}

#[test]
fn a_route_of_homie_that_another_exposure_made_is_foreign() {
    // The object of a route of Exposure `git` may carry the name of the one
    // route of Exposure `git-ssh`. Each keeps to its own: nothing is applied
    // over the object of another Exposure, whatever its spec says.
    let desired = desired(&HOSTS);
    let mut other_owner = live(&desired);
    other_owner["metadata"]["annotations"][ANNOTATION_OWNER] = json!("home-1/git/other/uid-2");
    assert_eq!(plan(&desired, Some(&other_owner)), Change::Foreign);
    // Another cluster or namespace, no UID, or one with whitespace: all
    // somebody else.
    for identity in [
        "home-2/git/git/uid-1",
        "home-1/other/git/uid-1",
        "home-1/git/git/",
        "home-1/git/git/uid 1",
    ] {
        let mut other = live(&desired);
        other["metadata"]["annotations"][ANNOTATION_OWNER] = json!(identity);
        assert_eq!(plan(&desired, Some(&other)), Change::Foreign, "{identity}");
    }
}

#[test]
fn what_the_predecessor_made_is_adopted_and_what_names_no_owner_is_too() {
    // The Exposure was created again under the same name: the object of
    // before is updated to the identity of today, not refused.
    let desired = desired(&HOSTS);
    let mut predecessor = live(&desired);
    predecessor["metadata"]["annotations"][ANNOTATION_OWNER] = json!("home-1/git/git/uid-0");
    assert_eq!(plan(&desired, Some(&predecessor)), Change::Update);
    let mut unowned = live(&desired);
    unowned["metadata"]["annotations"] = json!({});
    assert_eq!(plan(&desired, Some(&unowned)), Change::Update);
}

#[test]
fn owned_by_tells_whose_an_object_of_homie_is() {
    let desired = desired(&HOSTS);
    let owner = model(&HOSTS).owner;
    assert!(owned_by(&live(&desired), &owner));
    let mut predecessor = live(&desired);
    predecessor["metadata"]["annotations"][ANNOTATION_OWNER] = json!("home-1/git/git/uid-0");
    assert!(
        owned_by(&predecessor, &owner),
        "the predecessor is the same Exposure"
    );
    let mut unowned = live(&desired);
    unowned["metadata"]["annotations"] = json!({});
    assert!(
        owned_by(&unowned, &owner),
        "no annotation names nobody else"
    );
    let mut other = live(&desired);
    other["metadata"]["annotations"][ANNOTATION_OWNER] = json!("home-1/git/other/uid-2");
    assert!(!owned_by(&other, &owner));
    // Without the label it is not HOMIE's, whatever the annotation says.
    let mut foreign = live(&desired);
    foreign["metadata"]["labels"]
        .as_object_mut()
        .unwrap()
        .remove(LABEL_MANAGED_BY);
    assert!(!owned_by(&foreign, &owner));
}

#[test]
fn absent_and_null_are_the_same_thing() {
    let model = model(&HOSTS);
    let publication = model.publication(Scope::Internal).unwrap();
    let plain = serde_json::to_value(traefik::render_route(
        &model,
        publication,
        &RoutesConfig {
            tls: TlsConfig::default(),
            ..routes()
        },
    ))
    .unwrap();
    assert!(plain.pointer("/spec/tls").is_none());
    let mut null_tls = live(&plain);
    null_tls["spec"]["tls"] = Value::Null;
    assert_eq!(plan(&plain, Some(&null_tls)), Change::InSync);
}

#[test]
fn a_null_at_any_depth_is_what_the_server_dropped() {
    // The default certificate is an empty block of TLS. A field of it that
    // another manager dropped by setting it to null is the same thing.
    let model = model(&HOSTS);
    let publication = model.publication(Scope::Internal).unwrap();
    let default_tls = serde_json::to_value(traefik::render_route(
        &model,
        publication,
        &RoutesConfig {
            tls: TlsConfig {
                internal: Some(TlsMode::Default),
                external: None,
            },
            ..routes()
        },
    ))
    .unwrap();
    assert_eq!(default_tls.pointer("/spec/tls"), Some(&json!({})));
    let mut dropped = live(&default_tls);
    dropped["spec"]["tls"]["secretName"] = Value::Null;
    assert_eq!(plan(&default_tls, Some(&dropped)), Change::InSync);
    // The Service of the rule dropped to null is the list gone: a drift.
    let wanted = desired(&HOSTS);
    let mut without_service = live(&wanted);
    without_service["spec"]["routes"][0]["services"] = Value::Null;
    assert_eq!(plan(&wanted, Some(&without_service)), Change::Update);
    assert_eq!(mismatch(&wanted, &without_service), Some("/spec/routes"));
}

#[test]
fn the_same_spec_renders_the_same_object() {
    // The hostnames of the rule keep the order of the spec, and nothing
    // shuffles them: one spec gives one object, on every pass.
    let first = desired(&["b.example.com", "a.example.com", "git.example.com"]);
    let second = desired(&["b.example.com", "a.example.com", "git.example.com"]);
    assert_eq!(first, second);
    assert_eq!(
        first.pointer("/spec/routes/0/match"),
        Some(&json!(
            "Host(`b.example.com`) || Host(`a.example.com`) || Host(`git.example.com`)"
        ))
    );
}
