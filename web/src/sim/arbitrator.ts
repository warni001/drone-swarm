// The arbitrator — line-by-line twin of ibrief/src/arbitrator.rs.
// Per-invader stream state machine: TRACKING / DEGRADED / PINNED / RESYNC.

import { Frame, FrameType, KeyTable, Marker, payloadEq } from './wire';

export type StreamState = 'TRACKING' | 'DEGRADED' | 'PINNED' | 'RESYNC';
export type PinCause = 'HARD_DOWN' | 'EQUIVOCATION';

export interface ArbConfig {
  /** N consecutive valid recovery frames needed to return to TRACKING (hysteresis). */
  recoveryN: number;
  /** Ticks a hole / incomplete block may stall a stream before it is declared lost. */
  gapWindow: number;
  /** A bearer is live if a fresh valid frame arrived within this many ticks. */
  livenessTimeout: number;
  /** Recent seqs remembered for duplicate / equivocation detection. */
  history: number;
}

export const defaultArbConfig = (): ArbConfig => ({ recoveryN: 4, gapWindow: 8, livenessTimeout: 12, history: 64 });

export type EventKind =
  | { type: 'transition'; from: StreamState; to: StreamState; cause: string }
  | { type: 'gap_opened'; expected: number; got: number }
  | { type: 'gap_healed'; by: string; ticks: number }
  | { type: 'blocks_invalidated'; blocks: number; frames: number }
  | { type: 'integrity_fault'; epoch: number; seq: number }
  | { type: 'epoch_accepted'; old: number | null; neu: number }
  | { type: 'lor_start' }
  | { type: 'lor_end'; ticks: number }
  | { type: 'bearer'; bearer: number; live: boolean }
  | { type: 'fault_start'; bearer: number; kind: string }
  | { type: 'fault_end'; bearer: number; kind: string }
  | { type: 'reboot'; epoch: number }
  | { type: 'command'; what: string; auto: boolean };

export interface ArbEvent {
  t: number;
  invader: number;
  kind: EventKind;
}

const h8 = (n: number) => (n >>> 0).toString(16).padStart(8, '0');

export function eventLine(e: ArbEvent): string {
  const head = `t=${String(e.t).padStart(6, '0')} inv=${String(e.invader).padStart(2, '0')}`;
  const k = e.kind;
  let body: string;
  switch (k.type) {
    case 'transition':
      body = `TRANSITION ${k.from}->${k.to} cause=${k.cause}`;
      break;
    case 'gap_opened':
      body = `GAP_OPENED expected=${k.expected} got=${k.got}`;
      break;
    case 'gap_healed':
      body = `GAP_HEALED by=${k.by} after=${k.ticks}`;
      break;
    case 'blocks_invalidated':
      body = `BLOCKS_INVALIDATED blocks=${k.blocks} frames=${k.frames}`;
      break;
    case 'integrity_fault':
      body = `INTEGRITY_FAULT equivocation epoch=${h8(k.epoch)} seq=${k.seq}`;
      break;
    case 'epoch_accepted':
      body = k.old === null ? `EPOCH_ACCEPTED none->${h8(k.neu)}` : `EPOCH_ACCEPTED ${h8(k.old)}->${h8(k.neu)}`;
      break;
    case 'lor_start':
      body = 'LOR_START';
      break;
    case 'lor_end':
      body = `LOR_END after=${k.ticks}`;
      break;
    case 'bearer':
      body = `BEARER ${k.bearer} ${k.live ? 'LIVE' : 'DOWN'}`;
      break;
    case 'fault_start':
      body = `FAULT_START bearer=${k.bearer} ${k.kind}`;
      break;
    case 'fault_end':
      body = `FAULT_END bearer=${k.bearer} ${k.kind}`;
      break;
    case 'reboot':
      body = `REBOOT new_epoch=${h8(k.epoch)}`;
      break;
    case 'command':
      body = `COMMAND ${k.what} by=${k.auto ? 'auto' : 'operator'}`;
      break;
  }
  return `${head} ${body}`;
}

