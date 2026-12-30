# Architecture

HOMIE is one Rust binary in one pod that turns `Exposure` objects into routes
and DNS records, or into records alone when the Exposure names addresses
instead of a Service
([ADR 0005](../adr/0005-an-exposure-may-name-an-address.md),
[ADR 0007](../adr/0007-an-exposure-may-name-several-addresses.md)). An
Exposure may list several routes, HTTPS and TCP, each behind its own Service
([ADR 0008](../adr/0008-an-exposure-may-list-several-routes.md)).
It owns no database and keeps no local state:
everything is read back from the cluster and from the external systems on
every reconciliation.

The routes are `IngressRoute` objects of Traefik today, and
`IngressRouteTCP` for those over TCP. The contract of
`Exposure`, the domain model and the objects in Git depend on no ingress
implementation: the implementation lives in one renderer, and the active check
of a route makes up for the status the `IngressRoute` lacks.
[ADR 0001](../adr/0001-ingressroute-now-gateway-api-later.md)

## 1. Boundaries

| | |
|---|---|
| Inputs | `Exposure` objects, the controller configuration (ConfigMap), secrets (Secrets, mounted as files) |
| Outputs | Route objects through the Kubernetes API (`IngressRoute` and `IngressRouteTCP` of Traefik), DNS records through RFC 2136 (CoreDNS) and REST (MikroTik), status, events, metrics |
| Checks | DNS queries to the resolver the clients use, TLS connections to the entry point, and for a TCP route a connection to its port and a read of the EndpointSlices of its Service: the active check of a route, [06](06-readiness.md) |
| Out of scope | An ingress, a DNS server, IPAM, an ACME client, firewall, NAT, DHCP, any router configuration except HOMIE's own DNS records |

Flux owns the CRD, the deployment, RBAC, the configuration, the secrets and
the `Exposure` objects. HOMIE owns only what it derives from them.

## 2. Components

| Component | Responsibility | Today |
|---|---|---|
| `api` | `Exposure` types, CRD generation, the resource turned into the model, conditions | written |
| `model` | The domain model: owner, the target (a Service, an address or several, or several routes), scopes, hostnames. No type of Kubernetes, none of an ingress | written |
| `renderer` | The model into the objects of one ingress implementation. Pure. Today `traefik` | written |
| `readiness` | The active check that a route answers: DNS, TCP, TLS, HTTP, the endpoints of a Service, its schedule, [06](06-readiness.md) | written |
| `config` | Loading and validation of the controller configuration | every section |
| `planner` | Pure functions of the spec and of the state around it: which hostnames and which TCP ports another Exposure publishes ([04](04-ownership.md)), and what is to become of the records of a name ([03](03-providers.md)) | both |
| `providers` | I/O for one external system each. A provider reads the world (`observe`), a pure function decides (`plan`), the provider writes (`apply`) | routes, CoreDNS and MikroTik; no external DNS provider |
| `controller` | The kube controller: queue, order of steps, finalizer, status, events | written |
| `observability` | Log subscriber, metrics, health endpoints | written |
| `crypto` | The one crypto provider of the binary | written |

Decision-making never does I/O. A provider reads the world (`observe`), a
pure function decides (`plan`), the provider writes (`apply`). Plans are
unit-tested without a cluster, a DNS server or a router. The same holds for
the layers above the providers: the model knows neither Kubernetes nor an
ingress, the renderer knows the ingress and nothing of the wire, a provider
knows the wire and decides nothing. A second ingress implementation adds a
renderer and a provider: nothing above them changes.

## 3. Reconciliation of one Exposure

