// SPDX-License-Identifier: MPL-2.0
//! Original synthetic programs. ISA expectations are single-source (MAME,
//! crate notes 1–6). Timing, invalid conversions and waits test the model
//! choices in notes 4 and 7.

extern crate std;

use super::*;
use top_state::file;

#[test]
fn standalone_layout_matches_shared_lock() {
    file::assert_locked_layout(Mb86233::CHUNK, Mb86233::VERSION, file::layout::<State>());
}

use std::{collections::VecDeque, vec::Vec};
use top_softfloat::Flags;
use top_state::{Pod, Put};

use Port::{Data, Io, Program, Register};
use Request::{Read, Write};

const A: u32 = 0x10;
const B: u32 = 0x13;
const D: u32 = 0x19;
const P: u32 = 0x1c;
const ONE: u32 = 0x3f80_0000;
const TWO: u32 = 0x4000_0000;
const THREE: u32 = 0x4040_0000;
const ALWAYS: u32 = 0x16;

fn literal(reg: u32, bits: u32) -> u32 {
    0x4000_0000 | reg << 24 | (bits & 0x00ff_ffff)
}

fn mov(form: u32, selector: u32, operand: u32) -> u32 {
    0x1c1c_0000 | form << 15 | selector << 9 | operand
}

fn copy(from: u32, to: u32) -> u32 {
    mov(6, to, from)
}

fn alu(code: u32) -> u32 {
    code << 21 | copy(A, 0x0f)
}

fn flow(condition: u32, kind: u32, target: u32) -> u32 {
    0xbc00_0000 | condition << 20 | kind << 17 | target
}

#[derive(Default, Clone, Debug, Eq, PartialEq)]
struct Board {
    program: Vec<u32>,
    input: VecDeque<(Port, u32)>,
    output: Vec<(Port, u32)>,
    blocked: Option<Request>,
    requests: Vec<Request>,
}

impl Board {
    fn new(program: &[u32]) -> Self {
        Self {
            program: program.to_vec(),
            ..Self::default()
        }
    }

    fn run(&mut self, chip: &mut Mb86233, instructions: usize) {
        for _ in 0..instructions {
            let mut outcome = chip.cycle(self);
            if outcome == Cycle::WritebackPending {
                assert_eq!(chip.cycle_debt(), 1);
                assert!(chip.state.valid());
                let count = self.requests.len();
                outcome = chip.cycle(self);
                assert_eq!(self.requests.len(), count);
            }
            assert_eq!(outcome, Cycle::Retired);
            assert_eq!(chip.cycle_debt(), 0);
            assert!(chip.state.valid());
        }
    }
}

impl Bus for Board {
    fn read(&mut self, port: Port) -> Option<u32> {
        self.requests.push(Read(port));
        if self.blocked == Some(Read(port)) {
            return None;
        }
        let value = self.peek(port)?;
        if !matches!(port, Program(_)) {
            self.input.pop_front();
        }
        Some(value)
    }

    fn write(&mut self, port: Port, value: u32) -> bool {
        self.requests.push(Write(port, value));
        if self.blocked == Some(Write(port, value)) {
            return false;
        }
        self.output.push((port, value));
        true
    }

    fn peek(&self, port: Port) -> Option<u32> {
        if let Program(pc) = port {
            self.program.get(usize::from(pc)).copied()
        } else {
            self.input
                .front()
                .filter(|(at, _)| *at == port)
                .map(|&(_, value)| value)
        }
    }
}

fn straight(program: &[u32]) -> Mb86233 {
    let mut chip = Mb86233::new();
    Board::new(program).run(&mut chip, program.len());
    chip
}

// Supply full-width values as program data, including all NaN payload bits.
fn calculate(op: u32, a: u32, b: u32, d: u32, mode: u32) -> Registers {
    let mut board = Board::new(&[
        mov(5, A, 5),
        mov(5, B, 6),
        mov(5, D, 7),
        0x360a_0000 | mode,
        alu(op),
        a,
        b,
        d,
    ]);
    let mut chip = Mb86233::new();
    board.run(&mut chip, 5);
    *chip.registers()
}

