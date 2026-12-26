// SPDX-License-Identifier: MPL-2.0
//! Text background screen maps and serialized pattern shifts (note 4).
//!
//! **Proved.** [`AgbPpu::text_span`] replaces eight [`AgbPpu::text_fetch`]
//! calls only for a fresh packet with all eight outputs visible and the
//! next map sample on the eighth slot. The layer must have the BG bus to
//! itself. It reads pattern halfwords in shift order (even on latch reads)
//! and leaves the next map packet just as the last slot would. Ends and
//! packets out of phase after a register change use individual slots.

use top_state::pod_struct;

use crate::{AgbPpu, WIDTH, affine::is_text, memory::halfword};

#[derive(Clone, Copy)]
pub(super) struct TextBg {
    packet: Option<TextPacket>,
    pub(super) pixels: [u8; WIDTH],
}

impl Default for TextBg {
    fn default() -> Self {
        Self {
            packet: None,
            pixels: [0; WIDTH],
        }
    }
}

pod_struct!(TextBg {
    1 => packet: Option<TextPacket>,
    2 => pixels: [u8; WIDTH],
});

#[derive(Clone, Copy, Default)]
struct TextPacket {
    row: u32,
    banks: u8,
    depth8: bool,
    flip: bool,
    consumed: u8,
    shift: u16,
}

pod_struct!(TextPacket {
    1 => row: u32,
    2 => banks: u8,
    3 => depth8: bool,
    4 => flip: bool,
    5 => consumed: u8 => 0..9,
    6 => shift: u16,
});

impl TextBg {
    pub(super) fn valid(&self) -> bool {
        // The largest row is char block 3, 8bpp tile 1023, row 7.
        // BG addresses past the bank boundary read the latch (note 2).
        self.packet.is_none_or(|packet| {
            packet.consumed < 8 && packet.row <= 0x1bff8 && packet.row.trailing_zeros() >= 2
        })
    }
}

impl AgbPpu {
    pub(super) fn text_slot(&mut self, cycle: u16) {
        let bg = usize::from(cycle & 3);
        if cycle == 0 || !is_text(self.video_mode(), bg) || !self.enabled(0x100 << bg) {
            return;
        }
        self.text_fetch(bg, cycle);
    }

    /// One slot of an enabled text layer, after cycle 0.
    pub(super) fn text_fetch(&mut self, bg: usize, cycle: u16) {
        let q = cycle / 4;
        let mut index = 0;
        if let Some(mut packet) = self.state.base.text[bg].packet {
            index = packet.shift(self);
            self.state.base.text[bg].packet = (packet.consumed < 8).then_some(packet);
        }
        if let Some(x) = q.checked_sub(9).filter(|x| usize::from(*x) < WIDTH) {
            self.state.base.text[bg].pixels[usize::from(x)] = index;
        }
        self.text_map(bg, cycle);
    }

    /// Only this layer samples the BG latch in these cycles.
    pub(super) fn text_span(&mut self, bg: usize, first: u16, last: u16) {
        let slot = u16::try_from(bg).unwrap_or_default();
        let mut cycle = first + (slot.wrapping_sub(first) & 3);
        let scroll = self.state.base.regs[8 + 2 * bg] & 7;
        while cycle <= last {
            let q = cycle / 4;
            if cycle + 28 <= last
                && (9..=241).contains(&q)
                && (q + scroll) & 7 == 1
                && let Some(packet) = self.state.base.text[bg].packet
                && packet.consumed == 0
            {
                let x = usize::from(q - 9);
                let row = packet.pixels(self);
                self.state.base.text[bg].pixels[x..x + 8].copy_from_slice(&row);
                self.text_map(bg, cycle + 28);
                cycle += 32;
            } else {
                self.text_fetch(bg, cycle);
                cycle += 4;
            }
        }
    }

    fn text_map(&mut self, bg: usize, cycle: u16) {
        let hofs = self.state.base.regs[8 + 2 * bg];
        let tile_phase = cycle / 4 + (hofs & 7);
        if cycle < 1007 && tile_phase != 0 && tile_phase % 8 == 0 {
            let control = self.state.base.regs[4 + bg];
            let tx = hofs / 8 + tile_phase / 8 - 1;
            let phase = if control & 0x40 != 0 {
                self.state.compose.bg_y
            } else {
                0
            };
            let source_y = (u16::from(self.state.base.line) + self.state.base.regs[9 + 2 * bg])
                .wrapping_sub(u16::from(phase));
            let entry = self.sample_bg_halfword(map_address(control, tx, source_y / 8));
            if cycle <= 1003 {
                self.state.base.text[bg].packet =
                    Some(TextPacket::new(control, entry, source_y & 7));
            }
        }
    }

