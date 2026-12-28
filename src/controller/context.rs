//! What a reconciliation has at hand: the configuration, the API server, the
//! caches, and the active check.

use std::collections::BTreeMap;
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use k8s_openapi::api::core::v1::Service;
use kube::core::{ApiResource, DynamicObject};
use kube::runtime::reflector::ObjectRef;
use kube::runtime::reflector::Store;
use kube::{Api, Client};

use crate::api::Exposure;
use crate::config::{Config, Schedule};
use crate::controller::events::Emitter;
use crate::model::Scope;
use crate::providers::Dns;
use crate::readiness::Prober;
use crate::readiness::schedule::LastCheck;

/// One publication of one Exposure, or one route of `spec.routes`: what a
/// remembered check is keyed by.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CheckKey {
    /// The namespace of the Exposure.
    pub namespace: String,
    /// The name of the Exposure.
    pub name: String,
    /// The uid of the Exposure: a recreation with the same name is another
    /// object, with no answer of its predecessor to stand on.
    pub uid: String,
    /// The publication.
    pub scope: Scope,
    /// The route of `spec.routes` the check is of. `None`: the one route of
    /// the Exposure, made for `spec.serviceRef`.
    pub route: Option<String>,
}

impl CheckKey {
    /// The key of a publication.
    pub fn new(namespace: &str, name: &str, uid: &str, scope: Scope) -> Self {
        Self {
            namespace: namespace.to_owned(),
            name: name.to_owned(),
            uid: uid.to_owned(),
            scope,
            route: None,
        }
    }

    /// The key of one route of `spec.routes`. Routes are published inside
    /// only, like every route while no public DNS provider is configured.
    pub fn of_route(namespace: &str, name: &str, uid: &str, route: &str) -> Self {
        Self {
            route: Some(route.to_owned()),
            ..Self::new(namespace, name, uid, Scope::Internal)
        }
    }
}

impl PartialOrd for CheckKey {
    fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for CheckKey {
    fn cmp(&self, other: &Self) -> std::cmp::Ordering {
        (
            &self.namespace,
            &self.name,
            &self.uid,
            self.scope.as_str(),
            &self.route,
        )
            .cmp(&(
                &other.namespace,
                &other.name,
                &other.uid,
                other.scope.as_str(),
                &other.route,
            ))
    }
}

/// Everything a pass needs. One for the whole controller, shared.
pub struct Context {
    /// The configuration file.
    pub config: Config,
    /// The API server.
    pub client: Client,
    /// What kind of object the HTTPS routes are.
    pub routes: ApiResource,
    /// What kind of object the TCP routes are.
    pub tcp_routes: ApiResource,
    /// Every Exposure, from the store of the controller.
    pub exposures: Store<Exposure>,
    /// Every HTTPS route in every namespace, ours and the others.
    pub routes_cache: Store<DynamicObject>,
    /// Every TCP route in every namespace, ours and the others.
    pub tcp_routes_cache: Store<DynamicObject>,
    /// Every Service.
    pub services: Store<Service>,
    /// The active check. `None`: it is not configured.
    pub prober: Option<Prober>,
    /// The DNS providers: CoreDNS first, then MikroTik. Empty: none is
    /// configured, and no record is written.
    pub dns: Vec<Dns>,
    /// What writes the events. Off when nothing collects them.
    pub events: Emitter,
    /// What the last active check of a publication found.
    checks: Mutex<BTreeMap<CheckKey, LastCheck>>,
    /// The failures in a row of a reconciliation, per Exposure.
    failures: Mutex<BTreeMap<String, u32>>,
    /// When the controller asked for an Exposure again, per Exposure. A pass
    /// that comes at that time was woken by the clock, not by a change.
    dues: Mutex<BTreeMap<String, Instant>>,
}

impl Context {
    /// The context, with the stores of its caches and nothing remembered.
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        config: Config,
        client: Client,
        routes: ApiResource,
        tcp_routes: ApiResource,
        exposures: Store<Exposure>,
        routes_cache: Store<DynamicObject>,
        tcp_routes_cache: Store<DynamicObject>,
        services: Store<Service>,
        prober: Option<Prober>,
        dns: Vec<Dns>,
        events: Emitter,
    ) -> Self {
        Self {
            config,
            client,
            routes,
            tcp_routes,
            exposures,
            routes_cache,
            tcp_routes_cache,
            services,
            prober,
            dns,
            events,
            checks: Mutex::new(BTreeMap::new()),
            failures: Mutex::new(BTreeMap::new()),
            dues: Mutex::new(BTreeMap::new()),
        }
    }

