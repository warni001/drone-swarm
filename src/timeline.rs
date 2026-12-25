//! Terminal timeline of per-invader state transitions.
//!
//! One column covers `ceil(ticks / width)` ticks; the column shows the *worst* state seen in it.
//! Plain mode uses letters (T tracking, D degraded, R resync, H pinned-hard-down, E pinned-equivocation);
//! `--color` uses ANSI coloured blocks instead.

use crate::arbitrator::{EventKind, StreamState};
use crate::sim::{Report, TL_DEGRADED, TL_PIN_HARD, TL_RESYNC, TL_TRACKING};

fn rank(code: u8) -> u8 {
    match code {
        TL_TRACKING => 0,
        TL_RESYNC => 1,
        TL_DEGRADED => 2,
        TL_PIN_HARD => 3,
        _ => 4,
    }
}

fn glyph(code: u8, color: bool) -> String {
    let (ch, blk, ansi) = match code {
        TL_TRACKING => ('T', '█', "32"),
        TL_RESYNC => ('R', '░', "36"),
        TL_DEGRADED => ('D', '▒', "33"),
        TL_PIN_HARD => ('H', '▓', "31"),
        _ => ('E', '▓', "35"),
    };
    if color {
        format!("\x1b[{ansi}m{blk}\x1b[0m")
    } else {
        ch.to_string()
    }
}

pub fn render(r: &Report, width: usize, color: bool) -> String {
    let width = width.clamp(20, 200);
    let ticks = r.ticks.max(1) as usize;
    let bucket = ticks.div_ceil(width);
    let cols = ticks.div_ceil(bucket);
    let mut o = String::new();
    o.push_str(&format!("TIMELINE  seed={}  ticks={}  1 col = {} tick(s)\n", r.seed, r.ticks, bucket));
    // axis
    let mut axis = vec![' '; cols];
    let mut c = 0usize;
    while c < cols {
        let label = (c * bucket).to_string();
        for (k, ch) in label.chars().enumerate() {
            if c + k < cols {
                axis[c + k] = ch;
            }
        }
        c += (label.len() + 6).max(10);
    }
    o.push_str(&format!("      {}\n", axis.iter().collect::<String>()));

    // markers: integrity faults / LOR / reboot / epoch per invader
    let n = r.timeline.len();
    for (i, row) in r.timeline.iter().enumerate() {
        let id = (i + 1) as u16;
        let mut line = String::new();
        for col in 0..cols {
            let lo = col * bucket;
            let hi = ((col + 1) * bucket).min(row.len());
            let worst = if lo >= hi { TL_TRACKING } else { row[lo..hi].iter().copied().max_by_key(|c| rank(*c)).unwrap() };
            line.push_str(&glyph(worst, color));
        }
        o.push_str(&format!("inv {:02} {}\n", id, line));
        let mut marks = vec![' '; cols];
        for e in r.events.iter().filter(|e| e.invader == id) {
            let col = (e.t as usize / bucket).min(cols - 1);
            let m = match e.kind {
                EventKind::IntegrityFault { .. } => '!',
                EventKind::LorStart => 'L',
                EventKind::Reboot { .. } => 'B',
                EventKind::EpochAccepted { old: Some(_), .. } => '^',
                EventKind::GapOpened { .. } => 'g',
                EventKind::BlocksInvalidated { .. } => 'x',
                _ => continue,
            };
            // important marks win over minor ones
            let prio = |c: char| match c {
                '!' => 5,
                'B' => 4,
                'L' => 3,
                '^' => 2,
                'x' => 1,
                'g' => 1,
                _ => 0,
            };
            if prio(m) >= prio(marks[col]) {
                marks[col] = m;
            }
        }
        o.push_str(&format!("       {}\n", marks.iter().collect::<String>()));
    }
    o.push_str("legend  states: T tracking  D degraded  R resync  H pinned(hard down)  E pinned(equivocation)\n");
    o.push_str("        marks : ! integrity fault  L loss of reception  B reboot  ^ epoch accepted  g gap  x blocks invalidated\n\n");

    o.push_str("BEARER FAULTS\n");
    for (b, row) in r.fault_strip.iter().enumerate() {
        let mut line = String::new();
        for col in 0..cols {
            let lo = col * bucket;
            let hi = ((col + 1) * bucket).min(row.len());
            let worst = if lo >= hi { None } else { row[lo..hi].iter().flatten().min_by_key(|k| k.severity()) };
            match worst {
                Some(k) => {
                    let g = k.glyph();
                    if color {
                        let code = if matches!(k, crate::fault::FaultKind::Blackhole) { "41;97" } else { "43;30" };
                        line.push_str(&format!("\x1b[{code}m{g}\x1b[0m"));
                    } else {
                        line.push(g);
                    }
                }
                None => line.push('·'),
            }
        }
        let name = r.bearer_names.get(b).copied().unwrap_or("?");
        o.push_str(&format!("{:<6}{}\n", name, line));
    }
    o.push_str("legend  X blackhole  e equivocate  c corrupt  t throttle  d drop  D delay  r reorder  2 duplicate\n\n");

    o.push_str("STATE TRANSITIONS\n");
    for i in 0..n {
        let id = (i + 1) as u16;
        let mut parts: Vec<String> = Vec::new();
        for e in r.events.iter().filter(|e| e.invader == id) {
            if let EventKind::Transition { from, to, cause } = &e.kind {
                let short = |s: &StreamState| match s {
                    StreamState::Tracking => "TRK",
                    StreamState::Degraded => "DEG",
                    StreamState::Pinned => "PIN",
                    StreamState::Resync => "RSY",
                };
                parts.push(format!("t{} {}>{} ({})", e.t, short(from), short(to), cause));
            }
        }
        let total = parts.len();
        let shown: Vec<String> = parts.into_iter().take(8).collect();
        let more = if total > 8 { format!("  … +{} more", total - 8) } else { String::new() };
        o.push_str(&format!("inv {:02} [{:>2}] {}{}\n", id, total, shown.join(" | "), more));
    }
    o
}
