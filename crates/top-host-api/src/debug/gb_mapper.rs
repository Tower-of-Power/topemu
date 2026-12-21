// SPDX-License-Identifier: MPL-2.0
//! Game Boy / Game Boy Color cartridge mapper panel snapshot types (`#832`).
//!
//! Populated read-only via `CartInspect` at the current cut. Every optional
//! hardware capability section (`rtc`, `eeprom`, `sensor`, `mbc6`, `rumble_active`)
//! is `Some` only when the mounted cartridge reports that capability.

use alloc::vec::Vec;

use crate::{Time, TraceCpuMask};

/// Trace and CDL CPU mask bit for the Game Boy Sharp SM83 CPU.
pub const GB_SM83_MASK: TraceCpuMask = TraceCpuMask::from_bits(1 << 4);

/// Real-time clock snapshot for cartridges reporting RTC capability.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum GbMapperRtcDebug {
    /// MBC3 / MBC30 32.768 kHz RTC (`$08–$0C`) with separate live and latched registers.
    Mbc3 {
        /// Live registers `[S, M, H, DL, DH]`.
        live: [u8; 5],
        /// Latched read shadow registers `[S, M, H, DL, DH]`.
        latched: [u8; 5],
        /// Sub-second phase in `2^24 Hz` ticks (`0..16_777_216`).
        phase: u32,
    },
    /// `HuC3` minute/day MCU clock with live (`$10..$16`) and latched (`$00..$06`) counters.
    Huc3 {
        live_minutes: u16,
        live_days: u16,
        latched_minutes: u16,
        latched_days: u16,
        mode: u8,
    },
    /// Bandai TAMA5 `TC8521AM` BCD calendar clock.
    Tama5 {
        second: u8,
        minute: u8,
        hour: u8,
        day: u8,
        month: u8,
        year: u8,
        weekday: u8,
        timer_enabled: bool,
        hour_24: bool,
    },
}

impl GbMapperRtcDebug {
    /// 9-bit day counter (`0..=511`) from an MBC3 `[S, M, H, DL, DH]` register set.
    #[must_use]
    pub const fn mbc3_days(regs: [u8; 5]) -> u16 {
        u16::from_le_bytes([regs[3], regs[4] & 1])
    }

    /// Whether the MBC3 `HALT` bit (`DH` bit 6) is set.
    #[must_use]
    pub const fn mbc3_halted(regs: [u8; 5]) -> bool {
        (regs[4] & 0x40) != 0
    }

    /// Whether the sticky MBC3 day-carry bit (`DH` bit 7) is set.
    #[must_use]
    pub const fn mbc3_carry(regs: [u8; 5]) -> bool {
        (regs[4] & 0x80) != 0
    }
}

/// Serial Microwire EEPROM snapshot (MBC7 `93LC56` / `93LC66`).
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct GbMapperEepromDebug {
    /// Capacity in bytes (`256` for `93LC56`, `512` for `93LC66`).
    pub capacity_bytes: usize,
    /// Dual RAM gate (`RAM_EN1 && RAM_EN2`) allowing `$A000–$AFFF` register access.
    pub enabled: bool,
    /// Live `$Ax8x` pin byte when enabled (`CS=bit 7`, `CLK=bit 6`, `DI=bit 1`, `DO=bit 0`).
    pub pins_raw: Option<u8>,
    /// Prefix of raw EEPROM bytes for quick inspection (at most 32 bytes).
    pub preview: Vec<u8>,
}

/// Cartridge sensor / optical transceiver snapshot, present only when supported.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum GbMapperSensorDebug {
    /// MBC7 `ADXL202E` 2-axis accelerometer.
    Accelerometer {
        /// Host-supplied raw tilt `(x, y)` in `1/8192 g` units.
        tilt_x: i16,
        tilt_y: i16,
        /// Latched 16-bit ADC counts when the dual RAM gate is enabled.
        latched_x: Option<u16>,
        latched_y: Option<u16>,
    },
    /// Pocket Camera `MAC-GBD` + `M64282FP` optical sensor.
    Camera {
        regs_mapped: bool,
        capturing: bool,
        capture_m_cycles: u32,
        has_host_frame: bool,
        capture_reg: u8,
        gain_edge: u8,
        exposure: u16,
        edge_inv: u8,
        zero_cal: u8,
    },
    /// `HuC1` / `HuC3` cartridge IR transceiver (and `HuC3` piezo speaker capability).
    Infrared {
        mode: u8,
        ir_out: bool,
        ir_in: bool,
        speaker_capable: bool,
    },
}

/// MBC6 split-bank and Macronix NOR flash state.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct GbMapperMbc6Debug {
    pub rom_banks: [u8; 2],
    pub ram_banks: [u8; 2],
    pub flash_bytes: usize,
    pub sector_zero_protected: bool,
}

/// Hardware capability flags reported by `CartInspect::cartridge_features()`.
#[allow(clippy::struct_excessive_bools)] // Independent cartridge hardware capability flags.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct GbMapperFeaturesDebug {
    pub battery: bool,
    pub sram_bytes: usize,
    pub rtc: bool,
    pub rumble: bool,
    pub eeprom_bytes: usize,
    pub tilt: bool,
    pub camera: bool,
    pub flash_bytes: usize,
    pub infrared: bool,
    pub speaker: bool,
}

/// Read-only Game Boy / Game Boy Color cartridge mapper panel snapshot (`#832`).
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct GbMapperDebug {
    pub cut: Time,
    /// Human-readable mapper family label (e.g. `"MBC1"`, `"MBC3+RTC"`, `"MBC7"`).
    pub mapper_name: &'static str,
    /// Total 16 KiB ROM banks in the mounted cartridge image.
    pub rom_bank_count: u16,
    /// Active 16 KiB ROM banks mapped at `[$0000–$3FFF, $4000–$7FFF]`.
    pub active_rom_banks: [u16; 2],
    /// Total external SRAM bytes (`0` when absent or EEPROM-only).
    pub sram_bytes: usize,
    /// Active external RAM bank when fitted and selected.
    pub active_ram_bank: Option<u8>,
    /// Whether the cartridge RAM / register window `$A000–$BFFF` is enabled.
    pub ram_enabled: bool,
    /// Active VRAM bank (`0` on DMG; `VBK & 1` on CGB) and bank count (`1` or `2`).
    pub vram_bank: u8,
    pub vram_bank_count: u8,
    /// Active WRAM upper bank (`1` on DMG; `SVBK` effective `1..=7` on CGB) and bank count (`2` or `8`).
    pub wram_bank: u8,
    pub wram_bank_count: u8,
    /// Capability flags reported by `CartInspect::cartridge_features()`.
    pub features: GbMapperFeaturesDebug,
    /// Present only when the cartridge reports RTC capability (`features.rtc`).
    pub rtc: Option<GbMapperRtcDebug>,
    /// Present only when the cartridge reports serial EEPROM (`features.eeprom_bytes > 0`).
    pub eeprom: Option<GbMapperEepromDebug>,
    /// Present only when the cartridge reports tilt, camera, or IR capability.
    pub sensor: Option<GbMapperSensorDebug>,
    /// Present only for MBC6 split-bank + NOR flash cartridges.
    pub mbc6: Option<GbMapperMbc6Debug>,
    /// Present only when the cartridge reports rumble capability (`features.rumble`).
    pub rumble_active: Option<bool>,
}
