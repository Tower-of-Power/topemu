// SPDX-License-Identifier: MPL-2.0
//! The ARM7DI configuration, from the ARM7DI data sheet (ARM DDI 0027D).

use std::collections::BTreeMap;

use top_arm::armv3::Arm60;
use top_arm::{Bus, Cycle, Dir, Kind, Lines, Size, arm7di};

const PC: u32 = 0x100;
const DATA: u32 = 0x800;
const NOP: u32 = 0xE1A0_0000;
const SUPERVISOR: u32 = 0x13;

/// Little-endian memory that records its cycles.
#[derive(Default)]
struct Memory {
    bytes: BTreeMap<u32, u8>,
    trace: Vec<Cycle>,
    fault: Option<u32>,
}

impl Memory {
    fn new(address: u32, words: &[u32]) -> Self {
        let mut memory = Self::default();
        let bytes = words.iter().flat_map(|word| word.to_le_bytes());
        memory.bytes = (address..).zip(bytes).collect();
        memory
    }

    fn byte(&self, address: u32) -> u8 {
        self.bytes.get(&address).copied().unwrap_or(0)
    }

    fn word(&self, address: u32) -> u32 {
        u32::from_le_bytes([0, 1, 2, 3].map(|lane| self.byte(address + lane)))
    }

    /// Number of S, N and I cycles so far.
    fn counts(&self) -> [usize; 3] {
        [Kind::S, Kind::N, Kind::I]
            .map(|kind| self.trace.iter().filter(|cycle| cycle.kind == kind).count())
    }
}

impl Bus for Memory {
    fn cycle(&mut self, cycle: Cycle, value: u32) -> u32 {
        self.trace.push(cycle);
        let aligned = cycle.address & !3;
        match (cycle.kind, cycle.dir, cycle.size) {
            (Kind::I, ..) => 0,
            (_, Dir::Read, Size::Byte) => u32::from(self.byte(cycle.address)),
            (_, Dir::Read, _) => self.word(aligned),
            (_, Dir::Write, Size::Byte) => {
                self.bytes.insert(cycle.address, value.to_le_bytes()[0]);
                0
            }
            (_, Dir::Write, _) => {
                self.bytes.extend((aligned..).zip(value.to_le_bytes()));
                0
            }
        }
    }

    fn cycle_checked(&mut self, cycle: Cycle, value: u32) -> (u32, bool) {
        let fault = cycle.kind != Kind::I && self.fault == Some(cycle.address);
        (self.cycle(cycle, value), fault)
    }
}

/// The processor about to execute `op` at [`PC`], with [`DATA`] in register 0
/// and interrupts enabled.
fn about_to(op: u32, registers: &[(usize, u32)]) -> Arm60 {
    let config = arm7di::aica(0);
    let mut state = Arm60::power_on(config);
    state.cpsr = SUPERVISOR;
    state.r[0] = DATA;
    for &(index, value) in registers {
        state.r[index] = value;
    }
    let mut cpu = Arm60::from_state(config, state);
    assert!(cpu.seed_pipeline(PC + 8, [op, NOP]));
    cpu
}

#[test]
fn instruction_speed_summary() {
    // S, N and I cycles of Table 30; the undefined trap from Table 28.
    let cases = [
        ("ADD r1,r0,#4", 0xE280_1004, [1, 0, 0]),
        ("ADD r1,r0,r2,LSL r3", 0xE080_1312, [1, 0, 1]),
        ("MOV pc,r0", 0xE1A0_F000, [2, 1, 0]),
        ("MOV pc,r0,LSL r3", 0xE1A0_F310, [2, 1, 1]),
        ("MRS r1,CPSR", 0xE10F_1000, [1, 0, 0]),
        ("MSR CPSR_flg,r1", 0xE128_F001, [1, 0, 0]),
        ("LDR r1,[r0]", 0xE590_1000, [1, 1, 1]),
        ("LDR pc,[r0]", 0xE590_F000, [2, 2, 1]),
        ("STR r1,[r0]", 0xE580_1000, [0, 2, 0]),
        ("LDMIA r0,{r1-r3}", 0xE890_000E, [3, 1, 1]),
        ("LDMIA r0,{r1,r2,pc}", 0xE890_8006, [4, 2, 1]),
        ("STMIA r0,{r1-r3}", 0xE880_000E, [2, 2, 0]),
        ("SWP r1,r2,[r0]", 0xE100_1092, [1, 2, 1]),
        ("B", 0xEA00_0000, [2, 1, 0]),
        ("BL", 0xEB00_0000, [2, 1, 0]),
        ("SWI", 0xEF00_0000, [2, 1, 0]),
        ("undefined", 0xE600_0010, [2, 1, 1]),
        ("CDP without a coprocessor", 0xEE00_0000, [2, 1, 1]),
        ("BEQ not taken", 0x0A00_0000, [1, 0, 0]),
    ];
    for (name, op, expected) in cases {
        let mut memory = Memory::default();
        about_to(op, &[]).step_bus(&mut memory, Lines::default());
        assert_eq!(memory.counts(), expected, "{name}");
    }
}

