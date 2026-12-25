// Fault injection: bearers + seeded fault schedule. Twin of ibrief/src/fault.rs.

import { Rng } from './rng';
import { FRAME_LEN, Frame, FrameType, KeyTable, satI16 } from './wire';

export type FaultKind =
  | { k: 'blackhole' }
  | { k: 'drop'; pct: number }
  | { k: 'delay'; ticks: number }
  | { k: 'reorder'; pct: number; window: number }
  | { k: 'dup'; pct: number }
  | { k: 'throttle'; rate: number }
  | { k: 'corrupt'; pct: number }
  | { k: 'equivocate'; pct: number };

export type FaultName = FaultKind['k'];

export const FAULT_NAMES: FaultName[] = ['blackhole', 'drop', 'delay', 'reorder', 'dup', 'throttle', 'corrupt', 'equivocate'];

export function faultLabel(f: FaultKind): string {
  switch (f.k) {
    case 'blackhole':
      return 'blackhole';
    case 'drop':
      return `drop(${f.pct}%)`;
    case 'delay':
      return `delay(${f.ticks}t)`;
    case 'reorder':
      return `reorder(${f.pct}%,w${f.window})`;
    case 'dup':
      return `dup(${f.pct}%)`;
    case 'throttle':
      return `throttle(${f.rate}/t)`;
    case 'corrupt':
      return `corrupt(${f.pct}%)`;
    case 'equivocate':
      return `equivocate(${f.pct}%)`;
  }
}

const GLYPH: Record<FaultName, string> = {
  blackhole: 'X',
  equivocate: 'e',
  corrupt: 'c',
  throttle: 't',
  drop: 'd',
  delay: 'D',
  reorder: 'r',
  dup: '2',
};
export const faultGlyph = (f: FaultKind): string => GLYPH[f.k];

const SEVERITY: Record<FaultName, number> = {
  blackhole: 0,
  equivocate: 1,
  corrupt: 2,
  throttle: 3,
  drop: 4,
  delay: 5,
  reorder: 6,
  dup: 7,
};
export const faultSeverity = (f: FaultKind): number => SEVERITY[f.k];

export interface Fault {
  start: number;
  end: number;
  bearer: number;
  kind: FaultKind;
}

export type Action =
  | { a: 'reboot'; invader: number }
  | { a: 'snapshot'; invader: number }
  | { a: 'resync'; invader: number };

export interface Schedule {
  faults: Fault[];
  actions: [number, Action][];
}

export const emptySchedule = (): Schedule => ({ faults: [], actions: [] });
export const faultActive = (f: Fault, t: number): boolean => f.start <= t && t < f.end;

export function parseSchedule(text: string): Schedule {
  const s = emptySchedule();
  text.split('\n').forEach((raw, ln) => {
    const line = raw.split('#')[0].trim();
    if (!line) return;
    const tok = line.split(/\s+/);
    const err = (m: string) => new Error(`line ${ln + 1}: ${m} ('${line}')`);
    const num = (i: number): number => {
      if (tok[i] === undefined) throw err('missing argument');
      if (!/^\d+$/.test(tok[i])) throw err('expected a number');
      return parseInt(tok[i], 10);
    };
    if (tok[0] === 'fault') {
      const m = /^(\d+)\.\.(\d+)$/.exec(tok[1] ?? '');
      if (!m) throw err('range must be START..END');
      const start = parseInt(m[1], 10);
      const end = parseInt(m[2], 10);
      const bearer = num(2);
      let kind: FaultKind;
      switch (tok[3]) {
        case 'blackhole':
          kind = { k: 'blackhole' };
          break;
        case 'drop':
          kind = { k: 'drop', pct: num(4) };
          break;
        case 'delay':
          kind = { k: 'delay', ticks: num(4) };
          break;
        case 'reorder':
          kind = { k: 'reorder', pct: num(4), window: num(5) };
          break;
        case 'dup':
          kind = { k: 'dup', pct: num(4) };
          break;
        case 'throttle':
          kind = { k: 'throttle', rate: num(4) };
          break;
        case 'corrupt':
          kind = { k: 'corrupt', pct: num(4) };
          break;
        case 'equivocate':
          kind = { k: 'equivocate', pct: num(4) };
          break;
        default:
          throw err('unknown fault kind');
      }
      s.faults.push({ start, end, bearer, kind });
    } else if (tok[0] === 'reboot') {
      s.actions.push([num(1), { a: 'reboot', invader: num(2) }]);
    } else if (tok[0] === 'cmd') {
      const at = num(1);
      const inv = num(3);
      if (tok[2] === 'snapshot') s.actions.push([at, { a: 'snapshot', invader: inv }]);
      else if (tok[2] === 'resync') s.actions.push([at, { a: 'resync', invader: inv }]);
      else throw err('unknown command');
    } else throw err('unknown directive');
  });
  return s;
}

