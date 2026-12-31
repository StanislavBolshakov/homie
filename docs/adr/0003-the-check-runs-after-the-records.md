# ADR 0003: The active check runs after the records

## Status

Accepted on 2026-12-26 by the owner: "the first HTTPS check after a
successful sync of DNS and route; the retry intervals are not shortened".

## Date

2026-12-26

## Context

- The check asks for the hostname as a client does. Its first stage resolves
  the name ([06, section 1](../design/06-readiness.md)).
- A check that runs right after the route object and before the DNS records
  says `DnsNotResolved` on a new `Exposure`, and the next one comes after the
  wait of a route that is not ready: the `Exposure` is `Ready` no sooner than
  `schedule.minInterval` after it was made, for a route that answers from the
  first second.

## Decision

1. The order in a pass is: the route object, the DNS records, then the check
   of the internal publication ([01, section 3](../design/01-architecture.md)).
2. One schedule for every check: `backoff`, `maxBackoff`, `minInterval` and
   `interval`. The first check is not a retry.
3. The check reports and holds nothing back. When the records failed in the
   pass, the check runs all the same and says what the clients see.

## Consequences

- A new `Exposure` whose route answers is `Ready` on its first pass.
- Nothing has to remember that a check is still owed once the records are
  in.
- A pass whose records failed spends the bound of the DNS stage of the check
  once more, `timeouts.dns`, and says `DnsNotResolved` next to the failure of
  the provider.
- The resolver of the clients may hold a negative answer from before the
  record existed. The first check then says `DnsNotResolved`, and the backoff
  of a route that is not ready applies, as to any other
  ([06, section 7](../design/06-readiness.md)).
