//! Which effect is in each slot of the board, first to last, and which path it's on (ADR 0013,
//! ADR 0018, ADR 0019). It's saved with the session but isn't a parameter, since hosts can't
//! show or automate an order. The whole board is one atomic word, so the editor can change it
//! and the audio thread read it without a lock and without ever seeing half a change.

use nice_plug::params::persist::PersistentField;
use std::sync::atomic::{AtomicU64, Ordering};

/// The slots on the board.
pub const SLOTS: usize = 7;
/// The effects a slot can hold, Split and Merge included.
pub const KINDS: usize = 26;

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
    Split = 17,
    Merge = 18,
    /// A Neural Amp Modeler capture (ADR 0021).
    Nam = 19,
    /// A cabinet impulse response (ADR 0021).
    Cab = 20,
    /// A bitcrusher: bit depth and sample-rate reduction, with clean lows (ADR 0025).
    Crush = 21,
    /// The bass overdrive with dry lows (ADR 0072).
    Overdrive = 25,
    /// A bass DI preamp: a clipper in Valve or Tight, with a clean blend and four tone bands (ADR 0055).
    Di = 22,
    /// A two-band compressor: the lows and the top each have their own detector (ADR 0056).
    Multiband = 23,
    /// A tracker-guided pitch shifter: octave, fifth and drop tuning (ADR 0057).
    Pitch = 24,
}

impl Pedal {
    /// Every effect that's in the number space, in order of number.
    pub const ALL: &'static [Pedal] = &[
        Pedal::Comp,
        Pedal::Oct,
        Pedal::Drive,
        Pedal::Filter,
        Pedal::Chorus,
        Pedal::Delay,
        Pedal::Eq,
        // Built into the board's input since ADR 0026: never offered for a slot, and a saved
        // board that has it loads with that slot empty. Kept so its number stays taken.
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
        Pedal::Split,
        Pedal::Merge,
        Pedal::Nam,
        Pedal::Cab,
        Pedal::Crush,
        Pedal::Di,
        Pedal::Multiband,
        Pedal::Pitch,
        Pedal::Overdrive,
    ];

    pub fn from_index(i: u8) -> Option<Pedal> {
        Self::ALL.iter().copied().find(|&p| p as u8 == i)
    }
}

/// The effect picker's categories, in the order it shows them, each with its effects. Every
/// effect but the built-in tuner is in exactly one (`every_effect_is_in_one_category`).
pub const CATEGORIES: &[(&str, &[Pedal])] = &[
    ("DYNAMICS", &[Pedal::Comp, Pedal::Multiband, Pedal::Gate]),
    ("DRIVE AND PREAMP", &[Pedal::Drive, Pedal::Di, Pedal::Overdrive, Pedal::Fuzz, Pedal::Crush]),
    ("AMP AND CAB", &[Pedal::Nam, Pedal::Cab]),
    ("PITCH AND SYNTH", &[Pedal::Oct, Pedal::Pitch, Pedal::Synth]),
    ("FILTER AND EQ", &[Pedal::Filter, Pedal::Wah, Pedal::Eq]),
    ("MODULATION", &[Pedal::Chorus, Pedal::Phaser, Pedal::Flanger, Pedal::Tremolo]),
    ("TIME", &[Pedal::Delay, Pedal::Reverb, Pedal::Freeze]),
    ("PATHS", &[Pedal::Split, Pedal::Merge]),
];

/// The picker category an effect is in; none for the built-in tuner (an empty slot).
pub fn category_of(pedal: Pedal) -> Option<&'static str> {
    CATEGORIES.iter().find(|(_, ps)| ps.contains(&pedal)).map(|&(name, _)| name)
}

/// Which effect is in each slot, first to last.
pub type Order = [Pedal; SLOTS];

/// The board of v0.1.0, and of a new instance.
pub const DEFAULT_ORDER: Order = [Pedal::Comp, Pedal::Oct, Pedal::Drive, Pedal::Filter, Pedal::Chorus, Pedal::Delay, Pedal::Eq];

/// The order and, for each slot, whether its effect is on path B (ADR 0019). Path A is the
/// default; a slot's path only matters between a Split and the Merge after it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Layout {
    pub order: Order,
    pub path_b: [bool; SLOTS],
}

impl From<Order> for Layout {
    /// One straight path, with every effect on path A.
    fn from(order: Order) -> Self {
        Layout { order, path_b: [false; SLOTS] }
    }
}

impl Default for Layout {
    fn default() -> Self {
        DEFAULT_ORDER.into()
    }
}

