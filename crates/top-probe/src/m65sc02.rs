// SPDX-License-Identifier: MPL-2.0
//! Profile-aware 65SC02 disassembler for Atari Lynx I and Lynx II (`#415`).
//!
//! Extends [`crate::mos6502`] for Mikey's integrated CMOS 65SC02 core without
//! altering any NMOS 6502/6507 decoding or tests. All 151 documented NMOS
//! opcodes delegate directly to [`crate::mos6502`]; the CMOS additions,
//! profile-gated Rockwell bit operations, and reserved CMOS NOP widths follow
//! `crates/top-6502/src/lib.rs` (`### 65SC02 variant (M-LYNX)`):
//!
//! - **Lynx I ([`Profile::LynxI`]):** base 65SC02 — adds `BRA`, `(zp)` ALU
//!   addressing, `STZ`, `TSB`, `TRB`, `BIT #/zp,X/abs,X`, `JMP (abs,X)`,
//!   `PHX`/`PHY`/`PLX`/`PLY`, and `INC A`/`DEC A`. Low nibbles `$7` and `$F`
//!   decode as 1-byte reserved `NOP`s.
//! - **Lynx II ([`Profile::LynxII`]):** 65SC02 with Rockwell bit instructions —
//!   adds `RMB0`–`RMB7` (`$07`–`$77`), `SMB0`–`SMB7` (`$87`–`$F7`),
//!   `BBR0`–`BBR7` (`$0F`–`$7F`), and `BBS0`–`BBS7` (`$8F`–`$FF`).
//! - **Reserved NOP widths (both profiles):** `$CB` and `$DB` are 1-byte
//!   reserved `NOP`s (not WDC `WAI`/`STP`); `$02/$22/$42/$62/$82/$C2/$E2`
//!   (`Immediate`), `$44` (`ZeroPage`), and `$54/$D4/$F4` (`ZeroPageX`) are
//!   2-byte `NOP`s; `$5C`, `$DC`, and `$FC` (`Absolute`) are 3-byte `NOP`s.

use alloc::{format, string::String};
use top_core::lynx::LynxModel;

use crate::mos6502;
pub use crate::mos6502::Flow;

/// Atari Lynx 65SC02 CPU decode profile.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Profile {
    /// Lynx I base 65SC02 (no Rockwell bit instructions).
    LynxI,
    /// Lynx II 65SC02 with Rockwell `RMB`/`SMB`/`BBR`/`BBS`.
    LynxII,
}

impl Profile {
    /// Select the decode profile for a [`LynxModel`].
    #[must_use]
    pub const fn from_lynx_model(model: LynxModel) -> Self {
        match model {
            LynxModel::LynxI => Self::LynxI,
            LynxModel::LynxII => Self::LynxII,
        }
    }

    /// Select the decode profile from the boolean `lynx_ii` flag.
    #[must_use]
    pub const fn from_lynx_ii(lynx_ii: bool) -> Self {
        if lynx_ii { Self::LynxII } else { Self::LynxI }
    }

    /// Whether Rockwell `RMB`/`SMB`/`BBR`/`BBS` instructions are decoded.
    #[must_use]
    pub const fn has_bit_ops(self) -> bool {
        matches!(self, Self::LynxII)
    }
}

/// Addressing mode of a 65SC02 instruction.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Mode {
    Implied,
    Accumulator,
    Immediate,
    Relative,
    ZeroPage,
    ZeroPageX,
    ZeroPageY,
    /// `(zp)` CMOS zero-page indirect.
    ZeroPageIndirect,
    Absolute,
    AbsoluteX,
    AbsoluteY,
    /// `(zp,X)`
    IndexedIndirect,
    /// `(zp),Y`
    IndirectIndexed,
    /// `(abs)`, `JMP` only.
    Indirect,
    /// `(abs,X)`, CMOS `JMP ($xxxx,X)`.
    AbsoluteIndexedIndirect,
    /// `zp,rel`, Rockwell `BBR`/`BBS`.
    ZeroPageRelative,
}

