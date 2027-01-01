// SPDX-License-Identifier: MPL-2.0
//! # Immutable board memory geometry and clock profiles
//!
//! ## Overview
//!
//! [`BoardProfile`] captures the immutable silicon population and clock grid
//! of a single-CLX2 SH-4 / Holly board without embedding console- or
//! cabinet-specific peripherals (`docs/research/atomiswave/plan.md` §2.3 R1,
//! `docs/research/naomi/plan.md` §§2, 4).
//!
//! | Profile | Main RAM | VRAM (`VramGeometry`) | Wave RAM (`WaveRamGeometry`) | Boot window | Backup window | Tick grid |
//! |---|---:|---:|---:|---:|---:|---|
//! | [`BoardProfile::DREAMCAST`] | 16 MiB | 8 MiB | 2 MiB | 2 MiB | 128 KiB | `402_192_000_000 Hz` (`DomainId::Dc`) |
//! | [`BoardProfile::ATOMISWAVE`] | 16 MiB | 8 MiB | 2 MiB | 128 KiB | 128 KiB | `529_200_000_000 Hz` (`DomainId::Arcade`) |
//! | [`BoardProfile::NAOMI`] | 32 MiB | 16 MiB | 8 MiB | 2 MiB | 32 KiB | `529_200_000_000 Hz` (`DomainId::Arcade`) |
//!
//! ## Behaviour and quirks
//!
//! 1. **Exact integer tick grids.** Every primary clock period (core, bus,
//!    module, 27 / 13.5 MHz pixel, 33.8688 MHz audio reference, 44.1 kHz
//!    native sample, 48 kHz host sample and 2 Mbit/s Maple bit) divides the
//!    profile's `ticks_per_second` with zero remainder (ADR-0060 §2;
//!    `docs/research/atomiswave/plan.md` §4; `docs/research/naomi/plan.md` §4).
//! 2. **SH-4 mode pins and version.** Default SH-4 strap pins (`0b1010_0101`:
//!    bus master, 64-bit area 0, little-endian, clock mode 5) and `PVR`
//!    (`0x0402_0500`) follow the Dreamcast comparison baseline (U-5203,
//!    U-5287) and may be overridden per board revision via
//!    [`BoardProfile::with_sh4_straps`].
//! 3. **Cross-profile clock comparison.** [`BoardProfile::with_clocks`] lets
//!    verification tests compare two profiles (such as Dreamcast and
//!    Atomiswave 16/8/2) under either shared or board-native clock grids
//!    (`docs/research/atomiswave/plan.md` §2.3 R3).
//!
//! ## Known unknowns
//!
//! - `U-5203`: SH7091 version register (`PVR`) differences.
//! - `U-5280`: Dreamcast 13.5 MHz crystal to SH-4 core clock ratio.
//! - `U-5287`: SH-4 mode pin levels at power-on.
//! - `U-5840`: NAOMI motherboard clock rates and phase relationships.
//! - `U-5900`: Atomiswave `W129AG` clock generator ratios.
//!
//! ## References
//!
//! - \[1] `docs/research/atomiswave/plan.md:54–143,219–245`.
//! - \[2] `docs/research/naomi/plan.md:62–145,253–289`.
//! - \[3] `docs/adr/0060-dreamcast-family.md` §2 (exact integer tick grids).

use top_aica::{WaveRamGeometry, clock::CRYSTAL_HZ};
use top_holly::bus_dma::Reachability;
use top_pvr2_format::VramGeometry;
use top_state::Pod;
use top_time::{ClockRatio, DcTimebase, DomainId};

/// 16 MiB main SDRAM (Dreamcast, Atomiswave).
pub const MAIN_RAM_16_MIB: u32 = 0x0100_0000;
/// 32 MiB main SDRAM (NAOMI, NAOMI 2).
pub const MAIN_RAM_32_MIB: u32 = 0x0200_0000;

