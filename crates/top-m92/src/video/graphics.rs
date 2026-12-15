// SPDX-License-Identifier: MPL-2.0
//! Leo graphics in the cartridge's PSRAM bus order. See the parent module
//! for references. Each decoded word contains eight pens, leftmost in bits
//! 0..3, so playfields and objects can use the same chunk renderer.

use alloc::{boxed::Box, vec};

pub(super) struct Graphics {
    tiles: Box<[u32]>,
    objects: Box<[u32]>,
}

impl Graphics {
    pub(super) fn new(psram: &[u8]) -> Self {
        Self {
            tiles: unpack(&psram[0x38_0000..0x48_0000], &psram[0xa8_0000..0xb8_0000]),
            objects: unpack(&psram[0x18_0000..0x38_0000], &psram[0x88_0000..0xa8_0000]),
        }
    }

    pub(super) fn tile(&self, code: u16, row: usize) -> u32 {
        self.tiles[usize::from(code) * 8 + row]
    }

    pub(super) fn object(&self, code: usize, row: usize, half: usize) -> u32 {
        self.objects[(code & 0x7fff) * 32 + row * 2 + half]
    }
}

// One bit from each plane contributes to each pen. The first byte of
// each bus word carries the more significant of the two planes.
fn unpack(low: &[u8], high: &[u8]) -> Box<[u32]> {
    let spread: [u32; 256] = core::array::from_fn(|byte| {
        let mut pens = 0;
        for x in 0..8 {
            pens |= ((u32::try_from(byte).unwrap() >> (7 - x)) & 1) << (x * 4);
        }
        pens
    });
    let pair = |bytes: &[u8]| spread[usize::from(bytes[1])] | (spread[usize::from(bytes[0])] << 1);
    let mut result = vec![0; low.len() / 2].into_boxed_slice();
    for ((word, lo), hi) in result
        .iter_mut()
        .zip(low.chunks_exact(2))
        .zip(high.chunks_exact(2))
    {
        *word = pair(lo) | (pair(hi) << 2);
    }
    result
}