export function scheduleToText(s: Schedule): string {
  let out = '';
  for (const f of s.faults) {
    const k = f.kind;
    let tail: string;
    switch (k.k) {
      case 'blackhole':
        tail = 'blackhole';
        break;
      case 'drop':
      case 'dup':
      case 'corrupt':
      case 'equivocate':
        tail = `${k.k} ${k.pct}`;
        break;
      case 'delay':
        tail = `delay ${k.ticks}`;
        break;
      case 'reorder':
        tail = `reorder ${k.pct} ${k.window}`;
        break;
      case 'throttle':
        tail = `throttle ${k.rate}`;
        break;
    }
    out += `fault ${f.start}..${f.end} ${f.bearer} ${tail}\n`;
  }
  for (const [t, a] of s.actions) {
    if (a.a === 'reboot') out += `reboot ${t} ${a.invader}\n`;
    else out += `cmd ${t} ${a.a} ${a.invader}\n`;
  }
  return out;
}

export function generateSchedule(seed: number, ticks: number, bearers: number, invaders: number, intensity: number): Schedule {
  const rng = Rng.derive(seed, 0x5c4e, 0);
  const s = emptySchedule();
  const n = Math.max(Math.floor(ticks / 45), 2) * Math.max(intensity, 1);
  for (let i = 0; i < n; i++) {
    const bearer = rng.below(bearers);
    const start = 10 + rng.below(Math.max(Math.max(ticks - 70, 0), 1));
    const dur = 15 + rng.below(56);
    const end = Math.min(start + dur, ticks);
    let kind: FaultKind;
    switch (rng.below(8)) {
      case 0:
        kind = { k: 'blackhole' };
        break;
      case 1:
        kind = { k: 'drop', pct: 30 + rng.below(61) };
        break;
      case 2:
        kind = { k: 'delay', ticks: 3 + rng.below(12) };
        break;
      case 3: {
        const pct = 20 + rng.below(41);
        const window = 2 + rng.below(5);
        kind = { k: 'reorder', pct, window };
        break;
      }
      case 4:
        kind = { k: 'dup', pct: 20 + rng.below(51) };
        break;
      case 5:
        kind = { k: 'throttle', rate: 1 + rng.below(2) };
        break;
      case 6:
        kind = { k: 'corrupt', pct: 20 + rng.below(51) };
        break;
      default:
        kind = { k: 'equivocate', pct: 10 + rng.below(21) };
    }
    s.faults.push({ start, end, bearer, kind });
  }
  if (ticks >= 240) {
    const start = Math.floor(ticks / 3) + rng.below(Math.floor(ticks / 6));
    const dur = 22 + rng.below(16);
    for (let b = 0; b < bearers; b++) s.faults.push({ start, end: Math.min(start + dur, ticks), bearer: b, kind: { k: 'blackhole' } });
    const at = Math.floor(ticks / 2) + rng.below(Math.floor(ticks / 5));
    s.actions.push([at, { a: 'reboot', invader: 1 + rng.below(invaders) }]);
  }
  // stable sort by (start, bearer, end) — same as Rust's sort_by_key on a Vec
  s.faults = s.faults
    .map((f, i) => ({ f, i }))
    .sort((a, b) => a.f.start - b.f.start || a.f.bearer - b.f.bearer || a.f.end - b.f.end || a.i - b.i)
    .map((x) => x.f);
  return s;
}

