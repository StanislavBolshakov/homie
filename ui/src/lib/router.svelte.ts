// The places of the pages. The binary answers one page under its path, so
// the place is kept in the hash.

export type Place =
  | { page: 'exposures' }
  | { page: 'exposure'; namespace: string; name: string }
  | { page: 'events' }
  | { page: 'config' };

export const route = $state<{ hash: string }>({ hash: location.hash });

export function place(): Place {
  const parts = route.hash.replace(/^#\/?/, '').split('/').filter(Boolean);
  if (parts[0] === 'exposures' && parts[1] && parts[2]) {
    return { page: 'exposure', namespace: parts[1], name: parts[2] };
  }
  if (parts[0] === 'events') return { page: 'events' };
  if (parts[0] === 'config') return { page: 'config' };
  return { page: 'exposures' };
}

export function go(path: string) {
  location.hash = path;
}

addEventListener('hashchange', () => {
  route.hash = location.hash;
  scrollTo(0, 0);
});