export interface Counters {
  framesIn: number;
  silentDrops: number;
  dupsMerged: number;
  framesEmitted: number;
  framesDiscarded: number;
  gapsOpened: number;
  gapsHealed: number;
  healTicks: number;
  blocksInvalidated: number;
  integrityFaults: number;
  epochTransitions: number;
  lorEvents: number;
}

const newCounters = (): Counters => ({
  framesIn: 0,
  silentDrops: 0,
  dupsMerged: 0,
  framesEmitted: 0,
  framesDiscarded: 0,
  gapsOpened: 0,
  gapsHealed: 0,
  healTicks: 0,
  blocksInvalidated: 0,
  integrityFaults: 0,
  epochTransitions: 0,
  lorEvents: 0,
});

export interface Emitted {
  invader: number;
  seq: number;
  ftype: FrameType;
  marker: Marker;
}

export class Log {
  events: ArbEvent[] = [];
  c: Counters = newCounters();
  trace: Emitted[] = [];
  ev(t: number, invader: number, kind: EventKind) {
    this.events.push({ t, invader, kind });
  }
}

export class Stream {
  state: StreamState = 'RESYNC';
  pin: PinCause | null = null;
  epoch: number | null = null;
  private retired: number[] = [];
  emittedSeq = 0;
  pos = 0;
  vel = 0;
  stateTs = 0;
  origin = 0;
  haveState = false;
  pending = new Map<number, Frame>();
  private seen = new Map<number, Frame>();
  private stallSince: number | null = null;
  private stallBase = 0;
  private gapStarted: number | null = null;
  gapOpen = false;
  recovery = 0;
  private lastSeen: (number | null)[];
  live: boolean[];
  private hb: ([number, number] | null)[];
  lorOpen: number | null = null;

  constructor(
    readonly id: number,
    bearers: number,
  ) {
    this.lastSeen = new Array(bearers).fill(null);
    this.live = new Array(bearers).fill(false);
    this.hb = new Array(bearers).fill(null);
  }

  get pendingLen(): number {
    return this.pending.size;
  }

  get liveCount(): number {
    return this.live.filter(Boolean).length;
  }

  private transition(t: number, to: StreamState, cause: string, log: Log) {
    if (this.state === to) return;
    log.ev(t, this.id, { type: 'transition', from: this.state, to, cause });
    this.state = to;
  }

  private dropSilent(log: Log) {
    log.c.silentDrops++;
  }

  private touch(t: number, b: number, ts: number, cfg: ArbConfig, log: Log) {
    if (Math.max(t - ts, 0) > cfg.livenessTimeout) return;
    this.lastSeen[b] = t;
    if (this.lorOpen !== null) {
      const s = this.lorOpen;
      this.lorOpen = null;
      log.ev(t, this.id, { type: 'lor_end', ticks: t - s });
    }
    if (this.state === 'PINNED' && this.pin === 'HARD_DOWN') {
      this.pin = null;
      this.recovery = 0;
      this.transition(t, 'DEGRADED', 'bearer_restored', log);
    }
  }

  onFrame(t: number, b: number, f: Frame, cfg: ArbConfig, log: Log) {
    if (f.ftype === FrameType.Heartbeat) this.onHeartbeat(t, b, f, cfg, log);
    else if (f.ftype === FrameType.State) this.onState(t, b, f, cfg, log);
    else this.onSnapshot(t, b, f, cfg, log);
  }

  private onHeartbeat(t: number, b: number, f: Frame, cfg: ArbConfig, log: Log) {
    if (this.epoch !== f.epoch) return this.dropSilent(log);
    const h = this.hb[b];
    if (h && h[0] === f.epoch && f.seq <= h[1]) return this.dropSilent(log);
    this.hb[b] = [f.epoch, f.seq];
    this.touch(t, b, f.ts, cfg, log);
  }

