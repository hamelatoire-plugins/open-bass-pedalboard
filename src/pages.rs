//! Which part of the board the editor shows (ADR 0023). A board with no Split is one page, the
//! whole chain. A board with a Split has three pages: the main path (the pedals before the
//! Split, the Split and Merge, and the pedals after the Merge), and path A and path B, the
//! pedals between the Split and the Merge on each path. The overview strip above the pages
//! shows the whole chain at once. Only the editor reads the page, but it's saved with the
//! session, so it's kept in an atomic like the order and the widths.

use crate::chain::{paths_of, Layout, SLOTS};
use nice_plug::params::persist::PersistentField;
use std::sync::atomic::{AtomicU8, Ordering};

/// The most pedals in one row of a page (the widths of a row never go under 140 pixels, ADR 0014).
pub const PER_ROW: usize = 4;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Page {
    Main,
    A,
    B,
}

/// Which page the pedal in `slot` is on. Only a board with a Split has pages other than the
/// main one; the Split and the Merge themselves are on the main page.
pub fn page_of(layout: &Layout, slot: usize) -> Page {
    match paths_of(&layout.order) {
        Some((split, merge)) if slot > split && merge.is_none_or(|m| slot < m) => {
            if layout.path_b[slot] {
                Page::B
            } else {
                Page::A
            }
        }
        _ => Page::Main,
    }
}

/// The page to show: the one the player last chose, but always the main page on a board with
/// no Split, where the other two don't exist.
pub fn shown(layout: &Layout, chosen: Page) -> Page {
    match paths_of(&layout.order) {
        Some(_) => chosen,
        None => Page::Main,
    }
}

/// The slots on a page, in signal order.
pub fn slots_of(layout: &Layout, page: Page) -> Vec<usize> {
    (0..SLOTS).filter(|&slot| page_of(layout, slot) == page).collect()
}

/// A page's slots in rows of at most `PER_ROW`, in signal order.
pub fn rows_of(slots: &[usize]) -> Vec<Vec<usize>> {
    slots.chunks(PER_ROW).map(|row| row.to_vec()).collect()
}

/// The page the editor shows, saved with the session as `main`, `a` or `b`. Anything else
/// loads as the main page.
pub struct BoardPage(AtomicU8);

impl Default for BoardPage {
    fn default() -> Self {
        Self(AtomicU8::new(0))
    }
}

impl BoardPage {
    pub fn get(&self) -> Page {
        match self.0.load(Ordering::Relaxed) {
            1 => Page::A,
            2 => Page::B,
            _ => Page::Main,
        }
    }

    pub fn set(&self, page: Page) {
        let value = match page {
            Page::Main => 0,
            Page::A => 1,
            Page::B => 2,
        };
        self.0.store(value, Ordering::Relaxed);
    }
}

impl<'a> PersistentField<'a, String> for BoardPage {
    fn set(&self, new_value: String) {
        let page = match new_value.as_str() {
            "a" => Page::A,
            "b" => Page::B,
            _ => Page::Main,
        };
        BoardPage::set(self, page);
    }

    fn map<F, R>(&self, f: F) -> R
    where
        F: Fn(&String) -> R,
    {
        let name = match self.get() {
            Page::Main => "main",
            Page::A => "a",
            Page::B => "b",
        };
        f(&name.to_owned())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::chain::{moved, toggled, Pedal};

    fn split_board() -> Layout {
        // Compressor, Split, Drive, Chorus, Merge, Delay, EQ.
        let order = [Pedal::Comp, Pedal::Split, Pedal::Drive, Pedal::Chorus, Pedal::Merge, Pedal::Delay, Pedal::Eq];
        Layout::from(order)
    }

    #[test]
    fn a_board_without_a_split_is_one_main_page() {
        let layout = Layout::default();
        assert_eq!(slots_of(&layout, Page::Main), vec![0, 1, 2, 3, 4, 5, 6]);
        assert!(slots_of(&layout, Page::A).is_empty());
        // The main page's rows are the two rows of the board, four and three (ADR 0014).
        assert_eq!(rows_of(&slots_of(&layout, Page::Main)), vec![vec![0, 1, 2, 3], vec![4, 5, 6]]);
        assert_eq!(shown(&layout, Page::B), Page::Main);
    }

    #[test]
    fn a_split_puts_the_pedals_between_the_split_and_merge_on_their_path() {
        let layout = split_board();
        assert_eq!(page_of(&layout, 0), Page::Main);
        assert_eq!(page_of(&layout, 1), Page::Main, "the Split is on the main page");
        assert_eq!(page_of(&layout, 2), Page::A);
        assert_eq!(page_of(&layout, 3), Page::A);
        assert_eq!(page_of(&layout, 4), Page::Main, "the Merge is on the main page");
        assert_eq!(slots_of(&layout, Page::Main), vec![0, 1, 4, 5, 6]);
        assert_eq!(slots_of(&layout, Page::A), vec![2, 3]);
        assert!(slots_of(&layout, Page::B).is_empty());
        assert_eq!(rows_of(&slots_of(&layout, Page::Main)), vec![vec![0, 1, 4, 5], vec![6]]);
    }

    #[test]
    fn moving_an_effect_to_path_b_moves_it_to_the_b_page() {
        let layout = toggled(&split_board(), 2);
        assert_eq!(page_of(&layout, 2), Page::B);
        assert_eq!(slots_of(&layout, Page::A), vec![3]);
        assert_eq!(slots_of(&layout, Page::B), vec![2]);
    }

    #[test]
    fn a_split_with_no_merge_runs_its_lanes_to_the_end_of_the_board() {
        let order = [Pedal::Comp, Pedal::Split, Pedal::Drive, Pedal::Chorus, Pedal::Delay, Pedal::Eq, Pedal::Tuner];
        let layout = Layout::from(order);
        assert_eq!(slots_of(&layout, Page::A), vec![2, 3, 4, 5, 6]);
        assert_eq!(slots_of(&layout, Page::Main), vec![0, 1]);
    }

    #[test]
    fn a_page_the_board_does_not_have_is_shown_as_main() {
        let plain = Layout::default();
        assert_eq!(shown(&plain, Page::A), Page::Main);
        assert_eq!(shown(&split_board(), Page::A), Page::A);
    }

    #[test]
    fn reordering_a_split_board_keeps_its_pages() {
        let layout = moved(&split_board(), 2, 6);
        assert!(paths_of(&layout.order).is_some());
        assert_eq!(slots_of(&layout, Page::Main).len() + slots_of(&layout, Page::A).len() + slots_of(&layout, Page::B).len(), SLOTS);
    }

    #[test]
    fn the_page_is_saved_as_a_word_and_loads_as_main_when_unknown() {
        let page = BoardPage::default();
        assert_eq!(page.get(), Page::Main);
        for (page_value, saved) in [(Page::A, "a"), (Page::B, "b"), (Page::Main, "main")] {
            BoardPage::set(&page, page_value);
            assert_eq!(PersistentField::map(&page, |s: &String| s.clone()), saved);
        }
        PersistentField::set(&page, "b".to_owned());
        assert_eq!(page.get(), Page::B);
        PersistentField::set(&page, "nonsense".to_owned());
        assert_eq!(page.get(), Page::Main);
    }
}
