//! Fault injection: bearers + seeded fault schedule.
//!
//! Each bearer is an unreliable one-way pipe with a base latency and a base loss
//! rate. Scheduled faults (active on `start <= tick < end`) degrade it further:
//! `blackhole`, `drop`, `delay`, `reorder`, `dup`, `throttle`, `corrupt` and
//! `equivocate` (a compromised origin forging a same-seq/different-payload twin).
//!
//! Schedule text format (one directive per line, `#` starts a comment):
//! ```text
//! fault <start>..<end> <bearer> blackhole
//! fault <start>..<end> <bearer> drop <pct>
//! fault <start>..<end> <bearer> delay <ticks>
//! fault <start>..<end> <bearer> reorder <pct> <window>
//! fault <start>..<end> <bearer> dup <pct>
//! fault <start>..<end> <bearer> throttle <frames_per_tick>
//! fault <start>..<end> <bearer> corrupt <pct>
//! fault <start>..<end> <bearer> equivocate <pct>
//! reboot <tick> <invader>
//! cmd <tick> snapshot|resync <invader>
//! ```

use crate::rng::Rng;
use crate::wire::{sat_i16, Frame, FrameType, KeyTable, FRAME_LEN};
use std::collections::VecDeque;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FaultKind {
    Blackhole,
    Drop { pct: u32 },
    Delay { ticks: u32 },
    Reorder { pct: u32, window: u32 },
    Duplicate { pct: u32 },
    Throttle { rate: u32 },
    Corrupt { pct: u32 },
    Equivocate { pct: u32 },
}

impl FaultKind {
    pub fn label(&self) -> String {
        match *self {
            FaultKind::Blackhole => "blackhole".into(),
            FaultKind::Drop { pct } => format!("drop({pct}%)"),
            FaultKind::Delay { ticks } => format!("delay({ticks}t)"),
            FaultKind::Reorder { pct, window } => format!("reorder({pct}%,w{window})"),
            FaultKind::Duplicate { pct } => format!("dup({pct}%)"),
            FaultKind::Throttle { rate } => format!("throttle({rate}/t)"),
            FaultKind::Corrupt { pct } => format!("corrupt({pct}%)"),
            FaultKind::Equivocate { pct } => format!("equivocate({pct}%)"),
        }
    }

    /// One-letter code used by the terminal timeline.
    pub fn glyph(&self) -> char {
        match self {
            FaultKind::Blackhole => 'X',
            FaultKind::Equivocate { .. } => 'e',
            FaultKind::Corrupt { .. } => 'c',
            FaultKind::Throttle { .. } => 't',
            FaultKind::Drop { .. } => 'd',
            FaultKind::Delay { .. } => 'D',
            FaultKind::Reorder { .. } => 'r',
            FaultKind::Duplicate { .. } => '2',
        }
    }

