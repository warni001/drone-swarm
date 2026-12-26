//! Property tests (std only, no proptest): every property runs over many seeded random cases
//! through a tiny `forall` harness, so failures are reproducible from the printed case number.
//!
//! Invariants covered: codec, determinism, gap healing, atomic invalidation, pinning (hard down),
//! equivocation pin, stale-snapshot drop, hysteresis, epoch rules, heartbeat decoupling,
//! uniform silent drop.

use ibrief::arbitrator::{ArbConfig, Arbitrator, EventKind, PinCause, StreamState};
use ibrief::fault::Schedule;
use ibrief::rng::Rng;
use ibrief::sim::{self, SimConfig};
use ibrief::wire::{Frame, FrameType, KeyTable, Marker, WireError, FRAME_LEN};
use std::collections::BTreeMap;

fn forall(cases: u32, mut f: impl FnMut(u32, &mut Rng)) {
    for case in 0..cases {
        let mut rng = Rng::derive(0xC0FFEE, 0x7E57, case);
        f(case, &mut rng);
    }
}

const EPOCH: u32 = 0xA5A5_0001;

fn state(seq: u32, marker: Marker, delta: i16, ts: u32) -> Frame {
    Frame { ftype: FrameType::State, resync: false, marker, invader: 1, epoch: EPOCH, seq, ts, pos: delta, vel: 3, origin: 1 }
}
fn snap(seq: u32, resync: bool, pos: i16, ts: u32) -> Frame {
    Frame { ftype: FrameType::Snapshot, resync, marker: Marker::None, invader: 1, epoch: EPOCH, seq, ts, pos, vel: 3, origin: 1 }
}
fn hb(seq: u32, ts: u32) -> Frame {
    Frame { ftype: FrameType::Heartbeat, resync: false, marker: Marker::None, invader: 1, epoch: EPOCH, seq, ts, pos: 0, vel: 0, origin: 1 }
}

struct Rig {
    arb: Arbitrator,
    keys: KeyTable,
    now: u32,
}

impl Rig {
    fn new(recovery_n: u32) -> Rig {
        let keys = KeyTable::new(99);
        let cfg = ArbConfig { recovery_n, ..ArbConfig::default() };
        Rig { arb: Arbitrator::new(cfg, keys.clone(), 2, 3), keys, now: 0 }
    }
    fn send(&mut self, bearer: usize, f: &Frame) {
        let b = self.keys.encode(f);
        self.arb.ingest(self.now, bearer, &b);
    }
    /// advance the logical clock to `t`, ticking the arbitrator on every step
    fn run_to(&mut self, t: u32) {
        while self.now < t {
            self.arb.tick(self.now);
            self.now += 1;
        }
    }
    fn tick_once(&mut self) {
        self.arb.tick(self.now);
        self.now += 1;
    }
    fn s(&self) -> &ibrief::arbitrator::Stream {
        self.arb.stream(1).unwrap()
    }
    /// boot snapshot + enough singleton STATE frames to reach TRACKING. Returns next seq.
    fn establish(&mut self) -> u32 {
        self.send(0, &snap(1, true, 1000, self.now));
        self.tick_once();
        let n = self.arb.cfg.recovery_n.max(1);
        let mut seq = 2;
        for _ in 1..n {
            self.send(0, &state(seq, Marker::None, 2, self.now));
            seq += 1;
            self.tick_once();
        }
        assert_eq!(self.s().state, StreamState::Tracking, "establish failed");
        seq
    }
}

// ---------------------------------------------------------------- codec

#[test]
fn codec_roundtrip_and_tamper_detection() {
    let keys = KeyTable::new(5);
    forall(200, |_, r| {
        let ftype = match r.below(3) {
            0 => FrameType::State,
            1 => FrameType::Heartbeat,
            _ => FrameType::Snapshot,
        };
        let f = Frame {
            ftype,
            resync: ftype == FrameType::Snapshot && r.pct(50),
            marker: if ftype == FrameType::State {
                [Marker::None, Marker::Begin, Marker::Mid, Marker::End][r.below(4) as usize]
            } else {
                Marker::None
            },
            invader: r.below(64) as u16,
            epoch: r.next_u32(),
            seq: r.next_u32(),
            ts: r.next_u32(),
            pos: r.next_u32() as i16,
            vel: r.next_u32() as i16,
            origin: r.below(4) as u16,
        };
        let b = keys.encode(&f);
        assert_eq!(b.len(), FRAME_LEN);
        assert_eq!(keys.decode(&b), Ok(f));
        // any single flipped bit anywhere must invalidate the frame
        for bit in 0..FRAME_LEN * 8 {
            let mut c = b;
            c[bit / 8] ^= 1 << (bit % 8);
            assert!(keys.decode(&c).is_err(), "bit {bit} flip accepted");
        }
        // wrong lengths
        assert_eq!(keys.decode(&b[..FRAME_LEN - 1]), Err(WireError::BadLength));
        let mut long = b.to_vec();
        long.push(0);
        assert_eq!(keys.decode(&long), Err(WireError::BadLength));
    });
}

