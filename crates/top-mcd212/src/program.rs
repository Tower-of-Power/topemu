// SPDX-License-Identifier: MPL-2.0
//! Display control program: the instructions the MCD212 reads from DRAM.
//!
//! # Overview
//!
//! Most of the chip's display state is not written by the processor. Each
//! channel reads 32-bit instructions from its own DRAM bank at two moments:
//! the Instruction Control Area (ICA) once per field during vertical retrace,
//! and the Display Control Area (DCA) once per line during horizontal
//! retrace. Official \[1] §5.4.
//!
//! # Instruction map
//!
//! Instructions are aligned longwords. The top nibble selects the operation;
//! codes `0x80`–`0xFF` in the top byte write one internal register with the
//! low 24 bits as parameter.
//!
//! | Top nibble | In the ICA | In the DCA |
//! |---|---|---|
//! | `0` | stop until the next field | stop |
//! | `1` | no operation | no operation |
//! | `2` | reload the DCA pointer | no operation |
//! | `3` | reload the DCA pointer and stop | same |
//! | `4` | continue the ICA at the given address; the display pointer is not changed | reload the video start pointer |
//! | `5` | reload the video start pointer and stop | same |
//! | `6` | set the channel's interrupt flag | same |
//! | `7` | load display parameters | same |
//! | `8`–`F` | write an internal register | same |
//!
//! Display parameters (low byte): bit 4 `CM`, bit 3 `MF1`, bit 2 `MF2`, bit 1
//! `FT1`, bit 0 `FT2`, the same fields the processor can write in `DCR` and
//! `DDR`.
//!
//! # Internal registers
//!
//! | Code | Loaded by channel | Fields of the 24-bit parameter |
//! |---|---|---|
//! | `80`–`BF` | 1 and 2 | colour table entry: red 23–16, green 15–8, blue 7–0; the top 6 bits of each are stored |
//! | `C0` | 1 | 22 `CS`, 19 `NR`, 18 `EV`, 11–8 plane B coding, 3–0 plane A coding |
//! | `C1` | 1 | 23 `MX` (1 = mixing off), 11–8 plane B transparency, 3–0 plane A transparency |
//! | `C2` | 1 | 2–0 plane order: `000` A in front, `001` B in front |
//! | `C3` | 1 and 2 | 1–0 colour table bank; channel 2 can select banks 2 and 3 only |
//! | `C4`, `C6` | 1, 2 | transparent colour for plane A, plane B |
//! | `C7`, `C9` | 1, 2 | mask colour for plane A, plane B |
//! | `CA`, `CB` | 1, 2 | DYUV start value: Y 23–16, U 15–8, V 7–0 |
//! | `CD` | 1 | cursor position: Y 21–12, X 9–0, in double-resolution units |
//! | `CE` | 1 | cursor control: 23 enable, 22 blink type, 21–19 on period, 18–16 off period, 15 `CUW`, 3–0 colour |
//! | `CF` | 1 | cursor pattern: 19–16 row, 15–0 pixels, bit 15 leftmost |
//! | `D0`–`D7` | 1 and 2 | matte: 23–20 operation, 16 flag select, 15–10 weight, 9–0 X in double-resolution units |
//! | `D8` | 1 | backdrop colour, 3–0 |
//! | `D9`, `DA` | 1, 2 | mosaic pixel hold: 23 enable, 7–0 factor (0 reserved) |
//! | `DB`, `DC` | 1, 2 | plane weight, 5–0 |
//!
//! Reserved codes: `C5`, `C8`, `CC`, `DD`–`FF`.
//!
//! # Behaviour and quirks
//!
//! 1. **ICA start.** Channel 1 starts at `0x000400`, channel 2 at `0x200400`.
//!    In an interlaced frame the odd field uses those addresses and the even
//!    field starts four bytes later. Official \[1] §5.4.
//! 2. **ICA length.** The ICA has no fixed length: it runs for as long as the
//!    vertical retrace lasts. The clock cost of one instruction is not stated
//!    beyond an example ([U-4621]).
//! 3. **DCA length.** Each line owns 64 bytes and the DCA pointer advances by
//!    64 per line. At 30 MHz (`CF` = 1) the chip fetches 16 instructions, at
//!    28 MHz (`CF` = 0) it fetches 8; then it stops by itself. Official \[1]
//!    §5.4.
//! 4. **Enables.** `DE` and `IC` enable the ICA. `DE`, `IC` and `DC` enable
//!    the DCA. Official \[1] §9.
//! 5. **ICA jumps.** A nibble-4 target in the ICA must be 8-byte aligned, and
//!    every block that ends in a jump, except the first, needs an even number
//!    of instructions. Official \[1] §5.4. What the chip does otherwise is
//!    [U-4624].
//! 6. **Stop in the DCA.** The datasheet's DCA table repeats "until next
//!    field". This crate reads it as a stop for the line only. Inferred, not
//!    confirmed ([U-4624]).
//! 7. **Pointer width.** Reload operations carry the address in the low 22
//!    bits, matching the 22-bit pointer registers (`A21`–`A0`). Inferred from
//!    the register widths in \[1] §9; bits 23–22 are ignored here.
//! 8. **Simultaneous matte loads.** When both channels load the same matte
//!    register on one line, channel 1 wins. Official \[1] §5.4.4.
//! 9. **Persistence.** Display parameters carry from line to line and are
//!    undefined at the start of each field. Green Book \[2] V.4.5.1.
//! 10. **Plane weight bit 23.** The datasheet draws an enable bit in the
//!     plane weight registers and never explains it; the Green Book has none.
//!     The bit is ignored here. Probable erratum.
//!
//! # Known unknowns
//!
//! - [U-4621]: clocks consumed per instruction.
//! - [U-4624]: reserved codes, a register code loaded by the channel that
//!   does not own it, misaligned ICA jumps, stop inside the DCA.
//!
//! # References
//!
//! - \[1] Motorola, *MCD212 Video Decoder and System Controller*, MCD212/D
//!   rev 0, 1995, §5.4 (control program), §5.4.4 (register table), §9.
//! - \[2] *CD-i Full Functional Specification* (Green Book), chapter V.
//!
//! [U-4621]: ../../../docs/unknowns/U-4621-cdi-mcd212-instruction-cost.md
//! [U-4624]: ../../../docs/unknowns/U-4624-cdi-mcd212-undefined-inputs.md

