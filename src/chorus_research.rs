//! Research prototype for a better bass chorus (ADR 0041). Test-only: nothing here is wired into
//! the plugin, and the Chorus pedal in `pedals.rs` is unchanged.
//!
//! The current chorus is a modulated delay (14 ms ± 3 ms at the default depth), high-passed on the
//! wet copy at the Low Filter corner (190 Hz by default) and rolled off at 6.5 kHz (ADR 0017,
//! ADR 0025). This file measures it through the real `Board`, then prototypes the options the
//! ADR weighs, each as a `Variant` with the same measurements:
//!
//! - **BBD sampling:** the delay is a bucket brigade of 512 buckets (a 1024-stage chip clocked on
//!   two phases). Its clock sets the delay, so the sample rate moves with the LFO, and the input
//!   is sampled and held, with an anti-alias filter in front and a reconstruction filter after.
//! - **Compander:** a 2:1 (in dB) compressor before the brigade and the matching expander after,
//!   like the NE570-class pair in a BBD chorus, with the decoder's envelope taken from the
//!   brigade's output.
//! - **Hiss:** an optional noise floor after the brigade.
//! - **Low end:** the Low Filter's corner at 2nd or 4th order, or a mono low band (the wet's lows
//!   summed to mono and added to both channels) instead of none.
//! - **Stereo:** the two channels' centre delays and LFO phases.
//!
//! The targets are design values written from ADR 0041's notes, not fitted to a measured chorus,
//! so the numbers say how each option behaves and what it costs. They do not say how it sounds on
//! a bass: that needs a listen (AGENTS.md, ADR 0004).
//!
//! Run the checks with `cargo test --lib chorus_research`. Run the timing with
//! `cargo test --release --lib chorus_research -- --ignored --nocapture`.

use crate::chain::{Layout, Pedal};
use crate::dsp::{Biquad, Coeffs, DelayLine};
use crate::pedals::{chorus_low_cut_hz, Board, ChorusSettings, Settings};
use std::f32::consts::TAU;

const SR: f32 = 48_000.0;
/// Buckets in the brigade: a 1024-stage chip clocked on two phases, so the delay is 512 samples
/// of the brigade's own clock.
const BUCKETS: usize = 512;
/// The anti-alias filter in front of the brigade, and the reconstruction filter after it, in Hz.
const AA_HZ: f32 = 9_000.0;
const RECON_HZ: f32 = 7_000.0;
/// The compander's reference level: a sine of amplitude 0.14 has an envelope of this power.
const E0: f32 = 0.01;
const ATTACK_S: f32 = 0.002;
const RELEASE_S: f32 = 0.03;

/// One prototype setting. `baseline` replicates the chorus in `pedals.rs` exactly, so the test
/// `replicated_baseline_matches_the_board` can check the prototype against the plugin.
#[derive(Clone, Copy, Debug)]
pub struct Variant {
    pub name: &'static str,
    /// Sample the delayed input through the bucket brigade (`false` is the plugin's delay line).
    pub bbd: bool,
    pub compander: bool,
    /// The brigade's noise floor in dBFS, if any.
    pub hiss_db: Option<f32>,
    /// The Low Filter corner in Hz.
    pub low_cut_hz: f32,
    /// The corner's slope: 4th order (two stages) instead of 2nd.
    pub slope4: bool,
    /// The wet's low band below the corner summed to mono and kept, instead of removed.
    pub mono_low: bool,
    /// Each channel's centre delay in ms.
    pub centre_ms: [f32; 2],
    /// Each channel's LFO phase, in turns.
    pub phase: [f32; 2],
}

/// The plugin's Low Filter corner at its default 0.3 (`chorus_low_cut_hz(0.3)` = 190.4 Hz).
const LOW_CUT: f32 = 190.4;

