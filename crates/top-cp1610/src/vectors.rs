// SPDX-License-Identifier: MPL-2.0
//! Instruction vectors worked by hand from the CP-1600 users manual, May
//! 1975 (lib.rs reference \[1]). Each group names its section. Where the
//! manual is contradicted, the vector follows lib.rs and says so.

extern crate alloc;

use alloc::vec::Vec;

use crate::{
    Bus, Cpu, Event, FLAG_C, FLAG_O, FLAG_S, FLAG_Z, Flow, Lines, PC, Phase, SP,
    tests::{HANDLER, Memory, ORIGIN, QUIET, STACK, run_reset, set, start},
};

const S: u8 = FLAG_S;
const Z: u8 = FLAG_Z;
const O: u8 = FLAG_O;
const C: u8 = FLAG_C;
const ALL: u8 = S | Z | O | C;
const DATA: u16 = 0x0300;

/// One run of an instruction, with its `SDBD` prefix when it has one.
#[derive(Clone, Default)]
struct Vector<'a> {
    code: &'a [u16],
    /// Registers and flags before.
    given: &'a [(usize, u16)],
    flags: u8,
    /// Memory words before.
    words: &'a [(u16, u16)],
    /// Registers that change. The program counter moves past the code
    /// unless it is listed; every other register must stay.
    result: &'a [(usize, u16)],
    result_flags: u8,
    cycles: u8,
}

impl Vector<'_> {
    fn check(&self) -> Memory {
        let (mut cpu, mut memory) = start(self.code);
        set(&mut cpu, |registers| {
            for (index, value) in self.given {
                registers.r[*index] = *value;
            }
            registers.flags = self.flags;
        });
        for (address, value) in self.words {
            memory.words[usize::from(*address)] = *value;
        }
        let mut expected = *cpu.registers();
        expected.r[PC] = ORIGIN + u16::try_from(self.code.len()).unwrap();
        for (index, value) in self.result {
            expected.r[*index] = *value;
        }
        expected.flags = self.result_flags;
        let mut cycles = 0;
        if self.code[0] == 0x0001 {
            cycles += cpu.step(&mut memory, QUIET).cycles;
        }
        cycles += cpu.step(&mut memory, QUIET).cycles;
        let code = self.code;
        assert_eq!(
            cpu.registers(),
            &expected,
            "{code:04x?} {:#04x}",
            self.flags
        );
        assert_eq!(cycles, self.cycles, "{code:04x?}");
        memory
    }
}

/// §3.1.2 and §3.2.1: operation field, first operand, second operand, result
/// and flags. A compare has no result.
const ARITHMETIC: &[(u16, u16, u16, Option<u16>, u8)] = &[
    // ADD
    (3, 0x0001, 0x0002, Some(0x0003), 0),
    (3, 0xffff, 0x0001, Some(0x0000), Z | C),
    (3, 0x7fff, 0x0001, Some(0x8000), S | O),
    (3, 0x8000, 0x8000, Some(0x0000), Z | O | C),
    (3, 0x8000, 0xffff, Some(0x7fff), O | C),
    (3, 0xffff, 0xffff, Some(0xfffe), S | C),
    // SUB: carry means no borrow.
    (4, 0x0005, 0x0003, Some(0x0002), C),
    (4, 0x0003, 0x0005, Some(0xfffe), S),
    (4, 0x0005, 0x0005, Some(0x0000), Z | C),
    (4, 0x8000, 0x0001, Some(0x7fff), O | C),
    (4, 0x7fff, 0xffff, Some(0x8000), S | O),
    (4, 0x0000, 0x0000, Some(0x0000), Z | C),
    (4, 0x0000, 0x8000, Some(0x8000), S | O),
    // CMP
    (5, 0x0005, 0x0003, None, C),
    (5, 0x0003, 0x0005, None, S),
    (5, 0x0005, 0x0005, None, Z | C),
    (5, 0x8000, 0x0001, None, O | C),
    (5, 0x7fff, 0xffff, None, S | O),
];