#[test]
fn decode_is_panic_free_for_seeded_arbitrary_bytes() {
    let keys = KeyTable::new(5);
    let mut rng = Rng::derive(0xC0FFEE, 0xDEC0DE, 0);
    for len in 0usize..=64 {
        for iteration in 0..100 {
            let mut bytes = Vec::with_capacity(len);
            while bytes.len() < len {
                let chunk = rng.next_u32().to_be_bytes();
                let remaining = len - bytes.len();
                bytes.extend_from_slice(&chunk[..remaining.min(chunk.len())]);
            }
            assert!(
                keys.decode(&bytes).is_err(),
                "decode accepted arbitrary bytes with length {len}, iteration {iteration}"
            );
        }
    }
}

#[test]
fn decode_rejects_seeded_frame_mutations() {
    let keys = KeyTable::new(5);
    let frame = state(42, Marker::None, 7, 11);
    let original = keys.encode(&frame);
    assert_eq!(keys.decode(&original), Ok(frame), "mutation source must be a valid frame");

    let mut rng = Rng::derive(0xC0FFEE, 0xDEC0DE, 1);
    for iteration in 0..1000 {
        let mut mutated = original;
        let mut selected = [false; FRAME_LEN];
        let positions_to_mutate = 1 + rng.below(8) as usize;
        for _ in 0..positions_to_mutate {
            let position = loop {
                let candidate = rng.below(FRAME_LEN as u32) as usize;
                if !selected[candidate] {
                    break candidate;
                }
            };
            selected[position] = true;
            mutated[position] = rng.next_u32().to_be_bytes()[0];
        }
        if mutated == original {
            continue;
        }
        assert!(
            keys.decode(&mutated).is_err(),
            "decode accepted mutated frame at iteration {iteration}"
        );
    }
}

#[test]
fn tag_depends_on_pre_shared_key_table() {
    let a = KeyTable::new(1);
    let b = KeyTable::new(2);
    let f = state(10, Marker::None, 5, 0);
    assert!(b.decode(&a.encode(&f)).is_err(), "frames sealed under another key table must fail");
}

// ---------------------------------------------------------------- determinism

#[test]
fn determinism_same_seed_is_bit_identical() {
    forall(12, |case, r| {
        let seed = r.next_u32();
        let mut cfg = SimConfig::new(seed);
        cfg.ticks = 400;
        let sch = Schedule::generate(seed, 400, 3, cfg.invaders, 1 + case % 3);
        let a = sim::run(cfg.clone(), sch.clone());
        let b = sim::run(cfg.clone(), sch.clone());
        assert_eq!(a.event_log(), b.event_log(), "event log differs for seed {seed}");
        assert_eq!(a.metrics, b.metrics);
        assert_eq!(a.timeline, b.timeline);
        assert_eq!(a.log_hash, b.log_hash);
        // a different seed must (almost surely) produce a different run
        let mut cfg2 = cfg.clone();
        cfg2.seed = seed.wrapping_add(1);
        let c = sim::run(cfg2, sch);
        assert_ne!(a.log_hash, c.log_hash);
    });
}

#[test]
fn schedule_text_roundtrip_gives_same_run() {
    let cfg = SimConfig::new(31337);
    let sch = Schedule::generate(31337, 600, 3, 6, 2);
    let reparsed = Schedule::parse(&sch.to_text()).unwrap();
    let a = sim::run(cfg.clone(), sch);
    let b = sim::run(cfg, reparsed);
    assert_eq!(a.log_hash, b.log_hash);
}

// ---------------------------------------------------------------- gap healing / atomic invalidation

/// Build a sender stream: snapshot(seq1, resync) then blocks of `blen` states; a periodic snapshot
/// sits at block boundaries. Returns frames in send order with the tick they are sent at.
fn build_stream(blocks: u32, blen: u32, snap_every: u32, r: &mut Rng) -> (Vec<Frame>, BTreeMap<u32, Frame>) {
    let mut frames = vec![snap(1, true, 500, 0)];
    let mut seq = 2;
    let mut t = 2;
    for b in 0..blocks {
        if b > 0 && b % snap_every == 0 {
            let pos = r.range_i32(-3000, 3000) as i16;
            frames.push(snap(seq, false, pos, t));
            seq += 1;
            t += 2;
        }
        for k in 0..blen {
            let marker = if blen == 1 {
                Marker::None
            } else if k == 0 {
                Marker::Begin
            } else if k == blen - 1 {
                Marker::End
            } else {
                Marker::Mid
            };
            frames.push(state(seq, marker, r.range_i32(-30, 30) as i16, t));
            seq += 1;
            t += 2;
        }
    }
    let by_seq = frames.iter().map(|f| (f.seq, *f)).collect();
    (frames, by_seq)
}

