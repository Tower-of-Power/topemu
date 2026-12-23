// SPDX-License-Identifier: MPL-2.0
//! Native MD Mode 4 contract, slot vocabulary and the slot phase of both bus
//! profiles. Kabuto's sketch is incomplete; the native schedule after it is not.
//! Crate-level behaviour notes, the claim index and references are in
//! `crates/top-vdp/src/lib.rs`.
//!
//! ### Mode 4
//!
//! Mode 4 is the SMS-compatible picture mode. It is selected when register `$01` bit 2 is clear and register `$00` bit 2 is set. The rest of the console stays a Mega Drive: the CPU is a 68000, the port is 16-bit, and the Z80 is still the Z80. The native 68000 interface expects word accesses. For Z80 byte ports with /M3 asserted, see the PBC bus contract (`crates/top-core/src/md/pbc.rs`). DMA-specific registers cannot be written (register number > `$0A` is ignored). Kabuto did not test whether a DMA that was armed before the switch still runs; the native contract below says it does.
//!
//! What Mode 4 changes, at the level this spec requires:
//!
//! - One real plane (plane A), SMS tile format (4 bitplanes, one bit of eight pixels per byte, 32 bytes per tile still).
//! - 16 KiB of the VRAM is addressed. Bits 14 and 15 are forced 0.
//! - Sprite and background limits are the SMS ones during the Mode 4 schedule, not the Mode 5 20/40 caps. Kabuto's reconstructed slot string is incomplete (he marks runs as unknown). `U-0002`.
//! - CRAM in Mode 4 uses a 6-bit SMS packing. Kabuto gives the view of one entry in both modes: Mode 5 `--bbb-ggg-rrr-` against Mode 4 `--------bbg-grr-`.
//! - A debug-register force can show a fake plane B, which is the extra 16 bits the 32-bit DRAM read returned (the word 512 bytes later in the Mode 4 map) decoded as Mode 5 pixels, 8 pixels later than plane A. A fake H40 in Mode 4 keeps the H32 slot timing, displays 320 pixels, and paints bus garbage in the extra 8 cells, with sprites 0–3 composited at the wrong X. Both are Kabuto, `hw-measured`, and neither is needed to boot a Mode 5 game. Implement them only behind the debug register and a Mode 4 switch; the slot string must not be invented past his sketch.
//!
//! His sketch, explicitly incomplete:
//!
//! ```text
//! | S4 S5 s4 s4 s5 s5 S6 S7 s6 s6 s7 s7 |  (refresh/external, unknown length)
//! | Y Y Y Y Y Y Y Y |
//! | (A r a a  A Y a a  A Y a a  A Y a a) × 8 |
//! | r r r r |
//! | S0 S1 s0 s0 s1 s1 S2 S3 s2 s2 s3 s3 |  (refresh/external, unknown length)
//! ```
//!
//! `Y` is a sprite-Y fetch (two Y entries per fetch, 32 of them implied). This is a reconstruction from the TMS9918 timing and from border garbage, not a logic-analyser capture. Confidence `single-source`.
//!
//! **Native 68000 session.** R0.M4 and R1.M5 select the picture independently of the motherboard bus mode. Setting R1.M5 again selects Mode 5 with its retained registers (Kabuto, `hw-measured`). The contract below replaced HACK-0013. It applies to the native word port only; the Power Base Converter keeps its own profile (`crates/top-vdp/src/ports/pbc.rs`).
//!
//! #### Native slot schedule against the internal H counter
//!
//! The die-derived netlist decodes the Mode 4 fetches directly from internal H. The decode for a slot is three counts before the H at which `slots.rs` says a slot starts. The same three counts turn the Mode 5 decodes into the traced Mode 5 slots, including the inactive refreshes at `0x1F5`, `0x035`, `0x075`, `0x0B5` and `0x0F5`, so slot starts below are on the same axis as the Mode 5 tables. A slot lasts two counts and H skips from `0x127` to `0x1D2`.
//!
//! | slots | slot start H | use on an active line |
//! |---:|---|---|
//! | 0-11 | `0x10B`-`0x121` | sprites 0-3 of the next line |
//! | 12-16 | `0x123`-`0x127`, `0x1D3`, `0x1D5` | external |
//! | 17-28 | `0x1D7`-`0x1ED` | sprites 4-7 of the next line |
//! | 29-30 | `0x1EF`, `0x1F1` | external |
//! | 31-38 | `0x1F3`-`0x1FF`, `0x001` | sprite Y burst |
//! | 39-166 | `0x003`-`0x101` | 32 background cells, four slots each |
//! | 167-170 | `0x103`-`0x109` | external |
//!
//! In the background run the second slot of cells 0, 4, 8, ... 28 (slots 40, 56, ... 152) is external and the second slot of every other cell reads sprite Y. An active line therefore has 19 external slots and no refresh. An inactive line, meaning any line other than 0-191 and 511 or any dot with the display disabled, has five refreshes at slots 32, 64, 96, 128 and 160. Its other 166 slots are external. The order and the relative positions agree with the Genesis VRAM capture (`hw-measured`). The absolute phase is `single-source` (static reading of \[12]). `BlastEm` \[9] has the same order about three slots later and is the outlier.
//!
//! #### Native picture and sync position
//!
//! With M5 set, the display gate and the sync gate both pass through an eight-dot delay. With M5 clear both skip it. The picture therefore starts at internal H `0x012` instead of `0x01A`, and sync, blanking and borders move by the same eight counts. The distance from sync to X=0 does not change, so a display shows the picture in the same place. Only the relation between the picture and the CPU-visible counter and slots moves: slot 14 starts 65 dots before X=0. Consequences for this model: X = H - `0x012`, the raster line changes at H `0x1E1` and the host field cut falls at H `0x102` after row 191. A field that contains a mode switch is eight dots shorter or longer. \[12], `single-source`; the Genesis VRAM capture places slot 14 at the sync edge, which agrees (`hw-measured` for that edge).
//!
//! #### Native counters and interrupts
//!
//! - V increments when H becomes `0x1EA`, not `0x10A` as in Mode 5 H32. HINT counting and the vertical-blank flag follow that increment. A line takes its active or inactive schedule from V five counts later, at slot 29 (`0x1EF`), the same delay Mode 5 has. \[12], `single-source`; \[9] also moves the increment to the end of the line.
//! - The V rows are `0x0DA` then `0x1D5` (NTSC) and `0x0F2` then `0x1BA` (PAL). VINT is set at V = 192 when H goes from 0 to 1, as in Mode 5. \[12], \[10] (`consensus` for the rows).
//! - Changing M5 between `0x10A` and `0x1E9` makes V step twice on that line (Mode 5 to 4) or not at all (Mode 4 to 5). This follows from the two decodes; no capture covers it.
//! - While M5 is clear, a 68000 interrupt acknowledge clears nothing. A status read clears the external, horizontal and vertical pending flags. While M5 is set the acknowledge clears and the status read does not. \[12]; \[9] agrees that the acknowledge only works in Mode 5.
//!
//! #### Native ports while M5 is clear
//!
//! These rules depend on M5 alone, so they also hold with M4 clear.
//!
//! - A command is one word: two code bits and a 14-bit address. There is no second half. Code bits 2-4 and address bits 14-16 are held at zero, and are cleared at once when M5 is cleared. CD5 is untouched, so a DMA that is already running continues and none can be started. Code 0 schedules a read. (\[9], \[12]: `consensus`.)
//! - Every address step is the increment register plus one. (\[9], \[12]: `consensus`.)
//! - A queued entry is always a write. Bit 1 of its code selects CRAM, otherwise VRAM, unless the entry was queued with the VSRAM code before the switch. The destination rules use M5 at the slot that commits the entry, so a queued write or running DMA beat that crosses the switch uses the new mode. (\[12], `single-source`; \[9] agrees on commit-time decoding.)
//! - VRAM is addressed with 14 bits through a different column order. Mode 4 logical address `A` is the byte that Mode 5 calls `(A & 0x3C01) | ((A & 0x1FE) << 1) | ((A >> 8) & 2)`. The mapping covers CPU access, DMA destinations, VRAM copy sources and every Mode 4 fetch, so data loaded in Mode 5 appears permuted after a switch. \[10] and \[12] agree (`consensus`). \[9] exchanges address bits 1 and 9 instead.
//! - CRAM is indexed by address bits 0-4. The word is packed `--BBGGRR` in its low byte, the Master System layout. The colour RAM holds nine bits per entry. In the Mode 5 word view those are bits 1-3, 5-7 and 9-11. A Mode 4 write puts data bits 0-2 in view bits 1-3, data bits 3-5 in view bits 5-7 and data bits 9-11 in view bits 9-11. (\[9], \[12]: `consensus`.)
//! - Mode 4 output takes red from view bits 1-2, green from view bits 3 and 5 and blue from view bits 6-7. That is Kabuto's `bbg-grr-` layout, so an entry written in Mode 5 needs no rewrite to be defined. A CRAM read returns the Mode 5 view with the mask `0xEEE` in both modes. (Kabuto and \[12]: `consensus`.)
//!
//! #### Known limits
//!
//! - Retained H40 is drawn as the 342-count H32 raster with 256 pixels, as \[9] does. The netlist keeps the H40 sync decodes and gives a 411-count line, which matches Kabuto's fake H40 in kind. Its extra eight columns and displaced sprites are not modelled.
//! - Fetch latches are cleared on a mode change. The pixels between the switch and the next fetched cell are a project choice.
//! - Fetches continue to update the picture latches while the display is disabled.
//! - A register write is not modelled as also changing the address and code.
//!
//! No console trace covers a native mode switch. U-0002 keeps the measurement open.
//!
//! Bracketed numbers are the crate-level references in `crates/top-vdp/src/lib.rs`: \[9] `BlastEm`, \[10] Genesis Plus GX, \[12] Nuked-MD. The Nuked-MD claims here come from reading the netlist on 2026-12-22, not from a new simulation.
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

