//! The bass overdrive (ADR 0072): a stompbox overdrive whose low band is kept dry. A Linkwitz-Riley
//! crossover at 150 Hz sends the lows straight through and the highs through a clipper, then sums
//! them, so a low string keeps its shape however hard the drive is pushed. Zero latency: the
//! clipper uses the first-order antiderivative anti-aliasing of ADR 0025, not oversampling.

use crate::analogue::{ln_cosh, Adaa};
use crate::dsp::{db_to_gain, Biquad, Coeffs, Fade};
use crate::pedals::{drive_antiderivative, drive_curve, drive_gain};
use crate::pedals::MAX_CHANNELS;

/// The bass overdrive's controls (ADR 0072).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BassOverdriveSettings {
    pub on: bool,
    /// How hard the high band is pushed into the clipper, 0 to 1, as the amp drive's gain.
    pub drive: f32,
    /// The top end after the clipper, 0 (dark) to 1 (bright).
    pub tone: f32,
    /// How much of the dry low band is summed under the clipped high band, 0 to 1. At 1 the lows
    /// below `BASS_OD_SPLIT_HZ` pass untouched; at 0 there is no split and the clipper takes the
    /// whole bass, so it's a plain overdrive.
    pub lows: f32,
    pub level_db: f32,
    /// The Thin voice (ADR 0072, option 2): the gain path is high-passed at `BASS_OD_HUMP_HZ`, as an
    /// op-amp's mid hump, so the mids are driven harder and the clipper is symmetric. Off (Full)
    /// is the flat gain path into the amp drive's clipper.
    pub thin: bool,
}

/// The crossover between the dry low band and the clipped high band (Linkwitz-Riley, 4th order).
pub const BASS_OD_SPLIT_HZ: f32 = 150.0;
/// Where the Thin voice's gain path is high-passed.
pub const BASS_OD_HUMP_HZ: f32 = 720.0;
/// The speaker-like low-pass after the clipper, as the amp drive's (ADR 0016).
pub const BASS_OD_CAB_HZ: f32 = 6_000.0;
/// The output level of the pedal at 0 dB, as the amp drive's (`0.7`).
const BASS_OD_LEVEL: f32 = 0.7;

/// The tone's low-pass cutoff: 800 Hz at 0, 6 kHz at 1.
pub fn bass_od_tone_hz(tone: f32) -> f32 {
    800.0 * 7.5f32.powf(tone)
}

pub struct BassOverdrive {
    pub(crate) fade: Fade,
    sr: f32,
    gain: f32,
    level: f32,
    lows: f32,
    thin: bool,
    /// The Thin voice's gain path, high-passed at `BASS_OD_HUMP_HZ`.
    hump: [Biquad; MAX_CHANNELS],
    /// The crossover: two cascaded 2nd-order sections each side makes the 4th-order split.
    lo: [[Biquad; 2]; MAX_CHANNELS],
    hi: [[Biquad; 2]; MAX_CHANNELS],
    /// Removes the clipper's offset (the biased curve's), so the high band comes out centred.
    dc: [Biquad; MAX_CHANNELS],
    cab: [Biquad; MAX_CHANNELS],
    tone: [Biquad; MAX_CHANNELS],
    /// Anti-aliases each voice's clipper without oversampling, so there's no latency (ADR 0025).
    full_adaa: [Adaa; MAX_CHANNELS],
    thin_adaa: [Adaa; MAX_CHANNELS],
}

impl BassOverdrive {
    pub fn new(sr: f32) -> Self {
        let split_lo = Biquad::new(Coeffs::lowpass(sr, BASS_OD_SPLIT_HZ, 0.707));
        let split_hi = Biquad::new(Coeffs::highpass(sr, BASS_OD_SPLIT_HZ, 0.707));
        Self {
            fade: Fade::new(false, sr),
            sr,
            gain: drive_gain(0.5),
            level: BASS_OD_LEVEL,
            lows: 1.0,
            thin: false,
            hump: [Biquad::new(Coeffs::highpass(sr, BASS_OD_HUMP_HZ, 0.707)); MAX_CHANNELS],
            lo: [[split_lo; 2]; MAX_CHANNELS],
            hi: [[split_hi; 2]; MAX_CHANNELS],
            dc: [Biquad::new(Coeffs::highpass(sr, 30.0, 0.707)); MAX_CHANNELS],
            cab: [Biquad::new(Coeffs::lowpass(sr, BASS_OD_CAB_HZ, 0.707)); MAX_CHANNELS],
            tone: [Biquad::new(Coeffs::PASS); MAX_CHANNELS],
            full_adaa: [Adaa::default(); MAX_CHANNELS],
            thin_adaa: [Adaa::default(); MAX_CHANNELS],
        }
    }

