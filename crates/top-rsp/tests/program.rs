// SPDX-License-Identifier: MPL-2.0
//! Whole programs: scalar core, vector loads and stores, moves. Expected
//! results are those of n64-systemtest (reference 2 of the crate header);
//! the file named in each comment is relative to its `src/tests/rsp/`.

#![allow(
    clippy::cast_possible_truncation,
    clippy::cast_possible_wrap,
    clippy::cast_sign_loss,
    reason = "expected values are written as fixed-width bit patterns"
)]

use top_rsp::{Core, Interface, Memory, Sp, Step, Vector};

const RA: u32 = 31;
const BREAK: u32 = 13;
const NOP: u32 = 0;

/// Row, two register fields and an immediate.
fn imm(row: u32, s: u32, t: u32, value: i32) -> u32 {
    row << 26 | s << 21 | t << 16 | u32::from(value as u16)
}

fn reg(function: u32, d: u32, s: u32, t: u32) -> u32 {
    s << 21 | t << 16 | d << 11 | function
}

fn addiu(t: u32, s: u32, value: i32) -> u32 {
    imm(9, s, t, value)
}

fn sw(t: u32, s: u32, value: i32) -> u32 {
    imm(43, s, t, value)
}

/// Vector load (row 50) or store (row 58); `units` is the raw offset field.
fn vector_transfer(row: u32, form: u32, vt: u32, e: u32, units: i32, base: u32) -> u32 {
    row << 26 | base << 21 | vt << 16 | form << 11 | e << 7 | (units as u32 & 0x7f)
}

#[derive(Default)]
struct Board {
    sp: Sp,
}

impl Interface for Board {
    fn read(&mut self, index: u32) -> u32 {
        self.sp.read(index)
    }

    fn write(&mut self, index: u32, value: u32) {
        let _ = self.sp.write(index, value);
    }
}

struct Machine {
    core: Core,
    instructions: Box<Memory>,
    data: Box<Memory>,
    board: Board,
}

impl Machine {
    fn new(start: u32, program: &[u32]) -> Self {
        let mut machine = Self {
            core: Core::default(),
            instructions: Box::new([0; 4096]),
            data: Box::new([0; 4096]),
            board: Board::default(),
        };
        machine.board.sp.status = 0;
        machine.assemble(start, program);
        machine.core.set_pc(start);
        machine
    }

    fn assemble(&mut self, start: u32, program: &[u32]) {
        for (index, word) in program.iter().enumerate() {
            let at = (start as usize + 4 * index) % 4096;
            self.instructions[at..at + 4].copy_from_slice(&word.to_be_bytes());
        }
    }

    /// Runs until `BREAK` or a halt through the status register.
    fn run(&mut self) {
        for _ in 0..200 {
            let step = self
                .core
                .step(&self.instructions, &mut self.data, &mut self.board);
            if step == Step::Break {
                self.board.sp.on_break();
            }
            if self.board.sp.status & 1 != 0 {
                return;
            }
        }
        panic!("the program does not stop");
    }

    fn word(&self, address: usize) -> u32 {
        u32::from_be_bytes(self.data[address..address + 4].try_into().unwrap())
    }

    fn gpr(&self, index: u32) -> u32 {
        self.core.registers.get(index)
    }
}

#[test]
fn break_stops_after_itself() {
    // op_break.rs: plain, in the slot of a taken and of an untaken branch.
    for (first, pc) in [(NOP, 8), (imm(4, 0, 0, 6), 0x1c), (imm(5, 0, 0, 6), 8)] {
        let mut machine = Machine::new(0, &[first, BREAK]);
        machine.run();
        assert_eq!(machine.core.registers.pc, pc);
        assert_eq!(machine.board.sp.status, 3);
    }
}

#[test]
fn program_counter_wraps() {
    // wrap_around.rs
    let mut machine = Machine::new(0xff8, &[NOP, NOP, BREAK]);
    machine.run();
    assert_eq!(machine.core.registers.pc, 4);
}

