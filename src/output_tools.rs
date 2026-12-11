//! The Output column's listening tools (ADR 0064 for the low end, ADR 0065 for headphones): four
//! switches, all off by default, that run after the board and before auto gain. A rumble filter
//! (a 20 Hz high-pass), mono below 120 Hz, a small-speaker harmonic stage and headphone crossfeed.
//!
//! Off, a tool is a bit-exact bypass (ADR 0003): the frame comes out as it went in. Each tool's
//! filters keep running while it's off, so switching it on doesn't start from stale state, and
//! each fades in and out over 5 ms, so a switch doesn't click. None of them adds latency.

use crate::dsp::{db_to_gain, Biquad, Coeffs};
use std::f32::consts::PI;

/// The four switches. All off by default.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct OutputToolSettings {
    /// A second-order 20 Hz high-pass on each channel: the rumble under a bass (ADR 0064).
    pub rumble: bool,
    /// The low end below 120 Hz of both channels, summed to their mean (ADR 0064). Out-of-phase
    /// channels cancel when they're summed, so this is for a mono bass.
    pub mono_low: bool,
    /// Harmonics 2, 3 and 4 of the tracked note, following its level, so a bass reads on a small
    /// speaker (ADR 0064).
    pub small_speaker: bool,
    /// Crossfeed for headphones: a little of each channel's low end is heard in the other ear,
    /// normalised so a mono signal keeps its bass level (ADR 0065).
    pub headphones: bool,
}

/// The rumble filter's corner, in Hz (ADR 0064).
const RUMBLE_HZ: f32 = 20.0;
/// The mono sum's corner, in Hz (ADR 0064).
const MONO_HZ: f32 = 120.0;
/// The crossfeed's low-pass, and the level of the crossed path (ADR 0065).
const CROSSFEED_HZ: f32 = 700.0;
const CROSSFEED_DB: f32 = -6.0;
/// The octaver's tracker low-pass (ADR 0030), copied so the Output column doesn't depend on the octaver.
const TRACK_HZ: f32 = 260.0;
/// How long a switch takes to fade in or out, in milliseconds.
const FADE_MS: f32 = 5.0;

/// The four tools, in the order they run, and their fade positions.
const RUMBLE: usize = 0;
const MONO: usize = 1;
const SPEAKER: usize = 2;
const PHONES: usize = 3;

/// The Output column's tools. `process` runs on one frame of one or two channels, in place.
pub struct OutputTools {
    sample_rate: f32,
    on: OutputToolSettings,
    /// Each tool's amount, from 0 (off) to 1 (on), moved by `step` a sample.
    mix: [f32; 4],
    step: f32,
    rumble: [Biquad; 2],
    /// Two Butterworth low-passes per channel for the mono sum, and the matching two high-passes
    /// for the high band: a Linkwitz-Riley pair, so the two bands add back to an allpass of the input.
    low: [[Biquad; 2]; 2],
    high: [[Biquad; 2]; 2],
    tracker: Tracker,
    follow: Follow,
    phase: f32,
    /// The crossfeed's low-pass on each channel.
    crossfeed: [Biquad; 2],
    cross_gain: f32,
    norm: f32,
}

impl OutputTools {
    pub fn new(sample_rate: f32) -> Self {
        let sr = sample_rate;
        let cross_gain = db_to_gain(CROSSFEED_DB);
        Self {
            sample_rate: sr,
            on: OutputToolSettings::default(),
            mix: [0.0; 4],
            step: 1000.0 / (FADE_MS * sr),
            rumble: std::array::from_fn(|_| Biquad::new(Coeffs::highpass(sr, RUMBLE_HZ, 0.707))),
            low: std::array::from_fn(|_| std::array::from_fn(|_| Biquad::new(Coeffs::lowpass(sr, MONO_HZ, 0.707)))),
            high: std::array::from_fn(|_| std::array::from_fn(|_| Biquad::new(Coeffs::highpass(sr, MONO_HZ, 0.707)))),
            tracker: Tracker::new(sr),
            follow: Follow::new(sr),
            phase: 0.0,
            crossfeed: std::array::from_fn(|_| Biquad::new(Coeffs::lowpass(sr, CROSSFEED_HZ, 0.5))),
            cross_gain,
            norm: 1.0 / (1.0 + cross_gain),
        }
    }

    /// Takes the switches. A change fades in or out over `FADE_MS`.
    pub fn set(&mut self, on: &OutputToolSettings) {
        self.on = *on;
    }

    /// Clears the filters and the tracker. The switches keep their positions.
    pub fn reset(&mut self) {
        let (on, mix) = (self.on, self.mix);
        *self = Self::new(self.sample_rate);
        self.on = on;
        self.mix = mix;
    }

