//! Initial window placement: always a normal (windowed) window that fits the screen.

/// Preferred size in logical pixels (DPI-independent) on a large screen.
const PREFERRED: (f64, f64) = (1360.0, 860.0);
/// Never smaller than this (matches the window's minimum size).
pub const MIN: (f64, f64) = (640.0, 420.0);
/// Leave room for the taskbar and the window's title bar and borders.
const RESERVED_HEIGHT: f64 = 110.0;
const RESERVED_WIDTH: f64 = 40.0;

/// Window size and top-left position, both in **physical** pixels, for a monitor of
/// `monitor_size` at `monitor_pos` with the given DPI `scale`.
pub fn fit(
    monitor_size: (u32, u32),
    monitor_pos: (i32, i32),
    scale: f64,
) -> ((u32, u32), (i32, i32)) {
    let scale = if scale.is_finite() && scale > 0.0 {
        scale
    } else {
        1.0
    };
    let screen_w = monitor_size.0 as f64 / scale;
    let screen_h = monitor_size.1 as f64 / scale;
    // At most 90 % of the screen, minus space for the taskbar and window frame.
    let w = PREFERRED
        .0
        .min(screen_w * 0.9)
        .min(screen_w - RESERVED_WIDTH)
        .max(MIN.0);
    let h = PREFERRED
        .1
        .min(screen_h * 0.9)
        .min(screen_h - RESERVED_HEIGHT)
        .max(MIN.1);
    let (pw, ph) = ((w * scale).round() as u32, (h * scale).round() as u32);
    // Centre horizontally; vertically, centre in the area above the taskbar.
    let x = monitor_pos.0 + (monitor_size.0 as i32 - pw as i32) / 2;
    let usable_h = monitor_size.1 as i32 - (RESERVED_HEIGHT * 0.5 * scale) as i32;
    let y = monitor_pos.1 + ((usable_h - ph as i32) / 2).max((8.0 * scale) as i32);
    ((pw, ph), (x.max(monitor_pos.0), y))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn inside(size: (u32, u32), pos: (i32, i32), mon: (u32, u32), mon_pos: (i32, i32)) -> bool {
        pos.0 >= mon_pos.0
            && pos.1 >= mon_pos.1
            && pos.0 + size.0 as i32 <= mon_pos.0 + mon.0 as i32
            && pos.1 + size.1 as i32 <= mon_pos.1 + mon.1 as i32
    }

    #[test]
    fn fits_common_laptop_screens() {
        for (mon, scale) in [
            ((1366, 768), 1.0),
            ((1920, 1080), 1.25),
            ((1920, 1080), 1.5),
            ((1280, 720), 1.0),
            ((2560, 1600), 2.0),
            ((3840, 2160), 1.5),
        ] {
            let (size, pos) = fit(mon, (0, 0), scale);
            assert!(
                inside(size, pos, mon, (0, 0)),
                "{mon:?}@{scale}: {size:?} at {pos:?}"
            );
            // Leaves room for the taskbar at the bottom.
            assert!(
                pos.1 + size.1 as i32 <= mon.1 as i32 - (40.0 * scale) as i32,
                "{mon:?}@{scale}"
            );
        }
    }

    #[test]
    fn big_screens_get_the_preferred_size() {
        let (size, _) = fit((2560, 1440), (0, 0), 1.0);
        assert_eq!(size, (1360, 860));
    }

    #[test]
    fn respects_monitor_position() {
        let (_, pos) = fit((1920, 1080), (1920, 0), 1.0);
        assert!(pos.0 >= 1920);
    }
}
