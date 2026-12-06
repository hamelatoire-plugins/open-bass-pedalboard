//! How wide each pedal is on the board (ADR 0014). Each pedal has a relative width that
//! travels with it when the order changes; a row shares its room out by those widths, never
//! leaving a pedal narrower than `MIN_PEDAL_WIDTH`. Only the editor reads this, but it's saved
//! with the session, so it's kept in atomics like the order.

use crate::chain::KINDS;
use nice_plug::params::persist::PersistentField;
use nice_plug::prelude::AtomicF32;
use std::sync::atomic::Ordering;

/// The narrowest a pedal gets, in logical pixels, so four knobs still fit.
pub const MIN_PEDAL_WIDTH: f32 = 140.0;
/// The range a relative width is kept in, so one pedal can't squeeze the rest to nothing in a
/// saved session opened in a bigger window.
pub const MIN_WEIGHT: f32 = 0.3;
pub const MAX_WEIGHT: f32 = 3.0;

fn sanitize(w: f32) -> f32 {
    if w.is_finite() {
        w.clamp(MIN_WEIGHT, MAX_WEIGHT)
    } else {
        1.0
    }
}

/// Each pedal's relative width, indexed by `Pedal` (not by slot), 1 by default.
pub struct PedalWidths([AtomicF32; KINDS]);

impl Default for PedalWidths {
    fn default() -> Self {
        Self(std::array::from_fn(|_| AtomicF32::new(1.0)))
    }
}

impl PedalWidths {
    pub fn get(&self) -> [f32; KINDS] {
        std::array::from_fn(|i| sanitize(self.0[i].load(Ordering::Relaxed)))
    }

    pub fn set(&self, weights: &[f32; KINDS]) {
        for (a, &w) in self.0.iter().zip(weights) {
            a.store(sanitize(w), Ordering::Relaxed);
        }
    }

    pub fn is_default(&self) -> bool {
        self.get().iter().all(|&w| w == 1.0)
    }

    pub fn reset(&self) {
        self.set(&[1.0; KINDS]);
    }
}

/// Saved as the list of relative widths by effect. A list too long, or empty, loads as even
/// widths.
impl<'a> PersistentField<'a, Vec<f32>> for PedalWidths {
    fn set(&self, new_value: Vec<f32>) {
        // A board saved before there were more effects has fewer numbers; the rest start even.
        if new_value.is_empty() || new_value.len() > KINDS {
            self.reset();
            return;
        }
        let weights: [f32; KINDS] = std::array::from_fn(|i| new_value.get(i).copied().unwrap_or(1.0));
        PedalWidths::set(self, &weights);
    }

    fn map<F, R>(&self, f: F) -> R
    where
        F: Fn(&Vec<f32>) -> R,
    {
        f(&self.get().to_vec())
    }
}

/// Shares `total` pixels between a row's pedals by their relative widths, giving any pedal that
/// would come out under `min` exactly `min` and sharing the rest among the others. If there
/// isn't room for every pedal at `min`, they all get the same.
pub fn row_widths(weights: &[f32], total: f32, min: f32) -> Vec<f32> {
    let n = weights.len();
    if n == 0 {
        return Vec::new();
    }
    if total <= min * n as f32 {
        return vec![total / n as f32; n];
    }
    let mut pinned = vec![false; n];
    loop {
        let free_room = total - min * pinned.iter().filter(|&&p| p).count() as f32;
        let free_weight: f32 = weights.iter().zip(&pinned).filter(|(_, &p)| !p).map(|(w, _)| w).sum();
        let widths: Vec<f32> = weights
            .iter()
            .zip(&pinned)
            .map(|(&w, &p)| if p { min } else { free_room * w / free_weight })
            .collect();
        let mut changed = false;
        for (i, &w) in widths.iter().enumerate() {
            if !pinned[i] && w < min {
                pinned[i] = true;
                changed = true;
            }
        }
        if !changed {
            return widths;
        }
    }
}

/// Moves the border between two neighbouring pedals, now `widths` pixels wide with relative
/// widths `weights`, by `dx` pixels. Returns their new relative widths, which add up to the
/// same as before, so the rest of the row doesn't move.
pub fn resized(widths: (f32, f32), weights: (f32, f32), dx: f32, min: f32) -> (f32, f32) {
    let pair = widths.0 + widths.1;
    let left = (widths.0 + dx).clamp(min.min(pair / 2.0), (pair - min).max(pair / 2.0));
    let sum = weights.0 + weights.1;
    let a = sanitize(sum * left / pair);
    let b = sanitize(sum - a);
    (sum - b, b)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_row_shares_its_room_by_weight() {
        let w = row_widths(&[1.0, 1.0, 2.0], 800.0, 100.0);
        assert_eq!(w, vec![200.0, 200.0, 400.0]);
    }

    #[test]
    fn no_pedal_goes_under_the_minimum() {
        let w = row_widths(&[0.3, 3.0, 3.0, 0.3], 640.0, 140.0);
        assert!(w.iter().all(|&x| x >= 140.0 - 1e-3), "{w:?}");
        assert!((w.iter().sum::<f32>() - 640.0).abs() < 1e-3);
        // The two wide ones share what's left evenly.
        assert!((w[1] - w[2]).abs() < 1e-3);
    }

    #[test]
    fn too_little_room_shares_it_evenly() {
        assert_eq!(row_widths(&[1.0, 3.0], 200.0, 140.0), vec![100.0, 100.0]);
    }

    #[test]
    fn moving_a_border_keeps_the_pair_s_total_and_the_minimum() {
        let (a, b) = resized((200.0, 200.0), (1.0, 1.0), 50.0, 140.0);
        assert!((a + b - 2.0).abs() < 1e-6);
        assert!((a - 1.25).abs() < 1e-6, "{a}");
        // Past the minimum it stops.
        let (a, b) = resized((200.0, 200.0), (1.0, 1.0), 500.0, 140.0);
        assert!((b * 400.0 / (a + b) - 140.0).abs() < 1e-3, "{a} {b}");
    }

    #[test]
    fn saved_widths_load_and_bad_ones_load_as_even() {
        let widths = PedalWidths::default();
        assert!(widths.is_default());
        // Seven numbers, from before there were more effects: the rest start even.
        PersistentField::set(&widths, vec![1.0, 2.0, 1.0, 1.0, 1.0, 1.0, 0.5]);
        assert_eq!(widths.get()[1], 2.0);
        assert_eq!(widths.get()[6], 0.5);
        assert_eq!(widths.get()[16], 1.0);
        assert_eq!(widths.map(|v| v.len()), KINDS);
        PersistentField::set(&widths, vec![1.0; KINDS + 1]);
        assert!(widths.is_default());
        PersistentField::set(&widths, vec![f32::NAN, 99.0, 0.0, 1.0, 1.0, 1.0, 1.0]);
        assert_eq!(widths.get()[..3], [1.0, MAX_WEIGHT, MIN_WEIGHT]);
    }
}
