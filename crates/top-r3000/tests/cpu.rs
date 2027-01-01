// SPDX-License-Identifier: MPL-2.0
//! CPU behaviour against the documents the crate header cites. Expected
//! values are written out by hand; none is computed by the code under test.

use top_r3000::cop0::{self, Excode};
use top_r3000::{
    Bus, BusFault, CACHE_CONTROL, Coprocessor, Cpu, Op, RESET_VECTOR, Snapshot, Step, Width, Word,
    decode,
};
use top_state::{Pod, Put};

const NOP: u32 = 0;
/// Start of the test program in cached RAM.
const BASE: u32 = 0x8000_1000;

#[derive(Default)]
struct Ram {
    words: std::collections::BTreeMap<u32, u32>,
    log: Vec<(char, u32, u32)>,
}

impl Ram {
    /// 2 MiB of RAM and the ROM area answer, in every segment.
    fn physical(address: u32) -> Result<u32, BusFault> {
        let physical = address & 0x1fff_ffff;
        if physical < 0x20_0000 || (0x1fc0_0000..0x1fc8_0000).contains(&physical) {
            Ok(physical)
        } else {
            Err(BusFault)
        }
    }

    fn word(&self, address: u32) -> u32 {
        self.words
            .get(&(address & 0x1fff_fffc))
            .copied()
            .unwrap_or(0)
    }

    fn set(&mut self, address: u32, value: u32) {
        self.words.insert(address & 0x1fff_fffc, value);
    }

    fn fetches(&self) -> Vec<u32> {
        let fetches = self.log.iter().filter(|entry| entry.0 == 'f');
        fetches.map(|entry| entry.1).collect()
    }
}

impl Bus for Ram {
    fn fetch(&mut self, address: u32) -> Result<u32, BusFault> {
        self.log.push(('f', address, 0));
        Ram::physical(address).map(|physical| self.word(physical))
    }

    fn load(&mut self, address: u32, width: Width) -> Result<u32, BusFault> {
        self.log.push(('l', address, 0));
        let word = self.word(Ram::physical(address)?);
        Ok((word >> ((address & 3) * 8)) & width.mask())
    }

    fn store(&mut self, address: u32, width: Width, value: u32) -> Result<(), BusFault> {
        self.log.push(('s', address, value));
        let physical = Ram::physical(address)?;
        let shift = (address & 3) * 8;
        let mask = width.mask() << shift;
        let word = (self.word(physical) & !mask) | ((value << shift) & mask);
        self.set(physical, word);
        Ok(())
    }

    fn store_partial(&mut self, address: u32, value: u32, mask: u32) -> Result<(), BusFault> {
        self.log.push(('p', address, value & mask));
        let physical = Ram::physical(address)?;
        self.set(physical, (self.word(physical) & !mask) | (value & mask));
        Ok(())
    }
}

#[derive(Default)]
struct Cop2 {
    data: [u32; 32],
    control: [u32; 32],
    commands: Vec<u32>,
}

impl Coprocessor for Cop2 {
    fn read_data(&mut self, index: u8) -> u32 {
        self.data[usize::from(index)]
    }
    fn write_data(&mut self, index: u8, value: u32) {
        self.data[usize::from(index)] = value;
    }
    fn read_control(&mut self, index: u8) -> u32 {
        self.control[usize::from(index)]
    }
    fn write_control(&mut self, index: u8, value: u32) {
        self.control[usize::from(index)] = value;
    }
    fn command(&mut self, operand: u32) -> u8 {
        self.commands.push(operand);
        15
    }
}

#[derive(Default)]
struct Machine {
    cpu: Cpu,
    ram: Ram,
    cop2: Cop2,
}

impl Machine {
    /// A machine whose next instruction is the first word of `program`.
    fn new(program: &[u32]) -> Self {
        let mut machine = Self::default();
        machine.ram.set(RESET_VECTOR, lui(30, BASE >> 16));
        machine
            .ram
            .set(RESET_VECTOR + 4, ori(30, 30, BASE & 0xffff));
        machine.ram.set(RESET_VECTOR + 8, jr(30));
        machine.steps(4);
        machine.load(BASE, program);
        machine.ram.log.clear();
        machine
    }

    fn load(&mut self, address: u32, program: &[u32]) {
        let mut at = address;
        for &word in program {
            self.ram.set(at, word);
            at += 4;
        }
    }

    fn step(&mut self) -> Step {
        let step = self.cpu.step(&mut self.ram, &mut self.cop2);
        // What the CPU keeps beside its state follows from the state.
        let mut rebuilt = Cpu::new();
        rebuilt.restore(self.cpu.snapshot()).unwrap();
        assert!(rebuilt == self.cpu, "after {step:x?}");
        step
    }

    fn steps(&mut self, count: usize) -> Step {
        let mut last = self.step();
        for _ in 1..count {
            last = self.step();
        }
        last
    }

    fn reg(&self, index: usize) -> u32 {
        self.cpu.registers()[index]
    }
}

/// Runs a whole program and returns the machine.
fn run(program: &[u32]) -> Machine {
    let mut machine = Machine::new(program);
    machine.steps(program.len());
    machine
}

fn i(op: u32, rs: u32, rt: u32, imm: u32) -> u32 {
    (op << 26) | (rs << 21) | (rt << 16) | (imm & 0xffff)
}
fn r(funct: u32, rs: u32, rt: u32, rd: u32) -> u32 {
    (rs << 21) | (rt << 16) | (rd << 11) | funct
}
fn lui(rt: u32, imm: u32) -> u32 {
    i(0x0f, 0, rt, imm)
}
fn ori(rt: u32, rs: u32, imm: u32) -> u32 {
    i(0x0d, rs, rt, imm)
}
fn jr(rs: u32) -> u32 {
    r(0x08, rs, 0, 0)
}
fn mtc0(rt: u32, rd: u32) -> u32 {
    (0x10 << 26) | (4 << 21) | (rt << 16) | (rd << 11)
}
fn mfc0(rt: u32, rd: u32) -> u32 {
    (0x10 << 26) | (rt << 16) | (rd << 11)
}
const RFE: u32 = 0x4200_0010;
const SYSCALL: u32 = 0x0c;

