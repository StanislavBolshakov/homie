# ADR 0009: The web interface reads alone, with no way in of its own

## Status

Accepted 2026-12-31.

## Date

2026-12-30

## Context

HOMIE is seen through `kubectl`: a tool, a configuration of the cluster and a
right. The process is one, its port trusted as the network of the cluster is,
in a pod of 32 MiB: the owner asks that the interface keep it under 10 MiB.
Without it the process holds 10.3 MiB of RSS idle, 1.2 MiB on the heap
(2026-12-30, `b192e42`, no cluster).

## Decision

1. It reads alone: every page from the store and from the events of the
   controller, every route a `GET`, no right gained.
2. On with the `ui` section of the configuration, as a provider is:
   `ui: { port: 8081, path: /, settings: false }`. Absent: off, and nothing
   of it runs or is kept. The section refuses a port of 0 or the port of the
   endpoints, and a path that is not `/` or a folder ending with a slash.
3. A listener of its own, plain HTTP, on every address of the pod, bound
   when the configuration has the section; 8080 keeps no Service, so
   `/metrics` stays in. Its accept loop is the one of the endpoints of the
   pod, and a connection that brings no whole request in 30 s is closed.
4. The pages: Svelte 5, Vite and Tailwind CSS 4, built by Vite into
   `ui/dist/`: a page, a script and a style of fixed names, embedded with
   `include_bytes!` of the standard library. No crate is added. 142 kB, 45 kB
   gzip (2027-01-01). Nothing built is committed: the CI builds the pages
   before it builds the binary, and so does whoever builds with `cargo`
   (`pnpm build` in `ui/`).
5. The API, under `ui.path`: `/api/v1/state`, `/api/v1/events` (the last
   200, from a ring kept for the interface alone) and `/api/v1/config` (with
   `settings`). The state is the model of the page, computed from the store
   and the configuration by pure functions; built again at most once a
   second, the events again when one is written, both answered with `ETag`.
   The pages ask for the state every 2 s while seen and for nothing while
   hidden, seen again at once; for the events while a page or a section
   shows them, for the configuration once when its page opens. A `304`
   keeps what is shown, and so does a failed ask, which says so.
6. Whoever reaches the port reads what the section shows: the site decides
   who reaches it, at its edge or by not publishing it. The interface keeps
   no user, no session and no cookie, and believes no header of a request.
7. Every response carries a strict CSP, `Referrer-Policy`, `nosniff` and
   `DENY`, and no CORS header; `GET` and `HEAD` alone; a secret is shown as
   set, never as a value.
8. The budget, measured in the cluster before a release: working set under
   6 MiB idle and 10 MiB under load; under 1 MiB idle and 2 MiB under load
   added to the anonymous memory, with 1, 5 and 20 readers polling for
   5 minutes on 10 and on 100 Exposures, the greatest of three runs.

## Consequences

One binary, and the interface off changes nothing; nothing is kept per
reader, and no crate is added. Whoever reaches the port reads everything; a
site that needs otherwise does it at its edge. Node, `pnpm` and a lock file
come into the repository for the pages alone, and the binary is built only
after they are; the state is seen with the lag of 2 s.
