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
nothing holds its task alone.

## 2. The pages

Svelte 5, built by Vite into `ui/dist/`: one page, one script and one
style, of fixed names, embedded with `include_bytes!`. Nothing built is
committed: the CI builds the pages before it builds the binary, and whoever
builds with `cargo` does the same first (`pnpm install --frozen-lockfile`
and `pnpm build` in `ui/`: Node 24 and pnpm). The page loads its script and
its style next to itself and asks the API under its own folder, by relative
addresses: every `ui.path` serves the same three files.

## 3. The API

Three answers, JSON, under `ui.path`:

| Path | Answer |
|---|---|
| `api/v1/state` | Every Exposure as the page shows it: its target, its spec, its routes, its seven conditions with the time of their last change, its records; and whether the page of the configuration is served |
| `api/v1/events` | The last 200 events the controller wrote, the newest first |
| `api/v1/config` | The configuration as rows of a key and a value. With `ui.settings` alone |

The state is computed from the store of the controller and from the
configuration by pure functions (`src/ui`): a route of a Service from the
condition of its publication and the TCP ports of the configuration, a route
of `spec.routes` from its line in the status, a record from
`status.published`, the zones of CoreDNS and the providers that are on, a
secret as its file. It is built again at most once a second, and answered
with an `ETag`: a request that sends the tag back has a `304` and no body.
The pages poll every 2 s while seen and every 10 s while hidden.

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
