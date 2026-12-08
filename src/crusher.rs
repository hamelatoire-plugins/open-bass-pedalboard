//! The whole effect: drive, anti-alias filter, sample and hold, quantizer with dither,
//! smoothing filter, DC blocker, dry/wet mix and output gain, for one or two channels.
//!
//! Every switch fades over `FADE_SECONDS` instead of cutting, and a change of whole bit depth
//! crossfades between the old and the new quantizer, so nothing clicks. The knobs arrive
//! already smoothed by the plugin.

use crate::filter::{DcBlocker, LowPass, LowPassCoefficients};
use crate::quantize::{quantize, step, Noise, QuantizeMode};
use nice_plug::prelude::Enum;

/// How long the switches and the bit-depth crossfade take.
pub const FADE_SECONDS: f64 = 0.01;

/// The anti-alias and smoothing filters' cutoff, as a fraction of the reduced sample rate.
/// Just under its Nyquist frequency, half the reduced rate.
pub const CUTOFF_RATIO: f64 = 0.45;

/// The largest step the bit depth can take in fractional mode and still glide rather than
/// crossfade. The smoother moves it far less than this per sample.
const GLIDE_LIMIT: f64 = 0.05;

/// How the reduced sample rate is set.
#[derive(Enum, Debug, Clone, Copy, PartialEq, Eq)]
pub enum RateMode {
    /// Hold each sample for a number of host samples.
    #[name = "Factor"]
    Factor,
    /// Hold samples at a target rate in hertz, whatever the host's rate.
    #[name = "Hz"]
    Hertz,
}

/// The dither added before the quantizer. There is no noise shaping: the noise stays white.
#[derive(Enum, Debug, Clone, Copy, PartialEq, Eq)]
pub enum Dither {
    #[name = "Off"]
    Off,
    /// Triangular, one step peak to peak each way.
    #[name = "TPDF"]
    Tpdf,
}

/// The effect's settings, with the knobs already smoothed.
#[derive(Debug, Clone, Copy)]
pub struct Settings {
    /// The gain before the crusher, as a factor.
    pub drive: f32,
    /// The bit depth, from 1 to 24. Rounded to a whole number unless `fractional`.
    pub bits: f32,
    pub fractional: bool,
    pub mode: QuantizeMode,
    /// TPDF dither of one step, added before the quantizer.
    pub dither: bool,
    /// How many host samples each held sample lasts, at least 1.
    pub period: f64,
    /// From 0 to 1: how much each hold's length varies at random, up to ±50 %.
    pub jitter: f32,
    pub pre_filter: bool,
    pub post_filter: bool,
    pub dc_blocker: bool,
    /// From 0 (dry) to 1 (wet).
    pub mix: f32,
    /// The gain after the mix, as a factor.
    pub output: f32,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            drive: 1.0,
            bits: 8.0,
            fractional: false,
            mode: QuantizeMode::MidTread,
            dither: false,
            period: 1.0,
            jitter: 0.0,
            pre_filter: false,
            post_filter: false,
            dc_blocker: false,
            mix: 1.0,
            output: 1.0,
        }
    }
}

impl Settings {
    /// The bit depth the quantizer aims for.
    fn target_bits(&self) -> f64 {
        let bits = self.bits as f64;
        if self.fractional {
            bits
        } else {
            bits.round()
        }
    }
}

/// The hold period for a target rate at the host's rate. Never below one sample, since a
/// hold can't be shorter than the host's own samples.
pub fn period_for_hz(target_hz: f64, sample_rate: f64) -> f64 {
    (sample_rate / target_hz).max(1.0)
}

/// A linear fade between 0 and 1, for a switch.
#[derive(Debug, Clone, Copy)]
struct Fade {
    value: f64,
    step: f64,
}

impl Fade {
    fn new(on: bool, step: f64) -> Self {
        Self {
            value: if on { 1.0 } else { 0.0 },
            step,
        }
    }

