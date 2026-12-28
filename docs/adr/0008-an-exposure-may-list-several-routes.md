# ADR 0008: An Exposure may list several routes

## Status

Accepted on 2026-12-28 by the owner, who asked for it: "Multi-protocol
Exposure", a service reachable over HTTPS on 443 and over SSH on 22 under
one name. The owner set the limits: HTTPS is an `IngressRoute`, TCP is an
`IngressRouteTCP` with `HostSNI(*)` and no termination of TLS; no UDP, no
pass-through of TLS, no new CRD kind of HOMIE and no new dependency; the
configuration of Traefik, MetalLB, the router and the DNS providers is not
touched.

## Date

2026-12-28

## Context

- A service often speaks more than HTTPS: Git over SSH, a database, any
  plain TCP. An Exposure named one Service, published on one HTTPS entry
  point ([ADR 0001](0001-ingressroute-now-gateway-api-later.md)). SSH had
  no way in: no `IngressRoute` carries it.
- Traefik routes TCP by a kind of its own, `IngressRouteTCP`, on an entry
  point of its own. A TCP entry point listens on one port: the port decides
  which backend answers, not a name.
- The port a client connects to is the port of an entry point of the site.
  Which entry point serves which port belongs to the site, not to the
  object: it goes into the controller configuration, as the HTTPS entry
  points did.
- Two objects cannot listen on one address and port. The address is one
  VIP, so a TCP port is claimed as a hostname is.
- DNS knows no port: the names of an Exposure resolve to one address,
  whatever the routes. A record per route would be the same record twice.
- A TCP entry point accepts a connection before it chooses a backend: the
  check of a TCP route needs more than a connection.
- The shorthand, `serviceRef`, is in use, and its objects are named
  `<name>-<internal|external>`. Nothing may move them.

## Decision

1. `spec.routes` lists 1 to 32 routes, unique by `name`, a DNS label. A
   route is `protocol`, `HTTPS` or `TCP`; `port`, from 1 to 65535, the port
   the clients connect to; and `serviceRef`, a Service of the namespace. It
   is the fourth target, exclusive with the three others: a CEL rule of the
   CRD says that exactly one is set, and a sixth rule says that no two
   routes share a port. `serviceRef` stays as it was.
2. An HTTPS route is an `IngressRoute` on the HTTPS entry point of the
   publication, what the shorthand makes. A TCP route is an
   `IngressRouteTCP` on the entry point the configuration names for its
   port (`routes.tcp`, a list of `{ port, entryPoint }` per scope), with
   the rule ``HostSNI(`*`)`` and no `tls`: the connection passes through.
3. The configuration is refused at the start when a TCP port is 0, when a
   port or an entry point is listed twice, when a TCP entry point is an
   HTTPS entry point, and when a TCP port is the port of the HTTPS entry
   points (`readiness.port`, 443 without a check). A route whose port no
   entry point of the site serves is `NotConfigured` in the status, and the
   other routes are published.
4. The objects are named `<exposure>-<route>-<scope>`: stable, and
   independent of the order of the list. The names of the shorthand do not
   change. An object is the Exposure's when it carries the label of HOMIE
   and the owner annotation of that Exposure; one that carries the label
   and names another Exposure is left alone, `ObjectNameConflict`.
5. `internal` and `external` apply to the Exposure as a whole: every route
   is published in the scopes the object enables, under the limits of an
   external publication that were there before. There is no visibility per
   route, and HOMIE writes no rule of a firewall: the filtering of the
   network is the router's.
6. A TCP port is claimed as a hostname is. An older Exposure with a TCP
   route on the port keeps it, by the seniority of a hostname; a TCP route
   of someone else that binds the entry point takes it, whoever made it.
   The route says `PortConflict`, nothing is published on it, and its
   object of before goes. An `IngressRoute` of HTTP bound to a TCP entry
   point is not examined.
7. The DNS records are those of the Exposure, written once. The names
   resolve to the internal VIP while one route object is in place. None is,
   and a failure the next pass may mend: the records stay. None is, and
   nothing to mend: the records go.
8. Every route has its own check, on its own schedule. An HTTPS route is
   asked as before ([ADR 0001](0001-ingressroute-now-gateway-api-later.md),
   [06](../design/06-readiness.md)). A TCP route is asked for a connection
   on its port, then for the EndpointSlices of its Service, which must
   hold an endpoint that is ready: `Connected`, `NoReadyEndpoints` or
   `EndpointsUnavailable`, the read bounded by `timeouts.endpoints`, 5 s.
   `status.routes` has a line per route; `InternalRouteReady` says the
   first route that is not delivered, or `AllReady`.
9. Everything else is what it was: the reconciliation, the markers of
   ownership, the watches, the drift detection, the finalizers and the
   cleanup. One watch and one cache more, for the TCP routes. What no spec
   names any more is removed by a sweep on every pass: a route taken out of
   the spec, an Exposure gone from routes to a Service or back.
10. The role gains `ingressroutetcps` of `traefik.io`, as `ingressroutes`
    is, and `endpointslices` of `discovery.k8s.io`, to read alone.

## Consequences

### Positive

- A service with a second protocol is one object in Git and one name:
  HTTPS on 443 and SSH on 22.
- An object with `serviceRef` alone means what it meant: nothing in Git
  changes, and no field became required.
- A route that fails fails alone: the others are published and checked.
- A route taken out of the spec loses its object alone: the others stay,
  and the records with them.

### Negative

- The CRD changes, and the role too: both must be applied again before an
  object with `spec.routes` is served.
- The site defines an entry point of Traefik for every TCP port, and
  lists it in `routes.tcp`. HOMIE changes nothing in Traefik.
- One TCP port per VIP inside: two Exposures cannot both publish port 22.
- The check of a TCP route reaches the VIP on the port of the route: the
  NetworkPolicy of the site must allow it.
- The check proves that a connection is accepted and that an endpoint is
  ready, not that the protocol works from end to end.
- An `IngressRoute` of HTTP bound to a TCP entry point is no conflict
  (decision 6).
- The HTTPS port of `spec.routes` is the port of the check: 443 without
  one.

## Alternatives considered

- **One Exposure for every protocol.** Two objects for one service, under
  one name: the hostname is claimed by one Exposure, and the second is a
  conflict.
- **A publication block per protocol in the spec.** The model would carry
  a second shape of a publication, and the records of a name would be
  asked for twice.
- **Routes without a name, told apart by their port.** A list merged by
  `kubectl apply` could not tell a changed route from a new one, and the
  names of the objects would follow the order of the list.
- **Pass-through of TLS, and UDP.** The owner ruled them out: neither is
  asked for, and the first needs a rule per name that a plain connection
  cannot offer.
- **A CRD of HOMIE's own for a route.** More objects in Git, one path of
  the role and one finalizer more, for what the list of the Exposure says
  already.
