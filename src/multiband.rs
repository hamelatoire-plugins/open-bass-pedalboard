//! The multiband compressor (ADR 0056): the bass splits at 150 Hz into a low band and a high band,
//! each with its own detector and gain reduction, so a slap's top click doesn't pump the lows.
//! Two bands, not three: the ADR's measurements show the two-band layout is the one to build first.
//!
//! The crossover is the same fourth-order Linkwitz-Riley split as the Split pedal (ADR 0046): the
//! two bands add back up flat in magnitude, with zero latency. Each band's detector is the single
//! compressor's 20 ms mean square (ADR 0026), its gain reduction is smoothed with the same two-stage
//! release, and the curve is the compressor's `comp_gain_db`, at a fixed 4:1 ratio.
//!
//! Controls: Comp is how far over the threshold the bass goes (the detector offset for both bands,
//! and zero is a bit-exact bypass, as ADR 0056 asks); Balance moves the threshold of one band
//! against the other; Blend and Output work as the compressor's do.

use crate::dsp::{db_to_gain, flush, one_pole, Biquad, Coeffs, Fade};
use crate::pedals::{comp_gain_db, Frame, COMP_RMS_CAL_DB, MAX_CHANNELS};

/// The crossover between the low band and the high band, in hertz (ADR 0056).
pub const MB_CROSSOVER_HZ: f32 = 150.0;
/// The Butterworth Q of each stage of a fourth-order Linkwitz-Riley crossover.
const LR_Q: f32 = std::f32::consts::FRAC_1_SQRT_2;
/// The fixed ratio the bands compress at (ADR 0056): the compressor's default.
pub const MB_RATIO: f32 = 4.0;
/// How far Balance moves each band's threshold at full: the two bands differ by twice this.
pub const MB_BALANCE_DB: f32 = 3.0;
/// The detector's window, one bass period or more, so a held note's ripple goes (ADR 0026).
const MB_RMS_MS: f32 = 20.0;
/// The gain reduction's attack, and the two stages of its release (ADR 0026).
const MB_ATTACK_MS: f32 = 5.0;
const MB_FAST_RELEASE_MS: f32 = 50.0;
const MB_SLOW_BUILD_MS: f32 = 400.0;
const MB_SLOW_RELEASE_MS: f32 = 200.0;

/// The multiband compressor's controls (ADR 0056).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MultibandSettings {
    pub on: bool,
    /// How far over the fixed threshold the bass goes, in dB, 0 to 24. At 0 the pedal is a
    /// bit-exact bypass, as ADR 0056 asks.
    pub amount_db: f32,
    /// Lows against Highs, -1 to 1: at 1 the top's threshold sits `MB_BALANCE_DB` lower than the
    /// lows', so the top is squashed more; at -1 the lows are. 0 is equal.
    pub balance: f32,
    /// 0 is the input with no compression, 1 is fully compressed (a parallel mix).
    pub blend: f32,
    pub output_db: f32,
}

/// One band's detector: the mean square, and the gain reduction's two release stages, in dB.
#[derive(Clone, Copy, Default)]
struct BandDetector {
    ms: f32,
    fast: f32,
    slow: f32,
}

pub struct Multiband {
    pub(crate) fade: Fade,
    /// The LR4 crossover per channel: two lowpass and two highpass sections for each band.
    lo: [[Biquad; 2]; MAX_CHANNELS],
    hi: [[Biquad; 2]; MAX_CHANNELS],
    amount: f32,
    balance: f32,
    blend: f32,
    output: f32,
    ms_coeff: f32,
    attack: f32,
    fast_release: f32,
    slow_attack: f32,
    slow_release: f32,
    det: [BandDetector; 2],
    /// The gain reduction each band applies at the last sample, in dB (0 or below). With Blend
    /// below 1 this is the reduction of the mix, so the meter matches the sound.
    pub(crate) reduction_db: [f32; 2],
}

impl Multiband {
    pub fn new(sample_rate: f32) -> Self {
        let lo = Biquad::new(Coeffs::lowpass(sample_rate, MB_CROSSOVER_HZ, LR_Q));
        let hi = Biquad::new(Coeffs::highpass(sample_rate, MB_CROSSOVER_HZ, LR_Q));
        Self {
            fade: Fade::new(false, sample_rate),
            lo: [[lo; 2]; MAX_CHANNELS],
            hi: [[hi; 2]; MAX_CHANNELS],
            amount: 6.0,
            balance: 0.0,
            blend: 1.0,
            output: 1.0,
            ms_coeff: one_pole(sample_rate, MB_RMS_MS * 0.001),
            attack: one_pole(sample_rate, MB_ATTACK_MS * 0.001),
            fast_release: one_pole(sample_rate, MB_FAST_RELEASE_MS * 0.001),
            slow_attack: one_pole(sample_rate, MB_SLOW_BUILD_MS * 0.001),
            slow_release: one_pole(sample_rate, MB_SLOW_RELEASE_MS * 0.001),
            det: [BandDetector::default(); 2],
            reduction_db: [0.0; 2],
        }
    }

