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

use core::slice::from_mut;

use top_pvr2_format::region::{RegionControl, TILE_PIXELS};
use top_pvr2_format::{VramGeometry, bit, bits};

use crate::cache::TextureCache;
use crate::scale::{Line, Scaler};
use crate::scene::{Registers, Snapshot};
use crate::series::{Canvas, Series};
use crate::shade::Accumulators;
use crate::texture::Colour;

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

/// Packs a scaled line. The four bytes of a word are together in the memory,
/// whatever the path.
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
    let start = registers.write_address();
    let wide = bit(start, 24);
    let base = start & 0x00FF_FFFC;
    let stride = 8 * bits(registers.write_stride, 0, 9);
    let width = TILE_PIXELS >> bits(registers.scaler, 16, 1);
    let left = tile_x * width;
    for (x, &colour) in (left..left + width).zip(line) {
        if !inside(x, registers.clip_x, 11) {
            continue;
        }
        let Some((word, bytes)) = registers.packed(colour, [x, y]) else {
            return;
        };
        let address = base.wrapping_add(y * stride + x * bytes);
        let word = word.to_le_bytes();
        if bytes == 3 {
            for (n, byte) in (0..bytes).zip(word) {
                store(
                    geometry.place_fb_write(address.wrapping_add(n), wide),
                    &[byte],
                );
            }
        } else {
            store(
                geometry.place_fb_write(address, wide),
                &word[..bytes as usize],
            );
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

    /// The stored form of the pixel at a column and row, and its size in bytes.
    fn packed(&self, colour: Colour, [x, y]: [u32; 2]) -> Option<(u32, u32)> {
        let control = self.write_control;
        let added = if bit(control, 3) {
            PATTERN[(y % 4) as usize][(x % 4) as usize]
        } else {
            0
        };
        let extra = bits(control, 8, 8);
        let [alpha, red, green, blue] = colour.map(u32::from);
        // The highest `width` bits of a component.
        let high = |part: u32, width: u32| (part + (added >> (width - 4))).min(0xFF) >> (8 - width);
        let join = |green_width: u32| {
            let shift = 5 + green_width;
            high(red, 5) << shift | high(green, green_width) << 5 | high(blue, 5)
        };
        let full = red << 16 | green << 8 | blue;
        Some(match bits(control, 0, 3) {
            0 => (extra >> 7 << 15 | join(5), 2),
            1 => (join(6), 2),
            2 => (
                alpha >> 4 << 12 | high(red, 4) << 8 | high(green, 4) << 4 | high(blue, 4),
                2,
            ),
            3 => {
                let opaque = alpha >= bits(control, 16, 8);
                (u32::from(opaque) << 15 | join(5), 2)
            }
            4 => (full, 3),
            5 => (extra << 24 | full, 4),
            6 => (alpha << 24 | full, 4),
            _ => return None,
        })
    }
}
