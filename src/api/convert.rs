//! The `Exposure` resource turned into the domain model.
//!
//! This is the only place where the two meet. Everything below the model
//! works on [`ExposureModel`] and never sees a Kubernetes type again.

use std::net::IpAddr;

use kube::{Resource, ResourceExt};
use thiserror::Error;

use crate::api::exposure::{MAX_ADDRESSES, MAX_ROUTES};
use crate::api::{Exposure, SpecAddress, SpecRoute};
use crate::model::{
    ExposureModel, Hostname, HostnameError, Owner, Protocol, Publication, Route, Scope, Service,
    ServiceError, Target,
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
    /// None of `spec.serviceRef`, `spec.address`, `spec.addresses` and
    /// `spec.routes`.
    #[error(
        "none of spec.serviceRef, spec.address, spec.addresses and spec.routes is set: exactly one of them is"
    )]
    NoTarget,
    /// More than one of `spec.serviceRef`, `spec.address`, `spec.addresses`
    /// and `spec.routes`.
    #[error(
        "more than one of spec.serviceRef, spec.address, spec.addresses and spec.routes is set: exactly one of them is"
    )]
    SeveralTargets,
    /// `spec.serviceRef` is not a valid reference.
    #[error("the service reference is not valid: {0}")]
    Service(#[source] ServiceError),
    /// `spec.address` is not an IPv4 or an IPv6 address.
    #[error("spec.address {0:?} is not an IPv4 or an IPv6 address")]
    InvalidAddress(String),
    /// An address of `spec.addresses` is not an IPv4 or an IPv6 address.
    #[error("spec.addresses[{index}] {address:?} is not an IPv4 or an IPv6 address")]
    InvalidListedAddress {
        /// Where it is in the list.
        index: usize,
        /// The address as it was written.
        address: String,
    },
    /// `spec.addresses` is there and holds nothing.
    #[error("spec.addresses is empty: at least one address is needed")]
    NoAddresses,
    /// An address, alone or in the list, with the external publication on:
    /// an address publishes inside only.
    #[error(
        "an Exposure with spec.address or spec.addresses publishes inside only: the external publication is not allowed with it"
    )]
    ExternalWithAddress,
    /// `spec.addresses` lists an address twice. The API server refuses a
    /// duplicate by its text (`x-kubernetes-list-type: set`); the model
    /// refuses one by what it means, so two ways of writing one address are
    /// one address.
    #[error("spec.addresses lists {0} twice")]
    DuplicateAddress(String),
    /// The spec lists more addresses than the schema allows.
    #[error("spec.addresses lists {count} addresses: at most {max}")]
    TooManyAddresses {
        /// How many there are.
        count: usize,
        /// The bound of the schema.
        max: usize,
    },
    /// `spec.routes` is there and holds nothing.
    #[error("spec.routes is empty: at least one route is needed")]
    NoRoutes,
    /// The spec lists more routes than the schema allows.
    #[error("spec.routes lists {count} routes: at most {max}")]
    TooManyRoutes {
        /// How many there are.
        count: usize,
        /// The bound of the schema.
        max: usize,
    },
    /// The name of a route is not a DNS label.
    #[error("spec.routes[{index}] has the name {name:?}: not a DNS label")]
    InvalidRouteName {
        /// Where it is in the list.
        index: usize,
        /// The name as it was written.
        name: String,
    },
    /// `spec.routes` lists a route name twice. The API server refuses it
    /// (`x-kubernetes-list-type: map`); the model refuses it too.
    #[error("spec.routes lists the route {0} twice")]
    DuplicateRoute(String),
    /// The port of a route is not between 1 and 65535.
    #[error("spec.routes[{index}] ({name}) has the port {port}: not between 1 and 65535")]
    InvalidRoutePort {
        /// Where it is in the list.
        index: usize,
        /// The name of the route.
        name: String,
        /// The port as it was written.
        port: i32,
    },
    /// The Service of a route is not a valid reference.
    #[error("spec.routes[{index}] ({name}) has a service reference that is not valid: {source}")]
    RouteService {
        /// Where it is in the list.
        index: usize,
        /// The name of the route.
        name: String,
        /// What is wrong with the reference.
        #[source]
        source: ServiceError,
    },
    /// Two routes are on one port.
    #[error("the routes {first} and {second} of spec.routes share port {port}")]
    SharedRoutePort {
        /// The first of the two, in the order of the spec.
        first: String,
        /// The other one.
        second: String,
        /// The port they share.
        port: u16,
    },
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
/// hostname rules are enforced here, and so is the choice between a Service,
/// addresses and routes. An Exposure with both publications off is a model
/// with no publication.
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
/// the address of `spec.address`, the addresses of `spec.addresses`, or the
/// routes of `spec.routes`. Exactly one of the four fields is set.
fn target(exposure: &Exposure) -> Result<Target, ConvertError> {
    let spec = &exposure.spec;
    match (
        &spec.service_ref,
        &spec.address,
        &spec.addresses,
        &spec.routes,
    ) {
        (Some(service), None, None, None) => Service::new(&service.name, service.port)
            .map(Target::Service)
            .map_err(ConvertError::Service),
        (None, Some(address), None, None) => {
            inside_only(exposure)?;
            address
                .parse()
                .map(|address| Target::Addresses(vec![address]))
                .ok_or_else(|| ConvertError::InvalidAddress(address.as_str().to_owned()))
        }
        (None, None, Some(list), None) => {
            inside_only(exposure)?;
            addresses(list).map(Target::Addresses)
        }
        (None, None, None, Some(list)) => routes(list).map(Target::Routes),
        (None, None, None, None) => Err(ConvertError::NoTarget),
        _ => Err(ConvertError::SeveralTargets),
    }
}