/// The logical operations and the memory form of the move keep O and C. The
/// move into a register from memory keeps S and Z too.
const LOGICAL: &[(u16, u16, u16, u16, u8)] = &[
    // AND
    (6, 0xff00, 0x0ff0, 0x0f00, 0),
    (6, 0xf000, 0x8000, 0x8000, S),
    (6, 0xf0f0, 0x0f0f, 0x0000, Z),
    // XOR
    (7, 0xffff, 0x00ff, 0xff00, S),
    (7, 0x1234, 0x1234, 0x0000, Z),
    (7, 0x1200, 0x0034, 0x1234, 0),
];

/// Runs an operation on R0 and `right` through every addressing mode.
fn every_mode(operation: u16, left: u16, right: u16, result: u16, flags: u8, after: u8) {
    let external = 0x0200 | operation << 6;
    let check = |code: &[u16],
                 given: &[(usize, u16)],
                 words: &[(u16, u16)],
                 moved: Option<(usize, u16)>,
                 cycles: u8| {
        let mut before = Vec::from([(0, left)]);
        before.extend_from_slice(given);
        let mut changed = Vec::from([(0, result)]);
        changed.extend(moved);
        Vector {
            code,
            given: &before,
            flags,
            words,
            result: &changed,
            result_flags: after,
            cycles,
        }
        .check();
    };
    let one = &[(DATA, right)][..];
    let low = right & 0x00ff;
    let high = right >> 8;
    // Bits above the byte are not used.
    let two = &[(DATA, low | 0xab00), (DATA + 1, high | 0xcd00)][..];

    check(&[external, DATA], &[], one, None, 10);
    for pointer in 1..=3u16 {
        let register = usize::from(pointer);
        let code = external | pointer << 3;
        check(&[code], &[(register, DATA)], one, None, 8);
    }
    for pointer in 4..=5u16 {
        let register = usize::from(pointer);
        let code = external | pointer << 3;
        let at = &[(register, DATA)][..];
        check(&[code], at, one, Some((register, DATA + 1)), 8);
        check(&[0x0001, code], at, two, Some((register, DATA + 2)), 14);
    }
    let stack = &[(SP, DATA + 1)][..];
    check(&[external | 0o60], stack, one, Some((SP, DATA)), 11);
    check(&[external | 0o70, right], &[], &[], None, 8);
    let immediate = [0x0001, external | 0o70, low | 0xab00, high | 0xcd00];
    check(&immediate, &[], &[], None, 14);
}

#[test]
fn arithmetic_in_every_form() {
    for (operation, left, right, result, after) in ARITHMETIC {
        let result = result.unwrap_or(*left);
        for flags in [0, ALL] {
            every_mode(*operation, *left, *right, result, flags, *after);
            // §3.3.1: ADDR, SUBR, CMPR from R1 to R2.
            Vector {
                code: &[operation << 6 | 0o12],
                given: &[(1, *right), (2, *left)],
                flags,
                result: &[(2, result)],
                result_flags: *after,
                cycles: 6,
                ..Vector::default()
            }
            .check();
        }
    }
}

#[test]
fn logic_and_moves_in_every_form() {
    for (operation, left, right, result, sign_zero) in LOGICAL {
        for kept in [0, O | C] {
            let flags = kept | (sign_zero ^ (S | Z));
            every_mode(*operation, *left, *right, *result, flags, kept | sign_zero);
            // ANDR, XORR
            Vector {
                code: &[operation << 6 | 0o12],
                given: &[(1, *right), (2, *left)],
                flags,
                result: &[(2, *result)],
                result_flags: kept | sign_zero,
                cycles: 6,
                ..Vector::default()
            }
            .check();
        }
    }
    for value in [0x0000, 0x1234, 0x8765] {
        for flags in [0, ALL] {
            // MVI changes no flag.
            every_mode(2, 0x5555, value, value, flags, flags);
        }
    }
}