/// `lui` / `ori` pairs that set the registers.
fn li(pairs: &[(u32, u32)]) -> Vec<u32> {
    let pair = |&(reg, value): &(u32, u32)| [lui(reg, value >> 16), ori(reg, reg, value & 0xffff)];
    pairs.iter().flat_map(pair).collect()
}

fn with(pairs: &[(u32, u32)], code: &[u32]) -> Vec<u32> {
    let mut program = li(pairs);
    program.extend_from_slice(code);
    program
}

/// The value one register operation leaves in r3 for r1 = `a`, r2 = `b`.
fn alu(funct: u32, a: u32, b: u32) -> u32 {
    run(&with(&[(1, a), (2, b)], &[r(funct, 1, 2, 3)])).reg(3)
}

/// The primary and secondary opcode tables of reference 1.
#[test]
fn decode_table_matches_the_document() {
    let reserved_primary = [
        0x14, 0x15, 0x16, 0x17, 0x18, 0x19, 0x1a, 0x1b, 0x1c, 0x1d, 0x1e, 0x1f, 0x27, 0x2c, 0x2d,
        0x2f, 0x34, 0x35, 0x36, 0x37, 0x3c, 0x3d, 0x3e, 0x3f,
    ];
    for op in 0..64u32 {
        let reserved = decode(Word(op << 26)) == Op::Reserved;
        assert_eq!(reserved, reserved_primary.contains(&op), "primary {op:#x}");
    }
    let defined_secondary = [
        0x00, 0x02, 0x03, 0x04, 0x06, 0x07, 0x08, 0x09, 0x0c, 0x0d, 0x10, 0x11, 0x12, 0x13, 0x18,
        0x19, 0x1a, 0x1b, 0x20, 0x21, 0x22, 0x23, 0x24, 0x25, 0x26, 0x27, 0x2a, 0x2b,
    ];
    for funct in 0..64u32 {
        let defined = decode(Word(funct)) != Op::Reserved;
        assert_eq!(defined, defined_secondary.contains(&funct), "{funct:#x}");
    }
    let table = [
        (0x02, Op::J),
        (0x03, Op::Jal),
        (0x04, Op::Beq),
        (0x05, Op::Bne),
        (0x06, Op::Blez),
        (0x07, Op::Bgtz),
        (0x08, Op::Addi),
        (0x09, Op::Addiu),
        (0x0a, Op::Slti),
        (0x0b, Op::Sltiu),
        (0x0c, Op::Andi),
        (0x0d, Op::Ori),
        (0x0e, Op::Xori),
        (0x0f, Op::Lui),
        (0x20, Op::Lb),
        (0x21, Op::Lh),
        (0x22, Op::Lwl),
        (0x23, Op::Lw),
        (0x24, Op::Lbu),
        (0x25, Op::Lhu),
        (0x26, Op::Lwr),
        (0x28, Op::Sb),
        (0x29, Op::Sh),
        (0x2a, Op::Swl),
        (0x2b, Op::Sw),
        (0x2e, Op::Swr),
        (0x32, Op::Lwc2),
        (0x3a, Op::Swc2),
    ];
    for (op, expected) in table {
        assert_eq!(decode(Word(op << 26)), expected, "primary {op:#x}");
    }
}

#[test]
fn coprocessor_encodings() {
    let cop = |number: u32, rs: u32| Word(((0x10 + number) << 26) | (rs << 21));
    assert_eq!(decode(cop(0, 0)), Op::Mfc0);
    assert_eq!(decode(cop(0, 4)), Op::Mtc0);
    assert_eq!(decode(cop(0, 2)), Op::Reserved);
    assert_eq!(decode(cop(0, 8)), Op::CoprocessorUnusable(0));
    assert_eq!(decode(Word(RFE)), Op::Rfe);
    // The four translation-buffer commands do not exist.
    for command in [1, 2, 6, 8] {
        assert_eq!(decode(Word(0x4200_0000 | command)), Op::Reserved);
    }
    assert_eq!(decode(cop(2, 0)), Op::Mfc2);
    assert_eq!(decode(cop(2, 2)), Op::Cfc2);
    assert_eq!(decode(cop(2, 4)), Op::Mtc2);
    assert_eq!(decode(cop(2, 6)), Op::Ctc2);
    assert_eq!(decode(cop(2, 8)), Op::Bc2f);
    assert_eq!(decode(Word(0x4901_0000)), Op::Bc2t);
    assert_eq!(decode(cop(2, 0x10)), Op::Cop2Command);
    assert_eq!(decode(cop(1, 0)), Op::CoprocessorUnusable(1));
    assert_eq!(decode(cop(3, 0)), Op::CoprocessorUnusable(3));
}

#[test]
fn register_arithmetic() {
    assert_eq!(alu(0x21, 0xffff_ffff, 2), 1);
    assert_eq!(alu(0x23, 1, 2), 0xffff_ffff);
    assert_eq!(alu(0x24, 0xff00_ff00, 0x0ff0_0ff0), 0x0f00_0f00);
    assert_eq!(alu(0x25, 0xff00_ff00, 0x0ff0_0ff0), 0xfff0_fff0);
    assert_eq!(alu(0x26, 0xff00_ff00, 0x0ff0_0ff0), 0xf0f0_f0f0);
    assert_eq!(alu(0x27, 0xff00_ff00, 0x0ff0_0ff0), 0x000f_000f);
    assert_eq!(alu(0x2a, 0x8000_0000, 1), 1);
    assert_eq!(alu(0x2b, 0x8000_0000, 1), 0);
    // Variable shifts use five bits of the first register.
    assert_eq!(alu(0x04, 33, 0x8000_0001), 2);
    assert_eq!(alu(0x06, 33, 0x8000_0001), 0x4000_0000);
    assert_eq!(alu(0x07, 33, 0x8000_0001), 0xc000_0000);
}

