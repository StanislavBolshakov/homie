# ADR 0009: The web interface reads alone, behind a way in when one is set

## Status

Proposed on 2026-12-30, at the request of the owner, who set the scope in
two passes: the interface reads alone; the way in is through an identity
provider or with a user name and a password, and a part runs only under its
flag; the way in is on or off as a whole, and off, the pages show; the
footprint comes first, down to the session, which must not ask again; and
the port and the place of the pages are the site's to set. Nothing of it is
in the code: no page, no flag, no dependency. It is accepted when the owner
has read this text; each estimate in
[the budget](#budget-of-memory) is replaced by a measurement before a
release carries the interface.

## Date

2026-12-30

## Context

- HOMIE is seen through `kubectl`: `kubectl get exposures -A` with its
  columns, the conditions of an object, its events, and `/metrics` on the
  port of the pod. That is the interface the MVP names, and it asks for a
  tool, a configuration of the cluster and a right that not everybody who
  should look may have.
- The brief refuses, in its section 16, a feature beyond the MVP and a new
  infrastructure dependency without a separate agreement. This is that
  agreement, asked for by the owner. It decides the interface alone; the
  refusal stands for everything it does not.
- The binary is one process: the controller and its caches, the providers,
  and the endpoints on 8080, plain HTTP, with no Service of their own
  ([01](../design/01-architecture.md)). Nothing in it asks who calls: the
  port is trusted as the network of the cluster is
  ([05](../design/05-security.md)).
- The pod is given 32 MiB of memory and allowed 64 MiB, and is asked to
  stay small. The owner asks that the interface keep the process under
  10 MiB; what that measures is decided in
  [the budget](#budget-of-memory).
- What the process holds today, in MiB, without the interface. Measured on
  2026-12-30: the release build of `b192e42` for x86_64 with glibc, on a
  development host, without a cluster (the API server unreachable, the
  caches empty), the endpoints on another port of the loopback, and the
  clients of the standard library of Python on the same host.

  | Load | Requests a second | RSS | Anonymous | File-backed |
  |---|---|---|---|---|
  | After the start | | 10.25 | 1.16 | 9.09 |
  | 30 s idle | | 10.29 | 1.20 | 9.09 |
  | 1 client on `/metrics`, 20 s | 19,866 | 10.36 | 1.27 | 9.09 |
  | 5 clients on `/metrics`, 20 s | 18,172 | 10.44 | 1.36 | 9.09 |
  | 20 clients on `/metrics`, keep-alive, 20 s | 16,313 | 10.67 | 1.59 | 9.09 |
  | 20 clients, a connection per request, 15 s | 8,570 | 11.05 | 1.96 | 9.09 |

  The proportional set size is 8.08 MiB after the start and 8.88 MiB at
  the end; the high-water mark of the RSS is the RSS of the end. In the
  cluster, by `kubectl top` on the same day, the pod holds a working set
  of 2 MiB, idle, with one DNS provider on. What the process holds is its
  code: the heap and the stacks are a fifth of the RSS, and the rest is
  file-backed pages, which the kernel takes back under pressure.

### Goals and non-goals

Goals:

- Every Exposure in a browser, with the state of its routes, its records
  and its events, on a phone as on a desk, and pleasant to look at.
- A way in through the identity provider of the site (OpenID Connect) or
  with a user name and a password, on a flag; and the pages open, on the
  same flag turned off.
- A flag in the environment per part, and nothing of a part whose flag is
  not set: no code that runs, no byte in memory, no port.
- One binary and one image. The interface off leaves the process as it is.
- The memory of [the budget](#budget-of-memory), and the least of it: the
  process keeps no session.
- No token in the browser, no right gained in the cluster, no new
  infrastructure: the identity provider is one the site has.

Non-goals:

- To write. An Exposure is made in Git, and Git stays the only writer. No
  form changes an object, a provider or the configuration.
- To replace `kubectl` beyond looking: no logs, no shell, no patch.
- Live push, several clusters, a language but English.
- An API for third parties, a token of its own, an application.

### Decision drivers

In the order they decide:

1. The way in is right when it is on: the cookie and the tokens are where
   the standards of the day put them.
2. The footprint: the least memory, and a session that costs none.
3. One binary: the image of today, with code in it.
4. The pages please: a reader who finds them ugly goes back to `kubectl`.
5. Little to maintain: few dependencies, and a page that reads one JSON.

## Decision

### 1. It reads alone

The interface writes nothing: not to the API server, not to a provider, not
to the configuration. Every page is built from what the controller holds
already, its caches and the conditions it wrote. No page asks the API
server, and the role of HOMIE gains no right. The requests that change
something are the way in and the way out, and no other.

The pages: the list of the Exposures, filtered by state and searched by
name; the page of one, with its routes, their conditions, reasons and
messages, its records per DNS provider, and its events; the events of all;
and, for an admin, the configuration in effect, on the flag of its own.

### 2. On under a flag, and open or behind a way in under another

A part runs when its flag in the environment is `on`. Without a value it is
off; with another value the start is refused.

| Flag | What it turns on | What it needs |
|---|---|---|
| `HOMIE_UI` | The listener, the pages and the API | `ui.port`, `ui.publicOrigin` |
| `HOMIE_UI_AUTH` | The way in: through the provider whose parameters are set, with a user name and a password whose file is set, or both | One of `ui.oidc`, `ui.usersFile`, and `ui.sessionKeyFile` |
| `HOMIE_UI_SETTINGS` | The page of the configuration in effect, for an admin | `HOMIE_UI` |

Without `HOMIE_UI` nothing changes: no route, no listener, no byte of the
pages in memory. Without `HOMIE_UI_AUTH` the pages show to whoever reaches
them: every reader is an admin, and the flags alone decide what is there.
With `HOMIE_UI_AUTH` and no way in set, the start is refused, as a
contradictory configuration is, and so is a flag `on` without what it
needs.

The values are in the configuration file, as the values of every provider
are, and are read before anything touches the network. A section of a part
whose flag is off refuses the start. What is a secret is a file in the pod,
mounted from a Secret: the configuration names its path and reads nothing
else from it.

### 3. A listener of its own, under a path of the site's choosing

When on, the process listens on `ui.port`, 8081 unless set, plain HTTP as
the endpoints are. The pages and the API answer under `ui.path`, `/`
unless set: a site that routes by a path puts them where it wants. Outside
the pod the site publishes that port and that path alone: a Service and an
Exposure of HOMIE itself on the HTTPS entry point, and TLS ends at Traefik.
Port 8080 stays what it is, with no Service, so that publishing the
interface publishes no `/metrics`. HOMIE ends no TLS and opens no other
port.

### 4. The pages: Svelte 5, built once, carried in the binary

TypeScript, Vite, Tailwind CSS 4 and shadcn-svelte; a dark theme and a
light one; nothing loaded from another origin. The build is static files
with relative URLs, compressed once (gzip and Brotli) and embedded in the
binary from `ui/dist/` by `include_dir`: one build serves under any
`ui.path`. A response is a handle to what is embedded: no copy per
request, and `Content-Encoding` by `Accept-Encoding`.

The build is committed, as the CRD is: `cargo build` needs no Node, and the
image is built as it is today. A step of the CI builds the pages again and
fails on a difference. Node.js is on the runners of the CI and on the host
of the development; nothing of it is in the image. The three approaches
are compared in [Alternatives considered](#alternatives-considered).

### 5. The API: one JSON, made when something changes

The routes are under `ui.path`.

- `/api/v1/state` is every Exposure as the controller holds it: the
  namespace, the name, the routes with their conditions and reasons, the
  addresses, the generation and the age.
- `/api/v1/events` is the last 200 events HOMIE emitted. The role gives
  `create` and `patch` on events and no read, so the interface asks
  nothing: the events are kept in a ring as they are emitted.
- `/api/v1/config` is for an admin, on the flag of its page.

The controller makes `state` into one `Bytes` after a pass that wrote
something, at most once a second, and holds it behind an `Arc`. A request
answers with a clone of the handle: twenty readers cost the memory of one.
`ETag` is the version of the snapshot, and `If-None-Match` gets a 304 and
no body. The pages ask every 2 s while the tab is seen and every 10 s
while it is hidden. No WebSocket and no SSE in this version: a stream is a
task and its buffers for as long as a tab is open, and polling costs
nothing between two asks.

### 6. The way in through the identity provider

OpenID Connect, as Authentik, Authelia, Keycloak and Pocket ID speak it:
the authorization code flow with PKCE (S256 alone), `state` and `nonce`, a
backend that holds the tokens for the callback alone
([RFC 10017](https://www.rfc-editor.org/rfc/rfc10017.html),
[RFC 9700](https://www.rfc-editor.org/rfc/rfc9700.html)).

- `ui.oidc` is the issuer and the client ID. The client is confidential
  when `ui.oidc.clientSecretFile` is set, and public without it: PKCE is
  there in both cases. The discovery document is read at the start and
  gives the endpoints; its `issuer` must be the one configured, and the
  issuer must be `https`, or the start is refused.
- `redirect_uri` is built from `ui.publicOrigin`, `ui.path` and never from
  a header of the request. The page asked before the way in is kept, and
  it must be a path of the interface: `//` and another origin are refused.
- The ID token is checked for its signature by a key of the JWKS, RS256
  and ES256 alone, whatever the header of the token says; then for `iss`,
  `aud`, and `azp` when several audiences are named; for `exp`; and for
  the `nonce` of this login.
- The JWKS is read once at the start, and again when a token names a key
  that is not in it, at most once in five minutes.
- `state` is 128 random bits, in a cookie that bears its signature and
  lives ten minutes, sent in the request and compared with the cookie on
  the way back. Nothing is kept for it.
- The role comes from a claim the configuration names, `groups` unless
  set, and from two lists of values, `ui.oidc.admins` and
  `ui.oidc.viewers`: a user on neither list is refused at the way in.
- The way out drops the cookie of the session and sends the browser to the
  end-session endpoint when the discovery document names one. The ID token
  is dropped with the callback: it is not kept, and nothing is asked in
  the name of the user afterwards.

### 7. The way in with a user name and a password

- `ui.usersFile` is a file mounted from a Secret, a line per user: the
  name, the role and the hash. The hash is PBKDF2-HMAC-SHA256 of the
  password with a random salt and 600,000 iterations, made by
  `aws-lc-rs`: the crypto provider of the binary
  ([ADR 0006](0006-the-crypto-provider-is-aws-lc-rs.md)), and no crate
  more. `homie password` asks for the password twice with no echo, refuses
  one under 12 characters, and prints the line.
- The derivation runs on the blocking pool, two at a time at the most. A
  user that is not in the file costs the same time as one that is: a fixed
  hash is verified against. The comparison is in constant time.
- Failures are counted by name and by source address. From the fifth in
  fifteen minutes, every further attempt waits a second per failure, to
  thirty; the count of a name is kept for the fifteen minutes and in
  memory alone, so a restart clears it.

### 8. The session: a cookie that bears a signature, and nothing kept

A session is the cookie alone: the name, the role, the moment it ends, and
the signature of the three, HMAC-SHA256 by `aws-lc-rs`, with the key of
`ui.sessionKeyFile`: 32 bytes mounted from a Secret, which `homie key`
prints. The process keeps no session. Nothing is looked up to answer a
request, a restart signs nobody out, and a new key ends every session at
once.

The cookie is `__Host-homie_session`: `Secure`, `HttpOnly`, `SameSite=Lax`,
`Path=/` and no `Domain`. It lives 30 days from the way in, is made new at
every way in, and goes at the way out. No refresh token is kept and no ID
token is: the provider is asked again when the cookie has ended.

| | The signed cookie | The record in memory | The token in the cookie |
|---|---|---|---|
| A restart | Signs nobody out | Signs everybody out | Signs everybody out |
| Memory of the process | Nothing | Under 256 KiB for 64 sessions | Nothing |
| The way out | The cookie goes | The record is dropped, at once | The cookie goes; a copy of it is good until `exp` |
| One session ended before it ends | No: the key changes, and every session ends | Yes | No |
| What the browser holds | A name, a role, a date and a signature: no token | An id | The ID token |
| A right that changes | When the cookie is made again | At the next request | When the token is made again |

### 9. The right to read is decided on the server, on every request

Two roles: `viewer` and `admin`. Both read the state and the events; an
admin alone reads the configuration, and only when its flag is on. Without
the way in, every reader is an admin (decision 2). The API decides: a
request without a session, where one is needed, gets a 401, a request of
a page the role may not read gets a 403, and the page of the configuration
answers the same 403 to a viewer who asks for it by hand. No CORS header
is ever sent: an origin that is not this one reads nothing.

### 10. Headers, cookies and the proxy

The interface is published over HTTPS alone, and says so: the cookie is
`Secure` whoever the peer is, and a `ui.publicOrigin` that is not `https`
refuses the start, the loopback excepted for the tests. `X-Forwarded-For`
and `X-Forwarded-Proto` are believed when the peer is in
`ui.trustedProxies`, the addresses of the entry points of Traefik, and are
ignored from anybody else. Unnamed, every reader counts as the one address
of the proxy, for the throttles too.

| Header | Value |
|---|---|
| `Content-Security-Policy` | `default-src 'none'; script-src 'self'; style-src 'self'; style-src-attr 'unsafe-inline'; img-src 'self' data:; font-src 'self'; connect-src 'self'; base-uri 'none'; form-action 'self'; frame-ancestors 'none'` |
| `Referrer-Policy` | `no-referrer` |
| `X-Content-Type-Options` | `nosniff` |
| `X-Frame-Options` | `DENY` |
| `Strict-Transport-Security` | `max-age=31536000` |
| `Cache-Control` | The API and the entry page: `no-store`. A file with a hash in its name: `public, max-age=31536000, immutable` |

No script is inline and none is `eval`'d: Svelte compiles its templates and
escapes what it draws, and no page puts a value of the API into markup.
The `style` attribute is the one relaxation, for the components that
position themselves; it runs no script.

### 11. Never kept, never printed

The client secret, the key of the session, the passwords and the tokens
are never in a log, an event, a status or an error message, and a type
that holds one does not derive `Debug`: the rule of the code, and it
covers the interface. A token lives for the callback alone and is dropped
with it. A password is compared and dropped. The page of the configuration
shows a key and whether a value is set, never a value that is a secret.
The way in and the way out log the subject and the outcome, and nothing
else; the API is not logged a request at a time, and counted a route and
a status at a time.

### 12. The dependencies that need the yes of the owner

| Crate | What it does here | What it brings |
|---|---|---|
| `oauth2` | The flow: the authorization request, the code for the tokens, `state`, PKCE. Its HTTP client is the one the router has. | `chrono`, `rand` 0.8, `sha2` 0.10, `thiserror` 1, `serde_path_to_error`: a second line of `rand`, `sha2` and `thiserror` in the tree |
| `jsonwebtoken`, `aws_lc_rs` and no default feature | The signature of the ID token, and its `exp`, `aud` and `iss` | `base64` 0.23 and `signature`: a second line of `base64` in the tree |
| `include_dir` | The pages in the binary | Its macro, and nothing more |

`openidconnect` is refused: it does all of it in one crate, and its
signature checks are the better for it, but it brings the crates of
RustCrypto (`rsa`, `p256`, `p384`, `ed25519-dalek`), `sha2` 0.11, and with
its client by default `ring` through the TLS of `reqwest` 0.12
([Alternatives considered](#alternatives-considered)).

## Architecture

```mermaid
flowchart LR
    B[Browser] -->|HTTPS| T[Entry point of Traefik]
    T -->|HTTP| L
    subgraph P[HOMIE, one process]
        L[Listener of the interface]
        O[Client of the identity provider]
        K[Passwords, and the key of the session]
        R[Ring of the events]
        A[One JSON of the state]
        L --> O
        L --> K
        L --> R
        L --> A
    end
    O -->|Code and PKCE| I[Identity provider]
    C[Caches of the controller] -->|Once per change| A
    E[The events as they are emitted] --> R
    C <-->|Watch| API[(The API server)]
```

```mermaid
sequenceDiagram
    participant B as Browser
    participant H as HOMIE
    participant I as Identity provider
    B->>H: the way in
    H-->>B: a signed cookie for this login, 302 with state, nonce and the challenge of PKCE
    B->>I: the authorization request
    I-->>B: 302 to the callback, with a code and the state
    B->>H: the callback
    H->>I: the code for the tokens, with the verifier of PKCE
    I-->>H: the ID token
    H->>I: the JWKS, once and for a key not known
    H-->>B: the signed cookie of the session; the tokens are dropped
```

## Threat model

| Threat | What stops it |
|---|---|
| A script in a page (XSS) | The cookie is `HttpOnly` and holds no token; the CSP runs the scripts of the origin alone; Svelte escapes, and no value of the API is drawn as markup. |
| A request from another page (CSRF) | `SameSite=Lax`, no CORS, and the way in is a `POST` with the `Origin` checked. The reads are `GET`, and a page that cannot read the answer learns nothing from them. |
| A callback replayed, or started by another | `state` is random, signed, lives ten minutes and is bound to the browser by the cookie it comes back in. The code is used once at the provider, and `nonce` ties the token to this login. |
| A forged or a wrong ID token | The signature by the JWKS of the issuer configured, RS256 and ES256 alone, then `iss`, `aud`, `azp`, `exp` and `nonce`. |
| A cookie made by another | The signature of the session, and the `__Host-` prefix, which lets no other origin plant one. A new cookie at every way in. |
| A stolen cookie | `Secure` on HTTPS alone and HSTS; it is good for 30 days at the most, and a new key ends every session at once. |
| A token stolen from the browser | There is none: the tokens stay in the process, and only for the callback. |
| A password guessed | 600,000 iterations, 12 characters at the least, the same time for a user that is not there, throttles by name and by source, two derivations at a time. |
| A header of the request believed | The origin and `redirect_uri` come from the configuration; the forwarded headers from the trusted proxies alone. |
| A flood | 200 events, a body of 1 KiB on the way in, ten requests a minute by source on the pages of the way in, one snapshot whatever the number of readers. |
| The users file or the key read from the cluster | Secrets of the namespace, readable by HOMIE alone. A long password and the iterations for the one; a new key for the other. |
| A dependency | Three crates, each on the yes of the owner; `cargo audit` and `pnpm audit` in the CI, a lock file for each. |
| The role of HOMIE | It does not change: the interface reads the caches, and nothing else. |

## Budget of memory

**What "under 10 MiB" measures.** The RSS is the wrong measure of this
process: 9.09 MiB of its 10.25 MiB are its code, file-backed pages that the
kernel counts while they are mapped and takes back under pressure, and the
same pod in the cluster shows 2 MiB of working set. The budget is on what
the pod is charged and on what the process allocates, with the image of a
release that carries the interface, the flags off, as the baseline of the
same cluster:

| Measure | Idle | Under the load below |
|---|---|---|
| The working set of the container (`memory.current` of its cgroup, what `kubectl top` shows and what the limit sees) | Under 6 MiB | Under 10 MiB, at every sample and at the peak |
| What the interface adds to the anonymous memory of the process (`RssAnon` of `/proc/<pid>/status`), against the baseline | Under 1 MiB | Under 2 MiB |

The RSS and `VmHWM` are written with them, and gate nothing.

**The load.** After the way in, by each of the two, on a cluster of 10
Exposures and on one of 100: 1, 5 and 20 clients, each asking
`/api/v1/state` every 2 s for 5 minutes, while a pass of the controller
changes something once a second, so that the snapshot is made at its
fastest; then 20 clients that open a connection per request; then 20 ways
in a minute with a password.

**The method.** The image of the release, in the cluster, and a load
generator on another host. Every second of the run: `memory.current` of
the cgroup and `VmRSS`, `RssAnon` and `VmHWM` of the process. At the end,
`memory.peak` of the cgroup, or `VmHWM` where the kernel has no such file.
Three runs, and the greatest number is the one written here.

**What is measured and what is estimated.**

| Part | Measured on 2026-12-30, without the interface | What the interface adds, an estimate until the method runs |
|---|---|---|
| The heap and the stacks, the caches empty | 1.16 MiB after the start, 1.59 MiB at 20 clients keep-alive, 1.96 MiB with a connection per request | Nothing for a session. The throttles of the password: under 16 KiB. The ring of the events: under 256 KiB. The snapshot: 100 KiB at 10 Exposures, under 1 MiB at 100, made once a second at the most and shared by every reader. |
| The listener and its buffers | 0.3 to 0.7 MiB from 1 to 20 clients, on the endpoints | The same order on the listener of the interface. |
| The code, file-backed | 9.09 MiB resident, of a binary of 13.1 MiB | 0.5 to 1.5 MiB touched: the crates of OIDC, the router of the interface, the pages. |
| The pages | Nothing | Under 150 KiB as embedded, compressed; no copy to answer. |
| A way in through the provider | Nothing | Under 300 KiB while the exchange lasts (TLS to the issuer, the JWKS), gone after. The discovery document and the keys stay: under 16 KiB. |
| A way in with a password | Nothing | The work of PBKDF2 is CPU: under 64 KiB, two at a time. |
| The caches with Exposures in them | Not measured: no cluster on the host | Not the interface's. The snapshot is made from them and holds the JSON of what they hold, once. |

**Why the snapshot and the embedded bytes decide the budget.** Twenty
readers that ask every 2 s are ten answers a second. Serialized per
request, a MiB of JSON each, the heap would be the size of the churn and
not of the state; one handle shared by every reader makes it zero, and the
same goes for the pages.

**When the budget does not hold.** The cause is found before anything is
cut: what allocates, how often, seen against the baseline. What may give
is the rate of the snapshot and the rate of the poll. What may not give is
a protection: a hash is not weakened, a check of a token is not skipped,
and the key of the session is not dropped from the cookie to save what it
costs nothing to keep.

## Consequences

### Positive

- One binary and one image. The interface off, nothing of it runs: no
  listener, no page in memory, one flag read.
- The pages read the caches: no right gained, no call to the API server
  per page, and a reader costs one handle.
- Two ways in, and the pages open where the site wants them open: the
  provider where the site has one, a password where it has none.
- No token in the browser, so nothing to steal there, and the process
  keeps no session: a restart signs nobody out, and a new key ends every
  session.
- Pages of the look of the day, with the toolchain of the mainstream, and
  built once for every path.

### Negative

- Three crates more, and what they bring: a second line of `rand`, `sha2`,
  `thiserror` and `base64` in the tree.
- Node.js and a lock file of npm in the repository; the pages built are
  committed, and rebuilt by the CI to prove them current.
- A session cannot be ended one at a time: the cookie is good until it
  ends, 30 days, or until the key changes, which ends them all. The
  identity provider cannot end one from its side.
- The state is seen with the lag of the poll, 2 s.
- OIDC is made of two crates and the code between them: the edge cases are
  tested against recorded answers of the providers, and a live one can
  still differ.
- A password is hashed with PBKDF2, not with Argon2id.
- More code that faces the network: a listener, a form, a callback.
- To publish the interface is work of the site: a Service, an Exposure,
  and an identity provider or a Secret.
- The configuration grows a section, and the environment grows flags,
  where it had one variable.

## Alternatives considered

**The pages.**

| | Svelte 5, a single-page application | HTMX and Askama | Leptos |
|---|---|---|---|
| Built with | Node and Vite | Rust alone | Rust, `wasm32` and `trunk` |
| What the browser loads | 1 to 5 KiB gzip for a page that does nothing, as the project publishes; 100 to 200 KiB gzip estimated for these pages with Tailwind and shadcn-svelte | `htmx`, 14 KiB gzip as published, the CSS, and HTML per page | About 300 KiB of WASM and JS for a page that does nothing, as the starter showed in 2026-12; the islands cut it, and not enough |
| What a page costs the process | A static file, no copy; one JSON shared | HTML rendered per request: CPU and allocations per reader, and the templates in the binary | As Svelte |
| Look and feel | Any; the components of shadcn-svelte are made for it | Driven by the server; interactivity by attributes | Any, with fewer components ready |
| A toolchain more | At build | None | Rust, and a target more |
| Who maintains it | A foundation and a large ecosystem | Small projects | A young ecosystem |

HTMX and Askama is the fallback if the owner wants no Node in the
repository at all: the pages would be rendered by Rust, at the cost of a
render per reader and of the look.

**`openidconnect`.** One crate for the whole of OIDC, and tested against
many providers. Refused for what it brings (decision 12); the two crates
chosen leave one crypto provider in the binary.

**The record of a session in memory, and the token in the cookie.** The
record is revoked at once and keeps the tokens in the process; the token
in the cookie needs no state and cannot be revoked. Both sign everybody
out at a restart, or put a token where it can be stolen. The signed cookie
keeps neither state nor token and survives a restart, at the price of an
all-or-nothing way out (decision 8). It is the choice of the owner, who
asked that the session not ask again and that the footprint come first.

**Argon2id.** The first choice of OWASP for a password, and the better one
against a stolen file: it wants 19 MiB at the least, for the time of every
way in, which is twice the whole budget. PBKDF2-HMAC-SHA256 at 600,000
iterations is the one OWASP accepts after it, needs no crate and no second
crypto stack, and the password is asked long. Refused on the word of the
owner: the footprint comes first.

**Forward authentication at the proxy.** Traefik asks an Authelia or an
oauth2-proxy who the caller is, and HOMIE believes a header: no code of
its own. Refused: a new infrastructure dependency, which the brief refuses
without an agreement, and a header to trust. The rule of the trusted
proxies (decision 10) leaves room for it as a third way in, if the site
gets one.

**The interface on 8080, with the endpoints.** One listener instead of
two. Refused: publishing the port through an Exposure would publish
`/metrics` with no way in.

**WebSocket or SSE, for the state without a poll.** Refused for this
version: a task and buffers per tab, for a state that changes in seconds.

**The pages built in the CI alone.** Nothing built in the repository. Not
taken: `cargo build` would need Node, and the build of the image would
change.

## Acceptance criteria

Each holds by a test that fails without what makes it hold.

1. With no flag set, the process opens no port but 8080 and answers what
   it answers today; `cargo tree -e features -i rustls` shows nothing of
   `ring`; the anonymous memory is the baseline's, within 100 KiB.
2. `HOMIE_UI` or `HOMIE_UI_AUTH` with another value than `on`,
   `HOMIE_UI_AUTH` on without a way in, and a flag on without what it
   needs: each refuses the start, and says which. `HOMIE_UI` on without
   `HOMIE_UI_AUTH` shows the pages with no way in, and every reader is an
   admin.
3. A way in through each of Authentik, Authelia and Keycloak, on recorded
   answers, succeeds; one live provider, the one of the site, succeeds.
4. Refused, each by a test: a signature that is not of the JWKS; `none`
   and HMAC whatever the header says; another issuer; another audience, and
   several without the `azp` of the client; an expired token; a `nonce`
   that is not this login's; a `state` replayed, late, or from another
   browser; a discovery document whose `issuer` is not the one configured;
   an issuer and an origin that are not `https`.
5. A user that is not in the file costs the time of one that is, within a
   tenth; 600,000 iterations at the least; the fifth failure waits, and
   the thirty-first waits 30 s; `homie password` refuses a password under
   12 characters and prints a line that logs in.
6. A cookie lives over a restart of the process, ends 30 days after the
   way in, is refused once the key changes, and is refused when a byte of
   it changes; a cookie planted without the way in is refused; the browser
   holds no token, in no storage, and no answer of the API holds one.
7. Every response of the interface carries the headers of decision 10; a
   forwarded header from a peer that is not trusted changes nothing; a
   trusted one does; `redirect_uri` follows the configuration and a
   `Host` of the request changes nothing.
8. With the way in on, the API answers 401 to a request without a cookie;
   a viewer gets 403 from the configuration, by the page and by hand; no
   response carries a CORS header; `If-None-Match` gets a 304.
9. Under a `ui.path` other than `/`, every page, asset and route of the
   API answers under it and nothing answers at the root; one build of the
   pages serves both.
10. The budget holds under the load and the method above, in the cluster;
    the measurements are written here, with their basis.
11. The first load of the pages is under 200 KiB on the wire, with no
    request to another origin; the dark and the light theme, and a screen
    of 360 px, hold; everything is reachable by the keyboard.
12. The CI builds the pages again and the gate fails on a difference;
    `cargo build --locked` needs no Node; the role of HOMIE is unchanged,
    and `tests/no_site.rs` and the gate pass.
13. [05-security.md](../design/05-security.md) says the interface, its
    flags, its cookies and its trust boundary, and the README of the owner
    gets the line the owner asks for.

## The plan

Each stage is commits of their own on `main`, tried in the lab before they
are committed, and no stage is released on its own: the interface reaches
a release whole, after the budget is measured in the cluster.

0. The baseline in the cluster: the pod of a release of today, idle and
   under the load, by the method of the budget, to set the numbers the
   interface is measured against.
1. The listener under `ui.path`, the router, the flags and the API on the
   caches: the snapshot, the ring of the events, the headers. No page yet
   and no way in yet, so nothing to publish.
2. The way in with a user name and a password, the signed cookie, and
   `homie password` and `homie key`.
3. The way in through the identity provider.
4. The right to read, and the page of the configuration on its flag.
5. The pages, built and committed, and the step of the CI.
6. The budget measured in the cluster; what it finds is fixed, the
   numbers are written here, and the record is accepted.
