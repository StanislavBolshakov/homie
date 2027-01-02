// What the API of the binary answers, and what the pages make of it. The
// state of an Exposure, of a route and of a condition is the binary's: the
// pages filter, sort and show.

// `unknown`: nothing is said of it yet.
export type State = 'ready' | 'degraded' | 'pending' | 'disabled' | 'unknown';
export type Scope = 'internal' | 'external';

// A view of the registry: every Exposure, or the HTTPS routes, the TCP routes, the DNS records.
export type View = 'all' | 'web' | 'tcp' | 'dns';

export interface Condition {
  type: string;
  status: string;
  reason: string;
  message: string;
  since: string;
  state: State;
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
  // One per scope, in the order of `scopes`; none when no entry point serves the port.
  entryPoints: string[];
  state: State;
  reason: string;
  message: string;
  since: string;
}

export interface DnsRecord {
  provider: string;
  name: string;
  type: 'A' | 'AAAA';
  // The addresses the name leads to, of the family of the record.
  value: string;
  ttl: number;
  // The state of the condition of the provider.
  state: State;
  reason: string;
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
  state: State;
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

export const stateLabel: Record<State, string> = {
  ready: 'Ready',
  degraded: 'Degraded',
  pending: 'Pending',
  disabled: 'Off',
  unknown: 'Unknown',
};

// The color of a dot and of a text that mark a state.
export const stateDot: Record<State, string> = {
  ready: 'bg-ready',
  degraded: 'bg-degraded',
  pending: 'bg-pending',
  disabled: 'bg-off',
  unknown: 'bg-faint',
};
export const stateText: Record<State, string> = {
  ready: 'text-ready',
  degraded: 'text-degraded',
  pending: 'text-pending',
  disabled: 'text-faint',
  unknown: 'text-faint',
};

// How long ago an instant was, as one line; `now` is the clock it is read on.
export function ago(iso: string, now: number = Date.now()): string {
  if (!iso) return '—';
  const seconds = Math.max(0, (now - Date.parse(iso)) / 1000);
  if (seconds < 60) return `${Math.floor(seconds)} s ago`;
  if (seconds < 3600) return `${Math.floor(seconds / 60)} min ago`;
  if (seconds < 86400) return `${Math.floor(seconds / 3600)} h ago`;
  const days = Math.floor(seconds / 86400);
  if (days < 60) return `${days} d ago`;
  if (days < 365) return `${Math.floor(days / 30)} mo ago`;
  return `${Math.floor(days / 365)} y ago`;
}

// When an instant was, as it is read on a clock: the time of day, with the
// day in front when it is not today.
export function moment(iso: string, now: number = Date.now()): string {
  const at = new Date(iso);
  const today = new Date(now);
  const time = at.toLocaleTimeString([], { hour12: false });
  return at.toDateString() === today.toDateString() ? time : `${at.toLocaleDateString()} ${time}`;
}
