# HOMIE

**Home Orchestration, Management and Integration Engine**

*Your infrastructure. Your rules. Your homie.*

Publish Kubernetes services, manage DNS records, and keep your infrastructure in sync — with a single lightweight operator written in Rust.

HOMIE is designed for homelabs, edge clusters, self-hosted platforms, and resource-constrained Kubernetes environments where every megabyte matters.

## Why HOMIE?

Publishing a service often involves more than creating an ingress route. DNS records need to be updated, internal and external access must be separated, certificates must work, and configuration must remain consistent across multiple infrastructure systems.

A conventional solution may involve multiple Kubernetes controllers, DNS providers, custom webhooks, and additional automation.

HOMIE brings these responsibilities together in a single declarative resource: `Exposure`.

- One binary.
- One pod.
- No external database.
- No additional orchestration framework.
- No unnecessary runtime dependencies.

HOMIE works with your existing infrastructure rather than replacing it.

## Small footprint. Real numbers.

HOMIE was built from the ground up with resource efficiency in mind.

The following results were measured on a real single-node k3s cluster with four CPU cores:

| Managed Exposures | Memory (RSS) | Idle CPU |
|---:|---:|---:|
| 1 | 9.1 MiB | 0.1m |
| 10 | 9.5 MiB | 0.2m |
| 100 | 12.3 MiB | 2.8m |

With 100 managed Exposures:

- Peak process memory: 14.5 MiB RSS.
- Peak cgroup memory: 7.9 MiB.
- Reconciliation duration: under 50 ms across 550 observed reconciliations.

Unlike multi-controller approaches built around tools such as KRO, ExternalDNS with custom webhooks, or Crossplane, HOMIE combines service publication and infrastructure synchronization into a single process.

## How it works

Create an `Exposure` and let HOMIE handle the infrastructure.

```yaml
apiVersion: homie.twistedminds.ru/v1alpha1
kind: Exposure
metadata:
  name: git
  namespace: git
spec:
  serviceRef:
    name: forgejo
    port: 3000
  internal:
    enabled: true
    hostnames:
      - git.home.example.com
  external:
    enabled: false
```

HOMIE automatically creates the internal Traefik route, synchronizes DNS records across configured providers, detects configuration drift, and reports publication status.

When active readiness checks are enabled, HOMIE also verifies that the service actually responds over HTTPS — or accepts the connection, for a route over TCP.

Your application does not need to know which DNS server, router, ingress implementation, or network address your infrastructure uses.

## One name, several protocols

A service often speaks more than HTTPS. An `Exposure` may list several routes, each behind its own Service, under one name:

```yaml
apiVersion: homie.twistedminds.ru/v1alpha1
kind: Exposure
metadata:
  name: git
  namespace: git
spec:
  routes:
    - name: web
      protocol: HTTPS
      port: 443
      serviceRef:
        name: forgejo
        port: 3000
    - name: ssh
      protocol: TCP
      port: 22
      serviceRef:
        name: forgejo-ssh
        port: 22
  internal:
    enabled: true
    hostnames:
      - git.home.example.com
  external:
    enabled: false
```

HOMIE creates one Traefik route per protocol: an `IngressRoute` for HTTPS and an `IngressRouteTCP` for TCP, each on the entry point the site names for its port (`routes.tcp` of the configuration). The DNS record is written once. Every route has its own readiness check and its own line in `status.routes`; a route that fails leaves the others published.

## Not everything runs in Kubernetes

Your hypervisor, NAS, router, or Home Assistant instance may live outside the cluster. HOMIE can manage their DNS records too, without introducing a proxy or creating artificial Kubernetes Services.

```yaml
apiVersion: homie.twistedminds.ru/v1alpha1
kind: Exposure
metadata:
  name: proxmox
  namespace: infra
spec:
  address: 192.0.2.10
  internal:
    enabled: true
    hostnames:
      - host-01.home.example.com
```

## Infrastructure integrations

| Integration | Capability |
|---|---|
| Traefik | Declarative routing over HTTPS and TCP |
| CoreDNS | Secure dynamic DNS updates via RFC 2136 and TSIG |
| MikroTik | DNS synchronization via HTTPS REST API |
| Flux CD | GitOps-native deployment and configuration |
| Prometheus | Metrics and operational visibility |

The provider architecture is designed to accommodate additional infrastructure systems without changing application manifests.

## Requirements

- Kubernetes 1.33 or newer. HOMIE is tested on k3s 1.37; the Kubernetes client it is built on is tested against 1.33 and newer.
- Traefik 3 with its `traefik.io` CRDs; an entry point of its own for every port published over TCP.
- For the DNS records: CoreDNS with RFC 2136 updates and TSIG, a MikroTik router with its REST API over HTTPS, or both.

## Safe by design

HOMIE manages only resources it owns, detects naming conflicts, preserves foreign DNS records, and continuously reconciles desired and actual state.

A failed provider does not undo another provider's work.

Internal and external routes are explicitly separated. Public publication is currently unavailable and rejected until a public DNS provider is implemented.

HOMIE is not an ingress controller, DNS server, firewall, or general-purpose infrastructure orchestration framework.

It is the lightweight integration layer that makes them work together.
