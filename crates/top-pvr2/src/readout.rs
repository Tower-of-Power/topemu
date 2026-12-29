// SPDX-License-Identifier: MPL-2.0
//! # Frame buffer read-out
//!
//! ## Overview
//!
//! The display reads the frame buffer back as 24-bit colours and one chroma
//! bit. [`read_line`] converts the pixels of one line. The video output of
//! `top-holly` decides which line is shown, where it starts and how long it is.
//!
//! ## Behaviour and quirks
//!
//! 1. The read-out does not filter or scale: the screen shows the pixels as
//!    they are stored. (official \[1] §3.4.11, confidence high)
//! 2. In the 16-bit formats the low bits of a component come from `fb_concat`
//!    in `FB_R_CTRL`, whatever the write cut off. (official \[1] §3.4.13 and
//!    §8.4.2, confidence high)
//! 3. The six bits of green take the low two bits of `fb_concat`. (official
//!    \[1] §8.4.2, confidence medium: the reference renderer \[2] takes the high
//!    two, U-5242)
//! 4. The chroma bit is 0 when the alpha of a 32-bit pixel is less than
//!    `fb_chroma_threshold`. (official \[1] §8.4.2, confidence high) It is 1
//!    here in the other formats, which have no alpha. (confidence low)
//! 5. The packed formats have blue in the lowest byte, as in
//!    [`crate::frame`]. (confidence medium)
//! 6. Reads are always on the 32-bit path. (official \[1] §8.4.2: the start
//!    address has no path bit; confidence high)
//!
//! ## Known unknowns
//!
//! U-5242 and U-5841 (16 MiB NAOMI narrow-view page/bank layout).
//!
//! ## References
//!
//! 1. Sega Enterprises, *Dreamcast / `Dev.Box` System Architecture*.
//! 2. `refsw-offline`, `src/refsw_lists.cpp`.
//!    <https://github.com/skmp/refsw-offline>
//! 3. `docs/research/naomi/README.md` §§1, 3, `docs/research/naomi/plan.md`
//!    §2.2, and `docs/unknowns/U-5841-naomi-vram-banks.md`.

use top_pvr2_format::{VramGeometry, bits};

/// A pixel on its way to the screen.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Output {
    /// Red, green, blue.
    pub colour: [u8; 3],
    /// The level of the CHROMA pin.
    pub chroma: bool,
}

/// Bytes of a pixel in the format that `control`, the value of `FB_R_CTRL`,
/// selects.
#[must_use]
pub const fn pixel_bytes(control: u32) -> u32 {
    match bits(control, 2, 2) {
        0 | 1 => 2,
        2 => 3,
        _ => 4,
    }
}

/// Reads one pixel for each element of `line`, the first at `address`, using
/// the VRAM geometry inferred from `memory` (`8 MiB` Dreamcast or `16 MiB`
/// NAOMI).
///
/// `memory` has the layout of [`crate::scene::Snapshot::memory`], `control` is
/// the value of `FB_R_CTRL`.
///
/// # Panics
///
/// When `memory` is shorter than 8 MiB.
pub fn read_line(memory: &[u8], control: u32, address: u32, line: &mut [Output]) {
    let geometry = VramGeometry::from_memory_len(memory.len());
    read_line_with(memory, control, address, line, geometry);
}

/// Reads one pixel for each element of `line`, the first at `address`, under
/// an explicit `geometry`.
///
/// # Panics
///
/// When `memory` is shorter than `geometry.bytes()`.
pub fn read_line_with(
    memory: &[u8],
    control: u32,
    address: u32,
    line: &mut [Output],
    geometry: VramGeometry,
) {
    let size = pixel_bytes(control);
    let mut address = address;
    for output in line {
        let mut bytes = [0; 4];
        for (n, byte) in (0..size).zip(&mut bytes) {
            *byte = memory[geometry.place_narrow(address.wrapping_add(n))];
        }
        *output = convert(control, u32::from_le_bytes(bytes));
        address = address.wrapping_add(size);
    }
}

fn convert(control: u32, pixel: u32) -> Output {
    let concat = bits(control, 4, 3);
    let five = |shift: u32| bits(pixel, shift, 5) << 3 | concat;
    let byte = |shift: u32| bits(pixel, shift, 8);
    let (colour, chroma) = match bits(control, 2, 2) {
        0 => ([five(10), five(5), five(0)], true),
        1 => (
            [five(11), bits(pixel, 5, 6) << 2 | concat & 3, five(0)],
            true,
        ),
        2 => ([byte(16), byte(8), byte(0)], true),
        _ => (
            [byte(16), byte(8), byte(0)],
            byte(24) >= bits(control, 8, 8),
        ),
    };
    Output {
        colour: colour.map(|value| value.to_le_bytes()[0]),
        chroma,
    }
}
