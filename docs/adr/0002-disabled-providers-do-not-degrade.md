# ADR 0002: A provider that is off does not degrade

## Status

Accepted on 2026-12-26 by the owner, after tests in a cluster: "an
intentionally disabled provider must not affect `Ready` and `Degraded`; a
provider the `Exposure` needs that is unavailable or not set up is an error".

## Date

2026-12-26

## Context

- The configuration turns a provider on by its section, `coredns:` and
  `mikrotik:`. Absent, the provider is off: no task runs and no packet leaves
  the pod.
- The first contract said that a part which is asked for is degraded when no
  provider is configured for it: `NotConfigured`. In a site with the router
  provider off, every internal `Exposure` was `Ready=False` and
  `Degraded=True` with the reason `NotConfigured`, for as long as the site
  stayed that way. Every deletion wrote a `ProviderSkipped` warning.
- A part that the `Exposure` asks for and that nothing delivers is still an
  error: `external.enabled: true` while no public DNS provider exists, and
  internal names while no DNS provider is on.
- `Disabled` and `Failed` have to be told apart.

## Decision

1. A part has a state of its own for this, `Off`: the provider of the part is
   off in the configuration. Nothing is asked of it, and it counts for
   neither `Ready` nor `Degraded`. Its condition says `False` with the reason
   `ProviderOff` ([02, section 3](../design/02-api.md)).
2. `NotConfigured` is what makes a part degrade: the names are asked for, and
   no provider that is on delivers them.
   - `external.enabled: true` without a public DNS provider:
     `ExternalRouteReady` says `ExternalUnavailable`, `ExternalDNSReady` says
     `NotConfigured`. No route, no records.
   - Internal names and no DNS provider at all: `CoreDNSReady` and
     `MikroTikReady` say `NotConfigured`.
3. No event is written for a provider that is off. `ProviderSkipped` is gone.

## Consequences

### Positive

- `Ready` and `Degraded` say what the site asked for in the configuration it
  wrote: a site without the router has Exposures that are `Ready`.
- An `Exposure` that cannot be delivered is an error, and the reason names
  the provider that is missing.

### Negative

- A provider that published records and was turned off afterwards says
  nothing when its Exposures are deleted: the records stay until the sweep by
  hand removes them ([04, section 6](../design/04-ownership.md)).
- The configuration has no way to say "this provider is wanted": absence is
  off. A section forgotten by mistake shows as `ProviderOff` on every
  `Exposure`, not as an error of the configuration.
