// SPDX-License-Identifier: MPL-2.0
//! Mechanical and transfer timing model for the Sega GD-ROM drive.
//!
//! All durations are deterministic integer nanoseconds derived from Sega's
//! published drive specifications (\[1] §4.1.1, \[2] §§5–8, \[3] table 4-1)
//! and documented choices where hardware measurements remain open (U-5261).
//!
//! ## Read speed model
//!
//! Sega specifies 4× in the single-density (CD) area and 6×–12× CAV at
//! 2,000 rpm in the high-density area (official \[1] §4.1.1 p. 218). On a
//! constant-pitch spiral whose outer-to-inner radius ratio is 2:1, linear
//! velocity grows with the square root of frames elapsed from the start of
//! the high-density area (`45,150`..=`549,300` FAD):
//!
//! `rate(fad) = floor(sqrt(450^2 + (900^2 - 450^2) * offset / 504_150))`
//!
//! giving 450 sectors/s (6×) at FAD `45,150` and 900 sectors/s (12×) at
//! FAD `549,300`. Single-density areas (any CD format, and below `45,150` on
//! a GD-ROM) read at 300 sectors/s (4×). A host speed limit set with
//! `SetMode` (`0x12`, byte 2, codes `1..=7`) caps the effective rate.
//!
//! ## Seek and spin-up model
//!
//! Sega bounds one-third-stroke access to at most 250 ms (official \[1]
//! §4.1.1 p. 218), without publishing a seek curve or spin-up time (U-5261).
//! This model uses (`choice`, U-5261):
//!
//! - Cold disc load ([`Motion::Load`]): 1,000 ms (spin-up and TOC read).
//! - Standby wake (`spin_up = true` on a known disc): 800 ms.
//! - Non-zero seek: 80 ms head settle and rotational latency, plus a
//!   square-root sled travel curve up to 220 ms across full stroke
//!   (`549,150` frames), giving ~207 ms at one-third stroke (within 250 ms).
//! - Density-area crossing on GD-ROM (between `< 45,150` and `>= 45,150`):
//!   +150 ms to cross the security ring and re-lock servo/PLL.
//! - Consecutive sector reads (`from == to` in [`Wait::Sector`]): zero seek
//!   overhead; only the sector period applies. An explicit zero-distance seek
//!   command ([`Motion::Seek`] with `from == to` and `!spin_up`) still takes
//!   [`ZERO_SEEK_SETTLE_NS`] (100 µs) so seek completion stays a distinct
//!   post-command event.
//!
//! ## G1 DMA burst pacing
//!
//! Multi-word and single-word DMA transfer modes selected by ATA
//! `SetFeatures` (`0xEF`, feature `0x83`, \[2] §3.3.1.6) map to 32-byte
//! (16-word) burst durations from 2.1 MB/s (SWDMA mode 0) to 16.6 MB/s
//! (MWDMA mode 2, default).

use crate::drive::{Motion, Wait};
use crate::regs::DiscFormat;
use crate::{FAD_OFFSET, HIGH_DENSITY_START_FAD};

/// Nanoseconds in one second.
pub const NANOS_PER_SECOND: u64 = 1_000_000_000;
/// Reset sequence duration: 1 ms (`choice`, U-5261).
pub const RESET_NS: u64 = 1_000_000;
/// Short electronics handoff delay (ATA command, PIO inter-block, final
/// status): 10 µs (`choice`, U-5261; SPI §5 bounds BSY assertion to 400 ns).
pub const PHASE_HANDOFF_NS: u64 = 10_000;
/// Packet decode and command setup latency: 100 µs (`choice`, U-5261).
pub const PACKET_NS: u64 = 100_000;
/// Settle time for an explicit zero-distance seek while already spinning:
/// 100 µs (`choice`, U-5261).
pub const ZERO_SEEK_SETTLE_NS: u64 = 100_000;

/// Cold spin-up and TOC acquisition after tray close or reset: 1,000 ms
/// (`choice`, U-5261).
pub const SPIN_UP_LOAD_NS: u64 = 1_000_000_000;
/// Spindle spin-up from standby when the disc TOC is already known: 800 ms
/// (`choice`, U-5261).
pub const SPIN_UP_WAKE_NS: u64 = 800_000_000;
/// Base non-zero seek settle time (fine actuator settle, servo/PLL lock and
/// average rotational latency at 2,000 rpm): 80 ms (`choice`, U-5261).
pub const HEAD_SETTLE_NS: u64 = 80_000_000;
/// Full-stroke mechanical sled travel across [`FULL_STROKE_FRAMES`]: 220 ms
/// (`choice`, U-5261; keeps one-third-stroke access under Sega's 250 ms
/// official bound).
pub const MAX_TRAVEL_NS: u64 = 220_000_000;
/// Additional latency when a GD-ROM seek crosses between the single-density
/// and high-density areas: 150 ms (`choice`, U-5261).
pub const DENSITY_SWITCH_NS: u64 = 150_000_000;