#[test]
fn status_write_halts_without_break() {
    // registers.rs: status is HALT alone, and `BREAK` is never reached.
    let mtc0 = 16 << 26 | 4 << 21 | 1 << 16 | 4 << 11;
    let mut machine = Machine::new(0, &[imm(13, 0, 1, 2), mtc0, NOP, BREAK]);
    machine.run();
    assert_eq!(machine.board.sp.status, 1);
}

#[test]
fn semaphore_reads() {
    // registers.rs: a write, then 0 once and 1 afterwards.
    let read = |t: u32| 16 << 26 | t << 16 | 7 << 11;
    let release = 16 << 26 | 4 << 21 | 7 << 11;
    let mut machine = Machine::new(0, &[release, read(16), read(17), read(18), BREAK]);
    machine.run();
    assert_eq!(
        [machine.gpr(16), machine.gpr(17), machine.gpr(18)],
        [0, 1, 1]
    );
}

/// Runs a branch at the last instruction address, as `op_branches.rs` does.
/// Returns whether it was taken and register 31.
fn branch(word: u32, a: u32, b: u32) -> (bool, u32) {
    let program = [
        word,
        addiu(17, 17, 1),
        addiu(18, 18, 1),
        addiu(19, 19, 1),
        BREAK,
    ];
    let mut machine = Machine::new(0xffc, &program);
    machine.core.registers.set(4, a);
    machine.core.registers.set(5, b);
    machine.run();
    assert_eq!(machine.gpr(17), 1, "delay slot");
    assert_eq!(machine.gpr(19), 1, "after the target");
    (machine.gpr(18) == 0, machine.gpr(RA))
}

#[test]
fn branches() {
    // op_branches.rs
    let beq = imm(4, 4, 5, 2);
    let bne = imm(5, 4, 5, 2);
    assert_eq!(branch(beq, 1, 1), (true, 0));
    assert_eq!(branch(beq, 0xffff_ffff, 0x7fff_ffff), (false, 0));
    assert_eq!(branch(bne, 1, 1), (false, 0));
    assert_eq!(branch(bne, 0xffff_ffff, 0x7fff_fffe), (true, 0));
    // Outcome for 0, 1, 0x7FFFFFFF, 0xFFFFFFFF and 0xFFFF0000.
    let values = [0, 1, 0x7fff_ffff, 0xffff_ffff, 0xffff_0000];
    let cases = [
        (imm(6, 4, 0, 2), [true, false, false, true, true], 0),
        (imm(7, 4, 0, 2), [false, true, true, false, false], 0),
        (imm(1, 4, 0, 2), [false, false, false, true, true], 0),
        (imm(1, 4, 1, 2), [true, true, true, false, false], 0),
        // The linking branches write register 31 in every case.
        (imm(1, 4, 16, 2), [false, false, false, true, true], 4),
        (imm(1, 4, 17, 2), [true, true, true, false, false], 4),
    ];
    for (word, taken, link) in cases {
        for (value, taken) in values.into_iter().zip(taken) {
            assert_eq!(
                branch(word, value, 0),
                (taken, link),
                "{word:08x} {value:08x}"
            );
        }
    }
}

#[test]
fn register_jumps() {
    // op_jr_jalr.rs: target 0xFFFFF00B, jump at 0xFFC, slot at 0.
    let at = 1;
    let rows = [
        // Jump, delay slot, link register and its final value.
        (reg(8, 0, at, 0), addiu(16, 16, 1), RA, 0x1234),
        (reg(8, 0, at, 0), imm(13, 0, at, 4), RA, 0x1234),
        (reg(9, 2, at, 0), addiu(16, 16, 1), 2, 4),
        (reg(9, 2, at, 0), imm(13, 0, at, 4), 2, 4),
        (reg(9, 2, at, 0), imm(13, 0, 2, 0x7654), 2, 0x7654),
        (reg(9, at, at, 0), addiu(16, 16, 1), at, 4),
    ];
    for (jump, slot, link, value) in rows {
        let program = [jump, slot, addiu(17, 17, 1), addiu(18, 18, 1), BREAK];
        let mut machine = Machine::new(0xffc, &program);
        machine.core.registers.set(at, 0xffff_f00b);
        machine.core.registers.set(RA, 0x1234);
        machine.run();
        assert_eq!((machine.gpr(17), machine.gpr(18)), (0, 1));
        assert_eq!(machine.gpr(link), value);
    }
}

