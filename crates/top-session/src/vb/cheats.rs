// SPDX-License-Identifier: MPL-2.0
//! Virtual Boy RAM cheats (applied at display-frame entry) and the
//! `RetroAchievements` memory map (`RC_CONSOLE_VIRTUAL_BOY`, console ID 28).
//!
//! # `RetroAchievements` memory map (`rcheevos` `v12.5.0`)
//!
//! - `$000000..=$00FFFF` (64 KiB): Work RAM (`$05000000..=$0500FFFF`), linear.
//! - `$010000..=$01FFFF` (up to 64 KiB): Game pak battery RAM
//!   (`$06000000..=$0600FFFF`), linear; stops cleanly at the end of the mounted
//!   pak RAM (8 KiB by default, `$010000..=$011FFF`).
//!
//! Reads are side-effect free, require no debugger authority, and never change
//! the machine's cut or state hash.
//!
//! # Cheats
//!
//! Cheats are session state, never savestate state. Active RAM codes are
//! written at the start of each display frame (before the machine steps) via
//! [`VirtualBoyExt::vb_edit_memory`].

use top_cheats::{DecodeError, Memory, Patch, Patches, apply_ram};
use top_core::{
    System,
    vb::{VirtualBoy, VirtualBoyExt},
};
use top_host_api::{AchievementConsole, AchievementMemory};

use super::VbSession;

/// Canonical 64 KiB work RAM range on the V810 bus.
const WRAM_BASE: u32 = 0x0500_0000;
/// Canonical game pak battery RAM base on the V810 bus.
const PAK_RAM_BASE: u32 = 0x0600_0000;
/// Size of the work RAM window in the flattened `RetroAchievements` map.
const RA_WRAM_LEN: u32 = 0x01_0000;
/// Start of the cartridge RAM window in the flattened `RetroAchievements` map.
const RA_PAK_RAM_BASE: u32 = 0x01_0000;
/// End (exclusive) of the flattened `RetroAchievements` map.
const RA_END: u32 = 0x02_0000;

impl VbSession {
    /// The active cheat patches.
    #[must_use]
    pub const fn cheats(&self) -> &Patches {
        &self.cheats
    }

    /// Replace the active cheat set. RAM writes apply at the start of the next
    /// display frame. On error, the previous set remains active.
    ///
    /// # Errors
    /// Refuses unsupported patch kinds or addresses outside canonical work RAM
    /// and the mounted cartridge battery RAM.
    pub fn set_patches(&mut self, patches: Patches) -> Result<(), DecodeError> {
        patches.validate_for(top_cheats::System::VirtualBoy)?;
        let pak_len = self
            .machine()
            .parts()
            .pak
            .ram()
            .map_or(0, |ram| u32::try_from(ram.len()).unwrap_or(u32::MAX));
        for patch in patches.ram_writes() {
            let (address, width) = match *patch {
                Patch::RamByte { address, .. } => (address, 1_u32),
                Patch::RamWord { address, .. } => (address, 2_u32),
                Patch::RomByte { .. } | Patch::RomWord { .. } => {
                    return Err(DecodeError::OutOfRange("RAM"));
                }
            };
            if address >= PAK_RAM_BASE {
                let offset = address - PAK_RAM_BASE;
                if offset.checked_add(width).is_none_or(|end| end > pak_len) {
                    return Err(DecodeError::OutOfRange("cartridge RAM"));
                }
            } else if address < WRAM_BASE {
                return Err(DecodeError::OutOfRange("RAM"));
            }
        }
        self.cheats = patches;
        Ok(())
    }

    /// Apply active RAM cheats at the start of a display frame.
    pub(super) fn apply_cheats(&mut self) {
        if !self.cheats.ram_is_empty() {
            apply_ram(
                top_cheats::System::VirtualBoy,
                &self.cheats,
                &mut VbRam(&mut self.system),
            );
        }
    }
}

struct VbRam<'a>(&'a mut System<VirtualBoy>);

impl Memory for VbRam<'_> {
    fn write_byte(&mut self, address: u32, value: u8) {
        let _ = self.0.vb_edit_memory(address, &[value]);
    }

    fn write_word(&mut self, address: u32, bytes: [u8; 2]) {
        let _ = self.0.vb_edit_memory(address, &bytes);
    }
}

fn read_vb_ra_byte(work_ram: &[u8], pak_ram: &[u8], address: u32) -> Option<u8> {
    match address {
        0..RA_PAK_RAM_BASE => work_ram.get(usize::try_from(address).ok()?).copied(),
        RA_PAK_RAM_BASE..RA_END => pak_ram
            .get(usize::try_from(address - RA_PAK_RAM_BASE).ok()?)
            .copied(),
        _ => None,
    }
}

impl AchievementMemory for VbSession {
    fn achievement_console(&self) -> Option<AchievementConsole> {
        Some(AchievementConsole::VirtualBoy)
    }

    fn read_achievement_memory(&self, address: u32, out: &mut [u8]) -> usize {
        let parts = self.machine().parts();
        let work_ram = parts.board.ram().bytes();
        let pak_ram = parts.pak.ram().map_or(&[][..], top_state::MemBlock::bytes);
        debug_assert_eq!(work_ram.len(), RA_WRAM_LEN as usize);
        let mut copied = 0;
        for slot in out.iter_mut() {
            let Some(cur) = u32::try_from(copied)
                .ok()
                .and_then(|delta| address.checked_add(delta))
            else {
                break;
            };
            let Some(byte) = read_vb_ra_byte(work_ram, pak_ram, cur) else {
                break;
            };
            *slot = byte;
            copied += 1;
        }
        copied
    }
}

