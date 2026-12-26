// Scenario runner — twin of ibrief/src/sim.rs plus a replayable player-input log for the game.
// One step() = one fixed logical tick. Integer-only metrics so runs are bit-identical to the Rust CLI.

import { ArbConfig, Arbitrator, ArbEvent, defaultArbConfig, eventLine, PinCause, StreamState } from './arbitrator';
import {
  Action,
  Bearer,
  BearerProfile,
  FaultKind,
  Schedule,
  emptySchedule,
  faultActive,
  faultLabel,
  faultSeverity,
} from './fault';
import { fnv32, Rng } from './rng';
import { Frame, FrameType, KeyTable, Marker, WireError, hex, satI16 } from './wire';

export const STALE_CAP = 100;

export interface SimConfig {
  seed: number;
  ticks: number;
  invaders: number;
  bearers: BearerProfile[];
  statePeriod: number;
  hbPeriod: number;
  snapPeriod: number;
  blockLen: number;
  freshThreshold: number;
  arb: ArbConfig;
  autoOperator: boolean;
  /** routes[invader-1][bearer] */
  routes: boolean[][];
}

export const DEFAULT_BEARERS: BearerProfile[] = [
  { name: 'VHF', latency: 1, baseLossPct: 2 },
  { name: 'UHF', latency: 2, baseLossPct: 3 },
  { name: 'SAT', latency: 4, baseLossPct: 1 },
];

export function newConfig(seed: number): SimConfig {
  const invaders = 6;
  return {
    seed: seed >>> 0,
    ticks: 600,
    invaders,
    bearers: DEFAULT_BEARERS.map((b) => ({ ...b })),
    statePeriod: 2,
    hbPeriod: 5,
    snapPeriod: 30,
    blockLen: 3,
    freshThreshold: 12,
    arb: defaultArbConfig(),
    autoOperator: true,
    routes: Array.from({ length: invaders }, () => DEFAULT_BEARERS.map(() => true)),
  };
}

export class Invader {
  epoch = 0;
  private seq = 1;
  private hbSeq = 1;
  pos: number;
  vel: number;
  private lastPos: number;
  origin: number;
  private blockPos = 0;
  private rng: Rng;
  private lastSnap: number | null = null;
  snapDue = true;
  resyncLeft = 3;

  constructor(
    seed: number,
    readonly id: number,
  ) {
    this.rng = Rng.derive(seed, 0x1001, id);
    this.pos = this.rng.range(-5000, 5000);
    this.vel = this.rng.range(-20, 20);
    this.lastPos = this.pos;
    this.origin = id % 4;
    this.boot();
  }

  boot() {
    const old = this.epoch;
    for (;;) {
      const e = this.rng.next();
      if (e !== 0 && e !== old) {
        this.epoch = e;
        break;
      }
    }
    this.seq = 1;
    this.hbSeq = 1;
    this.blockPos = 0;
    this.resyncLeft = 3;
    this.snapDue = true;
    this.lastSnap = null;
    this.lastPos = this.pos;
  }