#[test]
fn scalar_memory_wraps_and_ignores_alignment() {
    // op_lw.rs, op_lh.rs, op_lwu.rs: first and last words of the memory.
    let program = [
        imm(35, 0, 8, 1),
        imm(35, 0, 9, 3),
        imm(35, 0, 10, 0xffd),
        imm(39, 0, 11, 0xffe),
        imm(33, 0, 12, 1),
        imm(37, 0, 13, 1),
        imm(33, 0, 14, 0xffe),
        imm(33, 0, 15, 0xfff),
        imm(35, 0, 0, 0),
        BREAK,
    ];
    let mut machine = Machine::new(0, &program);
    machine.data[..8].copy_from_slice(&[0xba, 0xdd, 0xec, 0xaf, 1, 0x23, 0x45, 0x67]);
    machine.data[0xffc..].copy_from_slice(&[0xbc, 0xad, 0x7e, 0x8f]);
    machine.run();
    let expected = [
        0xddec_af01,
        0xaf01_2345,
        0xad7e_8fba,
        0x7e8f_badd,
        0xffff_ddec,
        0xddec,
        0x7e8f,
        0xffff_8fba,
    ];
    for (register, value) in (8..).zip(expected) {
        assert_eq!(machine.gpr(register), value, "register {register}");
    }
    assert_eq!(machine.gpr(0), 0);

    // op_sw.rs: the last row crosses the end of the memory.
    let fill = 0xbadd_ecaf_u32;
    let program = [sw(8, 0, 5), sw(8, 0, 0xe), sw(9, 0, 0x7ffe), BREAK];
    let mut machine = Machine::new(0, &program);
    for word in machine.data.chunks_exact_mut(4) {
        word.copy_from_slice(&fill.to_be_bytes());
    }
    machine.core.registers.set(8, 0x1234_5678);
    machine.core.registers.set(9, 0x9182_7364);
    machine.run();
    let expected = [
        (0x000, 0x7364_ecaf),
        (0x004, 0xba12_3456),
        (0x008, 0x78dd_ecaf),
        (0x00c, 0xbadd_1234),
        (0x010, 0x5678_ecaf),
        (0xffc, 0xbadd_9182),
    ];
    for (address, value) in expected {
        assert_eq!(machine.word(address), value, "address {address:03x}");
    }
}

#[test]
fn comparisons_extend_the_immediate() {
    // op_slti.rs and op_sltiu.rs: register, immediate, signed, unsigned.
    let rows = [
        (0, 0, 0, 0),
        (0, 1, 1, 1),
        (0, -1, 0, 1),
        (0x10, 0x11, 1, 1),
        (0x10, 9, 0, 0),
        (0x10, -2, 0, 1),
        (0xffff_fff0, -15, 1, 1),
        (0xffff_fff0, 0, 1, 0),
        (0xffff_fff0, 0x10, 1, 0),
    ];
    for (value, immediate, signed, unsigned) in rows {
        let program = [imm(10, 4, 16, immediate), imm(11, 4, 17, immediate), BREAK];
        let mut machine = Machine::new(0, &program);
        machine.core.registers.set(4, value);
        machine.run();
        assert_eq!((machine.gpr(16), machine.gpr(17)), (signed, unsigned));
    }
}

