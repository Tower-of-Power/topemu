// SPDX-License-Identifier: MPL-2.0
//! Motherboard connections for the 6520 (ADR-0039 §3).
//!
//! Address offsets 0–3 select PA, PB, CA and CB. The board crosses A0/A1
//! at the native RS pins. Mapping pins sample DDR/output and have their
//! own pull-ups. Only unused PB inputs participate in decay (U-3303).
//! See the PIA specification and `top-machine-a8/src/lib.rs` notes 3–4.

use top_pia::{Config, Float, PortDrive, Samples};
use top_state::file::PowerOn;

use crate::controller::ControllerDevice;

/// A pair of scanlines, 114 slots each at 90 ticks per slot.
const DECAY_UNIT: u32 = 2 * 114 * 90;

/// Native RS select for any mirror in the PIA page.
#[must_use]
pub const fn register(address: u16) -> u8 {
    let [low, _] = address.to_le_bytes();
    ((low & 1) << 1) | ((low & 2) >> 1)
}

/// PORTB bits with dedicated pull-ups at the XEGS memory mapper.
pub const MAPPING_MASK: u8 = 0xc3;

/// Resolve effective MMU inputs independently of PIA data readback.
#[must_use]
pub const fn mapping_levels(drive: PortDrive) -> u8 {
    !(drive.mask & !drive.value & MAPPING_MASK)
}

/// PIA power-on configuration with XEGS unused PB pins.
#[must_use]
pub const fn config(path: [u8; 4], power: PowerOn) -> Config {
    Config {
        path,
        power,
        float: Some(Float {
            mask: !MAPPING_MASK,
            min: 1206,
            max: 1436,
            unit: DECAY_UNIT,
        }),
    }
}

/// Active-low direction contacts at the PIA, with one nibble per jack.
/// Mapping inputs are high even if PB readback decays.
#[must_use]
pub const fn samples([one, two]: [ControllerDevice; 2]) -> Samples {
    Samples {
        pa: one.direction_levels() | (two.direction_levels() << 4),
        pb: 0xff,
    }
}
