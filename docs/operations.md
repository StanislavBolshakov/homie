# Operation

What HOMIE reports: the status of an `Exposure` and its events, the
endpoints of the pod and its metrics, and its web interface.

## Status and events

```sh
kubectl get exposure git -n git -o jsonpath='{.status.conditions}'
```

| Condition | `True` means |
|---|---|
| `InternalRouteReady`, `ExternalRouteReady` | The route is as desired, and answers over HTTPS. With `spec.routes`, every route does, each its own way, and `status.routes` says which and why |
| `CoreDNSReady`, `MikroTikReady` | Every internal hostname that is the provider's to write has its records there. `NotApplicable`: none of the names is under a zone of the provider, and it counts for nothing |
| `ExternalDNSReady` | The public records are in sync. No provider of them is in the binary: `NotConfigured` |
| `Ready` | Every part that counts is ready: one the spec asks for, whose provider is not off, and that has a name to write. Its reason is the reason of the first part that is not |
| `Degraded` | A part that counts is not ready because of a failure, a conflict, or a provider that is asked for and missing |

`status.published` lists the internal names that have their records in a DNS
provider that is on; `status.internal` and `status.external` are for
`kubectl get`. Every reason:
[02, section 3](design/02-api.md).

Events mark a change of state, and only that: `Published`, `Unpublished`,
and the warnings `HostnameConflict`, `PortConflict`, `ConflictingRecord`,
`ExternalUnavailable`, `ProviderFailed`
([02, section 4](design/02-api.md)).

```sh
kubectl get events --field-selector reason=ConflictingRecord -n git
```

A deletion that waits is a finalizer. The conditions and the events of the
Exposure name the part and the reason
([04, section 7](design/04-ownership.md)). A route of the name of a route of
the Exposure that is not this Exposure's does not hold the deletion: HOMIE
did not make it, or made it for another Exposure. It stays, and an
`ObjectNameConflict` warning says so.

## Endpoints and metrics

Plain HTTP on port 8080 of the pod, served by HOMIE itself. The pod has no
Service for it: through the API server, or a scrape annotation of the site.

| Path | Answer |
|---|---|
| `/livez` | `200`: the process serves |
| `/readyz` | `200` once the Exposures were listed; `503` before |
| `/metrics` | Prometheus |

| Metric | Kind | Labels |
|---|---|---|
| `homie_reconciliations_total` | counter | `result`: `ok`, `retry`, `error` |
| `homie_reconcile_duration_seconds` | histogram | |
| `homie_reconcile_errors_total` | counter | `reason` |
| `homie_provider_operations_total` | counter | `provider`, `operation`, `result` |
| `homie_provider_operation_duration_seconds` | histogram | `provider`, `operation` |
| `homie_managed_resources` | gauge | `kind`, `provider` |
| `homie_drift_detections_total` | counter | `provider` |

Labels come from fixed sets: no name, namespace or hostname is a label.

## Web interface

With a `ui` section in the configuration
([Installation](installation.md)), HOMIE serves the interface on `ui.port`
of the pod, under `ui.path`: every Exposure as its status tells it, with
its routes, its conditions and its records; the last 200 events; and with
`ui.settings`, the configuration as the process read it. Its pages are
Publications, Events and Configuration; the place is in the hash of the
address, so a line of the registry is a link
([08, section 2](design/08-web-interface.md)).

```sh
kubectl port-forward -n homie-system deploy/homie 8081:8081
```

Then open `http://127.0.0.1:8081/`. The interface writes nothing, and
whoever reaches the port reads everything: a site that reaches it from
elsewhere publishes the port through its own edge, which decides who may.
What every answer carries: [08](design/08-web-interface.md).