#[test]
fn immediate_arithmetic() {
    let one = |op, a, imm| run(&with(&[(1, a)], &[i(op, 1, 3, imm)])).reg(3);
    assert_eq!(one(0x09, 1, 0xffff), 0);
    assert_eq!(one(0x0a, 0xffff_fffe, 0xffff), 1);
    // The immediate is sign extended, then compared unsigned.
    assert_eq!(one(0x0b, 0x8000, 0x8000), 1);
    assert_eq!(one(0x0c, 0xffff_ffff, 0x8001), 0x8001);
    assert_eq!(one(0x0d, 0x1_0000, 0x8001), 0x1_8001);
    assert_eq!(one(0x0e, 0xffff_ffff, 0x8001), 0xffff_7ffe);
    let shift = |funct, amount: u32| {
        run(&with(
            &[(2, 0x8000_0010)],
            &[r(funct, 0, 2, 3) | (amount << 6)],
        ))
        .reg(3)
    };
    assert_eq!(shift(0x00, 4), 0x100);
    assert_eq!(shift(0x02, 4), 0x0800_0001);
    assert_eq!(shift(0x03, 4), 0xf800_0001);
}

#[test]
fn register_zero_stays_zero() {
    assert_eq!(run(&[ori(0, 0, 5)]).reg(0), 0);
    let mut machine = run(&with(&[(1, BASE)], &[i(0x23, 1, 0, 0), NOP]));
    machine.step();
    assert_eq!(machine.reg(0), 0);
}

#[test]
fn overflow_traps_and_keeps_the_destination() {
    for (code, a, b) in [
        (r(0x20, 1, 2, 3), 0x7fff_ffff, 1),
        (r(0x22, 1, 2, 3), 0x8000_0000, 1),
        (i(0x08, 1, 3, 0xffff), 0x8000_0000, 0),
    ] {
        let mut machine = Machine::new(&with(&[(1, a), (2, b), (3, 7)], &[code]));
        let step = machine.steps(7);
        assert_eq!(step.exception.map(|e| e.code), Some(Excode::Overflow));
        assert_eq!(machine.reg(3), 7);
    }
    assert_eq!(alu(0x20, 0x7fff_fffe, 1), 0x7fff_ffff);
    assert_eq!(alu(0x22, 0x8000_0001, 1), 0x8000_0000);
}

#[test]
fn multiply_and_divide_results() {
    let hi_lo = |funct, a, b| {
        let machine = run(&with(&[(1, a), (2, b)], &[r(funct, 1, 2, 0)]));
        machine.cpu.hi_lo()
    };
    assert_eq!(hi_lo(0x18, 0xffff_ffff, 2), (0xffff_ffff, 0xffff_fffe));
    assert_eq!(hi_lo(0x19, 0xffff_ffff, 2), (1, 0xffff_fffe));
    // The remainder takes the sign of the dividend.
    assert_eq!(hi_lo(0x1a, 0xffff_fff9, 2), (0xffff_ffff, 0xffff_fffd));
    assert_eq!(hi_lo(0x1b, 7, 2), (1, 3));
    // Division errors, all four rows of the document's table.
    assert_eq!(hi_lo(0x1b, 5, 0), (5, 0xffff_ffff));
    assert_eq!(hi_lo(0x1a, 5, 0), (5, 0xffff_ffff));
    assert_eq!(hi_lo(0x1a, 0x8000_0000, 0), (0x8000_0000, 1));
    assert_eq!(hi_lo(0x1a, 0x8000_0000, 0xffff_ffff), (0, 0x8000_0000));
}

/// Cycles from the start of the operation to the end of an immediate read.
fn muldiv_cycles(funct: u32, a: u32) -> u32 {
    let program = with(&[(1, a), (2, 3)], &[r(funct, 1, 2, 0), r(0x12, 0, 0, 3)]);
    let mut machine = Machine::new(&program);
    let start = machine.steps(5).cycles;
    start + machine.step().cycles - 1
}

#[test]
fn multiply_time_depends_on_the_first_operand() {
    let unsigned = [
        (0, 6),
        (0x7ff, 6),
        (0x800, 9),
        (0xf_ffff, 9),
        (0x10_0000, 13),
        (0xffff_ffff, 13),
    ];
    for (a, cycles) in unsigned {
        assert_eq!(muldiv_cycles(0x19, a), cycles, "multu {a:#x}");
    }
    let signed = [
        (0x7ff, 6),
        (0xffff_f800, 6),
        (0xffff_f7ff, 9),
        (0xfff0_0000, 9),
        (0xffef_ffff, 13),
        (0x8000_0000, 13),
    ];
    for (a, cycles) in signed {
        assert_eq!(muldiv_cycles(0x18, a), cycles, "mult {a:#x}");
    }
    assert_eq!(muldiv_cycles(0x1a, 1), 36);
    assert_eq!(muldiv_cycles(0x1b, 1), 36);
}

#[test]
fn other_work_hides_the_multiply_time() {
    let mut program = with(&[(1, 0), (2, 3)], &[r(0x19, 1, 2, 0)]);
    program.extend([NOP; 6]);
    program.push(r(0x12, 0, 0, 3));
    assert_eq!(run_last(&program).cycles, 1);
}

fn run_last(program: &[u32]) -> Step {
    Machine::new(program).steps(program.len())
}

#[test]
fn loads_arrive_one_instruction_late() {
    let data = BASE + 0x100;
    let mut machine = Machine::new(&with(
        &[(1, data), (2, 7)],
        &[
            i(0x23, 1, 2, 0),
            r(0x21, 2, 0, 3),
            r(0x21, 2, 0, 4),
            // Two loads of one register: the first never lands.
            i(0x23, 1, 2, 4),
            i(0x23, 1, 2, 0),
            r(0x21, 2, 0, 5),
            r(0x21, 2, 0, 6),
            // A write in the delay beats the load.
            i(0x23, 1, 2, 4),
            ori(2, 0, 9),
            r(0x21, 2, 0, 7),
        ],
    ));
    machine.load(data, &[0x1234_5678, 0xdead_beef]);
    machine.steps(14);
    assert_eq!((machine.reg(3), machine.reg(4)), (7, 0x1234_5678));
    assert_eq!((machine.reg(5), machine.reg(6)), (0x1234_5678, 0x1234_5678));
    assert_eq!(machine.reg(7), 9);
}