impl Variant {
    pub const fn baseline() -> Self {
        Self {
            name: "baseline (replicated)",
            bbd: false,
            compander: false,
            hiss_db: None,
            low_cut_hz: LOW_CUT,
            slope4: false,
            mono_low: false,
            centre_ms: [14.0, 14.0],
            phase: [0.0, 0.25],
        }
    }
    pub const fn bbd() -> Self {
        Self { name: "A: BBD sampling", bbd: true, ..Self::baseline() }
    }
    pub const fn bbd_compander() -> Self {
        Self { name: "B: BBD + compander", compander: true, ..Self::bbd() }
    }
    pub const fn bbd_compander_hiss() -> Self {
        Self { name: "C: B + hiss -90 dBFS", hiss_db: Some(-90.0), ..Self::bbd_compander() }
    }
    pub const fn lr4_low_cut() -> Self {
        Self { name: "D: A + 4th-order low cut", slope4: true, ..Self::bbd() }
    }
    pub const fn mono_low() -> Self {
        Self { name: "E: A + mono low band", mono_low: true, slope4: true, ..Self::bbd() }
    }
    pub const fn spread_offset() -> Self {
        Self { name: "F: A + centres 12/16 ms", centre_ms: [12.0, 16.0], ..Self::bbd() }
    }
    pub const fn spread_antiphase() -> Self {
        Self { name: "G: A + LFO antiphase", phase: [0.0, 0.5], ..Self::bbd() }
    }
}

/// The chorus's knobs for a prototype run, as the plugin's chorus has them.
#[derive(Clone, Copy, Debug)]
pub struct Knobs {
    pub rate_hz: f32,
    pub depth: f32,
    pub mix: f32,
    pub low_filter: f32,
}

impl Knobs {
    /// The plugin's defaults: 0.8 Hz, depth 0.5, mix 1 (for measurement), Low Filter 0.3.
    pub const DEFAULT: Knobs = Knobs { rate_hz: 0.8, depth: 0.5, mix: 1.0, low_filter: 0.3 };
}

/// Maximum depth in ms, as the plugin's `CHORUS_MAX_DEPTH_MS`.
const MAX_DEPTH_MS: f32 = 6.0;

/// The prototype engine: one stereo chorus, with the same per-sample structure as the plugin's.
pub struct Proto {
    v: Variant,
    sr: f32,
    rate_hz: f32,
    depth_ms: f32,
    mix: f32,
    phase: f32,
    lines: [DelayLine; 2],
    hp: [[Biquad; 2]; 2],
    lp_mono: [Biquad; 2],
    tone: [Biquad; 2],
    aa: [Biquad; 2],
    recon: [Biquad; 2],
    ring: [Vec<f32>; 2],
    write: [usize; 2],
    acc: [f32; 2],
    enc_env: [f32; 2],
    dec_env: [f32; 2],
    att: f32,
    rel: f32,
    rng: u32,
    hiss_amp: f32,
}

impl Proto {
    pub fn new(v: Variant, sr: f32, k: Knobs) -> Self {
        let len = (0.04 * sr) as usize + 4;
        let hp = Biquad::new(Coeffs::highpass(sr, v.low_cut_hz, 0.707));
        let lp = Biquad::new(Coeffs::lowpass(sr, v.low_cut_hz, 0.707));
        let tone = Biquad::new(Coeffs::lowpass(sr, crate::analogue::BBD_TONE_HZ, 0.707));
        let aa = Biquad::new(Coeffs::lowpass(sr, AA_HZ, 0.707));
        let recon = Biquad::new(Coeffs::lowpass(sr, RECON_HZ, 0.707));
        Self {
            v,
            sr,
            rate_hz: k.rate_hz,
            depth_ms: k.depth * MAX_DEPTH_MS,
            mix: k.mix,
            phase: 0.0,
            lines: [DelayLine::new(len), DelayLine::new(len)],
            hp: [[hp; 2]; 2],
            lp_mono: [lp; 2],
            tone: [tone; 2],
            aa: [aa; 2],
            recon: [recon; 2],
            ring: [vec![0.0; BUCKETS], vec![0.0; BUCKETS]],
            write: [0; 2],
            acc: [0.0; 2],
            enc_env: [0.0; 2],
            dec_env: [0.0; 2],
            att: 1.0 - (-1.0 / (ATTACK_S * sr)).exp(),
            rel: 1.0 - (-1.0 / (RELEASE_S * sr)).exp(),
            rng: 0x1234_5678,
            hiss_amp: v.hiss_db.map_or(0.0, |db| 10f32.powf(db / 20.0) * 3f32.sqrt()),
        }
    }

    /// The compander's follower: quick up, slow down.
    fn follow(&self, env: f32, power: f32) -> f32 {
        let a = if power > env { self.att } else { self.rel };
        env + a * (power - env)
    }

    fn encode(&mut self, c: usize, x: f32) -> f32 {
        self.enc_env[c] = self.follow(self.enc_env[c], x * x);
        // 2:1 in dB on the amplitude: output level is the square root of the input level.
        x * ((self.enc_env[c] + 1e-9) / E0).powf(-0.25)
    }

