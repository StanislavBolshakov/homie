// What the registry lists, in each of its views, out of the Exposures the
// binary answers: the lines, their order, what the search finds, the health
// of the whole and the line of what is wrong.

import {
  routeKey,
  type DnsRecord,
  type Exposure,
  type Route,
  type Scope,
  type State,
  type View,
} from './model';

// One line of the registry: of one Exposure, and the hostname, the route or
// the record it shows.
export interface Row {
  key: string;
  exposure: Exposure;
  // The hostname of a line of the view Web.
  hostname?: string;
  // The route of a line of the views Web and TCP.
  route?: Route;
  // The record of a line of the view DNS.
  record?: DnsRecord;
}

// The problematic first: degraded, then not ready yet, then what nothing is
// said of yet; then the ready, then the off.
const RANK: Record<State, number> = {
  degraded: 0,
  pending: 1,
  unknown: 2,
  ready: 3,
  disabled: 4,
};

// The Exposures, the problematic first, then by namespace and by name.
export function ordered(exposures: Exposure[]): Exposure[] {
  return [...exposures].sort(
    (a, b) =>
      RANK[a.state] - RANK[b.state] ||
      a.namespace.localeCompare(b.namespace) ||
      a.name.localeCompare(b.name),
  );
}

// The state a line shows: of its record, of its route, or of its Exposure.
export function stateOf(row: Row): State {
  return row.record?.state ?? row.route?.state ?? row.exposure.state;
}

// Where a route leads: the Service behind it, and its port.
export function backend(route: Route): string {
  return `${route.service}:${route.servicePort}`;
}

// What an Exposure publishes: through HTTPS, through TCP alone, addresses
// alone, or nothing.
export function kind(exposure: Exposure): 'https' | 'tcp' | 'addresses' | 'none' {
  if ('addresses' in exposure.target) return 'addresses';
  if (!exposure.routes.length) return 'none';
  return exposure.routes.some((route) => route.protocol === 'HTTPS') ? 'https' : 'tcp';
}

// Every hostname of the HTTPS routes of an Exposure, once each.
export function hostnames(exposure: Exposure): string[] {
  return [...new Set(exposure.routes.flatMap((route) => (route.protocol === 'HTTPS' ? route.hostnames : [])))];
}

// The scopes of the routes of an Exposure, inside first.
export function scopesOf(exposure: Exposure): Scope[] {
  const made = new Set(exposure.routes.flatMap((route) => route.scopes));
  return (['internal', 'external'] as Scope[]).filter((scope) => made.has(scope));
}

// The names of the scopes the routes of the Exposures are made for, as one line.
export function scopes(exposures: Exposure[]): string {
  const made = new Set(exposures.flatMap(scopesOf));
  return (['internal', 'external'] as Scope[])
    .filter((scope) => made.has(scope))
    .map((scope) => (scope === 'internal' ? 'Internal' : 'External'))
    .join(' + ');
}

// Why a route, a record or an Exposure is not ready, in a line: the message
// given, or that of the first route, or of the first condition, in the state.
export function trouble(exposure: Exposure, state: State, message = ''): string {
  if (state === 'ready' || state === 'disabled') return '';
  if (message) return message;
  const route = exposure.routes.find((route) => route.state === state && route.message);
  if (route) return route.message;
  const condition = exposure.conditions.find((condition) => condition.state === state && condition.message);
  return condition?.message ?? '';
}

// Whether the search finds the Exposure by its name, its namespace or `fields`.
function found(exposure: Exposure, query: string, fields: string[]): boolean {
  return !query || [exposure.name, exposure.namespace, ...fields].join(' ').toLowerCase().includes(query);
}

