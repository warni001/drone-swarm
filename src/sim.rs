//! Scenario runner: invaders (senders), bearers (fault injector), arbitrator, metrics.
//!
//! One `Sim::step()` is one fixed logical tick:
//! 1. fault window edges are logged, scheduled actions / operator commands fire
//! 2. every invader moves and emits frames, routed onto its bearers
//! 3. every bearer applies its active faults and releases frames to the arbitrator
//! 4. the arbitrator advances its clock (stall timers, liveness, hard down)
//! 5. metrics are sampled
//!
//! All numbers are integers (permille / x100) so reports are bit-identical everywhere.

use crate::arbitrator::{ArbConfig, Arbitrator, Event, EventKind, PinCause, StreamState};
use crate::fault::{Action, Bearer, BearerProfile, FaultKind, Schedule};
use crate::rng::{fnv32, Rng};
use crate::wire::{sat_i16, Frame, FrameType, KeyTable, Marker};

pub const STALE_CAP: u32 = 100;

#[derive(Clone, Debug)]
pub struct SimConfig {
    pub seed: u32,
    pub ticks: u32,
    pub invaders: u16,
    pub bearers: Vec<BearerProfile>,
    pub state_period: u32,
    pub hb_period: u32,
    pub snap_period: u32,
    /// Frames per block (1 = no blocks).
    pub block_len: u32,
    pub fresh_threshold: u32,
    pub arb: ArbConfig,
    /// Automatic operator: requests snapshots for open gaps and resyncs integrity pins.
    pub auto_operator: bool,
    /// routes[invader-1][bearer]
    pub routes: Vec<Vec<bool>>,
}

impl SimConfig {
    pub fn new(seed: u32) -> Self {
        let bearers = vec![
            BearerProfile { name: "VHF", latency: 1, base_loss_pct: 2 },
            BearerProfile { name: "UHF", latency: 2, base_loss_pct: 3 },
            BearerProfile { name: "SAT", latency: 4, base_loss_pct: 1 },
        ];
        let invaders = 6;
        SimConfig {
            seed,
            ticks: 600,
            invaders,
            routes: vec![vec![true; bearers.len()]; invaders as usize],
            bearers,
            state_period: 2,
            hb_period: 5,
            snap_period: 30,
            block_len: 3,
            fresh_threshold: 12,
            arb: ArbConfig::default(),
            auto_operator: true,
        }
    }

    /// Re-size routing after `invaders` / `bearers` were changed.
    pub fn reset_routes(&mut self) {
        self.routes = vec![vec![true; self.bearers.len()]; self.invaders as usize];
    }
}

pub struct Invader {
    pub id: u16,
    pub epoch: u32,
    seq: u32,
    hb_seq: u32,
    pub pos: i32,
    pub vel: i32,
    last_pos: i32,
    pub origin: u16,
    block_pos: u32,
    rng: Rng,
    last_snap: Option<u32>,
    snap_due: bool,
    resync_left: u32,
}

impl Invader {
    fn new(seed: u32, id: u16) -> Self {
        let mut rng = Rng::derive(seed, 0x1001, id as u32);
        let pos = rng.range_i32(-5000, 5000);
        let vel = rng.range_i32(-20, 20);
        let mut inv = Invader {
            id,
            epoch: 0,
            seq: 1,
            hb_seq: 1,
            pos,
            vel,
            last_pos: pos,
            origin: id % 4,
            block_pos: 0,
            rng,
            last_snap: None,
            snap_due: true,
            resync_left: 3,
        };
        inv.boot();
        inv
    }

    /// (Re)boot: fresh random epoch nonce, seq restarts, resync snapshot burst scheduled.
    pub fn boot(&mut self) {
        let old = self.epoch;
        self.epoch = loop {
            let e = self.rng.next_u32();
            if e != 0 && e != old {
                break e;
            }
        };
        self.seq = 1;
        self.hb_seq = 1;
        self.block_pos = 0;
        self.resync_left = 3;
        self.snap_due = true;
        self.last_snap = None;
        self.last_pos = self.pos;
    }

