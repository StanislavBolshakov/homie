use kube::core::DynamicObject;
use kube::runtime::reflector::store::Writer;
use kube::runtime::watcher::Event;
use serde_json::json;

use crate::api::Exposure;
use crate::config::{Config, Schedule};
use crate::controller::context::{CheckKey, Context, cached_routes};
use crate::model::Scope;
use crate::providers::route;
use crate::readiness::schedule::LastCheck;

fn context() -> (Context, Writer<DynamicObject>) {
    let config: Config = serde_saphyr::from_str(
        "clusterId: home-1\ninternalVip: 192.0.2.10\nroutes: { entryPoints: { internal: private, external: public } }\n",
    )
    .expect("the configuration parses");
    let client = kube::Client::try_from(kube::Config::new(
        "http://127.0.0.1:9".parse().expect("an address"),
    ))
    .expect("a client");
    let resource = route::kube::api_resource();
    let tcp_resource = route::kube::tcp_api_resource();
    let routes = Writer::<DynamicObject>::new(resource.clone());
    let reader = routes.as_reader();
    let tcp_reader = Writer::<DynamicObject>::new(tcp_resource.clone()).as_reader();
    let context = Context::new(
        config,
        client,
        resource,
        tcp_resource,
        Writer::<Exposure>::new(()).as_reader(),
        reader,
        tcp_reader,
        Writer::<k8s_openapi::api::core::v1::Service>::new(()).as_reader(),
        None,
        Vec::new(),
        crate::controller::events::Emitter::off(),
    );
    (context, routes)
}

fn last(generation: i64, ready: bool) -> LastCheck {
    LastCheck {
        at: std::time::Instant::now(),
        generation,
        ready,
        failures: u32::from(!ready),
        reason: "Served",
        message: String::new(),
    }
}

#[tokio::test]
async fn nothing_is_remembered_before_a_check() {
    let (context, _routes) = context();
    assert!(
        context
            .last_check(&CheckKey::new("git", "git", "uid-1", Scope::Internal))
            .is_none()
    );
    assert_eq!(context.schedule(), Schedule::default());
}

#[tokio::test]
async fn a_check_is_remembered_per_publication() {
    let (context, _routes) = context();
    let inside = CheckKey::new("git", "git", "uid-1", Scope::Internal);
    let outside = CheckKey::new("git", "git", "uid-1", Scope::External);
    context.remember(inside.clone(), last(3, true));
    assert_eq!(
        context.last_check(&inside).map(|last| last.generation),
        Some(3)
    );
    assert!(context.last_check(&outside).is_none());
    context.remember(outside, last(3, false));
    context.forget("git", "other");
    assert!(context.last_check(&inside).is_some());
    context.forget("git", "git");
    assert!(context.last_check(&inside).is_none());
}

#[tokio::test]
async fn a_recreated_exposure_is_not_its_predecessor() {
    let (context, _routes) = context();
    let predecessor = CheckKey::new("git", "git", "uid-1", Scope::Internal);
    let successor = CheckKey::new("git", "git", "uid-2", Scope::Internal);
    context.remember(predecessor.clone(), last(1, true));
    // The same name, another uid: the answer of the old object does not
    // stand for the new one.
    assert!(context.last_check(&successor).is_none());
    // And the name alone forgets both: `forget` is what a deletion calls.
    context.forget("git", "git");
    assert!(context.last_check(&predecessor).is_none());
}

#[tokio::test]
async fn failures_are_counted_per_exposure_and_start_over_after_a_success() {
    let (context, _routes) = context();
    assert_eq!(context.failures("git/git"), 0);
    assert_eq!(context.failed("git/git"), 1);
    assert_eq!(context.failed("git/git"), 2);
    assert_eq!(context.failures("git/git"), 2);
    assert_eq!(context.failures("git/other"), 0);
    context.succeeded("git/git");
    assert_eq!(context.failures("git/git"), 0);
    context.failed("git/git");
    context.forget("git", "git");
    assert_eq!(context.failures("git/git"), 0);
}

#[tokio::test]
async fn a_pass_is_woken_by_the_clock_when_it_comes_when_asked_for_and_nothing_failed() {
    let (context, _routes) = context();
    let id = "git/git";
    // The first pass of an object is woken by a change.
    assert!(!context.woken_by_clock(id));
    // Asked for again in a minute: a pass before that is woken by a change.
    context.due_again(id, Some(std::time::Duration::from_secs(60)));
    assert!(!context.woken_by_clock(id));
    // At that time, by the clock.
    context.due_again(id, Some(std::time::Duration::ZERO));
    assert!(context.woken_by_clock(id));
    // Unless the pass before failed: then it is a retry.
    context.failed(id);
    assert!(!context.woken_by_clock(id));
    context.succeeded(id);
    // Only a change brings it back: never by the clock.
    context.due_again(id, None);
    assert!(!context.woken_by_clock(id));
    // For another object, nothing is known.
    assert!(!context.woken_by_clock("git/other"));
}

#[tokio::test]
async fn the_route_cache_is_read_as_plain_values() {
    let (context, mut routes) = context();
    assert!(cached_routes(&context).is_empty());
    let route = serde_json::from_value(json!({
        "apiVersion": "traefik.io/v1alpha1",
        "kind": "IngressRoute",
        "metadata": { "name": "git-internal", "namespace": "git" },
        "spec": { "routes": [] },
    }))
    .expect("a dynamic object");
    routes.apply_watcher_event(&Event::Apply(route));
    let cached = cached_routes(&context);
    assert_eq!(cached.len(), 1);
    assert_eq!(
        cached[0]
            .pointer("/metadata/name")
            .and_then(serde_json::Value::as_str),
        Some("git-internal")
    );
}
