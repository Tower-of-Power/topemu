// SPDX-License-Identifier: MPL-2.0
//! Floating-point instructions through `Cpu::step`: operand routing, the
//! status register, enabled exceptions, and the memory formats. The
//! arithmetic itself is tested in `top-softfloat`.
#![allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "register words and exponents are cut to size on purpose"
)]

use top_ppc::exception::program;
use top_ppc::fpu::{narrow_bits, widen_bits};
use top_ppc::reg::{fpscr as f, msr};
use top_ppc::{Access, Bus, BusFault, Cpu, Exception, ProgramCause, Size, Step};

const ONE: u64 = 0x3FF0_0000_0000_0000;
const TWO: u64 = 0x4000_0000_0000_0000;
const THREE: u64 = 0x4008_0000_0000_0000;
const INF: u64 = 0x7FF0_0000_0000_0000;
const QNAN: u64 = 0x7FF8_0000_0000_0000;
const SNAN: u64 = 0x7FF0_0000_2000_0000;
const SIGN: u64 = 1 << 63;
const OLD: u64 = 0x1234_5678_9ABC_DEF0;

/// 256 bytes repeated through the address space; code at 0, data above it.
struct Ram([u8; 256]);

impl Bus for Ram {
    fn read(&mut self, address: u32, size: Size, _: Access) -> Result<u64, BusFault> {
        let at = address as usize % 256;
        let bytes = &self.0[at..at + size.bytes() as usize];
        Ok(bytes.iter().fold(0, |v, &b| v << 8 | u64::from(b)))
    }

    fn write(&mut self, address: u32, size: Size, value: u64) -> Result<(), BusFault> {
        let (at, len) = (address as usize % 256, size.bytes() as usize);
        self.0[at..at + len].copy_from_slice(&value.to_be_bytes()[8 - len..]);
        Ok(())
    }
}

/// `frD` = 3, `frA` = 4, `frB` = 5, `frC` = 6.
fn arithmetic(opcode: u32, extended: u32) -> u32 {
    opcode << 26 | 3 << 21 | 4 << 16 | 5 << 11 | 6 << 6 | extended << 1
}

/// Opcode 63 with a ten-bit extended opcode.
fn status(d: u32, a: u32, b: u32, extended: u32) -> u32 {
    63 << 26 | d << 21 | a << 16 | b << 11 | extended << 1
}

struct Machine {
    cpu: Cpu,
    ram: Ram,
}

impl Machine {
    fn new(fpscr: u32) -> Self {
        let mut cpu = Cpu::new(0);
        cpu.reg.set_msr(cpu.reg.msr | msr::FP);
        cpu.reg.fpscr = fpscr;
        cpu.reg.fpr[3] = OLD;
        Self {
            cpu,
            ram: Ram([0; 256]),
        }
    }

    fn operands(mut self, a: u64, b: u64, c: u64) -> Self {
        self.cpu.reg.fpr[4..7].copy_from_slice(&[a, b, c]);
        self
    }

    fn step(&mut self, word: u32) -> Step {
        let pc = self.cpu.reg.pc;
        self.ram
            .write(pc, Size::Word, u64::from(word))
            .expect("RAM");
        self.cpu.run_instruction(&mut self.ram)
    }

    fn run(&mut self, word: u32) {
        let step = self.step(word);
        assert!(matches!(step, Step::Executed(_)), "{word:08x}: {step:?}");
    }
}

/// Result and status of one arithmetic instruction.
fn result(opcode: u32, extended: u32, fpscr: u32, operands: [u64; 3]) -> (u64, u32) {
    let [a, b, c] = operands;
    let mut m = Machine::new(fpscr).operands(a, b, c);
    m.run(arithmetic(opcode, extended));
    (m.cpu.reg.fpr[3], m.cpu.reg.fpscr)
}

const NORMAL: u32 = 0b00100 << 12;
const MINUS_NORMAL: u32 = 0b01000 << 12;

