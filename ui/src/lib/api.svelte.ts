// What the pages read: the API of the binary, under the folder the pages are
// served from. The state is asked for every 2 s while the page is seen, the
// events while a page that shows them is there, and the configuration once
// when its page opens. Nothing is asked for while the page is hidden, and
// what is shown is asked for as soon as it is seen again. A 304 keeps what
// is there, and a failure keeps it too and says so, for each of the three.

import type { ConfigAnswer, EventsAnswer, Exposure, Event, StateAnswer } from './model';

const SEEN = 2_000;

export const store = $state({
  settings: false,
  exposures: [] as Exposure[],
  events: [] as Event[],
  config: [] as [string, string][],
  // The first answer of the state came.
  loaded: false,
  // The last ask of the state failed: what is shown is from the one before.
  failing: false,
  // When the last good ask of the state ended.
  updated: 0,
  // The last ask of the events failed, and when the last good one ended.
  eventsFailing: false,
  eventsUpdated: 0,
  // The last ask of the configuration failed.
  configFailing: false,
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

const seen = () => document.visibilityState === 'visible';

// A stream asked for every 2 s while a page shows it and the page is seen.
// One ask at a time, and one timer: a page that comes or goes, or a page
// hidden and seen again, starts no second round of asks.
function stream(name: 'state' | 'events', after?: (good: boolean) => void) {
  // The pages that show the stream.
  let showing = 0;
  // An ask is in flight.
  let asking = false;
  let timer: ReturnType<typeof setTimeout> | undefined;

  function askNow() {
    clearTimeout(timer);
    timer = undefined;
    if (showing > 0 && seen() && !asking) void round();
  }
  async function round() {
    asking = true;
    const good = await ask(name);
    asking = false;
    after?.(good);
    if (showing > 0 && seen()) timer = setTimeout(round, SEEN);
  }
  return {
    show() {
      if (showing++ === 0) askNow();
    },
    hide() {
      if (--showing === 0) askNow();
    },
    askNow,
  };
}

const state = stream('state', (good) => {
  store.failing = !good;
  if (good) {
    store.loaded = true;
    store.updated = Date.now();
  }
});
const events = stream('events', (good) => {
  store.eventsFailing = !good;
  if (good) store.eventsUpdated = Date.now();
});
state.show();

// Hidden, nothing is asked for; seen again, what is shown is asked for at once.
document.addEventListener('visibilitychange', () => {
  state.askNow();
  events.askNow();
});

// The events, for as long as what calls this is shown. What it returns ends that.
export function useEvents(): () => void {
  events.show();
  return () => events.hide();
}

// The configuration, once per call: the tag it holds makes an unchanged answer a 304.
let reading = false;
export async function readConfig(): Promise<void> {
  if (reading) return;
  reading = true;
  store.configFailing = !(await ask('config'));
  reading = false;
}
