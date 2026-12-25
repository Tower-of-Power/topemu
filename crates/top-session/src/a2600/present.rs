// SPDX-License-Identifier: MPL-2.0
//! Atari 2600 presentation (ADR-0020, "Output and pacing"): the visible
//! window, the palettes and the integer phosphor. Nothing here touches machine
//! state or the canonical VID2/AUD1 streams.
//!
//! The core emits every colour clock of a field, blanking included, as a
//! seven-bit code (`8 * hue + luminance`) plus separate blank flags
//! (`crates/top-tia/src/lib.rs` §7). This module lays those spans on a raster
//! grid, picks the 160-wide window, maps codes through the palette of the
//! resolved television standard and blends the previous picture in.
//! Raster zero is the opening fragment of the field, so a field that starts
//! inside a line counts that fragment as line zero.

use alloc::{boxed::Box, vec, vec::Vec};
use top_core::{
    a2600::{HBLANK, VBLANK, VideoStandard},
    av::{Field, FieldRate, PixelCode},
};

use crate::tia::palette_data::{NTSC, PAL, SECAM};

/// Visible pixels per line: colour clocks 68 to 227.
pub const WIDTH: usize = 160;
pub const WIDTH_PX: u32 = 160;
/// Tallest window a picture can carry, as a pixel count.
pub const MAX_HEIGHT_PX: u32 = 312;
pub(super) const FIRST_VISIBLE: usize = 68;
pub(super) const LINE_CLOCKS: usize = 228;
/// Rasters the grid holds. Fields end at 675 horizontal wraps, plus the
/// opening fragment.
pub(super) const MAX_RASTERS: usize = 676;
/// Tallest window a picture can carry.
pub const MAX_HEIGHT: usize = 312;
const MISSING: u32 = u32::MAX;

/// A vertical slice of the field, in rasters counted from the opening fragment.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Window {
    pub first: u16,
    pub height: u16,
}

impl Window {
    /// A calibrated absolute crop from the catalogue's visible-window column,
    /// written `first+height`. A `legacy:` crop or a trailing `?` marks a hint
    /// that predates frame-origin calibration, and `?` alone means no crop:
    /// all three return `None`, as the ADR directs.
    #[must_use]
    pub fn from_catalogue(text: &str) -> Option<Self> {
        let (first, height) = text.split_once('+')?;
        let window = Self {
            first: first.parse().ok()?,
            height: height.parse().ok()?,
        };
        window.valid().then_some(window)
    }

    #[must_use]
    pub const fn valid(self) -> bool {
        self.height != 0 && self.height as usize <= MAX_HEIGHT
    }

    const fn end(self) -> u32 {
        self.first as u32 + self.height as u32
    }
}

/// The display layout class: the raster length the picture is expected to have.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Layout {
    /// 262-line class (NTSC, PAL-60).
    Hz60,
    /// 312-line class (PAL, SECAM, NTSC-50).
    Hz50,
}

impl Layout {
    #[must_use]
    pub const fn for_standard(standard: VideoStandard) -> Self {
        match standard.fields_per_second_class() {
            FieldRate::Hz60 => Self::Hz60,
            FieldRate::Hz50 => Self::Hz50,
        }
    }

    /// The window the layout class starts with.
    #[must_use]
    pub const fn window(self) -> Window {
        match self {
            Self::Hz60 => Window {
                first: 23,
                height: 228,
            },
            Self::Hz50 => Window {
                first: 32,
                height: 274,
            },
        }
    }

    /// Lines of a nominal field, for the advertised frame rate.
    #[must_use]
    pub const fn lines(self) -> u64 {
        match self {
            Self::Hz60 => 262,
            Self::Hz50 => 312,
        }
    }
}

/// How the window is chosen.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Crop {
    /// A catalogue window if there is one, otherwise auto-detection.
    Auto,
    /// The layout class window, never changing.
    Layout(Layout),
    /// A user window. It wins over everything else.
    User(Window),
}

