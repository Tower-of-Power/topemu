// SPDX-License-Identifier: MPL-2.0
//! `RetroAchievements` console identifiers and side-effect-free memory map
//! contract (ADR-0022 §§2, 4; ADR-0005 §9).
//!
//! This module stays `#![no_std]` and has no dependency on `top-rcheevos` or
//! `top-achievements`. Implementations live in `top-session` and expose the
//! flattened address spaces expected by `rcheevos` `v12.5.0` without mutating
//! guest storage, debugger state, execution cuts, or active integrity claims.

/// `RetroAchievements` console identifier matching `rc_consoles.h` (`v12.5.0`).
#[repr(u32)]
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub enum AchievementConsole {
    /// Sega Mega Drive / Genesis (`RC_CONSOLE_MEGA_DRIVE`).
    MegaDrive = 1,
    /// Game Boy Advance (`RC_CONSOLE_GAMEBOY_ADVANCE`).
    GameBoyAdvance = 5,
    /// Super Nintendo / Super Famicom (`RC_CONSOLE_SUPER_NINTENDO`).
    Snes = 3,
    /// Sega CD / Mega-CD and 32X CD (`RC_CONSOLE_SEGA_CD`, `U-0084`).
    SegaCd = 9,
    /// Sega 32X (`RC_CONSOLE_SEGA_32X`).
    Sega32x = 10,
    /// Sega Master System and Power Base Converter (`RC_CONSOLE_MASTER_SYSTEM`).
    MasterSystem = 11,
    /// Atari Lynx (`RC_CONSOLE_ATARI_LYNX` in the vendored `rc_consoles.h`).
    AtariLynx = 13,
    /// Neo Geo Pocket / Pocket Color (`RC_CONSOLE_NEOGEO_POCKET`).
    NeoGeoPocket = 14,
    /// Sega Game Gear (`RC_CONSOLE_GAME_GEAR`).
    GameGear = 15,
    /// Magnavox Odyssey² and Philips Videopac (`RC_CONSOLE_MAGNAVOX_ODYSSEY2`).
    Odyssey2 = 23,
    /// Atari 2600 (`RC_CONSOLE_ATARI_2600`).
    Atari2600 = 25,
    /// Nintendo Virtual Boy (`RC_CONSOLE_VIRTUAL_BOY`).
    VirtualBoy = 28,
    /// Sega SG-1000 / SC-3000 (`RC_CONSOLE_SG1000`).
    Sg1000 = 33,
    /// Neo Geo CD / CDZ (`RC_CONSOLE_NEO_GEO_CD`).
    NeoGeoCd = 56,
    /// Fairchild Channel F (`RC_CONSOLE_FAIRCHILD_CHANNEL_F`).
    ChannelF = 57,
}

impl AchievementConsole {
    /// Returns the numeric `RetroAchievements` console ID (`rc_consoles.h`).
    #[must_use]
    pub const fn console_id(self) -> u32 {
        self as u32
    }
}

/// Side-effect-free read-only memory view exposed to a `RetroAchievements`
/// evaluator at a confirmed frame cut (ADR-0005 §9, ADR-0022 §4).
///
/// Implementations require no debugger authority, never mutate session state,
/// cut, or active integrity claim, and stop cleanly at unmapped or end-of-map
/// boundaries.
pub trait AchievementMemory {
    /// Console supported for game identification and evaluation, if any.
    #[must_use]
    fn achievement_console(&self) -> Option<AchievementConsole>;

    /// Numeric `rcheevos` console ID describing the flattened memory map.
    /// A session can expose its map for inspection before the frontend
    /// supports game identification for that console (ADR-0022 §4).
    #[must_use]
    fn achievement_map_id(&self) -> Option<u32> {
        self.achievement_console()
            .map(AchievementConsole::console_id)
    }

    /// Copies available bytes starting at the flattened `RetroAchievements`
    /// `address` into `out` and returns the exact number of bytes copied.
    ///
    /// Stops cleanly at the first unmapped address or end-of-map boundary
    /// without wrapping `u32` addresses or modifying trailing bytes of `out`.
    fn read_achievement_memory(&self, address: u32, out: &mut [u8]) -> usize;

    /// Reads one byte at the flattened `RetroAchievements` `address`, or
    /// `None` when `address` is unmapped or out of bounds.
    #[must_use]
    fn read_achievement_byte(&self, address: u32) -> Option<u8> {
        let mut byte = [0u8; 1];
        (self.read_achievement_memory(address, &mut byte) == 1).then_some(byte[0])
    }
}

#[cfg(test)]
mod tests {
    use super::{AchievementConsole, AchievementMemory};

    #[test]
    fn console_ids_match_rcheevos_v12_5_0() {
        assert_eq!(AchievementConsole::MegaDrive.console_id(), 1);
        assert_eq!(AchievementConsole::GameBoyAdvance.console_id(), 5);
        assert_eq!(AchievementConsole::Snes.console_id(), 3);
        assert_eq!(AchievementConsole::SegaCd.console_id(), 9);
        assert_eq!(AchievementConsole::Sega32x.console_id(), 10);
        assert_eq!(AchievementConsole::MasterSystem.console_id(), 11);
        assert_eq!(AchievementConsole::AtariLynx.console_id(), 13);
        assert_eq!(AchievementConsole::NeoGeoPocket.console_id(), 14);
        assert_eq!(AchievementConsole::GameGear.console_id(), 15);
        assert_eq!(AchievementConsole::Odyssey2.console_id(), 23);
        assert_eq!(AchievementConsole::Atari2600.console_id(), 25);
        assert_eq!(AchievementConsole::VirtualBoy.console_id(), 28);
        assert_eq!(AchievementConsole::Sg1000.console_id(), 33);
        assert_eq!(AchievementConsole::NeoGeoCd.console_id(), 56);
        assert_eq!(AchievementConsole::ChannelF.console_id(), 57);
    }

    struct StubMemory(&'static [u8]);

    impl AchievementMemory for StubMemory {
        fn achievement_console(&self) -> Option<AchievementConsole> {
            Some(AchievementConsole::Atari2600)
        }

        fn read_achievement_memory(&self, address: u32, out: &mut [u8]) -> usize {
            let Ok(start) = usize::try_from(address) else {
                return 0;
            };
            if start >= self.0.len() {
                return 0;
            }
            let count = out.len().min(self.0.len() - start);
            out[..count].copy_from_slice(&self.0[start..start + count]);
            count
        }
    }

    #[test]
    fn default_read_byte_delegates_to_memory_read() {
        let mem = StubMemory(&[0x12, 0x34]);
        assert_eq!(mem.achievement_map_id(), Some(25));
        assert_eq!(mem.read_achievement_byte(0), Some(0x12));
        assert_eq!(mem.read_achievement_byte(1), Some(0x34));
        assert_eq!(mem.read_achievement_byte(2), None);
        assert_eq!(mem.read_achievement_byte(u32::MAX), None);
    }
}
