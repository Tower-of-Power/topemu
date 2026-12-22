// SPDX-License-Identifier: MPL-2.0
//! Concrete attachments for the board's initial device cuts.
//!
//! Replace the field type and construction here, then extend the corresponding
//! edge/MMIO paths and state registration. The board owns bus timing throughout.

//! - Video: `Machine::step` advances the raster, `apply_held` negotiates the
//!   video port, and `effect` / `mmio` deliver committed transactions. GBAV
//!   owns the PPU pipeline and its paged memories.
//! - Audio: `Machine::step` opens sample boundaries and clocks PSG, timer
//!   overflows and PWM in order. `Machine::mmio` forwards native FIFO writes.
//!   The silent sample cursor lives in GBAB until GBAS owns sound.
//! - Cartridge: `cart_edge`, `rom`, `prefetch_edge` and `effect` deliver
//!   deadlines, ROM and backup beats to [`Cartridge`] through [`Slot`], which
//!   answers like the open Game Pak bus when empty. `gba::state` registers
//!   its latches as GBAC and its backup chip as a durable block.

use top_agb_ppu::{
    AgbPpu,
    ports::{Mmio, MmioReply},
};
use top_bus::av::{FrameSink, PcmBatch};
use top_state::{MemBlock, Pod, Stateful};

use super::{
    GbaCut, GbaTimebase, MasterCycle, TimerId,
    cart::{CartScalars, Cartridge},
    ports::{ByteOp, CartAccess, CartSignals, FifoRequests, PakBeat, RomOp},
    sio::SerialBaseline,
};

pub(super) struct Devices {
    pub(super) ppu: AgbPpu,
    pub(super) sound: SilentSound,
    pub(super) cart: Slot,
    pub(super) sio: SerialBaseline,
}

impl Devices {
    pub(super) fn new(cart: Option<Cartridge>) -> Self {
        Self {
            ppu: AgbPpu::new(),
            sound: SilentSound::default(),
            cart: Slot(cart),
            sio: SerialBaseline::default(),
        }
    }
}

#[derive(Clone, Copy, Default, Pod)]
pub(super) struct SilentSound {
    #[id(1)]
    index: u64,
    #[id(2)]
    integrated: bool,
}

impl SilentSound {
    pub(super) fn deadline(self) -> u64 {
        let exact = self
            .index
            .saturating_add(1)
            .saturating_mul(GbaTimebase::AUDIO_SAMPLE);
        if self.integrated || exact == u64::MAX {
            exact
        } else {
            exact / GbaTimebase::MASTER_CYCLE * GbaTimebase::MASTER_CYCLE
        }
    }

    pub(super) fn advance(&mut self, edge: u64, out: &mut dyn FrameSink) {
        while self.deadline() == edge {
            if self.integrated {
                out.pcm(PcmBatch {
                    first: self.index,
                    rate: 48_000,
                    frames: &[[0, 0]],
                });
                self.index += 1;
            }
            self.integrated = !self.integrated;
        }
    }