export interface BearerProfile {
  name: string;
  latency: number;
  baseLossPct: number;
}

export const QUEUE_CAP = 16;

export interface BearerStats {
  sent: number;
  delivered: number;
  dropped: number;
  duplicated: number;
  corrupted: number;
  forged: number;
}

interface InFlight {
  at: number;
  order: number;
  bytes: Uint8Array;
}

export class Bearer {
  readonly profile: BearerProfile;
  private rng: Rng;
  private order = 0;
  private inFlight: InFlight[] = [];
  private queue: Uint8Array[] = [];
  stats: BearerStats = { sent: 0, delivered: 0, dropped: 0, duplicated: 0, corrupted: 0, forged: 0 };

  constructor(seed: number, index: number, profile: BearerProfile) {
    this.profile = profile;
    this.rng = Rng.derive(seed, 0xbea0, index);
  }

  get backlog(): number {
    return this.inFlight.length + this.queue.length;
  }

  private push(at: number, bytes: Uint8Array) {
    this.order += 1;
    this.inFlight.push({ at, order: this.order, bytes });
  }

  send(t: number, input: Uint8Array, active: FaultKind[], keys: KeyTable) {
    this.stats.sent++;
    if (active.some((k) => k.k === 'blackhole')) {
      this.stats.dropped++;
      return;
    }
    if (this.rng.pct(this.profile.baseLossPct)) {
      this.stats.dropped++;
      return;
    }
    for (const k of active) {
      if (k.k === 'drop' && this.rng.pct(k.pct)) {
        this.stats.dropped++;
        return;
      }
    }
    let delay = this.profile.latency;
    let bytes = input.slice();
    const extra: [Uint8Array, number][] = [];
    for (const k of active) {
      switch (k.k) {
        case 'delay':
          delay += k.ticks + this.rng.below(Math.floor(k.ticks / 2) + 1);
          break;
        case 'reorder':
          if (this.rng.pct(k.pct)) delay += 1 + this.rng.below(Math.max(k.window, 1));
          break;
        case 'corrupt':
          if (this.rng.pct(k.pct)) {
            const bit = this.rng.below(FRAME_LEN * 8);
            bytes = bytes.slice();
            bytes[bit >> 3] ^= 1 << (bit & 7);
            this.stats.corrupted++;
          }
          break;
        case 'equivocate':
          if (this.rng.pct(k.pct)) {
            const f = keys.decode(bytes);
            if (typeof f !== 'string' && f.ftype === FrameType.State) {
              const forged: Frame = { ...f, pos: satI16(f.pos + 1 + this.rng.below(50)) };
              extra.push([keys.encode(forged), 0]);
              this.stats.forged++;
            }
          }
          break;
        case 'dup':
          if (this.rng.pct(k.pct)) {
            extra.push([bytes.slice(), 1 + this.rng.below(2)]);
            this.stats.duplicated++;
          }
          break;
        default:
          break;
      }
    }
    this.push(t + delay, bytes);
    for (const [b, e] of extra) this.push(t + delay + e, b);
  }

  deliver(t: number, blackhole: boolean, throttle: number | null): Uint8Array[] {
    if (blackhole) {
      this.stats.dropped += this.inFlight.length + this.queue.length;
      this.inFlight = [];
      this.queue = [];
      return [];
    }
    const due: InFlight[] = [];
    const keep: InFlight[] = [];
    for (const e of this.inFlight) (e.at <= t ? due : keep).push(e);
    this.inFlight = keep;
    due.sort((a, b) => a.at - b.at || a.order - b.order);
    for (const e of due) this.queue.push(e.bytes);
    while (this.queue.length > QUEUE_CAP) {
      this.queue.pop();
      this.stats.dropped++;
    }
    const rate = throttle === null ? Infinity : throttle;
    const out: Uint8Array[] = [];
    while (out.length < rate && this.queue.length > 0) out.push(this.queue.shift()!);
    this.stats.delivered += out.length;
    return out;
  }
}
