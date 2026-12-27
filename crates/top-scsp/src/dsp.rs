// SPDX-License-Identifier: MPL-2.0
//! Effect microprogram and delay port. See rule 6 in the chip header.
//! A pass is indivisible on the sample clock. The arithmetic and RAM
//! pipelines carry their results from step 127 into the next step 0.

use top_state::{MemBlock, pod_struct};

use crate::{DSP_STEPS, SOUND_RAM_BYTES, ScspState, reg};

/// Values that survive a pass in addition to the CPU-visible memories.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Dsp {
    pub counter: u16,
    pub accumulator: i32,
    pub input: i32,
    pub saved_y: i32,
    pub fraction: i32,
    pub address: i32,
    /// Last completed read, available to IWT.
    pub read_value: i32,
    /// Word address shared by pending transfers.
    pub ram_word: u32,
    /// NOFL on the pending read, if any.
    pub read_linear: Option<bool>,
    /// Already converted at issue, written on the next free step.
    pub write_word: Option<u16>,
}

pod_struct!(Dsp {
    1 => counter: u16,
    2 => accumulator: i32,
    3 => input: i32,
    4 => saved_y: i32,
    5 => fraction: i32,
    6 => address: i32,
    7 => read_value: i32,
    8 => ram_word: u32,
    9 => read_linear: Option<bool>,
    10 => write_word: Option<u16>,
});

/// Sign-extend the low bits of a bus.
fn signed(value: i32, width: u32) -> i32 {
    let shift = 32 - width;
    value << shift >> shift
}

fn low_word(value: i32) -> u16 {
    let [_, _, high, low] = value.to_be_bytes();
    u16::from_be_bytes([high, low])
}

/// Low bits first, followed by the high word two bytes later.
pub(super) fn read_part(value: i32, half: usize, bits: u32) -> u16 {
    if half == 0 {
        low_word(value) & ((1 << bits) - 1)
    } else {
        low_word(value >> bits)
    }
}

pub(super) fn write_part(value: &mut i32, half: usize, bits: u32, word: u16, lanes: u16) {
    let (shift, mask) = if half == 0 {
        (0, lanes & ((1 << bits) - 1))
    } else {
        (bits, lanes)
    };
    let kept = *value & !(i32::from(mask) << shift);
    *value = signed(kept | (i32::from(word & mask) << shift), bits + 16);
}

/// Compress a signed 24-bit sample. Folding negative samples by complement
/// lets the leading-zero count include the eight extension bits and sign.
fn pack(value: i32) -> u16 {
    let magnitude = value ^ (value >> 31);
    let exponent = u16::try_from((magnitude.leading_zeros() - 9).min(12)).unwrap_or_default();
    let sign = low_word(value >> 8) & 0x8000;
    let payload = low_word(value >> 11_u16.saturating_sub(exponent)) & 0x7FF;
    sign | (exponent << 11) | payload
}

fn unpack(word: u16) -> i32 {
    let exponent = (word >> 11) & 15;
    let negative = word & 0x8000 != 0;
    let payload = i32::from(word & 0x7FF);
    if exponent >= 12 {
        return payload - if negative { 2048 } else { 0 };
    }
    let mantissa = payload + if negative { -4096 } else { 2048 };
    mantissa << (11 - exponent)
}

#[test]
fn all_delay_codes_reencode_canonically_including_the_alias_exponents() {
    // R-08, single-source. Codes 13..15 decode like 12 with either sign.
    for word in 0..=u16::MAX {
        let exponent = word >> 11 & 15;
        let canonical = (word & 0x87FF) | (exponent.min(12) << 11);
        assert_eq!(pack(unpack(word)), canonical, "{word:04X}");
    }
}

fn shifted(accumulator: i32, mode: u16) -> i32 {
    let value = match mode {
        1 | 2 => accumulator * 2,
        _ => accumulator,
    };
    if mode < 2 {
        value.clamp(-0x80_0000, 0x7F_FFFF)
    } else {
        signed(value, 24)
    }
}

fn ring_mask(control: u16) -> u16 {
    u16::MAX >> (3 - (control >> 7 & 3))
}

impl Dsp {
    pub const POWER_ON: Self = Self {
        counter: 0,
        accumulator: 0,
        input: 0,
        saved_y: 0,
        fraction: 0,
        address: 0,
        read_value: 0,
        ram_word: 0,
        read_linear: None,
        write_word: None,
    };

    fn valid(&self) -> bool {
        signed(self.accumulator, 26) == self.accumulator
            && signed(self.input, 24) == self.input
            && signed(self.saved_y, 24) == self.saved_y
            && signed(self.fraction, 13) == self.fraction
            && signed(self.address, 12) == self.address
            && signed(self.read_value, 24) == self.read_value
            && self.ram_word <= 0x7_FFFF
            && (self.ram_word == 0 || self.read_linear.is_some() || self.write_word.is_some())
    }

    fn delay_address(&self, ring: u16, base: u16, table: bool, modifiers: u16) -> u32 {
        let mut offset = base.wrapping_add(modifiers & 1);
        if modifiers & 2 != 0 {
            offset = offset.wrapping_add(low_word(self.address));
        }
        if !table {
            offset = offset.wrapping_add(self.counter) & ring_mask(ring);
        }
        (u32::from(ring & 0x7F) * 4096 + u32::from(offset)) & 0x7_FFFF
    }