```
reconcile(exposure):
 1  Being deleted?  -> cleanup of every provider in the order of section 4,
                       then remove the finalizer. An error keeps the finalizer,
                       and the status says which part and why.
 2  Add the finalizer if missing, before any external change.
 3  Validate the spec, then the Service: it exists, and so does its port.
                       An Exposure that names an address has no Service: the
                       step is empty for it. With several routes, the step
                       runs for the Service of every route.
                       Failure -> status, no external change.
 4  Conflicts of hostnames with other Exposures and with foreign routes
                       (04-ownership). A conflicting hostname is skipped.
                       With several routes, one object per route, each on
                       the entry point the site serves its port on; a TCP
                       port claimed by another Exposure, or by a TCP route
                       of someone else on that entry point, is skipped as
                       well.
 5  Build the desired state from the spec and the configuration.
 6  Providers in a fixed order: routes, then CoreDNS, then MikroTik, each
                       one that is configured. Each one observes, plans and
                       applies. The error of one does not stop the others,
                       except for the dependencies of section 4. A publication
                       that is off has its route removed here. What the spec
                       names no more goes here as well.
 6a The active check of the internal route, after its records and within
                       the limits of its schedule (06): the name resolves when
                       the check asks for it. With several routes, each one
                       in place is asked its own way. The result is the
                       condition of the route in 7.
 7  Status: collect the conditions, those of the routes from the active check,
                       the list of the published hostnames and a line per
                       route of `spec.routes`. Patch only on a change.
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
the status carries as `published`. A hostname that leaves the spec is
therefore still observed and gets its records removed. The status is the
only place for that list: Flux would overwrite an annotation.

## 4. Order of operations

One rule: **a route always changes before its DNS records.** On publication
the route exists before a name points to it. On withdrawal the route goes
first, so the service stops being reachable at once, whatever becomes of the
names afterwards.

| Situation | First | Second |
|---|---|---|
| Internal publication on | `IngressRoute` on the internal entry point | A and TXT records in CoreDNS and MikroTik |
| Internal publication on, `spec.address` or `spec.addresses` | No route is made; one that was there is deleted | `A` and `AAAA` records, one for each address of the spec |
| Internal publication on, `spec.routes` | One object per route: an `IngressRoute` on the HTTPS entry point, an `IngressRouteTCP` on the entry point of its port | `A` and TXT records in CoreDNS and MikroTik, once for the Exposure |
| External publication on | `IngressRoute` on the external entry point | Public DNS records |
| Internal publication off | `IngressRoute` deleted | DNS records deleted |
| External publication off | `IngressRoute` deleted | Public DNS records deleted |
| Exposure deleted | Both routes | Internal and public DNS records |

An Exposure that names an address has no route: nothing is ahead of its
records, and nothing is checked
([ADR 0005](../adr/0005-an-exposure-may-name-an-address.md),
[ADR 0007](../adr/0007-an-exposure-may-name-several-addresses.md)). Its
hostnames are claimed and skipped as those of any Exposure, and when it
turns from a Service to an address the route of before goes before its
records change; while that route cannot go, for now or for good, the records
stay as they were.

An Exposure that names several routes
([ADR 0008](../adr/0008-an-exposure-may-list-several-routes.md)) has one
object per route, and the records follow the whole of them: the names
resolve while one object is in place, stay as they are while none is and a
failure may mend it, and go when none is for good. A route that cannot be
made fails alone: the other routes, and the records, stay. One whose port
the site does not serve, or whose port or hostnames are claimed, loses its
object of before; one whose Service is missing keeps it as it was. A route
taken out of the spec loses its object alone.

DNS follows the route. When the route could not be made for now, the records
are left as they are and the condition says `RouteNotReady`. When the route
is refused for good, a conflict or an object of the route's name that is not
ours, every record of the publication goes, and the condition says that
nothing is published and nothing is left: a name HOMIE does not route never
resolves to the VIP. A hostname claimed by someone else is left out of the
route and of the records alike; the other hostnames of the publication are
published in full, and the condition of the route says the conflict. The
active check reports whether the route answers; it does not hold the DNS
back, and it comes after the records
([06, section 6](06-readiness.md), [ADR 0003](../adr/0003-the-check-runs-after-the-records.md)).
A provider that is down never causes another provider's correct
configuration to be removed: each provider only ever changes what it owns.
A provider that is off in the configuration is not asked, and its part
counts for neither `Ready` nor `Degraded`
([ADR 0002](../adr/0002-disabled-providers-do-not-degrade.md)).

External publication needs a public DNS provider. Until one exists,
`external.enabled: true` is an error, published as nothing: no route, no
records, `ExternalUnavailable` on the condition of the external route.

## 5. Failures, retries, drift, limits

- **Errors** are retryable (timeout, connection refused, `SERVFAIL`, HTTP 5xx)
  or permanent (refused, not authenticated, conflict, not configured).
  A permanent error changes the status once and waits for an event or the next
  drift check. A retryable error changes the status and requeues with
  exponential backoff: 5 s, doubling, capped at 5 minutes.
- **A failed watch** is asked again after a wait: 800 ms, doubling to 30 s,
  and from the start again once a step gets through. A watch that cannot
  reach the API server is not asked thousands of times a second.
- **The active check** keeps its own schedule ([06, section 3](06-readiness.md)).
  A pass runs a check only when the schedule allows one, and comes back when
  the next is due: after `interval` for a route that answers, after the
  backoff for one that does not, never sooner than `minInterval` whatever
  wakes the queue. No route is polled. The state of the schedule is in the
  memory of the process, so after a restart every route is checked once.
- **Drift.** Every object is reconciled again after `driftInterval`. The
  provider observes the real state, and a difference from the desired state
  is applied and counted in `homie_drift_detections_total`. A CoreDNS restart
  in memory-only mode or a hand-made change heals on the next check.
- **Concurrency.** At most `concurrency` Exposures reconcile at once. The
  router serializes the requests of one user anyway, so the MikroTik provider
  allows one request in flight.
- **Timeouts.** Every external call has the timeout of its provider. One
  reconciliation is bounded as a whole, so a hung socket cannot pin a worker.
  The active check is bounded per stage ([06, section 1](06-readiness.md)).
- **Restart.** No local state: the controller lists and watches again and
  reconciles what it sees. Finalizers make a deletion that happened while
  HOMIE was down complete after the start.
- **Shutdown.** On SIGTERM the controller stops taking objects, lets the
  reconciliations in flight finish within a bound and exits.

## 6. Controller configuration

A YAML file from a ConfigMap, path given by `--config`. Unknown keys are an
error. Durations are whole seconds. Addresses are documentation ranges.

```yaml
clusterId: home-1              # owner identity in markers, one per cluster
driftIntervalSeconds: 600
concurrency: 4
internalVip: 192.0.2.10        # target of the records of a Service

