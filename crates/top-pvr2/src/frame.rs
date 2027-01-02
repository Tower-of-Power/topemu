// SPDX-License-Identifier: MPL-2.0
//! # Frame buffer write
//!
//! ## Overview
//!
//! When the last list of a tile is done, its primary accumulation buffer goes
//! to texture memory. [`render`] draws a whole snapshot, [`write_tile`] does the
//! last step for one tile. The output is a separate copy of the texture memory,
//! because the snapshot does not change during a render.
//!
//! ## Behaviour and quirks
//!
//! 1. The start address has 25 bits. With bit 24 the picture goes to the 64-bit
//!    path, where it can be used as a texture; without it to the 32-bit path,
//!    from which it is displayed. (official \[1] §3.4.10, confidence high)
//! 2. `FB_W_SOF2` is the start only for field 2 of flicker-free interlace type
//!    B. (official \[1] §8.4.2 for the bits of `SCALER_CTL`; \[2], confidence
//!    medium)
//! 3. The clip limits are inside the window. (official \[1] §3.4.9.2, confidence
//!    high) They count pixels after both scalers (see `scale`, quirk 5).
//! 4. The horizontal scaler stores the average of two pixels as one. (official
//!    \[1] §3.4.11.1, confidence high) Its fraction is cut off here. (confidence
//!    low, U-5223)
//! 5. The low bits of a component that do not fit are cut off. (official \[1]
//!    §8.4.2, confidence high)
//! 6. ARGB 1555 stores alpha 1 for an alpha of at least `fb_alpha_threshold`.
//!    (official \[1] §8.4.2, confidence medium: the sign is lost in the copy
//!    that was used)
//! 7. The packed formats have blue in the lowest byte. (official \[1] §8.4.2,
//!    confidence medium)
//! 8. The reserved format 7 writes nothing here. (confidence low)
//! 9. With the dither bit the 16-bit formats add a number to each colour
//!    component before they cut it off, held at 255. The number is below one step
//!    of the component and comes from a pattern of four by four pixels
//!    ([`PATTERN`]). (the bit: official \[1] §8.4.2, confidence high; the pattern
//!    and the size of the number: \[3], confidence medium, U-5227) Alpha is not
//!    dithered. (\[3], confidence medium) The pattern counts pixels of the frame
//!    buffer, after both scalers. (confidence low)
//!
//! ## Known unknowns
//!
//! U-5227, U-5223, and U-5841 (16 MiB NAOMI narrow-view page/bank layout).
//! See `scale` for the Y filter and interlace.
//!
//! ## References
//!
//! 1. Sega Enterprises, *Dreamcast / `Dev.Box` System Architecture*.
//! 2. `refsw-offline`, `src/refsw_lists.cpp`.
//!    <https://github.com/skmp/refsw-offline>
//! 3. Flycast, `core/rend/gles/gles.cpp`. <https://github.com/flyinghead/flycast>
//! 4. `docs/research/naomi/README.md` §§1, 3, `docs/research/naomi/plan.md`
//!    §2.2, and `docs/unknowns/U-5841-naomi-vram-banks.md`.

use core::slice::{from_mut, from_ref};

use top_pvr2_format::region::{RegionControl, TILE_PIXELS};
use top_pvr2_format::{VramGeometry, bit, bits};

use crate::cache::TextureCache;
use crate::scale::{Line, Scaler};
use crate::scene::{Registers, Snapshot};
use crate::series::{Canvas, Series};
use crate::shade::Accumulators;

/// What dithering adds, in sixteenths of a step, by row and column (quirk 9).
const PATTERN: [[u32; 4]; 4] = [[5, 13, 7, 15], [9, 1, 11, 3], [6, 14, 4, 12], [10, 2, 8, 0]];

/// Draws all tiles of `snapshot` into `memory`, which has the layout of
/// [`Snapshot::memory`], one after the other, using [`Snapshot::geometry`].
/// [`Series`] is the way to draw several at a time.
///
/// # Panics
///
/// When a memory is shorter than `snapshot.geometry().bytes()`.
pub fn render(snapshot: &Snapshot<'_>, memory: &mut [u8]) {
    render_with(snapshot, memory, snapshot.geometry());
}