    /// Read a text map entry by tile coordinate, with the layer's map wrapping.
    /// This reads physical VRAM without touching the simulated BG data latch.
    #[must_use]
    pub fn tilemap_entry(&self, bg: u8, tx: u16, ty: u16) -> Option<u16> {
        let control = *self.state.base.regs[4..8].get(usize::from(bg))?;
        Some(halfword(&self.vram, map_address(control, tx, ty)))
    }

    /// Decode one texel from a physical 8×8 tile at a byte offset in VRAM.
    /// Returns the raw palette index, including zero.
    #[must_use]
    pub fn tile_texel(&self, base: u32, depth8: bool, x: u8, y: u8) -> Option<u8> {
        if x >= 8 || y >= 8 {
            return None;
        }
        let offset = if depth8 { y * 8 + x } else { y * 4 + x / 2 };
        let addr = usize::try_from(base.checked_add(u32::from(offset))?).ok()?;
        let byte = self.vram.get(addr)?;
        Some(if depth8 {
            byte
        } else {
            (byte >> ((x & 1) * 4)) & 15
        })
    }
}

fn map_address(control: u16, tx: u16, ty: u16) -> u32 {
    let wide = (control >> 14) & 1;
    let tall = control >> 15;
    let tx = tx & (31 + wide * 32);
    let ty = ty & (31 + tall * 32);
    let block = ((control >> 8) & 31) + tx / 32 + (1 + wide) * (ty / 32);
    u32::from(block) * 0x800 + 2 * u32::from((ty & 31) * 32 + (tx & 31))
}

impl TextPacket {
    fn new(control: u16, entry: u16, y: u16) -> Self {
        let depth8 = control & 0x80 != 0;
        let stride = if depth8 { 8 } else { 4 };
        let ty = if entry & 0x800 != 0 { 7 - y } else { y };
        Self {
            row: u32::from(control & 0x0c) * 0x1000
                + u32::from(entry & 0x3ff) * 8 * stride
                + u32::from(ty) * stride,
            banks: if depth8 {
                0
            } else {
                (entry >> 8).to_le_bytes()[0] & 0xf0
            },
            depth8,
            flip: entry & 0x400 != 0,
            consumed: 0,
            shift: 0,
        }
    }

    fn pattern(self, ppu: &mut AgbPpu, per_halfword: u8) -> u16 {
        let pos = if self.flip {
            7 - self.consumed
        } else {
            self.consumed
        };
        let word = ppu.sample_bg_halfword(self.row + 2 * u32::from(pos / per_halfword));
        match (self.depth8, self.flip) {
            (_, false) => word,
            (true, true) => word.swap_bytes(),
            (false, true) => {
                ((word & 0x000f) << 12)
                    | ((word & 0x00f0) << 4)
                    | ((word & 0x0f00) >> 4)
                    | ((word & 0xf000) >> 12)
            }
        }
    }

    fn pixels(mut self, ppu: &mut AgbPpu) -> [u8; 8] {
        let mut row = [0; 8];
        if self.depth8 {
            for pair in row.chunks_exact_mut(2) {
                pair.copy_from_slice(&self.pattern(ppu, 2).to_le_bytes());
                self.consumed += 2;
            }
        } else {
            for group in row.chunks_exact_mut(4) {
                let [a, b] = self.pattern(ppu, 4).to_le_bytes();
                group.copy_from_slice(&[a & 15, a >> 4, b & 15, b >> 4]);
                self.consumed += 4;
            }
        }
        if self.banks != 0 {
            for pixel in &mut row {
                if *pixel != 0 {
                    *pixel |= self.banks;
                }
            }
        }
        row
    }

    fn shift(&mut self, ppu: &mut AgbPpu) -> u8 {
        if self.consumed >= 8 {
            return 0;
        }
        let per_halfword = if self.depth8 { 2 } else { 4 };
        if self.consumed % per_halfword == 0 {
            self.shift = self.pattern(ppu, per_halfword);
        }
        let bits = if self.depth8 { 8 } else { 4 };
        let raw = self.shift.to_le_bytes()[0] & if self.depth8 { 255 } else { 15 };
        self.shift >>= bits;
        self.consumed += 1;
        if raw == 0 { 0 } else { self.banks | raw }
    }
}
