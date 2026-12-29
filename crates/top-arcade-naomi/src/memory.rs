// SPDX-License-Identifier: MPL-2.0
//! NAOMI 1 / NAOMI 2 memory geometry, board configuration straps, physical
//! address decoder, read-only 2 MiB boot EPROM, 32 KiB direct battery SRAM,
//! 32 MiB main RAM, 16 MiB CLX2 VRAM per chip, 8 MiB AICA wave RAM and
//! NAOMI 2 32 MiB ELAN geometry RAM (`README.md` §§1–3, 7; `plan.md` §4).

use alloc::{boxed::Box, vec};
use top_state::{MemBlock, MemClass, MemId, Pod, StateError};

/// Physical base and capacity of the read-only 2 MiB boot EPROM (`IC27 27C160`).
pub const BOOT_ROM_BASE: u32 = 0x0000_0000;
pub const BOOT_ROM_BYTES: usize = 2 * 1024 * 1024;
pub const BOOT_ROM_END: u32 = 0x001F_FFFF;

/// Physical base and capacity of the 32 KiB direct battery-backed SRAM.
/// Dreamcast flash command decoding has no place here (`README.md` §3).
pub const SRAM_BASE: u32 = 0x0020_0000;
pub const SRAM_BYTES: usize = 32 * 1024;
pub const SRAM_END: u32 = 0x0020_7FFF;

/// Holly A / B system control and interrupt banks.
pub const HOLLY_A_BASE: u32 = 0x005F_6800;
pub const HOLLY_A_END: u32 = 0x005F_69FF;
pub const HOLLY_B_BASE: u32 = 0x025F_6800;
pub const HOLLY_B_END: u32 = 0x025F_69FF;

/// Maple table engine registers.
pub const MAPLE_BASE: u32 = 0x005F_6C00;
pub const MAPLE_END: u32 = 0x005F_6CFF;

/// G1 board ports (low 16-bit lane of each 4-byte slot).
pub const G1_BOARD_BASE: u32 = 0x005F_7000;
pub const G1_BOARD_END: u32 = 0x005F_70FF;

/// Holly G1, G2 and graphics DMA register blocks.
pub const HOLLY_DMA_A_BASE: u32 = 0x005F_7400;
pub const HOLLY_DMA_A_END: u32 = 0x005F_7FFF;
pub const HOLLY_DMA_B_BASE: u32 = 0x025F_7C00;
pub const HOLLY_DMA_B_END: u32 = 0x025F_7FFF;

/// CLX2 A / B CORE, TA, SPG, palette and framebuffer control registers.
pub const CLX_CORE_A_BASE: u32 = 0x005F_8000;
pub const CLX_CORE_A_END: u32 = 0x005F_9FFF;
pub const CLX_CORE_B_BASE: u32 = 0x025F_8000;
pub const CLX_CORE_B_END: u32 = 0x025F_9FFF;

/// AICA sound register bank and RTC.
pub const AICA_REGS_BASE: u32 = 0x0070_0000;
pub const AICA_REGS_END: u32 = 0x0070_7FFF;
pub const RTC_BASE: u32 = 0x0071_0000;
pub const RTC_END: u32 = 0x0071_000B;

/// Full 8 MiB shared AICA wave RAM.
pub const WAVE_RAM_BASE: u32 = 0x0080_0000;
pub const WAVE_RAM_BYTES: usize = 8 * 1024 * 1024;
pub const WAVE_RAM_END: u32 = 0x00FF_FFFF;

/// G2 extension window (stack-dependent).
pub const G2_EXT_BASE: u32 = 0x0100_0000;
pub const G2_EXT_END: u32 = 0x01FF_FFFF;

/// Per-chip CLX2 VRAM capacity (`16 MiB`).
pub const VRAM_BYTES: usize = 16 * 1024 * 1024;
/// CLX2 A wide (`64-bit`) and narrow (`32-bit`) VRAM views.
pub const VRAM_A_WIDE_BASE: u32 = 0x0400_0000;
pub const VRAM_A_WIDE_END: u32 = 0x04FF_FFFF;
pub const VRAM_A_NARROW_BASE: u32 = 0x0500_0000;
pub const VRAM_A_NARROW_END: u32 = 0x05FF_FFFF;
/// CLX2 B wide/narrow VRAM views on NAOMI 2 (mirrors of CLX2 A on NAOMI 1).
pub const VRAM_B_WIDE_BASE: u32 = 0x0600_0000;
pub const VRAM_B_WIDE_END: u32 = 0x06FF_FFFF;
pub const VRAM_B_NARROW_BASE: u32 = 0x0700_0000;
pub const VRAM_B_NARROW_END: u32 = 0x07FF_FFFF;

/// NAOMI 2 broadcast register windows and ELAN geometry processor ranges.
pub const BROADCAST_HOLLY_BASE: u32 = 0x085F_6800;
pub const BROADCAST_HOLLY_END: u32 = 0x085F_69FF;
pub const BROADCAST_CORE_BASE: u32 = 0x085F_8000;
pub const BROADCAST_CORE_END: u32 = 0x085F_9FFF;
pub const ELAN_REGS_BASE: u32 = 0x0880_0000;
pub const ELAN_REGS_END: u32 = 0x0880_00FF;
pub const ELAN_CMD_BASE: u32 = 0x0900_0000;
pub const ELAN_CMD_END: u32 = 0x09FF_FFFF;
pub const ELAN_RAM_BASE: u32 = 0x0A00_0000;
pub const ELAN_RAM_BYTES: usize = 32 * 1024 * 1024;
pub const ELAN_RAM_END: u32 = 0x0BFF_FFFF;

/// 32 MiB system main RAM and its `+0x0200_0000` mirror (`README.md` §3).
pub const MAIN_RAM_BASE: u32 = 0x0C00_0000;
pub const MAIN_RAM_BYTES: usize = 32 * 1024 * 1024;
pub const MAIN_RAM_END: u32 = 0x0DFF_FFFF;
pub const MAIN_RAM_MIRROR_BASE: u32 = 0x0E00_0000;
pub const MAIN_RAM_MIRROR_END: u32 = 0x0FFF_FFFF;