#[test]
fn reset_literals_fields_and_discard() {
    let mut chip = Mb86233::default();
    assert_eq!(chip.registers().status(), 0xf800_0003);
    assert_eq!(chip.registers().mode, 1);
    let mut board = Board::new(&[
        0x3980_0001,
        0x3a7f_ffff,
        0x3bff_fffe,
        literal(P, 0xff_ffff),
        0x3812_3456,
        literal(A + 1, 127),
        copy(A + 2, B),
        copy(A + 1, D),
        literal(A + 2, 0x12_3456),
        copy(A, 15),
        literal(8, 0x12_3456),
        literal(0x3c, 0xab_cdef),
    ]);
    board.run(&mut chip, 5);
    let r = chip.registers();
    assert_eq!(
        (r.a, r.b, r.d, r.p),
        (0xff80_0001, 0x007f_ffff, 0xffff_fffe, 0xff12_3456)
    );
    board.run(&mut chip, 3);
    let r = chip.registers();
    assert_eq!((r.a, r.b, r.d), (0xbf80_0001, 0xff80_0001, 127));
    board.run(&mut chip, 4);
    let r = chip.registers();
    assert_eq!((r.a, r.sp, r.mask), (0x3f92_3456, 0x3456, 0xcdef));
    chip.reset();
    assert_eq!(chip.state, State::power_on());
}

#[test]
fn integer_logic_wrapping_arithmetic_and_signed_shifts() {
    for (op, expected) in [(1, 2), (2, 7), (3, 5), (4, !6), (0x1a, 9), (0x1b, 3)] {
        assert_eq!(calculate(op, 3, 0, 6, 1).d, expected);
    }
    let wrap = calculate(0x1a, 1, 0, u32::MAX, 1);
    assert_eq!((wrap.d, wrap.status() & 0x0a), (0, 2));
    let negative = calculate(0x1b, 1, 0, 0, 1);
    assert_eq!((negative.d, negative.status() & 0x0a), (u32::MAX, 8));
    for (op, expected) in [(0x16, 0x3fff_ffff), (0x17, !7), (0x18, !0), (0x19, !7)] {
        let chip = straight(&[literal(0x1f, 2), literal(D, 0xff_fffe), alu(op)]);
        assert_eq!(chip.registers().d, expected);
    }
}

#[test]
fn binary32_arithmetic_compare_and_zero_flags() {
    for (op, expected) in [
        (6, 0x40a0_0000),
        (7, ONE),
        (0x10, 0x3fc0_0000),
        (0x11, 0xc040_0000),
        (0x13, THREE),
        (0x14, 0xbf80_0000),
    ] {
        assert_eq!(calculate(op, TWO, ONE, THREE, 1).d, expected);
    }
    let comparison = calculate(5, THREE, 0, ONE, 1);
    assert_eq!((comparison.d, comparison.status() & 0x0a), (ONE, 8));
    assert_eq!(calculate(0x0b, 0, 0, 0xbf80_0000, 1).d, ONE);
    for zero in [0, 0x8000_0000] {
        let negated = calculate(0x11, 0, 0, zero, 1);
        assert_eq!((negated.d, negated.status() & 0x0a), (0, 2));
        let compared = calculate(5, 0, 0, zero, 1);
        assert_eq!((compared.d, compared.status() & 0x0a), (zero, 2));
    }
}

#[test]
fn ieee_diagnostics_and_subnormals_are_deterministic() {
    for (op, d, a, expected, flags) in [
        (6, ONE, 0x3380_0000, ONE, Flags::INEXACT),
        (6, 1, 1, 2, Flags::NONE),
        (
            6,
            0x7f7f_ffff,
            0x7f7f_ffff,
            0x7f80_0000,
            Flags::OVERFLOW | Flags::INEXACT,
        ),
        (7, 0x7f80_0123, ONE, 0x7fc0_0123, Flags::INVALID),
        (0x10, ONE, 0x8000_0000, 0xff80_0000, Flags::DIVIDE_BY_ZERO),
        (0x10, 1, TWO, 0, Flags::UNDERFLOW | Flags::INEXACT),
        (0x10, 0x8000_0000, TWO, 0x8000_0000, Flags::NONE),
    ] {
        let r = calculate(op, a, 0, d, 1);
        assert_eq!((r.d, r.exceptions), (expected, flags.bits()));
    }
}

