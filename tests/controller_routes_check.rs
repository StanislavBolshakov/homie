//! The active check of an Exposure with several routes, and the conflicts of
//! a TCP port. The servers are those of this process.

mod common;

use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use common::fake_api::{FakeApi, Kind};
use common::fixture;
use common::pass::{
    self, Caches, HOST, condition, config_with, context_on, exposure, exposure_with_routes,
    exposure_with_routes_on, held, pass, requests, route_object, route_status, service,
    ssh_service, stored, tcp,
};
use common::{
    DnsAnswer, OTHER_HOSTNAME, VIP, dns_server, dns_server_that, response, server_config,
    tls_server,
};
use homie::api::Exposure;
use homie::api::conditions::reason;
use kube::Resource;
use serde_json::{Value, json};
use tokio::net::TcpListener;

/// The port the test listens on for the TCP route: an unprivileged one,
/// below the range the kernel hands out.
// The tests run at once, and each listens on a port of its own.
const SSH_PORT: u16 = 2222;
const SSH_PORT_AGAIN: u16 = 2223;
const QUIET_PORT: u16 = 2299;

/// The `readiness` section: short bounds.
fn readiness(resolver: SocketAddr, port: u16, ca_files: &[PathBuf], insecure: bool) -> String {
    let cas = ca_files
        .iter()
        .map(|path| format!("'{}'", path.display()))
        .collect::<Vec<_>>()
        .join(", ");
    format!(
        "readiness:\n  resolver: '{resolver}'\n  port: {port}\n  caFiles: [{cas}]\n  insecureTLS: {insecure}\n  timeouts: {{ dns: 2, tcp: 2, tls: 2, http: 2, endpoints: 2 }}\n"
    )
}

/// Something that takes connections on the port of the TCP route, as the
/// entry point would.
async fn ssh_listener(port: u16) {
    let listener = TcpListener::bind((VIP, port))
        .await
        .unwrap_or_else(|error| panic!("port {port} is free for the test: {error}"));
    tokio::spawn(async move {
        while let Ok((stream, _)) = listener.accept().await {
            drop(stream);
        }
    });
}

/// An EndpointSlice of `git/forgejo-ssh` with one endpoint, ready or not.
fn slice(ready: bool) -> Value {
    json!({
        "apiVersion": "discovery.k8s.io/v1",
        "kind": "EndpointSlice",
        "metadata": {
            "name": "forgejo-ssh-abc",
            "namespace": "git",
            "labels": { "kubernetes.io/service-name": "forgejo-ssh" },
        },
        "addressType": "IPv4",
        "endpoints": [{ "addresses": ["192.0.2.1"], "conditions": { "ready": ready } }],
    })
}

fn about(left: Option<Duration>, seconds: u64) -> bool {
    let right = Duration::from_secs(seconds);
    left.is_some_and(|left| left <= right && right - left < Duration::from_secs(1))
}

#[tokio::test]
async fn a_tcp_route_is_ready_when_the_entry_point_takes_the_connection_and_an_endpoint_is_ready() {
    let api = FakeApi::start().await;
    let resolver = dns_server(DnsAnswer::Address(VIP)).await;
    let entry = tls_server(
        server_config(&fixture().cert),
        response("200 OK", &["Content-Type: text/plain"], "Forgejo\n"),
    )
    .await;
    ssh_listener(SSH_PORT).await;
    api.put(Kind::EndpointSlice, "git", "forgejo-ssh-abc", slice(true));
    let exposure = exposure_with_routes_on(&[HOST], &[], SSH_PORT, entry.port());
    stored(&api, &exposure);
    let ctx = context_on(
        config_with(
            &tcp(SSH_PORT, "ssh"),
            Some(&readiness(
                resolver,
                entry.port(),
                &[fixture().ca.clone()],
                false,
            )),
        ),
        &api,
        &Caches::with_services(&[service(), ssh_service()]),
        false,
    )
    .await;

    let again = pass(&ctx, &exposure).await;
    assert!(about(again.after, 300), "{:?}", again.after);
    let status = pass::status(&api);
    let web = route_status(&status, "web");
    assert_eq!((web.ready, web.reason.as_str()), (true, reason::SERVED));
    let ssh = route_status(&status, "ssh");
    assert_eq!((ssh.ready, ssh.reason.as_str()), (true, "Connected"));
    assert!(
        ssh.message
            .contains("accepts a connection on port 2222, and 1 endpoint of the Service is ready"),
        "{}",
        ssh.message
    );
    let internal = condition(&status, "InternalRouteReady");
    assert_eq!(
        (internal.status.as_str(), internal.reason.as_str()),
        ("True", reason::ALL_READY)
    );
    // The endpoints were read, for the Service of the route.
    let sent = api.sent();
    let read = sent
        .iter()
        .find(|sent| sent.path.ends_with("endpointslices"))
        .expect("the endpoints are read");
    assert!(
        read.query.contains("service-name%3Dforgejo-ssh"),
        "{}",
        read.query
    );
}

