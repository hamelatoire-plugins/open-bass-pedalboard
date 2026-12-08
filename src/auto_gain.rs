//! Auto gain (ADR 0022): keeps the board's output as loud as the bass going into it, so turning a
//! drive, an amp or a fuzz on changes the tone and not the volume. It compares the two loudnesses
//! slowly, over about half a second, and moves its gain more slowly still, so it never pumps on
//! a note. It measures the board's output before its own gain, so it can't chase itself.

use crate::dsp::{db_to_gain, flush, one_pole};

/// How far auto gain will lift or cut, in dB.
pub const AUTO_GAIN_RANGE_DB: f32 = 18.0;
/// How long the slow readings average over, in seconds: what the quick ones are compared with
/// to tell a level falling.
const MEASURE_SECONDS: f32 = 0.4;
/// How long the gain takes to follow, in seconds.
const FOLLOW_SECONDS: f32 = 0.25;
/// The fastest the gain may cut, and boost, in dB a second. Cutting quickly tames a loud pedal
/// coming on; boosting is limited so a mute, a tail or a misreading can only nudge the level.
const CUT_DB_PER_SECOND: f32 = 24.0;
const BOOST_DB_PER_SECOND: f32 = 6.0;
/// The quick readings, which set the target: both levels over the same short window, so they
/// line up in time. 200 ms is about eleven cycles of a low E, long enough that a plucked note's
/// ripple doesn't reach the gain.
const QUICK_SECONDS: f32 = 0.2;
/// Below this input loudness (-50 dBFS, as a mean square) nothing is being played: the gain
/// holds, so delay and reverb tails, and a held Freeze, don't get pumped up.
const PLAYING_MS: f32 = 1e-5;
/// An output this far under the input (-40 dB) is the board going quiet on purpose (the tuner
/// muting, a volume swell): the gain holds instead of boosting it.
const MUTED_RATIO: f32 = 1e-4;
/// A quick reading more than 6 dB under its slow one means the level is falling fast.
const FALLING_RATIO: f32 = 0.25;

pub struct AutoGain {
    on: bool,
    in_ms: f32,
    out_ms: f32,
    in_quick: f32,
    out_quick: f32,
    measure: f32,
    quick: f32,
    max_cut: f32,
    max_boost: f32,
    follow: f32,
    target_db: f32,
    gain_db: f32,
}

impl AutoGain {
    pub fn new(sample_rate: f32) -> Self {
        Self {
            on: false,
            in_ms: 0.0,
            out_ms: 0.0,
            in_quick: 0.0,
            out_quick: 0.0,
            measure: one_pole(sample_rate, MEASURE_SECONDS),
            quick: one_pole(sample_rate, QUICK_SECONDS),
            max_cut: CUT_DB_PER_SECOND / sample_rate,
            max_boost: BOOST_DB_PER_SECOND / sample_rate,
            follow: one_pole(sample_rate, FOLLOW_SECONDS),
            target_db: 0.0,
            gain_db: 0.0,
        }
    }

    pub fn set(&mut self, on: bool) {
        self.on = on;
    }

    /// The gain it's applying, in dB.
    pub fn gain_db(&self) -> f32 {
        self.gain_db
    }

    /// One frame of what goes into the board (after Input).
    #[inline]
    pub fn listen_in(&mut self, frame: &[f32]) {
        let ms = frame.iter().map(|x| x * x).sum::<f32>() / frame.len().max(1) as f32;
        self.in_ms = flush(self.in_ms + self.measure * (ms - self.in_ms));
        self.in_quick = flush(self.in_quick + self.quick * (ms - self.in_quick));
    }