#[test]
fn conversion_modes_ties_neighbours_and_invalid_values() {
    for (mode, positive, negative) in [(1, 3, !2), (3, 3, !1), (5, 2, !2), (7, 2, !1)] {
        assert_eq!(calculate(15, 0, 0, 0x4020_0000, mode).d, positive);
        assert_eq!(calculate(15, 0, 0, 0xc020_0000, mode).d, negative);
    }
    for (bits, expected) in [
        (0x3eff_ffff, 0),
        (0x3f00_0000, 1),
        (0xbf00_0000, !0),
        (0x3f00_0001, 1),
        (0x401f_ffff, 2),
        (0x4020_0001, 3),
        (0x4aff_fffd, 0x007f_ffff),
    ] {
        assert_eq!(calculate(15, 0, 0, bits, 1).d, expected);
    }
    for bits in [
        0x7fc0_0000,
        0x7f80_0000,
        0xff80_0000,
        0x4f00_0000,
        0xcf00_0001,
    ] {
        let invalid = calculate(15, 0, 0, bits, 1);
        assert_eq!(
            (invalid.d, invalid.exceptions),
            (0x8000_0000, Flags::INVALID.bits())
        );
    }
    let min = calculate(15, 0, 0, 0xcf00_0000, 1);
    assert_eq!((min.d, min.exceptions), (0x8000_0000, 0));
    assert_eq!(calculate(14, 0, 0, !2, 1).d, 0xc040_0000);
    assert_eq!(calculate(14, 0, 0, 0x0100_0001, 1).d, 0x4b80_0000);
}

#[test]
fn mac_uses_old_product_and_separate_rounding() {
    let mut board = Board::new(&[
        mov(5, A, 8),
        mov(5, B, 9),
        mov(5, D, 10),
        alu(8),
        mov(5, A, 11) | 9 << 21,
        alu(10),
        alu(13),
        alu(12),
        0x3f80_0001,
        0x3f7f_fffe,
        0xbf80_0000,
        TWO,
    ]);
    let mut chip = Mb86233::new();
    board.run(&mut chip, 4);
    assert_eq!(chip.registers().p, ONE);
    board.run(&mut chip, 1);
    assert_eq!((chip.registers().d, chip.registers().p), (0, ONE));
    board.run(&mut chip, 1);
    assert_eq!(
        (chip.registers().d, chip.registers().p),
        (0xbf80_0000, 0x3fff_fffe)
    );
    board.run(&mut chip, 1);
    assert_eq!(chip.registers().d, 0x3fff_fffe);
    board.run(&mut chip, 1);
    assert_eq!(chip.registers().d, 0x407f_fffe);
}

#[test]
fn simultaneous_destinations_and_old_source_forwarding() {
    let mut chip = Mb86233::new();
    let mut board = Board::new(&[
        literal(D, 1),
        literal(A, 2),
        copy(D, B) | 0x1a << 21,
        copy(B, D) | 4 << 21,
        mov(5, D, 7),
        mov(5, A, 8),
        copy(B, D) | 6 << 21,
        ONE,
        TWO,
    ]);
    board.run(&mut chip, 3);
    assert_eq!((chip.registers().b, chip.registers().d), (1, 3));
    board.run(&mut chip, 1);
    assert_eq!(
        (chip.registers().d, chip.registers().status() & 0x0a),
        (1, 8)
    );
    board.run(&mut chip, 2);
    assert_eq!(chip.cycle(&mut board), Cycle::WritebackPending);
    assert_eq!((chip.registers().pc, chip.registers().d), (6, 1));
    assert_eq!(chip.cycle(&mut board), Cycle::Retired);
    assert_eq!((chip.registers().pc, chip.registers().d), (7, THREE));
}