    fn next(&mut self, on: bool) -> f64 {
        let target = if on { 1.0 } else { 0.0 };
        self.value = if self.value < target {
            (self.value + self.step).min(target)
        } else {
            (self.value - self.step).max(target)
        };
        self.value
    }

    fn settle(&mut self, on: bool) {
        self.value = if on { 1.0 } else { 0.0 };
    }
}

fn lerp(a: f64, b: f64, t: f64) -> f64 {
    if t <= 0.0 {
        a
    } else if t >= 1.0 {
        b
    } else {
        a + (b - a) * t
    }
}

/// What one channel keeps between samples.
#[derive(Debug, Clone)]
struct Channel {
    pre: LowPass,
    post: LowPass,
    dc: DcBlocker,
    /// The sample being held, before the quantizer.
    held: f64,
    /// The dither drawn for it, in steps.
    dither: f64,
    noise: Noise,
}

impl Channel {
    fn new(seed: u32) -> Self {
        Self {
            pre: LowPass::default(),
            post: LowPass::default(),
            dc: DcBlocker::default(),
            held: 0.0,
            dither: 0.0,
            noise: Noise::new(seed),
        }
    }

    fn reset(&mut self) {
        self.pre.reset();
        self.post.reset();
        self.dc.reset();
        self.held = 0.0;
        self.dither = 0.0;
    }
}

/// What the display shows for one sample: the signal going into the crusher (after the drive)
/// and what comes out of it before the mix, averaged over the channels.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Tap {
    pub input: f32,
    pub crushed: f32,
}

pub struct Crusher {
    sample_rate: f64,
    channels: [Channel; 2],
    /// Host samples left until the next sample is taken.
    countdown: f64,
    clock_noise: Noise,
    /// The quantizer crossfades from `from_bits` to `to_bits` as `bits_fade` goes to 1.
    from_bits: f64,
    to_bits: f64,
    bits_fade: f64,
    fade_step: f64,
    pre: Fade,
    post: Fade,
    dc: Fade,
    filter_period: f64,
    filter: LowPassCoefficients,
    dc_pole: f64,
}

impl Crusher {
    pub fn new(sample_rate: f32, settings: &Settings) -> Self {
        let sample_rate = sample_rate as f64;
        let fade_step = 1.0 / (FADE_SECONDS * sample_rate).max(1.0);
        let bits = settings.target_bits();
        let period = settings.period.max(1.0);
        Self {
            sample_rate,
            channels: [Channel::new(0x9E37_79B9), Channel::new(0x85EB_CA6B)],
            countdown: 0.0,
            clock_noise: Noise::new(0xC2B2_AE35),
            from_bits: bits,
            to_bits: bits,
            bits_fade: 1.0,
            fade_step,
            pre: Fade::new(settings.pre_filter, fade_step),
            post: Fade::new(settings.post_filter, fade_step),
            dc: Fade::new(settings.dc_blocker, fade_step),
            filter_period: period,
            filter: LowPassCoefficients::new(CUTOFF_RATIO * sample_rate / period, sample_rate),
            dc_pole: DcBlocker::pole(sample_rate),
        }
    }

    pub fn sample_rate(&self) -> f32 {
        self.sample_rate as f32
    }

    /// Clears the filters and the held sample, and jumps to `settings` without fading.
    pub fn reset(&mut self, settings: &Settings) {
        for channel in &mut self.channels {
            channel.reset();
        }
        self.countdown = 0.0;
        let bits = settings.target_bits();
        (self.from_bits, self.to_bits, self.bits_fade) = (bits, bits, 1.0);
        self.pre.settle(settings.pre_filter);
        self.post.settle(settings.post_filter);
        self.dc.settle(settings.dc_blocker);
    }