/// TA polygon, YUV and direct texture input windows (`A` and `B`/alternate).
pub const TA_A_BASE: u32 = 0x1000_0000;
pub const TA_A_END: u32 = 0x11FF_FFFF;
pub const TA_B_BASE: u32 = 0x1200_0000;
pub const TA_B_END: u32 = 0x13FF_FFFF;

/// Default erased byte value for unprogrammed EPROM locations.
pub const BOOT_ROM_ERASED: u8 = 0xFF;
/// Initial byte value of fresh battery-backed SRAM.
pub const SRAM_INITIAL: u8 = 0x00;

/// Filter-board SW1 4-switch bit mask (`SW1:1..=4`, `README.md` §2).
pub const SW1_VALID_MASK: u8 = 0x0F;
/// `SW1:1` bit selects 31 kHz VGA when high (`1`), 15 kHz RGB when low (`0`).
pub const SW1_MONITOR_31KHZ_BIT: u8 = 1 << 0;

/// Canonical `top-state` memory block IDs in strict path/key order (`plan.md` §4).
pub const MAIN_RAM_MEM_ID: MemId = MemId {
    path: [2, 0, 0, 0],
    key: 1,
};
pub const SRAM_MEM_ID: MemId = MemId {
    path: [2, 0, 0, 0],
    key: 2,
};
pub const VRAM_A_MEM_ID: MemId = MemId {
    path: [4, 0, 0, 0],
    key: 1,
};
pub const VRAM_B_MEM_ID: MemId = MemId {
    path: [4, 0, 1, 0],
    key: 1,
};
pub const WAVE_RAM_MEM_ID: MemId = MemId {
    path: [5, 0, 0, 0],
    key: 1,
};
pub const ELAN_RAM_MEM_ID: MemId = MemId {
    path: [9, 0, 0, 0],
    key: 1,
};

/// Hardware motherboard generation (`README.md` §§1–2, 7).
#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod)]
#[repr(u8)]
pub enum BoardGeneration {
    /// Original NAOMI: 1 × CLX2 (16 MiB VRAM), 32 MiB main RAM, 8 MiB wave RAM.
    Naomi1 = 0,
    /// NAOMI 2 (`171-8082C`): 2 × CLX2 (2 × 16 MiB VRAM), 32 MiB ELAN RAM,
    /// 32 MiB main RAM, 8 MiB wave RAM.
    Naomi2 = 1,
}

impl BoardGeneration {
    #[must_use]
    pub const fn clx_count(self) -> u8 {
        match self {
            Self::Naomi1 => 1,
            Self::Naomi2 => 2,
        }
    }

    #[must_use]
    pub const fn has_elan(self) -> bool {
        matches!(self, Self::Naomi2)
    }

    #[must_use]
    pub const fn main_ram_bytes(self) -> usize {
        let _ = self;
        MAIN_RAM_BYTES
    }

    #[must_use]
    pub const fn vram_bytes_per_chip(self) -> usize {
        let _ = self;
        VRAM_BYTES
    }

    #[must_use]
    pub const fn total_vram_bytes(self) -> usize {
        match self {
            Self::Naomi1 => VRAM_BYTES,
            Self::Naomi2 => VRAM_BYTES * 2,
        }
    }

    #[must_use]
    pub const fn elan_ram_bytes(self) -> usize {
        match self {
            Self::Naomi1 => 0,
            Self::Naomi2 => ELAN_RAM_BYTES,
        }
    }

    #[must_use]
    pub const fn wave_ram_bytes(self) -> usize {
        let _ = self;
        WAVE_RAM_BYTES
    }

    #[must_use]
    pub const fn boot_rom_bytes(self) -> usize {
        let _ = self;
        BOOT_ROM_BYTES
    }

    #[must_use]
    pub const fn sram_bytes(self) -> usize {
        let _ = self;
        SRAM_BYTES
    }
}

/// Regional boot/cabinet strap (`README.md` §2).
#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod)]
#[repr(u8)]
pub enum BoardRegion {
    Japan = 0,
    Usa = 1,
    Export = 2,
    Korea = 3,
    Australia = 4,
}

/// Monitor scan-rate strap read via `SW1:1` / MIE port 5 bit 0 (`README.md` §2).
#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod)]
#[repr(u8)]
pub enum MonitorMode {
    /// `SW1:1` low (`0`): 15 kHz cabinet RGB (15.73 kHz interlace).
    Rgb15kHz = 0,
    /// `SW1:1` high (`1`): 31 kHz VGA (31.47 kHz progressive).
    Vga31kHz = 1,
}

impl MonitorMode {
    /// Pin level presented on MIE port 5 bit 0 (`true` = 31 kHz, `false` = 15 kHz).
    #[must_use]
    pub const fn sw1_1_high(self) -> bool {
        matches!(self, Self::Vga31kHz)
    }

    #[must_use]
    pub const fn from_sw1_1(high: bool) -> Self {
        if high { Self::Vga31kHz } else { Self::Rgb15kHz }
    }
}

/// Graphics chip selector (`A` on NAOMI 1/2, `B` on NAOMI 2).
#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod)]
#[repr(u8)]
pub enum ClxUnit {
    A = 0,
    B = 1,
}

/// VRAM access view (`64-bit` wide vs. `32-bit` narrow interleaved view).
#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod)]
#[repr(u8)]
pub enum VramView {
    Wide = 0,
    Narrow = 1,
}

/// Board configuration straps: generation, region, monitor rate and SW1 bank.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod)]
pub struct BoardConfig {
    #[id(1)]
    pub generation: BoardGeneration,
    #[id(2)]
    pub region: BoardRegion,
    #[id(3)]
    pub monitor: MonitorMode,
    #[id(4)]
    pub sw1_bits: u8,
}

impl BoardConfig {
    /// Construct a validated board configuration with `SW1:1` synced to `monitor`
    /// and `SW1:2..=4` cleared (`0`).
    #[must_use]
    pub const fn new(
        generation: BoardGeneration,
        region: BoardRegion,
        monitor: MonitorMode,
    ) -> Self {
        let sw1_bits = if monitor.sw1_1_high() {
            SW1_MONITOR_31KHZ_BIT
        } else {
            0
        };
        Self {
            generation,
            region,
            monitor,
            sw1_bits,
        }
    }

