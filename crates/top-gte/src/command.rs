// SPDX-License-Identifier: MPL-2.0
//! Command word fields and the assigned opcodes, spec §1 and §11.

/// The 22 assigned commands. The discriminant is the opcode in bits 5..0.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(u8)]
pub enum Op {
    /// Perspective transformation of V0.
    Rtps = 0x01,
    /// Normal clipping: the winding of the three screen points.
    Nclip = 0x06,
    /// Outer product of IR with the diagonal of the rotation matrix.
    OuterProduct = 0x0c,
    /// Depth cueing of RGBC.
    Dpcs = 0x10,
    /// Interpolation of IR towards the far colour.
    Intpl = 0x11,
    /// General matrix by vector multiply with a translation.
    Mvmva = 0x12,
    /// Normal colour with depth cue, V0.
    Ncds = 0x13,
    /// Colour with depth cue from IR.
    Cdp = 0x14,
    /// Normal colour with depth cue, V0 to V2.
    Ncdt = 0x16,
    /// Normal colour modulated by RGBC, V0.
    Nccs = 0x1b,
    /// Colour modulated by RGBC from IR.
    Cc = 0x1c,
    /// Normal colour, V0.
    Ncs = 0x1e,
    /// Normal colour, V0 to V2.
    Nct = 0x20,
    /// Square of IR.
    Sqr = 0x28,
    /// Depth cue of RGBC modulated by IR.
    Dcpl = 0x29,
    /// Depth cueing of the three colour FIFO entries.
    Dpct = 0x2a,
    /// Average of three screen Z values.
    Avsz3 = 0x2d,
    /// Average of four screen Z values.
    Avsz4 = 0x2e,
    /// Perspective transformation of V0 to V2.
    Rtpt = 0x30,
    /// General interpolation.
    Gpf = 0x3d,
    /// General interpolation with the accumulators as base.
    Gpl = 0x3e,
    /// Normal colour modulated by RGBC, V0 to V2.
    Ncct = 0x3f,
}

impl Op {
    /// Decodes bits 5..0 of a command word. Unassigned opcodes give `None`.
    #[must_use]
    pub const fn from_opcode(opcode: u8) -> Option<Self> {
        Some(match opcode & 0x3f {
            0x01 => Self::Rtps,
            0x06 => Self::Nclip,
            0x0c => Self::OuterProduct,
            0x10 => Self::Dpcs,
            0x11 => Self::Intpl,
            0x12 => Self::Mvmva,
            0x13 => Self::Ncds,
            0x14 => Self::Cdp,
            0x16 => Self::Ncdt,
            0x1b => Self::Nccs,
            0x1c => Self::Cc,
            0x1e => Self::Ncs,
            0x20 => Self::Nct,
            0x28 => Self::Sqr,
            0x29 => Self::Dcpl,
            0x2a => Self::Dpct,
            0x2d => Self::Avsz3,
            0x2e => Self::Avsz4,
            0x30 => Self::Rtpt,
            0x3d => Self::Gpf,
            0x3e => Self::Gpl,
            0x3f => Self::Ncct,
            _ => return None,
        })
    }

    /// The opcode in bits 5..0.
    #[must_use]
    pub const fn opcode(self) -> u8 {
        self as u8
    }

    /// Documented duration in CPU clocks, spec §11.
    #[must_use]
    pub const fn cycles(self) -> u8 {
        match self {
            Self::Sqr | Self::Avsz3 | Self::Gpf | Self::Gpl => 5,
            Self::OuterProduct | Self::Avsz4 => 6,
            Self::Nclip | Self::Dpcs | Self::Intpl | Self::Mvmva | Self::Dcpl => 8,
            Self::Cc => 11,
            Self::Cdp => 13,
            Self::Ncs => 14,
            Self::Rtps => 15,
            Self::Nccs | Self::Dpct => 17,
            Self::Ncds => 19,
            Self::Rtpt => 23,
            Self::Nct => 30,
            Self::Ncct => 39,
            Self::Ncdt => 44,
        }
    }

    /// The mnemonic used by the documentation.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Rtps => "RTPS",
            Self::Nclip => "NCLIP",
            Self::OuterProduct => "OP",
            Self::Dpcs => "DPCS",
            Self::Intpl => "INTPL",
            Self::Mvmva => "MVMVA",
            Self::Ncds => "NCDS",
            Self::Cdp => "CDP",
            Self::Ncdt => "NCDT",
            Self::Nccs => "NCCS",
            Self::Cc => "CC",
            Self::Ncs => "NCS",
            Self::Nct => "NCT",
            Self::Sqr => "SQR",
            Self::Dcpl => "DCPL",
            Self::Dpct => "DPCT",
            Self::Avsz3 => "AVSZ3",
            Self::Avsz4 => "AVSZ4",
            Self::Rtpt => "RTPT",
            Self::Gpf => "GPF",
            Self::Gpl => "GPL",
            Self::Ncct => "NCCT",
        }
    }
}

/// Matrix selected by bits 18..17, used by MVMVA only.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Matrix {
    Rotation,
    Light,
    Colour,
    /// Selector 3: not a register matrix, see spec §10.
    Reserved,
}

/// Vector selected by bits 16..15, used by MVMVA only.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Vector {
    V0,
    V1,
    V2,
    /// IR1, IR2 and IR3.
    Ir,
}

/// Translation selected by bits 14..13, used by MVMVA only.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Translation {
    Translation,
    Background,
    /// Selector 2: gives a partial result, see spec §10.
    FarColour,
    None,
}

/// A decoded command word.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Command {
    /// The 25-bit immediate as issued.
    pub word: u32,
    /// The assigned command, if bits 5..0 name one.
    pub op: Option<Op>,
    /// Bit 19: shift the accumulators right by 12 before they are stored.
    pub sf: bool,
    /// Bit 10: saturate IR1 to IR3 to `0..=0x7fff` instead of the signed range.
    pub lm: bool,
    pub matrix: Matrix,
    pub vector: Vector,
    pub translation: Translation,
}

impl Command {
    /// Splits a command word into its fields. Bits 24..20 are ignored.
    #[must_use]
    pub const fn decode(word: u32) -> Self {
        Self {
            word,
            op: Op::from_opcode((word & 0x3f) as u8),
            sf: word & (1 << 19) != 0,
            lm: word & (1 << 10) != 0,
            matrix: match (word >> 17) & 3 {
                0 => Matrix::Rotation,
                1 => Matrix::Light,
                2 => Matrix::Colour,
                _ => Matrix::Reserved,
            },
            vector: match (word >> 15) & 3 {
                0 => Vector::V0,
                1 => Vector::V1,
                2 => Vector::V2,
                _ => Vector::Ir,
            },
            translation: match (word >> 13) & 3 {
                0 => Translation::Translation,
                1 => Translation::Background,
                2 => Translation::FarColour,
                _ => Translation::None,
            },
        }
    }

    /// Right shift applied to the accumulators: 12 with `sf`, otherwise 0.
    #[must_use]
    pub const fn shift(self) -> u32 {
        if self.sf { 12 } else { 0 }
    }
}

/// What a command word did.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Executed {
    /// The command that ran. `None` for an unassigned opcode, which leaves
    /// every register as it was (U-4510).
    pub op: Option<Op>,
    /// CPU clocks until the results may be read, spec §11. Zero when
    /// nothing ran.
    pub cycles: u8,
}
