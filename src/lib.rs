//! HOMIE, the Home Orchestration, Management and Integration Engine: a compact
//! Kubernetes operator that publishes Services declaratively.
//!
//! The layers, from the outside in:
//!
//! - [`api`]: the public contract, the `Exposure` custom resource.
//! - [`model`]: the domain model. It imports nothing from Kubernetes or from an
//!   ingress implementation.
//! - [`config`]: what the operator is told about the site.
//! - [`crypto`]: the one crypto provider of the binary.
//! - [`renderer`]: the domain model turned into Kubernetes objects.
//! - [`providers`]: the I/O for one external system each. The decision of the
//!   routes is pure, and next to the I/O.
//! - [`planner`]: pure functions of the spec and of the state around it.
//! - [`readiness`]: the active check that a published route really answers.
//! - [`controller`]: one Exposure from the spec to the status, and the loop
//!   that runs it.
//! - [`observability`]: what the process says about itself: logs, metrics,
//!   the endpoints of the pod.

#![forbid(unsafe_code)]

pub mod api;
pub mod config;
pub mod controller;
pub mod crypto;
pub mod model;
pub mod observability;
pub mod planner;
pub mod providers;
pub mod readiness;
pub mod renderer;

#[cfg(test)]
mod crypto_tests;