  step(t: number, cfg: SimConfig): Frame[] {
    const dv = this.rng.range(-2, 2);
    this.vel = Math.min(Math.max(this.vel + dv, -40), 40);
    this.pos += this.vel;
    if (this.pos > 20000) this.vel = -Math.abs(this.vel);
    if (this.pos < -20000) this.vel = Math.abs(this.vel);
    const out: Frame[] = [];
    const mk = (ftype: FrameType, seq: number, marker: Marker, resync: boolean, pos: number): Frame => ({
      ftype,
      resync,
      marker,
      invader: this.id,
      epoch: this.epoch,
      seq,
      ts: t,
      pos,
      vel: this.vel,
      origin: this.origin,
    });
    if (t % cfg.hbPeriod === this.id % cfg.hbPeriod) {
      out.push(mk(FrameType.Heartbeat, this.hbSeq, Marker.None, false, 0));
      this.hbSeq += 1;
    }
    const onState = t % cfg.statePeriod === this.id % cfg.statePeriod;
    const periodic = this.lastSnap === null || t - this.lastSnap >= cfg.snapPeriod;
    if (this.blockPos === 0 && (this.snapDue || (onState && periodic))) {
      const resync = this.resyncLeft > 0;
      if (resync) this.resyncLeft -= 1;
      out.push(mk(FrameType.Snapshot, this.seq, Marker.None, resync, satI16(this.pos)));
      this.seq += 1;
      this.lastSnap = t;
      this.snapDue = false;
      this.lastPos = this.pos;
    } else if (onState) {
      let marker: Marker;
      if (cfg.blockLen <= 1) marker = Marker.None;
      else if (this.blockPos === 0) marker = Marker.Begin;
      else if (this.blockPos === cfg.blockLen - 1) marker = Marker.End;
      else marker = Marker.Mid;
      const delta = satI16(this.pos - this.lastPos);
      out.push(mk(FrameType.State, this.seq, marker, false, delta));
      this.seq += 1;
      this.lastPos = this.pos;
      if (cfg.blockLen > 1) this.blockPos = (this.blockPos + 1) % cfg.blockLen;
    }
    return out;
  }
}

type Availability = { available: number; unavailable: number };
type Oracle = { correct: Availability; incorrect: Availability; noEstimate: Availability };

export interface Metrics {
  oracle: Oracle;
  ticks: number;
  invaders: number;
  lorEvents: number;
  pinnedTicks: number;
  pinnedHardDownTicks: number;
  pinnedEquivocationTicks: number;
  pinnedPm: number;
  gapsOpened: number;
  gapsHealed: number;
  healRatePm: number;
  meanHealTicksX10: number;
  blocksInvalidated: number;
  integrityFaults: number;
  epochTransitions: number;
  freshPm: number;
  meanStalenessX100: number;
  meanPosErrorX100: number | null;
  stateTicks: number[];
  framesSent: number;
  framesDelivered: number;
  framesIn: number;
  silentDrops: number;
  dupsMerged: number;
}

const pm = (num: number, den: number, empty: number) => (den === 0 ? empty : Math.floor((num * 1000) / den));

export const dec = (v: number | null, d: number) =>
  v === null ? 'unavailable' : `${Math.floor(v / d)}.${String(v % d).padStart(String(d).length - 1, '0')}`;

export const pct1 = (v: number) => `${Math.floor(v / 10)}.${v % 10}%`;

export const TL_TRACKING = 0;
export const TL_DEGRADED = 1;
export const TL_PIN_HARD = 2;
export const TL_PIN_EQUIV = 3;
export const TL_RESYNC = 4;

/** Everything the player can do. Replayed verbatim by `replay()` to prove determinism. */
export type PlayerInput =
  | { t: number; type: 'route'; invader: number; bearer: number; on: boolean }
  | { t: number; type: 'action'; action: Action }
  | { t: number; type: 'policy'; recoveryN: number; gapWindow: number }
  | { t: number; type: 'operator'; on: boolean };

export type LiveInput = PlayerInput extends infer U ? (U extends { t: number } ? Omit<U, 't'> : never) : never;

export interface FrameView {
  t: number;
  bearer: number;
  hex: string;
  decoded: Frame | WireError;
}

interface Acc {
  stateTicks: number[];
  pinnedHd: number;
  pinnedEq: number;
  fresh: number;
  staleSum: number;
  errSum: number;
  errN: number;
  samples: number;
}

