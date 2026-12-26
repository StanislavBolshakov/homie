# Ownership

HOMIE changes only what it owns. Ownership is written onto every object it
creates and read back before every change.

## 1. Owner identity

```
<cluster>/<namespace>/<name>/<uid>
```

- `cluster` is `clusterId` of the controller configuration, one value per
  cluster. Two clusters that share a DNS zone never take each other's
  records.
- `namespace` and `name` are those of the Exposure. They survive a
  re-creation of the object.
- `uid` is the current object. It tells a re-creation from the same object.

The same identity is the marker in every DNS record:

```
homie/owner=home-1/git/git/5d5a8f2e-…
```

## 2. Kubernetes objects

| Where | What |
|---|---|
| Label | `app.kubernetes.io/managed-by: homie` on every object HOMIE creates |
| Label | `homie.twistedminds.ru/scope: internal` or `external` |
| Annotation | `homie.twistedminds.ru/owner` with the full identity |
| Owner reference | the Exposure, `controller: true`, `blockOwnerDeletion: true` |
| Field manager | `homie` for server-side apply |

An object of a route's name that exists without the first label is foreign.
HOMIE reports `ObjectNameConflict` and leaves it alone, including in a
server-side apply. It does not hold a deletion either: the finalizer goes,
the object stays, and an `ObjectNameConflict` warning says so.

## 3. DNS records

| Provider | Marker |
|---|---|
| CoreDNS | a TXT record at the hostname, next to the A or AAAA record |
| MikroTik | the comment of the A or AAAA record |

A record belongs to HOMIE only when its marker carries the cluster, the
namespace and the name of the Exposure. The UID may differ: see section 5.
A record without a marker, or with the marker of another owner, is foreign:
it is never changed and never deleted, and the condition shows
`ConflictingRecord`. In CoreDNS the marker is one TXT record for the name: a
name that carries it belongs to the Exposure as a whole, and its `A` and
`AAAA` RRsets go when the Exposure releases it, a record of the
administrator included. The target changes nothing here: an Exposure that names
an address has the same markers, the same seniority and the same conflicts as
one that names a Service
([ADR 0005](../adr/0005-an-exposure-may-name-an-address.md)).

CoreDNS checks the TSIG key against its `allow` rule and nothing else. That
a record belongs to HOMIE is HOMIE's own discipline; the key guards the zone
against everybody else.

## 4. Conflicts

| Conflict | Found by | Effect |
|---|---|---|
| One hostname, one scope, two Exposures | the planner, from the cache of all Exposures | The older Exposure keeps the hostname: creation timestamp, then namespace and name. The other one gets `HostnameConflict` and nothing is created for that hostname. A change of one requeues the other. |
| One hostname on the same entry point in a foreign `IngressRoute` | the Traefik provider, from the exact `Host()` rules of foreign routes | `HostnameConflict`. The foreign route is not touched. |
| An object of the route's name without the label | the Traefik provider | `ObjectNameConflict`. Not touched. It does not hold a deletion. |
| An A, AAAA or CNAME record at the hostname without our marker, or a CNAME record with it | the DNS provider | `ConflictingRecord`. Not touched. |

In CoreDNS the marker is one TXT record for the name: an A or AAAA record
of the other family under it cannot be told from a record of the
administrator. While the wanted family answers as it must, such a record
is a conflict there too, and it is never deleted: it goes only in the
message that changes the family, which HOMIE alone writes.

HOMIE never takes a hostname over, never corrects a record because it looks
wrong and never removes somebody else's object to make room.

A foreign route with a `HostRegexp` or a wildcard rule is not evaluated: it
is seen as no conflict. Nor is a rule that names no host, a `PathPrefix` for
example: it answers for every name of its entry point, and the priority
decides between it and a route of HOMIE, the length of the rule unless a
route names a number. This is a known limit.

## 5. Re-creation with the same name

A new Exposure with the namespace and name of a deleted one has a new UID.

- **Routes:** server-side apply writes the object with the new owner
  reference. Nothing keeps the old UID.
- **DNS records:** the marker matches cluster, namespace and name, so the
  records are adopted: the marker is rewritten with the new UID and the
  records follow the new spec.

This covers the Exposure that was deleted while HOMIE was not running. It
does not cover hostnames of the old object that the new one does not have:
those records are stale and are removed by the sweep of section 6. With
finalizers in place this only happens after a disaster or after a finalizer
was removed by hand.

## 6. Disaster recovery

| What happened | What HOMIE sees | What to do |
|---|---|---|
| Cluster restored from an etcd backup | the same UIDs, its own markers | Nothing |
| Cluster rebuilt, same `clusterId` | new UIDs, markers of the same cluster | Adoption, as in section 5. Records of Exposures that no longer exist are stale |
| Cluster rebuilt with another `clusterId` | markers of a foreign owner | `ConflictingRecord` everywhere. Take ownership back by hand |
| DNS zone reset to its seed file | no records, no markers | Recreated on the next reconciliation |
| DNS zone reset while HOMIE was down | same | Recreated after the start |

**Take ownership back.** For every hostname: make sure no other cluster uses
the record, then remove its A or AAAA record and its marker with the
administrator's key. HOMIE recreates both on its next pass.

**Sweep stale records.** List the records that carry a marker of this
cluster, compare them with the existing Exposures and delete the rest with
the administrator's key. On the router, the comment is searchable. In
CoreDNS, a zone transfer lists the zone; it needs `transfer` and a TSIG key
allowed to transfer.

Both are manual procedures with the administrator's credentials. HOMIE has
no command for them in the MVP.

## 7. Finalizers

- `homie.twistedminds.ru/finalizer` goes onto the Exposure before the first
  external change and leaves when every provider has cleaned up.
- An Exposure deleted while HOMIE was down waits in `Terminating`. The
  cleanup runs after the start.
- A provider that is off at the time of deletion is not asked, and no event
  says so: the site turned it off on purpose
  ([ADR 0002](../adr/0002-disabled-providers-do-not-degrade.md)). If it held
  records of this Exposure before it was turned off, they stay until the
  sweep of section 6 removes them. The deletion is not blocked on it.
- An object of the name of a route of the Exposure that is not ours does
  not hold the finalizer (section 2): it stays, and a warning says so.
- While the cleanup cannot finish, the status says which part could not go
  and why: that part is `False` with the reason and the message of the
  provider, and the other parts say `Disabled`. The pass comes back after
  the retry backoff.

**A stuck finalizer.** Read the conditions and the events of the Exposure:
they name the provider and the reason. Fix the provider, or remove its
records by hand. Only then:

```sh
kubectl patch exposure <name> -n <namespace> --type=merge \
  -p '{"metadata":{"finalizers":[]}}'
```

Removing the finalizer first leaves records behind that nothing will remove.

## 8. What is never done

- Changing, adopting or deleting an object or a record without the label or
  the marker of this cluster.
- Writing a record into a zone that the configuration does not list.
- Binding a route to an entry point other than the one configured for its
  publication.