    #[expect(
        clippy::unused_self,
        reason = "The silent device retains the board audio seam"
    )]
    pub(super) const fn clock_psg(&mut self, _: MasterCycle) {}

    #[expect(
        clippy::unused_self,
        reason = "The silent device retains the board audio seam"
    )]
    pub(super) const fn timer_overflow(&mut self, _: MasterCycle, _: TimerId) -> FifoRequests {
        FifoRequests { a: false, b: false }
    }

    #[expect(
        clippy::unused_self,
        reason = "The silent device retains the board audio seam"
    )]
    pub(super) const fn latch_pwm(&mut self, _: MasterCycle) {}

    pub(super) fn peek_mmio(offset: u16, size: top_bus::Size) -> MmioReply {
        super::board::read_mmio_lanes(offset, size, |lane| match lane & !1 {
            0x88 => Some(if lane & 1 != 0 { 2 } else { 0 }),
            0x60
            | 0x62
            | 0x64
            | 0x66
            | 0x68
            | 0x6a
            | 0x6c
            | 0x6e
            | 0x70
            | 0x72
            | 0x74
            | 0x76
            | 0x78
            | 0x7a
            | 0x7c
            | 0x7e
            | 0x80
            | 0x82
            | 0x84
            | 0x86
            | 0x8a
            | 0x90..=0x9e => Some(0),
            _ => None,
        })
    }

    #[expect(
        clippy::unused_self,
        reason = "The silent device retains the board audio seam"
    )]
    pub(super) fn mmio(&mut self, _: MasterCycle, op: Mmio) -> MmioReply {
        match op {
            Mmio::Read { offset, size } => Self::peek_mmio(offset, size),
            Mmio::Write { .. } => MmioReply::default(),
        }
    }

    pub(super) fn valid(self, cut: u64) -> bool {
        self.index == cut.saturating_sub(1) / GbaTimebase::AUDIO_SAMPLE
            && self.deadline() >= cut
            && (!self.integrated
                || Self {
                    integrated: false,
                    ..self
                }
                .deadline()
                    < cut)
    }
}

/// The Game Pak slot.
pub(super) struct Slot(pub(super) Option<Cartridge>);

impl Slot {
    /// The mounted image, empty for an empty slot.
    pub(super) fn bytes(&self) -> &[u8] {
        self.0.as_ref().map_or(&[], Cartridge::rom)
    }

    pub(super) fn peek_rom(&self, at: GbaCut, halfword: u32) -> u16 {
        self.0.as_ref().map_or_else(
            || super::board::low_halfword(halfword),
            |pak| pak.peek_rom(at, halfword),
        )
    }

    pub(super) fn peek_backup(&self, raw_addr: u32) -> u8 {
        self.0
            .as_ref()
            .map_or(0xff, |pak| pak.peek_backup(raw_addr))
    }

    pub(super) fn rom_beat(&mut self, at: GbaCut, beat: PakBeat, op: RomOp) -> CartAccess<u16> {
        match &mut self.0 {
            Some(pak) => pak.rom_beat(at, beat, op),
            None => CartAccess {
                data: super::board::low_halfword(beat.halfword_addr),
                signals: CartSignals::default(),
            },
        }
    }

    pub(super) fn backup_byte(&mut self, at: GbaCut, raw_addr: u32, op: ByteOp) -> CartAccess<u8> {
        match &mut self.0 {
            Some(pak) => pak.backup_byte(at, raw_addr, op),
            None => CartAccess {
                data: 0xff,
                signals: CartSignals::default(),
            },
        }
    }

    pub(super) fn next_deadline(&self) -> Option<GbaCut> {
        self.0.as_ref().and_then(Cartridge::next_deadline)
    }

    pub(super) fn advance(&mut self, at: GbaCut) -> CartSignals {
        self.0
            .as_mut()
            .map_or_else(CartSignals::default, |pak| pak.advance(at))
    }

    pub(super) fn reset(&mut self) {
        if let Some(pak) = &mut self.0 {
            pak.reset();
        }
    }

    pub(super) fn scalars(&self) -> CartScalars {
        self.0.as_ref().map_or_else(CartScalars::empty_slot, |pak| {
            let mut out = CartScalars::empty_slot();
            pak.save_scalars(&mut out);
            out
        })
    }

    pub(super) fn load_scalars(&mut self, src: &CartScalars) {
        if let Some(pak) = &mut self.0 {
            pak.load_scalars(src);
        }
    }

    pub(super) fn blocks<F: FnMut(&MemBlock)>(&self, f: F) {
        if let Some(pak) = &self.0 {
            pak.blocks(f);
        }
    }

    pub(super) fn blocks_mut<F: FnMut(&mut MemBlock)>(&mut self, f: F) {
        if let Some(pak) = &mut self.0 {
            pak.blocks_mut(f);
        }
    }
}
