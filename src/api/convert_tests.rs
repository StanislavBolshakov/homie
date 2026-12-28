use kube::Resource;

use crate::api::convert::{ConvertError, to_model};
use crate::api::{Exposure, ExposureSpec, Publication, ServiceRef, SpecHostname};
use crate::model::{
    Hostname, HostnameError, Owner, Publication as ModelPublication, Scope, Service, ServiceError,
    Target,
};

const HOST: &str = "git.home.example.com";

fn publication(enabled: bool, hostnames: &[&str]) -> Publication {
    Publication {
        enabled,
        hostnames: hostnames
            .iter()
            .map(|hostname| SpecHostname::new(*hostname))
            .collect(),
    }
}

fn exposure(internal: Publication, external: Publication) -> Exposure {
    let spec = ExposureSpec {
        service_ref: Some(ServiceRef {
            name: "forgejo".to_owned(),
            port: 3000,
        }),
        address: None,
        addresses: None,
        routes: None,
        internal,
        external,
    };
    let mut exposure = Exposure::new("git", spec);
    exposure.meta_mut().namespace = Some("git".to_owned());
    exposure.meta_mut().uid = Some("uid-1".to_owned());
    exposure
}

fn internal(hostnames: &[&str]) -> ModelPublication {
    ModelPublication {
        scope: Scope::Internal,
        hostnames: hostnames
            .iter()
            .map(|hostname| Hostname::parse(hostname).unwrap())
            .collect(),
    }
}

#[test]
fn builds_the_model_of_the_example() {
    let exposure = exposure(publication(true, &[HOST]), publication(false, &[]));
    let model = to_model(&exposure, "home-1").unwrap();
    assert_eq!(
        model.owner,
        Owner {
            cluster: "home-1".to_owned(),
            namespace: "git".to_owned(),
            name: "git".to_owned(),
            uid: "uid-1".to_owned(),
        }
    );
    assert_eq!(
        model.target,
        Target::Service(Service {
            name: "forgejo".to_owned(),
            port: 3000
        })
    );
    assert_eq!(model.publications, vec![internal(&[HOST])]);
}

#[test]
fn publications_come_internal_first() {
    let exposure = exposure(
        publication(true, &["git.example.com"]),
        publication(true, &[HOST, "git.example.com"]),
    );
    let model = to_model(&exposure, "home-1").unwrap();
    let scopes: Vec<Scope> = model
        .publications
        .iter()
        .map(|publication| publication.scope)
        .collect();
    assert_eq!(scopes, [Scope::Internal, Scope::External]);
    // The same hostname may be published both ways, and the order of the spec is kept.
    let external = model.publication(Scope::External).unwrap();
    assert_eq!(
        external.hostnames,
        internal(&[HOST, "git.example.com"]).hostnames
    );
}

#[test]
fn an_external_only_exposure_is_valid() {
    let exposure = exposure(
        publication(false, &[]),
        publication(true, &["git.example.com"]),
    );
    let model = to_model(&exposure, "home-1").unwrap();
    assert_eq!(model.publications.len(), 1);
    assert_eq!(model.publications[0].scope, Scope::External);
}

#[test]
fn a_disabled_publication_ignores_its_hostnames() {
    // Disabled publications are not published; what is written there is not read.
    let exposure = exposure(
        publication(false, &["NOT A HOSTNAME"]),
        publication(true, &["git.example.com"]),
    );
    assert_eq!(to_model(&exposure, "home-1").unwrap().publications.len(), 1);
}

#[test]
fn refuses_an_invalid_hostname_whatever_the_api_server_accepted() {
    let exposure = exposure(
        publication(false, &[]),
        publication(true, &["Git.example.com"]),
    );
    assert_eq!(
        to_model(&exposure, "home-1"),
        Err(ConvertError::InvalidHostname {
            scope: Scope::External,
            source: HostnameError::InvalidCharacter('G')
        })
    );
}

#[test]
fn refuses_an_enabled_publication_without_a_hostname() {
    let exposure = exposure(publication(true, &[]), publication(false, &[]));
    assert!(matches!(
        to_model(&exposure, "home-1"),
        Err(ConvertError::NothingPublished(Scope::Internal))
    ));
}

