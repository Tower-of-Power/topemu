// SPDX-License-Identifier: MPL-2.0
//! Frame buffer formats and the hidden bits.
//!
//! 1. Main memory has nine bits for each byte. The processors see eight. The
//!    ninth bits of a halfword hold two bits of coverage or of the depth
//!    delta (`doc-verified` \[2]).
//! 2. A 16-bit RGBA pixel keeps the upper five bits of each colour, and the
//!    blender reads the other three as zero. The upper bit of the three
//!    coverage bits is its alpha bit and the lower two are hidden. In any other 16-bit format the upper byte is red and bits 7..5
//!    are the coverage (`reference` \[4]).
//! 3. A 32-bit pixel has the coverage in bits 7..5. Both hidden bits of its
//!    upper halfword repeat the lowest green bit, and those of the lower one
//!    are zero (`reference` \[4]).
//! 4. An 8-bit pixel stores red at even addresses and green at odd ones. It
//!    has no coverage and reads as full (`reference` \[4]).
//! 5. The hidden bits of an 8-bit pair repeat the lowest bit of the odd byte.
//!    Pixels pass through a buffer of eight halfwords. If only the even byte
//!    of a pair is written, its hidden bit is the one that this place of the
//!    buffer had before (`reference` \[4]). A pixel that was rejected also
//!    changes the buffer in the reference; this is not modelled.
//! 6. A 4-bit image takes a zero byte for each pixel and reads as black with
//!    full coverage. Filling one stops the chip (`reference` \[4]). The
//!    hidden bit of the byte becomes zero here; \[4] does not say.
//! 7. Without "image read" the colour of the last read stays, and the
//!    coverage is full (`reference` \[4]).
//! 8. Filling repeats the 32-bit fill register by address. The hidden bits of
//!    a halfword repeat its lowest bit (`reference` \[4]). On an 8-bit image
//!    \[4] shifts the register by the wrong amount; the bytes here follow
//!    from the rule for the wider images.

use crate::combine::Color;
use crate::command::{Image, other_modes as mode};
use crate::load::TextureSource;
use top_state::pod_struct;

/// Address space of the RDP.
const ADDRESS: u32 = 0xff_ffff;
/// Format code of RGBA images.
const RGBA: u8 = 0;

/// Main memory as the drawing side sees it, with the hidden bits. Bit 1 of a
/// pair of hidden bits belongs to the byte at the even address.
pub trait Dram: TextureSource {
    /// The halfword at an even address and its two hidden bits.
    fn read_half(&mut self, address: u32) -> (u16, u8);
    /// Reads halfwords in a row from an even address on, as so many
    /// [`Dram::read_half`] do, if all of them are there and none of these
    /// reads would change a state. Otherwise returns false, and what is in
    /// `halves` has no meaning. A memory without a fast way never does it.
    fn read_halves(&mut self, _address: u32, _halves: &mut [(u16, u8)]) -> bool {
        false
    }
    /// Writes a halfword at an even address with its two hidden bits.
    fn write_half(&mut self, address: u32, value: u16, hidden: u8);
    /// Writes a byte and its hidden bit.
    fn write_byte(&mut self, address: u32, value: u8, hidden: bool);
}

/// The buffer between pixels and memory (rule 5).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct WriteBuffer {
    /// Hidden bits of the last eight halfwords, by address.
    hidden: [u8; 8],
    /// An even byte waits here for its pair: address, plus one.
    waiting: u32,
    value: u8,
}

impl Default for WriteBuffer {
    fn default() -> Self {
        Self::blank()
    }
}

impl WriteBuffer {
    /// The value before anything has happened.
    pub(crate) const fn blank() -> Self {
        Self {
            hidden: [0; 8],
            waiting: 0,
            value: 0,
        }
    }
}

/// Halfword hidden bits that repeat one bit.
const fn repeated(bit: u32) -> u8 {
    if bit & 1 == 0 { 0 } else { 3 }
}

impl WriteBuffer {
    /// Clears a pending even-byte write from before a non-8-bit batch.
    pub(crate) const fn clear_waiting(&mut self) {
        self.waiting = 0;
    }

    /// Updates one slot of the hidden-bit history when merging bands.
    pub(crate) const fn set_hidden(&mut self, slot: usize, hidden: u8) {
        self.hidden[slot] = hidden;
    }

    /// Starts a primitive on an 8-bit image.
    pub(crate) fn start(&mut self, image: Image) {
        self.waiting = 0;
        if image.size == 1 {
            self.hidden[0] &= !2;
            self.hidden[4] &= !2;
        }
    }

