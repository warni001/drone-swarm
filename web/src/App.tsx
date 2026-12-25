import { useEffect, useState } from 'react';
import { BearerPanel } from './components/BearerPanel';
import { EventLog } from './components/EventLog';
import { FleetPanel } from './components/FleetPanel';
import { PolicyPanel } from './components/PolicyPanel';
import { ProtocolPanel } from './components/ProtocolPanel';
import { ResultModal } from './components/ResultModal';
import { ScorePanel } from './components/ScorePanel';
import { TimelinePanel } from './components/TimelinePanel';
import { Btn } from './components/ui';
import { MissionSetup, RouteMode, useGame } from './game/useGame';
import { cn } from './utils/cn';

const SPEEDS = [1, 2, 5, 20];
const LEVELS = [
  { id: 1, label: 'Calm' },
  { id: 2, label: 'Rough' },
  { id: 3, label: 'Hostile' },
];

export default function App() {
  const g = useGame();
  const [seedText, setSeedText] = useState(String(g.setup.seed));
  const [level, setLevel] = useState(g.setup.intensity);
  const [mode, setMode] = useState<RouteMode>(g.setup.mode);
  const [showBrief, setShowBrief] = useState(true);
  const [dismissed, setDismissed] = useState(false);

  useEffect(() => {
    if (!g.finished) setDismissed(false);
  }, [g.finished]);

  const parseSeed = () => {
    const n = Number(seedText.trim());
    return Number.isFinite(n) && n >= 0 ? Math.floor(n) % 4294967296 : 42;
  };

  const launch = (override?: Partial<MissionSetup>) => {
    const setup: MissionSetup = { seed: parseSeed(), intensity: level, mode, ...override };
    g.launch(setup);
  };

  const nextMission = () => {
    const seed = (g.setup.seed + 1) % 4294967296;
    setSeedText(String(seed));
    launch({ seed });
  };

  const { sim } = g;
  const pct = Math.round((sim.t / sim.cfg.ticks) * 100);

  return (
    <div className="bg-grid min-h-screen pb-16 text-slate-300">
      <div className="mx-auto max-w-[1500px] px-4 pt-5 sm:px-6">
        {/* ---------------- header ---------------- */}
        <header className="flex flex-col gap-4 lg:flex-row lg:items-end lg:justify-between">
          <div>
            <div className="flex items-center gap-3">
              <div className="grid h-10 w-10 place-items-center rounded-xl bg-gradient-to-br from-cyan-400 to-violet-500 shadow-lg shadow-cyan-500/20">
                <svg viewBox="0 0 11 8" className="h-5 w-5" shapeRendering="crispEdges" fill="#04060c">
                  <path d="M2 0h1v1H2zM8 0h1v1H8zM3 1h1v1H3zM7 1h1v1H7zM2 2h7v1H2zM1 3h2v1H1zM4 3h3v1H4zM8 3h2v1H8zM0 4h11v1H0zM0 5h1v1H0zM2 5h7v1H2zM10 5h1v1h-1zM2 6h1v1H2zM8 6h1v1H8zM3 7h2v1H3zM6 7h2v1H6z" />
                </svg>
              </div>
              <div>
                <h1 className="text-xl font-bold tracking-tight text-white sm:text-2xl">
                  IBrief <span className="font-normal text-slate-500">/ Space Invader Telemetry Arbitration</span>
                </h1>
                <p className="text-xs text-slate-500">Deterministic simulation game · seeded faults · logical clock · 34-byte frames</p>
              </div>
            </div>
          </div>

          <div className="flex flex-wrap items-center gap-2 rounded-2xl border border-slate-800 bg-slate-900/70 p-2.5">
            <label className="flex items-center gap-1.5 text-[11px] text-slate-500">
              seed
              <input
                value={seedText}
                onChange={(e) => setSeedText(e.target.value.replace(/[^0-9]/g, ''))}
                onKeyDown={(e) => e.key === 'Enter' && launch()}
                className="w-24 rounded-md border border-slate-700 bg-slate-950 px-2 py-1 font-mono text-xs text-cyan-200 outline-none focus:border-cyan-500"
              />
            </label>
            <div className="flex overflow-hidden rounded-md border border-slate-700">
              {LEVELS.map((l) => (
                <button
                  key={l.id}
                  onClick={() => setLevel(l.id)}
                  className={cn('px-2 py-1 text-[11px] font-medium transition', level === l.id ? 'bg-cyan-500/20 text-cyan-200' : 'text-slate-500 hover:text-slate-300')}
                >
                  {l.label}
                </button>
              ))}
            </div>
            <select
              value={mode}
              onChange={(e) => setMode(e.target.value as RouteMode)}
              className="rounded-md border border-slate-700 bg-slate-950 px-2 py-1 text-[11px] text-slate-300 outline-none"
              title="Budgeted: 12 routes. Sandbox: all bearers always on (matches the Rust CLI)."
            >
              <option value="budget">Budgeted routing</option>
              <option value="sandbox">Sandbox (full mesh)</option>
            </select>
            <Btn tone="emerald" onClick={() => launch()}>
              Launch mission
            </Btn>
          </div>
        </header>

        {/* ---------------- briefing ---------------- */}
        {showBrief && (
          <div className="fade-in mt-4 rounded-2xl border border-cyan-500/20 bg-cyan-500/5 p-4 text-sm leading-relaxed text-slate-300">
            <div className="flex items-start justify-between gap-4">
              <div>
                <div className="mb-1 text-[11px] font-semibold uppercase tracking-[0.18em] text-cyan-300">Mission brief</div>
                Six space invaders stream telemetry over three unreliable radio bearers. A seeded fault injector drops, delays, duplicates, reorders, throttles, corrupts and blackholes frames — and one
                bearer will even forge twin frames. The arbitrator merges everything into one clean state per invader. <b className="text-slate-100">Your job:</b> route invaders around the{' '}
                <b className="text-slate-100">threat forecast</b>, request snapshots to heal gaps, resync integrity pins, and tune hysteresis. Score = state freshness + gap healing + time not pinned.
                Every run is replayed at the end to prove it is bit-identical.
              </div>
              <button onClick={() => setShowBrief(false)} className="shrink-0 text-xs text-slate-500 hover:text-slate-300">
                hide
              </button>
            </div>
          </div>
        )}

        {/* ---------------- transport ---------------- */}
        <div className="mt-4 flex flex-wrap items-center gap-3 rounded-2xl border border-slate-800 bg-slate-900/70 px-3 py-2.5">
          <Btn tone="cyan" className="min-w-[5.5rem] whitespace-nowrap" disabled={g.finished} onClick={() => g.setRunning(!g.running)}>
            {g.running ? '❚❚ Pause' : '▶ Play'}
          </Btn>
          <Btn disabled={g.finished || g.running} onClick={g.stepOnce}>
            Step +1
          </Btn>
          <div className="flex items-center gap-1">
            {SPEEDS.map((s) => (
              <button
                key={s}
                onClick={() => g.setSpeed(s)}
                className={cn('rounded px-2 py-1 font-mono text-[11px] transition', g.speed === s ? 'bg-slate-700 text-white' : 'text-slate-500 hover:text-slate-300')}
              >
                {s}×
              </button>
            ))}
          </div>
          <Btn disabled={g.finished} onClick={g.finishNow} title="Run the rest of the mission instantly with your current settings">
            Skip to end
          </Btn>
          <div className="ml-auto flex min-w-[200px] flex-1 items-center gap-3 sm:max-w-md">
            <div className="h-2 flex-1 overflow-hidden rounded-full bg-slate-800">
              <div className="h-full rounded-full bg-gradient-to-r from-cyan-400 to-violet-500 transition-all" style={{ width: `${pct}%` }} />
            </div>
            <span className="font-mono text-xs text-slate-400">
              t={sim.t}/{sim.cfg.ticks}
            </span>
          </div>
          {g.finished && (
            <Btn tone="amber" onClick={() => setDismissed(false)}>
              Results
            </Btn>
          )}
        </div>

        {/* ---------------- main grid ---------------- */}
        <div className="mt-4 grid gap-4 xl:grid-cols-[minmax(0,1fr)_380px]">
          <div className="min-w-0 space-y-4">
            <TimelinePanel g={g} />
            <FleetPanel g={g} />
            <EventLog g={g} />
            <ProtocolPanel g={g} />
          </div>
          <div className="space-y-4">
            <ScorePanel g={g} />
            <BearerPanel g={g} />
            <PolicyPanel g={g} />
          </div>
        </div>

        <footer className="mt-8 border-t border-slate-800/80 pt-4 text-[11px] leading-relaxed text-slate-600">
          The simulation core ships twice: as the Rust crate <code className="text-slate-400">ibrief/</code> (<code>#![forbid(unsafe_code)]</code>, std only, zero deps, property-tested) and as this line-for-line TypeScript twin.
          Both produce bit-identical event logs for the same seed — try <code className="text-slate-400">cargo run --release -- run --seed 42 --events</code>.
        </footer>
      </div>

      {g.toast && (
        <div className="fade-in fixed bottom-6 left-1/2 z-50 -translate-x-1/2 rounded-lg border border-amber-500/40 bg-slate-900 px-4 py-2 text-sm text-amber-200 shadow-xl">{g.toast}</div>
      )}

      {g.finished && !dismissed && <ResultModal g={g} onClose={() => setDismissed(true)} onNext={nextMission} />}
    </div>
  );
}