    /// Lower = more severe (picked first when several faults overlap in a column).
    pub fn severity(&self) -> u8 {
        match self {
            FaultKind::Blackhole => 0,
            FaultKind::Equivocate { .. } => 1,
            FaultKind::Corrupt { .. } => 2,
            FaultKind::Throttle { .. } => 3,
            FaultKind::Drop { .. } => 4,
            FaultKind::Delay { .. } => 5,
            FaultKind::Reorder { .. } => 6,
            FaultKind::Duplicate { .. } => 7,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Fault {
    pub start: u32,
    pub end: u32,
    pub bearer: usize,
    pub kind: FaultKind,
}

impl Fault {
    pub fn active(&self, t: u32) -> bool {
        self.start <= t && t < self.end
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    Reboot { invader: u16 },
    Snapshot { invader: u16 },
    Resync { invader: u16 },
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Schedule {
    pub faults: Vec<Fault>,
    pub actions: Vec<(u32, Action)>,
}

impl Schedule {
    pub fn parse(text: &str) -> Result<Schedule, String> {
        let mut s = Schedule::default();
        for (ln, raw) in text.lines().enumerate() {
            let line = raw.split('#').next().unwrap_or("").trim();
            if line.is_empty() {
                continue;
            }
            let tok: Vec<&str> = line.split_whitespace().collect();
            let err = |m: &str| format!("line {}: {} ('{}')", ln + 1, m, line);
            let num = |i: usize| -> Result<u32, String> {
                tok.get(i)
                    .ok_or_else(|| err("missing argument"))?
                    .parse::<u32>()
                    .map_err(|_| err("expected a number"))
            };
            match tok[0] {
                "fault" => {
                    let range = tok.get(1).ok_or_else(|| err("missing range"))?;
                    let (a, b) = range.split_once("..").ok_or_else(|| err("range must be START..END"))?;
                    let start: u32 = a.parse().map_err(|_| err("bad range start"))?;
                    let end: u32 = b.parse().map_err(|_| err("bad range end"))?;
                    let bearer = num(2)? as usize;
                    let kind = match *tok.get(3).ok_or_else(|| err("missing fault kind"))? {
                        "blackhole" => FaultKind::Blackhole,
                        "drop" => FaultKind::Drop { pct: num(4)? },
                        "delay" => FaultKind::Delay { ticks: num(4)? },
                        "reorder" => FaultKind::Reorder { pct: num(4)?, window: num(5)? },
                        "dup" => FaultKind::Duplicate { pct: num(4)? },
                        "throttle" => FaultKind::Throttle { rate: num(4)? },
                        "corrupt" => FaultKind::Corrupt { pct: num(4)? },
                        "equivocate" => FaultKind::Equivocate { pct: num(4)? },
                        _ => return Err(err("unknown fault kind")),
                    };
                    s.faults.push(Fault { start, end, bearer, kind });
                }
                "reboot" => s.actions.push((num(1)?, Action::Reboot { invader: num(2)? as u16 })),
                "cmd" => {
                    let at = num(1)?;
                    let inv = num(3)? as u16;
                    match *tok.get(2).ok_or_else(|| err("missing command"))? {
                        "snapshot" => s.actions.push((at, Action::Snapshot { invader: inv })),
                        "resync" => s.actions.push((at, Action::Resync { invader: inv })),
                        _ => return Err(err("unknown command")),
                    }
                }
                _ => return Err(err("unknown directive")),
            }
        }
        Ok(s)
    }

    pub fn to_text(&self) -> String {
        let mut out = String::new();
        for f in &self.faults {
            let tail = match f.kind {
                FaultKind::Blackhole => "blackhole".to_string(),
                FaultKind::Drop { pct } => format!("drop {pct}"),
                FaultKind::Delay { ticks } => format!("delay {ticks}"),
                FaultKind::Reorder { pct, window } => format!("reorder {pct} {window}"),
                FaultKind::Duplicate { pct } => format!("dup {pct}"),
                FaultKind::Throttle { rate } => format!("throttle {rate}"),
                FaultKind::Corrupt { pct } => format!("corrupt {pct}"),
                FaultKind::Equivocate { pct } => format!("equivocate {pct}"),
            };
            out.push_str(&format!("fault {}..{} {} {}\n", f.start, f.end, f.bearer, tail));
        }
        for (t, a) in &self.actions {
            match a {
                Action::Reboot { invader } => out.push_str(&format!("reboot {t} {invader}\n")),
                Action::Snapshot { invader } => out.push_str(&format!("cmd {t} snapshot {invader}\n")),
                Action::Resync { invader } => out.push_str(&format!("cmd {t} resync {invader}\n")),
            }
        }
        out
    }

    /// Seeded schedule generator: `intensity` 1..=3 scales the number of faults.
    pub fn generate(seed: u32, ticks: u32, bearers: usize, invaders: u16, intensity: u32) -> Schedule {
        let mut rng = Rng::derive(seed, 0x5C4E, 0);
        let mut s = Schedule::default();
        let n = (ticks / 45).max(2) * intensity.max(1);
        for _ in 0..n {
            let bearer = rng.below(bearers as u32) as usize;
            let start = 10 + rng.below(ticks.saturating_sub(70).max(1));
            let dur = 15 + rng.below(56);
            let end = (start + dur).min(ticks);
            let kind = match rng.below(8) {
                0 => FaultKind::Blackhole,
                1 => FaultKind::Drop { pct: 30 + rng.below(61) },
                2 => FaultKind::Delay { ticks: 3 + rng.below(12) },
                3 => FaultKind::Reorder { pct: 20 + rng.below(41), window: 2 + rng.below(5) },
                4 => FaultKind::Duplicate { pct: 20 + rng.below(51) },
                5 => FaultKind::Throttle { rate: 1 + rng.below(2) },
                6 => FaultKind::Corrupt { pct: 20 + rng.below(51) },
                _ => FaultKind::Equivocate { pct: 10 + rng.below(21) },
            };
            s.faults.push(Fault { start, end, bearer, kind });
        }
        if ticks >= 240 {
            // a fleet-wide outage: every bearer blackholed => hard down (LOR)
            let start = ticks / 3 + rng.below(ticks / 6);
            let dur = 22 + rng.below(16);
            for b in 0..bearers {
                s.faults.push(Fault { start, end: (start + dur).min(ticks), bearer: b, kind: FaultKind::Blackhole });
            }
            // one invader reboots mid-run => epoch transition through SNAPSHOT+resync
            let at = ticks / 2 + rng.below(ticks / 5);
            s.actions.push((at, Action::Reboot { invader: 1 + rng.below(invaders as u32) as u16 }));
        }
        s.faults.sort_by_key(|f| (f.start, f.bearer, f.end));
        s
    }
}

/// Static description of a radio bearer.
#[derive(Clone, Copy, Debug)]
pub struct BearerProfile {
    pub name: &'static str,
    /// Base one-way latency in ticks.
    pub latency: u32,
    /// Base random loss in percent.
    pub base_loss_pct: u32,
}

pub const QUEUE_CAP: usize = 16;

#[derive(Clone, Debug, Default)]
pub struct BearerStats {
    pub sent: u64,
    pub delivered: u64,
    pub dropped: u64,
    pub duplicated: u64,
    pub corrupted: u64,
    pub forged: u64,
}

/// One unreliable bearer. Frames go in with `send`, come out of `deliver`.
#[derive(Clone, Debug)]
pub struct Bearer {
    pub profile: BearerProfile,
    rng: Rng,
    order: u64,
    in_flight: Vec<(u32, u64, [u8; FRAME_LEN])>,
    queue: VecDeque<[u8; FRAME_LEN]>,
    pub stats: BearerStats,
}

impl Bearer {
    pub fn new(seed: u32, index: usize, profile: BearerProfile) -> Self {
        Bearer {
            profile,
            rng: Rng::derive(seed, 0xBEA0, index as u32),
            order: 0,
            in_flight: Vec::new(),
            queue: VecDeque::new(),
            stats: BearerStats::default(),
        }
    }

    fn push(&mut self, deliver_at: u32, bytes: [u8; FRAME_LEN]) {
        self.order += 1;
        self.in_flight.push((deliver_at, self.order, bytes));
    }

    /// Offer a frame to the bearer at tick `t` with the faults currently active on it.
    pub fn send(&mut self, t: u32, bytes: [u8; FRAME_LEN], active: &[FaultKind], keys: &KeyTable) {
        self.stats.sent += 1;
        if active.iter().any(|k| matches!(k, FaultKind::Blackhole)) {
            self.stats.dropped += 1;
            return;
        }
        if self.rng.pct(self.profile.base_loss_pct) {
            self.stats.dropped += 1;
            return;
        }
        for k in active {
            if let FaultKind::Drop { pct } = *k {
                if self.rng.pct(pct) {
                    self.stats.dropped += 1;
                    return;
                }
            }
        }
        let mut delay = self.profile.latency;
        let mut bytes = bytes;
        let mut extra_copies: Vec<([u8; FRAME_LEN], u32)> = Vec::new();
        for k in active {
            match *k {
                FaultKind::Delay { ticks } => {
                    delay += ticks + self.rng.below(ticks / 2 + 1);
                }
                FaultKind::Reorder { pct, window } => {
                    if self.rng.pct(pct) {
                        delay += 1 + self.rng.below(window.max(1));
                    }
                }
                FaultKind::Corrupt { pct } => {
                    if self.rng.pct(pct) {
                        let bit = self.rng.below(FRAME_LEN as u32 * 8) as usize;
                        bytes[bit / 8] ^= 1 << (bit % 8);
                        self.stats.corrupted += 1;
                    }
                }
                FaultKind::Equivocate { pct } => {
                    if self.rng.pct(pct) {
                        if let Ok(mut f) = keys.decode(&bytes) {
                            if f.ftype == FrameType::State {
                                f.pos = sat_i16(f.pos as i32 + 1 + self.rng.below(50) as i32);
                                extra_copies.push((keys.encode(&f), 0));
                                self.stats.forged += 1;
                            }
                        }
                    }
                }
                FaultKind::Duplicate { pct } => {
                    if self.rng.pct(pct) {
                        extra_copies.push((bytes, 1 + self.rng.below(2)));
                        self.stats.duplicated += 1;
                    }
                }
                _ => {}
            }
        }
        self.push(t + delay, bytes);
        for (b, extra) in extra_copies {
            self.push(t + delay + extra, b);
        }
    }

    /// Collect everything that leaves the bearer at tick `t`.
    pub fn deliver(&mut self, t: u32, blackhole: bool, throttle: Option<u32>) -> Vec<[u8; FRAME_LEN]> {
        if blackhole {
            self.stats.dropped += (self.in_flight.len() + self.queue.len()) as u64;
            self.in_flight.clear();
            self.queue.clear();
            return Vec::new();
        }
        let mut due: Vec<(u32, u64, [u8; FRAME_LEN])> = Vec::new();
        let mut keep = Vec::new();
        for e in self.in_flight.drain(..) {
            if e.0 <= t {
                due.push(e);
            } else {
                keep.push(e);
            }
        }
        self.in_flight = keep;
        due.sort_by_key(|e| (e.0, e.1));
        for e in due {
            self.queue.push_back(e.2);
        }
        while self.queue.len() > QUEUE_CAP {
            self.queue.pop_back();
            self.stats.dropped += 1;
        }
        let rate = throttle.map_or(usize::MAX, |r| r as usize);
        let mut out = Vec::new();
        while out.len() < rate {
            match self.queue.pop_front() {
                Some(b) => out.push(b),
                None => break,
            }
        }
        self.stats.delivered += out.len() as u64;
        out
    }
}

#[allow(dead_code)]
pub fn frame_is_state(keys: &KeyTable, b: &[u8]) -> bool {
    keys.decode(b).map(|f: Frame| f.ftype == FrameType::State).unwrap_or(false)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn schedule_roundtrip() {
        let s = Schedule::generate(9, 600, 3, 6, 1);
        let text = s.to_text();
        assert_eq!(Schedule::parse(&text).unwrap(), s);
    }

    #[test]
    fn parse_errors_are_reported() {
        assert!(Schedule::parse("fault 1..2 0 teleport").is_err());
        assert!(Schedule::parse("fault 12 0 blackhole").is_err());
        assert!(Schedule::parse("bogus 1 2").is_err());
    }
}
