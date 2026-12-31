# ADR 0008: An Exposure may list several routes

## Status

Accepted on 2026-12-28 by the owner, who asked for it: "Multi-protocol
Exposure".

## Date

2026-12-28

## Context

- A service often speaks more than HTTPS: Git over SSH, a database. An
  Exposure named one Service on one HTTPS entry point: SSH had no way in.
- Traefik routes TCP by a kind of its own, `IngressRouteTCP`, on an entry
  point of its own. A TCP entry point listens on one port: the port decides
  which backend answers, not a name.
- The address is one VIP: two objects cannot listen on one port, so a TCP
  port is claimed as a hostname is. DNS knows no port: the names resolve to
  one address.

## Decision

1. `spec.routes` lists 1 to 32 routes, unique by `name`: `protocol`, `HTTPS`
   or `TCP`; `port`, the port the clients connect to; and `serviceRef`. It
   is the fourth target, exclusive with the three others, and no two routes
   share a port ([02, section 1](../design/02-api.md)).
2. An HTTPS route is an `IngressRoute` on the HTTPS entry point of the
   publication. A TCP route is an `IngressRouteTCP` with ``HostSNI(`*`)``
   and no `tls`, on the entry point that `routes.tcp` of the configuration
   names for its port ([03, section 2](../design/03-providers.md)).
3. The configuration refuses the ports and the entry points of `routes.tcp`
   that clash ([installation](../installation.md#the-rules-of-the-start)); a
   route whose port no
   entry point serves is `NotConfigured`.
4. The objects are named `<exposure>-<route>-<scope>`, apart from the order
   of the list, and are the Exposure's when they carry the label of HOMIE
   and its owner annotation; any other is left alone, `ObjectNameConflict`
   ([04, section 2](../design/04-ownership.md)).
5. `internal` and `external` apply to the Exposure as a whole: there is no
   visibility per route, and HOMIE writes no rule of a firewall.
6. A TCP port is claimed as a hostname is: an older Exposure keeps it, and
   a TCP route of someone else that binds the entry point takes it, whoever
   made it. The route says `PortConflict`, and its object of before goes
   ([04, section 4](../design/04-ownership.md)).
7. The DNS records are those of the Exposure, written once: they stay while
   one route object is in place or a failure may mend it, and go when none
   is for good ([01, section 4](../design/01-architecture.md)).
8. Every route has its own check, on its own schedule, and its own line in
   `status.routes`. A TCP route is asked for a connection on its port and
   for an endpoint that is ready of its Service
   ([06, section 1](../design/06-readiness.md)).
9. What no spec names any more is removed by a sweep on every pass. The
   role gains `ingressroutetcps` of `traefik.io` and `endpointslices` of
   `discovery.k8s.io`, to read alone.

## Consequences

- A service with a second protocol is one object in Git and one name.
- A route that fails fails alone, and a route taken out of the spec loses
  its object alone: the others stay, and the records with them.
- The site defines an entry point of Traefik for every TCP port and lists
  it in `routes.tcp`; one TCP port per VIP inside.
- The check of a TCP route reaches the VIP on the port of the route: the
  NetworkPolicy of the site must allow it. It proves that a connection is
  accepted and that an endpoint is ready, not that the protocol works.
- The HTTPS port of `spec.routes` is the port of the check: 443 without
  one.
