# Providers

## 1. Contract

A provider reads the world, a pure function decides what changes, and the
provider writes. The decision does no I/O. There is no trait of a provider:
the DNS providers are one enum, the routes are functions, and the controller
wires them explicitly, in the order of [01, section 4](01-architecture.md).
No registration, no dynamic loading.

```rust
/// The DNS providers of the internal names, as the controller calls them.
pub enum Dns {
    CoreDns(Arc<CoreDns>),
    MikroTik(Arc<MikroTik>),
}

impl Dns {
    /// Makes the records of one hostname what they must be: `desired`, or
    /// nothing. Tells what it came to, and whether it changed anything.
    pub async fn reconcile(
        &self,
        owner: &Owner,
        hostname: &Hostname,
        desired: Option<&[IpAddr]>,
    ) -> Result<(Decision, bool), ProviderError>;
}

/// Why a provider could not do its work.
pub enum ProviderError {
    /// The call failed in a way the next pass may mend: a timeout, a
    /// refused connection, a 5xx.
    Retryable(String),
    /// The state contradicts the configuration or another object. Retrying
    /// changes nothing. The reason goes into the condition.
    Permanent { reason: &'static str, message: String },
}
```

- `ProviderError` is `Retryable` or `Permanent`. A permanent error carries
  the reason that the condition shows; a retryable one is `Failed`.
- The routes are functions: `route::plan` decides, from the rendered object
  and the live one, whether anything has to be sent; `route::conflicts`
  finds the hostnames a route of someone else answers, and the entry points
  its TCP routes take; `route::reconcile` and `route::reconcile_route` send
  through the Kubernetes API, for a publication and for one route of
  `spec.routes`; `route::remove` deletes.
- `CoreDNS` and `MikroTik` share one pure planner for DNS records,
  `planner::dns`. They differ in the client and in where the ownership
  marker lives.
- A provider observes what is at the name and reports it as it is; the
  planner decides whether it may be touched. A foreign record is a
  `Conflict`, not an error.
- `InSync`, nothing is sent and no request leaves the pod.
- The names a pass asks for are those of the route, those of the spec and
  those the status says are published. A name that is no longer desired is
  asked for with `None`, which removes its records.

```rust
/// What is at a hostname, as a provider observed it.
pub struct Observed {
    addresses: Vec<Ipv4Addr>,
    addresses_v6: Vec<Ipv6Addr>,
    /// The markers of HOMIE found there.
    markers: Vec<String>,
    /// A CNAME is at the name.
    taken: bool,
}

/// One change at a hostname.
pub enum Change {
    Create,
    Address { remove: Vec<Ipv4Addr> },
    Address6 { remove: Vec<Ipv6Addr> },
    /// The marker names this Exposure under another UID.
    Adopt { previous: String },
    Remove { markers: Vec<String> },
}

/// What the planner came to for one hostname.
pub enum Decision {
    InSync,
    Change(Vec<Change>),
    Conflict(String),
    /// The provider has no zone for the name.
    NotManaged,
}

/// `desired`: the addresses the name must resolve to, or `None` to remove it.
/// A record for each: `A` for an IPv4 address, `AAAA` for an IPv6 one. Under
/// the marker of the Exposure, each family holds what is wanted of it.
pub fn plan(
    owner: &Owner,
    hostname: &Hostname,
    desired: Option<&[IpAddr]>,
    observed: &Observed,
) -> Decision;
```

```rust
pub enum Scope { Internal, External }

pub struct Owner { cluster, namespace, name, uid: String }         // marker identity
pub struct Publication { scope: Scope, hostnames: Vec<Hostname> }  // from the spec
pub enum Target { Service(Service), Addresses(Vec<IpAddr>), Routes(Vec<Route>) }  // what the names lead to
pub struct Route { name, protocol: Protocol, port: u16, service: Service }  // one route of `spec.routes`
pub struct ExposureModel { owner: Owner, target: Target, publications: Vec<Publication> }
pub struct PublishedName { scope: String, hostname: String }       // of the status
```

## 2. Traefik

The object is made by the renderer, `renderer::traefik`: a pure function of
the domain model and the `routes` section of the configuration. The provider
applies what it made, observes it and deletes it. The types of Traefik exist
in that renderer and nowhere else
([ADR 0001](../adr/0001-ingressroute-now-gateway-api-later.md)).

