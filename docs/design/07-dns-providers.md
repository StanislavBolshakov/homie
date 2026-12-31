# The DNS providers

CoreDNS and MikroTik share one pure planner, `planner::dns`. It decides from
the owner, the hostname, the addresses the name must resolve to (or `None`,
to remove it) and what the provider observed at the name: the addresses of
its `A` and `AAAA` records, the markers of HOMIE found there, and whether a
`CNAME` is at the name. The answer is `InSync`, the changes to make, a
`Conflict` with what is there, or `NotManaged` when the provider has no zone
for the name. The contract is in [03, section 1](03-providers.md).

## 1. CoreDNS

**Prerequisite on the server:** CoreDNS 1.15.0 or later with the plugins
`tsig` and `dynupdate` (`dynupdate` is experimental there), a listener HOMIE
can reach, a writable directory for the database. The server block is in
[the installation](../installation.md#coredns).

- Transport is TCP to `coredns.server`. Every UPDATE is signed with TSIG
  HMAC-SHA256 and the signature of the response is verified. Observing is a
  plain A, a plain AAAA, a plain TXT and a plain CNAME query per hostname: a
  name that is an alias is taken, under the marker of HOMIE or without it.
- Records per internal hostname: a record for every address of the target,
  with the configured TTL, and
  `TXT "homie/owner=<cluster>/<namespace>/<name>/<uid>"`. For an Exposure
  that names a Service that is one record, `A` with the internal VIP, and
  for one that names several routes the same one: the routes share the
  names. For one that names addresses it is an `A` record for each IPv4
  address and an `AAAA` record for each IPv6 one: every name resolves to
  all of them.
- The TTL of a record is not compared with `dns.ttlSeconds`: a record that
  is in place keeps the TTL it was written with.
- The zone is the longest configured zone that contains the hostname. No
  configured zone contains it: the provider answers `NotManaged` and sends
  nothing. The name is not this provider's to deliver: its part says
  `NotApplicable` when it has no zone for any of the names, and
  `ZoneNotManaged` only when no DNS provider that is on has a zone for the
  name ([ADR 0004](../adr/0004-a-name-outside-the-zones-is-not-applicable.md)).
- A record belongs to HOMIE only when the TXT RRset of the name contains a
  marker whose cluster, namespace and name equal those of the Exposure.

| Observed at the hostname | Decision | UPDATE |
|---|---|---|
| No A and no AAAA record, no marker | create | prerequisites "no A RRset" and "no AAAA RRset"; add the records; add TXT |
| Marker is ours, a record of a family no address is wanted of, and the pass writes a family that is | that family goes | delete the RRset of that family |
| Marker is ours, a record of a family no address is wanted of, and the wanted families answer as they must | conflict, nothing is sent: under the marker it cannot be told from a record of the administrator | |
| Marker is ours, the records of a wanted family are not the addresses wanted of it | replace | delete the RRset; add the records |
| Marker is ours, the records of a wanted family are missing | recreate | prerequisite "no RRset"; add the records |
| Marker is ours, UID differs | adopt | delete that TXT by its data; add TXT |
| An A, AAAA or CNAME record without our marker, or a CNAME with it | conflict, nothing is sent | |
| In sync | nothing | |

The rows of one observation travel in one UPDATE: a name that changes family
loses the RRset of the old one and gets the records of the new.

- A name that keeps the addresses of one family and loses those of the other
  is the third row of the table, a conflict: the records that are to go
  stand alone. They stay, and the part says `ConflictingRecord`, until the
  administrator removes them by hand. The router, where every record carries
  its own marker, removes them.
- The TXT RRset of a name can hold records of other people, a verification
  record for example. HOMIE adds and deletes its own TXT record by its data
  and never deletes the whole RRset.
- A name that carries the marker of an Exposure belongs to it as a whole:
  the removal of the name deletes the `A` and the `AAAA` RRset, whatever is
  in them, and the marker of HOMIE alone.
- Prerequisite and changes travel in one UPDATE. A record that appeared
  between observing and planning makes the server reject the whole message
  (`YXRRSET`, `NXRRSET`). The provider observes and plans again, at most
  three times, then reports a conflict.
- `NOERROR`: applied. `REFUSED`: `PermissionDenied`, permanent. `NOTAUTH`:
  `AuthenticationFailed`, permanent. `SERVFAIL`: retryable.
- The server checks the key against its `allow` rule: key, owner name, type.
  It knows nothing of ownership markers. That the key may write any A, AAAA
  and TXT record of the zone is a limit of the server; the markers are
  HOMIE's discipline, and the key protects them. The rule must name `AAAA`
  for an IPv6 address: a key allowed `A` and `TXT` only gets `REFUSED` for
  the record, and the condition of CoreDNS says `PermissionDenied`.
- With `database` the records survive a restart of CoreDNS. Without it they
  are in memory, and HOMIE recreates them on its next drift check.

**Limit:** a `dynupdate` zone is authoritative for the whole zone. A name of
that zone that the server does not hold gets an authoritative empty answer;
the server passes only names outside the zone to the next plugin. An internal
hostname in a public domain therefore cannot be published through this
provider without hiding the public records of that domain.

## 2. MikroTik

**Prerequisite on the router (RouterOS v7):** the HTTPS service, `www-ssl`,
with a certificate HOMIE can verify, and a dedicated user in a group with
the policies `read, api, rest-api, write` whose `address` is the address of
the HOMIE node.

A record is `type: A` or `AAAA`, by the family of the address (the internal
VIP for a Service or for several routes; each of `spec.address` or
`spec.addresses` for an Exposure that names addresses), `name`, `address`,
`ttl`, `disabled: "false"`, and `comment` with the same marker as the TXT
record of CoreDNS.

| Operation | Request |
|---|---|
| observe | `GET /rest/ip/dns/static`, the whole menu: HOMIE drops the records of other names, and every dynamic record. Not a list asked for the name: the router keeps the name of a record in the case it was made in and answers a query for a name as it is written, while it matches names without regard to case. A record of the name in upper case answers for it, so it is at it and must be seen. The records of a name are taken in the order of their ids |
| create | `PUT /rest/ip/dns/static` |
| update | `PATCH /rest/ip/dns/static/<.id>` |
| delete | `DELETE /rest/ip/dns/static/<.id>` |

- A record belongs to HOMIE only when its comment is a marker with equal
  cluster, namespace and name. Dynamic records, those of the DHCP server for
  example, belong to their service and are never touched.
- The decisions are those of the CoreDNS table, made by the shared planner.
  One difference the router allows: every record has its own comment, so an
  `A`, `AAAA` or `CNAME` record without our marker *next to* our record is
  seen for what it is. It is a `ConflictingRecord` and is not deleted with
  our address. In DNS the whole RRset would go.
- Of a family, the records of HOMIE end as one that answers for every
  address wanted and nothing else: a record that is there and does not answer
  as wanted is given an address wanted by a `PATCH`, a missing one is made by
  a `PUT`, and one whose address is not wanted any more goes by a `DELETE`.
- A name that changes family loses its record and gets one of the other
  kind: a `DELETE` and a `PUT`, and the record that went is not asked for
  again.
- A disabled record does not answer and is as good as absent, with one
  exception: a record of ours that was disabled by hand is enabled again.
  One of ours of a family that is not wanted is left as it is: it does not
  answer, and nothing would come of writing it on every pass.
- Values are JSON strings. The `*` of an `.id` is sent as it is.
- One keep-alive connection with HTTP/1.1 and one request in flight: the
  router runs the requests of one user one at a time. A timeout, a closed
  connection or a 5xx is retryable; a 4xx is permanent. A connection the
  router closes in the TLS handshake is retryable too, and the condition
  names what it usually is: an address that its HTTPS service, or the user
  of HOMIE, does not accept. The router has no
  prerequisite as DNS has: a `404` to a `PATCH` or a `DELETE` means the
  record went away since it was read. The name is read again, three times at
  most, then it is a conflict.
- What the manual adds to the status codes: `401` is
  `AuthenticationFailed`; `403`, and a `5xx` whose `detail` says
  `not allowed` or `not enough permissions`, is `PermissionDenied`,
  the group of the user lacks a policy; a `400` whose `detail` is
  `Session closed` passed, the request waited behind another of the same
  user. The reason of the router is in `detail` of the JSON body.
- A certificate that is not trusted, is expired or is not for this name is
  permanent: the condition says which. HOMIE speaks to the router over
  `https://` only, and no request leaves the pod before the certificate is
  verified.
- TLS is verified against the system roots and the CA in `caFile`. The
  credentials are read from files and go into the client of the router and
  nowhere else: the provider has no `Debug`, and the header is marked
  sensitive.
