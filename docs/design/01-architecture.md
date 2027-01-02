# Architecture

HOMIE is one Rust binary in one pod that turns `Exposure` objects into routes
and DNS records, or into records alone when the Exposure names addresses
instead of a Service ([ADR 0005](../adr/0005-an-exposure-may-name-an-address.md),
[ADR 0007](../adr/0007-an-exposure-may-name-several-addresses.md)). An
Exposure may list several routes, HTTPS and TCP, each behind its own Service
([ADR 0008](../adr/0008-an-exposure-may-list-several-routes.md)). It owns no
database and keeps no local state: everything is read back from the cluster
and from the external systems on every reconciliation.

The routes are `IngressRoute` objects of Traefik, and `IngressRouteTCP` for
those over TCP. The contract of `Exposure`, the domain model and the objects
in Git depend on no ingress implementation: the implementation lives in one
renderer, and the active check of a route makes up for the status the
`IngressRoute` lacks
([ADR 0001](../adr/0001-a-model-of-its-own-and-ingressroute.md)).

## 1. Boundaries

| | |
|---|---|
| Inputs | `Exposure` objects, the controller configuration (ConfigMap), secrets (Secrets, mounted as files) |
| Outputs | Route objects through the Kubernetes API (`IngressRoute` and `IngressRouteTCP` of Traefik), DNS records through RFC 2136 (CoreDNS) and REST (MikroTik), status, events, metrics, and the pages and the API of the web interface |
| Checks | DNS queries to the resolver the clients use, TLS connections to the entry point, and for a TCP route a connection to its port and a read of the EndpointSlices of its Service: the active check of a route, [06](06-readiness.md) |

Flux owns the CRD, the deployment, RBAC, the configuration, the secrets and
the `Exposure` objects. HOMIE owns only what it derives from them.

## 2. Components

| Component | Responsibility |
|---|---|
| `api` | `Exposure` types, CRD generation, the resource turned into the model, conditions |
| `model` | The domain model: owner, the target (a Service, an address or several, or several routes), scopes, hostnames. No type of Kubernetes, none of an ingress |
| `renderer` | The model into the objects of one ingress implementation. Pure: `traefik` |
| `readiness` | The active check that a route answers: DNS, TCP, TLS, HTTP, the endpoints of a Service, its schedule, [06](06-readiness.md) |
| `config` | Loading and validation of the controller configuration |
| `planner` | Pure functions of the spec and of the state around it: which hostnames and which TCP ports another Exposure publishes ([04](04-ownership.md)), and what is to become of the records of a name ([07](07-dns-providers.md)) |
| `providers` | I/O for one external system each: the routes ([03](03-providers.md)), CoreDNS and MikroTik ([07](07-dns-providers.md)) |
| `controller` | The kube controller: queue, order of steps, finalizer, status, events |
| `observability` | Log subscriber, metrics, health endpoints |
| `ui` | The web interface: the pages built into the binary and the API the pages read, from the store and the ring of the controller, [08](08-web-interface.md) |
| `crypto` | The one crypto provider of the binary |

Decision-making never does I/O. A provider reads the world (`observe`), a
pure function decides (`plan`), the provider writes (`apply`). The model
knows neither Kubernetes nor an ingress, the renderer knows the ingress and
nothing of the wire, a provider knows the wire and decides nothing, and all
of it is unit-tested without a cluster, a DNS server or a router. A second
ingress implementation adds a renderer and a provider: nothing above them
changes ([03, section 1](03-providers.md)).

## 3. Reconciliation of one Exposure

```
reconcile(exposure):
 1  Being deleted?  -> cleanup of every provider in the order of section 4,
                       then remove the finalizer. An error keeps the finalizer,
                       and the status says which part and why.
 2  Add the finalizer if missing, before any external change.
 3  Validate the spec, then the Service, when the target has one, and its
                       port: the Service of a Service, that of every route.
                       Failure -> status, no external change.
 4  Conflicts of hostnames with other Exposures and with foreign routes
                       (04-ownership). A conflicting hostname is skipped.
                       With several routes, one object per route, each on
                       the entry point the site serves its port on; a TCP
                       port claimed by another Exposure, or by a TCP route
                       of someone else on that entry point, is skipped too.
 5  Build the desired state from the spec and the configuration.
 6  Providers in a fixed order: routes, then CoreDNS, then MikroTik, each
                       one that is configured: it observes, plans and
                       applies. The error of one does not stop the others,
                       except for the dependencies of section 4. A publication
                       that is off has its route removed here, and what the
                       spec names no more goes here as well.
 6a The active check of the internal route, after its records and within
                       the limits of its schedule (06). With several routes,
                       each one in place is asked its own way. The result
                       is the condition of the route in 7.
 7  Status: the conditions, those of the routes from the active check, the
                       list of the published hostnames and a line per route
                       of `spec.routes`. Patch only on a change.
 8  Come back after `driftInterval`, or sooner when the active check is due
                       again, or after the backoff of a retryable failure.
                       Watch events wake the object earlier.
```

One event reconciles one Exposure. Nothing is ever synchronized as a whole:
the queue is keyed by object, and the objects that share a hostname are
triggered through a watch when a neighbour changes: a changed `IngressRoute`
wakes every Exposure whose hostname it answers, a changed `IngressRouteTCP`
every Exposure with a TCP route on its entry point, and a route of HOMIE
wakes its Exposure when someone else changes or deletes it.

