# ADR 0006: The crypto provider is `aws-lc-rs`

## Status

Accepted on 2026-12-27 by the owner, who asked for it: "maybe we simply add
more post-quantum to HOMIE".

## Date

2026-12-27

## Context

- The active check is a TLS client of the internal entry point
  ([06](../design/06-readiness.md)). A site may tell that entry point to
  accept a post-quantum group of key exchange alone.
- `rustls` offers a post-quantum key exchange through one of its two
  providers alone, `aws-lc-rs`. Its other provider, `ring`, offers the
  classic groups only: `secp384r1`, `x25519` and `secp256r1`. A client on
  `ring` cannot complete a handshake with an entry point that accepts the
  post-quantum group alone: the handshake fails before any certificate is
  seen.

## Decision

1. The one crypto provider of the binary is `aws-lc-rs`, the provider
   `rustls` is built on by default. `rustls`, `tokio-rustls` and the two
   crates of hickory take its features; `ring` is not in the graph.
2. The groups of key exchange are those of the provider by default:
   `X25519MLKEM768` first, then `secp384r1`, `x25519` and `secp256r1`. The
   check offers the post-quantum group first and keeps the classic ones.
3. The certificate is verified whatever the provider, `insecureTLS` verifies
   nothing whatever the provider, and no configuration key is added: the
   provider is a property of the binary, not of a site.

## Consequences

- The check is served by an entry point limited to the post-quantum group.
- Where the entry point leaves the choice, the key exchange is
  post-quantum.
- One provider for the whole binary: the check, the client of the router,
  the API server of Kubernetes and the validation of the DNS answers all
  use it.
- The graph grows by `aws-lc-rs` and `aws-lc-sys`, a build of C code: the
  binary is larger, and the build needs a C compiler for every target.
- The classic groups stay on the list. An entry point that offers a classic
  group alone is served without a post-quantum key exchange; an entry point
  that prefers one gets the one it prefers. A site that wants none of that
  limits its entry point.