/// The second load of a register replaces the first one only if it succeeds.
#[test]
fn a_load_lands_when_the_next_load_of_its_register_fails() {
    let data = BASE + 0x100;
    let mut machine = Machine::new(&with(
        &[(1, data), (2, 7), (4, 0x9000_0000)],
        &[i(0x23, 1, 2, 0), i(0x23, 4, 2, 0)],
    ));
    machine.load(data, &[0x1234_5678]);
    machine.steps(7);
    assert_eq!(machine.reg(2), 7);
    assert!(machine.step().exception.is_some());
    assert_eq!(machine.reg(2), 0x1234_5678);
    assert_eq!(machine.cpu.load_in_flight(), None);
}

/// The value on its way to register 0 is part of the state, and the register
/// stays zero.
#[test]
fn a_load_of_register_zero_merges_in_flight() {
    let data = BASE + 0x100;
    let mut machine = Machine::new(&with(
        &[(1, data)],
        &[i(0x23, 1, 0, 4), i(0x26, 1, 0, 1), NOP],
    ));
    machine.load(data, &[0x4433_2211, 0x8877_6655]);
    machine.steps(4);
    let load = machine.cpu.load_in_flight().expect("a load in flight");
    assert_eq!((load.register(), load.value()), (0, 0x8844_3322));
    machine.step();
    assert_eq!(machine.reg(0), 0);
}

#[test]
fn narrow_loads_extend() {
    let data = BASE + 0x100;
    let load = |op, offset| {
        let mut machine = Machine::new(&with(&[(1, data)], &[i(op, 1, 3, offset), NOP]));
        machine.load(data, &[0x8001_7f80]);
        machine.steps(4);
        machine.reg(3)
    };
    assert_eq!(load(0x20, 0), 0xffff_ff80);
    assert_eq!(load(0x24, 0), 0x80);
    assert_eq!(load(0x20, 1), 0x7f);
    assert_eq!(load(0x21, 2), 0xffff_8001);
    assert_eq!(load(0x25, 2), 0x8001);
}

#[test]
fn unaligned_loads_and_stores() {
    let data = BASE + 0x100;
    // Register 0xaabbccdd, memory 0x44332211 (bytes 11 22 33 44).
    let lwl = [0x11bb_ccdd, 0x2211_ccdd, 0x3322_11dd, 0x4433_2211];
    let lwr = [0x4433_2211, 0xaa44_3322, 0xaabb_4433, 0xaabb_cc44];
    let swl = [0x4433_22aa, 0x4433_aabb, 0x44aa_bbcc, 0xaabb_ccdd];
    let swr = [0xaabb_ccdd, 0xbbcc_dd11, 0xccdd_2211, 0xdd33_2211];
    let access = |op, offset| {
        let program = with(&[(1, data), (2, 0xaabb_ccdd)], &[i(op, 1, 2, offset), NOP]);
        let mut machine = Machine::new(&program);
        machine.load(data, &[0x4433_2211]);
        machine.steps(6);
        (machine.reg(2), machine.ram.word(data))
    };
    for offset in 0..4u32 {
        let at = offset as usize;
        assert_eq!(access(0x22, offset).0, lwl[at], "lwl {offset}");
        assert_eq!(access(0x26, offset).0, lwr[at], "lwr {offset}");
        assert_eq!(access(0x2a, offset).1, swl[at], "swl {offset}");
        assert_eq!(access(0x2e, offset).1, swr[at], "swr {offset}");
    }
}

#[test]
fn an_unaligned_pair_needs_no_delay() {
    let data = BASE + 0x100;
    let mut machine = Machine::new(&with(
        &[(1, data)],
        &[i(0x22, 1, 2, 4), i(0x26, 1, 2, 1), NOP],
    ));
    machine.load(data, &[0x4433_2211, 0x8877_6655]);
    machine.steps(5);
    assert_eq!(machine.reg(2), 0x5544_3322);
}

#[test]
fn a_narrow_store_drives_the_whole_register() {
    let program = with(&[(1, BASE + 0x100), (2, 0xaabb_ccdd)], &[i(0x28, 1, 2, 1)]);
    let machine = run(&program);
    assert_eq!(
        machine.ram.log.last(),
        Some(&('s', BASE + 0x101, 0xaabb_ccdd))
    );
    assert_eq!(machine.ram.word(BASE + 0x100), 0x0000_dd00);
}

#[test]
fn address_errors_set_the_bad_address() {
    for (op, offset, code) in [
        (0x21, 1, Excode::AddressLoad),
        (0x23, 2, Excode::AddressLoad),
        (0x29, 1, Excode::AddressStore),
        (0x2b, 3, Excode::AddressStore),
    ] {
        let mut machine = Machine::new(&with(&[(1, BASE)], &[i(op, 1, 2, offset)]));
        let exception = machine.steps(3).exception.expect("address error");
        assert_eq!((exception.code, exception.epc), (code, BASE + 8));
        assert_eq!(machine.cpu.cop0(8), Some(BASE + offset));
    }
}

#[test]
fn a_bus_error_leaves_the_bad_address_alone() {
    let mut machine = Machine::new(&with(&[(1, 0x9000_0000)], &[i(0x23, 1, 2, 0)]));
    let exception = machine.steps(3).exception.expect("bus error");
    assert_eq!(exception.code, Excode::BusData);
    assert_eq!(machine.cpu.cop0(8), Some(0));
}