  private pinnedEquivocation(): boolean {
    return this.state === 'PINNED' && this.pin === 'EQUIVOCATION';
  }

  private onState(t: number, b: number, f: Frame, cfg: ArbConfig, log: Log) {
    if (this.epoch !== f.epoch) return this.dropSilent(log);
    if (this.pinnedEquivocation()) {
      this.touch(t, b, f.ts, cfg, log);
      return this.dropSilent(log);
    }
    const prev = this.seen.get(f.seq);
    if (prev) {
      if (!payloadEq(prev, f)) return this.pinEquivocation(t, f.epoch, f.seq, log);
      log.c.dupsMerged++;
      return this.touch(t, b, f.ts, cfg, log);
    }
    if (f.seq <= this.emittedSeq) {
      this.touch(t, b, f.ts, cfg, log);
      return this.dropSilent(log);
    }
    this.remember(f, cfg);
    this.touch(t, b, f.ts, cfg, log);
    if (this.gapOpen) {
      log.c.framesDiscarded++;
      return;
    }
    this.pending.set(f.seq, f);
    this.pump(t, log);
    this.evaluate(t, cfg, log);
  }

  private remember(f: Frame, cfg: ArbConfig) {
    this.seen.set(f.seq, f);
    const floor = Math.max(this.emittedSeq - cfg.history, 0);
    for (const k of this.seen.keys()) if (k < floor) this.seen.delete(k);
  }

  private onSnapshot(t: number, b: number, f: Frame, cfg: ArbConfig, log: Log) {
    if (this.epoch !== f.epoch) {
      if (!f.resync || this.retired.includes(f.epoch)) return this.dropSilent(log);
      return this.acceptEpoch(t, b, f, cfg, log);
    }
    if (this.pinnedEquivocation() && !f.resync) {
      this.touch(t, b, f.ts, cfg, log);
      return this.dropSilent(log);
    }
    const prev = this.seen.get(f.seq);
    if (prev) {
      if (!payloadEq(prev, f)) return this.pinEquivocation(t, f.epoch, f.seq, log);
      log.c.dupsMerged++;
      return this.touch(t, b, f.ts, cfg, log);
    }
    if (f.seq <= this.emittedSeq) {
      this.touch(t, b, f.ts, cfg, log);
      return this.dropSilent(log);
    }
    if (this.pinnedEquivocation()) {
      this.pin = null;
      this.recovery = 0;
      this.transition(t, 'RESYNC', 'resync_snapshot', log);
    }
    this.touch(t, b, f.ts, cfg, log);
    this.install(t, f, cfg, log);
    this.pump(t, log);
    this.evaluate(t, cfg, log);
  }

  private acceptEpoch(t: number, b: number, f: Frame, cfg: ArbConfig, log: Log) {
    const old = this.epoch;
    if (old !== null) {
      this.retired.push(old);
      if (this.retired.length > 8) this.retired.shift();
      log.c.epochTransitions++;
    }
    log.ev(t, this.id, { type: 'epoch_accepted', old, neu: f.epoch });
    this.epoch = f.epoch;
    this.seen.clear();
    this.pending.clear();
    this.emittedSeq = 0;
    this.stallBase = 0;
    this.hb.fill(null);
    this.pin = null;
    this.recovery = 0;
    this.transition(t, 'RESYNC', old !== null ? 'epoch_transition' : 'initial_sync', log);
    this.touch(t, b, f.ts, cfg, log);
    this.install(t, f, cfg, log);
    this.pump(t, log);
    this.evaluate(t, cfg, log);
  }

  private install(t: number, f: Frame, cfg: ArbConfig, log: Log) {
    this.pos = f.pos;
    this.vel = f.vel;
    this.stateTs = f.ts;
    this.origin = f.origin;
    this.haveState = true;
    this.emittedSeq = f.seq;
    this.remember(f, cfg);
    for (const k of [...this.pending.keys()]) if (k <= f.seq) this.pending.delete(k);
    log.c.framesEmitted++;
    log.trace.push({ invader: this.id, seq: f.seq, ftype: f.ftype, marker: f.marker });
    if (this.gapStarted !== null) this.heal(t, 'snapshot', log);
    this.gapOpen = false;
    this.stallSince = null;
    this.stallBase = f.seq;
    this.recovery += 1;
  }

