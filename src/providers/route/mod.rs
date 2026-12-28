//! Routes: the objects of one ingress implementation, made by the renderer
//! and applied through the Kubernetes API.
//!
//! - `plan` decides, from the rendered object and the live one, whether
//!   anything has to be sent.
//! - `rules` reads the hostnames a rule claims.
//! - `conflicts` finds the hostnames a route of someone else answers.
//! - `kube` sends: server-side apply, read, delete.
//! - `reconcile` does the three for one route.

pub mod conflicts;
pub mod kube;
pub mod plan;
pub mod reconcile;
pub mod rules;

#[cfg(test)]
mod conflicts_tests;

#[cfg(test)]
mod plan_tests;

#[cfg(test)]
mod rules_tests;

pub use plan::Change;
pub use reconcile::{Removed, reconcile, reconcile_route, remove, remove_named};