#[tokio::test]
async fn a_tcp_route_whose_service_has_no_ready_endpoint_is_not_ready() {
    let api = FakeApi::start().await;
    let resolver = dns_server(DnsAnswer::Address(VIP)).await;
    let entry = tls_server(
        server_config(&fixture().cert),
        response("200 OK", &["Content-Type: text/plain"], "Forgejo\n"),
    )
    .await;
    ssh_listener(SSH_PORT_AGAIN).await;
    api.put(Kind::EndpointSlice, "git", "forgejo-ssh-abc", slice(false));
    let exposure = exposure_with_routes_on(&[HOST], &[], SSH_PORT_AGAIN, entry.port());
    stored(&api, &exposure);
    let ctx = context_on(
        config_with(
            &tcp(SSH_PORT_AGAIN, "ssh"),
            Some(&readiness(
                resolver,
                entry.port(),
                &[fixture().ca.clone()],
                false,
            )),
        ),
        &api,
        &Caches::with_services(&[service(), ssh_service()]),
        false,
    )
    .await;

    let again = pass(&ctx, &exposure).await;
    // The route that fails is asked again after its backoff, and never
    // sooner than the minimum interval; the one that is served after the
    // interval.
    assert!(about(again.after, 30), "{:?}", again.after);
    let status = pass::status(&api);
    let ssh = route_status(&status, "ssh");
    assert_eq!(
        (ssh.ready, ssh.reason.as_str()),
        (false, "NoReadyEndpoints")
    );
    assert!(
        ssh.message
            .ends_with("the Service git/forgejo-ssh has not one endpoint ready out of 1"),
        "{}",
        ssh.message
    );
    assert!(route_status(&status, "web").ready);
    let internal = condition(&status, "InternalRouteReady");
    assert_eq!(
        (internal.status.as_str(), internal.reason.as_str()),
        ("False", "NoReadyEndpoints")
    );

    // No slice at all: the Service has no endpoint. A controller that
    // remembers nothing asks at once.
    api.remove(Kind::EndpointSlice, "git", "forgejo-ssh-abc");
    let again = context_on(
        config_with(
            &tcp(SSH_PORT_AGAIN, "ssh"),
            Some(&readiness(
                resolver,
                entry.port(),
                &[fixture().ca.clone()],
                false,
            )),
        ),
        &api,
        &Caches::with_services(&[service(), ssh_service()]),
        false,
    )
    .await;
    pass(&again, &held(&api)).await;
    let status = pass::status(&api);
    let line = route_status(&status, "ssh");
    assert_eq!(
        (line.ready, line.reason.as_str()),
        (false, "NoReadyEndpoints")
    );
    assert!(
        line.message
            .ends_with("the Service git/forgejo-ssh has no endpoint"),
        "{}",
        line.message
    );
}

#[tokio::test]
async fn a_tcp_route_nobody_listens_on_is_refused() {
    let api = FakeApi::start().await;
    let resolver = dns_server(DnsAnswer::Address(VIP)).await;
    let entry = tls_server(
        server_config(&fixture().cert),
        response("200 OK", &["Content-Type: text/plain"], "Forgejo\n"),
    )
    .await;
    api.put(Kind::EndpointSlice, "git", "forgejo-ssh-abc", slice(true));
    let exposure = exposure_with_routes_on(&[HOST], &[], QUIET_PORT, entry.port());
    stored(&api, &exposure);
    let ctx = context_on(
        config_with(
            &tcp(QUIET_PORT, "ssh"),
            Some(&readiness(
                resolver,
                entry.port(),
                &[fixture().ca.clone()],
                false,
            )),
        ),
        &api,
        &Caches::with_services(&[service(), ssh_service()]),
        false,
    )
    .await;

    pass(&ctx, &exposure).await;
    let status = pass::status(&api);
    let ssh = route_status(&status, "ssh");
    assert_eq!((ssh.ready, ssh.reason.as_str()), (false, "TcpRefused"));
    // The endpoints are not read: the connection said enough.
    assert!(
        !api.sent()
            .iter()
            .any(|sent| sent.path.ends_with("endpointslices")),
        "the endpoints are read only after a connection"
    );
}

/// An older Exposure with a TCP route on 22, in the cache of the controller.
fn older(caches: &mut Caches) -> Exposure {
    let mut older = exposure_with_routes(&["other.example.com"], &[]);
    older.meta_mut().name = Some("other".to_owned());
    older.meta_mut().uid = Some("uid-2".to_owned());
    caches.exposure(&older);
    older
}

