# The web interface

The interface shows what the controller knows and writes nothing, on a
listener of its own, with the pages built into the binary
([ADR 0009](../adr/0009-the-web-interface-reads-alone-with-no-way-in-of-its-own.md)).
It is on when the configuration has a `ui` section
([Installation](../installation.md)); absent, nothing of it runs.

## 1. The listener

Plain HTTP on every address of the pod, on `ui.port`, bound before the
controller starts. The connections are accepted as the endpoints of the pod
accept theirs ([01, section 6](01-architecture.md)): one task per
connection, HTTP/1.1 kept alive, so that a client which connects and says
nothing holds its task alone; a connection that brings no whole request in
30 s is closed, as the endpoints of the pod close theirs.

## 2. The pages

Svelte 5, built by Vite into `ui/dist/`: one page, one script and one
style, of fixed names, embedded with `include_bytes!`. Nothing built is
committed: the CI builds the pages before it builds the binary, and whoever
builds with `cargo` does the same first (`pnpm install --frozen-lockfile`
and `pnpm build` in `ui/`: Node 24 and pnpm). The page loads its script and
its style next to itself and asks the API under its own folder, by relative
addresses: every `ui.path` serves the same three files. The page takes 94 %
of the width, 1920 px at most, the header and the body on the same line. The
place is kept in the hash of the address, so a line of the registry and a
page are links.

The colors, the fonts and the two themes are tokens of the one style
sheet; the dark theme is the default, and the choice of the reader is kept
by the browser. Every icon is of Lucide, every line of the registry and
every tab is a button: the arrow keys, `Home` and `End` walk the registry,
`Enter` chooses.

| Hash | Page |
|---|---|
| `#/`, `#/all`, `#/web`, `#/tcp`, `#/dns` | Publications, in one of its four views |
| `#/<view>/<namespace>/<name>` | Publications, with that Exposure chosen in the registry |
| `#/events` | The events of the controller, the newest first |
| `#/config` | The configuration as rows of a key and a value |

Publications has the health of the whole (how many Exposures are ready, a
segment per Exposure) and its legend, a count per state that narrows the
registry to the Exposures in that state when it is chosen; the four views of
the registry and, next to it, the inspector of the chosen line. The registry
lists the problematic first (`degraded`, `pending`, `unknown`, `ready`,
`disabled`), then by namespace and by name; a line that is not ready says
why under what it publishes, and its search reads every field of its lines:
names, namespaces, hostnames, the Service and the port behind a route,
protocols, ports, entry points, records. The views:

| View | A line is | Its columns |
|---|---|---|
| Exposures | an Exposure | its name and namespace; its first hostname and how many more, or the addresses; what it publishes and where it leads; its state |
| Web | a hostname of an HTTPS route | the hostname and the port; the Exposure and the Service behind it; the state of the route |
| TCP | a TCP route | the port and its entry points; the Exposure and the Service behind it; the state of the route |
| DNS | a record | the name and its type; the provider, the TTL and the value; the state of the record |

The inspector shows the Exposure chosen: its scopes, what it publishes and
the generation read; the path of the publication as a chain, the ingress,
then every route as it is delivered (HTTPS routes, then TCP routes: the
port, the hostnames, the scope, the Service behind it, and its readiness
with the reason and the message of its condition), the link that fails
marked; its records by name, type and address, with the providers that hold
them and the TTL; then, opened by the reader, its conditions, its events and
its spec. A technical value has a button that copies it. The chosen line
stays chosen over the polls. From 1024 px the registry and the inspector
are side by side, 60 to 40, and the inspector stays in view and scrolls
inside; below, the inspector is above the registry, and a choice brings it
into view.

Events is a feed of what the ring holds, the newest first: the message of
an event, then its reason, its object, the time of day and how long ago; a
warning by its icon, its color and its ground. All, Warnings and Normal are
counted and chosen, and a search reads the object, the reason and the
message. The object is a link to its Exposure in the registry. A failed ask
of the events or of the configuration says so, and what was shown stays.

Configuration shows the rows by what they configure (the controller, the
ingress, the DNS providers, the readiness, the UI), each provider of a group
as enabled, disabled or unknown from the rows, and a button that copies a
value; a secret is a file and the word set.

## 3. The API

Three answers, JSON, under `ui.path`:

| Path | Answer |
|---|---|
| `api/v1/state` | Every Exposure as the page shows it: its target, its spec, its routes with their entry points, its seven conditions with the time of their last change, its records with their provider, TTL, value and reason; the state of each; and whether the page of the configuration is served |
| `api/v1/events` | The last 200 events the controller wrote, the newest first |
| `api/v1/config` | The configuration as rows of a key and a value. With `ui.settings` alone |

A state is one of five words, and the binary alone decides it: `ready`,
`degraded`, `pending`, `disabled` or `unknown`, the last for what the
controller said nothing of yet. An Exposure has it from its conditions
`Ready` and `Degraded`, a route from the condition of its publication, a
condition from its status and its reason, a record from the condition of
its provider.

The state is computed from the store of the controller and from the
configuration by pure functions (`src/ui`): one route of a Service per
publication its spec enables, from the condition of that publication, a
route of `spec.routes` from its line in the status (the TCP routes are
these alone), a record from `status.published`, the zones of CoreDNS and the
providers that are on, a secret as its file. It is built again at most once a
second, the events again when one is written, and both are answered with an
`ETag`: a request that sends the tag back has a `304` and no body. The ring of
the events is kept for the interface alone.

The pages ask for the state every 2 s while the page is seen, and for
nothing while it is hidden; seen again, they ask at once. The events are
asked for while the page of the events, or the section of the events in the
inspector, is shown; the configuration once when its page opens. A `304`
keeps what is shown, and so does a failed ask, which says so.

## 4. What every answer carries

| Header | Value |
|---|---|
| `Content-Security-Policy` | `default-src 'none'; script-src 'self'; style-src 'self'; img-src 'self' data:; connect-src 'self'; base-uri 'none'; form-action 'none'; frame-ancestors 'none'` |
| `Referrer-Policy` | `no-referrer` |
| `X-Content-Type-Options` | `nosniff` |
| `X-Frame-Options` | `DENY` |
| `Cache-Control` | `no-cache` |

`GET` and `HEAD` alone: another method has `405` and `Allow: GET, HEAD`.
The folder without its last slash moves to the folder, `301`. No answer
carries a header of CORS: a page of another origin reads nothing of the
interface.

## 5. Who reads

Whoever reaches the port reads what the section shows. The interface keeps
no user, no session and no cookie, and believes no header of a request: the
site decides who reaches the port, at its edge or by not publishing it.