/// Integer phosphor persistence. The previous output keeps `decay / 256` of
/// its weight in the next picture.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Persistence {
    Off,
    Low,
    Medium,
    High,
}

impl Persistence {
    pub(super) const fn decay(self) -> u16 {
        match self {
            Self::Off => 0,
            Self::Low => 64,
            Self::Medium => 128,
            Self::High => 192,
        }
    }
}

/// Raster grid of one field: `MAX_RASTERS` rows of 228 colour clocks.
pub struct Grid {
    codes: Box<[u32]>,
    rows: usize,
}

impl Grid {
    pub fn new() -> Self {
        Self {
            codes: vec![MISSING; MAX_RASTERS * LINE_CLOCKS].into_boxed_slice(),
            rows: 0,
        }
    }

    /// Lay a field's spans on the grid. Returns false for a field that cannot
    /// be laid out; the picture then keeps what fits.
    pub fn load(&mut self, field: &Field<'_>) -> bool {
        self.load_codes(field, field.codes)
    }

    /// [`Self::load`] with the spans of `field` laid over `codes`, an array
    /// parallel to the field's own colour codes (the debug render's tags).
    pub fn load_codes(&mut self, field: &Field<'_>, source: &[PixelCode]) -> bool {
        self.codes[..self.rows * LINE_CLOCKS].fill(MISSING);
        self.rows = 0;
        let mut fits = true;
        for line in field.lines {
            let raster = usize::from(line.raster);
            if raster >= MAX_RASTERS {
                fits = false;
                continue;
            }
            self.rows = self.rows.max(raster + 1);
            let first = line.first_span as usize;
            let Some(spans) = field.spans.get(first..first + line.span_count as usize) else {
                fits = false;
                continue;
            };
            for span in spans {
                let at = span.first as usize;
                let Some(codes) = source.get(at..at + usize::from(span.count)) else {
                    fits = false;
                    continue;
                };
                for (k, code) in codes.iter().enumerate() {
                    let tick = span.start + k as u64 * span.period;
                    let h = (tick / top_core::a2600::COLOUR_TICKS) as usize;
                    if h < LINE_CLOCKS {
                        self.codes[raster * LINE_CLOCKS + h] = code.0;
                    }
                }
            }
        }
        fits
    }

    fn row(&self, raster: usize) -> &[u32] {
        &self.codes[raster * LINE_CLOCKS + FIRST_VISIBLE..(raster + 1) * LINE_CLOCKS]
    }

    /// Rasters the last field laid out.
    pub const fn rows(&self) -> usize {
        self.rows
    }

    /// The code of colour clock `clock` of `raster`, or `None` where the field
    /// never emitted one.
    pub fn code(&self, raster: usize, clock: usize) -> Option<u32> {
        let code = *self.codes.get(raster * LINE_CLOCKS + clock)?;
        (clock < LINE_CLOCKS && shown(code)).then_some(code)
    }

    /// The picture's own extent: the first through the last line with the
    /// beam on, or the non-black extent when the program never asserts VBLANK.
    pub fn candidate(&self) -> Option<Window> {
        let blanked =
            (0..self.rows).any(|r| self.row(r).iter().any(|&c| shown(c) && c & VBLANK != 0));
        let lit = |r: usize| {
            self.row(r).iter().any(|&c| {
                if blanked {
                    shown(c) && c & VBLANK == 0
                } else {
                    shown(c) && c & PixelCode::SOURCE_BLANK == 0 && c & 0x7f != 0
                }
            })
        };
        let first = (0..self.rows).find(|&r| lit(r))?;
        let last = (first..self.rows).rev().find(|&r| lit(r))?;
        let window = Window {
            first: u16::try_from(first).ok()?,
            height: u16::try_from(last - first + 1).ok()?,
        };
        window.valid().then_some(window)
    }
}

const fn shown(code: u32) -> bool {
    code != MISSING
}

