// SPDX-License-Identifier: MPL-2.0
//! CDF, CDFJ and CDFJ+ hotspots, streams and audio (`top_arm::drivers`, "CDF, CDFJ and CDFJ+
//! protocol" and "CDF behaviour and quirks"; this crate's `arm` header for the readings).

use top_6502::AccessKind;

use super::{Family, Mapper};

/// SRAM offset of the 4 KiB data area that stream indexes address.
const DATA: usize = 0x800;
/// Stream numbers: 32 is the communication stream, 33 and 34 the jump streams.
const COMM: usize = 32;
const JUMP: usize = 33;

impl Mapper {
    /// A read in the window: the bank byte, or a stream byte when a fast path is active.
    pub(super) fn cdf_read(&mut self, family: Family, address: u16, access: AccessKind) -> u8 {
        let layout = family.layout();
        let offset = usize::from(address & 0xfff);
        let byte = self.arm_bank_byte(family, offset);
        let cdf = self.latches.arm.cdf;
        if cdf.jump_owed {
            self.latches.arm.cdf.jump_owed = false;
            if access == AccessKind::Operand {
                return self.cdf_jump(family, cdf.jump_stream);
            }
        }
        if !cdf.fast || access != AccessKind::Operand {
            return byte;
        }
        match cdf.prev {
            0xa9 if byte <= layout.amplitude => self.cdf_stream(family, byte),
            0x4c => {
                let plus = matches!(family, Family::CdfJ | Family::CdfJPlus);
                let mask = if plus { 0xfe } else { 0xff };
                let high = self.arm_bank_byte(family, offset + 1);
                if byte & mask != 0 || high != 0 {
                    return byte;
                }
                let stream = if plus { byte & 1 } else { 0 };
                self.latches.arm.cdf.jump_owed = true;
                self.latches.arm.cdf.jump_stream = stream;
                self.cdf_jump(family, stream)
            }
            _ => byte,
        }
    }

    /// The byte a fast `LDA #n` returns, advancing the stream by its increment, or the
    /// audio sample for the amplitude stream.
    fn cdf_stream(&mut self, family: Family, number: u8) -> u8 {
        let layout = family.layout();
        if number == layout.amplitude {
            return self.cdf_audio(family);
        }
        let n = usize::from(number);
        let pointer = self.arm_word(layout.pointers + 4 * n);
        let byte = self.arm_byte(DATA + (pointer >> layout.index_shift) as usize);
        let step = self.arm_word(layout.increments + 4 * n) & 0xffff;
        self.arm_set_word(
            layout.pointers + 4 * n,
            pointer.wrapping_add(step << (layout.index_shift - 8)),
        );
        byte
    }

    /// One byte of a jump stream, moving it on by one whole unit.
    fn cdf_jump(&mut self, family: Family, stream: u8) -> u8 {
        let layout = family.layout();
        let at = layout.pointers + 4 * (JUMP + usize::from(stream));
        let pointer = self.arm_word(at);
        let byte = self.arm_byte(DATA + (pointer >> layout.index_shift) as usize);
        self.arm_set_word(at, pointer.wrapping_add(1 << layout.index_shift));
        byte
    }

    /// The audio sample: three summed waveform bytes, or one packed nibble (note 4).
    fn cdf_audio(&mut self, family: Family) -> u8 {
        let layout = family.layout();
        let (now, tps) = self.bus_time;
        self.latches.arm.music.catch_up(now, tps);
        let music = self.latches.arm.music;
        if self.latches.arm.cdf.sample {
            let address = self
                .arm_word(layout.waves)
                .wrapping_add(music.counter[0] >> layout.sample_shift);
            let byte = self.arm_memory(address).unwrap_or(0);
            return if (music.counter[0] >> (layout.sample_shift - 1)) & 1 == 0 {
                byte >> 4
            } else {
                byte & 15
            };
        }
        (0..3).fold(0, |sum: u8, i| {
            let shift = u32::from(music.wave[i]);
            let index = music.counter[i].checked_shr(shift).unwrap_or(0);
            let address = self.arm_word(layout.waves + 4 * i).wrapping_add(index);
            sum.wrapping_add(self.arm_memory(address).unwrap_or(0))
        })
    }

    /// A write to `$1FF0-$1FF3`.
    pub(super) fn cdf_write(&mut self, family: Family, offset: usize, value: u8) {
        let layout = family.layout();
        let comm = layout.pointers + 4 * COMM;
        match offset {
            // DSWRITE: store at the communication stream, then step it one unit.
            0xff0 => {
                let pointer = self.arm_word(comm);
                self.arm_set(DATA + (pointer >> layout.index_shift) as usize, value);
                self.arm_set_word(comm, pointer.wrapping_add(1 << layout.index_shift));
            }
            // DSPTR: shift the index field up a byte and load the new low byte.
            0xff1 => {
                let pointer = self.arm_word(comm);
                let loaded =
                    ((pointer << 8) & layout.keep) | (u32::from(value) << layout.index_shift);
                self.arm_set_word(comm, loaded);
            }
            0xff2 => {
                let cdf = &mut self.latches.arm.cdf;
                cdf.fast = value.trailing_zeros() >= 4;
                cdf.sample = value >> 4 == 0;
            }
            0xff3 if value >= 0xfe => self.arm_call(family),
            _ => {}
        }
    }
}
