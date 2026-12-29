# The `Exposure` API

```yaml
apiVersion: homie.twistedminds.ru/v1alpha1
kind: Exposure
metadata:
  name: git
  namespace: git
spec:
  serviceRef:
    name: forgejo
    port: 3000
  internal:
    enabled: true
    hostnames:
      - git.home.example.com
  external:
    enabled: false
```

An `Exposure` describes the wanted availability of a target, not how a
provider implements it. The target is a Service of the same namespace, one
or more addresses outside the cluster, or several routes each behind its
own Service; which of them it is says what is published (section 2). The
object carries no credential and no provider setting: entry points, VIPs,
zones, TTL and TLS resolvers belong to the controller configuration. The
addresses it may carry are the target itself. It names no ingress
implementation either: a change of the implementation changes neither this
schema nor an object in Git
([ADR 0001](../adr/0001-ingressroute-now-gateway-api-later.md)).

An `Exposure` that names an address, for a host outside the cluster
([ADR 0005](../adr/0005-an-exposure-may-name-an-address.md)):

```yaml
apiVersion: homie.twistedminds.ru/v1alpha1
kind: Exposure
metadata:
  name: proxmox
  namespace: infra
spec:
  address: 192.0.2.10
  internal:
    enabled: true
    hostnames:
      - host-01.home.example.com
  external:
    enabled: false
```

One that names several, for a name that resolves to each of them
([ADR 0007](../adr/0007-an-exposure-may-name-several-addresses.md)):

```yaml
apiVersion: homie.twistedminds.ru/v1alpha1
kind: Exposure
metadata:
  name: nodes
  namespace: infra
spec:
  addresses:
    - 192.0.2.11
    - 192.0.2.12
    - 192.0.2.13
  internal:
    enabled: true
    hostnames:
      - node.home.example.com
  external:
    enabled: false
```

One with several routes, each behind its own Service, under one name
([ADR 0008](../adr/0008-an-exposure-may-list-several-routes.md)):

```yaml
apiVersion: homie.twistedminds.ru/v1alpha1
kind: Exposure
metadata:
  name: git
  namespace: git
spec:
  routes:
    - name: web
      protocol: HTTPS
      port: 443
      serviceRef: { name: forgejo, port: 3000 }
    - name: ssh
      protocol: TCP
      port: 22
      serviceRef: { name: forgejo-ssh, port: 22 }
  internal:
    enabled: true
    hostnames:
      - git.home.example.com
  external:
    enabled: false
```

## 1. Schema

Namespaced, group `homie.twistedminds.ru`, version `v1alpha1`, kind
`Exposure`, plural `exposures`, short name `exp`. Status subresource, no
scale subresource.

| Path | Type | Default | Validation |
|---|---|---|---|
| `spec.serviceRef` | object | absent | A Service of the same namespace: `name`, a DNS label, and `port`, an integer from 1 to 65535, `spec.ports[].port` of the Service and not `targetPort`. Exactly one of `serviceRef`, `address`, `addresses` and `routes` |
| `spec.address` | string | absent | An IPv4 or an IPv6 address, and nothing else: no prefix, no zone, no port. At most 45 characters. The schema says `format: ip`, which the API server does not check: a CEL rule does. Exactly one of `serviceRef`, `address`, `addresses` and `routes`; `external` stays off with it |
| `spec.addresses` | list of strings | absent | 1 to 32 IPv4 or IPv6 addresses, each as `address`; unique (`x-kubernetes-list-type: set`: the API server refuses a duplicate by itself). Exactly one of `serviceRef`, `address`, `addresses` and `routes`; `external` stays off with it |
| `spec.routes` | list of objects | absent | 1 to 32 routes, unique by `name` (`x-kubernetes-list-type: map`, keys `name`: the API server refuses a duplicate by itself). A route is `name`, a DNS label of 1 to 63 characters, `protocol`, `HTTPS` or `TCP`, `port`, an integer from 1 to 65535, and `serviceRef`, as `spec.serviceRef` is; no two routes share a port. Exactly one of `serviceRef`, `address`, `addresses` and `routes` |
| `spec.internal.enabled` | boolean | `false` | |
| `spec.internal.hostnames` | list of strings | `[]` | at most 32, unique (`x-kubernetes-list-type: set`: the API server refuses a duplicate by itself) |
| `spec.external.enabled` | boolean | `false` | not with `spec.address` or `spec.addresses` |
| `spec.external.hostnames` | list of strings | `[]` | same as internal |