    /// The expander's gain follows the brigade's output before reconstruction (`sensed`), as in a
    /// companding chip, so the reconstruction filter's roll-off is not expanded back up.
    fn decode(&mut self, c: usize, sensed: f32, y: f32) -> f32 {
        self.dec_env[c] = self.follow(self.dec_env[c], sensed * sensed);
        y * ((self.dec_env[c] + 1e-9) / E0).powf(0.5)
    }

    fn noise(&mut self) -> f32 {
        self.rng = self.rng.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        ((self.rng >> 8) as f32 / (1u32 << 23) as f32 - 1.0) * self.hiss_amp
    }

    /// One channel through the bucket brigade: the clock sets the delay, the input is held in
    /// each bucket, and the output is the bucket at the end, reconstructed.
    fn brigade(&mut self, c: usize, x: f32, delay_ms: f32) -> f32 {
        let xe = if self.v.compander { self.encode(c, x) } else { x };
        let sampled = self.aa[c].process(xe);
        // The clock: BUCKETS samples over the delay, so the sample rate tracks the LFO.
        let clock = BUCKETS as f32 / (delay_ms * 0.001);
        self.acc[c] += clock / self.sr;
        while self.acc[c] >= 1.0 {
            self.acc[c] -= 1.0;
            let w = self.write[c];
            self.ring[c][w] = sampled;
            self.write[c] = (w + 1) % BUCKETS;
        }
        let raw = self.ring[c][self.write[c]];
        let y = self.recon[c].process(raw);
        let y = if self.v.compander { self.decode(c, raw, y) } else { y };
        if self.hiss_amp > 0.0 { y + self.noise() } else { y }
    }

    /// One frame of stereo input, returning the chorus's output (dry plus wet).
    pub fn process(&mut self, x: [f32; 2]) -> [f32; 2] {
        self.phase = (self.phase + self.rate_hz / self.sr).fract();
        let mut wet = [0.0f32; 2];
        for c in 0..2 {
            let lfo = (self.phase + self.v.phase[c]) * TAU;
            let delay_ms = self.v.centre_ms[c] + self.depth_ms * lfo.sin();
            wet[c] = if self.v.bbd {
                self.brigade(c, x[c], delay_ms)
            } else {
                self.lines[c].push(x[c]);
                self.lines[c].read(delay_ms * 0.001 * self.sr)
            };
        }
        let stages = if self.v.slope4 { 2 } else { 1 };
        let mut out_wet = [0.0f32; 2];
        let mid = 0.5 * (wet[0] + wet[1]);
        let mut low = 0.0;
        if self.v.mono_low {
            // The low band below the corner: one stage, or two for a 4th-order slope.
            low = self.lp_mono[0].process(mid);
            if stages == 2 {
                low = self.lp_mono[1].process(low);
            }
        }
        for c in 0..2 {
            let mut h = wet[c];
            for s in 0..stages {
                h = self.hp[c][s].process(h);
            }
            out_wet[c] = h + low;
        }
        if !self.v.bbd {
            for c in 0..2 {
                out_wet[c] = self.tone[c].process(out_wet[c]);
            }
        }
        [x[0] + out_wet[0] * self.mix, x[1] + out_wet[1] * self.mix]
    }
}

/// How a variant or the plugin's chorus is run: through the real `Board`, or the prototype.
#[derive(Clone, Copy, Debug)]
pub enum Engine {
    Board(Knobs),
    Proto(Variant),
}

/// Renders a mono input through an engine and returns the stereo output, as the plugin would.
pub fn render(engine: Engine, x: &[f32]) -> Vec<[f32; 2]> {
    match engine {
        Engine::Board(k) => {
            let mut board = Board::new(SR);
            let mut s = Settings::default();
            s.chorus = ChorusSettings { on: true, rate_hz: k.rate_hz, depth: k.depth, mix: k.mix, low_filter: k.low_filter };
            board.set_block(&s);
            board.set_order(&Layout::from([Pedal::Chorus, Pedal::Comp, Pedal::Oct, Pedal::Drive, Pedal::Filter, Pedal::Delay, Pedal::Eq]));
            let mut frames: Vec<[f32; 2]> = x.iter().map(|&v| [v, v]).collect();
            for chunk in frames.chunks_mut(64) {
                let n = chunk.len();
                board.process_chunk(chunk, n);
            }
            frames
        }
        Engine::Proto(v) => {
            let mut p = Proto::new(v, SR, Knobs::DEFAULT);
            x.iter().map(|&v| p.process([v, v])).collect()
        }
    }
}