One `IngressRoute` of `traefik.io/v1alpha1` per publication, in the namespace
of the Exposure, named `<name>-internal` and `<name>-external`. A name that
would be longer than 253 characters keeps the head of the name and gets a
dash and eight hex digits of a digest of the whole name before the suffix, so
that two long names stay apart.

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

- `entryPoints` has exactly one member. An `IngressRoute` without entry
  points binds to all of them, so an empty list is a defect, and a unit test
  pins that it cannot be produced.
- The internal and the external entry point must differ. The controller
  refuses to start on equal values: a private route must never reach the
  public entry point by configuration.
- The rule is ``Host(`a`) || Host(`b`)``. A hostname is validated as a plain
  DNS name before it reaches the rule, so nothing but a hostname can enter
  the rule syntax.
- Apply is server-side apply with the field manager `homie`, forced. An
  identical object changes nothing in the API server.
- Observe reads the live object from the API server: one `GET` per
  publication and per pass, for a publication that is off too, and one per
  route of `spec.routes`, because a route that was there must go. The live
  object decides what is sent, never
  a cache: nothing is applied over an object that is not ours, whatever a
  cache has or has not seen yet.
- The cache of all `IngressRoute` objects, fed by a watch of its own, serves
  two other purposes: the conflicts with foreign routes
  ([04, section 3](04-ownership.md)) and the trigger of the Exposures a
  changed foreign route concerns. HOMIE does not talk to the Traefik API.
- What HOMIE writes is compared, and nothing else: `spec.entryPoints`,
  `spec.routes`, `spec.tls`, the two labels, the owner annotation and the
  owner reference. Absent and `null` are the same thing, at every depth.
  What another manager sets where HOMIE writes is replaced on the next
  pass: the apply is forced. What it adds where HOMIE writes nothing, a
  label, an annotation, an option of Traefik, stays, and it makes no work.
- A route of that name that exists without the label
  `app.kubernetes.io/managed-by: homie` is foreign: `ObjectNameConflict`,
  and it is not touched.
- Cleanup deletes the objects by name, the two of a publication or one per
  route of `spec.routes`, each only when it carries the label and names
  this Exposure in its owner annotation. The owner reference lets
  Kubernetes collect them as well. The delete names the object that was
  read: one that went away since is as good as removed, and one that
  changed is read again by the next pass, after the retry backoff.

An Exposure with several routes
([ADR 0008](../adr/0008-an-exposure-may-list-several-routes.md)) has one
object per route, named `<name>-<route>-<internal|external>`, each with its
own entry point and its own Service. An HTTPS route is an `IngressRoute`
like the one above, on the HTTPS entry point of the publication. A TCP route
is an `IngressRouteTCP`, on the entry point that `routes.tcp` of the
configuration lists for its port:

```yaml
apiVersion: traefik.io/v1alpha1
kind: IngressRouteTCP
metadata:
  name: git-ssh-internal
  namespace: git
  labels:
    app.kubernetes.io/managed-by: homie
    homie.twistedminds.ru/scope: internal
  annotations:
    homie.twistedminds.ru/owner: home-1/git/git/5d5a…
  ownerReferences: [… Exposure git, controller: true, blockOwnerDeletion: true]
spec:
  entryPoints: [ssh]
  routes:
    - match: HostSNI(`*`)
      services:
        - { name: forgejo-ssh, port: 22 }
```

- No `tls`: the entry point passes the connection through and terminates
  nothing. The rule takes every connection of the entry point: a plain
  connection offers no name to tell routes apart by.
- No `kind` in the route or in its Service: the CRD of `IngressRouteTCP`
  declares none. The API server refuses an apply that names a field the CRD
  does not declare, so the objects of the renderer name fields of Traefik
  and nothing else. The fields under `spec` of both kinds, as Traefik 3.8.3
  declares them, are in `tests/fixtures/traefik-v3.8.3-fields.txt`, and
  `tests/renderer_crd.rs` holds every object to them.
- The entry point of a route is chosen from its protocol, its port and the
  scope: the HTTPS entry point of the scope for an HTTPS route on the port
  of the HTTPS entry points (`readiness.port`, 443 without a check), and
  the TCP entry point of the scope listed for the port otherwise. No entry
  point serves the port: `NotConfigured`, nothing is made for the route,
  and the others are published.
