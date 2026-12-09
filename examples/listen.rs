//! Offline listening render (ADR 0067): renders a DI WAV through the board and writes the
//! result beside it, for a blind or level-matched comparison by ear.
//!
//! Dev-only. This is an example, not a binary the plugin ships. Run it with
//!
//! ```text
//! cargo run --release --example listen -- --di <file.wav> --manifest docs/listening/manifest.json \
//!     --out <dir> [--on comp,drive] [--order comp,oct,drive,filter,chorus,delay,eq] [--bpm 120]
//! ```
//!
//! The render calls the board the way the plugin does: per host block it sets the tempo,
//! the settings and the order, then runs `amp::CHUNK` pieces, and it removes the board's
//! latency so the output lines up with the input. The DI file must be listed in the manifest
//! by SHA-256; a file that is not listed, or whose hash differs, is refused. Audio is never
//! committed: the manifest is the only thing in the repository.

use bass_pedalboard::amp::CHUNK;
use bass_pedalboard::chain::{Layout, Pedal, DEFAULT_ORDER};
use bass_pedalboard::pedals::{Board, Settings, MAX_CHANNELS};

/// One sample per channel, as the board takes them.
type Frame = [f32; MAX_CHANNELS];
use sha2::{Digest, Sha256};
use std::fs;
use std::path::{Path, PathBuf};

/// Frames per host block. The plugin's host sets the board once per block; 512 is a common size.
const HOST_BLOCK: usize = 512;

struct Args {
    di: PathBuf,
    manifest: PathBuf,
    out: PathBuf,
    on: Vec<Pedal>,
    order: Layout,
    bpm: f64,
}

fn main() {
    if let Err(message) = run() {
        eprintln!("listen: {message}");
        std::process::exit(1);
    }
}

fn run() -> Result<(), String> {
    let args = parse_args(std::env::args().skip(1))?;
    let case = check_manifest(&args.di, &args.manifest)?;
    let (sample_rate, channels, input) = read_wav(&args.di)?;

    let mut settings = Settings::default();
    for pedal in &args.on {
        switch_on(&mut settings, *pedal)?;
    }
    let output = render(&input, channels, sample_rate as f32, &settings, &args.order, args.bpm);

    fs::create_dir_all(&args.out).map_err(|e| e.to_string())?;
    let stem = args.di.file_stem().and_then(|s| s.to_str()).unwrap_or("take");
    let out_path = args.out.join(format!("{stem}_board.wav"));
    write_wav(&out_path, &output, channels, sample_rate)?;

    let dry_db = rms_db(&input);
    let board_db = rms_db(&output);
    println!("case: {case}");
    println!("dry:   {dry_db:.2} dB RMS");
    println!("board: {board_db:.2} dB RMS (level offset {:.2} dB)", board_db - dry_db);
    println!("wrote {}", out_path.display());
    Ok(())
}

fn parse_args(mut raw: impl Iterator<Item = String>) -> Result<Args, String> {
    let mut di = None;
    let mut manifest = None;
    let mut out = None;
    let mut on = Vec::new();
    let mut order = Layout::from(DEFAULT_ORDER);
    let mut bpm = 120.0;
    while let Some(flag) = raw.next() {
        let mut value = || raw.next().ok_or(format!("{flag} needs a value"));
        match flag.as_str() {
            "--di" => di = Some(PathBuf::from(value()?)),
            "--manifest" => manifest = Some(PathBuf::from(value()?)),
            "--out" => out = Some(PathBuf::from(value()?)),
            "--on" => {
                for name in value()?.split(',').filter(|s| !s.is_empty()) {
                    on.push(pedal_named(name)?);
                }
            }
            "--order" => {
                let names = value()?;
                let pedals: Vec<Pedal> = names.split(',').map(pedal_named).collect::<Result<_, _>>()?;
                let slots: [Pedal; 7] = pedals.try_into().map_err(|_| "--order needs seven effects".to_owned())?;
                order = Layout::from(slots);
            }
            "--bpm" => bpm = value()?.parse().map_err(|_| "--bpm needs a number".to_owned())?,
            other => return Err(format!("unknown argument {other}")),
        }
    }
    Ok(Args {
        di: di.ok_or("--di <file.wav> is required")?,
        manifest: manifest.ok_or("--manifest <json> is required: the DI file must be listed there")?,
        out: out.ok_or("--out <dir> is required")?,
        on,
        order,
        bpm,
    })
}

