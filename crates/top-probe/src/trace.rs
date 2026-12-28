// SPDX-License-Identifier: MPL-2.0
//! Retained instruction streams and dual-CPU disassembly and formatting.
//! Reuses [`crate::listing`] and [`crate::symbols::Symbols`] without duplicating decoders.

pub mod diff;

use crate::{
    listing::{self, Cpu},
    symbols::Symbols,
};
use alloc::{format, string::String, vec::Vec};
use core::fmt::Write;
use top_core::{Time, observe::RegisterSample};

/// Compact architectural register snapshot for trace line formatting.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum TraceRegisterSnapshot {
    M68k {
        d: [u32; 8],
        a: [u32; 8],
        sr: u16,
    },
    Z80 {
        af: u16,
        bc: u16,
        de: u16,
        hl: u16,
        ix: u16,
        iy: u16,
        sp: u16,
        i: u8,
        r: u8,
        iff1: bool,
        iff2: bool,
        im: u8,
    },
}

impl From<RegisterSample> for TraceRegisterSnapshot {
    fn from(sample: RegisterSample) -> Self {
        match sample {
            RegisterSample::M68k {
                data, address, sr, ..
            } => Self::M68k {
                d: data,
                a: address,
                sr,
            },
            RegisterSample::Z80(z) => Self::Z80 {
                af: z.pairs[0],
                bc: z.pairs[1],
                de: z.pairs[2],
                hl: z.pairs[3],
                ix: z.ix,
                iy: z.iy,
                sp: z.sp,
                i: z.i,
                r: z.r,
                iff1: z.iff1,
                iff2: z.iff2,
                im: z.im,
            },
        }
    }
}

/// Borrowed trace entry projected into `top-probe` for disassembly and formatting.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct TraceRecord<'a> {
    pub seq: u64,
    pub cut: Time,
    pub cpu: Cpu,
    pub pc: u32,
    pub bytes: &'a [u8],
    pub registers: Option<TraceRegisterSnapshot>,
}

/// Decoded trace line with resolved symbols and formatted register summary.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct DecodedTraceLine {
    pub seq: u64,
    pub cut: Time,
    pub cpu: Cpu,
    pub pc: u32,
    pub label: Option<(String, u32)>,
    pub bytes: Vec<u8>,
    pub instruction: String,
    pub target: Option<(String, u32)>,
    pub complete: bool,
    pub registers: Option<String>,
}

/// Format a compact architectural register snapshot into a single-line summary.
#[must_use]
pub fn format_registers(regs: &TraceRegisterSnapshot) -> String {
    match *regs {
        TraceRegisterSnapshot::M68k { d, a, sr } => {
            let mut out = format!("SR={sr:04X}");
            for (i, val) in d.iter().enumerate() {
                write!(out, " D{i}={val:08X}").unwrap();
            }
            for (i, val) in a.iter().enumerate() {
                write!(out, " A{i}={val:08X}").unwrap();
            }
            out
        }
        TraceRegisterSnapshot::Z80 {
            af,
            bc,
            de,
            hl,
            ix,
            iy,
            sp,
            i,
            r,
            iff1,
            iff2,
            im,
        } => {
            let iff1 = u8::from(iff1);
            let iff2 = u8::from(iff2);
            format!(
                "AF={af:04X} BC={bc:04X} DE={de:04X} HL={hl:04X} IX={ix:04X} IY={iy:04X} SP={sp:04X} I={i:02X} R={r:02X} IM={im} IFF={iff1}{iff2}"
            )
        }
    }
}

/// Decode a trace record using [`crate::listing::decode`] and resolve optional symbols.
#[must_use]
pub fn decode_record(record: &TraceRecord<'_>, symbols: &Symbols) -> DecodedTraceLine {
    let pc = record.pc & record.cpu.mask();
    let label = symbols
        .resolve(record.cpu, pc)
        .map(|(name, offset)| (String::from(name), offset));
    let (bytes, instruction, target, complete) =
        if let Some(row) = listing::decode(record.cpu, pc, record.bytes) {
            let target = row
                .relative_target
                .and_then(|addr| symbols.resolve(record.cpu, addr))
                .map(|(name, offset)| (String::from(name), offset));
            (row.bytes.to_vec(), row.instruction, target, true)
        } else if record.bytes.is_empty() {
            (Vec::new(), String::from("<unavailable>"), None, false)
        } else {
            (
                record.bytes.to_vec(),
                String::from("<truncated>"),
                None,
                false,
            )
        };
    DecodedTraceLine {
        seq: record.seq,
        cut: record.cut,
        cpu: record.cpu,
        pc,
        label,
        bytes,
        instruction,
        target,
        complete,
        registers: record.registers.as_ref().map(format_registers),
    }
}