/// Native V step, after the picture instead of at the H32 border.
pub(crate) const NATIVE_V_STEP: u16 = 0x1ea;
/// Slot 29. The line's active or inactive schedule follows V from here.
pub(crate) const NATIVE_SCHEDULE_SWITCH: u16 = 0x1ef;

/// Internal H of X=0. The Mode 5 picture starts eight counts later.
pub(crate) const NATIVE_PICTURE_START: u16 = 0x012;
/// Internal H at which the raster line changes, ahead of the V step.
pub(crate) const NATIVE_LINE_ORIGIN: u16 = 0x1e1;
/// Internal H of the host field cut, on the last picture row.
pub(crate) const NATIVE_FIELD_CUT: u16 = 0x102;

/// Slot starting at this internal H on the native bus. Slot 39 starts at H=3.
pub(crate) const fn native_slot(h: u16) -> Option<u16> {
    let dot = if h >= 0x1d2 { h - 170 } else { h };
    if dot & 1 == 0 {
        return None;
    }
    Some(((dot + 75) % 342) / 2)
}

/// Mode 5 name of the VRAM byte at a native Mode 4 logical address.
pub(crate) const fn native_vram(address: u32) -> u32 {
    (address & 0x3c01) | ((address & 0x1fe) << 1) | ((address >> 8) & 2)
}

