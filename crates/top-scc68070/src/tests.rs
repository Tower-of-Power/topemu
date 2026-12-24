// SPDX-License-Identifier: MPL-2.0
//! Tests against the register map, the frame map and the time tables quoted
//! in the module headers, and against the M68000 family encodings.

extern crate std;

use std::vec::Vec;

use crate::decode::{self, BitOp, LogicTarget, Op, ShiftKind, Size, decode};
use crate::frame::{self, LongFrame, Return};
use crate::interrupts::{Interrupts, PriorityRegister, Source};
use crate::map::{I2cRegister, Register, TimerRegister, UartRegister, is_on_chip};
use crate::timing::{self, EaMode};
use crate::{Peripherals, Registers, SR_MASK, dma, i2c, mmu, serial, timer};

const LIR: u32 = 0x8000_1001;
const USR: u32 = 0x8000_2013;
const TSR: u32 = 0x8000_2020;
const PICR1: u32 = 0x8000_2045;
const DMA1: u32 = 0x8000_4000;
const DMA2: u32 = 0x8000_4040;
const MMU: u32 = 0x8000_8000;

#[test]
fn reset_state_is_supervisor_with_interrupts_masked() {
    let registers = Registers::after_reset(0x1000, 0x0040_0100);
    assert!(registers.supervisor());
    assert_eq!(registers.interrupt_mask(), 7);
    assert_eq!(registers.sp(), 0x1000);
    assert_eq!(registers.sr, 0x2700);
}

#[test]
fn status_register_keeps_the_implemented_bits() {
    let mut registers = Registers {
        usp: 0x55,
        ..Registers::POWER_ON
    };
    registers.set_sr(0xffff);
    assert_eq!(registers.sr, 0xa71f);
    registers.set_sr(!SR_MASK);
    assert_eq!(registers.sr, 0);
    assert_eq!(registers.sp(), 0x55);
}

#[test]
fn on_chip_space_needs_supervisor_and_bits_31_30() {
    assert!(is_on_chip(0x8000_2020, true));
    assert!(is_on_chip(0xbfff_ffff, true));
    assert!(!is_on_chip(0x8000_2020, false));
    assert!(!is_on_chip(0xc000_0000, true));
    assert!(!is_on_chip(0x0040_0000, true));
}

#[test]
fn register_addresses() {
    let cases = [
        (0x1001, Register::Lir),
        (0x2009, Register::I2c(I2cRegister::ClockControl)),
        (0x201b, Register::Uart(UartRegister::ReceiveHolding)),
        (0x2023, Register::Timer(TimerRegister::Reload { low: true })),
        (
            0x2024,
            Register::Timer(TimerRegister::Counter {
                timer: 0,
                low: false,
            }),
        ),
        (
            0x2029,
            Register::Timer(TimerRegister::Counter {
                timer: 2,
                low: true,
            }),
        ),
        (0x2045, Register::Picr1),
        (0x2047, Register::Picr2),
        (
            0x4047,
            Register::Dma {
                channel: 1,
                offset: 7,
            },
        ),
        (
            0x807d,
            Register::MmuDescriptor {
                index: 7,
                offset: 5,
            },
        ),
    ];
    for (low, register) in cases {
        assert_eq!(Register::decode(0x8000_0000 | low), Some(register));
    }
    for hole in [0x8000_1000, 0x8000_2046, 0x8000_8002, 0x8001_1001] {
        assert_eq!(Register::decode(hole), None, "{hole:X}");
    }
}

#[test]
fn short_frame_is_four_words() {
    let words = frame::short_frame(0x2700, 0x0012_3456, frame::VECTOR_TRAP_BASE);
    assert_eq!(words, [0x2700, 0x0012, 0x3456, 0x0080]);
    assert_eq!(words.len() * 2, frame::SHORT_FRAME_BYTES as usize);
    assert_eq!(Return::of(words[3]), Return::Short);
}

