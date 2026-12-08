//! Bit-depth reduction: the quantizer, its dither and the noise source both use.

use nice_plug::prelude::Enum;

/// Where the quantizer puts its levels.
#[derive(Enum, Debug, Clone, Copy, PartialEq, Eq)]
pub enum QuantizeMode {
    /// A level at zero, like an integer converter: `n` bits give the levels `k * q` for
    /// `k = -2^(n-1) ..= 2^(n-1) - 1`, with `q = 2 / 2^n`. Silence stays silent.
    #[name = "Mid-tread"]
    MidTread,
    /// Levels between the steps, symmetric around zero: `(k + 1/2) * q` for the same `k`.
    /// There is no zero level, so silence sits half a step off zero.
    #[name = "Mid-rise"]
    MidRise,
}

/// The bit depth's range.
pub const MIN_BITS: f32 = 1.0;
pub const MAX_BITS: f32 = 24.0;

/// The size of one step at `bits` bits over the range -1..1. `bits` may be fractional: the
/// number of levels `2^bits` then isn't a whole number, and the step falls between those of
/// the bit depths around it.
pub fn step(bits: f64) -> f64 {
    2.0 / bits.exp2()
}

/// Rounds `x` to the grid of `bits` bits, clamped to the levels inside -1..1.
///
/// At a whole number of bits `n`, the output takes exactly `2^n` values over any input range
/// wide enough. The work is done in f64, so 24 bits stays exact.
pub fn quantize(x: f64, bits: f64, mode: QuantizeMode) -> f64 {
    let q = step(bits);
    // The highest and lowest index whose level is still inside -1..1. At whole bit depths
    // that's 2^(n-1) - 1 and -2^(n-1), so there are 2^n of them.
    let half = 1.0 / q;
    match mode {
        QuantizeMode::MidTread => {
            // Like two's complement: -1 is a level, +1 isn't.
            let k = (x / q).round().clamp(-half.floor(), half.ceil() - 1.0);
            // Adding zero turns -0 into 0, so silence has a single level.
            (k + 0.0) * q
        }
        QuantizeMode::MidRise => {
            let k = (x / q)
                .floor()
                .clamp(-(half + 0.5).floor(), (half - 0.5).floor());
            (k + 0.5) * q
        }
    }
}

/// A small, fast, deterministic noise source (xorshift32), for dither and jitter.
#[derive(Debug, Clone)]
pub struct Noise {
    state: u32,
}

impl Noise {
    pub fn new(seed: u32) -> Self {
        Self { state: seed.max(1) }
    }

    fn next_u32(&mut self) -> u32 {
        let mut x = self.state;
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        self.state = x;
        x
    }

    /// Uniform in -0.5..0.5, symmetric around zero.
    pub fn uniform(&mut self) -> f64 {
        // The top 24 bits, centred: (i + 0.5) / 2^24 - 0.5 has a mean of exactly zero.
        let i = (self.next_u32() >> 8) as f64;
        (i + 0.5) / 16_777_216.0 - 0.5
    }

    /// Triangular in -1..1: the sum of two uniforms, the TPDF that removes the quantization
    /// error's dependence on the signal when scaled to one step.
    pub fn triangular(&mut self) -> f64 {
        self.uniform() + self.uniform()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeSet;

    /// The distinct outputs for a dense sweep from -1.5 to 1.5.
    fn levels(bits: f64, mode: QuantizeMode) -> BTreeSet<u64> {
        let n = 200_000;
        (0..=n)
            .map(|i| -1.5 + 3.0 * i as f64 / n as f64)
            .map(|x| quantize(x, bits, mode).to_bits())
            .collect()
    }

    #[test]
    fn whole_bit_depths_give_exactly_two_to_the_n_levels() {
        for mode in [QuantizeMode::MidTread, QuantizeMode::MidRise] {
            for n in 1..=12 {
                assert_eq!(levels(n as f64, mode).len(), 1 << n, "{n} bits, {mode:?}");
            }
        }
    }

    #[test]
    fn levels_stay_inside_full_scale() {
        for mode in [QuantizeMode::MidTread, QuantizeMode::MidRise] {
            for bits in [1.0, 1.5, 2.0, 3.3, 8.0, 16.0, 24.0] {
                for x in [-10.0, -1.0, -0.999, 0.0, 0.999, 1.0, 10.0] {
                    let y = quantize(x, bits, mode);
                    assert!((-1.0..=1.0).contains(&y), "{bits} {mode:?} {x} -> {y}");
                }
            }
        }
    }

    #[test]
    fn one_bit_levels() {
        let tread: Vec<f64> = levels(1.0, QuantizeMode::MidTread)
            .into_iter()
            .map(f64::from_bits)
            .collect();
        let mut tread = tread;
        tread.sort_by(f64::total_cmp);
        assert_eq!(tread, vec![-1.0, 0.0]);
        let mut rise: Vec<f64> = levels(1.0, QuantizeMode::MidRise)
            .into_iter()
            .map(f64::from_bits)
            .collect();
        rise.sort_by(f64::total_cmp);
        assert_eq!(rise, vec![-0.5, 0.5]);
    }

    #[test]
    fn mid_tread_keeps_silence_and_mid_rise_does_not() {
        assert_eq!(quantize(0.0, 4.0, QuantizeMode::MidTread), 0.0);
        assert_eq!(quantize(0.0, 4.0, QuantizeMode::MidRise), 0.0625);
    }

    #[test]
    fn twenty_four_bits_is_nearly_transparent() {
        let q = step(24.0);
        for i in 0..1000 {
            let x = (i as f64 * 0.001_234_5).sin() * 0.9;
            assert!((quantize(x, 24.0, QuantizeMode::MidTread) - x).abs() <= q / 2.0 + 1e-15);
        }
    }

    #[test]
    fn fractional_bits_fall_between_whole_ones() {
        let count = |b| levels(b, QuantizeMode::MidTread).len();
        assert!(count(3.0) < count(3.5) && count(3.5) < count(4.0));
    }

    #[test]
    fn noise_is_zero_mean_and_bounded() {
        let mut noise = Noise::new(1234);
        let n = 1_000_000;
        let (mut sum_u, mut sum_t) = (0.0, 0.0);
        for _ in 0..n {
            let u = noise.uniform();
            let t = noise.triangular();
            assert!((-0.5..=0.5).contains(&u));
            assert!((-1.0..=1.0).contains(&t));
            sum_u += u;
            sum_t += t;
        }
        assert!((sum_u / n as f64).abs() < 2e-3);
        assert!((sum_t / n as f64).abs() < 3e-3);
    }
}
