import type { ReactNode } from 'react';
import { cn } from '../utils/cn';

export function Panel({
  title,
  right,
  children,
  className,
  bodyClass,
}: {
  title: string;
  right?: ReactNode;
  children: ReactNode;
  className?: string;
  bodyClass?: string;
}) {
  return (
    <section className={cn('rounded-2xl border border-slate-800/80 bg-slate-900/60 shadow-xl shadow-black/30 backdrop-blur', className)}>
      <header className="flex items-center justify-between gap-3 border-b border-slate-800/80 px-4 py-2.5">
        <h2 className="text-[11px] font-semibold uppercase tracking-[0.18em] text-slate-400">{title}</h2>
        {right}
      </header>
      <div className={cn('p-4', bodyClass)}>{children}</div>
    </section>
  );
}

export function Stat({ label, value, sub, tone }: { label: string; value: ReactNode; sub?: ReactNode; tone?: string }) {
  return (
    <div className="rounded-lg border border-slate-800 bg-slate-950/50 px-3 py-2">
      <div className="text-[10px] uppercase tracking-wider text-slate-500">{label}</div>
      <div className={cn('font-mono text-lg font-semibold leading-tight text-slate-100', tone)}>{value}</div>
      {sub && <div className="mt-0.5 text-[10px] text-slate-500">{sub}</div>}
    </div>
  );
}

export function Bar({ value, max = 1000, color, className }: { value: number; max?: number; color: string; className?: string }) {
  const w = Math.max(0, Math.min(100, (value / max) * 100));
  return (
    <div className={cn('h-1.5 w-full overflow-hidden rounded-full bg-slate-800', className)}>
      <div className="h-full rounded-full transition-all duration-300" style={{ width: `${w}%`, background: color }} />
    </div>
  );
}

export function Btn({
  children,
  onClick,
  disabled,
  tone = 'slate',
  className,
  title,
}: {
  children: ReactNode;
  onClick?: () => void;
  disabled?: boolean;
  tone?: 'slate' | 'cyan' | 'amber' | 'fuchsia' | 'emerald';
  className?: string;
  title?: string;
}) {
  const tones = {
    slate: 'border-slate-700 bg-slate-800/70 text-slate-200 hover:bg-slate-700/70',
    cyan: 'border-cyan-500/40 bg-cyan-500/15 text-cyan-200 hover:bg-cyan-500/25',
    amber: 'border-amber-500/40 bg-amber-500/10 text-amber-200 hover:bg-amber-500/20',
    fuchsia: 'border-fuchsia-500/40 bg-fuchsia-500/10 text-fuchsia-200 hover:bg-fuchsia-500/20',
    emerald: 'border-emerald-500/40 bg-emerald-500/15 text-emerald-200 hover:bg-emerald-500/25',
  };
  return (
    <button
      title={title}
      disabled={disabled}
      onClick={onClick}
      className={cn(
        'rounded-md border px-2.5 py-1 text-xs font-medium transition disabled:cursor-not-allowed disabled:opacity-40',
        tones[tone],
        className,
      )}
    >
      {children}
    </button>
  );
}
