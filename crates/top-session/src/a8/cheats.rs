// SPDX-License-Identifier: MPL-2.0
//! Physical RAM freezes at field entry and cartridge ROM byte patches.

use top_cheats::{Patch, Patches, Support};
use top_core::{
    System,
    a8::{A8, A8SessionExt},
};
use top_host_api::DebugError;
use top_state::StateError;

use super::{A8Operation, A8Session, A8Staging};

impl A8Staging {
    pub(super) const fn cheats_locked(&self) -> bool {
        self.recording.is_some() || self.playback.is_some() || self.partial.is_some()
    }
}

impl A8Session {
    /// Replace the complete active patch list at a field cut.
    ///
    /// # Errors
    /// Refuses claims, movies, partial fields and unmapped ROM offsets.
    pub fn set_patches(&mut self, patches: Patches) -> Result<(), DebugError> {
        if self.check_operation(A8Operation::Mutation).is_err() || self.staging.cheats_locked() {
            return Err(DebugError::Refused);
        }
        if self.set_cheats(patches) == Support::NONE {
            return Err(DebugError::InvalidTarget);
        }
        self.staging.rewind.clear();
        Ok(())
    }
}

pub(super) fn install(system: &mut System<A8>, patches: &Patches) -> bool {
    if patches.validate_for(top_cheats::System::AtariXegs).is_err() {
        return false;
    }
    let writes: alloc::vec::Vec<_> = patches
        .rom_bytes()
        .iter()
        .map(|&(offset, value, _)| (offset as usize, value))
        .collect();
    system.a8_replace_rom_patches(&writes)
}

pub(super) fn apply_ram(system: &mut System<A8>, patches: &Patches) -> Result<(), StateError> {
    if patches.ram_writes().is_empty() {
        return Ok(());
    }
    system.a8_apply_ram_patches(
        patches
            .ram_writes()
            .iter()
            .filter_map(|patch| match *patch {
                Patch::RamByte { address, value } => Some((u16::try_from(address).ok()?, value)),
                _ => None,
            }),
    )
}