#[test]
fn branches_count_down_to_one_even_with_inversion() {
    let mut chip = Mb86233::new();
    let mut board = Board::new(&[
        literal(A, 1),
        literal(12, 3),
        alu(0x1a),
        flow(0x10, 0, 2),
        literal(13, 0),
        flow(0x11, 0, 99) | 1 << 30,
        flow(0, 0, 99),
        flow(1, 0, 9),
        0xffff_ffff,
        flow(2, 0, 99),
    ]);
    board.run(&mut chip, 8);
    assert_eq!((chip.registers().pc, chip.registers().d), (4, 3));
    assert_eq!(chip.registers().count, [1, 1]);
    board.run(&mut chip, 5);
    assert_eq!(chip.registers().pc, 10);
    assert_eq!(chip.registers().count, [1, 255]);
    assert_eq!(chip.registers().status() >> 30, 1);
}

#[test]
fn repeat_zero_register_repeat_and_clear_order() {
    let mut board = Board::new(&[
        literal(A, 1),
        0x3c04_0000,
        alu(0x1a),
        literal(0x34, 3),
        0x3c04_8034,
        alu(0x1b),
        0x3c00_001c | (0x1a << 20),
        0x3c00_0010,
    ]);
    let mut chip = Mb86233::new();
    board.run(&mut chip, 257);
    assert_eq!((chip.registers().pc, chip.registers().d), (2, 255));
    board.run(&mut chip, 6);
    assert_eq!((chip.registers().pc, chip.registers().d), (6, 253));
    board.run(&mut chip, 1);
    assert_eq!((chip.registers().a, chip.registers().d), (0, 254));
    board.run(&mut chip, 1);
    assert_eq!(chip.registers().d, 0);
}

#[test]
fn nested_direct_indirect_calls_and_returns() {
    let mut board = Board::new(&[
        literal(A, 6),
        flow(ALWAYS, 2, 4),
        flow(ALWAYS, 0, 10),
        0xffff_ffff,
        flow(ALWAYS, 3, 0x4000 | A),
        flow(ALWAYS, 5, 0),
        literal(B, 8),
        mov(0, B, 10),
        flow(ALWAYS, 1, 10),
    ]);
    let mut chip = Mb86233::new();
    board.run(&mut chip, 3);
    assert_eq!(chip.registers().returns, [5, 2, 0, 0]);
    board.run(&mut chip, 3);
    assert_eq!(chip.registers().pc, 8);
    board.program[8] = flow(ALWAYS, 5, 0);
    board.run(&mut chip, 3);
    assert_eq!(chip.registers().pc, 10);
    assert_eq!(chip.registers().returns, [0; 4]);
}

#[test]
fn call_depth_drops_oldest_and_pc_wraps() {
    let mut board = Board::new(&[
        flow(ALWAYS, 2, 1),
        flow(ALWAYS, 2, 2),
        flow(ALWAYS, 2, 3),
        flow(ALWAYS, 2, 4),
        flow(ALWAYS, 2, 5),
        flow(ALWAYS, 0, 0xffff),
    ]);
    board.program.resize(65536, 0x3c00_0000);
    let mut chip = Mb86233::new();
    board.run(&mut chip, 7);
    assert_eq!(chip.registers().returns, [5, 4, 3, 2]);
    assert_eq!(chip.registers().pc, 0);
}

#[test]
fn gpio_conditions_skip_all_untaken_accesses() {
    for (pin, test) in [0x0a, 0x0b, 0x0c, 0x12].into_iter().enumerate() {
        let mut board = Board::new(&[
            flow(test, 1, 0x4020),
            flow(test, 6, (D << 9) | 0x181),
            flow(test, 0, 99) | 1 << 30,
            flow(test, 0, 7),
        ]);
        let mut chip = Mb86233::new();
        board.run(&mut chip, 2);
        assert_eq!(chip.registers().index, [0; 2]);
        let mut pins = [false; 4];
        pins[pin] = true;
        chip.set_gpio(pins);
        board.run(&mut chip, 2);
        assert_eq!(chip.registers().pc, 7);
        assert_eq!(board.requests.len(), 4);
    }
}

