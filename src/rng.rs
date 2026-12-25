//! Seeded, portable PRNG. No wall-clock and no OS entropy anywhere in the core.
//!
//! The generator is `mulberry32` (32-bit state, wrapping arithmetic only) so the
//! exact same stream can be reproduced in any language (the web twin of this
//! crate does exactly that). Independent sub-streams are derived from the master
//! seed with [`Rng::derive`], so changing e.g. routing does not perturb the
//! random draws of unrelated components.

/// MurmurHash3 32-bit finalizer. Also used as the mixer of the simulated MAC.
pub fn fmix32(mut h: u32) -> u32 {
    h ^= h >> 16;
    h = h.wrapping_mul(0x85EB_CA6B);
    h ^= h >> 13;
    h = h.wrapping_mul(0xC2B2_AE35);
    h ^= h >> 16;
    h
}

/// FNV-1a over bytes (32 bit). Used to fingerprint event logs.
pub fn fnv32(data: &[u8]) -> u32 {
    let mut h: u32 = 0x811C_9DC5;
    for &b in data {
        h ^= b as u32;
        h = h.wrapping_mul(0x0100_0193);
    }
    h
}

#[derive(Clone, Debug)]
pub struct Rng {
    state: u32,
}

impl Rng {
    pub fn new(seed: u32) -> Self {
        Rng { state: seed }
    }

    /// Derive an independent stream from `(seed, domain, index)`.
    pub fn derive(seed: u32, domain: u32, index: u32) -> Self {
        let a = fmix32(seed ^ 0x9E37_79B9);
        let b = fmix32(a ^ domain.wrapping_mul(0x85EB_CA6B).wrapping_add(0x1B87_3593));
        let c = fmix32(b ^ index.wrapping_mul(0xC2B2_AE35).wrapping_add(0x27D4_EB2F));
        Rng { state: c }
    }

    pub fn next_u32(&mut self) -> u32 {
        self.state = self.state.wrapping_add(0x6D2B_79F5);
        let mut t = self.state;
        t = (t ^ (t >> 15)).wrapping_mul(t | 1);
        t ^= t.wrapping_add((t ^ (t >> 7)).wrapping_mul(t | 61));
        t ^ (t >> 14)
    }

    /// Uniform-ish value in `0..n` (`0` when `n == 0`). Always consumes one draw.
    pub fn below(&mut self, n: u32) -> u32 {
        let v = self.next_u32();
        if n == 0 {
            0
        } else {
            v % n
        }
    }

    /// Inclusive range.
    pub fn range_i32(&mut self, lo: i32, hi: i32) -> i32 {
        lo + self.below((hi - lo + 1) as u32) as i32
    }

    /// True with probability `p` percent. Always consumes one draw.
    pub fn pct(&mut self, p: u32) -> bool {
        self.below(100) < p
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn same_seed_same_stream() {
        let mut a = Rng::new(42);
        let mut b = Rng::new(42);
        for _ in 0..1000 {
            assert_eq!(a.next_u32(), b.next_u32());
        }
    }

    #[test]
    fn derived_streams_differ() {
        let mut a = Rng::derive(1, 1, 0);
        let mut b = Rng::derive(1, 1, 1);
        let mut c = Rng::derive(1, 2, 0);
        let (x, y, z) = (a.next_u32(), b.next_u32(), c.next_u32());
        assert!(x != y && y != z && x != z);
    }

    #[test]
    fn known_vector_is_stable() {
        // Golden values: the web twin (src/sim/rng.ts) asserts the very same numbers.
        let mut r = Rng::new(1);
        let got = [r.next_u32(), r.next_u32(), r.next_u32()];
        assert_eq!(got, GOLDEN_SEED1);
    }

    const GOLDEN_SEED1: [u32; 3] = [0xA087_EAF3, 0x00B3_49C9, 0x8706_C4EB];
}