    pub fn set(&mut self, s: &BassOverdriveSettings) {
        self.fade.set(s.on);
        self.gain = drive_gain(s.drive);
        self.lows = s.lows;
        self.thin = s.thin;
        self.level = BASS_OD_LEVEL * db_to_gain(s.level_db);
        let tone = Coeffs::lowpass(self.sr, bass_od_tone_hz(s.tone), 0.707);
        for t in &mut self.tone {
            t.set(tone);
        }
    }

    pub fn process(&mut self, frame: &mut [f32], n: usize) {
        let fade = self.fade.next();
        if fade == 0.0 {
            return;
        }
        for (c, x) in frame[..n].iter_mut().enumerate() {
            let input = *x;
            let high_1 = self.hi[c][0].process(input);
            let high = self.hi[c][1].process(high_1);
            let low_1 = self.lo[c][0].process(input);
            let low = self.lo[c][1].process(low_1);
            // Lows at 1 clip only the high band; at 0 the clipper takes the whole bass.
            let clip_in = input + (high - input) * self.lows;
            let clipped = if self.thin {
                let u = clip_in + self.gain * self.hump[c].process(clip_in);
                self.thin_adaa[c].process(u, f32::tanh, ln_cosh)
            } else {
                self.full_adaa[c].process(clip_in * self.gain, drive_curve, drive_antiderivative)
            };
            let shaped = self.tone[c].process(self.cab[c].process(self.dc[c].process(clipped)));
            let out = (shaped + low * self.lows) * self.level;
            *x += (out - input) * fade;
        }
    }