    /// Follows a change of bit depth: a glide for the small steps of the fractional mode, a
    /// crossfade for anything else.
    fn follow_bits(&mut self, settings: &Settings) {
        let target = settings.target_bits();
        if target != self.to_bits {
            let glide = settings.fractional && (target - self.to_bits).abs() <= GLIDE_LIMIT;
            if glide && self.bits_fade >= 1.0 {
                self.from_bits = target;
                self.to_bits = target;
            } else if glide {
                self.to_bits = target;
            } else {
                // Start over from whichever quantizer is louder in the mix now.
                if self.bits_fade >= 0.5 {
                    self.from_bits = self.to_bits;
                }
                self.to_bits = target;
                self.bits_fade = 0.0;
            }
        }
        if self.bits_fade < 1.0 {
            self.bits_fade = (self.bits_fade + self.fade_step).min(1.0);
            if self.bits_fade >= 1.0 {
                self.from_bits = self.to_bits;
            }
        }
    }

    /// Whether this sample takes a new value, and the length of the next hold.
    fn clock(&mut self, settings: &Settings) -> bool {
        self.countdown -= 1.0;
        if self.countdown > 0.0 {
            return false;
        }
        let period = settings.period.max(1.0);
        let jitter = settings.jitter.clamp(0.0, 1.0) as f64;
        let next = if jitter > 0.0 {
            (period * (1.0 + jitter * self.clock_noise.uniform())).max(1.0)
        } else {
            period
        };
        self.countdown += next;
        // A sudden drop of the period can't leave a backlog of samples to take.
        if self.countdown <= 0.0 {
            self.countdown = next;
        }
        true
    }

    /// Processes one frame of up to two channels in place, and returns what the display shows.
    pub fn process(&mut self, settings: &Settings, frame: &mut [f32]) -> Tap {
        self.follow_bits(settings);
        let take = self.clock(settings);
        let period = settings.period.max(1.0);
        if period != self.filter_period {
            self.filter_period = period;
            self.filter = LowPassCoefficients::new(
                CUTOFF_RATIO * self.sample_rate / period,
                self.sample_rate,
            );
        }
        let pre = self.pre.next(settings.pre_filter);
        let post = self.post.next(settings.post_filter);
        let dc = self.dc.next(settings.dc_blocker);
        let (from, to, fade) = (self.from_bits, self.to_bits, self.bits_fade);
        let (q_from, q_to) = (step(from), step(to));
        let drive = settings.drive as f64;
        let mix = settings.mix.clamp(0.0, 1.0);
        let output = settings.output;

        let count = frame.len().min(2);
        let mut tap = Tap::default();
        for (sample, channel) in frame.iter_mut().zip(self.channels.iter_mut()) {
            let dry = *sample;
            let driven = dry as f64 * drive;
            let filtered = channel.pre.process(&self.filter, driven);
            if take {
                channel.held = lerp(driven, filtered, pre);
                channel.dither = if settings.dither {
                    channel.noise.triangular()
                } else {
                    0.0
                };
            }
            let crush = |bits: f64, q: f64| {
                quantize(channel.held + channel.dither * q, bits, settings.mode)
            };
            let crushed = if fade >= 1.0 {
                crush(to, q_to)
            } else {
                lerp(crush(from, q_from), crush(to, q_to), fade)
            };
            let smoothed = lerp(crushed, channel.post.process(&self.filter, crushed), post);
            let wet = lerp(smoothed, channel.dc.process(self.dc_pole, smoothed), dc) as f32;

            tap.input += driven as f32;
            tap.crushed += wet;
            // At no mix the dry signal goes through untouched, bit for bit.
            *sample = if mix <= 0.0 {
                dry * output
            } else if mix >= 1.0 {
                wet * output
            } else {
                (dry * (1.0 - mix) + wet * mix) * output
            };
        }
        if count > 0 {
            tap.input /= count as f32;
            tap.crushed /= count as f32;
        }
        tap
    }
}

/// The highest absolute sample of each channel since the last `take`.
#[derive(Debug, Clone, Copy, Default)]
pub struct PeakMeter {
    peaks: [f32; 2],
}

impl PeakMeter {
    pub fn push(&mut self, frame: &[f32]) {
        for (peak, sample) in self.peaks.iter_mut().zip(frame) {
            *peak = peak.max(sample.abs());
        }
    }

