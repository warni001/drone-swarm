import { FAULT_COLORS, FAULT_HELP } from '../game/theme';
import type { GameApi } from '../game/useGame';
import { BEARER_COLORS } from '../game/theme';
import { faultLabel } from '../sim/fault';
import { Panel } from './ui';

export function BearerPanel({ g }: { g: GameApi }) {
  const { sim } = g;
  const t = sim.t;
  const upcoming = sim.schedule.faults
    .filter((f) => f.start >= t && f.start < t + 50)
    .sort((a, b) => a.start - b.start)
    .slice(0, 6);
  const upcomingActions = sim.schedule.actions.filter(([at]) => at >= t && at < t + 50);
  return (
    <Panel title="Radio bearers · fault injector">
      <div className="space-y-2.5">
        {sim.bearers.map((b, bi) => {
          const active = sim.activeNow[bi] ?? [];
          const routes = sim.cfg.routes.filter((r) => r[bi]).length;
          const st = b.stats;
          const lossPct = st.sent === 0 ? 0 : Math.round((st.dropped / st.sent) * 100);
          const down = active.some((k) => k.k === 'blackhole');
          return (
            <div key={b.profile.name} className="rounded-xl border border-slate-800 bg-slate-950/50 p-3">
              <div className="flex items-center justify-between">
                <div className="flex items-center gap-2">
                  <span className="h-2.5 w-2.5 rounded-full" style={{ background: down ? '#ef4444' : BEARER_COLORS[bi], boxShadow: `0 0 8px ${down ? '#ef4444' : BEARER_COLORS[bi]}` }} />
                  <span className="font-mono text-sm font-bold text-slate-100">{b.profile.name}</span>
                  <span className="text-[10px] text-slate-500">
                    {b.profile.latency}t latency · {b.profile.baseLossPct}% base loss
                  </span>
                </div>
                <span className="font-mono text-[10px] text-slate-400">{routes} routes</span>
              </div>
              <div className="mt-2 flex min-h-[20px] flex-wrap gap-1">
                {active.length === 0 && <span className="rounded bg-emerald-500/10 px-1.5 py-0.5 text-[10px] text-emerald-300 ring-1 ring-emerald-500/30">CLEAR</span>}
                {active.map((k, i) => (
                  <span
                    key={i}
                    title={FAULT_HELP[k.k]}
                    className="rounded px-1.5 py-0.5 text-[10px] font-semibold text-slate-950"
                    style={{ background: FAULT_COLORS[k.k] }}
                  >
                    {faultLabel(k)}
                  </span>
                ))}
              </div>
              <div className="mt-2 grid grid-cols-4 gap-1 font-mono text-[10px] text-slate-500">
                <span>tx {st.sent}</span>
                <span>rx {st.delivered}</span>
                <span>lost {lossPct}%</span>
                <span>q {b.backlog}</span>
              </div>
            </div>
          );
        })}
      </div>

      <div className="mt-4">
        <div className="mb-1.5 text-[10px] font-semibold uppercase tracking-[0.16em] text-slate-500">Threat forecast · next 50 ticks</div>
        {upcoming.length === 0 && upcomingActions.length === 0 && <div className="text-xs text-slate-600">Quiet skies ahead.</div>}
        <ul className="space-y-1">
          {upcoming.map((f, i) => (
            <li key={i} className="flex items-center justify-between rounded-md bg-slate-950/60 px-2 py-1 text-[11px]">
              <span className="flex items-center gap-2">
                <i className="inline-block h-2 w-2 rounded-sm" style={{ background: FAULT_COLORS[f.kind.k] }} />
                <span className="font-mono text-slate-300">{sim.cfg.bearers[f.bearer].name}</span>
                <span className="text-slate-400">{faultLabel(f.kind)}</span>
              </span>
              <span className="font-mono text-slate-500">
                in {f.start - t}t · {f.end - f.start}t long
              </span>
            </li>
          ))}
          {upcomingActions.map(([at, a], i) => (
            <li key={`a${i}`} className="flex items-center justify-between rounded-md bg-slate-950/60 px-2 py-1 text-[11px]">
              <span className="text-cyan-300">
                {a.a} · INV-{String(a.invader).padStart(2, '0')}
              </span>
              <span className="font-mono text-slate-500">in {at - t}t</span>
            </li>
          ))}
        </ul>
      </div>
    </Panel>
  );
}