#[test]
fn long_frame_fields_sit_at_their_offsets() {
    let long = LongFrame {
        sr: 0x2015,
        pc: 0x0040_1234,
        vector: frame::VECTOR_BUS_ERROR,
        ssw: frame::SSW_DF | frame::SSW_RW | 5,
        movem_mask: 0x00ff,
        internal_a: [0xa1a2, 0xa3a4],
        write_data: 0x1122_3344,
        fault_address: 0x0055_6677,
        read_data: 0x8899_aabb,
        ir: 0x4e71,
        irc: 0x4e75,
        internal_b: 0xb1b2,
    };
    let words = long.words();
    assert_eq!(words.len() * 2, frame::LONG_FRAME_BYTES as usize);
    let at = |offset: u32| words[offset as usize / 2];
    let long_at = |offset: u32| (u32::from(at(offset)) << 16) | u32::from(at(offset + 2));
    assert_eq!(at(frame::OFFSET_SR), long.sr);
    assert_eq!(long_at(frame::OFFSET_PC), long.pc);
    assert_eq!(at(frame::OFFSET_FORMAT), 0xf008);
    assert_eq!(at(frame::OFFSET_SSW), long.ssw);
    assert_eq!(at(frame::OFFSET_MOVEM_MASK), long.movem_mask);
    assert_eq!(at(frame::OFFSET_INTERNAL_A), 0xa1a2);
    assert_eq!(long_at(frame::OFFSET_WRITE_DATA), long.write_data);
    assert_eq!(long_at(frame::OFFSET_FAULT_ADDRESS), long.fault_address);
    assert_eq!(long_at(frame::OFFSET_READ_DATA), long.read_data);
    assert_eq!(at(frame::OFFSET_IR), long.ir);
    assert_eq!(at(frame::OFFSET_IRC), long.irc);
    assert_eq!(at(frame::OFFSET_INTERNAL_B), 0xb1b2);
    assert!(long.reruns());
}

#[test]
fn only_formats_0_and_f_return() {
    for format in 0..16 {
        let word = frame::format_word(format, 0xff);
        assert_eq!(frame::format_of(word), format);
        assert_eq!(frame::vector_of(word), 0xff);
        let expected = match format {
            0 => Return::Short,
            15 => Return::Long,
            _ => Return::FormatError,
        };
        assert_eq!(Return::of(word), expected);
    }
}

#[test]
fn interrupt_vectors_follow_the_level() {
    assert_eq!(
        (frame::on_chip_vector(1), frame::on_chip_vector(7)),
        (57, 63)
    );
    assert_eq!((frame::autovector(1), frame::autovector(7)), (25, 31));
}

#[test]
fn highest_level_wins_then_source_order() {
    let mut interrupts = Interrupts::RESET;
    for source in Source::ALL {
        interrupts.request(source);
    }
    assert_eq!(interrupts.highest([0, 0]), None);
    interrupts.write(PriorityRegister::Picr1, 0x33);
    assert_eq!(interrupts.highest([3, 3]), Some((3, Source::Timer)));
    interrupts.write(PriorityRegister::Picr2, 0x45);
    assert_eq!(interrupts.highest([3, 3]), Some((5, Source::UartTransmit)));
    assert_eq!(interrupts.highest([6, 6]), Some((6, Source::Dma1)));
}

#[test]
fn priority_register_reset_bits_clear_one_latch_and_read_zero() {
    let mut interrupts = Interrupts::RESET;
    interrupts.request(Source::Int1);
    interrupts.request(Source::Int2);
    interrupts.write(PriorityRegister::Lir, 0x80 | 0x20 | 0x01);
    assert_eq!(interrupts.read(PriorityRegister::Lir), 0x21);
    assert_eq!(interrupts.highest([0; 2]), Some((1, Source::Int2)));
    interrupts.write(PriorityRegister::Lir, 0x29);
    assert_eq!(interrupts.highest([0; 2]), None);
}