    pub fn take(&mut self) -> [f32; 2] {
        std::mem::take(&mut self.peaks)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeSet;

    fn crusher(sample_rate: f32, settings: &Settings) -> Crusher {
        Crusher::new(sample_rate, settings)
    }

    /// Runs a mono signal through and returns the output.
    fn run(c: &mut Crusher, settings: &Settings, input: impl IntoIterator<Item = f32>) -> Vec<f32> {
        input
            .into_iter()
            .map(|x| {
                let mut frame = [x];
                c.process(settings, &mut frame);
                frame[0]
            })
            .collect()
    }

    /// The lengths of the runs of equal samples, without the first and last, which may be cut.
    fn runs(output: &[f32]) -> Vec<usize> {
        let mut runs = Vec::new();
        let mut length = 1;
        for pair in output.windows(2) {
            if pair[1] == pair[0] {
                length += 1;
            } else {
                runs.push(length);
                length = 1;
            }
        }
        runs.remove(0);
        runs
    }

    #[test]
    fn whole_bit_depths_give_exactly_two_to_the_n_levels() {
        for mode in [QuantizeMode::MidTread, QuantizeMode::MidRise] {
            for n in 1..=10 {
                let settings = Settings {
                    bits: n as f32,
                    mode,
                    ..Settings::default()
                };
                let mut c = crusher(48_000.0, &settings);
                let sweep = (0..=100_000).map(|i| -1.5 + 3.0 * i as f32 / 100_000.0);
                let levels: BTreeSet<u32> = run(&mut c, &settings, sweep)
                    .into_iter()
                    .map(f32::to_bits)
                    .collect();
                assert_eq!(levels.len(), 1 << n, "{n} bits, {mode:?}");
            }
        }
    }

    #[test]
    fn fractional_mode_is_off_rounds_the_bit_depth() {
        let settings = Settings {
            bits: 3.4,
            ..Settings::default()
        };
        let mut c = crusher(48_000.0, &settings);
        let sweep = (0..=50_000).map(|i| -1.0 + 2.0 * i as f32 / 50_000.0);
        let levels: BTreeSet<u32> = run(&mut c, &settings, sweep)
            .into_iter()
            .map(f32::to_bits)
            .collect();
        assert_eq!(levels.len(), 8);
    }

    /// A rising ramp, so every input sample is different and each hold shows as a run.
    fn ramp(n: usize) -> impl Iterator<Item = f32> {
        (0..n).map(move |i| -0.9 + 1.8 * i as f32 / n as f32)
    }

    #[test]
    fn hold_lasts_the_factor() {
        for factor in [1.0, 2.0, 4.0, 7.0, 32.0] {
            let settings = Settings {
                bits: 24.0,
                period: factor,
                ..Settings::default()
            };
            let mut c = crusher(48_000.0, &settings);
            let out = run(&mut c, &settings, ramp(20_000));
            let runs = runs(&out);
            assert!(
                runs.iter().all(|&r| r == factor as usize),
                "factor {factor}: {runs:?}"
            );
        }
    }

    #[test]
    fn hold_follows_a_target_rate_at_any_host_rate() {
        for host in [44_100.0, 48_000.0, 88_200.0, 96_000.0, 192_000.0] {
            for target in [8_000.0, 11_025.0, 3_000.0] {
                let period = period_for_hz(target, host);
                let settings = Settings {
                    bits: 24.0,
                    period,
                    ..Settings::default()
                };
                let mut c = crusher(host as f32, &settings);
                let n = host as usize; // one second
                let out = run(&mut c, &settings, ramp(n));
                let runs = runs(&out);
                let (lo, hi) = (period.floor() as usize, period.ceil() as usize);
                assert!(
                    runs.iter().all(|&r| r == lo || r == hi),
                    "{target} Hz at {host} Hz: period {period}, runs {:?}",
                    &runs[..10]
                );
                // One second holds `target` samples.
                let taken = runs.len() as f64 + 2.0;
                assert!(
                    (taken - target).abs() <= 2.0,
                    "{target} at {host}: took {taken}"
                );
                if period.fract() == 0.0 {
                    assert!(runs.iter().all(|&r| r == lo));
                }
            }
        }
    }

    #[test]
    fn jitter_varies_the_hold_around_the_same_rate() {
        let settings = Settings {
            bits: 24.0,
            period: 10.0,
            jitter: 1.0,
            ..Settings::default()
        };
        let mut c = crusher(48_000.0, &settings);
        let runs = runs(&run(&mut c, &settings, ramp(48_000)));
        let mean = runs.iter().sum::<usize>() as f64 / runs.len() as f64;
        assert!((mean - 10.0).abs() < 0.3, "mean {mean}");
        assert!(runs.iter().all(|&r| (4..=16).contains(&r)));
        assert!(runs.iter().collect::<BTreeSet<_>>().len() > 5);
    }

    #[test]
    fn no_mix_is_bit_exact_dry() {
        let settings = Settings {
            bits: 2.0,
            period: 9.0,
            jitter: 0.5,
            dither: true,
            drive: 4.0,
            pre_filter: true,
            post_filter: true,
            dc_blocker: true,
            mix: 0.0,
            ..Settings::default()
        };
        let mut c = crusher(48_000.0, &settings);
        let mut noise = Noise::new(7);
        let mut input: Vec<f32> = (0..20_000)
            .map(|_| noise.triangular() as f32 * 0.7)
            .collect();
        input.extend([0.0, -0.0, 1.0, -1.0, 1e-30, f32::MIN_POSITIVE]);
        for pair in input.chunks(2) {
            let mut frame = [pair[0], pair[1]];
            c.process(&settings, &mut frame);
            assert_eq!(frame[0].to_bits(), pair[0].to_bits());
            assert_eq!(frame[1].to_bits(), pair[1].to_bits());
        }
    }

    #[test]
    fn dither_is_zero_mean() {
        // A constant between two levels: undithered it always lands on the same level, dithered
        // the output averages back to the input.
        let bits = 4.0_f32;
        let q = step(bits as f64) as f32;
        let level = 0.25_f32;
        let input = level + 0.3 * q;
        for mode in [QuantizeMode::MidTread, QuantizeMode::MidRise] {
            let offset = if mode == QuantizeMode::MidRise {
                0.5 * q
            } else {
                0.0
            };
            let x = input + offset;
            let plain = Settings {
                bits,
                mode,
                ..Settings::default()
            };
            let mut c = crusher(48_000.0, &plain);
            let out = run(&mut c, &plain, std::iter::repeat_n(x, 1000));
            assert!(out.iter().all(|&y| y == out[0]));

            let dithered = Settings {
                dither: true,
                ..plain
            };
            let mut c = crusher(48_000.0, &dithered);
            let n = 400_000;
            let out = run(&mut c, &dithered, std::iter::repeat_n(x, n));
            let mean = out.iter().map(|&y| y as f64).sum::<f64>() / n as f64;
            let error = (mean - x as f64) / q as f64;
            assert!(error.abs() < 0.01, "{mode:?}: mean off by {error} steps");
            // The error noise itself averages to zero on silence too.
            let silence = Settings {
                dither: true,
                mode,
                ..Settings::default()
            };
            let mut c = crusher(48_000.0, &silence);
            let out = run(&mut c, &silence, std::iter::repeat_n(offset, n));
            let mean = out.iter().map(|&y| (y - offset) as f64).sum::<f64>() / n as f64;
            assert!(
                (mean / q as f64).abs() < 0.01,
                "{mode:?}: silence mean {mean}"
            );
        }
    }

    /// The largest jump between neighbouring samples.
    fn largest_jump(out: &[f32]) -> f32 {
        out.windows(2)
            .map(|w| (w[1] - w[0]).abs())
            .fold(0.0, f32::max)
    }

    #[test]
    fn bit_depth_change_crossfades_instead_of_jumping() {
        // A slow, quiet sine at 1 bit only toggles between -1 and 0. Jumping to 16 bits at once
        // would be a step of up to a whole level; the crossfade spreads it out.
        let sine = |i: usize| (i as f32 * 0.001).sin() * 0.3;
        let low = Settings {
            bits: 2.0,
            ..Settings::default()
        };
        let high = Settings {
            bits: 16.0,
            ..Settings::default()
        };
        let mut c = crusher(48_000.0, &low);
        run(&mut c, &low, (0..100).map(sine));
        let fading = run(&mut c, &high, (100..2000).map(sine));
        // Without the fade the first sample would jump by about 0.2 (from the level 0.5 or 0
        // to the sine). Over 480 samples each step is tiny.
        assert!(
            largest_jump(&fading) < 0.01,
            "jump {}",
            largest_jump(&fading)
        );
        // And it settles on the 16-bit signal.
        let last = *fading.last().unwrap();
        assert!((last - sine(1999)).abs() < 1e-4);
    }

    #[test]
    fn switches_fade() {
        let sine = |i: usize| (i as f32 * 0.05).sin() * 0.8;
        let off = Settings {
            bits: 24.0,
            period: 8.0,
            ..Settings::default()
        };
        let on = Settings {
            post_filter: true,
            pre_filter: true,
            dc_blocker: true,
            ..off
        };
        let mut c = crusher(48_000.0, &off);
        let before = run(&mut c, &off, (0..2000).map(sine));
        let after = run(&mut c, &on, (2000..4000).map(sine));
        // The held steps are up to 8 * 0.05 * 0.8 = 0.32 apart, so compare with that.
        let steady = largest_jump(&before);
        let mut joined = before[before.len() - 10..].to_vec();
        joined.extend_from_slice(&after[..600]);
        assert!(largest_jump(&joined) <= steady + 1e-3);
    }

    #[test]
    fn filters_tame_aliasing() {
        // A 15 kHz tone held at 8 kHz aliases to 1 kHz. The anti-alias filter removes it.
        let host = 48_000.0_f32;
        let period = period_for_hz(8_000.0, host as f64);
        let tone = |i: usize| (2.0 * std::f32::consts::PI * 15_000.0 * i as f32 / host).sin() * 0.5;
        let rms = |s: &[f32]| (s.iter().map(|x| x * x).sum::<f32>() / s.len() as f32).sqrt();
        let raw = Settings {
            bits: 24.0,
            period,
            ..Settings::default()
        };
        let mut c = crusher(host, &raw);
        let aliased = rms(&run(&mut c, &raw, (0..48_000).map(tone))[24_000..]);
        let filtered = Settings {
            pre_filter: true,
            ..raw
        };
        let mut c = crusher(host, &filtered);
        let clean = rms(&run(&mut c, &filtered, (0..48_000).map(tone))[24_000..]);
        assert!(aliased > 0.2, "aliased {aliased}");
        assert!(clean < aliased * 0.01, "clean {clean}");
    }

    #[test]
    fn mix_and_gains() {
        let settings = Settings {
            bits: 24.0,
            drive: 2.0,
            mix: 1.0,
            output: 0.5,
            ..Settings::default()
        };
        let mut c = crusher(48_000.0, &settings);
        let out = run(&mut c, &settings, [0.25_f32, -0.25]);
        assert!((out[0] - 0.25).abs() < 1e-6 && (out[1] + 0.25).abs() < 1e-6);
        let half = Settings {
            bits: 1.0,
            mix: 0.5,
            ..Settings::default()
        };
        let mut c = crusher(48_000.0, &half);
        // 0.3 at 1 bit (mid tread) is 0, so half of it is 0.15.
        let out = run(&mut c, &half, [0.3_f32]);
        assert!((out[0] - 0.15).abs() < 1e-6);
    }

    #[test]
    fn meter_keeps_peaks() {
        let mut meter = PeakMeter::default();
        meter.push(&[0.2, -0.7]);
        meter.push(&[-0.5, 0.1]);
        assert_eq!(meter.take(), [0.5, 0.7]);
        assert_eq!(meter.take(), [0.0, 0.0]);
    }
}