  private pinEquivocation(t: number, epoch: number, seq: number, log: Log) {
    log.c.integrityFaults++;
    log.ev(t, this.id, { type: 'integrity_fault', epoch, seq });
    this.pending.clear();
    this.stallSince = null;
    this.stallBase = this.emittedSeq;
    this.pin = 'EQUIVOCATION';
    this.recovery = 0;
    this.transition(t, 'PINNED', 'equivocation', log);
  }

  private heal(t: number, by: string, log: Log) {
    const ticks = t - (this.gapStarted ?? t);
    log.c.gapsHealed++;
    log.c.healTicks += ticks;
    log.ev(t, this.id, { type: 'gap_healed', by, ticks });
    this.gapStarted = null;
  }

  private apply(f: Frame, log: Log) {
    this.pos = Math.max(Math.min(this.pos + f.pos, 2147483647), -2147483648);
    this.vel = f.vel;
    this.stateTs = f.ts;
    this.origin = f.origin;
    this.emittedSeq = f.seq;
    this.haveState = true;
    this.recovery += 1;
    log.c.framesEmitted++;
    log.trace.push({ invader: this.id, seq: f.seq, ftype: f.ftype, marker: f.marker });
  }

  private pump(t: number, log: Log) {
    for (;;) {
      const next = this.emittedSeq + 1;
      const head = this.pending.get(next);
      if (!head) break;
      if (head.marker === Marker.None) {
        this.pending.delete(next);
        this.apply(head, log);
      } else if (head.marker === Marker.Begin) {
        let end: number | null = null;
        let s = next + 1;
        for (;;) {
          const g = this.pending.get(s);
          if (!g) break;
          if (g.marker === Marker.Mid) s += 1;
          else if (g.marker === Marker.End) {
            end = s;
            break;
          } else break;
        }
        if (end === null) break; // incomplete block: wait, never apply partially
        for (let q = next; q <= end; q++) {
          const f = this.pending.get(q)!;
          this.pending.delete(q);
          this.apply(f, log);
        }
      } else {
        // orphaned remnant of a block whose BEGIN was never applied
        let n = 0;
        let s = next;
        for (;;) {
          const g = this.pending.get(s);
          if (!g) break;
          const m = g.marker;
          if (m !== Marker.Mid && m !== Marker.End) break;
          this.pending.delete(s);
          n += 1;
          s += 1;
          if (m === Marker.End) break;
        }
        this.lose(t, 'block_orphan', 1, n, log);
        return;
      }
    }
    this.bookkeep(t, log);
  }

  private maxPending(): number {
    let m = 0;
    for (const k of this.pending.keys()) if (k > m) m = k;
    return m;
  }

  private minPending(): number {
    let m = Infinity;
    for (const k of this.pending.keys()) if (k < m) m = k;
    return m;
  }

  private bookkeep(t: number, log: Log) {
    if (this.emittedSeq !== this.stallBase) {
      if (this.gapStarted !== null && !this.gapOpen) this.heal(t, 'fill', log);
      this.stallSince = null;
      this.stallBase = this.emittedSeq;
    }
    if (this.pending.size === 0) {
      this.stallSince = null;
      if (this.gapStarted !== null && !this.gapOpen) this.heal(t, 'fill', log);
      return;
    }
    if (this.stallSince === null) this.stallSince = t;
    const hole = this.pending.size !== this.maxPending() - this.emittedSeq;
    if (hole && this.gapStarted === null) {
      log.c.gapsOpened++;
      log.ev(t, this.id, { type: 'gap_opened', expected: this.emittedSeq + 1, got: this.minPending() });
      this.gapStarted = t;
    }
  }

