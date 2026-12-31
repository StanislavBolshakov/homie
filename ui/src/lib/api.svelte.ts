// What the pages read: the API of the binary, under the folder the pages are
// served from. It is asked every 2 s while the page is seen and every 10 s
// while it is hidden. A 304 keeps what is there, and a failure keeps it too
// and says so.

import type { ConfigAnswer, EventsAnswer, Exposure, Event, StateAnswer } from './model';

const SEEN = 2_000;
const HIDDEN = 10_000;

export const store = $state({
  settings: false,
  exposures: [] as Exposure[],
  events: [] as Event[],
  config: [] as [string, string][],
  // The first answer came.
  loaded: false,
  // The last round failed: what is shown is from the round before.
  failing: false,
  // When the last good round ended.
  updated: 0,
});

const base = new URL('./api/v1/', document.baseURI);
const etags: Record<string, string> = {};

const take: Record<string, (json: unknown) => void> = {
  state(json) {
    const answer = json as StateAnswer;
    store.settings = answer.settings;
    store.exposures = answer.exposures;
  },
  events(json) {
    store.events = (json as EventsAnswer).events;
  },
  config(json) {
    store.config = (json as ConfigAnswer).config;
  },
};

// Whether the answer is good: a change, or a 304 that keeps what is there.
async function ask(name: string): Promise<boolean> {
  try {
    const response = await fetch(new URL(name, base), {
      cache: 'no-store',
      headers: etags[name] ? { 'If-None-Match': etags[name] } : {},
    });
    if (response.status === 304) return true;
    if (!response.ok) return false;
    etags[name] = response.headers.get('ETag') ?? '';
    take[name]?.(await response.json());
    return true;
  } catch {
    return false;
  }
}

async function round(): Promise<void> {
  const good = (await ask('state')) && (await ask('events')) && (!store.settings || (await ask('config')));
  store.failing = !good;
  if (good) {
    store.loaded = true;
    store.updated = Date.now();
  }
}

let timer: ReturnType<typeof setTimeout> | undefined;

async function loop(): Promise<void> {
  await round();
  timer = setTimeout(loop, document.visibilityState === 'visible' ? SEEN : HIDDEN);
}

document.addEventListener('visibilitychange', () => {
  if (document.visibilityState !== 'visible' || timer === undefined) return;
  clearTimeout(timer);
  void loop();
});

void loop();
