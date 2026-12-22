//! Deterministic PCG32 random generator built on `rand`'s traits.
//!
//! All crafting randomness (emulator rolls, simulator mass trials) goes
//! through this type so that a given seed always reproduces the same result.

use rand::{RngCore, SeedableRng};

/// PCG-XSH-RR 32-bit generator (O'Neill's pcg32).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Pcg32 {
    state: u64,
    inc: u64,
}

const MULT: u64 = 6364136223846793005;

impl Pcg32 {
    /// Create a generator from a `seed` and a `stream` selector.
    pub fn new(seed: u64, stream: u64) -> Self {
        let mut rng = Pcg32 {
            state: 0,
            inc: (stream << 1) | 1,
        };
        // Standard pcg32_srandom_r initialization.
        rng.state = rng.state.wrapping_mul(MULT).wrapping_add(rng.inc);
        rng.state = rng.state.wrapping_add(seed);
        rng.state = rng.state.wrapping_mul(MULT).wrapping_add(rng.inc);
        rng
    }

    /// Convenience constructor from a single `u64` seed (same as
    /// `SeedableRng::seed_from_u64`).
    pub fn seed_from_u64(seed: u64) -> Self {
        <Self as SeedableRng>::seed_from_u64(seed)
    }

    /// Raw PCG32 step.
    pub fn next_u32(&mut self) -> u32 {
        let old = self.state;
        self.state = old.wrapping_mul(MULT).wrapping_add(self.inc);
        let xorshifted = (((old >> 18) ^ old) >> 27) as u32;
        let rot = (old >> 59) as u32;
        xorshifted.rotate_right(rot)
    }

    /// Uniform float in `[0, 1)` with 53 bits of precision.
    pub fn next_f64(&mut self) -> f64 {
        // Combine two 32-bit outputs: 27 + 26 bits.
        let hi = (self.next_u32() >> 5) as u64; // 27 bits
        let lo = (self.next_u32() >> 6) as u64; // 26 bits
        ((hi << 26) | lo) as f64 / (1u64 << 53) as f64
    }

    /// Bernoulli trial: true with probability `p` (clamped to 0..=1).
    pub fn chance(&mut self, p: f64) -> bool {
        if p <= 0.0 {
            return false;
        }
        if p >= 1.0 {
            return true;
        }
        self.next_f64() < p
    }

    /// Uniform integer in `[0, n)`; returns 0 when `n == 0`.
    pub fn range_usize(&mut self, n: usize) -> usize {
        if n <= 1 {
            return 0;
        }
        let bound = n as u64;
        let threshold = bound.wrapping_neg() % bound; // 2^64 mod n
        loop {
            let r = self.next_u64();
            if r >= threshold {
                return (r % bound) as usize;
            }
        }
    }

    /// Uniform float in `[lo, hi)`.
    pub fn range_f64(&mut self, lo: f64, hi: f64) -> f64 {
        if hi <= lo {
            return lo;
        }
        lo + (hi - lo) * self.next_f64()
    }

    /// Roll a modifier value: integral if both bounds are whole numbers
    /// (inclusive), otherwise continuous uniform on `[min, max]`.
    pub fn roll_value(&mut self, min: f64, max: f64) -> f64 {
        if max <= min {
            return min;
        }
        let integral = (min.fract() == 0.0) && (max.fract() == 0.0);
        if integral {
            let span = (max - min).round() as u64 + 1;
            min + self.range_usize(span as usize) as f64
        } else {
            self.range_f64(min, max)
        }
    }

    /// Weighted index selection; returns `None` if total weight is <= 0.
    pub fn weighted_index(&mut self, weights: &[f64]) -> Option<usize> {
        let total: f64 = weights.iter().filter(|w| **w > 0.0 && w.is_finite()).sum();
        if total <= 0.0 {
            return None;
        }
        let mut pick = self.next_f64() * total;
        let mut last_valid = None;
        for (i, w) in weights.iter().enumerate() {
            if !(*w > 0.0) || !w.is_finite() {
                continue;
            }
            last_valid = Some(i);
            if pick < *w {
                return Some(i);
            }
            pick -= *w;
        }
        last_valid
    }
}

impl RngCore for Pcg32 {
    fn next_u32(&mut self) -> u32 {
        Pcg32::next_u32(self)
    }

    fn next_u64(&mut self) -> u64 {
        let hi = Pcg32::next_u32(self) as u64;
        let lo = Pcg32::next_u32(self) as u64;
        (hi << 32) | lo
    }

    fn fill_bytes(&mut self, dest: &mut [u8]) {
        let mut chunks = dest.chunks_exact_mut(4);
        for chunk in &mut chunks {
            chunk.copy_from_slice(&self.next_u32().to_le_bytes());
        }
        let rem = chunks.into_remainder();
        if !rem.is_empty() {
            let bytes = self.next_u32().to_le_bytes();
            rem.copy_from_slice(&bytes[..rem.len()]);
        }
    }

    fn try_fill_bytes(&mut self, dest: &mut [u8]) -> Result<(), rand::Error> {
        self.fill_bytes(dest);
        Ok(())
    }
}

impl SeedableRng for Pcg32 {
    type Seed = [u8; 16];

    fn from_seed(seed: Self::Seed) -> Self {
        let mut s = [0u8; 8];
        let mut t = [0u8; 8];
        s.copy_from_slice(&seed[..8]);
        t.copy_from_slice(&seed[8..]);
        Pcg32::new(u64::from_le_bytes(s), u64::from_le_bytes(t))
    }

    fn seed_from_u64(seed: u64) -> Self {
        Pcg32::new(seed, 0x853c49e6748fea9b)
    }
}

/// Mix a seed with a counter into a well-distributed 64-bit value
/// (SplitMix64 finalizer), used to derive independent per-trial seeds.
pub fn mix_seed(seed: u64, counter: u64) -> u64 {
    let mut z = seed.wrapping_add(counter.wrapping_mul(0x9e3779b97f4a7c15));
    z = (z ^ (z >> 30)).wrapping_mul(0xbf58476d1ce4e5b9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94d049bb133111eb);
    z ^ (z >> 31)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pcg32_is_deterministic_sequence() {
        let mut a = Pcg32::new(42, 0);
        let mut b = Pcg32::new(42, 0);
        for _ in 0..100 {
            assert_eq!(a.next_u32(), b.next_u32());
        }
        let mut c = Pcg32::new(43, 0);
        assert_ne!(Pcg32::new(42, 0).next_u32(), c.next_u32());
    }

    #[test]
    fn floats_and_ranges_stay_in_bounds() {
        let mut r = Pcg32::seed_from_u64(7);
        for _ in 0..1000 {
            let f = r.next_f64();
            assert!((0.0..1.0).contains(&f));
            let i = r.range_usize(5);
            assert!(i < 5);
        }
    }
}
