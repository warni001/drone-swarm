import type { StreamState } from '../sim/arbitrator';
import type { FaultName } from '../sim/fault';
import { TL_DEGRADED, TL_PIN_EQUIV, TL_PIN_HARD, TL_RESYNC, TL_TRACKING } from '../sim/sim';

export const TL_COLORS: Record<number, string> = {
  [TL_TRACKING]: '#34d399',
  [TL_DEGRADED]: '#fbbf24',
  [TL_PIN_HARD]: '#f87171',
  [TL_PIN_EQUIV]: '#e879f9',
  [TL_RESYNC]: '#38bdf8',
};

export const TL_NAMES: Record<number, string> = {
  [TL_TRACKING]: 'TRACKING',
  [TL_DEGRADED]: 'DEGRADED',
  [TL_PIN_HARD]: 'PINNED · hard down',
  [TL_PIN_EQUIV]: 'PINNED · equivocation',
  [TL_RESYNC]: 'RESYNC',
};

export const FAULT_COLORS: Record<FaultName, string> = {
  blackhole: '#ef4444',
  equivocate: '#d946ef',
  corrupt: '#f97316',
  throttle: '#eab308',
  drop: '#fb923c',
  delay: '#60a5fa',
  reorder: '#a78bfa',
  dup: '#2dd4bf',
};

export const FAULT_HELP: Record<FaultName, string> = {
  blackhole: 'link down — every frame vanishes, heartbeats too',
  drop: 'random frame loss',
  delay: 'fixed delay plus jitter',
  reorder: 'random extra delay swaps frame order',
  dup: 'duplicate frames',
  throttle: 'bearer capped to N frames per tick, queue overflows',
  corrupt: 'bit flips → invalid tag → silent drop',
  equivocate: 'compromised origin forges a same-seq twin with a valid tag',
};

export const STATE_BADGE: Record<StreamState, string> = {
  TRACKING: 'bg-emerald-500/15 text-emerald-300 ring-emerald-400/40',
  DEGRADED: 'bg-amber-500/15 text-amber-300 ring-amber-400/40',
  PINNED: 'bg-red-500/15 text-red-300 ring-red-400/50',
  RESYNC: 'bg-sky-500/15 text-sky-300 ring-sky-400/40',
};

export const BEARER_COLORS = ['#22d3ee', '#a78bfa', '#f472b6'];
