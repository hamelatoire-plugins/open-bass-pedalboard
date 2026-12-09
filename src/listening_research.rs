//! Test-only prototype for ADR 0067, a repeatable listening test. It is not part of the plugin.
//!
//! It makes DI-style stand-in stimuli, renders one through the board offline (the same
//! `Board::process` the plugin calls, one frame at a time, no host), writes 32-bit float WAVs,
//! and supplies the two judging helpers the protocol needs: a balanced, repeatable ABX
//! schedule with its binomial p-value, and an RMS level match.
//!
//! The stimuli are synthetic. They say nothing about how a real bass sounds; the real DI set
//! is recorded by the player and kept out of the repository (ADR 0067).

use crate::chain::{Layout, DEFAULT_ORDER};
use crate::pedals::{Board, Settings};
use std::f32::consts::TAU;
use std::path::Path;

/// The rate every stimulus and render uses. The plugin runs at the host's rate; 48 kHz is the
/// rate the research ADRs measure at.
pub const SAMPLE_RATE: f32 = 48_000.0;

/// Frequency of a MIDI note (A4 = 69 = 440 Hz). Open B0 is 23, open E1 is 28, open G2 is 43.
pub fn midi_hz(note: u32) -> f32 {
    440.0 * 2f32.powf((note as f32 - 69.0) / 12.0)
}

/// One plucked note added into `out`: harmonics 1/k^`slope`, the higher ones dying faster
/// (time constant `decay_s / (1 + 0.3 (k - 1))`), with a linear attack of `attack_s`.
fn add_note(out: &mut [f32], start: usize, freq: f32, amp: f32, decay_s: f32, slope: f32, attack_s: f32) {
    let nyquist = SAMPLE_RATE * 0.45;
    for k in 1..=24u32 {
        let f = freq * k as f32;
        if f >= nyquist {
            break;
        }
        let level = amp / (k as f32).powf(slope);
        let tau = decay_s / (1.0 + 0.3 * (k as f32 - 1.0));
        for (n, sample) in out.iter_mut().enumerate().skip(start) {
            let t = (n - start) as f32 / SAMPLE_RATE;
            let env = (-t / tau).exp() * if t < attack_s { t / attack_s } else { 1.0 };
            *sample += level * env * (TAU * f * t).sin();
        }
    }
}

/// A short broadband click, the slap's thump: a deterministic noise burst (no rand crate).
fn add_click(out: &mut [f32], start: usize, amp: f32, seconds: f32) {
    let mut state: u32 = 0x1234_5678 ^ start as u32;
    let len = (seconds * SAMPLE_RATE) as usize;
    for n in 0..len {
        state ^= state << 13;
        state ^= state >> 17;
        state ^= state << 5;
        let noise = (state as f32 / u32::MAX as f32) * 2.0 - 1.0;
        if let Some(sample) = out.get_mut(start + n) {
            *sample += amp * noise * (-(n as f32) / (0.002 * SAMPLE_RATE)).exp();
        }
    }
}

fn at(seconds: f32) -> usize {
    (seconds * SAMPLE_RATE) as usize
}

