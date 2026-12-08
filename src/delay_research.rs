//! Research prototypes for the delay (ADR 0042). Test-only: nothing here is wired into the
//! plugin, and `pedals::Delay` is untouched.
//!
//! `Proto` is a mono copy of the board's delay (`pedals::Delay`), with options added one at a
//! time: a loop high-pass (a low cut on the repeats), a bucket-brigade (BBD) model, a ducker,
//! extra sine modulation of the time, and a scale on the tape wobble. `board_wet` runs the real
//! board, and `the_proto_copy_matches_the_board` checks the copy against it, so the comparisons
//! start from the shipped behaviour.
//!
//! Run the report with `cargo test --lib delay_research -- --nocapture`. The CPU figures are
//! `cargo test --release --lib delay_research::cpu -- --ignored --nocapture`.

use crate::amp::CHUNK;
use crate::analogue::{tape_saturate, TapeWobble};
use crate::chain::{Layout, Pedal};
use crate::dsp::{one_pole, Biquad, Coeffs, DelayLine};
use crate::pedals::{Board, Frame, Settings, MAX_DELAY_MS};
use std::f32::consts::TAU;

const SR: f32 = 48_000.0;

/// A ducker: the wet output (or the loop) is turned down while the dry input is loud.
#[derive(Clone, Copy, Debug)]
pub struct Duck {
    /// How far the repeats drop at full level: the gain falls to 1 - depth (0.6 gives 0.4, -8 dB).
    pub depth: f32,
    /// The dry level (peak-ish, linear) at which the ducking is complete.
    pub threshold: f32,
    /// How long the repeats take to come back after the dry falls silent (seconds).
    pub release_s: f32,
    /// Duck the feedback loop instead of the output, so the tail chases the note.
    pub in_loop: bool,
}

#[derive(Clone, Copy, Debug)]
pub struct Cfg {
    pub time_ms: f32,
    pub feedback: f32,
    /// The wet level (the board's Delay mix).
    pub mix: f32,
    /// The loop's tone: the board's low-pass corner (Q 0.707).
    pub damp_hz: f32,
    /// A high-pass in the loop (0 = none): a low cut on the repeats only.
    pub low_cut_hz: f32,
    /// Scales the board's wow and flutter (1 = the board's depth, 0 = none).
    pub wobble: f32,
    /// Extra sine modulation of the delay time: depth in ms, rate in Hz.
    pub mod_ms: f32,
    pub mod_hz: f32,
    /// BBD stages (0 = a digital line). The transfer rate is stages / time (ADR 0038 convention,
    /// not checked against a datasheet), so a long delay runs the chip slowly and darkens it.
    pub bbd_stages: f32,
    pub duck: Option<Duck>,
}

impl Cfg {
    /// The board's delay with the board's defaults except feedback and mix, which the
    /// measurements set (feedback 0.6, full wet, 380 ms).
    pub const BOARD: Cfg = Cfg {
        time_ms: 380.0,
        feedback: 0.6,
        mix: 1.0,
        damp_hz: 3500.0,
        low_cut_hz: 0.0,
        wobble: 1.0,
        mod_ms: 0.0,
        mod_hz: 0.0,
        bbd_stages: 0.0,
        duck: None,
    };
}

/// The bucket-brigade's band limit: a fifth of the transfer rate's Nyquist, capped at the
/// chorus's 6.5 kHz (`analogue::BBD_TONE_HZ`). It tracks the clock, so a long delay is darker.
fn bbd_band_hz(stages: f32, time_ms: f32) -> f32 {
    let fs = stages / (time_ms * 0.001);
    (0.45 * fs).min(6_500.0)
}

pub struct Proto {
    cfg: Cfg,
    sr: f32,
    line: DelayLine,
    damp: Biquad,
    hp: Biquad,
    bbd_in: Biquad,
    bbd_out: Biquad,
    /// Samples the BBD takes per sample of audio.
    rate: f32,
    phase: f32,
    hold: f32,
    wobble: TapeWobble,
    mod_phase: f32,
    current: f32,
    target: f32,
    glide: f32,
    env: f32,
    env_attack: f32,
    env_release: f32,
    duck_gain: f32,
}

