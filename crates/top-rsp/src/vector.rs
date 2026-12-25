// SPDX-License-Identifier: MPL-2.0
//! Vector unit state: registers, accumulator, flags.

use top_state::pod_struct;

/// Elements per vector register.
pub const ELEMENTS: usize = 8;

/// One vector register. Index 0 is the most significant element (quirk 1).
pub type Vector = [u16; ELEMENTS];

/// The element selector of quirk 2: `source` as the second operand sees it.
#[must_use]
pub fn select(source: Vector, selector: u32) -> Vector {
    let selector = (selector & 15) as usize;
    let mut out = source;
    for (index, slot) in out.iter_mut().enumerate() {
        let from = match selector {
            0 | 1 => index,
            2 | 3 => (index & !1) | (selector & 1),
            4..=7 => (index & !3) | (selector & 3),
            _ => selector & 7,
        };
        *slot = source[from];
    }
    out
}

/// The 48-bit accumulator of each element, as three 16-bit slices.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Accumulator {
    pub high: Vector,
    pub middle: Vector,
    pub low: Vector,
}

impl Default for Accumulator {
    fn default() -> Self {
        Self::blank()
    }
}

impl Accumulator {
    /// The value before anything has happened.
    pub(crate) const fn blank() -> Self {
        Self {
            high: [0; 8],
            middle: [0; 8],
            low: [0; 8],
        }
    }
}

impl Accumulator {
    /// The accumulator of one element, sign-extended from 48 bits.
    #[must_use]
    pub fn get(&self, index: usize) -> i64 {
        let raw = (u64::from(self.high[index]) << 32)
            | (u64::from(self.middle[index]) << 16)
            | u64::from(self.low[index]);
        ((raw << 16) as i64) >> 16
    }

    /// Stores the low 48 bits of `value`.
    pub fn set(&mut self, index: usize, value: i64) {
        self.high[index] = (value >> 32) as u16;
        self.middle[index] = (value >> 16) as u16;
        self.low[index] = value as u16;
    }

    /// The upper 32 bits of one element, signed.
    #[must_use]
    pub fn upper(&self, index: usize) -> i32 {
        (self.get(index) >> 16) as i32
    }

    /// Signed clamp of the upper 32 bits to 16 bits (quirk 3).
    #[must_use]
    pub fn clamp_signed(&self, index: usize) -> u16 {
        let upper = self.upper(index);
        if upper < i32::from(i16::MIN) {
            0x8000
        } else if upper > i32::from(i16::MAX) {
            0x7fff
        } else {
            self.middle[index]
        }
    }

    /// Unsigned clamp of the upper 32 bits: negative gives 0, above the
    /// signed 16-bit maximum gives `0xFFFF` (quirk 3).
    #[must_use]
    pub fn clamp_unsigned(&self, index: usize) -> u16 {
        let upper = self.upper(index);
        if upper < 0 {
            0
        } else if upper > i32::from(i16::MAX) {
            0xffff
        } else {
            self.middle[index]
        }
    }

    /// Half the upper 32 bits, clamped to a signed 16-bit value, with the low
    /// four bits cleared: the slice `VMULQ` and `VMACQ` return.
    #[must_use]
    pub fn clamp_quantised(&self, index: usize) -> u16 {
        let half = self.upper(index) >> 1;
        half.clamp(i32::from(i16::MIN), i32::from(i16::MAX)) as u16 & 0xfff0
    }

    /// The low slice, unless the upper 32 bits overflow a signed 16-bit
    /// value: then 0 when negative and `0xFFFF` when positive (quirk 3).
    #[must_use]
    pub fn clamp_low(&self, index: usize) -> u16 {
        let upper = self.upper(index);
        if upper < i32::from(i16::MIN) {
            0
        } else if upper > i32::from(i16::MAX) {
            0xffff
        } else {
            self.low[index]
        }
    }
}

/// Coprocessor 2: vector registers, accumulator, flags and divide latches.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct VectorUnit {
    pub registers: [Vector; 32],
    pub accumulator: Accumulator,
    /// Carry-out flags: carry in the low eight bits, not-equal in the high.
    pub vco: u16,
    /// Compare flags: compare in the low eight bits, clip in the high.
    pub vcc: u16,
    /// Compare-extension flags.
    pub vce: u8,
    /// High half latched by the "high" reciprocal instructions.
    pub divide_in: u16,
    /// High half of the last reciprocal result.
    pub divide_out: u16,
    /// Whether `divide_in` holds a value for the next "low" instruction.
    pub divide_in_loaded: bool,
}

impl Default for VectorUnit {
    fn default() -> Self {
        Self::blank()
    }
}

impl VectorUnit {
    /// The value before anything has happened.
    pub(crate) const fn blank() -> Self {
        Self {
            registers: [[0; 8]; 32],
            accumulator: Accumulator::blank(),
            vco: 0,
            vcc: 0,
            vce: 0,
            divide_in: 0,
            divide_out: 0,
            divide_in_loaded: false,
        }
    }
}

impl VectorUnit {
    /// `CFC2`: a flag register. Bits 1..0 of `index` select `vco`, `vcc` or
    /// `vce`, and 3 reads as 2. The 16-bit registers are sign-extended
    /// (`hardware-verified` \[2], `op_cfc2_ctc2.rs`).
    #[must_use]
    pub const fn read_control(&self, index: u32) -> u32 {
        match index & 3 {
            0 => self.vco as i16 as u32,
            1 => self.vcc as i16 as u32,
            _ => self.vce as u32,
        }
    }

    /// `CTC2`: writes a flag register, selected as in
    /// [`VectorUnit::read_control`].
    pub const fn write_control(&mut self, index: u32, value: u32) {
        match index & 3 {
            0 => self.vco = value as u16,
            1 => self.vcc = value as u16,
            _ => self.vce = value as u8,
        }
    }
}

/// Scalar registers of the core.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Registers {
    /// General registers. Index 0 is kept at zero by [`Registers::set`].
    pub gpr: [u32; 32],
    /// Address of the instruction being executed, 12 bits.
    pub pc: u32,
    /// Address of the instruction after it (a branch target one step later).
    pub next_pc: u32,
}

impl Default for Registers {
    fn default() -> Self {
        Self::blank()
    }
}

impl Registers {
    /// The value before anything has happened.
    pub(crate) const fn blank() -> Self {
        Self {
            gpr: [0; 32],
            pc: 0,
            next_pc: 0,
        }
    }
}

impl Registers {
    /// Reads a general register.
    #[must_use]
    pub const fn get(&self, index: u32) -> u32 {
        self.gpr[(index & 31) as usize]
    }

    /// Writes a general register. Writes to register 0 are discarded.
    pub fn set(&mut self, index: u32, value: u32) {
        let index = (index & 31) as usize;
        if index != 0 {
            self.gpr[index] = value;
        }
    }
}

pod_struct!(Accumulator { 1 => high: Vector, 2 => middle: Vector, 3 => low: Vector });
pod_struct!(VectorUnit {
    1 => registers: [Vector; 32], 2 => accumulator: Accumulator, 3 => vco: u16, 4 => vcc: u16,
    5 => vce: u8, 6 => divide_in: u16, 7 => divide_out: u16, 8 => divide_in_loaded: bool,
});
pod_struct!(Registers { 1 => gpr: [u32; 32], 2 => pc: u32, 3 => next_pc: u32 });