routes:
  renderer: traefik            # the only renderer today
  entryPoints: { internal: private, external: public }   # must differ
  tls:
    internal: { secretName: wildcard-home-example-com }  # or resolver, or default: true
    external: { resolver: letsencrypt }
  tcp:                         # the ports of the TCP routes, one entry point each
    internal: [{ port: 22, entryPoint: ssh }]

readiness:                     # absent: no active check, no task, no traffic (06)
  resolver: 192.0.2.53:53      # the DNS server the clients use
  port: 443                    # the port of the entry points
  caFiles: []                  # more CAs to trust, on top of the system store
  insecureTLS: false           # off. On: every certificate is accepted (06, section 5)
  timeouts: { dns: 5, tcp: 5, tls: 10, http: 10, endpoints: 5 }
  schedule: { interval: 300, minInterval: 30, backoff: 5, maxBackoff: 120 }

dns: { ttlSeconds: 300 }       # of the records, in every DNS provider

coredns:                       # absent: the provider is off
  server: 192.0.2.53:1053
  zones: [home.example.com]    # the zones homie may write. The longest match wins
  tsig: { keyName: homie-key.example.com, secretFile: /secrets/tsig/tsig.key }
  timeoutSeconds: 10

mikrotik:                      # absent: the provider is off
  url: https://192.0.2.1       # HTTPS only
  caFile: /secrets/mikrotik/ca.crt       # optional: a CA of your own
  usernameFile: /secrets/mikrotik/username
  passwordFile: /secrets/mikrotik/password
  timeoutSeconds: 15

log: { level: info, format: text }   # error…trace; text or json
```

These are the keys the binary reads, and no other: an unknown one is an
error. The committed example
([`deploy/examples/configmap.example.yaml`](../../deploy/examples/configmap.example.yaml))
lists them with what each means, and a test reads it back.

- A provider whose section is absent is not constructed: no background task,
  no network traffic.
- Secrets reach HOMIE as files. They are read at the start, never logged, and
  a rotation is a restart.
- The configuration is not reloaded: a change is a new pod.
- The controller refuses to start when the configuration is contradictory:
  equal entry points, a TLS part with none or several keys, a TCP port of
  `routes.tcp` that is 0, a TCP port or a TCP entry point listed twice, a
  TCP entry point that is an HTTPS entry point, a TCP port that is the port
  of the HTTPS entry points, a `clusterId`
  that is empty, holds `/` or is longer than 63 characters, a zero drift
  interval, a `concurrency` of 0, a `dns.ttlSeconds` of 0, a port of the
  check, of its resolver or of the CoreDNS server
  that is 0, a timeout of 0, `caFiles`
  together with `insecureTLS`, a schedule of the check that spins or stalls,
  a `mikrotik.url` that carries a user, and a `mikrotik.url` that is not the
  origin of an `https://` address. A zone that is a suffix of another zone
  is refused at the start as well.