/// The output's level relative to the input over each window, in dB: the range across windows
/// shows how much a comb or a modulation moves that frequency.
fn level_db_windows(out: &[[f32; 2]], input: &[f32], skip: usize, window: usize, f: impl Fn(&[f32; 2]) -> f32) -> Vec<f32> {
    let mut db = Vec::new();
    let mut start = skip;
    while start + window <= input.len() {
        let mut o = 0.0f64;
        let mut i = 0.0f64;
        for k in start..start + window {
            let v = f(&out[k]) as f64;
            o += v * v;
            i += (input[k] as f64) * (input[k] as f64);
        }
        db.push(10.0 * (o / i.max(1e-30)).log10() as f32);
        start += window;
    }
    db
}

fn range(v: &[f32]) -> (f32, f32) {
    v.iter().fold((f32::MAX, f32::MIN), |(lo, hi), &x| (lo.min(x), hi.max(x)))
}

fn sine(hz: f32, amp: f32, seconds: f32) -> Vec<f32> {
    (0..(SR * seconds) as usize).map(|i| amp * (TAU * hz * i as f32 / SR).sin()).collect()
}

const SKIP: usize = 48_000; // one second, so the fade and the first LFO sweep are past
const WINDOW: usize = 1_920; // 40 ms
const SECONDS: f32 = 6.0;

/// The wet's level at a frequency, relative to the input, in dB (steady state, mean over the run).
pub fn wet_db(engine: Engine, hz: f32, amp: f32) -> f32 {
    let x = sine(hz, amp, SECONDS);
    let out = render(engine, &x);
    let wet: Vec<f32> = out.iter().zip(&x).map(|(o, &v)| o[0] - v).collect();
    let w = level_db_windows(&wet.iter().map(|&v| [v, v]).collect::<Vec<_>>(), &x, SKIP, WINDOW, |f| f[0]);
    w.iter().sum::<f32>() / w.len() as f32
}

/// The output's level (dry plus wet) relative to the input at a low frequency: the range over
/// the LFO sweep in dB, and the lowest value. A mono low band makes a comb here.
pub fn low_ripple(engine: Engine, hz: f32) -> (f32, f32) {
    let x = sine(hz, 0.2, SECONDS);
    let out = render(engine, &x);
    let w = level_db_windows(&out, &x, SKIP, WINDOW, |f| 0.5 * (f[0] + f[1]));
    let (lo, hi) = range(&w);
    (hi - lo, lo)
}

/// The mono sum's level relative to the input across the LFO sweep, in dB: (range, lowest).
pub fn mono_ripple(engine: Engine, hz: f32) -> (f32, f32) {
    let x = sine(hz, 0.2, SECONDS);
    let out = render(engine, &x);
    let w = level_db_windows(&out, &x, SKIP, WINDOW, |f| 0.5 * (f[0] + f[1]));
    let (lo, hi) = range(&w);
    (hi - lo, lo)
}

/// The side signal (L minus R) relative to the input, in dB, averaged over the run: how wide
/// the chorus makes the sound at that frequency.
pub fn side_db(engine: Engine, hz: f32) -> f32 {
    let x = sine(hz, 0.2, SECONDS);
    let out = render(engine, &x);
    let side: Vec<[f32; 2]> = out.iter().map(|f| [0.5 * (f[0] - f[1]), 0.0]).collect();
    let w = level_db_windows(&side, &x, SKIP, WINDOW, |f| f[0]);
    w.iter().sum::<f32>() / w.len() as f32
}

/// The chorus's output at silence: the noise floor in dBFS (RMS over the run after the first second).
pub fn hiss_dbfs(engine: Engine) -> f32 {
    let x = vec![0.0f32; (SR * SECONDS) as usize];
    let out = render(engine, &x);
    let tail = &out[SKIP..];
    let ms: f64 = tail.iter().map(|f| (f[0] as f64) * (f[0] as f64) + (f[1] as f64) * (f[1] as f64)).sum::<f64>() / (2.0 * tail.len() as f64);
    10.0 * (ms.max(1e-30)).log10() as f32
}

/// The wet's gain at two input levels, in dB: a linear chorus gives 0 dB of difference.
pub fn level_difference_db(engine: Engine) -> f32 {
    let quiet = wet_db(engine, 500.0, 0.05);
    let loud = wet_db(engine, 500.0, 0.3);
    loud - quiet
}

