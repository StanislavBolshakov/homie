# Readiness: the active check of a route

An `IngressRoute` has no status, and HOMIE does not read the API of Traefik.
The API server accepting an object proves that the object is stored, not that
the ingress serves it: Traefik may not have reloaded, the entry point may be
down, the certificate may be missing. So HOMIE asks as a client does. The
check runs inside the process of HOMIE, adds no pod, and, when it is on, it
is the only way a route condition becomes `True`
([ADR 0001](../adr/0001-a-model-of-its-own-and-ingressroute.md)).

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
- A 5xx is not ready, for every Service alike: there is no expectation per
  `Exposure`.
- The body is read up to 4 KiB. Nothing is done with it beyond that.

## 3. When a check runs

| State of the route | Next check |
|---|---|
| Ready | after `schedule.interval`, 300 s |
| Not ready | after `schedule.backoff`, doubled per failure in a row, up to `schedule.maxBackoff`, and never less than `schedule.minInterval`: with the configuration of section 4, 30, 30, 30, 40, 80, 120, 120… |
| Woken by an event | not before `schedule.minInterval`, 30 s, after the last check of that route |

A failing route is not polled: a watch event wakes the reconciliation of an
Exposure, and the check of a route it just checked waits for the minimum
interval. The failures are counted per generation of the Exposure, and every
route of `spec.routes` has a schedule of its own.
The backoff has no jitter: the routes are few, and the checks are already
spread by the events that caused them.

A check runs within a pass, after the records of the route are written
([01](01-architecture.md), step 6a): the first check of a new route finds its
name resolved, and a new Exposure is `Ready` on its first pass when the route
answers
([ADR 0003](../adr/0003-the-check-runs-after-the-records.md)). When the
records failed in the pass, the check runs all the same and says what the
clients see.

## 4. Configuration

The keys are in [the installation](../installation.md#readiness). Absent,
the section turns the check off: no task runs and no packet leaves the pod,
and a route condition reflects the object alone.

## 5. What the check trusts

- **The certificate is verified** against the trusted CAs: the chain, the
  name and the validity.
- The trust store is the store of the system plus the files of `caFiles`;
  which CA issues the certificate belongs to the site.
- A file of `caFiles` that cannot be read, is not PEM or holds no certificate
  is an error at the start: trusting less than configured would turn every
  check into a failure of TLS.
- One crypto provider for the whole binary, `aws-lc-rs`. The key exchange
  begins with the post-quantum group `X25519MLKEM768`, then the classic
  groups: an entry point that accepts the post-quantum group alone is served
  as well ([ADR 0006](../adr/0006-the-crypto-provider-is-aws-lc-rs.md)).
- HOMIE issues no certificate and holds no private key. ACME stays with
  Traefik, with its storage on a persistent volume.

### The opt-in that verifies nothing

`insecureTLS` turns the verification off, for a site whose ingress has no
certificate HOMIE can trust. It is the one departure from the rule that
every certificate is verified.

| `insecureTLS` | |
|---|---|
| Off, the default | Every certificate is verified |
| On | The chain, the name and the validity are not looked at. What stays: the server must hold the key of the certificate it presented, and the port must speak TLS |
| Safeguards | A warning in the log at the start. The message of every route found ready with it says that the certificate was not verified. `caFiles` in the same section is an error: nothing would be verified against it |
| Scope | This check only. The router keeps its verification, [07, section 2](07-dns-providers.md) |

## 6. Place in the reconciliation

1. The route object is applied.
2. The records of the route are written, by the DNS providers that are on.
3. The check of this publication runs, within the limits of section 3. Every
   hostname of the publication is asked, in the order of the spec, until one
   fails: that one is reported.
4. The result goes into `InternalRouteReady`, with the reason and the message
   of the check ([02, section 3](02-api.md)); without a check configured the
   condition says `Applied`.
5. The controller comes back when the schedule allows the next check
   (section 3). A pass before that asks nothing: the last answer stands.

The check **reports**. It does not hold the DNS records back: DNS follows the
route object ([01, section 4](01-architecture.md)), and a certificate HOMIE
cannot trust keeps no name unpublished while the service works for the
clients.

The pod reaches the address of the entry point on the port of the check for
this, on the port of every TCP route as well, and for nothing else
([05, section 4](05-security.md)).

## 7. Limits

| Limit | Consequence |
|---|---|
| The check asks for `/` over HTTP/1.1 | A Service that answers only on another path is seen through what it answers at `/`: a 404 of its own is served, a 5xx is not |
| The answer without a route is recognised by its body | A custom error page of the site hides it: the route then counts as served |
| One request, one moment | A route that answers is not a Service that works for every client and every path |
| Only the internal publication | The external one is not checked |
| The trust store decides | A certificate that is not trusted keeps the route not ready, with `TlsUntrusted` as the reason |
| `insecureTLS` | A site that turns it on gets a `True` it cannot trust. The message of the condition says so |
| The resolver caches | A name that just changed is seen after the TTL |
| No warning before a certificate expires | An expired certificate is reported when it is expired: `TlsExpired` |
| A TCP route is asked for a connection and for the endpoints | An entry point that accepts and an endpoint that is ready are not a protocol that works end to end: a Service that refuses what the client sends is `Connected` |
