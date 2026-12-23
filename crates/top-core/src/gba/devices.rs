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
//!   deadlines, ROM and backup beats to [`Cartridge`] through [`Slot`], which
//!   answers like the open Game Pak bus when empty. `gba::state` registers
//!   its latches as GBAC, a Video Pak mapper as GBAX, an e-Reader scanner as
//!   GBAE and its backup chip as a
//!   durable block.

use top_agb_ppu::AgbPpu;
use top_state::{MemBlock, Stateful};

use super::{
    GbaCut,
    cart::{CartScalars, Cartridge, VideoPakState, sensors::SensorState},
    ports::{ByteOp, CartAccess, CartSignals, PakBeat, RomOp},
    sio::Sio,
    sound::Sound,
};

pub(super) struct Devices {
    pub(super) ppu: AgbPpu,
    pub(super) sound: Sound,
    pub(super) cart: Slot,
    pub(super) sio: Sio,
}

impl Devices {
    pub(super) fn new(cart: Option<Cartridge>) -> Self {
        Self {
            ppu: AgbPpu::new(),
            sound: Sound::power_on(),
            cart: Slot(cart),
            sio: Sio::default(),
        }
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

    /// A read without side effects or observers, where the ROM alone answers.
    pub(super) fn plain_read(&self, halfword: u32) -> Option<u16> {
        self.0.as_ref().and_then(|pak| pak.plain_read(halfword))
    }

    /// `len` bytes at a bus address if [`Self::plain_read`] answers all of
    /// them from one stretch of the image.
    pub(super) fn plain_run(&self, addr: u32, len: u32) -> Option<&[u8]> {
        // The three wait-state windows of the Game Pak.
        if !matches!(addr >> 25, 4..=6) {
            return None;
        }
        self.0.as_ref()?.plain_run(addr & 0x01ff_ffff, len)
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

    pub(super) fn reset(&mut self, at: GbaCut) {
        if let Some(pak) = &mut self.0 {
            pak.reset_sensors(at);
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

    pub(super) fn video_pak(&self) -> Option<&VideoPakState> {
        self.0.as_ref().and_then(Cartridge::video_pak_state)
    }

    pub(super) fn load_video_pak(&mut self, src: &VideoPakState) {
        if let Some(pak) = &mut self.0 {
            pak.load_video_pak(src);
        }
    }

    pub(super) fn sensors(&self) -> Option<&SensorState> {
        self.0.as_ref().and_then(Cartridge::sensor_state)
    }

    pub(super) fn load_sensors(&mut self, src: &SensorState) {
        if let Some(pak) = &mut self.0 {
            pak.load_sensors(src);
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
