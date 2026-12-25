import { useState } from 'react';
import { ArbEvent, eventLine } from '../sim/arbitrator';
import type { GameApi } from '../game/useGame';
import { cn } from '../utils/cn';
import { Panel } from './ui';

type Filter = 'all' | 'state' | 'faults' | 'integrity';

const FILTERS: { id: Filter; label: string }[] = [
  { id: 'all', label: 'All' },
  { id: 'state', label: 'State' },
  { id: 'faults', label: 'Faults' },
  { id: 'integrity', label: 'Integrity' },
];

function passes(e: ArbEvent, f: Filter): boolean {
  const t = e.kind.type;
  switch (f) {
    case 'all':
      return t !== 'bearer';
    case 'state':
      return t === 'transition' || t === 'epoch_accepted' || t === 'lor_start' || t === 'lor_end';
    case 'faults':
      return t === 'fault_start' || t === 'fault_end' || t === 'gap_opened' || t === 'gap_healed' || t === 'blocks_invalidated';
    case 'integrity':
      return t === 'integrity_fault' || t === 'epoch_accepted' || t === 'reboot' || t === 'command';
  }
}

function tone(e: ArbEvent): string {
  const k = e.kind;
  switch (k.type) {
    case 'transition':
      return k.to === 'TRACKING' ? 'text-emerald-300' : k.to === 'DEGRADED' ? 'text-amber-300' : k.to === 'PINNED' ? 'text-red-300' : 'text-sky-300';
    case 'integrity_fault':
      return 'font-semibold text-fuchsia-300';
    case 'gap_opened':
    case 'blocks_invalidated':
      return 'text-orange-300';
    case 'gap_healed':
      return 'text-teal-300';
    case 'lor_start':
      return 'text-red-300';
    case 'lor_end':
      return 'text-slate-300';
    case 'fault_start':
    case 'fault_end':
      return 'text-slate-500';
    case 'command':
      return 'text-cyan-300';
    default:
      return 'text-slate-300';
  }
}

export function EventLog({ g }: { g: GameApi }) {
  const [filter, setFilter] = useState<Filter>('all');
  const events = g.sim.arb.events;
  const shown: ArbEvent[] = [];
  for (let i = events.length - 1; i >= 0 && shown.length < 120; i--) if (passes(events[i], filter)) shown.push(events[i]);
  return (
    <Panel
      title={`Event log · ${events.length} events`}
      right={
        <div className="flex gap-1">
          {FILTERS.map((f) => (
            <button
              key={f.id}
              onClick={() => setFilter(f.id)}
              className={cn(
                'rounded px-2 py-0.5 text-[10px] font-medium transition',
                filter === f.id ? 'bg-cyan-500/20 text-cyan-200' : 'text-slate-500 hover:text-slate-300',
              )}
            >
              {f.label}
            </button>
          ))}
        </div>
      }
      bodyClass="p-0"
    >
      <div className="h-72 overflow-y-auto px-3 py-2 font-mono text-[11px] leading-5">
        {shown.length === 0 && <div className="py-6 text-center text-slate-600">No events yet — press Play.</div>}
        {shown.map((e, i) => {
          const line = eventLine(e);
          return (
            <div key={`${events.length}-${i}`} className="flex gap-2 whitespace-nowrap">
              <span className="text-slate-600">{line.slice(2, 8)}</span>
              <span className="w-6 text-slate-500">{e.invader === 0 ? '··' : String(e.invader).padStart(2, '0')}</span>
              <span className={tone(e)}>{line.slice(16)}</span>
            </div>
          );
        })}
      </div>
    </Panel>
  );
}