#[test]
fn moves_between_the_units() {
    // op_mfc2_mtc2.rs
    let source: Vector = [
        0x1122, 0x3344, 0x5566, 0x7788, 0x9887, 0x7665, 0x5443, 0x3221,
    ];
    let bytes = to_bytes(source);
    for e in 0..16u32 {
        let next = bytes[(e as usize + 1) % 16];
        let expected = i16::from_be_bytes([bytes[e as usize], next]) as u32;
        let program = [18 << 26 | 8 << 16 | 5 << 11 | e << 7, BREAK];
        let mut machine = Machine::new(0, &program);
        machine.core.vector.registers[5] = source;
        machine.run();
        assert_eq!(machine.gpr(8), expected, "MFC2, e = {e}");
    }
    for e in 0..16u32 {
        let mut expected = bytes;
        expected[e as usize] = 0x56;
        // The second byte does not spill into byte 0.
        if e < 15 {
            expected[e as usize + 1] = 0x78;
        }
        let program = [18 << 26 | 4 << 21 | 8 << 16 | 5 << 11 | e << 7, BREAK];
        let mut machine = Machine::new(0, &program);
        machine.core.vector.registers[5] = source;
        machine.core.registers.set(8, 0x1234_5678);
        machine.run();
        assert_eq!(
            to_bytes(machine.core.vector.registers[5]),
            expected,
            "MTC2, e = {e}"
        );
    }
}

/// Bytes 0, 1, 2 ... in data memory, `0xE0 + i` in the target register, one
/// load; the register afterwards as bytes.
fn loaded(form: u32, e: u32, address: u32) -> [u8; 16] {
    let program = [vector_transfer(50, form, 1, e, 0, 4), BREAK];
    let mut machine = Machine::new(0, &program);
    for (index, byte) in machine.data.iter_mut().enumerate() {
        *byte = index as u8;
    }
    let old: [u8; 16] = std::array::from_fn(|index| 0xe0 + index as u8);
    machine.core.vector.registers[1] = from_bytes(old);
    machine.core.registers.set(4, address);
    machine.run();
    to_bytes(machine.core.vector.registers[1])
}

fn from_bytes(bytes: [u8; 16]) -> Vector {
    std::array::from_fn(|index| u16::from_be_bytes([bytes[2 * index], bytes[2 * index + 1]]))
}

fn to_bytes(vector: Vector) -> [u8; 16] {
    std::array::from_fn(|index| vector[index / 2].to_be_bytes()[index % 2])
}

/// The register bytes outside `first..end` keep their old value.
fn partly(first: usize, end: usize, from: u8) -> [u8; 16] {
    std::array::from_fn(|index| {
        if (first..end).contains(&index) {
            from + (index - first) as u8
        } else {
            0xe0 + index as u8
        }
    })
}

#[test]
fn plain_vector_loads() {
    // op_vector_loads.rs: LBV, LSV, LLV, LDV stop at the last register byte.
    assert_eq!(loaded(0, 3, 0x21), partly(3, 4, 0x21));
    assert_eq!(loaded(1, 15, 0x21), partly(15, 16, 0x21));
    assert_eq!(loaded(2, 5, 0x21), partly(5, 9, 0x21));
    assert_eq!(loaded(3, 12, 0x21), partly(12, 16, 0x21));
    // LQV to the end of the memory block, LRV from its start.
    assert_eq!(loaded(4, 0, 0x23), partly(0, 13, 0x23));
    assert_eq!(loaded(4, 6, 0x23), partly(6, 16, 0x23));
    assert_eq!(loaded(5, 0, 0x23), partly(13, 16, 0x20));
    assert_eq!(loaded(5, 2, 0x23), partly(15, 16, 0x20));
    assert_eq!(loaded(5, 0, 0x20), partly(0, 0, 0));
    // LWV has no effect.
    assert_eq!(loaded(10, 0, 0x20), partly(0, 0, 0));
}