use crate::regs::Channel;

/// Mask of the address carried by a pointer reload (quirk 7).
pub const POINTER_MASK: u32 = 0x003f_ffff;
/// Mask of the 24-bit parameter of a register write.
pub const PARAMETER_MASK: u32 = 0x00ff_ffff;
/// Bytes of DCA reserved for one display line (quirk 3).
pub const DCA_BYTES_PER_LINE: u32 = 64;
/// Bytes of one instruction.
pub const INSTRUCTION_BYTES: u32 = 4;

/// Which list an instruction was read from. Nibbles 2 and 4 differ.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Area {
    /// Instruction Control Area, once per field.
    Ica,
    /// Display Control Area, once per line.
    Dca,
}

/// Display parameters loaded by a nibble-7 instruction.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct DisplayParameters {
    /// `CM`: false = 8 bits per pixel at CLK/4, true = 4 bits at CLK/2.
    pub cm: bool,
    /// `MF1`, `MF2` as a 2-bit code (factor 2, 4, 8, 16).
    pub mosaic: u8,
    /// `FT1`, `FT2` as a 2-bit code (`0x` bitmap, `10` run-length, `11` mosaic).
    pub file_type: u8,
}

impl DisplayParameters {
    /// Reads the fields from the low byte of the instruction.
    #[must_use]
    pub const fn from_parameter(parameter: u32) -> Self {
        Self {
            cm: parameter & 0x10 != 0,
            mosaic: ((parameter >> 2) & 3) as u8,
            file_type: (parameter & 3) as u8,
        }
    }
}

/// One decoded control instruction.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Instruction {
    /// Nibble 0.
    Stop,
    /// Nibble 1, and nibble 2 inside the DCA.
    Nop,
    /// Nibble 2 in the ICA, nibble 3 in both: new DCA pointer.
    ReloadDcp { address: u32, stop: bool },
    /// Nibble 4 in the ICA: continue the ICA at `address`.
    IcaJump { address: u32 },
    /// Nibble 4 in the DCA, nibble 5 in both: new video start pointer.
    ReloadVsr { address: u32, stop: bool },
    /// Nibble 6: set the channel's interrupt flag.
    Interrupt,
    /// Nibble 7.
    Parameters(DisplayParameters),
    /// Nibbles 8 to F.
    Register(RegisterWrite),
}

