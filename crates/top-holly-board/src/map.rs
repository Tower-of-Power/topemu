// SPDX-License-Identifier: MPL-2.0
//! # Physical address decode parameterised by [`BoardProfile`]
//!
//! ## Overview
//!
//! Translates a 29-bit physical SH-4 external address into a concrete board
//! target according to the fitted memory capacities in [`BoardProfile`].
//! Upper SH-4 region bits (`31:29`) are masked away before decoding.
//!
//! | Physical range | 16/8/2 (Dreamcast / Atomiswave) | 32/16/8 (NAOMI) |
//! |---|---|---|
//! | `0000_0000..=001F_FFFF` | Boot (`2 MiB` DC; `128 KiB` AW, rest unmapped) | Boot (`2 MiB` EPROM) |
//! | `0020_0000..=0021_FFFF` | Backup (`128 KiB` flash / SRAM) | Backup (`32 KiB` SRAM, rest unmapped) |
//! | `005F_6800..=005F_69FF` | Holly system bus (`SB_*`) | Holly system bus (`SB_*`) |
//! | `005F_6C00..=005F_6CFF` | Holly Maple host | Holly Maple host |
//! | `005F_7000..=005F_70FF` | Board G1 device ports | Board G1 device ports |
//! | `005F_7400..=005F_74FF` | Holly G1 DMA & cycle timing | Holly G1 DMA & cycle timing |
//! | `005F_7800..=005F_78FF` | Holly G2 DMA control | Holly G2 DMA control |
//! | `005F_7C00..=005F_7CFF` | Holly graphics DMA control | Holly graphics DMA control |
//! | `005F_8000..=005F_9FFF` | Holly `PowerVR2` CORE & TA registers | Holly `PowerVR2` CORE & TA registers |
//! | `0060_0000..=0060_07FF` | G2 modem / cabinet I/O window | G2 modem / cabinet I/O window |
//! | `0070_0000..=0070_7FFF` | AICA sound registers | AICA sound registers |
//! | `0071_0000..=0071_000B` | AICA real-time clock | AICA real-time clock |
//! | `0080_0000..=00FF_FFFF` | `2 MiB` wave RAM (`0080..009F_FFFF`) | `8 MiB` wave RAM (`0080..00FF_FFFF`) |
//! | `0100_0000..=01FF_FFFF` | G2 expansion area 0 | G2 expansion area 0 |
//! | `0400_0000..=04FF_FFFF` | `8 MiB` VRAM wide (`0400..047F_FFFF`) | `16 MiB` VRAM wide (`0400..04FF_FFFF`) |
//! | `0500_0000..=05FF_FFFF` | `8 MiB` VRAM narrow (`0500..057F_FFFF`) | `16 MiB` VRAM narrow (`0500..05FF_FFFF`) |
//! | `0C00_0000..=0FFF_FFFF` | `16 MiB` main RAM (4 mirrors) | `32 MiB` main RAM (2 mirrors) |
//! | `1000_0000..=107F_FFFF` | TA polygon parameter FIFO | TA polygon parameter FIFO |
//! | `1080_0000..=10FF_FFFF` | TA YUV converter FIFO | TA YUV converter FIFO |
//! | `1100_0000..=11FF_FFFF` | TA direct texture FIFO | TA direct texture FIFO |
//! | `1400_0000..=17FF_FFFF` | G2 expansion area 5 | G2 expansion area 5 |
//! | `1C00_0000..=1FFF_FFFF` | SH-4 internal (area 7) | SH-4 internal (area 7) |
//!
//! ## Behaviour and quirks
//!
//! 1. **Area image folding.** On single-CLX2 boards, the upper halves of areas
//!    0 (`02..03`), 1 (`06..07`) and 4 (`12..13`) mirror their lower halves,
//!    except `0200_0000..=023F_FFFF` which does not mirror boot/backup ROM
//!    (Dreamcast official; NAOMI 1 / Atomiswave single-source \[1]\[2]).
//!    Callers that need bit 25 (such as `SB_LMMODE0` vs `SB_LMMODE1` on the TA
//!    direct texture path) inspect the pre-folded address.
//! 2. **Strict wave RAM and VRAM windows.** Offsets beyond the fitted capacity
//!    of [`BoardProfile::wave_ram`] or [`BoardProfile::vram`] decode as
//!    [`Target::Unmapped`], matching Dreamcast's `00A0_0000` and `0480_0000`
//!    boundaries while opening the full 8 MiB / 16 MiB windows on NAOMI.
//! 3. **Inhibited area.** Unmapped accesses in `0040_0000..=005F_5FFF` raise
//!    `error::SH4_INHIBITED_AREA_ACCESS` when accessed by the CPU (official).
//!
//! ## Known unknowns
//!
//! - `U-5283`: extent of area images and unmapped read values.
//! - `U-5841`: 16 MiB NAOMI narrow VRAM bank/page bit selection.
//! - `U-5901`: Atomiswave address images and reset reads.
//!
//! ## References
//!
//! - \[1] `docs/research/atomiswave/plan.md` §2.1.
//! - \[2] `docs/research/naomi/plan.md` §2.1.