impl Proto {
    pub fn new(cfg: Cfg) -> Self {
        let delay = cfg.time_ms * 0.001 * SR;
        let bbd = cfg.bbd_stages > 0.0;
        let band = if bbd { bbd_band_hz(cfg.bbd_stages, cfg.time_ms) } else { 20_000.0 };
        let (env_attack, env_release) = match cfg.duck {
            Some(d) => (one_pole(SR, 0.005), one_pole(SR, d.release_s)),
            None => (0.0, 0.0),
        };
        Self {
            cfg,
            sr: SR,
            line: DelayLine::new((MAX_DELAY_MS * 0.001 * SR) as usize + 4),
            damp: Biquad::new(Coeffs::lowpass(SR, cfg.damp_hz, 0.707)),
            hp: Biquad::new(Coeffs::highpass(SR, cfg.low_cut_hz.max(20.0), 0.707)),
            bbd_in: Biquad::new(Coeffs::lowpass(SR, band, 0.707)),
            bbd_out: Biquad::new(Coeffs::lowpass(SR, band, 0.707)),
            // Transfer rate over the sample rate: stages / delay in samples.
            rate: if bbd { cfg.bbd_stages / delay.max(1.0) } else { 1.0 },
            phase: 0.0,
            hold: 0.0,
            wobble: TapeWobble::default(),
            mod_phase: 0.0,
            current: delay,
            target: delay,
            glide: one_pole(SR, 0.05),
            env: 0.0,
            env_attack,
            env_release,
            duck_gain: 1.0,
        }
    }

    /// One sample of the wet output: `mix` times the echo, times any ducking (the dry is not added).
    pub fn process(&mut self, x: f32) -> f32 {
        let bbd = self.cfg.bbd_stages > 0.0;
        self.current += (self.target - self.current) * self.glide;
        let w = self.wobble.next(self.sr) * self.cfg.wobble;
        self.mod_phase = (self.mod_phase + self.cfg.mod_hz / self.sr).fract();
        let m = self.cfg.mod_ms * 0.001 * self.sr * (TAU * self.mod_phase).sin();
        let delay = self.current * (1.0 + w) + m;
        let mut echo = self.line.read(delay);
        if bbd {
            echo = self.bbd_out.process(echo);
        }

        // The ducker follows the dry input.
        let mut wet_gain = 1.0;
        if let Some(d) = self.cfg.duck {
            let a = x.abs();
            let k = if a > self.env { self.env_attack } else { self.env_release };
            self.env += (a - self.env) * k;
            let amount = (self.env / d.threshold).min(1.0);
            self.duck_gain = 1.0 - d.depth * amount;
            if d.in_loop {
                // applied to the loop below
            } else {
                wet_gain = self.duck_gain;
            }
        }

        let mut fb = self.damp.process(echo);
        if self.cfg.low_cut_hz > 0.0 {
            fb = self.hp.process(fb);
        }
        if let Some(d) = self.cfg.duck {
            if d.in_loop {
                fb *= self.duck_gain;
            }
        }
        let mut write = x + tape_saturate(fb * self.cfg.feedback);
        if bbd {
            let aa = self.bbd_in.process(write);
            self.phase += self.rate;
            if self.phase >= 1.0 {
                self.phase -= 1.0;
                self.hold = aa;
            }
            write = self.hold;
        }
        self.line.push(write);
        echo * self.cfg.mix * wet_gain
    }
}

/// The wet output of the proto on `x` (mono). Like the board, it runs a second of silence first,
/// so the wobble's phase matches the board's.
pub fn proto_wet(cfg: Cfg, x: &[f32]) -> Vec<f32> {
    let mut p = Proto::new(cfg);
    for _ in 0..SR as usize {
        p.process(0.0);
    }
    x.iter().map(|&v| p.process(v)).collect()
}

/// The wet output of the real board on `x` (mono): the delay on, everything else off. The board
/// is warmed up on a second of silence so its fade and wobble have settled.
pub fn board_wet(s: &Settings, x: &[f32]) -> Vec<f32> {
    let mut board = Board::new(SR);
    board.set_block(s);
    board.set_order(&Layout::from([Pedal::Delay, Pedal::Comp, Pedal::Oct, Pedal::Drive, Pedal::Filter, Pedal::Chorus, Pedal::Eq]));
    let warm = SR as usize;
    let mut frames: Vec<Frame> = vec![[0.0; 2]; warm];
    frames.extend(x.iter().map(|&v| [v, 0.0]));
    for c in frames.chunks_mut(CHUNK) {
        board.process_chunk(c, 1);
    }
    // The board's output is its input plus the wet, at unity gain (the bypass test checks that).
    frames[warm..].iter().zip(x).map(|(f, &dry)| f[0] - dry).collect()
}

