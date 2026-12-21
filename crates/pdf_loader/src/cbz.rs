//! Comic book archives (.cbz): a zip of page images, read in natural name order
//! ("page2" before "page10").

use std::fs::File;
use std::io::{Cursor, Read};
use std::path::Path;

use crate::raster::{RasterError, RasterImage, Rasterizer};
use crate::types::{DocId, DocumentInfo};

const IMAGE_EXTS: [&str; 7] = ["jpg", "jpeg", "png", "gif", "webp", "bmp", "jfif"];

pub fn is_image_name(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    !lower.starts_with("__macosx/")
        && !lower.rsplit('/').next().unwrap_or("").starts_with('.')
        && lower
            .rsplit_once('.')
            .is_some_and(|(_, ext)| IMAGE_EXTS.contains(&ext))
}

/// Compare names so that runs of digits sort by value.
pub fn natural_cmp(a: &str, b: &str) -> std::cmp::Ordering {
    let (mut a, mut b) = (a.as_bytes(), b.as_bytes());
    loop {
        match (a.first(), b.first()) {
            (None, None) => return std::cmp::Ordering::Equal,
            (None, _) => return std::cmp::Ordering::Less,
            (_, None) => return std::cmp::Ordering::Greater,
            (Some(x), Some(y)) if x.is_ascii_digit() && y.is_ascii_digit() => {
                let na = a.iter().take_while(|c| c.is_ascii_digit()).count();
                let nb = b.iter().take_while(|c| c.is_ascii_digit()).count();
                let va = std::str::from_utf8(&a[..na])
                    .unwrap_or("0")
                    .trim_start_matches('0');
                let vb = std::str::from_utf8(&b[..nb])
                    .unwrap_or("0")
                    .trim_start_matches('0');
                let ord = va.len().cmp(&vb.len()).then_with(|| va.cmp(vb));
                if ord != std::cmp::Ordering::Equal {
                    return ord;
                }
                a = &a[na..];
                b = &b[nb..];
            }
            (Some(x), Some(y)) => {
                let ord = x.to_ascii_lowercase().cmp(&y.to_ascii_lowercase());
                if ord != std::cmp::Ordering::Equal {
                    return ord;
                }
                a = &a[1..];
                b = &b[1..];
            }
        }
    }
}

pub struct CbzRasterizer {
    zip: Option<zip::ZipArchive<File>>,
    pages: Vec<String>,
}

impl Default for CbzRasterizer {
    fn default() -> Self {
        Self::new()
    }
}

impl CbzRasterizer {
    pub fn new() -> Self {
        Self {
            zip: None,
            pages: Vec::new(),
        }
    }

    fn read(&mut self, page: u32) -> Result<Vec<u8>, RasterError> {
        let zip = self.zip.as_mut().ok_or(RasterError::NoDocument)?;
        let name = self.pages.get(page as usize).ok_or(RasterError::Render {
            page,
            msg: "no such page".into(),
        })?;
        let mut f = zip.by_name(name).map_err(|e| RasterError::Render {
            page,
            msg: e.to_string(),
        })?;
        let mut buf = Vec::with_capacity(f.size() as usize);
        f.read_to_end(&mut buf).map_err(|e| RasterError::Render {
            page,
            msg: e.to_string(),
        })?;
        Ok(buf)
    }
}

