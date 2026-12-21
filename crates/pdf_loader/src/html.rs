//! A forgiving XHTML reader for EPUB chapters: turns markup into the typesetter's
//! blocks (paragraphs, headings, quotes, lists, pictures). It never fails: unknown
//! tags are ignored, broken markup is read as well as it can be.

use crate::typeset::{Block, BlockKind, Inline, Item};

/// A picture found in the text: its path inside the book (already resolved).
#[derive(Debug, Clone, PartialEq)]
pub struct ImageRef {
    pub path: String,
    pub anchors: Vec<String>,
}

/// What one chapter contains, in order.
#[derive(Debug, Clone, PartialEq)]
pub enum Piece {
    Item(Item),
    Image(ImageRef),
}

struct Tag<'a> {
    name: String,
    closing: bool,
    self_closing: bool,
    attrs: &'a str,
}

fn attr(attrs: &str, name: &str) -> Option<String> {
    let lower = attrs.to_ascii_lowercase();
    let mut from = 0;
    while let Some(pos) = lower[from..].find(name) {
        let start = from + pos;
        from = start + name.len();
        let before_ok = start == 0 || lower.as_bytes()[start - 1].is_ascii_whitespace();
        let rest = attrs[from..].trim_start();
        if !before_ok || !rest.starts_with('=') {
            continue;
        }
        let rest = rest[1..].trim_start();
        let (quote, body) = match rest.chars().next() {
            Some(q @ ('"' | '\'')) => (Some(q), &rest[1..]),
            _ => (None, rest),
        };
        let end = match quote {
            Some(q) => body.find(q).unwrap_or(body.len()),
            None => body
                .find(|c: char| c.is_whitespace() || c == '>' || c == '/')
                .unwrap_or(body.len()),
        };
        return Some(decode_entities(&body[..end]));
    }
    None
}

pub fn decode_entities(s: &str) -> String {
    if !s.contains('&') {
        return s.to_owned();
    }
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(i) = rest.find('&') {
        out.push_str(&rest[..i]);
        rest = &rest[i..];
        let Some(end) = rest[..rest.len().min(12)].find(';') else {
            out.push('&');
            rest = &rest[1..];
            continue;
        };
        let name = &rest[1..end];
        let ch = if let Some(num) = name.strip_prefix('#') {
            let v = match num.strip_prefix(['x', 'X']) {
                Some(hex) => u32::from_str_radix(hex, 16).ok(),
                None => num.parse().ok(),
            };
            v.and_then(char::from_u32)
        } else {
            match name {
                "amp" => Some('&'),
                "lt" => Some('<'),
                "gt" => Some('>'),
                "quot" => Some('"'),
                "apos" => Some('\''),
                "nbsp" => Some('\u{a0}'),
                "mdash" => Some('—'),
                "ndash" => Some('–'),
                "hellip" => Some('…'),
                "lsquo" => Some('‘'),
                "rsquo" => Some('’'),
                "ldquo" => Some('“'),
                "rdquo" => Some('”'),
                "laquo" => Some('«'),
                "raquo" => Some('»'),
                "copy" => Some('©'),
                "shy" => Some('\u{ad}'),
                "eacute" => Some('é'),
                "egrave" => Some('è'),
                "aacute" => Some('á'),
                "agrave" => Some('à'),
                "uuml" => Some('ü'),
                "ouml" => Some('ö'),
                "auml" => Some('ä'),
                "szlig" => Some('ß'),
                "ccedil" => Some('ç'),
                "times" => Some('×'),
                "middot" => Some('·'),
                "bull" => Some('•'),
                _ => None,
            }
        };
        match ch {
            Some(c) => {
                out.push(c);
                rest = &rest[end + 1..];
            }
            None => {
                out.push('&');
                rest = &rest[1..];
            }
        }
    }
    out.push_str(rest);
    out
}