#[test]
fn local_banks_pair_loads_and_indirect_word_spaces() {
    let mut board = Board::new(&[
        literal(0, 0xfffe),
        literal(2, 15),
        literal(5, 3),
        literal(1, 0xfc),
        literal(3, 2),
        literal(6, 1),
        mov(5, 0x2f, 0x101), // program[14] -> RF15, X0 advances by 3
        mov(0, 0x2e, 0x101), // RF14 -> data[ff], X1 advances by 1
        mov(3, A, 0x080),    // data[ff] -> A
        mov(1, A, 0x081),    // A -> I/O[100]
        mov(4, B, 0x082),    // I/O[101] -> B
        literal(3, 0x103),   // base + index = 1ff
        0x1c0c_0000 | (0x080 << 9) | 0x081, // data[11] -> data[3ff]
        0x1c14_0000 | (7 << 9) | 0x0e, // program[14] -> data[7]
        0xdead_beef,
    ]);
    board
        .input
        .extend([(Register(14), 0x1234), (Io(0x101), 0xabcd)]);
    let mut chip = Mb86233::new();
    board.run(&mut chip, 11);
    assert_eq!(chip.registers().index, [18, 3]);
    assert_eq!((chip.registers().a, chip.registers().b), (0x1234, 0xabcd));
    assert_eq!(chip.peek(&board, Data(0xff)), Some(0x1234));
    assert_eq!(
        board.output,
        [(Register(15), 0xdead_beef), (Io(0x100), 0x1234)]
    );
    board.run(&mut chip, 3);
    assert_eq!(chip.peek(&board, Data(7)), Some(0xdead_beef));
    assert_eq!(chip.peek(&board, Data(0x3ff)), Some(0));
    board.program[14] = 0x1c0c_0000 | (0x080 << 9) | 7;
    board.program.extend([
        (3 << 18) | (0x080 << 9) | 7, // pair D,H
        literal(0, 0x1ff),
        literal(2, 0),
        (4 << 18) | (8 << 9) | 0x080,   // pair H,D
        0x1c10_0000 | (9 << 9) | 0x080, // biased source -> D
    ]);
    board.run(&mut chip, 2);
    assert_eq!(
        (chip.registers().a, chip.registers().b),
        (0xdead_beef, 0xdead_beef)
    );
    board.run(&mut chip, 4);
    assert_eq!((chip.registers().a, chip.registers().b), (0xdead_beef, 0));
    assert_eq!(chip.peek(&board, Data(9)), Some(0xdead_beef));
}

#[test]
fn circular_mask_controls_address_only_and_signed_deltas_wrap() {
    let mut board = Board::new(&[
        literal(1, 0x20),
        literal(3, 0x1f),
        literal(10, 1),
        literal(A, 42),
        mov(0, A, 0x1c1),
        mov(0, A, 0x1ff),
        mov(0, A, 0x1b0),
        literal(3, 0),
        mov(0, A, 0x19f),
        mov(3, 3, 0x181),
    ]);
    let mut chip = Mb86233::new();
    board.run(&mut chip, 7);
    assert_eq!(chip.registers().index[1], 15);
    for address in [0x2f, 0, 0x1f] {
        assert_eq!(chip.peek(&board, Data(address)), Some(42));
    }
    board.run(&mut chip, 2);
    assert_eq!(chip.registers().index[1], 0xffff);
    board.run(&mut chip, 1);
    assert_eq!(chip.registers().index[1], 42);
}

struct Bytes(Vec<u8>);

impl Put for Bytes {
    fn put(&mut self, data: &[u8]) {
        self.0.extend_from_slice(data);
    }
}

fn round_trip(chip: &Mb86233) -> Mb86233 {
    let mut saved = State::power_on();
    chip.save_scalars(&mut saved);
    let mut resumed = Mb86233::new();
    for file_format in [false, true] {
        let mut bytes = Bytes(Vec::new());
        let mut state = State::power_on();
        let mut input;
        if file_format {
            saved.put_file(&mut bytes);
            input = bytes.0.as_slice();
            state.get_file(&mut input).unwrap();
        } else {
            saved.put(&mut bytes);
            input = bytes.0.as_slice();
            state.get(&mut input).unwrap();
        }
        assert!(input.is_empty());
        Mb86233::validate(&state, &()).unwrap();
        resumed.load_scalars(&state);
        assert_eq!(resumed.state, chip.state);
    }
    resumed
}

