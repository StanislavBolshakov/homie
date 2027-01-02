// The rows of the configuration as the page shows them: by what they
// configure, with the providers each group has and whether they are on.

import type { ConfigAnswer } from './model';

type Rows = ConfigAnswer['config'];

export interface Category {
  name: string;
  rows: [string, string][];
  // The providers of the group: on, off, or not spoken of in the answer.
  providers: { name: string; on: boolean | undefined; detail: string }[];
}

const CONTROLLER = ['clusterId', 'driftIntervalSeconds', 'concurrency'];

// What a row of a key configures.
function category(key: string): string {
  if (CONTROLLER.includes(key) || key.startsWith('log.')) return 'Controller';
  if (key === 'internalVip' || key.startsWith('routes.')) return 'Ingress';
  if (key.startsWith('coredns.') || key.startsWith('mikrotik.') || key.startsWith('dns.')) return 'DNS providers';
  if (key.startsWith('readiness.')) return 'Readiness';
  if (key.startsWith('ui.')) return 'UI';
  return 'Other';
}

const NAMES = ['Controller', 'Ingress', 'DNS providers', 'Readiness', 'UI', 'Other'];

// The value of a key of the rows.
export function value(rows: Rows, key: string): string | undefined {
  return rows.find(([k]) => k === key)?.[1];
}

// Whether a key says true.
function on(rows: Rows, key: string): boolean | undefined {
  const found = value(rows, key);
  return found === undefined ? undefined : found === 'true';
}

// The providers of a group, and whether they are on: a row of the answer
// says so; no row, and nothing is said.
export function providers(name: string, rows: Rows): Category['providers'] {
  switch (name) {
    case 'DNS providers':
      return [
        { name: 'CoreDNS', on: value(rows, 'coredns.server') !== undefined, detail: value(rows, 'coredns.zones') ?? '' },
        { name: 'MikroTik', on: value(rows, 'mikrotik.url') !== undefined, detail: value(rows, 'mikrotik.url') ?? '' },
      ];
    case 'Readiness':
      return [{ name: 'Active check', on: value(rows, 'readiness.resolver') !== undefined, detail: '' }];
    case 'UI':
      return [{ name: 'Settings page', on: on(rows, 'ui.settings'), detail: '' }];
    default:
      return [];
  }
}

// The rows by what they configure, in the order of the page; a group with
// no row is not there.
export function grouped(rows: Rows): Category[] {
  return NAMES.map((name) => ({ name, rows: rows.filter(([key]) => category(key) === name), providers: providers(name, rows) })).filter(
    (group) => group.rows.length > 0,
  );
}

// A value as it reads best: seconds as a span, true and false as on and off.
export function read(value: string): string {
  if (value === 'true') return 'on';
  if (value === 'false') return 'off';
  const seconds = Number(value);
  if (value && Number.isFinite(seconds) && seconds >= 60 && seconds % 60 === 0) return `${seconds / 60} min`;
  return value;
}