export class Sim {
  readonly keys: KeyTable;
  invaders: Invader[];
  bearers: Bearer[];
  arb: Arbitrator;
  t = 0;
  private acc: Acc = { stateTicks: [0, 0, 0, 0, 0], pinnedHd: 0, pinnedEq: 0, fresh: 0, staleSum: 0, errSum: 0, errN: 0, samples: 0 };
  timeline: number[][];
  faultStrip: (FaultKind | null)[][];
  /** per-tick truth / arbitrated position, for charts */
  truthHist: number[][];
  private truthMotion: { vel: number; origin: number }[][];
  private oracle: Oracle = {
    correct: { available: 0, unavailable: 0 },
    incorrect: { available: 0, unavailable: 0 },
    noEstimate: { available: 0, unavailable: 0 },
  };
  stateHist: (number | null)[][];
  private want: ({ kind: number; since: number } | null)[];
  private lastCmd: (number | null)[];
  inputs: PlayerInput[] = [];
  recentFrames: FrameView[] = [];
  /** live number of frames currently queued on each bearer */
  activeNow: FaultKind[][] = [];

  constructor(
    public cfg: SimConfig,
    public schedule: Schedule = emptySchedule(),
  ) {
    this.keys = new KeyTable(cfg.seed);
    this.invaders = [];
    for (let i = 1; i <= cfg.invaders; i++) this.invaders.push(new Invader(cfg.seed, i));
    this.bearers = cfg.bearers.map((p, i) => new Bearer(cfg.seed, i, p));
    this.arb = new Arbitrator({ ...cfg.arb }, this.keys, cfg.invaders, cfg.bearers.length);
    this.timeline = Array.from({ length: cfg.invaders }, () => []);
    this.faultStrip = Array.from({ length: cfg.bearers.length }, () => []);
    this.truthHist = Array.from({ length: cfg.invaders }, () => []);
    this.truthMotion = Array.from({ length: cfg.invaders }, () => []);
    this.stateHist = Array.from({ length: cfg.invaders }, () => []);
    this.want = new Array(cfg.invaders).fill(null);
    this.lastCmd = new Array(cfg.invaders).fill(null);
    this.activeNow = cfg.bearers.map(() => []);
  }

  get done(): boolean {
    return this.t >= this.cfg.ticks;
  }

  private activeOn(bearer: number, t: number): FaultKind[] {
    return this.schedule.faults.filter((f) => f.bearer === bearer && faultActive(f, t)).map((f) => f.kind);
  }

  /** Apply an operator command / scheduled action now. */
  apply(action: Action, auto: boolean, record = false) {
    const t = this.t;
    const inv = action.invader;
    if (inv === 0 || inv > this.invaders.length) return;
    const i = inv - 1;
    if (action.a === 'reboot') {
      this.invaders[i].boot();
      this.arb.log.ev(t, inv, { type: 'reboot', epoch: this.invaders[i].epoch });
    } else {
      const l = this.lastCmd[i];
      if (l !== null && t < l + 10) return; // per-invader command cooldown
      this.lastCmd[i] = t;
      this.invaders[i].snapDue = true;
      if (action.a === 'resync') this.invaders[i].resyncLeft = Math.max(this.invaders[i].resyncLeft, 1);
      this.arb.log.ev(t, inv, { type: 'command', what: action.a === 'resync' ? 'request_resync' : 'request_snapshot', auto });
    }
    if (record) this.inputs.push({ t, type: 'action', action });
  }

  /** Player inputs are applied between ticks and logged, so a run can be replayed bit-identically. */
  input(inp: PlayerInput) {
    switch (inp.type) {
      case 'route':
        this.cfg.routes[inp.invader - 1][inp.bearer] = inp.on;
        break;
      case 'policy':
        this.arb.cfg.recoveryN = inp.recoveryN;
        this.arb.cfg.gapWindow = inp.gapWindow;
        this.cfg.arb.recoveryN = inp.recoveryN;
        this.cfg.arb.gapWindow = inp.gapWindow;
        break;
      case 'operator':
        this.cfg.autoOperator = inp.on;
        break;
      case 'action':
        this.apply(inp.action, false, false);
        break;
    }
  }