#[test]
fn fifo_second_read_wait_restores_product_and_advances_once() {
    let pair = (9 << 21) | (1 << 18) | (0x181 << 9) | 0x181;
    let mut board = Board::new(&[
        literal(0, 0x100),
        literal(1, 0x100),
        mov(5, A, 6),
        mov(5, B, 7),
        copy(A, P),
        pair,
        TWO,
        THREE,
    ]);
    let mut chip = Mb86233::new();
    board.run(&mut chip, 5);
    board.requests.clear();
    let pop = Read(Data(0x100));
    assert_eq!(chip.cycle(&mut board), Cycle::Wait(pop));
    assert_eq!(chip.held_word(), Some(pair));
    let mut chip = round_trip(&chip);
    board.input.push_back((Data(0x100), 11));
    assert_eq!(chip.cycle(&mut board), Cycle::Wait(Read(Io(0x100))));
    assert_eq!(chip.registers().index, [0, 0]);
    assert_eq!(chip.registers().a, TWO);
    let mut chip = round_trip(&chip);
    board.input.push_back((Io(0x100), 22));
    assert_eq!(chip.cycle(&mut board), Cycle::WritebackPending);
    assert_eq!(chip.registers().index, [1, 1]);
    assert_eq!((chip.registers().a, chip.registers().b), (11, 22));
    assert_eq!((chip.registers().p, chip.registers().d), (TWO, 0));
    assert_eq!(chip.cycle_debt(), 1);
    let wb = chip.pending_writeback().unwrap();
    assert_eq!((wb.d, wb.product), (Some(TWO), Some(0x40c0_0000)));
    let mut restored = round_trip(&chip);
    assert_eq!(chip.cycle(&mut board), Cycle::Retired);
    assert_eq!(restored.cycle(&mut board), Cycle::Retired);
    assert_eq!(restored.state, chip.state);
    assert_eq!((chip.registers().d, chip.registers().p), (TWO, 0x40c0_0000));
    assert_eq!(
        board.requests,
        [Read(Program(5)), pop, pop, Read(Io(0x100)), Read(Io(0x100))]
    );
}

#[test]
fn full_output_retries_only_the_write_and_preserves_input_word() {
    let move_word = 0x1c0c_0000 | (0x181 << 9) | 0x181 | (0x1a << 21);
    let mut board = Board::new(&[
        literal(0, 0x100),
        literal(1, 0x200),
        literal(A, 1),
        move_word,
    ]);
    board
        .input
        .extend([(Data(0x100), 0x1234), (Data(0x100), 0x5678)]);
    let blocked = Write(Data(0x400), 0x1234);
    board.blocked = Some(blocked);
    let mut chip = Mb86233::new();
    board.run(&mut chip, 3);
    board.requests.clear();
    let before = *chip.registers();
    for _ in 0..2 {
        assert_eq!(chip.cycle(&mut board), Cycle::Wait(blocked));
        assert_eq!(chip.registers(), &before);
        assert!(board.output.is_empty());
        assert_eq!(chip.peek(&board, Data(0x100)), Some(0x5678));
        chip = round_trip(&chip);
    }
    board.blocked = None;
    board.run(&mut chip, 1);
    assert_eq!(
        board.requests,
        [
            Read(Program(3)),
            Read(Data(0x100)),
            blocked,
            blocked,
            blocked
        ]
    );
    assert_eq!(board.output, [(Data(0x400), 0x1234)]);
    assert_eq!(board.input.len(), 1);
    assert_eq!(chip.registers().index, [1, 1]);
    assert_eq!(chip.registers().d, 1);
}