    /// Complete the previous request. The high half of the SCSP address
    /// space is unpopulated, as for slot fetches. U-4843 covers collisions.
    fn transfer(&mut self, ram: &mut MemBlock) {
        let at = self.ram_word as usize * 2;
        if let Some(linear) = self.read_linear.take() {
            let word = if at < SOUND_RAM_BYTES {
                u16::from_be_bytes([ram.bytes()[at], ram.bytes()[at + 1]])
            } else {
                0
            };
            self.read_value = if linear {
                signed(i32::from(word), 16) << 8
            } else {
                unpack(word)
            };
        } else if let Some(word) = self.write_word.take()
            && at < SOUND_RAM_BYTES
        {
            assert!(ram.set16(at, word));
        }
    }

    fn multiply_add(&self, temp: i32, coefficient: u16, select: u16, control: u16) -> i32 {
        let x = if select & 0x8000 == 0 {
            temp
        } else {
            self.input
        };
        let y = match select >> 13 & 3 {
            0 => self.fraction,
            1 => signed(i32::from(coefficient), 16) >> 3,
            2 => self.saved_y >> 11,
            _ => self.saved_y >> 4 & 0xFFF,
        };
        let mut addend = if control & 1 == 0 {
            temp
        } else {
            self.accumulator
        };
        if control & 4 != 0 {
            addend = -addend;
        }
        if control & 2 != 0 {
            addend = 0;
        }
        // The shifted product fits 25 signed bits, including (-1) * (-1)
        // in fractional units. The sum wraps only after addition.
        let product = i64::from(x) * i64::from(y);
        signed(
            i32::try_from(product >> 12).unwrap_or_default() + addend,
            26,
        )
    }

    fn latch(&mut self, control: u16, mode: u16, output: i32) {
        if control & 8 != 0 {
            self.saved_y = self.input;
        }
        if control & 0x40 != 0 {
            self.fraction = if mode == 3 {
                output & 0xFFF
            } else {
                output >> 11
            };
        }
        if control & 0x80 != 0 {
            self.address = if mode == 3 {
                output >> 12
            } else {
                self.input >> 16
            };
        }
    }
}

impl ScspState {
    pub(super) fn valid_dsp(&self) -> bool {
        self.dsp.valid()
            && self.coef.iter().all(|&word| word.trailing_zeros() >= 3)
            && self
                .temp
                .iter()
                .chain(&self.mems)
                .all(|&v| signed(v, 24) == v)
            && self.mixs.iter().all(|&v| signed(v, 20) == v)
    }

    fn step(&mut self, [offsets, select, control, memory]: [u16; 4], ram: &mut MemBlock) {
        let ring = self.common_at(reg::RING);
        let dsp = &mut self.dsp;
        let counter = usize::from(dsp.counter);
        let temp = self.temp[(counter + usize::from(offsets >> 8)) & 0x7F];
        let coefficient = self.coef[usize::from(memory >> 9 & 0x3F)];
        dsp.input = match usize::from(select >> 6 & 0x3F) {
            index @ 0..=31 => self.mems[index],
            index @ 32..=47 => self.mixs[index - 32] << 4,
            index @ 48..=49 => i32::from(self.exts[index - 48]) << 8,
            _ => dsp.input,
        };

        // Read all sources before writing any destination. The shifter and
        // the B input both see the old accumulator, including its guard bits.
        let mode = control >> 4 & 3;
        let output = shifted(dsp.accumulator, mode);
        dsp.accumulator = dsp.multiply_add(temp, coefficient, select, control);
        if offsets & 0x80 != 0 {
            self.temp[(counter + usize::from(offsets)) & 0x7F] = output;
        }
        if control & 0x1000 != 0 {
            self.efreg[usize::from(control >> 8 & 15)] =
                i16::try_from(output >> 8).unwrap_or_default();
        }
        if select & 0x20 != 0 {
            self.mems[usize::from(select & 31)] = dsp.read_value;
        }

        dsp.transfer(ram);
        let linear = memory & 0x100 != 0;
        if control & 0x2000 != 0 {
            dsp.read_linear = Some(linear);
        }
        if control & 0x4000 != 0 {
            dsp.write_word = Some(if linear {
                low_word(output >> 8)
            } else {
                pack(output)
            });
        }
        if dsp.read_linear.is_some() || dsp.write_word.is_some() {
            let base = self.madrs[usize::from(memory >> 2 & 31)];
            dsp.ram_word = dsp.delay_address(ring, base, control & 0x8000 != 0, memory);
        } else {
            dsp.ram_word = 0;
        }
        dsp.latch(control, mode, output);
    }

    pub(super) fn run_dsp(&mut self, ram: &mut MemBlock) {
        for step in 0..DSP_STEPS {
            self.step(self.mpro[step], ram);
        }
        self.dsp.counter = self
            .dsp
            .counter
            .checked_sub(1)
            .unwrap_or_else(|| ring_mask(self.common_at(reg::RING)));
    }

    pub(super) fn collect_sends(&mut self) {
        self.mixs.fill(0);
        for (registers, slot) in self.slots.iter().zip(&self.playback) {
            let routing = registers.words[10];
            let level = routing & 7;
            if level != 0 {
                let bus = &mut self.mixs[usize::from(routing >> 3 & 15)];
                let send = (i32::from(slot.output) * 16) >> (7 - level);
                *bus = signed(*bus + send, 20);
            }
        }
    }
}