- A TLS part of `routes.tls` is one key: `secretName`, `resolver` or
  `default: true`. It reads the same on one line or on several.
- A TCP port of `routes.tcp` is one entry point: the one that listens on it
  for that publication. The port of the HTTPS entry points is the port of
  the check, `readiness.port`, and 443 without a check: no TCP route may
  take it.
- The example that is committed
  ([`deploy/examples/configmap.example.yaml`](../../deploy/examples/configmap.example.yaml))
  is read by a test: it must parse and pass every rule.

## 7. Observability

| Metric | Kind | Labels |
|---|---|---|
| `homie_reconciliations_total` | counter | `result`: `ok`, `retry`, `error` |
| `homie_reconcile_duration_seconds` | histogram | |
| `homie_reconcile_errors_total` | counter | `reason`: what failed in the pass, one word: `forbidden`, `not_found`, `conflict`, `invalid`, `timeout`, `server`, `api`, `transport`, `protocol`, `bug`, `other` |
| `homie_provider_operations_total` | counter | `provider`: `traefik`, `coredns`, `mikrotik`; `operation`: `route`, `route_removal`, `records`, `records_removal`; `result`: `in_sync`, `changed`, `conflict`, `not_managed`, `retryable_error`, `permanent_error` |
| `homie_provider_operation_duration_seconds` | histogram | `provider`, `operation` |
| `homie_managed_resources` | gauge | `kind`: `route`, `record`; `provider` |
| `homie_drift_detections_total` | counter | `provider` |

Labels come from fixed sets. No name, namespace or hostname is ever a label.
A removal that found nothing is `in_sync`, not `changed`: a publication that
is off has its route looked for on every pass. A route is counted per
object: one per publication, and one per route of `spec.routes`.

- **Endpoints**, plain HTTP on port 8080 of the pod, served by `hyper`,
  already in the dependency graph. No Service of their own: the probes of
  the pod, the API server on behalf of a collector.
  - `/livez`: `200` while the process serves.
  - `/readyz`: `503` until the first list of Exposures succeeded, `200`
    from then on. HOMIE lists again every 5 s until it does: a pod that is
    not ready is not replaced for that alone.
  - `/metrics`: Prometheus, text.
- **Logs** are structured (`tracing`), text or JSON, at a level of the
  configuration. `info`: the start of the process. `warn`: what works, but
  not as configured. `error`: a pass that failed, with the namespace and
  name of the Exposure and what failed. `debug`: every pass. A credential is
  never logged.
- **Events** mark a change of state only ([02, section 4](02-api.md)):
  published, unpublished, a conflict, a provider that is asked for and not
  configured, a provider that keeps failing. The recorder of `kube`
  aggregates the repeats.
- **Drift** is counted when a pass that came due by the clock, with nothing
  failing before it, ends in a write. `kube` does not tell a reconciler why
  it was woken, so the pass keeps its own due times: a wake that is on time
  and owed to nothing else is a drift check.
- **Status** is patched only when a condition changed, or the list of the
  published names did, or a line of `status.routes` did;
  `lastTransitionTime` is kept when the status of a condition did not change.

## 8. Code layout

Every directory is a module with a `mod.rs`; a unit test is `<name>_tests.rs`
next to the code it tests. No file exceeds 500 lines.

