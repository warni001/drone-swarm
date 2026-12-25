import { useMemo } from 'react';
import { FAULT_COLORS, TL_COLORS, TL_NAMES } from '../game/theme';
import type { GameApi } from '../game/useGame';
import { faultLabel } from '../sim/fault';
import { Panel } from './ui';

const ROW_H = 13;
const GAP = 2;
const B_H = 11;

interface Seg {
  from: number;
  to: number;
  v: number;
}

function rle(row: number[]): Seg[] {
  const out: Seg[] = [];
  row.forEach((v, i) => {
    const last = out[out.length - 1];
    if (last && last.v === v) last.to = i + 1;
    else out.push({ from: i, to: i + 1, v });
  });
  return out;
}

export function TimelinePanel({ g }: { g: GameApi }) {
  const { sim } = g;
  const ticks = sim.cfg.ticks;
  const n = sim.cfg.invaders;
  const nb = sim.cfg.bearers.length;
  const invH = n * (ROW_H + GAP);
  const bearerTop = invH + 10;
  const H = bearerTop + nb * (B_H + GAP);

  const markers = useMemo(() => {
    return sim.arb.events
      .filter((e) => e.invader > 0 && (e.kind.type === 'integrity_fault' || e.kind.type === 'lor_start' || e.kind.type === 'reboot'))
      .map((e) => ({ t: e.t, inv: e.invader, type: e.kind.type }));
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [sim.arb.events.length, sim]);

  const faultSegs = sim.schedule.faults;
  const ticksDone = sim.t;

  return (
    <Panel
      title="Terminal timeline · per-invader state transitions"
      right={
        <div className="hidden flex-wrap items-center gap-x-3 gap-y-1 text-[10px] text-slate-400 md:flex">
          {[0, 4, 1, 2, 3].map((c) => (
            <span key={c} className="flex items-center gap-1">
              <i className="inline-block h-2 w-2 rounded-sm" style={{ background: TL_COLORS[c] }} />
              {TL_NAMES[c]}
            </span>
          ))}
        </div>
      }
    >
      <div className="flex gap-2">
        <div className="flex shrink-0 flex-col font-mono text-[10px] text-slate-500" style={{ width: 44 }}>
          {sim.timeline.map((_, i) => (
            <div key={i} style={{ height: ROW_H + GAP, lineHeight: `${ROW_H}px` }}>
              inv {String(i + 1).padStart(2, '0')}
            </div>
          ))}
          <div style={{ height: 10 }} />
          {sim.cfg.bearers.map((b) => (
            <div key={b.name} style={{ height: B_H + GAP, lineHeight: `${B_H}px` }}>
              {b.name}
            </div>
          ))}
        </div>
        <div className="relative min-w-0 flex-1">
          <svg viewBox={`0 0 ${ticks} ${H}`} preserveAspectRatio="none" width="100%" height={H} shapeRendering="crispEdges" className="block rounded bg-slate-950/70">
            {sim.timeline.map((row, i) =>
              rle(row).map((s, k) => (
                <rect key={`${i}-${k}`} x={s.from} y={i * (ROW_H + GAP)} width={s.to - s.from} height={ROW_H} fill={TL_COLORS[s.v]} opacity={0.92} />
              )),
            )}
            {/* upcoming faults ghosted so the player can plan */}
            {faultSegs.map((f, k) => (
              <rect
                key={`f${k}`}
                x={f.start}
                y={bearerTop + f.bearer * (B_H + GAP)}
                width={Math.max(0, f.end - f.start)}
                height={B_H}
                fill={FAULT_COLORS[f.kind.k]}
                opacity={f.start < ticksDone ? 0.9 : 0.22}
              >
                <title>{`${sim.cfg.bearers[f.bearer].name} ${faultLabel(f.kind)} ${f.start}–${f.end}`}</title>
              </rect>
            ))}
            {markers.map((m, k) => (
              <rect
                key={`m${k}`}
                x={m.t}
                y={(m.inv - 1) * (ROW_H + GAP) - 1}
                width={1.6}
                height={ROW_H + 2}
                fill={m.type === 'integrity_fault' ? '#ffffff' : m.type === 'lor_start' ? '#0b1020' : '#22d3ee'}
              />
            ))}
            <rect x={ticksDone} y={0} width={Math.max(ticks - ticksDone, 0)} height={invH} fill="#020617" opacity={0.55} />
            <rect x={Math.min(ticksDone, ticks - 1)} y={0} width={1.4} height={H} fill="#f8fafc" opacity={0.9} />
          </svg>
          <div className="mt-1 flex justify-between font-mono text-[10px] text-slate-600">
            {[0, 0.25, 0.5, 0.75, 1].map((p) => (
              <span key={p}>{Math.round(ticks * p)}</span>
            ))}
          </div>
        </div>
      </div>
      <div className="mt-2 flex flex-wrap gap-x-4 gap-y-1 text-[10px] text-slate-500">
        <span>
          <i className="mr-1 inline-block h-2 w-0.5 bg-white align-middle" />
          integrity fault
        </span>
        <span>
          <i className="mr-1 inline-block h-2 w-0.5 bg-cyan-400 align-middle" />
          reboot
        </span>
        <span>
          <i className="mr-1 inline-block h-2 w-0.5 bg-slate-900 align-middle ring-1 ring-slate-500" />
          loss of reception
        </span>
        <span>faint bars = forecast faults, solid = active / past</span>
      </div>
    </Panel>
  );
}
