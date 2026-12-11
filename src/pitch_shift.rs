//! The pitch shifter (ADR 0057): tracker-guided TD-PSOLA, built from the measurements in the ADR.
//!
//! The tracker is `PitchDetector` from `pitch.rs`, the tuner's detector. It reads the past frame
//! every `HOP` samples and sets the period. Pitch marks are placed one period apart, each snapped
//! to the loudest sample within a quarter period of where it was predicted. Each output grain is a
//! two-period Hann window centred on the latest mark at least one period behind its output place,
//! and the grains are spaced by period / ratio, so the pitch moves by the ratio with the timing kept.
//! The output lags the input by one period of the lowest note tracked (`latency`), so every grain
//! is complete before it's needed. Everything is allocated in `new`; `process` allocates nothing.

use crate::dsp::{db_to_gain, Fade};
use crate::pedals::{Frame, MAX_CHANNELS};
use crate::pitch::{PitchDetector, MIN_FREQ};
use std::f32::consts::TAU;

/// The pitch shifter's controls (ADR 0057).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PitchSettings {
    pub on: bool,
    /// The shift in semitones, -12 to +12: +12 is an octave up, +7 a fifth, -2 drop tuning.
    pub semitones: f32,
    /// The shifted bass against the dry bass, 0 to 1.
    pub mix: f32,
    /// The level of the shifted bass, in dB.
    pub level_db: f32,
}

impl Default for PitchSettings {
    fn default() -> Self {
        Self { on: false, semitones: 12.0, mix: 1.0, level_db: 0.0 }
    }
}

/// The highest pitch the shifter follows, in Hz.
const MAX_HZ: f32 = 1_000.0;
/// How often the tracker reads the past frame, in samples.
const HOP: usize = 512;
/// How many pitch marks are kept: enough to reach back a full latency.
const MARKS: usize = 256;
/// The tracker's clarity below which the last period is kept.
const CONFIDENT: f32 = 0.8;
/// The period the shifter starts from, until the tracker has a reading (about 110 Hz).
const START_HZ: f32 = 110.0;

pub struct PitchShifter {
    sample_rate: f32,
    fade: Fade,
    /// The shift as a frequency ratio: 2 for an octave up.
    ratio: f32,
    mix: f32,
    level: f32,
    /// One period of the lowest note tracked, in samples. The output lags by two of them.
    max_period: usize,
    /// The rings' length minus one: they're a power of two, longer than the tracker's frame and
    /// the latency.
    mask: usize,
    /// The input, per channel, kept for the grains and for the dry path's delay.
    input: Vec<Frame>,
    /// The overlap-add output, per channel, and the window sums that normalise it.
    output: Vec<Frame>,
    norm: Vec<f32>,
    /// The input's mono sum, for the tracker and the mark placement.
    mono: Vec<f32>,
    detector: PitchDetector,
    /// The tracker's frame, copied out of `mono`.
    frame: Vec<f32>,
    /// The latest pitch marks, in input samples; a ring of `MARKS`.
    marks: Vec<i64>,
    mark_count: usize,
    /// The period in samples, from the tracker.
    period: f32,
    /// Where the next pitch mark is predicted, in input samples.
    next_mark: f64,
    /// Where the next output grain is centred, in output samples.
    synth: f64,
    /// Input frames written so far.
    written: i64,
}

impl PitchShifter {
    pub fn new(sample_rate: f32) -> Self {
        let max_period = (sample_rate / MIN_FREQ).ceil() as usize;
        let detector = PitchDetector::new(PitchDetector::frame_size_for(sample_rate), sample_rate);
        let size = (detector.size() + 4 * max_period).next_power_of_two();
        let mut shifter = Self {
            sample_rate,
            fade: Fade::new(false, sample_rate),
            ratio: 2.0,
            mix: 1.0,
            level: 1.0,
            max_period,
            mask: size - 1,
            input: vec![[0.0; MAX_CHANNELS]; size],
            output: vec![[0.0; MAX_CHANNELS]; size],
            norm: vec![0.0; size],
            mono: vec![0.0; size],
            frame: vec![0.0; detector.size()],
            detector,
            marks: vec![0; MARKS],
            mark_count: 0,
            period: sample_rate / START_HZ,
            next_mark: 0.0,
            synth: 0.0,
            written: 0,
        };
        shifter.reset();
        shifter
    }

    /// The delay the output takes, in samples: two periods of the lowest note tracked, the time a
    /// two-period grain needs to be complete before it's emitted. It's the same whatever the
    /// pitch, so the host's latency doesn't move as the notes do (ADR 0057).
    pub fn latency(&self) -> usize {
        2 * self.max_period
    }