  /** Live (player) input: stamps the current tick and logs it. */
  play(inp: LiveInput) {
    const full = { ...inp, t: this.t } as PlayerInput;
    this.inputs.push(full);
    this.input(full);
  }

  private autoOperator() {
    const t = this.t;
    for (let i = 0; i < this.invaders.length; i++) {
      const s = this.arb.streams[i];
      let need: { kind: number; wait: number } | null = null;
      if (s.epoch === null || (s.state === 'PINNED' && s.pin === 'EQUIVOCATION')) need = { kind: 2, wait: 12 };
      else if (s.gapOpen) need = { kind: 1, wait: 6 };
      const w = this.want[i];
      if (need && w && need.kind === w.kind) {
        /* keep timer */
      } else if (need) this.want[i] = { kind: need.kind, since: t };
      else this.want[i] = null;
      const w2 = this.want[i];
      if (need && w2 && t - w2.since >= need.wait) {
        const invader = i + 1;
        this.apply(need.kind === 2 ? { a: 'resync', invader } : { a: 'snapshot', invader }, true);
        this.want[i] = { kind: need.kind, since: t };
      }
    }
  }

  step() {
    if (this.done) return;
    const t = this.t;
    for (const f of this.schedule.faults) {
      if (f.start === t) this.arb.log.ev(t, 0, { type: 'fault_start', bearer: f.bearer, kind: faultLabel(f.kind) });
      if (f.end === t) this.arb.log.ev(t, 0, { type: 'fault_end', bearer: f.bearer, kind: faultLabel(f.kind) });
    }
    for (const [at, a] of this.schedule.actions) if (at === t) this.apply(a, false);
    if (this.cfg.autoOperator) this.autoOperator();

    const actives = this.bearers.map((_, b) => this.activeOn(b, t));
    this.activeNow = actives;
    for (let i = 0; i < this.invaders.length; i++) {
      const frames = this.invaders[i].step(t, this.cfg);
      for (const f of frames) {
        const bytes = this.keys.encode(f);
        for (let b = 0; b < this.bearers.length; b++) {
          if (this.cfg.routes[i]?.[b]) this.bearers[b].send(t, bytes, actives[b], this.keys);
        }
      }
    }
    for (let b = 0; b < this.bearers.length; b++) {
      const blackhole = actives[b].some((k) => k.k === 'blackhole');
      let throttle: number | null = null;
      for (const k of actives[b]) if (k.k === 'throttle') throttle = throttle === null ? k.rate : Math.min(throttle, k.rate);
      for (const bytes of this.bearers[b].deliver(t, blackhole, throttle)) {
        this.arb.ingest(t, b, bytes);
        this.recentFrames.push({ t, bearer: b, hex: hex(bytes), decoded: this.keys.decode(bytes) });
        if (this.recentFrames.length > 16) this.recentFrames.shift();
      }
    }
    this.arb.tick(t);
    this.sample(t, actives);
    this.t += 1;
  }

  private sample(t: number, actives: FaultKind[][]) {
    this.arb.streams.forEach((s, i) => {
      let code: number;
      if (s.state === 'TRACKING') code = TL_TRACKING;
      else if (s.state === 'DEGRADED') code = TL_DEGRADED;
      else if (s.state === 'PINNED') code = s.pin === 'EQUIVOCATION' ? TL_PIN_EQUIV : TL_PIN_HARD;
      else code = TL_RESYNC;
      this.timeline[i].push(code);
      this.acc.stateTicks[code]++;
      if (code === TL_PIN_HARD) this.acc.pinnedHd++;
      if (code === TL_PIN_EQUIV) this.acc.pinnedEq++;
      const stale = s.haveState ? Math.min(t - s.stateTs, STALE_CAP) : STALE_CAP;
      this.acc.staleSum += stale;
      if (stale <= this.cfg.freshThreshold) this.acc.fresh++;
      this.acc.samples++;
      const { pos, vel, origin } = this.invaders[i];
      this.truthHist[i].push(pos);
      this.truthMotion[i].push({ vel, origin });
      let row = this.oracle.noEstimate;
      if (s.haveState) {
        this.acc.errSum += Math.abs(pos - s.pos);
        this.acc.errN++;
        const truth = this.truthMotion[i][s.stateTs];
        const correct = this.truthHist[i][s.stateTs] === s.pos && truth.vel === s.vel && truth.origin === s.origin;
        row = correct ? this.oracle.correct : this.oracle.incorrect;
      }
      if (s.haveState && t - s.stateTs <= this.cfg.freshThreshold) row.available++;
      else row.unavailable++;
      this.stateHist[i].push(s.haveState ? s.pos : null);
    });
    actives.forEach((act, b) => {
      let best: FaultKind | null = null;
      for (const k of act) if (best === null || faultSeverity(k) < faultSeverity(best)) best = k;
      this.faultStrip[b].push(best);
    });
  }

