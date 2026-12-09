//! Flip-top amp prototype for ADR 0074: test-only, nothing here ships.
//!
//! The circuit is described generically: a single-ended tube preamp stage with a little
//! bias (so it adds even harmonics), a passive-style two-control tone stack after it, a power
//! stage whose supply sags under load, and an output transformer's band limits. Every stage is
//! causal and has no look-ahead, so the prototype's latency is zero.
//!
//! Run the measurements with:
//! `cargo test --lib fliptop_research -- --ignored --nocapture`

use crate::dsp::{db_to_gain, Biquad, Coeffs};

const SR: f32 = 48_000.0;
/// Half a second of warm-up, so the envelope and filters settle before the 2 s window.
const WARM: usize = 24_000;
/// A 2 s window: every whole-Hz frequency is a whole number of cycles, so the DFT bins are exact.
const WIN: usize = 96_000;

/// Preamp gain at Drive 1, in dB.
const PREAMP_MAX_DB: f32 = 36.0;
/// The preamp's bias: a small offset in the clipper, so the curve is asymmetric.
const PREAMP_BIAS: f32 = 0.12;
/// The tone stack's bass shelf and treble shelf corners.
const BASS_HZ: f32 = 100.0;
const TREBLE_HZ: f32 = 3_000.0;
/// The output transformer's band limits: a low cut for the iron's core, a high cut for its leakage.
const TRANS_LOW_HZ: f32 = 35.0;
const TRANS_HIGH_HZ: f32 = 7_000.0;
/// The power stage's envelope: attack and release, in seconds.
const ENV_ATTACK_S: f32 = 0.010;
const ENV_RELEASE_S: f32 = 0.150;

/// The knobs the prototype takes. Volume, Bass and Treble are on two channels in the reference
/// design; the prototype models one channel, and Drive stands for the channel's gain.
#[derive(Clone, Copy, Debug)]
pub struct Knobs {
    pub volume: f32,
    pub drive: f32,
    pub bass_db: f32,
    pub treble_db: f32,
    pub sag: f32,
}

impl Default for Knobs {
    fn default() -> Self {
        Knobs { volume: 0.7, drive: 0.3, bass_db: 0.0, treble_db: 0.0, sag: 0.0 }
    }
}

/// One-pole smoothing coefficient for a time constant in seconds.
fn smoothing(seconds: f32) -> f32 {
    1.0 - (-1.0 / (SR * seconds)).exp()
}

struct Amp {
    k: Knobs,
    hp_in: Biquad,
    bass: Biquad,
    treble: Biquad,
    trans_hp: Biquad,
    trans_lp: Biquad,
    env: f32,
    attack: f32,
    release: f32,
}

impl Amp {
    fn new(k: Knobs) -> Self {
        let mut amp = Amp {
            k,
            hp_in: Biquad::new(Coeffs::highpass(SR, 25.0, 0.707)),
            bass: Biquad::new(Coeffs::low_shelf(SR, BASS_HZ, k.bass_db)),
            treble: Biquad::new(Coeffs::high_shelf(SR, TREBLE_HZ, k.treble_db)),
            trans_hp: Biquad::new(Coeffs::highpass(SR, TRANS_LOW_HZ, 0.707)),
            trans_lp: Biquad::new(Coeffs::lowpass(SR, TRANS_HIGH_HZ, 0.707)),
            env: 0.0,
            attack: smoothing(ENV_ATTACK_S),
            release: smoothing(ENV_RELEASE_S),
        };
        amp.set(k);
        amp
    }

    fn set(&mut self, k: Knobs) {
        self.k = k;
        self.bass.set(Coeffs::low_shelf(SR, BASS_HZ, k.bass_db));
        self.treble.set(Coeffs::high_shelf(SR, TREBLE_HZ, k.treble_db));
    }

