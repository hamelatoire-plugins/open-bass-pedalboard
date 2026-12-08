//! Research for the NAM Amp pedal (ADR 0047). Test-only prototypes and measurements: nothing
//! in the plugin uses this file. Run with `cargo test --release --lib nam_research -- --nocapture`
//! for the timings; the assertions hold in debug too.

use crate::dsp::{Biquad, Coeffs};
use crate::engine::ModelEngine;
use crate::nam::layers::BLOCK;
use crate::nam::NamFile;
use crate::resample::RateBridge;
use serde_json::json;
use std::f32::consts::TAU;
use std::hint::black_box;
use std::time::Instant;

const HOST: f32 = 48_000.0;
const DILATIONS_10: [u32; 10] = [1, 2, 4, 8, 16, 32, 64, 128, 256, 512];

/// A Linear model with the given taps, trained at `rate`.
fn linear(weights: &[f32], receptive_field: usize, rate: f32) -> NamFile {
    NamFile::from_json(&json!({
        "version": "0.5.4", "architecture": "Linear", "sample_rate": rate,
        "config": {"receptive_field": receptive_field, "bias": false}, "weights": weights
    }))
    .expect("a Linear model")
}

/// A WaveNet with one layer array of `channels` channels and the given dilations (kernel 3, as
/// the existing tests build them). The weight count is found by trying the formula's size and
/// a few more, since the parser insists on exactly the right number.
fn wavenet(channels: usize, dilations: &[u32], rate: f32) -> NamFile {
    let layer = json!({
        "input_size": 1, "condition_size": 1, "channels": channels, "head_size": 1,
        "kernel_size": 3, "dilations": dilations, "activation": "Tanh", "gated": true, "head_bias": false
    });
    let per_layer = 2 * channels * channels * 3 + 2 * channels + 2 * channels + channels * channels + channels;
    let guess = per_layer * dilations.len();
    (0..=256)
        .find_map(|extra| {
            NamFile::from_json(&json!({
                "version": "0.5.0", "architecture": "WaveNet", "sample_rate": rate,
                "config": {"layers": [layer.clone()], "head_scale": 0.1},
                "weights": vec![0.05f32; guess + extra]
            }))
            .ok()
        })
        .expect("a WaveNet of this size")
}

fn sine(i: usize, hz: f32, rate: f32) -> f32 {
    0.3 * (TAU * hz * i as f32 / rate).sin()
}

fn rms(v: &[f32]) -> f32 {
    (v.iter().map(|x| x * x).sum::<f32>() / v.len().max(1) as f32).sqrt()
}

/// Runs a model engine over `x` in blocks of the board's chunk size.
fn model_out(e: &mut ModelEngine, x: &[f32]) -> Vec<f32> {
    let mut y = vec![0.0; x.len()];
    for (c, o) in x.chunks(BLOCK).zip(y.chunks_mut(BLOCK)) {
        e.process_block(c, o);
    }
    y
}

/// Steady-state gain in dB of `process` on a sine at `hz`, measured after the first 0.1 s.
fn tone_gain_db(hz: f32, rate: f32, process: impl FnOnce(&[f32]) -> Vec<f32>) -> f32 {
    let n = (rate * 0.4) as usize;
    let input: Vec<f32> = (0..n).map(|i| sine(i, hz, rate)).collect();
    let out = process(&input);
    let skip = (rate * 0.1) as usize;
    20.0 * (rms(&out[skip..]) / rms(&input[skip..])).log10()
}

// ------------------------------------------------------------------ 1. CPU per model size

#[test]
fn cpu_cost_per_model_size() {
    let sizes: Vec<(&str, NamFile)> = vec![
        ("Linear (1 tap)", linear(&[1.0], 1, HOST)),
        ("WaveNet 4ch, 3 layers", wavenet(4, &[1, 2, 4], HOST)),
        ("WaveNet 8ch, 10 layers", wavenet(8, &DILATIONS_10, HOST)),
        ("WaveNet 16ch, 10 layers", wavenet(16, &DILATIONS_10, HOST)),
    ];
    println!("\nCPU per model size, one second of 48 kHz audio, blocks of {BLOCK}:");
    for (name, file) in sizes {
        let mut e = ModelEngine::new(file.model, file.sample_rate, HOST, None);
        let input: Vec<f32> = (0..HOST as usize).map(|i| sine(i, 110.0, HOST)).collect();
        let mut out = [0.0f32; BLOCK];
        let t = Instant::now();
        for c in input.chunks(BLOCK) {
            e.process_block(c, &mut out[..c.len()]);
        }
        let ms = t.elapsed().as_secs_f64() * 1e3;
        black_box(&out);
        println!("  {name:<24} {ms:8.2} ms per second of audio  ({:6.1}x realtime)", 1000.0 / ms);
    }
}

// ------------------------------------------------------------------ 2. Latency per rate pair

#[test]
fn latency_by_capture_and_session_rate() {
    println!("\nLatency (samples at the session rate) by capture rate and session rate:");
    for model_rate in [44_100.0f32, 48_000.0, 96_000.0] {
        for host in [44_100.0f32, 48_000.0, 96_000.0] {
            let f = linear(&[1.0], 1, model_rate);
            let e = ModelEngine::new(f.model, Some(model_rate), host, None);
            println!("  capture {model_rate:>6} Hz, session {host:>6} Hz: {:4} samples", e.latency());
        }
    }
    let same = ModelEngine::new(linear(&[1.0], 1, HOST).model, Some(HOST), HOST, None);
    assert_eq!(same.latency(), 0, "the same rate needs no bridge");
}