impl Rasterizer for CbzRasterizer {
    fn open(&mut self, doc: DocId, path: &Path) -> Result<DocumentInfo, RasterError> {
        let file = File::open(path).map_err(|e| RasterError::Open(e.to_string()))?;
        let zip = zip::ZipArchive::new(file)
            .map_err(|e| RasterError::Open(format!("not a comic archive: {e}")))?;
        let mut pages: Vec<String> = zip
            .file_names()
            .filter_map(Result::ok)
            .filter(|n| is_image_name(n))
            .map(|n| n.into_owned())
            .collect();
        pages.sort_by(|a, b| natural_cmp(a, b));
        if pages.is_empty() {
            return Err(RasterError::Open("the archive has no pictures".into()));
        }
        self.zip = Some(zip);
        self.pages = pages;
        // Page sizes from the image headers (cheap: no full decode).
        let mut sizes = Vec::with_capacity(self.pages.len());
        for i in 0..self.pages.len() as u32 {
            let size = self
                .read(i)
                .ok()
                .and_then(|b| {
                    image::ImageReader::new(Cursor::new(b))
                        .with_guessed_format()
                        .ok()?
                        .into_dimensions()
                        .ok()
                })
                .map_or((0.0, 0.0), |(w, h)| (w as f32, h as f32));
            sizes.push(size);
        }
        let title = path
            .file_stem()
            .map(|s| s.to_string_lossy().replace('_', " "))
            .unwrap_or_default();
        Ok(DocumentInfo {
            doc,
            path: path.to_path_buf(),
            title,
            page_count: self.pages.len() as u32,
            page_sizes: sizes,
            outline: Vec::new(),
        })
    }

    fn close(&mut self) {
        self.zip = None;
        self.pages.clear();
    }

    fn render(&mut self, page: u32, height_px: u32) -> Result<RasterImage, RasterError> {
        let bytes = self.read(page)?;
        let err = |msg: String| RasterError::Render { page, msg };
        let img = image::ImageReader::new(Cursor::new(bytes))
            .with_guessed_format()
            .map_err(|e| err(e.to_string()))?
            .decode()
            .map_err(|e| err(e.to_string()))?;
        let (w, h) = (img.width().max(1), img.height().max(1));
        let height = height_px.min(h.max(1) * 2).max(1);
        let width = ((w as f64 * height as f64 / h as f64).round() as u32).max(1);
        let rgba = if (width, height) == (w, h) {
            img.to_rgba8()
        } else {
            image::imageops::resize(
                &img.to_rgba8(),
                width,
                height,
                image::imageops::FilterType::Triangle,
            )
        };
        let (width, height) = rgba.dimensions();
        Ok(RasterImage {
            width,
            height,
            rgba: rgba.into_raw(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn natural_order_and_filters() {
        let mut v = vec!["p10.jpg", "p2.jpg", "P1.png", "p02b.jpg"];
        v.sort_by(|a, b| natural_cmp(a, b));
        assert_eq!(v, ["P1.png", "p2.jpg", "p02b.jpg", "p10.jpg"]);
        assert!(is_image_name("Vol 1/003.JPG"));
        assert!(!is_image_name("__MACOSX/._003.jpg"));
        assert!(!is_image_name("info.txt"));
        assert!(!is_image_name("dir/.hidden.png"));
    }

    #[test]
    fn opens_and_renders_a_small_archive() {
        let dir = std::env::temp_dir().join(format!("bookify-cbz-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("Test_Comic.cbz");
        {
            let f = File::create(&path).unwrap();
            let mut z = zip::ZipWriter::new(f);
            for (name, w, h) in [("2.png", 40, 60), ("10.png", 30, 30)] {
                let img = image::RgbaImage::from_pixel(w, h, image::Rgba([200, 10, 10, 255]));
                let mut png = Vec::new();
                img.write_to(&mut Cursor::new(&mut png), image::ImageFormat::Png)
                    .unwrap();
                z.start_file(name, zip::write::SimpleFileOptions::default())
                    .unwrap();
                std::io::Write::write_all(&mut z, &png).unwrap();
            }
            z.finish().unwrap();
        }
        let mut r = CbzRasterizer::new();
        let info = r.open(1, &path).unwrap();
        assert_eq!(info.title, "Test Comic");
        assert_eq!(info.page_count, 2);
        assert_eq!(info.page_sizes[0], (40.0, 60.0));
        let img = r.render(0, 120).unwrap();
        assert_eq!((img.width, img.height), (80, 120));
        assert_eq!(&img.rgba[..3], &[200, 10, 10]);
        let _ = std::fs::remove_dir_all(dir);
    }
}
