//! Highlights, search hits, text selection and sticky notes → page marks; and exporting
//! notes & highlights to Markdown or Word.

use std::collections::HashMap;
use std::io::Write;
use std::path::Path;
use std::sync::Arc;

use book_state::Highlight;
use pdf_loader::{PageText, SearchHit};
use render_3d::{MarkKind, PageMark};

/// Highlighter colours: yellow, green, blue, pink.
pub use ui_hud::HIGHLIGHT_COLORS as PALETTE;

pub const SEARCH_COLOR: [f32; 3] = [1.0, 0.6, 0.22];
pub const SELECTION_COLOR: [f32; 3] = [0.35, 0.6, 1.0];
pub const STICKY_COLOR: [f32; 3] = [1.0, 0.86, 0.38];

/// Where a page's sticky note sits (top-right margin).
pub const STICKY_RECT: [f32; 4] = [0.7, 0.025, 0.93, 0.15];

/// Text being selected with the highlighter.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Selection {
    pub page: u32,
    pub anchor: usize,
    pub head: usize,
}

impl Selection {
    pub fn range(&self) -> (usize, usize) {
        (self.anchor.min(self.head), self.anchor.max(self.head) + 1)
    }
}

/// Build every page's marks for this frame.
pub fn build_marks(
    text: &HashMap<u32, Arc<PageText>>,
    highlights: &[Highlight],
    search: &[SearchHit],
    selection: Option<Selection>,
    note_pages: impl IntoIterator<Item = u32>,
    wanted: impl Fn(u32) -> bool,
) -> HashMap<u32, Vec<PageMark>> {
    let mut marks: HashMap<u32, Vec<PageMark>> = HashMap::new();
    let mut add = |page: u32, rects: Vec<[f32; 4]>, color: [f32; 3], kind: MarkKind| {
        if !wanted(page) {
            return;
        }
        let v = marks.entry(page).or_default();
        v.extend(rects.into_iter().map(|rect| PageMark { rect, color, kind }));
    };
    for h in highlights.iter().filter(|h| wanted(h.page)) {
        if let Some(t) = text.get(&h.page) {
            let color = PALETTE[(h.color as usize) % PALETTE.len()].0;
            add(
                h.page,
                t.rects_for(h.start as usize, h.end as usize),
                color,
                MarkKind::Highlight,
            );
        }
    }
    for hit in search.iter().filter(|h| wanted(h.page)) {
        if let Some(t) = text.get(&hit.page) {
            add(
                hit.page,
                t.rects_for(hit.start, hit.end),
                SEARCH_COLOR,
                MarkKind::Search,
            );
        }
    }
    if let Some(sel) = selection {
        if let Some(t) = text.get(&sel.page) {
            let (a, b) = sel.range();
            add(
                sel.page,
                t.rects_for(a, b),
                SELECTION_COLOR,
                MarkKind::Selection,
            );
        }
    }
    for page in note_pages {
        add(page, vec![STICKY_RECT], STICKY_COLOR, MarkKind::Sticky);
    }
    marks
}

pub fn is_on_sticky(u: f32, v: f32) -> bool {
    let r = STICKY_RECT;
    u >= r[0] && u <= r[2] && v >= r[1] && v <= r[3]
}

/// What gets exported: per page, highlights (with their notes) and the page note.
pub struct ExportData<'a> {
    pub title: &'a str,
    pub highlights: &'a [Highlight],
    pub notes: &'a [(u32, String)],
}

impl ExportData<'_> {
    fn pages(&self) -> Vec<u32> {
        let mut pages: Vec<u32> = self
            .highlights
            .iter()
            .map(|h| h.page)
            .chain(self.notes.iter().map(|(p, _)| *p))
            .collect();
        pages.sort_unstable();
        pages.dedup();
        pages
    }

    fn page_note(&self, page: u32) -> Option<&str> {
        self.notes
            .iter()
            .find(|(p, _)| *p == page)
            .map(|(_, n)| n.as_str())
    }
}

pub fn to_markdown(d: &ExportData<'_>) -> String {
    let mut out = format!(
        "# {}\n\n_Notes and highlights exported from Bookify._\n",
        d.title
    );
    for page in d.pages() {
        out.push_str(&format!("\n## Page {}\n\n", page + 1));
        for h in d.highlights.iter().filter(|h| h.page == page) {
            out.push_str(&format!("> {}\n", h.text.replace('\n', " ")));
            if !h.note.is_empty() {
                out.push_str(&format!("\n{}\n", h.note));
            }
            out.push('\n');
        }
        if let Some(n) = d.page_note(page) {
            out.push_str(&format!("**Note:** {}\n\n", n.replace('\n', "  \n")));
        }
    }
    out
}