```
src/
  lib.rs
  crypto.rs             the one crypto provider of the binary
  main.rs               the arguments, `homie crd`, the start of the runtime
  api/
    mod.rs              `crd_json`: what `homie crd` prints
    exposure.rs         Exposure spec and status types, CRD derive and its rules
    convert.rs          the resource turned into the domain model
    conditions.rs       the seven conditions, and what they say. Pure
  model/
    mod.rs
    exposure.rs         owner, Service, routes, scopes, publications
    hostname.rs         hostname validation
  config/
    mod.rs
    app.rs              the configuration as a whole, and its rules
    load.rs             the file, and the argument that names it
    routes.rs           the `routes` section, with the TCP ports
    readiness.rs        the `readiness` section
    dns.rs              `dns`
    coredns.rs          `coredns`
    mikrotik.rs         `mikrotik`
    log.rs              `log`
  renderer/
    mod.rs              labels, annotations and owner reference of a rendered object
    traefik.rs          IngressRoute and IngressRouteTCP: the types of Traefik live here and nowhere else
  readiness/
    mod.rs              stages, failures, the report of a check
    prober.rs           the stages in order
    dns.rs              the hostname resolves to the expected address
    tcp.rs              the entry point accepts a connection
    tls.rs              trust store, handshake, what a certificate error means
    insecure.rs         the verifier that verifies nothing, for `insecureTLS`
    http.rs             one GET over the TLS connection
    endpoints.rs        the Service behind a TCP route has an endpoint that is ready
    verdict.rs          what an answer means
    backoff.rs          the wait before the next check of a route that is not ready
    schedule.rs         when a check is due, and when the next one is
  planner/
    mod.rs
    conflicts.rs        the hostnames and the TCP ports an older Exposure
                        publishes. Pure
    dns.rs              what becomes of the records of a name, from what is
                        observed and what is wanted. Pure, and shared by the
                        two DNS providers
  providers/
    mod.rs              the error of a provider, the DNS providers behind one
                        type, and `start`
    route/
      mod.rs
      rules.rs         the hostnames and the entry points a rule claims. Pure
      plan.rs          create, update, in sync, foreign; and whose object it
                        is. Pure
      conflicts.rs     the hostnames a foreign route answers, and the TCP
                        route that takes an entry point. Pure
      kube.rs          the requests: apply, read, delete
      reconcile.rs     observe, plan, apply for a publication or for one route
    coredns/
      mod.rs            the client: the key, the listener, the exchange
      message.rs        the DNS messages: queries and UPDATE. Pure
      exchange.rs       TCP, TSIG, what a reply means
    mikrotik/
      mod.rs            the client: the credentials, the listener, reconcile
      record.rs         a record of the menu, its fields, its marker. Pure
      rest.rs           HTTPS, Basic authentication, what a status means
  controller/
    mod.rs              the loop and its caches; when it stops
    context.rs          what a pass has at hand, and when it is due again
    reconcile.rs       one Exposure from the spec to the status
    routes.rs          the route of one publication
    multi.rs            the routes of `spec.routes`: one object each, and the sweep of what the spec names no more
    multi_check.rs      the active check of each route of `spec.routes`
    dns.rs              the records of one publication, in every provider
    service.rs          the Service and its port
    check.rs            the active check inside a pass
    status.rs           the status patch
    finalizer.rs        the finalizer
    deletion.rs         the pass of an Exposure that is being deleted
    events.rs           the events, and when one is emitted. Pure
    triggers.rs         which Exposures a changed route concerns. Pure
  observability/
    mod.rs              the start: the recorder, the endpoints, the readiness
    endpoints.rs        /livez, /readyz, /metrics
    metrics.rs          the metrics, and their fixed labels
    log.rs              the subscriber: text or JSON
tests/
  readiness_probe.rs    the check against DNS and TLS servers of the test process
  readiness_certs.rs    the certificate and the trust store: validity, names, several CAs
  readiness_bounds.rs   one bound for every stage, and what the check puts on the wire
  controller_pass.rs    a pass of the controller against a stand-in for the API server
  controller_check.rs   the active check inside a pass
  controller_dns.rs     the records inside a pass, against the stand-in of the router
  controller_records.rs a provider that is off and none at all; the check after the records
  controller_check_generation.rs a new generation of the Exposure starts the count of the failed checks
  controller_finalizer.rs the finalizer next to those of others; a deletion that waits, and one that leaves a foreign route
  controller_shutdown.rs the controller whole, stopped while a pass is in flight
  controller_streams.rs the watches of the controller when the API server cannot be reached: a stream that failed waits before it is asked again
  controller_watches.rs the watches of the controller against the API server: one per kind it watches, and all let go when it ends
  controller_address.rs an Exposure that names an address: no Service looked for, no route, no check; a list of addresses and its changes
  controller_address_conflicts.rs the same against a foreign record, a claimed name, a refused spec
  controller_routes.rs an Exposure with several routes: one object per route, a line per route, and the fate of one apart from the others
  controller_routes_check.rs the check of a TCP route inside a pass, and the conflicts of a TCP port
  controller_routes_cleanup.rs the records of several routes written once, the deletion, and what a second controller finds
  controller_service.rs the Service of a spec inside a pass: read from the API server when a pass looks for it, missing, or without the port
  route_apply.rs        the apply of a route: server-side, forced, never over a foreign object
  route_removals.rs     the removal of a route: only ours, this Exposure's, and gone is gone
  renderer_crd.rs       every object the renderer makes, against the fields the CRD of Traefik declares
  coredns_update.rs     the CoreDNS client against a CoreDNS container
  coredns_address.rs    the same for an address: `AAAA`, a change of family, a key without `AAAA`, several addresses
  coredns_others.rs     a record it did not write, under the marker of homie: nothing is sent
  mikrotik_records.rs   the MikroTik client against the stand-in for the router
  mikrotik_ownership.rs what of a name is homie's: the marker, and a record of ours disabled by hand
  mikrotik_errors.rs    what the router answers when it refuses
  mikrotik_router.rs    the MikroTik client against a real router, told by the environment
  stand_in_router.rs    the stand-in for the router: two failures that name the same request
  deploy.rs             what is committed for the cluster
  no_site.rs            that no address or name of a site is written anywhere
  no_doc_refs.rs        that a comment of the code names no document and no decision
  docs_config.rs        what the installation document says of the configuration, against the code
  docs_design.rs        what the documents of the design say, against the tree and the code
  docs_schema.rs        the schema table of the API document, against the CRD of the code
  docs_status.rs        the reasons, the events and the metrics of the documents, against the code
  docs_gate.rs          the gate: `tests/scripts/lines.sh`, `tests/scripts/check.sh` and the CI
  docs_layout.rs        the code layout of this document, against the files that are there
  fixtures/             the fields the CRD of Traefik declares under `spec`
  common/               the servers and the stand-in the tests share
  scripts/             the gate: check.sh and lines.sh
```

