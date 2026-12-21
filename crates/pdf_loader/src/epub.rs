//! EPUB (2 and 3) books: read the package, lay the chapters out as pages with the
//! built-in typesetter, and draw them on request.

use std::collections::HashMap;
use std::fs::File;
use std::io::{Cursor, Read};
use std::path::Path;

use ab_glyph::FontRef;
use lru::LruCache;

use crate::html::{self, Piece};
use crate::raster::{RasterError, RasterImage, Rasterizer};
use crate::text::PageText;
use crate::types::{DocId, DocumentInfo, TocEntry};
use crate::typeset::{self, Item, Layout, Picture, PAGE_H, PAGE_W};

pub struct EpubBook {
    zip: zip::ZipArchive<File>,
    pub title: String,
    pub layout: Layout,
    pub toc: Vec<TocEntry>,
    /// Paths of pictures inside the book, by index.
    images: Vec<String>,
}

fn read_entry(zip: &mut zip::ZipArchive<File>, path: &str) -> Result<Vec<u8>, String> {
    let name = if zip.index_for_name(path).is_some() {
        path.to_owned()
    } else {
        // Some books get the case of a path wrong.
        let lower = path.to_lowercase();
        (0..zip.len())
            .filter_map(|i| zip.name_for_index(i)?.ok().map(|n| n.into_owned()))
            .find(|n| n.to_lowercase() == lower)
            .ok_or_else(|| format!("{path}: not in the book"))?
    };
    let mut f = zip.by_name(&name).map_err(|e| format!("{path}: {e}"))?;
    let mut buf = Vec::with_capacity(f.size() as usize);
    f.read_to_end(&mut buf).map_err(|e| e.to_string())?;
    Ok(buf)
}

fn read_text(zip: &mut zip::ZipArchive<File>, path: &str) -> Result<String, String> {
    let bytes = read_entry(zip, path)?;
    Ok(String::from_utf8_lossy(&bytes).into_owned())
}

struct ManifestItem {
    href: String,
    media: String,
    properties: String,
}

impl EpubBook {
    pub fn open(path: &Path) -> Result<Self, String> {
        let file = File::open(path).map_err(|e| e.to_string())?;
        let mut zip = zip::ZipArchive::new(file).map_err(|e| format!("not an EPUB: {e}"))?;

        // META-INF/container.xml → the package (.opf).
        let container = read_text(&mut zip, "META-INF/container.xml")?;
        let doc = roxmltree::Document::parse(&container).map_err(|e| e.to_string())?;
        let opf_path = doc
            .descendants()
            .find(|n| n.has_tag_name("rootfile"))
            .and_then(|n| n.attribute("full-path"))
            .ok_or("container.xml names no package")?
            .to_owned();
        let opf_src = read_text(&mut zip, &opf_path)?;
        let opf = roxmltree::Document::parse(&opf_src).map_err(|e| e.to_string())?;

        let title = opf
            .descendants()
            .find(|n| n.tag_name().name() == "title")
            .and_then(|n| n.text())
            .map(|t| t.trim().to_owned())
            .filter(|t| !t.is_empty())
            .unwrap_or_else(|| {
                path.file_stem()
                    .map(|s| s.to_string_lossy().into_owned())
                    .unwrap_or_default()
            });

        let mut manifest: HashMap<String, ManifestItem> = HashMap::new();
        for n in opf.descendants().filter(|n| n.tag_name().name() == "item") {
            if let (Some(id), Some(href)) = (n.attribute("id"), n.attribute("href")) {
                manifest.insert(
                    id.to_owned(),
                    ManifestItem {
                        href: html::resolve(&opf_path, href),
                        media: n.attribute("media-type").unwrap_or("").to_owned(),
                        properties: n.attribute("properties").unwrap_or("").to_owned(),
                    },
                );
            }
        }
        let spine_node = opf.descendants().find(|n| n.tag_name().name() == "spine");
        let spine: Vec<String> = spine_node
            .iter()
            .flat_map(|s| s.children())
            .filter(|n| n.tag_name().name() == "itemref")
            .filter_map(|n| n.attribute("idref"))
            .filter_map(|id| manifest.get(id))
            .filter(|m| m.media.contains("html") || m.media.is_empty())
            .map(|m| m.href.clone())
            .collect();
        if spine.is_empty() {
            return Err("the book has no chapters".into());
        }

        // Chapters → pieces → typesetter items (pictures measured as they appear).
        let mut images: Vec<String> = Vec::new();
        let mut image_index: HashMap<String, Option<(usize, u32, u32)>> = HashMap::new();
        let mut items: Vec<Item> = Vec::new();
        for chapter in &spine {
            let Ok(src) = read_text(&mut zip, chapter) else {
                log::warn!("epub: missing chapter {chapter}");
                continue;
            };
            items.push(Item::PageBreak);
            for piece in html::parse(&src, chapter) {
                match piece {
                    Piece::Item(item) => items.push(item),
                    Piece::Image(img) => {
                        let entry = image_index.entry(img.path.clone()).or_insert_with(|| {
                            let bytes = read_entry(&mut zip, &img.path).ok()?;
                            let (w, h) = image::ImageReader::new(Cursor::new(bytes))
                                .with_guessed_format()
                                .ok()?
                                .into_dimensions()
                                .ok()?;
                            images.push(img.path.clone());
                            Some((images.len() - 1, w, h))
                        });
                        if let Some((index, width, height)) = *entry {
                            items.push(Item::Image {
                                index,
                                width,
                                height,
                                anchors: img.anchors,
                            });
                        }
                    }
                }
            }
        }
        let layout = typeset::layout(&items);

        let toc = Self::read_toc(&mut zip, &opf, &manifest, spine_node, &layout);
        Ok(Self {
            zip,
            title,
            layout,
            toc,
            images,
        })
    }