#[test]
fn a_jump_to_a_bad_address_faults_at_the_target() {
    let mut machine = Machine::new(&with(&[(1, BASE + 0x102)], &[jr(1), NOP]));
    let exception = machine.steps(5).exception.expect("address error");
    assert_eq!(exception.code, Excode::AddressLoad);
    assert_eq!(exception.epc, BASE + 0x102);
    assert_eq!(machine.cpu.cop0(8), Some(BASE + 0x102));

    let mut machine = Machine::new(&with(&[(1, 0x9000_0000)], &[jr(1), NOP]));
    let exception = machine.steps(5).exception.expect("bus error");
    assert_eq!(
        (exception.code, exception.epc),
        (Excode::BusFetch, 0x9000_0000)
    );
}

#[test]
fn branch_conditions() {
    // (primary opcode, rt field, r1, taken)
    let cases = [
        (0x04, 2, 5, true),
        (0x04, 2, 6, false),
        (0x05, 2, 6, true),
        (0x05, 2, 5, false),
        (0x06, 0, 0, true),
        (0x06, 0, 0x8000_0000, true),
        (0x06, 0, 1, false),
        (0x07, 0, 1, true),
        (0x07, 0, 0, false),
        (0x01, 0, 0xffff_ffff, true),
        (0x01, 0, 0, false),
        (0x01, 1, 0, true),
        (0x01, 1, 0xffff_ffff, false),
    ];
    for (op, rt, value, taken) in cases {
        let mut machine = Machine::new(&with(
            &[(1, value), (2, 5)],
            &[i(op, 1, rt, 0xfffc), ori(4, 0, 1)],
        ));
        machine.steps(6);
        assert_eq!(machine.reg(4), 1, "the delay slot always runs");
        let next = if taken { BASE + 0x04 } else { BASE + 0x18 };
        assert_eq!(
            machine.cpu.pc(),
            next,
            "op {op:#x} rt {rt} value {value:#x}"
        );
    }
}

#[test]
fn the_geometry_condition_is_always_false() {
    for (word, next) in [(0x4900_0010, BASE + 0x50), (0x4901_0010, BASE + 0x14)] {
        let program = with(&[(1, 0x4000_0000)], &[mtc0(1, 12), word, NOP]);
        assert_eq!(run(&program).cpu.pc(), next);
    }
}

#[test]
fn linking_forms() {
    // The link is written whether or not the branch is taken, and the
    // comparison reads r31 before the link.
    for (rt, ra, taken) in [
        (0x10, 0xffff_ffff, true),
        (0x10, 0, false),
        (0x11, 0, true),
        (0x11, 0xffff_ffff, false),
    ] {
        let mut machine = Machine::new(&with(&[(31, ra)], &[i(1, 31, rt, 0x10), NOP]));
        machine.steps(4);
        assert_eq!(machine.reg(31), BASE + 0x10);
        let next = if taken { BASE + 0x4c } else { BASE + 0x10 };
        assert_eq!(machine.cpu.pc(), next);
    }
    let target = BASE + 0x200;
    let machine = run(&[(3 << 26) | ((target >> 2) & 0x03ff_ffff), NOP]);
    assert_eq!((machine.cpu.pc(), machine.reg(31)), (target, BASE + 8));
    // The jump target is read before the link register is written.
    let machine = run(&with(&[(5, target)], &[r(0x09, 5, 0, 5), NOP]));
    assert_eq!((machine.cpu.pc(), machine.reg(5)), (target, BASE + 0x10));
}

#[test]
fn an_exception_in_a_delay_slot() {
    let taken = |condition: u32| {
        let mut machine = Machine::new(&[i(0x04, 0, condition, 0x10), SYSCALL]);
        machine.load(BASE - 4, &[ori(2, 0, 1)]);
        let step = machine.steps(2);
        (step.exception.expect("system call"), machine)
    };
    let (exception, machine) = taken(0);
    assert_eq!(exception.epc, BASE);
    assert_eq!(machine.cpu.cop0(13), Some(0xc000_0020));
    assert_eq!(machine.cpu.cop0(6), Some(BASE + 0x44));
    // r30 is not zero: the branch is not taken and TAR keeps its value.
    let (exception, machine) = taken(30);
    assert_eq!(exception.epc, BASE);
    assert_eq!(machine.cpu.cop0(13), Some(0x8000_0020));
    assert_eq!(machine.cpu.cop0(6), Some(0));
}

#[test]
fn exception_entry_and_return() {
    let mut machine = Machine::new(&with(&[(1, 0x0000_0015)], &[mtc0(1, 12), SYSCALL]));
    let exception = machine.steps(4).exception.expect("system call");
    assert_eq!(exception.vector, 0x8000_0080);
    // 01 01 01 shifts to 01 01 00.
    assert_eq!(machine.cpu.cop0(12), Some(0x14));
    machine.load(0x8000_0080, &[RFE]);
    machine.step();
    // Bits 5..4 stay.
    assert_eq!(machine.cpu.cop0(12), Some(0x15));

    let mut machine = Machine::new(&[SYSCALL]);
    let exception = machine.step().exception.expect("system call");
    assert_eq!(exception.vector, 0xbfc0_0180);
}

/// One instruction runs at the first target, and the second target counts
/// from there.
#[test]
fn a_branch_in_a_delay_slot() {
    let mut machine = Machine::new(&[i(0x04, 0, 0, 0x10), i(0x04, 0, 0, 0x20)]);
    machine.steps(2);
    assert_eq!(machine.cpu.pc(), BASE + 0x44);
    machine.step();
    assert_eq!(machine.cpu.pc(), BASE + 0xc4);
    // A linking branch there returns to the word after the first target.
    let mut machine = Machine::new(&[i(0x04, 0, 0, 0x10), i(0x01, 0, 0x11, 0x20)]);
    machine.steps(2);
    assert_eq!(machine.reg(31), BASE + 0x48);
}

