// The places of the pages. The binary answers one page under its path, so
// the place is kept in the hash: the view of the registry, with the Exposure
// chosen in it or not, `#/events` and `#/config`.

import type { View } from './model';

const VIEWS: readonly View[] = ['all', 'web', 'tcp', 'dns'];

export type Place =
  | { page: 'publications'; view: View; namespace?: string; name?: string }
  | { page: 'events' }
  | { page: 'config' };

const route = $state<{ hash: string }>({ hash: location.hash });

export function place(): Place {
  const parts = route.hash.replace(/^#\/?/, '').split('/').filter(Boolean);
  if (parts.length === 1 && parts[0] === 'events') return { page: 'events' };
  if (parts.length === 1 && parts[0] === 'config') return { page: 'config' };
  const view = VIEWS.find((view) => view === parts[0]) ?? 'all';
  // `#/` is the view Exposures with nothing chosen, so a name under it is an Exposure.
  const chosen = view === 'all' && parts[0] !== 'all' ? parts : parts.slice(1);
  if (chosen[0] && chosen[1]) {
    return { page: 'publications', view, namespace: chosen[0], name: chosen[1] };
  }
  return { page: 'publications', view };
}

// The path of the place: `#/` is the view Exposures; a view with an Exposure
// chosen in it is named.
export function pathOf(view: View, namespace?: string, name?: string): string {
  if (!namespace || !name) return view === 'all' ? '/' : `/${view}`;
  return `/${view}/${namespace}/${name}`;
}

export function go(path: string) {
  location.hash = path;
}

let before = place();
addEventListener('hashchange', () => {
  route.hash = location.hash;
  const now = place();
  // Another page, or another view of the registry: the top of it.
  const turned = now.page !== before.page || (now.page === 'publications' && before.page === 'publications' && now.view !== before.view);
  if (turned) scrollTo(0, 0);
  before = now;
});