#[test]
fn unpacking_vector_loads() {
    // op_vector_loads.rs: memory positions of the eight elements.
    let elements =
        |positions: [u16; 8], shift: u32| to_bytes(positions.map(|p| (0x20 + p) << shift));
    assert_eq!(loaded(6, 0, 0x23), elements([3, 4, 5, 6, 7, 8, 9, 10], 8));
    assert_eq!(loaded(7, 0, 0x20), elements([0, 1, 2, 3, 4, 5, 6, 7], 7));
    assert_eq!(loaded(7, 2, 0x20), elements([14, 15, 0, 1, 2, 3, 4, 5], 7));
    assert_eq!(loaded(8, 0, 0x21), elements([1, 3, 5, 7, 9, 11, 13, 15], 7));
    assert_eq!(loaded(8, 1, 0x20), elements([15, 1, 3, 5, 7, 9, 11, 13], 7));
    // LFV writes eight bytes from byte `e` on.
    let full = elements([1, 3, 7, 11, 7, 11, 15, 3], 7);
    let expected: [u8; 16] = std::array::from_fn(|index| match index {
        1..9 => full[index],
        _ => 0xe0 + index as u8,
    });
    assert_eq!(loaded(9, 1, 0x20), expected);
}

/// The register `v1` of the suite stored over zeros at `address`; returns
/// the 32 bytes from `0x800` on.
fn stored(form: u32, e: u32, address: u32) -> [u8; 32] {
    let program = [vector_transfer(58, form, 1, e, 0, 4), BREAK];
    let mut machine = Machine::new(0, &program);
    machine.core.vector.registers[1] = [
        0x1776, 0x8378, 0xe1fe, 0x138f, 0xa42f, 0x156d, 0xcf20, 0x18e2,
    ];
    machine.core.registers.set(4, address);
    machine.run();
    machine.data[0x800..0x820].try_into().unwrap()
}

/// `bytes` at `at` in a field of zeros.
fn placed(at: usize, bytes: &[u8]) -> [u8; 32] {
    let mut out = [0; 32];
    out[at..at + bytes.len()].copy_from_slice(bytes);
    out
}

#[test]
fn vector_stores() {
    // op_vector_stores.rs: stores continue at byte 0 of the register.
    assert_eq!(stored(0, 2, 0x805), placed(5, &[0x83]));
    assert_eq!(stored(1, 15, 0x80f), placed(15, &[0xe2, 0x17]));
    assert_eq!(stored(2, 14, 0x801), placed(1, &[0x18, 0xe2, 0x17, 0x76]));
    assert_eq!(stored(4, 14, 0x80d), placed(13, &[0x18, 0xe2, 0x17]));
    assert_eq!(stored(5, 0, 0x802), placed(0, &[0x18, 0xe2]));
    // SPV and SUV change the shift in the upper eight positions.
    let upper = [0x17, 0x83, 0xe1, 0x13, 0xa4, 0x15, 0xcf, 0x18];
    let shifted = [0x2e, 0x06, 0xc3, 0x27, 0x48, 0x2a, 0x9e, 0x31];
    assert_eq!(stored(6, 0, 0x803), placed(3, &upper));
    assert_eq!(stored(6, 8, 0x803), placed(3, &shifted));
    assert_eq!(stored(7, 0, 0x803), placed(3, &shifted));
    assert_eq!(stored(7, 8, 0x803), placed(3, &upper));
    // SHV: every second byte of the window.
    let mut expected = [0; 32];
    for (index, byte) in shifted.into_iter().enumerate() {
        expected[(1 + 2 * index) % 16] = byte;
    }
    assert_eq!(stored(8, 0, 0x801), expected);
    // SFV: the elements depend on `e`; most values store zeros.
    let mut expected = [0; 32];
    for (index, element) in [6, 7, 4, 5].into_iter().enumerate() {
        expected[9 + 4 * index] = shifted[element];
    }
    assert_eq!(stored(9, 1, 0x809), expected);
    assert_eq!(stored(9, 2, 0x800), [0; 32]);
}