/// Maximum exclusive lead-out FAD of a GD-ROM (Sega table 4-1, `0861B4H`,
/// official \[3]).
pub const GD_LEAD_OUT_MAX_FAD: u32 = 549_300;
/// Total program-area frames across a full GD-ROM stroke.
pub const FULL_STROKE_FRAMES: u32 = GD_LEAD_OUT_MAX_FAD - FAD_OFFSET;
/// Total frames across the GD-ROM high-density area.
pub const HIGH_DENSITY_FRAMES: u32 = GD_LEAD_OUT_MAX_FAD - HIGH_DENSITY_START_FAD;

/// Standard 1× CD frame rate in sectors per second (official \[2]).
pub const BASE_SECTORS_PER_SEC: u32 = 75;
/// Single-density area maximum read rate: 4× = 300 sectors/s (official \[1]
/// §4.1.1 p. 218).
pub const LOW_DENSITY_MAX_SPS: u32 = 4 * BASE_SECTORS_PER_SEC;
/// High-density area inner-edge CAV rate at FAD `45,150`: 6× = 450 sectors/s
/// (official \[1] §4.1.1 p. 218).
pub const HIGH_DENSITY_MIN_SPS: u32 = 6 * BASE_SECTORS_PER_SEC;
/// High-density area outer-edge CAV rate at FAD `549,300`: 12× = 900 sectors/s
/// (official \[1] §4.1.1 p. 218).
pub const HIGH_DENSITY_MAX_SPS: u32 = 12 * BASE_SECTORS_PER_SEC;

/// 32-byte G1 DMA burst duration in single-word DMA mode 0 (2.1 MB/s).
pub const DMA_BURST_SWDMA0_NS: u64 = 15_360;
/// 32-byte G1 DMA burst duration in single-word DMA mode 1 or multi-word DMA
/// mode 0 (4.2 MB/s).
pub const DMA_BURST_MWDMA0_NS: u64 = 7_680;
/// 32-byte G1 DMA burst duration in single-word DMA mode 2 (8.3 MB/s).
pub const DMA_BURST_SWDMA2_NS: u64 = 3_840;
/// 32-byte G1 DMA burst duration in multi-word DMA mode 1 (13.3 MB/s).
pub const DMA_BURST_MWDMA1_NS: u64 = 2_400;
/// 32-byte G1 DMA burst duration in multi-word DMA mode 2 (16.6 MB/s,
/// default).
pub const DMA_BURST_MWDMA2_NS: u64 = 1_920;

/// Returns `true` when `fad` lies in the high-density area of a GD-ROM disc.
///
/// Ordinary CD formats (`CdDa`, `CdRom`, `CdRomXa`, `CdI`) have only a
/// single-density area even past FAD `45,150`.
#[must_use]
pub const fn is_high_density(format: DiscFormat, fad: u32) -> bool {
    matches!(format, DiscFormat::GdRom) && fad >= HIGH_DENSITY_START_FAD
}

/// Returns `true` when moving between `from` and `to` crosses the GD-ROM
/// boundary between the single-density and high-density areas.
#[must_use]
pub const fn crosses_density_boundary(format: DiscFormat, from: u32, to: u32) -> bool {
    is_high_density(format, from) != is_high_density(format, to)
}

/// Maps a `SetMode` (`0x12`, byte 2) speed code to its optional sector-rate
/// cap in sectors per second (official \[2] p. 47).
///
/// Code `0` selects maximum speed (`None`); codes `1..=7` select 1×, 2×, 4×,
/// 6×, 8×, 10× and 12× respectively.
#[must_use]
pub const fn speed_cap_sps(speed_code: u8) -> Option<u32> {
    match speed_code {
        1 => Some(BASE_SECTORS_PER_SEC),
        2 => Some(2 * BASE_SECTORS_PER_SEC),
        3 => Some(4 * BASE_SECTORS_PER_SEC),
        4 => Some(6 * BASE_SECTORS_PER_SEC),
        5 => Some(8 * BASE_SECTORS_PER_SEC),
        6 => Some(10 * BASE_SECTORS_PER_SEC),
        7 => Some(12 * BASE_SECTORS_PER_SEC),
        _ => None,
    }
}

/// Natural CAV sector rate (6×..12×, 450..=900 sectors/s) at `fad` in the
/// GD-ROM high-density area.
const fn high_density_sps(fad: u32) -> u32 {
    let offset = fad.saturating_sub(HIGH_DENSITY_START_FAD);
    let clamped = if offset > HIGH_DENSITY_FRAMES {
        HIGH_DENSITY_FRAMES
    } else {
        offset
    };
    let min_sq = (HIGH_DENSITY_MIN_SPS as u64) * (HIGH_DENSITY_MIN_SPS as u64);
    let max_sq = (HIGH_DENSITY_MAX_SPS as u64) * (HIGH_DENSITY_MAX_SPS as u64);
    let span_sq = max_sq - min_sq;
    let target = min_sq + span_sq * (clamped as u64) / (HIGH_DENSITY_FRAMES as u64);
    let mut low = HIGH_DENSITY_MIN_SPS;
    let mut high = HIGH_DENSITY_MAX_SPS;
    while low < high {
        let mid = (low + high).div_ceil(2);
        if (mid as u64) * (mid as u64) <= target {
            low = mid;
        } else {
            high = mid - 1;
        }
    }
    low
}