/// Window lock-in with hysteresis (ADR-0020, "Output and pacing").
pub struct AutoCrop {
    current: Window,
    committed: bool,
    pending: Option<(Window, u8)>,
}

impl AutoCrop {
    const FIRST_COMMIT: u8 = 3;
    const SHIFT: u8 = 8;

    pub const fn new(initial: Window) -> Self {
        Self {
            current: initial,
            committed: false,
            pending: None,
        }
    }

    pub const fn window(&self) -> Window {
        self.current
    }

    #[cfg(test)]
    pub const fn committed(&self) -> bool {
        self.committed
    }

    /// A load, rewind, run-ahead or geometry change: drop the votes and keep
    /// the window.
    pub const fn discontinuity(&mut self) {
        self.pending = None;
    }

    /// Feed one field's candidate. `None` is an invalid field (empty,
    /// incomplete or not aligned): it clears the votes and keeps the window.
    pub fn observe(&mut self, candidate: Option<Window>) {
        let Some(candidate) = candidate else {
            self.pending = None;
            return;
        };
        if self.committed {
            if self.current.first.abs_diff(candidate.first) <= 1
                && self.current.end().abs_diff(candidate.end()) <= 1
            {
                self.pending = None;
                return;
            }
            self.vote(candidate, Self::SHIFT);
        } else {
            self.vote(candidate, Self::FIRST_COMMIT);
        }
    }

    fn vote(&mut self, candidate: Window, needed: u8) {
        let count = match self.pending {
            Some((window, count)) if window == candidate => count.saturating_add(1),
            _ => 1,
        };
        if count >= needed {
            self.current = candidate;
            self.committed = true;
            self.pending = None;
        } else {
            self.pending = Some((candidate, count));
        }
    }
}

/// The palette colour of a seven-bit code as `0x00RRGGBB`.
#[must_use]
pub fn rgb(standard: VideoStandard, code: u32) -> u32 {
    let index = (code & 0x7f) as usize;
    let [r, g, b] = match standard {
        // The core refuses PAL-M, whose palette is not measured.
        VideoStandard::Ntsc | VideoStandard::PalM => NTSC[index],
        VideoStandard::Pal => PAL[index],
        // SECAM ignores hue: luminance alone selects one of eight colours.
        VideoStandard::Secam => SECAM[index & 7],
    };
    u32::from_be_bytes([0, r, g, b])
}

/// One XRGB8888 picture and the integer phosphor behind it.
pub struct Picture {
    pixels: Vec<[u8; 4]>,
    pub(super) width: u32,
    pub(super) height: u32,
}

impl Picture {
    pub const fn new() -> Self {
        Self {
            pixels: Vec::new(),
            width: WIDTH_PX,
            height: 0,
        }
    }

    pub fn bytes(&self) -> &[u8] {
        self.pixels.as_flattened()
    }

    pub const fn pitch(&self) -> u32 {
        self.width * 4
    }

    /// Paint `window` of the grid. Returns whether the geometry changed.
    pub fn paint(&mut self, grid: &Grid, window: Window, standard: VideoStandard) -> bool {
        let height = u32::from(window.height);
        let changed = height != self.height;
        self.height = height;
        self.pixels.clear();
        self.pixels.resize(WIDTH * window.height as usize, [0; 4]);
        for y in 0..usize::from(window.height) {
            let raster = usize::from(window.first) + y;
            if raster >= MAX_RASTERS {
                break;
            }
            let row = grid.row(raster);
            let line = &mut self.pixels[y * WIDTH..(y + 1) * WIDTH];
            for (pixel, &code) in line.iter_mut().zip(row) {
                if shown(code) && code & (PixelCode::SOURCE_BLANK | HBLANK | VBLANK) == 0 {
                    *pixel = rgb(standard, code).to_ne_bytes();
                }
            }
        }
        changed
    }