#[tokio::test]
async fn a_tcp_port_an_older_exposure_publishes_is_a_conflict() {
    let api = FakeApi::start().await;
    let mut caches = Caches::with_services(&[service(), ssh_service()]);
    let older = older(&mut caches);
    let ctx = context_on(pass::config_with_tcp(None), &api, &caches, true).await;
    // This Exposure is from January; one without a time is older.
    let mut younger = exposure_with_routes(&[HOST], &[]);
    younger.meta_mut().creation_timestamp =
        Some(serde_json::from_value(json!("2026-01-02T00:00:00Z")).expect("a time"));
    stored(&api, &younger);
    pass(&ctx, &younger).await;

    assert!(route_object(&api, Kind::TcpRoute, "ssh", "internal").is_none());
    let status = pass::status(&api);
    let ssh = route_status(&status, "ssh");
    assert_eq!(
        (ssh.ready, ssh.reason.as_str()),
        (false, reason::PORT_CONFLICT)
    );
    assert_eq!(
        ssh.message,
        "port 22 is published by the older Exposure git/other, route ssh: nothing is published on it"
    );
    assert!(route_status(&status, "web").ready);
    let internal = condition(&status, "InternalRouteReady");
    assert_eq!(
        (internal.status.as_str(), internal.reason.as_str()),
        ("False", reason::PORT_CONFLICT)
    );
    let warnings = api
        .sent()
        .iter()
        .filter(|sent| sent.method == "POST" && sent.body["type"] == "Warning")
        .map(|sent| sent.body["reason"].as_str().unwrap_or("").to_owned())
        .collect::<Vec<_>>();
    assert_eq!(warnings, [reason::PORT_CONFLICT]);

    // The older one goes: the port is this Exposure's.
    caches.exposure_gone(&older);
    pass(&ctx, &held(&api)).await;
    assert!(route_object(&api, Kind::TcpRoute, "ssh", "internal").is_some());
    assert!(route_status(&pass::status(&api), "ssh").ready);
}

#[tokio::test]
async fn a_tcp_route_of_someone_else_on_the_entry_point_is_a_conflict() {
    let api = FakeApi::start().await;
    let mut caches = Caches::with_services(&[service(), ssh_service()]);
    let theirs = json!({
        "apiVersion": "traefik.io/v1alpha1",
        "kind": "IngressRouteTCP",
        "metadata": { "name": "theirs", "namespace": "tools", "uid": "route-uid" },
        "spec": { "entryPoints": ["ssh"], "routes": [{ "match": "HostSNI(`*`)" }] },
    });
    caches.tcp_route(theirs.clone());
    let ctx = context_on(pass::config_with_tcp(None), &api, &caches, false).await;
    stored(&api, &exposure_with_routes(&[HOST], &[]));
    pass(&ctx, &held(&api)).await;

    let status = pass::status(&api);
    let ssh = route_status(&status, "ssh");
    assert_eq!(
        (ssh.ready, ssh.reason.as_str()),
        (false, reason::PORT_CONFLICT)
    );
    assert_eq!(
        ssh.message,
        "the TCP route tools/theirs of someone else binds the entry point ssh, which serves port 22: nothing is published on it"
    );
    assert!(route_object(&api, Kind::TcpRoute, "ssh", "internal").is_none());
    assert!(route_status(&status, "web").ready);

    // It goes: the route is published.
    caches.tcp_route_gone(theirs);
    pass(&ctx, &held(&api)).await;
    assert!(route_object(&api, Kind::TcpRoute, "ssh", "internal").is_some());
}

#[tokio::test]
async fn the_object_of_a_route_that_became_a_conflict_goes() {
    let api = FakeApi::start().await;
    let mut caches = Caches::with_services(&[service(), ssh_service()]);
    let ctx = context_on(pass::config_with_tcp(None), &api, &caches, false).await;
    stored(&api, &exposure_with_routes(&[HOST], &[]));
    pass(&ctx, &held(&api)).await;
    assert!(route_object(&api, Kind::TcpRoute, "ssh", "internal").is_some());
    if let Some(object) = route_object(&api, Kind::TcpRoute, "ssh", "internal") {
        caches.tcp_route(object);
    }

    // An Exposure without a time is older than this one.
    let mut later = held(&api);
    later.meta_mut().creation_timestamp =
        Some(serde_json::from_value(json!("2026-01-02T00:00:00Z")).expect("a time"));
    stored(&api, &later);
    let mut rival = exposure_with_routes(&["other.example.com"], &[]);
    rival.meta_mut().name = Some("other".to_owned());
    rival.meta_mut().uid = Some("uid-2".to_owned());
    caches.exposure(&rival);
    api.clear_sent();
    pass(&ctx, &later).await;

    let wire = requests(&api.sent());
    assert!(
        wire.iter()
            .any(|line| line.starts_with("DELETE") && line.ends_with("git-ssh-internal")),
        "{wire:?}"
    );
    assert!(route_object(&api, Kind::TcpRoute, "ssh", "internal").is_none());
    let status = pass::status(&api);
    let line = route_status(&status, "ssh");
    assert_eq!(
        (line.ready, line.reason.as_str()),
        (false, reason::PORT_CONFLICT)
    );
    assert!(route_status(&pass::status(&api), "web").ready);
}