#[test]
fn trap_codes() {
    for (word, code) in [
        (SYSCALL, Excode::Syscall),
        (0x0d, Excode::Breakpoint),
        (0x5000_0000, Excode::Reserved),
        (0x01, Excode::Reserved),
        (mfc0(1, 0), Excode::Reserved),
        (0x4400_0000, Excode::CoprocessorUnusable),
    ] {
        let mut machine = Machine::new(&[word]);
        let exception = machine.step().exception.expect("trap");
        assert_eq!(exception.code, code, "{word:#x}");
    }
    // CAUSE bits 29..28 repeat bits 27..26 of any instruction that traps.
    let mut machine = Machine::new(&[i(0x23, 0, 1, 1)]);
    machine.step();
    assert_eq!(machine.cpu.cop0(13), Some(0x3000_0010));
    let values = [
        (Excode::Interrupt, 0),
        (Excode::AddressLoad, 4),
        (Excode::AddressStore, 5),
        (Excode::BusFetch, 6),
        (Excode::BusData, 7),
        (Excode::Syscall, 8),
        (Excode::Breakpoint, 9),
        (Excode::Reserved, 10),
        (Excode::CoprocessorUnusable, 11),
        (Excode::Overflow, 12),
    ];
    for (code, value) in values {
        assert_eq!(code.value(), value);
    }
}

#[test]
fn coprocessor_use_rules() {
    // Coprocessor 2 without its enable bit; CAUSE names the unit.
    let mut machine = Machine::new(&[0x4a00_0001]);
    machine.step();
    assert_eq!(machine.cpu.cop0(13), Some(0x2000_002c));
    // User mode: SR is out of reach, registers 16 to 31 are not.
    let program = with(&[(1, 0x0000_0002)], &[mtc0(1, 12)]);
    let user = |word| {
        let mut machine = Machine::new(&program);
        machine.steps(3);
        // Continue in the user segment, where the same memory answers.
        machine.cpu.set_pc(0x1000 + 0x0c);
        machine.load(BASE + 0x0c, &[word]);
        machine.step().exception.map(|exception| exception.code)
    };
    assert_eq!(user(mfc0(2, 12)), Some(Excode::CoprocessorUnusable));
    assert_eq!(user(mfc0(2, 16)), None);
    // Kernel addresses are an address error there.
    assert_eq!(user(i(0x23, 30, 2, 0)), Some(Excode::AddressLoad));
}

/// Collects the canonical encoding of a state.
#[derive(Default)]
struct Bytes(Vec<u8>);

impl Put for Bytes {
    fn put(&mut self, bytes: &[u8]) {
        self.0.extend_from_slice(bytes);
    }
}

const SR_LINE: u32 = 0x0000_0401;

#[test]
fn external_interrupts() {
    let program = with(&[(1, SR_LINE)], &[mtc0(1, 12), ori(2, 0, 1), ori(3, 0, 1)]);
    let mut machine = Machine::new(&program);
    machine.steps(3);
    machine.cpu.set_irq(true);
    let step = machine.step();
    let exception = step.exception.expect("interrupt");
    assert_eq!(
        (exception.code, exception.epc),
        (Excode::Interrupt, BASE + 0x0c)
    );
    assert_eq!(machine.reg(2), 0);
    // Bits 29..28 come from the instruction that did not run, an ORI.
    assert_eq!(machine.cpu.cop0(13), Some(0x1000_0000 | cop0::CAUSE_LINE));
    // CAUSE follows the line; it is not latched in the core.
    machine.cpu.set_irq(false);
    assert_eq!(machine.cpu.cop0(13), Some(0x1000_0000));
    // Masked, and disabled.
    for sr in [0x0000_0001, 0x0000_0400] {
        let mut machine = Machine::new(&with(&[(1, sr)], &[mtc0(1, 12), NOP]));
        machine.steps(3);
        machine.cpu.set_irq(true);
        assert_eq!(machine.step().exception, None);
    }
}

#[test]
fn software_interrupts() {
    let program = with(
        &[(1, 0x0201), (2, 0xffff_ffff)],
        &[mtc0(1, 12), mtc0(2, 13), NOP],
    );
    let mut machine = Machine::new(&program);
    let exception = machine.steps(7).exception.expect("software interrupt");
    assert_eq!(exception.code, Excode::Interrupt);
    // Only bits 9..8 are writable.
    assert_eq!(machine.cpu.cop0(13), Some(0x0300));
}

#[test]
fn an_interrupt_beats_a_failed_fetch() {
    let program = with(
        &[(1, SR_LINE), (2, 0x9000_0000)],
        &[mtc0(1, 12), jr(2), NOP],
    );
    let mut machine = Machine::new(&program);
    machine.steps(7);
    machine.cpu.set_irq(true);
    let exception = machine.step().exception.expect("interrupt");
    assert_eq!(
        (exception.code, exception.epc),
        (Excode::Interrupt, 0x9000_0000)
    );
}

#[test]
fn a_load_completes_when_an_interrupt_follows() {
    let program = with(
        &[(1, SR_LINE), (4, BASE + 0x100)],
        &[mtc0(1, 12), i(0x23, 4, 2, 0), NOP],
    );
    let mut machine = Machine::new(&program);
    machine.load(BASE + 0x100, &[0x55]);
    machine.steps(6);
    machine.cpu.set_irq(true);
    assert!(machine.step().exception.is_some());
    assert_eq!(machine.reg(2), 0x55);
}

#[test]
fn a_geometry_command_runs_under_an_interrupt() {
    let command = 0x4a18_0001;
    let program = with(&[(1, 0x4000_0401)], &[mtc0(1, 12), command]);
    let mut machine = Machine::new(&program);
    machine.steps(3);
    machine.cpu.set_irq(true);
    let step = machine.step();
    assert_eq!(step.exception.map(|e| e.epc), Some(BASE + 0x0c));
    assert_eq!(machine.cop2.commands, [0x18_0001]);
    assert_eq!(step.cycles, 16);
}

