// The icons of a state, and of what an Exposure publishes.

import type { Component } from 'svelte';
import type { LucideProps } from '@lucide/svelte';
import Ban from '@lucide/svelte/icons/ban';
import CircleCheck from '@lucide/svelte/icons/circle-check';
import CircleOff from '@lucide/svelte/icons/circle-off';
import CircleX from '@lucide/svelte/icons/circle-x';
import Database from '@lucide/svelte/icons/database';
import Globe from '@lucide/svelte/icons/globe';
import Hourglass from '@lucide/svelte/icons/hourglass';
import Info from '@lucide/svelte/icons/info';
import Plug from '@lucide/svelte/icons/plug';
import type { State } from './model';

type Icon = Component<LucideProps>;

export const stateIcon: Record<State, Icon> = {
  ready: CircleCheck,
  degraded: CircleX,
  pending: Hourglass,
  disabled: Ban,
  unknown: Info,
};

export const kindIcon: Record<'https' | 'tcp' | 'addresses' | 'none', Icon> = {
  https: Globe,
  tcp: Plug,
  addresses: Database,
  none: CircleOff,
};