/// Deliver `frames` over one lossy, jittery bearer. Loss only applies while `lossy(t)`.
fn feed(rig: &mut Rig, frames: &[Frame], r: &mut Rng, loss_pct: u32, jitter: u32, lossy_until: u32, end: u32) {
    let mut sched: Vec<(u32, u64, Frame)> = Vec::new();
    for (i, f) in frames.iter().enumerate() {
        if i == 0 {
            sched.push((f.ts + 1, i as u64, *f)); // boot snapshot always arrives
            continue;
        }
        if f.ts < lossy_until && r.pct(loss_pct) {
            continue;
        }
        let j = if f.ts < lossy_until { r.below(jitter + 1) } else { 0 };
        sched.push((f.ts + 1 + j, i as u64, *f));
    }
    sched.sort_by_key(|e| (e.0, e.1));
    let mut idx = 0;
    for t in 0..=end {
        rig.now = t;
        while idx < sched.len() && sched[idx].0 == t {
            let f = sched[idx].2;
            rig.send(0, &f);
            idx += 1;
        }
        // keep the other bearers alive with heartbeats (no state content)
        rig.arb.tick(t);
    }
    rig.now = end + 1;
}

#[test]
fn gap_healing_converges_after_loss_ends() {
    forall(60, |case, r| {
        let blen = 1 + r.below(4);
        let (frames, by_seq) = build_stream(70, blen, 5 + r.below(5), r);
        let last = frames.last().unwrap();
        let lossy_until = last.ts / 2;
        let mut rig = Rig::new(2 + r.below(5));
        // stop right after the tail snapshot lands: a sender that stays silent would (rightly) hard-down
        let end = last.ts + 6;
        // append a trailing snapshot so the tail always heals (sender side does this periodically)
        let mut all = frames.clone();
        let tail_seq = last.seq + 1;
        let tail = snap(tail_seq, false, 123, last.ts + 2);
        all.push(tail);
        let mut tail_state = BTreeMap::new();
        tail_state.insert(tail_seq, tail);
        feed(&mut rig, &all, r, 30, 3, lossy_until, end);
        let s = rig.s();
        let c = &rig.arb.log.c;
        assert_eq!(s.state, StreamState::Tracking, "case {case}: not tracking at end");
        assert!(!s.gap_open, "case {case}: gap still open");
        assert_eq!(c.gaps_opened, c.gaps_healed, "case {case}: every opened gap must be healed");
        assert_eq!(s.emitted_seq, tail_seq);
        assert_eq!(s.pos, 123);
        let _ = by_seq;
    });
}

#[test]
fn atomic_invalidation_blocks_apply_all_or_nothing() {
    let mut invalidated_somewhere = 0u64;
    forall(80, |case, r| {
        let blen = 2 + r.below(4);
        let (frames, by_seq) = build_stream(60, blen, 6, r);
        let mut rig = Rig::new(3);
        let end = frames.last().unwrap().ts + 40;
        feed(&mut rig, &frames, r, 25, 4, u32::MAX, end);
        invalidated_somewhere += rig.arb.log.c.blocks_invalidated;
        let trace: Vec<_> = rig.arb.log.trace.iter().filter(|e| e.invader == 1).copied().collect();
        // 1. applied seqs strictly increase; non-snapshot successors are contiguous
        for w in trace.windows(2) {
            assert!(w[1].seq > w[0].seq, "case {case}: seq not increasing");
            if w[1].ftype != FrameType::Snapshot {
                assert_eq!(w[1].seq, w[0].seq + 1, "case {case}: hole applied without snapshot");
            }
        }
        // 2. block grammar: BEGIN MID* END always applied as a whole, never a fragment
        let mut i = 0;
        while i < trace.len() {
            match trace[i].marker {
                Marker::None => i += 1,
                Marker::Begin => {
                    let mut j = i + 1;
                    while j < trace.len() && trace[j].marker == Marker::Mid {
                        j += 1;
                    }
                    assert!(j < trace.len() && trace[j].marker == Marker::End, "case {case}: partial block applied at seq {}", trace[i].seq);
                    assert_eq!(trace[j].seq - trace[i].seq, (j - i) as u32, "case {case}: block not contiguous");
                    assert_eq!((j - i + 1) as u32, blen, "case {case}: wrong block length applied");
                    i = j + 1;
                }
                m => panic!("case {case}: orphan {m:?} applied at seq {}", trace[i].seq),
            }
        }
        // 3. state equals a reference model replaying exactly the applied trace
        let mut pos = 0i32;
        for e in &trace {
            let f = by_seq[&e.seq];
            if f.ftype == FrameType::Snapshot {
                pos = f.pos as i32;
            } else {
                pos += f.pos as i32;
            }
        }
        assert_eq!(rig.s().pos, pos, "case {case}: arbitrated position != replay of applied frames");
    });
    assert!(invalidated_somewhere > 0, "test never exercised block invalidation");
}

