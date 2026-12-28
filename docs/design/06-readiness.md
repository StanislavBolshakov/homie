# Readiness: the active check of a route

An `IngressRoute` has no status, and HOMIE does not read the API of Traefik.
The API server accepting an object proves that the object is stored, not that
the ingress serves it: Traefik may not have reloaded, the entry point may be
down, the certificate may be missing. So HOMIE asks as a client does. The
check runs inside the process of HOMIE, adds no pod, and, when it is on, it
is the only way a route condition becomes `True`.

Decision and context: [ADR 0001](../adr/0001-ingressroute-now-gateway-api-later.md).

## 1. The stages

The stages run in order. The first that fails stops the check, and its error
is the error of the check.

| # | Stage | What is asked | Bound by | Failure | Reason |
|---|---|---|---|---|---|
| 1 | DNS | The hostname resolves to the expected address, through the resolver the clients use | `timeouts.dns` | `NXDOMAIN`, or no address | `DnsNotResolved` |
| | | | | An address, but not the expected one | `DnsMismatch` |
| | | | | No answer, another code, the server is down | `DnsUnavailable` |
| 2 | TCP | The entry point accepts a connection on that address | `timeouts.tcp` | Refused | `TcpRefused` |
| | | | | No answer in time | `TcpTimeout` |
| | | | | Anything else | `TcpUnreachable` |
| 3 | TLS | The handshake succeeds for this hostname: SNI is the hostname, the name on the certificate must match | `timeouts.tls` | The chain ends in no trusted CA | `TlsUntrusted` |
| | | | | Past its validity | `TlsExpired` |
| | | | | Not valid yet | `TlsNotYetValid` |
| | | | | Valid, but for another name | `TlsHostnameMismatch` |
| | | | | Another defect of the certificate | `TlsRejected` |
| | | | | No TLS on the port, the handshake fails | `TlsHandshakeFailed` |
| | | | | No handshake in time | `TlsTimeout` |
| 4 | HTTP | `GET /` over that connection, with the hostname in `Host` | `timeouts.http` | Section 2 | `Unrouted`, `HttpStatus` |
| | | | | No answer in time | `HttpTimeout` |
| | | | | The answer is not HTTP | `HttpFailed` |

- Every stage has its own bound. A check is over within the sum of the four,
  of three for a TCP route, whatever the network does: a stalled socket
  cannot hold a worker.
- The address of stage 2 is the expected one, `internalVip`. Stage 1 makes
  sure the name points there.
- The name resolution is one query over TCP, without recursion. The
  connection is not kept: a check is rare, and a fresh connection has no state
  to go stale.
- The DNS stage checks what the clients see. A record that points elsewhere
  is a DNS problem, reported as one, not as a broken route.
- With `insecureTLS` (section 5) the defects of the certificate are not
  reported: they are not looked at.

A route over TCP
([ADR 0008](../adr/0008-an-exposure-may-list-several-routes.md)) has no TLS
and no HTTP to ask. Stages 1 and 2 run for it as they are, on the port of
the route, and one stage stands in for the two others:

| # | Stage | What is asked | Bound by | Failure | Reason |
|---|---|---|---|---|---|
| 3 | Endpoints | The Service behind the route has an endpoint that is ready, counted over its EndpointSlices | `timeouts.endpoints` | No endpoint, or none that is ready | `NoReadyEndpoints` |
| | | | | The EndpointSlices could not be read, or not in time | `EndpointsUnavailable` |

When it passes, the reason is `Connected`, and the message says how many
endpoints are ready. An endpoint is ready unless its slice says it is not:
a `ready` that is absent counts as `true`, as the API defines it.

## 2. What an answer means

**Any answer is not proof of a route.** When no route matches, the ingress
answers something of its own. The renderer of the ingress names that answer,
and the check refuses it:

| Answer | Verdict | Reason |
|---|---|---|
| The answer of the ingress without a route: for Traefik `404` with the body `404 page not found` | no route | `Unrouted` |
| A 5xx | not ready: the Service fails, or the ingress cannot reach it | `HttpStatus` |
| Anything else: 2xx, 3xx, 401, 403, a 404 of the Service, any other status | served, with that status | `Served` |

- HTTP 200 is not required. A redirect, a login page, a 404 of the Service at
  `/` all mean that a route took the request.
- The 404 of Traefik is the `http.NotFoundHandler()` of Go, for every hostname
  and every path (`pkg/server/router/router.go`, 3.8). The body must match,
  apart from whitespace around it; another 404 is the answer of a Service.
- A 5xx is not ready, for every Service alike. There is no expectation per
  `Exposure`: decided on 2026-12-25, to keep the contract as it is.
- The body is read up to 4 KiB. Nothing is done with it beyond that.