#[test]
fn byte_pairs_through_the_plain_pointers_repeat_one_word() {
    // §3.2.1: modes 1 to 3 after SDBD read the same byte twice.
    for pointer in 1..=3u16 {
        Vector {
            code: &[0x0001, 0x0280 | pointer << 3],
            given: &[(usize::from(pointer), DATA)],
            words: &[(DATA, 0xab12), (DATA + 1, 0xcd34)],
            result: &[(0, 0x1212)],
            cycles: 14,
            ..Vector::default()
        }
        .check();
    }
}

#[test]
fn register_moves_reach_every_register() {
    // §3.3.1 and the instruction table: one more cycle into R6 and R7.
    for (value, sign_zero) in [(0x0000, Z), (0x0180, 0), (0x8000, S)] {
        for target in 0..=7u16 {
            let source = u16::from(target == 0);
            Vector {
                code: &[0x0080 | source << 3 | target],
                given: &[(usize::from(source), value)],
                flags: O | C,
                result: &[(usize::from(target), value)],
                result_flags: O | C | sign_zero,
                cycles: if target >= 6 { 7 } else { 6 },
                ..Vector::default()
            }
            .check();
        }
    }
    // The program counter is already past the instruction when it is an
    // operand: ADDR R0, R7 skips two words, MOVR R7, R0 reads the next.
    Vector {
        code: &[0x00c7],
        given: &[(0, 2)],
        result: &[(PC, ORIGIN + 3)],
        cycles: 6,
        ..Vector::default()
    }
    .check();
    Vector {
        code: &[0x00b8],
        result: &[(0, ORIGIN + 1)],
        cycles: 6,
        ..Vector::default()
    }
    .check();
}

#[test]
fn stores_in_every_mode() {
    // §3.2.1 and Fig. 3.2.3 to 3.2.5. Stores change no flag.
    let store = |code: &[u16], given: &[(usize, u16)], moved: &[(usize, u16)], address, cycles| {
        let memory = Vector {
            code,
            given,
            flags: S | C,
            result: moved,
            result_flags: S | C,
            cycles,
            ..Vector::default()
        }
        .check();
        assert_eq!(memory.words[usize::from(address)], 0x9876, "{code:04x?}");
    };
    let value = (0, 0x9876);
    store(&[0x0240, DATA], &[value], &[], DATA, 11);
    for pointer in 1..=6u16 {
        let register = usize::from(pointer);
        let after = [(register, DATA + 1)];
        let moved: &[(usize, u16)] = if pointer >= 4 { &after[..] } else { &[] };
        let code = [0x0240 | pointer << 3];
        store(&code, &[value, (register, DATA)], moved, DATA, 9);
    }
    // MVOI writes into the program.
    store(&[0x0278, 0], &[value], &[], ORIGIN + 1, 9);
}

#[test]
fn single_register_operations() {
    // §3.3.3: operation field, value, flags before, result, flags after.
    const CASES: &[(u16, u16, u8, u16, u8)] = &[
        // INCR
        (1, 0xffff, O | C, 0x0000, Z | O | C),
        (1, 0x7fff, Z, 0x8000, S),
        (1, 0x0041, ALL, 0x0042, O | C),
        // DECR
        (2, 0x0000, Z, 0xffff, S),
        (2, 0x0001, O | C, 0x0000, Z | O | C),
        (2, 0x8000, S, 0x7fff, 0),
        // COMR
        (3, 0x0000, O | C, 0xffff, S | O | C),
        (3, 0xffff, S, 0x0000, Z),
        // NEGR
        (4, 0x0001, C, 0xffff, S),
        (4, 0x0000, S | O, 0x0000, Z | C),
        (4, 0x8000, C, 0x8000, S | O),
        // ADCR
        (5, 0xffff, C, 0x0000, Z | C),
        (5, 0x7fff, C, 0x8000, S | O),
        (5, 0x1234, S | Z | O, 0x1234, 0),
    ];
    for (operation, value, flags, result, after) in CASES {
        for register in 0..=6u16 {
            Vector {
                code: &[operation << 3 | register],
                given: &[(usize::from(register), *value)],
                flags: *flags,
                result: &[(usize::from(register), *result)],
                result_flags: *after,
                cycles: 6,
                ..Vector::default()
            }
            .check();
        }
    }
    // INCR R7 skips a word.
    Vector {
        code: &[0x000f],
        result: &[(PC, ORIGIN + 2)],
        cycles: 6,
        ..Vector::default()
    }
    .check();
}