#[test]
fn incomplete_block_with_nothing_following_is_invalidated() {
    let mut rig = Rig::new(2);
    let seq = rig.establish();
    let before = rig.s().pos;
    rig.send(1, &state(seq, Marker::Begin, 40, rig.now));
    rig.send(1, &state(seq + 1, Marker::Mid, 40, rig.now));
    // END never arrives
    assert_eq!(rig.s().pos, before, "partial block must not be applied");
    rig.run_to(rig.now + rig.arb.cfg.gap_window + 2);
    assert_eq!(rig.s().pos, before);
    assert_eq!(rig.s().state, StreamState::Degraded);
    assert!(rig.s().gap_open);
    assert!(rig.arb.log.c.blocks_invalidated >= 1);
    assert!(rig.arb.events().iter().any(|e| matches!(e.kind, EventKind::BlocksInvalidated { .. })));
    // a late END must not resurrect the block
    rig.send(2, &state(seq + 2, Marker::End, 40, rig.now));
    assert_eq!(rig.s().pos, before);
}

// ---------------------------------------------------------------- pinning

#[test]
fn hard_down_pins_and_freezes_state() {
    forall(40, |case, r| {
        let mut rig = Rig::new(3);
        let start = rig.establish();
        let n = 10 + r.below(20);
        for seq in start..start + n {
            for b in 0..3 {
                rig.send(b, &state(seq, Marker::None, 1, rig.now));
            }
            rig.tick_once();
        }
        assert_eq!(rig.s().state, StreamState::Tracking);
        let last_heard = rig.now - 1;
        let frozen = (rig.s().pos, rig.s().emitted_seq, rig.arb.log.trace.len());
        // total silence on every bearer
        let timeout = rig.arb.cfg.liveness_timeout;
        rig.run_to(last_heard + timeout + 3);
        assert_eq!(rig.s().state, StreamState::Pinned, "case {case}");
        assert_eq!(rig.s().pin, Some(PinCause::HardDown));
        assert_eq!(rig.arb.log.c.lor_events, 1);
        rig.run_to(rig.now + 50);
        assert_eq!((rig.s().pos, rig.s().emitted_seq, rig.arb.log.trace.len()), frozen, "pinned state must not move");
        assert_eq!(rig.arb.log.c.lor_events, 1, "one LOR episode, not one per tick");
        // a single fresh heartbeat on one bearer ends the hard down
        rig.send(2, &hb(1, rig.now));
        assert_eq!(rig.s().state, StreamState::Degraded);
        assert!(rig.arb.events().iter().any(|e| matches!(e.kind, EventKind::LorEnd { .. })));
    });
}

#[test]
fn replayed_heartbeat_cannot_keep_bearer_alive() {
    let mut rig = Rig::new(2);
    rig.establish();
    rig.send(0, &hb(5, rig.now));
    let t0 = rig.now;
    rig.run_to(t0 + 6);
    rig.send(0, &hb(5, rig.now)); // replay: same hb seq on same bearer
    rig.send(0, &hb(3, rig.now)); // replay: older hb seq
    rig.send(0, &hb(9, 0)); // authentic but ancient timestamp (delayed/replayed)
    rig.run_to(t0 + rig.arb.cfg.liveness_timeout + 8);
    assert_eq!(rig.s().state, StreamState::Pinned);
    assert_eq!(rig.s().pin, Some(PinCause::HardDown));
}

// ---------------------------------------------------------------- equivocation

