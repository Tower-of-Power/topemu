// SPDX-License-Identifier: MPL-2.0
//! Public `PowerPC` test material, read from `$TOP_CORPUS_DIR/testroms/ppc`.
//! The files are not part of the repository:
//!
//! - `ppcinttests.csv` and `ppcfloattests.csv`: `dingusdev/dingusppc`
//!   `82aa59be4a51`, `cpu/ppc/test`, GPL-3.0. One instruction per line.
//!   SHA-256
//!   `7c077f5adb376ebb6bf26ee4d52909d007911dd2afade4160dc5aef5070e57d9`
//!   and `7c783c6be4e781a00b242315615a356f5a9efd03c29ef037bf3e9ef2d603db6c`.
//! - `ppc750cl.bin`: `etc/ppc/ppc750cl.s` of `decaf-emu/libbinrec`
//!   `7323ae794994` ("No copyright is claimed on this file"), assembled by
//!   `tools/ppc750cl_image.py`. A program that checks itself, validated by
//!   its author on a processor later than the 603. SHA-256 of the image
//!   `f2b1863b8be04d4e37e5df52792e30ce52e8a30099ff1f0d611a61070c766a65`.

#![allow(
    clippy::cast_possible_truncation,
    reason = "the files give 32-bit registers"
)]

use std::fmt::Write;
use std::path::PathBuf;

use top_ppc::exception::ProgramCause;
use top_ppc::reg::{fpscr, msr};
use top_ppc::{Access, Bus, BusFault, Cpu, Exception, Op, Size, Step, decode};

// Rows where a later part, or a vector whose origin is not stated, has
// another value than the 603 profile. The architecture leaves all of them
// undefined. The values here are those of the 603 profile.

/// Undefined quotients (U-5009): the dividend and the divisor.
const DIVIDES: [(u32, u32); 2] = [(0x8FFF_FFFF, 0), (0x8000_0000, u32::MAX)];

/// `mulhw` and `mulhwu` with the reserved overflow bit are illegal (U-5006).
const RESERVED_OVERFLOW: [u32; 4] = [0x7C69_4496, 0x7C69_4497, 0x7C69_4416, 0x7C69_4417];

/// Instruction, result and `FPSCR` as the program records them.
const RECORDS_603: [[u32; 4]; 16] = [
    // Single products of wide operands (U-5014).
    [0xEC6D_00F2, 0x4000_0000, 0, 0x8202_4000],
    [0xEDA4_0372, 0x3CD0_0000, 0, 0x8202_4000],
    [0xEC64_0372, 0xBCD0_0000, 0, 0x8202_8000],
    [0xEDA1_00F2, 0x3FF0_0000, 0, 0x8202_4000],
    [0xEC83_0132, 0x3E5F_FFFF, 0xE000_0000, 0x8202_4000],
    [0xEDA3_0132, 0xBE5F_FFFF, 0xE000_0000, 0x8202_8000],
    [0xEC6D_20FA, 0x4000_0000, 0, 0x0000_4000],
    [0xEC81_693A, 0, 0, 0x0000_2000],
    [0xEC6D_20F8, 0x4000_0000, 0, 0x0000_4000],
    [0xEC81_2138, 0, 0, 0x0000_2000],
    [0xEC6D_20FE, 0xC000_0000, 0, 0x0000_8000],
    [0xEC81_693E, 0x8000_0000, 0, 0x0001_2000],
    [0xEC6D_20FC, 0xC000_0000, 0, 0x0000_8000],
    [0xEC81_213C, 0x8000_0000, 0, 0x0001_2000],
    // fctiw and fctiwz of -0 (U-5011).
    [0xFCA0_201C, 0xFFF8_0000, 0, 0],
    [0xFCA0_201E, 0xFFF8_0000, 0, 0],
];

struct Memory {
    base: u32,
    bytes: Vec<u8>,
}

impl Memory {
    fn range(&self, address: u32, size: Size) -> Result<std::ops::Range<usize>, BusFault> {
        let start = address.wrapping_sub(self.base) as usize;
        let end = start + size.bytes() as usize;
        if end <= self.bytes.len() {
            Ok(start..end)
        } else {
            Err(BusFault)
        }
    }
}

impl Bus for Memory {
    fn read(&mut self, address: u32, size: Size, _: Access) -> Result<u64, BusFault> {
        let range = self.range(address, size)?;
        Ok(self.bytes[range]
            .iter()
            .fold(0, |value, byte| value << 8 | u64::from(*byte)))
    }