/// Render a single formatted trace line:
/// `@<tick> <cpu> <pc>[ <symbol>[+$<off>]]  <hex bytes>  <instruction>[ <<target>>][  | <regs>]`.
#[must_use]
pub fn format_line(record: &TraceRecord<'_>, symbols: &Symbols) -> String {
    let decoded = decode_record(record, symbols);
    let width = if decoded.cpu == Cpu::M68k { 6 } else { 4 };
    let mut line = format!(
        "@{} {} {:0width$X}",
        decoded.cut.edge, decoded.cpu, decoded.pc
    );
    if let Some((name, offset)) = &decoded.label {
        write!(line, " {name}").unwrap();
        if *offset != 0 {
            write!(line, "+${offset:X}").unwrap();
        }
    }
    line.push_str("  ");
    if decoded.bytes.is_empty() {
        line.push_str("--");
    } else {
        for (idx, byte) in decoded.bytes.iter().enumerate() {
            if idx != 0 {
                line.push(' ');
            }
            write!(line, "{byte:02X}").unwrap();
        }
    }
    write!(line, "  {}", decoded.instruction).unwrap();
    if let Some((name, offset)) = &decoded.target {
        write!(line, " <{name}").unwrap();
        if *offset != 0 {
            write!(line, "+${offset:X}").unwrap();
        }
        line.push('>');
    }
    if let Some(regs) = &decoded.registers {
        write!(line, "  | {regs}").unwrap();
    }
    line
}

#[cfg(test)]
mod tests {
    use super::*;
    use top_core::observe::Z80Sample;

    fn sample_symbols() -> Symbols {
        let mut syms = Symbols::default();
        syms.add_map("test.sym", "m68k 000100 main\nz80 0000 sound\n")
            .unwrap();
        syms
    }

    #[test]
    fn formats_m68k_without_symbols_or_registers() {
        let syms = Symbols::default();
        let rec = TraceRecord {
            seq: 1,
            cut: Time::md(42),
            cpu: Cpu::M68k,
            pc: 0x0000_0100,
            bytes: &[0x70, 0x01],
            registers: None,
        };
        let line = format_line(&rec, &syms);
        assert_eq!(line, "@42 m68k 000100  70 01  MOVEQ #1,D0");
    }

    #[test]
    fn formats_m68k_with_symbols_offset_target_and_registers() {
        let syms = sample_symbols();
        let regs = TraceRegisterSnapshot::from(RegisterSample::M68k {
            data: [1, 2, 3, 4, 5, 6, 7, 8],
            address: [0, 0, 0, 0, 0, 0, 0, 0x00ff_fe00],
            pc: Some(0x102),
            sr: 0x2700,
        });
        let rec = TraceRecord {
            seq: 2,
            cut: Time::md(126),
            cpu: Cpu::M68k,
            pc: 0xff00_0102, // high byte masked to 24-bit
            bytes: &[0x60, 0xfc],
            registers: Some(regs),
        };
        let line = format_line(&rec, &syms);
        assert_eq!(
            line,
            "@126 m68k 000102 main+$2  60 FC  BRA.B $000100 <main>  | SR=2700 D0=00000001 D1=00000002 D2=00000003 D3=00000004 D4=00000005 D5=00000006 D6=00000007 D7=00000008 A0=00000000 A1=00000000 A2=00000000 A3=00000000 A4=00000000 A5=00000000 A6=00000000 A7=00FFFE00"
        );
    }

