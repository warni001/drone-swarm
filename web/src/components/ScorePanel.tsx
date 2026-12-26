import type { GameApi } from '../game/useGame';
import { dec, pct1 } from '../sim/sim';
import { Bar, Panel, Stat } from './ui';

export function ScorePanel({ g }: { g: GameApi }) {
  const m = g.sim.metrics();
  return (
    <Panel title="Run metrics" right={<span className="font-mono text-xs text-slate-400">tick {m.ticks} / {g.sim.cfg.ticks}</span>}>
      <div className="space-y-3">
        <div>
          <div className="mb-1 flex justify-between text-xs">
            <span className="text-slate-300">State freshness</span>
            <span className="font-mono text-slate-200">{pct1(m.freshPm)}</span>
          </div>
          <Bar value={m.freshPm} color="#22d3ee" />
        </div>
        <div>
          <div className="mb-1 flex justify-between text-xs">
            <span className="text-slate-300">Gap healing</span>
            <span className="font-mono text-slate-200">
              {pct1(m.healRatePm)} <span className="text-slate-500">({m.gapsHealed}/{m.gapsOpened})</span>
            </span>
          </div>
          <Bar value={m.healRatePm} color="#34d399" />
        </div>
        <div>
          <div className="mb-1 flex justify-between text-xs">
            <span className="text-slate-300">Unpinned time</span>
            <span className="font-mono text-slate-200">
              {pct1(1000 - m.pinnedPm)} <span className="text-slate-500">({m.pinnedTicks} pinned ticks)</span>
            </span>
          </div>
          <Bar value={1000 - m.pinnedPm} color="#a78bfa" />
        </div>
      </div>

      <div className="mt-4 grid grid-cols-2 gap-2">
        <Stat label="lor_events" value={m.lorEvents} sub="loss of reception" tone={m.lorEvents ? 'text-red-300' : undefined} />
        <Stat label="pinned duration" value={`${m.pinnedTicks}t`} sub={`${m.pinnedHardDownTicks} down · ${m.pinnedEquivocationTicks} integrity`} />
        <Stat label="heal rate" value={pct1(m.healRatePm)} sub={`mean ${dec(m.meanHealTicksX10, 10)}t to heal`} />
        <Stat label="mean staleness" value={`${dec(m.meanStalenessX100, 100)}t`} sub={`mean position error: ${dec(m.meanPosErrorX100, 100)}`} />
        <Stat label="integrity faults" value={m.integrityFaults} sub={`${m.epochTransitions} epoch transitions`} tone={m.integrityFaults ? 'text-fuchsia-300' : undefined} />
        <Stat label="blocks invalidated" value={m.blocksInvalidated} sub={`${m.silentDrops} silent drops · ${m.dupsMerged} dups merged`} />
      </div>
    </Panel>
  );
}