/// The board's delay settings for a `Cfg` with no extra options.
pub fn board_settings(c: Cfg) -> Settings {
    let mut s = Settings::default();
    s.delay.on = true;
    s.delay.time_ms = c.time_ms;
    s.delay.feedback = c.feedback;
    s.delay.mix = c.mix;
    s
}

// ------------------------------------------------------------------ measurement helpers

fn rms(x: &[f32]) -> f32 {
    if x.is_empty() {
        return 0.0;
    }
    (x.iter().map(|v| v * v).sum::<f32>() / x.len() as f32).sqrt()
}

fn db(v: f32) -> f32 {
    20.0 * v.max(1e-9).log10()
}

fn sine(f: f32, amp: f32, secs: f32) -> Vec<f32> {
    (0..(secs * SR) as usize).map(|i| amp * (TAU * f * i as f32 / SR).sin()).collect()
}

/// A tone burst of `burst_s` seconds, then silence to `total_s`.
fn burst(f: f32, amp: f32, burst_s: f32, total_s: f32) -> Vec<f32> {
    let b = (burst_s * SR) as usize;
    (0..(total_s * SR) as usize).map(|i| if i < b { amp * (TAU * f * i as f32 / SR).sin() } else { 0.0 }).collect()
}

/// A bass pluck: harmonics of `f0` with 1/n weights and an exponential decay.
fn pluck(f0: f32, amp: f32, total_s: f32, tau_s: f32) -> Vec<f32> {
    (0..(total_s * SR) as usize)
        .map(|i| {
            let t = i as f32 / SR;
            let env = (-t / tau_s).exp();
            let s: f32 = (1..=6).map(|n| (TAU * f0 * n as f32 * t).sin() / n as f32).sum();
            amp * env * s / 2.0
        })
        .collect()
}

/// The repeats' levels in dB against the input tone's rms: repeat k starts at k times the
/// delay, and the input is a burst of `burst_s` seconds.
fn repeat_db(wet: &[f32], amp: f32, time_ms: f32, burst_s: f32, n: usize) -> Vec<f32> {
    let t = (time_ms * 0.001 * SR) as usize;
    let b = (burst_s * SR) as usize;
    let ref_rms = amp / 2f32.sqrt();
    (1..=n)
        .map(|k| {
            let s = k * t;
            let e = (s + b).min(wet.len());
            db(rms(&wet[s.min(e)..e]) / ref_rms)
        })
        .collect()
}

/// Two cascaded Butterworth-style biquads: a 4th-order low-pass.
fn lp4(x: &[f32], hz: f32) -> Vec<f32> {
    let mut a = Biquad::new(Coeffs::lowpass(SR, hz, 0.5412));
    let mut b = Biquad::new(Coeffs::lowpass(SR, hz, 1.3065));
    x.iter().map(|&v| b.process(a.process(v))).collect()
}

fn energy(x: &[f32]) -> f32 {
    x.iter().map(|v| v * v).sum()
}

/// Fraction of the energy below 150 Hz, from `from` on.
fn low_share(wet: &[f32], from: usize) -> f32 {
    let w = &wet[from..];
    energy(&lp4(w, 150.0)) / energy(w).max(1e-12)
}

/// The largest and rms pitch deviation, in cents, of the rising zero crossings after `from`
/// against `f_nom`.
fn cents(wet: &[f32], from: usize, f_nom: f32) -> (f32, f32) {
    let mut prev: Option<f64> = None;
    let mut peak = 0f32;
    let mut sq = 0f64;
    let mut n = 0usize;
    for i in from.max(1)..wet.len() {
        if wet[i - 1] < 0.0 && wet[i] >= 0.0 {
            let t = (i - 1) as f64 + (-wet[i - 1] / (wet[i] - wet[i - 1])) as f64;
            if let Some(tp) = prev {
                let f = SR as f64 / (t - tp);
                let c = 1200.0 * (f / f_nom as f64).log2();
                peak = peak.max(c.abs() as f32);
                sq += c * c;
                n += 1;
            }
            prev = Some(t);
        }
    }
    (peak, (sq / n.max(1) as f64).sqrt() as f32)
}

