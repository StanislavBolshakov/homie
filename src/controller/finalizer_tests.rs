use kube::Resource;

use crate::api::{Exposure, ExposureSpec, Publication, ServiceRef, SpecHostname};
use crate::controller::finalizer::{FINALIZER, present};

fn exposure(finalizers: &[&str]) -> Exposure {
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
                hostnames: vec![SpecHostname::new("git.example.com")],
            },
            external: Publication {
                enabled: false,
                hostnames: Vec::new(),
            },
        },
    );
    exposure.meta_mut().finalizers = Some(
        finalizers
            .iter()
            .map(|finalizer| (*finalizer).to_owned())
            .collect(),
    );
    exposure
}

#[test]
fn a_new_object_has_no_finalizer() {
    assert!(!present(&exposure(&[])));
    assert_eq!(FINALIZER, "homie.twistedminds.ru/finalizer");
}

#[test]
fn the_finalizer_is_recognised_among_others() {
    assert!(present(&exposure(&[FINALIZER])));
    assert!(present(&exposure(&[
        "other.example.com/cleanup",
        FINALIZER
    ])));
}

#[test]
fn a_name_that_merely_looks_like_it_is_not_ours() {
    assert!(!present(&exposure(&["homie.twistedminds.ru/finalizer-x"])));
    assert!(!present(&exposure(&["homie.twistedminds.ru/finalizer/"])));
}