    /// One frame of what comes out of the pedals (before Output). Returns the gain to apply:
    /// exactly 1 while auto gain is off and settled.
    #[inline]
    pub fn listen_out(&mut self, frame: &[f32]) -> f32 {
        let ms = frame.iter().map(|x| x * x).sum::<f32>() / frame.len().max(1) as f32;
        self.out_ms = flush(self.out_ms + self.measure * (ms - self.out_ms));
        self.out_quick = flush(self.out_quick + self.quick * (ms - self.out_quick));
        if self.on {
            // Follow only while the bass is playing through the board. Either level falling fast
            // (a note ending, the tuner muting, a tail ringing on) means the two don't compare
            // fairly, so it holds; so does a board that's gone quiet on purpose.
            let playing = self.in_quick > PLAYING_MS;
            let muted = self.out_quick < self.in_quick * MUTED_RATIO;
            let falling = self.in_quick < self.in_ms * FALLING_RATIO || self.out_quick < self.out_ms * FALLING_RATIO;
            if playing && !muted && !falling {
                self.target_db = (10.0 * (self.in_quick / self.out_quick).log10()).clamp(-AUTO_GAIN_RANGE_DB, AUTO_GAIN_RANGE_DB);
                self.step();
            }
        } else {
            self.target_db = 0.0;
            self.step();
        }
        if !self.on && self.gain_db.abs() < 1e-3 {
            // Settled back at 0 dB: exactly unity, so the bypass stays bit-exact.
            self.gain_db = 0.0;
        }
        if self.gain_db == 0.0 {
            1.0
        } else {
            db_to_gain(self.gain_db)
        }
    }

    /// Moves the gain one sample towards the target, no faster than the cut and boost limits.
    #[inline]
    fn step(&mut self) {
        let step = ((self.target_db - self.gain_db) * self.follow).clamp(-self.max_cut, self.max_boost);
        self.gain_db += step;
    }

