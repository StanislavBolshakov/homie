// What the API of the binary answers, and what the pages make of it.

export type State = 'ready' | 'degraded' | 'pending' | 'disabled';
export type Scope = 'internal' | 'external';

export interface Condition {
  type: string;
  status: string;
  reason: string;
  message: string;
  since: string;
}

export type Target = { service: string; port: number } | { addresses: string[] } | { routes: number };

// Where the names lead, as one line.
export function targetText(target: Target): string {
  if ('service' in target) return `${target.service}:${target.port}`;
  if ('addresses' in target) return target.addresses.join(', ');
  return `${target.routes} ${target.routes === 1 ? 'route' : 'routes'}`;
}

// Two lines of one Exposure never share it: a route of the spec by its name, the routes of a Service by their port and publication.
export function routeKey(r: Route): string {
  return `${r.name}|${r.protocol}|${r.port}|${r.scopes.join(',')}`;
}

export interface Route {
  name: string;
  protocol: 'HTTPS' | 'TCP';
  port: number;
  service: string;
  servicePort: number;
  hostnames: string[];
  scopes: Scope[];
  state: State;
  reason: string;
  message: string;
  since: string;
}

export interface DnsRecord {
  provider: string;
  name: string;
  type: 'A' | 'AAAA';
  ttl: number;
}

export interface Exposure {
  namespace: string;
  name: string;
  generation: number;
  observed: number;
  created: string;
  target: Target;
  spec: unknown;
  routes: Route[];
  conditions: Condition[];
  records: DnsRecord[];
}

export interface Event {
  id: number;
  at: string;
  type: 'Normal' | 'Warning';
  reason: string;
  message: string;
  object: string;
}

export interface StateAnswer {
  settings: boolean;
  exposures: Exposure[];
}

export interface EventsAnswer {
  events: Event[];
}

export interface ConfigAnswer {
  config: [string, string][];
}

export function stateOf(e: Exposure): State {
  const byType = (type: string) => e.conditions.find((c) => c.type === type);
  if (byType('Degraded')?.status === 'True') return 'degraded';
  const ready = byType('Ready');
  if (ready?.status === 'True') return 'ready';
  if (ready && ['Disabled', 'NotConfigured'].includes(ready.reason)) return 'disabled';
  return 'pending';
}

export const stateLabel: Record<State, string> = {
  ready: 'Ready',
  degraded: 'Degraded',
  pending: 'Not ready',
  disabled: 'Off',
};

export function ago(iso: string): string {
  if (!iso) return '—';
  const seconds = Math.max(0, (Date.now() - Date.parse(iso)) / 1000);
  if (seconds < 60) return `${Math.floor(seconds)} s ago`;
  if (seconds < 3600) return `${Math.floor(seconds / 60)} min ago`;
  if (seconds < 86400) return `${Math.floor(seconds / 3600)} h ago`;
  const days = Math.floor(seconds / 86400);
  if (days < 60) return `${days} d ago`;
  if (days < 365) return `${Math.floor(days / 30)} mo ago`;
  return `${Math.floor(days / 365)} y ago`;
}

export function clock(iso: string): string {
  return iso.slice(11, 19);
}
