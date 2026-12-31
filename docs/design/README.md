# Architecture of HOMIE

The design is one whole: a model of `Exposure` of its own, a renderer and
the active check of a route
([ADR 0001](../adr/0001-a-model-of-its-own-and-ingressroute.md)).

| Document | Subject |
|---|---|
| [01-architecture.md](01-architecture.md) | Boundaries, components, the reconciliation of one Exposure, the order of operations, failures and drift |
| [02-api.md](02-api.md) | The `Exposure` CRD: schema, validation, semantics, status, conditions, events |
| [03-providers.md](03-providers.md) | The contract of a provider, and the objects of Traefik |
| [04-ownership.md](04-ownership.md) | Owner identity, conflicts, re-creation, disaster recovery, finalizers |
| [05-security.md](05-security.md) | Security model: trust boundaries, RBAC, secrets, TLS and TSIG, RouterOS rights |
| [06-readiness.md](06-readiness.md) | The active check of a route: stages, reasons, schedule, limits |
| [07-dns-providers.md](07-dns-providers.md) | The planner of DNS records, and the CoreDNS and MikroTik clients |
| [08-web-interface.md](08-web-interface.md) | The web interface: its listener, the pages built into the binary, the API the pages read, what every answer carries |
| [ADR 0001](../adr/0001-a-model-of-its-own-and-ingressroute.md) | A model of its own, rendered as `IngressRoute` of Traefik; why there is an active check |
| [ADR 0002](../adr/0002-disabled-providers-do-not-degrade.md) | A provider that is off in the configuration counts for neither `Ready` nor `Degraded`; what stays an error |
| [ADR 0003](../adr/0003-the-check-runs-after-the-records.md) | The active check runs after the records: a new Exposure is `Ready` on its first pass |
| [ADR 0004](../adr/0004-a-name-outside-the-zones-is-not-applicable.md) | A name under no zone of a DNS provider is `NotApplicable` there, not a failure; a name no provider serves is `ZoneNotManaged` |
| [ADR 0005](../adr/0005-an-exposure-may-name-an-address.md) | An Exposure may name an address instead of a Service: records only, `A` or `AAAA`, no route and no check |
| [ADR 0006](../adr/0006-the-crypto-provider-is-aws-lc-rs.md) | The crypto provider is `aws-lc-rs`: the key exchange of the check begins with the post-quantum group `X25519MLKEM768`; `ring` is not in the graph |
| [ADR 0007](../adr/0007-an-exposure-may-name-several-addresses.md) | An Exposure may name several addresses: a record for each, of both families; `spec.address` stays, and the target fields are exclusive |
| [ADR 0008](../adr/0008-an-exposure-may-list-several-routes.md) | An Exposure may list several routes, HTTPS and TCP, each behind its own Service: one object per route, a TCP port claimed as a hostname is, the records written once, a check per route |
| [ADR 0009](../adr/0009-the-web-interface-reads-alone-with-no-way-in-of-its-own.md) | A web interface that reads the store and the events of the controller and writes nothing, on with a section of the configuration, with no way in of its own; the pages carried in the binary on a listener and under a path of the site's choosing; a budget of memory |