    /// Construct with explicit 4-bit filter-board `SW1` switches (`SW1:1`
    /// determines [`MonitorMode`]).
    ///
    /// # Errors
    /// Returns [`MemoryError::InvalidConfig`] if bits above `0x0F` are set.
    pub const fn with_sw1(
        generation: BoardGeneration,
        region: BoardRegion,
        sw1_bits: u8,
    ) -> Result<Self, MemoryError> {
        if sw1_bits & !SW1_VALID_MASK != 0 {
            return Err(MemoryError::InvalidConfig);
        }
        Ok(Self {
            generation,
            region,
            monitor: MonitorMode::from_sw1_1(sw1_bits & SW1_MONITOR_31KHZ_BIT != 0),
            sw1_bits,
        })
    }

    /// Validate that `sw1_bits` is within `0..=0x0F` and agrees with `monitor`.
    ///
    /// # Errors
    /// Returns [`MemoryError::InvalidConfig`] on inconsistent strap bits.
    pub const fn validate(&self) -> Result<(), MemoryError> {
        if self.sw1_bits & !SW1_VALID_MASK != 0 {
            return Err(MemoryError::InvalidConfig);
        }
        if (self.sw1_bits & SW1_MONITOR_31KHZ_BIT != 0) != self.monitor.sw1_1_high() {
            return Err(MemoryError::InvalidConfig);
        }
        Ok(())
    }
}

/// Errors configuring or loading board memory images.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum MemoryError {
    /// Boot EPROM or SRAM image length did not match the hardware capacity.
    WrongLength,
    /// Board configuration straps contained undefined or contradictory bits.
    InvalidConfig,
}

/// Result of a guest write to physical board memory space.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum WriteOutcome {
    /// Byte(s) stored into mutable RAM or battery SRAM.
    Written,
    /// Target is read-only (`IC27` boot EPROM); write ignored cleanly.
    ReadOnlyIgnored,
    /// Target is unmapped or not backed by directly writable RAM here.
    Unmapped,
}

/// Decoded physical SH-4 address target (`README.md` §§3, 7).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum MemoryTarget {
    BootRom {
        offset: u32,
    },
    BatterySram {
        offset: u32,
    },
    HollyControl {
        chip: ClxUnit,
        offset: u16,
        mirror: bool,
    },
    MapleControl {
        offset: u16,
    },
    G1BoardPorts {
        offset: u16,
    },
    HollyDma {
        chip: ClxUnit,
        offset: u16,
        mirror: bool,
    },
    ClxCore {
        chip: ClxUnit,
        offset: u16,
        mirror: bool,
    },
    AicaRegs {
        offset: u16,
    },
    Rtc {
        offset: u8,
    },
    WaveRam {
        offset: u32,
    },
    G2Ext {
        offset: u32,
    },
    Vram {
        chip: ClxUnit,
        view: VramView,
        offset: u32,
        mirror: bool,
    },
    BroadcastControl {
        offset: u16,
    },
    BroadcastCore {
        offset: u16,
    },
    ElanRegs {
        offset: u16,
    },
    ElanCommand {
        offset: u32,
    },
    ElanRam {
        offset: u32,
    },
    MainRam {
        offset: u32,
        mirror: bool,
    },
    TaInput {
        chip: ClxUnit,
        offset: u32,
        mirror: bool,
    },
    Unmapped,
}

/// Coherent working-hypothesis mapping from a 16 MiB narrow VRAM offset to its
/// underlying wide VRAM byte offset (`README.md` §3, `U-5841`).
///
/// Bit 23 selects the 8 MiB page; bit 22 selects the 32-bit bank within that
/// page; bits `21..=2` index 32-bit words within the 4 MiB bank; bits `1..=0`
/// select the byte lane. Consequently:
/// - narrow `0x0040_0000` maps to wide `0x0000_0004`
/// - narrow `0x0080_0000` maps to wide `0x0080_0000`
#[must_use]
pub const fn narrow_to_wide_vram_offset(narrow: u32) -> u32 {
    let clamped = narrow & 0x00FF_FFFF;
    let page = clamped & 0x0080_0000;
    let bank = (clamped >> 22) & 1;
    let word_in_bank = (clamped & 0x003F_FFFC) << 1;
    let byte_lane = clamped & 0x3;
    page | word_in_bank | (bank << 2) | byte_lane
}

const fn offset_u16(addr: u32, base: u32) -> u16 {
    let [lo, hi, _, _] = (addr - base).to_le_bytes();
    u16::from_le_bytes([lo, hi])
}

const fn offset_u8(addr: u32, base: u32) -> u8 {
    (addr - base).to_le_bytes()[0]
}