/// The first Split and the first Merge after it, as slot numbers. Anything else is a plain
/// pedal that does nothing, so a board with one path never splits.
pub fn paths_of(order: &Order) -> Option<(usize, Option<usize>)> {
    let split = order.iter().position(|&p| p == Pedal::Split)?;
    let merge = order.iter().enumerate().skip(split + 1).find(|(_, &p)| p == Pedal::Merge).map(|(i, _)| i);
    Some((split, merge))
}

/// The version 1 form (seven numbers) and the version 2 form (`2`, then seven numbers, each
/// with 32 added when the effect is on path B). Version 2 is only written with some effect on
/// path B, so a board with one path saves as it did before ADR 0019.
const VERSION_2: u8 = 2;
const PATH_B: u8 = 32;

/// Reads a board from its saved form, or `None` unless it's one of the two versions and seven
/// different effects.
pub fn from_indices(indices: &[u8]) -> Option<Layout> {
    let entries: &[u8] = match indices {
        [v, rest @ ..] if indices.len() == SLOTS + 1 && *v == VERSION_2 => rest,
        _ if indices.len() == SLOTS => indices,
        _ => return None,
    };
    let mut layout = Layout::default();
    let mut seen = [false; KINDS];
    for (slot, &entry) in entries.iter().enumerate() {
        // An effect's number, plus 32 on path B: nothing at 64 or above.
        if entry >= 2 * PATH_B {
            return None;
        }
        let index = entry % PATH_B;
        let pedal = Pedal::from_index(index)?;
        if std::mem::replace(&mut seen[index as usize], true) {
            return None;
        }
        layout.order[slot] = pedal;
        layout.path_b[slot] = entry >= PATH_B;
    }
    Some(layout)
}

/// The saved form of a board: version 1 when every effect is on path A, version 2 otherwise.
pub fn to_indices(layout: &Layout) -> Vec<u8> {
    let entries = layout.order.iter().zip(&layout.path_b).map(|(&p, &b)| p as u8 + if b { PATH_B } else { 0 });
    if layout.path_b.iter().any(|&b| b) {
        std::iter::once(VERSION_2).chain(entries).collect()
    } else {
        entries.collect()
    }
}

/// Six bits a slot: the effect's number, then its path.
const BITS: u32 = 6;

fn pack(layout: &Layout) -> u64 {
    layout.order.iter().zip(&layout.path_b).enumerate().fold(0, |word, (slot, (&p, &b))| {
        let bits = p as u64 | (b as u64) << 5;
        word | bits << (BITS as usize * slot)
    })
}

fn unpack(word: u64) -> Layout {
    let entries: [u8; SLOTS] = std::array::from_fn(|slot| ((word >> (BITS as usize * slot)) & 0b11_1111) as u8);
    let mut layout = Layout::default();
    let mut seen = [false; KINDS];
    for (slot, &e) in entries.iter().enumerate() {
        let index = e & 0b1_1111;
        match Pedal::from_index(index) {
            Some(pedal) if !std::mem::replace(&mut seen[index as usize], true) => {
                layout.order[slot] = pedal;
                layout.path_b[slot] = e & 0b10_0000 != 0;
            }
            _ => return Layout::default(),
        }
    }
    layout
}

/// `layout` with the effect in slot `from` taken out and put back in at slot `to`, the ones
/// between moving over by one. Each effect keeps its path.
pub fn moved(layout: &Layout, from: usize, to: usize) -> Layout {
    let mut list: Vec<(Pedal, bool)> = layout.order.iter().copied().zip(layout.path_b).collect();
    let item = list.remove(from);
    list.insert(to.min(SLOTS - 1), item);
    Layout {
        order: std::array::from_fn(|i| list[i].0),
        path_b: std::array::from_fn(|i| list[i].1),
    }
}

/// `layout` with `pedal` in slot `slot`. If it's already in another slot, the two effects
/// trade places, each keeping its path. A new effect takes the path of the slot it goes into,
/// so a pedal put between a Split and a Merge is on that path. The board never holds one
/// effect twice.
pub fn with(layout: &Layout, slot: usize, pedal: Pedal) -> Layout {
    let mut new = *layout;
    match layout.order.iter().position(|&p| p == pedal) {
        Some(other) => {
            new.order.swap(slot, other);
            new.path_b.swap(slot, other);
        }
        None => new.order[slot] = pedal,
    }
    new
}

/// `layout` with the effect in `slot` moved to the other path.
pub fn toggled(layout: &Layout, slot: usize) -> Layout {
    let mut new = *layout;
    new.path_b[slot] = !new.path_b[slot];
    new
}

pub struct ChainOrder(AtomicU64);

