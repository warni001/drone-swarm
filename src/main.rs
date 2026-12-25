//! CLI runner: seed + fault schedule in, event log + metrics + terminal timeline out.
//!
//! ```text
//! ibrief run   [--seed N] [--ticks N] [--invaders N] [--faults FILE | --no-faults | --intensity 1..3]
//!              [--hysteresis N] [--gap-window N] [--block-len N] [--no-operator]
//!              [--events] [--events-file FILE] [--out FILE] [--no-timeline] [--no-metrics] [--color] [--width N]
//! ibrief gen   [--seed N] [--ticks N] [--invaders N] [--intensity 1..3]    print a generated schedule
//! ibrief help
//! ```

use ibrief::fault::Schedule;
use ibrief::sim::{self, SimConfig};
use ibrief::timeline;
use std::process::ExitCode;

fn usage() {
    eprintln!(
        "ibrief - deterministic telemetry arbitration simulation\n\n\
         USAGE:\n  ibrief run [options]\n  ibrief gen [--seed N] [--ticks N] [--invaders N] [--intensity 1..3]\n\n\
         RUN OPTIONS:\n  --seed N          master seed (u64, folded to 32 bit)   [default 1]\n  \
         --ticks N         logical ticks to simulate              [default 600]\n  \
         --invaders N      fleet size                              [default 6]\n  \
         --faults FILE     fault schedule file (see `ibrief gen`)  [default: seeded generator]\n  \
         --no-faults       run with an empty schedule\n  \
         --intensity N     generated fault density 1..3            [default 1]\n  \
         --hysteresis N    recovery frames needed to re-enter TRACKING [default 4]\n  \
         --gap-window N    ticks before a hole is declared lost    [default 8]\n  \
         --block-len N     frames per atomic block (1 = none)      [default 3]\n  \
         --no-operator     disable the automatic operator (snapshot/resync requests)\n  \
         --events          print the full event log\n  \
         --events-file F   write the event log to F\n  \
         --out F           also write the full stdout output to F (golden/e2e capture)\n  \
         --no-timeline / --no-metrics   suppress sections\n  \
         --color           ANSI colour timeline\n  \
         --width N         timeline width in columns               [default 100]"
    );
}

struct Opts {
    seed: u64,
    ticks: u32,
    invaders: u16,
    faults: Option<String>,
    no_faults: bool,
    intensity: u32,
    hysteresis: u32,
    gap_window: u32,
    block_len: u32,
    auto_operator: bool,
    events: bool,
    events_file: Option<String>,
    out_file: Option<String>,
    timeline: bool,
    metrics: bool,
    color: bool,
    width: usize,
}

fn parse(args: &[String]) -> Result<Opts, String> {
    let mut o = Opts {
        seed: 1,
        ticks: 600,
        invaders: 6,
        faults: None,
        no_faults: false,
        intensity: 1,
        hysteresis: 4,
        gap_window: 8,
        block_len: 3,
        auto_operator: true,
        events: false,
        events_file: None,
        out_file: None,
        timeline: true,
        metrics: true,
        color: false,
        width: 100,
    };
    let mut i = 0;
    while i < args.len() {
        let a = args[i].as_str();
        let mut val = |name: &str| -> Result<String, String> {
            i += 1;
            args.get(i).cloned().ok_or_else(|| format!("{name} needs a value"))
        };
        match a {
            "--seed" => o.seed = val(a)?.parse().map_err(|_| "bad --seed")?,
            "--ticks" => o.ticks = val(a)?.parse().map_err(|_| "bad --ticks")?,
            "--invaders" => o.invaders = val(a)?.parse().map_err(|_| "bad --invaders")?,
            "--faults" => o.faults = Some(val(a)?),
            "--no-faults" => o.no_faults = true,
            "--intensity" => o.intensity = val(a)?.parse().map_err(|_| "bad --intensity")?,
            "--hysteresis" => o.hysteresis = val(a)?.parse().map_err(|_| "bad --hysteresis")?,
            "--gap-window" => o.gap_window = val(a)?.parse().map_err(|_| "bad --gap-window")?,
            "--block-len" => o.block_len = val(a)?.parse().map_err(|_| "bad --block-len")?,
            "--no-operator" => o.auto_operator = false,
            "--events" => o.events = true,
            "--events-file" => o.events_file = Some(val(a)?),
            "--out" => o.out_file = Some(val(a)?),
            "--no-timeline" => o.timeline = false,
            "--no-metrics" => o.metrics = false,
            "--color" => o.color = true,
            "--width" => o.width = val(a)?.parse().map_err(|_| "bad --width")?,
            other => return Err(format!("unknown option {other}")),
        }
        i += 1;
    }
    if o.invaders == 0 || o.invaders > 64 {
        return Err("--invaders must be 1..=64".into());
    }
    if o.ticks == 0 {
        return Err("--ticks must be > 0".into());
    }
    Ok(o)
}

