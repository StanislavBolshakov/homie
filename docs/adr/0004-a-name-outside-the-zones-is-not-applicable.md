# ADR 0004: A name under no zone of a provider is not applicable

## Status

Accepted on 2026-12-26 by the owner: "a name outside the configured zones of
CoreDNS is `NotApplicable`; an error while updating a managed zone is
`Degraded`; a name that no provider serves is `Ready=False`".

## Date

2026-12-26

## Context

- CoreDNS writes in the zones of `coredns.zones` and in no others. MikroTik
  has no zones: it writes every internal name. Every DNS provider that is on
  is asked for every internal name.
- A name under no zone of CoreDNS made `CoreDNSReady` fail with
  `ZoneNotManaged`, also when the router delivered that name: the `Exposure`
  was `Ready=False` and `Degraded=True` while the name resolved as desired.
- A site publishes names that CoreDNS does not hold, with the router for them;
  or names in zones that each provider covers only in part.
- `status.published` already meant "has its records in at least one DNS
  provider that is on".

## Decision

1. A name under no zone of a DNS provider is `NotApplicable` on its part:
   nothing is sent, and the name is no failure of that provider. When the
   provider has no zone for any of the names, its condition says `False` with
   the reason `NotApplicable`, and its part counts for neither `Ready` nor
   `Degraded` ([02, section 3](../design/02-api.md)).
2. A failure while writing in a zone the provider manages is as it was: the
   part fails with the reason of the failure, and the `Exposure` is degraded.
   A conflict at a name is as it was.
3. A name that is asked for and that no DNS provider that is on has a zone
   for is nobody's to deliver: every DNS part that is on fails with
   `ZoneNotManaged`, and `Ready` is `False`. With no DNS provider at all,
   `NotConfigured` says it, as before
   ([ADR 0002](0002-disabled-providers-do-not-degrade.md)).
4. Nothing else moves: `coredns.zones` stays where the zones are named. There
   is no mapping of providers to names, no field of `Exposure`, no new type.

## Consequences

### Positive

- Two DNS providers cover the names each is configured for, and an `Exposure`
  is `Ready` when at least one of them delivers each of its names.
- `Ready` and `status.published` say the same thing.

### Negative

- A name that was written in CoreDNS and that a later configuration takes
  out of its zones stays written there: the provider is not asked for it any
  more, and nothing says so. The sweep by hand finds it
  ([04, section 6](../design/04-ownership.md)).
- `homie_provider_operations_total` still counts the answer of the provider
  as `not_managed`.