#[cfg(test)]
mod tests {
    use alloc::{boxed::Box, vec};
    use core::num::NonZeroU64;

    use top_cheats::{Kind, Patches, System, decode};
    use top_host_api::{
        AudioSink, CoreSession, Effect, EffectSink, EnhancementClass, ExecutionPhase, FrameOutputs,
        PcmBatch, Probe, RunControl, RunOutcome, StateContext, VideoOut,
    };

    use super::*;

    struct Discard;
    impl AudioSink for Discard {
        fn push(&mut self, _: PcmBatch<'_>) {}
    }
    impl EffectSink for Discard {
        fn stage(&mut self, _: Effect) {}
    }

    fn boot() -> VbSession {
        let mut rom = vec![0; 0x400];
        // Endless branch to self at the reset vector.
        rom[0x3f0..0x3f2].copy_from_slice(&0x8000_u16.to_le_bytes());
        VbSession::boot(Box::from(rom), None, NonZeroU64::MIN).unwrap()
    }

    fn run_one_frame(session: &mut VbSession) {
        let ctl = RunControl {
            video: false,
            audio: false,
            audio_never_needed: true,
            phase: ExecutionPhase::Retained,
        };
        let mut out = FrameOutputs {
            video: VideoOut::None,
            audio: &mut Discard,
            effects: &mut Discard,
        };
        assert_eq!(session.run_frame(ctl, &mut out), RunOutcome::FrameDone);
    }

    #[test]
    fn ra_memory_map_reads_work_and_pak_ram_without_side_effects() {
        let mut session = boot();
        session
            .edit_memory(top_host_api::AddressSpace(2), 0x0000, &[0x11, 0x22])
            .unwrap();
        session
            .edit_memory(top_host_api::AddressSpace(2), 0xfffe, &[0xaa, 0xbb])
            .unwrap();
        session
            .edit_memory(top_host_api::AddressSpace(3), 0x0000, &[0x33, 0x44])
            .unwrap();
        session
            .edit_memory(top_host_api::AddressSpace(3), 0x1ffe, &[0xee, 0xff])
            .unwrap();

        let before_hash = session.state_hash().unwrap();
        let before_cut = session.cut();

        assert_eq!(
            session.achievement_console(),
            Some(AchievementConsole::VirtualBoy)
        );
        assert_eq!(session.achievement_console().unwrap().console_id(), 28);
        assert_eq!(session.read_achievement_byte(0x0000), Some(0x11));
        assert_eq!(session.read_achievement_byte(0x0001), Some(0x22));

        // Cross the Work RAM -> Cartridge RAM seam linearly.
        let mut seam = [0u8; 4];
        assert_eq!(session.read_achievement_memory(0xfffe, &mut seam), 4);
        assert_eq!(seam, [0xaa, 0xbb, 0x33, 0x44]);

        // Stops cleanly at the end of 8 KiB Cartridge RAM ($012000).
        let mut tail = [0x99u8; 4];
        assert_eq!(session.read_achievement_memory(0x1_1ffe, &mut tail), 2);
        assert_eq!(tail, [0xee, 0xff, 0x99, 0x99]);
        assert_eq!(session.read_achievement_byte(0x1_2000), None);
        assert_eq!(session.read_achievement_byte(0x2_0000), None);
        assert_eq!(session.read_achievement_byte(u32::MAX), None);

        assert_eq!(session.state_hash().unwrap(), before_hash);
        assert_eq!(session.cut(), before_cut);
    }

    #[test]
    fn cheats_apply_little_endian_ram_patches_and_stay_out_of_savestates() {
        let mut session = boot();
        let saved = session.save_bytes(StateContext::File).unwrap();

        let wram_byte = decode(System::VirtualBoy, Kind::Ram, "05000010:5A").unwrap();
        let wram_word = decode(System::VirtualBoy, Kind::Ram, "05000020:1234").unwrap();
        let pak_byte = decode(System::VirtualBoy, Kind::Ram, "06000004:A5").unwrap();
        let patches = Patches::from_patches([wram_byte, wram_word, pak_byte]);
        session.set_patches(patches).unwrap();
        assert!(
            session
                .integrity()
                .enhancements
                .contains(&EnhancementClass::MachineAltering)
        );

        // Refuses pak RAM addresses beyond the mounted 8 KiB.
        let past_pak = decode(System::VirtualBoy, Kind::Ram, "06002000:01").unwrap();
        assert!(
            session
                .set_patches(Patches::from_patches([past_pak]))
                .is_err()
        );
        let straddle_pak = decode(System::VirtualBoy, Kind::Ram, "06001FFF:1234").unwrap();
        assert!(
            session
                .set_patches(Patches::from_patches([straddle_pak]))
                .is_err()
        );

        run_one_frame(&mut session);
        assert_eq!(session.read_achievement_byte(0x0010), Some(0x5a));
        assert_eq!(session.read_achievement_byte(0x0020), Some(0x34));
        assert_eq!(session.read_achievement_byte(0x0021), Some(0x12));
        assert_eq!(session.read_achievement_byte(0x1_0004), Some(0xa5));

        // Loading a clean savestate restores zeros; next frame reapplies active cheats.
        session.load_bytes(StateContext::File, &saved).unwrap();
        assert_eq!(session.read_achievement_byte(0x0010), Some(0));
        run_one_frame(&mut session);
        assert_eq!(session.read_achievement_byte(0x0010), Some(0x5a));

        // Clearing cheats clears MachineAltering from integrity.
        session.set_patches(Patches::new()).unwrap();
        assert!(
            !session
                .integrity()
                .enhancements
                .contains(&EnhancementClass::MachineAltering)
        );
    }
}