#[test]
fn equivocation_pins_immediately_and_flags_integrity_fault() {
    forall(60, |case, r| {
        let mut rig = Rig::new(3);
        let mut seq = rig.establish();
        // a few applied frames so equivocation on an *already emitted* seq is also covered
        for _ in 0..r.below(6) {
            rig.send(0, &state(seq, Marker::None, 2, rig.now));
            seq += 1;
            rig.tick_once();
        }
        let target = if r.pct(50) { seq } else { seq - 1 };
        let genuine = state(target, Marker::None, 7, rig.now);
        let mut forged = genuine;
        forged.pos = genuine.pos + 1 + r.below(100) as i16;
        let (first, second) = if r.pct(50) { (genuine, forged) } else { (forged, genuine) };
        if target == seq {
            rig.send(0, &first);
        }
        let before = rig.s().state;
        assert_ne!(before, StreamState::Pinned);
        if target != seq {
            // already applied: the first copy is in history, the twin is the equivocation
        }
        rig.send(1, &if target == seq { second } else { forged });
        assert_eq!(rig.s().state, StreamState::Pinned, "case {case}: must pin on the very same ingest");
        assert_eq!(rig.s().pin, Some(PinCause::Equivocation));
        assert_eq!(rig.arb.log.c.integrity_faults, 1);
        assert_eq!(
            rig.arb.events().iter().filter(|e| matches!(e.kind, EventKind::IntegrityFault { .. })).count(),
            1
        );
        // pinned: later valid STATE and heartbeats move nothing
        let frozen = (rig.s().pos, rig.s().emitted_seq);
        for k in 1..8 {
            rig.send(0, &state(seq + k, Marker::None, 9, rig.now));
            rig.send(0, &hb(100 + k, rig.now));
            rig.tick_once();
        }
        assert_eq!((rig.s().pos, rig.s().emitted_seq), frozen);
        assert_eq!(rig.s().state, StreamState::Pinned);
        // long silence does not change the cause or release it
        // a snapshot WITHOUT the resync flag does not release the pin
        rig.send(0, &snap(seq + 50, false, 4, rig.now));
        assert_eq!(rig.s().state, StreamState::Pinned);
        // an authenticated resync snapshot does
        rig.send(0, &snap(seq + 51, true, 4, rig.now));
        assert_eq!(rig.s().state, StreamState::Resync);
        assert_eq!(rig.s().pin, None);
        assert_eq!(rig.s().pos, 4);
    });
}

#[test]
fn duplicate_with_identical_payload_is_not_equivocation() {
    let mut rig = Rig::new(3);
    let seq = rig.establish();
    let f = state(seq, Marker::None, 5, rig.now);
    for b in 0..3 {
        rig.send(b, &f);
    }
    assert_eq!(rig.s().state, StreamState::Tracking);
    assert_eq!(rig.arb.log.c.integrity_faults, 0);
    assert!(rig.arb.log.c.dups_merged >= 2);
}

// ---------------------------------------------------------------- stale snapshot

#[test]
fn stale_snapshot_is_silent_drop() {
    forall(60, |case, r| {
        // short equivocation memory so old seqs are "unknown": a stale snapshot must then be a pure drop
        let mut rig = Rig::new(3);
        rig.arb.cfg.history = 4;
        let start = rig.establish();
        let n = 10 + r.below(20);
        for seq in start..start + n {
            rig.send(0, &state(seq, Marker::None, 1, rig.now));
            rig.tick_once();
        }
        let emitted = rig.s().emitted_seq;
        assert!(emitted > 8);
        let digest = rig.arb.digest();
        let events = rig.arb.events().len();
        let drops = rig.arb.log.c.silent_drops;
        // same epoch, seq <= last emitted, outside the remembered window; resync flag or not
        for _ in 0..5 {
            let stale_seq = r.below(emitted - 5); // 0 ..= emitted-6: strictly older than the remembered window
            let s = snap(stale_seq, r.pct(50), r.range_i32(-500, 500) as i16, rig.now);
            rig.send(r.below(3) as usize, &s);
        }
        assert_eq!(rig.arb.digest(), digest, "case {case}: stale snapshot changed arbitrator state");
        assert_eq!(rig.arb.events().len(), events, "case {case}: stale snapshot logged an event");
        assert_eq!(rig.arb.log.c.silent_drops, drops + 5, "case {case}: stale snapshots must count as uniform silent drops");
        assert_eq!(rig.s().state, StreamState::Tracking);
        assert_eq!(rig.s().emitted_seq, emitted);
    });
}

// ---------------------------------------------------------------- hysteresis

#[test]
fn degraded_to_tracking_needs_exactly_n_recovery_frames() {
    for n in 1..=8u32 {
        let mut rig = Rig::new(n);
        let seq = rig.establish();
        // open a hole that outlives the window => DEGRADED with an open gap
        rig.send(0, &state(seq + 3, Marker::None, 1, rig.now));
        rig.run_to(rig.now + rig.arb.cfg.gap_window + 2);
        assert_eq!(rig.s().state, StreamState::Degraded);
        assert!(rig.s().gap_open);
        // frames cannot heal it, only a snapshot (counts as recovery frame #1)
        for k in 0..5 {
            rig.send(0, &state(seq + 10 + k, Marker::None, 1, rig.now));
        }
        assert_eq!(rig.s().state, StreamState::Degraded);
        let mut s = seq + 100;
        rig.send(0, &snap(s, false, 10, rig.now));
        s += 1;
        for k in 1..n {
            assert_eq!(rig.s().state, StreamState::Degraded, "n={n}: left DEGRADED after only {k} valid frames");
            rig.send(0, &state(s, Marker::None, 1, rig.now));
            s += 1;
            rig.tick_once();
        }
        assert_eq!(rig.s().state, StreamState::Tracking, "n={n}: should be TRACKING after {n} frames");
    }
}