    /// Replace the picture with one saved in the rewind history. Returns false
    /// if its format or geometry does not match tightly packed XRGB8888.
    pub(super) fn restore(&mut self, frame: &crate::HostedRewindPicture) -> bool {
        let expected_pitch = frame.width.checked_mul(4);
        let expected_len = usize::try_from(frame.height)
            .ok()
            .and_then(|height| usize::try_from(frame.width).ok()?.checked_mul(height))
            .and_then(|pixels| pixels.checked_mul(4));
        if frame.format != top_host_api::PixelFormat::Xrgb8888
            || frame.width != WIDTH_PX
            || frame.height == 0
            || frame.height > MAX_HEIGHT_PX
            || expected_pitch != Some(frame.pitch)
            || expected_len != Some(frame.pixels.len())
        {
            return false;
        }
        self.width = frame.width;
        self.height = frame.height;
        self.pixels.clear();
        self.pixels.extend(
            frame
                .pixels
                .chunks_exact(4)
                .map(|pixel| [pixel[0], pixel[1], pixel[2], pixel[3]]),
        );
        true
    }
}

/// Previous output, kept as the same XRGB lanes the picture uses.
pub struct Phosphor {
    decay: u16,
    history: Vec<[u8; 4]>,
    valid: bool,
}

impl Phosphor {
    pub const fn new(level: Persistence) -> Self {
        Self {
            decay: level.decay(),
            history: Vec::new(),
            valid: false,
        }
    }

    pub const fn set(&mut self, level: Persistence) {
        self.decay = level.decay();
        self.valid = false;
    }

    #[cfg(test)]
    pub const fn valid(&self) -> bool {
        self.valid
    }

    /// Load, rewind, run-ahead or a geometry change.
    pub const fn invalidate(&mut self) {
        self.valid = false;
    }