/// The window the repeats are measured in, after the first repeat has settled.
const FROM: usize = (0.6 * SR) as usize;

// ------------------------------------------------------------------ sanity

#[test]
fn the_proto_copy_matches_the_board() {
    let x = pluck(55.0, 0.5, 2.0, 0.4);
    let board = board_wet(&board_settings(Cfg::BOARD), &x);
    let copy = proto_wet(Cfg::BOARD, &x);
    let worst = board.iter().zip(&copy).map(|(a, b)| (a - b).abs()).fold(0f32, f32::max);
    println!("proto vs board: worst difference {worst:e}");
    assert!(worst < 1e-4, "{worst}");
}

#[test]
fn the_board_delay_off_is_a_bit_exact_bypass_so_the_wet_is_unity_gain() {
    let x = pluck(55.0, 0.5, 1.0, 0.4);
    let mut s = Settings::default();
    s.delay.on = false;
    let wet = board_wet(&s, &x);
    assert!(wet.iter().all(|&v| v == 0.0), "the delay off must add nothing");
}

// ------------------------------------------------------------------ 1. the current pedal

/// The current pedal's numbers, measured on the real board.
#[test]
fn measure_the_current_pedal() {
    let s = board_settings(Cfg::BOARD);
    let tone = burst(1000.0, 0.5, 0.1, 4.0);
    let wet = board_wet(&s, &tone);
    let r = repeat_db(&wet, 0.5, 380.0, 0.1, 8);
    println!("current pedal, repeats of a 1 kHz burst (dB re input), feedback 0.6, 380 ms:");
    println!("  {:?}", r.iter().map(|v| format!("{v:.1}")).collect::<Vec<_>>());
    let step: Vec<f32> = r.windows(2).map(|w| w[1] - w[0]).collect();
    println!("  step per repeat: {:.2} dB (feedback 0.6 is -4.4 dB per lap)", step.iter().sum::<f32>() / step.len() as f32);

    // Pitch: a 110 Hz tone through the echo alone (feedback 0), with the board's wobble.
    let tone = sine(110.0, 0.5, 6.0);
    let mut echo_only = s;
    echo_only.delay.feedback = 0.0;
    let (peak, rms_c) = cents(&board_wet(&echo_only, &tone), FROM, 110.0);
    let mut no_wob = Cfg::BOARD;
    no_wob.feedback = 0.0;
    no_wob.wobble = 0.0;
    let (peak0, _) = cents(&proto_wet(no_wob, &tone), FROM, 110.0);
    println!("pitch of the echo at 110 Hz: board wobble peak {peak:.2} cents, rms {rms_c:.2}; no wobble peak {peak0:.3}");

    // Muddiness: how much of the repeats' energy is below 150 Hz, for a bass pluck at 55 Hz.
    let p = pluck(55.0, 0.5, 4.0, 0.4);
    let wet = board_wet(&s, &p);
    println!("bass share of the repeats below 150 Hz (board, pluck 55 Hz): {:.1} %", 100.0 * low_share(&wet, FROM));

    // Decay: the time for the repeats to fall 60 dB, at feedback 0.6 and 0.95.
    for fb in [0.6f32, 0.95] {
        let mut c = Cfg::BOARD;
        c.feedback = fb;
        // Repeats of a 100 ms 1 kHz burst, counted until the level is 60 dB down.
        let w = proto_wet(c, &burst(1000.0, 0.5, 0.1, 60.0));
        let r = repeat_db(&w, 0.5, c.time_ms, 0.1, 150);
        let n = r.iter().position(|&v| v < -60.0);
        println!("feedback {fb}: repeats until 60 dB down: {:?} (each repeat {:.1} dB at feedback {fb})", n.map(|k| k + 1), r[0]);
    }
    // Feedback above 0.95 is clamped (`Delay::set`).
    assert!(s.delay.feedback <= 1.0);
}