// ------------------------------------------------------------------------- Checks

#[cfg(test)]
mod tests {
    use super::*;

    fn print_row(name: &str, e: Engine) {
        let tone = wet_db(e, 10_000.0, 0.2) - wet_db(e, 500.0, 0.2);
        let mut lows = String::new();
        for hz in [40.0f32, 55.0, 82.0, 110.0] {
            let (r, lo) = low_ripple(e, hz);
            lows += &format!(" {hz:.0}Hz ripple {r:.1} dB (lowest {lo:.1});");
        }
        let mono = mono_ripple(e, 1_000.0);
        let side = side_db(e, 1_000.0);
        let side_low = side_db(e, 60.0);
        let hiss = hiss_dbfs(e);
        let lin = level_difference_db(e);
        eprintln!(
            "{name:<28} tone 10k-500 {tone:6.1} dB |{lows} mono 1k ripple {:.1} dB | side 1k {side:6.1} dB, 60Hz {side_low:6.1} dB | hiss {hiss:7.1} dBFS | level diff {lin:5.2} dB",
            mono.0
        );
    }

    /// Compares the replicated baseline with the plugin's chorus through the `Board`, so every
    /// other number here is measured on the same footing as the plugin.
    #[test]
    fn replicated_baseline_matches_the_board() {
        let x = sine(300.0, 0.2, 2.0);
        let board = render(Engine::Board(Knobs::DEFAULT), &x);
        let proto = render(Engine::Proto(Variant::baseline()), &x);
        let worst = board.iter().zip(&proto).skip(SKIP).map(|(a, b)| (a[0] - b[0]).abs().max((a[1] - b[1]).abs())).fold(0.0f32, f32::max);
        eprintln!("replicated baseline vs Board: worst sample difference {worst:e}");
        assert!(worst < 1e-4, "{worst}");
    }

    /// The measurements of the plugin's chorus and each option, printed together.
    #[test]
    fn chorus_research_measures_the_plugin_and_the_options() {
        print_row("plugin (Board)", Engine::Board(Knobs::DEFAULT));
        for v in [
            Variant::baseline(),
            Variant::bbd(),
            Variant::bbd_compander(),
            Variant::bbd_compander_hiss(),
            Variant::lr4_low_cut(),
            Variant::mono_low(),
            Variant::spread_offset(),
            Variant::spread_antiphase(),
        ] {
            print_row(v.name, Engine::Proto(v));
        }
    }

    /// The Low Filter corner the plugin uses today.
    #[test]
    fn the_default_low_cut_is_about_190_hz() {
        let hz = chorus_low_cut_hz(0.3);
        eprintln!("default low cut {hz:.1} Hz");
        assert!((hz - 190.0).abs() < 1.0);
    }

    /// The bucket brigade's clock sets the delay: the delay is the brigade's bucket count over
    /// its sample rate, so 14 ms centre is a brigade clock of about 36.6 kHz.
    #[test]
    fn the_brigade_clock_sets_the_delay() {
        let clock = BUCKETS as f32 / 0.014;
        eprintln!("brigade clock for 14 ms: {:.1} kHz (sample rate {:.1} kHz, Nyquist {:.1} kHz)", clock / 1000.0, clock / 2000.0, clock / 4000.0);
        assert!((clock - 36_571.0).abs() < 100.0);
    }

    /// Timing: CPU per second of stereo audio for the plugin and each prototype, one chorus.
    /// Run with `cargo test --release --lib chorus_research -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn cpu_of_each_chorus() {
        let x = sine(55.0, 0.2, 20.0);
        let run = |name: &str, f: &dyn Fn() -> Vec<[f32; 2]>| {
            let start = std::time::Instant::now();
            let out = f();
            let ms = 1000.0 * start.elapsed().as_secs_f64() / 20.0;
            eprintln!("{name}: {ms:.2} ms of CPU per second of stereo audio ({:.2}% of one core)", ms / 10.0);
            std::hint::black_box(out);
        };
        run("plugin (Board, chorus alone)", &|| render(Engine::Board(Knobs::DEFAULT), &x));
        for v in [Variant::baseline(), Variant::bbd(), Variant::bbd_compander(), Variant::bbd_compander_hiss()] {
            run(v.name, &|| render(Engine::Proto(v), &x));
        }
    }
}