#[tokio::test]
async fn a_hostname_an_older_exposure_claims_is_said_by_every_route_and_nothing_is_checked() {
    let api = FakeApi::start().await;
    let asks = Arc::new(Mutex::new(Vec::new()));
    let seen = Arc::clone(&asks);
    let resolver = dns_server_that(move || {
        seen.lock().unwrap().push(1);
        DnsAnswer::Address(VIP)
    })
    .await;
    let entry = tls_server(
        server_config(&fixture().cert),
        response("200 OK", &["Content-Type: text/plain"], "Forgejo\n"),
    )
    .await;
    let mut caches = Caches::with_services(&[service(), ssh_service()]);
    // The older Exposure publishes `other.example.com`: what claims a name
    // is the publication, not the target.
    let mut older = exposure(&[OTHER_HOSTNAME], &[]);
    older.meta_mut().name = Some("other".to_owned());
    older.meta_mut().uid = Some("uid-2".to_owned());
    caches.exposure(&older);
    let ctx = context_on(
        config_with(
            &tcp(QUIET_PORT, "ssh"),
            Some(&readiness(
                resolver,
                entry.port(),
                &[fixture().ca.clone()],
                false,
            )),
        ),
        &api,
        &caches,
        true,
    )
    .await;
    // This Exposure is from January; one without a time is older.
    let mut younger =
        exposure_with_routes_on(&[HOST, OTHER_HOSTNAME], &[], QUIET_PORT, entry.port());
    younger.meta_mut().creation_timestamp =
        Some(serde_json::from_value(json!("2026-01-02T00:00:00Z")).expect("a time"));
    stored(&api, &younger);
    pass(&ctx, &younger).await;

    // Both objects are made, for the hostname that is free.
    let web = route_object(&api, Kind::Route, "web", "internal").expect("the HTTPS route");
    assert_eq!(web["spec"]["routes"][0]["match"], "Host(`git.example.com`)");
    assert!(route_object(&api, Kind::TcpRoute, "ssh", "internal").is_some());
    // Every route in place says the conflict, and nothing is checked.
    let status = pass::status(&api);
    let said = "other.example.com are claimed elsewhere; the other hostnames are published";
    for name in ["web", "ssh"] {
        let line = route_status(&status, name);
        assert_eq!(
            (line.ready, line.reason.as_str()),
            (false, reason::HOSTNAME_CONFLICT),
            "{name}"
        );
        assert!(line.message.ends_with(said), "{}", line.message);
    }
    let route_condition = condition(&status, "InternalRouteReady");
    assert_eq!(
        (
            route_condition.status.as_str(),
            route_condition.reason.as_str()
        ),
        ("False", reason::HOSTNAME_CONFLICT)
    );
    assert!(
        asks.lock().unwrap().is_empty(),
        "nothing is asked while a name is claimed"
    );
    let warnings = api
        .sent()
        .iter()
        .filter(|sent| sent.method == "POST" && sent.body["type"] == "Warning")
        .map(|sent| sent.body["reason"].as_str().unwrap_or("").to_owned())
        .collect::<Vec<_>>();
    assert_eq!(warnings, [reason::HOSTNAME_CONFLICT]);

    // The older one goes: both names are this Exposure's, no route says the
    // conflict, and the names are asked for.
    caches.exposure_gone(&older);
    pass(&ctx, &held(&api)).await;
    let status = pass::status(&api);
    for name in ["web", "ssh"] {
        assert_ne!(
            route_status(&status, name).reason,
            reason::HOSTNAME_CONFLICT,
            "{name}"
        );
    }
    let web = route_object(&api, Kind::Route, "web", "internal").expect("the HTTPS route");
    assert_eq!(
        web["spec"]["routes"][0]["match"],
        "Host(`git.example.com`) || Host(`other.example.com`)"
    );
    assert!(!asks.lock().unwrap().is_empty(), "the names are asked for");
}
