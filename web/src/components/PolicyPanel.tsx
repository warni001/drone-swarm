import type { GameApi } from '../game/useGame';
import { cn } from '../utils/cn';
import { Bar, Panel } from './ui';

export function PolicyPanel({ g }: { g: GameApi }) {
  const { sim } = g;
  const cfg = sim.arb.cfg;
  return (
    <Panel title="Arbitrator policy · radio budget">
      <div className="space-y-4">
        <div>
          <div className="mb-1 flex items-center justify-between text-xs">
            <span className="text-slate-300">Hysteresis N</span>
            <span className="font-mono text-cyan-300">{cfg.recoveryN} frames</span>
          </div>
          <input
            type="range"
            min={1}
            max={10}
            value={cfg.recoveryN}
            onChange={(e) => g.setPolicy(Number(e.target.value), cfg.gapWindow)}
            className="w-full"
          />
          <p className="mt-1 text-[10px] leading-relaxed text-slate-500">
            Consecutive valid recovery frames required before DEGRADED/RESYNC may return to TRACKING. Higher = no flapping, slower trust.
          </p>
        </div>
        <div>
          <div className="mb-1 flex items-center justify-between text-xs">
            <span className="text-slate-300">Gap window</span>
            <span className="font-mono text-cyan-300">{cfg.gapWindow} ticks</span>
          </div>
          <input
            type="range"
            min={3}
            max={20}
            value={cfg.gapWindow}
            onChange={(e) => g.setPolicy(cfg.recoveryN, Number(e.target.value))}
            className="w-full"
          />
          <p className="mt-1 text-[10px] leading-relaxed text-slate-500">
            How long a hole or half-received block may stall a stream. Longer = late frames can still fill it, but state ages meanwhile.
          </p>
        </div>

        <label className="flex cursor-pointer items-center justify-between rounded-lg border border-slate-800 bg-slate-950/50 px-3 py-2">
          <span>
            <span className="block text-xs text-slate-200">Auto-operator</span>
            <span className="block text-[10px] text-slate-500">requests snapshots for open gaps, resyncs integrity pins</span>
          </span>
          <button
            type="button"
            role="switch"
            aria-checked={sim.cfg.autoOperator}
            onClick={() => g.setOperator(!sim.cfg.autoOperator)}
            className={cn('relative h-5 w-9 rounded-full transition', sim.cfg.autoOperator ? 'bg-cyan-500' : 'bg-slate-700')}
          >
            <span className={cn('absolute top-0.5 h-4 w-4 rounded-full bg-white transition-all', sim.cfg.autoOperator ? 'left-[18px]' : 'left-0.5')} />
          </button>
        </label>

        <div>
          <div className="mb-1 flex items-center justify-between text-xs">
            <span className="text-slate-300">Radio budget</span>
            <span className="font-mono text-slate-200">
              {g.routesUsed}
              {g.budget !== null ? ` / ${g.budget}` : ''} routes
              {g.budget === null && <span className="ml-1 text-slate-500">(sandbox)</span>}
            </span>
          </div>
          <Bar value={g.routesUsed} max={g.budget ?? 18} color={g.budget !== null && g.routesUsed >= g.budget ? '#fbbf24' : '#22d3ee'} />
          <p className="mt-1 text-[10px] leading-relaxed text-slate-500">
            Each invader transmits on the bearers you enable. Move routes away from bearers in the forecast.
          </p>
        </div>
      </div>
    </Panel>
  );
}
