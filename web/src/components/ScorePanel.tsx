import type { GameApi } from '../game/useGame';
import { grade, pct1 } from '../sim/sim';
import { Bar, Panel, Stat } from './ui';

const GRADE_TONE: Record<string, string> = {
  S: 'text-cyan-300',
  A: 'text-emerald-300',
  B: 'text-lime-300',
  C: 'text-amber-300',
  D: 'text-orange-300',
  F: 'text-red-400',
};

export function ScorePanel({ g }: { g: GameApi }) {
  const m = g.sim.metrics();
  const started = m.ticks > 0;
  const gr = started ? grade(m.score) : '—';
  const dec = (v: number, d: number) => `${Math.floor(v / d)}.${String(v % d).padStart(String(d).length - 1, '0')}`;
  return (
    <Panel title="Score · freshness · healing · pinned time">
      <div className="flex items-end justify-between">
        <div>
          <div className="font-mono text-5xl font-bold leading-none tracking-tight text-white">
            {started ? m.score : 0}
            <span className="ml-1 text-sm font-normal text-slate-500">/ 10000</span>
          </div>
          <div className="mt-1 text-[11px] text-slate-500">
            tick {m.ticks} / {g.sim.cfg.ticks}
          </div>
        </div>
        <div className={`font-mono text-6xl font-black ${GRADE_TONE[gr] ?? 'text-slate-600'}`}>{gr}</div>
      </div>

      <div className="mt-4 space-y-3">
        <div>
          <div className="mb-1 flex justify-between text-xs">
            <span className="text-slate-300">
              State freshness <span className="text-slate-600">· 45%</span>
            </span>
            <span className="font-mono text-slate-200">{pct1(m.freshPm)}</span>
          </div>
          <Bar value={m.freshPm} color="#22d3ee" />
        </div>
        <div>
          <div className="mb-1 flex justify-between text-xs">
            <span className="text-slate-300">
              Gap healing <span className="text-slate-600">· 30%</span>
            </span>
            <span className="font-mono text-slate-200">
              {pct1(m.healRatePm)} <span className="text-slate-500">({m.gapsHealed}/{m.gapsOpened})</span>
            </span>
          </div>
          <Bar value={m.healRatePm} color="#34d399" />
        </div>
        <div>
          <div className="mb-1 flex justify-between text-xs">
            <span className="text-slate-300">
              Unpinned time <span className="text-slate-600">· 25%</span>
            </span>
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
        <Stat label="mean staleness" value={`${dec(m.meanStalenessX100, 100)}t`} sub={`pos err ${dec(m.meanPosErrorX100, 100)}`} />
        <Stat label="integrity faults" value={m.integrityFaults} sub={`${m.epochTransitions} epoch transitions`} tone={m.integrityFaults ? 'text-fuchsia-300' : undefined} />
        <Stat label="blocks invalidated" value={m.blocksInvalidated} sub={`${m.silentDrops} silent drops · ${m.dupsMerged} dups merged`} />
      </div>
    </Panel>
  );
}
