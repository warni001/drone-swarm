import type { GameApi } from '../game/useGame';
import { grade, pct1 } from '../sim/sim';
import { Btn } from './ui';

export function ResultModal({ g, onClose, onNext }: { g: GameApi; onClose: () => void; onNext: () => void }) {
  const m = g.sim.metrics();
  const v = g.verification;
  const gr = grade(m.score);
  const hex = (n: number) => n.toString(16).padStart(8, '0');
  const sandbox = g.setup.mode === 'sandbox' && g.sim.inputs.length === 0 && g.sim.cfg.autoOperator;
  return (
    <div className="fixed inset-0 z-50 flex items-center justify-center bg-black/70 p-4 backdrop-blur-sm">
      <div className="fade-in w-full max-w-lg rounded-2xl border border-slate-700 bg-slate-900 p-6 shadow-2xl">
        <div className="flex items-start justify-between">
          <div>
            <div className="text-[11px] uppercase tracking-[0.2em] text-slate-500">Mission complete · seed {g.setup.seed}</div>
            <div className="mt-1 font-mono text-5xl font-bold text-white">
              {m.score}
              <span className="ml-1 text-base font-normal text-slate-500">/ 10000</span>
            </div>
          </div>
          <div className="font-mono text-7xl font-black text-cyan-300">{gr}</div>
        </div>

        <div className="mt-4 grid grid-cols-3 gap-2 text-center">
          <div className="rounded-lg bg-slate-950/70 p-2">
            <div className="text-[10px] uppercase text-slate-500">freshness</div>
            <div className="font-mono text-lg text-cyan-300">{pct1(m.freshPm)}</div>
          </div>
          <div className="rounded-lg bg-slate-950/70 p-2">
            <div className="text-[10px] uppercase text-slate-500">heal rate</div>
            <div className="font-mono text-lg text-emerald-300">{pct1(m.healRatePm)}</div>
          </div>
          <div className="rounded-lg bg-slate-950/70 p-2">
            <div className="text-[10px] uppercase text-slate-500">pinned</div>
            <div className="font-mono text-lg text-violet-300">{m.pinnedTicks}t</div>
          </div>
        </div>
        <div className="mt-2 grid grid-cols-3 gap-2 text-center">
          <div className="rounded-lg bg-slate-950/70 p-2">
            <div className="text-[10px] uppercase text-slate-500">lor_events</div>
            <div className="font-mono text-lg text-red-300">{m.lorEvents}</div>
          </div>
          <div className="rounded-lg bg-slate-950/70 p-2">
            <div className="text-[10px] uppercase text-slate-500">integrity</div>
            <div className="font-mono text-lg text-fuchsia-300">{m.integrityFaults}</div>
          </div>
          <div className="rounded-lg bg-slate-950/70 p-2">
            <div className="text-[10px] uppercase text-slate-500">blocks lost</div>
            <div className="font-mono text-lg text-amber-300">{m.blocksInvalidated}</div>
          </div>
        </div>

        {v && (
          <div className={`mt-4 rounded-lg border p-3 text-xs ${v.identical ? 'border-emerald-500/40 bg-emerald-500/10 text-emerald-200' : 'border-red-500/40 bg-red-500/10 text-red-200'}`}>
            <div className="font-semibold">{v.identical ? '✔ Replay verified — bit-identical' : '✘ Replay diverged'}</div>
            <div className="mt-1 font-mono text-[11px] opacity-80">
              seed + schedule + {g.sim.inputs.length} recorded inputs → {v.events} events · log hash {hex(v.live)} = {hex(v.replay)}
            </div>
          </div>
        )}
        {sandbox && (
          <div className="mt-2 rounded-lg border border-slate-700 bg-slate-950/60 p-3 text-[11px] text-slate-400">
            Untouched sandbox run — the Rust CLI reproduces this hash:
            <code className="mt-1 block font-mono text-cyan-300">
              ibrief run --seed {g.setup.seed} --intensity {g.setup.intensity} → log_hash {hex(g.sim.logHash())}
            </code>
          </div>
        )}

        <div className="mt-5 flex justify-end gap-2">
          <Btn onClick={onClose}>Review run</Btn>
          <Btn tone="cyan" onClick={onNext}>
            Next mission →
          </Btn>
        </div>
      </div>
    </div>
  );
}