    #[test]
    fn formats_m68k_ten_byte_instruction_and_ignores_trailing_bytes() {
        let syms = Symbols::default();
        let rec = TraceRecord {
            seq: 3,
            cut: Time::md(300),
            cpu: Cpu::M68k,
            pc: 0x0000_0200,
            bytes: &[0x23, 0xfc, 0x12, 0x34, 0xab, 0xcd, 0x00, 0xff, 0x20, 0x00],
            registers: None,
        };
        let decoded = decode_record(&rec, &syms);
        assert!(decoded.complete);
        assert_eq!(decoded.bytes.len(), 10);
        assert_eq!(decoded.instruction, "MOVE.L #$1234ABCD,$00FF2000.L");

        // Extra trailing bytes after a 2-byte instruction are not included.
        let short_rec = TraceRecord {
            bytes: &[0x4e, 0x71, 0xaa, 0xbb],
            ..rec
        };
        let short_decoded = decode_record(&short_rec, &syms);
        assert!(short_decoded.complete);
        assert_eq!(short_decoded.bytes, [0x4e, 0x71]);
        assert_eq!(short_decoded.instruction, "NOP");
    }

    #[test]
    fn formats_z80_with_and_without_symbols_and_registers() {
        let syms = sample_symbols();
        let regs = TraceRegisterSnapshot::from(RegisterSample::Z80(Z80Sample {
            pairs: [0x1234, 0x5678, 0x9abc, 0xdef0],
            alternate: [0; 4],
            ix: 0x1111,
            iy: 0x2222,
            pc: 0x0002,
            sp: 0x1ffe,
            i: 0x0a,
            r: 0x0b,
            iff1: true,
            iff2: false,
            im: 1,
        }));
        let rec = TraceRecord {
            seq: 4,
            cut: Time::md(500),
            cpu: Cpu::Z80,
            pc: 0x0001_0002, // masked to 16-bit
            bytes: &[0x18, 0xfc],
            registers: Some(regs),
        };
        assert_eq!(
            format_line(&rec, &syms),
            "@500 z80 0002 sound+$2  18 FC  JR $0000 <sound>  | AF=1234 BC=5678 DE=9ABC HL=DEF0 IX=1111 IY=2222 SP=1FFE I=0A R=0B IM=1 IFF=10"
        );

        let plain = TraceRecord {
            seq: 5,
            cut: Time::md(600),
            cpu: Cpu::Z80,
            pc: 0x0000,
            bytes: &[0x06, 0x52],
            registers: None,
        };
        assert_eq!(
            format_line(&plain, &Symbols::default()),
            "@600 z80 0000  06 52  LD B,$52"
        );
    }

    #[test]
    fn formats_truncated_and_empty_bytes_cleanly() {
        let syms = sample_symbols();
        // 68000 single byte (cannot decode 16-bit opcode word)
        let m68k_one = TraceRecord {
            seq: 6,
            cut: Time::md(10),
            cpu: Cpu::M68k,
            pc: 0x100,
            bytes: &[0x70],
            registers: None,
        };
        let dec = decode_record(&m68k_one, &syms);
        assert!(!dec.complete);
        assert_eq!(dec.instruction, "<truncated>");
        assert_eq!(
            format_line(&m68k_one, &syms),
            "@10 m68k 000100 main  70  <truncated>"
        );

        // 68000 2-byte prefix of a 4-byte instruction (MOVE.W #imm,D0 = 0x303C + word)
        let m68k_partial = TraceRecord {
            bytes: &[0x30, 0x3c],
            ..m68k_one
        };
        assert_eq!(
            format_line(&m68k_partial, &syms),
            "@10 m68k 000100 main  30 3C  <truncated>"
        );

        // Z80 lone prefix or missing operand
        let z80_partial = TraceRecord {
            seq: 7,
            cut: Time::md(20),
            cpu: Cpu::Z80,
            pc: 0x0000,
            bytes: &[0xcb],
            registers: None,
        };
        assert_eq!(
            format_line(&z80_partial, &syms),
            "@20 z80 0000 sound  CB  <truncated>"
        );

        // Empty bytes
        let empty = TraceRecord {
            seq: 8,
            cut: Time::md(30),
            cpu: Cpu::Z80,
            pc: 0x0004,
            bytes: &[],
            registers: None,
        };
        let dec_empty = decode_record(&empty, &syms);
        assert!(!dec_empty.complete);
        assert!(dec_empty.bytes.is_empty());
        assert_eq!(dec_empty.instruction, "<unavailable>");
        assert_eq!(
            format_line(&empty, &syms),
            "@30 z80 0004 sound+$4  --  <unavailable>"
        );
    }
}