    fn read_toc(
        zip: &mut zip::ZipArchive<File>,
        opf: &roxmltree::Document<'_>,
        manifest: &HashMap<String, ManifestItem>,
        spine: Option<roxmltree::Node<'_, '_>>,
        layout: &Layout,
    ) -> Vec<TocEntry> {
        let page_of = |target: &str| -> Option<u32> {
            layout
                .anchors
                .get(target)
                .or_else(|| layout.anchors.get(target.split('#').next().unwrap_or("")))
                .copied()
        };
        // EPUB 3: the navigation document.
        if let Some(nav) = manifest
            .values()
            .find(|m| m.properties.split_whitespace().any(|p| p == "nav"))
        {
            if let Ok(src) = read_text(zip, &nav.href) {
                let entries = parse_nav(&src, &nav.href);
                if !entries.is_empty() {
                    return entries
                        .into_iter()
                        .map(|(title, target, depth)| TocEntry {
                            title,
                            page: page_of(&target),
                            depth,
                        })
                        .collect();
                }
            }
        }
        // EPUB 2: the NCX file.
        let ncx_id = spine.and_then(|s| s.attribute("toc"));
        let ncx = ncx_id
            .and_then(|id| manifest.get(id))
            .or_else(|| manifest.values().find(|m| m.media.contains("ncx")));
        let _ = opf;
        let Some(ncx) = ncx else { return Vec::new() };
        let Ok(src) = read_text(zip, &ncx.href) else {
            return Vec::new();
        };
        let Ok(doc) = roxmltree::Document::parse(&src) else {
            return Vec::new();
        };
        let mut out = Vec::new();
        fn walk(
            n: roxmltree::Node<'_, '_>,
            depth: u32,
            base: &str,
            out: &mut Vec<(String, String, u32)>,
        ) {
            for p in n.children().filter(|c| c.tag_name().name() == "navPoint") {
                let label = p
                    .descendants()
                    .find(|c| c.tag_name().name() == "text")
                    .and_then(|t| t.text())
                    .unwrap_or("")
                    .trim()
                    .to_owned();
                let src = p
                    .children()
                    .find(|c| c.tag_name().name() == "content")
                    .and_then(|c| c.attribute("src"))
                    .unwrap_or("");
                let target = target_of(base, src);
                out.push((label, target, depth));
                walk(p, depth + 1, base, out);
            }
        }
        if let Some(map) = doc.descendants().find(|n| n.tag_name().name() == "navMap") {
            walk(map, 0, &ncx.href, &mut out);
        }
        out.into_iter()
            .map(|(title, target, depth)| TocEntry {
                title,
                page: page_of(&target),
                depth,
            })
            .collect()
    }

    pub fn page_count(&self) -> u32 {
        self.layout.pages.len() as u32
    }

    fn load_image(&mut self, index: usize) -> Option<image::RgbaImage> {
        let path = self.images.get(index)?.clone();
        let bytes = read_entry(&mut self.zip, &path).ok()?;
        let img = image::ImageReader::new(Cursor::new(bytes))
            .with_guessed_format()
            .ok()?
            .decode()
            .ok()?;
        Some(img.to_rgba8())
    }
}

/// `path#fragment` with the path resolved against the document holding the link.
fn target_of(base: &str, href: &str) -> String {
    let path = html::resolve(base, href);
    match href.split_once('#') {
        Some((_, frag)) if !frag.is_empty() => format!("{path}#{frag}"),
        _ => path,
    }
}

