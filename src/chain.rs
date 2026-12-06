//! Which effect is in each slot of the board, first to last (ADR 0013, ADR 0018). It's saved
//! with the session but isn't a parameter, since hosts can't show or automate an order. The
//! whole board is one atomic word, so the editor can change it and the audio thread read it
//! without a lock and without ever seeing half a change.

use nice_plug::params::persist::PersistentField;
use std::sync::atomic::{AtomicU64, Ordering};

/// The slots on the board.
pub const SLOTS: usize = 7;
/// The effects a slot can hold.
pub const KINDS: usize = 17;

/// The effects, by the index the board stores. The numbers are saved in sessions: never
/// renumber them, and add new ones at the end.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Pedal {
    Comp = 0,
    Oct = 1,
    Drive = 2,
    Filter = 3,
    Chorus = 4,
    Delay = 5,
    Eq = 6,
    Tuner = 7,
    Synth = 8,
    Fuzz = 9,
    Gate = 10,
    Phaser = 11,
    Flanger = 12,
    Tremolo = 13,
    Reverb = 14,
    Wah = 15,
    Freeze = 16,
}

impl Pedal {
    pub const ALL: [Pedal; KINDS] = [
        Pedal::Comp,
        Pedal::Oct,
        Pedal::Drive,
        Pedal::Filter,
        Pedal::Chorus,
        Pedal::Delay,
        Pedal::Eq,
        Pedal::Tuner,
        Pedal::Synth,
        Pedal::Fuzz,
        Pedal::Gate,
        Pedal::Phaser,
        Pedal::Flanger,
        Pedal::Tremolo,
        Pedal::Reverb,
        Pedal::Wah,
        Pedal::Freeze,
    ];

    pub fn from_index(i: u8) -> Option<Pedal> {
        Self::ALL.get(i as usize).copied()
    }
}

/// Which effect is in each slot, first to last.
pub type Order = [Pedal; SLOTS];

/// The board of v0.1.0, and of a new instance.
pub const DEFAULT_ORDER: Order = [Pedal::Comp, Pedal::Oct, Pedal::Drive, Pedal::Filter, Pedal::Chorus, Pedal::Delay, Pedal::Eq];

/// Reads a board from its saved form, or `None` unless it's seven different effects.
pub fn from_indices(indices: &[u8]) -> Option<Order> {
    if indices.len() != SLOTS {
        return None;
    }
    let mut order = DEFAULT_ORDER;
    let mut seen = [false; KINDS];
    for (slot, &i) in order.iter_mut().zip(indices) {
        let pedal = Pedal::from_index(i)?;
        if std::mem::replace(&mut seen[i as usize], true) {
            return None;
        }
        *slot = pedal;
    }
    Some(order)
}

const BITS: u32 = 5;

fn pack(order: &Order) -> u64 {
    order.iter().enumerate().fold(0, |word, (slot, &p)| word | (p as u64) << (BITS as usize * slot))
}

fn unpack(word: u64) -> Order {
    let indices: [u8; SLOTS] = std::array::from_fn(|slot| ((word >> (BITS as usize * slot)) & 0b1_1111) as u8);
    from_indices(&indices).unwrap_or(DEFAULT_ORDER)
}

/// `order` with the effect in slot `from` taken out and put back in at slot `to`, the ones
/// between moving over by one.
pub fn moved(order: &Order, from: usize, to: usize) -> Order {
    let mut list: Vec<Pedal> = order.to_vec();
    let pedal = list.remove(from);
    list.insert(to.min(SLOTS - 1), pedal);
    std::array::from_fn(|i| list[i])
}

/// `order` with `pedal` in slot `slot`. If it's already in another slot, the two effects
/// trade places, so the board never holds one effect twice.
pub fn with(order: &Order, slot: usize, pedal: Pedal) -> Order {
    let mut new = *order;
    if let Some(other) = order.iter().position(|&p| p == pedal) {
        new[other] = order[slot];
    }
    new[slot] = pedal;
    new
}

pub struct ChainOrder(AtomicU64);

impl Default for ChainOrder {
    fn default() -> Self {
        Self(AtomicU64::new(pack(&DEFAULT_ORDER)))
    }
}

impl ChainOrder {
    pub fn get(&self) -> Order {
        unpack(self.0.load(Ordering::Acquire))
    }

    pub fn set(&self, order: &Order) {
        self.0.store(pack(order), Ordering::Release);
    }
}

/// Saved as the list of effect indices, first to last. A list that isn't seven different
/// effects (a damaged or future session) loads as the default board.
impl<'a> PersistentField<'a, Vec<u8>> for ChainOrder {
    fn set(&self, new_value: Vec<u8>) {
        ChainOrder::set(self, &from_indices(&new_value).unwrap_or(DEFAULT_ORDER));
    }

    fn map<F, R>(&self, f: F) -> R
    where
        F: Fn(&Vec<u8>) -> R,
    {
        f(&self.get().iter().map(|&p| p as u8).collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_board_packs_and_unpacks() {
        let mut order = DEFAULT_ORDER;
        order.reverse();
        assert_eq!(unpack(pack(&order)), order);
        let new_ones = [Pedal::Tuner, Pedal::Synth, Pedal::Fuzz, Pedal::Gate, Pedal::Reverb, Pedal::Wah, Pedal::Freeze];
        assert_eq!(unpack(pack(&new_ones)), new_ones);
    }

    #[test]
    fn moving_a_pedal_shifts_the_ones_between() {
        use Pedal::*;
        assert_eq!(moved(&DEFAULT_ORDER, 6, 0), [Eq, Comp, Oct, Drive, Filter, Chorus, Delay]);
        assert_eq!(moved(&DEFAULT_ORDER, 0, 2), [Oct, Drive, Comp, Filter, Chorus, Delay, Eq]);
        assert_eq!(moved(&DEFAULT_ORDER, 3, 3), DEFAULT_ORDER);
    }

    #[test]
    fn choosing_an_effect_swaps_it_in_and_never_doubles_one() {
        use Pedal::*;
        // A new effect replaces the one in the slot.
        assert_eq!(with(&DEFAULT_ORDER, 0, Tuner), [Tuner, Oct, Drive, Filter, Chorus, Delay, Eq]);
        // One already on the board trades places.
        assert_eq!(with(&DEFAULT_ORDER, 0, Eq), [Eq, Oct, Drive, Filter, Chorus, Delay, Comp]);
        assert_eq!(with(&DEFAULT_ORDER, 2, Drive), DEFAULT_ORDER);
    }

    #[test]
    fn a_bad_saved_board_loads_as_the_default() {
        let chain = ChainOrder::default();
        PersistentField::set(&chain, vec![7, 8, 9, 10, 14, 15, 16]);
        assert_eq!(chain.get()[0], Pedal::Tuner);
        for bad in [vec![0, 0, 1, 2, 3, 4, 5], vec![0, 1, 2], vec![0, 1, 2, 3, 4, 5, 31]] {
            PersistentField::set(&chain, bad.clone());
            assert_eq!(chain.get(), DEFAULT_ORDER, "{bad:?}");
        }
    }

    #[test]
    fn the_saved_form_is_the_list_of_indices() {
        let chain = ChainOrder::default();
        chain.set(&moved(&DEFAULT_ORDER, 6, 0));
        assert_eq!(chain.map(|v| v.clone()), vec![6, 0, 1, 2, 3, 4, 5]);
    }
}