#[test]
fn operands_reach_their_places() {
    let abc = [THREE, ONE, TWO];
    let expected = [
        (21, 4.0),  // fadd: a + b
        (20, 2.0),  // fsub: a - b
        (18, 3.0),  // fdiv: a / b
        (25, 6.0),  // fmul: a * c
        (29, 7.0),  // fmadd: a * c + b
        (28, 5.0),  // fmsub: a * c - b
        (31, -7.0), // fnmadd
        (30, -5.0), // fnmsub
    ];
    for (extended, value) in expected {
        let class = if value < 0.0 { MINUS_NORMAL } else { NORMAL };
        let value = f64::to_bits(value);
        assert_eq!(result(63, extended, 0, abc), (value, class), "{extended}");
        assert_eq!(result(59, extended, 0, abc), (value, class), "{extended}");
    }
}

#[test]
fn singles_round_once_from_double_operands() {
    let inexact = f::FX | f::XX | f::FI | NORMAL;
    // 1 + 2^-24 + 2^-60: just above the halfway point of a single.
    let above_half = 0x3E70_0000_0010_0000;
    let up = (0x3FF0_0000_2000_0000, inexact | f::FR);
    assert_eq!(result(59, 21, 0, [ONE, above_half, 0]), up);
    // Exactly halfway goes to the even neighbour, or up when told to.
    let half = 0x3E70_0000_0000_0000;
    assert_eq!(result(59, 21, 0, [ONE, half, 0]), (ONE, inexact));
    let (value, fpscr) = result(59, 21, 2, [ONE, half, 0]);
    assert_eq!((value, fpscr), (up.0, up.1 | 2));
    assert_eq!(result(59, 21, 1, [ONE, half, 0]), (ONE, inexact | 1));
    assert_eq!(result(59, 21, 3, [ONE, half, 0]), (ONE, inexact | 3));
    // frsp of the smallest denormal single: the class is that of a single.
    let tiny = 0x36A0_0000_0000_0000;
    let mut m = Machine::new(0).operands(0, tiny, 0);
    m.run(status(3, 0, 5, 12));
    assert_eq!(m.cpu.reg.fpr[3], tiny);
    assert_eq!(m.cpu.reg.fpscr, 0b10100 << 12);
}

#[test]
fn invalid_operations_name_their_reason() {
    let nan = 0b10001 << 12;
    let cases = [
        (21, [INF, INF | SIGN, 0], f::VXISI),
        (18, [INF, INF, 0], f::VXIDI),
        (18, [0, 0, 0], f::VXZDZ),
        (25, [INF, 0, 0], f::VXIMZ),
        (21, [ONE, SNAN, 0], f::VXSNAN),
    ];
    for (extended, operands, reason) in cases {
        let (value, fpscr) = result(63, extended, 0, operands);
        let expected = if reason == f::VXSNAN {
            SNAN | 1 << 51
        } else {
            QNAN
        };
        assert_eq!(value, expected, "{reason:08x}");
        assert_eq!(fpscr, f::FX | f::VX | reason | nan);
        // Enabled: the target and its class stay, FEX appears.
        let old = f::VE | NORMAL | f::FI | f::FR;
        let (value, fpscr) = result(63, extended, old, operands);
        assert_eq!(value, OLD);
        assert_eq!(
            fpscr,
            f::FX | f::FEX | f::VX | reason | f::VE | NORMAL,
            "{reason:08x}"
        );
    }
}

#[test]
fn negated_forms_keep_the_sign_of_a_nan() {
    for extended in [30, 31] {
        assert_eq!(result(63, extended, 0, [ONE, QNAN, ONE]).0, QNAN);
        assert_eq!(result(63, extended, 0, [INF, 0, 0]).0, QNAN);
    }
    assert_eq!(result(63, 28, 0, [ONE, QNAN, ONE]).0, QNAN);
}

#[test]
fn division_by_zero() {
    let (value, fpscr) = result(63, 18, 0, [ONE | SIGN, 0, 0]);
    assert_eq!(value, INF | SIGN);
    assert_eq!(fpscr, f::FX | f::ZX | 0b01001 << 12);
    let (value, fpscr) = result(63, 18, f::ZE, [ONE, 0, 0]);
    assert_eq!(value, OLD);
    assert_eq!(fpscr, f::FX | f::FEX | f::ZX | f::ZE);
}