#[test]
fn stalled_conditional_load_samples_gpio_once_after_fetch() {
    let load = flow(0x12, 6, (0x25 << 9) | 0x181);
    let mut board = Board::new(&[literal(0, 0x100), load]);
    let mut chip = Mb86233::new();
    board.run(&mut chip, 1);
    board.blocked = Some(Read(Program(1)));
    assert_eq!(chip.cycle(&mut board), Cycle::Wait(Read(Program(1))));
    assert_eq!(chip.held_word(), None);
    chip.set_gpio([false, false, false, true]);
    board.blocked = None;
    assert_eq!(chip.cycle(&mut board), Cycle::Wait(Read(Data(0x100))));
    chip.set_gpio([false; 4]);
    board.program[1] = 0xffff_ffff;
    board.input.push_back((Data(0x100), 73));
    board.blocked = Some(Write(Register(5), 73));
    assert_eq!(chip.cycle(&mut board), Cycle::Wait(Write(Register(5), 73)));
    let mut restored = round_trip(&chip);
    assert_eq!(restored.held_word(), Some(load));
    assert_eq!(restored.gpio(), [false; 4]);
    board.blocked = None;
    board.run(&mut restored, 1);
    assert_eq!(board.output, [(Register(5), 73)]);
    assert_eq!(restored.registers().index[0], 1);
}

#[test]
fn stalled_indirect_call_and_register_repeat_are_restartable() {
    let mut chip = Mb86233::new();
    let mut board = Board::new(&[
        flow(ALWAYS, 3, 0x4024),
        flow(ALWAYS, 0, 7),
        0x3c04_8025,
        alu(4),
        flow(ALWAYS, 5, 0),
    ]);
    assert_eq!(chip.cycle(&mut board), Cycle::Wait(Read(Register(4))));
    assert_eq!(chip.registers().returns, [0; 4]);
    board.input.push_back((Register(4), 0x8000_0002));
    board.run(&mut chip, 1);
    assert_eq!(chip.registers().returns, [1, 0, 0, 0]);
    assert_eq!(chip.cycle(&mut board), Cycle::Wait(Read(Register(5))));
    let mut restored = round_trip(&chip);
    board.input.push_back((Register(5), 0x102));
    board.run(&mut restored, 5);
    assert_eq!(restored.registers().d, 0);
    assert_eq!(restored.registers().pc, 7);
}

#[test]
fn peeking_is_inert_in_all_spaces_and_reset_cancels_wait_and_debt() {
    let mut board = Board::new(&[literal(A, 12), mov(0, A, 3), mov(4, B, 3), alu(8)]);
    let mut chip = Mb86233::new();
    chip.set_gpio([true; 4]);
    board.run(&mut chip, 2);
    assert_eq!(chip.cycle(&mut board), Cycle::Wait(Read(Io(3))));
    for port in [Io(3), Register(3), Data(0x100)] {
        board.input.push_back((port, 37));
        let before = board.clone();
        assert_eq!(chip.peek(&board, port), Some(37));
        assert_eq!(chip.peek(&board, Data(3)), Some(12));
        assert_eq!(chip.peek(&board, Program(3)), Some(alu(8)));
        assert_eq!(chip.peek(&board, Register(16)), None);
        assert_eq!(board, before);
        board.input.clear();
    }
    chip.reset();
    assert_eq!(chip.held_word(), None);
    assert_eq!(chip.gpio(), [true; 4]);
    assert_eq!(chip.peek(&board, Data(3)), Some(12));
    board.program[0] = alu(6);
    assert_eq!(chip.cycle(&mut board), Cycle::WritebackPending);
    chip.reset();
    assert_eq!(chip.cycle_debt(), 0);
    assert_eq!(*chip.registers(), Registers::RESET);
}

#[test]
fn five_chips_have_independent_ports_ram_and_progress() {
    let mut chips: [Mb86233; 5] = core::array::from_fn(|_| Mb86233::new());
    let mut boards: [Board; 5] =
        core::array::from_fn(|_| Board::new(&[copy(0x20, A), mov(0, A, 42), copy(A, 0x21)]));
    for (n, board) in boards.iter_mut().enumerate() {
        board
            .input
            .push_back((Register(0), u32::try_from(n).unwrap() + 1));
    }
    boards[2].blocked = Some(Read(Register(0)));
    for _ in 0..3 {
        for (chip, board) in chips.iter_mut().zip(&mut boards) {
            chip.cycle(board);
        }
    }
    assert_eq!(chips[2].registers().pc, 0);
    assert_eq!(chips[2].peek(&boards[2], Data(42)), Some(0));
    boards[2].blocked = None;
    boards[2].run(&mut chips[2], 3);
    for (n, (chip, board)) in chips.iter().zip(&boards).enumerate() {
        let value = u32::try_from(n).unwrap() + 1;
        assert_eq!(round_trip(chip).peek(board, Data(42)), Some(value));
        assert_eq!(board.output, [(Register(1), value)]);
    }
}

