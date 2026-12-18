//! CPU mip-chain generation, parallelised over rows with rayon.
//!
//! Book pages are mostly small dark glyphs on light paper; without mipmaps they shimmer
//! badly as soon as the camera zooms out or a page is foreshortened during a turn.
//! Filtering is done in linear light (sRGB decode → average → encode) so thin text does
//! not get darker/bolder at lower mips.

use rayon::prelude::*;

/// sRGB u8 → linear f32 lookup table.
fn srgb_to_linear_lut() -> &'static [f32; 256] {
    use std::sync::OnceLock;
    static LUT: OnceLock<[f32; 256]> = OnceLock::new();
    LUT.get_or_init(|| {
        let mut t = [0.0; 256];
        for (i, v) in t.iter_mut().enumerate() {
            let c = i as f32 / 255.0;
            *v = if c <= 0.04045 {
                c / 12.92
            } else {
                ((c + 0.055) / 1.055).powf(2.4)
            };
        }
        t
    })
}

fn linear_to_srgb(v: f32) -> u8 {
    let v = v.clamp(0.0, 1.0);
    let s = if v <= 0.003_130_8 {
        v * 12.92
    } else {
        1.055 * v.powf(1.0 / 2.4) - 0.055
    };
    (s * 255.0 + 0.5) as u8
}

/// Halve an RGBA8 image (2×2 box filter, edge texels clamped for odd sizes).
fn downsample(src: &[u8], w: u32, h: u32) -> (Vec<u8>, u32, u32) {
    let lut = srgb_to_linear_lut();
    let (nw, nh) = ((w / 2).max(1), (h / 2).max(1));
    let mut dst = vec![0u8; (nw * nh * 4) as usize];
    let (w, h) = (w as usize, h as usize);
    dst.par_chunks_mut(nw as usize * 4)
        .enumerate()
        .for_each(|(y, row)| {
            let y0 = (y * 2).min(h - 1);
            let y1 = (y * 2 + 1).min(h - 1);
            for x in 0..nw as usize {
                let x0 = (x * 2).min(w - 1);
                let x1 = (x * 2 + 1).min(w - 1);
                let idx = |xx: usize, yy: usize| (yy * w + xx) * 4;
                let taps = [idx(x0, y0), idx(x1, y0), idx(x0, y1), idx(x1, y1)];
                for c in 0..3 {
                    let sum: f32 = taps.iter().map(|&i| lut[src[i + c] as usize]).sum();
                    row[x * 4 + c] = linear_to_srgb(sum * 0.25);
                }
                let a: u32 = taps.iter().map(|&i| src[i + 3] as u32).sum();
                row[x * 4 + 3] = ((a + 2) / 4) as u8;
            }
        });
    (dst, nw, nh)
}

/// Full mip chain down to 1×1, level 0 = `rgba` itself.
pub fn build_mip_chain(rgba: Vec<u8>, width: u32, height: u32) -> Vec<Vec<u8>> {
    let levels = 32 - width.max(height).max(1).leading_zeros();
    let mut chain = Vec::with_capacity(levels as usize);
    chain.push(rgba);
    let (mut w, mut h) = (width, height);
    while w > 1 || h > 1 {
        let (next, nw, nh) = downsample(chain.last().unwrap(), w, h);
        chain.push(next);
        w = nw;
        h = nh;
    }
    chain
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chain_has_expected_levels_and_sizes() {
        let (w, h) = (13, 6);
        let chain = build_mip_chain(vec![255; (w * h * 4) as usize], w, h);
        assert_eq!(chain.len(), 4); // 13x6, 6x3, 3x1, 1x1
        let dims: Vec<_> = (0..chain.len())
            .map(|l| ((w >> l).max(1), (h >> l).max(1)))
            .collect();
        for (lvl, (dw, dh)) in dims.iter().enumerate() {
            assert_eq!(chain[lvl].len(), (dw * dh * 4) as usize, "level {lvl}");
        }
        assert!(chain.last().unwrap().iter().all(|&b| b == 255));
    }

    #[test]
    fn averages_in_linear_space() {
        // Black + white checker → linear mid-grey ≈ sRGB 188, not 128.
        let px = [0u8, 0, 0, 255, 255, 255, 255, 255];
        let mut img = Vec::new();
        img.extend_from_slice(&px);
        img.extend_from_slice(&[px[4..].to_vec(), px[..4].to_vec()].concat());
        let chain = build_mip_chain(img, 2, 2);
        let v = chain[1][0];
        assert!((185..=190).contains(&v), "got {v}");
    }
}