    fn place(address: u32) -> usize {
        (address >> 1 & 7) as usize
    }

    fn half(&mut self, memory: &mut impl Dram, address: u32, value: u16, hidden: u8) {
        let address = address & ADDRESS & !1;
        self.hidden[Self::place(address)] = hidden;
        memory.write_half(address, value, hidden);
    }

    /// Writes one byte of an 8-bit pair.
    pub(crate) fn byte(&mut self, memory: &mut impl Dram, address: u32, value: u8) {
        let address = address & ADDRESS;
        let place = Self::place(address);
        if address & 1 == 0 {
            let hidden = self.hidden[place] & 2 != 0;
            memory.write_byte(address, value, hidden);
            (self.waiting, self.value) = (address + 1, value);
            return;
        }
        self.hidden[place] = repeated(u32::from(value));
        memory.write_byte(address, value, value & 1 != 0);
        // The even byte of the pair was written just before.
        if self.waiting == address {
            memory.write_byte(address - 1, self.value, value & 1 != 0);
        }
        self.waiting = 0;
    }
}

/// Colour and coverage read from the frame buffer. `None` leaves the colour
/// of the pixel before.
pub(crate) fn read(
    memory: &mut impl Dram,
    image: Image,
    modes: u64,
    pixel: u32,
) -> (Option<[i32; 3]>, i32) {
    let enabled = modes & mode::IMAGE_READ != 0;
    let at = |shift: u32| image.address.wrapping_add(pixel << shift) & ADDRESS;
    match image.size {
        0 => (Some([0; 3]), 7),
        _ if !enabled => (None, 7),
        1 => {
            let [value, ..] = memory.read(at(0));
            (Some([i32::from(value); 3]), 7)
        }
        2 => {
            let (word, hidden) = memory.read_half(at(1) & !1);
            let word = i32::from(word);
            if image.format == RGBA {
                let five = |shift: i32| (word >> shift & 31) << 3;
                let coverage = (word & 1) << 2 | i32::from(hidden & 3);
                (Some([five(11), five(6), five(1)]), coverage)
            } else {
                (Some([word >> 8; 3]), word >> 5 & 7)
            }
        }
        _ => {
            let [r, g, b, a, ..] = memory.read(at(2) & !3);
            (Some([r, g, b].map(i32::from)), i32::from(a >> 5))
        }
    }
}

/// Writes a pixel. `coverage` is the value to store, 0 to 7.
pub(crate) fn write(
    memory: &mut impl Dram,
    buffer: &mut WriteBuffer,
    image: Image,
    pixel: u32,
    color: Color,
    coverage: i32,
) {
    let at = |shift: u32| image.address.wrapping_add(pixel << shift) & ADDRESS;
    let [r, g, b, _] = color;
    match image.size {
        0 => memory.write_byte(at(0), 0, false),
        1 => {
            let address = at(0);
            buffer.byte(memory, address, if address & 1 == 0 { r } else { g } as u8);
        }
        2 => {
            let (word, hidden) = if image.format == RGBA {
                let color = (r & 0xf8) << 8 | (g & 0xf8) << 3 | (b & 0xf8) >> 2;
                (color | coverage >> 2, coverage as u8 & 3)
            } else {
                (r << 8 | coverage << 5, 0)
            };
            buffer.half(memory, at(1), word as u16, hidden);
        }
        _ => {
            let address = at(2) & !3;
            let hidden = repeated(g as u32);
            buffer.half(memory, address, (r << 8 | g) as u16, hidden);
            buffer.half(memory, address + 2, (b << 8 | coverage << 5) as u16, 0);
        }
    }
}

/// Fills a pixel. The image is not a 4-bit one.
pub(crate) fn fill(
    memory: &mut impl Dram,
    buffer: &mut WriteBuffer,
    image: Image,
    pixel: u32,
    color: u32,
) {
    let at = |shift: u32| image.address.wrapping_add(pixel << shift) & ADDRESS;
    let halves = [(color >> 16) as u16, color as u16];
    let mut half = |address: u32| {
        let value = halves[(address >> 1 & 1) as usize];
        buffer.half(memory, address, value, repeated(u32::from(value)));
    };
    match image.size {
        1 => {
            let address = at(0);
            let value = color.to_be_bytes()[(address & 3) as usize];
            buffer.byte(memory, address, value);
        }
        2 => half(at(1)),
        _ => {
            let address = at(2) & !3;
            half(address);
            half(address + 2);
        }
    }
}

pod_struct!(WriteBuffer { 1 => hidden: [u8; 8], 2 => waiting: u32, 3 => value: u8 });
