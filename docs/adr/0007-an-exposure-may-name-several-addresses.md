# ADR 0007: An Exposure may name several addresses

## Status

Accepted on 2026-12-28 by the owner, who asked for it: "is there a way to
give a bunch of IPs to one A record?", and chose the way: `spec.address`
stays as it is, and `spec.addresses` comes next to it.

## Date

2026-12-28

## Context

- One name often answers from several hosts: the nodes of a cluster, two
  ingress nodes, a pair of servers behind no balancer. DNS does it with
  several records of one name, and a client takes one of them.
- An Exposure that names an address had one address
  ([ADR 0005](0005-an-exposure-may-name-an-address.md)), so one record.
  Three addresses under one name meant three Exposures, and a hostname is
  claimed by one Exposure alone: it could not be written at all.
- A field that is a string or a list is not possible in a CRD: a structural
  schema types a field once, and the API server refuses the union as not
  structural. Verified against the API server, k3s v1.37.4, in a dry-run.
- The planner already compared what is at a name, of both families, as
  sets: `Observed` holds the addresses of the A records and those of the
  AAAA records.

## Decision

1. `spec.addresses` is a list of 1 to 32 IPv4 or IPv6 addresses, each one as
   `spec.address` is. It is a set: the API server refuses a duplicate by its
   text. `spec.address` stays as it was. Exactly one of `spec.serviceRef`,
   `spec.address` and `spec.addresses` is set: a CEL rule of the CRD says it,
   and the model refuses what an API server without the rule lets through.
2. Every address is an IP address. A fifth CEL rule says it, with `isIP`,
   for `spec.address` as for `spec.addresses`: the API server checks no
   `format`. The model parses every address all the same, and refuses two
   spellings of one address, which the marker of the set lets through.
3. Records only, as before: a record for each address, an `A` record for an
   IPv4 address and an `AAAA` record for an IPv6 one, at every hostname of
   the internal publication. Under the marker of the Exposure, each family
   holds the addresses wanted of it and nothing else: one that leaves the
   list loses its record, and one that joins gets one. A list of both
   families gives a name an `A` and an `AAAA` record at once, which
   ADR 0005 ruled out for one address.
4. Addresses publish inside only, as `spec.address` does: an external
   publication is refused with them, by the API server and by the model.
5. Everything else is as it was: the ownership markers, the seniority, the
   conflicts, the drift, the finalizer and the order of a withdrawal. No
   new CRD kind, controller or dependency. The model has a `Target` with
   `Addresses(Vec<IpAddr>)`; the planner and both DNS providers take what
   a name must resolve to as a slice.
6. The guard of CoreDNS stays: a pass does not delete, alone, the records of
   a family no address is wanted of, for under the marker of a name they
   cannot be told from the administrator's. A list that keeps the addresses
   of one family and loses those of the other therefore leaves the latter in
   CoreDNS, and the part says `ConflictingRecord` until they are removed by
   hand. The router, where every record carries its own marker, removes
   them.

## Consequences

### Positive

- A name that resolves to several hosts is one object in Git.
- An object with `spec.address` alone means what it meant: nothing in Git
  changes, and no field became required.
- A name may have records of both families.

### Negative

- The CRD changes, and it must be applied again before an object with
  `spec.addresses` is accepted.
- Two fields say one thing: `address` for one address, `addresses` for
  several. They are exclusive, and the rule of the CRD holds them to it.
- In CoreDNS, a list that loses a whole family leaves its records behind
  (decision 6).
- Nothing checks an address, as before: a wrong one is `Ready`, and the
  clients find it.

## Alternatives considered

- **One field, a string or a list.** The CRD cannot type it (see Context),
  and the model would read two shapes of one field.
- **Retyping `spec.address` into a list.** Every object with an address in
  Git changes, and the compatibility of `v1alpha1` forbids it
  ([02, section 6](../design/02-api.md)).
- **One Exposure for every address.** A hostname is claimed by one
  Exposure: the second is a conflict, not a record.
