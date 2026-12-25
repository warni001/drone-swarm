import type { GameApi } from '../game/useGame';
import { BEARER_COLORS, STATE_BADGE } from '../game/theme';
import type { Sim } from '../sim/sim';
import { cn } from '../utils/cn';
import { Btn, Panel } from './ui';

function Spark({ sim, i }: { sim: Sim; i: number }) {
  const N = 70;
  const truth = sim.truthHist[i].slice(-N);
  const st = sim.stateHist[i].slice(-N);
  const vals = [...truth, ...(st.filter((v) => v !== null) as number[])];
  if (vals.length < 2) return <div className="h-8" />;
  let lo = Math.min(...vals);
  let hi = Math.max(...vals);
  if (hi - lo < 40) {
    const mid = (hi + lo) / 2;
    lo = mid - 20;
    hi = mid + 20;
  }
  const x = (k: number) => (k / (N - 1)) * 100 + (N - truth.length) * (100 / (N - 1));
  const y = (v: number) => 30 - ((v - lo) / (hi - lo)) * 28 - 1;
  const tPath = truth.map((v, k) => `${k === 0 ? 'M' : 'L'}${x(k).toFixed(1)},${y(v).toFixed(1)}`).join(' ');
  let sPath = '';
  let pen = false;
  st.forEach((v, k) => {
    if (v === null) {
      pen = false;
      return;
    }
    sPath += `${pen ? 'L' : 'M'}${x(k).toFixed(1)},${y(v).toFixed(1)} `;
    pen = true;
  });
  return (
    <svg viewBox="0 0 100 30" preserveAspectRatio="none" className="h-8 w-full">
      <path d={tPath} fill="none" stroke="#475569" strokeWidth="1" vectorEffect="non-scaling-stroke" strokeDasharray="2 2" />
      <path d={sPath} fill="none" stroke="#22d3ee" strokeWidth="1.6" vectorEffect="non-scaling-stroke" />
    </svg>
  );
}

export function FleetPanel({ g }: { g: GameApi }) {
  const { sim } = g;
  const t = sim.t;
  const cfg = sim.arb.cfg;
  return (
    <Panel
      title="Fleet · arbitrated state"
      right={
        <span className="font-mono text-[11px] text-slate-500">
          dashed = ground truth · <span className="text-cyan-300">solid = arbitrator</span>
        </span>
      }
    >
      <div className="grid gap-3 sm:grid-cols-2 xl:grid-cols-3">
        {sim.arb.streams.map((s, i) => {
          const age = s.haveState ? t - s.stateTs : null;
          const ageW = age === null ? 100 : Math.min(100, (age / 40) * 100);
          const ageColor = age === null || age > 24 ? '#f87171' : age > sim.cfg.freshThreshold ? '#fbbf24' : '#34d399';
          const pinned = s.state === 'PINNED';
          const label = pinned ? (s.pin === 'EQUIVOCATION' ? 'PINNED · INTEGRITY' : 'PINNED · HARD DOWN') : s.state;
          const recovering = s.state === 'DEGRADED' || s.state === 'RESYNC';
          return (
            <div
              key={s.id}
              className={cn(
                'rounded-xl border bg-slate-950/60 p-3 transition',
                pinned ? (s.pin === 'EQUIVOCATION' ? 'border-fuchsia-500/50' : 'border-red-500/50') : 'border-slate-800',
              )}
            >
              <div className="flex items-center justify-between">
                <div className="flex items-center gap-2">
                  <span className="font-mono text-sm font-bold text-slate-100">INV-{String(s.id).padStart(2, '0')}</span>
                  <span className="rounded bg-slate-800 px-1 font-mono text-[10px] text-slate-400" title="origin id (0 = global anchor)">
                    {!s.haveState ? 'origin —' : s.origin === 0 ? '⚓ anchor' : `origin ${s.origin}`}
                  </span>
                </div>
                <span className={cn('rounded-full px-2 py-0.5 text-[10px] font-semibold ring-1', STATE_BADGE[s.state], pinned && 'pin-pulse')}>
                  {label}
                </span>
              </div>

              <div className="mt-2">
                <Spark sim={sim} i={i} />
              </div>

              <div className="mt-1 flex items-center justify-between font-mono text-[10px] text-slate-500">
                <span>age {age === null ? '—' : `${age}t`}</span>
                <span>seq {s.emittedSeq}</span>
                <span>ep {s.epoch === null ? '—' : (s.epoch >>> 0).toString(16).padStart(8, '0').slice(0, 4)}</span>
                <span>buf {s.pendingLen}</span>
              </div>
              <div className="mt-1 h-1 w-full rounded bg-slate-800">
                <div className="h-1 rounded transition-all duration-200" style={{ width: `${100 - ageW}%`, background: ageColor }} />
              </div>

              <div className="mt-2 flex h-4 items-center gap-1" title="hysteresis: consecutive valid recovery frames">
                {recovering ? (
                  <>
                    <span className="mr-1 text-[10px] text-slate-500">{s.gapOpen ? 'gap open · needs snapshot' : 'recovery'}</span>
                    {Array.from({ length: cfg.recoveryN }, (_, k) => (
                      <span key={k} className={cn('h-2 w-2 rounded-full', k < s.recovery ? 'bg-emerald-400' : 'bg-slate-700')} />
                    ))}
                  </>
                ) : (
                  <span className="text-[10px] text-slate-600">
                    {pinned ? (s.pin === 'EQUIVOCATION' ? 'frozen — only an authenticated resync snapshot releases it' : 'frozen — waiting for any live bearer') : 'stream healthy'}
                  </span>
                )}
              </div>

              <div className="mt-2 flex items-center gap-1.5">
                {sim.cfg.bearers.map((b, bi) => {
                  const on = sim.cfg.routes[i][bi];
                  const live = s.live[bi];
                  return (
                    <button
                      key={b.name}
                      onClick={() => g.setRoute(s.id, bi, !on)}
                      title={`${on ? 'Disable' : 'Enable'} route on ${b.name}`}
                      className={cn(
                        'flex flex-1 items-center justify-center gap-1 rounded-md border px-1 py-1 font-mono text-[10px] font-semibold transition',
                        on ? 'border-slate-600 bg-slate-800 text-slate-100' : 'border-slate-800 bg-transparent text-slate-600 hover:text-slate-400',
                      )}
                    >
                      <span
                        className="h-1.5 w-1.5 rounded-full"
                        style={{ background: on ? (live ? BEARER_COLORS[bi] : '#475569') : 'transparent', boxShadow: on && live ? `0 0 6px ${BEARER_COLORS[bi]}` : 'none', border: on ? 'none' : '1px solid #334155' }}
                      />
                      {b.name}
                    </button>
                  );
                })}
              </div>
              <div className="mt-2 flex gap-1.5">
                <Btn className="flex-1" tone="cyan" title="Ask the invader for a fresh absolute SNAPSHOT (heals an open gap)" onClick={() => g.command({ a: 'snapshot', invader: s.id })}>
                  Snapshot
                </Btn>
                <Btn className="flex-1" tone="fuchsia" title="Ask for a SNAPSHOT carrying snapshot_resync (releases an integrity pin)" onClick={() => g.command({ a: 'resync', invader: s.id })}>
                  Resync
                </Btn>
              </div>
            </div>
          );
        })}
      </div>
    </Panel>
  );
}
