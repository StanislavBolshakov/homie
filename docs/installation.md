# Installation and configuration

What HOMIE needs, how it is installed, what every key of its configuration
means, and the example with Flux. The design is in [design](design/README.md).

## Before you install

- **Kubernetes 1.33 or newer.** The Kubernetes client HOMIE is built on
  is tested against 1.33 and newer, and HOMIE itself was tested on k3s
  1.37 alone. The CRD carries CEL validation rules, on by default since
  Kubernetes 1.25.
- **Traefik** with its `traefik.io` CRDs and two entry points, one per
  publication. A route over TCP needs an entry point of its own for its
  port: Traefik declares it, `routes.tcp` lists it, and HOMIE declares
  nothing.
- **A certificate HOMIE can verify** on the internal entry point, for the
  active check. A site without one can turn `readiness.insecureTLS` on, with
  what that costs ([06, section 5](design/06-readiness.md)). The check
  offers the post-quantum group of key exchange first, `X25519MLKEM768`, so
  an entry point limited to it is served too.
- **A DNS server or a router**, for the names: CoreDNS 1.15.0 or later with
  the plugins `tsig` and `dynupdate`, and a MikroTik router with HTTPS and a
  dedicated user
  ([03](design/03-providers.md),
  [05, section 5](design/05-security.md)). A provider whose section is
  absent is off: no traffic, and its condition says `ProviderOff`, which
  counts for neither `Ready` nor `Degraded`
  ([ADR 0002](adr/0002-disabled-providers-do-not-degrade.md)). The
  internal names need one DNS provider at least: without one the part is an
  error, `NotConfigured`.
- **Nothing for an external publication.** The binary has no public DNS
  provider: `external.enabled: true` is an error, published as nothing, and
  says `ExternalUnavailable`.

## Quick start

```sh
kubectl apply -f deploy/manifests/crd.json
kubectl apply -k deploy/manifests                        # the CRD, the namespace, RBAC, the deployment
kubectl apply -f deploy/examples/configmap.example.yaml  # edit first: it is the example
kubectl apply -f deploy/examples/exposure.yaml
kubectl get exposure
```

The configuration is a ConfigMap named `homie` with the key `config.yaml`.
Secrets are files, mounted where the configuration names them. What a value
means is below; every key is in the example. A configuration that names a
file that is not there, or that contradicts itself, stops the process with a
message that says what is wrong.

## Configuration

A YAML file, path given by `--config`. Unknown keys are an error. Durations
are whole seconds.

### General

| Key | Default | Meaning |
|---|---|---|
| `clusterId` | required | The first part of the owner identity, in every marker. One value per cluster. No `/`, at most 63 characters |
| `internalVip` | required | The target of the internal records of an Exposure that names a Service or several routes, and the address the active check connects to. A unicast address: `0.0.0.0`, a multicast address and the broadcast address are refused at the start |
| `driftIntervalSeconds` | `600` | Every Exposure is reconciled again after this: what changed in CoreDNS or on the router is put right, and counted in `homie_drift_detections_total`. A route is watched, and what changed there is put right at once |
| `concurrency` | `4` | How many Exposures reconcile at once |

### `routes`

| Key | Default | Meaning |
|---|---|---|
| `renderer` | `traefik` | The only renderer |
| `entryPoints.internal`, `entryPoints.external` | required | The entry points of Traefik, one per publication. They must differ |
| `tls.internal`, `tls.external` | absent: plain HTTP | One key: `secretName` (a Secret of the namespace), `resolver` (a certificate resolver of Traefik) or `default: true` |
| `tcp.internal`, `tcp.external` | `[]` | The ports the publications serve over TCP, for the routes of `spec.routes` with `protocol: TCP`: a list of `{ port, entryPoint }`. A TCP entry point listens on one port, so a port and an entry point are each listed once per publication, and neither of them is one of the two above. The port of `readiness` is no TCP port: the HTTPS entry points have it |

A route over TCP passes through as it is: no TLS is terminated, nothing is
rewritten. The site filters who reaches the port; HOMIE writes no firewall.

### `dns`

| Key | Default | Meaning |
|---|---|---|
| `ttlSeconds` | `300` | Time to live of the records, in every DNS provider |

### `coredns`

Absent: the provider is off.

| Key | Default | Meaning |
|---|---|---|
| `server` | required | Where CoreDNS listens, over TCP: the address and the port of its server block |
| `zones` | required | The zones HOMIE may write, each a `dynupdate` zone. The longest match decides. A name in none of them is not written there: `NotApplicable` while another DNS provider delivers it, `ZoneNotManaged` when none does |
| `tsig.keyName` | required | The name of the key, as the `tsig` plugin of CoreDNS knows it |
| `tsig.secretFile` | required | A file with the secret, base64, as CoreDNS reads it |
| `timeoutSeconds` | `10` | A bound on every exchange |

The server side:

```
home.example.com:1053 {
    bind 192.0.2.53
    errors
    tsig {
        secret homie-key.example.com. <base64>
        require_opcode UPDATE
    }
    dynupdate {
        file /etc/coredns/zones/db.home.example.com
        database /var/lib/coredns/home.example.com.db
        allow homie-key.example.com. * A AAAA TXT
    }
}
```

Without `database` the records live in memory: a restart of CoreDNS loses
them, until the next drift check puts them back.

### `mikrotik`

Absent: the provider is off.

| Key | Default | Meaning |
|---|---|---|
| `url` | required | `https://` and the host of the router, with a port if it is not 443, and nothing else: no path, no query, no user. The scheme is read in any case; the host is a name, an IPv4 address or an IPv6 address in brackets; the port is a number from 1 to 65535. There is no option to skip the verification of its certificate |
| `usernameFile`, `passwordFile` | required | Files with the credentials of a dedicated user |
| `caFile` | the system roots | A CA to trust for the router, on top of the system roots |
| `timeoutSeconds` | `15` | A bound on every request |

**Read what a credential for this provider allows**
([05, section 5](design/05-security.md)). RouterOS has no rights per
menu, and writing a DNS record needs the `write` policy. The dedicated user,
its group, its `address` and the firewall of the router are what bounds it.

### `readiness`

The active check. Absent: no check, no task, no traffic, and a route
condition reflects the object alone.

| Key | Default | Meaning |
|---|---|---|
| `resolver` | required | The DNS server the clients use: the check asks it for the hostname. An IPv6 address is quoted, to YAML an unquoted `[…]` is a list |
| `port` | `443` | The port of the entry points. An HTTPS route of `spec.routes` has to be on it |
| `caFiles` | `[]` | More CAs to trust, on top of the system store |
| `insecureTLS` | `false` | On: the certificate of the entry point is not verified. This check only |
| `timeouts` | `dns` 5, `tcp` 5, `tls` 10, `http` 10, `endpoints` 5 | A bound per stage; `endpoints` bounds the read of the endpoints of a TCP route |
| `schedule` | `interval` 300, `minInterval` 30, `backoff` 5, `maxBackoff` 120 | `interval` between two checks of a route that answers; `backoff`, up to `maxBackoff`, for one that does not; never sooner than `minInterval` |

Stages, reasons and limits: [06](design/06-readiness.md). The check
reports; it does not hold the DNS records back.

### `log`

| Key | Default | Meaning |
|---|---|---|
| `level` | `info` | `error`, `warn`, `info`, `debug`, `trace` |
| `format` | `text` | `text`, or `json`: one object per line |

A line is the level, the message and the fields of what happened, among
them the namespace and name of the Exposure it concerns. A credential is
never logged.

### `ui`

The web interface. Absent: off, and nothing of it runs.

| Key | Default | Meaning |
|---|---|---|
| `port` | `8081` | The port of the listener: plain HTTP, on every address of the pod |
| `path` | `/` | The folder the pages are served from, ending with a slash |
| `settings` | `false` | On: the page of the configuration is served too, every key as the process read it, a secret as its file and `set` |

The interface shows every Exposure with its routes, its conditions and its
records, and the last 200 events. It writes nothing, and whoever reaches
the port reads everything: the site decides who does. How it is reached:
[Operation](operations.md). What it serves:
[08](design/08-web-interface.md).

### The rules of the start

The configuration is read once, at the start, and is not reloaded: a change
is a new pod. The controller refuses to start when the configuration is
contradictory: equal entry points, a TLS part with none or several keys, a
TCP port of `routes.tcp` that is 0, a TCP port or a TCP entry point listed
twice, a TCP entry point that is an HTTPS entry point, a TCP port that is
the port of the HTTPS entry points, a `clusterId` that is empty, holds `/`
or is longer than 63 characters, a zero drift interval, a `concurrency` of
0, a `dns.ttlSeconds` of 0, a port of the check, of its resolver or of the
CoreDNS server that is 0, a timeout of 0, `caFiles` together with
`insecureTLS`, a schedule of the check that spins or stalls, a
`mikrotik.url` that carries a user, and a `mikrotik.url` that is not the
origin of an `https://` address. A zone that is a suffix of another zone is
refused at the start as well, and so are a `ui.port` that is 0 or the port
of the endpoints, and a `ui.path` that is not `/` or a folder that ends
with a slash.

## GitOps with Flux

Flux owns the CRD, the deployment, RBAC, the configuration, the secrets and
the `Exposure` objects; HOMIE owns what it derives from them. The example is
three files, with the values of a site left to fill in:
[deploy/examples/flux](../deploy/examples/flux).

- [`gitrepository.yaml`](../deploy/examples/flux/gitrepository.yaml): this repository,
  at a release.
- [`homie.yaml`](../deploy/examples/flux/homie.yaml): what Flux applies of it,
  `deploy/manifests/`, with the image pinned by digest and the secrets mounted.
- [`site.yaml`](../deploy/examples/flux/site.yaml): in the repository of the site: its
  configuration, its secrets, then its Exposures.