impl Default for ChainOrder {
    fn default() -> Self {
        Self(AtomicU64::new(pack(&Layout::default())))
    }
}

impl ChainOrder {
    /// The whole board, read in one go.
    pub fn layout(&self) -> Layout {
        unpack(self.0.load(Ordering::Acquire))
    }

    pub fn get(&self) -> Order {
        self.layout().order
    }

    pub fn set_layout(&self, layout: &Layout) {
        self.0.store(pack(layout), Ordering::Release);
    }

    /// Changes the order only; the paths stay as they were.
    pub fn set(&self, order: &Order) {
        let mut layout = self.layout();
        layout.order = *order;
        self.set_layout(&layout);
    }
}

/// Saved as the list of effect indices, first to last (see `to_indices`). A list that isn't
/// seven different effects (a damaged or future session) loads as the default board.
impl<'a> PersistentField<'a, Vec<u8>> for ChainOrder {
    fn set(&self, new_value: Vec<u8>) {
        self.set_layout(&from_indices(&new_value).unwrap_or_default());
    }

    fn map<F, R>(&self, f: F) -> R
    where
        F: Fn(&Vec<u8>) -> R,
    {
        f(&to_indices(&self.layout()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use Pedal::*;

    #[test]
    fn every_effect_is_in_one_category() {
        for &p in Pedal::ALL {
            let n = CATEGORIES.iter().flat_map(|(_, ps)| ps.iter()).filter(|&&q| q == p).count();
            let want = if p == Tuner { 0 } else { 1 };
            assert_eq!(n, want, "{p:?} is in {n} categories");
            assert_eq!(category_of(p).is_some(), p != Tuner);
        }
    }

    #[test]
    fn every_board_packs_and_unpacks() {
        let mut layout: Layout = DEFAULT_ORDER.into();
        layout.order.reverse();
        layout.path_b[2] = true;
        layout.path_b[4] = true;
        assert_eq!(unpack(pack(&layout)), layout);
        let new_ones = [Tuner, Synth, Fuzz, Gate, Reverb, Wah, Freeze];
        assert_eq!(unpack(pack(&new_ones.into())).order, new_ones);
        let crush: Order = [Crush, Cab, Nam, Freeze, Merge, Split, Wah];
        assert_eq!(unpack(pack(&crush.into())).order, crush);
        assert_eq!(Pedal::from_index(21), Some(Crush));
        assert_eq!(Pedal::from_index(25), Some(Overdrive));
        let od: Order = [Overdrive, Comp, Merge, Split, Crush, Eq, Drive];
        assert_eq!(unpack(pack(&od.into())).order, od);
        assert_eq!(from_indices(&to_indices(&od.into())).map(|l| l.order), Some(od));
        // The multiband compressor is 23 (ADR 0056), and it loads from a saved board.
        assert_eq!(Pedal::from_index(23), Some(Multiband));
        let multiband: Order = [Multiband, Cab, Nam, Freeze, Merge, Split, Wah];
        assert_eq!(unpack(pack(&multiband.into())).order, multiband);
        assert_eq!(from_indices(&[23, 20, 19, 16, 18, 17, 15]).map(|l| l.order), Some(multiband));
        let di: Order = [Di, Crush, Cab, Nam, Freeze, Merge, Split];
        assert_eq!(unpack(pack(&di.into())).order, di);
        assert_eq!(Pedal::from_index(22), Some(Di));
        assert_eq!(Pedal::from_index(24), Some(Pitch));
        // The shifter's number loads in a saved board, on path A and on path B.
        assert!(from_indices(&[24u8, 1, 2, 3, 4, 5, 6]).is_some());
        assert!(from_indices(&[2u8, 24 + 32, 1, 2, 3, 4, 5, 6]).is_some());
        let split: Order = [Comp, Split, Drive, Oct, Merge, Eq, Delay];
        assert_eq!(unpack(pack(&split.into())).order, split);
    }

    #[test]
    fn moving_a_pedal_shifts_the_ones_between() {
        let moved_order = |from, to| moved(&DEFAULT_ORDER.into(), from, to).order;
        assert_eq!(moved_order(6, 0), [Eq, Comp, Oct, Drive, Filter, Chorus, Delay]);
        assert_eq!(moved_order(0, 2), [Oct, Drive, Comp, Filter, Chorus, Delay, Eq]);
        assert_eq!(moved_order(3, 3), DEFAULT_ORDER);
    }

    #[test]
    fn a_moved_effect_keeps_its_path() {
        let mut layout: Layout = DEFAULT_ORDER.into();
        layout.path_b[6] = true;
        let m = moved(&layout, 6, 0);
        assert_eq!(m.order[0], Eq);
        assert!(m.path_b[0]);
        assert!(m.path_b.iter().skip(1).all(|&b| !b));
    }

    #[test]
    fn choosing_an_effect_swaps_it_in_and_never_doubles_one() {
        let with_order = |slot, pedal| with(&DEFAULT_ORDER.into(), slot, pedal).order;
        // A new effect replaces the one in the slot.
        assert_eq!(with_order(0, Tuner), [Tuner, Oct, Drive, Filter, Chorus, Delay, Eq]);
        // One already on the board trades places.
        assert_eq!(with_order(0, Eq), [Eq, Oct, Drive, Filter, Chorus, Delay, Comp]);
        assert_eq!(with_order(2, Drive), DEFAULT_ORDER);
    }

    #[test]
    fn a_new_effect_takes_the_path_of_its_slot() {
        let mut layout: Layout = [Comp, Split, Drive, Merge, Eq, Delay, Oct].into();
        layout.path_b[2] = true;
        let put = with(&layout, 2, Tuner);
        assert_eq!(put.order[2], Tuner);
        assert!(put.path_b[2]);
        // A trade swaps the two effects with their paths.
        let traded = with(&layout, 4, Drive);
        assert_eq!(traded.order[2], Eq);
        assert_eq!(traded.order[4], Drive);
        assert!(traded.path_b[4] && !traded.path_b[2]);
    }

    #[test]
    fn toggling_a_slot_moves_its_effect_to_the_other_path() {
        let layout: Layout = [Comp, Split, Drive, Merge, Eq, Delay, Oct].into();
        let t = toggled(&layout, 2);
        assert!(t.path_b[2]);
        assert_eq!(toggled(&t, 2), layout);
    }

    #[test]
    fn a_bad_saved_board_loads_as_the_default() {
        let chain = ChainOrder::default();
        PersistentField::set(&chain, vec![7, 8, 9, 10, 14, 15, 16]);
        assert_eq!(chain.get()[0], Tuner);
        for bad in [vec![0, 0, 1, 2, 3, 4, 5], vec![0, 1, 2], vec![0, 1, 2, 3, 4, 5, 31], vec![2, 0, 1, 2, 3, 4, 5, 6, 7]] {
            PersistentField::set(&chain, bad.clone());
            assert_eq!(chain.layout(), Layout::default(), "{bad:?}");
        }
    }

    #[test]
    fn a_board_saved_by_v0_3_0_loads_as_one_straight_path() {
        // Seven indices, no version and no paths: what PR 6 and earlier wrote.
        let chain = ChainOrder::default();
        PersistentField::set(&chain, vec![6, 0, 1, 2, 3, 4, 5]);
        let layout = chain.layout();
        assert_eq!(layout.order, [Eq, Comp, Oct, Drive, Filter, Chorus, Delay]);
        assert_eq!(layout.path_b, [false; SLOTS]);
        assert!(paths_of(&layout.order).is_none());
    }

    #[test]
    fn the_saved_form_is_the_list_of_indices() {
        let chain = ChainOrder::default();
        chain.set(&moved(&DEFAULT_ORDER.into(), 6, 0).order);
        assert_eq!(chain.map(|v| v.clone()), vec![6, 0, 1, 2, 3, 4, 5]);
    }

    #[test]
    fn a_board_with_paths_saves_in_version_2_and_loads_back() {
        let split: Layout = [Comp, Split, Drive, Oct, Merge, Eq, Delay].into();
        let layout = toggled(&toggled(&split, 2), 3);
        let saved = to_indices(&layout);
        assert_eq!(saved, vec![2, 0, 17, 2 + 32, 1 + 32, 18, 6, 5]);
        assert_eq!(from_indices(&saved), Some(layout));
        // Every board with no path B saves exactly as before.
        assert_eq!(to_indices(&split), vec![0, 17, 2, 1, 18, 6, 5]);
    }

    #[test]
    fn split_and_merge_find_their_paths() {
        assert_eq!(paths_of(&[Comp, Split, Drive, Merge, Eq, Delay, Oct]), Some((1, Some(3))));
        assert_eq!(paths_of(&[Comp, Split, Drive, Eq, Delay, Oct, Tuner]), Some((1, None)));
        // A Merge before the Split does nothing, and there's no path.
        assert_eq!(paths_of(&[Merge, Comp, Split, Drive, Eq, Delay, Oct]), Some((2, None)));
        assert_eq!(paths_of(&DEFAULT_ORDER), None);
    }
}