    fn write(&mut self, address: u32, size: Size, value: u64) -> Result<(), BusFault> {
        let range = self.range(address, size)?;
        let from = 8 - range.len();
        self.bytes[range].copy_from_slice(&value.to_be_bytes()[from..]);
        Ok(())
    }
}

fn file(name: &str) -> Vec<u8> {
    let root = std::env::var_os("TOP_CORPUS_DIR").expect("TOP_CORPUS_DIR is not set");
    let path = PathBuf::from(root).join("testroms/ppc").join(name);
    std::fs::read(&path).unwrap_or_else(|error| panic!("{}: {error}", path.display()))
}

/// The number a vector names. `nan` in Rust's parser has no signalling form.
fn number(text: &str) -> u64 {
    match text {
        "snan" => 0x7FF4_0000_0000_0000,
        "qnan" => 0x7FF8_0000_0000_0000,
        "DBL_MAX" => f64::MAX.to_bits(),
        "-DBL_MAX" => f64::MIN.to_bits(),
        "FLT_MAX" => f64::from(f32::MAX).to_bits(),
        "-FLT_MAX" => f64::from(f32::MIN).to_bits(),
        _ => text.parse::<f64>().unwrap().to_bits(),
    }
}

fn hex(text: &str) -> u64 {
    u64::from_str_radix(text.trim_start_matches("0x"), 16).unwrap()
}

/// Run one vector and return what differs, or an empty string.
fn vector(line: &str) -> String {
    let mut fields = line.split(',');
    let name = fields.next().unwrap();
    let word = hex(fields.next().unwrap()) as u32;
    let mut cpu = Cpu::new(0);
    cpu.reg.set_msr(msr::ME | msr::FP);
    cpu.reg.pc = 0;
    let (mut result, mut xer, mut status, mut cr) = (None, None, None, 0);
    let float = line.contains("FPSCR=");
    for field in fields {
        let (key, value) = field.split_once('=').unwrap();
        match key {
            "rA" => cpu.reg.gpr[3] = hex(value) as u32,
            "rB" => cpu.reg.gpr[4] = hex(value) as u32,
            "frA" => cpu.reg.fpr[4] = number(value),
            "frB" => cpu.reg.fpr[5] = number(value),
            "frC" => cpu.reg.fpr[6] = number(value),
            "rD" | "frD" => result = Some(hex(value)),
            "XER" => xer = Some(hex(value) as u32),
            "FPSCR" => status = Some(hex(value) as u32),
            "CR" => cr = hex(value) as u32,
            "round" => {
                cpu.reg.fpscr = match value {
                    "RTN" => 0,
                    "RTZ" => 1,
                    "RPI" => 2,
                    "RNI" => 3,
                    "VEN" => fpscr::VE,
                    _ => panic!("{line}"),
                }
            }
            _ => panic!("{line}"),
        }
    }
    let record = word & 1 != 0;
    if word & 0xFFFF_FBFE == 0x7C63_23D6 && DIVIDES.contains(&(cpu.reg.gpr[3], cpu.reg.gpr[4])) {
        result = Some(0);
        let overflow = u32::from(word & 0x400 != 0) << 28;
        cr = if record { 0x2000_0000 | overflow } else { 0 };
    }
    if word & !1 == 0xEC64_01B2 && line.contains("frC=0.35") {
        // U-5014: 0.25 * 0.35, rounded once.
        let up = cpu.reg.fpscr == 2;
        result = Some(if up {
            0x3FB6_6666_8000_0000
        } else {
            0x3FB6_6666_6000_0000
        });
        let rounded_up = if up { fpscr::FR } else { 0 };
        status = status.map(|status| status | fpscr::FX | fpscr::XX | fpscr::FI | rounded_up);
        cr = if record { 0x0800_0000 } else { 0 };
    }
    let mut bus = Memory {
        base: 0,
        bytes: word.to_be_bytes().to_vec(),
    };
    let step = cpu.step(&mut bus);
    let got = if float {
        cpu.reg.fpr[3]
    } else {
        u64::from(cpu.reg.gpr[3])
    };
    let same = matches!(step, Step::Executed(_))
        && result.is_none_or(|result| result == got)
        && xer.is_none_or(|xer| xer == cpu.reg.xer)
        && status.is_none_or(|status| status == cpu.reg.fpscr)
        && cr == cpu.reg.cr;
    if same {
        return String::new();
    }
    let flags = if float { cpu.reg.fpscr } else { cpu.reg.xer };
    format!(
        "{name} {line}\n    {step:?} {got:x} {flags:08x} {:08x}\n",
        cpu.reg.cr
    )
}