#[test]
fn status_word_transfers() {
    // Instruction table, control group: C, OV, Z, S in bits 4 to 7 and 12 to
    // 15.
    for bits in 0..16u16 {
        let flags = u8::try_from(bits << 4).unwrap();
        for register in 0..=3u16 {
            Vector {
                code: &[0x0030 | register],
                given: &[(usize::from(register), 0xffff)],
                flags,
                result: &[(usize::from(register), bits << 12 | bits << 4)],
                result_flags: flags,
                cycles: 6,
                ..Vector::default()
            }
            .check();
        }
        for register in 0..=6u16 {
            // Only bits 4 to 7 count.
            Vector {
                code: &[0x0038 | register],
                given: &[(usize::from(register), 0xff0f ^ bits << 12 | bits << 4)],
                flags: !flags & ALL,
                result_flags: flags,
                cycles: 6,
                ..Vector::default()
            }
            .check();
        }
    }
}

#[test]
fn shifts_and_rotates() {
    // §3.3.2 and the shift table: mode, two positions, value, flags before,
    // result, flags after. Right shifts and SWAP report bit 7 in S. Link
    // bits: C is bit 16 for one position. For two, C and OV are the two bits
    // beyond the end, C the farther one on the left and the nearer one on
    // the right.
    const CASES: &[(u16, bool, u16, u8, u16, u8)] = &[
        // SWAP. By two: lib.rs note 5, not the manual.
        (0, false, 0x1234, O | C, 0x3412, O | C),
        (0, false, 0x8001, 0, 0x0180, S),
        (0, false, 0x0000, 0, 0x0000, Z),
        (0, true, 0x1280, 0, 0x8080, S),
        (0, true, 0x1234, O | C, 0x3434, O | C),
        (0, true, 0xff00, 0, 0x0000, Z),
        // SLL
        (1, false, 0x4001, 0, 0x8002, S),
        (1, false, 0x8000, 0, 0x0000, Z),
        (1, true, 0x2001, O | C, 0x8004, S | O | C),
        (1, true, 0xc000, 0, 0x0000, Z),
        // RLC
        (2, false, 0x8000, 0, 0x0000, Z | C),
        (2, false, 0x4000, C, 0x8001, S),
        (2, false, 0x0001, O | C, 0x0003, O),
        (2, true, 0x4000, C, 0x0002, O),
        (2, true, 0x8000, O, 0x0001, C),
        (2, true, 0xc000, 0, 0x0000, Z | O | C),
        (2, true, 0x2000, O | C, 0x8003, S),
        // SLLC
        (3, false, 0x8001, 0, 0x0002, C),
        (3, false, 0xc000, O, 0x8000, S | O | C),
        (3, false, 0x0001, C, 0x0002, 0),
        (3, true, 0x4001, C, 0x0004, O),
        (3, true, 0x8001, O, 0x0004, C),
        (3, true, 0xe000, 0, 0x8000, S | O | C),
        // SLR
        (4, false, 0x0100, 0, 0x0080, S),
        (4, false, 0x0001, O | C, 0x0000, Z | O | C),
        (4, false, 0x8000, 0, 0x4000, 0),
        (4, true, 0x0203, 0, 0x0080, S),
        (4, true, 0x0003, 0, 0x0000, Z),
        // SAR
        (5, false, 0x8000, 0, 0xc000, 0),
        (5, false, 0x8100, O | C, 0xc080, S | O | C),
        (5, false, 0x0001, 0, 0x0000, Z),
        (5, true, 0x8003, 0, 0xe000, 0),
        (5, true, 0x4200, 0, 0x1080, S),
        // RRC
        (6, false, 0x0001, 0, 0x0000, Z | C),
        (6, false, 0x0100, C, 0x8080, S),
        (6, false, 0x0002, O | C, 0x8001, O),
        (6, true, 0x0001, 0, 0x0000, Z | C),
        (6, true, 0x0002, C, 0x4000, O),
        (6, true, 0x0200, O, 0x8080, S),
        (6, true, 0x0003, O | C, 0xc000, O | C),
        // SARC
        (7, false, 0x8001, 0, 0xc000, C),
        (7, false, 0x0100, C, 0x0080, S),
        (7, false, 0x0001, O, 0x0000, Z | O | C),
        (7, true, 0x8002, C, 0xe000, O),
        (7, true, 0x0203, 0, 0x0080, S | O | C),
        (7, true, 0x0001, O, 0x0000, Z | C),
    ];
    for (mode, twice, value, flags, result, after) in CASES {
        for register in 0..=3u16 {
            Vector {
                code: &[0x0040 | mode << 3 | u16::from(*twice) << 2 | register],
                given: &[(usize::from(register), *value)],
                flags: *flags,
                result: &[(usize::from(register), *result)],
                result_flags: *after,
                cycles: if *twice { 8 } else { 6 },
                ..Vector::default()
            }
            .check();
        }
    }
}