const fn decode_dual_clx_and_elan(generation: BoardGeneration, addr: u32) -> MemoryTarget {
    match addr {
        HOLLY_B_BASE..=HOLLY_B_END => match generation {
            BoardGeneration::Naomi1 => MemoryTarget::HollyControl {
                chip: ClxUnit::A,
                offset: offset_u16(addr, HOLLY_B_BASE),
                mirror: true,
            },
            BoardGeneration::Naomi2 => MemoryTarget::HollyControl {
                chip: ClxUnit::B,
                offset: offset_u16(addr, HOLLY_B_BASE),
                mirror: false,
            },
        },
        HOLLY_DMA_B_BASE..=HOLLY_DMA_B_END => match generation {
            BoardGeneration::Naomi1 => MemoryTarget::HollyDma {
                chip: ClxUnit::A,
                offset: offset_u16(addr - 0x0200_0000, HOLLY_DMA_A_BASE),
                mirror: true,
            },
            BoardGeneration::Naomi2 => MemoryTarget::HollyDma {
                chip: ClxUnit::B,
                offset: offset_u16(addr, HOLLY_DMA_B_BASE),
                mirror: false,
            },
        },
        CLX_CORE_B_BASE..=CLX_CORE_B_END => match generation {
            BoardGeneration::Naomi1 => MemoryTarget::ClxCore {
                chip: ClxUnit::A,
                offset: offset_u16(addr, CLX_CORE_B_BASE),
                mirror: true,
            },
            BoardGeneration::Naomi2 => MemoryTarget::ClxCore {
                chip: ClxUnit::B,
                offset: offset_u16(addr, CLX_CORE_B_BASE),
                mirror: false,
            },
        },
        VRAM_B_WIDE_BASE..=VRAM_B_WIDE_END => MemoryTarget::Vram {
            chip: match generation {
                BoardGeneration::Naomi1 => ClxUnit::A,
                BoardGeneration::Naomi2 => ClxUnit::B,
            },
            view: VramView::Wide,
            offset: addr - VRAM_B_WIDE_BASE,
            mirror: matches!(generation, BoardGeneration::Naomi1),
        },
        VRAM_B_NARROW_BASE..=VRAM_B_NARROW_END => MemoryTarget::Vram {
            chip: match generation {
                BoardGeneration::Naomi1 => ClxUnit::A,
                BoardGeneration::Naomi2 => ClxUnit::B,
            },
            view: VramView::Narrow,
            offset: addr - VRAM_B_NARROW_BASE,
            mirror: matches!(generation, BoardGeneration::Naomi1),
        },
        BROADCAST_HOLLY_BASE..=BROADCAST_HOLLY_END
            if matches!(generation, BoardGeneration::Naomi2) =>
        {
            MemoryTarget::BroadcastControl {
                offset: offset_u16(addr, BROADCAST_HOLLY_BASE),
            }
        }
        BROADCAST_CORE_BASE..=BROADCAST_CORE_END
            if matches!(generation, BoardGeneration::Naomi2) =>
        {
            MemoryTarget::BroadcastCore {
                offset: offset_u16(addr, BROADCAST_CORE_BASE),
            }
        }
        ELAN_REGS_BASE..=ELAN_REGS_END if matches!(generation, BoardGeneration::Naomi2) => {
            MemoryTarget::ElanRegs {
                offset: offset_u16(addr, ELAN_REGS_BASE),
            }
        }
        ELAN_CMD_BASE..=ELAN_CMD_END if matches!(generation, BoardGeneration::Naomi2) => {
            MemoryTarget::ElanCommand {
                offset: addr - ELAN_CMD_BASE,
            }
        }
        ELAN_RAM_BASE..=ELAN_RAM_END if matches!(generation, BoardGeneration::Naomi2) => {
            MemoryTarget::ElanRam {
                offset: addr - ELAN_RAM_BASE,
            }
        }
        TA_B_BASE..=TA_B_END => MemoryTarget::TaInput {
            chip: match generation {
                BoardGeneration::Naomi1 => ClxUnit::A,
                BoardGeneration::Naomi2 => ClxUnit::B,
            },
            offset: addr - TA_B_BASE,
            mirror: matches!(generation, BoardGeneration::Naomi1),
        },
        _ => MemoryTarget::Unmapped,
    }
}

/// Decode a physical SH-4 address for `generation`.
///
/// Explicit NAOMI 2 targets (`0x025F_*`, `0x0600_0000..=0x07FF_FFFF`,
/// `0x085F_*`, `0x0880_0000..=0x0BFF_FFFF`, `0x1200_0000..=0x13FF_FFFF`) are
/// resolved **before** folding any NAOMI 1 `+0x0200_0000` image (`README.md`
/// §§3, 7, quirk 2).
#[must_use]
pub const fn decode_address(generation: BoardGeneration, addr: u32) -> MemoryTarget {
    match addr {
        BOOT_ROM_BASE..=BOOT_ROM_END => MemoryTarget::BootRom { offset: addr },
        SRAM_BASE..=SRAM_END => MemoryTarget::BatterySram {
            offset: addr - SRAM_BASE,
        },
        HOLLY_A_BASE..=HOLLY_A_END => MemoryTarget::HollyControl {
            chip: ClxUnit::A,
            offset: offset_u16(addr, HOLLY_A_BASE),
            mirror: false,
        },
        MAPLE_BASE..=MAPLE_END => MemoryTarget::MapleControl {
            offset: offset_u16(addr, MAPLE_BASE),
        },
        G1_BOARD_BASE..=G1_BOARD_END => MemoryTarget::G1BoardPorts {
            offset: offset_u16(addr, G1_BOARD_BASE),
        },
        HOLLY_DMA_A_BASE..=HOLLY_DMA_A_END => MemoryTarget::HollyDma {
            chip: ClxUnit::A,
            offset: offset_u16(addr, HOLLY_DMA_A_BASE),
            mirror: false,
        },
        CLX_CORE_A_BASE..=CLX_CORE_A_END => MemoryTarget::ClxCore {
            chip: ClxUnit::A,
            offset: offset_u16(addr, CLX_CORE_A_BASE),
            mirror: false,
        },
        AICA_REGS_BASE..=AICA_REGS_END => MemoryTarget::AicaRegs {
            offset: offset_u16(addr, AICA_REGS_BASE),
        },
        RTC_BASE..=RTC_END => MemoryTarget::Rtc {
            offset: offset_u8(addr, RTC_BASE),
        },
        WAVE_RAM_BASE..=WAVE_RAM_END => MemoryTarget::WaveRam {
            offset: addr - WAVE_RAM_BASE,
        },
        G2_EXT_BASE..=G2_EXT_END => MemoryTarget::G2Ext {
            offset: addr - G2_EXT_BASE,
        },
        VRAM_A_WIDE_BASE..=VRAM_A_WIDE_END => MemoryTarget::Vram {
            chip: ClxUnit::A,
            view: VramView::Wide,
            offset: addr - VRAM_A_WIDE_BASE,
            mirror: false,
        },
        VRAM_A_NARROW_BASE..=VRAM_A_NARROW_END => MemoryTarget::Vram {
            chip: ClxUnit::A,
            view: VramView::Narrow,
            offset: addr - VRAM_A_NARROW_BASE,
            mirror: false,
        },
        MAIN_RAM_BASE..=MAIN_RAM_END => MemoryTarget::MainRam {
            offset: addr - MAIN_RAM_BASE,
            mirror: false,
        },
        MAIN_RAM_MIRROR_BASE..=MAIN_RAM_MIRROR_END => MemoryTarget::MainRam {
            offset: addr - MAIN_RAM_MIRROR_BASE,
            mirror: true,
        },
        TA_A_BASE..=TA_A_END => MemoryTarget::TaInput {
            chip: ClxUnit::A,
            offset: addr - TA_A_BASE,
            mirror: false,
        },
        _ => decode_dual_clx_and_elan(generation, addr),
    }
}