// ------------------------------------------------------------------ 3. Resampler quality

#[test]
fn resampler_round_trip_gain_and_latency() {
    println!("\nRateBridge round trip with an identity model (gain dB, steady state):");
    for (host, inner) in [(48_000u32, 44_100u32), (44_100, 48_000)] {
        let mut bridge = RateBridge::new(host, inner);
        let latency = bridge.latency();
        println!("  session {host} Hz, capture {inner} Hz: latency {latency} samples ({:.3} ms)", latency as f32 * 1e3 / host as f32);
        for hz in [20.0f32, 40.0, 100.0, 1_000.0, 10_000.0, 18_000.0] {
            let db = tone_gain_db(hz, host as f32, |input| {
                let mut out = vec![0.0; input.len()];
                for (c, o) in input.chunks(BLOCK).zip(out.chunks_mut(BLOCK)) {
                    bridge.process_block(c, o, |_io| {});
                }
                out
            });
            println!("    {hz:>7.0} Hz: {db:+.3} dB");
            if hz == 40.0 || hz == 1_000.0 {
                assert!(db.abs() < 0.2, "{hz} Hz off by {db} dB");
            }
        }
        bridge.reset();
    }
}

// ------------------------------------------------------------------ 4. Calibration

#[test]
fn loudness_normalise_gain_by_capture() {
    println!("\nNormalize gain from the capture's loudness metadata (target -18):");
    for loudness in [-12.0f32, -18.0, -24.0, -30.0] {
        let f = linear(&[1.0], 1, HOST);
        let e = ModelEngine::new(f.model, None, HOST, Some(loudness));
        println!("  file says {loudness:>6.1}: gain {:+.2} dB", 20.0 * e.normalize_gain.log10());
    }
    let unknown = ModelEngine::new(linear(&[1.0], 1, HOST).model, None, HOST, None);
    assert_eq!(unknown.normalize_gain, 1.0, "no loudness in the file means unity");
}

#[test]
fn input_drive_changes_the_output_level_of_a_network() {
    println!("\nWaveNet 8ch input drive, 110 Hz (gain dB at each input level, untrained weights):");
    for drive_db in [-40.0f32, -20.0, -6.0, 0.0, 6.0] {
        let g = db_gain(drive_db);
        let file = wavenet(8, &[1, 2, 4], HOST);
        let mut e = ModelEngine::new(file.model, file.sample_rate, HOST, None);
        let db = tone_gain_db(110.0, HOST, |x| {
            let driven: Vec<f32> = x.iter().map(|v| v * g).collect();
            model_out(&mut e, &driven)
        });
        println!("  input {drive_db:+6.1} dB: {db:+.2} dB");
    }
}

fn db_gain(db: f32) -> f32 {
    10f32.powf(db / 20.0)
}

// ------------------------------------------------------------------ 5. Low end and blends

/// A two-tap difference: it takes away the lows the way a thin capture does, so the test shows
/// what a blend has to bring back.
fn thin_model() -> ModelEngine {
    ModelEngine::new(linear(&[1.0, -1.0], 2, HOST).model, None, HOST, None)
}

/// The current pedal's Clean: the model's output plus `blend` times the dry bass, full band.
fn current_blend(x: &[f32], blend: f32) -> Vec<f32> {
    let mut e = thin_model();
    let y = model_out(&mut e, x);
    y.iter().zip(x).map(|(y, d)| y + blend * d).collect()
}

/// A candidate: a fourth-order low band (two 150 Hz low passes) bypasses the model, and the
/// model only sees the rest.
fn crossover_blend(x: &[f32], crossover_hz: f32) -> Vec<f32> {
    let c = Coeffs::lowpass(HOST, crossover_hz, 0.707);
    let (mut a, mut b) = (Biquad::new(c), Biquad::new(c));
    let low: Vec<f32> = x.iter().map(|&v| b.process(a.process(v))).collect();
    let high: Vec<f32> = x.iter().zip(&low).map(|(v, l)| v - l).collect();
    let mut e = thin_model();
    let y = model_out(&mut e, &high);
    y.iter().zip(&low).map(|(y, l)| y + l).collect()
}

#[test]
fn clean_low_blends_keep_the_fundamental() {
    println!("\nGain (dB) of a thin capture (difference model) at bass frequencies:");
    println!("  {:>8} {:>14} {:>14} {:>16}", "Hz", "no blend", "Clean 1.0", "150 Hz crossover");
    for hz in [30.0f32, 40.0, 60.0, 80.0, 120.0, 1_000.0] {
        let none = tone_gain_db(hz, HOST, |x| current_blend(x, 0.0));
        let clean = tone_gain_db(hz, HOST, |x| current_blend(x, 1.0));
        let cross = tone_gain_db(hz, HOST, |x| crossover_blend(x, 150.0));
        println!("  {hz:>8.0} {none:>+14.2} {clean:>+14.2} {cross:>+16.2}");
        if hz == 40.0 {
            assert!(none < -30.0, "the thin model loses the 40 Hz fundamental");
            assert!(cross > -1.0, "the crossover keeps 40 Hz: {cross}");
        }
    }
}
