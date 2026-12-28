use crate::api::{
    Exposure, ExposureSpec, ExposureStatus, Publication, PublishedName, ServiceRef, SpecAddress,
    SpecHostname,
};
use crate::model::Hostname;
use crate::observability::metrics::{
    self, Ended, Kind, Operation, Provider, Verdict, counted, error_kind,
};
use crate::planner::dns::Decision;
use crate::providers::ProviderError;
use crate::providers::route::Removed;
use crate::providers::route::plan::Change;
use kube::Resource as _;
use kube::runtime::reflector::store::Writer;
use kube::runtime::watcher::Event;

fn ok(decision: Decision, changed: bool) -> Result<(Decision, bool), ProviderError> {
    Ok((decision, changed))
}

#[test]
fn the_labels_are_a_fixed_set_of_lower_case_words() {
    for provider in [Provider::Traefik, Provider::CoreDns, Provider::MikroTik] {
        let label = provider.as_str();
        assert!(
            label.bytes().all(|byte| byte.is_ascii_lowercase()),
            "{label}"
        );
    }
    for operation in [
        Operation::Route,
        Operation::RouteRemoval,
        Operation::Records,
        Operation::RecordsRemoval,
    ] {
        assert!(!operation.as_str().contains('.'), "{}", operation.as_str());
    }
    for ended in [
        Ended::InSync,
        Ended::Changed,
        Ended::Conflict,
        Ended::NotManaged,
        Ended::Retryable,
        Ended::Permanent,
    ] {
        assert!(!ended.as_str().is_empty());
    }
    assert_eq!(Verdict::Ok.as_str(), "ok");
    assert_eq!(Verdict::Retry.as_str(), "retry");
    assert_eq!(Verdict::Error.as_str(), "error");
    assert_eq!(Kind::Route.as_str(), "route");
    assert_eq!(Kind::Record.as_str(), "record");
}

#[test]
fn how_a_dns_provider_ended_is_read_from_its_answer() {
    assert_eq!(Ended::of(&ok(Decision::InSync, false)), Ended::InSync);
    assert_eq!(Ended::of(&ok(Decision::InSync, true)), Ended::Changed);
    assert_eq!(
        Ended::of(&ok(Decision::NotManaged, false)),
        Ended::NotManaged
    );
    assert_eq!(
        Ended::of(&ok(Decision::Conflict("x".to_owned()), false)),
        Ended::Conflict
    );
    assert_eq!(
        Ended::of(&ok(Decision::Change(Vec::new()), true)),
        Ended::Retryable
    );
    assert_eq!(
        Ended::of(&Err(ProviderError::Retryable("timeout".to_owned()))),
        Ended::Retryable
    );
    assert_eq!(
        Ended::of(&Err(ProviderError::permanent("Failed", "no key"))),
        Ended::Permanent
    );
}

#[test]
fn how_the_route_provider_ended_is_read_from_its_outcome() {
    assert_eq!(Ended::of_route(&Ok(Change::InSync)), Ended::InSync);
    let conflict = ProviderError::permanent("ObjectNameConflict", "not ours");
    assert_eq!(Ended::of_route(&Err(conflict)), Ended::Conflict);
    let refused = ProviderError::permanent("Failed", "the API server refused the request");
    assert_eq!(Ended::of_route(&Err(refused)), Ended::Permanent);
    // A removal that found nothing is not a change.
    assert_eq!(Ended::of_removal(Ok(Removed::Deleted)), Ended::Changed);
    assert_eq!(Ended::of_removal(Ok(Removed::Absent)), Ended::InSync);
    let gone = ProviderError::Retryable("gone".to_owned());
    assert_eq!(Ended::of_removal(Err(&gone)), Ended::Retryable);
}

#[test]
fn a_removal_that_met_an_object_that_is_not_ours_counts_as_a_conflict() {
    let foreign = ProviderError::permanent("ObjectNameConflict", "not ours");
    assert_eq!(Ended::of_removal(Err(&foreign)), Ended::Conflict);
    let refused = ProviderError::permanent("Failed", "the API server refused the request");
    assert_eq!(Ended::of_removal(Err(&refused)), Ended::Permanent);
}

/// A `hyper::Error` as a client meets one: a server that answers garbage.
async fn garbage_answered() -> hyper::Error {
    use http_body_util::Full;
    use hyper_util::rt::TokioIo;
    use tokio::net::TcpStream;

    let listener = tokio::net::TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, 0))
        .await
        .expect("a port");
    let address = listener.local_addr().expect("the address");
    tokio::spawn(async move {
        let (mut stream, _) = listener.accept().await.expect("a client");
        let mut request = [0u8; 4];
        let _ = tokio::io::AsyncReadExt::read(&mut stream, &mut request).await;
        let _ = tokio::io::AsyncWriteExt::write_all(
            &mut stream,
            b"garbage
",
        )
        .await;
    });
    let stream = TcpStream::connect(address).await.expect("the server");
    let (mut sender, connection) = hyper::client::conn::http1::handshake(TokioIo::new(stream))
        .await
        .expect("a connection");
    tokio::spawn(connection);
    let request = hyper::Request::builder()
        .uri("/")
        .body(Full::new(bytes::Bytes::new()))
        .expect("a request");
    sender
        .send_request(request)
        .await
        .expect_err("the server answered garbage")
}