    /// Blend the previous output into `picture` and keep the result. Each
    /// lane becomes `(new * (256 - d) + old * d) >> 8`, in integers.
    pub fn apply(&mut self, picture: &mut Picture) {
        if self.decay == 0 {
            return;
        }
        if !self.valid || self.history.len() != picture.pixels.len() {
            self.history.clear();
            self.history.extend_from_slice(&picture.pixels);
            self.valid = true;
            return;
        }
        let keep = u32::from(self.decay);
        for (new, old) in picture.pixels.iter_mut().zip(&mut self.history) {
            for (lane, before) in new.iter_mut().zip(old.iter_mut()) {
                let mixed = (u32::from(*lane) * (256 - keep) + u32::from(*before) * keep) >> 8;
                *lane = u8::try_from(mixed).unwrap_or(u8::MAX);
                *before = *lane;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn catalogue_window_rejects_hints() {
        assert_eq!(
            Window::from_catalogue("30+210"),
            Some(Window {
                first: 30,
                height: 210
            })
        );
        assert_eq!(Window::from_catalogue("legacy:30+210?"), None);
        assert_eq!(Window::from_catalogue("30+210?"), None);
        assert_eq!(Window::from_catalogue("?"), None);
        assert_eq!(Window::from_catalogue("30+0"), None);
        assert_eq!(Window::from_catalogue("30+400"), None);
    }

    #[test]
    fn layout_windows_follow_the_adr() {
        assert_eq!(
            Layout::for_standard(VideoStandard::Ntsc).window(),
            Window {
                first: 23,
                height: 228
            }
        );
        for standard in [VideoStandard::Pal, VideoStandard::Secam] {
            assert_eq!(
                Layout::for_standard(standard).window(),
                Window {
                    first: 32,
                    height: 274
                }
            );
        }
    }

    #[test]
    fn auto_crop_locks_after_three_and_shifts_after_eight() {
        let start = Layout::Hz60.window();
        let a = Window {
            first: 30,
            height: 192,
        };
        let b = Window {
            first: 40,
            height: 180,
        };
        let mut crop = AutoCrop::new(start);
        crop.observe(Some(a));
        crop.observe(Some(a));
        assert_eq!(crop.window(), start);
        // An invalid field clears the votes.
        crop.observe(None);
        crop.observe(Some(a));
        crop.observe(Some(a));
        assert!(!crop.committed());
        crop.observe(Some(a));
        assert_eq!((crop.window(), crop.committed()), (a, true));
        // One line of drift at either edge is ignored.
        for _ in 0..20 {
            crop.observe(Some(Window {
                first: 31,
                height: 192,
            }));
        }
        assert_eq!(crop.window(), a);
        // A larger shift needs eight consecutive matches.
        for _ in 0..7 {
            crop.observe(Some(b));
        }
        assert_eq!(crop.window(), a);
        crop.observe(Some(b));
        assert_eq!(crop.window(), b);
        // A discontinuity drops partial votes but keeps the lock.
        for _ in 0..5 {
            crop.observe(Some(a));
        }
        crop.discontinuity();
        for _ in 0..7 {
            crop.observe(Some(a));
        }
        assert_eq!(crop.window(), b);
    }

    #[test]
    fn palettes_match_the_published_checks() {
        // top-tia section 11: COLU bytes $28 and $38 are codes 20 and 28.
        assert_eq!(rgb(VideoStandard::Ntsc, 20), 0xCC_8625);
        assert_eq!(rgb(VideoStandard::Ntsc, 28), 0xDF_7066);
        assert_eq!(rgb(VideoStandard::Pal, 20), 0xAB_744D);
        assert_eq!(rgb(VideoStandard::Pal, 28), 0x85_894A);
        // SECAM luminance steps through black, blue, red, magenta, green,
        // cyan, yellow and white whatever the hue.
        assert_eq!(rgb(VideoStandard::Secam, 0x7f), 0xFF_FFFF);
        assert_eq!(rgb(VideoStandard::Secam, 0x10), 0x00_0000);
        assert_eq!(rgb(VideoStandard::Secam, 0x31), 0x21_21FF);
    }

    #[test]
    fn palette_tables_are_pinned() {
        use sha2::{Digest, Sha256};
        let digest = |table: &[[u8; 3]]| {
            let mut hash = Sha256::new();
            for rgb in table {
                hash.update(rgb);
            }
            let bytes: [u8; 32] = hash.finalize().into();
            bytes
        };
        let hex = |bytes: [u8; 32]| {
            bytes.iter().fold(alloc::string::String::new(), |mut s, b| {
                use core::fmt::Write;
                write!(s, "{b:02x}").unwrap();
                s
            })
        };
        assert_eq!(
            hex(digest(&NTSC)),
            "9a6e25bf40efefe7f9c8926ecf1a671852332b59f9f22e8f69f520927765817a"
        );
        assert_eq!(
            hex(digest(&PAL)),
            "68a25893e2afc2141524d06c570cb02eadbb2cb028630ee3eb13fb6cf19f431c"
        );
    }

    #[test]
    fn phosphor_blends_in_integers_and_forgets_on_invalidate() {
        let mut picture = Picture::new();
        picture.pixels = vec![[200, 100, 0, 0]; 4];
        let mut phosphor = Phosphor::new(Persistence::Medium);
        phosphor.apply(&mut picture);
        assert_eq!(picture.pixels[0], [200, 100, 0, 0]);
        picture.pixels = vec![[0, 0, 0, 0]; 4];
        phosphor.apply(&mut picture);
        assert_eq!(picture.pixels[0], [100, 50, 0, 0]);
        phosphor.invalidate();
        picture.pixels = vec![[0, 0, 0, 0]; 4];
        phosphor.apply(&mut picture);
        assert_eq!(picture.pixels[0], [0, 0, 0, 0]);
        // A geometry change also starts over.
        picture.pixels = vec![[8, 8, 8, 0]; 2];
        phosphor.apply(&mut picture);
        assert_eq!(picture.pixels[0], [8, 8, 8, 0]);
    }
}