#[test]
fn transposed_transfers() {
    // LTV puts one element in each register of the group; STV at the same
    // `e` brings the same bytes back. Register 13 names the group 8 to 15.
    let program = [
        vector_transfer(50, 11, 13, 2, 0, 4),
        vector_transfer(58, 11, 13, 2, 0, 5),
        BREAK,
    ];
    let mut machine = Machine::new(0, &program);
    for (index, byte) in machine.data[..256].iter_mut().enumerate() {
        *byte = index as u8;
    }
    machine.core.registers.set(4, 0x20);
    machine.core.registers.set(5, 0x800);
    machine.run();
    for index in 0..8 {
        let register = 8 + (1 + index) % 8;
        let first = 0x20 + (2 + 2 * index as u16) % 16;
        let expected = first << 8 | (first + 1);
        assert_eq!(machine.core.vector.registers[register][index], expected);
        assert_eq!(
            machine.word(0x800 + index / 2 * 4) >> (16 * (1 - index % 2)) & 0xffff,
            u32::from(expected)
        );
    }
}

#[test]
fn offsets_are_scaled_by_the_form() {
    // The offset counts units of the form's size (rsp_assembler.rs).
    for (form, size) in [(0, 1), (1, 2), (2, 4), (3, 8), (4, 16)] {
        let program = [vector_transfer(50, form, 1, 0, -2, 4), BREAK];
        let mut machine = Machine::new(0, &program);
        machine.data[0x800 - 2 * size] = 0x5a;
        machine.core.registers.set(4, 0x800);
        machine.run();
        assert_eq!(
            machine.core.vector.registers[1][0] >> 8,
            0x5a,
            "form {form}"
        );
    }
}

#[test]
fn arithmetic_logic_and_shifts() {
    // op_add_addu.rs, op_addi.rs, op_sub_subu.rs, op_shifts.rs and the logic
    // files. Operands: r4 = `s`, r5 = `t`; the result goes to r16.
    let (s, t) = (0x7fff_fffe, 0x8000_0123);
    let register_forms = [
        (32, 0x0000_0121),
        (33, 0x0000_0121),
        (34, 0xffff_fedb),
        (35, 0xffff_fedb),
        (36, 0x0000_0122),
        (37, 0xffff_ffff),
        (38, 0xffff_fedd),
        (39, 0x0000_0000),
        (42, 0),
        (43, 1),
        // Variable shifts use the low five bits of `s`: here 30.
        (4, 0xc000_0000),
        (6, 0x0000_0002),
        (7, 0xffff_fffe),
    ];
    let run = |word: u32| {
        let mut machine = Machine::new(0, &[word, BREAK]);
        machine.core.registers.set(4, s);
        machine.core.registers.set(5, t);
        machine.run();
        assert_eq!(machine.gpr(0), 0);
        machine.gpr(16)
    };
    for (function, expected) in register_forms {
        assert_eq!(
            run(reg(function, 16, 4, 5)),
            expected,
            "function {function}"
        );
        // Register 0 keeps its value.
        run(reg(function, 0, 4, 5));
    }
    // Fixed shifts by 8.
    for (function, expected) in [(0, 0x0001_2300), (2, 0x0080_0001), (3, 0xff80_0001)] {
        assert_eq!(run(reg(function, 16, 0, 5) | 8 << 6), expected);
    }
    // Immediate -2 or 0xFFFE.
    let immediate_forms = [
        (8, 0x7fff_fffc),
        (9, 0x7fff_fffc),
        (12, 0x0000_fffe),
        (13, 0x7fff_fffe),
        (14, 0x7fff_0000),
        (15, 0xfffe_0000),
    ];
    for (row, expected) in immediate_forms {
        assert_eq!(run(imm(row, 4, 16, -2)), expected, "row {row}");
    }
}

/// Memory byte that a load puts in each register byte, or `None` where the
/// register keeps its value. `a` is the address inside a 16-byte block.
fn plain_load_source(form: u32, e: usize, a: usize, byte: usize) -> Option<usize> {
    let size = [1, 2, 4, 8, 16 - a][form as usize];
    (byte >= e && byte < e + size).then(|| a + byte - e)
}

