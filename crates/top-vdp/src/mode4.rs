// SPDX-License-Identifier: MPL-2.0
//! Native MD Mode 4 slot vocabulary and the slot phase of both bus profiles.
//! The Mode 4 hardware sketch below is explicitly incomplete beyond
//! Kabuto's runs. Crate-level behaviour notes, the claim index and
//! references are in `crates/top-vdp/src/lib.rs`.
//!
//! ### Mode 4
//!
//! Mode 4 is the SMS-compatible picture mode. It is selected when register `$01` bit 2 is clear and register `$00` bit 2 is set. The rest of the console stays a Mega Drive: the CPU is a 68000, the port is 16-bit, and the Z80 is still the Z80. The native 68000 interface expects word accesses. For Z80 byte ports with /M3 asserted, see the PBC bus contract (`crates/top-core/src/md/pbc.rs`). DMA-specific registers cannot be written (register number > `$0A` is ignored). Kabuto did not test whether a DMA that was armed before the switch still runs. `unknown`.
//!
//! What Mode 4 changes, at the level this spec requires:
//!
//! - One real plane (plane A), SMS tile format (4 bitplanes, one bit of eight pixels per byte, 32 bytes per tile still).
//! - 16 KiB of the VRAM is addressed. Bits 14 and 15 are forced 0.
//! - Sprite and background limits are the SMS ones during the Mode 4 schedule, not the Mode 5 20/40 caps. Kabuto's reconstructed slot string is incomplete (he marks runs as unknown). `U-0002`.
//! - CRAM in Mode 4 uses a 6-bit SMS packing. Writing a Mode 5 colour while Mode 4 is selected stores it with the bit layout Kabuto gives: Mode 5 `--bbb-ggg-rrr-` against Mode 4 `--------bbg-grr-`.
//! - A debug-register force can show a fake plane B, which is the extra 16 bits the 32-bit DRAM read returned (the word 512 bytes later in the Mode 4 map) decoded as Mode 5 pixels, 8 pixels later than plane A. A fake H40 in Mode 4 keeps the H32 slot timing, displays 320 pixels, and paints bus garbage in the extra 8 cells, with sprites 0–3 composited at the wrong X. Both are Kabuto, `hw-measured`, and neither is needed to boot a Mode 5 game. Implement them only behind the debug register and a Mode 4 switch; the slot string must not be invented past his sketch.
//!
//! His sketch, explicitly incomplete:
//!
//! ```
//! | S4 S5 s4 s4 s5 s5 S6 S7 s6 s6 s7 s7 |  (refresh/external, unknown length)
//! | Y Y Y Y Y Y Y Y |
//! | (A r a a  A Y a a  A Y a a  A Y a a) × 8 |
//! | r r r r |
//! | S0 S1 s0 s0 s1 s1 S2 S3 s2 s2 s3 s3 |  (refresh/external, unknown length)
//! ```
//!
//! `Y` is a sprite-Y fetch (two Y entries per fetch, 32 of them implied). This is a reconstruction from the TMS9918 timing and from border garbage, not a logic-analyser capture. Confidence `single-source`.
//!
//! **Native 68000 session.** R0.M4 and R1.M5 select the picture independently of the motherboard bus mode. Setting R1.M5 again selects Mode 5 with its retained registers. The MD word-port contract and register retention are described in Registers and Kabuto's [hardware notes, Mode 4](https://plutiedev.com/mirror/kabuto-hardware-notes) (`hw-measured` for retention, `single-source` for native mode selection and colour packing). The Genesis Mode 4 VRAM capture (`crates/top-core/src/md/pbc.rs`) supplies relative active-line slot positions (`hw-measured` on the captured configuration). Neither source establishes the native CPU strobe phase at a mid-line switch.
//!
//! HACK-0013 (`docs/hacks/HACK-0013-native-md-mode4-timing.md`) applies the captured fetch order, with slot 14 at d=295, and the 192-line progressive H32 picture to this native selection. It keeps native word transfers, status reads and interrupt delivery. Native output interprets the retained CRAM word in Mode 4 packing and selects the measured four-level DAC. The colour observed immediately after a native switch without a CRAM rewrite, fetch-latch contents at entry and exit, service of outstanding transfers, and the approximation of retained H40 with 256 pixels are `unknown` or incomplete. U-0002 records the measurement needed.
//!