/// The table of contents of an EPUB 3 navigation document: (title, target, depth).
fn parse_nav(src: &str, base: &str) -> Vec<(String, String, u32)> {
    let mut out = Vec::new();
    // Only the <nav epub:type="toc"> (or the first <nav> if none says so).
    let lower = src.to_ascii_lowercase();
    let start = lower
        .find("epub:type=\"toc\"")
        .or_else(|| lower.find("epub:type='toc'"))
        .or_else(|| lower.find("<nav"))
        .unwrap_or(0);
    let end = lower[start..]
        .find("</nav")
        .map_or(src.len(), |e| start + e);
    let body = &src[start..end];
    let mut depth: i32 = -1;
    let mut rest = body;
    while let Some(lt) = rest.find('<') {
        rest = &rest[lt..];
        let Some(gt) = rest.find('>') else { break };
        let tag = &rest[1..gt];
        let name = tag
            .trim_start_matches('/')
            .split(|c: char| c.is_whitespace())
            .next()
            .unwrap_or("")
            .to_ascii_lowercase();
        let closing = tag.starts_with('/');
        rest = &rest[gt + 1..];
        match (name.as_str(), closing) {
            ("ol", false) => depth += 1,
            ("ol", true) => depth -= 1,
            ("a", false) => {
                let href = tag
                    .split("href=")
                    .nth(1)
                    .map(|h| {
                        let q = h.chars().next().unwrap_or('"');
                        h.trim_start_matches(q)
                            .split(q)
                            .next()
                            .unwrap_or("")
                            .to_owned()
                    })
                    .unwrap_or_default();
                let close = rest.to_ascii_lowercase().find("</a").unwrap_or(rest.len());
                let inner = &rest[..close];
                // Strip any markup inside the link text.
                let mut text = String::new();
                let mut in_tag = false;
                for c in inner.chars() {
                    match c {
                        '<' => in_tag = true,
                        '>' => in_tag = false,
                        c if !in_tag => text.push(c),
                        _ => {}
                    }
                }
                let text = html::decode_entities(
                    text.split_whitespace()
                        .collect::<Vec<_>>()
                        .join(" ")
                        .as_str(),
                );
                if !text.is_empty() {
                    out.push((
                        text,
                        target_of(base, &html::decode_entities(&href)),
                        depth.max(0) as u32,
                    ));
                }
            }
            _ => {}
        }
    }
    out
}

/// The EPUB format behind the [`Rasterizer`] trait.
pub struct EpubRasterizer {
    book: Option<EpubBook>,
    font: FontRef<'static>,
    images: LruCache<usize, image::RgbaImage>,
}

impl Default for EpubRasterizer {
    fn default() -> Self {
        Self::new()
    }
}

impl EpubRasterizer {
    pub fn new() -> Self {
        Self {
            book: None,
            font: typeset::font(),
            images: LruCache::new(std::num::NonZeroUsize::new(6).expect("non-zero")),
        }
    }
}

impl Rasterizer for EpubRasterizer {
    fn open(&mut self, doc: DocId, path: &Path) -> Result<DocumentInfo, RasterError> {
        let book = EpubBook::open(path).map_err(RasterError::Open)?;
        let n = book.page_count();
        let info = DocumentInfo {
            doc,
            path: path.to_path_buf(),
            title: book.title.clone(),
            page_count: n,
            page_sizes: vec![(PAGE_W, PAGE_H); n as usize],
            outline: book.toc.clone(),
        };
        self.images.clear();
        self.book = Some(book);
        Ok(info)
    }

    fn close(&mut self) {
        self.book = None;
        self.images.clear();
    }

    fn render(&mut self, page: u32, height_px: u32) -> Result<RasterImage, RasterError> {
        let book = self.book.as_mut().ok_or(RasterError::NoDocument)?;
        let p = book
            .layout
            .pages
            .get(page as usize)
            .ok_or(RasterError::Render {
                page,
                msg: "no such page".into(),
            })?
            .clone();
        for img in &p.images {
            if !self.images.contains(&img.index) {
                if let Some(decoded) = book.load_image(img.index) {
                    self.images.put(img.index, decoded);
                }
            }
        }
        let images = &mut self.images;
        let (width, height, rgba) = typeset::render(&self.font, &p, page, height_px, |i| {
            images.peek(&i).map(|im| Picture {
                width: im.width(),
                height: im.height(),
                rgba: im.as_raw(),
            })
        });
        Ok(RasterImage {
            width,
            height,
            rgba,
        })
    }

    fn page_text(&mut self, page: u32) -> Result<PageText, RasterError> {
        let book = self.book.as_ref().ok_or(RasterError::NoDocument)?;
        Ok(book
            .layout
            .pages
            .get(page as usize)
            .map(|p| typeset::page_text(page, p))
            .unwrap_or(PageText {
                page,
                chars: Vec::new(),
            }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nav_toc_with_nesting() {
        let nav = r#"<html><body><nav epub:type="toc"><ol>
            <li><a href="text/c1.xhtml">One</a><ol><li><a href="text/c1.xhtml#s2"><span>Part</span> two</a></li></ol></li>
            <li><a href="text/c2.xhtml">Two &amp; more</a></li></ol></nav>
            <nav epub:type="landmarks"><ol><li><a href="x.xhtml">Cover</a></li></ol></nav></body></html>"#;
        let t = parse_nav(nav, "OPS/nav.xhtml");
        assert_eq!(
            t,
            vec![
                ("One".into(), "OPS/text/c1.xhtml".into(), 0),
                ("Part two".into(), "OPS/text/c1.xhtml#s2".into(), 1),
                ("Two & more".into(), "OPS/text/c2.xhtml".into(), 0),
            ]
        );
    }
}