/// The named stimuli, the six cases the protocol asks the player to record (ADR 0067).
/// Each is about 6 s and peaks below 1.0.
pub fn stimuli() -> Vec<(&'static str, Vec<f32>)> {
    let len = at(6.0);
    let mut out = Vec::new();

    // Open strings: low B0 then low E1, each ringing for two seconds.
    let mut open = vec![0.0; len];
    add_note(&mut open, 0, midi_hz(23), 0.5, 1.5, 1.3, 0.002);
    add_note(&mut open, at(3.0), midi_hz(28), 0.5, 1.5, 1.3, 0.002);
    out.push(("open_strings", open));

    // Pick: four E1 notes, a fast attack and a short decay.
    let mut pick = vec![0.0; len];
    for i in 0..4 {
        add_note(&mut pick, at(0.5 * i as f32), midi_hz(28), 0.2, 0.4, 0.8, 0.001);
    }
    out.push(("pick_phrase", pick));

    // Slap: four bursts, each a thump plus a bright, short-decay note.
    let mut slap = vec![0.0; len];
    for i in 0..4 {
        let start = at(0.25 * i as f32);
        add_click(&mut slap, start, 0.3, 0.01);
        add_note(&mut slap, start, midi_hz(40), 0.2, 0.12, 0.5, 0.0005);
    }
    out.push(("slap_phrase", slap));

    // Fingerstyle: eight notes, a quarter note apart, climbing the E string then the A.
    let mut finger = vec![0.0; len];
    let line = [28u32, 31, 33, 35, 38, 40, 43, 45];
    for (i, note) in line.iter().enumerate() {
        add_note(&mut finger, at(0.25 * i as f32), midi_hz(*note), 0.45, 0.5, 1.3, 0.004);
    }
    out.push(("fingerstyle_line", finger));

    // Chord: E1, B1, E2 and G2 together, two seconds of ring.
    let mut chord = vec![0.0; len];
    for note in [28u32, 35, 40, 43] {
        add_note(&mut chord, 0, midi_hz(note), 0.25, 2.0, 1.3, 0.004);
    }
    out.push(("chord", chord));

    // Long decay: one E1 that rings for most of the clip.
    let mut decay = vec![0.0; len];
    add_note(&mut decay, 0, midi_hz(28), 0.6, 4.0, 1.3, 0.002);
    out.push(("long_decay", decay));

    // Every clip is scaled to the same 0.5 peak, so the set is level-matched by construction.
    for (_, clip) in out.iter_mut() {
        let peak = clip.iter().fold(0.0f32, |p, v| p.max(v.abs()));
        if peak > 0.0 {
            clip.iter_mut().for_each(|v| *v *= 0.5 / peak);
        }
    }
    out
}

/// Runs `input` through a board built from `settings` and `layout`, offline, one frame at a
/// time, the way the plugin calls it. The board's latency (none but the NAM pedal's) is
/// removed, so the output lines up with the input and has the same length.
pub fn render(input: &[f32], settings: &Settings, layout: &Layout) -> Vec<f32> {
    let mut board = Board::new(SAMPLE_RATE);
    board.set_block(settings);
    board.set_order(layout);
    let latency = board.latency();
    let mut out = Vec::with_capacity(input.len() + latency);
    for &x in input {
        let mut frame = [x, x];
        board.process(&mut frame);
        out.push(frame[0]);
    }
    for _ in 0..latency {
        let mut frame = [0.0, 0.0];
        board.process(&mut frame);
        out.push(frame[0]);
    }
    out.drain(..latency);
    out
}

/// The layout the protocol renders by default: the shipped order, everything on path A.
pub fn default_layout() -> Layout {
    DEFAULT_ORDER.into()
}

/// RMS level in dB (relative to full scale), over the whole clip.
pub fn rms_db(x: &[f32]) -> f32 {
    let power = x.iter().map(|v| v * v).sum::<f32>() / x.len().max(1) as f32;
    10.0 * power.max(1e-12).log10()
}

/// The gain in dB that makes `candidate` as loud as `reference` by RMS. Apply it to the
/// candidate before an ABX trial, so a louder take cannot win by being louder.
pub fn match_gain_db(reference: &[f32], candidate: &[f32]) -> f32 {
    rms_db(reference) - rms_db(candidate)
}

/// Which of the two takes X is on each trial (true means X is B). Balanced: exactly half the
/// trials are B, in an order that is the same for the same `seed`.
pub fn abx_schedule(trials: usize, seed: u64) -> Vec<bool> {
    let mut x: Vec<bool> = (0..trials).map(|i| i < trials / 2).collect();
    let mut state = seed | 1;
    for i in (1..trials).rev() {
        // xorshift64, then Fisher-Yates.
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        let j = (state % (i as u64 + 1)) as usize;
        x.swap(i, j);
    }
    x
}

/// One-sided ABX p-value: the chance of `correct` or more right out of `trials` by guessing
/// (each trial is a coin flip at 0.5).
pub fn abx_p_value(correct: u32, trials: u32) -> f64 {
    let mut total = 0.0f64;
    for k in correct..=trials {
        total += binomial_coefficient(trials, k) * 0.5f64.powi(trials as i32);
    }
    total.min(1.0)
}

