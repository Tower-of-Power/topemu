// SPDX-License-Identifier: MPL-2.0
//! RAM freezes at field entry, cartridge ROM patches, and the memory map of
//! `RetroAchievements`.

use alloc::vec::Vec;

use top_cheats::{DecodeError, Patch, Patches};
use top_core::{
    System,
    odyssey2::{Odyssey2, Odyssey2Ext},
};
use top_host_api::{AchievementConsole, AchievementMemory};

use super::Odyssey2Session;

impl Odyssey2Session {
    /// The active codes.
    #[must_use]
    pub const fn cheats(&self) -> &Patches {
        &self.cheats
    }

    /// Replace every active code. RAM codes act when the next field starts.
    /// On an error the old codes stay.
    ///
    /// # Errors
    /// Refuses addresses outside the RAM and offsets outside the cartridge.
    pub fn set_patches(&mut self, patches: Patches) -> Result<(), DecodeError> {
        patches.validate_for(top_cheats::System::Odyssey2)?;
        if !install(&mut self.system, &patches) {
            return Err(DecodeError::OutOfRange("the cartridge image"));
        }
        self.cheats = patches;
        Ok(())
    }
}

/// Put the ROM patches into the cartridge of a console at a cut.
pub(super) fn install(system: &mut System<Odyssey2>, patches: &Patches) -> bool {
    let writes: Vec<_> = patches
        .rom_bytes()
        .iter()
        .map(|&(offset, value, _)| (offset as usize, value))
        .collect();
    system.odyssey2_replace_rom_patches(&writes)
}

/// Write the RAM codes for one field.
pub(super) fn apply_ram(
    system: &mut System<Odyssey2>,
    patches: &Patches,
) -> Result<(), top_state::StateError> {
    if patches.ram_writes().is_empty() {
        return Ok(());
    }
    system.odyssey2_apply_ram_patches(patches.ram_writes().iter().filter_map(
        |patch| match *patch {
            Patch::RamByte { address, value } => Some((u8::try_from(address).ok()?, value)),
            _ => None,
        },
    ))
}

/// Console 23: 64 bytes inside the processor at `$00`, then the RAM outside
/// it at `$40`. The published map gives the second region 256 bytes and the
/// console has 128, so `$C0..=$13F` is unmapped (U-4205).
impl AchievementMemory for Odyssey2Session {
    fn achievement_console(&self) -> Option<AchievementConsole> {
        Some(AchievementConsole::Odyssey2)
    }

    fn read_achievement_memory(&self, address: u32, out: &mut [u8]) -> usize {
        let machine = self.system.machine();
        let bytes = (address..=u32::from(u8::MAX))
            .map_while(|address| machine.ram(u8::try_from(address).ok()?));
        out.iter_mut()
            .zip(bytes)
            .map(|(slot, byte)| *slot = byte)
            .count()
    }
}