#[test]
fn unsupported_encodings_stop_before_operand_access_and_survive_restore() {
    for word in [
        0xffff_ffff,
        alu(0x12),
        alu(0x16),
        alu(6),
        0x3c02_0001,
        0x1c18_0000,
        mov(4, 0x16, 0),
        flow(3, 0, 7),
        flow(ALWAYS, 7, 0),
    ] {
        let mut board = Board::new(&[literal(0x1f, 32), 0x360a_0000, word]);
        let mut chip = Mb86233::new();
        board.run(&mut chip, 2);
        let stopped = Cycle::Unsupported {
            pc: 2,
            mode: 0,
            word,
        };
        assert_eq!(chip.cycle(&mut board), stopped);
        assert_eq!(round_trip(&chip).cycle(&mut board), stopped);
        assert_eq!(
            board.requests,
            [Read(Program(0)), Read(Program(1)), Read(Program(2))]
        );
    }
}

#[test]
fn malformed_continuations_are_rejected() {
    let mut state = State::power_on();
    state.regs.condition = 10;
    assert_eq!(
        Mb86233::validate(&state, &()),
        Err(StateError::InvalidScalar)
    );
    state = State::power_on();
    state.issued = Some(Issued {
        word: literal(A, 1),
        ..Issued::default()
    });
    assert!(!state.valid());
    state.issued = Some(Issued {
        word: mov(1, D, 3),
        first: Some(12),
        ..Issued::default()
    });
    assert!(!state.valid());
    state.issued = None;
    state.pending = Some(Writeback::default());
    assert!(!state.valid());
    let mut chip = Mb86233::new();
    assert_eq!(
        chip.cycle(&mut Board::new(&[alu(8)])),
        Cycle::WritebackPending
    );
    chip.state.regs.mode = 0;
    assert!(!chip.state.valid());
    chip.state.regs.mode = 1;
    chip.state.issued = Some(Issued::default());
    assert!(!chip.state.valid());
}

#[test]
fn transfer_routes_keep_program_data_io_and_rf_distinct() {
    let mut board = Board::new(&[
        0x1c08_0000 | (5 << 9) | 5, // I/O -> data
        0x1c00_0000 | (5 << 9) | 5, // data -> I/O
        0x1c04_0000 | (5 << 9) | 5, // second encoding
        (5 << 9) | 5,               // data and I/O -> A and B
        literal(0x25, 0x80_0001),   // sign-extended immediate -> RF
        0x1c0c_0000 | (5 << 9) | 5, // copy into second bank
        mov(2, 0x25, 5),            // second bank -> RF
    ]);
    board.input.extend([(Io(5), 19), (Io(5), 29)]);
    let mut chip = Mb86233::new();
    board.run(&mut chip, 7);
    assert_eq!(
        board.output,
        [
            (Io(5), 19),
            (Io(5), 19),
            (Register(5), 0xff80_0001),
            (Register(5), 19)
        ]
    );
    assert_eq!((chip.registers().a, chip.registers().b), (19, 29));
    assert_eq!(chip.peek(&board, Data(0x205)), Some(19));
}

#[test]
fn floating_repeat_retires_once_per_writeback_including_after_restore() {
    let mut board = Board::new(&[mov(5, A, 3), 0x3c04_0002, alu(6), ONE]);
    let mut chip = Mb86233::new();
    board.run(&mut chip, 2);
    for (count, value) in [(2, ONE), (1, TWO)] {
        assert_eq!(chip.cycle(&mut board), Cycle::WritebackPending);
        assert_eq!((chip.registers().pc, chip.registers().repeat), (2, count));
        chip = round_trip(&chip);
        assert_eq!(chip.cycle(&mut board), Cycle::Retired);
        assert_eq!(chip.registers().d, value);
        assert_eq!(chip.pending_writeback(), None);
    }
    assert_eq!(chip.registers().pc, 3);
}