fn binomial_coefficient(n: u32, k: u32) -> f64 {
    let k = k.min(n - k.min(n));
    let mut c = 1.0f64;
    for i in 0..k {
        c = c * (n - i) as f64 / (i + 1) as f64;
    }
    c
}

/// Writes a mono 32-bit float WAV at the research rate.
pub fn write_wav(path: &Path, samples: &[f32]) -> Result<(), hound::Error> {
    let spec = hound::WavSpec {
        channels: 1,
        sample_rate: SAMPLE_RATE as u32,
        bits_per_sample: 32,
        sample_format: hound::SampleFormat::Float,
    };
    let mut writer = hound::WavWriter::create(path, spec)?;
    for &s in samples {
        writer.write_sample(s)?;
    }
    writer.finalize()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dry_board_is_bit_exact() {
        // Everything off is a bit-exact bypass (ADR 0003), so the offline path must be too.
        let input: Vec<f32> = stimuli().remove(0).1;
        let out = render(&input, &Settings::default(), &default_layout());
        assert_eq!(out.len(), input.len());
        assert!(out.iter().zip(&input).all(|(a, b)| a.to_bits() == b.to_bits()));
    }

    #[test]
    fn stimuli_are_six_clips_that_stay_under_full_scale() {
        let all = stimuli();
        assert_eq!(all.len(), 6);
        for (name, clip) in &all {
            let peak = clip.iter().fold(0.0f32, |p, v| p.max(v.abs()));
            assert!(peak > 0.05 && peak < 1.0, "{name} peaks at {peak}");
        }
    }

    #[test]
    fn abx_schedule_is_balanced_and_repeatable() {
        let a = abx_schedule(20, 7);
        assert_eq!(a.iter().filter(|b| **b).count(), 10);
        assert_eq!(a, abx_schedule(20, 7));
        assert_ne!(a, abx_schedule(20, 8));
    }

    #[test]
    fn abx_p_values_match_the_binomial() {
        // 12 of 16 is the usual bar: about 3.8 %. 15 of 20 is about 2.1 %.
        assert!((abx_p_value(12, 16) - 0.0384).abs() < 1e-3);
        assert!((abx_p_value(15, 20) - 0.0207).abs() < 1e-3);
        assert!((abx_p_value(0, 16) - 1.0).abs() < 1e-12);
    }

    #[test]
    fn loudness_match_removes_a_level_difference() {
        let reference: Vec<f32> = stimuli().remove(4).1;
        let louder: Vec<f32> = reference.iter().map(|v| v * 2.0).collect();
        let gain = match_gain_db(&reference, &louder);
        assert!((gain + 6.0206).abs() < 1e-3, "gain {gain}");
    }

    #[test]
    fn every_pedal_on_renders_finite_and_reports_its_time() {
        let input: Vec<f32> = stimuli().remove(3).1;
        let mut s = Settings::default();
        s.comp.on = true;
        s.oct.on = true;
        s.drive.on = true;
        s.filter.on = true;
        s.chorus.on = true;
        s.delay.on = true;
        s.eq.on = true;
        let started = std::time::Instant::now();
        let out = render(&input, &s, &default_layout());
        let seconds = started.elapsed().as_secs_f32();
        assert_eq!(out.len(), input.len());
        assert!(out.iter().all(|v| v.is_finite()));
        println!(
            "rendered {:.1} s of audio with seven pedals on in {:.3} s (debug build)",
            input.len() as f32 / SAMPLE_RATE,
            seconds
        );
    }

    /// Writes the dry and board renders of every stimulus when `LISTENING_RENDER_DIR` is set.
    /// Run with `cargo test --lib listening_research -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn render_listening_set() {
        let Ok(dir) = std::env::var("LISTENING_RENDER_DIR") else {
            println!("LISTENING_RENDER_DIR is not set; nothing written");
            return;
        };
        let mut board = Settings::default();
        board.comp.on = true;
        board.drive.on = true;
        board.eq.on = true;
        for (name, clip) in stimuli() {
            let dry = Path::new(&dir).join(format!("{name}_dry.wav"));
            let wet = Path::new(&dir).join(format!("{name}_board.wav"));
            write_wav(&dry, &clip).expect("write dry");
            write_wav(&wet, &render(&clip, &board, &default_layout())).expect("write board");
        }
    }
}