    pub fn set(&mut self, s: &MultibandSettings) {
        // Zero amount is the bit-exact bypass (ADR 0056), so it's off whatever the footswitch says.
        self.fade.set(s.on && s.amount_db > 0.0);
        self.amount = s.amount_db.max(0.0);
        self.balance = s.balance.clamp(-1.0, 1.0);
        self.blend = s.blend.clamp(0.0, 1.0);
        self.output = db_to_gain(s.output_db);
    }

    pub fn process(&mut self, frame: &mut Frame, n: usize) {
        let fade = self.fade.next();
        if fade == 0.0 {
            self.reduction_db = [0.0; 2];
            return;
        }
        let mut low = [0.0f32; MAX_CHANNELS];
        let mut high = [0.0f32; MAX_CHANNELS];
        let (mut sq_low, mut sq_high) = (0.0f32, 0.0f32);
        for c in 0..n {
            let x = frame[c];
            low[c] = self.lo[c].iter_mut().fold(x, |v, f| f.process(v));
            high[c] = self.hi[c].iter_mut().fold(x, |v, f| f.process(v));
            sq_low = sq_low.max(low[c] * low[c]);
            sq_high = sq_high.max(high[c] * high[c]);
        }
        let gains = [self.band_gain(0, sq_low), self.band_gain(1, sq_high)];
        for c in 0..n {
            let wet = low[c] * gains[0] + high[c] * gains[1];
            frame[c] += (wet - frame[c]) * fade;
        }
    }

    /// One band's gain for this frame: its detector follows the loudest channel's square, the
    /// reduction comes from the curve and the release, and Blend and Output set the gain.
    fn band_gain(&mut self, band: usize, sq: f32) -> f32 {
        // Balance moves the threshold: the low band's sits up by the balance's share, the high band's down.
        let offset = if band == 0 { -MB_BALANCE_DB * self.balance } else { MB_BALANCE_DB * self.balance };
        let det = &mut self.det[band];
        det.ms = flush(det.ms + self.ms_coeff * (sq - det.ms));
        let level_db = 10.0 * det.ms.max(1e-12).log10() + COMP_RMS_CAL_DB + self.amount + offset;
        let target = comp_gain_db(level_db, MB_RATIO);
        let inc = if target < det.fast { self.attack } else { self.fast_release };
        det.fast = flush(det.fast + inc * (target - det.fast));
        let inc = if det.fast < det.slow { self.slow_attack } else { self.slow_release };
        det.slow = flush(det.slow + inc * (det.fast - det.slow));
        let gr = det.fast.min(det.slow);
        let wet = db_to_gain(gr);
        let mix = (1.0 - self.blend) + self.blend * wet;
        self.reduction_db[band] = if self.blend >= 1.0 { gr } else { 20.0 * mix.max(1e-6).log10() };
        mix * self.output
    }

