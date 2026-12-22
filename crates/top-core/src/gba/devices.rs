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
//!   deadlines, ROM and backup beats. The linear endpoint has no mutable
//!   cartridge state. Add GBAC and durable blocks with the actual mapper.

use alloc::boxed::Box;
use top_agb_ppu::{
    AgbPpu,
    ports::{Mmio, MmioReply},
};
use top_bus::av::{FrameSink, PcmBatch};
use top_state::Pod;

use super::{
    GbaCut, GbaTimebase, MasterCycle, TimerId,
    ports::{ByteOp, CartAccess, CartSignals, FifoRequests, PakBeat, RomOp},
    sio::SerialBaseline,
};

pub(super) struct Devices {
    pub(super) ppu: AgbPpu,
    pub(super) sound: SilentSound,
    pub(super) cart: LinearRom,
    pub(super) sio: SerialBaseline,
}

impl Devices {
    pub(super) fn new(rom: Box<[u8]>) -> Self {
        Self {
            ppu: AgbPpu::new(),
            sound: SilentSound::default(),
            cart: LinearRom(rom),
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