impl Instruction {
    /// Decodes one longword read from `area`.
    #[must_use]
    pub const fn decode(word: u32, area: Area) -> Self {
        let address = word & POINTER_MASK;
        match word >> 28 {
            0 => Self::Stop,
            1 => Self::Nop,
            2 => match area {
                Area::Ica => Self::ReloadDcp {
                    address,
                    stop: false,
                },
                Area::Dca => Self::Nop,
            },
            3 => Self::ReloadDcp {
                address,
                stop: true,
            },
            4 => match area {
                Area::Ica => Self::IcaJump { address },
                Area::Dca => Self::ReloadVsr {
                    address,
                    stop: false,
                },
            },
            5 => Self::ReloadVsr {
                address,
                stop: true,
            },
            6 => Self::Interrupt,
            7 => Self::Parameters(DisplayParameters::from_parameter(word)),
            _ => Self::Register(RegisterWrite::decode(word)),
        }
    }

    /// True when the list ends at this instruction.
    #[must_use]
    pub const fn stops(self) -> bool {
        matches!(
            self,
            Self::Stop | Self::ReloadDcp { stop: true, .. } | Self::ReloadVsr { stop: true, .. }
        )
    }
}

/// Plane selector for the registers that exist once per plane.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Plane {
    A,
    B,
}

impl Plane {
    /// Index into per-plane arrays, A first.
    #[must_use]
    pub const fn index(self) -> usize {
        match self {
            Self::A => 0,
            Self::B => 1,
        }
    }

    /// The channel whose control program loads this plane's registers.
    #[must_use]
    pub const fn channel(self) -> Channel {
        match self {
            Self::A => Channel::One,
            Self::B => Channel::Two,
        }
    }
}

/// One matte register (`D0`–`D7`).
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Matte {
    /// Operation code, bits 23–20. See [`MatteOp`].
    pub op: u8,
    /// `RF`: which flag the operation acts on when `NR` = 0.
    pub flag: bool,
    /// New plane weight, 0–63, for the operations that change one.
    pub weight: u8,
    /// Horizontal position in double-resolution pixels, 0–1023.
    pub x: u16,
}

impl Matte {
    /// Reads the fields from a 24-bit parameter.
    #[must_use]
    pub const fn from_parameter(parameter: u32) -> Self {
        Self {
            op: ((parameter >> 20) & 0xf) as u8,
            flag: parameter & 0x01_0000 != 0,
            weight: ((parameter >> 10) & 0x3f) as u8,
            x: (parameter & 0x3ff) as u16,
        }
    }

    /// The decoded operation, or `None` for a code the datasheet leaves out.
    #[must_use]
    pub const fn operation(self) -> Option<MatteOp> {
        MatteOp::from_code(self.op)
    }
}

/// Matte operations. Official \[1] §8. Codes not listed are undefined.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum MatteOp {
    /// `0`: no further matte on this line.
    End,
    /// `4`, `6`: change the weight of plane A or B.
    Weight(Plane),
    /// `8`, `9`: reset or set the flag.
    Flag { set: bool },
    /// `C`–`F`: reset or set the flag and change one plane's weight.
    FlagAndWeight { set: bool, plane: Plane },
}

impl MatteOp {
    /// Decodes bits 23–20 of a matte register.
    #[must_use]
    pub const fn from_code(code: u8) -> Option<Self> {
        match code {
            0x0 => Some(Self::End),
            0x4 => Some(Self::Weight(Plane::A)),
            0x6 => Some(Self::Weight(Plane::B)),
            0x8 => Some(Self::Flag { set: false }),
            0x9 => Some(Self::Flag { set: true }),
            0xc => Some(Self::FlagAndWeight {
                set: false,
                plane: Plane::A,
            }),
            0xd => Some(Self::FlagAndWeight {
                set: true,
                plane: Plane::A,
            }),
            0xe => Some(Self::FlagAndWeight {
                set: false,
                plane: Plane::B,
            }),
            0xf => Some(Self::FlagAndWeight {
                set: true,
                plane: Plane::B,
            }),
            _ => None,
        }
    }
}

