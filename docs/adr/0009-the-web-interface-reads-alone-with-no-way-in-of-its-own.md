# ADR 0009: The web interface reads alone, with no way in of its own

## Status

Proposed 2026-12-31.

## Date

2026-12-30

## Context

HOMIE is seen through `kubectl`: a tool, a configuration of the cluster and a
right. The process is one, its port trusted as the network of the cluster is,
in a pod of 32 MiB: the owner asks that the interface keep it under 10 MiB.
Without it the process holds 10.3 MiB of RSS idle, 1.2 MiB on the heap
(2026-12-30, `b192e42`, no cluster).

## Decision

1. It reads alone: every page from the caches of the controller, every
   route a `GET`, no right gained.
2. On under a flag. `HOMIE_UI` turns on the listener, the pages and the
   API, and needs nothing: `ui.port` 8081 and `ui.path` `/` unless set.
   `HOMIE_UI_SETTINGS` turns on the page of the configuration and needs
   `HOMIE_UI`. Off, nothing of a part runs; another value refuses the start.
3. A listener of its own, plain HTTP, published by the site through an
   Exposure of HOMIE itself; 8080 keeps no Service, so `/metrics` stays in.
4. The pages: Svelte 5, Vite and Tailwind CSS 4, built once, committed
   in `ui/dist/`, embedded by `include_dir`: the one dependency that needs
   the yes of the owner. 39 KiB gzip as mocked on 2026-12-31.
5. The API, under `ui.path`: `/api/v1/state`, `/api/v1/events` (the last
   200, from a ring) and `/api/v1/config` (on its flag). The state is one
   snapshot per change, at most once a second, behind an `Arc`, answered
   with `ETag`; the pages poll every 2 s when seen, every 10 s when hidden.
6. Whoever reaches the port reads what the flags show: the site decides who
   reaches it, at its edge or by not publishing it. The interface keeps no
   user, no session and no cookie, and believes no header of a request.
7. Every response carries a strict CSP, `Referrer-Policy`, `nosniff` and
   `DENY`, and no CORS header; a secret is shown as set, never as a value.
8. The budget, measured in the cluster before a release: working set under
   6 MiB idle and 10 MiB under load; under 1 MiB idle and 2 MiB under load
   added to the anonymous memory, with 1, 5 and 20 readers polling for
   5 minutes on 10 and on 100 Exposures, the greatest of three runs.

## Consequences

One binary, and the interface off changes nothing; nothing is kept per
reader, and no crate but one. Whoever reaches the port reads everything; a
site that needs otherwise does it at its edge. Node and a lock file come
into the repository, the CI rebuilds the pages, and the state is seen with
the lag of 2 s.