/// 128 KiB boot aperture (Atomiswave `IC23` / active `IC48` slice).
pub const BOOT_WINDOW_128_KIB: u32 = 0x0002_0000;
/// 2 MiB boot aperture (Dreamcast boot ROM, NAOMI `IC27` EPROM).
pub const BOOT_WINDOW_2_MIB: u32 = 0x0020_0000;

/// 32 KiB backup aperture (NAOMI battery SRAM `0x0020_0000..=0x0020_7FFF`).
pub const BACKUP_WINDOW_32_KIB: u32 = 0x0000_8000;
/// 128 KiB backup aperture (Dreamcast flash ROM, Atomiswave battery SRAM).
pub const BACKUP_WINDOW_128_KIB: u32 = 0x0002_0000;

/// Nanoseconds per second for integer tick/nanosecond conversions.
const NS_PER_SECOND: u128 = 1_000_000_000;

/// Board variant tag carried in serialized [`crate::board::HollyBoardState`].
#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod)]
#[repr(u8)]
pub enum BoardKind {
    /// Sega Dreamcast (16/8/2 MiB).
    Dreamcast = 0,
    /// Sammy Atomiswave (16/8/2 MiB).
    Atomiswave = 1,
    /// Sega NAOMI (32/16/8 MiB).
    Naomi = 2,
}

/// SH-4 power-on pin straps and processor version register (`PVR`).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Sh4Straps {
    /// Levels of pins `MD7..=MD0` (bus master, area 0 width, endianness, clock
    /// mode).
    pub mode_pins: u32,
    /// Value returned by `PVR` (`0xFF00_0030`).
    pub version: u32,
}

impl Sh4Straps {
    /// Retail Dreamcast / Atomiswave / NAOMI baseline straps (U-5203, U-5287):
    /// bus master, 64-bit multiplexed area 0, little-endian, clock mode 5.
    pub const DEFAULT: Self = Self {
        mode_pins: 0b1010_0101,
        version: 0x0402_0500,
    };
}

/// Exact integer clock grid for a Holly board.
///
/// Every period is expressed in board-local ticks where `ticks_per_second`
/// equals `frequency_hz * period_ticks`.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct BoardClocks {
    /// Time domain tag (`DomainId::Dc` or `DomainId::Arcade`).
    pub domain: DomainId,
    /// Ticks per emulated second.
    pub ticks_per_second: u64,
    /// One SH-4 core clock in ticks.
    pub core_ticks: u64,
    /// One SH-4 external bus clock in ticks (`2 * core_ticks`).
    pub bus_ticks: u64,
    /// One SH-4 on-chip module clock in ticks (`4 * core_ticks`).
    pub module_ticks: u64,
    /// One 27 MHz video dot clock in ticks (VGA). 15 kHz modes use `2 * video_ticks`.
    pub video_ticks: u64,
    /// One 33.8688 MHz AICA master clock in ticks.
    pub audio_master_ticks: u64,
    /// One 44.1 kHz native AICA output sample in ticks (`768 * audio_master_ticks`).
    pub native_sample_ticks: u64,
    /// One 48 kHz canonical host audio sample in ticks.
    pub host_sample_ticks: u64,
    /// One 2 Mbit/s Maple wire bit in ticks.
    pub maple_bit_ticks: u64,
}

impl BoardClocks {
    /// Dreamcast 199.5 MHz clock grid (`DcTimebase`, ADR-0060 §2, U-5280).
    pub const DREAMCAST: Self = Self {
        domain: DomainId::Dc,
        ticks_per_second: DcTimebase::TICKS_PER_SECOND,
        core_ticks: DcTimebase::CORE_CLOCK,
        bus_ticks: DcTimebase::BUS_CLOCK,
        module_ticks: DcTimebase::MODULE_CLOCK,
        video_ticks: DcTimebase::VIDEO_CLOCK,
        audio_master_ticks: DcTimebase::AUDIO_CLOCK,
        native_sample_ticks: DcTimebase::SOUND_SAMPLE,
        host_sample_ticks: DcTimebase::HOST_SAMPLE,
        maple_bit_ticks: DcTimebase::MAPLE_BIT,
    };