// ------------------------------------------------------------------ 2. darkening

#[test]
fn darkening_per_repeat_for_each_option() {
    let freqs = [100.0f32, 300.0, 1000.0, 3000.0, 6000.0];
    let cases: [(&str, Cfg); 3] = [
        ("board (3.5 kHz loop tone)", Cfg::BOARD),
        ("BBD 4096 stages", Cfg { bbd_stages: 4096.0, ..Cfg::BOARD }),
        ("BBD 4096 stages, 120 ms", Cfg { bbd_stages: 4096.0, time_ms: 120.0, ..Cfg::BOARD }),
    ];
    for (name, c) in cases {
        println!("{name}: band limit {:.0} Hz", if c.bbd_stages > 0.0 { bbd_band_hz(c.bbd_stages, c.time_ms) } else { 20_000.0 });
        for &f in &freqs {
            let w = proto_wet(c, &burst(f, 0.5, 0.1, 2.5));
            let r = repeat_db(&w, 0.5, c.time_ms, 0.1, 3);
            println!("  {:>5.0} Hz: repeat 1 {:>6.1} dB, repeat 3 {:>6.1} dB", f, r[0], r[2]);
        }
    }
}

// ------------------------------------------------------------------ 3. low cut

#[test]
fn low_cut_on_the_repeats_and_its_cost_to_a_bass() {
    let p = pluck(55.0, 0.5, 4.0, 0.4);
    println!("low cut in the loop (2nd-order high-pass, Q 0.707), feedback 0.6, 380 ms:");
    println!("  cut Hz | bass share below 150 Hz | repeat 3 level at 41 / 55 / 82 / 110 Hz (dB)");
    for cut in [0.0f32, 30.0, 40.0, 60.0, 80.0, 100.0, 150.0] {
        let c = Cfg { low_cut_hz: cut, ..Cfg::BOARD };
        let w = proto_wet(c, &p);
        let share = 100.0 * low_share(&w, FROM);
        let mut levels = vec![];
        for f in [41.0f32, 55.0, 82.0, 110.0] {
            // The loop filter acts from the second repeat on, so measure repeat 3.
            let w = proto_wet(c, &burst(f, 0.5, 0.2, 1.6));
            levels.push(repeat_db(&w, 0.5, c.time_ms, 0.2, 3)[2]);
        }
        println!("  {:>6.0} | {:>6.1} % | {:?}", cut, share, levels.iter().map(|v| format!("{v:.1}")).collect::<Vec<_>>());
    }
    // Keep the dry signal out of the loop filter: the wet of a 25 Hz tone with no cut.
    let w = proto_wet(Cfg::BOARD, &burst(25.0, 0.5, 0.5, 3.0));
    let r = repeat_db(&w, 0.5, 380.0, 0.5, 3)[2];
    println!("25 Hz repeat 3, board (no cut): {r:.1} dB");
    let w = proto_wet(Cfg { low_cut_hz: 100.0, ..Cfg::BOARD }, &burst(25.0, 0.5, 0.5, 3.0));
    println!("25 Hz repeat 3, cut at 100 Hz: {:.1} dB", repeat_db(&w, 0.5, 380.0, 0.5, 3)[2]);
}

// ------------------------------------------------------------------ 4. BBD and tape