#[test]
fn timer_0_reloads_on_overflow_and_requests_its_level() {
    let mut chip = Peripherals::reset();
    for (offset, value) in [
        (0x2022, 0xff),
        (0x2023, 0xfe),
        (0x2024, 0xff),
        (0x2025, 0xff),
    ] {
        assert!(chip.write(0x8000_0000 | offset, value));
    }
    assert!(chip.write(PICR1, 0x04));
    assert_eq!(chip.pending_interrupt(), None);
    chip.tick_timer();
    assert_eq!(chip.peek(TSR), Some(timer::TSR_T0_OVERFLOW));
    assert_eq!(chip.peek(0x8000_2025), Some(0xfe));
    assert_eq!(chip.pending_interrupt(), Some((4, Source::Timer)));
    // The flag is cleared by writing 1, then the latch by the reset bit.
    assert!(chip.write(TSR, timer::TSR_T0_OVERFLOW));
    assert_eq!(chip.peek(TSR), Some(0));
    assert!(chip.write(PICR1, 0x0c));
    assert_eq!(chip.pending_interrupt(), None);
}

#[test]
fn fixed_one_bits_of_the_serial_registers() {
    let chip = Peripherals::reset();
    for (low, ones) in [
        (0x2009, i2c::ICCR_ONES),
        (0x2011, serial::UMR_ONES),
        (0x2015, serial::UCSR_ONES),
        (0x2017, serial::UCR_ONES),
    ] {
        assert_eq!(chip.peek(0x8000_0000 | low), Some(ones), "{low:X}");
    }
    assert_eq!(chip.peek(USR).map(|v| v & serial::USR_ONES), Some(0x02));
}

#[test]
fn i2c_data_access_releases_the_interrupt() {
    let mut chip = Peripherals::reset();
    assert!(chip.write(0x8000_2007, i2c::ICR_ENABLE));
    assert!(!chip.i2c.interrupt());
    assert!(chip.write(0x8000_2005, i2c::ISR_ADDRESSED));
    assert!(chip.i2c.interrupt());
    chip.read(0x8000_2001);
    assert_eq!(chip.peek(0x8000_2005), Some(i2c::ISR_PENDING_N));
}

#[test]
fn dma_registers_are_24_bit_and_big_endian() {
    let mut chip = Peripherals::reset();
    for (offset, value) in (0x0c_u32..).zip([0xff, 0x12, 0x34, 0x56]) {
        assert!(chip.write(DMA1 + offset, value));
        assert!(chip.write(DMA2 + offset + 8, value));
    }
    assert_eq!(chip.dma[0].memory_address(), 0x0012_3456);
    assert_eq!(chip.dma[1].device_address(), 0x0012_3456);
    // Channel 1 has no device address: reserved bytes read all ones.
    assert_eq!(chip.peek(DMA1 + 0x15), Some(0xff));
    assert_eq!(chip.peek(DMA2 + 0x15), Some(0x12));
    assert_eq!(chip.peek(DMA1 + 0x2d), Some(0));
    assert_eq!(chip.peek(DMA2 + 0x2d), Some(1));
}

#[test]
fn dma_level_needs_the_enable_bit() {
    let mut chip = Peripherals::reset();
    assert!(chip.write(DMA1 + 7, 0x05));
    assert_eq!(chip.dma[0].interrupt_level(), 0);
    assert!(chip.write(DMA1 + 7, dma::CCR_INTERRUPT_ENABLE | 0x05));
    assert_eq!(chip.dma[0].interrupt_level(), 5);
}

#[test]
fn mmu_descriptors_and_control() {
    let mut chip = Peripherals::reset();
    for (offset, value) in (0x48_u32..).zip([0x11, 0x22, 0x33, 0x44, 0x55, 0x66, 0x77, 0x88]) {
        assert!(chip.write(MMU + offset, value));
    }
    let segment = chip.mmu.segment(1);
    assert_eq!(
        (
            segment.attributes,
            segment.length,
            segment.number,
            segment.base
        ),
        (0x1000, 0x0344, 0x66, 0x3788)
    );
    assert!(chip.write(MMU, 0xff));
    assert_eq!(chip.peek(MMU), Some(0));
    assert!(chip.write(MMU + 1, mmu::MCR_ENABLE));
    assert!(chip.mmu.enabled());
}

#[test]
fn reads_without_a_register() {
    let mut chip = Peripherals::reset();
    assert_eq!(chip.read(0x8000_3000), None);
    assert!(!chip.write(0x8000_3000, 0));
    assert_eq!(chip.peek(LIR), Some(0));
}