    fn process(&mut self, x: f32) -> f32 {
        // Coupling high-pass, then the preamp tube stage (biased tanh, zero latency).
        let x = self.hp_in.process(x);
        let g = db_to_gain(PREAMP_MAX_DB * self.k.drive);
        let stage = (g * x + PREAMP_BIAS).tanh() - PREAMP_BIAS.tanh();
        // Tone stack after the preamp: the bass shelf sits before the clip in the power stage,
        // so a boosted bass hits the sag harder, as it does on a real passive stack.
        let shaped = self.treble.process(self.bass.process(stage));
        // Power stage: the supply rail sags with the envelope of the stage's swing, so the
        // headroom shrinks and the power stage clips earlier and softer when pushed.
        let coef = if shaped.abs() > self.env { self.attack } else { self.release };
        self.env += (shaped.abs() - self.env) * coef;
        let headroom = 1.0 - 0.5 * self.k.sag * self.env.min(1.0);
        let power = headroom * (shaped / headroom).tanh();
        // Output transformer: band limits only in this prototype.
        let out = self.trans_lp.process(self.trans_hp.process(power));
        self.k.volume * out
    }
}

/// Renders the amp on a steady sine at `freq` Hz and `level_db` dBFS, after the warm-up.
fn render(k: Knobs, freq: f32, level_db: f32) -> Vec<f32> {
    let mut amp = Amp::new(k);
    let a = db_to_gain(level_db) as f64;
    let w = 2.0 * std::f64::consts::PI * freq as f64 / SR as f64;
    let mut out = Vec::with_capacity(WIN);
    for n in 0..WARM + WIN {
        let y = amp.process((a * (w * n as f64).sin()) as f32);
        if n >= WARM {
            out.push(y);
        }
    }
    out
}

/// The amplitude of one frequency in a window, by a single DFT bin (exact for whole cycles).
fn bin_amp(y: &[f32], freq: f32) -> f32 {
    let (mut re, mut im) = (0f64, 0f64);
    let w = 2.0 * std::f64::consts::PI * freq as f64 / SR as f64;
    for (i, &s) in y.iter().enumerate() {
        let p = w * i as f64;
        re += s as f64 * p.cos();
        im += s as f64 * p.sin();
    }
    (2.0 * (re * re + im * im).sqrt() / y.len() as f64) as f32
}

fn db(x: f32) -> f32 {
    20.0 * x.max(1e-12).log10()
}

/// Fundamental gain (dB re the input amplitude) and H2 to H5 (dB re the fundamental).
fn harmonics(k: Knobs, freq: f32, level_db: f32) -> (f32, [f32; 4]) {
    let y = render(k, freq, level_db);
    let f0 = bin_amp(&y, freq);
    let input_db = level_db;
    let mut h = [0.0; 4];
    for (i, slot) in h.iter_mut().enumerate() {
        *slot = db(bin_amp(&y, freq * (i as f32 + 2.0))) - db(f0);
    }
    (db(f0) - input_db, h)
}

/// Output level (dBFS) of a steady tone at `level_db` in, and the slope between -30 and -6 dB.
fn compression_slope(k: Knobs, freq: f32) -> (f32, f32) {
    let out_lo = db(bin_amp(&render(k, freq, -30.0), freq));
    let out_hi = db(bin_amp(&render(k, freq, -6.0), freq));
    (out_hi - out_lo, (out_hi - out_lo) / 24.0)
}

#[test]
fn zero_latency_first_sample_is_the_response() {
    // An impulse at sample 0 gives a non-zero output at sample 0: no delay line, no look-ahead.
    let mut amp = Amp::new(Knobs::default());
    assert!(amp.process(0.05).abs() > 0.0);
}

#[test]
fn sag_makes_a_pushed_tone_compress() {
    // Each channel's output rises less than the input when pushed; sag makes it rise less.
    let no_sag = Knobs { drive: 0.5, sag: 0.0, ..Knobs::default() };
    let sag = Knobs { sag: 1.0, ..no_sag };
    let (_, slope0) = compression_slope(no_sag, 110.0);
    let (_, slope1) = compression_slope(sag, 110.0);
    assert!(slope1 < slope0, "sag slope {slope1} should be below the no-sag slope {slope0}");
}

