// SPDX-License-Identifier: MPL-2.0
//! What a movie's manifest asks of an NES or Famicom session (ADR-0042 §2.4).
//! Everything here reads the machine and changes nothing.
use alloc::{string::String, vec::Vec};

use top_core::{
    System,
    cartridge::nes::container::HardwareFields,
    nes::{Nes, prelude::*},
};
use top_host_api::HostEventKind;

use super::{
    NES_CONSOLE_KEY, NES_EXPANSION_AUDIO_MOD_KEY, NES_POWER_ON_RAM_KEY, NES_REGION_KEY,
    NesCropPreset, NesSession,
};
use crate::MediumIdentity;

/// What the battery or the disk of a machine that has not run yet holds: the
/// program RAM and then the RAM inside the chip, or the changes to the disk.
pub(super) fn power_on_save(system: &System<Nes>) -> Option<Vec<u8>> {
    if let Some(disk) = system.nes_fds() {
        return disk.export_delta();
    }
    let program = system.nes_initial_battery_ram().unwrap_or_default();
    let chip = system.nes_internal_battery_ram().unwrap_or_default();
    let save = [program, chip].concat();
    (!save.is_empty()).then_some(save)
}

impl NesSession {
    /// The cartridge file as it was loaded, with its header and after its
    /// patches. `None` for a disk and for a machine built without a file.
    #[must_use]
    pub fn cartridge_identity(&self) -> Option<MediumIdentity> {
        MediumIdentity::of(&self.desktop.reboot.as_ref()?.rom_bytes)
    }

    /// What the loader was told about the cartridge besides its file.
    #[must_use]
    pub fn hardware_fields(&self) -> Option<&HardwareFields> {
        let source = self.desktop.reboot.as_ref()?;
        Some(&source.loaded_fields)
    }

    /// What the battery held at power-on, as [`NesBootMedia::battery_ram`]
    /// takes it, or the changes to the disk.
    ///
    /// [`NesBootMedia::battery_ram`]: top_core::nes::NesBootMedia::battery_ram
    #[must_use]
    pub fn power_on_save(&self) -> Option<&[u8]> {
        self.desktop.power_on_save.as_deref()
    }

    /// The part of the picture that is shown. A light gun points inside it.
    #[must_use]
    pub fn crop_preset(&self) -> NesCropPreset {
        self.desktop.crop_preset
    }

    /// The options that made another machine out of this one.
    #[must_use]
    pub fn machine_altering_options(&self) -> &[String] {
        &self.desktop.machine_altering_options
    }

    /// The part of this machine that no movie can describe, by its name.
    #[must_use]
    pub fn unrecordable_part(&self) -> Option<&'static str> {
        let config = self.system.nes_config();
        config.family_basic.then_some("Family BASIC")
    }

    /// Whether this event turns the console off and on again. Its battery then
    /// holds what the host has confirmed, which is not in a movie.
    #[must_use]
    pub fn starts_again(event: &HostEventKind) -> bool {
        matches!(
            event,
            HostEventKind::Option { key, .. } if matches!(
                key.as_str(),
                NES_REGION_KEY
                    | NES_CONSOLE_KEY
                    | NES_POWER_ON_RAM_KEY
                    | NES_EXPANSION_AUDIO_MOD_KEY
            )
        )
    }
}
