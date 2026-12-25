import { useCallback, useEffect, useMemo, useReducer, useRef, useState } from 'react';
import { Action, Schedule, generateSchedule } from '../sim/fault';
import { Sim, SimConfig, cloneConfig, newConfig, replay } from '../sim/sim';

export type RouteMode = 'budget' | 'sandbox';
export const BUDGET = 12;

export interface MissionSetup {
  seed: number;
  intensity: number;
  mode: RouteMode;
}

interface Game {
  sim: Sim;
  cfg0: SimConfig;
  schedule: Schedule;
  setup: MissionSetup;
}

function create(setup: MissionSetup): Game {
  const cfg = newConfig(setup.seed);
  if (setup.mode === 'budget') {
    // starter plan: every invader on two bearers (12 of 18 possible routes)
    cfg.routes = cfg.routes.map((_, i) => cfg.bearers.map((_, b) => b === i % 3 || b === (i + 1) % 3));
  }
  const schedule = generateSchedule(cfg.seed, cfg.ticks, cfg.bearers.length, cfg.invaders, setup.intensity);
  const cfg0 = cloneConfig(cfg);
  return { sim: new Sim(cfg, schedule), cfg0, schedule, setup };
}

export function useGame() {
  const [, force] = useReducer((x: number) => x + 1, 0);
  const ref = useRef<Game | null>(null);
  if (ref.current === null) ref.current = create({ seed: 42, intensity: 1, mode: 'budget' });
  const game = ref.current;
  const [running, setRunning] = useState(false);
  const [speed, setSpeed] = useState(2);
  const [toast, setToast] = useState<string | null>(null);
  const acc = useRef(0);

  useEffect(() => {
    if (!running) return;
    const id = setInterval(() => {
      const g = ref.current!;
      acc.current += speed * 0.5;
      while (acc.current >= 1 && !g.sim.done) {
        g.sim.step();
        acc.current -= 1;
      }
      if (g.sim.done) setRunning(false);
      force();
    }, 50);
    return () => clearInterval(id);
  }, [running, speed]);

  useEffect(() => {
    if (!toast) return;
    const id = setTimeout(() => setToast(null), 2400);
    return () => clearTimeout(id);
  }, [toast]);

  const launch = useCallback((setup: MissionSetup) => {
    ref.current = create(setup);
    acc.current = 0;
    setRunning(false);
    setToast(null);
    force();
  }, []);

  const sim = game.sim;
  const routesUsed = sim.cfg.routes.reduce((s, r) => s + r.filter(Boolean).length, 0);
  const budget = game.setup.mode === 'budget' ? BUDGET : null;

  const setRoute = useCallback((invader: number, bearer: number, on: boolean) => {
    const g = ref.current!;
    const used = g.sim.cfg.routes.reduce((s, r) => s + r.filter(Boolean).length, 0);
    if (on && g.setup.mode === 'budget' && used >= BUDGET) {
      setToast(`Radio budget exhausted (${BUDGET} routes). Free a route first.`);
      return;
    }
    g.sim.play({ type: 'route', invader, bearer, on });
    force();
  }, []);

  const command = useCallback((action: Action) => {
    ref.current!.sim.play({ type: 'action', action });
    force();
  }, []);

  const setPolicy = useCallback((recoveryN: number, gapWindow: number) => {
    ref.current!.sim.play({ type: 'policy', recoveryN, gapWindow });
    force();
  }, []);

  const setOperator = useCallback((on: boolean) => {
    ref.current!.sim.play({ type: 'operator', on });
    force();
  }, []);

  const stepOnce = useCallback(() => {
    ref.current!.sim.step();
    force();
  }, []);

  const finishNow = useCallback(() => {
    ref.current!.sim.runToEnd();
    setRunning(false);
    force();
  }, []);

  const finished = sim.done;

  /** Replay the whole game from (seed, schedule, recorded inputs) and compare bit-for-bit. */
  const verification = useMemo(() => {
    if (!finished) return null;
    const g = ref.current!;
    const again = replay(g.cfg0, g.schedule, g.sim.inputs, g.sim.cfg.ticks);
    const live = g.sim.logHash();
    const rep = again.logHash();
    return { live, replay: rep, identical: live === rep && g.sim.eventLog() === again.eventLog(), events: g.sim.arb.events.length };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [finished, game]);

  return {
    sim,
    schedule: game.schedule,
    setup: game.setup,
    running,
    setRunning,
    speed,
    setSpeed,
    launch,
    setRoute,
    command,
    setPolicy,
    setOperator,
    stepOnce,
    finishNow,
    finished,
    verification,
    routesUsed,
    budget,
    toast,
    setToast,
  };
}

export type GameApi = ReturnType<typeof useGame>;