  metrics(): Metrics {
    const c = this.arb.log.c;
    const a = this.acc;
    const pinnedTicks = a.pinnedHd + a.pinnedEq;
    const pinnedPm = pm(pinnedTicks, a.samples, 0);
    const healRatePm = pm(c.gapsHealed, c.gapsOpened, 1000);
    const freshPm = pm(a.fresh, a.samples, 0);
    return {
      ticks: this.t,
      invaders: this.cfg.invaders,
      lorEvents: c.lorEvents,
      pinnedTicks,
      pinnedHardDownTicks: a.pinnedHd,
      pinnedEquivocationTicks: a.pinnedEq,
      pinnedPm,
      gapsOpened: c.gapsOpened,
      gapsHealed: c.gapsHealed,
      healRatePm,
      meanHealTicksX10: c.gapsHealed === 0 ? 0 : Math.floor((c.healTicks * 10) / c.gapsHealed),
      blocksInvalidated: c.blocksInvalidated,
      integrityFaults: c.integrityFaults,
      epochTransitions: c.epochTransitions,
      freshPm,
      meanStalenessX100: a.samples === 0 ? 0 : Math.floor((a.staleSum * 100) / a.samples),
      meanPosErrorX100: a.errN === 0 ? null : Math.floor((a.errSum * 100) / a.errN),
      oracle: {
        correct: { ...this.oracle.correct },
        incorrect: { ...this.oracle.incorrect },
        noEstimate: { ...this.oracle.noEstimate },
      },
      stateTicks: [...a.stateTicks],
      framesSent: this.bearers.reduce((s, b) => s + b.stats.sent, 0),
      framesDelivered: this.bearers.reduce((s, b) => s + b.stats.delivered, 0),
      framesIn: c.framesIn,
      silentDrops: c.silentDrops,
      dupsMerged: c.dupsMerged,
    };
  }

  eventLog(): string {
    return this.arb.events.map((e) => eventLine(e) + '\n').join('');
  }

  logHash(): number {
    return fnv32(this.eventLog());
  }

  runToEnd(): this {
    while (!this.done) this.step();
    return this;
  }
}

/** Re-run a game from scratch using only (pristine initial config, schedule, recorded player inputs). */
export function replay(cfg0: SimConfig, schedule: Schedule, inputs: PlayerInput[], untilTick: number): Sim {
  const sim = new Sim(cloneConfig(cfg0), schedule);
  let k = 0;
  while (sim.t < untilTick && !sim.done) {
    while (k < inputs.length && inputs[k].t === sim.t) sim.input(inputs[k++]);
    sim.step();
  }
  while (k < inputs.length && inputs[k].t === sim.t) sim.input(inputs[k++]);
  return sim;
}

export function cloneConfig(c: SimConfig): SimConfig {
  return {
    ...c,
    arb: { ...c.arb },
    bearers: c.bearers.map((b) => ({ ...b })),
    routes: c.routes.map((r) => [...r]),
  };
}

export type { ArbEvent, PinCause, StreamState };
