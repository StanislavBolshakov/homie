# Security model

## 1. Trust boundaries

- **An `Exposure` is a privileged object.** Whoever can create one in a
  namespace can publish any Service of that namespace on the internal entry
  point and can create names in the managed DNS zones; with a public DNS
  provider, on the public entry point too. Access to the CRD is the first
  control: grant `exposures` only where it is needed. With `spec.address` it
  is more so: whoever can create one can point a name of the managed zones
  at any address, inside the site or on the Internet, and nothing checks
  that anything answers there
  ([ADR 0005](../adr/0005-an-exposure-may-name-an-address.md)). Inside only:
  an external publication is refused with an address. With `spec.routes` it
  can offer a Service of the namespace on a TCP entry point as well
  ([ADR 0008](../adr/0008-an-exposure-may-list-several-routes.md)): on
  every port the site lists in `routes.tcp`, and that list is the limit.
- **HOMIE trusts three things:** the API server, through the in-cluster
  configuration; the DNS server, through TSIG; the router, through TLS and
  its credentials.
- **HOMIE trusts no input.** A hostname, a Service name, a port and an
  address are validated before they reach the rule of a route, a DNS message
  or a URL.
- **Credentials flow one way:** from Secret files into the client. They never
  reach a log, an event, a status, an error message or a metric. Types that
  hold one do not derive `Debug`.
- **The web interface trusts whoever reaches its port.** It reads the store
  and the events of the controller and writes nothing: no right is gained
  through it, and whoever reaches it reads every Exposure, the last events
  and, with `ui.settings`, the configuration, a secret as its file and
  `set`. Every answer carries a strict `Content-Security-Policy` and no
  header of CORS; the site decides who reaches the port
  ([08](08-web-interface.md)).

## 2. RBAC

One cluster role, bound to the service account of `homie-system`:

| Resource | Verbs |
|---|---|
| `exposures.homie.twistedminds.ru` | list, watch, patch (the finalizer) |
| `exposures.homie.twistedminds.ru/status` | patch |
| `ingressroutes.traefik.io` | get, list, watch, create, patch (a server-side apply), delete. The API server authorizes an apply that creates the object as `create` |
| `ingressroutetcps.traefik.io` | get, list, watch, create, patch (a server-side apply), delete. The same, for the TCP routes of `spec.routes` |
| `services` | get. A pass reads the Service that a spec names when it looks for it; none is listed or watched |
| `endpointslices.discovery.k8s.io` | get, list. The active check reads the endpoints of the Service behind a TCP route |
| `events.events.k8s.io` | create, patch. Written in the namespace of the Exposure |

Nothing else. In particular no Secret, no Pod, no exec, and no CRD but
its own and the two kinds of Traefik.
[`deploy/manifests/rbac.yaml`](../../deploy/manifests/rbac.yaml) is this
table.

## 3. Secrets

- Secrets reach HOMIE as mounted files: the TSIG key, the credentials and
  the CA of the router. Not as environment variables, not on the command
  line. HOMIE has no right to read Secrets through the API.
- They are read at the start. A rotation is a new Secret and a new pod.
- In Git they exist only as SOPS-encrypted files, in the GitOps repository of
  the site, never in this repository.

## 4. Network

| Peer | Protection |
|---|---|
| API server | TLS with the cluster CA, by `kube` |
| Router | HTTPS only. Verified against the system roots or the CA in `caFile`. The server name must match the certificate. There is no option to skip the verification, neither in the configuration nor in the code. `insecureTLS` is for the readiness check and for nothing else |
| CoreDNS | Every UPDATE signed with TSIG HMAC-SHA256 over TCP; the response is verified. Observation queries carry no secret. The clock of the node and of the server must agree within 300 s |
| The entry point, by the active check | HTTPS only, with the hostname as the server name. Verified against the system roots and the CAs in `readiness.caFiles`. One opt-in turns the verification off, `readiness.insecureTLS`: off by default, a warning at the start, named in the message of every route found ready with it, and for this check only. The request carries a fixed `User-Agent`, `homie-readiness`, and no credential. [06, section 5](06-readiness.md) |

The site restricts the DNS server and the router at the firewall to the
address of the HOMIE node. No NetworkPolicy is committed: the one of the
site allows egress from the pod of HOMIE to the API server, the DNS server,
the router and, when the check is on, the address of the entry point on the
port of the check, and on the port of every TCP route of `spec.routes`.

## 5. Rights on the router

**Limitation.** RouterOS has no rights per menu. Its policies are global, and
writing a static DNS record needs `write`: the right to change any
configuration of the router except the users. Credentials that allow HOMIE
its records allow a compromised pod to change the firewall, NAT or DHCP of
the router.

**Compensating measures**, all of them part of the prerequisite:

- A dedicated user, in its own group, with `read, api, rest-api, write` and
  none of `sensitive, policy, ssh, telnet, ftp, web, winbox, local, reboot,
  password, test, sniff`.
- `address` of the user limited to the address of the HOMIE node.
- HTTPS only. The router's firewall admits its HTTPS port from that address
  only.
- The NetworkPolicy of section 4, which the site adds next to the Deployment.
- Configuration changes are logged on the router; the log is watched.
- The credentials are rotated with the other secrets of the site.

**If this is not acceptable, the provider stays off.** It is off by default.
The CoreDNS provider alone serves every client that uses the DNS server of
the site.

HOMIE has no access to firewall, NAT, DHCP or any other configuration of the
router: the router credential is the only path beyond DNS, and section 5 is
its documented price.

## 6. What HOMIE may touch

| Dimension | Limit |
|---|---|
| DNS zones | those in `coredns.zones` and under the router record list |
| Entry points | two for HTTPS, one per publication, and they must differ; and those of `routes.tcp`, one per TCP port |
| Objects | route objects named after an Exposure, one per publication or one per route of `spec.routes`, and only with the label of HOMIE |
| DNS records | only those carrying the marker of the cluster |
| ACME records | never |

## 7. Pod

| Setting | Value |
|---|---|
| Image | `distroless`, non-root, pinned by digest in the site |
| User | `runAsNonRoot`, `runAsUser: 65532` |
| File system | `readOnlyRootFilesystem: true`; the only volumes are the ConfigMap and the Secrets |
| Capabilities | `allowPrivilegeEscalation: false`, `drop: [ALL]` |
| Seccomp | `RuntimeDefault` |
| Replicas | 1, `strategy: Recreate` |
| Resources | request `cpu: 10m`, `memory: 32Mi`; limit `memory: 64Mi` |

## 8. What is not guaranteed

- **No network isolation.** HOMIE binds a private route to the private entry
  point and nothing else. That the private VIP cannot be reached from the
  WAN is the firewall of the site. A foreign route on the public entry point
  or a wrong firewall rule are outside what HOMIE can see.
- **Foreign routes with a regexp or a wildcard rule** are not recognized as
  conflicts. Nor is a route of HTTP bound to a TCP entry point: only TCP
  routes are compared there.
- **Why a route does not answer.** The active check tells the stage and the
  cause, not what the ingress thinks of the object. And it proves one request
  to `/`: not every path of a Service, not every client. [06](06-readiness.md)
- **The web interface is plain HTTP.** Whoever reads the traffic between a
  reader and the pod reads what the reader does. A site serves it over TLS
  at its edge, or reaches it through the API server
  ([08](08-web-interface.md)).
