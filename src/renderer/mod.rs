//! Renderers turn the domain model into the Kubernetes objects of one ingress
//! implementation.
//!
//! A renderer is a module with a pure function: the same model and the same
//! configuration give the same object, byte for byte. It is the only layer
//! that knows the types of the ingress implementation. Nothing above it
//! imports them: there is no trait and no registry, just the module
//! the configuration names.

pub mod traefik;

use std::collections::BTreeMap;

use k8s_openapi::apimachinery::pkg::apis::meta::v1::{ObjectMeta, OwnerReference};
use kube::Resource;

use crate::api::Exposure;
use crate::model::{ExposureModel, Scope};

#[cfg(test)]
mod tcp_tests;

#[cfg(test)]
mod traefik_tests;

/// The longest name of a Kubernetes object.
pub const MAX_NAME_LEN: usize = 253;

/// Set on every object HOMIE owns. What marks an object as ours.
pub const LABEL_MANAGED_BY: &str = "app.kubernetes.io/managed-by";
/// The value of [`LABEL_MANAGED_BY`].
pub const MANAGED_BY: &str = "homie";
/// `internal` or `external`.
pub const LABEL_SCOPE: &str = "homie.twistedminds.ru/scope";
/// The owner identity.
pub const ANNOTATION_OWNER: &str = "homie.twistedminds.ru/owner";

/// How the ingress answers when no route matched. The renderer of the ingress
/// names it; the readiness check refuses it. Any other answer means a route
/// took the request.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct UnroutedAnswer {
    /// The status code of the answer.
    pub status: u16,
    /// The body of the answer, exactly.
    pub body: &'static str,
}

/// The labels every rendered object carries.
pub(crate) fn labels(scope: Scope) -> BTreeMap<String, String> {
    BTreeMap::from([
        (LABEL_MANAGED_BY.to_owned(), MANAGED_BY.to_owned()),
        (LABEL_SCOPE.to_owned(), scope.as_str().to_owned()),
    ])
}

/// The metadata every rendered object carries: who owns it, and for which
/// publication. The owner reference lets Kubernetes collect the object with
/// its Exposure.
pub(crate) fn metadata(model: &ExposureModel, scope: Scope, name: String) -> ObjectMeta {
    let owner = &model.owner;
    ObjectMeta {
        name: Some(name),
        namespace: Some(owner.namespace.clone()),
        labels: Some(labels(scope)),
        annotations: Some(BTreeMap::from([(
            ANNOTATION_OWNER.to_owned(),
            owner.identity(),
        )])),
        owner_references: Some(vec![OwnerReference {
            api_version: Exposure::api_version(&()).to_string(),
            kind: Exposure::kind(&()).to_string(),
            name: owner.name.clone(),
            uid: owner.uid.clone(),
            controller: Some(true),
            block_owner_deletion: Some(true),
        }]),
        ..Default::default()
    }
}