#[test]
fn new_gap_resets_hysteresis_counter() {
    let n = 5;
    let mut rig = Rig::new(n);
    let seq = rig.establish();
    rig.send(0, &state(seq + 2, Marker::None, 1, rig.now)); // hole
    rig.run_to(rig.now + rig.arb.cfg.gap_window + 2);
    assert_eq!(rig.s().state, StreamState::Degraded);
    let mut s = seq + 50;
    rig.send(0, &snap(s, false, 0, rig.now));
    s += 1;
    for _ in 0..(n - 2) {
        rig.send(0, &state(s, Marker::None, 1, rig.now));
        s += 1;
        rig.tick_once();
    }
    assert_eq!(rig.s().state, StreamState::Degraded);
    // another hole right before the threshold: counter must restart from zero
    rig.send(0, &state(s + 2, Marker::None, 1, rig.now));
    rig.run_to(rig.now + rig.arb.cfg.gap_window + 2);
    assert!(rig.s().gap_open);
    assert_eq!(rig.s().recovery, 0);
    assert_eq!(rig.s().state, StreamState::Degraded, "no flapping to TRACKING");
    // heal again and count N afresh
    s += 40;
    rig.send(0, &snap(s, false, 0, rig.now));
    s += 1;
    for _ in 0..(n - 2) {
        rig.send(0, &state(s, Marker::None, 1, rig.now));
        s += 1;
    }
    assert_eq!(rig.s().state, StreamState::Degraded);
    rig.send(0, &state(s, Marker::None, 1, rig.now));
    assert_eq!(rig.s().state, StreamState::Tracking);
}

#[test]
fn no_flapping_under_random_faults() {
    // Between entering DEGRADED/RESYNC and returning to TRACKING at least N frames must be applied.
    forall(25, |case, r| {
        let seed = r.next_u32();
        let mut cfg = SimConfig::new(seed);
        cfg.ticks = 500;
        cfg.arb.recovery_n = 2 + r.below(6);
        let n = cfg.arb.recovery_n as u64;
        let sch = Schedule::generate(seed, 500, 3, cfg.invaders, 2);
        let mut sim = sim::Sim::new(cfg, sch);
        let mut applied_at_entry: Vec<Option<u64>> = vec![None; 6];
        let mut prev = [StreamState::Resync; 6];
        while !sim.done() {
            sim.step();
            for i in 0..6 {
                let st = sim.arb.streams[i].state;
                let applied = sim.arb.log.trace.iter().filter(|e| e.invader == (i + 1) as u16).count() as u64;
                if st != prev[i] {
                    if matches!(st, StreamState::Degraded | StreamState::Resync | StreamState::Pinned) {
                        applied_at_entry[i] = Some(applied);
                    }
                    if st == StreamState::Tracking {
                        if let Some(a0) = applied_at_entry[i] {
                            assert!(applied - a0 >= n.min(1) && sim.arb.streams[i].recovery as u64 >= n, "case {case}: re-entered TRACKING with recovery {} < {n}", sim.arb.streams[i].recovery);
                        }
                    }
                    prev[i] = st;
                }
            }
        }
    });
}

// ---------------------------------------------------------------- epochs, heartbeat, uniform drop

#[test]
fn epoch_transition_only_via_authenticated_resync_snapshot() {
    let mut rig = Rig::new(2);
    let seq = rig.establish();
    let new_epoch = 0x1234_5678;
    let digest = rig.arb.digest();
    let events = rig.arb.events().len();

    let mut bare = state(1, Marker::None, 5, rig.now);
    bare.epoch = new_epoch;
    rig.send(0, &bare);
    let mut nosync = snap(1, false, 5, rig.now);
    nosync.epoch = new_epoch;
    rig.send(0, &nosync);
    let mut beat = hb(1, rig.now);
    beat.epoch = new_epoch;
    rig.send(0, &beat);
    // tampered resync snapshot: tag no longer matches
    let mut forged = snap(1, true, 5, rig.now);
    forged.epoch = new_epoch;
    let mut bytes = rig.keys.encode(&forged);
    bytes[16] ^= 0x40;
    rig.arb.ingest(rig.now, 0, &bytes);
    assert_eq!(rig.arb.digest(), digest, "unauthenticated epoch change must be ignored");
    assert_eq!(rig.arb.events().len(), events, "...silently");
    assert_eq!(rig.s().epoch, Some(EPOCH));

    // authenticated + snapshot_resync => accepted, stream goes through RESYNC
    let mut ok = snap(1, true, 55, rig.now);
    ok.epoch = new_epoch;
    rig.send(0, &ok);
    assert_eq!(rig.s().epoch, Some(new_epoch));
    assert_eq!(rig.s().state, StreamState::Resync);
    assert_eq!(rig.s().pos, 55);
    assert_eq!(rig.arb.log.c.epoch_transitions, 1);

    // the old epoch is retired: its frames and a replayed resync snapshot are dropped
    let d = rig.arb.digest();
    rig.send(0, &state(seq + 1, Marker::None, 9, rig.now));
    rig.send(0, &snap(seq + 5, true, 9, rig.now));
    assert_eq!(rig.arb.digest(), d, "retired epoch must never come back");
    assert_eq!(rig.s().epoch, Some(new_epoch));
}

