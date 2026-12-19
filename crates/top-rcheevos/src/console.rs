// SPDX-License-Identifier: MPL-2.0
//! `RetroAchievements` console identifiers, names, and memory-region maps.

use crate::ffi;

/// `RC_CONSOLE_*` identifiers matching `vendor/rcheevos/include/rc_consoles.h`.
pub mod ids {
    pub const UNKNOWN: u32 = 0;
    pub const MEGA_DRIVE: u32 = 1;
    pub const NINTENDO_64: u32 = 2;
    pub const SUPER_NINTENDO: u32 = 3;
    pub const GAMEBOY: u32 = 4;
    pub const GAMEBOY_ADVANCE: u32 = 5;
    pub const GAMEBOY_COLOR: u32 = 6;
    pub const NINTENDO: u32 = 7;
    pub const PC_ENGINE: u32 = 8;
    pub const SEGA_CD: u32 = 9;
    pub const SEGA_32X: u32 = 10;
    pub const MASTER_SYSTEM: u32 = 11;
    pub const PLAYSTATION: u32 = 12;
    pub const ATARI_LYNX: u32 = 13;
    pub const NEOGEO_POCKET: u32 = 14;
    pub const GAME_GEAR: u32 = 15;
    pub const GAMECUBE: u32 = 16;
    pub const ATARI_JAGUAR: u32 = 17;
    pub const NINTENDO_DS: u32 = 18;
    pub const WII: u32 = 19;
    pub const WII_U: u32 = 20;
    pub const PLAYSTATION_2: u32 = 21;
    pub const XBOX: u32 = 22;
    pub const MAGNAVOX_ODYSSEY2: u32 = 23;
    pub const POKEMON_MINI: u32 = 24;
    pub const ATARI_2600: u32 = 25;
    pub const MS_DOS: u32 = 26;
    pub const ARCADE: u32 = 27;
    pub const VIRTUAL_BOY: u32 = 28;
    pub const MSX: u32 = 29;
    pub const COMMODORE_64: u32 = 30;
    pub const ZX81: u32 = 31;
    pub const ORIC: u32 = 32;
    pub const SG1000: u32 = 33;
    pub const VIC20: u32 = 34;
    pub const AMIGA: u32 = 35;
    pub const ATARI_ST: u32 = 36;
    pub const AMSTRAD_PC: u32 = 37;
    pub const APPLE_II: u32 = 38;
    pub const SATURN: u32 = 39;
    pub const DREAMCAST: u32 = 40;
    pub const PSP: u32 = 41;
    pub const CDI: u32 = 42;
    pub const THREE_DO: u32 = 43;
    pub const COLECOVISION: u32 = 44;
    pub const INTELLIVISION: u32 = 45;
    pub const VECTREX: u32 = 46;
    pub const PC8800: u32 = 47;
    pub const PC9800: u32 = 48;
    pub const PCFX: u32 = 49;
    pub const ATARI_5200: u32 = 50;
    pub const ATARI_7800: u32 = 51;
    pub const X68K: u32 = 52;
    pub const WONDERSWAN: u32 = 53;
    pub const CASSETTEVISION: u32 = 54;
    pub const SUPER_CASSETTEVISION: u32 = 55;
    pub const NEO_GEO_CD: u32 = 56;
    pub const FAIRCHILD_CHANNEL_F: u32 = 57;
    pub const FM_TOWNS: u32 = 58;
    pub const ZX_SPECTRUM: u32 = 59;
    pub const GAME_AND_WATCH: u32 = 60;
    pub const NOKIA_NGAGE: u32 = 61;
    pub const NINTENDO_3DS: u32 = 62;
    pub const SUPERVISION: u32 = 63;
    pub const SHARPX1: u32 = 64;
    pub const TIC80: u32 = 65;
    pub const THOMSONTO8: u32 = 66;
    pub const PC6000: u32 = 67;
    pub const PICO: u32 = 68;
    pub const MEGADUCK: u32 = 69;
    pub const ZEEBO: u32 = 70;
    pub const ARDUBOY: u32 = 71;
    pub const WASM4: u32 = 72;
    pub const ARCADIA_2001: u32 = 73;
    pub const INTERTON_VC_4000: u32 = 74;
    pub const ELEKTOR_TV_GAMES_COMPUTER: u32 = 75;
    pub const PC_ENGINE_CD: u32 = 76;
    pub const ATARI_JAGUAR_CD: u32 = 77;
    pub const NINTENDO_DSI: u32 = 78;
    pub const TI83: u32 = 79;
    pub const UZEBOX: u32 = 80;
    pub const FAMICOM_DISK_SYSTEM: u32 = 81;
    pub const PLAYSTATION_3: u32 = 82;
    pub const HUBS: u32 = 100;
    pub const EVENTS: u32 = 101;
    pub const STANDALONE: u32 = 102;
}

/// Classification of a `RetroAchievements` memory region (`RC_MEMORY_TYPE_*`).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum MemoryType {
    SystemRam,
    SaveRam,
    VideoRam,
    ReadOnly,
    HardwareController,
    VirtualRam,
    Unused,
    Unknown(u8),
}

impl From<u8> for MemoryType {
    fn from(value: u8) -> Self {
        match value {
            0 => Self::SystemRam,
            1 => Self::SaveRam,
            2 => Self::VideoRam,
            3 => Self::ReadOnly,
            4 => Self::HardwareController,
            5 => Self::VirtualRam,
            6 => Self::Unused,
            other => Self::Unknown(other),
        }
    }
}

/// One contiguous `RetroAchievements` memory region for a console.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct MemoryRegion {
    /// First address of the block as queried by `RetroAchievements`.
    pub start_address: u32,
    /// Last address (inclusive) of the block as queried by `RetroAchievements`.
    pub end_address: u32,
    /// Real hardware address corresponding to `start_address`.
    pub real_address: u32,
    /// Region classification.
    pub region_type: MemoryType,
    /// Short human-readable description supplied by `rcheevos`.
    pub description: &'static str,
}

/// Returns the `RetroAchievements` display name for `console_id`.
#[must_use]
pub fn console_name(console_id: u32) -> &'static str {
    ffi::get_console_name(console_id)
}

/// Returns the `RetroAchievements` memory-region map defined for `console_id`.
#[must_use]
pub fn console_memory_regions(console_id: u32) -> Vec<MemoryRegion> {
    ffi::get_console_memory_regions(console_id)
}