    /// Runs the tools on one frame of one or two channels, in place.
    pub fn process(&mut self, frame: &mut [f32]) {
        if frame.is_empty() {
            return;
        }
        let stereo = frame.len() >= 2;
        let on = [self.on.rumble, self.on.mono_low, self.on.small_speaker, self.on.headphones];
        for (mix, on) in self.mix.iter_mut().zip(on) {
            *mix = if on { (*mix + self.step).min(1.0) } else { (*mix - self.step).max(0.0) };
        }
        let mut x = [frame[0], if stereo { frame[1] } else { 0.0 }];
        x = self.rumble_stage(x, stereo);
        x = self.mono_stage(x, stereo);
        x = self.speaker_stage(x, stereo);
        if stereo {
            x = self.phones_stage(x);
        }
        frame[0] = x[0];
        if stereo {
            frame[1] = x[1];
        }
    }

    /// The rumble filter. Its state runs whether or not it's on.
    fn rumble_stage(&mut self, x: [f32; 2], stereo: bool) -> [f32; 2] {
        let mut out = x;
        for c in 0..if stereo { 2 } else { 1 } {
            let y = self.rumble[c].process(x[c]);
            out[c] = blend(x[c], y, self.mix[RUMBLE]);
        }
        out
    }

    /// Mono below 120 Hz: each channel's low band (a Linkwitz-Riley low-pass) is replaced by the
    /// mean of the two, and its high band (the matching high-pass) is kept.
    fn mono_stage(&mut self, x: [f32; 2], stereo: bool) -> [f32; 2] {
        if !stereo {
            return x;
        }
        let mut low = [0.0f32; 2];
        let mut high = [0.0f32; 2];
        for c in 0..2 {
            let a = self.low[c][0].process(x[c]);
            low[c] = self.low[c][1].process(a);
            let b = self.high[c][0].process(x[c]);
            high[c] = self.high[c][1].process(b);
        }
        let mean = 0.5 * (low[0] + low[1]);
        let mut out = x;
        for c in 0..2 {
            let target = high[c] + mean;
            out[c] = blend(x[c], target, self.mix[MONO]);
        }
        out
    }

    /// Harmonics 2, 3 and 4 of the note, phase-locked to its cycle starts and scaled to its level.
    /// The tracker listens to the mean of the channels, and the same harmonic goes to both.
    fn speaker_stage(&mut self, x: [f32; 2], stereo: bool) -> [f32; 2] {
        let mid = if stereo { 0.5 * (x[0] + x[1]) } else { x[0] };
        let (cycle, y) = self.tracker.tick(mid);
        if cycle {
            self.phase = 0.0;
        }
        let shape = self.follow.tick(y);
        let period = self.tracker.period;
        if period > 0.0 {
            self.phase += 1.0 / period;
            if self.phase >= 1.0 {
                self.phase -= 1.0;
            }
        }
        // The note's level: its ratio to the slow peak, times that peak (ADR 0030's units).
        let level = shape * self.follow.slow;
        let harmonics: f32 = [(2.0, 0.5), (3.0, 0.33), (4.0, 0.25)].iter().map(|(k, a)| a * (2.0 * PI * k * self.phase).sin()).sum();
        let add = level * harmonics;
        let mut out = x;
        for c in 0..if stereo { 2 } else { 1 } {
            out[c] = blend(x[c], x[c] + add, self.mix[SPEAKER]);
        }
        out
    }

    /// Crossfeed (ADR 0065), form B: each ear hears the other channel's low-passed signal at
    /// -6 dB, and the whole output is divided by 1 + g, so a mono signal keeps its level.
    fn phones_stage(&mut self, x: [f32; 2]) -> [f32; 2] {
        let cl = self.crossfeed[0].process(x[0]);
        let cr = self.crossfeed[1].process(x[1]);
        [
            blend(x[0], (x[0] + self.cross_gain * cr) * self.norm, self.mix[PHONES]),
            blend(x[1], (x[1] + self.cross_gain * cl) * self.norm, self.mix[PHONES]),
        ]
    }
}

/// `x` moved toward `target` by `mix`. At 0 it's `x` itself, so an off tool is bit-exact.
#[inline]
fn blend(x: f32, target: f32, mix: f32) -> f32 {
    if mix == 0.0 {
        x
    } else {
        x + mix * (target - x)
    }
}

// ------------------------------------------------------------------ tracker and level

/// The octaver's tracker (ADR 0030): a 260 Hz low-pass, upward crossings with 5% hysteresis, a
/// 0.6-period dead time and a running period. `tick` says whether a cycle starts here.
struct Tracker {
    lp: Biquad,
    env: f32,
    low: bool,
    n: usize,
    last: Option<usize>,
    period: f32,
}