#[test]
fn control_instructions() {
    // Instruction table, control group.
    for (code, flags, after, cycles) in [
        (0x0005, ALL, ALL, 4),       // TCI
        (0x0006, ALL, S | Z | O, 4), // CLRC
        (0x0007, 0, C, 4),           // SETC
        (0x0034, ALL, ALL, 6),       // NOP
        (0x0035, 0, 0, 6),           // NOP
        (0x0036, ALL, ALL, 6),       // SIN
        (0x0037, 0, 0, 6),           // SIN
    ] {
        Vector {
            code: &[code],
            flags,
            result_flags: after,
            cycles,
            ..Vector::default()
        }
        .check();
    }
    // EIS, DIS, SDBD, HLT
    let (mut cpu, mut memory) = start(&[0x0002, 0x0003, 0x0001, 0x0000]);
    assert_eq!(cpu.step(&mut memory, QUIET).cycles, 4);
    assert!(cpu.registers().interrupt_enable);
    assert_eq!(cpu.step(&mut memory, QUIET).cycles, 4);
    assert!(!cpu.registers().interrupt_enable);
    assert_eq!(cpu.step(&mut memory, QUIET).cycles, 4);
    assert!(cpu.registers().double_byte);
    assert_eq!(cpu.step(&mut memory, QUIET).cycles, 4);
    assert!(cpu.halted());
}

#[test]
fn branch_conditions() {
    // §3.2.2 and the branch table: for each code, the flag sets that take
    // the branch, one bit per value of the status bits S Z O C.
    const TAKEN: [u16; 8] = [
        0xffff, // B
        0xaaaa, // BC: C
        0xcccc, // BOV: O
        0x00ff, // BPL: not S
        0xf0f0, // BZE: Z
        0x33cc, // BLT: S differs from O
        0xf3fc, // BLE: Z, or S differs from O
        0x55aa, // BUSC: S differs from C
    ];
    let run = |code: u16, displacement: u16, bits: u16, target: Option<u16>| {
        let flags = u8::try_from(bits << 4).unwrap();
        Vector {
            code: &[code, displacement],
            flags,
            result: &[(PC, target.unwrap_or(ORIGIN + 2))],
            result_flags: flags,
            cycles: if target.is_some() { 9 } else { 7 },
            ..Vector::default()
        }
        .check();
    };
    for condition in 0..16u16 {
        for bits in 0..16u16 {
            let listed = TAKEN[usize::from(condition & 7)] >> bits & 1 != 0;
            let taken = listed != (condition >= 8);
            // Forward from the next instruction; backward with the one's
            // complement, so 0 is the word before it.
            let forward = taken.then_some(ORIGIN + 2 + 0x31);
            run(0x0200 | condition, 0x31, bits, forward);
            let backward = taken.then_some(ORIGIN + 2 - 1 - 0x31);
            run(0x0220 | condition, 0x31, bits, backward);
        }
    }
    // BEXT: the board decides.
    for condition in 0..16u16 {
        for level in [false, true] {
            let (mut cpu, mut memory) = start(&[0x0210 | condition, 0x0005]);
            memory.external = if level {
                1 << condition
            } else {
                !(1 << condition)
            };
            let step = cpu.step(&mut memory, QUIET);
            let target = if level { ORIGIN + 7 } else { ORIGIN + 2 };
            assert_eq!(cpu.registers().r[PC], target);
            assert_eq!(step.cycles, if level { 9 } else { 7 });
        }
    }
}

