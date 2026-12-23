// SPDX-License-Identifier: MPL-2.0
//! Register file and flag word.

use top_state::Pod;

/// Carry.
pub const CF: u16 = 0x0001;
/// Parity of the low result byte (set when even).
pub const PF: u16 = 0x0004;
/// Auxiliary carry out of bit 3.
pub const AF: u16 = 0x0010;
/// Zero.
pub const ZF: u16 = 0x0040;
/// Sign.
pub const SF: u16 = 0x0080;
/// Single step.
pub const TF: u16 = 0x0100;
/// Interrupt enable.
pub const IF: u16 = 0x0200;
/// Direction: string instructions count down when set.
pub const DF: u16 = 0x0400;
/// Overflow.
pub const OF: u16 = 0x0800;
/// Mode flag of the V20 / V30. It has no function on this core \[3].
pub const MD: u16 = 0x8000;

/// Flag bits that always read as one: 14..12 and 1 \[3]. `single-source (WSdev)`.
pub const FLAGS_ONES: u16 = 0x7002;
/// Flag bits that hold a value. Bits 5 and 3 always read as zero \[3]. Keeping
/// bit 15 writable is `inferred` from the layout drawing of \[3], which names it
/// as a flag beside three fixed ones.
pub const FLAGS_WRITABLE: u16 = MD | OF | DF | IF | TF | SF | ZF | AF | PF | CF;
/// Flag word after reset \[5]. `single-source (WSdev)`.
pub const FLAGS_RESET: u16 = 0xf002;
/// Code segment after reset \[5].
pub const CS_RESET: u16 = 0xffff;

/// Mask of a physical address: 20 bits \[1].
pub const ADDRESS_MASK: u32 = 0x000f_ffff;

/// General register numbers in instruction encoding order.
pub mod gpr {
    pub const AX: usize = 0;
    pub const CX: usize = 1;
    pub const DX: usize = 2;
    pub const BX: usize = 3;
    pub const SP: usize = 4;
    pub const BP: usize = 5;
    pub const SI: usize = 6;
    pub const DI: usize = 7;
}

/// Segment registers in instruction encoding order.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(u8)]
pub enum Seg {
    Es = 0,
    Cs = 1,
    Ss = 2,
    Ds = 3,
}

impl Seg {
    /// Segment register selected by a two-bit encoding field.
    #[must_use]
    pub const fn from_bits(bits: u8) -> Self {
        match bits & 3 {
            0 => Self::Es,
            1 => Self::Cs,
            2 => Self::Ss,
            _ => Self::Ds,
        }
    }
}

/// Architectural registers. Intel names; the NEC manuals call them
/// `AW CW DW BW SP BP IX IY`, `DS1 PS SS DS0`, `PC` and `PSW` \[2].
#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod)]
pub struct Registers {
    /// `AX CX DX BX SP BP SI DI`, indexed by [`gpr`].
    #[id(1)]
    pub gpr: [u16; 8],
    /// `ES CS SS DS`, indexed by [`Seg`].
    #[id(2)]
    pub seg: [u16; 4],
    #[id(3)]
    pub ip: u16,
    #[id(4)]
    pub flags: u16,
}

impl Registers {
    /// State after reset: `CS = 0xFFFF`, everything else zero, flags `0xF002`
    /// \[5]. The general registers are taken as zero: `inferred`, \[5] lists
    /// only the segment registers, `IP` and the flags.
    pub const RESET: Self = Self {
        gpr: [0; 8],
        seg: [0, CS_RESET, 0, 0],
        ip: 0,
        flags: FLAGS_RESET,
    };

    #[must_use]
    pub const fn seg(&self, seg: Seg) -> u16 {
        self.seg[seg as usize]
    }

    pub const fn set_seg(&mut self, seg: Seg, value: u16) {
        self.seg[seg as usize] = value;
    }

    /// Eight-bit register by encoding: `AL CL DL BL AH CH DH BH`.
    #[must_use]
    pub const fn reg8(&self, index: u8) -> u8 {
        let word = self.gpr[(index & 3) as usize];
        if index & 4 == 0 {
            word as u8
        } else {
            (word >> 8) as u8
        }
    }

    pub const fn set_reg8(&mut self, index: u8, value: u8) {
        let slot = (index & 3) as usize;
        let word = self.gpr[slot];
        self.gpr[slot] = if index & 4 == 0 {
            (word & 0xff00) | value as u16
        } else {
            (word & 0x00ff) | ((value as u16) << 8)
        };
    }

    #[must_use]
    pub const fn reg16(&self, index: u8) -> u16 {
        self.gpr[(index & 7) as usize]
    }

    pub const fn set_reg16(&mut self, index: u8, value: u16) {
        self.gpr[(index & 7) as usize] = value;
    }

    #[must_use]
    pub const fn flag(&self, mask: u16) -> bool {
        self.flags & mask != 0
    }

    pub const fn set_flag(&mut self, mask: u16, on: bool) {
        if on {
            self.flags |= mask;
        } else {
            self.flags &= !mask;
        }
    }

    /// Store a flag word as `POPF`, `IRET` and `SAHF` see it.
    pub const fn set_flags(&mut self, value: u16) {
        self.flags = (value & FLAGS_WRITABLE) | FLAGS_ONES;
    }

    /// Physical address of `segment:offset` \[1].
    #[must_use]
    pub const fn physical(segment: u16, offset: u16) -> u32 {
        (((segment as u32) << 4) + offset as u32) & ADDRESS_MASK
    }
}

impl Default for Registers {
    fn default() -> Self {
        Self::RESET
    }
}