  private lose(t: number, cause: string, extraBlocks: number, extraFrames: number, log: Log) {
    let blocks = extraBlocks;
    let frames = extraFrames;
    for (const f of this.pending.values()) {
      frames += 1;
      if (f.marker === Marker.Begin) blocks += 1;
    }
    if (this.gapStarted === null) {
      const got = this.pending.size > 0 ? this.minPending() : this.emittedSeq + 1;
      log.c.gapsOpened++;
      log.ev(t, this.id, { type: 'gap_opened', expected: this.emittedSeq + 1, got });
      this.gapStarted = t;
    }
    if (frames > 0) {
      log.c.blocksInvalidated += blocks;
      log.c.framesDiscarded += frames;
      log.ev(t, this.id, { type: 'blocks_invalidated', blocks, frames });
    }
    this.pending.clear();
    this.stallSince = null;
    this.gapOpen = true;
    this.recovery = 0;
    if (this.state === 'TRACKING') this.transition(t, 'DEGRADED', cause, log);
  }

  private evaluate(t: number, cfg: ArbConfig, log: Log) {
    if (
      (this.state === 'DEGRADED' || this.state === 'RESYNC') &&
      this.pin === null &&
      !this.gapOpen &&
      this.epoch !== null &&
      this.recovery >= cfg.recoveryN
    ) {
      this.transition(t, 'TRACKING', 'recovered', log);
    }
  }

  tick(t: number, cfg: ArbConfig, log: Log) {
    if (this.stallSince !== null) {
      if (this.pending.size > 0 && t - this.stallSince >= cfg.gapWindow) {
        const hole = this.pending.size !== this.maxPending() - this.emittedSeq;
        this.lose(t, hole ? 'gap_expired' : 'block_incomplete', 0, 0, log);
      }
    }
    if (this.epoch === null) return;
    let live = 0;
    for (let b = 0; b < this.live.length; b++) {
      const ls = this.lastSeen[b];
      const now = ls !== null && Math.max(t - ls, 0) <= cfg.livenessTimeout;
      if (now !== this.live[b]) {
        this.live[b] = now;
        log.ev(t, this.id, { type: 'bearer', bearer: b, live: now });
      }
      if (now) live += 1;
    }
    if (live === 0 && this.lorOpen === null) {
      this.lorOpen = t;
      log.c.lorEvents++;
      log.ev(t, this.id, { type: 'lor_start' });
      if (this.state !== 'PINNED') {
        this.pin = 'HARD_DOWN';
        this.recovery = 0;
        this.transition(t, 'PINNED', 'hard_down', log);
      }
    }
  }
}

export class Arbitrator {
  cfg: ArbConfig;
  streams: Stream[];
  log = new Log();
  constructor(
    cfg: ArbConfig,
    private keys: KeyTable,
    invaders: number,
    private bearers: number,
  ) {
    this.cfg = cfg;
    this.streams = [];
    for (let i = 1; i <= invaders; i++) this.streams.push(new Stream(i, bearers));
  }

  stream(invader: number): Stream | undefined {
    return invader === 0 ? undefined : this.streams[invader - 1];
  }

  /** Feed one received radio frame. The bearer index is ingress metadata, not wire data. */
  ingest(t: number, bearer: number, bytes: Uint8Array) {
    this.log.c.framesIn++;
    const f = this.keys.decode(bytes);
    if (typeof f === 'string') {
      this.log.c.silentDrops++;
      return;
    }
    if (bearer >= this.bearers || f.invader === 0 || f.invader > this.streams.length) {
      this.log.c.silentDrops++;
      return;
    }
    this.streams[f.invader - 1].onFrame(t, bearer, f, this.cfg, this.log);
  }

  tick(t: number) {
    for (const s of this.streams) s.tick(t, this.cfg, this.log);
  }

  get events(): ArbEvent[] {
    return this.log.events;
  }
}