/// An Exposure that names an address publishes inside only. The refusal of
/// the address wins over what is wrong with a publication: the combination
/// is refused altogether.
fn inside_only(exposure: &Exposure) -> Result<(), ConvertError> {
    if exposure.spec.external.enabled {
        Err(ConvertError::ExternalWithAddress)
    } else {
        Ok(())
    }
}

/// The addresses of `spec.addresses`: parsed, in the order of the spec, and
/// no more than the schema allows.
fn addresses(list: &[SpecAddress]) -> Result<Vec<IpAddr>, ConvertError> {
    if list.is_empty() {
        return Err(ConvertError::NoAddresses);
    }
    let count = list.len();
    let max = MAX_ADDRESSES;
    if count > max {
        return Err(ConvertError::TooManyAddresses { count, max });
    }
    let mut addresses = Vec::with_capacity(count);
    for (index, text) in list.iter().enumerate() {
        let address = text
            .parse()
            .ok_or_else(|| ConvertError::InvalidListedAddress {
                index,
                address: text.as_str().to_owned(),
            })?;
        if addresses.contains(&address) {
            return Err(ConvertError::DuplicateAddress(text.as_str().to_owned()));
        }
        addresses.push(address);
    }
    Ok(addresses)
}

/// The routes of `spec.routes`: validated, in the order of the spec, no name
/// twice, no port twice, and no more than the schema allows.
fn routes(list: &[SpecRoute]) -> Result<Vec<Route>, ConvertError> {
    if list.is_empty() {
        return Err(ConvertError::NoRoutes);
    }
    let count = list.len();
    let max = MAX_ROUTES;
    if count > max {
        return Err(ConvertError::TooManyRoutes { count, max });
    }
    let mut routes = Vec::with_capacity(count);
    for (index, spec) in list.iter().enumerate() {
        let name = &spec.name;
        if routes.iter().any(|route: &Route| &route.name == name) {
            return Err(ConvertError::DuplicateRoute(name.clone()));
        }
        if !crate::model::is_dns_label(name) {
            return Err(ConvertError::InvalidRouteName {
                index,
                name: name.clone(),
            });
        }
        let port = u16::try_from(spec.port)
            .ok()
            .filter(|port| *port != 0)
            .ok_or(ConvertError::InvalidRoutePort {
                index,
                name: name.clone(),
                port: spec.port,
            })?;
        let service =
            Service::new(&spec.service_ref.name, spec.service_ref.port).map_err(|source| {
                ConvertError::RouteService {
                    index,
                    name: name.clone(),
                    source,
                }
            })?;
        if let Some(other) = routes.iter().find(|route| route.port == port) {
            return Err(ConvertError::SharedRoutePort {
                first: other.name.clone(),
                second: name.clone(),
                port,
            });
        }
        routes.push(Route {
            name: name.clone(),
            protocol: protocol(spec.protocol),
            port,
            service,
        });
    }
    Ok(routes)
}

/// The protocol of a route, as the model has it.
fn protocol(written: crate::api::Protocol) -> Protocol {
    match written {
        crate::api::Protocol::Https => Protocol::Https,
        crate::api::Protocol::Tcp => Protocol::Tcp,
    }
}

/// The protocol of a route, as the spec and the status spell it.
pub fn spelled(protocol: Protocol) -> crate::api::Protocol {
    match protocol {
        Protocol::Https => crate::api::Protocol::Https,
        Protocol::Tcp => crate::api::Protocol::Tcp,
    }
}