/// Draws all tiles of `snapshot` into `memory` under an explicit `geometry`.
///
/// # Panics
///
/// When a memory is shorter than `geometry.bytes()`.
pub fn render_with(snapshot: &Snapshot<'_>, memory: &mut [u8], geometry: VramGeometry) {
    let mut series = Series::new_with(&snapshot.registers, geometry);
    let mut canvas = Canvas::default();
    while !series.deal(snapshot, from_mut(&mut canvas)).is_empty() {
        canvas.draw(snapshot);
        series.collect(snapshot, from_mut(&mut canvas), memory);
    }
}

/// Draws all tiles of `snapshot` into `memory`, serving decoded texture levels
/// through `cache` (fast path `PVR-23`, pixel-for-pixel identical to
/// [`render`]).
///
/// # Panics
///
/// When a memory is shorter than `snapshot.geometry().bytes()`.
pub fn render_cached(snapshot: &Snapshot<'_>, memory: &mut [u8], cache: &mut TextureCache) {
    render_with_cache(snapshot, memory, snapshot.geometry(), cache);
}

/// Draws all tiles of `snapshot` into `memory` under an explicit `geometry`,
/// serving decoded texture levels through `cache` (fast path `PVR-23`,
/// pixel-for-pixel identical to [`render_with`]).
///
/// # Panics
///
/// When a memory is shorter than `geometry.bytes()`.
pub fn render_with_cache(
    snapshot: &Snapshot<'_>,
    memory: &mut [u8],
    geometry: VramGeometry,
    cache: &mut TextureCache,
) {
    let mut series = Series::new_with(&snapshot.registers, geometry);
    let mut canvas = Canvas::default();
    while !series.deal(snapshot, from_mut(&mut canvas)).is_empty() {
        canvas.draw_cached(snapshot, cache);
        series.collect_cached(snapshot, from_mut(&mut canvas), memory, cache);
    }
}

/// Writes one isolated tile using the VRAM geometry inferred from `memory`.
/// Its top and bottom are filtering boundaries. Use [`Series`] to filter
/// across tiles.
///
/// # Panics
///
/// When `memory` is shorter than 8 MiB or there are fewer than 1024 buffers.
pub fn write_tile(
    registers: &Registers,
    control: RegionControl,
    buffers: &[Accumulators],
    memory: &mut [u8],
) {
    let geometry = VramGeometry::from_memory_len(memory.len());
    write_tile_with(registers, control, buffers, memory, geometry);
}

/// Writes one isolated tile under an explicit `geometry`.
///
/// # Panics
///
/// When `memory` is shorter than `geometry.bytes()` or there are fewer than
/// 1024 buffers.
pub fn write_tile_with(
    registers: &Registers,
    control: RegionControl,
    buffers: &[Accumulators],
    memory: &mut [u8],
    geometry: VramGeometry,
) {
    let mut scaler = Scaler::default();
    let mut store = into(memory);
    scaler.tile(registers, control, buffers, geometry, &mut store);
    scaler.finish(registers, geometry, &mut store);
}

/// Stores bytes at their place in `memory`.
pub(crate) fn into(memory: &mut [u8]) -> impl FnMut(usize, &[u8]) {
    move |at, bytes| memory[at..at + bytes.len()].copy_from_slice(bytes)
}

/// Bytes of a stored row at four for each pixel.
const ROW: usize = 4 * TILE_PIXELS as usize;

/// Packs a scaled line and stores the part of it that is in the clip window.
/// The four bytes of a word are together in the memory, whatever the path, and
/// the 64-bit path has the whole row together.
pub(crate) fn store_line(
    registers: &Registers,
    tile_x: u32,
    y: u32,
    line: &Line,
    geometry: VramGeometry,
    store: &mut impl FnMut(usize, &[u8]),
) {
    if !inside(y, registers.clip_y, 10) {
        return;
    }
    let width = TILE_PIXELS >> bits(registers.scaler, 16, 1);
    let left = tile_x * width;
    let first = left.max(bits(registers.clip_x, 0, 11));
    let end = (left + width).min(bits(registers.clip_x, 16, 11) + 1);
    if first >= end {
        return;
    }
    let Some(bytes) = registers.pixel_bytes() else {
        return;
    };
    let mut row = [0; ROW];
    registers.pack(line, y, &mut row);
    let start = registers.write_address();
    let wide = bit(start, 24);
    let stride = 8 * bits(registers.write_stride, 0, 9);
    // A word boundary: a tile is 16 or 32 pixels wide.
    let address = (start & 0x00FF_FFFC).wrapping_add(y * stride + left * bytes);
    let place = |at: u32| geometry.place_fb_write(address.wrapping_add(at), wide);
    let (from, to) = ((first - left) * bytes, (end - left) * bytes);
    let part = &row[from as usize..to as usize];
    if wide && place(from) + part.len() <= geometry.bytes_usize() {
        store(place(from), part);
    } else if (from | to) % 4 == 0 {
        for (at, word) in (from..).step_by(4).zip(part.chunks_exact(4)) {
            store(place(at), word);
        }
    } else {
        // The window cuts a word.
        for (at, byte) in (from..).zip(part) {
            store(place(at), from_ref(byte));
        }
    }
}

