// SPDX-License-Identifier: MPL-2.0
//! Physical address decode of the board.
//!
//! The table is in the crate header. [`decode`] takes a 29-bit physical
//! address: the processor crate has already removed the region bits (and,
//! with the memory management unit on, translated the address).

/// Boot ROM size in bytes.
pub const BOOT_ROM_LEN: u32 = 0x0020_0000;
/// Flash ROM size in bytes.
pub const FLASH_LEN: u32 = 0x0002_0000;
/// Main memory size in bytes.
pub const MAIN_RAM_LEN: u32 = 0x0100_0000;
/// Texture memory size in bytes.
pub const TEXTURE_RAM_LEN: u32 = 0x0080_0000;
/// Sound memory size in bytes.
pub const SOUND_RAM_LEN: u32 = 0x0020_0000;

/// Mask of a physical address.
pub const PHYSICAL_MASK: u32 = 0x1FFF_FFFF;

/// What a physical address selects. The value carried is the offset inside
/// the block.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Target {
    /// Boot ROM.
    BootRom(u32),
    /// Flash ROM.
    Flash(u32),
    /// System bus registers, offset from `005F_6800`.
    SystemBus(u32),
    /// Maple registers, offset from `005F_6C00`.
    Maple(u32),
    /// GD-ROM drive registers, offset from `005F_7000`.
    GdRom(u32),
    /// G1 bus control, offset from `005F_7400`.
    G1Control(u32),
    /// G2 bus control, offset from `005F_7800`.
    G2Control(u32),
    /// Graphics DMA control, offset from `005F_7C00`.
    GraphicsDma(u32),
    /// Graphics core and tile accelerator registers, offset from
    /// `005F_8000`.
    GraphicsCore(u32),
    /// Modem, offset from `0060_0000`.
    Modem(u32),
    /// AICA registers, offset from `0070_0000`.
    AicaRegisters(u32),
    /// AICA real-time clock, offset from `0071_0000`.
    AicaClock(u32),
    /// AICA sound memory.
    SoundRam(u32),
    /// Expansion device on the G2 bus. The value is the full physical
    /// address, because devices decode both expansion ranges themselves.
    Expansion(u32),
    /// Texture memory through the 64-bit path.
    Texture64(u32),
    /// Texture memory through the 32-bit path.
    Texture32(u32),
    /// Main memory.
    MainRam(u32),
    /// Tile accelerator parameter input.
    TaParameters(u32),
    /// Tile accelerator YUV converter input.
    TaYuv(u32),
    /// Tile accelerator direct texture input.
    TaTexture(u32),
    /// Processor internal area: never reaches the board.
    Internal(u32),
    /// Nothing decodes here. What a read returns is not known (U-5283).
    Unmapped(u32),
}

/// Undoes the area images of quirk 1 of the crate header.
const fn fold_images(physical: u32) -> u32 {
    if matches!(physical, 0x0200_0000..=0x023F_FFFF) {
        return physical;
    }
    match physical >> 24 {
        // Area 0 image, area 1 image, area 4 image.
        0x02 | 0x03 | 0x06 | 0x07 | 0x12 | 0x13 => physical & !0x0200_0000,
        _ => physical,
    }
}

/// Decodes a physical address.
#[inline]
#[must_use]
pub const fn decode(address: u32) -> Target {
    let physical = address & PHYSICAL_MASK;
    // The two usual instruction sources need no image folding. Area 3
    // repeats main RAM four times and area 0 does not mirror the boot ROM.
    match physical {
        0x0C00_0000..=0x0FFF_FFFF => Target::MainRam(physical & (MAIN_RAM_LEN - 1)),
        0x0000_0000..=0x001F_FFFF => Target::BootRom(physical),
        _ => decode_other(fold_images(physical)),
    }
}

const fn decode_other(physical: u32) -> Target {
    // No device image may fold into either range handled before fold_images.
    debug_assert!(!matches!(
        physical,
        0x0000_0000..=0x001F_FFFF | 0x0C00_0000..=0x0FFF_FFFF
    ));
    match physical {
        0x0020_0000..=0x0021_FFFF => Target::Flash(physical - 0x0020_0000),
        0x005F_6800..=0x005F_69FF => Target::SystemBus(physical - 0x005F_6800),
        0x005F_6C00..=0x005F_6CFF => Target::Maple(physical - 0x005F_6C00),
        0x005F_7000..=0x005F_70FF => Target::GdRom(physical - 0x005F_7000),
        0x005F_7400..=0x005F_74FF => Target::G1Control(physical - 0x005F_7400),
        0x005F_7800..=0x005F_78FF => Target::G2Control(physical - 0x005F_7800),
        0x005F_7C00..=0x005F_7CFF => Target::GraphicsDma(physical - 0x005F_7C00),
        0x005F_8000..=0x005F_9FFF => Target::GraphicsCore(physical - 0x005F_8000),
        0x0060_0000..=0x0060_07FF => Target::Modem(physical - 0x0060_0000),
        0x0070_0000..=0x0070_7FFF => Target::AicaRegisters(physical - 0x0070_0000),
        0x0071_0000..=0x0071_000B => Target::AicaClock(physical - 0x0071_0000),
        0x0080_0000..=0x009F_FFFF => Target::SoundRam(physical - 0x0080_0000),
        0x0100_0000..=0x01FF_FFFF | 0x1400_0000..=0x17FF_FFFF => Target::Expansion(physical),
        0x0400_0000..=0x047F_FFFF => Target::Texture64(physical - 0x0400_0000),
        0x0500_0000..=0x057F_FFFF => Target::Texture32(physical - 0x0500_0000),
        0x1000_0000..=0x107F_FFFF => Target::TaParameters(physical - 0x1000_0000),
        0x1080_0000..=0x10FF_FFFF => Target::TaYuv(physical - 0x1080_0000),
        0x1100_0000..=0x11FF_FFFF => Target::TaTexture(physical - 0x1100_0000),
        0x1C00_0000..=0x1FFF_FFFF => Target::Internal(physical),
        _ => Target::Unmapped(physical),
    }
}
