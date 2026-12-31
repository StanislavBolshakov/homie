# ADR 0001: A model of its own, and `IngressRoute` of Traefik

## Status

Accepted on 2026-12-25 by the owner: "a model of `Exposure` of its own,
and the way to Gateway API".

## Date

2026-12-25

## Context

- Certificates of a public CA on the internal entry point as well, issued by
  ACME over DNS-01, with no port of the WAN. In Traefik the challenge belongs
  to the `certResolver` of a route.
- `IngressRoute`, the CRD of Traefik, has no status: nothing tells whether
  Traefik serves the route.
- The contract of HOMIE must not carry the choice of the objects. An
  `Exposure` says what is published; which objects implement it is decided
  on the day it is made.
- Nothing may be added to the cluster for the certificates: no cert-manager,
  no controller, no sidecar.

## Decision

1. Routes are `IngressRoute` objects of Traefik. Traefik keeps ACME, its
   storage and its certificates.
2. HOMIE keeps a domain model of its own, `model`, with no type of Kubernetes
   and no type of an ingress. The contract of `Exposure` has no field of an
   implementation and gets none.
3. The generation of the objects of a route lives in a renderer, `renderer`,
   and nowhere else, with one module, `traefik`; the configuration names the
   module.
4. `IngressRoute` has no status. HOMIE therefore checks a route actively, in
   its own process: DNS, TCP, TLS with the certificate verified, HTTP. It asks
   as a client does; it does not read the API of Traefik
   ([06-readiness.md](../design/06-readiness.md)).
   One opt-in, `readiness.insecureTLS`, is for a site whose ingress has no
   certificate HOMIE can trust: off by default. It is the one departure from
   the rule that every certificate is verified.

## Consequences

- One way to publish, no extra component, and ACME for the internal names.
- A route that does not answer is seen where it fails: a stage, a reason, a
  message.
- The check costs one TLS connection per route and per interval, and an
  egress to the address of the entry point.
- A site that sets `insecureTLS` gets a route condition it cannot trust. The
  message of the route says so, and nothing else does.
- The check knows one thing of Traefik, the 404 it answers without a route.
  Its renderer names that answer; a custom error page of the site hides it.
