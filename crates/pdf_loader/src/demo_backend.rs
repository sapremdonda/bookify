//! Procedural "lorem ipsum" pages. Lets the 3D book run without PDFium installed
//! (`bookify --demo`) and powers the engine's unit tests.

use std::path::Path;

use crate::raster::{RasterError, RasterImage, Rasterizer, RasterizerFactory};
use crate::types::{DocId, DocumentInfo, TocEntry};

pub struct DemoRasterizer {
    page_count: u32,
    open: bool,
}

/// 3×5 bitmap digits for page numbers.
const DIGITS: [[u8; 5]; 10] = [
    [0b111, 0b101, 0b101, 0b101, 0b111],
    [0b010, 0b110, 0b010, 0b010, 0b111],
    [0b111, 0b001, 0b111, 0b100, 0b111],
    [0b111, 0b001, 0b111, 0b001, 0b111],
    [0b101, 0b101, 0b111, 0b001, 0b001],
    [0b111, 0b100, 0b111, 0b001, 0b111],
    [0b111, 0b100, 0b111, 0b101, 0b111],
    [0b111, 0b001, 0b010, 0b010, 0b010],
    [0b111, 0b101, 0b111, 0b101, 0b111],
    [0b111, 0b101, 0b111, 0b001, 0b111],
];

impl DemoRasterizer {
    pub const ASPECT: f32 = 8.5 / 11.0;

    pub fn new(page_count: u32) -> Self {
        Self {
            page_count,
            open: false,
        }
    }

    pub fn factory(page_count: u32) -> RasterizerFactory {
        Box::new(move || Ok(Box::new(DemoRasterizer::new(page_count)) as Box<dyn Rasterizer>))
    }
}

struct Canvas {
    w: u32,
    h: u32,
    px: Vec<u8>,
}

impl Canvas {
    fn rect(&mut self, x0: f32, y0: f32, x1: f32, y1: f32, rgb: [u8; 3]) {
        let (w, h) = (self.w as f32, self.h as f32);
        let xa = (x0 * w).max(0.0) as u32;
        let xb = ((x1 * w) as u32).min(self.w);
        let ya = (y0 * h).max(0.0) as u32;
        let yb = ((y1 * h) as u32).min(self.h);
        for y in ya..yb {
            let row = (y * self.w) as usize * 4;
            for x in xa..xb {
                let i = row + x as usize * 4;
                self.px[i..i + 3].copy_from_slice(&rgb);
            }
        }
    }

    fn number(&mut self, n: u32, cx: f32, top: f32, cell: f32, rgb: [u8; 3]) {
        let s = n.to_string();
        let cell_x = cell * self.h as f32 / self.w as f32; // square cells in pixels
        let total = s.len() as f32 * 4.0 * cell_x - cell_x;
        let mut x = cx - total / 2.0;
        for ch in s.bytes() {
            let glyph = DIGITS[(ch - b'0') as usize];
            for (row, bits) in glyph.iter().enumerate() {
                for col in 0..3 {
                    if bits & (0b100 >> col) != 0 {
                        let gx = x + col as f32 * cell_x;
                        let gy = top + row as f32 * cell;
                        self.rect(gx, gy, gx + cell_x, gy + cell, rgb);
                    }
                }
            }
            x += 4.0 * cell_x;
        }
    }
}

/// Tiny deterministic PRNG so each page always looks the same.
fn hash(mut x: u32) -> u32 {
    x ^= x >> 16;
    x = x.wrapping_mul(0x7feb_352d);
    x ^= x >> 15;
    x = x.wrapping_mul(0x846c_a68b);
    x ^ (x >> 16)
}

impl Rasterizer for DemoRasterizer {
    fn open(&mut self, doc: DocId, path: &Path) -> Result<DocumentInfo, RasterError> {
        self.open = true;
        let outline = (0..self.page_count)
            .step_by(8)
            .enumerate()
            .map(|(i, p)| TocEntry {
                title: format!("Chapter {}", i + 1),
                page: Some(p),
                depth: 0,
            })
            .collect();
        Ok(DocumentInfo {
            doc,
            path: path.to_path_buf(),
            title: "Demo Book".into(),
            page_count: self.page_count,
            page_sizes: vec![(612.0, 792.0); self.page_count as usize],
            outline,
        })
    }

    fn close(&mut self) {
        self.open = false;
    }

    fn render(&mut self, page: u32, height_px: u32) -> Result<RasterImage, RasterError> {
        if !self.open {
            return Err(RasterError::NoDocument);
        }
        let h = height_px.max(16);
        let w = ((h as f32) * Self::ASPECT).round() as u32;
        let mut c = Canvas {
            w,
            h,
            px: vec![255; (w * h * 4) as usize],
        };
        c.rect(0.0, 0.0, 1.0, 1.0, [252, 250, 245]);

        let ink = [40, 38, 36];
        let (ml, mr) = (0.12, 0.88);
        if page % 8 == 0 {
            // Chapter opener: big number + rule.
            c.number(page / 8 + 1, 0.5, 0.14, 0.03, [150, 40, 30]);
            c.rect(ml, 0.33, mr, 0.334, ink);
        } else {
            c.rect(ml, 0.07, 0.45, 0.085, [120, 116, 110]); // running header
        }
        let mut y = if page % 8 == 0 { 0.38 } else { 0.12 };
        let line_h = 0.022;
        let mut seed = hash(page.wrapping_add(1));
        while y < 0.88 {
            seed = hash(seed);
            let paragraph_end = seed % 9 == 0;
            let len = if paragraph_end {
                0.25 + (seed % 100) as f32 / 250.0
            } else {
                1.0
            };
            let x1 = ml + (mr - ml) * len;
            // Break the line into "words".
            let mut x = ml;
            while x < x1 {
                seed = hash(seed);
                let word = 0.02 + (seed % 60) as f32 / 1000.0;
                c.rect(x, y, (x + word).min(x1), y + line_h * 0.45, ink);
                x += word + 0.012;
            }
            y += if paragraph_end { line_h * 1.8 } else { line_h };
        }
        c.number(page + 1, 0.5, 0.925, 0.006, [90, 86, 80]);
        Ok(RasterImage {
            width: w,
            height: h,
            rgba: c.px,
        })
    }
}
