// SPDX-License-Identifier: MPL-2.0
//! What a movie's manifest asks of a Super Nintendo session (ADR-0042 §2.4).
//! Everything here reads the machine and changes nothing, except for the start
//! of the clock, which the session only keeps.
use top_core::snes::{IplIdentity, Memory, SnesDebugExt as _, SnesExt as _, cart::Mapper};
use top_host_api::clock::ClockStart;

use super::SnesSession;
use crate::MediumIdentity;

impl SnesSession {
    /// The normalized program of the cartridge.
    #[must_use]
    pub fn cartridge_identity(&self) -> MediumIdentity {
        let system = &self.debug.system;
        MediumIdentity {
            sha256: system.snes_media_digest(),
            bytes: system.snes_rom_len() as u64,
        }
    }

    /// The bytes of RAM on the cartridge. The I-RAM of an SA-1 is not on it.
    #[must_use]
    pub fn cartridge_ram_bytes(&self) -> usize {
        self.debug.system.snes_memory(Memory::Sram).len()
    }

    /// The memory that the cartridge's battery keeps, as it is now.
    #[must_use]
    pub fn battery_ram(&self) -> Option<&[u8]> {
        self.saves.is_some().then(|| self.debug.system.snes_sram())
    }

    /// The boot ROM of the sound processor, and whether it is the console's own.
    #[must_use]
    pub fn ipl_identity(&self) -> IplIdentity {
        self.debug.system.snes_ipl_identity()
    }

    /// The options that made another machine out of this one.
    #[must_use]
    pub fn machine_altering_options(&self) -> &[alloc::string::String] {
        &self.machine_altering_options
    }

    /// The part of this machine that no movie can describe, by its name.
    #[must_use]
    pub fn unrecordable_part(&self) -> Option<&'static str> {
        let system = &self.debug.system;
        if system.snes_has_xband() {
            return Some("XBAND");
        }
        if system.snes_has_msu1() {
            return Some("MSU-1");
        }
        // The names of boards are not in a manifest. No launcher gives one to
        // a board with a NEC DSP.
        if let Some(nec) = system.snes_nec_boot_identity()
            && nec.pcb.is_some()
        {
            return Some(nec.chip.name());
        }
        match system.snes_mapper() {
            Mapper::Sgb { sgb2: false } => Some("Super Game Boy"),
            Mapper::Sgb { sgb2: true } => Some("Super Game Boy 2"),
            Mapper::Bsx { .. } => Some("Satellaview"),
            Mapper::SufamiTurbo { .. } => Some("Sufami Turbo"),
            Mapper::St018 => Some("ST018"),
            Mapper::LoRom { .. }
            | Mapper::HiRom
            | Mapper::ExHiRom
            | Mapper::Sa1 { .. }
            | Mapper::Sdd1
            | Mapper::Spc7110 { .. }
            | Mapper::Obc1 { .. }
            | Mapper::SharpRtc
            | Mapper::SuperFx { .. }
            | Mapper::Cx4 { .. } => None,
        }
    }

    /// Keep how the clock of the cartridge was started, for a movie.
    pub fn set_clock_start(&mut self, start: ClockStart) {
        self.rtc.start = Some(start);
    }

    /// How the clock of the cartridge was started. `None` for a cartridge
    /// without one, and for a clock as shipped.
    #[must_use]
    pub const fn clock_start(&self) -> Option<&ClockStart> {
        self.rtc.start.as_ref()
    }
}
