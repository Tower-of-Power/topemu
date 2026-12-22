// SPDX-License-Identifier: MPL-2.0
//! PC-FXGA board additions to the console bus and encoder.
//!
//! 1. **Aurora decode (official).** Aurora decodes I/O 00500000–005FFFFF and memory 80500000–805FFFFF.
//!    Halfwords use chip-relative offsets, and a word store to the FIFO
//!    transfers low half first. Other Aurora word stores and byte stores
//!    have no effect (U-1753, U-1759). IRQ follows Aurora on bit 0.
//! 2. **Board straps.** Program KING's 4-Mbit DRAM mode at startup. The modeled retail board has
//!    2 MiB of main RAM, 1 MiB of KRAM, and nominal 9-bit/16-bank Aurora
//!    straps. Gate-array revision reads zero pending U-1755.
//! 3. **Parallel ports (single-source).** The hostless 8-byte parallel latch overrides F8000000–FFEFFFFF.
//!    The handshake is single-source and still needs media validation
//!    (U-1754). The gate-array revision register is at port 0CC0.
//! 4. **Video and time.** Aurora advances on the same master-clock grid as KING. It receives
//!    the encoder's active-low sync and every dot, including blank dots.
//!    Its HSYNC falls at line clock 1097 (5 MHz) or 1098 (7 MHz), inferred
//!    from the official settings: `EHB` 61 narrow and 82 wide then start at
//!    KING dot 0, and the widest recommended window (`EHB` 103) ends at the
//!    right edge. VSYNC is taken at that edge, so `EVB` 22 is raster 22.
//!    The real pin edges are unmeasured (U-1743).
//!    Its selected output follows the lower VDC input's 9-bit interpretation.
//!    A selected transparent dot still displaces the VDC. U-1752 tracks
//!    the upper bits in full 12-bit mode.
//!
//! See the [Aurora board and video specification](top_huc6273),
//! the [console board specification](super::board), and ADR-0037 §11.

use top_huc6273::{HuC6273, Straps, TextureBanks};
use top_v810::{Space, Width, WordBus};

use super::huc6261::{Huc6261, RASTER_STEP_CLOCK, VSYNC_END_RASTER, VdcPixel};

pub(super) const STRAPS: Straps = Straps {
    wide_texels: false,
    banks: TextureBanks::Sixteen,
    revision: 0,
};
pub(super) const BOARD_PATH: [u8; 4] = *b"FXGA";

pub(super) struct Fxga {
    pub aurora: HuC6273,
    pub parallel: u64,
}

impl Fxga {
    pub fn new() -> Self {
        Self {
            aurora: HuC6273::new(STRAPS),
            parallel: 0,
        }
    }

    pub fn reset(&mut self) {
        self.aurora.write16(0x2e, 2);
        self.parallel = 0;
    }

    pub fn king_mode(king: &mut top_huc6272::King) {
        assert!(king.write_port(0x600, 0x61));
        assert!(king.write_port(0x604, 1));
        assert!(king.write_port(0x600, 0));
    }

    fn aurora_offset(space: Space, address: u32) -> Option<u32> {
        let address = if space == Space::Io {
            address & 0x7fff_ffff
        } else {
            address ^ 0x8000_0000
        };
        (0x0050_0000..=0x005f_ffff)
            .contains(&address)
            .then_some(address & 0xf_ffff)
    }

    pub(super) fn debugger_write_port(space: Space, address: u32, width: Width) -> Option<u32> {
        let offset = Self::aurora_offset(space, address)?;
        match width {
            Width::Half if offset & 1 == 0 => Some(offset),
            Width::Word if offset == 0 => Some(0),
            _ => None,
        }
    }

    fn parallel_port(space: Space, address: u32) -> bool {
        space != Space::Io && (0xf800_0000..0xfff0_0000).contains(&address)
    }

    pub fn claim(space: Space, address: u32) -> Option<WordBus> {
        if Self::aurora_offset(space, address).is_some() {
            Some(WordBus::Native32)
        } else if Self::parallel_port(space, address)
            || matches!(
                (space, address & !1),
                (Space::Io, 0xcc0) | (Space::Memory, 0x8000_0cc0)
            )
        {
            Some(WordBus::Split16)
        } else {
            None
        }
    }

    pub fn read(&self, space: Space, address: u32, width: Width) -> u32 {
        if let Some(offset) = Self::aurora_offset(space, address) {
            let word = self.aurora.read16(offset & !1);
            return match width {
                Width::Byte => u32::from(word.to_le_bytes()[(offset & 1) as usize]),
                Width::Half => u32::from(word),
                Width::Word => u32::from(word) | (u32::from(self.aurora.read16(offset + 2)) << 16),
            };
        }
        if Self::parallel_port(space, address) {
            let bytes = self.parallel.to_le_bytes();
            let index = (address & 7) as usize;
            return match width {
                Width::Byte => u32::from(bytes[index]),
                Width::Half | Width::Word => {
                    u32::from(u16::from_le_bytes([bytes[index], bytes[(index + 1) & 7]]))
                }
            };
        }
        0
    }

    pub fn write(&mut self, space: Space, address: u32, width: Width, data: u32) {
        if let Some(offset) = Self::aurora_offset(space, address) {
            let [lo, hi, ..] = data.to_le_bytes();
            match width {
                Width::Half => self.aurora.write16(offset, u16::from_le_bytes([lo, hi])),
                Width::Word => self.aurora.write32(offset, data),
                Width::Byte => {}
            }
        } else if Self::parallel_port(space, address) {
            let mut latch = self.parallel.to_le_bytes();
            let data = data.to_le_bytes();
            let start = (address & 7) as usize;
            for (lane, value) in data.into_iter().take(width.bytes() as usize).enumerate() {
                let index = (start + lane) & 7;
                latch[index] = value;
                if index == 6 {
                    match value & 15 {
                        8 => latch[4] |= 8,
                        9 => latch[4] &= !8,
                        10 => latch[4] &= !4,
                        11 => latch[4] |= 4,
                        _ => {}
                    }
                }
            }
            self.parallel = u64::from_le_bytes(latch);
        }
    }

    pub fn video_edge(&mut self, encoder: &Huc6261, dot: bool) -> Option<VdcPixel> {
        let clock = encoder.line_clock();
        let divider = encoder.dot_divider();
        let fall = if divider == 3 { 1098 } else { 1097 };
        // The encoder steps its raster before this edge.
        let raster = u32::from(encoder.raster());
        let vsync = if (RASTER_STEP_CLOCK..fall).contains(&clock) {
            (1..=VSYNC_END_RASTER).contains(&raster)
        } else {
            raster < VSYNC_END_RASTER
        };
        self.aurora
            .set_sync((fall..encoder.hsync_end()).contains(&clock), vsync);
        if !dot {
            return None;
        }
        let value = self
            .aurora
            .clock_dot((fall..fall + divider).contains(&clock));
        self.aurora
            .video_selected()
            .then(|| VdcPixel::from_bits(value))
    }
}

impl crate::System<super::Pcfx> {
    /// Borrow Aurora on a PC-FXGA board for passive inspection.
    #[must_use]
    pub fn pcfx_aurora(&self) -> Option<&HuC6273> {
        self.machine
            .sys
            .bus
            .fxga
            .as_deref()
            .map(|fxga| &fxga.aurora)
    }
}
