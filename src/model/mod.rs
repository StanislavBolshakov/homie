//! The domain model of HOMIE.
//!
//! It knows hostnames, scopes and owners. It knows neither Kubernetes nor an
//! ingress implementation, and it imports neither: nothing in this directory
//! refers to a Kubernetes type.

pub mod exposure;
pub mod hostname;

pub use exposure::{
    ExposureModel, Owner, Protocol, Publication, Route, Scope, Service, ServiceError, Target,
};
pub use hostname::{Hostname, HostnameError};

pub(crate) use exposure::is_dns_label;

#[cfg(test)]
mod exposure_tests;

#[cfg(test)]
mod hostname_tests;
