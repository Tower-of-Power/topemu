// SPDX-License-Identifier: MPL-2.0
//! Concrete attachments for the board's initial device cuts.
//!
//! Replace the field type and construction here, then extend the corresponding
//! edge/MMIO paths and state registration. The board owns bus timing throughout.

//! - Video: `Machine::step` advances the raster, `apply_held` negotiates the
//!   video port, and `effect` / `mmio` deliver committed transactions. GBAV
//!   owns the PPU pipeline and its paged memories.
//! - Audio: `Machine::step` publishes samples and clocks PSG, timer overflows
//!   and PWM in order. `Machine::mmio` forwards native-width accesses to
//!   `sound::Sound`, whose state is the GBAS and AGBP chunks.
//! - Cartridge: `cart_edge`, `rom`, `prefetch_edge` and `effect` deliver
//!   deadlines, ROM and backup beats. The linear endpoint has no mutable
//!   cartridge state. Add GBAC and durable blocks with the actual mapper.

use alloc::boxed::Box;
use top_agb_ppu::AgbPpu;

use super::{
    GbaCut,
    ports::{ByteOp, CartAccess, CartSignals, PakBeat, RomOp},
    sio::SerialBaseline,
    sound::Sound,
};

pub(super) struct Devices {
    pub(super) ppu: AgbPpu,
    pub(super) sound: Sound,
    pub(super) cart: LinearRom,
    pub(super) sio: SerialBaseline,
}

impl Devices {
    pub(super) fn new(rom: Box<[u8]>) -> Self {
        Self {
            ppu: AgbPpu::new(),
            sound: Sound::power_on(),
            cart: LinearRom(rom),
            sio: SerialBaseline::default(),
        }
    }
}

pub(super) struct LinearRom(Box<[u8]>);

impl LinearRom {
    pub(super) fn bytes(&self) -> &[u8] {
        &self.0
    }

    pub(super) fn peek(&self, halfword: u32) -> u16 {
        let offset = ((halfword & 0x00ff_ffff) << 1) as usize;
        self.0
            .get(offset..offset + 2)
            .map_or(super::board::low_halfword(halfword), |bytes| {
                u16::from_le_bytes([bytes[0], bytes[1]])
            })
    }

    pub(super) fn rom_beat(&mut self, _: GbaCut, beat: PakBeat, op: RomOp) -> CartAccess<u16> {
        CartAccess {
            data: match op {
                RomOp::Read => self.peek(beat.halfword_addr),
                RomOp::Write(_) => 0,
            },
            signals: CartSignals::default(),
        }
    }

    #[expect(
        clippy::unused_self,
        reason = "The linear cartridge retains the board cartridge seam"
    )]
    pub(super) fn backup_byte(&mut self, _: GbaCut, _: u32, _: ByteOp) -> CartAccess<u8> {
        CartAccess {
            data: 0xff,
            signals: CartSignals::default(),
        }
    }

    #[expect(
        clippy::unused_self,
        reason = "The linear cartridge retains the board cartridge seam"
    )]
    pub(super) const fn next_deadline(&self) -> Option<GbaCut> {
        None
    }

    #[expect(
        clippy::unused_self,
        reason = "The linear cartridge retains the board cartridge seam"
    )]
    pub(super) const fn advance(&mut self, _: GbaCut) -> CartSignals {
        CartSignals {
            game_pak_irq: false,
            rumble: None,
        }
    }
}