#[test]
fn jumps() {
    // §3.3.5: 01 enables interrupts, 10 disables them. 11 is not defined.
    for (field, link) in [(0u16, Some(4)), (1, Some(5)), (2, Some(6)), (3, None)] {
        for (action, before, after) in [
            (0u16, false, false),
            (0, true, true),
            (1, false, true),
            (2, true, false),
        ] {
            // Destination $5678: bits 15 to 10 are $15, bits 9 to 0 $278.
            let code = [0x0004, field << 8 | 0x15 << 2 | action, 0x0278];
            let (mut cpu, mut memory) = start(&code);
            set(&mut cpu, |registers| registers.interrupt_enable = before);
            let mut expected = *cpu.registers();
            expected.interrupt_enable = after;
            expected.r[PC] = 0x5678;
            if let Some(register) = link {
                expected.r[register] = ORIGIN + 3;
            }
            assert_eq!(cpu.step(&mut memory, QUIET).cycles, 12);
            assert_eq!(cpu.registers(), &expected);
        }
    }
}

/// Records the phases on their way to the memory.
struct Recorder {
    memory: Memory,
    phases: Vec<Phase>,
}

impl Bus for Recorder {
    fn cycle(&mut self, phase: Phase, driven: u16) -> u16 {
        self.phases.push(phase);
        self.memory.cycle(phase, driven)
    }
}

#[test]
fn bus_phases_follow_the_timing_diagrams() {
    use Phase::{Adar, Bar, Dtb, Dw, Dws, Iab, Intak, Nact};
    // §2.3 and the table of §2.2 C.4.
    let fetch = [Bar, Nact, Dtb, Nact];
    let cases: [(&[u16], &[Phase]); 6] = [
        (&[0x0005], &[]),
        (&[0x0081], &[Nact, Nact]),
        (&[0x0288], &[Bar, Nact, Dtb, Nact]),
        (&[0x0280, DATA], &[Bar, Nact, Adar, Nact, Dtb, Nact]),
        (&[0x0001, 0x02a0], &[Bar, Nact, Dtb, Bar, Nact, Dtb]),
        (&[0x0248], &[Bar, Nact, Dw, Dws, Nact]),
    ];
    for (code, rest) in cases {
        let (mut cpu, memory) = start(code);
        let mut bus = Recorder {
            memory,
            phases: Vec::new(),
        };
        if code[0] == 0x0001 {
            cpu.step(&mut bus, QUIET);
            bus.phases.clear();
        }
        cpu.step(&mut bus, QUIET);
        assert_eq!(bus.phases[..4], fetch, "{code:04x?}");
        assert_eq!(&bus.phases[4..], rest, "{code:04x?}");
    }

    let (_, memory) = start(&[0x0034]);
    let mut bus = Recorder {
        memory,
        phases: Vec::new(),
    };
    let mut cpu = Cpu::cold();
    assert_eq!(run_reset(&mut cpu, &mut bus), 5);
    assert_eq!(bus.phases, [Nact, Iab, Nact, Nact, Nact]);
    // The memory now answers with the handler address.
    set(&mut cpu, |registers| {
        registers.r[SP] = STACK;
        registers.r[PC] = ORIGIN;
    });
    cpu.step(&mut bus, QUIET);
    bus.phases.clear();
    let request = Lines {
        intr: true,
        ..QUIET
    };
    let entry = cpu.step(&mut bus, request);
    assert_eq!(entry.event, Event::Interrupt { maskable: false });
    assert_eq!(cpu.registers().r[PC], HANDLER);
    let entry = [Intak, Nact, Dw, Dws, Nact, Iab, Nact, Nact, Nact];
    assert_eq!(bus.phases, entry);
}