use crate::profile::BoardProfile;

/// 29-bit physical address mask (strips SH-4 region bits `31:29`).
pub const PHYSICAL_MASK: u32 = 0x1FFF_FFFF;

/// Canonical physical base of the G2 modem / cabinet I/O window.
pub const G2_MODEM_BASE: u32 = 0x0060_0000;

/// What a physical address selects on a single-CLX2 Holly board.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Target {
    /// Boot ROM / boot flash, byte offset from `0x0000_0000`.
    Boot(u32),
    /// Backup flash / battery SRAM, byte offset from `0x0020_0000`.
    Backup(u32),
    /// Holly system bus registers, offset from `0x005F_6800`.
    SystemBus(u32),
    /// Holly Maple host registers, offset from `0x005F_6C00`.
    Maple(u32),
    /// Board-specific G1 device ports, offset from `0x005F_7000`.
    G1Device(u32),
    /// Holly G1 DMA & cycle timing registers, offset from `0x005F_7400`.
    G1Control(u32),
    /// Holly G2 DMA control registers, offset from `0x005F_7800`.
    G2Control(u32),
    /// Holly graphics DMA control registers, offset from `0x005F_7C00`.
    GraphicsDma(u32),
    /// Holly `PowerVR2` CORE & TA registers, offset from `0x005F_8000`.
    GraphicsCore(u32),
    /// G2 modem / cabinet I/O window, offset from `0x0060_0000`.
    G2Modem(u32),
    /// AICA sound registers, offset from `0x0070_0000`.
    AicaRegisters(u32),
    /// AICA real-time clock registers, offset from `0x0071_0000`.
    AicaClock(u32),
    /// AICA shared wave RAM, byte offset from `0x0080_0000`.
    SoundRam(u32),
    /// G2 external expansion window (`0x0100_0000..` or `0x1400_0000..`),
    /// carrying the canonical folded physical address.
    G2Expansion(u32),
    /// CLX2 texture memory via the 64-bit wide path, offset from `0x0400_0000`.
    Texture64(u32),
    /// CLX2 texture memory via the 32-bit narrow path, offset from `0x0500_0000`.
    Texture32(u32),
    /// SH-4 main SDRAM, byte offset wrapped to [`BoardProfile::main_ram_len`].
    MainRam(u32),
    /// Tile accelerator polygon parameter FIFO, offset from `0x1000_0000`.
    TaParameters(u32),
    /// Tile accelerator YUV converter FIFO, offset from `0x1080_0000`.
    TaYuv(u32),
    /// Tile accelerator direct texture FIFO, offset from `0x1100_0000`.
    TaTexture(u32),
    /// SH-4 internal register area (area 7: `0x1C00_0000..=0x1FFF_FFFF`).
    Internal(u32),
    /// Unmapped physical address.
    Unmapped(u32),
}

impl Target {
    /// Canonical physical address presented to a G2 endpoint when this target
    /// falls inside the G2 modem/cabinet or expansion windows.
    #[must_use]
    pub const fn g2_physical(self) -> Option<u32> {
        match self {
            Self::G2Modem(offset) => Some(G2_MODEM_BASE + offset),
            Self::G2Expansion(physical) => Some(physical),
            _ => None,
        }
    }
}

