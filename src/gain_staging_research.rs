//! Gain staging research (ADR 0052): test-only measurements of each nonlinear pedal's level
//! response, with no change to the plugin. Run with
//! `cargo test --lib gain_staging_research::tests::research_table -- --nocapture`.

#[cfg(test)]
mod tests {
    use crate::chain::{Layout, Pedal};
    use crate::pedals::{Board, Settings};
    use std::f32::consts::TAU;

    const SR: f32 = 48_000.0;
    /// A low A, the bass fundamental the levels are measured on. Its harmonics fall on exact bins.
    const FUNDAMENTAL: f32 = 55.0;
    /// Sine peak levels in dBFS, from quiet playing to a hot DI.
    const LEVELS_DB: [f32; 5] = [-36.0, -24.0, -18.0, -12.0, -6.0];
    /// Two seconds of sine: the first second settles the pedal's state, the second is measured.
    const SECONDS: f32 = 2.0;

    /// The default order, with every effect off. Pedals not under test are off, so they're a bit-exact bypass.
    const DEFAULT: [Pedal; 7] = [Pedal::Comp, Pedal::Oct, Pedal::Drive, Pedal::Filter, Pedal::Chorus, Pedal::Delay, Pedal::Eq];

    #[derive(Clone, Copy, Debug)]
    struct Row {
        in_rms_db: f32,
        out_rms_db: f32,
        /// Output minus input loudness in dB, over the measured second.
        gain_db: f32,
        /// The second and third harmonics relative to the fundamental, in dB.
        h2_db: f32,
        h3_db: f32,
        out_peak_db: f32,
    }

    /// The amplitude of one bin of `x` at `hz` (exact bin), from a single-sided DFT.
    fn amplitude(x: &[f32], hz: f32) -> f64 {
        let n = x.len() as f64;
        let (mut re, mut im) = (0.0f64, 0.0f64);
        for (i, &v) in x.iter().enumerate() {
            let phase = TAU as f64 * hz as f64 * i as f64 / SR as f64;
            re += v as f64 * phase.cos();
            im += v as f64 * phase.sin();
        }
        2.0 * (re * re + im * im).sqrt() / n
    }

    fn db(gain: f64) -> f32 {
        (20.0 * gain.max(1e-12).log10()) as f32
    }

    fn board_with(order: [Pedal; 7], s: &mut Settings, edit: impl Fn(&mut Settings)) -> (Board, Settings) {
        edit(s);
        let mut board = Board::new(SR);
        board.set_order(&Layout::from(order));
        board.set_block(s);
        (board, s.clone())
    }

    fn run(order: [Pedal; 7], edit: impl Fn(&mut Settings), peak_db: f32) -> Row {
        let mut s = Settings::default();
        let (mut board, _) = board_with(order, &mut s, edit);
        let amp = 10f32.powf(peak_db / 20.0);
        let total = (SECONDS * SR) as usize;
        let settle = SR as usize;
        let mut out = Vec::with_capacity(total - settle);
        for i in 0..total {
            let x = amp * (TAU * FUNDAMENTAL * i as f32 / SR).sin();
            let mut y = [x];
            board.process(&mut y);
            if i >= settle {
                out.push(y[0]);
            }
        }
        let in_rms = amp as f64 / 2f64.sqrt();
        let out_rms = (out.iter().map(|v| (*v as f64) * (*v as f64)).sum::<f64>() / out.len() as f64).sqrt();
        let f1 = amplitude(&out, FUNDAMENTAL);
        let out_peak = out.iter().fold(0.0f32, |m, v| m.max(v.abs()));
        Row {
            in_rms_db: db(in_rms),
            out_rms_db: db(out_rms),
            gain_db: db(out_rms) - db(in_rms),
            h2_db: db(amplitude(&out, 2.0 * FUNDAMENTAL) / f1),
            h3_db: db(amplitude(&out, 3.0 * FUNDAMENTAL) / f1),
            out_peak_db: db(out_peak as f64),
        }
    }

    type Config = (&'static str, [Pedal; 7], fn(&mut Settings));

    fn configs() -> Vec<Config> {
        fn on_comp(s: &mut Settings) {
            s.comp.on = true;
        }
        fn on_drive(s: &mut Settings) {
            s.drive.on = true;
        }
        fn on_drive_hot(s: &mut Settings) {
            s.drive.on = true;
            s.drive.drive = 0.8;
        }
        fn on_fuzz(s: &mut Settings) {
            s.fuzz.on = true;
        }
        fn on_crush(s: &mut Settings) {
            s.bitcrusher.on = true;
        }
        fn on_phaser(s: &mut Settings) {
            s.phaser.on = true;
        }
        fn on_comp_drive(s: &mut Settings) {
            s.comp.on = true;
            s.drive.on = true;
        }
        fn off(_: &mut Settings) {}
        let comp_drive_order = [Pedal::Comp, Pedal::Drive, Pedal::Oct, Pedal::Filter, Pedal::Chorus, Pedal::Delay, Pedal::Eq];
        vec![
            ("bypass", DEFAULT, off as fn(&mut Settings)),
            ("comp 4:1, input 6 dB", DEFAULT, on_comp),
            ("drive 0.4", DEFAULT, on_drive),
            ("drive 0.8", DEFAULT, on_drive_hot),
            ("fuzz 0.5", [Pedal::Fuzz, Pedal::Oct, Pedal::Drive, Pedal::Filter, Pedal::Chorus, Pedal::Delay, Pedal::Eq], on_fuzz),
            ("crush 6 bit, 6 kHz", [Pedal::Crush, Pedal::Oct, Pedal::Drive, Pedal::Filter, Pedal::Chorus, Pedal::Delay, Pedal::Eq], on_crush),
            ("phaser (JFET)", [Pedal::Phaser, Pedal::Oct, Pedal::Drive, Pedal::Filter, Pedal::Chorus, Pedal::Delay, Pedal::Eq], on_phaser),
            ("comp, then drive 0.4", comp_drive_order, on_comp_drive),
        ]
    }

    #[test]
    fn bypass_is_unity_at_every_level() {
        for &peak in &LEVELS_DB {
            let row = run(DEFAULT, |_| {}, peak);
            assert!(row.gain_db.abs() < 0.01, "bypass gain {} dB at {peak} dBFS", row.gain_db);
        }
    }

    /// Prints the level table. It asserts nothing beyond the bypass check: the numbers are the research.
    #[test]
    fn research_table() {
        for (name, order, edit) in configs() {
            println!("\n== {name}");
            println!("  peak dBFS | in rms | out rms | gain dB | d vs -36 | h2 dB | h3 dB | out peak dBFS");
            let quiet = run(order, edit, LEVELS_DB[0]).gain_db;
            for &peak in &LEVELS_DB {
                let r = run(order, edit, peak);
                println!(
                    "  {:>9.1} | {:>6.1} | {:>7.1} | {:>7.2} | {:>8.2} | {:>5.1} | {:>5.1} | {:>6.1}",
                    peak,
                    r.in_rms_db,
                    r.out_rms_db,
                    r.gain_db,
                    r.gain_db - quiet,
                    r.h2_db,
                    r.h3_db,
                    r.out_peak_db
                );
            }
        }
    }
}
