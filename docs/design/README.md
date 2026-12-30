# Architecture of HOMIE

The design is one whole: a model of `Exposure` of its own, a renderer and
the active check of a route
([ADR 0001](../adr/0001-ingressroute-now-gateway-api-later.md)). What is
written and what is not: the column "Today" of the components in
[01](01-architecture.md), and the table of tests at its end.

| Document | Subject |
|---|---|
| [01-architecture.md](01-architecture.md) | Components, reconciliation, order of operations, configuration, observability, code layout, tests |
| [02-api.md](02-api.md) | The `Exposure` CRD: schema, validation, status, conditions, events |
| [03-providers.md](03-providers.md) | Provider contract and the design of the Traefik, CoreDNS and MikroTik providers |
| [04-ownership.md](04-ownership.md) | Owner identity, conflicts, re-creation, disaster recovery, finalizers |
| [05-security.md](05-security.md) | Security model: trust boundaries, RBAC, secrets, TLS and TSIG, RouterOS rights |
| [06-readiness.md](06-readiness.md) | The active check of a route: stages, reasons, schedule, configuration, limits, and the checks before a migration to Gateway API |
| [ADR 0001](../adr/0001-ingressroute-now-gateway-api-later.md) | `IngressRoute` now, Gateway API later; a model of its own; why there is an active check |
| [ADR 0002](../adr/0002-disabled-providers-do-not-degrade.md) | A provider that is off in the configuration counts for neither `Ready` nor `Degraded`; what stays an error |
| [ADR 0003](../adr/0003-the-check-runs-after-the-records.md) | The active check runs after the records: a new Exposure is `Ready` on its first pass |
| [ADR 0004](../adr/0004-a-name-outside-the-zones-is-not-applicable.md) | A name under no zone of a DNS provider is `NotApplicable` there, not a failure; a name no provider serves is `ZoneNotManaged` |
| [ADR 0005](../adr/0005-an-exposure-may-name-an-address.md) | An Exposure may name an address instead of a Service: records only, `A` or `AAAA`, no route and no check; `serviceRef` becomes optional |
| [ADR 0006](../adr/0006-the-crypto-provider-is-aws-lc-rs.md) | The crypto provider is `aws-lc-rs`: the key exchange of the check begins with the post-quantum group `X25519MLKEM768`; `ring` is not in the graph |
| [ADR 0007](../adr/0007-an-exposure-may-name-several-addresses.md) | An Exposure may name several addresses: a record for each, of both families; `spec.address` stays, and the three target fields are exclusive |
| [ADR 0008](../adr/0008-an-exposure-may-list-several-routes.md) | An Exposure may list several routes, HTTPS and TCP, each behind its own Service: one object per route, the entry point by protocol and port from the site, a TCP port claimed as a hostname is, the records of the Exposure written once, and a check per route |
| [ADR 0009](../adr/0009-the-web-interface-reads-alone-behind-a-way-in-when-one-is-set.md) | Proposed: a web interface that reads the caches and writes nothing, on under a flag in the environment; the way in is OpenID Connect or a user name and a password, on under a flag of its own, and off the pages show; a signed cookie and no session kept, no token in the browser, the pages carried in the binary on a listener and under a path of the site's choosing; a budget of memory, defined and to be measured |

