# ADR 0001: `IngressRoute` now, Gateway API later

## Status

Accepted on 2026-12-25 by the owner: "a model of `Exposure` of its own,
and the way to Gateway API".

## Date

2026-12-25

## Context

- Certificates of a public CA on the internal entry point as well, issued by
  ACME over DNS-01, with no port of the WAN. In Traefik the challenge belongs
  to the `certResolver` of a route.
- Traefik 3.8 writes a route in two ways: its CRD `IngressRoute`, and
  `HTTPRoute` of Gateway API. `IngressRoute` has no status: nothing tells
  whether Traefik serves the route. `HTTPRoute` has one (`Accepted`,
  `ResolvedRefs`) and is portable to other gateways. The provider of Gateway
  API of Traefik has no certificate resolver: a certificate comes from a
  Secret. A built-in ACME for Gateway API is announced and is not stable.
- The contract of HOMIE must not carry the choice. An `Exposure` says what is
  published; which objects implement it is decided on the day it is made.
- Nothing may be added to the cluster for the certificates: no cert-manager,
  no controller, no sidecar. HOMIE implements no ACME client and manages no
  private key.

## Decision

1. Routes are `IngressRoute` objects of Traefik. Traefik keeps ACME, its
   storage and its certificates.
2. HOMIE keeps a domain model of its own, `model`, with no type of Kubernetes
   and no type of an ingress. The contract of `Exposure` has no field of an
   implementation and gets none.
3. The generation of the objects of a route lives in a renderer, `renderer`,
   and nowhere else. Today it has one module, `traefik`. There is no trait and
   no registry: the configuration names the module.
4. `IngressRoute` has no status. HOMIE therefore checks a route actively, in
   its own process: DNS, TCP, TLS with the certificate verified, HTTP. It asks
   as a client does; it does not read the API of Traefik.
   [06-readiness.md](../design/06-readiness.md)
   One opt-in, `readiness.insecureTLS`, is for a site whose ingress has no
   certificate HOMIE can trust: off by default. It is the one departure from
   the rule that every certificate is verified.
5. Gateway API is the target, not a second implementation today. Its renderer
   is written when Traefik issues certificates through it without another
   component. The migration changes the renderer, its section of the
   configuration and the answer the check refuses, and nothing else.

## Consequences

### Positive

- One way to publish, no extra component, and ACME for the internal names.
- An `Exposure` in Git does not change on the day of the migration.
- A route that does not answer is seen where it fails: a stage, a reason, a
  message.

### Negative

- The check costs one TLS connection per route and per interval, and an egress
  to the address of the entry point.
- A site that sets `insecureTLS` gets a route condition it cannot trust. The
  message of the route says so, and nothing else does.
- The check knows one thing of Traefik, the 404 it answers without a route.
  Its renderer names that answer; a custom error page of the site hides it.
- The routes bind to Traefik until the migration.
- Gateway API reports `Accepted` and `ResolvedRefs`, which say what the
  gateway thinks of the object. The check cannot see that: it proves that a
  route answers, and does not say why it does not.