#[test]
fn heartbeats_are_decoupled_from_state_seq() {
    forall(40, |case, r| {
        let mut rig = Rig::new(3);
        let seq = rig.establish();
        let emitted = rig.s().emitted_seq;
        let events = rig.arb.events().len();
        // only heartbeats from now on, with wildly jumping hb seq: no gap, bearer stays live
        let mut h = 1;
        for _ in 0..120 {
            h += 1 + r.below(1000);
            rig.send(r.below(3) as usize, &hb(h, rig.now));
            for _ in 0..(1 + r.below(4)) {
                rig.tick_once();
            }
        }
        let gaps = rig.arb.events()[events..].iter().filter(|e| matches!(e.kind, EventKind::GapOpened { .. })).count();
        assert_eq!(gaps, 0, "case {case}: heartbeat created a gap");
        assert_eq!(rig.s().emitted_seq, emitted);
        assert_ne!(rig.s().state, StreamState::Pinned, "case {case}: heartbeats must refresh liveness");
        // state seq numbering is untouched: the next STATE (seq) still applies in order
        rig.send(0, &state(seq, Marker::None, 4, rig.now));
        assert_eq!(rig.s().emitted_seq, seq);
    });
}

#[test]
fn invalid_frames_are_dropped_uniformly_and_silently() {
    forall(60, |case, r| {
        let mut rig = Rig::new(3);
        let seq = rig.establish();
        rig.send(0, &state(seq, Marker::Begin, 3, rig.now)); // leave something in flight
        let digest = rig.arb.digest();
        let events = rig.arb.events().len();
        let drops0 = rig.arb.log.c.silent_drops;
        let valid = rig.keys.encode(&state(seq + 1, Marker::Mid, 3, rig.now));
        let mut invalid: Vec<Vec<u8>> = Vec::new();
        invalid.push(valid[..r.below(FRAME_LEN as u32) as usize].to_vec()); // truncated
        let mut long = valid.to_vec();
        long.extend_from_slice(&[0u8; 3]);
        invalid.push(long);
        let mut v = valid;
        v[0] = 0x20 | (v[0] & 0x0F);
        invalid.push(v.to_vec()); // bad version
        let mut v = valid;
        v[0] = 0x1F;
        invalid.push(v.to_vec()); // bad type
        let mut v = valid;
        v[1] |= 0x08;
        invalid.push(v.to_vec()); // reserved flag
        let mut v = valid;
        v[21] = 9;
        invalid.push(v.to_vec()); // origin not in table
        let mut v = valid;
        v[8 + r.below(14) as usize] ^= 1 << r.below(8); // bad tag / tampered header
        invalid.push(v.to_vec());
        let mut ghost = state(seq + 1, Marker::Mid, 3, rig.now);
        ghost.invader = 40; // unknown invader (valid tag)
        invalid.push(rig.keys.encode(&ghost).to_vec());
        let mut v = rig.keys.encode(&state(seq + 1, Marker::Mid, 3, rig.now));
        v[1] = 0x01; // resync flag on a STATE frame
        invalid.push(v.to_vec());
        let mut wrong_epoch = state(seq + 1, Marker::Mid, 3, rig.now);
        wrong_epoch.epoch ^= 0xFFFF;
        invalid.push(rig.keys.encode(&wrong_epoch).to_vec());
        for (k, b) in invalid.iter().enumerate() {
            let before = rig.arb.log.c.silent_drops;
            rig.arb.ingest(rig.now, k % 3, b);
            assert_eq!(rig.arb.log.c.silent_drops, before + 1, "case {case} item {k}: not counted as uniform drop");
        }
        assert_eq!(rig.arb.digest(), digest, "case {case}: invalid frames changed arbitrator state");
        assert_eq!(rig.arb.events().len(), events, "case {case}: invalid frames produced events");
        assert_eq!(rig.arb.log.c.silent_drops, drops0 + invalid.len() as u64);
    });
}

// ---------------------------------------------------------------- end-to-end