    pub fn reset(&mut self) {
        self.in_ms = 0.0;
        self.out_ms = 0.0;
        self.in_quick = 0.0;
        self.out_quick = 0.0;
        self.target_db = 0.0;
        self.gain_db = 0.0;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::amp::CHUNK;
    use crate::chain::{Layout, Pedal as P};
    use crate::pedals::{Board, Settings, MAX_CHANNELS};
    use std::f32::consts::TAU;

    const SR: f32 = 48_000.0;

    fn rms_db(x: &[f32]) -> f32 {
        10.0 * (x.iter().map(|v| v * v).sum::<f32>() / x.len() as f32).max(1e-12).log10()
    }

    /// Runs `seconds` of a mono signal through the board, a chunk at a time.
    fn run(board: &mut Board, seconds: f32, input: impl Fn(usize) -> f32, start: &mut usize) -> (Vec<f32>, Vec<f32>) {
        let samples = (seconds * SR) as usize;
        let (mut ins, mut outs) = (Vec::with_capacity(samples), Vec::with_capacity(samples));
        let end = *start + samples;
        while *start < end {
            let len = CHUNK.min(end - *start);
            let mut frames = [[0.0f32; MAX_CHANNELS]; CHUNK];
            for (t, f) in frames[..len].iter_mut().enumerate() {
                f[0] = input(*start + t);
                ins.push(f[0]);
            }
            board.process_chunk(&mut frames[..len], 1);
            outs.extend(frames[..len].iter().map(|f| f[0]));
            *start += len;
        }
        (ins, outs)
    }

    fn note(i: usize) -> f32 {
        0.2 * (TAU * 55.0 * i as f32 / SR).sin() + 0.08 * (TAU * 110.0 * i as f32 / SR).sin()
    }

    /// A board with a loud amp drive on and auto gain as given.
    fn loud_board(auto: bool) -> (Board, Settings) {
        let mut s = Settings::default();
        s.drive.on = true;
        s.drive.drive = 0.7;
        s.drive.level_db = 6.0;
        s.auto_gain = auto;
        let mut board = Board::new(SR);
        board.set_block(&s);
        (board, s)
    }

    #[test]
    fn auto_gain_brings_a_loud_pedal_back_to_the_input_s_level() {
        let mut t = 0;
        let (mut board, _) = loud_board(false);
        let (ins, outs) = run(&mut board, 3.0, note, &mut t);
        let without = rms_db(&outs[96_000..]) - rms_db(&ins[96_000..]);
        assert!(without > 6.0, "the drive is {without} dB louder without auto gain");

        let mut t = 0;
        let (mut board, _) = loud_board(true);
        let (ins, outs) = run(&mut board, 4.0, note, &mut t);
        let with = rms_db(&outs[144_000..]) - rms_db(&ins[144_000..]);
        assert!(with.abs() < 1.0, "{with} dB off with auto gain");
        assert!((board.readout().auto_gain_db + without).abs() < 2.0, "{} vs {without}", board.readout().auto_gain_db);
    }

    #[test]
    fn the_gain_holds_through_silence_and_a_tuner_mute() {
        let mut t = 0;
        let (mut board, mut s) = loud_board(true);
        run(&mut board, 4.0, note, &mut t);
        let settled = board.readout().auto_gain_db;
        // Two seconds of silence: no tails to pump up, and the gain stays put.
        run(&mut board, 2.0, |_| 0.0, &mut t);
        assert!((board.readout().auto_gain_db - settled).abs() < 0.5, "{} vs {settled}", board.readout().auto_gain_db);
        // The tuner muting the board while the bass plays. The quick reading takes a while to fall
        // through the mute, and until the falling check takes hold (about half a second) the gain
        // can climb at 6 dB a second: about 3.5 dB on this board, which the 4 dB bound allows for.
        s.tuner.on = true;
        s.tuner.mute = true;
        board.set_block(&s);
        board.set_order(&Layout::from([P::Tuner, P::Oct, P::Drive, P::Filter, P::Chorus, P::Delay, P::Eq]));
        run(&mut board, 3.0, note, &mut t);
        assert!((board.readout().auto_gain_db - settled).abs() < 4.0, "{} vs {settled}", board.readout().auto_gain_db);
    }

    #[test]
    fn it_cuts_fast_and_boosts_slowly() {
        // A pedal 12 dB too loud is mostly tamed within a second.
        let (mut board, _) = loud_board(true);
        let mut t = 0;
        run(&mut board, 1.0, note, &mut t);
        assert!(board.readout().auto_gain_db < -10.0, "{}", board.readout().auto_gain_db);
        // A pedal 12 dB too quiet comes up no faster than 6 dB a second.
        let mut s = Settings::default();
        s.eq.on = true;
        s.eq.level_db = -12.0;
        s.auto_gain = true;
        let mut board = Board::new(SR);
        board.set_block(&s);
        let mut t = 0;
        run(&mut board, 1.0, note, &mut t);
        let db = board.readout().auto_gain_db;
        assert!(db > 0.5 && db <= 6.0 + 1e-3, "{db}");
    }

    #[test]
    fn auto_gain_stays_in_its_range() {
        let mut s = Settings::default();
        // A cut far past the range: every EQ band and its level all the way down.
        s.eq.on = true;
        s.eq.bands_db = [-15.0; crate::pedals::EQ_BANDS];
        s.eq.level_db = -15.0;
        s.auto_gain = true;
        let mut board = Board::new(SR);
        board.set_block(&s);
        let mut t = 0;
        // Boosting is limited to 6 dB a second: 18 dB takes three seconds.
        run(&mut board, 9.0, note, &mut t);
        let db = board.readout().auto_gain_db;
        assert!(db <= AUTO_GAIN_RANGE_DB + 1e-3 && db > AUTO_GAIN_RANGE_DB - 1.0, "{db}");
    }

    #[test]
    fn switching_auto_gain_off_returns_to_a_bit_exact_bypass() {
        let mut s = Settings::default();
        s.auto_gain = true;
        s.eq.on = true;
        s.eq.level_db = -6.0;
        let mut board = Board::new(SR);
        board.set_block(&s);
        let mut t = 0;
        run(&mut board, 4.0, note, &mut t);
        assert!(board.readout().auto_gain_db > 3.0);
        s.auto_gain = false;
        s.eq.on = false;
        board.set_block(&s);
        run(&mut board, 4.0, note, &mut t);
        let (ins, outs) = run(&mut board, 0.5, note, &mut t);
        assert_eq!(ins, outs);
    }
}