#[test]
fn enabled_overflow_and_underflow_wrap_the_exponent() {
    let power = |n: i64| ((n + 1023) as u64) << 52;
    let big = power(1000);
    let (value, fpscr) = result(63, 25, 0, [big, 0, big]);
    assert_eq!(value, INF);
    assert_eq!(
        fpscr & (f::OX | f::XX | f::FI | f::FEX),
        f::OX | f::XX | f::FI
    );
    let (value, fpscr) = result(63, 25, f::OE, [big, 0, big]);
    assert_eq!(value, power(2000 - 1536));
    assert_eq!(fpscr, f::FX | f::FEX | f::OX | f::OE | NORMAL);
    let small = power(-1000);
    let (value, fpscr) = result(63, 25, f::UE, [small, 0, small]);
    assert_eq!(value, power(1536 - 2000));
    assert_eq!(fpscr, f::FX | f::FEX | f::UX | f::UE | NORMAL);
    // A single wraps by 192.
    let (value, _) = result(59, 25, f::OE, [power(100), 0, power(100)]);
    assert_eq!(value, power(200 - 192));
}

#[test]
fn enabled_conditions_raise_the_program_exception() {
    let divide = arithmetic(63, 18);
    let mut m = Machine::new(f::ZE).operands(ONE, 0, 0);
    // Both FE bits clear: nothing is taken.
    m.run(divide);
    for mode in [msr::FE0, msr::FE1] {
        let mut m = Machine::new(f::ZE).operands(ONE, 0, 0);
        m.cpu.reg.set_msr(m.cpu.reg.msr | mode);
        let pc = m.cpu.reg.pc;
        let cause = Exception::Program(ProgramCause::FloatingPoint);
        assert_eq!(m.step(divide), Step::Exception(cause));
        assert_eq!(m.cpu.reg.srr0, pc);
        assert_ne!(m.cpu.reg.srr1 & program::FLOATING_POINT, 0);
    }
}

#[test]
fn without_the_enable_bit_the_unit_is_unavailable() {
    for word in [arithmetic(63, 21), 0xC860_0080, status(3, 0, 0, 583)] {
        let mut m = Machine::new(0);
        m.cpu.reg.set_msr(m.cpu.reg.msr & !msr::FP);
        assert_eq!(m.step(word), Step::Exception(Exception::FpUnavailable));
    }
}

#[test]
fn conversions_to_integer_saturate() {
    let cases = [
        (f64::to_bits(2.5), 2, 2),
        (f64::to_bits(-3.5), 0xFFFF_FFFC, 0xFFFF_FFFD),
        (f64::to_bits(2_147_483_648.0), 0x7FFF_FFFF, 0x7FFF_FFFF),
        (f64::to_bits(-2_147_483_648.0), 0x8000_0000, 0x8000_0000),
        (INF | SIGN, 0x8000_0000, 0x8000_0000),
        (QNAN, 0x8000_0000, 0x8000_0000),
    ];
    for (operand, nearest, truncated) in cases {
        for (extended, expected) in [(14, nearest), (15, truncated)] {
            let mut m = Machine::new(0).operands(0, operand, 0);
            m.run(status(3, 0, 5, extended));
            let value = 0xFFF8_0000_0000_0000 | expected;
            assert_eq!(m.cpu.reg.fpr[3], value, "{operand:016x}");
        }
    }
    let mut m = Machine::new(f::VE).operands(0, SNAN, 0);
    m.run(status(3, 0, 5, 14));
    assert_eq!(m.cpu.reg.fpr[3], OLD);
    let both = f::VXSNAN | f::VXCVI;
    assert_eq!(m.cpu.reg.fpscr, f::FX | f::FEX | f::VX | both | f::VE);
}

#[test]
fn compares_write_both_condition_fields() {
    let quiet = f::FX | f::VX | f::VXVC;
    let signalling = f::FX | f::VX | f::VXSNAN;
    let cases = [
        (ONE, TWO, 8, 0, 0),
        (TWO, ONE, 4, 0, 0),
        (SIGN, 0, 2, 0, 0),
        (ONE, QNAN, 1, 0, quiet),
        (SNAN, ONE, 1, signalling, signalling | f::VXVC),
    ];
    for (a, b, field, unordered, ordered) in cases {
        for (extended, flags) in [(0, unordered), (32, ordered)] {
            let mut m = Machine::new(0).operands(a, b, 0);
            m.run(status(6 << 2, 4, 5, extended));
            assert_eq!(m.cpu.reg.cr, field << 4, "cr6");
            assert_eq!(m.cpu.reg.fpscr, flags | field << 12);
        }
    }
    // With invalid operations enabled, a signalling NaN hides VXVC.
    let mut m = Machine::new(f::VE).operands(SNAN, ONE, 0);
    m.run(status(0, 4, 5, 32));
    let expected = signalling | f::FEX | f::VE | 1 << 12;
    assert_eq!(m.cpu.reg.fpscr, expected);
}