#[test]
fn multiply_cycles() {
    // §4.6.3: 1S + mI, m = 1 for 0 and 1, then from 2^(2m-3) to 2^(2m-1) - 1.
    let mut cases = vec![(0, 1), (1, 1), (1 << 29, 16), (u32::MAX, 16)];
    for m in 2..16 {
        cases.push((1 << (2 * m - 3), m));
        cases.push(((1 << (2 * m - 1)) - 1, m));
    }
    for (multiplier, m) in cases {
        let mut memory = Memory::default();
        // MUL r1,r2,r3
        let mut cpu = about_to(0xE001_0392, &[(2, 0x0001_0003), (3, multiplier)]);
        cpu.step_bus(&mut memory, Lines::default());
        let internal = usize::try_from(m).expect("small");
        assert_eq!(memory.counts(), [1, 0, internal], "{multiplier:08X}");
        assert_eq!(cpu.state().r[1], multiplier.wrapping_mul(0x0001_0003));
    }
}

#[test]
fn little_endian_loads_and_stores() {
    // §4.7.3: a load from an unaligned address rotates the word so that the
    // addressed byte arrives in bits 7 to 0.
    for (offset, word, byte) in [
        (0, 0x4433_2211, 0x11),
        (1, 0x1144_3322, 0x22),
        (2, 0x2211_4433, 0x33),
        (3, 0x3322_1144, 0x44),
    ] {
        for (op, expected) in [(0xE590_1000, word), (0xE5D0_1000, byte)] {
            let mut memory = Memory::new(DATA, &[0x4433_2211]);
            let mut cpu = about_to(op, &[(0, DATA + offset)]);
            cpu.step_bus(&mut memory, Lines::default());
            assert_eq!(cpu.state().r[1], expected, "{op:08X} at {offset}");
        }
        // A stored word is not rotated. A byte goes to its own address.
        let mut memory = Memory::new(DATA, &[0]);
        let value = [(0, DATA + offset), (1, 0xAABB_CCDD)];
        about_to(0xE580_1000, &value).step_bus(&mut memory, Lines::default());
        assert_eq!(memory.word(DATA), 0xAABB_CCDD);
        let mut memory = Memory::new(DATA, &[0]);
        about_to(0xE5C0_1000, &value).step_bus(&mut memory, Lines::default());
        assert_eq!(memory.word(DATA), 0xDD << (8 * offset));
    }
}

#[test]
fn release_from_reset() {
    // MOV r1,#5 at address 0.
    let mut memory = Memory::new(0, &[0xE3A0_1005]);
    let mut cpu = Arm60::new(arm7di::aica(0));
    cpu.step_bus(
        &mut memory,
        Lines {
            irq: true,
            fiq: true,
        },
    );
    assert_eq!((memory.trace[0].address, memory.trace[0].fetch), (0, true));
    assert_eq!(cpu.state().r[1], 5);
    // Supervisor mode with I and F set: both requests stay masked.
    assert_eq!(cpu.state().cpsr & 0xFF, 0xD3);
}

#[test]
fn exceptions() {
    let irq = Lines {
        irq: true,
        fiq: false,
    };
    let fiq = Lines {
        irq: true,
        fiq: true,
    };
    let none = Lines::default();
    // Link register: the next instruction, or that plus 4 for interrupts.
    for (name, op, lines, vector, status) in [
        ("IRQ", NOP, irq, 0x18, 0x92),
        ("FIQ before IRQ", NOP, fiq, 0x1C, 0xD1),
        ("SWI", 0xEF00_0000, none, 0x08, 0x93),
        ("undefined", 0xE600_0010, none, 0x04, 0x9B),
    ] {
        let mut cpu = about_to(op, &[]);
        cpu.step_bus(&mut Memory::default(), lines);
        let state = cpu.state();
        assert_eq!(cpu.synchronous_pc(), Some(vector), "{name}");
        assert_eq!(state.cpsr & 0xFF, status, "{name}");
        assert_eq!(state.r[14], PC + 4, "{name}");
    }
}

#[test]
fn aborted_load_keeps_the_new_base() {
    // LDR r1,[r0],#4
    let mut memory = Memory {
        fault: Some(DATA),
        ..Memory::default()
    };
    let mut cpu = about_to(0xE490_1004, &[(1, 0x55)]);
    cpu.step_bus(&mut memory, Lines::default());
    let state = cpu.state();
    assert_eq!((state.r[0], state.r[1]), (DATA + 4, 0x55));
    assert_eq!(cpu.synchronous_pc(), Some(0x10));
    assert_eq!((state.cpsr & 0xFF, state.r[14]), (0x97, PC + 8));
}