/// Source coordinates of the Mode 4 raster (ADR-0015, U-0002/U-0503).
/// X=0 is d=16. With the MD H32 DAC origin at H=26, d=0 is H=10.
pub(crate) const fn pbc_dot(h: u16) -> u16 {
    let linear = if h >= 0x1d2 { h - 170 } else { h };
    (linear + 332) % 342
}

/// Trace index of a two-dot slot beginning at this dot on the PBC. Slot 14
/// starts at d=293, 65 dots before X=0 (PBC slot schedule in `ports/pbc.rs`).
pub(crate) const fn pbc_slot(dot: u16) -> Option<u16> {
    if dot & 1 == 0 {
        return None;
    }
    Some(((dot + 77) % 342) / 2)
}

/// Dot of slot 29, the first one decoded after V increments. The active or
/// blank schedule of a line changes here, not at the raster row boundary.
pub(crate) const PBC_SCHEDULE_DOT: u16 = 323;

/// Refresh slots of a line without fetches: blanked, or display disabled.
pub(crate) const fn pbc_blank_refresh(slot: u16) -> bool {
    matches!(slot, 32 | 64 | 96 | 128 | 160)
}

/// Trace index under HACK-0013's native rotation, with slot 14 at d=295.
pub(crate) const fn native_slot(dot: u16) -> Option<u16> {
    if dot & 1 == 0 {
        return None;
    }
    Some(((dot + 75) % 342) / 2)
}

/// Relative service opportunities in the measured active-line blocks.
pub(crate) const fn pbc_external(slot: u16) -> bool {
    matches!(
        slot,
        12..=16 | 29..=30 | 40 | 56 | 72 | 88 | 104 | 120 | 136 | 152 | 167..=170
    )
}

/// SAT Y entries occur in pairs, first in a burst then between name fetches.
pub(crate) fn pbc_y_pair(slot: u16) -> Option<u8> {
    match slot {
        31..=38 => Some(((slot - 31) * 2).to_le_bytes()[0]),
        44..=164 => {
            let offset = slot - 44;
            match offset % 16 {
                0 | 4 | 8 => Some((16 + offset / 16 * 6 + offset % 16 / 2).to_le_bytes()[0]),
                _ => None,
            }
        }
        _ => None,
    }
}

/// A contiguous, identified run in the incomplete sketch in MD crates/top-vdp/src/lib.rs §Mode 4.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Mode4Run {
    Sprites4To7,
    UnknownBeforeY,
    SpriteY,
    Plane,
    Refresh,
    Sprites0To3,
    UnknownAfterSprites,
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Mode4Access {
    SpriteAttributes(u8),
    SpritePattern(u8),
    SpriteY,
    Name,
    Pattern,
    Refresh,
}

impl Mode4Run {
    #[must_use]
    pub fn access(self, slot: u16) -> Option<Mode4Access> {
        use Mode4Access::{Name, Pattern, Refresh, SpriteAttributes, SpritePattern, SpriteY};
        match self {
            Self::Sprites4To7 | Self::Sprites0To3 if slot < 12 => {
                let offset =
                    u8::from(self == Self::Sprites4To7) * 4 + 2 * (slot / 6).to_le_bytes()[0];
                Some(match slot % 6 {
                    0 => SpriteAttributes(offset),
                    1 => SpriteAttributes(offset + 1),
                    2 | 3 => SpritePattern(offset),
                    _ => SpritePattern(offset + 1),
                })
            }
            Self::SpriteY if slot < 8 => Some(SpriteY),
            Self::Plane if slot < 128 => Some(match slot % 16 {
                0 | 4 | 8 | 12 => Name,
                1 => Refresh,
                5 | 9 | 13 => SpriteY,
                _ => Pattern,
            }),
            Self::Refresh if slot < 4 => Some(Refresh),
            // SPEC-QUESTION: U-0002, both variable-length runs and their
            // H-counter anchors are missing. No fabricated full-line map.
            _ => None,
        }
    }
}