/// Serializable POD state of the board memory controller (path `[2, 0, 0, 0]`
/// in `plan.md` §4).
#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod)]
pub struct BoardMemoryState {
    #[id(1)]
    pub config: BoardConfig,
    /// Number of ignored write attempts to read-only `IC27` boot EPROM.
    #[id(2)]
    pub ignored_boot_rom_writes: u32,
    /// On NAOMI 2, whether CLX2 B is enabled for host access (`false` on NAOMI 1).
    #[id(3)]
    pub clx_b_enabled: bool,
}

impl BoardMemoryState {
    #[must_use]
    pub const fn reset_state(config: BoardConfig) -> Self {
        Self {
            config,
            ignored_boot_rom_writes: 0,
            clx_b_enabled: matches!(config.generation, BoardGeneration::Naomi2),
        }
    }

    /// Validate state invariants against the mounted board `generation`.
    ///
    /// # Errors
    /// Returns [`StateError::InvalidScalar`] on generation mismatch, invalid
    /// straps, or `clx_b_enabled` set on NAOMI 1.
    pub const fn validate(&self, generation: BoardGeneration) -> Result<(), StateError> {
        if self.config.generation as u8 != generation as u8 {
            return Err(StateError::InvalidScalar);
        }
        if self.config.validate().is_err() {
            return Err(StateError::InvalidScalar);
        }
        if matches!(generation, BoardGeneration::Naomi1) && self.clx_b_enabled {
            return Err(StateError::InvalidScalar);
        }
        Ok(())
    }
}

/// NAOMI 1 / NAOMI 2 board memory subsystem owning immutable 2 MiB boot EPROM
/// and deterministic `MemBlock` storage for every RAM block.
pub struct BoardMemory {
    state: BoardMemoryState,
    boot_rom: Box<[u8]>,
    main_ram: MemBlock,
    sram: MemBlock,
    vram_a: MemBlock,
    vram_b: Option<MemBlock>,
    wave_ram: MemBlock,
    elan_ram: Option<MemBlock>,
}

impl BoardMemory {
    /// Construct board memory with a verified 2 MiB boot EPROM image and
    /// zero-initialized RAM blocks (`README.md` §§1, 3).
    ///
    /// # Errors
    /// Returns [`MemoryError::InvalidConfig`] if `config` straps are invalid,
    /// or [`MemoryError::WrongLength`] if `boot_rom.len() != BOOT_ROM_BYTES`.
    pub fn new(config: BoardConfig, boot_rom: &[u8]) -> Result<Self, MemoryError> {
        config.validate()?;
        if boot_rom.len() != BOOT_ROM_BYTES {
            return Err(MemoryError::WrongLength);
        }
        let main_ram = MemBlock::new(MAIN_RAM_MEM_ID, MemClass::Volatile, MAIN_RAM_BYTES);
        let mut sram = MemBlock::new(SRAM_MEM_ID, MemClass::Durable, SRAM_BYTES);
        let filled = sram.fill(0, SRAM_BYTES, SRAM_INITIAL);
        debug_assert!(filled, "SRAM fill matches block size");
        let vram_a = MemBlock::new(VRAM_A_MEM_ID, MemClass::Volatile, VRAM_BYTES);
        let wave_ram = MemBlock::new(WAVE_RAM_MEM_ID, MemClass::Volatile, WAVE_RAM_BYTES);
        let (vram_b, elan_ram) = match config.generation {
            BoardGeneration::Naomi1 => (None, None),
            BoardGeneration::Naomi2 => (
                Some(MemBlock::new(VRAM_B_MEM_ID, MemClass::Volatile, VRAM_BYTES)),
                Some(MemBlock::new(
                    ELAN_RAM_MEM_ID,
                    MemClass::Volatile,
                    ELAN_RAM_BYTES,
                )),
            ),
        };
        Ok(Self {
            state: BoardMemoryState::reset_state(config),
            boot_rom: boot_rom.to_vec().into_boxed_slice(),
            main_ram,
            sram,
            vram_a,
            vram_b,
            wave_ram,
            elan_ram,
        })
    }

    /// Construct board memory with an erased (`0xFF`) 2 MiB boot EPROM image.
    ///
    /// # Errors
    /// Returns [`MemoryError::InvalidConfig`] if `config` straps are invalid.
    pub fn erased(config: BoardConfig) -> Result<Self, MemoryError> {
        let rom = vec![BOOT_ROM_ERASED; BOOT_ROM_BYTES];
        Self::new(config, &rom)
    }

    #[must_use]
    pub const fn config(&self) -> &BoardConfig {
        &self.state.config
    }

    #[must_use]
    pub const fn generation(&self) -> BoardGeneration {
        self.state.config.generation
    }

    #[must_use]
    pub const fn state(&self) -> &BoardMemoryState {
        &self.state
    }

    #[must_use]
    pub const fn save_state(&self) -> BoardMemoryState {
        self.state
    }

    /// Validate and restore POD state without mutating live state on error.
    ///
    /// # Errors
    /// Returns [`StateError::InvalidScalar`] if `state` violates board
    /// generation or strap invariants.
    pub const fn load_state(&mut self, state: BoardMemoryState) -> Result<(), StateError> {
        if let Err(err) = state.validate(self.state.config.generation) {
            return Err(err);
        }
        self.state = state;
        Ok(())
    }

    /// Enable or disable CLX2 B visibility on NAOMI 2 (`README.md` §7).
    /// Returns `false` on NAOMI 1 when attempting to enable CLX2 B.
    pub const fn set_clx_b_enabled(&mut self, enabled: bool) -> bool {
        if matches!(self.state.config.generation, BoardGeneration::Naomi1) && enabled {
            return false;
        }
        self.state.clx_b_enabled = enabled;
        true
    }