#[test]
fn bbd_and_tape_options_on_the_repeats() {
    // Repeats of a pluck, to hear how much the sample-and-hold, its filters and the loop
    // colour the sound over several laps.
    let p = pluck(110.0, 0.5, 4.0, 0.3);
    let base = proto_wet(Cfg::BOARD, &p);
    let bbd = proto_wet(Cfg { bbd_stages: 4096.0, ..Cfg::BOARD }, &p);
    let diff = |a: &[f32], b: &[f32]| 20.0 * (rms(a) / rms(b).max(1e-9)).log10();
    println!("BBD 4096 vs board, whole tail (pluck 110 Hz): {:.2} dB", diff(&bbd[FROM..], &base[FROM..]));
    // An impulse has every frequency, so the share above 2 kHz shows the loop's top end.
    let mut imp = vec![0.0f32; (3.0 * SR) as usize];
    imp[0] = 0.5;
    let base = proto_wet(Cfg::BOARD, &imp);
    let bbd = proto_wet(Cfg { bbd_stages: 4096.0, ..Cfg::BOARD }, &imp);
    println!("share of energy above 2 kHz (impulse): board {:.1} %, BBD {:.1} %", 100.0 * hf_share(&base), 100.0 * hf_share(&bbd));

    // Pitch: the wobble, and a BBD's wobble (the same transport).
    let tone = sine(110.0, 0.5, 6.0);
    let mut c = Cfg::BOARD;
    c.feedback = 0.0;
    for (name, w) in [("board wobble", 1.0f32), ("no wobble", 0.0), ("half wobble", 0.5), ("double wobble", 2.0)] {
        let mut cc = c;
        cc.wobble = w;
        let (peak, rms_c) = cents(&proto_wet(cc, &tone), FROM, 110.0);
        println!("{name:>13}: peak {peak:.2} cents, rms {rms_c:.2}");
    }
    // Analytic peaks, from the constants: the delay is D * (1 + w), so the pitch ratio is
    // 1 - D * w' with w' = depth * 2 pi * rate. Peak cents = 1731 * D * depth * 2 pi * rate.
    let k = 1200.0 / std::f32::consts::LN_2;
    let d = 0.38f32;
    println!(
        "analytic at 380 ms: wow peak {:.2} cents, flutter peak {:.2} cents (sum {:.2})",
        k * d * crate::analogue::WOW_DEPTH * TAU * 0.55,
        k * d * crate::analogue::FLUTTER_DEPTH * TAU * 6.3,
        k * d * (crate::analogue::WOW_DEPTH * TAU * 0.55 + crate::analogue::FLUTTER_DEPTH * TAU * 6.3),
    );
}

/// Fraction of the wet's energy above 2 kHz, from `FROM` on.
fn hf_share(w: &[f32]) -> f32 {
    let w = &w[FROM..];
    let hp: Vec<f32> = {
        let mut b = Biquad::new(Coeffs::highpass(SR, 2000.0, 0.707));
        w.iter().map(|&v| b.process(v)).collect()
    };
    energy(&hp) / energy(w).max(1e-12)
}

// ------------------------------------------------------------------ 5. ducking

#[test]
fn ducking_the_repeats_while_playing() {
    let total = 4.0f32;
    // A 1.5 s note, so the second repeat (at 0.76 s) lands while the note still sounds.
    let note = burst(110.0, 0.3, 1.5, total);
    let reference = proto_wet(Cfg::BOARD, &note);
    let win = (0.01 * SR) as usize;
    println!("ducking: attenuation over 1.00-1.20 s (playing), and time after the note stops (1.5 s) to recover to -3 dB");
    for (depth, thr, rel, in_loop) in [(0.6f32, 0.1f32, 0.3f32, false), (0.8, 0.1, 0.3, false), (0.6, 0.1, 0.8, false), (0.6, 0.1, 0.3, true)] {
        let c = Cfg { duck: Some(Duck { depth, threshold: thr, release_s: rel, in_loop }), ..Cfg::BOARD };
        let ducked = proto_wet(c, &note);
        let (a, b) = ((1.0 * SR) as usize, (1.2 * SR) as usize);
        let during = db(rms(&ducked[a..b]) / rms(&reference[a..b]));
        let mut recover = None;
        for k in 0..((total - 1.5) * 100.0) as usize {
            let s = (1.5 * SR) as usize + k * win;
            let e = s + win;
            let r = db(rms(&ducked[s..e]) / rms(&reference[s..e]).max(1e-9));
            if r >= -3.0 {
                recover = Some(k as f32 * 0.01);
                break;
            }
        }
        println!(
            "  depth {depth}, threshold {thr}, release {rel} s, {}: during {during:.1} dB, recovers to -3 dB after {:?} s",
            if in_loop { "in loop" } else { "on output" },
            recover
        );
    }
}

// ------------------------------------------------------------------ 6. tempo sync

/// The delay in ms for a tempo and a note length in beats.
pub fn synced_ms(bpm: f32, beats: f32) -> f32 {
    60_000.0 / bpm * beats
}

