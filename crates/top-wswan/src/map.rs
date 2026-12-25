// SPDX-License-Identifier: MPL-2.0
//! Memory and port decode. Citation numbers refer to the crate header.

use crate::model::Model;

/// Physical addresses are 20 bits wide.
pub const ADDRESS_MASK: u32 = 0xF_FFFF;
/// First address of the cartridge save RAM window.
pub const SAVE_BASE: u32 = 0x1_0000;
/// First address of cartridge ROM window 0.
pub const ROM0_BASE: u32 = 0x2_0000;
/// First address of cartridge ROM window 1.
pub const ROM1_BASE: u32 = 0x3_0000;
/// First address of the linear cartridge ROM window.
pub const LINEAR_BASE: u32 = 0x4_0000;
/// Interrupt vector table: 256 far pointers.
pub const VECTORS_END: u32 = 0x0400;
/// Colour palette RAM inside internal RAM (colour chips).
pub const PALETTE_RAM_BASE: u32 = 0xFE00;
/// Tile data base for 2-bit tiles (bank 1 follows at `0x4000` in colour).
pub const TILES_2BPP_BASE: u32 = 0x2000;
/// Tile data base for 4-bit tiles.
pub const TILES_4BPP_BASE: u32 = 0x4000;

/// What a physical address selects \[3]\[8]. `single-source (WSdev)`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Region {
    /// Internal RAM that exists in the current model and mode.
    InternalRam,
    /// Internal address space with no RAM behind it: above 16 KiB on ASWAN
    /// and on a colour chip in monochrome mode. The value read there is not
    /// documented.
    InternalOpen,
    /// Cartridge save RAM window (8-bit bus).
    Save,
    /// Cartridge ROM window 0.
    Rom0,
    /// Cartridge ROM window 1.
    Rom1,
    /// Linear cartridge ROM window.
    RomLinear,
    /// Boot ROM overlay, present until port `0xA0` bit 0 is set.
    BootRom,
}

/// Decodes a physical address. `colour_mode` is bit 7 of port `0x60`;
/// `boot_locked` is bit 0 of port `0xA0`.
#[must_use]
pub const fn region(model: Model, colour_mode: bool, boot_locked: bool, address: u32) -> Region {
    let address = address & ADDRESS_MASK;
    if !boot_locked && address >= model.boot_rom_base() {
        return Region::BootRom;
    }
    if address < SAVE_BASE {
        let limit = if model.is_colour() && colour_mode {
            0x1_0000
        } else {
            0x4000
        };
        if address < limit {
            Region::InternalRam
        } else {
            Region::InternalOpen
        }
    } else if address < ROM0_BASE {
        Region::Save
    } else if address < ROM1_BASE {
        Region::Rom0
    } else if address < LINEAR_BASE {
        Region::Rom1
    } else {
        Region::RomLinear
    }
}

/// Who answers a port access \[4].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PortOwner {
    /// System chip register.
    Soc,
    /// Internal EEPROM interface.
    InternalEeprom,
    /// Forwarded to the cartridge (8-bit bus).
    Cartridge,
    /// Nothing drives the bus.
    Open,
}

/// Routes a 16-bit port number \[4]: `0x00B8-0x00BF` internal EEPROM,
/// `0x00C0-0x00FF` cartridge, otherwise the system chip when bits 8..0 are
/// within `0x000-0x0B7`, otherwise open bus. `single-source (WSdev)`; the two
/// first ranges are read literally from the page as full 16-bit numbers.
#[must_use]
pub const fn port_owner(port: u16) -> PortOwner {
    match port {
        0x00B8..=0x00BF => PortOwner::InternalEeprom,
        0x00C0..=0x00FF => PortOwner::Cartridge,
        _ if port & 0x01FF <= 0x00B7 => PortOwner::Soc,
        _ => PortOwner::Open,
    }
}