A hostname is 1 to 253 characters of lowercase letters, digits, dots and
hyphens. Each label is 1 to 63 characters and does not begin or end with a
hyphen. No trailing dot, no wildcard, ASCII only. An uppercase name or a
trailing dot is rejected, not rewritten: the object in Git should be the one
that works.

Six CEL rules in the CRD are enforced by the API server:

- at least one publication is enabled;
- an enabled publication has at least one hostname;
- exactly one of `spec.serviceRef`, `spec.address`, `spec.addresses` and `spec.routes` is set;
- no two routes of `spec.routes` share a port;
- `spec.address` and `spec.addresses` are not combined with an enabled external publication;
- every address is an IPv4 or an IPv6 address.

A field that is there as `null` counts as one that is not there: `kubectl
apply` without `--server-side` removes a field by setting it to `null`, and
an Exposure turns from a Service to an address by that.

The controller makes the same checks again when it turns the object into the
model. An API server without the rules of the CRD lets a wrong object through;
the conditions then say `Failed` with "the spec is not valid: …", and nothing
outside is touched.

That the hostnames are unique is not a CEL rule: Kubernetes has no
`unique()` in CEL, and a rule that used it made the API server refuse the
whole CRD. The set marker does it, structurally, for the hostnames and for
the addresses alike. The marker compares the texts: two spellings of one
address pass the API server, and the controller refuses them, for one
address is one address. The routes are a map by `name`, and the marker does
as much for a name twice.

## 2. Semantics

- **Internal**: a route on the internal entry point and A records that point
  the hostnames at the internal VIP, in CoreDNS and on the router.
- **Records only** (`spec.address` or `spec.addresses`,
  [ADR 0005](../adr/0005-an-exposure-may-name-an-address.md),
  [ADR 0007](../adr/0007-an-exposure-may-name-several-addresses.md)): the
  hostnames of the internal publication get an `A` record for an IPv4 address
  or an `AAAA` record for an IPv6 one, a record for each address of a list,
  so that every name resolves to all of them, in CoreDNS and on the router.
  No Service is looked for, no route is made and the active check does not
  run: nothing of HOMIE's is asked for. `InternalRouteReady` says
  `NotApplicable`, which counts for neither `Ready` nor `Degraded`: `Ready`
  sums up the records. Ownership, seniority, conflicts, drift and the
  finalizer are those of any Exposure. A route that was there goes first:
  the Exposure named a Service before, and a name stops being routed before
  it stops resolving.
- **Several routes** (`spec.routes`,
  [ADR 0008](../adr/0008-an-exposure-may-list-several-routes.md)): the
  names resolve to the internal VIP, as for a Service, and the records are
  written once for the Exposure. Inside, every route has its own object on
  the entry point of the site that serves its port: an HTTPS route on the
  HTTPS entry point, with the TLS of the publication; a TCP route on a TCP
  entry point of the controller configuration (`routes.tcp`), which passes
  the connection through and terminates no TLS. A route whose port no entry
  point serves is `NotConfigured`: nothing is made for it, and the other
  routes are published all the same. A TCP port is like a hostname: an
  older Exposure with a route on it keeps it, and a TCP route of someone
  else on the same entry point takes it; the route says `PortConflict`. A
  hostname an older Exposure claims, or a foreign route, is left out of
  every route, as out of the one route of a Service: every route in place
  says `HostnameConflict`, and nothing is checked until the names are all
  HOMIE's to publish.
  Every route has its own Service, its own check and its own line in
  `status.routes`. A route that leaves the spec loses its object alone:
  the others, and the records, stay.
- **External**: a route on the external entry point and, once a public DNS
  provider exists, public DNS records. An Exposure with several routes is
  like any other there: nothing while no public DNS provider exists.
- The same hostname may appear in both lists. It then resolves to the
  internal VIP inside and to the public address outside.
- A hostname under no zone of a DNS provider is valid for the API. That
  provider writes nothing, and it is no failure of its part
  ([ADR 0004](../adr/0004-a-name-outside-the-zones-is-not-applicable.md)).
  A hostname that no DNS provider that is on has a zone for makes every DNS
  part fail with `ZoneNotManaged`, and `Ready` is `False`.