Next to every file that has a pure function is its `<name>_tests.rs`.

## 9. Build and delivery

- `Cargo.lock` is committed. Dependencies are pinned in the lock file and
  carried with exactly the features this crate uses. One crypto provider for
  the whole binary, `aws-lc-rs`: its key exchange begins with the
  post-quantum group `X25519MLKEM768`. `ring` is not in the graph, for it
  offers no post-quantum group
  ([ADR 0006](../adr/0006-the-crypto-provider-is-aws-lc-rs.md)).
- `tests/scripts/check.sh` is what has to pass before a change is a change,
  and what the CI runs: `cargo fmt --check`, `cargo clippy --all-targets
  -D warnings`, `cargo test`, and that no file is longer than 500 lines.
  It needs Rust 1.100 or later, the `openssl` command, which makes the
  certificates of the tests, and `cmake`, which builds the C code of
  `aws-lc-sys`. The CI audits the dependencies against the
  advisories of RustSec.
- `homie crd` prints the CRD as JSON; the printed file is committed as
  `deploy/manifests/crd.json`, and a test reads it back and compares it
  with what the code prints.
- One image, `linux/amd64` and `linux/arm64`: a static binary (`musl`) in
  `distroless`, as non-root, with the certificates of the system roots and
  nothing else. The bases are pinned by digest, the binary is built from the
  committed `Cargo.lock`, and the same commit gives the same image. The
  CI builds each architecture on a runner of that architecture. The
  Dockerfile is `deploy/image/Dockerfile`; the context is the root of the
  repository, of which the image takes the binary alone, with its mode of
  execution given in the Dockerfile: an artifact of the CI keeps no mode of
  a file. Before anything is pushed, the CI builds the image of the
  architecture of its runner and runs it: the binary has to start, and what
  it prints of the CRD is the committed CRD.