#[tokio::test]
async fn a_failure_of_the_transport_is_named_as_such() {
    assert_eq!(
        error_kind(&kube::Error::HyperError(garbage_answered().await)),
        "transport"
    );
}

#[test]
fn the_reason_of_a_failed_pass_is_one_word_of_a_fixed_set() {
    let status = |code: u16| {
        kube::Error::Api(Box::new(kube::core::Status {
            code,
            ..Default::default()
        }))
    };
    for (code, kind) in [
        (401, "forbidden"),
        (403, "forbidden"),
        (404, "not_found"),
        (409, "conflict"),
        (422, "invalid"),
        (408, "timeout"),
        (504, "timeout"),
        (500, "server"),
        (503, "server"),
        (418, "api"),
    ] {
        assert_eq!(error_kind(&status(code)), kind, "{code}");
    }
    assert_eq!(
        error_kind(&kube::Error::SerdeError(
            serde_json::from_str::<()>("x").unwrap_err()
        )),
        "protocol"
    );
    assert_eq!(
        error_kind(&kube::Error::FromUtf8(
            String::from_utf8(vec![0xff]).unwrap_err()
        )),
        "protocol"
    );
}

fn exposure(internal: &[&str], external: bool, published: &[&str]) -> Exposure {
    let publication = |hostnames: &[&str]| Publication {
        enabled: !hostnames.is_empty(),
        hostnames: hostnames
            .iter()
            .map(|name| SpecHostname::new(*name))
            .collect(),
    };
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
            internal: publication(internal),
            external: if external {
                publication(&["public.example.com"])
            } else {
                Publication {
                    enabled: false,
                    hostnames: Vec::new(),
                }
            },
        },
    );
    if !published.is_empty() {
        exposure.status = Some(ExposureStatus {
            published: published
                .iter()
                .map(|name| PublishedName::internal(&Hostname::parse(name).unwrap()))
                .collect(),
            ..ExposureStatus::default()
        });
    }
    exposure
}

#[test]
fn what_is_managed_is_counted_from_what_the_controller_knows() {
    let mut writer = Writer::<Exposure>::new(());
    // The reader sees what comes after it: it is taken first.
    let store = writer.as_reader();
    // Three objects, by their name: a store keeps one object per identity.
    for (name, object) in [
        (
            "one",
            exposure(&["git.example.com"], true, &["git.example.com"]),
        ),
        (
            "two",
            exposure(
                &["next.example.com", "old.example.com"],
                false,
                &["next.example.com"],
            ),
        ),
        ("three", exposure(&[], false, &[])),
    ] {
        let mut object = object;
        object.meta_mut().name = Some(name.to_owned());
        writer.apply_watcher_event(&Event::Apply(object));
    }
    // Three routes: two internal, one external. Two published names: the
    // third object publishes nothing, and the second has one record left.
    assert_eq!(
        counted(&store, &[Provider::Traefik, Provider::CoreDns]),
        vec![
            (Kind::Route, Provider::Traefik, 3),
            (Kind::Record, Provider::CoreDns, 2)
        ]
    );
    assert_eq!(
        counted(
            &store,
            &[Provider::Traefik, Provider::CoreDns, Provider::MikroTik]
        )
        .len(),
        3
    );
    // No DNS provider: no record is counted.
    assert_eq!(
        counted(&store, &[Provider::Traefik]),
        vec![(Kind::Route, Provider::Traefik, 3)]
    );
    assert_eq!(
        counted(&Writer::<Exposure>::new(()).as_reader(), &[]),
        vec![(Kind::Route, Provider::Traefik, 0)]
    );
}

#[test]
fn an_exposure_with_an_address_counts_no_route() {
    // An Exposure that names an address makes no route and nothing is
    // checked. Its records count; the route of it does not.
    let mut writer = Writer::<Exposure>::new(());
    let store = writer.as_reader();
    let mut object = exposure(&["git.example.com"], false, &["git.example.com"]);
    object.spec.service_ref = None;
    object.spec.address = Some(SpecAddress::new("192.0.2.5"));
    writer.apply_watcher_event(&Event::Apply(object));
    assert_eq!(
        counted(&store, &[Provider::Traefik, Provider::CoreDns]),
        vec![
            (Kind::Route, Provider::Traefik, 0),
            (Kind::Record, Provider::CoreDns, 1)
        ]
    );
}

#[test]
fn without_a_recorder_every_count_is_dropped_and_nothing_panics() {
    metrics::reconciled(Verdict::Ok);
    metrics::reconcile_duration(std::time::Duration::from_millis(3));
    metrics::reconcile_error("server");
    metrics::provider_operation(Provider::MikroTik, Operation::Records, Ended::Changed);
    metrics::provider_operation_duration(
        Provider::CoreDns,
        Operation::Records,
        std::time::Duration::from_secs(1),
    );
    // A series of its own.
    metrics::managed(Kind::Route, Provider::MikroTik, 4);
    metrics::drift(Provider::Traefik);
}

#[tokio::test]
async fn the_work_of_a_provider_is_timed_and_its_value_comes_back() {
    let answer = metrics::timed(
        Provider::CoreDns,
        Operation::Records,
        async { ok(Decision::InSync, true) },
        Ended::of,
    )
    .await;
    assert!(answer.unwrap().1, "what the work came to");
}
