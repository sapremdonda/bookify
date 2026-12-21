//! Page text with character positions: search, text selection and highlight rectangles.

/// One character and its box on the page, normalised to 0..1 (x from the left edge,
/// y from the **top**), quantised to u16 to keep big books small in memory.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TextChar {
    pub c: char,
    rect: [u16; 4],
}

const Q: f32 = 65535.0;

impl TextChar {
    pub fn new(c: char, rect: [f32; 4]) -> Self {
        let q = |v: f32| (v.clamp(0.0, 1.0) * Q).round() as u16;
        Self {
            c,
            rect: [q(rect[0]), q(rect[1]), q(rect[2]), q(rect[3])],
        }
    }

    /// (x0, y0, x1, y1) in 0..1, y from the top.
    pub fn rect(&self) -> [f32; 4] {
        self.rect.map(|v| v as f32 / Q)
    }

    fn has_box(&self) -> bool {
        self.rect[2] > self.rect[0] && self.rect[3] > self.rect[1]
    }
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct PageText {
    pub page: u32,
    pub chars: Vec<TextChar>,
}

/// A search hit: character range on a page plus a snippet for the results list.
#[derive(Debug, Clone, PartialEq)]
pub struct SearchHit {
    pub page: u32,
    pub start: usize,
    pub end: usize,
    pub snippet: String,
}

impl PageText {
    pub fn string(&self) -> String {
        self.chars.iter().map(|c| c.c).collect()
    }

    pub fn text_range(&self, start: usize, end: usize) -> String {
        let s: String = self.chars[start.min(self.chars.len())..end.min(self.chars.len())]
            .iter()
            .map(|c| c.c)
            .collect();
        s.split_whitespace().collect::<Vec<_>>().join(" ")
    }

    /// Widen `start..end` so it doesn't cut words in half.
    pub fn expand_to_words(&self, start: usize, end: usize) -> (usize, usize) {
        let n = self.chars.len();
        let word = |i: usize| self.chars.get(i).is_some_and(|c| c.c.is_alphanumeric());
        let mut a = start.min(n);
        let mut b = end.min(n);
        while a > 0 && word(a) && word(a - 1) {
            a -= 1;
        }
        while b > a && b < n && word(b - 1) && word(b) {
            b += 1;
        }
        (a, b)
    }

    /// Case-insensitive search. Whitespace in the query matches any run of whitespace
    /// (PDF line breaks).
    pub fn find_all(&self, query: &str) -> Vec<SearchHit> {
        let words: Vec<String> = query.split_whitespace().map(str::to_lowercase).collect();
        if words.is_empty() {
            return Vec::new();
        }
        // Lower-cased chars with a map back to indices; whitespace collapsed.
        let mut norm: Vec<char> = Vec::with_capacity(self.chars.len());
        let mut idx: Vec<usize> = Vec::with_capacity(self.chars.len());
        let mut last_space = true;
        for (i, tc) in self.chars.iter().enumerate() {
            if tc.c.is_whitespace() {
                if !last_space {
                    norm.push(' ');
                    idx.push(i);
                }
                last_space = true;
            } else {
                for lc in tc.c.to_lowercase() {
                    norm.push(lc);
                    idx.push(i);
                }
                last_space = false;
            }
        }
        let needle: Vec<char> = words.join(" ").chars().collect();
        let mut hits = Vec::new();
        if needle.len() > norm.len() {
            return hits;
        }
        let mut i = 0;
        while i + needle.len() <= norm.len() {
            if norm[i..i + needle.len()] == needle[..] {
                let start = idx[i];
                let end = idx[i + needle.len() - 1] + 1;
                let a = start.saturating_sub(40);
                let b = (end + 40).min(self.chars.len());
                let mut snippet = self.text_range(a, b);
                if a > 0 {
                    snippet.insert(0, '…');
                }
                if b < self.chars.len() {
                    snippet.push('…');
                }
                hits.push(SearchHit {
                    page: self.page,
                    start,
                    end,
                    snippet,
                });
                i += needle.len();
            } else {
                i += 1;
            }
        }
        hits
    }