- External publication is disabled by default, and an error while no public
  DNS provider is configured: no route, no records,
  `ExternalUnavailable` on the condition of the external route and
  `NotConfigured` on that of the public records. With `spec.address` or
  `spec.addresses` it is refused altogether, by the API server and by the
  controller: an address publishes inside only, until a public DNS provider
  exists and the owner decides what may lead to an address from outside.

## 3. Status

```yaml
status:
  observedGeneration: 4
  internal: Enabled
  external: Disabled
  published:
    - { scope: Internal, hostname: git.home.example.com }
  routes:
    - { name: web, protocol: HTTPS, port: 443, ready: true, reason: Served, message: … }
    - { name: ssh, protocol: TCP, port: 22, ready: true, reason: Connected, message: … }
  conditions:
    - { type: Ready, status: "True", reason: AllReady, lastTransitionTime: … }
```

`status.internal` and `status.external` exist for `kubectl get` only.
`status.published` lists the internal names that have their records, in at
least one DNS provider that is on. A name that leaves the spec stays in it
until its records are gone. The seven conditions are always present, so
tooling sees a stable set.

`status.routes` has one line per route of `spec.routes`, in the order of
the spec, and is absent for every other Exposure: the `protocol` and the
`port` as in the spec, and `ready`, `reason` and `message` as a condition
has them. `InternalRouteReady` sums the lines up: the reason and the
message of the first route that is not delivered, or `AllReady` when every
one is.

| Condition | `True` means | Reasons for `False` |
|---|---|---|
| `InternalRouteReady` | The internal route exists as desired and answers over HTTPS ([06](06-readiness.md)); with `spec.routes`, every route does, each its own way | `Disabled`, `NotApplicable`, `ServiceNotFound`, `PortNotFound`, `NotConfigured`, `HostnameConflict`, `PortConflict`, `ObjectNameConflict`, the reasons of the check (`Unrouted`, `HttpStatus`, `DnsNotResolved`, `DnsMismatch`, `DnsUnavailable`, `TcpRefused`, `TcpTimeout`, `TcpUnreachable`, `TlsUntrusted`, `TlsExpired`, `TlsNotYetValid`, `TlsHostnameMismatch`, `TlsRejected`, `TlsHandshakeFailed`, `TlsTimeout`, `HttpTimeout`, `HttpFailed`, `NoReadyEndpoints`, `EndpointsUnavailable`), `Failed` |
| `ExternalRouteReady` | The public route exists as desired and answers. No public DNS provider is written yet: while the publication is asked for, the reason is `ExternalUnavailable` | `Disabled`, `ServiceNotFound`, `PortNotFound`, `ExternalUnavailable`, `Failed`. The active check does not run for it |
| `CoreDNSReady` | Every internal hostname under one of its zones has its A and TXT records; the others are another provider's to write | `Disabled`, `ProviderOff`, `NotApplicable`, `NotConfigured`, `ZoneNotManaged`, `RouteNotReady`, `ConflictingRecord`, `AuthenticationFailed`, `PermissionDenied`, `Failed` |
| `MikroTikReady` | Every internal hostname has its record on the router | the same |
| `ExternalDNSReady` | The public records are in sync. No public DNS provider is written yet: `NotConfigured` while the publication is asked for | `Disabled`, `NotConfigured`, `ServiceNotFound`, `PortNotFound`, `Failed` |
| `Ready` | Every part that counts is ready | the reason of the first one that is not; `Failed` when nothing is requested |
| `Degraded` | At least one part that counts is not ready because of a failure or a conflict | `NotDegraded`; when `True`, the reason of the first such part, in the order of this table |

The reasons for `True` of a route are `Served` (the check passed over
HTTPS), `Connected` (a TCP route is asked and answers, and a backend of
its Service is ready) and `Applied` (the object is as desired and no check
is configured); `Ready` says `AllReady`.

`Disabled` (not requested by the spec) and `ProviderOff` (the provider of the
part is off in the configuration) are states that count for nothing: nothing
is asked of the part, and `Ready` and `Degraded` pass over it. `NotConfigured`
is different: the part is asked for, and no provider that is on delivers it.
That is an error, like `ExternalUnavailable`, a conflict or a failure, and it
is degraded. Decided on 2026-12-26,
[ADR 0002](../adr/0002-disabled-providers-do-not-degrade.md). `NotApplicable`
counts for nothing too: the provider is on, and none of the names is under
one of its zones ([ADR 0004](../adr/0004-a-name-outside-the-zones-is-not-applicable.md));
or the Exposure names an address, and there is no route to make
([ADR 0005](../adr/0005-an-exposure-may-name-an-address.md)).

