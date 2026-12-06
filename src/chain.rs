//! The order of the pedals on the board (ADR 0013). It's saved with the session but isn't a
//! parameter, since hosts can't show or automate an order. The whole order is one atomic
//! word, so the editor can change it and the audio thread read it without a lock and without
//! ever seeing half a change.

use nice_plug::params::persist::PersistentField;
use std::sync::atomic::{AtomicU32, Ordering};

pub const PEDALS: usize = 7;

/// The pedals, by the index the order stores. The numbers are saved in sessions: never
/// renumber them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Pedal {
    Comp = 0,
    Oct = 1,
    Drive = 2,
    Filter = 3,
    Chorus = 4,
    Delay = 5,
    Eq = 6,
}

impl Pedal {
    pub const ALL: [Pedal; PEDALS] = [Pedal::Comp, Pedal::Oct, Pedal::Drive, Pedal::Filter, Pedal::Chorus, Pedal::Delay, Pedal::Eq];

    pub fn from_index(i: u8) -> Option<Pedal> {
        Self::ALL.get(i as usize).copied()
    }
}

/// Which pedal is in each slot, first to last.
pub type Order = [Pedal; PEDALS];

/// The order of v0.1.0, and of a new instance.
pub const DEFAULT_ORDER: Order = Pedal::ALL;

/// Reads an order from its saved form, or `None` unless it holds each pedal exactly once.
pub fn from_indices(indices: &[u8]) -> Option<Order> {
    if indices.len() != PEDALS {
        return None;
    }
    let mut order = DEFAULT_ORDER;
    let mut seen = [false; PEDALS];
    for (slot, &i) in order.iter_mut().zip(indices) {
        let pedal = Pedal::from_index(i)?;
        if std::mem::replace(&mut seen[i as usize], true) {
            return None;
        }
        *slot = pedal;
    }
    Some(order)
}

fn pack(order: &Order) -> u32 {
    order.iter().enumerate().fold(0, |word, (slot, &p)| word | (p as u32) << (3 * slot))
}

fn unpack(word: u32) -> Order {
    let indices: [u8; PEDALS] = std::array::from_fn(|slot| ((word >> (3 * slot)) & 0b111) as u8);
    from_indices(&indices).unwrap_or(DEFAULT_ORDER)
}

/// `order` with the pedal in slot `from` taken out and put back in at slot `to`, the pedals
/// between moving over by one.
pub fn moved(order: &Order, from: usize, to: usize) -> Order {
    let mut list: Vec<Pedal> = order.to_vec();
    let pedal = list.remove(from);
    list.insert(to.min(PEDALS - 1), pedal);
    std::array::from_fn(|i| list[i])
}

pub struct ChainOrder(AtomicU32);

impl Default for ChainOrder {
    fn default() -> Self {
        Self(AtomicU32::new(pack(&DEFAULT_ORDER)))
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

/// Saved as the list of pedal indices, first to last. A list that isn't each pedal exactly
/// once (a damaged or future session) loads as the default order.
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
    fn every_order_packs_and_unpacks() {
        let mut order = DEFAULT_ORDER;
        order.reverse();
        assert_eq!(unpack(pack(&order)), order);
        assert_eq!(unpack(pack(&DEFAULT_ORDER)), DEFAULT_ORDER);
    }

    #[test]
    fn moving_a_pedal_shifts_the_ones_between() {
        use Pedal::*;
        // The EQ to the front.
        assert_eq!(moved(&DEFAULT_ORDER, 6, 0), [Eq, Comp, Oct, Drive, Filter, Chorus, Delay]);
        // The compressor after the overdrive.
        assert_eq!(moved(&DEFAULT_ORDER, 0, 2), [Oct, Drive, Comp, Filter, Chorus, Delay, Eq]);
        assert_eq!(moved(&DEFAULT_ORDER, 3, 3), DEFAULT_ORDER);
    }

    #[test]
    fn a_bad_saved_order_loads_as_the_default() {
        let chain = ChainOrder::default();
        PersistentField::set(&chain, vec![6, 5, 4, 3, 2, 1, 0]);
        assert_eq!(chain.get()[0], Pedal::Eq);
        for bad in [vec![0, 0, 1, 2, 3, 4, 5], vec![0, 1, 2], vec![0, 1, 2, 3, 4, 5, 9]] {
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