fn vectors(name: &str, count: usize) {
    let text = String::from_utf8(file(name)).unwrap();
    let lines: Vec<_> = text.lines().filter(|line| !line.starts_with('#')).collect();
    assert_eq!(lines.len(), count);
    let failed: Vec<_> = lines
        .iter()
        .map(|line| vector(line))
        .filter(|difference| !difference.is_empty())
        .collect();
    assert!(
        failed.is_empty(),
        "{} differ\n{}",
        failed.len(),
        failed.concat()
    );
}

#[test]
#[ignore = "requires $TOP_CORPUS_DIR/testroms/ppc"]
fn integer_vectors() {
    vectors("ppcinttests.csv", 5620);
}

#[test]
#[ignore = "requires $TOP_CORPUS_DIR/testroms/ppc"]
fn floating_point_vectors() {
    vectors("ppcfloattests.csv", 2054);
}

/// The self-checking program returns the number of failed instructions and
/// a record of 32 bytes for each.
#[test]
#[ignore = "requires $TOP_CORPUS_DIR/testroms/ppc"]
fn self_checking_program() {
    const CODE: u32 = 0x0100_0000;
    const SCRATCH: u32 = CODE + 0x4_0000;
    const RECORDS: u32 = CODE + 0x8_0000;
    let mut bytes = file("ppc750cl.bin");
    bytes.resize(0x10_0000, 0);
    let mut bus = Memory { base: CODE, bytes };
    let mut cpu = Cpu::new(0);
    cpu.reg.set_msr(msr::ME | msr::FP);
    cpu.reg.pc = CODE;
    cpu.reg.lr = 0;
    cpu.reg.gpr[3] = 0;
    cpu.reg.gpr[4] = SCRATCH;
    cpu.reg.gpr[5] = RECORDS;
    cpu.reg.fpr[1] = 1.0_f64.to_bits();
    let (mut skipped, mut refused) = (Vec::new(), Vec::new());
    for _ in 0..50_000_000 {
        if cpu.reg.pc == 0 {
            break;
        }
        let pc = cpu.reg.pc;
        cpu.advance_timebase(1);
        // The program expects its caller to serve system calls and traps.
        let served = match cpu.step(&mut bus) {
            Step::Executed(_) => continue,
            Step::Exception(Exception::SystemCall) => 1,
            Step::Exception(Exception::Program(ProgramCause::Trap)) => 0,
            other => {
                let word = bus.read(pc, Size::Word, Access::Fetch).unwrap() as u32;
                let illegal = Step::Exception(Exception::Program(ProgramCause::Illegal));
                if other == illegal && RESERVED_OVERFLOW.contains(&word) {
                    refused.push(word);
                } else if !matches!(other, Step::Unimplemented(Op::Fres | Op::Frsqrte)) {
                    skipped.push(format!("{pc:08x} {other:?}"));
                }
                cpu.reg.set_msr(msr::ME | msr::FP);
                cpu.reg.pc = pc + 4;
                continue;
            }
        };
        cpu.reg.gpr[3] = served;
        cpu.reg.set_msr(msr::ME | msr::FP);
        cpu.reg.pc = pc + 4;
    }
    assert_eq!(cpu.reg.pc, 0, "the program did not return");
    let count = cpu.reg.gpr[3].cast_signed();
    assert!(count >= 0, "the program stopped at its check {count}");
    let mut report = skipped.join("\n");
    let mut different = Vec::new();
    for record in 0..count.cast_unsigned() {
        let words = [0, 4, 8, 12, 16, 20].map(|at| {
            let address = RECORDS + 32 * record + at;
            bus.read(address, Size::Word, Access::Read).unwrap()
        });
        let word = words[0] as u32;
        let values = [0, 2, 3, 4].map(|at: usize| words[at] as u32);
        if RECORDS_603.contains(&values) {
            different.push(word);
        } else if !matches!(decode(word), Op::Fres | Op::Frsqrte)
            && !RESERVED_OVERFLOW.contains(&word)
        {
            // The estimates are not implemented (U-5013).
            write!(report, "\n{words:08x?}").unwrap();
        }
    }
    assert!(report.is_empty(), "{report}");
    assert_eq!(different, RECORDS_603.map(|row| row[0]));
    assert_eq!(refused, RESERVED_OVERFLOW);
}
