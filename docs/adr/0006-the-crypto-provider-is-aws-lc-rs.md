# ADR 0006: The crypto provider is `aws-lc-rs`

## Status

Accepted on 2026-12-27 by the owner, who asked for it: "maybe we simply add
more post-quantum to HOMIE". It replaces the provider the design named until
then, `ring`.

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
  post-quantum group alone, and no option of the check changes that: the
  handshake fails before any certificate is seen.
- Until this record the binary was built on `ring`, for one provider of the
  whole binary and a small graph.

## Decision

1. The one crypto provider of the binary is `aws-lc-rs`, the provider
   `rustls` is built on by default. `rustls`, `tokio-rustls` and the two
   crates of hickory take its features; `ring` is not in the graph.
2. The groups of key exchange are those of the provider by default:
   `X25519MLKEM768` first, then `secp384r1`, `x25519` and `secp256r1`. The
   check offers the post-quantum group first and keeps the classic ones.
3. Nothing else moves: the certificate is verified as before, the opt-in
   `insecureTLS` verifies nothing as before, and no configuration key is
   added. The provider is a property of the binary, not of a site.
4. A test holds the order of the groups, and another runs the check against
   a TLS server that accepts `X25519MLKEM768` alone.

## Consequences

### Positive

- The check is served by an entry point limited to the post-quantum group.
- Where the entry point leaves the choice, the key exchange is
  post-quantum.
- One provider for the whole binary stays: the check, the client of the
  router, the API server of Kubernetes and the validation of the DNS answers
  all use it.

### Negative

- The graph grows by `aws-lc-rs` and `aws-lc-sys`, a build of C code: the
  binary is larger, and the build needs a C compiler for every target.
- The classic groups stay on the list. An entry point that offers a classic
  group alone is served without a post-quantum key exchange; an entry point
  that prefers one gets the one it prefers. A site that wants none of that
  limits its entry point.

## Alternatives considered

- **Keep `ring` and leave the check without a post-quantum key exchange.**
  The check cannot run against an entry point limited to the post-quantum
  group, and that is a configuration a site has a reason for.
- **Two providers, `ring` and `aws-lc-rs`.** Two providers of one binary, for
  no gain: `aws-lc-rs` does all that `ring` did here.
- **Every post-quantum group the provider has: three hybrids and two of
  ML-KEM alone.** `X25519MLKEM768` is the group the servers have; the others
  are drafts, or need a server of their own.