- A site without the router has `MikroTikReady=False` with `ProviderOff`, and
  its Exposures are `Ready`.
- Internal names need one DNS provider at least. With none on,
  `CoreDNSReady` and `MikroTikReady` say `NotConfigured`.
- `external.enabled: true` needs a public DNS provider. Until one exists, the
  publication is an error: `ExternalUnavailable` and `NotConfigured`, no
  route, no records.
- An Exposure that names an address has `InternalRouteReady=False` with
  `NotApplicable`, `INTERNAL = Enabled`, and is `Ready` on its records.

A condition keeps its `lastTransitionTime` while its status does not change.

A route is ready when its object is what HOMIE wants and the route answers:
HOMIE asks for it over HTTPS, as a client does ([06](06-readiness.md)). A
TCP route is asked for a connection on its port, and the Service behind it
has to have an endpoint that is ready. When the check is off, the object
alone counts. Neither a condition nor a reason names an ingress
implementation.

## 4. Events

An event marks a change of state, and only that: the status carries
everything else. They are written in the namespace of the Exposure, through
`events.k8s.io`, and the recorder of `kube` aggregates the repeats. The pod
that wrote one is its `source`, from `CONTROLLER_POD_NAME` of the Deployment.

| Type | Reason | When |
|---|---|---|
| Normal | `Published` | The condition `Ready` turned `True` |
| Normal | `Unpublished` | The cleanup after a deletion finished |
| Warning | `ObjectNameConflict` | The cleanup after a deletion left a route of that name that is not this Exposure's: not made by HOMIE, or made by HOMIE for another Exposure |
| Warning | `HostnameConflict` | A condition turned to it: a hostname is claimed by another Exposure or by a foreign route |
| Warning | `PortConflict` | A condition turned to it: a TCP port is claimed by an older Exposure, or a TCP route of someone else binds the entry point that serves it |
| Warning | `ConflictingRecord` | A condition turned to it: a DNS record exists without HOMIE's ownership marker |
| Warning | `ExternalUnavailable` | A condition turned to it: `external.enabled` without a public DNS provider |
| Warning | `ProviderFailed` | A retryable error failed three passes in a row: one event, not one a pass |

A condition that changes back and forth says so each time it turns, and two
conditions that turn to the same reason in one pass make two events: each
says what its part found. The
events of a restart are none: a condition that did not change makes no
event, and after a restart nothing changed. A provider that is off makes no
event either.

## 5. Printer columns

```
NAMESPACE   NAME   INTERNAL   EXTERNAL   READY
git         git    Enabled    Disabled   True
```

`INTERNAL` and `EXTERNAL` read `status.internal` and `status.external`;
`READY` reads the `Ready` condition. `Enabled` says that the spec asks for
the publication: an Exposure that names an address shows `INTERNAL = Enabled`
all the same.

## 6. Compatibility

- Within `v1alpha1` no field is renamed, retyped or removed, and nothing
  becomes required. A new field is optional and has a default.
- `spec.serviceRef` became optional when `spec.address` came: an object with
  `serviceRef` alone means what it meant, and is not touched
  ([ADR 0005](../adr/0005-an-exposure-may-name-an-address.md)).
- `spec.addresses` came next to `spec.address`: an object with `address`
  alone means what it meant, the two are exclusive, and one of them is what
  an Exposure that names addresses has
  ([ADR 0007](../adr/0007-an-exposure-may-name-several-addresses.md)). A
  list may hold addresses of both families: a name then has an `A` and an
  `AAAA` record, which one address alone could not give it.
- `spec.routes` came next to them: an object with `serviceRef`, `address`
  or `addresses` alone means what it meant, the four are exclusive, and the
  objects of the one route of before keep their names
  ([ADR 0008](../adr/0008-an-exposure-may-list-several-routes.md)). An
  Exposure that goes from a Service to several routes, or back, loses the
  objects of before and keeps its records.
- A new provider must be fully derivable from the existing spec, otherwise
  it gets a new optional field in the same release that introduces it.
- Provider settings never enter the spec: a site changes them in the
  controller configuration, not in its Exposures.
- The contract names no ingress implementation. A change of the
  implementation changes neither the schema nor an object in Git.