    /// Load a persisted 32 KiB battery-backed SRAM image.
    ///
    /// # Errors
    /// Returns [`MemoryError::WrongLength`] if `bytes.len() != SRAM_BYTES`.
    pub fn load_sram(&mut self, bytes: &[u8]) -> Result<(), MemoryError> {
        if bytes.len() != SRAM_BYTES || !self.sram.write(0, bytes) {
            return Err(MemoryError::WrongLength);
        }
        Ok(())
    }

    #[must_use]
    pub fn boot_rom_bytes(&self) -> &[u8] {
        &self.boot_rom
    }

    #[must_use]
    pub fn sram_bytes(&self) -> &[u8] {
        self.sram.bytes()
    }

    #[must_use]
    pub const fn main_ram_block(&self) -> &MemBlock {
        &self.main_ram
    }

    #[must_use]
    pub const fn main_ram_block_mut(&mut self) -> &mut MemBlock {
        &mut self.main_ram
    }

    #[must_use]
    pub const fn sram_block(&self) -> &MemBlock {
        &self.sram
    }

    #[must_use]
    pub const fn sram_block_mut(&mut self) -> &mut MemBlock {
        &mut self.sram
    }

    #[must_use]
    pub const fn vram_a_block(&self) -> &MemBlock {
        &self.vram_a
    }

    #[must_use]
    pub const fn vram_b_block(&self) -> Option<&MemBlock> {
        self.vram_b.as_ref()
    }

    #[must_use]
    pub const fn wave_ram_block(&self) -> &MemBlock {
        &self.wave_ram
    }

    #[must_use]
    pub const fn elan_ram_block(&self) -> Option<&MemBlock> {
        self.elan_ram.as_ref()
    }

    /// Visit all mutable `MemBlock`s in strict canonical `MemId` order.
    pub fn visit_blocks<F: FnMut(&MemBlock)>(&self, mut visit: F) {
        visit(&self.main_ram);
        visit(&self.sram);
        visit(&self.vram_a);
        if let Some(ref vram_b) = self.vram_b {
            visit(vram_b);
        }
        visit(&self.wave_ram);
        if let Some(ref elan_ram) = self.elan_ram {
            visit(elan_ram);
        }
    }

    /// Mutably visit all `MemBlock`s in strict canonical `MemId` order.
    pub fn visit_blocks_mut<F: FnMut(&mut MemBlock)>(&mut self, mut visit: F) {
        visit(&mut self.main_ram);
        visit(&mut self.sram);
        visit(&mut self.vram_a);
        if let Some(ref mut vram_b) = self.vram_b {
            visit(vram_b);
        }
        visit(&mut self.wave_ram);
        if let Some(ref mut elan_ram) = self.elan_ram {
            visit(elan_ram);
        }
    }

    /// Guest byte read at physical SH-4 address `addr`.
    ///
    /// Returns `None` for unmapped addresses, disabled CLX2 B VRAM, or
    /// peripheral register windows not backed by RAM.
    #[must_use]
    pub fn read_byte(&self, addr: u32) -> Option<u8> {
        self.peek_byte(addr)
    }

    /// Boundary-checked little-endian 16-bit read. Returns `None` if `addr` is
    /// unaligned (`addr & 1 != 0`) or either byte falls outside a single region.
    #[must_use]
    pub fn read_u16_le(&self, addr: u32) -> Option<u16> {
        if addr & 1 != 0 {
            return None;
        }
        let end = addr.checked_add(1)?;
        if !self.same_backing_region(addr, end) {
            return None;
        }
        let lo = self.read_byte(addr)?;
        let hi = self.read_byte(end)?;
        Some(u16::from_le_bytes([lo, hi]))
    }

    /// Boundary-checked little-endian 32-bit read. Returns `None` if `addr` is
    /// unaligned (`addr & 3 != 0`) or any byte falls outside a single region.
    #[must_use]
    pub fn read_u32_le(&self, addr: u32) -> Option<u32> {
        if addr & 3 != 0 {
            return None;
        }
        let end = addr.checked_add(3)?;
        if !self.same_backing_region(addr, end) {
            return None;
        }
        let b0 = self.read_byte(addr)?;
        let b1 = self.read_byte(addr + 1)?;
        let b2 = self.read_byte(addr + 2)?;
        let b3 = self.read_byte(end)?;
        Some(u32::from_le_bytes([b0, b1, b2, b3]))
    }

    /// Guest byte write at physical SH-4 address `addr`.
    ///
    /// - Boot EPROM (`0x0000_0000..=0x001F_FFFF`): read-only; increments
    ///   `ignored_boot_rom_writes` and returns [`WriteOutcome::ReadOnlyIgnored`]
    ///   without altering EPROM contents or triggering flash state.
    /// - Battery SRAM (`0x0020_0000..=0x0020_7FFF`): direct RAM write with no
    ///   flash command unlock sequence.
    /// - Main RAM (`0x0C00_0000..=0x0FFF_FFFF`), CLX2 VRAM (`0x0400_0000..=0x07FF_FFFF`),
    ///   wave RAM (`0x0080_0000..=0x00FF_FFFF`) and NAOMI 2 ELAN RAM
    ///   (`0x0A00_0000..=0x0BFF_FFFF`): direct writes.
    pub fn write_byte(&mut self, addr: u32, value: u8) -> WriteOutcome {
        match decode_address(self.state.config.generation, addr) {
            MemoryTarget::BootRom { .. } => {
                self.state.ignored_boot_rom_writes =
                    self.state.ignored_boot_rom_writes.saturating_add(1);
                WriteOutcome::ReadOnlyIgnored
            }
            MemoryTarget::BatterySram { offset } => {
                let ok = self.sram.set(offset as usize, value);
                debug_assert!(ok, "SRAM offset bounded by SRAM_BYTES");
                WriteOutcome::Written
            }
            MemoryTarget::MainRam { offset, .. } => {
                let ok = self.main_ram.set(offset as usize, value);
                debug_assert!(ok, "Main RAM offset bounded by MAIN_RAM_BYTES");
                WriteOutcome::Written
            }
            MemoryTarget::WaveRam { offset } => {
                let ok = self.wave_ram.set(offset as usize, value);
                debug_assert!(ok, "Wave RAM offset bounded by WAVE_RAM_BYTES");
                WriteOutcome::Written
            }
            MemoryTarget::Vram {
                chip, view, offset, ..
            } => {
                let wide = match view {
                    VramView::Wide => offset,
                    VramView::Narrow => narrow_to_wide_vram_offset(offset),
                };
                match chip {
                    ClxUnit::A => {
                        let ok = self.vram_a.set(wide as usize, value);
                        debug_assert!(ok, "VRAM A offset bounded by VRAM_BYTES");
                        WriteOutcome::Written
                    }
                    ClxUnit::B => {
                        if !self.state.clx_b_enabled {
                            return WriteOutcome::Unmapped;
                        }
                        if let Some(ref mut vram_b) = self.vram_b {
                            let ok = vram_b.set(wide as usize, value);
                            debug_assert!(ok, "VRAM B offset bounded by VRAM_BYTES");
                            WriteOutcome::Written
                        } else {
                            WriteOutcome::Unmapped
                        }
                    }
                }
            }
            MemoryTarget::ElanRam { offset } => {
                if let Some(ref mut elan_ram) = self.elan_ram {
                    let ok = elan_ram.set(offset as usize, value);
                    debug_assert!(ok, "ELAN RAM offset bounded by ELAN_RAM_BYTES");
                    WriteOutcome::Written
                } else {
                    WriteOutcome::Unmapped
                }
            }
            _ => WriteOutcome::Unmapped,
        }
    }