#[test]
fn loads_and_stores_at_every_alignment() {
    // The forms whose rule is one line, against that rule as the suite
    // states it (op_vector_loads.rs, op_vector_stores.rs).
    let register: [u8; 16] = [
        0x17, 0x76, 0x83, 0x78, 0xe1, 0xfe, 0x13, 0x8f, 0xa4, 0x2f, 0x15, 0x6d, 0xcf, 0x20, 0x18,
        0xe2,
    ];
    let element =
        |index: usize| u16::from_be_bytes([register[index & 15], register[(index + 1) & 15]]);
    for a in 0..16usize {
        for e in 0..16usize {
            let address = 0x20 + a as u32;
            for form in 0..5 {
                let expected: [u8; 16] = std::array::from_fn(|byte| {
                    plain_load_source(form, e, a, byte)
                        .map_or(0xe0 + byte as u8, |from| 0x20 + from as u8)
                });
                assert_eq!(loaded(form, e as u32, address), expected, "{form} {e} {a}");
            }
            let mut rest = partly(0, 0, 0);
            for (byte, slot) in rest.iter_mut().enumerate() {
                if byte >= e + 16 - a {
                    *slot = 0x20 + (byte - e - (16 - a)) as u8;
                }
            }
            assert_eq!(loaded(5, e as u32, address), rest, "rest {e} {a}");
            for (form, step, shift) in [(6, 1, 8), (7, 1, 7), (8, 2, 7)] {
                let elements: Vector = std::array::from_fn(|index| {
                    let position = (a % 8 + 16 - e + index * step) % 16;
                    ((0x20 + a - a % 8 + position) as u16) << shift
                });
                assert_eq!(
                    loaded(form, e as u32, address),
                    to_bytes(elements),
                    "{form} {e} {a}"
                );
            }

            let start = a - a % 8;
            let (mut half, mut wrap) = ([0; 32], [0; 32]);
            for index in 0..16 {
                wrap[start + (a % 8 + index) % 16] = register[(e + index) % 16];
                if index % 2 == 0 {
                    half[start + (a % 8 + index) % 16] = (element(e + index) >> 7) as u8;
                }
            }
            assert_eq!(stored(8, e as u32, 0x800 + a as u32), half, "half {e} {a}");
            assert_eq!(stored(10, e as u32, 0x800 + a as u32), wrap, "wrap {e} {a}");
            for form in 0..5usize {
                let mut expected = [0; 32];
                for index in 0..[1, 2, 4, 8, 16 - a][form] {
                    expected[a + index] = register[(e + index) % 16];
                }
                assert_eq!(stored(form as u32, e as u32, 0x800 + a as u32), expected);
            }
        }
    }
}

/// One vector transfer at `address`. Byte `j` of register `i` starts as
/// `16 * i + j` and byte `n` of data memory as the complement of `n`.
fn transferred(row: u32, form: u32, vt: u32, e: u32, address: u32) -> Machine {
    let program = [vector_transfer(row, form, vt, e, 0, 4), BREAK];
    let mut machine = Machine::new(0, &program);
    for (index, byte) in machine.data.iter_mut().enumerate() {
        *byte = !(index as u8);
    }
    machine.core.vector.registers = registers();
    machine.core.registers.set(4, address);
    machine.run();
    machine
}

fn registers() -> [Vector; 32] {
    std::array::from_fn(|index| from_bytes(std::array::from_fn(|byte| (16 * index + byte) as u8)))
}