/// Effective sector delivery rate in sectors per second at `fad` for `format`
/// and `SetMode` `speed_code`.
#[must_use]
pub const fn sectors_per_second(format: DiscFormat, fad: u32, speed_code: u8) -> u32 {
    let natural = if is_high_density(format, fad) {
        high_density_sps(fad)
    } else {
        LOW_DENSITY_MAX_SPS
    };
    match speed_cap_sps(speed_code) {
        Some(cap) if cap < natural => cap,
        _ => natural,
    }
}

/// Period in nanoseconds of one sector at `fad` for `format` and `speed_code`.
#[must_use]
pub const fn sector_period_ns(format: DiscFormat, fad: u32, speed_code: u8) -> u64 {
    NANOS_PER_SECOND / (sectors_per_second(format, fad, speed_code) as u64)
}

/// Mechanical sled travel in nanoseconds for a seek of `distance` frames
/// using a square-root acceleration profile up to [`MAX_TRAVEL_NS`].
const fn travel_ns(distance: u32) -> u64 {
    if distance == 0 {
        return 0;
    }
    let clamped = if distance > FULL_STROKE_FRAMES {
        FULL_STROKE_FRAMES
    } else {
        distance
    };
    // Work in microseconds so `clamped * max_us^2` (<= 2.66e16) stays in u64.
    let max_us = MAX_TRAVEL_NS / 1_000;
    let target = (clamped as u64) * max_us * max_us / (FULL_STROKE_FRAMES as u64);
    let mut low = 0_u64;
    let mut high = max_us;
    while low < high {
        let mid = (low + high).div_ceil(2);
        if mid * mid <= target {
            low = mid;
        } else {
            high = mid - 1;
        }
    }
    low * 1_000
}

/// Seek latency in nanoseconds from `from` to `to` on a disc of `format`.
///
/// Returns `0` when `from == to` (consecutive sector streaming). Otherwise
/// sums head settle, square-root sled travel and any GD-ROM density-area
/// crossing penalty.
#[must_use]
pub const fn seek_latency_ns(format: DiscFormat, from: u32, to: u32) -> u64 {
    if from == to {
        return 0;
    }
    let switch = if crosses_density_boundary(format, from, to) {
        DENSITY_SWITCH_NS
    } else {
        0
    };
    HEAD_SETTLE_NS + travel_ns(from.abs_diff(to)) + switch
}

/// Spin-up latency in nanoseconds: [`SPIN_UP_LOAD_NS`] for a cold disc load
/// (tray close / reset) and [`SPIN_UP_WAKE_NS`] when waking from standby.
#[must_use]
pub const fn spin_up_ns(cold_load: bool) -> u64 {
    if cold_load {
        SPIN_UP_LOAD_NS
    } else {
        SPIN_UP_WAKE_NS
    }
}

/// Duration in nanoseconds for a [`Wait`] reported by [`crate::GdRom::wait`].
#[must_use]
pub const fn wait_duration_ns(wait: Wait, format: DiscFormat, speed_code: u8) -> u64 {
    match wait {
        Wait::Reset => RESET_NS,
        Wait::Command | Wait::Block | Wait::Status => PHASE_HANDOFF_NS,
        Wait::Packet => PACKET_NS,
        Wait::Sector { from, to, spin_up } => {
            let spin = if spin_up { SPIN_UP_WAKE_NS } else { 0 };
            spin + seek_latency_ns(format, from, to) + sector_period_ns(format, to, speed_code)
        }
    }
}

/// Duration in nanoseconds for a [`Motion`] reported by
/// [`crate::GdRom::motion`].
#[must_use]
pub const fn motion_duration_ns(motion: Motion, format: DiscFormat) -> u64 {
    match motion {
        Motion::Load => SPIN_UP_LOAD_NS,
        Motion::Seek { from, to, spin_up } => {
            let spin = if spin_up { SPIN_UP_WAKE_NS } else { 0 };
            let total = spin + seek_latency_ns(format, from, to);
            if total == 0 {
                ZERO_SEEK_SETTLE_NS
            } else {
                total
            }
        }
        Motion::Idle { seconds } => {
            let secs = if seconds == 0 { 1 } else { seconds as u64 };
            secs * NANOS_PER_SECOND
        }
    }
}

/// Duration in nanoseconds for one 32-byte G1 DMA burst under the ATA
/// transfer mode byte set by `SetFeatures` (`0xEF`, feature `0x83`).
#[must_use]
pub const fn dma_burst_ns(dma_mode: u8) -> u64 {
    match dma_mode {
        0x10 => DMA_BURST_SWDMA0_NS,
        0x11 | 0x20 => DMA_BURST_MWDMA0_NS,
        0x12 => DMA_BURST_SWDMA2_NS,
        0x21 => DMA_BURST_MWDMA1_NS,
        _ => DMA_BURST_MWDMA2_NS,
    }
}
