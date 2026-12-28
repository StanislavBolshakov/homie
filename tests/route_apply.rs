//! The apply of a route: server-side, forced, and never over somebody
//! else's object.
//!
//! A route of a previous life of the Exposure is adopted: the apply carries
//! the identity of the current object. A route that is not ours is reported
//! as a conflict of the name, and no request touches it.

mod common;

use ::kube::Resource;
use common::fake_api::{FakeApi, Kind};
use homie::api::{Exposure, ExposureSpec, Publication, ServiceRef, SpecHostname, to_model};
use homie::config::{EntryPoints, Renderer, RoutesConfig, TlsConfig, TlsMode};
use homie::model::Scope;
use homie::providers::route::reconcile;
use homie::providers::route::{Change, kube};
use homie::renderer::traefik;
use homie::renderer::{ANNOTATION_OWNER, LABEL_MANAGED_BY, LABEL_SCOPE, MANAGED_BY};
use serde_json::{Value, json};

const HOSTS: [&str; 1] = ["git.example.com"];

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

fn model() -> homie::model::ExposureModel {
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
                hostnames: HOSTS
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

fn desired() -> Value {
    let model = model();
    let publication = model.publication(Scope::Internal).unwrap();
    serde_json::to_value(traefik::render_route(&model, publication, &routes())).unwrap()
}

fn live(desired: &Value) -> Value {
    let mut live = desired.clone();
    live["metadata"]["uid"] = json!("route-uid");
    live["metadata"]["resourceVersion"] = json!("12");
    live["metadata"]["creationTimestamp"] = json!("2026-01-01T00:00:00Z");
    live
}

#[tokio::test]
async fn the_apply_is_server_side_and_forced() {
    let api = FakeApi::start().await;
    let model = model();
    let publication = model.publication(Scope::Internal).unwrap();
    let change = reconcile(
        &api.client(),
        &kube::api_resource(),
        &model,
        publication,
        &routes(),
    )
    .await
    .expect("a route without a live object is created");
    assert_eq!(change, Change::Create);
    let writes = api.writes(Kind::Route);
    assert_eq!(writes.len(), 1);
    assert_eq!(writes[0].method, "PATCH");
    assert_eq!(writes[0].content_type, "application/apply-patch+yaml");
    // The stand-in records the query as it is on the wire, with the empty
    // pair the client puts first.
    assert_eq!(
        writes[0].query.trim_start_matches('&'),
        "force=true&fieldManager=homie"
    );
}

#[tokio::test]
async fn a_route_of_a_previous_life_is_adopted() {
    // The route is ours by the label, and it carries the identity of a UID
    // that is gone: the Exposure was deleted and written again. The apply
    // brings both the annotation and the owner reference to the current object.
    let api = FakeApi::start().await;
    let mut old = live(&desired());
    old["metadata"]["annotations"][ANNOTATION_OWNER] = json!("home-1/git/git/old-uid");
    old["metadata"]["ownerReferences"][0]["uid"] = json!("old-uid");
    api.put(Kind::Route, "git", "git-internal", old);
    let model = model();
    let publication = model.publication(Scope::Internal).unwrap();
    let change = reconcile(
        &api.client(),
        &kube::api_resource(),
        &model,
        publication,
        &routes(),
    )
    .await
    .expect("a route of HOMIE is adopted, not a conflict");
    assert_eq!(change, Change::Update);
    let writes = api.writes(Kind::Route);
    assert_eq!(writes.len(), 1);
    assert_eq!(
        writes[0].body["metadata"]["annotations"][ANNOTATION_OWNER],
        json!("home-1/git/git/uid-1")
    );
    assert_eq!(
        writes[0].body["metadata"]["ownerReferences"][0]["uid"],
        json!("uid-1")
    );
}

#[tokio::test]
async fn a_route_that_is_as_desired_is_not_sent() {
    let api = FakeApi::start().await;
    api.put(Kind::Route, "git", "git-internal", live(&desired()));
    let model = model();
    let publication = model.publication(Scope::Internal).unwrap();
    let change = reconcile(
        &api.client(),
        &kube::api_resource(),
        &model,
        publication,
        &routes(),
    )
    .await
    .expect("the route is read");
    assert_eq!(change, Change::InSync);
    assert!(
        api.writes(Kind::Route).is_empty(),
        "nothing leaves the pod when the object is as desired"
    );
}

#[tokio::test]
async fn a_route_at_the_name_that_is_not_ours_is_a_conflict_and_not_written() {
    let api = FakeApi::start().await;
    let mut theirs = live(&desired());
    theirs["metadata"]["labels"]
        .as_object_mut()
        .unwrap()
        .remove(LABEL_MANAGED_BY);
    theirs["metadata"]["labels"][LABEL_SCOPE] = json!("internal");
    api.put(Kind::Route, "git", "git-internal", theirs);
    let model = model();
    let publication = model.publication(Scope::Internal).unwrap();
    let error = reconcile(
        &api.client(),
        &kube::api_resource(),
        &model,
        publication,
        &routes(),
    )
    .await
    .expect_err("a route without the label is foreign");
    assert!(!error.is_retryable());
    assert_eq!(error.reason(), "ObjectNameConflict");
    assert!(api.writes(Kind::Route).is_empty());
}

#[tokio::test]
async fn the_route_that_is_written_is_the_route_that_was_rendered() {
    // The live object is never mixed into the apply: the server-side apply
    // of the rendered object is all that HOMIE says.
    let api = FakeApi::start().await;
    let model = model();
    let publication = model.publication(Scope::Internal).unwrap();
    reconcile(
        &api.client(),
        &kube::api_resource(),
        &model,
        publication,
        &routes(),
    )
    .await
    .expect("the route is applied");
    let writes = api.writes(Kind::Route);
    assert_eq!(writes[0].body, desired());
    assert_eq!(
        writes[0].body["metadata"]["labels"][LABEL_MANAGED_BY],
        json!(MANAGED_BY)
    );
}

#[tokio::test]
async fn an_apply_the_api_server_refuses_keeps_its_class() {
    let api = FakeApi::start().await;
    let model = model();
    let publication = model.publication(Scope::Internal).unwrap();
    // A 422: the object as asked for cannot be stored. Asking again says
    // the same thing.
    api.refuse_routes(Some(422));
    let error = reconcile(
        &api.client(),
        &kube::api_resource(),
        &model,
        publication,
        &routes(),
    )
    .await
    .expect_err("a refusal is an error");
    assert!(!error.is_retryable(), "a 422 does not mend itself");
    assert_eq!(error.reason(), "Failed");
    assert!(api.get(Kind::Route, "git", "git-internal").is_none());
    // A 500: the server had a bad moment. The next pass asks again.
    api.refuse_routes(Some(500));
    let error = reconcile(
        &api.client(),
        &kube::api_resource(),
        &model,
        publication,
        &routes(),
    )
    .await
    .expect_err("a failure of the server is an error");
    assert!(error.is_retryable(), "a 500 may be mended by the next pass");
}