/// Mode 5 view of the colour RAM entry that a native Mode 4 write stores.
pub(crate) const fn native_colour(data: u16) -> u16 {
    ((data & 7) << 1) | ((data & 0x38) << 2) | (data & 0xe00)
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

#[cfg(test)]
mod tests {
    use super::*;

    /// First slot and the slot starts of each row of the header table.
    #[test]
    fn native_slots_follow_the_spec_table() {
        let mut starts = [None; 512];
        for (first, runs) in [
            (0u16, &[(0x10b, 0x121)][..]),
            (12, &[(0x123, 0x127), (0x1d3, 0x1d5)][..]),
            (17, &[(0x1d7, 0x1ed)][..]),
            (29, &[(0x1ef, 0x1f1)][..]),
            (31, &[(0x1f3, 0x1ff), (0x001, 0x001)][..]),
            (39, &[(0x003, 0x101)][..]),
            (167, &[(0x103, 0x109)][..]),
        ] {
            let mut slot = first;
            for &(from, to) in runs {
                for h in (from..=to).step_by(2) {
                    starts[h] = Some(slot);
                    slot += 1;
                }
            }
        }
        assert_eq!(starts.iter().flatten().count(), 171);
        for h in (0..=0x127u16).chain(0x1d2..=0x1ff) {
            assert_eq!(native_slot(h), starts[usize::from(h)], "H={h:#x}");
        }
        let count = |test: fn(u16) -> bool| (0..171).filter(|&slot| test(slot)).count();
        assert_eq!((count(pbc_external), count(pbc_blank_refresh)), (19, 5));
    }

    #[test]
    fn native_vram_order_is_a_permutation() {
        let mut seen = [false; 0x4000];
        for address in 0..0x4000 {
            let physical = native_vram(address) as usize;
            assert!(!seen[physical], "{address:#x}");
            seen[physical] = true;
            assert_eq!(native_vram(address | 0xc000) as usize, physical);
        }
        // The word discarded by a fetch is the other half of the 32-bit cell.
        assert_eq!(native_vram(0x0200), 2);
        assert_eq!(native_vram(0x01fe), 0x3fc);
    }
}