/// Whether a system chip port has a register behind it. The page \[4] marks
/// the ports of the colour chips; the holes between the registers are those
/// of the reference emulator, `single-source (Mesen2)` (U-4376). A port
/// without a register reads the open bus value and ignores writes.
#[must_use]
pub const fn soc_port_exists(model: Model, index: u8) -> bool {
    match index {
        0x18
        | 0x19
        | 0x54..=0x5F
        | 0x61
        | 0x63
        | 0x68
        | 0x6C..=0x6F
        | 0x78..=0x7F
        | 0x9C
        | 0x9D
        | 0x9F
        | 0xA1
        | 0xAC..=0xAF
        | 0xB8..=0xFF => false,
        0x40..=0x53 => model.has_dma(),
        0x60 | 0x62 | 0x9E => model.is_colour(),
        0x64..=0x67 | 0x69..=0x6B => model.has_hyper_voice(),
        0x70..=0x77 => matches!(model, Model::Sphinx2),
        _ => true,
    }
}

/// Whether a read of an existing system chip port answers with the open bus
/// value because the register can only be written: the Hyper Voice sample
/// ports \[4], `single-source (Mesen2)`.
#[must_use]
pub const fn soc_port_write_only(index: u8) -> bool {
    matches!(index, 0x64..=0x69)
}

/// Port numbers \[4]. 16-bit registers are named at their low byte.
pub mod port {
    pub const DISPLAY_CONTROL: u8 = 0x00;
    pub const BACK_COLOUR: u8 = 0x01;
    pub const LINE_CURRENT: u8 = 0x02;
    pub const LINE_COMPARE: u8 = 0x03;
    pub const SPRITE_BASE: u8 = 0x04;
    pub const SPRITE_FIRST: u8 = 0x05;
    pub const SPRITE_COUNT: u8 = 0x06;
    pub const SCREEN_BASE: u8 = 0x07;
    pub const SCREEN2_WINDOW_LEFT: u8 = 0x08;
    pub const SCREEN2_WINDOW_TOP: u8 = 0x09;
    pub const SCREEN2_WINDOW_RIGHT: u8 = 0x0A;
    pub const SCREEN2_WINDOW_BOTTOM: u8 = 0x0B;
    pub const SPRITE_WINDOW_LEFT: u8 = 0x0C;
    pub const SPRITE_WINDOW_TOP: u8 = 0x0D;
    pub const SPRITE_WINDOW_RIGHT: u8 = 0x0E;
    pub const SPRITE_WINDOW_BOTTOM: u8 = 0x0F;
    pub const SCREEN1_SCROLL_X: u8 = 0x10;
    pub const SCREEN1_SCROLL_Y: u8 = 0x11;
    pub const SCREEN2_SCROLL_X: u8 = 0x12;
    pub const SCREEN2_SCROLL_Y: u8 = 0x13;
    pub const LCD_CONTROL: u8 = 0x14;
    pub const LCD_ICONS: u8 = 0x15;
    pub const LAST_LINE: u8 = 0x16;
    pub const BACK_PORCH: u8 = 0x17;
    pub const LINE_WRITE: u8 = 0x18;
    pub const ICON_LATCH: u8 = 0x1A;
    pub const SHADE_TABLE: u8 = 0x1C;
    pub const MONO_PALETTES: u8 = 0x20;

    pub const GDMA_SOURCE_LOW: u8 = 0x40;
    pub const GDMA_SOURCE_HIGH: u8 = 0x42;
    pub const GDMA_DESTINATION: u8 = 0x44;
    pub const GDMA_LENGTH: u8 = 0x46;
    pub const GDMA_CONTROL: u8 = 0x48;
    pub const SDMA_SOURCE_LOW: u8 = 0x4A;
    pub const SDMA_SOURCE_HIGH: u8 = 0x4C;
    pub const SDMA_LENGTH_LOW: u8 = 0x4E;
    pub const SDMA_LENGTH_HIGH: u8 = 0x50;
    pub const SDMA_CONTROL: u8 = 0x52;

    pub const SYSTEM_CONTROL_2: u8 = 0x60;
    pub const SYSTEM_CONTROL_3: u8 = 0x62;
    pub const HYPER_VOICE_LEFT: u8 = 0x64;
    pub const HYPER_VOICE_RIGHT: u8 = 0x66;
    pub const HYPER_VOICE_SAMPLE: u8 = 0x69;
    pub const HYPER_VOICE_CONTROL: u8 = 0x6A;
    pub const PANEL_TIMING: u8 = 0x70;