#[test]
fn clock_dividers_agree() {
    assert_eq!(
        timing::OSC_PER_TIMER_TICK,
        timing::OSC_PER_CPU_CLOCK * timing::CPU_CLOCKS_PER_TIMER_TICK
    );
    // One video line of 1920 oscillator periods.
    assert_eq!(1920 / timing::OSC_PER_CPU_CLOCK, 960);
    assert_eq!(1920 % timing::OSC_PER_TIMER_TICK, 0);
    // 4.9152 MHz over the divisors gives 75 to 19200 baud.
    assert_eq!(serial::UART_DIVISORS.map(|d| 4_915_200 / d)[0], 75);
    assert_eq!(serial::UART_DIVISORS.map(|d| 4_915_200 / d)[7], 19_200);
}

#[test]
fn effective_address_times() {
    let modes = [
        (EaMode::Indirect, 4, 8),
        (EaMode::PostIncrement, 4, 8),
        (EaMode::PreDecrement, 7, 11),
        (EaMode::Displacement, 11, 15),
        (EaMode::Indexed, 14, 18),
        (EaMode::AbsoluteShort, 8, 12),
        (EaMode::AbsoluteLong, 12, 16),
        (EaMode::Immediate, 4, 8),
    ];
    for (mode, word, long) in modes {
        assert_eq!(
            (mode.clocks(false), mode.clocks(true)),
            (word, long),
            "{mode:?}"
        );
    }
    assert_eq!(timing::register_shift(8), 37);
}

/// Operation words with their published encodings.
const ENCODINGS: &[(u16, Op)] = {
    use Size::{Byte, Long, Word};
    &[
        (0x003c, Op::Ori(LogicTarget::Ccr)),
        (0x027c, Op::Andi(LogicTarget::Sr)),
        (0x0a00, Op::Eori(LogicTarget::Operand(Byte))),
        (0x0440, Op::Subi(Word)),
        (0x0680, Op::Addi(Long)),
        (0x0c40, Op::Cmpi(Word)),
        (
            0x0108,
            Op::Movep {
                long: false,
                to_memory: false,
            },
        ),
        (
            0x01c8,
            Op::Movep {
                long: true,
                to_memory: true,
            },
        ),
        (
            0x0300,
            Op::Bit {
                op: BitOp::Test,
                dynamic: true,
            },
        ),
        (
            0x08c0,
            Op::Bit {
                op: BitOp::Set,
                dynamic: false,
            },
        ),
        (0x1200, Op::Move(Byte)),
        (0x2040, Op::Movea(Long)),
        (0x3040, Op::Movea(Word)),
        (0x1040, Op::Illegal),
        (0x40c0, Op::MoveFromSr),
        (0x44c0, Op::MoveToCcr),
        (0x46fc, Op::MoveToSr),
        (0x4240, Op::Clr(Word)),
        (0x4800, Op::Nbcd),
        (0x4840, Op::Swap),
        (0x4850, Op::Pea),
        (0x4880, Op::Ext { long: false }),
        (0x48c0, Op::Ext { long: true }),
        (
            0x48e7,
            Op::Movem {
                long: true,
                to_memory: true,
            },
        ),
        (
            0x4cdf,
            Op::Movem {
                long: true,
                to_memory: false,
            },
        ),
        (
            0x4c9f,
            Op::Movem {
                long: false,
                to_memory: false,
            },
        ),
        (0x4ac0, Op::Tas),
        (0x4afc, Op::Illegal),
        (0x4a80, Op::Tst(Long)),
        (0x4e4f, Op::Trap),
        (0x4e56, Op::Link),
        (0x4e5e, Op::Unlk),
        (0x4e60, Op::MoveUsp { to_usp: true }),
        (0x4e68, Op::MoveUsp { to_usp: false }),
        (0x4e70, Op::Reset),
        (0x4e71, Op::Nop),
        (0x4e72, Op::Stop),
        (0x4e73, Op::Rte),
        (0x4e75, Op::Rts),
        (0x4e76, Op::Trapv),
        (0x4e77, Op::Rtr),
        (0x4e90, Op::Jsr),
        (0x4ed0, Op::Jmp),
        (0x4180, Op::Chk),
        (0x41d0, Op::Lea),
        (0x5240, Op::Addq(Word)),
        (0x5388, Op::Subq(Long)),
        (0x50c0, Op::Scc),
        (0x51c8, Op::Dbcc),
        (0x6000, Op::Bra),
        (0x6100, Op::Bsr),
        (0x66fe, Op::Bcc),
        (0x7001, Op::Moveq),
        (0x7101, Op::Illegal),
        (
            0x8001,
            Op::Or {
                size: Byte,
                to_memory: false,
            },
        ),
        (0x80c1, Op::Divu),
        (0x81c1, Op::Divs),
        (0x8101, Op::Sbcd),
        (
            0x9050,
            Op::Sub {
                size: Word,
                to_memory: false,
            },
        ),
        (0x9141, Op::Subx(Word)),
        (0x91c8, Op::Suba { long: true }),
        (0xb041, Op::Cmp(Word)),
        (0xb0c1, Op::Cmpa { long: false }),
        (0xb148, Op::Cmpm(Word)),
        (0xb140, Op::Eor(Word)),
        (0xc0c1, Op::Mulu),
        (0xc1c1, Op::Muls),
        (0xc101, Op::Abcd),
        (0xc141, Op::Exg),
        (0xc149, Op::Exg),
        (0xc189, Op::Exg),
        (
            0xc150,
            Op::And {
                size: Word,
                to_memory: true,
            },
        ),
        (0xd181, Op::Addx(Long)),
        (0xd0c0, Op::Adda { long: false }),
        (
            0xd190,
            Op::Add {
                size: Long,
                to_memory: true,
            },
        ),
        (
            0xe348,
            Op::Shift {
                kind: ShiftKind::Logical,
                left: true,
                size: Word,
                count_in_register: false,
            },
        ),
        (
            0xe2b8,
            Op::Shift {
                kind: ShiftKind::Rotate,
                left: false,
                size: Long,
                count_in_register: true,
            },
        ),
        (
            0xe1d0,
            Op::ShiftMemory {
                kind: ShiftKind::Arithmetic,
                left: true,
            },
        ),
        (
            0xe4d0,
            Op::ShiftMemory {
                kind: ShiftKind::RotateExtend,
                left: false,
            },
        ),
        (0xa000, Op::LineA),
        (0xffff, Op::LineF),
    ]
};