    fn step(&mut self, t: u32, cfg: &SimConfig) -> Vec<Frame> {
        let dv = self.rng.range_i32(-2, 2);
        self.vel = (self.vel + dv).clamp(-40, 40);
        self.pos += self.vel;
        if self.pos > 20000 {
            self.vel = -self.vel.abs();
        }
        if self.pos < -20000 {
            self.vel = self.vel.abs();
        }
        let mut out = Vec::new();
        let base = |ftype, seq, marker, resync, pos, inv: &Invader| Frame {
            ftype,
            resync,
            marker,
            invader: inv.id,
            epoch: inv.epoch,
            seq,
            ts: t,
            pos,
            vel: inv.vel as i16,
            origin: inv.origin,
        };
        if t % cfg.hb_period == (self.id as u32) % cfg.hb_period {
            out.push(base(FrameType::Heartbeat, self.hb_seq, Marker::None, false, 0, self));
            self.hb_seq += 1;
        }
        let on_state = t % cfg.state_period == (self.id as u32) % cfg.state_period;
        let periodic = self.last_snap.is_none_or(|l| t - l >= cfg.snap_period);
        if self.block_pos == 0 && (self.snap_due || (on_state && periodic)) {
            let resync = self.resync_left > 0;
            if resync {
                self.resync_left -= 1;
            }
            out.push(base(FrameType::Snapshot, self.seq, Marker::None, resync, sat_i16(self.pos), self));
            self.seq += 1;
            self.last_snap = Some(t);
            self.snap_due = false;
            self.last_pos = self.pos;
        } else if on_state {
            let marker = if cfg.block_len <= 1 {
                Marker::None
            } else if self.block_pos == 0 {
                Marker::Begin
            } else if self.block_pos == cfg.block_len - 1 {
                Marker::End
            } else {
                Marker::Mid
            };
            let delta = sat_i16(self.pos - self.last_pos);
            out.push(base(FrameType::State, self.seq, marker, false, delta, self));
            self.seq += 1;
            self.last_pos = self.pos;
            if cfg.block_len > 1 {
                self.block_pos = (self.block_pos + 1) % cfg.block_len;
            }
        }
        out
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Availability {
    pub available: u64,
    pub unavailable: u64,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Oracle {
    pub correct: Availability,
    pub incorrect: Availability,
    pub no_estimate: Availability,
}

/// Accumulated / reported metrics. Everything is an integer; `*_pm` are permille.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Metrics {
    pub ticks: u32,
    pub invaders: u32,
    /// Loss-of-reception episodes: a stream had no live bearer at all (hard down).
    pub lor_events: u64,
    pub pinned_ticks: u64,
    pub pinned_hard_down_ticks: u64,
    pub pinned_equivocation_ticks: u64,
    pub pinned_pm: u64,
    pub gaps_opened: u64,
    pub gaps_healed: u64,
    pub heal_rate_pm: u64,
    pub mean_heal_ticks_x10: u64,
    pub blocks_invalidated: u64,
    pub integrity_faults: u64,
    pub epoch_transitions: u64,
    pub fresh_pm: u64,
    pub mean_staleness_x100: u64,
    /// Mean absolute error over stream-ticks with state; None until the first observation.
    pub mean_pos_error_x100: Option<u64>,
    pub oracle: Oracle,
    pub state_ticks: [u64; 5],
    pub frames_sent: u64,
    pub frames_delivered: u64,
    pub frames_in: u64,
    pub silent_drops: u64,
    pub dups_merged: u64,
}

fn pm(num: u64, den: u64, empty: u64) -> u64 {
    (num * 1000).checked_div(den).unwrap_or(empty)
}

fn pct1(v: u64) -> String {
    format!("{}.{}%", v / 10, v % 10)
}

impl Metrics {
    pub fn render(&self) -> String {
        let mut o = String::new();
        let mut kv = |k: &str, v: String| o.push_str(&format!("{k:<24}{v}\n"));
        kv("ticks", self.ticks.to_string());
        kv("invaders", self.invaders.to_string());
        kv("lor_events", self.lor_events.to_string());
        kv("pinned_duration_ticks", self.pinned_ticks.to_string());
        kv("  hard_down", self.pinned_hard_down_ticks.to_string());
        kv("  equivocation", self.pinned_equivocation_ticks.to_string());
        kv("pinned_fraction", pct1(self.pinned_pm));
        kv("gaps_opened", self.gaps_opened.to_string());
        kv("gaps_healed", self.gaps_healed.to_string());
        kv("heal_rate", pct1(self.heal_rate_pm));
        kv("mean_heal_ticks", format!("{}.{}", self.mean_heal_ticks_x10 / 10, self.mean_heal_ticks_x10 % 10));
        kv("blocks_invalidated", self.blocks_invalidated.to_string());
        kv("integrity_faults", self.integrity_faults.to_string());
        kv("epoch_transitions", self.epoch_transitions.to_string());
        kv("freshness", pct1(self.fresh_pm));
        kv("mean_staleness_ticks", format!("{}.{:02}", self.mean_staleness_x100 / 100, self.mean_staleness_x100 % 100));
        kv(
            "mean_pos_error",
            match self.mean_pos_error_x100 {
                Some(v) => format!("{}.{:02}", v / 100, v % 100),
                None => "unavailable".into(),
            },
        );
        kv("oracle_invader_ticks", format!("{:>12}{:>14}", "available", "unavailable"));
        for (label, row) in [
            ("  correct", self.oracle.correct),
            ("  incorrect", self.oracle.incorrect),
            ("  no_estimate", self.oracle.no_estimate),
        ] {
            kv(label, format!("{:>12}{:>14}", row.available, row.unavailable));
        }
        kv(
            "state_ticks",
            format!(
                "tracking={} degraded={} pinned={} resync={}",
                self.state_ticks[0],
                self.state_ticks[1],
                self.state_ticks[2] + self.state_ticks[3],
                self.state_ticks[4]
            ),
        );
        kv("frames_sent", self.frames_sent.to_string());
        kv("frames_delivered", self.frames_delivered.to_string());
        kv("silent_drops", self.silent_drops.to_string());
        kv("dups_merged", self.dups_merged.to_string());
        o
    }
}

/// Timeline state codes.
pub const TL_TRACKING: u8 = 0;
pub const TL_DEGRADED: u8 = 1;
pub const TL_PIN_HARD: u8 = 2;
pub const TL_PIN_EQUIV: u8 = 3;
pub const TL_RESYNC: u8 = 4;

#[derive(Clone, Debug)]
pub struct Report {
    pub seed: u32,
    pub ticks: u32,
    pub events: Vec<Event>,
    pub metrics: Metrics,
    /// [invader][tick] -> TL_* code
    pub timeline: Vec<Vec<u8>>,
    /// [bearer][tick] -> most severe active fault kind
    pub fault_strip: Vec<Vec<Option<FaultKind>>>,
    pub bearer_names: Vec<&'static str>,
    pub log_hash: u32,
}

impl Report {
    pub fn event_log(&self) -> String {
        let mut s = String::new();
        for e in &self.events {
            s.push_str(&e.line());
            s.push('\n');
        }
        s
    }
}

#[derive(Default)]
struct Acc {
    oracle: Oracle,
    state_ticks: [u64; 5],
    pinned_hd: u64,
    pinned_eq: u64,
    fresh: u64,
    stale_sum: u64,
    err_sum: u64,
    err_n: u64,
    samples: u64,
}

pub struct Sim {
    pub cfg: SimConfig,
    pub schedule: Schedule,
    keys: KeyTable,
    pub invaders: Vec<Invader>,
    pub bearers: Vec<Bearer>,
    pub arb: Arbitrator,
    pub t: u32,
    acc: Acc,
    // Ground truth by invader and represented tick, independent of emitted frames.
    truth: Vec<Vec<(i32, i32, u16)>>,
    pub timeline: Vec<Vec<u8>>,
    pub fault_strip: Vec<Vec<Option<FaultKind>>>,
    want: Vec<Option<(u8, u32)>>,
    last_cmd: Vec<Option<u32>>,
    /// Actions applied so far (scheduled + live commands) as (tick, action): lets a UI replay a run.
    pub action_log: Vec<(u32, Action)>,
    pub last_delivered: Option<(usize, [u8; 34])>,
}

impl Sim {
    pub fn new(cfg: SimConfig, schedule: Schedule) -> Self {
        let keys = KeyTable::new(cfg.seed);
        let invaders = (1..=cfg.invaders).map(|i| Invader::new(cfg.seed, i)).collect();
        let bearers: Vec<Bearer> =
            cfg.bearers.iter().enumerate().map(|(i, p)| Bearer::new(cfg.seed, i, *p)).collect();
        let arb = Arbitrator::new(cfg.arb.clone(), keys.clone(), cfg.invaders, cfg.bearers.len());
        let n = cfg.invaders as usize;
        let nb = cfg.bearers.len();
        Sim {
            timeline: vec![Vec::new(); n],
            truth: vec![Vec::new(); n],
            fault_strip: vec![Vec::new(); nb],
            want: vec![None; n],
            last_cmd: vec![None; n],
            action_log: Vec::new(),
            last_delivered: None,
            cfg,
            schedule,
            keys,
            invaders,
            bearers,
            arb,
            t: 0,
            acc: Acc::default(),
        }
    }

    pub fn done(&self) -> bool {
        self.t >= self.cfg.ticks
    }

    fn active_on(&self, bearer: usize, t: u32) -> Vec<FaultKind> {
        self.schedule.faults.iter().filter(|f| f.bearer == bearer && f.active(t)).map(|f| f.kind).collect()
    }

    /// Apply an operator command / scheduled action *now*.
    pub fn apply(&mut self, action: Action, auto: bool) {
        let t = self.t;
        let (inv, what) = match action {
            Action::Reboot { invader } => (invader, "reboot"),
            Action::Snapshot { invader } => (invader, "request_snapshot"),
            Action::Resync { invader } => (invader, "request_resync"),
        };
        if inv == 0 || inv as usize > self.invaders.len() {
            return;
        }
        let i = inv as usize - 1;
        match action {
            Action::Reboot { .. } => {
                self.invaders[i].boot();
                let epoch = self.invaders[i].epoch;
                self.arb.log.events.push(Event { t, invader: inv, kind: EventKind::Reboot { epoch } });
            }
            Action::Snapshot { .. } | Action::Resync { .. } => {
                // commands are rate limited per invader (cooldown 10 ticks)
                if let Some(l) = self.last_cmd[i] {
                    if t < l + 10 {
                        return;
                    }
                }
                self.last_cmd[i] = Some(t);
                self.invaders[i].snap_due = true;
                if matches!(action, Action::Resync { .. }) {
                    self.invaders[i].resync_left = self.invaders[i].resync_left.max(1);
                }
                self.arb.log.events.push(Event { t, invader: inv, kind: EventKind::Command { what, auto } });
            }
        }
        if !auto {
            self.action_log.push((t, action));
        }
    }

    fn auto_operator(&mut self) {
        let t = self.t;
        for i in 0..self.invaders.len() {
            let s = &self.arb.streams[i];
            let need = if s.epoch.is_none() || (s.state == StreamState::Pinned && s.pin == Some(PinCause::Equivocation)) {
                Some((2u8, 12u32))
            } else if s.gap_open {
                Some((1u8, 6u32))
            } else {
                None
            };
            match (need, self.want[i]) {
                (Some((k, _)), Some((pk, _))) if k == pk => {}
                (Some((k, _)), _) => self.want[i] = Some((k, t)),
                (None, _) => self.want[i] = None,
            }
            if let (Some((k, wait)), Some((_, since))) = (need, self.want[i]) {
                if t - since >= wait {
                    let id = (i + 1) as u16;
                    let a = if k == 2 { Action::Resync { invader: id } } else { Action::Snapshot { invader: id } };
                    self.apply(a, true);
                    self.want[i] = Some((k, t));
                }
            }
        }
    }

    pub fn step(&mut self) {
        if self.done() {
            return;
        }
        let t = self.t;
        // 1. fault window edges + scheduled actions
        for f in self.schedule.faults.clone() {
            if f.start == t {
                self.arb.log.events.push(Event {
                    t,
                    invader: 0,
                    kind: EventKind::FaultStart { bearer: f.bearer, kind: f.kind.label() },
                });
            }
            if f.end == t {
                self.arb.log.events.push(Event {
                    t,
                    invader: 0,
                    kind: EventKind::FaultEnd { bearer: f.bearer, kind: f.kind.label() },
                });
            }
        }
        let due: Vec<Action> = self.schedule.actions.iter().filter(|(at, _)| *at == t).map(|(_, a)| *a).collect();
        for a in due {
            self.apply(a, false);
        }
        if self.cfg.auto_operator {
            self.auto_operator();
        }
        // 2. invaders emit, routed onto bearers
        let actives: Vec<Vec<FaultKind>> = (0..self.bearers.len()).map(|b| self.active_on(b, t)).collect();
        for i in 0..self.invaders.len() {
            let frames = self.invaders[i].step(t, &self.cfg);
            for f in frames {
                let bytes = self.keys.encode(&f);
                for b in 0..self.bearers.len() {
                    if self.cfg.routes.get(i).and_then(|r| r.get(b)).copied().unwrap_or(false) {
                        self.bearers[b].send(t, bytes, &actives[b], &self.keys);
                    }
                }
            }
        }
        // 3. bearers deliver to the arbitrator
        for b in 0..self.bearers.len() {
            let blackhole = actives[b].iter().any(|k| matches!(k, FaultKind::Blackhole));
            let throttle = actives[b]
                .iter()
                .filter_map(|k| if let FaultKind::Throttle { rate } = k { Some(*rate) } else { None })
                .min();
            for bytes in self.bearers[b].deliver(t, blackhole, throttle) {
                self.last_delivered = Some((b, bytes));
                self.arb.ingest(t, b, &bytes);
            }
        }
        // 4. arbitrator clock
        self.arb.tick(t);
        // 5. metrics
        self.sample(t, &actives);
        self.t += 1;
    }

    fn sample(&mut self, t: u32, actives: &[Vec<FaultKind>]) {
        for (i, s) in self.arb.streams.iter().enumerate() {
            let code = match (s.state, s.pin) {
                (StreamState::Tracking, _) => TL_TRACKING,
                (StreamState::Degraded, _) => TL_DEGRADED,
                (StreamState::Pinned, Some(PinCause::Equivocation)) => TL_PIN_EQUIV,
                (StreamState::Pinned, _) => TL_PIN_HARD,
                (StreamState::Resync, _) => TL_RESYNC,
            };
            self.timeline[i].push(code);
            self.acc.state_ticks[code as usize] += 1;
            if code == TL_PIN_HARD {
                self.acc.pinned_hd += 1;
            }
            if code == TL_PIN_EQUIV {
                self.acc.pinned_eq += 1;
            }
            let stale = if s.have_state { (t - s.state_ts).min(STALE_CAP) } else { STALE_CAP };
            self.acc.stale_sum += stale as u64;
            if stale <= self.cfg.fresh_threshold {
                self.acc.fresh += 1;
            }
            self.acc.samples += 1;
            let inv = &self.invaders[i];
            self.truth[i].push((inv.pos, inv.vel, inv.origin));
            let row = if !s.have_state {
                &mut self.acc.oracle.no_estimate
            } else {
                self.acc.err_sum += (inv.pos - s.pos).unsigned_abs() as u64;
                self.acc.err_n += 1;
                if self.truth[i][s.state_ts as usize] == (s.pos, i32::from(s.vel), s.origin) {
                    &mut self.acc.oracle.correct
                } else {
                    &mut self.acc.oracle.incorrect
                }
            };
            // Availability requires applied state within the freshness threshold, not truth agreement.
            if s.have_state && t - s.state_ts <= self.cfg.fresh_threshold {
                row.available += 1;
            } else {
                row.unavailable += 1;
            }
        }
        for (b, act) in actives.iter().enumerate() {
            self.fault_strip[b].push(act.iter().copied().min_by_key(|k| k.severity()));
        }
    }

    pub fn metrics(&self) -> Metrics {
        let c = &self.arb.log.c;
        let a = &self.acc;
        let mut m = Metrics {
            ticks: self.t,
            invaders: self.cfg.invaders as u32,
            lor_events: c.lor_events,
            pinned_hard_down_ticks: a.pinned_hd,
            pinned_equivocation_ticks: a.pinned_eq,
            pinned_ticks: a.pinned_hd + a.pinned_eq,
            gaps_opened: c.gaps_opened,
            gaps_healed: c.gaps_healed,
            blocks_invalidated: c.blocks_invalidated,
            integrity_faults: c.integrity_faults,
            epoch_transitions: c.epoch_transitions,
            oracle: a.oracle,
            state_ticks: a.state_ticks,
            frames_sent: self.bearers.iter().map(|b| b.stats.sent).sum(),
            frames_delivered: self.bearers.iter().map(|b| b.stats.delivered).sum(),
            frames_in: c.frames_in,
            silent_drops: c.silent_drops,
            dups_merged: c.dups_merged,
            ..Default::default()
        };
        m.pinned_pm = pm(m.pinned_ticks, a.samples, 0);
        m.heal_rate_pm = pm(m.gaps_healed, m.gaps_opened, 1000);
        m.mean_heal_ticks_x10 = (c.heal_ticks * 10).checked_div(c.gaps_healed).unwrap_or(0);
        m.fresh_pm = pm(a.fresh, a.samples, 0);
        m.mean_staleness_x100 = (a.stale_sum * 100).checked_div(a.samples).unwrap_or(0);
        m.mean_pos_error_x100 = (a.err_sum * 100).checked_div(a.err_n);
        m
    }

    pub fn log_hash(&self) -> u32 {
        let mut s = String::new();
        for e in self.arb.events() {
            s.push_str(&e.line());
            s.push('\n');
        }
        fnv32(s.as_bytes())
    }

    pub fn run(mut self) -> Report {
        while !self.done() {
            self.step();
        }
        self.report()
    }

    pub fn report(&self) -> Report {
        Report {
            seed: self.cfg.seed,
            ticks: self.t,
            events: self.arb.events().to_vec(),
            metrics: self.metrics(),
            timeline: self.timeline.clone(),
            fault_strip: self.fault_strip.clone(),
            bearer_names: self.cfg.bearers.iter().map(|b| b.name).collect(),
            log_hash: self.log_hash(),
        }
    }
}

/// Convenience: run a scenario from a config + schedule.
pub fn run(cfg: SimConfig, schedule: Schedule) -> Report {
    Sim::new(cfg, schedule).run()
}