    pub const SOUND_FREQUENCY_1: u8 = 0x80;
    pub const SOUND_FREQUENCY_2: u8 = 0x82;
    pub const SOUND_FREQUENCY_3: u8 = 0x84;
    pub const SOUND_FREQUENCY_4: u8 = 0x86;
    pub const SOUND_VOLUME_1: u8 = 0x88;
    pub const SOUND_VOLUME_2: u8 = 0x89;
    pub const SOUND_VOLUME_3: u8 = 0x8A;
    pub const SOUND_VOLUME_4: u8 = 0x8B;
    pub const SOUND_SWEEP_STEP: u8 = 0x8C;
    pub const SOUND_SWEEP_TIME: u8 = 0x8D;
    pub const SOUND_NOISE_CONTROL: u8 = 0x8E;
    pub const SOUND_WAVE_BASE: u8 = 0x8F;
    pub const SOUND_CHANNEL_CONTROL: u8 = 0x90;
    pub const SOUND_OUTPUT_CONTROL: u8 = 0x91;
    pub const SOUND_NOISE_VALUE: u8 = 0x92;
    pub const SOUND_VOICE_VOLUME: u8 = 0x94;
    pub const SOUND_TEST: u8 = 0x95;
    pub const SOUND_OUTPUT_RIGHT: u8 = 0x96;
    pub const SOUND_OUTPUT_LEFT: u8 = 0x98;
    pub const SOUND_OUTPUT_SUM: u8 = 0x9A;
    pub const SOUND_SPEAKER_VOLUME: u8 = 0x9E;

    pub const SYSTEM_CONTROL: u8 = 0xA0;
    pub const TIMER_CONTROL: u8 = 0xA2;
    pub const SYSTEM_TEST: u8 = 0xA3;
    pub const HBLANK_TIMER_RELOAD: u8 = 0xA4;
    pub const VBLANK_TIMER_RELOAD: u8 = 0xA6;
    pub const HBLANK_TIMER_COUNTER: u8 = 0xA8;
    pub const VBLANK_TIMER_COUNTER: u8 = 0xAA;
    pub const POWER_OFF: u8 = 0xAC;

    pub const IRQ_VECTOR: u8 = 0xB0;
    pub const SERIAL_DATA: u8 = 0xB1;
    pub const IRQ_ENABLE: u8 = 0xB2;
    pub const SERIAL_CONTROL: u8 = 0xB3;
    pub const IRQ_STATUS: u8 = 0xB4;
    pub const KEYS: u8 = 0xB5;
    pub const IRQ_ACKNOWLEDGE: u8 = 0xB6;
    pub const NMI_CONTROL: u8 = 0xB7;
    pub const EEPROM_DATA: u8 = 0xBA;
    pub const EEPROM_COMMAND: u8 = 0xBC;
    pub const EEPROM_CONTROL: u8 = 0xBE;

    pub const CART_BANK_LINEAR: u8 = 0xC0;
    pub const CART_BANK_RAM: u8 = 0xC1;
    pub const CART_BANK_ROM0: u8 = 0xC2;
    pub const CART_BANK_ROM1: u8 = 0xC3;
    pub const CART_EEPROM_DATA: u8 = 0xC4;
    pub const CART_EEPROM_COMMAND: u8 = 0xC6;
    pub const CART_EEPROM_CONTROL: u8 = 0xC8;
    pub const CART_RTC_COMMAND: u8 = 0xCA;
    pub const CART_RTC_DATA: u8 = 0xCB;
    pub const CART_GPO_DIRECTION: u8 = 0xCC;
    pub const CART_GPO_DATA: u8 = 0xCD;
    pub const CART_FLASH_ENABLE: u8 = 0xCE;
    pub const CART_BANK_LINEAR_MIRROR: u8 = 0xCF;
    pub const CART_BANK_RAM_WIDE: u8 = 0xD0;
    pub const CART_BANK_ROM0_WIDE: u8 = 0xD2;
    pub const CART_BANK_ROM1_WIDE: u8 = 0xD4;
    pub const CART_KARNAK_TIMER: u8 = 0xD6;
    pub const CART_KARNAK_SAMPLE_IN: u8 = 0xD8;
    pub const CART_KARNAK_SAMPLE_OUT: u8 = 0xD9;
}