/// A write to one internal register, decoded from codes `80`–`FF`.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum RegisterWrite {
    /// `80`–`BF`: entry 0–63 of the selected bank, as stored (6 bits per
    /// component in the upper bits of each byte).
    Clut { entry: u8, rgb: u32 },
    /// `C0`.
    ImageCoding {
        /// `CS`: half of the table used by CLUT7+7.
        clut_select: bool,
        /// `NR`: 1 = mattes 0–3 drive flag 0 and 4–7 drive flag 1.
        split_mattes: bool,
        /// `EV`: external video.
        external_video: bool,
        /// Coding code of plane A and plane B, raw. See `coding::Coding`.
        plane_a: u8,
        plane_b: u8,
    },
    /// `C1`.
    Transparency {
        /// `MX`: true = mixing off.
        mixing_off: bool,
        /// Transparency code of plane A and plane B, raw.
        plane_a: u8,
        plane_b: u8,
    },
    /// `C2`: true = plane B in front.
    PlaneOrder { b_in_front: bool },
    /// `C3`.
    ClutBank { bank: u8 },
    /// `C4`, `C6`.
    TransparentColor { plane: Plane, rgb: u32 },
    /// `C7`, `C9`.
    MaskColor { plane: Plane, rgb: u32 },
    /// `CA`, `CB`.
    DyuvStart { plane: Plane, y: u8, u: u8, v: u8 },
    /// `CD`.
    CursorPosition { x: u16, y: u16 },
    /// `CE`, raw parameter; fields are read by `CursorControl`.
    CursorControl { parameter: u32 },
    /// `CF`.
    CursorPattern { row: u8, pixels: u16 },
    /// `D0`–`D7`.
    Matte { index: u8, matte: Matte },
    /// `D8`.
    Backdrop { color: u8 },
    /// `D9`, `DA`.
    MosaicHold {
        plane: Plane,
        enable: bool,
        factor: u8,
    },
    /// `DB`, `DC`.
    Weight { plane: Plane, weight: u8 },
    /// `C5`, `C8`, `CC`, `DD`–`FF`: no documented effect ([U-4624]).
    ///
    /// [U-4624]: ../../../docs/unknowns/U-4624-cdi-mcd212-undefined-inputs.md
    Reserved { code: u8 },
}

impl RegisterWrite {
    /// Decodes an instruction whose top bit is set.
    #[must_use]
    pub const fn decode(word: u32) -> Self {
        let code = (word >> 24) as u8;
        let p = word & PARAMETER_MASK;
        match code {
            0x80..=0xbf => Self::Clut {
                entry: code & 0x3f,
                rgb: p & CLUT_STORED_MASK,
            },
            0xc0 => Self::ImageCoding {
                clut_select: p & 0x40_0000 != 0,
                split_mattes: p & 0x08_0000 != 0,
                external_video: p & 0x04_0000 != 0,
                plane_a: (p & 0xf) as u8,
                plane_b: ((p >> 8) & 0xf) as u8,
            },
            0xc1 => Self::Transparency {
                mixing_off: p & 0x80_0000 != 0,
                plane_a: (p & 0xf) as u8,
                plane_b: ((p >> 8) & 0xf) as u8,
            },
            0xc2 => Self::PlaneOrder {
                b_in_front: p & 7 == 1,
            },
            0xc3 => Self::ClutBank {
                bank: (p & 3) as u8,
            },
            0xc4 => Self::TransparentColor {
                plane: Plane::A,
                rgb: p & CLUT_STORED_MASK,
            },
            0xc6 => Self::TransparentColor {
                plane: Plane::B,
                rgb: p & CLUT_STORED_MASK,
            },
            0xc7 => Self::MaskColor {
                plane: Plane::A,
                rgb: p & CLUT_STORED_MASK,
            },
            0xc9 => Self::MaskColor {
                plane: Plane::B,
                rgb: p & CLUT_STORED_MASK,
            },
            0xca => Self::dyuv_start(Plane::A, p),
            0xcb => Self::dyuv_start(Plane::B, p),
            0xcd => Self::CursorPosition {
                x: (p & 0x3ff) as u16,
                y: ((p >> 12) & 0x3ff) as u16,
            },
            0xce => Self::CursorControl { parameter: p },
            0xcf => Self::CursorPattern {
                row: ((p >> 16) & 0xf) as u8,
                pixels: (p & 0xffff) as u16,
            },
            0xd0..=0xd7 => Self::Matte {
                index: code & 7,
                matte: Matte::from_parameter(p),
            },
            0xd8 => Self::Backdrop {
                color: (p & 0xf) as u8,
            },
            0xd9 => Self::mosaic_hold(Plane::A, p),
            0xda => Self::mosaic_hold(Plane::B, p),
            0xdb => Self::Weight {
                plane: Plane::A,
                weight: (p & 0x3f) as u8,
            },
            0xdc => Self::Weight {
                plane: Plane::B,
                weight: (p & 0x3f) as u8,
            },
            _ => Self::Reserved { code },
        }
    }