#[test]
fn known_encodings() {
    for &(word, op) in ENCODINGS {
        assert_eq!(decode(word), op, "{word:04X}");
    }
}

#[test]
fn mc68010_words_are_illegal() {
    for word in [0x42c0, 0x4e74, 0x4e7a, 0x4e7b, 0x0e00, 0x0e40, 0x0e80] {
        assert_eq!(decode(word), Op::Illegal, "{word:04X}");
    }
}

#[test]
fn field_readers() {
    assert_eq!(decode::move_destination(0x23c8), (7, 1));
    assert_eq!(
        (decode::ea_mode(0x4e75), decode::ea_register(0x4e75)),
        (6, 5)
    );
    assert_eq!(
        (decode::register9(0x5e40), decode::condition(0x66fe)),
        (7, 6)
    );
    assert_eq!(
        [Size::Byte, Size::Word, Size::Long].map(Size::bytes),
        [1, 2, 4]
    );
}

/// Every constant of `timing` that is a row of the transcribed tables.
#[test]
fn times_are_those_of_the_transcribed_tables() {
    let table = include_str!("../../../docs/specs/cdi/scc68070-clocks.tsv");
    // Clocks, and clocks for each shift step.
    let row = |instr: &str, size: &str, form: &str| -> (u32, u32) {
        let mut rows = table
            .lines()
            .filter(|line| !line.starts_with('#'))
            .map(|line| line.split('\t').collect::<Vec<_>>())
            .filter(|cols| cols[1..4] == [instr, size, form]);
        let cols = rows
            .next()
            .unwrap_or_else(|| panic!("no row {instr} {size} {form}"));
        assert!(rows.next().is_none(), "two rows {instr} {size} {form}");
        (cols[4].parse().unwrap(), cols[5].parse().unwrap())
    };
    for (mode, form) in [
        (EaMode::Indirect, "(An)"),
        (EaMode::PostIncrement, "(An)+"),
        (EaMode::PreDecrement, "-(An)"),
        (EaMode::Displacement, "d(An)"),
        (EaMode::Displacement, "d(PC)"),
        (EaMode::Indexed, "d(An,Xi)"),
        (EaMode::Indexed, "d(PC,Xi)"),
        (EaMode::AbsoluteShort, "xxx.S"),
        (EaMode::AbsoluteLong, "xxx.L"),
        (EaMode::Immediate, "#xxx"),
    ] {
        assert_eq!(mode.clocks(false), row("<ea>", "BW", form).0, "{form}");
        assert_eq!(mode.clocks(true), row("<ea>", "L", form).0, "{form}");
    }
    for (clocks, instr, size, form) in [
        (timing::SIMPLE_REGISTER, "NOP", "-", "-"),
        (timing::SIMPLE_REGISTER, "MOVE", "BW", "Rn,Rn"),
        (timing::SIMPLE_REGISTER, "ADD", "BW", "<ea>,Dn"),
        (timing::ADD_TO_MEMORY_WORD, "ADD", "BW", "Dn,M"),
        (timing::ADD_TO_MEMORY_LONG, "ADD", "L", "Dn,M"),
        (timing::MOVE_FROM_SR_REGISTER, "MOVE", "W", "SR,Rn"),
        (timing::MOVE_FROM_SR_MEMORY, "MOVE", "W", "SR,M"),
        (timing::MULTIPLY, "MULU", "W", "<ea>,Dn"),
        (timing::MULTIPLY, "MULS", "W", "<ea>,Dn"),
        (timing::DIVU, "DIVU", "W", "<ea>,Dn"),
        (timing::DIVS_MAX, "DIVS", "W", "<ea>,Dn"),
        (timing::BCC_BYTE, "Bcc", "B", "taken"),
        (timing::BCC_BYTE, "Bcc", "B", "not-taken"),
        (timing::BCC_WORD, "Bcc", "W", "taken"),
        (timing::BCC_WORD, "Bcc", "W", "not-taken"),
        (timing::DBCC_CONDITION_TRUE, "DBcc", "W", "cc-true"),
        (timing::DBCC_LOOP, "DBcc", "W", "cc-false,taken"),
        (timing::DBCC_EXPIRED, "DBcc", "W", "cc-false,not-taken"),
        (timing::RTS, "RTS", "-", "-"),
        (timing::RTE_SHORT, "RTE", "-", "short"),
        (timing::RTE_LONG, "RTE", "-", "long,no-rerun"),
        (timing::RTE_LONG_RERUN, "RTE", "-", "long,rerun"),
        (timing::RTE_LONG_RERUN_TAS, "RTE", "-", "long,TAS"),
        (timing::RESET_INSTRUCTION, "RESET", "-", "-"),
        (timing::EXCEPTION_INTERRUPT, "exception", "-", "interrupt"),
        (timing::EXCEPTION_TRAP, "exception", "-", "trap"),
        (
            timing::EXCEPTION_ILLEGAL_PRIVILEGE_TRACE,
            "exception",
            "-",
            "illegal",
        ),
        (
            timing::EXCEPTION_ILLEGAL_PRIVILEGE_TRACE,
            "exception",
            "-",
            "privilege",
        ),
        (
            timing::EXCEPTION_ILLEGAL_PRIVILEGE_TRACE,
            "exception",
            "-",
            "trace",
        ),
        (
            timing::EXCEPTION_ADDRESS_ERROR,
            "exception",
            "-",
            "address-error",
        ),
        (
            timing::EXCEPTION_ZERO_DIVIDE,
            "exception",
            "-",
            "divide-by-zero",
        ),
        (timing::EXCEPTION_RESET_MAX, "exception", "-", "reset"),
    ] {
        assert_eq!(clocks, row(instr, size, form).0, "{instr} {size} {form}");
    }
    let (base, step) = row("ASR,ASL", "BW", "Dn");
    assert_eq!(timing::register_shift(0), base);
    assert_eq!(timing::register_shift(5), base + 5 * step);
}