    /// 200 MHz Arcade clock grid shared by Atomiswave and NAOMI
    /// (`529_200_000_000 Hz`, `atomiswave/plan.md` §4, `naomi/plan.md` §4).
    pub const ARCADE_200_MHZ: Self = Self {
        domain: DomainId::Arcade,
        ticks_per_second: 529_200_000_000,
        core_ticks: 2_646,
        bus_ticks: 5_292,
        module_ticks: 10_584,
        video_ticks: 19_600,
        audio_master_ticks: 15_625,
        native_sample_ticks: 12_000_000,
        host_sample_ticks: 11_025_000,
        maple_bit_ticks: 264_600,
    };

    /// Atomiswave nominal 200 MHz clock grid (`atomiswave/plan.md` §4).
    pub const ATOMISWAVE: Self = Self::ARCADE_200_MHZ;

    /// NAOMI nominal 200 MHz clock grid (`naomi/plan.md` §4).
    pub const NAOMI: Self = Self::ARCADE_200_MHZ;

    /// Exact rational clock frequency (`ticks_per_second / 1 Hz`).
    #[must_use]
    pub const fn clock_ratio(self) -> ClockRatio {
        ClockRatio::new(self.ticks_per_second, 1)
    }

    /// Pixel clock period in ticks (`video_ticks` for 27 MHz VGA,
    /// `2 * video_ticks` for 13.5 MHz 15 kHz modes).
    #[must_use]
    pub const fn pixel_ticks(self, vclk_undivided: bool) -> u64 {
        if vclk_undivided {
            self.video_ticks
        } else {
            self.video_ticks * 2
        }
    }

    /// Whole cycles of the real-time clock's crystal that have passed at `tick`.
    #[must_use]
    pub const fn crystal_cycles(self, tick: u64) -> u64 {
        let cycles = (tick as u128) * (CRYSTAL_HZ as u128);
        saturate_u64(cycles / (self.ticks_per_second as u128))
    }

    /// Converts a duration in nanoseconds to ticks, rounding up so deadlines
    /// never fire early. Saturates at `u64::MAX` on overflow.
    #[must_use]
    pub const fn ticks_from_ns(self, ns: u64) -> u64 {
        let num = (ns as u128) * (self.ticks_per_second as u128);
        saturate_u64(num.div_ceil(NS_PER_SECOND))
    }

    /// Converts ticks to whole elapsed nanoseconds (floor).
    #[must_use]
    pub const fn ns_from_ticks(self, ticks: u64) -> u64 {
        let ns = ((ticks as u128) * NS_PER_SECOND) / (self.ticks_per_second as u128);
        saturate_u64(ns)
    }
}

/// Saturates a `u128` into `u64` without narrowing casts.
const fn saturate_u64(value: u128) -> u64 {
    if value > u64::MAX as u128 {
        u64::MAX
    } else {
        let b = value.to_le_bytes();
        u64::from_le_bytes([b[0], b[1], b[2], b[3], b[4], b[5], b[6], b[7]])
    }
}

/// Immutable hardware population and clock configuration for [`crate::HollyBoard`].
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct BoardProfile {
    /// Board family variant.
    pub kind: BoardKind,
    /// Populated SH-4 main SDRAM capacity in bytes (16 MiB or 32 MiB, power of two).
    pub main_ram_len: u32,
    /// Populated CLX2 texture/frame-buffer VRAM geometry (8 MiB or 16 MiB).
    pub vram: VramGeometry,
    /// Populated AICA wave RAM geometry (2 MiB or 8 MiB).
    pub wave_ram: WaveRamGeometry,
    /// Holly bus DMA reachability intervals matching this memory population.
    pub reachability: Reachability,
    /// Exact integer clock grid for this board.
    pub clocks: BoardClocks,
    /// Boot ROM / boot flash window size starting at physical `0x0000_0000`.
    pub boot_window_len: u32,
    /// Backup flash / battery SRAM window size starting at physical `0x0020_0000`.
    pub backup_window_len: u32,
    /// SH-4 power-on pin straps and `PVR` register.
    pub sh4_straps: Sh4Straps,
    /// Read-only `SB_G1SYSM` strap value exposed by `G1Timing`.
    pub g1_system_mode: u32,
}