#[test]
fn refuses_a_hostname_twice_in_one_publication() {
    // The API server refuses it through the set marker; the model
    // refuses it too.
    let doubled = exposure(
        publication(true, &[HOST, "git.example.com", HOST]),
        publication(false, &[]),
    );
    assert_eq!(
        to_model(&doubled, "home-1"),
        Err(ConvertError::DuplicateHostname {
            scope: Scope::Internal,
            hostname: HOST.to_owned(),
        })
    );
    // The same hostname in both publications is fine: inside and outside.
    let both_ways = exposure(publication(true, &[HOST]), publication(true, &[HOST]));
    assert_eq!(
        to_model(&both_ways, "home-1").unwrap().publications.len(),
        2
    );
}

#[test]
fn refuses_more_hostnames_than_the_schema_allows() {
    let names = (0..33)
        .map(|number| SpecHostname::new(format!("name-{number}.example.com")))
        .collect::<Vec<_>>();
    let exposure = exposure(
        Publication {
            enabled: true,
            hostnames: names,
        },
        publication(false, &[]),
    );
    assert_eq!(
        to_model(&exposure, "home-1"),
        Err(ConvertError::TooManyHostnames {
            scope: Scope::Internal,
            count: 33,
            max: 32,
        })
    );
}

#[test]
fn an_exposure_that_publishes_nothing_is_a_model_with_no_publication() {
    let exposure = exposure(publication(false, &[HOST]), publication(false, &[]));
    let model = to_model(&exposure, "home-1").unwrap();
    assert!(model.publications.is_empty());
    assert_eq!(
        model.target.service().map(|service| service.name.as_str()),
        Some("forgejo")
    );
}

#[test]
fn refuses_an_object_without_identity() {
    let mut exposure = exposure(publication(true, &[HOST]), publication(false, &[]));
    exposure.meta_mut().uid = None;
    assert!(matches!(
        to_model(&exposure, "home-1"),
        Err(ConvertError::MissingUid)
    ));

    exposure.meta_mut().uid = Some("uid-1".to_owned());
    exposure.meta_mut().namespace = None;
    assert!(matches!(
        to_model(&exposure, "home-1"),
        Err(ConvertError::MissingNamespace)
    ));

    exposure.meta_mut().namespace = Some("git".to_owned());
    exposure.meta_mut().name = None;
    assert!(matches!(
        to_model(&exposure, "home-1"),
        Err(ConvertError::MissingName)
    ));
}

#[test]
fn refuses_an_invalid_service_reference() {
    let mut exposure = exposure(publication(true, &[HOST]), publication(false, &[]));
    let service = exposure.spec.service_ref.as_mut().expect("a Service");
    service.port = 0;
    assert_eq!(
        to_model(&exposure, "home-1"),
        Err(ConvertError::Service(ServiceError::InvalidPort(0)))
    );
    let service = exposure.spec.service_ref.as_mut().expect("a Service");
    service.port = 3000;
    service.name = "Not A Service".to_owned();
    assert_eq!(
        to_model(&exposure, "home-1"),
        Err(ConvertError::Service(ServiceError::InvalidName(
            "Not A Service".to_owned()
        )))
    );
}

#[test]
fn a_hostname_of_the_spec_is_kept_as_written() {
    // Nothing is rewritten on the way in.
    let hostname = SpecHostname::new(HOST);
    assert_eq!(hostname.as_str(), HOST);
    assert_eq!(hostname.to_string(), HOST);
}

#[test]
fn the_example_exposure_deserializes() {
    let yaml = "
apiVersion: homie.twistedminds.ru/v1alpha1
kind: Exposure
metadata:
  name: git
  namespace: git
  uid: uid-1
spec:
  serviceRef:
    name: forgejo
    port: 3000
  internal:
    enabled: true
    hostnames:
      - git.home.example.com
  external:
    enabled: false
";
    let exposure: Exposure = serde_saphyr::from_str(yaml).unwrap();
    let model = to_model(&exposure, "home-1").unwrap();
    assert_eq!(model.publications, vec![internal(&[HOST])]);
    // What was not written is defaulted, not missing.
    assert!(exposure.spec.external.hostnames.is_empty());
    assert!(!exposure.spec.external.enabled);
}

#[test]
fn the_minimal_object_uses_the_defaults() {
    let yaml = "
apiVersion: homie.twistedminds.ru/v1alpha1
kind: Exposure
metadata: { name: git, namespace: git, uid: uid-1 }
spec:
  serviceRef: { name: forgejo, port: 3000 }
  internal: { enabled: true, hostnames: [git.home.example.com] }
";
    let exposure: Exposure = serde_saphyr::from_str(yaml).unwrap();
    assert_eq!(
        to_model(&exposure, "home-1").unwrap().publications,
        vec![internal(&[HOST])]
    );
}