    /// Boundary-checked little-endian 16-bit write.
    pub fn write_u16_le(&mut self, addr: u32, value: u16) -> WriteOutcome {
        if addr & 1 != 0 {
            return WriteOutcome::Unmapped;
        }
        let Some(end) = addr.checked_add(1) else {
            return WriteOutcome::Unmapped;
        };
        if !self.same_backing_region(addr, end) {
            return WriteOutcome::Unmapped;
        }
        let [lo, hi] = value.to_le_bytes();
        let first = self.write_byte(addr, lo);
        if first != WriteOutcome::Written {
            return first;
        }
        self.write_byte(end, hi)
    }

    /// Boundary-checked little-endian 32-bit write.
    pub fn write_u32_le(&mut self, addr: u32, value: u32) -> WriteOutcome {
        if addr & 3 != 0 {
            return WriteOutcome::Unmapped;
        }
        let Some(end) = addr.checked_add(3) else {
            return WriteOutcome::Unmapped;
        };
        if !self.same_backing_region(addr, end) {
            return WriteOutcome::Unmapped;
        }
        let bytes = value.to_le_bytes();
        let first = self.write_byte(addr, bytes[0]);
        if first != WriteOutcome::Written {
            return first;
        }
        for (i, &b) in bytes.iter().enumerate().skip(1) {
            let off = u32::try_from(i).unwrap_or(0);
            let _ = self.write_byte(addr + off, b);
        }
        WriteOutcome::Written
    }

    /// Copy a contiguous slice into a single writable RAM block (such as main
    /// RAM for a G1 DMA commit). Returns `false` without partial writes if any
    /// byte falls outside a single writable region.
    pub fn write_ram_slice(&mut self, addr: u32, src: &[u8]) -> bool {
        if src.is_empty() {
            return true;
        }
        let Ok(len_u32) = u32::try_from(src.len()) else {
            return false;
        };
        let Some(last) = addr.checked_add(len_u32 - 1) else {
            return false;
        };
        if !self.same_backing_region(addr, last) {
            return false;
        }
        match decode_address(self.state.config.generation, addr) {
            MemoryTarget::MainRam { offset, .. } => self.main_ram.write(offset as usize, src),
            MemoryTarget::BatterySram { offset } => self.sram.write(offset as usize, src),
            MemoryTarget::WaveRam { offset } => self.wave_ram.write(offset as usize, src),
            MemoryTarget::Vram {
                chip,
                view: VramView::Wide,
                offset,
                ..
            } => match chip {
                ClxUnit::A => self.vram_a.write(offset as usize, src),
                ClxUnit::B => {
                    self.state.clx_b_enabled
                        && self
                            .vram_b
                            .as_mut()
                            .is_some_and(|b| b.write(offset as usize, src))
                }
            },
            MemoryTarget::ElanRam { offset } => self
                .elan_ram
                .as_mut()
                .is_some_and(|e| e.write(offset as usize, src)),
            _ => false,
        }
    }

    /// Strictly side-effect-free debugger peek at physical address `addr`.
    /// Never mutates counters, memory or device state.
    #[must_use]
    pub fn peek_byte(&self, addr: u32) -> Option<u8> {
        match decode_address(self.state.config.generation, addr) {
            MemoryTarget::BootRom { offset } => self.boot_rom.get(offset as usize).copied(),
            MemoryTarget::BatterySram { offset } => self.sram.get(offset as usize),
            MemoryTarget::MainRam { offset, .. } => self.main_ram.get(offset as usize),
            MemoryTarget::WaveRam { offset } => self.wave_ram.get(offset as usize),
            MemoryTarget::Vram {
                chip, view, offset, ..
            } => {
                let wide = match view {
                    VramView::Wide => offset,
                    VramView::Narrow => narrow_to_wide_vram_offset(offset),
                };
                match chip {
                    ClxUnit::A => self.vram_a.get(wide as usize),
                    ClxUnit::B => {
                        if !self.state.clx_b_enabled {
                            return None;
                        }
                        self.vram_b.as_ref().and_then(|b| b.get(wide as usize))
                    }
                }
            }
            MemoryTarget::ElanRam { offset } => {
                self.elan_ram.as_ref().and_then(|e| e.get(offset as usize))
            }
            _ => None,
        }
    }

    /// Side-effect-free debugger peek of a contiguous range within one region.
    #[must_use]
    pub fn peek_slice(&self, addr: u32, dst: &mut [u8]) -> bool {
        if dst.is_empty() {
            return true;
        }
        let Ok(len_u32) = u32::try_from(dst.len()) else {
            return false;
        };
        let Some(last) = addr.checked_add(len_u32 - 1) else {
            return false;
        };
        if !self.same_backing_region(addr, last) {
            return false;
        }
        for (i, slot) in dst.iter_mut().enumerate() {
            let off = u32::try_from(i).unwrap_or(0);
            let Some(byte) = self.peek_byte(addr + off) else {
                return false;
            };
            *slot = byte;
        }
        true
    }