A provider compares the desired state with what it published before, which
the status carries as `published`: a hostname that leaves the spec is
therefore still observed and gets its records removed. The status is the
only place for that list, for Flux would overwrite an annotation.

## 4. Order of operations

One rule: **a route always changes before its DNS records.** On publication
the route exists before a name points to it. On withdrawal the route goes
first, so the service stops being reachable at once, whatever becomes of the
names afterwards.

| Situation | First | Second |
|---|---|---|
| Internal publication on | `IngressRoute` on the internal entry point | A and TXT records in CoreDNS and MikroTik |
| Internal publication on, `spec.address` or `spec.addresses` | No route is made; one that was there is deleted | `A` and `AAAA` records, one for each address of the spec |
| Internal publication on, `spec.routes` | One object per route: an `IngressRoute` on the HTTPS entry point, an `IngressRouteTCP` on the entry point of its port | A and TXT records in CoreDNS and MikroTik, once for the Exposure |
| External publication on | `IngressRoute` on the external entry point | Public DNS records |
| Internal publication off | `IngressRoute` deleted | DNS records deleted |
| External publication off | `IngressRoute` deleted | Public DNS records deleted |
| Exposure deleted | Both routes | Internal and public DNS records |

An Exposure that names an address has no route and nothing checked: when it
turns from a Service to an address, the route of before goes before its
records change, and while that route cannot go the records stay.

An Exposure that names several routes has one object per route, and the
records follow the whole of them: the names resolve while one object is in
place, stay as they are while none is and a failure may mend it, and go
when none is for good. A route that cannot be made fails alone: the other
routes, and the records, stay. One whose port the site does not serve, or
whose port or hostnames are claimed, loses its object of before; one whose
Service is missing keeps it as it was. A route taken out of the spec loses
its object alone.

DNS follows the route. When the route could not be made for now, the records
are left as they are and the condition says `RouteNotReady`. When the route
is refused for good, a conflict or an object of the route's name that is not
ours, every record of the publication goes, and the condition says that
nothing is published and nothing is left: a name HOMIE does not route never
resolves to the VIP. A hostname claimed by someone else is left out of the
route and of the records alike; the other hostnames of the publication are
published in full, and the condition of the route says the conflict. The
active check reports whether the route answers; it does not hold the DNS
back, and it comes after the records ([06, section 6](06-readiness.md),
[ADR 0003](../adr/0003-the-check-runs-after-the-records.md)).

A provider that is down never causes another provider's correct
configuration to be removed: each provider only ever changes what it owns.
A provider that is off in the configuration is not asked, and its part
counts for neither `Ready` nor `Degraded`
([ADR 0002](../adr/0002-disabled-providers-do-not-degrade.md)). The binary
has no public DNS provider: `external.enabled: true` is an error, published
as nothing. No route, no records, `ExternalUnavailable` on the condition of
the external route.

## 5. Failures, retries, drift, limits

- **Errors** are retryable (timeout, connection refused, `SERVFAIL`, HTTP 5xx)
  or permanent (refused, not authenticated, conflict, not configured).
  A permanent error changes the status once and waits for an event or the next
  drift check. A retryable error changes the status and requeues with
  exponential backoff: 5 s, doubling, capped at 5 minutes.
- **A failed watch** is asked again after a wait: 800 ms, doubling to 30 s,
  and from the start again once a step gets through. A watch that cannot
  reach the API server is not asked thousands of times a second.
- **The active check** keeps its own schedule ([06, section 3](06-readiness.md)):
  a pass runs a check only when the schedule allows one, after `interval`
  for a route that answers and after the backoff for one that does not,
  never sooner than `minInterval` whatever wakes the queue. No route is
  polled. After a restart every route is checked once, for the state of the
  schedule is in the memory of the process.
- **Drift.** Every object is reconciled again after `driftInterval`. The
  provider observes the real state, and a difference from the desired state
  is applied and counted in `homie_drift_detections_total`. A CoreDNS restart
  in memory-only mode or a hand-made change heals on the next check.
- **Concurrency.** At most `concurrency` Exposures reconcile at once. The
  router serializes the requests of one user, so the MikroTik provider
  allows one request in flight.
- **Timeouts.** Every external call has the timeout of its provider. One
  reconciliation is bounded as a whole, so a hung socket cannot pin a worker.
  The active check is bounded per stage ([06, section 1](06-readiness.md)).
- **Restart.** No local state: the controller lists and watches again and
  reconciles what it sees. Finalizers make a deletion that happened while
  HOMIE was down complete after the start.
- **Shutdown.** On SIGTERM the controller stops taking objects, lets the
  reconciliations in flight finish within a bound and exits.

## 6. Observability

- **Endpoints**, plain HTTP on port 8080 of the pod, with no Service of their
  own: `/livez`, `/readyz` and `/metrics`, listed in [the
  operations](../operations.md); the web interface has a listener of its own
  ([08](08-web-interface.md)). Both answer `GET` and `HEAD` alone and close a
  connection that brings no whole request in 30 s. `/readyz` is `503` until the
  first list of Exposures succeeded; HOMIE lists again every 5 s until it does.
- **Logs** are structured (`tracing`), text or JSON, at a level of the
  configuration. `error`: a pass that failed, with the namespace and name of
  the Exposure and what failed. `debug`: every pass. A credential is never
  logged.
- **Events** mark a change of state only ([02, section 4](02-api.md)).
- **Status** is patched only when a condition changed, or the list of the
  published names did, or a line of `status.routes` did;
  `lastTransitionTime` is kept when the status of a condition did not change.
