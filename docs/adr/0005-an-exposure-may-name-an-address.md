# ADR 0005: An Exposure may name an address

## Status

Accepted on 2026-12-26 by the owner, who asked for it: "register resources
outside Kubernetes declaratively, without proxying traffic. The DNS-only mode
updates the DNS providers and creates no Service and no `IngressRoute`. The
checks of the Service and of the HTTPS readiness do not apply in this mode.
`external.enabled: true` is forbidden for DNS-only for now."

Decision 3 said that a name has one family at a time. Since
[ADR 0007](0007-an-exposure-may-name-several-addresses.md), of 2026-12-28, a
list of addresses may hold both families, and a name then has an `A` and an
`AAAA` record.

## Date

2026-12-26

## Context

- Not everything is a Service. A hypervisor host, a container outside the
  cluster and a device of the site have an address, and their names should
  be in Git like those of the cluster.
- `spec.serviceRef` was the only target, and the internal VIP was the only
  address a record could have. An Exposure of a host outside the cluster
  could not be written.
- The records never depended on the route. They depend on the owner, on the
  names and on one address; the markers, the seniority, the conflicts, the
  drift and the finalizer are the same machinery for every name.
- A record was an `A` record: the internal VIP is an IPv4 address.

## Decision

1. `spec.address` is an IPv4 or an IPv6 address. Exactly one of
   `spec.serviceRef` and `spec.address` is set: a CEL rule of the CRD says it,
   and the model refuses what an API server without the rule lets through.
2. Records only. The DNS providers are written as for any Exposure, with the
   address of the spec where that of a Service has the internal VIP. No
   Service is looked for, no route is made, and the active check does not
   run: nothing of HOMIE's is asked for. `InternalRouteReady` says
   `NotApplicable`, which counts for neither `Ready` nor `Degraded`
   ([02, section 2](../design/02-api.md)).
3. The family of the record is the family of the address: `A` or `AAAA`. A
   name has one family at a time; a change of family replaces the record
   ([03, sections 3 and 4](../design/03-providers.md)).
4. An external publication is refused with an address, by the API server and
   by the model. No public DNS provider exists, and what may lead to an
   address from outside is a decision of its own.
5. Everything else is as it was: the ownership markers, the seniority, the
   conflicts with other Exposures and with foreign routes, the drift, the
   finalizer and the order of a withdrawal
   ([04](../design/04-ownership.md)). From a Service to an address the route
   goes before the records change; while it cannot go, the records stay.
6. No new CRD, controller or dependency. The model has a `Target`; the
   planner, the providers and the pass each have one branch more.

## Consequences

### Positive

- A host outside the cluster is one object in Git, with the status and the
  events of an Exposure.
- An object with `serviceRef` alone means what it meant: nothing in Git
  changes, and no field became required.
- A name may have an `AAAA` record.

### Negative

- Nothing checks an address. A wrong one is `Ready`, and the clients find it.
- `Ready` of such an Exposure says that its records are in sync, and no more.
- The CRD changes, and it must be applied again before an object with
  `spec.address` is accepted.
- The key of CoreDNS must be allowed `AAAA` too. A zone whose `allow` rule
  names `A` and `TXT` only refuses an IPv6 record.
- `status.published` says that a name has its records, not of which family.

## Alternatives considered

- **A second kind, `DnsRecord`.** It duplicates the ownership, the RBAC and
  the controller for the worth of one optional field.
- **A Service without a selector and its Endpoints.** A route would be made
  and checked for a host that may not speak HTTPS at all, and an Exposure
  that names an address is to have no route.