/// Whether `position` is in the window of a clip register: smallest value in
/// the low half, largest in the high half.
const fn inside(position: u32, limits: u32, width: u32) -> bool {
    bits(limits, 0, width) <= position && position <= bits(limits, 16, width)
}

impl Registers {
    /// Start of the picture (quirks 1 and 2).
    const fn write_address(&self) -> u32 {
        let second = bit(self.scaler, 17) && bit(self.scaler, 18);
        self.write_start[second as usize] & 0x01FF_FFFC
    }

    /// Whether the picture goes to the 64-bit path, as a texture, and not to the
    /// one that the display reads (quirk 1).
    #[must_use]
    pub const fn draws_texture(&self) -> bool {
        bit(self.write_address(), 24)
    }

    /// The size of a stored pixel. The reserved format has none (quirk 8).
    const fn pixel_bytes(&self) -> Option<u32> {
        match bits(self.write_control, 0, 3) {
            0..=3 => Some(2),
            4 => Some(3),
            5 | 6 => Some(4),
            _ => None,
        }
    }

    /// Packs the pixels of a line at row `y`. Its first column is a multiple of
    /// four, the size of the pattern.
    fn pack(&self, line: &Line, y: u32, row: &mut [u8; ROW]) {
        let control = self.write_control;
        let added = if bit(control, 3) {
            PATTERN[(y % 4) as usize]
        } else {
            [0; 4]
        };
        let extra = bits(control, 8, 8);
        let threshold = bits(control, 16, 8);
        let join = |[_, red, green, blue]: [u32; 4], added: u32, green_width: u32| {
            high(red, added, 5) << (5 + green_width)
                | high(green, added, green_width) << 5
                | high(blue, added, 5)
        };
        let full = |[_, red, green, blue]: [u32; 4]| red << 16 | green << 8 | blue;
        match bits(control, 0, 3) {
            0 => {
                let top = extra >> 7 << 15;
                each::<2>(line, added, row, |colour, added| {
                    top | join(colour, added, 5)
                });
            }
            1 => each::<2>(line, added, row, |colour, added| join(colour, added, 6)),
            2 => each::<2>(line, added, row, |[alpha, red, green, blue], added| {
                alpha >> 4 << 12
                    | high(red, added, 4) << 8
                    | high(green, added, 4) << 4
                    | high(blue, added, 4)
            }),
            3 => each::<2>(line, added, row, |colour, added| {
                u32::from(colour[0] >= threshold) << 15 | join(colour, added, 5)
            }),
            4 => each::<3>(line, added, row, |colour, _| full(colour)),
            5 => each::<4>(line, added, row, |colour, _| extra << 24 | full(colour)),
            6 => each::<4>(line, added, row, |colour, _| colour[0] << 24 | full(colour)),
            _ => {}
        }
    }
}

/// The highest `width` bits of a component, after dithering (quirks 5 and 9).
fn high(part: u32, added: u32, width: u32) -> u32 {
    (part + (added >> (width - 4))).min(0xFF) >> (8 - width)
}

/// Stores the low `N` bytes of what `form` makes of each pixel and of the number
/// that dithering adds there.
fn each<const N: usize>(
    line: &Line,
    added: [u32; 4],
    row: &mut [u8; ROW],
    form: impl Fn([u32; 4], u32) -> u32,
) {
    for (x, (out, colour)) in row.chunks_exact_mut(N).zip(line).enumerate() {
        let word = form(colour.map(u32::from), added[x % 4]);
        out.copy_from_slice(&word.to_le_bytes()[..N]);
    }
}
