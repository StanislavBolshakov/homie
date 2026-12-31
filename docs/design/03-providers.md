# Providers

## 1. Contract

A provider reads the world, a pure function decides what changes, and the
provider writes. The decision does no I/O, and the controller wires the
providers explicitly, in the order of [01, section 4](01-architecture.md).

- The error of a provider is retryable (a timeout, a refused connection, a
  5xx) or permanent (refused, not authenticated, conflict, not configured).
  A permanent error carries the reason that the condition shows; a retryable
  one is `Failed`.
- The routes are functions: `route::plan` decides, from the rendered object
  and the live one, whether anything has to be sent; `route::conflicts`
  finds the hostnames a route of someone else answers, and the entry points
  its TCP routes take; `route::reconcile` sends through the Kubernetes API;
  `route::remove` deletes.
- `CoreDNS` and `MikroTik` share one pure planner for DNS records,
  `planner::dns` ([07](07-dns-providers.md)): the provider observes, the
  planner decides, and a foreign record is a `Conflict`, not an error.
- A DNS provider is on by its section of the configuration and off without
  it. The binary has no provider of the external records: `ExternalDNSReady`
  says `NotConfigured`, and `external.enabled: true` is an error
  ([02, section 3](02-api.md)).
- A new provider is a module under `providers/` with a section of the
  configuration and a condition in the status; the planners of the others
  do not change. A second ingress implementation is a renderer and a
  provider of its own; nothing above them changes.

## 2. Traefik

The object is made by the renderer, `renderer::traefik`: a pure function of
the domain model and the `routes` section of the configuration. The provider
applies what it made, observes it and deletes it. The types of Traefik live
in that renderer alone
([ADR 0001](../adr/0001-a-model-of-its-own-and-ingressroute.md)). One
`IngressRoute` of `traefik.io/v1alpha1` per publication, in the namespace of
the Exposure, named `<name>-internal` and `<name>-external`. A name over
253 characters keeps the head of the name and gets a dash and eight hex
digits of a digest of the whole name before the suffix.

```yaml
apiVersion: traefik.io/v1alpha1
kind: IngressRoute
metadata:
  name: git-internal
  namespace: git
  labels:
    app.kubernetes.io/managed-by: homie
    homie.twistedminds.ru/scope: internal
  annotations:
    homie.twistedminds.ru/owner: home-1/git/git/5d5a…
  ownerReferences: [… Exposure git, controller: true, blockOwnerDeletion: true]
spec:
  entryPoints: [private]
  routes:
    - kind: Rule
      match: Host(`git.home.example.com`)
      services:
        - { kind: Service, name: forgejo, port: 3000 }
  tls:
    secretName: wildcard-home-example-com
```

- `entryPoints` has exactly one member: an `IngressRoute` without entry
  points binds to all of them, so the renderer never leaves the list empty.
- The internal and the external entry point must differ, or the controller
  refuses to start: a private route must never reach the public entry point.
- The rule is ``Host(`a`) || Host(`b`)``. A hostname is validated as a plain
  DNS name before it reaches the rule, so nothing but a hostname can enter
  the rule syntax.
- Apply is server-side apply with the field manager `homie`, forced. An
  identical object changes nothing in the API server.
- Observe reads the live object from the API server: one `GET` per
  publication and per pass, for a publication that is off too, and one per
  route of `spec.routes`, because a route that was there must go. The live
  object decides what is sent, never a cache: nothing is applied over an
  object that is not ours.
- The cache of all `IngressRoute` objects, fed by a watch of its own, serves
  the conflicts with foreign routes ([04, section 3](04-ownership.md)) and
  the trigger of the Exposures a changed foreign route concerns.
- What HOMIE writes is compared, and nothing else: `spec.entryPoints`,
  `spec.routes`, `spec.tls`, the two labels, the owner annotation and the
  owner reference; absent and `null` are the same thing, at every depth.
  What another manager sets where HOMIE writes is replaced on the next
  pass, for the apply is forced; what it adds where HOMIE writes nothing
  stays, and it makes no work.
- An object of the name of a route that exists without the label
  `app.kubernetes.io/managed-by: homie` is foreign: `ObjectNameConflict`,
  and it is not touched.
- Cleanup deletes the objects by name, the two of a publication or one per
  route of `spec.routes`, each only when it carries the label and names
  this Exposure in its owner annotation; the owner reference lets
  Kubernetes collect them as well. The delete names the object that was
  read: one that went away since is as good as removed, and one that changed
  is read again by the next pass, after the retry backoff.

An Exposure with several routes
([ADR 0008](../adr/0008-an-exposure-may-list-several-routes.md)) has one
object per route, named `<name>-<route>-<internal|external>`, with its own
entry point and Service. An HTTPS route is an `IngressRoute` as above, on
the HTTPS entry point of the publication. A TCP route is an
`IngressRouteTCP`: the same labels, annotation and owner reference, the
entry point that `routes.tcp` lists for its port, and one route with the
rule ``HostSNI(`*`)`` and the Service of the route. It has no `tls`, for the
connection passes through, and no `kind`, for the CRD of `IngressRouteTCP`
declares none.

- The entry point of a route follows its protocol, its port and the scope:
  the HTTPS entry point of the scope for an HTTPS route on the port of the
  HTTPS entry points (`readiness.port`, 443 without a check), and the TCP
  entry point of the scope listed for the port otherwise. None serves the
  port: `NotConfigured`, nothing is made for the route, and the others are
  published.
- A TCP entry point listens on one port. A TCP route of someone else on it,
  HOMIE's for another Exposure as much as a foreign one, is a `PortConflict`
  for the route, and the object of before goes ([04, section 3](04-ownership.md));
  an `IngressRoute` of HTTP on that entry point is not examined.
- The cache of all `IngressRouteTCP` objects, fed by a watch of its own,
  serves the conflicts of the TCP ports and wakes the Exposures a changed
  TCP route concerns. The check of a TCP route reads the EndpointSlices of
  its Service ([06](06-readiness.md)).

| `routes.tls` of the configuration | `spec.tls` of the route |
|---|---|---|
| part absent | absent: plain HTTP |
| `internal: { secretName: X }` | `{ secretName: X }` |
| `internal: { resolver: X }` | `{ certResolver: X }` |
| `internal: { default: true }` | `{}`: the default certificate of Traefik |

The part is one key, read as a structure and turned into a mode of TLS while
the configuration is read: none or several keys is an error of the
configuration, not a route without the TLS it should have. ACME stays with
Traefik.

**Prerequisite in the cluster:** Traefik with the CRD provider, the two entry
points, the `traefik.io` CRDs installed, and an entry point of its own for
every TCP port the site serves, listed in `routes.tcp`.