    const fn same_backing_region(&self, start: u32, end: u32) -> bool {
        let generation = self.state.config.generation;
        match (
            decode_address(generation, start),
            decode_address(generation, end),
        ) {
            (MemoryTarget::BootRom { .. }, MemoryTarget::BootRom { .. })
            | (MemoryTarget::BatterySram { .. }, MemoryTarget::BatterySram { .. })
            | (MemoryTarget::WaveRam { .. }, MemoryTarget::WaveRam { .. })
            | (MemoryTarget::ElanRam { .. }, MemoryTarget::ElanRam { .. }) => true,
            (
                MemoryTarget::MainRam { mirror: m1, .. },
                MemoryTarget::MainRam { mirror: m2, .. },
            ) => m1 == m2,
            (
                MemoryTarget::Vram {
                    chip: c1,
                    view: v1,
                    mirror: m1,
                    ..
                },
                MemoryTarget::Vram {
                    chip: c2,
                    view: v2,
                    mirror: m2,
                    ..
                },
            ) => (c1 as u8) == (c2 as u8) && (v1 as u8) == (v2 as u8) && m1 == m2,
            _ => false,
        }
    }
}

/// Lightweight NAOMI boot-EPROM (`2 MiB` `IC27`, read-only) and battery-backed
/// SRAM (`32 KiB`, direct R/W) storage for boards whose 32 MiB main RAM,
/// 16 MiB CLX2 VRAM and 8 MiB AICA wave RAM are owned by `top-holly-board`
/// (`plan.md` §4: one owner per memory block).
pub struct BootMemory {
    state: BoardMemoryState,
    boot_rom: Box<[u8]>,
    sram: MemBlock,
}

impl BootMemory {
    /// Construct boot EPROM + battery SRAM storage from a verified 2 MiB `IC27`
    /// image (`README.md` §§2–3).
    ///
    /// # Errors
    /// Returns [`MemoryError::InvalidConfig`] if `config` straps are invalid,
    /// or [`MemoryError::WrongLength`] if `boot_rom.len() != BOOT_ROM_BYTES`.
    pub fn new(config: BoardConfig, boot_rom: &[u8]) -> Result<Self, MemoryError> {
        config.validate()?;
        if boot_rom.len() != BOOT_ROM_BYTES {
            return Err(MemoryError::WrongLength);
        }
        let mut sram = MemBlock::new(SRAM_MEM_ID, MemClass::Durable, SRAM_BYTES);
        let filled = sram.fill(0, SRAM_BYTES, SRAM_INITIAL);
        debug_assert!(filled, "SRAM fill matches block size");
        Ok(Self {
            state: BoardMemoryState::reset_state(config),
            boot_rom: boot_rom.to_vec().into_boxed_slice(),
            sram,
        })
    }

    #[must_use]
    pub const fn config(&self) -> &BoardConfig {
        &self.state.config
    }

    #[must_use]
    pub const fn state(&self) -> &BoardMemoryState {
        &self.state
    }

    #[must_use]
    pub const fn save_state(&self) -> BoardMemoryState {
        self.state
    }

    /// Validate and restore POD state without mutating live state on error.
    ///
    /// # Errors
    /// Returns [`StateError::InvalidScalar`] on generation or strap mismatch.
    pub const fn load_state(&mut self, state: BoardMemoryState) -> Result<(), StateError> {
        if let Err(err) = state.validate(self.state.config.generation) {
            return Err(err);
        }
        self.state = state;
        Ok(())
    }

    /// Load a persisted 32 KiB battery-backed SRAM image.
    ///
    /// # Errors
    /// Returns [`MemoryError::WrongLength`] if `bytes.len() != SRAM_BYTES`.
    pub fn load_sram(&mut self, bytes: &[u8]) -> Result<(), MemoryError> {
        if bytes.len() != SRAM_BYTES || !self.sram.write(0, bytes) {
            return Err(MemoryError::WrongLength);
        }
        Ok(())
    }

    #[must_use]
    pub fn boot_rom_bytes(&self) -> &[u8] {
        &self.boot_rom
    }

    #[must_use]
    pub fn sram_bytes(&self) -> &[u8] {
        self.sram.bytes()
    }

    #[must_use]
    pub const fn sram_block(&self) -> &MemBlock {
        &self.sram
    }

    #[must_use]
    pub const fn sram_block_mut(&mut self) -> &mut MemBlock {
        &mut self.sram
    }

    /// Side-effect-free byte read from the 2 MiB boot EPROM window.
    #[must_use]
    pub fn peek_boot_byte(&self, offset: u32) -> Option<u8> {
        self.boot_rom.get(offset as usize).copied()
    }

    /// Guest byte read from the 2 MiB boot EPROM window.
    #[must_use]
    pub fn read_boot_byte(&self, offset: u32) -> Option<u8> {
        self.peek_boot_byte(offset)
    }

    /// Guest write attempt to read-only `IC27` boot EPROM (ignored cleanly).
    pub fn write_boot_byte(&mut self, offset: u32) -> WriteOutcome {
        if (offset as usize) < BOOT_ROM_BYTES {
            self.state.ignored_boot_rom_writes =
                self.state.ignored_boot_rom_writes.saturating_add(1);
            WriteOutcome::ReadOnlyIgnored
        } else {
            WriteOutcome::Unmapped
        }
    }

    /// Side-effect-free byte read from the 32 KiB battery-backed SRAM window.
    #[must_use]
    pub fn peek_sram_byte(&self, offset: u32) -> Option<u8> {
        self.sram.get(offset as usize)
    }

    /// Guest byte read from the 32 KiB battery-backed SRAM window.
    #[must_use]
    pub fn read_sram_byte(&self, offset: u32) -> Option<u8> {
        self.peek_sram_byte(offset)
    }

    /// Guest direct byte write to the 32 KiB battery-backed SRAM window.
    pub fn write_sram_byte(&mut self, offset: u32, value: u8) -> WriteOutcome {
        if self.sram.set(offset as usize, value) {
            WriteOutcome::Written
        } else {
            WriteOutcome::Unmapped
        }
    }
}