#[test]
fn coprocessor_two_moves() {
    let data = BASE + 0x100;
    let cop2 = |rs: u32, rt: u32, rd: u32| (0x12 << 26) | (rs << 21) | (rt << 16) | (rd << 11);
    let program = with(
        &[(1, 0x4000_0000), (2, 0x1234), (4, data)],
        &[
            mtc0(1, 12),
            cop2(4, 2, 5),
            cop2(6, 2, 7),
            cop2(0, 3, 5),
            cop2(2, 6, 7),
            i(0x32, 4, 9, 0),
            i(0x3a, 4, 5, 4),
            NOP,
        ],
    );
    let mut machine = Machine::new(&program);
    machine.load(data, &[0xcafe]);
    machine.steps(program.len());
    assert_eq!((machine.reg(3), machine.reg(6)), (0x1234, 0x1234));
    assert_eq!(machine.cop2.data[9], 0xcafe);
    assert_eq!(machine.ram.word(data + 4), 0x1234);
}

/// A store to the cache control word.
fn cache_control(value: u32) -> Vec<u32> {
    with(&[(20, value), (21, CACHE_CONTROL)], &[i(0x2b, 21, 20, 0)])
}

/// Enters a cached line at `word` and returns the word addresses fetched.
fn refill(control: u32, word: u32) -> Vec<u32> {
    let target = 0x8000_2000 + word * 4;
    let mut program = cache_control(control);
    program.extend(with(&[(1, target)], &[jr(1), NOP]));
    let mut machine = Machine::new(&program);
    machine.steps(program.len());
    machine.ram.log.clear();
    machine.step();
    let fetches = machine.ram.fetches();
    fetches.iter().map(|address| (address & 0xf) / 4).collect()
}

#[test]
fn cache_refill_extent() {
    const FOUR: u32 = 0x0000_0900;
    const TWO: u32 = 0x0000_0800;
    assert_eq!(refill(FOUR, 0), [0, 1, 2, 3]);
    assert_eq!(refill(FOUR, 1), [1, 2, 3]);
    assert_eq!(refill(FOUR, 2), [2, 3]);
    assert_eq!(refill(FOUR, 3), [3]);
    assert_eq!(refill(TWO, 0), [0, 1]);
    assert_eq!(refill(TWO, 1), [1, 2, 3]);
    // Disabled: every fetch is a single bus access.
    assert_eq!(refill(0, 0), [0]);
}

/// A loop of nine instructions that runs five times, after the steps that
/// prepare it.
fn counting_loop(control: u32) -> Machine {
    let mut program = cache_control(control);
    program.extend(with(
        &[(8, 5), (9, 0x8000_6000), (10, 3), (1, 0x0000_0401)],
        &[mtc0(1, 12)],
    ));
    let steps = program.len();
    program.extend([
        r(0x21, 11, 10, 11),
        r(0x18, 11, 8, 0),
        i(0x2b, 9, 11, 0),
        i(0x23, 9, 12, 0),
        r(0x12, 0, 0, 13),
        r(0x21, 14, 12, 14),
        i(0x09, 8, 8, 0xffff),
        i(0x05, 8, 0, 0xfff8),
        r(0x21, 15, 13, 15),
    ]);
    let mut machine = Machine::new(&program);
    machine.steps(steps);
    machine
}

#[test]
fn a_cached_loop_does_what_an_uncached_one_does() {
    let mut cached = counting_loop(0x900);
    let mut plain = counting_loop(0);
    for step in 0..45 {
        if step == 9 {
            cached.ram.log.clear();
            plain.ram.log.clear();
        }
        assert_eq!(cached.step(), plain.step());
        assert_eq!(cached.cpu.registers(), plain.cpu.registers());
    }
    // 3 + 6 + 9 + 12 + 15, then the products with 5, 4, 3, 2 and 1.
    assert_eq!((cached.reg(14), cached.reg(15)), (45, 105));
    // From the second pass on, only the uncached one fetches.
    assert_eq!(cached.ram.fetches().len(), 0);
    assert_eq!(plain.ram.fetches().len(), 36);
}

#[test]
fn a_cached_loop_still_sees_interrupts_and_the_mode() {
    let mut machine = counting_loop(0x900);
    machine.steps(13);
    machine.cpu.set_irq(true);
    let code = |step: Step| step.exception.map(|exception| exception.code);
    assert_eq!(code(machine.step()), Some(Excode::Interrupt));

    let mut machine = counting_loop(0x900);
    machine.steps(13);
    machine.cpu.set_cop0(12, cop0::SR_KUC);
    assert_eq!(code(machine.step()), Some(Excode::AddressLoad));
}

/// RAM that ends a run after `left` instructions.
#[derive(Default)]
struct Budget {
    ram: Ram,
    left: u32,
    cycles: Vec<u32>,
}

impl Bus for Budget {
    fn fetch(&mut self, address: u32) -> Result<u32, BusFault> {
        self.ram.fetch(address)
    }

    fn load(&mut self, address: u32, width: Width) -> Result<u32, BusFault> {
        self.ram.load(address, width)
    }

    fn store(&mut self, address: u32, width: Width, value: u32) -> Result<(), BusFault> {
        self.ram.store(address, width, value)
    }

    fn store_partial(&mut self, address: u32, value: u32, mask: u32) -> Result<(), BusFault> {
        self.ram.store_partial(address, value, mask)
    }

    fn spend(&mut self, cycles: u32) -> bool {
        self.cycles.push(cycles);
        self.left -= 1;
        self.left > 0
    }
}

#[test]
fn a_run_does_what_its_steps_do() {
    let mut stepped = counting_loop(0x900);
    let cycles: Vec<u32> = (0..45).map(|_| stepped.step().cycles).collect();

    let Machine {
        mut cpu,
        ram,
        mut cop2,
    } = counting_loop(0x900);
    let mut budget = Budget {
        ram,
        ..Budget::default()
    };
    for count in [1, 13, 31] {
        budget.left = count;
        assert_eq!(cpu.run(&mut budget, &mut cop2), count);
    }
    assert_eq!(cpu, stepped.cpu);
    assert_eq!(budget.cycles, cycles);
    assert_eq!(budget.ram.log, stepped.ram.log);
}