#[test]
fn sign_moves_and_select_do_not_touch_the_status() {
    let old = f::FI | NORMAL;
    for (extended, expected) in [
        (72, SNAN | SIGN),
        (40, SNAN),
        (264, SNAN),
        (136, SNAN | SIGN),
    ] {
        let mut m = Machine::new(old).operands(0, SNAN | SIGN, 0);
        m.run(status(3, 0, 5, extended));
        assert_eq!((m.cpu.reg.fpr[3], m.cpu.reg.fpscr), (expected, old));
    }
    // fsel: c when a >= 0, negative zero included; b otherwise and for NaN.
    for (a, expected) in [(ONE, THREE), (SIGN, THREE), (ONE | SIGN, TWO), (QNAN, TWO)] {
        assert_eq!(result(63, 23, old, [a, TWO, THREE]), (expected, old));
    }
}

#[test]
fn status_register_moves() {
    let mut m = Machine::new(0);
    // mtfsb1 XX: the exception bit raises FX; the enable then raises FEX.
    m.run(status(6, 0, 0, 38));
    assert_eq!(m.cpu.reg.fpscr, f::XX | f::FX);
    m.run(status(28, 0, 0, 38));
    assert_eq!(m.cpu.reg.fpscr, f::XX | f::FX | f::XE | f::FEX);
    // The summaries cannot be written.
    m.run(status(1, 0, 0, 70));
    assert_ne!(m.cpu.reg.fpscr & f::FEX, 0);
    // mffs. copies the register and puts its first field in CR1.
    m.run(status(3, 0, 0, 583) | 1);
    let copy = 0xFFF8_0000_0000_0000 | u64::from(m.cpu.reg.fpscr);
    assert_eq!(m.cpu.reg.fpr[3], copy);
    assert_eq!(m.cpu.reg.cr, 0b1100 << 24);
    // mcrfs cr0,1 copies UX ZX XX VXSNAN and clears them; FX stays.
    m.run(status(0, 1 << 2, 0, 64));
    assert_eq!(m.cpu.reg.cr >> 28, 0b0010);
    assert_eq!(m.cpu.reg.fpscr, f::FX | f::XE);
    // mtfsf writes the selected fields only and ignores FEX and VX.
    m.cpu.reg.fpr[5] = 0xFFFF_FFFF;
    m.run(63 << 26 | 0x81 << 17 | 5 << 11 | 711 << 1);
    assert_eq!(m.cpu.reg.fpscr, f::FX | f::OX | f::XE | f::NI | f::RN);
    // mtfsfi 7,1
    m.run(status(7 << 2, 0, 1 << 1, 134));
    assert_eq!(m.cpu.reg.fpscr, f::FX | f::OX | 1);
}

#[test]
fn memory_formats() {
    let pairs = [
        (0x3F80_0000, ONE),
        (0x8000_0000, SIGN),
        (0xFF80_0000, INF | SIGN),
        // A signalling NaN stays one.
        (0x7F80_0001, SNAN),
        (0x0000_0001, 0x36A0_0000_0000_0000),
        (0x007F_FFFF, 0x380F_FFFF_C000_0000),
        (0x0080_0000, 0x3810_0000_0000_0000),
    ];
    for (single, double) in pairs {
        assert_eq!(widen_bits(single), double, "{single:08x}");
        assert_eq!(narrow_bits(double), single, "{double:016x}");
    }
    // Stores cut bits off, they do not round.
    assert_eq!(narrow_bits(0x3FEF_FFFF_FFFF_FFFF), 0x3F7F_FFFF);
}