/// Folds single-CLX2 upper area mirrors (`02..03`, `06..07`, `12..13`) while
/// leaving the non-mirrored boot/backup hole (`0200_0000..=023F_FFFF`) intact.
const fn fold_images(physical: u32) -> u32 {
    if matches!(physical, 0x0200_0000..=0x023F_FFFF) {
        return physical;
    }
    match physical >> 24 {
        0x02 | 0x03 | 0x06 | 0x07 | 0x12 | 0x13 => physical & !0x0200_0000,
        _ => physical,
    }
}

/// Decodes a physical SH-4 address according to `profile`.
#[inline]
#[must_use]
pub const fn decode(address: u32, profile: &BoardProfile) -> Target {
    let physical = address & PHYSICAL_MASK;
    match physical {
        0x0C00_0000..=0x0FFF_FFFF => Target::MainRam(physical & profile.main_ram_mask()),
        0x0000_0000..=0x001F_FFFF => {
            if physical < profile.boot_window_len {
                Target::Boot(physical)
            } else {
                Target::Unmapped(physical)
            }
        }
        _ => decode_folded(fold_images(physical), profile),
    }
}

const fn decode_folded(physical: u32, profile: &BoardProfile) -> Target {
    match physical {
        0x0020_0000..=0x0021_FFFF => {
            let offset = physical - 0x0020_0000;
            if offset < profile.backup_window_len {
                Target::Backup(offset)
            } else {
                Target::Unmapped(physical)
            }
        }
        0x005F_6800..=0x005F_69FF => Target::SystemBus(physical - 0x005F_6800),
        0x005F_6C00..=0x005F_6CFF => Target::Maple(physical - 0x005F_6C00),
        0x005F_7000..=0x005F_70FF => Target::G1Device(physical - 0x005F_7000),
        0x005F_7400..=0x005F_74FF => Target::G1Control(physical - 0x005F_7400),
        0x005F_7800..=0x005F_78FF => Target::G2Control(physical - 0x005F_7800),
        0x005F_7C00..=0x005F_7CFF => Target::GraphicsDma(physical - 0x005F_7C00),
        0x005F_8000..=0x005F_9FFF => Target::GraphicsCore(physical - 0x005F_8000),
        0x0060_0000..=0x0060_07FF => Target::G2Modem(physical - 0x0060_0000),
        0x0070_0000..=0x0070_7FFF => Target::AicaRegisters(physical - 0x0070_0000),
        0x0071_0000..=0x0071_000B => Target::AicaClock(physical - 0x0071_0000),
        0x0080_0000..=0x00FF_FFFF => {
            let offset = physical - 0x0080_0000;
            match profile.wave_ram.decode_host_strict(offset) {
                Some(in_ram) => Target::SoundRam(in_ram),
                None => Target::Unmapped(physical),
            }
        }
        0x0100_0000..=0x01FF_FFFF | 0x1400_0000..=0x17FF_FFFF => Target::G2Expansion(physical),
        0x0400_0000..=0x04FF_FFFF => {
            let offset = physical - 0x0400_0000;
            if profile.vram.contains(offset) {
                Target::Texture64(offset)
            } else {
                Target::Unmapped(physical)
            }
        }
        0x0500_0000..=0x05FF_FFFF => {
            let offset = physical - 0x0500_0000;
            if profile.vram.contains(offset) {
                Target::Texture32(offset)
            } else {
                Target::Unmapped(physical)
            }
        }
        0x1000_0000..=0x107F_FFFF => Target::TaParameters(physical - 0x1000_0000),
        0x1080_0000..=0x10FF_FFFF => Target::TaYuv(physical - 0x1080_0000),
        0x1100_0000..=0x11FF_FFFF => Target::TaTexture(physical - 0x1100_0000),
        0x1C00_0000..=0x1FFF_FFFF => Target::Internal(physical),
        _ => Target::Unmapped(physical),
    }
}