    pub fn reset(&mut self) {
        for c in 0..MAX_CHANNELS {
            for b in self.lo[c].iter_mut().chain(self.hi[c].iter_mut()) {
                b.reset();
            }
        }
        self.det = [BandDetector::default(); 2];
        self.reduction_db = [0.0; 2];
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SR: f32 = 48_000.0;

    fn settings(amount_db: f32, balance: f32, blend: f32) -> MultibandSettings {
        MultibandSettings { on: true, amount_db, balance, blend, output_db: 0.0 }
    }

    /// The steady-state gain of the crossover's band sum at `freq`, in dB, measured on a sine
    /// through both bands of one channel with no compression.
    fn sum_gain_db(freq: f32) -> f32 {
        let m = Multiband::new(SR);
        let mut lo = m.lo[0];
        let mut hi = m.hi[0];
        let n = (SR * 0.5) as usize;
        let (mut peak_in, mut peak_out) = (0.0f32, 0.0f32);
        for i in 0..n {
            let x = (std::f32::consts::TAU * freq * i as f32 / SR).sin();
            let l = lo.iter_mut().fold(x, |v, f| f.process(v));
            let h = hi.iter_mut().fold(x, |v, f| f.process(v));
            if i > n / 2 {
                peak_in = peak_in.max(x.abs());
                peak_out = peak_out.max((l + h).abs());
            }
        }
        20.0 * (peak_out / peak_in).log10()
    }

    #[test]
    fn the_crossover_bands_add_back_up_flat() {
        // Low plus high at one LR4 crossover is an allpass: the magnitude is flat from the 25 Hz
        // track bottom to 4 kHz (ADR 0056's two-band layout).
        for f in [25.0, 41.2, 82.4, 150.0, 500.0, 1500.0, 4000.0] {
            let db = sum_gain_db(f);
            assert!(db.abs() < 0.05, "band sum at {f} Hz is {db} dB");
        }
    }

    #[test]
    fn zero_amount_is_a_bit_exact_bypass() {
        let mut m = Multiband::new(SR);
        m.set(&settings(0.0, 0.0, 1.0));
        for i in 0..2_000 {
            let x = (i as f32 * 0.01).sin() * 0.5;
            let mut frame: Frame = [x, -x];
            let before = frame;
            m.process(&mut frame, 2);
            assert_eq!(frame, before);
        }
    }

    #[test]
    fn off_is_a_bit_exact_bypass() {
        let mut m = Multiband::new(SR);
        m.set(&MultibandSettings { on: false, ..settings(6.0, 0.0, 1.0) });
        for i in 0..2_000 {
            let x = (i as f32 * 0.01).sin() * 0.5;
            let mut frame: Frame = [x, x];
            let before = frame;
            m.process(&mut frame, 2);
            assert_eq!(frame, before);
        }
    }

    /// A held E1 with a 3 kHz slap every 500 ms: the slap lands in the high band only.
    fn bass_with_slaps(secs: f32) -> Vec<f32> {
        let n = (secs * SR) as usize;
        (0..n)
            .map(|i| {
                let t = i as f32 / SR;
                let low: f32 = (1..=4).map(|h| (1.0 / h as f32) * (std::f32::consts::TAU * 41.2 * h as f32 * t).sin()).sum::<f32>() * 0.1;
                let high = if t >= 1.0 {
                    let k = ((t - 1.0) / 0.5).floor();
                    let dt = t - (1.0 + k * 0.5);
                    0.5 * (-dt / 0.03).exp() * (std::f32::consts::TAU * 3000.0 * dt).sin()
                } else {
                    0.0
                };
                low + high
            })
            .collect()
    }

    fn reduction_range(balance: f32) -> ([f32; 2], [f32; 2]) {
        let mut m = Multiband::new(SR);
        m.set(&settings(6.0, balance, 1.0));
        let x = bass_with_slaps(5.0);
        let from = (1.5 * SR) as usize;
        let (mut lo_min, mut lo_max) = (f32::MAX, f32::MIN);
        let (mut hi_min, mut hi_max) = (f32::MAX, f32::MIN);
        for (i, &v) in x.iter().enumerate() {
            let mut frame: Frame = [v, v];
            m.process(&mut frame, 2);
            assert!(frame[0].is_finite());
            if i >= from {
                lo_min = lo_min.min(m.reduction_db[0]);
                lo_max = lo_max.max(m.reduction_db[0]);
                hi_min = hi_min.min(m.reduction_db[1]);
                hi_max = hi_max.max(m.reduction_db[1]);
            }
        }
        ([lo_min, lo_max], [hi_min, hi_max])
    }

    #[test]
    fn slaps_breathe_the_top_and_leave_the_lows_steady() {
        let ([lo_min, lo_max], [hi_min, hi_max]) = reduction_range(0.0);
        assert!(lo_max - lo_min < 0.5, "the lows hold steady through a slap: {lo_min}..{lo_max} dB");
        assert!(hi_max - hi_min > 3.0, "the top takes the slap on its own detector: {hi_min}..{hi_max} dB");
    }

    #[test]
    fn balance_moves_the_reduction_between_the_bands() {
        let ([lo_min0, _], [hi_min0, _]) = reduction_range(0.0);
        let ([lo_min_b, _], [hi_min_b, _]) = reduction_range(1.0);
        let ([lo_min_m, _], [hi_min_m, _]) = reduction_range(-1.0);
        // Balance toward the top squashes the top harder and the lows less, and the other way round.
        assert!(hi_min_b < hi_min0 - 1.0, "balance 1 squashes the top harder: {hi_min_b} vs {hi_min0}");
        assert!(lo_min_b > lo_min0 + 0.5, "balance 1 squashes the lows less: {lo_min_b} vs {lo_min0}");
        assert!(lo_min_m < lo_min0 - 0.5, "balance -1 squashes the lows harder: {lo_min_m} vs {lo_min0}");
        assert!(hi_min_m > hi_min0 + 1.0, "balance -1 squashes the top less: {hi_min_m} vs {hi_min0}");
    }

    #[test]
    fn nan_free_at_the_extremes() {
        let mut m = Multiband::new(SR);
        for (amount, balance, blend) in [(24.0, 1.0, 1.0), (24.0, -1.0, 0.0), (0.5, 0.0, 0.5)] {
            m.set(&settings(amount, balance, blend));
            for i in 0..4_000 {
                let x = if i % 7 == 0 { 1.0e6 } else { (i as f32).sin() * 1.0e-9 };
                let mut frame: Frame = [x, -x];
                m.process(&mut frame, 2);
                assert!(frame[0].is_finite() && frame[1].is_finite());
            }
        }
    }
}