    const fn dyuv_start(plane: Plane, p: u32) -> Self {
        Self::DyuvStart {
            plane,
            y: ((p >> 16) & 0xff) as u8,
            u: ((p >> 8) & 0xff) as u8,
            v: (p & 0xff) as u8,
        }
    }

    const fn mosaic_hold(plane: Plane, p: u32) -> Self {
        Self::MosaicHold {
            plane,
            enable: p & 0x80_0000 != 0,
            factor: (p & 0xff) as u8,
        }
    }

    /// Whether the datasheet lists `channel` as a loader of this register.
    ///
    /// The effect of a load from the other channel is not documented
    /// ([U-4624]); the caller decides and must not treat `false` as "ignored"
    /// without citing that unknown.
    ///
    /// [U-4624]: ../../../docs/unknowns/U-4624-cdi-mcd212-undefined-inputs.md
    #[must_use]
    pub const fn listed_for(self, channel: Channel) -> bool {
        let one = matches!(channel, Channel::One);
        match self {
            Self::Clut { .. } | Self::ClutBank { .. } | Self::Matte { .. } => true,
            Self::ImageCoding { .. }
            | Self::Transparency { .. }
            | Self::PlaneOrder { .. }
            | Self::CursorPosition { .. }
            | Self::CursorControl { .. }
            | Self::CursorPattern { .. }
            | Self::Backdrop { .. } => one,
            Self::TransparentColor { plane, .. }
            | Self::MaskColor { plane, .. }
            | Self::DyuvStart { plane, .. }
            | Self::MosaicHold { plane, .. }
            | Self::Weight { plane, .. } => matches!(plane, Plane::A) == one,
            Self::Reserved { .. } => false,
        }
    }
}

/// Bits of a colour register that the chip stores: the upper six of each
/// component.
pub const CLUT_STORED_MASK: u32 = 0x00fc_fcfc;

/// Fields of the cursor control register (`CE`).
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct CursorControl {
    pub enable: bool,
    /// `BLKC`: blink type.
    pub blink_type: bool,
    /// `CON`: on period, in units of 12 fields.
    pub on_period: u8,
    /// `COF`: off period, in units of 12 fields; 0 = always on.
    pub off_period: u8,
    /// `CUW`: cursor resolution select. Its two meanings are in \[1] §5.4.4
    /// and are transcribed with the cursor ticket, not assumed here.
    pub cuw: bool,
    /// Colour, one bit each for intensity, red, green, blue (bit 3 to 0).
    pub color: u8,
}

impl CursorControl {
    /// Fields per unit of the blink periods.
    pub const BLINK_UNIT_FIELDS: u32 = 12;

    /// Reads the fields from a 24-bit parameter.
    #[must_use]
    pub const fn from_parameter(parameter: u32) -> Self {
        Self {
            enable: parameter & 0x80_0000 != 0,
            blink_type: parameter & 0x40_0000 != 0,
            on_period: ((parameter >> 19) & 7) as u8,
            off_period: ((parameter >> 16) & 7) as u8,
            cuw: parameter & 0x8000 != 0,
            color: (parameter & 0xf) as u8,
        }
    }
}
