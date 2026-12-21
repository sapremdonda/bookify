//! A small book typesetter for reflowable formats (EPUB).
//!
//! Styled paragraphs, headings and pictures are laid out on fixed-size pages (like a
//! printed paperback) and drawn with a bundled serif font, Literata (SIL Open Font
//! License, see `assets/fonts/OFL-Literata.txt`). Bold is drawn by over-striking and
//! italics by slanting the upright face, so one font file covers every style.

use std::collections::HashMap;

use ab_glyph::{point, Font, FontRef};

use crate::text::{PageText, TextChar};

/// Page size in layout units (a 2:3 paperback page).
pub const PAGE_W: f32 = 600.0;
pub const PAGE_H: f32 = 900.0;
const MARGIN_X: f32 = 62.0;
const MARGIN_TOP: f32 = 70.0;
const MARGIN_BOTTOM: f32 = 84.0;
const BODY: f32 = 17.0;
const LEADING: f32 = 1.45;
const INK: [f32; 3] = [24.0, 21.0, 18.0];

static FONT_BYTES: &[u8] = include_bytes!("../../../assets/fonts/Literata.ttf");

pub fn font() -> FontRef<'static> {
    FontRef::try_from_slice(FONT_BYTES).expect("bundled font is valid")
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Inline {
    pub bold: bool,
    pub italic: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BlockKind {
    Para,
    Heading(u8),
    /// Preformatted: line breaks kept, no justification.
    Pre,
    Quote,
    ListItem,
    /// A scene break.
    Rule,
    /// Centred text (e.g. a title page line).
    Centered,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Block {
    pub kind: BlockKind,
    pub runs: Vec<(String, Inline)>,
    /// Ids of elements that start in this block (link targets).
    pub anchors: Vec<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Item {
    Text(Block),
    /// A picture: index into the book's image list, its pixel size, anchors.
    Image {
        index: usize,
        width: u32,
        height: u32,
        anchors: Vec<String>,
    },
    /// Start a new page (each chapter starts on a fresh page).
    PageBreak,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PlacedGlyph {
    pub c: char,
    pub x: f32,
    pub baseline: f32,
    pub size: f32,
    pub advance: f32,
    pub style: Inline,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PlacedImage {
    pub index: usize,
    /// x0, y0, x1, y1 in layout units.
    pub rect: [f32; 4],
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Page {
    /// Glyphs in reading order, including spaces; a `'\n'` (zero width) ends each line.
    pub glyphs: Vec<PlacedGlyph>,
    pub images: Vec<PlacedImage>,
}

impl Page {
    fn is_empty(&self) -> bool {
        self.glyphs.is_empty() && self.images.is_empty()
    }
}

#[derive(Debug, Default)]
pub struct Layout {
    pub pages: Vec<Page>,
    /// Anchor id → page.
    pub anchors: HashMap<String, u32>,
}

struct Style {
    size: f32,
    align: Align,
    indent_left: f32,
    indent_right: f32,
    first_indent: f32,
    space_before: f32,
    space_after: f32,
    force: Inline,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Align {
    Justify,
    Left,
    Center,
}

fn style_for(kind: BlockKind, after_heading: bool) -> Style {
    let base = Style {
        size: BODY,
        align: Align::Justify,
        indent_left: 0.0,
        indent_right: 0.0,
        first_indent: if after_heading { 0.0 } else { BODY * 1.4 },
        space_before: 0.0,
        space_after: BODY * 0.15,
        force: Inline::default(),
    };
    match kind {
        BlockKind::Para => base,
        BlockKind::Heading(level) => {
            let size = BODY
                * match level {
                    1 => 1.75,
                    2 => 1.45,
                    3 => 1.25,
                    _ => 1.1,
                };
            Style {
                size,
                align: if level <= 2 {
                    Align::Center
                } else {
                    Align::Left
                },
                first_indent: 0.0,
                space_before: size * if level <= 2 { 1.6 } else { 1.0 },
                space_after: size * 0.7,
                force: Inline {
                    bold: level > 1,
                    italic: false,
                },
                ..base
            }
        }
        BlockKind::Pre => Style {
            size: BODY * 0.85,
            align: Align::Left,
            first_indent: 0.0,
            indent_left: BODY,
            space_before: BODY * 0.4,
            space_after: BODY * 0.5,
            ..base
        },
        BlockKind::Quote => Style {
            size: BODY * 0.95,
            indent_left: BODY * 1.6,
            indent_right: BODY * 1.6,
            first_indent: 0.0,
            space_before: BODY * 0.5,
            space_after: BODY * 0.6,
            ..base
        },
        BlockKind::ListItem => Style {
            align: Align::Left,
            indent_left: BODY * 1.4,
            first_indent: 0.0,
            space_after: BODY * 0.25,
            ..base
        },
        BlockKind::Rule | BlockKind::Centered => Style {
            align: Align::Center,
            first_indent: 0.0,
            space_before: BODY * 0.6,
            space_after: BODY * 0.6,
            ..base
        },
    }
}

struct Word {
    chars: Vec<(char, Inline, f32)>,
    width: f32,
}

pub struct Typesetter {
    font: FontRef<'static>,
    layout: Layout,
    page: Page,
    y: f32,
    after_heading: bool,
    advance_cache: HashMap<char, f32>,
}

impl Default for Typesetter {
    fn default() -> Self {
        Self::new()
    }
}

impl Typesetter {
    pub fn new() -> Self {
        Self {
            font: font(),
            layout: Layout::default(),
            page: Page::default(),
            y: MARGIN_TOP,
            after_heading: true,
            advance_cache: HashMap::new(),
        }
    }

    /// Advance width of `c` at size 1.
    fn advance(&mut self, c: char) -> f32 {
        if let Some(a) = self.advance_cache.get(&c) {
            return *a;
        }
        let f = &self.font;
        let id = f.glyph_id(c);
        let upm = f.units_per_em().unwrap_or(1000.0);
        let a = f.h_advance_unscaled(id) / upm;
        self.advance_cache.insert(c, a);
        a
    }

    fn new_page(&mut self) {
        if !self.page.is_empty() {
            self.layout.pages.push(std::mem::take(&mut self.page));
        }
        self.y = MARGIN_TOP;
    }

    fn bottom() -> f32 {
        PAGE_H - MARGIN_BOTTOM
    }

    fn page_index(&self) -> u32 {
        self.layout.pages.len() as u32
    }

    fn add_anchors(&mut self, anchors: &[String]) {
        let page = self.page_index();
        for a in anchors {
            self.layout.anchors.entry(a.clone()).or_insert(page);
        }
    }

    pub fn push(&mut self, item: &Item) {
        match item {
            Item::PageBreak => {
                self.new_page();
                self.after_heading = true;
            }
            Item::Image {
                index,
                width,
                height,
                anchors,
            } => self.image(*index, *width, *height, anchors),
            Item::Text(block) => self.block(block),
        }
    }

    fn image(&mut self, index: usize, width: u32, height: u32, anchors: &[String]) {
        if width == 0 || height == 0 {
            return;
        }
        let max_w = PAGE_W - 2.0 * MARGIN_X;
        let max_h = Self::bottom() - MARGIN_TOP;
        // Pixels at 96 dpi on a ~6 inch page, never bigger than the text block.
        let natural: f32 = 0.75;
        let s = (natural)
            .min(max_w / width as f32)
            .min(max_h / height as f32);
        let (w, h) = (width as f32 * s, height as f32 * s);
        if self.y + h > Self::bottom() {
            self.new_page();
        }
        self.add_anchors(anchors);
        let x0 = (PAGE_W - w) * 0.5;
        let y0 = if self.y > MARGIN_TOP {
            self.y + BODY * 0.4
        } else {
            self.y
        };
        self.page.images.push(PlacedImage {
            index,
            rect: [x0, y0, x0 + w, y0 + h],
        });
        self.y = y0 + h + BODY * 0.6;
        self.after_heading = false;
    }

    fn block(&mut self, block: &Block) {
        let mut st = style_for(block.kind, self.after_heading);
        let heading = matches!(block.kind, BlockKind::Heading(_));
        let runs: Vec<(String, Inline)> = if block.kind == BlockKind::Rule {
            vec![("*   *   *".to_owned(), Inline::default())]
        } else {
            block.runs.clone()
        };
        let text_len: usize = runs.iter().map(|(t, _)| t.trim().len()).sum();
        if text_len == 0 {
            if !block.anchors.is_empty() {
                self.add_anchors(&block.anchors);
            }
            return;
        }
        if heading && self.y > MARGIN_TOP + (Self::bottom() - MARGIN_TOP) * 0.7 {
            // Keep headings with the text that follows.
            self.new_page();
        }
        if self.y > MARGIN_TOP {
            self.y += st.space_before;
        }
        if block.kind == BlockKind::ListItem {
            st.first_indent = 0.0;
        }

        // Words (or, for preformatted text, whole lines split on '\n').
        let size = st.size;
        let mut lines_src: Vec<Vec<Word>> = vec![Vec::new()];
        let mut cur = Word {
            chars: Vec::new(),
            width: 0.0,
        };
        let flush = |cur: &mut Word, lines: &mut Vec<Vec<Word>>| {
            if !cur.chars.is_empty() {
                lines.last_mut().expect("one line").push(std::mem::replace(
                    cur,
                    Word {
                        chars: Vec::new(),
                        width: 0.0,
                    },
                ));
            }
        };
        if block.kind == BlockKind::ListItem {
            let w = self.advance('•') * size;
            cur.chars.push(('•', Inline::default(), w));
            cur.width += w;
            flush(&mut cur, &mut lines_src);
        }
        for (text, inl) in &runs {
            let style = Inline {
                bold: inl.bold || st.force.bold,
                italic: inl.italic || st.force.italic,
            };
            for c in text.chars() {
                if c == '\n' && block.kind == BlockKind::Pre {
                    flush(&mut cur, &mut lines_src);
                    lines_src.push(Vec::new());
                } else if c.is_whitespace() {
                    flush(&mut cur, &mut lines_src);
                } else {
                    let mut a = self.advance(c) * size;
                    if style.bold {
                        a += size * 0.02;
                    }
                    cur.chars.push((c, style, a));
                    cur.width += a;
                }
            }
        }
        flush(&mut cur, &mut lines_src);

        let space = self.advance(' ') * size;
        let line_h = size * LEADING;
        let left = MARGIN_X + st.indent_left;
        let avail_all = PAGE_W - 2.0 * MARGIN_X - st.indent_left - st.indent_right;
        let mut first_line = true;
        for words in lines_src {
            let mut i = 0;
            if words.is_empty() && block.kind == BlockKind::Pre {
                self.y += line_h;
                continue;
            }
            while i < words.len() {
                let indent = if first_line { st.first_indent } else { 0.0 };
                let avail = avail_all - indent;
                // Fill a line.
                let mut j = i;
                let mut natural = 0.0;
                while j < words.len() {
                    let add = words[j].width + if j > i { space } else { 0.0 };
                    if j > i && natural + add > avail {
                        break;
                    }
                    natural += add;
                    j += 1;
                }
                let last_line = j >= words.len();
                let gaps = (j - i).saturating_sub(1) as f32;
                let mut gap = space;
                let mut x = left + indent;
                match st.align {
                    Align::Justify if !last_line && gaps > 0.0 => {
                        let extra = (avail - natural) / gaps;
                        if extra < size * 0.9 {
                            gap += extra;
                        }
                    }
                    Align::Center => x += ((avail - natural) * 0.5).max(0.0),
                    _ => {}
                }
                if self.y + line_h > Self::bottom() + size * 0.3 {
                    self.new_page();
                }
                if first_line {
                    self.add_anchors(&block.anchors);
                }
                let baseline = self.y + size * 1.05;
                for (k, word) in words[i..j].iter().enumerate() {
                    if k > 0 {
                        self.page.glyphs.push(PlacedGlyph {
                            c: ' ',
                            x,
                            baseline,
                            size,
                            advance: gap,
                            style: Inline::default(),
                        });
                        x += gap;
                    }
                    // A word wider than the line is squeezed rather than overflowing.
                    let squeeze = if word.width > avail {
                        avail / word.width
                    } else {
                        1.0
                    };
                    for &(c, style, a) in &word.chars {
                        self.page.glyphs.push(PlacedGlyph {
                            c,
                            x,
                            baseline,
                            size: size * squeeze.max(0.5),
                            advance: a * squeeze,
                            style,
                        });
                        x += a * squeeze;
                    }
                }
                self.page.glyphs.push(PlacedGlyph {
                    c: '\n',
                    x,
                    baseline,
                    size,
                    advance: 0.0,
                    style: Inline::default(),
                });
                self.y += line_h;
                first_line = false;
                i = j;
            }
        }
        self.y += st.space_after;
        self.after_heading = heading;
    }

    pub fn finish(mut self) -> Layout {
        self.new_page();
        if self.layout.pages.is_empty() {
            self.layout.pages.push(Page::default());
        }
        self.layout
    }
}

/// Lay out a whole book.
pub fn layout(items: &[Item]) -> Layout {
    let mut t = Typesetter::new();
    for item in items {
        t.push(item);
    }
    t.finish()
}

/// Text of a laid-out page with character boxes, for search and highlighting.
pub fn page_text(page_no: u32, page: &Page) -> PageText {
    let chars = page
        .glyphs
        .iter()
        .map(|g| {
            if g.c == '\n' {
                return TextChar::new('\n', [0.0; 4]);
            }
            let top = g.baseline - g.size * 0.95;
            let bottom = g.baseline + g.size * 0.28;
            TextChar::new(
                g.c,
                [
                    g.x / PAGE_W,
                    top / PAGE_H,
                    (g.x + g.advance) / PAGE_W,
                    bottom / PAGE_H,
                ],
            )
        })
        .collect();
    PageText {
        page: page_no,
        chars,
    }
}

/// An RGBA picture to place on a page.
pub struct Picture<'a> {
    pub width: u32,
    pub height: u32,
    pub rgba: &'a [u8],
}

/// Draw a page `height_px` tall. `picture(index)` supplies decoded images.
pub fn render<'p>(
    font: &FontRef<'_>,
    page: &Page,
    page_no: u32,
    height_px: u32,
    mut picture: impl FnMut(usize) -> Option<Picture<'p>>,
) -> (u32, u32, Vec<u8>) {
    let scale = height_px as f32 / PAGE_H;
    let w = (PAGE_W * scale).round() as u32;
    let h = height_px;
    let mut px = vec![255u8; (w * h * 4) as usize];

    for img in &page.images {
        let Some(pic) = picture(img.index) else {
            continue;
        };
        let [x0, y0, x1, y1] = img.rect.map(|v| v * scale);
        blit_scaled(&mut px, w, h, &pic, x0, y0, x1 - x0, y1 - y0);
    }

    // ab_glyph scales by the font's full height (ascent − descent), not its em size.
    let upm = font.units_per_em().unwrap_or(1000.0);
    let em_to_scale = (font.ascent_unscaled() - font.descent_unscaled()) / upm;
    let mut draw = |c: char, x: f32, baseline: f32, size: f32, style: Inline| {
        let id = font.glyph_id(c);
        let em_px = size * scale;
        let px_size = em_px * em_to_scale;
        let passes: &[f32] = if style.bold { &[0.0, 0.045] } else { &[0.0] };
        for dx in passes {
            let glyph = id
                .with_scale_and_position(px_size, point(x * scale + dx * em_px, baseline * scale));
            let Some(outlined) = font.outline_glyph(glyph) else {
                continue;
            };
            let b = outlined.px_bounds();
            let base_px = baseline * scale;
            outlined.draw(|gx, gy, cov| {
                let py = b.min.y + gy as f32;
                let shear = if style.italic {
                    (base_px - py) * 0.2
                } else {
                    0.0
                };
                let xx = (b.min.x + gx as f32 + shear).round() as i64;
                let yy = py as i64;
                if xx < 0 || yy < 0 || xx >= w as i64 || yy >= h as i64 {
                    return;
                }
                let i = ((yy as u32 * w + xx as u32) * 4) as usize;
                let a = cov.clamp(0.0, 1.0);
                for (ch, ink) in px[i..i + 3].iter_mut().zip(INK) {
                    *ch = (*ch as f32 * (1.0 - a) + ink * a).round() as u8;
                }
            });
        }
    };
    for g in &page.glyphs {
        if !g.c.is_whitespace() {
            draw(g.c, g.x, g.baseline, g.size, g.style);
        }
    }
    // Folio (page number) at the foot of the page.
    let folio = (page_no + 1).to_string();
    let fs = BODY * 0.75;
    let width: f32 = folio
        .chars()
        .map(|c| font.h_advance_unscaled(font.glyph_id(c)) / upm * fs)
        .sum();
    let mut x = (PAGE_W - width) * 0.5;
    for c in folio.chars() {
        draw(c, x, PAGE_H - MARGIN_BOTTOM * 0.45, fs, Inline::default());
        x += font.h_advance_unscaled(font.glyph_id(c)) / upm * fs;
    }
    (w, h, px)
}

/// Bilinear-ish (box-filtered) scaling of `pic` into the target rectangle.
#[allow(clippy::too_many_arguments)]
fn blit_scaled(
    px: &mut [u8],
    w: u32,
    h: u32,
    pic: &Picture<'_>,
    x0: f32,
    y0: f32,
    dw: f32,
    dh: f32,
) {
    if dw < 1.0 || dh < 1.0 || pic.width == 0 || pic.height == 0 {
        return;
    }
    let Some(src) = image::RgbaImage::from_raw(pic.width, pic.height, pic.rgba.to_vec()) else {
        return;
    };
    let resized = image::imageops::resize(
        &src,
        dw.round() as u32,
        dh.round() as u32,
        image::imageops::FilterType::Triangle,
    );
    let ox = x0.round() as i64;
    let oy = y0.round() as i64;
    for (x, y, p) in resized.enumerate_pixels() {
        let (xx, yy) = (ox + x as i64, oy + y as i64);
        if xx < 0 || yy < 0 || xx >= w as i64 || yy >= h as i64 {
            continue;
        }
        let i = ((yy as u32 * w + xx as u32) * 4) as usize;
        let a = p[3] as f32 / 255.0;
        for c in 0..3 {
            px[i + c] = (px[i + c] as f32 * (1.0 - a) + p[c] as f32 * a).round() as u8;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn para(text: &str) -> Item {
        Item::Text(Block {
            kind: BlockKind::Para,
            runs: vec![(text.to_owned(), Inline::default())],
            anchors: Vec::new(),
        })
    }

    #[test]
    fn long_text_flows_onto_more_pages_and_justifies() {
        let words = "the quick brown fox jumps over the lazy dog ".repeat(400);
        let items = vec![
            Item::Text(Block {
                kind: BlockKind::Heading(1),
                runs: vec![("Chapter One".into(), Inline::default())],
                anchors: vec!["ch1".into()],
            }),
            para(&words),
            Item::PageBreak,
            Item::Text(Block {
                kind: BlockKind::Heading(1),
                runs: vec![("Chapter Two".into(), Inline::default())],
                anchors: vec!["ch2".into()],
            }),
        ];
        let l = layout(&items);
        assert!(l.pages.len() >= 3, "pages: {}", l.pages.len());
        assert_eq!(l.anchors["ch1"], 0);
        assert_eq!(l.anchors["ch2"] as usize, l.pages.len() - 1);
        // Every glyph stays inside the page.
        for p in &l.pages {
            for g in &p.glyphs {
                assert!(
                    g.x >= MARGIN_X - 0.01 && g.x + g.advance <= PAGE_W - MARGIN_X + 0.5,
                    "{g:?}"
                );
                assert!(g.baseline <= PAGE_H - MARGIN_BOTTOM + BODY * 2.0);
            }
        }
        // Justified: full lines of the first page end at the right margin.
        let t = page_text(1, &l.pages[1]);
        assert!(t.string().contains("quick brown fox"));
        let ends: Vec<f32> = l.pages[1]
            .glyphs
            .windows(2)
            .filter(|w| w[1].c == '\n')
            .map(|w| w[0].x + w[0].advance)
            .collect();
        assert!(
            ends.iter()
                .take(5)
                .all(|e| (e - (PAGE_W - MARGIN_X)).abs() < 1.0),
            "{ends:?}"
        );
    }

    #[test]
    fn renders_ink_on_white() {
        let l = layout(&[para("Hello, world.")]);
        let (w, h, px) = render(&font(), &l.pages[0], 0, 900, |_| None);
        assert_eq!((w, h), (600, 900));
        let dark = px.chunks(4).filter(|p| p[0] < 128).count();
        assert!(dark > 30, "some ink drawn: {dark}");
        assert!(dark < (w * h) as usize / 10);
    }

    #[test]
    fn images_fit_the_page() {
        let l = layout(&[Item::Image {
            index: 0,
            width: 3000,
            height: 4000,
            anchors: vec![],
        }]);
        let r = l.pages[0].images[0].rect;
        assert!(r[3] <= PAGE_H - MARGIN_BOTTOM + 0.1 && r[0] >= MARGIN_X - 0.1);
        let pic = vec![0u8; 4 * 4 * 4];
        let (_, _, px) = render(&font(), &l.pages[0], 0, 300, |_| {
            Some(Picture {
                width: 4,
                height: 4,
                rgba: &pic,
            })
        });
        // Transparent black picture: page stays white.
        assert!(px.chunks(4).filter(|p| p[0] < 200).count() < 50);
    }
}
