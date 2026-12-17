// SPDX-License-Identifier: MPL-2.0
//! DPC+ registers as the 6507 sees them (`top_arm::drivers`, "DPC+ register map" and "DPC+
//! behaviour and quirks"; this crate's `arm` header for the readings).

use top_6502::AccessKind;

use super::{DpcPlus, Family, Mapper};

/// SRAM offset of the display data and of the frequency table.
const DISPLAY: usize = 0xc00;
const FREQ: usize = 0x1c00;
/// Taps of the generator.
const POLYNOMIAL: u32 = 0x10ad_ab1e;
const SEED: u32 = 0x2b43_5044;

fn next(value: u32) -> u32 {
    value.rotate_right(11)
        ^ if value & (1 << 10) != 0 {
            POLYNOMIAL
        } else {
            0
        }
}

fn prior(value: u32) -> u32 {
    // Bit 31 of the stepped value is the old bit 10, which says whether the taps were mixed in.
    (value ^ if value >> 31 != 0 { POLYNOMIAL } else { 0 }).rotate_left(11)
}

impl DpcPlus {
    /// Whether fetcher `i` is inside its window, from the counter's low byte now.
    fn window(self, i: usize) -> bool {
        let low = self.counter[i].to_le_bytes()[0];
        self.top[i].wrapping_sub(low) > self.top[i].wrapping_sub(self.bottom[i])
    }
}

impl Mapper {
    /// A read in the window. Registers sit at `$1000-$1027`, the bank above.
    pub(super) fn dpcp_read(&mut self, address: u16, access: AccessKind) -> u8 {
        let offset = usize::from(address & 0xfff);
        let byte = self.arm_bank_byte(Family::DpcPlus, offset);
        let dpc = self.latches.arm.dpc;
        // After `LDA #`, an operand below $28 reads that register instead (note 5).
        let fast = dpc.fast && dpc.pending && access == AccessKind::Operand && byte < 0x28;
        if fast {
            self.dpcp_register(usize::from(byte))
        } else if offset < 0x28 {
            self.dpcp_register(offset)
        } else {
            byte
        }
    }

    /// A register read with its side effects.
    fn dpcp_register(&mut self, register: usize) -> u8 {
        let i = register & 7;
        match register >> 3 {
            0 => match i {
                0 | 1 => {
                    let dpc = &mut self.latches.arm.dpc;
                    dpc.rng = if i == 0 {
                        next(dpc.rng)
                    } else {
                        prior(dpc.rng)
                    };
                    dpc.rng.to_le_bytes()[0]
                }
                2..=4 => self.latches.arm.dpc.rng.to_le_bytes()[i - 1],
                5 => self.dpcp_amplitude(),
                _ => 0,
            },
            function @ (1 | 2) => {
                let dpc = self.latches.arm.dpc;
                let counter = dpc.counter[i];
                self.latches.arm.dpc.counter[i] = (counter + 1) & 0xfff;
                let byte = self.arm_byte(DISPLAY + usize::from(counter));
                if function == 2 && !dpc.window(i) {
                    0
                } else {
                    byte
                }
            }
            3 => {
                let dpc = &mut self.latches.arm.dpc;
                let frac = dpc.frac[i];
                dpc.frac[i] = (frac + u32::from(dpc.inc[i])) & 0xf_ffff;
                self.arm_byte(DISPLAY + ((frac >> 8) & 0xfff) as usize)
            }
            4 if i < 4 && self.latches.arm.dpc.window(i) => 0xff,
            _ => 0,
        }
    }

    /// Sum of the three waveform bytes at their counters (note 4).
    fn dpcp_amplitude(&mut self) -> u8 {
        let (now, tps) = self.bus_time;
        self.latches.arm.music.catch_up(now, tps);
        let music = self.latches.arm.music;
        (0..3).fold(0, |sum: u8, i| {
            let index = (usize::from(music.wave[i]) << 5) + (music.counter[i] >> 27) as usize;
            sum.wrapping_add(self.arm_byte(DISPLAY + index))
        })
    }

    /// A write to the register block (`$1028-$107F`).
    pub(super) fn dpcp_write(&mut self, offset: usize, value: u8) {
        let i = offset & 7;
        let (now, tps) = self.bus_time;
        let dpc = &mut self.latches.arm.dpc;
        match offset {
            // The fraction is cleared too: the "stable" driver (U-1486).
            0x28..=0x2f => dpc.frac[i] = (dpc.frac[i] & 0xf_0000) | (u32::from(value) << 8),
            0x30..=0x37 => dpc.frac[i] = (dpc.frac[i] & 0xffff) | (u32::from(value & 15) << 16),
            0x38..=0x3f => {
                dpc.inc[i] = value;
                dpc.frac[i] &= !0xff;
            }
            0x40..=0x47 => dpc.top[i] = value,
            0x48..=0x4f => dpc.bottom[i] = value,
            0x50..=0x57 => dpc.counter[i] = (dpc.counter[i] & 0xf00) | u16::from(value),
            0x58 => dpc.fast = value == 0,
            0x59 => {
                if dpc.queued < 8 {
                    dpc.params[usize::from(dpc.queued)] = value;
                    dpc.queued += 1;
                }
            }
            0x5a => self.dpcp_call(value),
            0x5d..=0x5f => {
                self.latches.arm.music.catch_up(now, tps);
                self.latches.arm.music.wave[offset - 0x5d] = value & 0x7f;
            }
            0x60..=0x67 => {
                dpc.counter[i] = dpc.counter[i].wrapping_sub(1) & 0xfff;
                let at = DISPLAY + usize::from(dpc.counter[i]);
                self.arm_set(at, value);
            }
            0x68..=0x6f => dpc.counter[i] = (dpc.counter[i] & 0xff) | (u16::from(value & 15) << 8),
            0x70 => dpc.rng = SEED,
            0x71..=0x74 => {
                let shift = (offset - 0x71) * 8;
                dpc.rng = (dpc.rng & !(0xff << shift)) | (u32::from(value) << shift);
            }
            0x75..=0x77 => {
                self.latches.arm.music.catch_up(now, tps);
                let word = self.arm_word(FREQ + 4 * usize::from(value));
                self.latches.arm.music.freq[offset - 0x75] = word;
            }
            0x78..=0x7f => {
                let at = DISPLAY + usize::from(dpc.counter[i]);
                dpc.counter[i] = (dpc.counter[i] + 1) & 0xfff;
                self.arm_set(at, value);
            }
            _ => {}
        }
    }

    /// CALLFUNCTION (note 6). The parameter queue empties after every call.
    fn dpcp_call(&mut self, function: u8) {
        let dpc = self.latches.arm.dpc;
        let [low, high, fetcher, count, ..] = dpc.params;
        let first = usize::from(dpc.counter[usize::from(fetcher & 7)]);
        self.latches.arm.dpc.queued = 0;
        match function {
            1 if dpc.queued >= 4 => {
                let source = usize::from(u16::from_le_bytes([low, high]));
                for k in 0..usize::from(count) {
                    // A copy that leaves the flash or starts in the driver is dropped.
                    let Some(&byte) = self.rom.get(source + k).filter(|_| source >= 0xc00) else {
                        break;
                    };
                    self.arm_set(DISPLAY + ((first + k) & 0xfff), byte);
                }
            }
            2 if dpc.queued >= 4 => {
                for k in 0..usize::from(count) {
                    self.arm_set(DISPLAY + ((first + k) & 0xfff), low);
                }
            }
            254 | 255 => self.arm_call(Family::DpcPlus),
            _ => {}
        }
    }
}
