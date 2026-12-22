// SPDX-License-Identifier: MPL-2.0
//! Motherboard connections for the 6520 (ADR-0039 §3).
//!
//! Address offsets 0–3 select PA, PB, CA and CB. The board crosses A0/A1
//! at the native RS pins. Mapping pins sample DDR/output and have their
//! own pull-ups. Only unused PB inputs participate in decay (U-3303).
//! See the PIA specification and `top-core/src/a8/mod.rs` notes 3–4.

use top_pia::{Config, Float, PortDrive, Samples};
use top_state::file::PowerOn;

use crate::{
    controller::ControllerDevice,
    profile::{BoardProfile, Model, RamLayout},
};

/// A pair of scanlines, 114 slots each at 90 ticks per slot.
const DECAY_UNIT: u32 = 2 * 114 * 90;

/// Native RS select for any mirror in the PIA page.
#[must_use]
pub const fn register(address: u16) -> u8 {
    let a0 = address & 1;
    let a1 = address & 2;
    ((a0 << 1) | (a1 >> 1)) as u8
}

/// Pins that have dedicated pull-ups at the memory mapper.
#[must_use]
pub const fn mapping_mask(profile: BoardProfile) -> u8 {
    if !profile.has_mmu() {
        return 0;
    }
    let stock = if profile.has_game_rom() { 0xc3 } else { 0x83 };
    match profile.ram {
        RamLayout::Linear(_) => stock,
        RamLayout::Stock130Xe => stock | 0x3c,
    }
}

/// Resolve effective MMU inputs independently of PIA data readback.
#[must_use]
pub const fn mapping_levels(profile: BoardProfile, drive: PortDrive) -> u8 {
    !(drive.mask & !drive.value & mapping_mask(profile))
}

/// PIA power-on configuration with board-specific unused PB pins.
#[must_use]
pub const fn config(profile: BoardProfile, path: [u8; 4], power: PowerOn) -> Config {
    let float = if profile.has_mmu() {
        let (min, max) = match profile.model() {
            Model::Atari130Xe => (1939, 3604),
            _ => (1206, 1436),
        };
        Some(Float {
            mask: !mapping_mask(profile),
            min,
            max,
            unit: DECAY_UNIT,
        })
    } else {
        None
    };
    Config { path, power, float }
}

/// Active-low direction contacts at the PIA data inputs, with one nibble
/// per jack. Unused mapping inputs are high even if PB readback decays.
#[must_use]
pub const fn samples(profile: BoardProfile, ports: [ControllerDevice; 4]) -> Samples {
    let [one, two, three, four] = ports;
    Samples {
        pa: one.direction_levels() | (two.direction_levels() << 4),
        pb: if profile.has_mmu() {
            0xff
        } else {
            three.direction_levels() | (four.direction_levels() << 4)
        },
    }
}
