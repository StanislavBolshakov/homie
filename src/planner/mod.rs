//! Pure functions of the spec and of the state around it.
//!
//! - `conflicts`: which hostnames another Exposure publishes.
//! - `dns`: what has to change at one hostname in a DNS provider.

pub mod conflicts;
pub mod dns;

#[cfg(test)]
mod conflicts_tests;

#[cfg(test)]
mod dns_tests;
