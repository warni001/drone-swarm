import { useState } from 'react';
import type { GameApi } from '../game/useGame';
import { FRAME_TYPE_NAMES, MARKER_NAMES } from '../sim/wire';
import { cn } from '../utils/cn';
import { Panel } from './ui';

const FIELDS: { name: string; len: number; color: string; note: string }[] = [
  { name: 'ver|type', len: 1, color: '#22d3ee', note: 'hi nibble version=1, lo nibble type: 0 STATE · 1 HEARTBEAT · 2 SNAPSHOT' },
  { name: 'flags', len: 1, color: '#38bdf8', note: 'bit0 snapshot_resync · bits1-2 block marker (BEGIN/MID/END) · rest reserved=0' },
  { name: 'invader', len: 2, color: '#818cf8', note: 'space_invader_id' },
  { name: 'epoch', len: 4, color: '#a78bfa', note: '4-byte random boot nonce' },
  { name: 'seq', len: 4, color: '#c084fc', note: 'monotonic state seq (heartbeats count separately)' },
  { name: 'timestamp', len: 4, color: '#e879f9', note: 'sender logical tick' },
  { name: 'pos Δ', len: 2, color: '#f472b6', note: 'int16 saturating position delta (absolute in SNAPSHOT)' },
  { name: 'vel', len: 2, color: '#fb7185', note: 'int16 velocity' },
  { name: 'origin', len: 2, color: '#fb923c', note: 'pre-shared origin table id, 0 = global anchor' },
  { name: 'auth tag', len: 12, color: '#64748b', note: 'simulated MAC (not real crypto), covers bytes 0..22' },
];

export function ProtocolPanel({ g }: { g: GameApi }) {
  const { sim } = g;
  const [open, setOpen] = useState(true);
  const frames = [...sim.recentFrames].reverse().slice(0, 9);
  return (
    <Panel
      title="Wire frame · 34 bytes big-endian"
      right={
        <button className="text-[10px] text-slate-500 hover:text-slate-300" onClick={() => setOpen(!open)}>
          {open ? 'collapse' : 'expand'}
        </button>
      }
    >
      <div className="flex h-9 w-full overflow-hidden rounded-md ring-1 ring-slate-700">
        {FIELDS.map((f) => (
          <div
            key={f.name}
            title={`${f.name} · ${f.len}B — ${f.note}`}
            className="flex items-center justify-center overflow-hidden border-r border-slate-950/60 text-[9px] font-semibold text-slate-950"
            style={{ flex: f.len, background: f.color }}
          >
            {f.len >= 4 ? f.name : ''}
          </div>
        ))}
      </div>
      <div className="mt-1 flex justify-between font-mono text-[9px] text-slate-600">
        <span>0</span>
        <span>22</span>
        <span>34</span>
      </div>
      <div className="mt-2 flex flex-wrap gap-x-3 gap-y-1">
        {FIELDS.map((f) => (
          <span key={f.name} title={f.note} className="flex items-center gap-1 font-mono text-[10px] text-slate-400">
            <i className="inline-block h-2 w-2 rounded-sm" style={{ background: f.color }} />
            {f.name}
            <span className="text-slate-600">{f.len}B</span>
          </span>
        ))}
      </div>
      <p className="mt-2 text-[11px] leading-relaxed text-slate-500">
        No bearer_id, no block_id, no fragmentation. The arbitrator learns the bearer only from the ingress port; blocks are delimited by BEGIN/MID/END markers on consecutive seqs.
      </p>

      {open && (
        <div className="mt-3">
          <div className="mb-1 text-[10px] font-semibold uppercase tracking-[0.16em] text-slate-500">Frame inspector · last delivered</div>
          <div className="overflow-x-auto">
            <table className="w-full min-w-[420px] font-mono text-[10px]">
              <thead className="text-left text-slate-600">
                <tr>
                  <th className="pr-2">t</th>
                  <th className="pr-2">bearer</th>
                  <th className="pr-2">type</th>
                  <th className="pr-2">inv</th>
                  <th className="pr-2">seq</th>
                  <th className="pr-2">blk</th>
                  <th className="pr-2">pos</th>
                  <th>wire</th>
                </tr>
              </thead>
              <tbody>
                {frames.length === 0 && (
                  <tr>
                    <td colSpan={8} className="py-3 text-center text-slate-600">
                      press play to see frames arrive
                    </td>
                  </tr>
                )}
                {frames.map((fv, i) => {
                  const d = fv.decoded;
                  const bad = typeof d === 'string';
                  return (
                    <tr key={`${fv.t}-${i}`} className={cn('border-t border-slate-800/70', bad ? 'text-red-300/80' : 'text-slate-300')}>
                      <td className="pr-2 text-slate-500">{fv.t}</td>
                      <td className="pr-2">{sim.cfg.bearers[fv.bearer].name}</td>
                      {bad ? (
                        <td colSpan={5} className="pr-2">
                          invalid ({d}) → silent drop
                        </td>
                      ) : (
                        <>
                          <td className="pr-2">{FRAME_TYPE_NAMES[d.ftype].slice(0, 5)}{d.resync ? '+R' : ''}</td>
                          <td className="pr-2">{d.invader}</td>
                          <td className="pr-2">{d.seq}</td>
                          <td className="pr-2">{MARKER_NAMES[d.marker]}</td>
                          <td className="pr-2">{d.pos}</td>
                        </>
                      )}
                      <td className="max-w-[120px] truncate text-slate-600" title={fv.hex}>
                        {fv.hex.slice(0, 22)}…
                      </td>
                    </tr>
                  );
                })}
              </tbody>
            </table>
          </div>
        </div>
      )}
    </Panel>
  );
}
