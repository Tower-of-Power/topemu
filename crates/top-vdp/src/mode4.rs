// SPDX-License-Identifier: MPL-2.0
//! Native MD Mode 4 slot vocabulary and the provisional PBC slot phase.

/// Rotate the Genesis trace into source coordinates (ADR-0015, U-0002/U-0503).
/// X=0 is d=16. With the MD H32 DAC origin at H=26, d=0 is H=10.
pub(crate) const fn pbc_dot(h: u16) -> u16 {
    let linear = if h >= 0x1d2 { h - 170 } else { h };
    (linear + 332) % 342
}

/// Trace index of a two-dot slot beginning at this dot. Slot 14 starts at
/// d=295 (falling /HSYNC in the provisional rotation).
pub(crate) const fn pbc_slot(dot: u16) -> Option<u16> {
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

/// A contiguous, identified run in the incomplete sketch in MD vdp.md §Mode 4.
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