/// The effect with this name (lower case, as `Pedal` is written: comp, oct, drive, ...).
fn pedal_named(name: &str) -> Result<Pedal, String> {
    Pedal::ALL
        .iter()
        .copied()
        .find(|p| format!("{p:?}").eq_ignore_ascii_case(name))
        .ok_or_else(|| format!("no effect called {name}"))
}

/// Switches on one effect with its defaults. Effects that need a file (NAM, Cab) or a path
/// (Split, Merge) are not in this tool yet.
fn switch_on(s: &mut Settings, pedal: Pedal) -> Result<(), String> {
    match pedal {
        Pedal::Comp => s.comp.on = true,
        Pedal::Oct => s.oct.on = true,
        Pedal::Drive => s.drive.on = true,
        Pedal::Filter => s.filter.on = true,
        Pedal::Chorus => s.chorus.on = true,
        Pedal::Delay => s.delay.on = true,
        Pedal::Eq => s.eq.on = true,
        Pedal::Synth => s.synth.on = true,
        Pedal::Fuzz => s.fuzz.on = true,
        Pedal::Gate => s.gate.on = true,
        Pedal::Phaser => s.phaser.on = true,
        Pedal::Flanger => s.flanger.on = true,
        Pedal::Tremolo => s.tremolo.on = true,
        Pedal::Reverb => s.reverb.on = true,
        Pedal::Wah => s.wah.on = true,
        Pedal::Freeze => s.freeze.on = true,
        Pedal::Crush => s.bitcrusher.on = true,
        other => return Err(format!("{other:?} can't be switched on by this tool yet")),
    }
    Ok(())
}

/// Refuses the file unless its SHA-256 is listed in the manifest. Returns the case's name.
fn check_manifest(di: &Path, manifest: &Path) -> Result<String, String> {
    let text = fs::read_to_string(manifest).map_err(|e| format!("{}: {e}", manifest.display()))?;
    let json: serde_json::Value = serde_json::from_str(&text).map_err(|e| format!("{}: {e}", manifest.display()))?;
    let bytes = fs::read(di).map_err(|e| format!("{}: {e}", di.display()))?;
    let hash: String = Sha256::digest(&bytes).iter().map(|b| format!("{b:02x}")).collect();
    json["cases"]
        .as_array()
        .into_iter()
        .flatten()
        .find(|case| case["sha256"].as_str().is_some_and(|h| h.eq_ignore_ascii_case(&hash)))
        .and_then(|case| case["name"].as_str().map(str::to_owned))
        .ok_or_else(|| format!("{} is not listed in {} (sha256 {hash})", di.display(), manifest.display()))
}