- Releases are Git tags `vX.Y.Z`, equal to the version of `Cargo.toml`. The
  CI builds the image of a tag, and prints its digest: a site pins the image
  by it. The message of the tag is the subjects of its `feat`, `fix` and
  `perf` commits since the tag before, and the Release on GitHub is made by
  the CI of the same commits: a section per type, one line per commit, with
  its scope and its hash, then the image with its digest and the link of
  the whole change. `git log` writes both: there is no script.
- Not through `cross`. cross 0.2.5 runs `rustup toolchain add` when it does
  not find the toolchain of the host in its own list, and for rustup that is
  an update: the `stable` of the host moves to the latest release, without
  anyone asking. The CI builds on a runner of each architecture instead.
- `deploy/` holds three directories. `manifests/`: the CRD, the namespace,
  RBAC (the service account, a cluster role and its binding), the
  deployment, and a kustomization of the four. `image/`: the Dockerfile.
  `examples/`: an example of the configuration, four `Exposure` objects,
  one of a Service, one of an address, one of several addresses and one of
  several routes, and the three files of the GitOps example with Flux. No
  site value in any of them,
  and a test reads every file to be sure: addresses in the ranges of
  documentation only, names under `example.com` or names of the platform.

## 10. Footprint

| Measure | Target |
|---|---|
| Idle RSS | up to 32 MiB |
| Memory limit | 64 MiB |
| CPU request | 10m |

The design serves the target: one process, two runtime worker threads, three
informer caches (Exposures, IngressRoutes, IngressRouteTCPs), no
state of its own, status patches only on change, and one `GET` per
publication, per route of `spec.routes`, and per pass to the API server, and
one for the Service that a pass looks for: a Service is read when it is
needed and cached nowhere.
The numbers were measured with 1, 10 and 100
Exposures on a single-node cluster.

## 11. Tests

| Level | What | Where |
|---|---|---|
| Unit | the model, the CRD, the configuration, the renderer, what an answer means, the backoff and the schedule, the errors of a certificate, the conditions, the plan of a route, the rules a foreign route claims, the plan of the records, a record of the router, what the router answers, what the metrics count, the events, which names a pass asks of its providers; the routes of the spec and of the status, the TCP ports of the site and the entry point of a route, the endpoints of a TCP route, which Exposures a changed TCP route concerns | `src/**/*_tests.rs` |
| Integration | the active check against DNS and TLS servers of the test process; a pass of the controller against a stand-in for the API server of this process (the finalizer, the apply, the status, the deletion, what is not sent again, the active check inside a pass and after its records, the records inside a pass, the conditions of a provider that is off and of none; a pass for an Exposure that names an address: records without a Service, a route or a check, a changed address and a changed family, a list of addresses and its changes, the change of the target in both ways, its conflicts and its refused specs (`controller_address.rs`, `controller_address_conflicts.rs`); a pass for an Exposure that names several routes: one object per route whatever the order of the list, a line per route in the status, a route taken out of the spec, a port the site does not serve, a missing Service, an object of another Exposure at the name of a route, the shorthand and the routes in both ways, the check of a TCP route and the conflicts of its port, the records written once, the deletion and what a second controller finds (`controller_routes.rs`, `controller_routes_check.rs`, `controller_routes_cleanup.rs`); the whole controller against the stand-in with its watches open, stopped while a pass is in flight; the CoreDNS client against a CoreDNS container (`coredns_update.rs`, and an address of either family in `coredns_address.rs`); the MikroTik client against a stand-in for the router, and against a real router when the environment tells of one (`mikrotik_router.rs`); what is committed for the cluster, and that no address or name of a site is written anywhere | `tests/` |
| Cluster | what only a real cluster has: a load balancer with two VIPs, a firewall between them, a real RouterOS, the watch streams of `kube` under a real network | a cluster of a site, after a separate approval |

The tests that need more than the process are ignored by default. Eight
talk to a CoreDNS container, in `coredns_update.rs` and `coredns_address.rs`;
they need Docker and the image `coredns/coredns:1.15.0`:

```sh
docker pull coredns/coredns:1.15.0
cargo test --test coredns_update --test coredns_address -- --ignored
```

One talks to a real router of MikroTik, `mikrotik_router.rs`: the head of
the file says which variables tell it of the router, and what the router
needs first.