impl Mode {
    /// Convert an NMOS [`mos6502::Mode`] into the corresponding 65SC02 mode.
    #[must_use]
    pub const fn from_nmos(mode: mos6502::Mode) -> Self {
        match mode {
            mos6502::Mode::Implied => Self::Implied,
            mos6502::Mode::Accumulator => Self::Accumulator,
            mos6502::Mode::Immediate => Self::Immediate,
            mos6502::Mode::Relative => Self::Relative,
            mos6502::Mode::ZeroPage => Self::ZeroPage,
            mos6502::Mode::ZeroPageX => Self::ZeroPageX,
            mos6502::Mode::ZeroPageY => Self::ZeroPageY,
            mos6502::Mode::Absolute => Self::Absolute,
            mos6502::Mode::AbsoluteX => Self::AbsoluteX,
            mos6502::Mode::AbsoluteY => Self::AbsoluteY,
            mos6502::Mode::IndexedIndirect => Self::IndexedIndirect,
            mos6502::Mode::IndirectIndexed => Self::IndirectIndexed,
            mos6502::Mode::Indirect => Self::Indirect,
        }
    }

    /// Instruction length in bytes, opcode included. `BRK` adds its padding byte
    /// in [`instruction_len`].
    #[must_use]
    pub const fn bytes(self) -> usize {
        match self {
            Self::Implied | Self::Accumulator => 1,
            Self::Immediate
            | Self::Relative
            | Self::ZeroPage
            | Self::ZeroPageX
            | Self::ZeroPageY
            | Self::ZeroPageIndirect
            | Self::IndexedIndirect
            | Self::IndirectIndexed => 2,
            Self::Absolute
            | Self::AbsoluteX
            | Self::AbsoluteY
            | Self::Indirect
            | Self::AbsoluteIndexedIndirect
            | Self::ZeroPageRelative => 3,
        }
    }
}

/// One decoded 65SC02 instruction.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Row<'a> {
    /// Address of the opcode.
    pub pc: u16,
    /// Bytes of this instruction, opcode first.
    pub bytes: &'a [u8],
    pub mnemonic: &'static str,
    pub mode: Mode,
    /// Formatted mnemonic and operand.
    pub text: String,
    /// Static target of a branch, `BRA`, `BBR`/`BBS`, `JSR`, or absolute `JMP`.
    pub target: Option<u16>,
    pub flow: Flow,
    /// `false` for CMOS reserved `NOP` encodings (and Rockwell opcodes on Lynx I).
    pub documented: bool,
}

const ROCKWELL_RM_SM: [&str; 16] = [
    "RMB0", "RMB1", "RMB2", "RMB3", "RMB4", "RMB5", "RMB6", "RMB7", "SMB0", "SMB1", "SMB2", "SMB3",
    "SMB4", "SMB5", "SMB6", "SMB7",
];

const ROCKWELL_BB: [&str; 16] = [
    "BBR0", "BBR1", "BBR2", "BBR3", "BBR4", "BBR5", "BBR6", "BBR7", "BBS0", "BBS1", "BBS2", "BBS3",
    "BBS4", "BBS5", "BBS6", "BBS7",
];

