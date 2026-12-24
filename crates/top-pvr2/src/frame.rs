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
//!    high) They count pixels of the frame buffer here, after the horizontal
//!    scaler. (confidence low)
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
//!
//! ## Not implemented
//!
//! The dither pattern and the vertical scaler (U-5227). Both write the picture
//! as if they were off.
//!
//! ## References
//!
//! 1. Sega Enterprises, *Dreamcast / `Dev.Box` System Architecture*.
//! 2. `refsw-offline`, `src/refsw_lists.cpp`.
//!    <https://github.com/skmp/refsw-offline>

use core::slice::from_mut;

use top_pvr2_format::region::{RegionControl, TILE_PIXELS};
use top_pvr2_format::texture::{SIZE, view32_to_view64};
use top_pvr2_format::{bit, bits};

use crate::scene::{Registers, Snapshot};
use crate::series::{Canvas, Series, collect};
use crate::shade::Accumulators;
use crate::texture::Colour;

/// Draws all tiles of `snapshot` into `memory`, which has the layout of
/// [`Snapshot::memory`], one after the other. [`Series`] is the way to draw
/// several at a time.
///
/// # Panics
///
/// When a memory is shorter than 8 MiB.
pub fn render(snapshot: &Snapshot<'_>, memory: &mut [u8]) {
    let mut series = Series::new(&snapshot.registers);
    let mut canvas = Canvas::default();
    while !series.deal(snapshot, from_mut(&mut canvas)).is_empty() {
        canvas.draw(snapshot);
        collect(snapshot, from_mut(&mut canvas), memory);
    }
}

/// Writes the primary buffers of the tile that `control` names, row by row.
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
    store_tile(registers, control, buffers, &mut into(memory));
}

/// Stores bytes at their place in `memory`.
pub(crate) fn into(memory: &mut [u8]) -> impl FnMut(usize, &[u8]) {
    move |at, bytes| memory[at..at + bytes.len()].copy_from_slice(bytes)
}

/// Gives `store` each pixel of a tile. The four bytes of a word are together
/// in the memory, whatever the path.
pub(crate) fn store_tile(
    registers: &Registers,
    control: RegionControl,
    buffers: &[Accumulators],
    store: &mut impl FnMut(usize, &[u8]),
) {
    let start = registers.write_address();
    let stride = 8 * bits(registers.write_stride, 0, 9);
    let half = bit(registers.scaler, 16);
    let columns = if half { TILE_PIXELS / 2 } else { TILE_PIXELS };
    for row in 0..TILE_PIXELS {
        let y = control.tile_y() * TILE_PIXELS + row;
        if !inside(y, registers.clip_y, 10) {
            continue;
        }
        for column in 0..columns {
            let x = control.tile_x() * columns + column;
            if !inside(x, registers.clip_x, 11) {
                continue;
            }
            let at = |column: u32| buffers[(row * TILE_PIXELS + column) as usize][0];
            let colour = if half {
                average(at(2 * column), at(2 * column + 1))
            } else {
                at(column)
            };
            let Some((word, bytes)) = registers.packed(colour) else {
                return;
            };
            let address = start.wrapping_add(y * stride + x * bytes);
            let word = word.to_le_bytes();
            if bytes == 3 {
                for (n, byte) in (0..bytes).zip(word) {
                    store(place(address.wrapping_add(n)), &[byte]);
                }
            } else {
                store(place(address), &word[..bytes as usize]);
            }
        }
    }
}

/// Where a byte of the frame buffer is on the 64-bit path (quirk 1).
const fn place(address: u32) -> usize {
    let place = if bit(address, 24) {
        address & (SIZE - 1)
    } else {
        view32_to_view64(address)
    };
    place as usize
}

/// Whether `position` is in the window of a clip register: smallest value in
/// the low half, largest in the high half.
const fn inside(position: u32, limits: u32, width: u32) -> bool {
    bits(limits, 0, width) <= position && position <= bits(limits, 16, width)
}

fn average(left: Colour, right: Colour) -> Colour {
    core::array::from_fn(|n| left[n].midpoint(right[n]))
}

impl Registers {
    /// Start of the picture (quirks 1 and 2).
    const fn write_address(&self) -> u32 {
        let second = bit(self.scaler, 17) && bit(self.scaler, 18);
        self.write_start[second as usize] & 0x01FF_FFFC
    }

    /// The stored form of a pixel and its size in bytes.
    fn packed(&self, colour: Colour) -> Option<(u32, u32)> {
        let control = self.write_control;
        let extra = bits(control, 8, 8);
        let [alpha, red, green, blue] = colour.map(u32::from);
        let join = |green_width: u32| {
            let shift = 5 + green_width;
            red >> 3 << shift | green >> (8 - green_width) << 5 | blue >> 3
        };
        let full = red << 16 | green << 8 | blue;
        Some(match bits(control, 0, 3) {
            0 => (extra >> 7 << 15 | join(5), 2),
            1 => (join(6), 2),
            2 => (
                alpha >> 4 << 12 | red >> 4 << 8 | green >> 4 << 4 | blue >> 4,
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