impl BoardProfile {
    /// Sega Dreamcast (16 MiB main RAM, 8 MiB VRAM, 2 MiB wave RAM, 199.5 MHz).
    pub const DREAMCAST: Self = Self {
        kind: BoardKind::Dreamcast,
        main_ram_len: MAIN_RAM_16_MIB,
        vram: VramGeometry::DREAMCAST,
        wave_ram: WaveRamGeometry::DREAMCAST,
        reachability: Reachability::DREAMCAST,
        clocks: BoardClocks::DREAMCAST,
        boot_window_len: BOOT_WINDOW_2_MIB,
        backup_window_len: BACKUP_WINDOW_128_KIB,
        sh4_straps: Sh4Straps::DEFAULT,
        g1_system_mode: 0,
    };

    /// Sammy Atomiswave (16 MiB main RAM, 8 MiB VRAM, 2 MiB wave RAM, 200 MHz).
    pub const ATOMISWAVE: Self = Self {
        kind: BoardKind::Atomiswave,
        main_ram_len: MAIN_RAM_16_MIB,
        vram: VramGeometry::DREAMCAST,
        wave_ram: WaveRamGeometry::DREAMCAST,
        reachability: Reachability::DREAMCAST,
        clocks: BoardClocks::ATOMISWAVE,
        boot_window_len: BOOT_WINDOW_128_KIB,
        backup_window_len: BACKUP_WINDOW_128_KIB,
        sh4_straps: Sh4Straps::DEFAULT,
        g1_system_mode: 0,
    };

    /// Sega NAOMI (32 MiB main RAM, 16 MiB VRAM, 8 MiB wave RAM, 200 MHz).
    pub const NAOMI: Self = Self {
        kind: BoardKind::Naomi,
        main_ram_len: MAIN_RAM_32_MIB,
        vram: VramGeometry::NAOMI,
        wave_ram: WaveRamGeometry::NAOMI,
        reachability: Reachability::NAOMI,
        clocks: BoardClocks::NAOMI,
        boot_window_len: BOOT_WINDOW_2_MIB,
        backup_window_len: BACKUP_WINDOW_32_KIB,
        sh4_straps: Sh4Straps::DEFAULT,
        g1_system_mode: 0,
    };

    /// Main SDRAM byte capacity as `usize`.
    #[must_use]
    pub const fn main_ram_usize(self) -> usize {
        self.main_ram_len as usize
    }

    /// Main SDRAM address wrap mask (`main_ram_len - 1`).
    #[must_use]
    pub const fn main_ram_mask(self) -> u32 {
        self.main_ram_len - 1
    }

    /// Returns a copy of this profile using an explicit [`BoardClocks`] grid.
    #[must_use]
    pub const fn with_clocks(mut self, clocks: BoardClocks) -> Self {
        self.clocks = clocks;
        self
    }

    /// Returns a copy of this profile using explicit [`Sh4Straps`].
    #[must_use]
    pub const fn with_sh4_straps(mut self, sh4_straps: Sh4Straps) -> Self {
        self.sh4_straps = sh4_straps;
        self
    }

    /// Returns a copy of this profile with an explicit `SB_G1SYSM` strap value.
    #[must_use]
    pub const fn with_g1_system_mode(mut self, g1_system_mode: u32) -> Self {
        self.g1_system_mode = g1_system_mode;
        self
    }
}