- A TCP entry point listens on one port, and every route on it is that
  port. A TCP route of someone else on the entry point, HOMIE's for another
  Exposure as much as a foreign one, is a `PortConflict` for the route, and
  the object of before goes ([04, section 3](04-ownership.md)). An
  `IngressRoute` of HTTP bound to that entry point is not examined.
- The cache of all `IngressRouteTCP` objects, fed by a watch of its own,
  serves the conflicts of the TCP ports and wakes the Exposures a changed
  TCP route concerns. The check of a TCP route reads the EndpointSlices of
  its Service, with a right to read and nothing more
  ([06](06-readiness.md)).

| `routes.tls` of the configuration | `spec.tls` of the route |
|---|---|
| part absent | absent: plain HTTP |
| `internal: { secretName: X }` | `{ secretName: X }` |
| `internal: { resolver: X }` | `{ certResolver: X }` |
| `internal: { default: true }` | `{}`: the default certificate of Traefik |

The part is one key. The value is read as a structure and turned into a
mode of TLS while the configuration is read: none or several keys is an error
of the configuration, not a route without the TLS it should have.

ACME stays with Traefik. HOMIE writes no certificate and no ACME TXT record.

**Prerequisite in the cluster:** Traefik with the CRD provider, the two entry
points, the `traefik.io` CRDs installed, and an entry point of its own for
every TCP port the site serves, listed in `routes.tcp` of the configuration.

## 3. CoreDNS

**Prerequisite on the server:** CoreDNS 1.15.0 or later with the plugins
`tsig` and `dynupdate` (`dynupdate` is experimental there), a listener HOMIE
can reach, a writable directory for the database.

```
home.example.com:1053 {
    bind 192.0.2.53
    errors
    tsig {
        secret homie-key.example.com. <base64>
        require_opcode UPDATE
    }
    dynupdate {
        file /etc/coredns/zones/db.home.example.com
        database /var/lib/coredns/home.example.com.db
        allow homie-key.example.com. * A AAAA TXT
    }
}
```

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
  all of them
  ([ADR 0005](../adr/0005-an-exposure-may-name-an-address.md),
  [ADR 0007](../adr/0007-an-exposure-may-name-several-addresses.md)).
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
  is the last conflict of the table: the records that are to go stand alone.
  They stay, and the part says `ConflictingRecord`, until the administrator
  removes them by hand. The router, where every record carries its own
  marker, removes them.

- The TXT RRset of a name can hold records of other people, a verification
  record for example. HOMIE adds and deletes its own TXT record by its data
  and never deletes the whole RRset.
- A name that carries the marker of an Exposure belongs to it as a whole:
  `Change::Remove` deletes the `A` and the `AAAA` RRset of the name, whatever
  is in them, and the marker of HOMIE alone.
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

## 4. MikroTik

**Prerequisite on the router (RouterOS v7):** the HTTPS service, `www-ssl`,
with a certificate that HOMIE can verify, and a dedicated user in a group with the
policies `read, api, rest-api, write` whose `address` is the address of the
HOMIE node. The REST API is also served over plain HTTP; HOMIE has no option
to skip the verification of a certificate, so the provider stays off until
HTTPS works.

A record is `type: A` or `AAAA`, by the family of the address (the internal
VIP for a Service or for several routes; each of `spec.address` or
`spec.addresses` for an Exposure that names addresses), `name`, `address`, `ttl`, `disabled: "false"`, and
`comment` with the same marker as the TXT record of CoreDNS.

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

## 5. External DNS

Absent from the MVP. The module answers `NotConfigured` for every external
publication, and the controller rejects the publication as a whole. A public
provider later implements the same contract: it owns public records, marks
them where the provider offers a place for it, and is applied after the
public route and removed after it.

## 6. Adding a provider

1. A module under `providers/` that implements the contract.
2. A section in the controller configuration. An absent section is off.
3. One entry in the wiring of the controller and one condition in the status.

The planners of the other providers do not change. The CRD does not change
as long as the new state follows from the existing spec.

## 7. Changing the ingress implementation

A second implementation is a renderer and a provider of its own, a value of
`routes.renderer` and a section of the configuration. The domain model, the
contract of `Exposure`, the objects in Git and the planners of the DNS
providers do not change. The check needs one thing from the new renderer: the
answer its ingress gives when no route matched ([06, section 2](06-readiness.md)).

Nothing migrates by itself. The checks to pass first are in
[06, section 9](06-readiness.md); the decision is
[ADR 0001](../adr/0001-ingressroute-now-gateway-api-later.md).