fn fold_seed(s: u64) -> u32 {
    (s as u32) ^ ((s >> 32) as u32)
}

fn build(o: &Opts) -> Result<(SimConfig, Schedule), String> {
    let mut cfg = SimConfig::new(fold_seed(o.seed));
    cfg.ticks = o.ticks;
    cfg.invaders = o.invaders;
    cfg.reset_routes();
    cfg.arb.recovery_n = o.hysteresis;
    cfg.arb.gap_window = o.gap_window;
    cfg.block_len = o.block_len;
    cfg.auto_operator = o.auto_operator;
    let schedule = if let Some(path) = &o.faults {
        let text = std::fs::read_to_string(path).map_err(|e| format!("cannot read {path}: {e}"))?;
        Schedule::parse(&text)?
    } else if o.no_faults {
        Schedule::default()
    } else {
        Schedule::generate(cfg.seed, o.ticks, cfg.bearers.len(), o.invaders, o.intensity)
    };
    for f in &schedule.faults {
        if f.bearer >= cfg.bearers.len() {
            return Err(format!("fault references bearer {} but only {} exist", f.bearer, cfg.bearers.len()));
        }
    }
    Ok((cfg, schedule))
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let Some(cmd) = args.first().map(|s| s.as_str()) else {
        usage();
        return ExitCode::from(2);
    };
    match cmd {
        "help" | "--help" | "-h" => {
            usage();
            ExitCode::SUCCESS
        }
        "gen" => match parse(&args[1..]).and_then(|o| build(&o)) {
            Ok((_, sch)) => {
                print!("{}", sch.to_text());
                ExitCode::SUCCESS
            }
            Err(e) => {
                eprintln!("error: {e}");
                ExitCode::from(2)
            }
        },
        "run" => {
            let opts = match parse(&args[1..]) {
                Ok(o) => o,
                Err(e) => {
                    eprintln!("error: {e}");
                    return ExitCode::from(2);
                }
            };
            let (cfg, sch) = match build(&opts) {
                Ok(b) => b,
                Err(e) => {
                    eprintln!("error: {e}");
                    return ExitCode::from(2);
                }
            };
            let report = sim::run(cfg, sch);
            if let Some(p) = &opts.events_file {
                if let Err(e) = std::fs::write(p, report.event_log()) {
                    eprintln!("error: cannot write {p}: {e}");
                    return ExitCode::from(1);
                }
            }
            // Build stdout once so --out preserves exactly what the terminal shows.
            let mut out = String::new();
            if opts.events {
                out.push_str(&report.event_log());
                out.push('\n');
            }
            if opts.timeline {
                out.push_str(&timeline::render(&report, opts.width, opts.color));
                out.push('\n');
            }
            if opts.metrics {
                out.push_str("METRICS\n");
                out.push_str(&report.metrics.render());
            }
            out.push_str(&format!(
                "{:<24}{:08x}  ({} events)\n",
                "log_hash",
                report.log_hash,
                report.events.len()
            ));
            print!("{out}");
            if let Some(p) = &opts.out_file {
                if let Err(e) = std::fs::write(p, &out) {
                    eprintln!("error: cannot write {p}: {e}");
                    return ExitCode::from(1);
                }
            }
            ExitCode::SUCCESS
        }
        _ => {
            usage();
            ExitCode::from(2)
        }
    }
}
