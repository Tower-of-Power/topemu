// SPDX-License-Identifier: MPL-2.0
//! The fast path beside the model, one instruction at a time.

extern crate alloc;

use self::alloc::{collections::BTreeMap, vec::Vec};

use super::super::core::{F, FLAGS, I, PC26};
use super::super::{Arm60, Arm60Config, Arm60Mode, Armv3Class, class_of};
use super::DirectBus;
use crate::{Bus, Cycle, Dir, Kind, Lines, Size, arm7di};

/// A small generator with a fixed start, so that a failure repeats.
struct Random(u64);

impl Random {
    fn word(&mut self) -> u32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 16) as u32
    }

    fn one_in(&mut self, n: u32) -> bool {
        self.word() % n == 0
    }

    /// An instruction word. Half of the words have the condition "always".
    fn op(&mut self) -> u32 {
        let op = self.word();
        if self.one_in(2) {
            (op & 0x0FFF_FFFF) | 0xE000_0000
        } else {
            op
        }
    }
}

/// Memory that is full of a pattern until something is written. It keeps
/// every cycle.
#[derive(Clone, Default)]
struct Memory {
    written: BTreeMap<u32, u8>,
    trace: Vec<(Cycle, u32)>,
    steps: u32,
}

impl Memory {
    fn byte(&self, address: u32) -> u8 {
        let pattern = (address & !3).wrapping_mul(0x9E37_79B1).rotate_left(13) ^ (address >> 2);
        self.written
            .get(&address)
            .copied()
            .unwrap_or(pattern.to_le_bytes()[(address & 3) as usize])
    }
}

impl Bus for Memory {
    fn cycle(&mut self, cycle: Cycle, value: u32) -> u32 {
        self.trace.push((cycle, value));
        let word = cycle.address & !3;
        match (cycle.kind, cycle.dir, cycle.size) {
            (Kind::I, ..) => 0,
            (_, Dir::Read, Size::Byte) => u32::from(self.byte(cycle.address)),
            (_, Dir::Read, _) => u32::from_le_bytes([0, 1, 2, 3].map(|n| self.byte(word + n))),
            (_, Dir::Write, Size::Byte) => {
                self.written.insert(cycle.address, value as u8);
                0
            }
            (_, Dir::Write, _) => {
                self.written
                    .extend((word..=word + 3).zip(value.to_le_bytes()));
                0
            }
        }
    }
}

impl DirectBus for Memory {
    fn lines(&mut self) -> Option<Lines> {
        self.steps = self.steps.checked_sub(1)?;
        Some(Lines::default())
    }
}

/// A processor between two instructions, with `op` next.
fn processor(random: &mut Random, config: Arm60Config, mode: Arm60Mode, op: u32) -> Arm60 {
    let mut state = Arm60::power_on(config);
    state.cpsr = mode as u32 | (random.word() & (FLAGS | I | F));
    state.r = [0; 16].map(|_: u32| {
        // Small values make the register shifts and early multiplies useful.
        let value = random.word();
        value >> (random.word() & 31)
    });
    state.bank = state.bank.map(|pair| pair.map(|_| random.word()));
    state.fiq_hi = state.fiq_hi.map(|_| random.word());
    let mut cpu = Arm60::from_state(config, state);
    let at = random.word() & PC26;
    assert!(cpu.seed_pipeline(at, [op, random.op()]));
    cpu
}

/// Steps both for a few instructions and compares them after each. Counts the
/// instructions that the fast path ran, by class.
fn beside(random: &mut Random, config: Arm60Config, mode: Arm60Mode, ran: &mut [u32; 16]) {
    let op = random.op();
    let mut model = processor(random, config, mode, op);
    let mut fast = Arm60::from_state(config, *model.state());
    let (mut model_memory, mut fast_memory) = (Memory::default(), Memory::default());
    for _ in 0..6 {
        let lines = Lines {
            irq: random.one_in(16),
            fiq: random.one_in(16),
        };
        let op = fast.state().pipe[0];
        let before = *fast.state();
        if fast.direct_ready() && !fast.takes_interrupt(lines) && fast.direct(&mut fast_memory) {
            ran[class_of(op) as usize] += 1;
        } else {
            fast.step_bus(&mut fast_memory, lines);
        }
        model.step_bus(&mut model_memory, lines);
        assert_eq!(
            fast_memory.trace, model_memory.trace,
            "{op:08X} {before:08X?}"
        );
        assert_eq!(fast.state(), model.state(), "{op:08X} {before:08X?}");
        assert_eq!(fast_memory.written, model_memory.written, "{op:08X}");
        fast_memory.trace.clear();
        model_memory.trace.clear();
    }
}

const MODES: [Arm60Mode; 10] = [
    Arm60Mode::Usr32,
    Arm60Mode::Fiq32,
    Arm60Mode::Irq32,
    Arm60Mode::Svc32,
    Arm60Mode::Abt32,
    Arm60Mode::Und32,
    Arm60Mode::Usr26,
    Arm60Mode::Fiq26,
    Arm60Mode::Irq26,
    Arm60Mode::Svc26,
];

#[test]
fn whole_instructions_equal_the_model() {
    let mut random = Random(0x5EED_0000_5372_0001);
    let mut ran = [0; 16];
    for turn in 0..60_000 {
        let mode = MODES[turn % MODES.len()];
        beside(&mut random, arm7di::aica(0), mode, &mut ran);
    }
    for class in [
        Armv3Class::DpReg,
        Armv3Class::DpImm,
        Armv3Class::Mul,
        Armv3Class::Single,
        Armv3Class::Block,
        Armv3Class::Branch,
    ] {
        let count = ran[class as usize];
        assert!(count > 500, "{class:?} ran {count} times");
    }
}

#[test]
fn narrow_straps_stay_with_the_model() {
    let mut random = Random(0x5EED_0000_5372_0002);
    let config = Arm60Config::tdo_retail(0);
    for (prog32, data32) in [(false, false), (true, false), (false, true)] {
        let mut config = config;
        config.pins.prog32 = prog32;
        config.pins.data32 = data32;
        let op = random.op();
        let cpu = processor(&mut random, config, Arm60Mode::Svc32, op);
        assert!(!cpu.direct_ready());
    }
}

#[test]
fn a_run_stops_where_the_bus_says() {
    // From reset: the vector refill, then a program that enters an exception
    // in the middle.
    let program = [
        0xE3A0_0A01, // MOV r0,#0x1000
        0xE281_1001, // ADD r1,r1,#1
        0xE580_1000, // STR r1,[r0]
        0xEF00_0000, // SWI, whose vector holds the STR
        0xEAFF_FFFB, // B to the ADD
    ];
    let mut memory = Memory::default();
    for (at, word) in (0..).step_by(4).zip(program) {
        memory.written.extend((at..).zip(u32::to_le_bytes(word)));
    }
    let mut model_memory = memory.clone();
    let mut fast = Arm60::new(arm7di::aica(0));
    let mut model = Arm60::new(arm7di::aica(0));
    for steps in [0, 1, 2, 3, 7, 50] {
        memory.steps = steps;
        fast.run_direct(&mut memory);
        for _ in 0..steps {
            model.step_bus(&mut model_memory, Lines::default());
        }
        assert_eq!(fast.state(), model.state(), "after {steps} more");
        assert_eq!(memory.trace, model_memory.trace);
    }
}