#[test]
fn bass_shelf_curve_is_the_stated_boost() {
    // The bass shelf at +12 dB: near full boost at 40 Hz, back to flat by 1 kHz.
    let c = Coeffs::low_shelf(SR, BASS_HZ, 12.0);
    assert!((c.magnitude_db(SR, 40.0) - 12.0).abs() < 1.0);
    assert!(c.magnitude_db(SR, 1_000.0).abs() < 0.5);
}

/// Prints the numbers ADR 0074 quotes. Run with `--ignored --nocapture`.
#[test]
#[ignore]
fn print_measurements() {
    let flat = Knobs { volume: 0.7, drive: 0.3, ..Knobs::default() };

    println!("\n== Harmonics, 41.0 Hz (E1) and 62.5 Hz (B1), input -20 dBFS, sag 0 ==");
    println!("{:>6} {:>6} {:>8} {:>8} {:>8} {:>8} {:>8}", "note", "drive", "gain", "H2", "H3", "H4", "H5");
    for &(name, f) in &[("E1", 41.0f32), ("B1", 62.5)] {
        for &drive in &[0.3f32, 0.6, 0.9] {
            let k = Knobs { drive, ..flat };
            let (gain, h) = harmonics(k, f, -20.0);
            println!("{name:>6} {drive:>6.1} {gain:>8.1} {:>8.1} {:>8.1} {:>8.1} {:>8.1}", h[0], h[1], h[2], h[3]);
        }
    }

    println!("\n== Harmonics at drive 0.9, sag 1 (E1) ==");
    let (gain, h) = harmonics(Knobs { drive: 0.9, sag: 1.0, ..flat }, 41.0, -20.0);
    println!("E1 gain {gain:.1} H2 {:.1} H3 {:.1} H4 {:.1} H5 {:.1}", h[0], h[1], h[2], h[3]);

    println!("\n== Compression when pushed, 110 Hz, drive 0.5 ==");
    for &sag in &[0.0f32, 0.5, 1.0] {
        let k = Knobs { drive: 0.5, sag, ..Knobs::default() };
        let (delta, slope) = compression_slope(k, 110.0);
        println!("sag {sag:.1}: output rise for a 24 dB input rise {delta:.1} dB, slope {slope:.2} dB/dB");
    }

    println!("\n== Low-end response, small signal (-40 dBFS), drive 0.3, sag 0 ==");
    let base = harmonics(flat, 1_000.0, -40.0).0;
    for &(name, f) in &[("E1", 41.0f32), ("B1", 62.5), ("100 Hz", 100.0), ("250 Hz", 250.0)] {
        let g = harmonics(flat, f, -40.0).0;
        println!("{name:>7}: {:+.2} dB re 1 kHz", g - base);
    }

    println!("\n== Tone stack curves (dB), shelves only ==");
    let freqs = [40.0f32, 62.5, 100.0, 200.0, 500.0, 1_000.0, 2_000.0, 3_000.0, 5_000.0, 8_000.0];
    print!("{:>12}", "Hz");
    for f in freqs {
        print!("{f:>8.0}");
    }
    println!();
    for &(label, bass, treble) in &[("bass +12", 12.0f32, 0.0f32), ("bass -12", -12.0, 0.0), ("treble +12", 0.0, 12.0), ("treble -12", 0.0, -12.0)] {
        let lo = Coeffs::low_shelf(SR, BASS_HZ, bass);
        let hi = Coeffs::high_shelf(SR, TREBLE_HZ, treble);
        print!("{label:>12}");
        for f in freqs {
            print!("{:>8.1}", lo.magnitude_db(SR, f) + hi.magnitude_db(SR, f));
        }
        println!();
    }
}