    pub fn set(&mut self, s: &PitchSettings) {
        self.fade.set(s.on);
        self.ratio = 2f32.powf(s.semitones.clamp(-12.0, 12.0) / 12.0);
        self.mix = s.mix.clamp(0.0, 1.0);
        self.level = db_to_gain(s.level_db);
    }

    /// Whether the shifter is fully off, so the board can skip it (and report no latency).
    pub fn off(&self) -> bool {
        self.fade.off()
    }

    /// Clears the rings, marks and tracker, so the next note starts from silence.
    pub fn reset(&mut self) {
        self.input.fill([0.0; MAX_CHANNELS]);
        self.output.fill([0.0; MAX_CHANNELS]);
        self.norm.fill(0.0);
        self.mono.fill(0.0);
        self.marks.fill(0);
        self.mark_count = 0;
        self.period = self.sample_rate / START_HZ;
        self.next_mark = 0.0;
        self.synth = 0.0;
        self.written = 0;
    }

    /// Runs one frame through the shifter, in place. Off, it passes the input through one
    /// latency late, bit for bit, so the host's latency doesn't move with the footswitch (ADR 0078).
    pub fn process(&mut self, frame: &mut Frame, n: usize) {
        let fade = self.fade.next();
        let channels = n.min(MAX_CHANNELS);
        let mut clean = [0.0f32; MAX_CHANNELS];
        let mut sum = 0.0;
        for c in 0..channels {
            clean[c] = if frame[c].is_finite() { frame[c] } else { 0.0 };
            frame[c] = clean[c];
            sum += clean[c];
        }
        let slot = self.slot(self.written);
        self.input[slot] = clean;
        self.mono[slot] = sum / channels.max(1) as f32;
        self.written += 1;
        if fade == 0.0 {
            // Off: the input, one latency late. The marks and grains wait at the sample being
            // emitted, so when it comes back on they start from the input it has kept.
            let emit = self.written - 1 - self.latency() as i64;
            for c in 0..channels {
                frame[c] = if emit >= 0 { self.input[self.slot(emit)][c] } else { 0.0 };
            }
            if emit >= 0 {
                let e = self.slot(emit);
                self.output[e] = [0.0; MAX_CHANNELS];
                self.norm[e] = 0.0;
            }
            self.mark_count = 0;
            self.next_mark = emit.max(0) as f64;
            self.synth = emit.max(0) as f64;
            return;
        }

        if (self.written as usize) % HOP == 0 {
            self.track();
        }
        self.place_marks();
        self.synthesize(channels);

        // The sample that leaves now is the one that came in one latency ago.
        let emit = self.written - 1 - self.latency() as i64;
        let mut wet = [0.0f32; MAX_CHANNELS];
        let mut dry = [0.0f32; MAX_CHANNELS];
        if emit >= 0 {
            let e = self.slot(emit);
            let norm = self.norm[e];
            for c in 0..channels {
                dry[c] = self.input[e][c];
                wet[c] = if norm > 1e-6 { self.output[e][c] / norm } else { 0.0 };
                self.output[e][c] = 0.0;
            }
            self.norm[e] = 0.0;
        }
        for c in 0..channels {
            let shifted = (1.0 - self.mix) * dry[c] + self.mix * wet[c];
            frame[c] = dry[c] + (self.level * shifted - dry[c]) * fade;
        }
    }

    /// The ring slot for input (or output) sample `index`, which may be negative before the start.
    fn slot(&self, index: i64) -> usize {
        (index.rem_euclid((self.mask + 1) as i64)) as usize
    }

    /// Reads the tracker's frame from the last samples, and sets the period from it.
    fn track(&mut self) {
        let size = self.frame.len() as i64;
        for j in 0..size {
            let slot = self.slot(self.written - size + j);
            self.frame[j as usize] = self.mono[slot];
        }
        if let Some(p) = self.detector.detect(&self.frame) {
            if p.clarity > CONFIDENT && p.freq > 0.0 {
                let period = self.sample_rate / p.freq;
                self.period = period.clamp(self.sample_rate / MAX_HZ, self.max_period as f32);
            }
        }
    }

    /// Places the pitch marks that the input so far has room for. Each is predicted one period
    /// after the last, and moved to the loudest sample within a quarter period of it.
    fn place_marks(&mut self) {
        let quarter = ((self.period * 0.25) as i64).max(1);
        loop {
            let predicted = self.next_mark.round() as i64;
            if predicted + quarter > self.written - 1 {
                break;
            }
            let mut best = predicted;
            let mut loudest = -1.0f32;
            for p in predicted - quarter..=predicted + quarter {
                let v = self.mono[self.slot(p)].abs();
                if v > loudest {
                    loudest = v;
                    best = p;
                }
            }
            self.marks[self.mark_count % MARKS] = best;
            self.mark_count += 1;
            self.next_mark = best as f64 + self.period as f64;
        }
    }

