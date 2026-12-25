//! The arbitrator: merges every bearer into one clean state stream per invader.
//!
//! Per-invader stream state machine:
//!
//! ```text
//!            gap expired / block incomplete
//!   TRACKING ─────────────────────────────▶ DEGRADED ──(N consecutive valid recovery frames,
//!      ▲                                       │ ▲        no open gap, hysteresis)──▶ TRACKING
//!      │                                       │ └──── bearer_restored ──── PINNED(hard down)
//!      │  N valid frames after resync          ▼
//!    RESYNC ◀── authenticated SNAPSHOT+resync ── PINNED(equivocation)
//! ```
//!
//! Rules implemented here (every invalid frame is dropped *silently and uniformly*:
//! one shared counter, no event, no per-reason side channel):
//! * bad length / version / type / flags / origin / tag            -> silent drop
//! * heartbeat: refreshes bearer liveness only, own seq space, never creates a gap
//! * epoch transition: only via authenticated SNAPSHOT with `snapshot_resync`
//!   (never a bare STATE); retired epochs can never come back (replay guard)
//! * equivocation (same invader/epoch/seq, valid tag, different payload): PIN at once
//! * stale snapshot (same epoch, seq <= last emitted): silent drop
//! * blocks (BEGIN..END on consecutive seqs) are applied atomically or not at all
//! * hard down (no live bearer): PINNED, state frozen, LOR counted

use crate::wire::{Frame, FrameType, KeyTable, Marker, Payload};
use std::collections::BTreeMap;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StreamState {
    Tracking,
    Degraded,
    Pinned,
    Resync,
}

