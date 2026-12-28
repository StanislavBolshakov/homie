//! The public contract of HOMIE: the `Exposure` custom resource.
//!
//! An `Exposure` describes *what* is published. It carries nothing about *how*:
//! no entry point, no provider setting, no ingress implementation.

pub mod conditions;
pub mod convert;
pub mod exposure;

#[cfg(test)]
mod addresses_tests;

#[cfg(test)]
mod conditions_tests;

#[cfg(test)]
mod convert_tests;

#[cfg(test)]
mod crd_tests;

#[cfg(test)]
mod routes_status_tests;

#[cfg(test)]
mod routes_tests;

#[cfg(test)]
mod target_tests;

pub use conditions::PartState;
pub use convert::{ConvertError, spelled, to_model};
pub use exposure::{
    EXTERNAL, Exposure, ExposureSpec, ExposureStatus, HOSTNAME_PATTERN, INTERNAL, MAX_ADDRESS_LEN,
    MAX_ADDRESSES, MAX_HOSTNAMES, MAX_ROUTES, Protocol, Publication, PublishedName, RouteStatus,
    SERVICE_NAME_PATTERN, ServiceRef, SpecAddress, SpecHostname, SpecRoute,
};

/// The CRD of the `Exposure`, as JSON: what `homie crd` prints, and what is
/// committed under `deploy/manifests/`.
pub fn crd_json() -> Result<String, serde_json::Error> {
    use kube::CustomResourceExt;

    serde_json::to_string_pretty(&Exposure::crd())
}