    /// The latest pitch mark at or before `at`, if one is still kept.
    fn latest_mark_before(&self, at: i64) -> Option<i64> {
        let oldest = self.mark_count.saturating_sub(MARKS);
        (oldest..self.mark_count).rev().map(|k| self.marks[k % MARKS]).find(|&m| m <= at)
    }

    /// Adds every output grain whose place has come up to the sample being emitted (or passed).
    fn synthesize(&mut self, channels: usize) {
        let emit = self.written - 1 - self.latency() as i64;
        let half = (self.period.round() as i64).max(1);
        let len = 2 * half as usize;
        loop {
            let centre = self.synth.round() as i64;
            let start = centre - half;
            if start > emit {
                break;
            }
            // The grain is centred on the latest mark at or before its place, so the output
            // stays within a period of the input's timing. Its input is complete: the place is
            // at most a latency less than the input so far, and the grain reaches half a period past it.
            if let Some(a) = self.latest_mark_before(centre) {
                if a + half < self.written {
                    for i in 0..len {
                        let p = start + i as i64;
                        if p < emit {
                            continue;
                        }
                        let win = 0.5 - 0.5 * (TAU * i as f32 / len as f32).cos();
                        let src = self.slot(a - half + i as i64);
                        let dst = self.slot(p);
                        for c in 0..channels {
                            self.output[dst][c] += win * self.input[src][c];
                        }
                        self.norm[dst] += win;
                    }
                }
            }
            self.synth += (self.period / self.ratio) as f64;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pitch::PitchDetector;
    use realfft::RealFftPlanner;
    use std::f32::consts::PI;

    const SR: f32 = 48_000.0;
    const E1: f32 = 41.203;
    const B0: f32 = 30.868;

    /// One bass note: eight harmonics at 1/k^1.2, each decaying faster than the one below.
    fn bass_note(f0: f32, secs: f32) -> Vec<f32> {
        let n = (secs * SR) as usize;
        let mut out = vec![0.0f32; n];
        for k in 1..=8u32 {
            let f = f0 * k as f32;
            if f > 0.45 * SR {
                break;
            }
            let amp = 1.0 / (k as f32).powf(1.2);
            let decay = 0.5 + 0.5 * k as f32;
            for (i, o) in out.iter_mut().enumerate() {
                let t = i as f32 / SR;
                *o += amp * (2.0 * PI * f * t).sin() * (-decay * t).exp();
            }
        }
        let peak = out.iter().fold(0f32, |m, &x| m.max(x.abs()));
        out.iter_mut().for_each(|o| *o *= 0.5 / peak);
        out
    }

    fn settings(semitones: f32) -> PitchSettings {
        PitchSettings { on: true, semitones, mix: 1.0, level_db: 0.0 }
    }

    /// Runs `input` (mono) through a shifter on both channels, and returns the left channel.
    fn run(input: &[f32], s: &PitchSettings) -> Vec<f32> {
        let mut shifter = PitchShifter::new(SR);
        shifter.set(s);
        input
            .iter()
            .map(|&x| {
                let mut frame = [x, x];
                shifter.process(&mut frame, 2);
                frame[0]
            })
            .collect()
    }

    /// The MPM pitch of the output's steady part, in Hz.
    fn pitch_of(y: &[f32], from: usize) -> Option<f32> {
        let size = PitchDetector::frame_size_for(SR);
        let mut det = PitchDetector::new(size, SR);
        det.detect(y.get(from..from + size)?).map(|p| p.freq)
    }

    fn cents(hz: f32, target: f32) -> f32 {
        1200.0 * (hz / target).log2()
    }

    /// Share of energy (percent) outside ±3 bins of the expected partials of `targets`.
    fn residual_pct(y: &[f32], targets: &[f32], from: usize) -> f32 {
        const N: usize = 16384;
        let win: Vec<f32> = (0..N).map(|i| 0.5 - 0.5 * (2.0 * PI * i as f32 / N as f32).cos()).collect();
        let mut input: Vec<f32> = (0..N).map(|i| y.get(from + i).copied().unwrap_or(0.0) * win[i]).collect();
        let mut planner = RealFftPlanner::<f32>::new();
        let fft = planner.plan_fft_forward(N);
        let mut spec = fft.make_output_vec();
        fft.process(&mut input, &mut spec).unwrap();
        let power: Vec<f32> = spec.iter().map(|c| c.norm_sqr()).collect();
        let bin_hz = SR / N as f32;
        let max_t = targets.iter().cloned().fold(0.0, f32::max);
        let top = (9.0 * max_t).min(0.45 * SR);
        let lo = (20.0 / bin_hz) as usize;
        let hi = ((top / bin_hz) as usize).min(power.len() - 1);
        let mut mask = vec![false; power.len()];
        for &t in targets {
            for h in 1..=8 {
                let c = h as f32 * t;
                if c >= 0.45 * SR {
                    break;
                }
                let cb = (c / bin_hz).round() as isize;
                for b in cb - 3..=cb + 3 {
                    if b >= 0 && (b as usize) < mask.len() {
                        mask[b as usize] = true;
                    }
                }
            }
        }
        let (mut total, mut part) = (0.0f32, 0.0f32);
        for k in lo..=hi {
            total += power[k];
            if mask[k] {
                part += power[k];
            }
        }
        100.0 * (1.0 - part / total)
    }

    #[test]
    fn an_octave_up_lands_an_octave_up() {
        let input = bass_note(E1, 2.0);
        let y = run(&input, &settings(12.0));
        let hz = pitch_of(&y, (1.4 * SR) as usize).expect("a reading");
        assert!(cents(hz, 2.0 * E1).abs() < 10.0, "{hz} Hz");
    }

    #[test]
    fn a_fifth_up_and_drop_tuning_land_on_their_pitch() {
        for semitones in [7.0f32, -2.0] {
            let input = bass_note(E1, 2.0);
            let y = run(&input, &settings(semitones));
            let target = E1 * 2f32.powf(semitones / 12.0);
            let hz = pitch_of(&y, (1.4 * SR) as usize).expect("a reading");
            assert!(cents(hz, target).abs() < 10.0, "{semitones}: {hz} Hz, want {target}");
        }
    }

    #[test]
    fn the_low_b_is_followed_too() {
        let input = bass_note(B0, 2.0);
        let y = run(&input, &settings(12.0));
        let hz = pitch_of(&y, (1.4 * SR) as usize).expect("a reading");
        assert!(cents(hz, 2.0 * B0).abs() < 15.0, "{hz} Hz");
    }

    #[test]
    fn the_octave_is_clean_of_the_inharmonic_grit_an_interference_would_add() {
        let input = bass_note(E1, 2.0);
        let y = run(&input, &settings(12.0));
        let residual = residual_pct(&y, &[2.0 * E1], (1.4 * SR) as usize);
        assert!(residual < 10.0, "{residual} %");
    }

    #[test]
    fn unison_keeps_the_pitch_and_the_level() {
        let input = bass_note(E1, 2.0);
        let y = run(&input, &settings(0.0));
        let from = (1.4 * SR) as usize;
        let hz = pitch_of(&y, from).expect("a reading");
        assert!(cents(hz, E1).abs() < 10.0, "{hz} Hz");
        let rms = |v: &[f32]| (v.iter().map(|x| x * x).sum::<f32>() / v.len() as f32).sqrt();
        let ratio = rms(&y[from..from + 4800]) / rms(&input[from..from + 4800]);
        assert!((0.8..1.25).contains(&ratio), "{ratio}");
    }

    #[test]
    fn the_latency_is_two_periods_of_the_lowest_note() {
        let shifter = PitchShifter::new(SR);
        assert_eq!(shifter.latency(), 2 * (SR / 25.0).ceil() as usize);
    }

    #[test]
    fn off_is_a_bit_exact_bypass_one_latency_late() {
        // Off, the input comes out unchanged, delayed by the latency the host is told, so that
        // doesn't move with the footswitch (ADR 0078).
        let mut shifter = PitchShifter::new(SR);
        shifter.set(&PitchSettings { on: false, ..settings(12.0) });
        let late = shifter.latency();
        let x = |i: usize| (i as f32 * 0.02).sin();
        for i in 0..10_000 {
            let mut frame = [x(i), -x(i)];
            shifter.process(&mut frame, 2);
            let want = if i >= late { x(i - late) } else { 0.0 };
            assert_eq!(frame, [want, -want], "sample {i}");
        }
    }

    #[test]
    fn stays_finite_at_the_extremes() {
        for semitones in [-12.0f32, 12.0] {
            let s = PitchSettings { on: true, semitones, mix: 1.0, level_db: 12.0 };
            let mut input = bass_note(E1, 1.0);
            input.iter_mut().enumerate().for_each(|(i, x)| *x = if i % 997 == 0 { f32::NAN } else { *x * 4.0 });
            let y = run(&input, &s);
            assert!(y.iter().all(|v| v.is_finite()));
        }
    }
}
