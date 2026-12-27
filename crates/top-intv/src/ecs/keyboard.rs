// SPDX-License-Identifier: MPL-2.0
//! Mattel ECS Computer Keyboard and Music Synthesizer
//!
//! # Used in
//!
//! Intellivision with the Entertainment Computer System. Either keyboard
//! occupies both sockets in place of the extra hand controllers \[1].
//!
//! # Overview
//!
//! A passive switch matrix bridges the two eight-bit ports of the ECS
//! AY-3-8917. It has no clock. Each read samples the held contacts against
//! the current output levels. The synthesizer supplies key positions only.
//!
//! # Register / port map
//!
//! ```text
//! Word   AY register     R/W
//! 00F8   R7              bit 6 drives A, bit 7 drives B (1 = output)
//! 00FE   R14             A, one line per row, low selects
//! 00FF   R15             B, one line per column, low indicates contact
//! ```
//!
//! # Behaviour and quirks
//!
//! 1. **Directions.** Input pins without a low driver read high. With
//!    both ports inputs the result is FF on each. Outputs read the AY
//!    latch, even with both ports driving (AY contract \[2], single-source
//!    for idle levels \[3]). Changing direction exposes the stored latch.
//! 2. **Computer.** Code = 8 × A bit + B bit. Rows 0..5 are populated
//!    except A0/B7. Shift alone occupies A6/B7. Control is A5/B6
//!    (consensus \[4]\[5]). With no diodes either port can drive. A sense
//!    line reads low only when it has a closed switch and all its closed
//!    switches lead to low outputs. A high output on the same line masks
//!    the press, including on a reverse scan (single-source \[3], U-4317).
//! 3. **Music.** Codes 0..48 ascend by semitone from C2 to C6. The first
//!    48 use the same code formula, with all eight columns in each row
//!    (consensus \[4]\[5]). C6 uses A6/B0 per \[4], where \[5] puts it on
//!    B7. Diodes let any selected row pull a column low, isolate other
//!    rows and block reverse scanning (single-source \[3], U-4317).
//!
//! # Known unknowns
//!
//! [U-4317](../../../../docs/unknowns/U-4317-intv-ecs-keyboards.md) covers
//! the highest note, diode isolation and conflicting output levels.
//!
//! # References
//!
//! - \[1] `docs/research/intv/hardware.md:421-429`.
//! - \[2] General Instrument, *AY-3-8910/8912 Programmable Sound Generator
//!   Data Manual*, I/O ports. See `crates/top-ay/src/lib.rs:135-137` and
//!   `crates/top-ay/src/chip.rs:192-205`.
//! - \[3] Joe Zbiciak, [jzIntv](https://github.com/lutris/jzintv/tree/d373ec28),
//!   `pads/pads.c:146-178,230-267,270-307`.
//! - \[4] jzIntv (same revision), `cfg/mapping.c:335-398,419-469`.
//! - \[5] [MAME](https://github.com/mamedev/mame/tree/72764c31),
//!   `src/devices/bus/intv_ctrl/ecs_ctrl.cpp:167-176,276-291,304-313,374-382,409-424`.

use super::Ecs;

/// The single attachment spanning the ECS sockets.
#[derive(Clone, Copy, Debug, Eq, PartialEq, top_state::Pod)]
#[repr(u8)]
pub enum EcsInput {
    Controllers = 0,
    Computer = 1,
    Music = 2,
}

impl EcsInput {
    /// Legal keyboard levels, one byte per A line, low bit first.
    #[must_use]
    pub const fn key_mask(self) -> u64 {
        match self {
            Self::Controllers => 0,
            Self::Computer => 0x0080_ffff_ffff_ff7f,
            Self::Music => 0x0001_ffff_ffff_ffff,
        }
    }
}

impl Ecs {
    /// Input levels on A and B. The AY itself supplies output readback.
    #[must_use]
    pub fn pins(&self, registers: &[u8; 16]) -> [u8; 2] {
        if self.input == EcsInput::Controllers {
            return crate::controller::pins(self.controllers);
        }
        let rows = self.keys.to_le_bytes();
        match registers[7] & 0xc0 {
            0x40 => {
                let mut low = 0;
                let mut high = 0;
                for (line, contacts) in rows.into_iter().enumerate() {
                    if registers[14] & (1 << line) == 0 {
                        low |= contacts;
                    } else if self.input == EcsInput::Computer {
                        high |= contacts;
                    }
                }
                [0xff, !low | high]
            }
            0x80 if self.input == EcsInput::Computer => {
                let mut sense = 0xff;
                for (line, contacts) in rows.into_iter().enumerate() {
                    if contacts != 0 && contacts & registers[15] == 0 {
                        sense &= !(1 << line);
                    }
                }
                [sense, 0xff]
            }
            _ => [0xff; 2],
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scan(input: EcsInput, keys: u64, drive: u8, reverse: bool) -> u8 {
        let unit = Ecs {
            input,
            keys,
            ..Ecs::COLD
        };
        assert!(unit.is_valid());
        let mut regs = [0; 16];
        if reverse {
            regs[7] = 0x80;
            regs[15] = drive;
            unit.pins(&regs)[0]
        } else {
            regs[7] = 0x40;
            regs[14] = drive;
            unit.pins(&regs)[1]
        }
    }

    #[test]
    fn each_music_key_has_one_forward_contact_and_no_reverse_path() {
        for note in 0..49 {
            let key = 1 << note;
            for line in 0..8 {
                let drive = !(1 << line);
                let expected = if line == note / 8 {
                    !(1 << (note % 8))
                } else {
                    0xff
                };
                assert_eq!(scan(EcsInput::Music, key, drive, false), expected);
                assert_eq!(scan(EcsInput::Music, key, drive, true), 0xff);
            }
        }
    }

    #[test]
    fn diodes_keep_shared_columns_low_only_on_the_music_keyboard() {
        // A0/B0, A0/B1 and A1/B0 form three corners of a rectangle.
        let keys = 0x0103;
        let scans = [(0xfe, 0xfd, 0xfc), (0xfd, 0xff, 0xfe), (0xfc, 0xfc, 0xfc)];
        for (drive, computer, music) in scans {
            assert_eq!(scan(EcsInput::Computer, keys, drive, false), computer);
            assert_eq!(scan(EcsInput::Computer, keys, drive, true), computer);
            assert_eq!(scan(EcsInput::Music, keys, drive, false), music);
        }
        assert_eq!(scan(EcsInput::Music, keys, 0xff, false), 0xff);
    }
}