#[test]
fn tempo_sync_maps_to_the_delay_and_lands_on_the_grid() {
    let divisions = [("1/16", 0.25f32), ("1/8", 0.5), ("1/8 dotted", 0.75), ("1/4", 1.0), ("1/4 dotted", 1.5), ("1/2", 2.0)];
    println!("tempo sync: delay in ms (over the {MAX_DELAY_MS} ms range marked *)");
    print!("  BPM   ");
    for (name, _) in divisions {
        print!("{name:>12}");
    }
    println!();
    for bpm in [70.0f32, 90.0, 110.0, 120.0, 140.0, 170.0] {
        print!("  {bpm:>5.0} ");
        for (_, b) in divisions {
            let ms = synced_ms(bpm, b);
            print!("{:>11.1}{}", ms, if ms > MAX_DELAY_MS { "*" } else { " " });
        }
        println!();
    }
    // The grid: at 120 BPM a dotted eighth is 375 ms = 18000 samples, and the repeat lands on it.
    let ms = synced_ms(120.0, 0.75);
    assert!((ms - 375.0).abs() < 1e-3);
    let mut c = Cfg { time_ms: ms, feedback: 0.0, mix: 1.0, wobble: 0.0, ..Cfg::BOARD };
    c.feedback = 0.0;
    let mut imp = vec![0.0f32; (1.0 * SR) as usize];
    imp[0] = 1.0;
    let w = proto_wet(c, &imp);
    let peak = w.iter().enumerate().max_by(|a, b| a.1.abs().partial_cmp(&b.1.abs()).unwrap()).unwrap().0;
    println!("120 BPM dotted eighth: the repeat lands at sample {peak} (expected {})", (ms * 0.001 * SR) as usize);
    assert_eq!(peak, (ms * 0.001 * SR) as usize);
}

// ------------------------------------------------------------------ 7. modulation

#[test]
fn modulation_depth_and_rate_in_cents() {
    let tone = sine(110.0, 0.5, 8.0);
    println!("sine modulation of the delay time (no wobble, feedback 0), 110 Hz echo, peak cents:");
    for (ms, hz) in [(0.2f32, 0.5f32), (0.5, 0.5), (0.5, 2.0), (1.0, 0.5), (0.5, 5.0), (2.0, 0.3)] {
        let c = Cfg { feedback: 0.0, wobble: 0.0, mod_ms: ms, mod_hz: hz, ..Cfg::BOARD };
        let (peak, rms_c) = cents(&proto_wet(c, &tone), FROM, 110.0);
        // The analytic peak: 1200/ln 2 * (depth in s) * (2 pi rate).
        let analytic = 1200.0 / std::f32::consts::LN_2 * ms * 0.001 * TAU * hz;
        println!("  {ms:>4.1} ms at {hz:>3.1} Hz: peak {peak:>6.2} cents (analytic {analytic:.2}), rms {rms_c:.2}");
    }
}

// ------------------------------------------------------------------ CPU

#[test]
#[ignore]
fn cpu() {
    let secs = 20.0f32;
    let x = pluck(55.0, 0.5, secs, 0.4);
    let cases: [(&str, Cfg); 4] = [
        ("board copy", Cfg::BOARD),
        ("+ low cut", Cfg { low_cut_hz: 100.0, ..Cfg::BOARD }),
        ("+ BBD", Cfg { bbd_stages: 4096.0, low_cut_hz: 100.0, ..Cfg::BOARD }),
        ("+ BBD + duck", Cfg { bbd_stages: 4096.0, low_cut_hz: 100.0, duck: Some(Duck { depth: 0.6, threshold: 0.1, release_s: 0.3, in_loop: false }), ..Cfg::BOARD }),
    ];
    for (name, c) in cases {
        let t = std::time::Instant::now();
        let mut p = Proto::new(c);
        let mut acc = 0f32;
        for &v in &x {
            acc += p.process(v);
        }
        let el = t.elapsed().as_secs_f64();
        println!("{name:>14}: {:.2} % of one core at 48 kHz (acc {acc:.1})", 100.0 * el / secs as f64);
    }
    let s = board_settings(Cfg::BOARD);
    let t = std::time::Instant::now();
    let _ = board_wet(&s, &x);
    println!("   real board (incl. 1 s warm-up and the other pedals off): {:.2} % of one core", 100.0 * t.elapsed().as_secs_f64() / secs as f64);
}