/// Mnemonic, addressing mode, and documented flag for a 65SC02 opcode under `profile`.
#[must_use]
pub fn opcode(byte: u8, profile: Profile) -> (&'static str, Mode, bool) {
    if profile.has_bit_ops() {
        match byte & 0x0f {
            0x07 => return (ROCKWELL_RM_SM[usize::from(byte >> 4)], Mode::ZeroPage, true),
            0x0f => {
                return (
                    ROCKWELL_BB[usize::from(byte >> 4)],
                    Mode::ZeroPageRelative,
                    true,
                );
            }
            _ => {}
        }
    }
    match byte {
        // Documented CMOS 65SC02 additions shared by Lynx I and Lynx II.
        0x04 => ("TSB", Mode::ZeroPage, true),
        0x0c => ("TSB", Mode::Absolute, true),
        0x12 => ("ORA", Mode::ZeroPageIndirect, true),
        0x14 => ("TRB", Mode::ZeroPage, true),
        0x1a => ("INC", Mode::Accumulator, true),
        0x1c => ("TRB", Mode::Absolute, true),
        0x32 => ("AND", Mode::ZeroPageIndirect, true),
        0x34 => ("BIT", Mode::ZeroPageX, true),
        0x3a => ("DEC", Mode::Accumulator, true),
        0x3c => ("BIT", Mode::AbsoluteX, true),
        0x52 => ("EOR", Mode::ZeroPageIndirect, true),
        0x5a => ("PHY", Mode::Implied, true),
        0x64 => ("STZ", Mode::ZeroPage, true),
        0x72 => ("ADC", Mode::ZeroPageIndirect, true),
        0x74 => ("STZ", Mode::ZeroPageX, true),
        0x7a => ("PLY", Mode::Implied, true),
        0x7c => ("JMP", Mode::AbsoluteIndexedIndirect, true),
        0x80 => ("BRA", Mode::Relative, true),
        0x89 => ("BIT", Mode::Immediate, true),
        0x92 => ("STA", Mode::ZeroPageIndirect, true),
        0x9c => ("STZ", Mode::Absolute, true),
        0x9e => ("STZ", Mode::AbsoluteX, true),
        0xb2 => ("LDA", Mode::ZeroPageIndirect, true),
        0xd2 => ("CMP", Mode::ZeroPageIndirect, true),
        0xda => ("PHX", Mode::Implied, true),
        0xf2 => ("SBC", Mode::ZeroPageIndirect, true),
        0xfa => ("PLX", Mode::Implied, true),
        // Multi-byte CMOS reserved NOPs (per crates/top-6502/src/lib.rs).
        0x02 | 0x22 | 0x42 | 0x62 | 0x82 | 0xc2 | 0xe2 => ("NOP", Mode::Immediate, false),
        0x44 => ("NOP", Mode::ZeroPage, false),
        0x54 | 0xd4 | 0xf4 => ("NOP", Mode::ZeroPageX, false),
        0x5c | 0xdc | 0xfc => ("NOP", Mode::Absolute, false),
        // 1-byte CMOS reserved NOPs ($x3, $xB including $CB/$DB/$EB, and Lynx I $x7/$xF).
        b if matches!(b & 0x0f, 0x03 | 0x07 | 0x0b | 0x0f) => ("NOP", Mode::Implied, false),
        // Remaining 151 opcodes are shared verbatim with documented NMOS 6502.
        b => {
            let (mnemonic, mode) = mos6502::opcode(b);
            (mnemonic, Mode::from_nmos(mode), true)
        }
    }
}

/// Byte length (`1..=3`) of the 65SC02 instruction starting with `opcode_byte` under `profile`.
/// `BRK` (`$00`) counts its padding byte (`2`).
#[must_use]
pub fn instruction_len(opcode_byte: u8, profile: Profile) -> usize {
    if opcode_byte == 0x00 {
        return 2;
    }
    opcode(opcode_byte, profile).1.bytes()
}

fn flow_of(mnemonic: &str, mode: Mode) -> Flow {
    match mnemonic {
        "JSR" => Flow::Call,
        "RTS" | "RTI" => Flow::Return,
        "JMP" => Flow::Jump,
        "BRK" => Flow::Break,
        _ if matches!(mode, Mode::Relative | Mode::ZeroPageRelative) => Flow::Branch,
        _ => Flow::Plain,
    }
}

/// Control-flow class of a 65SC02 opcode under `profile`.
#[must_use]
pub fn flow(opcode_byte: u8, profile: Profile) -> Flow {
    let (mnemonic, mode, _) = opcode(opcode_byte, profile);
    flow_of(mnemonic, mode)
}