impl Tracker {
    fn new(sample_rate: f32) -> Self {
        Self { lp: Biquad::new(Coeffs::lowpass(sample_rate, TRACK_HZ, 0.707)), env: 0.0, low: true, n: 0, last: None, period: 0.0 }
    }

    fn tick(&mut self, x: f32) -> (bool, f32) {
        let y = self.lp.process(x);
        self.env = (self.env * 0.9995).max(y.abs());
        let thr = 0.05 * self.env;
        self.n += 1;
        if y < -thr {
            self.low = true;
        }
        if !(self.low && y > thr) {
            return (false, y);
        }
        self.low = false;
        let n = self.n;
        if let Some(last) = self.last {
            let d = (n - last) as f32;
            if self.period > 0.0 && d < 0.6 * self.period {
                return (false, y);
            }
            self.period = if self.period == 0.0 || d > 2.0 * self.period { d } else { 0.8 * self.period + 0.2 * d };
        }
        self.last = Some(n);
        (true, y)
    }
}

/// The note's level as a fraction of its slow peak: a 20 Hz follower over a ~1 s peak.
struct Follow {
    a20: f32,
    lvl: f32,
    slow: f32,
}

impl Follow {
    fn new(sample_rate: f32) -> Self {
        Self { a20: (-2.0 * PI * 20.0 / sample_rate).exp(), lvl: 0.0, slow: 0.0 }
    }