/// Resolve `href` (relative to the directory of `base`, a path inside the book).
pub fn resolve(base: &str, href: &str) -> String {
    let href = href.split('#').next().unwrap_or("");
    let href = percent_decode(href);
    if href.is_empty() {
        return base.to_owned();
    }
    let mut parts: Vec<&str> = if href.starts_with('/') {
        Vec::new()
    } else {
        base.rsplit_once('/')
            .map_or(Vec::new(), |(dir, _)| dir.split('/').collect())
    };
    for seg in href.split('/') {
        match seg {
            "" | "." => {}
            ".." => {
                parts.pop();
            }
            s => parts.push(s),
        }
    }
    parts.join("/")
}

fn percent_decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' && i + 2 < b.len() {
            if let Ok(v) = u8::from_str_radix(&s[i + 1..i + 3], 16) {
                out.push(v);
                i += 3;
                continue;
            }
        }
        out.push(b[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn block_kind(name: &str) -> Option<BlockKind> {
    Some(match name {
        "p" | "div" | "section" | "article" | "body" | "dd" | "dt" | "tr" | "figcaption"
        | "aside" | "header" | "footer" | "td" | "th" | "caption" => BlockKind::Para,
        "h1" => BlockKind::Heading(1),
        "h2" => BlockKind::Heading(2),
        "h3" => BlockKind::Heading(3),
        "h4" | "h5" | "h6" => BlockKind::Heading(4),
        "pre" => BlockKind::Pre,
        "blockquote" => BlockKind::Quote,
        "li" => BlockKind::ListItem,
        "center" => BlockKind::Centered,
        _ => return None,
    })
}

struct Builder {
    pieces: Vec<Piece>,
    kind_stack: Vec<BlockKind>,
    runs: Vec<(String, Inline)>,
    anchors: Vec<String>,
    bold: u32,
    italic: u32,
}

impl Builder {
    fn kind(&self) -> BlockKind {
        // The innermost "strong" kind wins (a paragraph inside a quote stays a quote).
        let mut k = BlockKind::Para;
        for &s in &self.kind_stack {
            if s != BlockKind::Para {
                k = s;
            }
        }
        k
    }

    fn text(&mut self, s: &str, pre: bool) {
        let style = Inline {
            bold: self.bold > 0,
            italic: self.italic > 0,
        };
        let s: String = if pre {
            s.to_owned()
        } else {
            let mut t = String::with_capacity(s.len());
            let mut ws = false;
            for c in s.chars() {
                if c.is_whitespace() && c != '\u{a0}' {
                    ws = true;
                } else {
                    if ws {
                        t.push(' ');
                    }
                    ws = false;
                    if c != '\u{ad}' {
                        t.push(c);
                    }
                }
            }
            if ws {
                t.push(' ');
            }
            t
        };
        if s.is_empty() {
            return;
        }
        match self.runs.last_mut() {
            Some((t, st)) if *st == style => t.push_str(&s),
            _ => self.runs.push((s, style)),
        }
    }

    fn end_block(&mut self) {
        let has_text = self.runs.iter().any(|(t, _)| !t.trim().is_empty());
        // Anchors of empty blocks carry over to the next block with text.
        if has_text {
            let kind = self.kind();
            let mut runs = std::mem::take(&mut self.runs);
            if kind != BlockKind::Pre {
                if let Some((t, _)) = runs.first_mut() {
                    *t = t.trim_start().to_owned();
                }
            }
            self.pieces.push(Piece::Item(Item::Text(Block {
                kind,
                runs,
                anchors: std::mem::take(&mut self.anchors),
            })));
        }
        self.runs.clear();
    }
}

/// Read one chapter. `doc_path` is the chapter's path inside the book; anchors are
/// recorded as `doc_path#id`, and the chapter itself as `doc_path`.
pub fn parse(src: &str, doc_path: &str) -> Vec<Piece> {
    let mut b = Builder {
        pieces: Vec::new(),
        kind_stack: Vec::new(),
        runs: Vec::new(),
        anchors: vec![doc_path.to_owned()],
        bold: 0,
        italic: 0,
    };
    let mut skip_depth = 0u32; // inside <head>, <script>, <style>
    let mut pre = 0u32;
    let mut rest = src;
    while !rest.is_empty() {
        let Some(lt) = rest.find('<') else {
            if skip_depth == 0 {
                b.text(&decode_entities(rest), pre > 0);
            }
            break;
        };
        if lt > 0 && skip_depth == 0 {
            b.text(&decode_entities(&rest[..lt]), pre > 0);
        }
        rest = &rest[lt..];
        // Comments, CDATA, doctype, processing instructions.
        if let Some(r) = rest.strip_prefix("<!--") {
            rest = r.find("-->").map_or("", |e| &r[e + 3..]);
            continue;
        }
        if let Some(r) = rest.strip_prefix("<![CDATA[") {
            let end = r.find("]]>").unwrap_or(r.len());
            if skip_depth == 0 {
                b.text(&r[..end], pre > 0);
            }
            rest = r.get(end + 3..).unwrap_or("");
            continue;
        }
        if rest.starts_with("<!") || rest.starts_with("<?") {
            rest = rest.find('>').map_or("", |e| &rest[e + 1..]);
            continue;
        }
        let Some(gt) = rest.find('>') else { break };
        let inner = &rest[1..gt];
        rest = &rest[gt + 1..];
        let closing = inner.starts_with('/');
        let inner = inner.trim_start_matches('/');
        let self_closing = inner.ends_with('/');
        let inner = inner.trim_end_matches('/');
        let (name, attrs) = inner
            .split_once(|c: char| c.is_whitespace())
            .unwrap_or((inner, ""));
        let name = name.rsplit(':').next().unwrap_or(name).to_ascii_lowercase();
        let tag = Tag {
            name,
            closing,
            self_closing,
            attrs,
        };

        let skipping = matches!(tag.name.as_str(), "head" | "script" | "style" | "title");
        if skipping {
            if tag.closing {
                skip_depth = skip_depth.saturating_sub(1);
            } else if !tag.self_closing {
                skip_depth += 1;
            }
            continue;
        }
        if skip_depth > 0 {
            continue;
        }
        if !tag.closing {
            if let Some(id) = attr(tag.attrs, "id") {
                b.anchors.push(format!("{doc_path}#{id}"));
            }
        }
        match tag.name.as_str() {
            "b" | "strong" => {
                if tag.closing {
                    b.bold = b.bold.saturating_sub(1)
                } else if !tag.self_closing {
                    b.bold += 1
                }
            }
            "i" | "em" | "cite" | "var" | "dfn" => {
                if tag.closing {
                    b.italic = b.italic.saturating_sub(1)
                } else if !tag.self_closing {
                    b.italic += 1
                }
            }
            "br" => b.text("\n", true),
            "hr" => {
                b.end_block();
                b.pieces.push(Piece::Item(Item::Text(Block {
                    kind: BlockKind::Rule,
                    runs: Vec::new(),
                    anchors: Vec::new(),
                })));
            }
            "img" | "image" => {
                let src = attr(tag.attrs, "src")
                    .or_else(|| attr(tag.attrs, "xlink:href"))
                    .or_else(|| attr(tag.attrs, "href"));
                if let Some(src) = src {
                    b.end_block();
                    let anchors = std::mem::take(&mut b.anchors);
                    b.pieces.push(Piece::Image(ImageRef {
                        path: resolve(doc_path, &src),
                        anchors,
                    }));
                }
            }
            name => {
                if let Some(kind) = block_kind(name) {
                    b.end_block();
                    if tag.closing {
                        // Pop back to the matching kind.
                        if let Some(pos) = b.kind_stack.iter().rposition(|k| *k == kind) {
                            b.kind_stack.truncate(pos);
                        }
                        if kind == BlockKind::Pre {
                            pre = pre.saturating_sub(1);
                        }
                    } else if !tag.self_closing {
                        b.kind_stack.push(kind);
                        if kind == BlockKind::Pre {
                            pre += 1;
                        }
                    }
                }
            }
        }
    }
    b.end_block();
    // <br> inside normal paragraphs: keep the break by splitting the block.
    let mut out = Vec::new();
    for p in b.pieces {
        match p {
            Piece::Item(Item::Text(block))
                if block.kind != BlockKind::Pre
                    && block.runs.iter().any(|(t, _)| t.contains('\n')) =>
            {
                let mut cur: Vec<(String, Inline)> = Vec::new();
                let mut anchors = block.anchors.clone();
                for (t, st) in block.runs {
                    let mut parts = t.split('\n').peekable();
                    while let Some(part) = parts.next() {
                        if !part.is_empty() {
                            cur.push((part.to_owned(), st));
                        }
                        if parts.peek().is_some() {
                            out.push(Piece::Item(Item::Text(Block {
                                kind: block.kind,
                                runs: std::mem::take(&mut cur),
                                anchors: std::mem::take(&mut anchors),
                            })));
                        }
                    }
                }
                out.push(Piece::Item(Item::Text(Block {
                    kind: block.kind,
                    runs: cur,
                    anchors,
                })));
            }
            other => out.push(other),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn texts(pieces: &[Piece]) -> Vec<(BlockKind, String)> {
        pieces
            .iter()
            .filter_map(|p| match p {
                Piece::Item(Item::Text(b)) => Some((
                    b.kind,
                    b.runs.iter().map(|(t, _)| t.as_str()).collect::<String>(),
                )),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn reads_blocks_styles_entities_and_images() {
        let src = r#"<?xml version="1.0"?><!DOCTYPE html><html><head><title>x</title>
            <style>p{}</style></head><body>
            <h1 id="top">Chapter&#160;1</h1>
            <p>It was a <em>dark</em> &amp; stormy
               night&mdash;so <b>dark</b>.</p>
            <!-- a comment <p>no</p> -->
            <blockquote><p>A quote.</p></blockquote>
            <p><img src="../images/pic%201.png" alt=""/></p>
            <ul><li>one</li><li>two</li></ul>
            <pre>a
  b</pre>
            </body></html>"#;
        let p = parse(src, "OEBPS/text/ch1.xhtml");
        let t = texts(&p);
        assert_eq!(t[0], (BlockKind::Heading(1), "Chapter\u{a0}1".to_owned()));
        assert_eq!(t[1].1, "It was a dark & stormy night—so dark.");
        assert_eq!(t[2], (BlockKind::Quote, "A quote.".to_owned()));
        assert_eq!(t[3], (BlockKind::ListItem, "one".to_owned()));
        assert_eq!(t[5], (BlockKind::Pre, "a\n  b".to_owned()));
        let img = p
            .iter()
            .find_map(|p| match p {
                Piece::Image(i) => Some(i),
                _ => None,
            })
            .unwrap();
        assert_eq!(img.path, "OEBPS/images/pic 1.png");
        match &p[0] {
            Piece::Item(Item::Text(b)) => {
                assert!(b.anchors.contains(&"OEBPS/text/ch1.xhtml".to_owned()));
                assert!(b.anchors.contains(&"OEBPS/text/ch1.xhtml#top".to_owned()));
            }
            other => panic!("{other:?}"),
        }
        match &p[1] {
            Piece::Item(Item::Text(b)) => {
                assert!(b.runs.iter().any(|(t, s)| t == "dark" && s.italic));
            }
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn line_breaks_split_verse() {
        let p = parse("<p>Roses are red,<br/>violets are blue</p>", "a.xhtml");
        let t = texts(&p);
        assert_eq!(t.len(), 2);
        assert_eq!(t[1].1, "violets are blue");
    }

    #[test]
    fn resolves_paths() {
        assert_eq!(resolve("OPS/a/b.html", "../img/c.jpg#x"), "OPS/img/c.jpg");
        assert_eq!(resolve("b.html", "c.html"), "c.html");
        assert_eq!(resolve("x/b.html", "#frag"), "x/b.html");
    }
}