impl StreamState {
    pub fn name(self) -> &'static str {
        match self {
            StreamState::Tracking => "TRACKING",
            StreamState::Degraded => "DEGRADED",
            StreamState::Pinned => "PINNED",
            StreamState::Resync => "RESYNC",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PinCause {
    HardDown,
    Equivocation,
}

#[derive(Clone, Debug)]
pub struct ArbConfig {
    /// N consecutive valid recovery frames needed for DEGRADED/RESYNC -> TRACKING.
    pub recovery_n: u32,
    /// Ticks a hole / incomplete block may stall the stream before it is declared lost.
    pub gap_window: u32,
    /// A bearer is live if a fresh valid frame (state/snapshot/heartbeat) arrived within this many ticks.
    pub liveness_timeout: u32,
    /// How many recent seqs are remembered for duplicate / equivocation detection.
    pub history: u32,
}

impl Default for ArbConfig {
    fn default() -> Self {
        ArbConfig { recovery_n: 4, gap_window: 8, liveness_timeout: 12, history: 64 }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum EventKind {
    Transition { from: StreamState, to: StreamState, cause: &'static str },
    GapOpened { expected: u32, got: u32 },
    GapHealed { by: &'static str, ticks: u32 },
    BlocksInvalidated { blocks: u32, frames: u32 },
    IntegrityFault { epoch: u32, seq: u32 },
    EpochAccepted { old: Option<u32>, new: u32 },
    LorStart,
    LorEnd { ticks: u32 },
    BearerLive { bearer: usize, live: bool },
    FaultStart { bearer: usize, kind: String },
    FaultEnd { bearer: usize, kind: String },
    Reboot { epoch: u32 },
    Command { what: &'static str, auto: bool },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Event {
    pub t: u32,
    /// 0 = fleet / bearer level event.
    pub invader: u16,
    pub kind: EventKind,
}

impl Event {
    pub fn line(&self) -> String {
        let head = format!("t={:06} inv={:02}", self.t, self.invader);
        let body = match &self.kind {
            EventKind::Transition { from, to, cause } => {
                format!("TRANSITION {}->{} cause={}", from.name(), to.name(), cause)
            }
            EventKind::GapOpened { expected, got } => format!("GAP_OPENED expected={expected} got={got}"),
            EventKind::GapHealed { by, ticks } => format!("GAP_HEALED by={by} after={ticks}"),
            EventKind::BlocksInvalidated { blocks, frames } => {
                format!("BLOCKS_INVALIDATED blocks={blocks} frames={frames}")
            }
            EventKind::IntegrityFault { epoch, seq } => {
                format!("INTEGRITY_FAULT equivocation epoch={epoch:08x} seq={seq}")
            }
            EventKind::EpochAccepted { old, new } => match old {
                Some(o) => format!("EPOCH_ACCEPTED {o:08x}->{new:08x}"),
                None => format!("EPOCH_ACCEPTED none->{new:08x}"),
            },
            EventKind::LorStart => "LOR_START".to_string(),
            EventKind::LorEnd { ticks } => format!("LOR_END after={ticks}"),
            EventKind::BearerLive { bearer, live } => {
                format!("BEARER {} {}", bearer, if *live { "LIVE" } else { "DOWN" })
            }
            EventKind::FaultStart { bearer, kind } => format!("FAULT_START bearer={bearer} {kind}"),
            EventKind::FaultEnd { bearer, kind } => format!("FAULT_END bearer={bearer} {kind}"),
            EventKind::Reboot { epoch } => format!("REBOOT new_epoch={epoch:08x}"),
            EventKind::Command { what, auto } => {
                format!("COMMAND {} by={}", what, if *auto { "auto" } else { "operator" })
            }
        };
        format!("{head} {body}")
    }
}

#[derive(Clone, Debug, Default)]
pub struct Counters {
    pub frames_in: u64,
    /// Single uniform counter for every kind of silently dropped frame.
    pub silent_drops: u64,
    /// Valid, identical redundant copies merged away (the point of multi-bearer).
    pub dups_merged: u64,
    pub frames_emitted: u64,
    pub frames_discarded: u64,
    pub gaps_opened: u64,
    pub gaps_healed: u64,
    pub heal_ticks: u64,
    pub blocks_invalidated: u64,
    pub integrity_faults: u64,
    pub epoch_transitions: u64,
    pub lor_events: u64,
}

/// One emitted (applied) frame, kept as an audit trace for the invariants.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Emitted {
    pub invader: u16,
    pub seq: u32,
    pub ftype: FrameType,
    pub marker: Marker,
}

#[derive(Clone, Debug, Default)]
pub struct Log {
    pub events: Vec<Event>,
    pub c: Counters,
    pub trace: Vec<Emitted>,
}

impl Log {
    fn ev(&mut self, t: u32, invader: u16, kind: EventKind) {
        self.events.push(Event { t, invader, kind });
    }
}

#[derive(Clone, Debug)]
pub struct Stream {
    pub id: u16,
    pub state: StreamState,
    pub pin: Option<PinCause>,
    pub epoch: Option<u32>,
    retired: Vec<u32>,
    pub emitted_seq: u32,
    // clean, arbitrated state
    pub pos: i32,
    pub vel: i16,
    pub state_ts: u32,
    pub origin: u16,
    pub have_state: bool,
    // reassembly
    pending: BTreeMap<u32, Frame>,
    seen: BTreeMap<u32, Payload>,
    stall_since: Option<u32>,
    stall_base: u32,
    gap_started: Option<u32>,
    /// A gap was declared lost; only a newer snapshot can heal it.
    pub gap_open: bool,
    pub recovery: u32,
    // liveness
    last_seen: Vec<Option<u32>>,
    pub live: Vec<bool>,
    hb: Vec<Option<(u32, u32)>>,
    pub lor_open: Option<u32>,
}

impl Stream {
    fn new(id: u16, bearers: usize) -> Self {
        Stream {
            id,
            state: StreamState::Resync,
            pin: None,
            epoch: None,
            retired: Vec::new(),
            emitted_seq: 0,
            pos: 0,
            vel: 0,
            state_ts: 0,
            origin: 0,
            have_state: false,
            pending: BTreeMap::new(),
            seen: BTreeMap::new(),
            stall_since: None,
            stall_base: 0,
            gap_started: None,
            gap_open: false,
            recovery: 0,
            last_seen: vec![None; bearers],
            live: vec![false; bearers],
            hb: vec![None; bearers],
            lor_open: None,
        }
    }

    pub fn pending_len(&self) -> usize {
        self.pending.len()
    }

    fn transition(&mut self, t: u32, to: StreamState, cause: &'static str, log: &mut Log) {
        if self.state == to {
            return;
        }
        log.ev(t, self.id, EventKind::Transition { from: self.state, to, cause });
        self.state = to;
    }

    fn drop_silent(&self, log: &mut Log) {
        log.c.silent_drops += 1;
    }

    /// Refresh bearer liveness. Only *fresh* frames count (the timestamp is covered by
    /// the tag), so replaying an old frame cannot keep a dead bearer "alive".
    fn touch(&mut self, t: u32, b: usize, ts: u32, cfg: &ArbConfig, log: &mut Log) {
        if t.saturating_sub(ts) > cfg.liveness_timeout {
            return;
        }
        self.last_seen[b] = Some(t);
        if let Some(s) = self.lor_open.take() {
            log.ev(t, self.id, EventKind::LorEnd { ticks: t - s });
        }
        if self.state == StreamState::Pinned && self.pin == Some(PinCause::HardDown) {
            self.pin = None;
            self.recovery = 0;
            self.transition(t, StreamState::Degraded, "bearer_restored", log);
        }
    }

    pub fn on_frame(&mut self, t: u32, b: usize, f: Frame, cfg: &ArbConfig, log: &mut Log) {
        match f.ftype {
            FrameType::Heartbeat => self.on_heartbeat(t, b, f, cfg, log),
            FrameType::State => self.on_state(t, b, f, cfg, log),
            FrameType::Snapshot => self.on_snapshot(t, b, f, cfg, log),
        }
    }

    fn on_heartbeat(&mut self, t: u32, b: usize, f: Frame, cfg: &ArbConfig, log: &mut Log) {
        if self.epoch != Some(f.epoch) {
            return self.drop_silent(log);
        }
        if let Some((e, s)) = self.hb[b] {
            if e == f.epoch && f.seq <= s {
                return self.drop_silent(log);
            }
        }
        self.hb[b] = Some((f.epoch, f.seq));
        self.touch(t, b, f.ts, cfg, log);
    }

    fn pinned_equivocation(&self) -> bool {
        self.state == StreamState::Pinned && self.pin == Some(PinCause::Equivocation)
    }

    fn on_state(&mut self, t: u32, b: usize, f: Frame, cfg: &ArbConfig, log: &mut Log) {
        // Epoch transitions are never accepted from a bare STATE.
        if self.epoch != Some(f.epoch) {
            return self.drop_silent(log);
        }
        if self.pinned_equivocation() {
            self.touch(t, b, f.ts, cfg, log);
            return self.drop_silent(log);
        }
        if let Some(prev) = self.seen.get(&f.seq) {
            if *prev != f.payload() {
                return self.pin_equivocation(t, f.epoch, f.seq, log);
            }
            log.c.dups_merged += 1;
            return self.touch(t, b, f.ts, cfg, log);
        }
        if f.seq <= self.emitted_seq {
            // stale: older than everything we still remember
            self.touch(t, b, f.ts, cfg, log);
            return self.drop_silent(log);
        }
        self.remember(&f, cfg);
        self.touch(t, b, f.ts, cfg, log);
        if self.gap_open {
            // cannot integrate deltas across a lost gap; wait for a snapshot
            log.c.frames_discarded += 1;
            return;
        }
        self.pending.insert(f.seq, f);
        self.pump(t, cfg, log);
        self.evaluate(t, cfg, log);
    }

    fn remember(&mut self, f: &Frame, cfg: &ArbConfig) {
        self.seen.insert(f.seq, f.payload());
        let floor = self.emitted_seq.saturating_sub(cfg.history);
        let keep = self.seen.split_off(&floor);
        self.seen = keep;
    }

    fn on_snapshot(&mut self, t: u32, b: usize, f: Frame, cfg: &ArbConfig, log: &mut Log) {
        if self.epoch != Some(f.epoch) {
            // epoch transition: authenticated SNAPSHOT with snapshot_resync only
            if !f.resync || self.retired.contains(&f.epoch) {
                return self.drop_silent(log);
            }
            return self.accept_epoch(t, b, f, cfg, log);
        }
        if self.pinned_equivocation() && !f.resync {
            self.touch(t, b, f.ts, cfg, log);
            return self.drop_silent(log);
        }
        if let Some(prev) = self.seen.get(&f.seq) {
            if *prev != f.payload() {
                return self.pin_equivocation(t, f.epoch, f.seq, log);
            }
            log.c.dups_merged += 1;
            return self.touch(t, b, f.ts, cfg, log);
        }
        if f.seq <= self.emitted_seq {
            // stale snapshot: silent drop, no state change, no event
            self.touch(t, b, f.ts, cfg, log);
            return self.drop_silent(log);
        }
        if self.pinned_equivocation() {
            // authenticated resync snapshot releases the integrity pin
            self.pin = None;
            self.recovery = 0;
            self.transition(t, StreamState::Resync, "resync_snapshot", log);
        }
        self.touch(t, b, f.ts, cfg, log);
        self.install(t, &f, cfg, log);
        self.pump(t, cfg, log);
        self.evaluate(t, cfg, log);
    }

    fn accept_epoch(&mut self, t: u32, b: usize, f: Frame, cfg: &ArbConfig, log: &mut Log) {
        let old = self.epoch;
        if let Some(o) = old {
            self.retired.push(o);
            if self.retired.len() > 8 {
                self.retired.remove(0);
            }
            log.c.epoch_transitions += 1;
        }
        log.ev(t, self.id, EventKind::EpochAccepted { old, new: f.epoch });
        self.epoch = Some(f.epoch);
        self.seen.clear();
        self.pending.clear();
        self.emitted_seq = 0;
        self.stall_base = 0;
        for h in self.hb.iter_mut() {
            *h = None;
        }
        self.pin = None;
        self.recovery = 0;
        let cause = if old.is_some() { "epoch_transition" } else { "initial_sync" };
        self.transition(t, StreamState::Resync, cause, log);
        self.touch(t, b, f.ts, cfg, log);
        self.install(t, &f, cfg, log);
        self.pump(t, cfg, log);
        self.evaluate(t, cfg, log);
    }

    /// Apply a snapshot: absolute position, jumps the seq forward, heals gaps.
    fn install(&mut self, t: u32, f: &Frame, cfg: &ArbConfig, log: &mut Log) {
        self.pos = f.pos as i32;
        self.vel = f.vel;
        self.state_ts = f.ts;
        self.origin = f.origin;
        self.have_state = true;
        self.emitted_seq = f.seq;
        self.remember(f, cfg);
        self.pending.retain(|&s, _| s > f.seq);
        log.c.frames_emitted += 1;
        log.trace.push(Emitted { invader: self.id, seq: f.seq, ftype: f.ftype, marker: f.marker });
        if self.gap_started.is_some() {
            self.heal(t, "snapshot", log);
        }
        self.gap_open = false;
        self.stall_since = None;
        self.stall_base = f.seq;
        self.recovery += 1;
    }

    fn pin_equivocation(&mut self, t: u32, epoch: u32, seq: u32, log: &mut Log) {
        log.c.integrity_faults += 1;
        log.ev(t, self.id, EventKind::IntegrityFault { epoch, seq });
        self.pending.clear();
        self.stall_since = None;
        self.stall_base = self.emitted_seq;
        self.pin = Some(PinCause::Equivocation);
        self.recovery = 0;
        self.transition(t, StreamState::Pinned, "equivocation", log);
    }

    fn heal(&mut self, t: u32, by: &'static str, log: &mut Log) {
        let ticks = t - self.gap_started.unwrap_or(t);
        log.c.gaps_healed += 1;
        log.c.heal_ticks += ticks as u64;
        log.ev(t, self.id, EventKind::GapHealed { by, ticks });
        self.gap_started = None;
    }

    fn apply(&mut self, f: &Frame, log: &mut Log) {
        self.pos = self.pos.saturating_add(f.pos as i32);
        self.vel = f.vel;
        self.state_ts = f.ts;
        self.origin = f.origin;
        self.emitted_seq = f.seq;
        self.have_state = true;
        self.recovery += 1;
        log.c.frames_emitted += 1;
        log.trace.push(Emitted { invader: self.id, seq: f.seq, ftype: f.ftype, marker: f.marker });
    }

    /// Release in-order frames. Blocks are emitted atomically (all of BEGIN..END or nothing).
    fn pump(&mut self, t: u32, cfg: &ArbConfig, log: &mut Log) {
        loop {
            let next = self.emitted_seq + 1;
            let marker = match self.pending.get(&next) {
                Some(h) => h.marker,
                None => break,
            };
            match marker {
                Marker::None => {
                    let f = self.pending.remove(&next).unwrap();
                    self.apply(&f, log);
                }
                Marker::Begin => {
                    let mut end = None;
                    let mut s = next + 1;
                    while let Some(g) = self.pending.get(&s) {
                        match g.marker {
                            Marker::Mid => s += 1,
                            Marker::End => {
                                end = Some(s);
                                break;
                            }
                            _ => break,
                        }
                    }
                    match end {
                        Some(e) => {
                            for q in next..=e {
                                let f = self.pending.remove(&q).unwrap();
                                self.apply(&f, log);
                            }
                        }
                        None => break, // incomplete block: wait, never apply partially
                    }
                }
                Marker::Mid | Marker::End => {
                    // orphaned remnant of a block whose BEGIN was never applied
                    let mut n = 0u32;
                    let mut s = next;
                    while let Some(g) = self.pending.get(&s) {
                        let m = g.marker;
                        if m != Marker::Mid && m != Marker::End {
                            break;
                        }
                        self.pending.remove(&s);
                        n += 1;
                        s += 1;
                        if m == Marker::End {
                            break;
                        }
                    }
                    self.lose(t, "block_orphan", 1, n, cfg, log);
                    return;
                }
            }
        }
        self.bookkeep(t, log);
    }

    fn bookkeep(&mut self, t: u32, log: &mut Log) {
        if self.emitted_seq != self.stall_base {
            // progress: a counted (not yet lost) hole has been filled
            if self.gap_started.is_some() && !self.gap_open {
                self.heal(t, "fill", log);
            }
            self.stall_since = None;
            self.stall_base = self.emitted_seq;
        }
        if self.pending.is_empty() {
            self.stall_since = None;
            if self.gap_started.is_some() && !self.gap_open {
                self.heal(t, "fill", log);
            }
            return;
        }
        if self.stall_since.is_none() {
            self.stall_since = Some(t);
        }
        let max = *self.pending.keys().next_back().unwrap();
        let hole = self.pending.len() as u32 != max - self.emitted_seq;
        if hole && self.gap_started.is_none() {
            let got = *self.pending.keys().next().unwrap();
            log.c.gaps_opened += 1;
            log.ev(t, self.id, EventKind::GapOpened { expected: self.emitted_seq + 1, got });
            self.gap_started = Some(t);
        }
    }

    /// Declare the stall lost: invalidate everything pending atomically, wait for a snapshot.
    fn lose(&mut self, t: u32, cause: &'static str, extra_blocks: u32, extra_frames: u32, _cfg: &ArbConfig, log: &mut Log) {
        let mut blocks = extra_blocks;
        let mut frames = extra_frames;
        for f in self.pending.values() {
            frames += 1;
            if f.marker == Marker::Begin {
                blocks += 1;
            }
        }
        if self.gap_started.is_none() {
            let got = self.pending.keys().next().copied().unwrap_or(self.emitted_seq + 1);
            log.c.gaps_opened += 1;
            log.ev(t, self.id, EventKind::GapOpened { expected: self.emitted_seq + 1, got });
            self.gap_started = Some(t);
        }
        if frames > 0 {
            log.c.blocks_invalidated += blocks as u64;
            log.c.frames_discarded += frames as u64;
            log.ev(t, self.id, EventKind::BlocksInvalidated { blocks, frames });
        }
        self.pending.clear();
        self.stall_since = None;
        self.gap_open = true;
        self.recovery = 0;
        if self.state == StreamState::Tracking {
            self.transition(t, StreamState::Degraded, cause, log);
        }
    }

    /// DEGRADED/RESYNC -> TRACKING once N consecutive valid recovery frames were applied.
    fn evaluate(&mut self, t: u32, cfg: &ArbConfig, log: &mut Log) {
        if matches!(self.state, StreamState::Degraded | StreamState::Resync)
            && self.pin.is_none()
            && !self.gap_open
            && self.epoch.is_some()
            && self.recovery >= cfg.recovery_n
        {
            self.transition(t, StreamState::Tracking, "recovered", log);
        }
    }

    pub fn live_count(&self) -> usize {
        self.live.iter().filter(|l| **l).count()
    }

    fn tick(&mut self, t: u32, cfg: &ArbConfig, log: &mut Log) {
        // 1. stalled hole / incomplete block that outlived the window
        if let Some(s) = self.stall_since {
            if !self.pending.is_empty() && t - s >= cfg.gap_window {
                let max = *self.pending.keys().next_back().unwrap();
                let hole = self.pending.len() as u32 != max - self.emitted_seq;
                self.lose(t, if hole { "gap_expired" } else { "block_incomplete" }, 0, 0, cfg, log);
            }
        }
        // 2. liveness + hard down
        if self.epoch.is_none() {
            return;
        }
        let mut live = 0;
        for b in 0..self.live.len() {
            let now = self.last_seen[b].map_or(false, |ls| t.saturating_sub(ls) <= cfg.liveness_timeout);
            if now != self.live[b] {
                self.live[b] = now;
                log.ev(t, self.id, EventKind::BearerLive { bearer: b, live: now });
            }
            if now {
                live += 1;
            }
        }
        if live == 0 && self.lor_open.is_none() {
            self.lor_open = Some(t);
            log.c.lor_events += 1;
            log.ev(t, self.id, EventKind::LorStart);
            if self.state != StreamState::Pinned {
                self.pin = Some(PinCause::HardDown);
                self.recovery = 0;
                self.transition(t, StreamState::Pinned, "hard_down", log);
            }
        }
    }
}

pub struct Arbitrator {
    pub cfg: ArbConfig,
    keys: KeyTable,
    pub streams: Vec<Stream>,
    pub log: Log,
    bearers: usize,
}

impl Arbitrator {
    pub fn new(cfg: ArbConfig, keys: KeyTable, invaders: u16, bearers: usize) -> Self {
        Arbitrator {
            cfg,
            keys,
            streams: (1..=invaders).map(|i| Stream::new(i, bearers)).collect(),
            log: Log::default(),
            bearers,
        }
    }

    pub fn stream(&self, invader: u16) -> Option<&Stream> {
        if invader == 0 {
            return None;
        }
        self.streams.get(invader as usize - 1)
    }

    /// Feed one received radio frame. The bearer index is ingress metadata, not wire data.
    pub fn ingest(&mut self, t: u32, bearer: usize, bytes: &[u8]) {
        self.log.c.frames_in += 1;
        let f = match self.keys.decode(bytes) {
            Ok(f) => f,
            Err(_) => {
                self.log.c.silent_drops += 1;
                return;
            }
        };
        if bearer >= self.bearers || f.invader == 0 || f.invader as usize > self.streams.len() {
            self.log.c.silent_drops += 1;
            return;
        }
        let Arbitrator { cfg, streams, log, .. } = self;
        streams[f.invader as usize - 1].on_frame(t, bearer, f, cfg, log);
    }

    /// Advance the logical clock: stall timers, bearer liveness, hard-down detection.
    pub fn tick(&mut self, t: u32) {
        let Arbitrator { cfg, streams, log, .. } = self;
        for s in streams.iter_mut() {
            s.tick(t, cfg, log);
        }
    }

    pub fn events(&self) -> &[Event] {
        &self.log.events
    }

    /// Cheap fingerprint of the whole arbitrated state (for determinism checks).
    pub fn digest(&self) -> u64 {
        let mut h: u64 = 0xCBF2_9CE4_8422_2325;
        let mut mix = |v: u64| {
            h ^= v;
            h = h.wrapping_mul(0x0000_0100_0000_01B3);
        };
        for s in &self.streams {
            mix(s.state as u64);
            mix(s.emitted_seq as u64);
            mix(s.pos as i64 as u64);
            mix(s.vel as i64 as u64);
            mix(s.state_ts as u64);
            mix(s.epoch.unwrap_or(0) as u64);
            mix(s.recovery as u64);
            mix(s.gap_open as u64);
            mix(s.pending.len() as u64);
        }
        h
    }
}