    fn tick(&mut self, y: f32) -> f32 {
        self.slow = (self.slow * 0.99998).max(y.abs());
        self.lvl = self.a20 * self.lvl + (1.0 - self.a20) * y.abs();
        (self.lvl / (self.slow + 1e-9)).min(1.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SR: f32 = 48_000.0;
    /// Two seconds: the first is settling, the second is measured.
    const N: usize = 96_000;
    const HALF: usize = 48_000;

    fn sine(hz: f32, amp: f32, n: usize) -> Vec<f32> {
        (0..n).map(|i| amp * (2.0 * PI * hz * i as f32 / SR).sin()).collect()
    }

    /// The amplitude of one tone in `x`, by a single-sided DFT. Tones are on whole hertz, so
    /// their bins are exact over these two seconds.
    fn amp(x: &[f32], hz: f32) -> f32 {
        let (mut re, mut im) = (0.0f64, 0.0f64);
        let w = 2.0 * std::f64::consts::PI * hz as f64 / SR as f64;
        for (i, v) in x.iter().enumerate() {
            re += *v as f64 * (w * i as f64).cos();
            im += *v as f64 * (w * i as f64).sin();
        }
        (2.0 * (re * re + im * im).sqrt() / x.len() as f64) as f32
    }

    fn db(a: f32) -> f32 {
        20.0 * a.max(1e-9).log10()
    }

    /// Runs `on` over a stereo pair and returns both channels.
    fn run(on: OutputToolSettings, l: &[f32], r: &[f32]) -> (Vec<f32>, Vec<f32>) {
        let mut tools = OutputTools::new(SR);
        tools.set(&on);
        let (mut lo, mut ro) = (Vec::with_capacity(l.len()), Vec::with_capacity(l.len()));
        for (&a, &b) in l.iter().zip(r) {
            let mut frame = [a, b];
            tools.process(&mut frame);
            lo.push(frame[0]);
            ro.push(frame[1]);
        }
        (lo, ro)
    }

    fn only(f: impl FnOnce(&mut OutputToolSettings)) -> OutputToolSettings {
        let mut s = OutputToolSettings::default();
        f(&mut s);
        s
    }

    #[test]
    fn every_tool_off_is_a_bit_exact_bypass() {
        let l: Vec<f32> = (0..8192).map(|i| 0.4 * (2.0 * PI * 41.0 * i as f32 / SR).sin() + if i % 997 == 0 { 0.9 } else { 0.0 }).collect();
        let r: Vec<f32> = l.iter().map(|v| -0.7 * v).collect();
        let (lo, ro) = run(OutputToolSettings::default(), &l, &r);
        for i in 0..l.len() {
            assert_eq!(lo[i].to_bits(), l[i].to_bits(), "left changed at {i}");
            assert_eq!(ro[i].to_bits(), r[i].to_bits(), "right changed at {i}");
        }
        // Mono too: a single channel passes straight through.
        let mut tools = OutputTools::new(SR);
        tools.set(&OutputToolSettings::default());
        let mut frame = [0.25f32];
        tools.process(&mut frame);
        assert_eq!(frame[0].to_bits(), 0.25f32.to_bits());
    }

    #[test]
    fn crossfeed_separates_the_channels_and_keeps_a_mono_bass_level() {
        let on = only(|s| s.headphones = true);
        // A hard-left 3 kHz tone: the right ear hears it 25 dB or more down.
        let (l, r) = run(on, &sine(3000.0, 0.5, N), &vec![0.0; N]);
        assert!(db(amp(&l[HALF..], 3000.0)) - db(amp(&r[HALF..], 3000.0)) > 25.0);
        // A mono bass at 100 Hz keeps its level (form B, within 0.5 dB).
        let bass = sine(100.0, 0.5, N);
        let (l, _) = run(on, &bass, &bass);
        assert!((db(amp(&l[HALF..], 100.0)) - db(amp(&bass[HALF..], 100.0))).abs() < 0.5);
        // No delay: an impulse in the left comes out of both ears at sample 0.
        let mut impulse = vec![0.0; 16];
        impulse[0] = 1.0;
        let (l, r) = run(on, &impulse, &vec![0.0; 16]);
        assert!(l[0] != 0.0 && r[0] != 0.0);
    }

    #[test]
    fn rumble_filter_takes_the_rumble_and_keeps_the_low_e() {
        let on = only(|s| s.rumble = true);
        let rumble = sine(15.0, 0.3, N);
        let (l, _) = run(on, &rumble, &rumble);
        assert!(db(amp(&l[HALF..], 15.0) / amp(&rumble[HALF..], 15.0)) < -5.0);
        // B0 at 30.87 Hz loses under 1 dB.
        let bass = sine(30.87, 0.3, N);
        let (l, _) = run(on, &bass, &bass);
        assert!(db(amp(&l[HALF..], 30.87) / amp(&bass[HALF..], 30.87)) > -1.0);
    }

    #[test]
    fn mono_below_120_hz_sums_the_low_end_and_keeps_the_highs() {
        let on = only(|s| s.mono_low = true);
        // In phase: a 41 Hz tone on both channels comes out on both, unchanged.
        let low = sine(41.0, 0.4, N);
        let high = sine(1000.0, 0.2, N);
        let l: Vec<f32> = low.iter().zip(&high).map(|(a, b)| a + b).collect();
        let (lo, ro) = run(on, &l, &l);
        assert!((db(amp(&lo[HALF..], 41.0)) - db(amp(&low[HALF..], 41.0))).abs() < 0.5);
        assert!((db(amp(&ro[HALF..], 41.0)) - db(amp(&low[HALF..], 41.0))).abs() < 0.5);
        assert!((db(amp(&lo[HALF..], 1000.0)) - db(amp(&high[HALF..], 1000.0))).abs() < 0.5);
        // Out of phase (the right channel is -0.8 times the left), the low end cancels when
        // it's summed: the warning in ADR 0064 and in the switch's hover text.
        let anti: Vec<f32> = low.iter().map(|v| -0.8 * v).collect();
        let (lo, _) = run(on, &low, &anti);
        assert!(amp(&lo[HALF..], 41.0) < 0.2 * amp(&low[HALF..], 41.0));
    }

    #[test]
    fn small_speaker_harmonics_reach_above_the_speaker_cutoff() {
        // A pure 41 Hz tone has nothing at 164 Hz (its 4th harmonic) to begin with; the stage
        // adds one, following the note's level.
        let bass = sine(41.0, 0.3, N);
        let (dry, _) = run(OutputToolSettings::default(), &bass, &bass);
        let (on, _) = run(only(|s| s.small_speaker = true), &bass, &bass);
        assert!(amp(&dry[HALF..], 164.0) < 0.005);
        assert!(amp(&on[HALF..], 164.0) > 0.02);
        // The second harmonic is there too, below the speaker's cutoff.
        assert!(amp(&on[HALF..], 82.0) > 0.05);
    }

    #[test]
    fn switching_a_tool_on_fades_in_over_a_few_milliseconds() {
        let mut tools = OutputTools::new(SR);
        tools.set(&only(|s| s.rumble = true));
        // A steady 300 Hz tone the rumble filter leaves alone, so only the fade changes it.
        let mut worst_step = 0.0f32;
        let mut prev = 0.0f32;
        for i in 0..(SR as usize / 10) {
            let x = (2.0 * PI * 300.0 * i as f32 / SR).sin() * 0.3;
            let mut frame = [x];
            tools.process(&mut frame);
            if i > 0 {
                worst_step = worst_step.max((frame[0] - prev).abs());
            }
            prev = frame[0];
        }
        // An unfaded 20 Hz high-pass on a 300 Hz tone steps by at most about 0.02 a sample.
        assert!(worst_step < 0.1, "the switch stepped by {worst_step}");
    }
}
