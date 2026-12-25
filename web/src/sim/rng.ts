// Seeded, portable PRNG — exact twin of ibrief/src/rng.rs (mulberry32 + fmix32 derivation).
// No Math.random, no Date.now anywhere in src/sim: logical ticks and seeds only.

export function fmix32(h: number): number {
  h ^= h >>> 16;
  h = Math.imul(h, 0x85ebca6b);
  h ^= h >>> 13;
  h = Math.imul(h, 0xc2b2ae35);
  h ^= h >>> 16;
  return h >>> 0;
}

/** FNV-1a 32 bit over an ASCII string (event-log fingerprint). */
export function fnv32(s: string): number {
  let h = 0x811c9dc5;
  for (let i = 0; i < s.length; i++) {
    h ^= s.charCodeAt(i) & 0xff;
    h = Math.imul(h, 0x01000193);
  }
  return h >>> 0;
}

export const rotl32 = (x: number, n: number): number => ((x << n) | (x >>> (32 - n))) >>> 0;

export class Rng {
  private s: number;
  constructor(seed: number) {
    this.s = seed >>> 0;
  }

  static derive(seed: number, domain: number, index: number): Rng {
    const a = fmix32((seed ^ 0x9e3779b9) >>> 0);
    const b = fmix32((a ^ ((Math.imul(domain, 0x85ebca6b) + 0x1b873593) >>> 0)) >>> 0);
    const c = fmix32((b ^ ((Math.imul(index, 0xc2b2ae35) + 0x27d4eb2f) >>> 0)) >>> 0);
    return new Rng(c);
  }

  next(): number {
    this.s = (this.s + 0x6d2b79f5) >>> 0;
    let t = this.s;
    t = Math.imul(t ^ (t >>> 15), t | 1);
    t ^= t + Math.imul(t ^ (t >>> 7), t | 61);
    return (t ^ (t >>> 14)) >>> 0;
  }

  /** 0..n-1 (0 when n == 0). Always consumes one draw. */
  below(n: number): number {
    const v = this.next();
    return n === 0 ? 0 : v % n;
  }

  /** inclusive range */
  range(lo: number, hi: number): number {
    return lo + this.below(hi - lo + 1);
  }

  /** true with probability p percent. Always consumes one draw. */
  pct(p: number): boolean {
    return this.below(100) < p;
  }
}