#[test]
fn loads_and_stores() {
    let mut m = Machine::new(0);
    m.cpu.reg.gpr[4] = 0x80;
    m.cpu.reg.gpr[5] = 0x10;
    m.cpu.reg.fpr[7] = THREE | 0x1234;
    m.run(0xDCE4_0008); // stfdu f7,8(r4)
    assert_eq!(m.cpu.reg.gpr[4], 0x88);
    assert_eq!(m.ram.0[0x88..0x90], (THREE | 0x1234).to_be_bytes());
    m.run(0xC904_0000); // lfd f8,0(r4)
    assert_eq!(m.cpu.reg.fpr[8], THREE | 0x1234);
    m.run(0x7CE4_2D2E); // stfsx f7,r4,r5
    assert_eq!(m.ram.0[0x98..0x9C], 0x4040_0000_u32.to_be_bytes());
    m.run(0x7D24_2C6E); // lfsux f9,r4,r5
    assert_eq!((m.cpu.reg.fpr[9], m.cpu.reg.gpr[4]), (THREE, 0x98));
    m.run(0x7CE4_2FAE); // stfiwx f7,r4,r5
    assert_eq!(m.ram.0[0xA8..0xAC], 0x1234_u32.to_be_bytes());
}

/// The special operands of the architecture, and its error bounds. The bits
/// of an ordinary result are not those of a 603 (U-5013).
#[test]
fn estimates() {
    const NAN: u32 = 0b10001 << 12;
    const ZERO: u32 = 0b00010 << 12;
    let zero_divide = f::FX | f::ZX;
    let infinity = 0b00101 << 12;
    let minus_infinity = 0b01001 << 12;
    let signalling = f::FX | f::VX | f::VXSNAN;
    let quiet = SNAN | 1 << 51;
    let both = [
        (0, INF, zero_divide | infinity),
        (SIGN, INF | SIGN, zero_divide | minus_infinity),
        (INF, 0, ZERO),
        (SNAN, quiet, signalling | NAN),
        (quiet, quiet, NAN),
        (ONE, ONE, NORMAL),
    ];
    for (operand, value, status) in both {
        for (opcode, extended) in [(59, 24), (63, 26)] {
            let got = result(opcode, extended, 0, [0, operand, 0]);
            assert_eq!(got, (value, status), "{opcode} {operand:x}");
        }
    }
    let minus_zero = 0b10010 << 12;
    let got = result(59, 24, 0, [0, INF | SIGN, 0]);
    assert_eq!(got, (SIGN, minus_zero));
    for negative in [INF | SIGN, ONE | SIGN] {
        let (value, status) = result(63, 26, 0, [0, negative, 0]);
        let expected = f::FX | f::VX | f::VXSQRT | NAN;
        assert_eq!((value & INF, status), (INF, expected));
    }
    // An enabled condition leaves the target alone.
    assert_eq!(result(59, 24, f::ZE, [0; 3]).0, OLD);
    assert_eq!(result(63, 26, f::VE, [0, ONE | SIGN, 0]).0, OLD);
    // Neither instruction reports an inexact result.
    for operand in [0.3_f64, 3.0, 1.9e-30, 7.7e30] {
        let operands = [0, operand.to_bits(), 0];
        let (value, status) = result(59, 24, 0, operands);
        assert!((f64::from_bits(value) * operand - 1.0).abs() <= 1.0 / 256.0);
        assert_eq!(status, NORMAL);
        let (value, status) = result(63, 26, 0, operands);
        assert!((f64::from_bits(value) * operand.sqrt() - 1.0).abs() <= 1.0 / 32.0);
        assert_eq!(status, NORMAL);
    }
}

/// `FPSCR[NI]`: a denormal result becomes a zero of the same sign.
#[test]
fn the_non_ieee_mode_has_no_denormal_results() {
    let power = |n: i64| ((n + 1023) as u64) << 52;
    let zero = 0b00010 << 12;
    let minus_zero = 0b10010 << 12;
    for (sign, class) in [(0, zero), (SIGN, minus_zero)] {
        // Double: 2^-1000 * 2^-40. Single: 2^-100 * 2^-30.
        for (opcode, a, c) in [(63, -1000, -40), (59, -100, -30)] {
            let operands = [power(a) | sign, 0, power(c)];
            let (value, fpscr) = result(opcode, 25, f::NI, operands);
            assert_eq!(value, sign);
            assert_eq!(fpscr & f::FPRF, class);
            let (value, _) = result(opcode, 25, 0, operands);
            assert_ne!(value, sign);
        }
    }
    // Normal results are not touched.
    assert_eq!(result(63, 21, f::NI, [ONE, ONE, 0]).0, TWO);
}