/// Reads a mono or stereo WAV as frames. Returns its sample rate, its channel count and the frames.
fn read_wav(path: &Path) -> Result<(u32, usize, Vec<Frame>), String> {
    let mut reader = hound::WavReader::open(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let spec = reader.spec();
    let channels = spec.channels as usize;
    if !(1..=2).contains(&channels) {
        return Err(format!("{} has {channels} channels; the board takes mono or stereo", path.display()));
    }
    let samples: Vec<f32> = match spec.sample_format {
        hound::SampleFormat::Float => reader.samples::<f32>().collect::<Result<_, _>>().map_err(|e| e.to_string())?,
        hound::SampleFormat::Int => {
            let scale = 1.0 / (1u64 << (spec.bits_per_sample - 1)) as f32;
            reader
                .samples::<i32>()
                .map(|v| v.map(|x| x as f32 * scale))
                .collect::<Result<_, _>>()
                .map_err(|e| e.to_string())?
        }
    };
    let frames = samples
        .chunks(channels)
        .map(|c| {
            let mut frame = [0.0f32; MAX_CHANNELS];
            frame[..channels].copy_from_slice(c);
            frame
        })
        .collect();
    Ok((spec.sample_rate, channels, frames))
}

fn write_wav(path: &Path, frames: &[Frame], channels: usize, sample_rate: u32) -> Result<(), String> {
    let spec = hound::WavSpec { channels: channels as u16, sample_rate, bits_per_sample: 32, sample_format: hound::SampleFormat::Float };
    let mut writer = hound::WavWriter::create(path, spec).map_err(|e| e.to_string())?;
    for frame in frames {
        for &s in &frame[..channels] {
            writer.write_sample(s).map_err(|e| e.to_string())?;
        }
    }
    writer.finalize().map_err(|e| e.to_string())
}

/// Runs the frames through a board configured with `settings` and `layout`, the way the plugin
/// calls it, and returns the output with the board's latency removed (same length as input).
fn render(input: &[Frame], channels: usize, sample_rate: f32, settings: &Settings, layout: &Layout, bpm: f64) -> Vec<Frame> {
    let mut board = Board::new(sample_rate);
    board.set_tempo(Some(bpm));
    board.set_block(settings);
    board.set_order(layout);
    let latency = board.latency();

    let mut frames = input.to_vec();
    frames.extend(std::iter::repeat([0.0f32; MAX_CHANNELS]).take(latency));
    for block in frames.chunks_mut(HOST_BLOCK) {
        board.set_tempo(Some(bpm));
        board.set_block(settings);
        board.set_order(layout);
        for piece in block.chunks_mut(CHUNK) {
            board.process_chunk(piece, channels);
        }
    }
    frames.drain(..latency);
    frames
}

/// RMS level in dB relative to full scale, over channel 0 of the whole clip.
fn rms_db(frames: &[Frame]) -> f32 {
    let power = frames.iter().map(|f| f[0] * f[0]).sum::<f32>() / frames.len().max(1) as f32;
    10.0 * power.max(1e-12).log10()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tone(frames: usize) -> Vec<Frame> {
        (0..frames)
            .map(|n| {
                let x = 0.3 * (std::f32::consts::TAU * 55.0 * n as f32 / 48_000.0).sin();
                [x, x]
            })
            .collect()
    }

    #[test]
    fn everything_off_renders_bit_exact() {
        // Everything off is a bit-exact bypass (ADR 0003), so the offline path must be too.
        let input = tone(4_000);
        let out = render(&input, 2, 48_000.0, &Settings::default(), &Layout::from(DEFAULT_ORDER), 120.0);
        assert_eq!(out.len(), input.len());
        assert!(out.iter().zip(&input).all(|(a, b)| a[0].to_bits() == b[0].to_bits()));
    }

    #[test]
    fn a_board_with_effects_on_renders_finite_audio_of_the_same_length() {
        let input = tone(9_600);
        let mut s = Settings::default();
        for pedal in [Pedal::Comp, Pedal::Oct, Pedal::Drive, Pedal::Chorus, Pedal::Delay, Pedal::Eq] {
            switch_on(&mut s, pedal).unwrap();
        }
        let out = render(&input, 2, 48_000.0, &s, &Layout::from(DEFAULT_ORDER), 120.0);
        assert_eq!(out.len(), input.len());
        assert!(out.iter().all(|f| f.iter().all(|x| x.is_finite())));
        assert!(rms_db(&out) > -60.0);
    }

    #[test]
    fn effect_names_are_matched_case_blind_and_unknown_ones_are_refused() {
        assert_eq!(pedal_named("DRIVE").unwrap(), Pedal::Drive);
        assert_eq!(pedal_named("crush").unwrap(), Pedal::Crush);
        assert!(pedal_named("kazoo").is_err());
    }

    #[test]
    fn a_file_missing_from_the_manifest_is_refused() {
        let dir = std::env::temp_dir().join(format!("listen-test-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let di = dir.join("take.wav");
        write_wav(&di, &tone(480), 2, 48_000).unwrap();
        let manifest = dir.join("manifest.json");
        fs::write(&manifest, r#"{"cases": []}"#).unwrap();
        assert!(check_manifest(&di, &manifest).is_err());
        let hash: String = Sha256::digest(fs::read(&di).unwrap()).iter().map(|b| format!("{b:02x}")).collect();
        fs::write(&manifest, format!(r#"{{"cases": [{{"name": "take", "sha256": "{hash}"}}]}}"#)).unwrap();
        assert_eq!(check_manifest(&di, &manifest).unwrap(), "take");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_level_offset_is_the_difference_of_the_two_rms_levels() {
        let loud = tone(4_800);
        let quiet: Vec<Frame> = loud.iter().map(|f| [f[0] * 0.5, f[1] * 0.5]).collect();
        assert!((rms_db(&loud) - rms_db(&quiet) - 6.0206).abs() < 1e-3);
    }
}