#[test]
fn stale_code_runs_until_the_cache_is_flushed() {
    let routine = 0x8000_2000;
    let call = with(&[(1, routine)], &[r(0x09, 1, 0, 31), NOP]);
    let body = |value| [jr(31), ori(8, 0, value)];
    let mut program = cache_control(0x900);
    program.extend(&call);
    let mut machine = Machine::new(&program);
    machine.load(routine, &body(1));
    machine.steps(program.len() + 2);
    assert_eq!(machine.reg(8), 1);

    // New code in memory: the cached copy still runs, in both cached
    // segments; the uncached segment sees the new code.
    machine.load(routine, &body(2));
    let again = |machine: &mut Machine, segment: u32| {
        let at = 0x8000_3000;
        machine.load(
            at,
            &with(&[(1, segment | 0x2000)], &[r(0x09, 1, 0, 31), NOP]),
        );
        machine.cpu.set_pc(at | 0xa000_0000);
        machine.steps(6);
        machine.reg(8)
    };
    assert_eq!(again(&mut machine, 0x8000_0000), 1);
    assert_eq!(again(&mut machine, 0x0000_0000), 1);
    assert_eq!(again(&mut machine, 0xa000_0000), 2);

    // The documented flush: tag mode, isolated, a zero to the line.
    let mut flush = cache_control(0x804);
    flush.extend(with(
        &[(2, 0x0001_0000)],
        &[mtc0(2, 12), i(0x2b, 0, 0, 0), mtc0(0, 12)],
    ));
    flush.extend(cache_control(0x900));
    machine.load(0x8000_4000, &flush);
    machine.cpu.set_pc(0xa000_4000);
    machine.steps(flush.len());
    assert_eq!(again(&mut machine, 0x8000_0000), 2);
}

#[test]
fn isolated_accesses_stay_in_the_cache() {
    // Write a tag with valid bits 0101, read it back at the same address
    // and at one whose tag differs, then a cached word without tag mode.
    let line = 0x0000_5040;
    let mut program = cache_control(0x804);
    program.extend(with(
        &[(1, line), (2, 0x0001_0000), (3, 0xffff_fff5), (4, 0xbeef)],
        &[
            mtc0(2, 12),
            i(0x2b, 1, 3, 0),
            i(0x23, 1, 5, 0),
            i(0x23, 1, 6, 0x1000),
            mtc0(0, 12),
        ],
    ));
    program.extend(cache_control(0x800));
    program.extend([mtc0(2, 12), i(0x2b, 1, 4, 4), i(0x23, 1, 7, 4), mtc0(0, 12)]);
    // Run uncached, so the program does not replace the lines it tests.
    let mut machine = Machine::new(&[]);
    machine.load(0xa000_4000, &program);
    machine.cpu.set_pc(0xa000_4000);
    machine.ram.log.clear();
    machine.steps(program.len());
    assert_eq!(machine.reg(5) & 0x1f, 0x15);
    assert_eq!(machine.reg(6) & 0x1f, 0x05);
    assert_eq!(machine.reg(7), 0xbeef);
    assert!(machine.ram.log.iter().all(|entry| entry.0 == 'f'));
}

#[test]
fn state_round_trip_inside_both_delays() {
    let program = with(
        &[(1, BASE + 0x100)],
        &[i(0x23, 1, 2, 0), i(0x04, 0, 0, 0x10), ori(3, 2, 0), NOP],
    );
    let start = || {
        let mut machine = Machine::new(&program);
        machine.load(BASE + 0x100, &[0x77]);
        machine
    };
    let mut whole = start();
    whole.steps(7);
    assert_eq!(whole.reg(3), 0x77);
    for stop in 1..7 {
        let mut copy = start();
        copy.steps(stop);
        let mut bytes = Bytes::default();
        copy.cpu.snapshot().put(&mut bytes);
        let mut snapshot = Snapshot::RESET;
        let mut reader = bytes.0.as_slice();
        snapshot.get(&mut reader).expect("same layout");
        assert!(reader.is_empty());
        copy.cpu = Cpu::new();
        copy.cpu.restore(&snapshot).expect("valid state");
        copy.steps(7 - stop);
        assert_eq!(copy.cpu, whole.cpu, "stop {stop}");
    }
}

#[test]
fn a_state_of_another_revision_is_refused() {
    let mut bytes = Bytes::default();
    Snapshot::RESET.put(&mut bytes);
    bytes.0[0] ^= 0x80;
    let mut other = Snapshot::RESET;
    other.get(&mut bytes.0.as_slice()).expect("same layout");
    let mut cpu = Cpu::new();
    assert!(cpu.restore(&other).is_err());
    assert_eq!(cpu, Cpu::new());
}

/// What a debugger reads and changes.
#[test]
fn a_debugger_sees_the_delays_and_edits_registers() {
    // LW T0, 0(ZERO); B +1; ORI T1, ZERO, 5
    let mut machine = Machine::new(&[i(0x23, 0, 8, 0), i(4, 0, 0, 1), ori(9, 0, 5)]);
    machine.ram.set(0, 0x1234_5678);
    machine.step();
    let load = machine.cpu.load_in_flight().unwrap();
    assert_eq!((load.register(), load.value()), (8, 0x1234_5678));
    assert_eq!(machine.cpu.delay_slot(), None);
    // The edit wins over the load.
    machine.cpu.set_register(8, 7);
    machine.cpu.set_register(0, 7);
    assert_eq!(machine.cpu.load_in_flight(), None);
    machine.step();
    assert_eq!(machine.cpu.delay_slot(), Some(true));
    assert_eq!((machine.reg(8), machine.reg(0)), (7, 0));

    machine.cpu.set_cop0(12, cop0::SR_IEC | cop0::CAUSE_LINE);
    assert!(machine.cpu.takes_interrupt(true));
    assert!(!machine.cpu.takes_interrupt(false));
}
