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
use top_time::civil::ClockAct;

use super::{
    GbaCut,
    cart::{CartScalars, Cartridge, RtcSeed, VideoPakState, sensors::SensorState},
    ports::{ByteOp, CartAccess, CartSignals, PakBeat, RomOp},
    rtc::GbaRtc,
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
    pub(super) fn new(cart: Option<Cartridge>, rtc: Option<GbaRtc>) -> Self {
        Self {
            ppu: AgbPpu::new(),
            sound: Sound::power_on(),
            cart: Slot(cart, rtc),
            sio: Sio::COLD,
        }
    }
}

/// The Game Pak slot and its optional S-3511A cartridge clock (`GBAK 1`).
pub(super) struct Slot(pub(super) Option<Cartridge>, pub(super) Option<GbaRtc>);

impl Slot {
    /// The mounted image, empty for an empty slot.
    pub(super) fn bytes(&self) -> &[u8] {
        self.0.as_ref().map_or(&[], Cartridge::rom)
    }

    pub(super) fn peek_rom(&self, at: GbaCut, halfword: u32) -> u16 {
        let sio = self.1.as_ref().is_some_and(GbaRtc::sio_level);
        self.0.as_ref().map_or_else(
            || super::board::low_halfword(halfword),
            |pak| pak.peek_rom_with_rtc(at, halfword, sio),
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

    /// Whether every complete halfword inside the image is a plain read.
    /// The probe rejects global overlays, mappers, readers and pending
    /// cartridge work. GPIO can decode individual addresses and EEPROM
    /// decodes a suffix of the window. Mirroring starts beyond the image.
    pub(super) fn plain_image(&self) -> bool {
        self.0.as_ref().is_some_and(|pak| {
            pak.wiring().gpio.is_none()
                && !pak.eeprom_selected(0x01ff_fffe)
                && pak.plain_read(0).is_some()
        })
    }

    pub(super) fn rom_beat(&mut self, at: GbaCut, beat: PakBeat, op: RomOp) -> CartAccess<u16> {
        let Self(cart, rtc) = self;
        let Some(pak) = cart else {
            return CartAccess {
                data: super::board::low_halfword(beat.halfword_addr),
                signals: CartSignals::default(),
            };
        };
        let mut rtc_irq = false;
        let mut access = pak.rom_beat_with_rtc(at, beat, op, || {
            let Some(rtc) = rtc else {
                return false;
            };
            rtc_irq |= rtc.advance_to(at);
            rtc.sio_level()
        });
        access.signals.game_pak_irq |= rtc_irq;
        if let Some(pins) = access.signals.rtc_pins.take()
            && let Some(rtc) = rtc
        {
            access.signals.game_pak_irq |= rtc.set_pins(at, pins);
        }
        access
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
        let cart = self.0.as_ref().and_then(Cartridge::next_deadline);
        let rtc = self.1.as_ref().and_then(GbaRtc::next_deadline);
        match (cart, rtc) {
            (Some(a), Some(b)) => Some(a.min(b)),
            (a, b) => a.or(b),
        }
    }

    pub(super) fn advance(&mut self, at: GbaCut) -> CartSignals {
        let mut signals = self
            .0
            .as_mut()
            .map_or_else(CartSignals::default, |pak| pak.advance(at));
        if let Some(rtc) = &mut self.1
            && rtc.next_deadline().is_some_and(|due| due <= at)
        {
            signals.game_pak_irq |= rtc.advance_to(at);
        }
        signals
    }

    pub(super) fn reset(&mut self, at: GbaCut) {
        if let Some(pak) = &mut self.0 {
            pak.reset_sensors(at);
            pak.reset();
        }
        if let Some(rtc) = &mut self.1 {
            rtc.deselect(at);
        }
    }

    pub(super) fn rtc(&self) -> Option<&GbaRtc> {
        self.1.as_ref()
    }

    pub(super) fn load_rtc(&mut self, src: Option<GbaRtc>) {
        self.1 = src;
    }

    pub(super) fn rtc_at(&self, at: GbaCut) -> Option<RtcSeed> {
        self.1.as_ref().map(|rtc| rtc.now(at))
    }

    pub(super) fn change_clock(&mut self, at: GbaCut, act: ClockAct) -> bool {
        match &mut self.1 {
            Some(rtc) => {
                rtc.change(at, act);
                true
            }
            None => false,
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
