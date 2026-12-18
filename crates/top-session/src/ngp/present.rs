// SPDX-License-Identifier: MPL-2.0
//! LCD presentation for the Pocket panel (ADR-0005 §§8–10, ADR-0019
//! "Options and integrity").
//!
//! The machine's resolved picture stays 160 × 152 XRGB8888. This module
//! paints only the bytes the host is shown, after VID2 has been taken, so
//! ghosting and the grid never enter a digest, a savestate or `top-core`.
//!
//! Ghosting keeps [`KEEP`] / 256 of the previous shown colour in each lane,
//! the same integer blend the Atari picture uses. The grid draws each panel
//! pixel as a 2 × 2 block whose right column and bottom row are the colour
//! divided by [`SEAM`], so integer scaling of the 20:19 aspect lands on whole
//! cells. Both weights are a product choice, not a measurement of the panel.
//! An unaligned field, a restore, or ghosting turning off drops the history.
//! A claim passes `ghost` and `grid` as off and the raw picture is shown.

use alloc::{vec, vec::Vec};

use top_host_api::{FieldInfo, FrameRef, PixelFormat};

use super::{ASPECT, HEIGHT, PIXELS, WIDTH};

/// Share of the previous colour that remains, in 1/256.
const KEEP: u32 = 64;
/// Divisor of a panel colour on the three seam texels of its 2 × 2 cell.
const SEAM: u8 = 4;
/// Texels on each side of one panel pixel when the grid is on.
pub(super) const CELL: u32 = 2;

/// The bytes `run_frame` publishes, plus the ghosting history.
pub(super) struct Display {
    pixels: Vec<u8>,
    width: u32,
    height: u32,
    info: Option<FieldInfo>,
    history: Vec<[u8; 4]>,
    valid: bool,
}

impl Display {
    pub(super) fn new() -> Self {
        Self {
            pixels: vec![0; PIXELS * 4],
            width: WIDTH,
            height: HEIGHT,
            info: None,
            history: Vec::new(),
            valid: false,
        }
    }

    /// Forget the blend only. `const` so leaving a claim can stay `const`.
    /// [`Self::clear`] also drops the stored pixels, which a `Vec` cannot do
    /// in a const function.
    pub(super) const fn invalidate(&mut self) {
        self.valid = false;
    }

    /// Drop the shown frame and its history. A restore cannot blend across
    /// the timeline it left.
    pub(super) fn clear(&mut self) {
        self.invalidate();
        self.history.clear();
        self.info = None;
    }

    #[cfg(test)]
    pub(super) const fn history_valid(&self) -> bool {
        self.valid
    }

    pub(super) fn frame(&self) -> Option<FrameRef<'_>> {
        let info = self.info.as_ref()?;
        let bytes = usize::try_from(self.width)
            .ok()?
            .checked_mul(usize::try_from(self.height).ok()?)?
            .checked_mul(4)?;
        if self.pixels.len() != bytes {
            return None;
        }
        Some(FrameRef {
            pixels: &self.pixels,
            width: self.width,
            height: self.height,
            pitch: self.width.saturating_mul(4),
            format: PixelFormat::Xrgb8888,
            aspect: ASPECT,
            field: Some(info),
        })
    }

    /// Paint `raw` (one panel, row-major) into the host picture.
    pub(super) fn compose(&mut self, raw: &[[u8; 4]], info: FieldInfo, ghost: bool, grid: bool) {
        let fresh = !ghost || !info.aligned || !self.valid || self.history.len() != raw.len();
        let mut shown = raw.to_vec();
        if !fresh {
            blend(&mut shown, &self.history);
        }
        if ghost {
            self.history.clone_from(&shown);
            self.valid = true;
        } else {
            self.history.clear();
            self.valid = false;
        }
        // The grid's size is the cell geometry whenever it is on, including
        // a short buffer. `av_info` advertises that same size, so the two
        // cannot disagree.
        if grid {
            expand(&shown, &mut self.pixels);
            self.width = WIDTH * CELL;
            self.height = HEIGHT * CELL;
        } else {
            copy_plane(&shown, &mut self.pixels);
            self.width = WIDTH;
            self.height = HEIGHT;
        }
        self.info = Some(info);
    }
}

fn blend(dst: &mut [[u8; 4]], old: &[[u8; 4]]) {
    for (pixel, before) in dst.iter_mut().zip(old) {
        for (lane, &was) in pixel.iter_mut().zip(before) {
            let mixed = (u32::from(*lane) * (256 - KEEP) + u32::from(was) * KEEP) >> 8;
            *lane = u8::try_from(mixed).unwrap_or(u8::MAX);
        }
    }
}

