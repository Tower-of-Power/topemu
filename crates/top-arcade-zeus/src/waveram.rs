// SPDX-License-Identifier: MPL-2.0
//! Eight-byte blocks, four independently enabled halfwords. See reference 3.
use crate::{high, low};
use top_state::{MemBlock, MemClass, MemId};

pub(crate) struct Wave {
    pub banks: [MemBlock; 2],
}

pub(crate) fn compact(address: u32) -> usize {
    ((address as usize >> 12) & 0x7ff) * 512 + (address as usize & 0x1ff)
}

pub(crate) fn expanded(address: u32) -> usize {
    usize::from(high(address)) * 512 + (address as usize & 0x1ff)
}

fn half(bank: &MemBlock, lane: usize) -> u16 {
    let pos = (lane * 2) & (bank.len() - 1);
    let bytes = bank.bytes();
    u16::from_le_bytes([bytes[pos], bytes[pos + 1]])
}

fn store(bank: &mut MemBlock, lane: usize, value: u16) {
    let pos = (lane * 2) & (bank.len() - 1);
    let ok = bank.write(pos, &value.to_le_bytes());
    debug_assert!(ok);
}

fn colour_lane(base: usize, x: u16, y: u16) -> usize {
    (base + usize::from(y) * 256 + usize::from(x & 0x1ff) / 2) * 4 + usize::from(x & 1)
}

impl Wave {
    pub fn new() -> Self {
        let bank = |key, len| {
            MemBlock::new(
                MemId {
                    path: [3, 0, 0, 0],
                    key,
                },
                MemClass::Volatile,
                len,
            )
        };
        Self {
            banks: [bank(1, 8 << 20), bank(2, 2 << 20)],
        }
    }

    pub fn block(&self, bank: usize, block: usize) -> [u32; 2] {
        let data = &self.banks[bank];
        core::array::from_fn(|i| {
            let at = block * 4 + i * 2;
            u32::from(half(data, at)) | (u32::from(half(data, at + 1)) << 16)
        })
    }

    pub fn write(&mut self, bank: usize, block: usize, words: [u32; 2], enable: u32) {
        let lanes = [low(words[0]), high(words[0]), low(words[1]), high(words[1])];
        for (i, value) in lanes.into_iter().enumerate() {
            if enable & (1 << i) != 0 {
                store(&mut self.banks[bank], block * 4 + i, value);
            }
        }
    }

    pub fn pixel(&self, base: usize, x: u16, y: u16) -> [u16; 2] {
        let at = colour_lane(base, x, y);
        [half(&self.banks[1], at), half(&self.banks[1], at + 2)]
    }

    pub fn plot(&mut self, base: usize, x: u16, y: u16, colour: u16, depth: Option<u16>) {
        let at = colour_lane(base, x, y);
        store(&mut self.banks[1], at, colour);
        if let Some(depth) = depth {
            store(&mut self.banks[1], at + 2, depth);
        }
    }

    fn index(&self, descriptor: u32, x: usize, y: usize) -> u8 {
        let pitch = 512_usize >> ((descriptor >> 22) & 0x7);
        let row = ((descriptor as usize >> 26) << 16) | usize::from(low(descriptor) & 0xfffe);
        let height = if (descriptor >> 16) & 0x3 == 1 { 2 } else { 4 };
        let width = 8 / height;
        let packed = descriptor & 0x20_0000 == 0;
        let column = if packed { x / 2 } else { x };
        let tile = (row + y / height * height) * pitch + column / width * 8;
        let offset = tile + (y % height) * width + column % width;
        let byte = self.banks[0].bytes()[offset & 0x7f_ffff];
        if packed {
            (byte >> ((x & 1) * 4)) & 0xf
        } else {
            byte
        }
    }

    pub fn sample(
        &self,
        descriptor: u32,
        palette: u32,
        control: u32,
        uv: [u32; 2],
    ) -> Option<[u32; 3]> {
        let [u, v] = uv;
        let column = (u >> 8) as usize;
        let row = (v >> 8) as usize + usize::from(low(control));
        let taps = [0_usize, 1, 2, 3].map(|i| self.index(descriptor, column + i % 2, row + i / 2));
        let dx = u & 0xff;
        let dy = v & 0xff;
        let nearest = taps[usize::from(dx > 128) + 2 * usize::from(dy > 128)];
        let keyed = control & 0x1_0000 != 0;
        if keyed && nearest == 0 {
            return None;
        }
        let colours = taps.map(|index| {
            let entry = if keyed && index == 0 { nearest } else { index };
            rgb(half(
                &self.banks[0],
                compact(palette) * 4 + usize::from(entry),
            ))
        });
        Some(core::array::from_fn(|channel| {
            let [tl, tr, bl, br] = colours.map(|pixel| pixel[channel]);
            let top = tl * (256 - dx) + tr * dx;
            let bottom = bl * (256 - dx) + br * dx;
            (top * (256 - dy) + bottom * dy) >> 16
        }))
    }
}

pub(crate) fn rgb(colour: u16) -> [u32; 3] {
    [10_u32, 5, 0].map(|shift| {
        let channel = u32::from((colour >> shift) & 0x1f_u16);
        (channel << 3) | (channel >> 2)
    })
}