## 3. When a check runs

| State of the route | Next check |
|---|---|
| Ready | after `schedule.interval`, 300 s |
| Not ready | after `schedule.backoff`, doubled per failure in a row, up to `schedule.maxBackoff`, and never less than `schedule.minInterval`: with the configuration of section 4, 30, 30, 30, 40, 80, 120, 120… |
| Woken by an event | not before `schedule.minInterval`, 30 s, after the last check of that route |

A failing route is not polled. A watch event wakes the reconciliation of an
Exposure; the check of a route it just checked waits for the minimum interval.
The failures are counted per generation of the Exposure: a change of the spec
starts the count again. Every route of `spec.routes` has a schedule of its
own.
The backoff has no jitter: the routes are few, and the checks are already
spread by the events that caused them.

A check runs within a pass, after the records of the route are written
([01](01-architecture.md), step 6a). The first check of a new route finds its
name resolved, and a new Exposure is `Ready` on its first pass when the route
answers. Decided on 2026-12-26,
[ADR 0003](../adr/0003-the-check-runs-after-the-records.md): before that the
check came first, said `DnsNotResolved`, and the next one came after the wait
of a route that is not ready. The intervals did not change. When the records
failed in the pass, the check runs all the same and says what the clients
see.

## 4. Configuration

```yaml
readiness:                       # absent: no active check
  resolver: 192.0.2.53:53        # the DNS server the clients use
  port: 443                      # the port of the entry points
  caFiles: []                    # more CAs to trust, on top of the system store
  insecureTLS: false             # off. On: every certificate is accepted (section 5)
  timeouts: { dns: 5, tcp: 5, tls: 10, http: 10, endpoints: 5 }
  schedule: { interval: 300, minInterval: 30, backoff: 5, maxBackoff: 120 }
```

- Unknown keys are an error. Durations are whole seconds, and none is zero.
- The controller refuses to start unless `0 < backoff <= maxBackoff`,
  `minInterval > 0` and `interval >= minInterval`, and when `caFiles`
  stands together with `insecureTLS`.
- An IPv6 address is quoted: to YAML an unquoted `[…]` is a list.
- Absent, the section turns the check off. No task runs and no packet leaves
  the pod. A route condition then reflects the object alone.

## 5. What the check trusts

- **The certificate is verified** against the trusted CAs: the chain, the
  name and the validity.
- The trust store is the store of the system plus the files of `caFiles`. A
  proper CA issues the certificate, and its root is in one of the two. Which
  CA that is belongs to the site.
- The trust store is loaded at the start. A file that cannot be read, that is
  not PEM or that holds no certificate is an error, not a file skipped:
  trusting less than configured would turn every check into a failure of TLS.
- One crypto provider for the whole binary, `aws-lc-rs`. The key exchange
  of the check begins with the post-quantum group `X25519MLKEM768`, then
  the classic groups: an entry point that accepts the post-quantum group
  alone is served as well
  ([ADR 0006](../adr/0006-the-crypto-provider-is-aws-lc-rs.md)).
- HOMIE issues no certificate and holds no private key. ACME stays with
  Traefik, with its storage on a persistent volume.

### The opt-in that verifies nothing

`insecureTLS` turns the verification off, for a site whose ingress has no
certificate HOMIE can trust (decided on 2026-12-25). It departs from the
rule that every certificate is verified: the departure is this one option
and no other.

| `insecureTLS` | |
|---|---|
| Off, the default | Every certificate is verified |
| On | The chain, the name and the validity are not looked at. What stays: the server must hold the key of the certificate it presented, and the port must speak TLS |
| Safeguards | A warning in the log at the start. The message of every route found ready with it says that the certificate was not verified. `caFiles` in the same section is an error: nothing would be verified against it |
| Scope | This check only. The router keeps its verification, [03, section 4](03-providers.md) |

## 6. Place in the reconciliation

Decided on 2026-12-25, wired the same day.

1. The route object is applied.
2. The records of the route are written, by the DNS providers that are on.
3. The check of this publication runs, within the limits of section 3. Every
   hostname of the publication is asked, in the order of the spec, until one
   fails: that one is reported.
4. The result goes into the condition of the route: `InternalRouteReady`,
   `ExternalRouteReady` when a public provider exists, with the reason and the
   message of the check ([02, section 3](02-api.md)). Without a check
   configured the condition says `Applied`: the object is as desired, and
   that is all HOMIE knows.
5. The controller comes back when the schedule allows the next check: after
   `interval` for a route that answers, after the backoff for one that does
   not, and never before `minInterval`, whatever wakes the queue. A pass
   before that asks nothing: the last answer stands. So no route is polled.