#[test]
fn fourth_transfers_at_every_alignment() {
    // op_vector_loads.rs `LFV`, op_vector_stores.rs `SFV`.
    for a in 0..16usize {
        let (block, skew) = (0x40 + (a & 8), a & 7);
        for e in 0..16usize {
            let from = |position: usize| u16::from(!((block + (skew + position) % 16) as u8)) << 7;
            let elements = to_bytes([
                from(e),
                from(20 - e),
                from(24 - e),
                from(28 - e),
                from(24 - e),
                from(28 - e),
                from(16 - e),
                from(20 - e),
            ]);
            let mut expected = registers();
            expected[1] = from_bytes(std::array::from_fn(|byte| {
                if (e..e + 8).contains(&byte) {
                    elements[byte]
                } else {
                    16 + byte as u8
                }
            }));
            let machine = transferred(50, 9, 1, e as u32, 0x40 + a as u32);
            assert_eq!(machine.core.vector.registers, expected, "load {e} {a}");

            // First element; the next three stay in the same half.
            let first = match e {
                0 | 15 => Some(0),
                1 => Some(6),
                4 => Some(1),
                5 => Some(7),
                8 => Some(4),
                11 => Some(3),
                12 => Some(5),
                _ => None,
            };
            let mut expected: [u8; 64] = std::array::from_fn(|index| !(0x40 + index as u8));
            for index in 0..4 {
                expected[block - 0x40 + (skew + 4 * index) % 16] = first.map_or(0, |first| {
                    (registers()[1][(first & 4) | ((first + index) & 3)] >> 7) as u8
                });
            }
            let machine = transferred(58, 9, 1, e as u32, 0x40 + a as u32);
            assert_eq!(machine.data[0x40..0x80], expected, "store {e} {a}");
        }
    }
}

#[test]
fn transposed_transfers_at_every_alignment() {
    // op_vector_loads.rs `LTV`, op_vector_stores.rs `STV`.
    for a in 0..16usize {
        let (block, half) = (0x40 + (a & 8), a & 8);
        for e in 0..16usize {
            for vt in [0, 1, 7, 13, 18, 31] {
                let group = vt & !7;
                let mut expected = registers().map(to_bytes);
                for index in 0..16 {
                    expected[group + (e / 2 + index / 2) % 8][index] =
                        !((block + (half + e + index) % 16) as u8);
                }
                let machine = transferred(50, 11, vt as u32, e as u32, 0x40 + a as u32);
                assert_eq!(
                    machine.core.vector.registers.map(to_bytes),
                    expected,
                    "load {vt} {e} {a}"
                );

                let mut expected: [u8; 64] = std::array::from_fn(|index| !(0x40 + index as u8));
                for index in 0..16 {
                    let register = group + (index / 2 + half / 2 + e / 2) % 8;
                    expected[block - 0x40 + (a + index) % 16] =
                        (16 * register + (index + half) % 16) as u8;
                }
                let machine = transferred(58, 11, vt as u32, e as u32, 0x40 + a as u32);
                assert_eq!(machine.data[0x40..0x80], expected, "store {vt} {e} {a}");
            }
        }
    }
}

#[test]
fn rest_and_packed_stores_at_every_alignment() {
    // op_vector_stores.rs `SRV`, `SPV`, `SUV`.
    for a in 0..16usize {
        for e in 0..16usize {
            let source = to_bytes(registers()[1]);
            let before: [u8; 64] = std::array::from_fn(|index| !(0x40 + index as u8));
            let mut rest = before;
            for index in 0..a {
                rest[index] = source[(e + 16 - a + index) % 16];
            }
            let machine = transferred(58, 5, 1, e as u32, 0x40 + a as u32);
            assert_eq!(machine.data[0x40..0x80], rest, "rest {e} {a}");
            for (form, low, high) in [(6, 8, 7), (7, 7, 8)] {
                let mut packed = before;
                for index in 0..8 {
                    let shift = if (e + index) & 8 == 0 { low } else { high };
                    packed[a + index] = (registers()[1][(e + index) % 8] >> shift) as u8;
                }
                let machine = transferred(58, form, 1, e as u32, 0x40 + a as u32);
                assert_eq!(machine.data[0x40..0x80], packed, "{form} {e} {a}");
            }
        }
    }
}