#[test]
fn end_to_end_everything_recovers_once_faults_stop() {
    forall(16, |case, r| {
        let seed = r.next_u32();
        let mut cfg = SimConfig::new(seed);
        cfg.ticks = 560;
        let mut sch = Schedule::generate(seed, 560, 3, cfg.invaders, 2);
        sch.faults.retain(|f| f.end <= 340);
        sch.actions.retain(|(t, _)| *t <= 340);
        let rep = sim::run(cfg, sch);
        let m = &rep.metrics;
        for (i, row) in rep.timeline.iter().enumerate() {
            assert_eq!(*row.last().unwrap(), sim::TL_TRACKING, "case {case} seed {seed}: invader {} not tracking at end", i + 1);
        }
        assert_eq!(m.gaps_opened, m.gaps_healed, "case {case} seed {seed}: unhealed gaps");
        assert_eq!(m.heal_rate_pm, 1000);
        let o = m.oracle;
        let samples: u64 = [o.correct, o.incorrect, o.no_estimate].iter().map(|r| r.available + r.unavailable).sum();
        assert_eq!(samples, u64::from(m.ticks) * u64::from(m.invaders));
    });
}

#[test]
fn wrong_but_delivered_estimates_are_incorrect_and_available() {
    let mut cfg = SimConfig::new(1);
    cfg.invaders = 1;
    cfg.ticks = 10;
    cfg.routes = vec![vec![false; cfg.bearers.len()]];
    cfg.bearers[0].base_loss_pct = 0;
    cfg.bearers[0].latency = 0;
    let keys = KeyTable::new(cfg.seed);
    let mut sim = sim::Sim::new(cfg, Schedule::default());
    while !sim.done() {
        let t = sim.t;
        // Replace normal traffic with valid snapshots far outside the flight path.
        let mut frame = snap(t + 1, t == 0, 30000, t);
        frame.epoch = sim.invaders[0].epoch;
        sim.bearers[0].send(t, keys.encode(&frame), &[], &keys);
        sim.step();
        assert_eq!(sim.arb.streams[0].state_ts, t);
        assert_eq!(sim.arb.streams[0].pos, 30000);
    }
    let m = sim.metrics();
    assert_eq!(m.frames_delivered, 10);
    assert_eq!(m.oracle.incorrect.available, 10);
    assert_eq!(m.oracle.incorrect.unavailable, 0);
    assert_eq!(m.oracle.no_estimate, Default::default());
    assert_eq!(m.oracle.correct, Default::default());
}

#[test]
fn total_outage_has_no_position_observations() {
    let sch = Schedule::parse(include_str!("../examples/total-outage.faults")).unwrap();
    let mut sim = sim::Sim::new(SimConfig::new(1), sch);
    while !sim.done() {
        sim.step();
        assert_eq!(sim.metrics().mean_pos_error_x100, None);
    }
    assert!(sim.arb.log.trace.is_empty());
    let m = sim.report().metrics;
    assert!(m.ticks > 0 && m.frames_sent > 0);
    assert_eq!(m.frames_delivered, 0);
    assert_eq!(m.frames_in, 0);
    assert_eq!(m.mean_pos_error_x100, None);
    assert_eq!(m.oracle.no_estimate.unavailable, 3600);
    assert_eq!(m.oracle.no_estimate.available, 0);
    assert_eq!(m.oracle.correct, Default::default());
    assert_eq!(m.oracle.incorrect, Default::default());
}

#[test]
fn measured_zero_position_error_is_available() {
    // Deliver the startup snapshots on the very tick they describe.
    let mut cfg = SimConfig::new(1);
    cfg.ticks = 1;
    cfg.bearers[0].latency = 0;
    cfg.bearers[0].base_loss_pct = 0;
    let m = sim::run(cfg, Schedule::default()).metrics;
    assert_eq!(m.mean_pos_error_x100, Some(0));
    assert_eq!(m.oracle.correct.available, u64::from(m.invaders));
    assert!(m.render().contains("mean_pos_error          0.00\n"));
}

#[test]
fn position_error_counts_only_ticks_with_state_even_when_reception_stops() {
    let mut cfg = SimConfig::new(1);
    cfg.ticks = 60;
    cfg.invaders = 1;
    cfg.bearers.truncate(1);
    cfg.bearers[0].base_loss_pct = 0;
    cfg.reset_routes();
    let mut sim = sim::Sim::new(cfg, Schedule::parse("fault 2..60 0 blackhole").unwrap());
    sim.step(); // startup snapshot is still in flight
    assert_eq!(sim.metrics().mean_pos_error_x100, None);

    // The snapshot arrives on tick 1 and remains the last known position through hard down.
    let mut sum = 0u64;
    while !sim.done() {
        sim.step();
        sum += u64::from(sim.invaders[0].pos.abs_diff(sim.arb.streams[0].pos));
    }
    assert_eq!(sim.timeline[0].last(), Some(&sim::TL_PIN_HARD));
    assert_eq!(sim.metrics().mean_pos_error_x100, Some(sum * 100 / 59));
    // The position differs from current truth but is correct at its represented tick (0).
    assert!(sum > 0);
    let o = sim.metrics().oracle;
    assert_eq!(o.no_estimate.unavailable, 1);
    assert_eq!(o.correct.available, 12);
    assert_eq!(o.correct.unavailable, 47);
    assert_eq!(o.incorrect, Default::default());
}