What the schedule remembers lives in the memory of the process, per Exposure
and publication, and per route of `spec.routes`. After a restart every route
is checked once, as soon as the controller sees it.

The check **reports**. It does not hold the DNS records back: DNS follows the
route object, as in [01, section 4](01-architecture.md). The reason is the
failure mode of the alternative: a certificate HOMIE cannot trust would keep
every name unpublished while the service works for the clients.

The pod reaches the address of the entry point on the port of the check for
this, on the port of every TCP route as well, and for nothing else
([05, section 4](05-security.md)).

## 7. Limits

| Limit | Consequence |
|---|---|
| The check asks for `/` over HTTP/1.1 | A Service that answers only on another path is seen through what it answers at `/`: a 404 of its own is served, a 5xx is not |
| The answer without a route is recognised by its body | A custom error page of the site hides it: the route then counts as served |
| One request, one moment | A route that answers is not a Service that works for every client and every path |
| Only the internal publication | The external one is checked when a public DNS provider exists |
| The trust store decides | A certificate that is not trusted keeps the route not ready, with `TlsUntrusted` as the reason |
| `insecureTLS` | A site that turns it on gets a `True` it cannot trust. The message of the condition says so |
| The resolver caches | A name that just changed is seen after the TTL |
| No warning before a certificate expires | An expired certificate is reported when it is expired: `TlsExpired` |
| A TCP route is asked for a connection and for the endpoints | An entry point that accepts and an endpoint that is ready are not a protocol that works end to end: a Service that refuses what the client sends is `Connected` |

## 8. Tests

| Level | What | Where |
|---|---|---|
| Unit | What an answer means; the backoff; when a check is due and when the next one is; the classification of the errors of `rustls` (`Expired`, `NotValidYet`, `UnknownIssuer`, `NotValidForName`, with and without the context of the check); the stage and the reason of a failure; what a report says with and without its certificate verified; the endpoints of a TCP route: none, none ready, one ready across several slices | `src/readiness/*_tests.rs` |
| Integration | The check against a DNS server and TLS servers of the test process, with certificates of a private CA made by `openssl`: served, redirect, login, the 404 of Traefik, a 404 of a Service, a 5xx, an untrusted CA, another name on the certificate, `NXDOMAIN`, a wrong address, a stalled DNS server, a closed port, a stalled handshake, plain HTTP on the port, a stalled answer, a broken file of `caFiles`; with `insecureTLS`, the untrusted CA and the other name pass and the report says so, and a port without TLS still fails; the certificate and the trust store in `tests/readiness_certs.rs` | `tests/readiness_probe.rs` |
| Integration | The check inside a pass of the controller, against the same servers and a stand-in for the API server: a route that answers is `Served` and checked again after the interval; the 404 of Traefik is `Unrouted`; `NXDOMAIN` is `DnsNotResolved`, and the next pass asks nothing before `minInterval`; an untrusted certificate is `TlsUntrusted`; with `insecureTLS` the status says that the certificate was not verified | `tests/controller_check.rs` |
| Integration | The check comes after the records: the resolver answers the name only once the provider wrote it, and a new Exposure is `Ready` on its first pass; when the records failed, the check says `DnsNotResolved` next to the failure of the provider | `tests/controller_records.rs` |
| Integration | A TCP route inside a pass, against a listener of the test process and a stand-in for the API server with its EndpointSlices: a connection accepted and an endpoint ready is `Connected`; a Service with no endpoint ready is `NoReadyEndpoints`; a port nobody listens on is `TcpRefused`; and the conflicts of a TCP port, with an older Exposure and with a TCP route of someone else | `tests/controller_routes_check.rs` |

## 9. Before a migration to Gateway API

Nothing migrates by itself. Each step is approved on its own.

| Check | Passes when |
|---|---|
| Issuance and renewal | The gateway issues a certificate through ACME on its own, for a route made from an `HTTPRoute`, without another component; a renewal is observed from beginning to end |
| Wildcards | A wildcard certificate serves the hostnames of the `Exposure` objects, or every hostname has its certificate |
| Equivalence of the routes | Every `IngressRoute` of HOMIE has an `HTTPRoute` that binds the same hostnames to the same Service and port, on the listener of its publication only |
| Isolation | A route of the internal publication is not reachable through the public listener, tested from the public address |
| Status | `Accepted`, `ResolvedRefs` and `Programmed` are read for every object, and the active check still passes |
| Downtime | The routes of both kinds coexist on the entry points for the time of the switch, and a name answers throughout |
| Re-issuance | The certificates in place are reused, or the rate limit of the CA is not hit |

The second renderer is added, the configuration names it, and the objects of
the first are removed when the last route answers through the second. The
contract of `Exposure`, the objects in Git and the domain model do not change.