/// Decode the first complete 65SC02 instruction at `pc` under `profile`.
/// Returns `None` if `bytes` is shorter than the instruction length.
#[must_use]
pub fn decode(pc: u16, bytes: &[u8], profile: Profile) -> Option<Row<'_>> {
    let first = *bytes.first()?;
    if mos6502::is_documented(first) {
        let row = mos6502::decode(pc, bytes)?;
        return Some(Row {
            pc: row.pc,
            bytes: row.bytes,
            mnemonic: row.mnemonic,
            mode: Mode::from_nmos(row.mode),
            text: row.text,
            target: row.target,
            flow: row.flow,
            documented: true,
        });
    }
    let (mnemonic, mode, documented) = opcode(first, profile);
    let len = instruction_len(first, profile);
    let slice = bytes.get(..len)?;
    let mut target = None;
    let operand = match mode {
        Mode::Implied => String::new(),
        Mode::Accumulator => String::from("A"),
        Mode::Immediate => format!("#${:02X}", slice[1]),
        Mode::Relative => {
            let offset = i16::from(i8::from_ne_bytes([slice[1]]));
            let to = pc.wrapping_add(2).wrapping_add_signed(offset);
            target = Some(to);
            format!("${to:04X}")
        }
        Mode::ZeroPage => format!("${:02X}", slice[1]),
        Mode::ZeroPageX => format!("${:02X},X", slice[1]),
        Mode::ZeroPageY => format!("${:02X},Y", slice[1]),
        Mode::ZeroPageIndirect => format!("(${:02X})", slice[1]),
        Mode::Absolute => {
            let addr = u16::from_le_bytes([slice[1], slice[2]]);
            format!("${addr:04X}")
        }
        Mode::AbsoluteX => {
            let addr = u16::from_le_bytes([slice[1], slice[2]]);
            format!("${addr:04X},X")
        }
        Mode::AbsoluteY => {
            let addr = u16::from_le_bytes([slice[1], slice[2]]);
            format!("${addr:04X},Y")
        }
        Mode::IndexedIndirect => format!("(${:02X},X)", slice[1]),
        Mode::IndirectIndexed => format!("(${:02X}),Y", slice[1]),
        Mode::Indirect => {
            let addr = u16::from_le_bytes([slice[1], slice[2]]);
            format!("(${addr:04X})")
        }
        Mode::AbsoluteIndexedIndirect => {
            let addr = u16::from_le_bytes([slice[1], slice[2]]);
            format!("(${addr:04X},X)")
        }
        Mode::ZeroPageRelative => {
            let offset = i16::from(i8::from_ne_bytes([slice[2]]));
            let to = pc.wrapping_add(3).wrapping_add_signed(offset);
            target = Some(to);
            format!("${:02X},${to:04X}", slice[1])
        }
    };
    let text = if operand.is_empty() {
        String::from(mnemonic)
    } else {
        format!("{mnemonic} {operand}")
    };
    Some(Row {
        pc,
        bytes: slice,
        mnemonic,
        mode,
        text,
        target,
        flow: flow_of(mnemonic, mode),
        documented,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(pc: u16, bytes: &[u8], profile: Profile) -> String {
        decode(pc, bytes, profile)
            .expect("complete 65SC02 instruction")
            .text
    }

    #[test]
    fn cmos_additions_decode_identically_on_lynx_i_and_lynx_ii() {
        for profile in [Profile::LynxI, Profile::LynxII] {
            assert_eq!(text(0x0200, &[0x80, 0xfe], profile), "BRA $0200");
            assert_eq!(text(0x0200, &[0xb2, 0x42], profile), "LDA ($42)");
            assert_eq!(text(0x0200, &[0x92, 0x42], profile), "STA ($42)");
            assert_eq!(text(0x0200, &[0x04, 0x10], profile), "TSB $10");
            assert_eq!(text(0x0200, &[0x0c, 0x34, 0x12], profile), "TSB $1234");
            assert_eq!(text(0x0200, &[0x14, 0x10], profile), "TRB $10");
            assert_eq!(text(0x0200, &[0x1c, 0x34, 0x12], profile), "TRB $1234");
            assert_eq!(text(0x0200, &[0x1a], profile), "INC A");
            assert_eq!(text(0x0200, &[0x3a], profile), "DEC A");
            assert_eq!(text(0x0200, &[0x89, 0x80], profile), "BIT #$80");
            assert_eq!(text(0x0200, &[0x34, 0x20], profile), "BIT $20,X");
            assert_eq!(text(0x0200, &[0x3c, 0x00, 0xfd], profile), "BIT $FD00,X");
            assert_eq!(text(0x0200, &[0x64, 0x80], profile), "STZ $80");
            assert_eq!(text(0x0200, &[0x74, 0x80], profile), "STZ $80,X");
            assert_eq!(text(0x0200, &[0x9c, 0x90, 0xfd], profile), "STZ $FD90");
            assert_eq!(text(0x0200, &[0x9e, 0x00, 0x20], profile), "STZ $2000,X");
            assert_eq!(text(0x0200, &[0x5a], profile), "PHY");
            assert_eq!(text(0x0200, &[0x7a], profile), "PLY");
            assert_eq!(text(0x0200, &[0xda], profile), "PHX");
            assert_eq!(text(0x0200, &[0xfa], profile), "PLX");
            let jmp_x = decode(0x0200, &[0x7c, 0x10, 0x03], profile).unwrap();
            assert_eq!(jmp_x.text, "JMP ($0310,X)");
            assert_eq!(jmp_x.mode, Mode::AbsoluteIndexedIndirect);
            assert_eq!(jmp_x.flow, Flow::Jump);
            assert_eq!(jmp_x.target, None);
            assert!(jmp_x.documented);
        }
    }

    #[test]
    fn cb_db_are_one_byte_nops_and_5c_dc_fc_are_three_byte_nops() {
        for profile in [Profile::LynxI, Profile::LynxII] {
            for op in [0xcbu8, 0xdb, 0xeb] {
                let bytes = [op, 0xaa, 0xbb];
                let row = decode(0x0200, &bytes, profile).unwrap();
                assert_eq!(row.mnemonic, "NOP");
                assert_eq!(row.text, "NOP");
                assert_eq!(row.bytes, &[op]);
                assert_eq!(instruction_len(op, profile), 1);
                assert!(!row.documented);
            }
            for op in [0x5cu8, 0xdc, 0xfc] {
                let bytes = [op, 0x34, 0x12];
                let row = decode(0x0200, &bytes, profile).unwrap();
                assert_eq!(row.mnemonic, "NOP");
                assert_eq!(row.text, "NOP $1234");
                assert_eq!(row.bytes, &[op, 0x34, 0x12]);
                assert_eq!(instruction_len(op, profile), 3);
                assert!(!row.documented);
                assert_eq!(decode(0x0200, &[op, 0x34], profile), None);
            }
            for op in [0x02u8, 0x22, 0x42, 0x62, 0x82, 0xc2, 0xe2] {
                let bytes = [op, 0x55];
                let row = decode(0x0200, &bytes, profile).unwrap();
                assert_eq!(row.text, "NOP #$55");
                assert_eq!(row.bytes.len(), 2);
                assert!(!row.documented);
            }
            assert_eq!(text(0x0200, &[0x44, 0x12], profile), "NOP $12");
            for op in [0x54u8, 0xd4, 0xf4] {
                assert_eq!(text(0x0200, &[op, 0x12], profile), "NOP $12,X");
                assert_eq!(instruction_len(op, profile), 2);
            }
        }
    }

    #[test]
    fn rockwell_bit_ops_are_gated_by_lynx_profile() {
        for bit in 0..8u8 {
            let rmb = (bit << 4) | 0x07;
            let smb = ((bit + 8) << 4) | 0x07;
            let bbr = (bit << 4) | 0x0f;
            let bbs = ((bit + 8) << 4) | 0x0f;

            // Lynx I treats all $x7/$xF opcodes as 1-byte reserved NOPs.
            for op in [rmb, smb, bbr, bbs] {
                let bytes = [op, 0xea, 0x05];
                let row = decode(0x0200, &bytes, Profile::LynxI).unwrap();
                assert_eq!(row.mnemonic, "NOP");
                assert_eq!(row.bytes, &[op]);
                assert_eq!(instruction_len(op, Profile::LynxI), 1);
                assert_eq!(row.flow, Flow::Plain);
                assert!(!row.documented);
            }

            // Lynx II decodes RMB/SMB (2-byte ZP) and BBR/BBS (3-byte ZP,rel).
            let rmb_bytes = [rmb, 0xea, 0x05];
            let rmb_row = decode(0x0200, &rmb_bytes, Profile::LynxII).unwrap();
            assert_eq!(rmb_row.text, format!("RMB{bit} $EA"));
            assert_eq!(rmb_row.bytes, &[rmb, 0xea]);
            assert_eq!(rmb_row.mode, Mode::ZeroPage);
            assert!(rmb_row.documented);

            let smb_bytes = [smb, 0xea, 0x05];
            let smb_row = decode(0x0200, &smb_bytes, Profile::LynxII).unwrap();
            assert_eq!(smb_row.text, format!("SMB{bit} $EA"));
            assert_eq!(smb_row.bytes, &[smb, 0xea]);
            assert_eq!(smb_row.mode, Mode::ZeroPage);
            assert!(smb_row.documented);

            let branch_clear_bytes = [bbr, 0xea, 0x05];
            let branch_clear_row = decode(0x0200, &branch_clear_bytes, Profile::LynxII).unwrap();
            assert_eq!(branch_clear_row.text, format!("BBR{bit} $EA,$0208"));
            assert_eq!(branch_clear_row.bytes, &[bbr, 0xea, 0x05]);
            assert_eq!(branch_clear_row.target, Some(0x0208));
            assert_eq!(branch_clear_row.flow, Flow::Branch);
            assert!(branch_clear_row.documented);

            let branch_set_bytes = [bbs, 0x10, 0x04];
            let branch_set_row = decode(0xfffe, &branch_set_bytes, Profile::LynxII).unwrap();
            assert_eq!(branch_set_row.text, format!("BBS{bit} $10,$0005"));
            assert_eq!(branch_set_row.target, Some(0x0005));
            assert_eq!(branch_set_row.flow, Flow::Branch);
            assert!(branch_set_row.documented);
        }
    }

    #[test]
    fn exhaustive_opcode_table_counts_and_widths_match_spec() {
        for (profile, expected_documented) in [(Profile::LynxI, 178usize), (Profile::LynxII, 210)] {
            let mut documented = 0usize;
            for byte in 0..=255u8 {
                let bytes = [byte, 0x34, 0x12];
                let row = decode(0x1000, &bytes, profile).expect("every opcode decodes");
                assert_eq!(row.bytes.len(), instruction_len(byte, profile));
                assert_eq!(row.bytes[0], byte);
                assert!(row.text.starts_with(row.mnemonic));
                assert_ne!(row.flow, Flow::Jam);
                assert_eq!(decode(0x1000, &bytes[..row.bytes.len() - 1], profile), None);
                documented += usize::from(row.documented);
            }
            assert_eq!(documented, expected_documented);
        }
    }

    #[test]
    fn brk_and_shared_nmos_opcodes_match_mos6502() {
        let brk = decode(0x0200, &[0x00, 0x7f, 0xea], Profile::LynxII).unwrap();
        assert_eq!(brk.text, "BRK");
        assert_eq!(brk.bytes, &[0x00, 0x7f]);
        assert_eq!(brk.flow, Flow::Break);
        assert_eq!(decode(0x0200, &[0x00], Profile::LynxII), None);

        for byte in 0..=255u8 {
            if mos6502::is_documented(byte) {
                let sample = [byte, 0x34, 0x12];
                let nmos = mos6502::decode(0x0400, &sample).unwrap();
                for profile in [Profile::LynxI, Profile::LynxII] {
                    let cmos = decode(0x0400, &sample, profile).unwrap();
                    assert_eq!(cmos.text, nmos.text);
                    assert_eq!(cmos.bytes, nmos.bytes);
                    assert_eq!(cmos.target, nmos.target);
                    assert_eq!(cmos.flow, nmos.flow);
                    assert!(cmos.documented);
                }
            }
        }
    }
}