    /// The character closest to a point on the page (0..1 coordinates, y from top),
    /// if one is reasonably close.
    pub fn char_near(&self, x: f32, y: f32) -> Option<usize> {
        self.closest(x, y)
            .filter(|(_, d)| *d < 0.02)
            .map(|(i, _)| i)
    }

    /// The character closest to a point, however far (for extending a selection).
    pub fn char_closest(&self, x: f32, y: f32) -> Option<usize> {
        self.closest(x, y).map(|(i, _)| i)
    }

    fn closest(&self, x: f32, y: f32) -> Option<(usize, f32)> {
        let mut best: Option<(usize, f32)> = None;
        for (i, c) in self.chars.iter().enumerate() {
            if !c.has_box() {
                continue;
            }
            let r = c.rect();
            let dx = (r[0] - x).max(0.0).max(x - r[2]);
            // Vertical distance counts more, so the right line wins.
            let dy = ((r[1] - y).max(0.0).max(y - r[3])) * 3.0;
            let d = dx * dx + dy * dy;
            if best.is_none_or(|(_, bd)| d < bd) {
                best = Some((i, d));
            }
        }
        best
    }

    /// Rectangles covering chars `start..end`, merged into one box per line.
    pub fn rects_for(&self, start: usize, end: usize) -> Vec<[f32; 4]> {
        let mut out: Vec<[f32; 4]> = Vec::new();
        for c in &self.chars[start.min(self.chars.len())..end.min(self.chars.len())] {
            if !c.has_box() {
                continue;
            }
            let r = c.rect();
            match out.last_mut() {
                // Same line: vertical overlap and continuing to the right.
                Some(l) if r[1] < l[3] && r[3] > l[1] && r[0] >= l[0] - 0.01 => {
                    l[0] = l[0].min(r[0]);
                    l[1] = l[1].min(r[1]);
                    l[2] = l[2].max(r[2]);
                    l[3] = l[3].max(r[3]);
                }
                _ => out.push(r),
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Lays out `lines` on a page: each char 0.01 wide, lines 0.05 apart.
    fn page(lines: &[&str]) -> PageText {
        let mut chars = Vec::new();
        for (li, line) in lines.iter().enumerate() {
            let y = 0.1 + li as f32 * 0.05;
            for (ci, c) in line.chars().enumerate() {
                let x = 0.1 + ci as f32 * 0.01;
                chars.push(TextChar::new(c, [x, y, x + 0.009, y + 0.02]));
            }
            chars.push(TextChar::new('\n', [0.0; 4]));
        }
        PageText { page: 3, chars }
    }

    #[test]
    fn search_is_case_insensitive_and_spans_lines() {
        let p = page(&["The quick brown", "fox jumps over"]);
        let hits = p.find_all("BROWN fox");
        assert_eq!(hits.len(), 1);
        assert_eq!(p.text_range(hits[0].start, hits[0].end), "brown fox");
        assert_eq!(p.find_all("o").len(), 3);
        assert!(p.find_all("cat").is_empty());
    }

    #[test]
    fn selection_rects_are_merged_per_line() {
        let p = page(&["hello world", "second line"]);
        let a = p.char_near(0.1005, 0.11).unwrap(); // 'h'
        let b = p.char_near(0.17, 0.16).unwrap(); // 'd' of "second"?
        let rects = p.rects_for(a, b + 1);
        assert_eq!(rects.len(), 2, "{rects:?}");
        assert!(rects[0][2] > 0.19, "first line fully covered");
    }

    #[test]
    fn far_points_select_nothing() {
        let p = page(&["abc"]);
        assert_eq!(p.char_near(0.9, 0.9), None);
        let words = PageText {
            page: 0,
            chars: "hello big world"
                .chars()
                .map(|c| TextChar::new(c, [0.0; 4]))
                .collect(),
        };
        assert_eq!(words.expand_to_words(2, 8), (0, 9)); // "llo bi" → "hello big"
        assert_eq!(words.expand_to_words(6, 7), (6, 9));
        assert_eq!(words.expand_to_words(14, 15), (10, 15));
    }
}