    pub fn reset(&mut self) {
        for b in self.hump.iter_mut().chain(self.lo.iter_mut().flatten()).chain(self.hi.iter_mut().flatten()) {
            b.reset();
        }
        for b in self.dc.iter_mut().chain(&mut self.cab).chain(&mut self.tone) {
            b.reset();
        }
        for a in self.full_adaa.iter_mut().chain(&mut self.thin_adaa) {
            a.reset();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SR: f32 = 48_000.0;
    /// Half a second of warm-up, then a 2 s window, so every measured tone is a whole number of
    /// cycles and the DFT bins are exact.
    const WARM: usize = 24_000;
    const WIN: usize = 96_000;

    fn settings(drive: f32, lows: f32, thin: bool) -> BassOverdriveSettings {
        BassOverdriveSettings { on: true, drive, tone: 1.0, lows, level_db: 0.0, thin }
    }

    fn pedal(s: &BassOverdriveSettings) -> BassOverdrive {
        let mut od = BassOverdrive::new(SR);
        od.set(s);
        od
    }

    /// Runs a sum of sines through the pedal (mono, into the left channel) and returns the output.
    fn render(s: &BassOverdriveSettings, parts: &[(f32, f64)]) -> Vec<f32> {
        let mut od = pedal(s);
        (0..WARM + WIN)
            .map(|i| {
                let x: f32 = parts.iter().map(|&(a, f)| a * ((f * i as f64 / SR as f64).fract() * std::f64::consts::TAU).sin() as f32).sum();
                let mut frame = [x, 0.0];
                od.process(&mut frame, 1);
                frame[0]
            })
            .collect()
    }

    /// The amplitude of one exact frequency in `x`, by a single DFT bin.
    fn bin(x: &[f32], hz: f64) -> f64 {
        let (mut re, mut im) = (0.0f64, 0.0f64);
        for (i, &v) in x.iter().enumerate() {
            let ph = (hz * i as f64 / SR as f64).fract() * std::f64::consts::TAU;
            re += v as f64 * ph.cos();
            im -= v as f64 * ph.sin();
        }
        2.0 * (re * re + im * im).sqrt() / x.len() as f64
    }

    fn db(a: f64) -> f64 {
        20.0 * a.max(1e-12).log10()
    }

    /// The gain at `hz` for an input sine of `amp`, in dB.
    fn gain_db(s: &BassOverdriveSettings, hz: f64, amp: f32) -> f64 {
        db(bin(&render(s, &[(amp, hz)])[WARM..], hz) / amp as f64)
    }

    #[test]
    fn every_setting_stays_finite_and_bounded() {
        for thin in [false, true] {
            for drive in [0.0, 1.0] {
                for lows in [0.0, 1.0] {
                    for tone in [0.0, 1.0] {
                        let s = BassOverdriveSettings { tone, ..settings(drive, lows, thin) };
                        let out = render(&s, &[(1.0, 41.0), (1.0, 2_000.0)]);
                        assert!(out.iter().all(|v| v.is_finite() && v.abs() < 2.0), "thin {thin} drive {drive} lows {lows} tone {tone}");
                    }
                }
            }
        }
    }

    #[test]
    fn off_is_a_bit_exact_bypass() {
        let mut od = BassOverdrive::new(SR);
        od.set(&BassOverdriveSettings { on: false, ..settings(1.0, 0.0, true) });
        for i in 0..10_000 {
            let x = (i as f32 * 0.01).sin() * 0.5;
            let mut frame = [x, -x];
            od.process(&mut frame, 2);
            assert_eq!(frame, [x, -x]);
        }
    }

    #[test]
    fn with_lows_up_a_low_e_stays_at_the_dry_level() {
        // The low band is the dry signal at the output level: 0.7, which is -3.1 dB. Within 1 dB up to
        // drive 0.6. At drive 1 the high band's skirt below the split reaches the clipper (ADR 0072's
        // B1 leak, here +1.2 dB on E1), so that drive is not held to the dry level.
        for drive in [0.2, 0.6] {
            let g = gain_db(&settings(drive, 1.0, false), 41.0, 0.1);
            assert!((g - db(0.7)).abs() < 1.0, "drive {drive}: {g:.2} dB");
        }
    }

    #[test]
    fn with_lows_down_the_clipper_takes_the_low_e() {
        // No split: the low E is clipped and comes out far louder than the dry level.
        let dry = gain_db(&settings(0.6, 1.0, false), 41.0, 0.1);
        let clipped = gain_db(&settings(0.6, 0.0, false), 41.0, 0.1);
        assert!(clipped > dry + 6.0, "clipped {clipped:.1} dB, dry {dry:.1} dB");
    }

    #[test]
    fn the_crossover_sum_has_no_notch_around_its_split() {
        // Low and high bands sum to an allpass: flat in level across the split, however the phase turns.
        let s = settings(0.0, 1.0, false);
        let at = |hz: f64| gain_db(&s, hz, 0.01);
        let reference = at(60.0);
        for hz in [100.0, 150.0, 200.0, 400.0] {
            assert!((at(hz) - reference).abs() < 1.0, "{hz} Hz: {:.2} against {reference:.2} dB", at(hz));
        }
    }

    #[test]
    fn the_voices_sound_different_on_the_mids() {
        let full = render(&settings(0.6, 1.0, false), &[(0.1, 1_000.0)]);
        let thin = render(&settings(0.6, 1.0, true), &[(0.1, 1_000.0)]);
        let apart = full.iter().zip(&thin).map(|(a, b)| (a - b).abs()).fold(0.0f32, f32::max);
        assert!(apart > 1e-3, "{apart}");
    }

    #[test]
    fn tone_darkens_the_top() {
        let top = |tone: f32| {
            let s = BassOverdriveSettings { tone, ..settings(1.0, 1.0, false) };
            bin(&render(&s, &[(0.3, 3_000.0)])[WARM..], 3_000.0)
        };
        assert!(top(0.0) < top(1.0) * 0.5, "dark {:.4} bright {:.4}", top(0.0), top(1.0));
    }

    #[test]
    fn the_clipper_aliases_little() {
        // A 7.3 kHz sine at drive 0.6: the folded 4th harmonic (18.8 kHz) sits well under -60 dBc,
        // the bar the amp drive's clipper meets (ADR 0025, ADR 0072).
        let out = render(&settings(0.6, 1.0, false), &[(0.3, 7_300.0)]);
        let w = &out[WARM..];
        let fundamental = bin(w, 7_300.0);
        assert!(db(bin(w, 18_800.0) / fundamental) < -60.0);
    }

    /// The tables ADR 0072 quotes. Ignored by default: `cargo test --release --lib bass_overdrive -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn print_measurements() {
        println!("\n== 41.0 Hz sine at 0.1, lows 1, drive 0.6: gain dB re input and H2..H5 dB re fundamental ==");
        for (name, s) in [("full", settings(0.6, 1.0, false)), ("thin", settings(0.6, 1.0, true)), ("lows 0", settings(0.6, 0.0, false))] {
            let out = render(&s, &[(0.1, 41.0)]);
            let w = &out[WARM..];
            let f1 = bin(w, 41.0);
            let h: Vec<String> = (2..=5).map(|n| format!("H{n} {:6.1}", db(bin(w, 41.0 * n as f64) / f1))).collect();
            println!("{name:<8} gain {:6.2}  {}", db(f1 / 0.1), h.join("  "));
        }
        println!("\n== 7.3 kHz sine at 0.3, drive 0.6 (dBc re the output at 7.3 kHz) ==");
        for (name, s) in [("full", settings(0.6, 1.0, false)), ("thin", settings(0.6, 1.0, true))] {
            let out = render(&s, &[(0.3, 7_300.0)]);
            let w = &out[WARM..];
            let f = bin(w, 7_300.0);
            println!("{name:<8} 26.1 kHz {:6.1}  18.8 kHz {:6.1}  11.5 kHz {:6.1}", db(bin(w, 26_100.0) / f), db(bin(w, 18_800.0) / f), db(bin(w, 11_500.0) / f));
        }
    }
}