#[test]
fn data_cycles_know_their_instruction() {
    // Each program starts at ORIGIN with the instruction under test; the
    // list has the phases in which its data moves.
    let cases: [(&[u16], &[Phase]); 7] = [
        (&[0x0280, 0x0050], &[Phase::Dtb]),            // MVI $0050, R0
        (&[0x0240, 0x0050], &[Phase::Dw, Phase::Dws]), // MVO R0, $0050
        (&[0x0288], &[Phase::Dtb]),                    // MVI@ R1, R0
        (&[0x02b0], &[Phase::Dtb]),                    // PULR R0
        (&[0x0278, 0x0000], &[Phase::Dw, Phase::Dws]), // MVOI R0, #0
        (&[0x02b8, 0x0005], &[]),                      // MVII #5, R0
        (&[0x0004, 0x0300, 0x0000], &[]),              // J $0000
    ];
    for (program, expected) in cases {
        let (mut cpu, memory) = start(program);
        let mut bus = Recorder {
            memory,
            phases: Vec::new(),
        };
        let mut seen = Vec::new();
        loop {
            let origin = cpu.data_origin();
            let event = cpu.cycle(&mut bus, QUIET);
            let phase = *bus.phases.last().unwrap();
            let moves = matches!(phase, Phase::Dtb | Phase::Dw | Phase::Dws);
            if moves && let Some(origin) = origin {
                assert_eq!(origin, ORIGIN, "{program:x?}");
                seen.push(phase);
            }
            if event.is_some() {
                break;
            }
        }
        assert_eq!(seen, expected, "{program:x?}");
    }
}

#[test]
fn calls_and_returns_are_known_in_their_last_cycle() {
    let cases: [(&[u16], Option<Flow>); 8] = [
        (&[0x0004, 0x0100, 0x0000], Some(Flow::Call)), // JSR R5, $0000
        (&[0x0004, 0x0200, 0x0000], Some(Flow::Call)), // JSR R6, $0000
        (&[0x0004, 0x0300, 0x0000], None),             // J $0000
        (&[0x00af], Some(Flow::Return)),               // MOVR R5, R7
        (&[0x02b7], Some(Flow::Return)),               // PULR R7
        (&[0x00bf], None),                             // MOVR R7, R7
        (&[0x02a7], None),                             // MVI@ R4, R7
        (&[0x0200, 0x0010], None),                     // B
    ];
    for (program, expected) in cases {
        let (mut cpu, mut memory) = start(program);
        let mut last = None;
        while cpu.cycle(&mut memory, QUIET).is_none() {
            last = cpu.flow();
        }
        assert_eq!(last, expected, "{program:x?}");
    }
}

#[test]
fn phase_pins_match_the_signal_table() {
    // §2.1, bus control signals: BDIR, BC1, BC2.
    for (phase, bdir, bc1, bc2) in [
        (Phase::Nact, false, false, false),
        (Phase::Iab, false, false, true),
        (Phase::Adar, false, true, false),
        (Phase::Dtb, false, true, true),
        (Phase::Bar, true, false, false),
        (Phase::Dws, true, false, true),
        (Phase::Dw, true, true, false),
        (Phase::Intak, true, true, true),
    ] {
        assert_eq!(Phase::from_pins(bdir, bc1, bc2), phase);
        assert_eq!((phase.bdir(), phase.bc1(), phase.bc2()), (bdir, bc1, bc2));
    }
}