    /// Whether the clock, and not a change, woke this pass: it comes when
    /// the pass before asked for the Exposure again, and that pass did not
    /// fail. What such a pass finds to change is drift.
    pub fn woken_by_clock(&self, id: &str) -> bool {
        lock(&self.dues)
            .get(id)
            .is_some_and(|due| Instant::now() >= *due)
            && self.failures(id) == 0
    }

    /// When the controller wants the Exposure again. `None`: only a change
    /// brings it back.
    pub fn due_again(&self, id: &str, after: Option<Duration>) {
        let mut dues = lock(&self.dues);
        match after {
            Some(after) => {
                dues.insert(id.to_owned(), Instant::now() + after);
            }
            None => {
                dues.remove(id);
            }
        }
    }

    /// The Exposures of a namespace.
    pub fn exposure_api(&self, namespace: &str) -> Api<Exposure> {
        Api::namespaced(self.client.clone(), namespace)
    }

    /// The Services of a namespace.
    pub fn service_api(&self, namespace: &str) -> Api<Service> {
        Api::namespaced(self.client.clone(), namespace)
    }

    /// The schedule of the active check. The default when there is none.
    pub fn schedule(&self) -> Schedule {
        self.config
            .readiness
            .as_ref()
            .map(|readiness| readiness.schedule.clone())
            .unwrap_or_default()
    }

    /// What the last check of a publication found.
    pub fn last_check(&self, key: &CheckKey) -> Option<LastCheck> {
        lock(&self.checks).get(key).cloned()
    }

    /// Remembers what a check found.
    pub fn remember(&self, key: CheckKey, last: LastCheck) {
        lock(&self.checks).insert(key, last);
    }

    /// Forgets every check of an Exposure: it is gone.
    pub fn forget(&self, namespace: &str, name: &str) {
        lock(&self.checks).retain(|key, _| key.namespace != namespace || key.name != name);
        lock(&self.failures).remove(&format!("{namespace}/{name}"));
        lock(&self.dues).remove(&format!("{namespace}/{name}"));
    }

    /// Counts a failure and tells how many in a row this makes.
    pub fn failed(&self, id: &str) -> u32 {
        let mut failures = lock(&self.failures);
        let count = failures.entry(id.to_owned()).or_insert(0);
        *count = count.saturating_add(1);
        *count
    }

    /// How many failures in a row a reconciliation had.
    pub fn failures(&self, id: &str) -> u32 {
        lock(&self.failures).get(id).copied().unwrap_or(0)
    }

    /// The last reconciliation succeeded: the count starts over.
    pub fn succeeded(&self, id: &str) {
        lock(&self.failures).remove(id);
    }
}

/// The route cache as plain values: what the pure functions read.
pub fn cached_routes(context: &Context) -> Vec<serde_json::Value> {
    cached(&context.routes_cache)
}

/// The TCP route cache as plain values.
pub fn cached_tcp_routes(context: &Context) -> Vec<serde_json::Value> {
    cached(&context.tcp_routes_cache)
}

fn cached(cache: &Store<DynamicObject>) -> Vec<serde_json::Value> {
    cache
        .state()
        .iter()
        .filter_map(|route| serde_json::to_value(route.as_ref()).ok())
        .collect()
}

/// The key of a Service in the cache.
pub fn service_ref(namespace: &str, name: &str) -> ObjectRef<Service> {
    ObjectRef::new(name).within(namespace)
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}