pub fn to_docx(d: &ExportData<'_>, path: &Path) -> Result<(), String> {
    use docx_rs::{Docx, Paragraph, Run};
    let mut doc = Docx::new()
        .add_paragraph(Paragraph::new().add_run(Run::new().add_text(d.title).bold().size(40)))
        .add_paragraph(
            Paragraph::new().add_run(
                Run::new()
                    .add_text("Notes and highlights exported from Bookify.")
                    .italic()
                    .size(20),
            ),
        );
    for page in d.pages() {
        doc = doc.add_paragraph(
            Paragraph::new().add_run(
                Run::new()
                    .add_text(format!("Page {}", page + 1))
                    .bold()
                    .size(30),
            ),
        );
        for h in d.highlights.iter().filter(|h| h.page == page) {
            doc = doc.add_paragraph(
                Paragraph::new()
                    .indent(Some(567), None, None, None)
                    .add_run(Run::new().add_text(format!("“{}”", h.text)).italic()),
            );
            if !h.note.is_empty() {
                doc = doc.add_paragraph(
                    Paragraph::new()
                        .indent(Some(567), None, None, None)
                        .add_run(Run::new().add_text(&h.note)),
                );
            }
        }
        if let Some(n) = d.page_note(page) {
            doc = doc.add_paragraph(
                Paragraph::new()
                    .add_run(Run::new().add_text("Note: ").bold())
                    .add_run(Run::new().add_text(n)),
            );
        }
    }
    let file = std::fs::File::create(path).map_err(|e| e.to_string())?;
    doc.build().pack(file).map_err(|e| e.to_string())
}

pub fn write_markdown(d: &ExportData<'_>, path: &Path) -> Result<(), String> {
    let mut f = std::fs::File::create(path).map_err(|e| e.to_string())?;
    f.write_all(to_markdown(d).as_bytes())
        .map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use pdf_loader::TextChar;

    fn hl(page: u32, text: &str, note: &str) -> Highlight {
        Highlight {
            id: 1,
            page,
            start: 0,
            end: 3,
            text: text.into(),
            color: 1,
            note: note.into(),
            created_at: 0,
        }
    }

    #[test]
    fn marks_cover_highlights_search_selection_and_notes() {
        let chars = "abcdef"
            .chars()
            .enumerate()
            .map(|(i, c)| {
                TextChar::new(
                    c,
                    [0.1 + i as f32 * 0.01, 0.1, 0.109 + i as f32 * 0.01, 0.12],
                )
            })
            .collect();
        let mut text = HashMap::new();
        text.insert(2, Arc::new(PageText { page: 2, chars }));
        let search = vec![SearchHit {
            page: 2,
            start: 3,
            end: 5,
            snippet: String::new(),
        }];
        let sel = Selection {
            page: 2,
            anchor: 5,
            head: 4,
        };
        let marks = build_marks(
            &text,
            &[hl(2, "abc", "")],
            &search,
            Some(sel),
            [2, 7, 9],
            |p| p != 9,
        );
        let kinds: Vec<MarkKind> = marks[&2].iter().map(|m| m.kind).collect();
        assert_eq!(
            kinds,
            [
                MarkKind::Highlight,
                MarkKind::Search,
                MarkKind::Selection,
                MarkKind::Sticky
            ]
        );
        assert_eq!(marks[&2][0].color, PALETTE[1].0);
        assert_eq!(marks[&7][0].kind, MarkKind::Sticky);
        assert!(!marks.contains_key(&9));
        assert_eq!(sel.range(), (4, 6));
    }

    #[test]
    fn markdown_export_groups_by_page() {
        let notes = vec![(4u32, "page note".to_string())];
        let highlights = vec![hl(0, "first quote", "my thought"), hl(4, "second", "")];
        let md = to_markdown(&ExportData {
            title: "Book",
            highlights: &highlights,
            notes: &notes,
        });
        assert!(md.starts_with("# Book"));
        let p1 = md.find("## Page 1").unwrap();
        let p5 = md.find("## Page 5").unwrap();
        assert!(p1 < md.find("> first quote").unwrap() && md.find("my thought").unwrap() < p5);
        assert!(md.contains("**Note:** page note"));
    }

    #[test]
    fn docx_export_writes_a_valid_zip() {
        let dir = std::env::temp_dir().join(format!("bookify-docx-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("notes.docx");
        let highlights = vec![hl(0, "quote", "n")];
        to_docx(
            &ExportData {
                title: "T",
                highlights: &highlights,
                notes: &[],
            },
            &path,
        )
        .unwrap();
        let bytes = std::fs::read(&path).unwrap();
        assert_eq!(&bytes[..2], b"PK");
        let _ = std::fs::remove_dir_all(dir);
    }
}