fn copy_plane(src: &[[u8; 4]], dst: &mut Vec<u8>) {
    dst.clear();
    dst.reserve(src.len() * 4);
    for pixel in src {
        dst.extend_from_slice(pixel);
    }
}

fn expand(src: &[[u8; 4]], dst: &mut Vec<u8>) {
    let width = WIDTH as usize * CELL as usize;
    let height = HEIGHT as usize * CELL as usize;
    dst.clear();
    dst.resize(width * height * 4, 0);
    let columns = WIDTH as usize;
    for y in 0..HEIGHT as usize {
        for x in 0..columns {
            let color = src.get(y * columns + x).copied().unwrap_or([0; 4]);
            let seam = color.map(|lane| lane / SEAM);
            put(dst, width, x * 2, y * 2, color);
            put(dst, width, x * 2 + 1, y * 2, seam);
            put(dst, width, x * 2, y * 2 + 1, seam);
            put(dst, width, x * 2 + 1, y * 2 + 1, seam);
        }
    }
}

fn put(dst: &mut [u8], width: usize, x: usize, y: usize, pixel: [u8; 4]) {
    let at = (y * width + x) * 4;
    dst[at..at + 4].copy_from_slice(&pixel);
}

#[cfg(test)]
mod tests {
    use super::*;
    use top_host_api::{Aperture, Parity, Time, VideoStandard};

    fn info(aligned: bool) -> FieldInfo {
        FieldInfo {
            index: 0,
            start: Time::ngp(0),
            end: Time::ngp(1),
            parity: Parity::Progressive,
            aligned,
            start_cut: None,
            complete: true,
            standard: VideoStandard::Ntsc,
            aperture: Aperture::FullRaster,
        }
    }

    fn panel(pixel: [u8; 4]) -> Vec<[u8; 4]> {
        vec![pixel; PIXELS]
    }

    fn at(frame: &[u8], width: usize, x: usize, y: usize) -> [u8; 4] {
        let start = (y * width + x) * 4;
        frame[start..start + 4].try_into().unwrap()
    }

    #[test]
    fn ghosting_holds_a_quarter_and_forgets_an_unaligned_field() {
        let mut display = Display::new();
        let black = panel([0, 0, 0, 0]);
        let white = panel([255, 255, 255, 0]);
        display.compose(&black, info(true), true, false);
        assert_eq!(at(&display.pixels, 160, 0, 0), [0, 0, 0, 0]);
        assert!(display.history_valid());
        display.compose(&white, info(true), true, false);
        // (255 * 192 + 0 * 64) >> 8 = 191.
        assert_eq!(at(&display.pixels, 160, 3, 7), [191, 191, 191, 0]);
        display.compose(&white, info(false), true, false);
        assert_eq!(
            at(&display.pixels, 160, 3, 7),
            [255, 255, 255, 0],
            "an unaligned field is not blended"
        );
        display.compose(&black, info(true), true, false);
        // (0 * 192 + 255 * 64) >> 8 = 63. The unaligned white field is the history.
        assert_eq!(at(&display.pixels, 160, 0, 0), [63, 63, 63, 0]);
    }

    #[test]
    fn the_grid_is_a_two_by_two_cell_and_turning_ghosting_off_drops_history() {
        let mut display = Display::new();
        let color = [10, 20, 30, 0];
        display.compose(&panel(color), info(true), true, true);
        assert_eq!((display.width, display.height), (320, 304));
        assert_eq!(at(&display.pixels, 320, 4, 6), color);
        assert_eq!(at(&display.pixels, 320, 5, 6), [2, 5, 7, 0]);
        assert_eq!(at(&display.pixels, 320, 4, 7), [2, 5, 7, 0]);
        assert_eq!(at(&display.pixels, 320, 5, 7), [2, 5, 7, 0]);
        display.compose(&panel([0, 0, 0, 0]), info(true), false, false);
        assert!(!display.history_valid());
        assert_eq!((display.width, display.height), (160, 152));
        assert_eq!(display.frame().unwrap().aspect, ASPECT);
    }

    #[test]
    fn a_short_grid_source_keeps_the_cell_size() {
        let mut display = Display::new();
        display.compose(&[[9, 0, 0, 0]], info(true), false, true);
        assert_eq!((display.width, display.height), (320, 304));
        assert_eq!(at(&display.pixels, 320, 0, 0), [9, 0, 0, 0]);
        assert_eq!(at(&display.pixels, 320, 2, 0), [0, 0, 0, 0]);
    }
}
