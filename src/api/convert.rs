//! The `Exposure` resource turned into the domain model.
//!
//! This is the only place where the two meet. Everything below the model
//! works on [`ExposureModel`] and never sees a Kubernetes type again.

use kube::{Resource, ResourceExt};
use thiserror::Error;

use crate::api::Exposure;
use crate::model::{
    ExposureModel, Hostname, HostnameError, Owner, Publication, Scope, Service, ServiceError,
    Target,
};

/// Why an `Exposure` cannot become a model.
#[derive(Debug, PartialEq, Eq, Error)]
pub enum ConvertError {
    /// The object has no `metadata.uid`.
    #[error("the Exposure has no UID")]
    MissingUid,
    /// The object has no `metadata.namespace`.
    #[error("the Exposure has no namespace")]
    MissingNamespace,
    /// The object has no `metadata.name`.
    #[error("the Exposure has no name")]
    MissingName,
    /// Neither `spec.serviceRef` nor `spec.address`.
    #[error("neither spec.serviceRef nor spec.address is set: exactly one of them is")]
    NoTarget,
    /// Both `spec.serviceRef` and `spec.address`.
    #[error("spec.serviceRef and spec.address are both set: exactly one of them is")]
    TwoTargets,
    /// `spec.serviceRef` is not a valid reference.
    #[error("the service reference is not valid: {0}")]
    Service(#[source] ServiceError),
    /// `spec.address` is not an IPv4 or an IPv6 address.
    #[error("spec.address {0:?} is not an IPv4 or an IPv6 address")]
    InvalidAddress(String),
    /// `spec.address` with the external publication on: an address publishes
    /// inside only.
    #[error(
        "an Exposure with spec.address publishes inside only: the external publication is not allowed with it"
    )]
    ExternalWithAddress,
    /// A hostname of the spec is not accepted by the model.
    #[error("the {scope} publication has an invalid hostname: {source}")]
    InvalidHostname {
        /// The publication the hostname belongs to.
        scope: Scope,
        /// What is wrong with the hostname.
        #[source]
        source: HostnameError,
    },
    /// A publication is enabled with an empty list of hostnames.
    #[error("the {0} publication is enabled without a hostname")]
    NothingPublished(Scope),
    /// A publication lists the same hostname twice. The API server refuses it
    /// (`x-kubernetes-list-type: set`); the model refuses it too.
    #[error("the {scope} publication lists {hostname} twice")]
    DuplicateHostname {
        /// The publication the hostname belongs to.
        scope: Scope,
        /// The hostname that is there twice.
        hostname: String,
    },
    /// A publication lists more hostnames than the schema allows.
    #[error("the {scope} publication lists {count} hostnames: at most {max}")]
    TooManyHostnames {
        /// The publication the hostnames belong to.
        scope: Scope,
        /// How many there are.
        count: usize,
        /// The bound of the schema.
        max: usize,
    },
}

/// Builds the domain model of an `Exposure`.
///
/// `cluster` is the `clusterId` of the controller configuration: the first
/// part of the owner identity. The result is valid by construction: the
/// hostname rules are enforced here, and so is the choice between a
/// Service and an address. An Exposure with both publications off is a
/// model with no publication.
pub fn to_model(exposure: &Exposure, cluster: &str) -> Result<ExposureModel, ConvertError> {
    let meta = exposure.meta();
    let owner = Owner {
        cluster: cluster.to_owned(),
        namespace: exposure.namespace().ok_or(ConvertError::MissingNamespace)?,
        name: meta.name.clone().ok_or(ConvertError::MissingName)?,
        uid: exposure.uid().ok_or(ConvertError::MissingUid)?,
    };
    let target = target(exposure)?;

    let mut publications = Vec::with_capacity(2);
    for (scope, publication) in [
        (Scope::Internal, &exposure.spec.internal),
        (Scope::External, &exposure.spec.external),
    ] {
        if !publication.enabled {
            continue;
        }
        if publication.hostnames.is_empty() {
            return Err(ConvertError::NothingPublished(scope));
        }
        let count = publication.hostnames.len();
        let max = crate::api::exposure::MAX_HOSTNAMES;
        if count > max {
            return Err(ConvertError::TooManyHostnames { scope, count, max });
        }
        let mut hostnames = Vec::with_capacity(count);
        for hostname in &publication.hostnames {
            let hostname = Hostname::parse(hostname.as_str())
                .map_err(|source| ConvertError::InvalidHostname { scope, source })?;
            if hostnames.contains(&hostname) {
                return Err(ConvertError::DuplicateHostname {
                    scope,
                    hostname: hostname.as_str().to_owned(),
                });
            }
            hostnames.push(hostname);
        }
        publications.push(Publication { scope, hostnames });
    }
    Ok(ExposureModel {
        owner,
        target,
        publications,
    })
}

/// What the names of the Exposure lead to: the Service of `spec.serviceRef`,
/// or the address of `spec.address`. Exactly one of them.
fn target(exposure: &Exposure) -> Result<Target, ConvertError> {
    let external = exposure.spec.external.enabled;
    match (&exposure.spec.service_ref, &exposure.spec.address) {
        (Some(service), None) => Service::new(&service.name, service.port)
            .map(Target::Service)
            .map_err(ConvertError::Service),
        (None, Some(address)) => {
            if external {
                return Err(ConvertError::ExternalWithAddress);
            }
            match address.parse() {
                Some(address) => Ok(Target::Address(address)),
                None => Err(ConvertError::InvalidAddress(address.as_str().to_owned())),
            }
        }
        (Some(_), Some(_)) => Err(ConvertError::TwoTargets),
        (None, None) => Err(ConvertError::NoTarget),
    }
}