// The lines of a view, out of the Exposures in the state `of` when it is
// given: those the search `query` finds.
export function rows(exposures: Exposure[], view: View, query: string, of?: State): Row[] {
  const search = query.trim().toLowerCase();
  const lines: Row[] = [];
  for (const exposure of ordered(exposures)) {
    if (of && exposure.state !== of) continue;
    const ofLine = (key: string) => `${exposure.namespace}/${exposure.name}|${key}`;
    if (view === 'all') {
      const addresses = 'addresses' in exposure.target ? exposure.target.addresses : [];
      const fields = [
        ...addresses,
        'DNS',
        ...exposure.routes.flatMap((route) => [
          route.name,
          ...route.hostnames,
          backend(route),
          route.protocol,
          String(route.port),
          ...route.entryPoints,
          ...route.scopes,
        ]),
      ];
      if (found(exposure, search, fields)) lines.push({ key: ofLine(''), exposure });
    } else if (view === 'web') {
      for (const route of exposure.routes) {
        for (const hostname of route.protocol === 'HTTPS' ? route.hostnames : []) {
          const fields = [hostname, route.name, backend(route), route.protocol, String(route.port), ...route.entryPoints, ...route.scopes];
          if (found(exposure, search, fields)) {
            lines.push({ key: ofLine(`${routeKey(route)}|${hostname}`), exposure, route, hostname });
          }
        }
      }
    } else if (view === 'tcp') {
      for (const route of exposure.routes) {
        if (route.protocol !== 'TCP') continue;
        const fields = [route.name, backend(route), route.protocol, String(route.port), ...route.entryPoints, ...route.scopes];
        if (found(exposure, search, fields)) lines.push({ key: ofLine(routeKey(route)), exposure, route });
      }
    } else {
      for (const record of exposure.records) {
        const fields = [record.name, record.provider, record.type, record.value, `TTL ${record.ttl}`];
        if (found(exposure, search, fields)) {
          lines.push({ key: ofLine(`${record.provider}|${record.name}|${record.type}`), exposure, record });
        }
      }
    }
  }
  return lines;
}

// What the registry counts its lines as, in a view.
export function counted(view: View, count: number): string {
  const what = view === 'all' ? 'exposures' : view === 'dns' ? 'records shown' : 'routes shown';
  return `${count} ${what}`;
}

// The health of the whole: how many Exposures are ready, how many are in
// each state, and a segment per Exposure, the problematic first, one in
// every so many past forty, so that every state keeps its share.
export function health(exposures: Exposure[]): { ready: number; total: number; segments: State[]; counts: Record<State, number> } {
  const counts: Record<State, number> = { ready: 0, degraded: 0, pending: 0, unknown: 0, disabled: 0 };
  for (const exposure of exposures) counts[exposure.state]++;
  const every = Math.max(1, Math.ceil(exposures.length / 40));
  return {
    ready: counts.ready,
    total: exposures.length,
    segments: ordered(exposures).filter((_, i) => i % every === 0).map((exposure) => exposure.state),
    counts,
  };
}

// The states of the legend, ready first.
export const STATES: State[] = ['ready', 'degraded', 'pending', 'unknown', 'disabled'];

// The records of an Exposure by name, then by type: every value the type
// leads to, with the providers that hold it and the TTL they were given.
export interface RecordValue {
  value: string;
  providers: { provider: string; state: State; reason: string }[];
}
export interface RecordType {
  type: DnsRecord['type'];
  ttl: number;
  values: RecordValue[];
}
export interface RecordGroup {
  name: string;
  types: RecordType[];
}

export function recordGroups(exposure: Exposure): RecordGroup[] {
  const groups: RecordGroup[] = [];
  for (const record of exposure.records) {
    let group = groups.find((group) => group.name === record.name);
    if (!group) groups.push((group = { name: record.name, types: [] }));
    let type = group.types.find((type) => type.type === record.type);
    if (!type) group.types.push((type = { type: record.type, ttl: record.ttl, values: [] }));
    let value = type.values.find((value) => value.value === record.value);
    if (!value) type.values.push((value = { value: record.value, providers: [] }));
    value.providers.push({ provider: record.provider, state: record.state, reason: record.reason });
  }
  return groups;
}

// Which link of the chain of a route is the one that fails, from the reason
// of its condition: the route itself, the Service behind it, or its delivery.
export function fault(reason: string): 'route' | 'backend' | 'readiness' {
  if (reason === 'ServiceNotFound' || reason === 'PortNotFound') return 'backend';
  if (reason.endsWith('Conflict')) return 'route';
  return 'readiness';
}
