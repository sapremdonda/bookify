//! Page ↔ spread mapping.
//!
//! A physical book opened flat shows two pages. We follow the usual print convention:
//! the first PDF page (index 0) is a *recto* and sits alone on the right of the first
//! spread, with the inside of the front cover on the left. After that, even spreads
//! pair `(odd, even)` indices:
//!
//! ```text
//! spread 0:  [ cover-inside | p0 ]
//! spread 1:  [ p1           | p2 ]
//! spread 2:  [ p3           | p4 ]
//! ...
//! last:      [ p(n-1)       | back-cover-inside ]   (when n is even)
//! ```
//!
//! Turning *forward* from spread `k` lifts the sheet whose front is `right(k)` and
//! whose back is `left(k + 1)`.

/// Which pages are visible on a spread. `None` means "blank / inside of cover".
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Spread {
    pub index: usize,
    pub left: Option<u32>,
    pub right: Option<u32>,
}

/// Layout of a document with `page_count` pages as a sequence of spreads.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SpreadLayout {
    page_count: u32,
}

impl SpreadLayout {
    pub fn new(page_count: u32) -> Self {
        Self { page_count }
    }

    pub fn page_count(&self) -> u32 {
        self.page_count
    }

    /// Number of spreads (always at least one, even for an empty document).
    pub fn spread_count(&self) -> usize {
        (self.page_count as usize / 2) + 1
    }

    pub fn last_spread(&self) -> usize {
        self.spread_count() - 1
    }

    fn page(&self, idx: i64) -> Option<u32> {
        (idx >= 0 && idx < self.page_count as i64).then_some(idx as u32)
    }

    /// Pages shown on spread `index` (clamped to the valid range).
    pub fn spread(&self, index: usize) -> Spread {
        let index = index.min(self.last_spread());
        let right = 2 * index as i64;
        Spread {
            index,
            left: self.page(right - 1),
            right: self.page(right),
        }
    }

    /// The spread that shows `page`.
    pub fn spread_of_page(&self, page: u32) -> usize {
        let page = page.min(self.page_count.saturating_sub(1));
        (page as usize).div_ceil(2)
    }

    /// Front/back of the sheet lifted when turning forward from `spread`:
    /// `(front = right(spread), back = left(spread + 1))`. `None` if already at the end.
    pub fn forward_sheet(&self, spread: usize) -> Option<(Option<u32>, Option<u32>)> {
        (spread < self.last_spread())
            .then(|| (self.spread(spread).right, self.spread(spread + 1).left))
    }

    /// Fraction of the book that lies on the left-hand stack at `spread` (0 = closed on
    /// the front cover, 1 = finished). Used to size the page-block thickness on each side.
    pub fn left_fraction(&self, spread: usize) -> f32 {
        if self.last_spread() == 0 {
            return 0.5;
        }
        spread.min(self.last_spread()) as f32 / self.last_spread() as f32
    }

    /// The page number we persist as "reading progress" for a spread: the left page if
    /// there is one, otherwise the right page.
    pub fn progress_page(&self, spread: usize) -> u32 {
        let s = self.spread(spread);
        s.left.or(s.right).unwrap_or(0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn first_spread_has_page_zero_on_the_right() {
        let l = SpreadLayout::new(10);
        assert_eq!(
            l.spread(0),
            Spread {
                index: 0,
                left: None,
                right: Some(0)
            }
        );
        assert_eq!(
            l.spread(1),
            Spread {
                index: 1,
                left: Some(1),
                right: Some(2)
            }
        );
    }

    #[test]
    fn last_spread_even_and_odd_counts() {
        let even = SpreadLayout::new(10);
        assert_eq!(even.spread_count(), 6);
        assert_eq!(
            even.spread(5),
            Spread {
                index: 5,
                left: Some(9),
                right: None
            }
        );

        let odd = SpreadLayout::new(9);
        assert_eq!(odd.spread_count(), 5);
        assert_eq!(
            odd.spread(4),
            Spread {
                index: 4,
                left: Some(7),
                right: Some(8)
            }
        );
    }

    #[test]
    fn page_to_spread_roundtrip() {
        let l = SpreadLayout::new(37);
        for p in 0..37 {
            let s = l.spread(l.spread_of_page(p));
            assert!(
                s.left == Some(p) || s.right == Some(p),
                "page {p} not on {s:?}"
            );
        }
    }

    #[test]
    fn forward_sheet_pairs_right_with_next_left() {
        let l = SpreadLayout::new(6);
        assert_eq!(l.forward_sheet(0), Some((Some(0), Some(1))));
        assert_eq!(l.forward_sheet(2), Some((Some(4), Some(5))));
        assert_eq!(l.forward_sheet(3), None);
    }

    #[test]
    fn clamps_out_of_range() {
        let l = SpreadLayout::new(4);
        assert_eq!(l.spread(99).index, l.last_spread());
        assert_eq!(l.spread_of_page(1000), l.spread_of_page(3));
        assert_eq!(
            SpreadLayout::new(0).spread(0),
            Spread {
                index: 0,
                left: None,
                right: None
            }
        );
    }
}
