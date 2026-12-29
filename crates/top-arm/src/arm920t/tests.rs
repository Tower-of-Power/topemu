// SPDX-License-Identifier: MPL-2.0
//! Synthetic machine for the ARM920T ports and the instruction boundary of ADR-0072 §5.

extern crate alloc;

use alloc::vec::Vec;
use top_state::{Pod, Put, StateError, Stateful};

use super::Arm920State;
use super::cp15::{Effect, Registers};
use crate::cpu::{BIT_F, BIT_I, BIT_T, FLAG_C};
use crate::tests::Ram;
use crate::{
    Arm920T, ArmCore, Bus, CoprocessorCall, Cycle, Dir, Kind, Lines, Mode, Size, Trap, TrapAnswer,
    TrapKind, V4T, V6,
};

type Core = ArmCore<Arm920T>;

const START: u32 = 0x100;
const SWI: u32 = 0xEF12_3456;
const THUMB_SWI: u32 = 0xDFAB;
const EXITS: [(bool, u32, TrapKind); 4] = [
    (false, SWI, TrapKind::SoftwareInterrupt),
    (true, THUMB_SWI, TrapKind::SoftwareInterrupt),
    (false, 0xE16F_0F11, TrapKind::Undefined), // CLZ needs ARMv5
    (true, 0xE800, TrapKind::Undefined),       // BLX suffix needs ARMv5T
];

struct Machine {
    ram: Ram,
    reply: TrapAnswer,
    pending: Option<Trap>,
    calls: usize,
    cp15: Registers,
    effect: Option<Effect>,
}

impl Bus for Machine {
    fn cycle(&mut self, cycle: Cycle, value: u32) -> u32 {
        self.ram.cycle(cycle, value)
    }

    fn trap(&mut self, trap: &Trap) -> TrapAnswer {
        assert!(self.pending.replace(*trap).is_none());
        self.reply
    }

    fn coprocessor(&mut self, call: CoprocessorCall) -> Option<[u32; 2]> {
        self.calls += 1;
        let (words, effect) = self.cp15.access(call)?;
        self.effect = Some(effect);
        Some(words)
    }
}

/// A user program that increments the result of the trapped instruction.
fn program(thumb: bool, opcode: u32) -> (Core, Machine) {
    let mut bus = Machine {
        ram: Ram::new(),
        reply: TrapAnswer::Leave,
        pending: None,
        calls: 0,
        cp15: Registers::reset(),
        effect: None,
    };
    if thumb {
        bus.ram.thumb(START, &[opcode as u16, 0x3001, 0x2107]);
    } else {
        bus.ram.arm(START, &[opcode, 0xE280_0001, 0xE3A0_1007]);
    }
    let mut cpu = Core::new();
    cpu.set_cpsr(Mode::User as u32 | FLAG_C);
    cpu.state.r[13] = 0x8000;
    cpu.state.r[14] = 0x4321;
    cpu.state.fiq_hi = [1, 2, 3, 4, 5];
    cpu.state.bank[3] = [0x7700, 0x1234];
    cpu.branch_exchange(&mut bus, START | u32::from(thumb));
    bus.ram.log.clear();
    (cpu, bus)
}

#[test]
fn leave_preserves_the_caller_and_skip_consumes_one_prefetch() {
    for (thumb, opcode, kind) in EXITS {
        let (mut cpu, mut bus) = program(thumb, opcode);
        let before = cpu.clone();
        let width = if thumb { 2 } else { 4 };
        // Neither the question nor skip may reread the two prefetched instructions.
        if thumb {
            bus.ram.put32(START, 0);
        } else {
            bus.ram.arm(START, &[0; 2]);
        }
        // Exercise the forwarding implementation for &mut B, too.
        cpu.step(&mut &mut bus, Lines::default());
        assert_eq!(
            bus.pending.take(),
            Some(Trap {
                kind,
                address: START,
                opcode,
            })
        );
        assert_eq!(cpu, before);
        assert!(bus.ram.log.is_empty());
        assert_eq!(bus.calls, 0);

        cpu.state.r[0] = 41;
        cpu.skip(&mut bus);
        let mut expected = before.state;
        expected.r[0] = 41;
        expected.r[15] += width;
        expected.pipe = [expected.pipe[1], if thumb { 0x2107 } else { 0xE3A0_1007 }];
        assert_eq!(cpu.state, expected);
        assert_eq!(
            bus.ram.log,
            [Cycle {
                kind: Kind::S,
                address: START + 2 * width,
                size: if thumb { Size::Half } else { Size::Word },
                dir: Dir::Read,
                fetch: true,
                lock: false,
            }]
        );
        cpu.step(&mut bus, Lines::default());
        assert_eq!(
            (cpu.state.r[0], cpu.next_address()),
            (42, START + 2 * width)
        );
        assert_eq!(bus.pending, None);
    }
}

#[test]
fn deliver_matches_immediate_and_default_vector_entry_without_asking_twice() {
    for (thumb, opcode, kind) in EXITS {
        let (mut cpu, mut bus) = program(thumb, opcode);
        let mut default_cpu = cpu.clone();
        let mut immediate = cpu.clone();
        let caller = cpu.state;
        cpu.step(&mut bus, Lines::default());
        let trap = bus.pending.take().unwrap();
        cpu.deliver(&mut bus, &trap);
        assert_eq!(bus.pending, None);
        let (mode, vector) = if kind == TrapKind::SoftwareInterrupt {
            (Mode::Supervisor, 8)
        } else {
            (Mode::Undefined, 4)
        };
        assert_eq!(cpu.next_address(), vector);
        assert_eq!(cpu.mode(), Some(mode));
        assert_eq!(cpu.spsr(), Some(caller.cpsr));
        assert_eq!(cpu.state.cpsr, FLAG_C | BIT_I | mode as u32);
        assert_eq!(cpu.state.r[14], START + if thumb { 2 } else { 4 });
        assert_eq!(cpu.reg_in(Mode::User, 14), caller.r[14]);
        assert_eq!(bus.ram.log.len(), 3);
        let entry = bus.ram.log.clone();

        bus.ram.log.clear();
        bus.reply = TrapAnswer::Vector;
        immediate.step(&mut bus, Lines::default());
        assert_eq!(bus.pending.take(), Some(trap));
        assert_eq!(immediate, cpu);
        assert_eq!(bus.ram.log, entry);

        bus.ram.log.clear();
        default_cpu.step(&mut bus.ram, Lines::default());
        assert_eq!(default_cpu, cpu);
        assert_eq!(bus.ram.log, entry);
    }
}

#[test]
fn failed_conditions_bypass_both_ports() {
    // EQ fails with Z clear. Condition 1111 never executes on ARMv4T.
    for op in [0x0F12_3456, 0x016F_0F11, 0x0E10_0F10, 0xFF12_3456] {
        let (mut cpu, mut bus) = program(false, op);
        cpu.step(&mut bus, Lines::default());
        assert_eq!(cpu.next_address(), START + 4);
        assert_eq!(cpu.mode(), Some(Mode::User));
        assert_eq!(bus.pending, None);
        assert_eq!(bus.calls, 0);
    }
}

#[test]
fn only_unmasked_interrupts_preempt_the_trap() {
    let lines = |fiq| Lines { irq: true, fiq };
    for (thumb, opcode) in [(false, SWI), (true, THUMB_SWI)] {
        for (fiq, mask, mode, vector) in [
            (false, 0, Mode::Irq, 0x18),
            (true, 0, Mode::Fiq, 0x1C),
            (true, BIT_I, Mode::Fiq, 0x1C),
            (true, BIT_F, Mode::Irq, 0x18),
        ] {
            let (mut cpu, mut bus) = program(thumb, opcode);
            cpu.state.cpsr |= mask;
            let caller = cpu.state.cpsr;
            cpu.step(&mut bus, lines(fiq));
            assert_eq!(bus.pending, None);
            assert_eq!(cpu.mode(), Some(mode));
            assert_eq!(cpu.next_address(), vector);
            assert_eq!(cpu.state.r[14], START + 4);
            assert_eq!(cpu.spsr(), Some(caller));
            assert_eq!(cpu.state.cpsr & (BIT_T | BIT_I), BIT_I);
            assert_eq!(
                cpu.state.cpsr & BIT_F != 0,
                mode == Mode::Fiq || mask == BIT_F
            );
        }

        let (mut cpu, mut bus) = program(thumb, opcode);
        cpu.state.cpsr |= BIT_I | BIT_F;
        let before = cpu.clone();
        cpu.step(&mut bus, lines(true));
        assert_eq!(bus.pending.unwrap().kind, TrapKind::SoftwareInterrupt);
        assert_eq!(cpu, before);
        assert!(bus.ram.log.is_empty());
    }
}

#[test]
fn other_levels_ignore_a_bus_that_would_leave() {
    for (opcode, vector) in [(SWI, 8), (0xED90_3500, 4)] {
        let (arm9, mut bus) = program(false, opcode);
        let mut arm7 = ArmCore::<V4T>::from_state(arm9.state);
        let mut arm11 = ArmCore::<V6>::from_state(arm9.state);
        arm7.step(&mut bus, Lines::default());
        arm11.step(&mut bus, Lines::default());
        assert_eq!(arm7.next_address(), vector);
        assert_eq!(arm11.next_address(), vector);
        assert_eq!(bus.pending, None);
        assert_eq!(bus.calls, 0);
    }
}

#[test]
fn explicit_abort_delivery_uses_the_instruction_address_in_both_states() {
    for thumb in [false, true] {
        for (kind, vector, offset) in [
            (TrapKind::PrefetchAbort, 0x0C, 4),
            (
                TrapKind::DataAbort {
                    address: 0x2222,
                    write: true,
                },
                0x10,
                8,
            ),
        ] {
            let (mut cpu, mut bus) = program(thumb, 0);
            let caller = cpu.state.cpsr;
            let address = if thumb { 0xFFFF_FFFE } else { 0xFFFF_FFFC };
            cpu.jump_to(&mut bus, address);
            let trap = Trap {
                kind,
                address,
                opcode: cpu.state.pipe[0],
            };
            cpu.deliver(&mut bus, &trap);
            assert_eq!(cpu.mode(), Some(Mode::Abort));
            assert_eq!(cpu.spsr(), Some(caller));
            assert_eq!(cpu.next_address(), vector);
            assert_eq!(cpu.state.r[14], address.wrapping_add(offset));
            assert_eq!(bus.pending, None);
        }
    }
}

struct Bytes(Vec<u8>);

impl Put for Bytes {
    fn put(&mut self, bytes: &[u8]) {
        self.0.extend_from_slice(bytes);
    }
}

#[test]
fn a920_round_trip_retries_the_prefetched_instruction_after_leave() {
    for (thumb, opcode, _) in EXITS {
        let (mut cpu, mut bus) = program(thumb, opcode);
        cpu.step(&mut bus, Lines::default());
        let trap = bus.pending.take().unwrap();
        bus.ram.arm(START, &[0; 2]);
        let mut saved = Core::new().snapshot();
        cpu.save_scalars(&mut saved);
        for file in [false, true] {
            let mut bytes = Bytes(Vec::new());
            let mut decoded = Core::new().snapshot();
            if file {
                saved.put_file(&mut bytes);
                assert_eq!(bytes.0.len(), Arm920State::FILE_LEN);
                decoded.get_file(&mut bytes.0.as_slice()).unwrap();
            } else {
                saved.put(&mut bytes);
                assert_eq!(bytes.0.len(), Arm920State::WIRE_LEN);
                decoded.get(&mut bytes.0.as_slice()).unwrap();
            }
            let mut restored = Core::new();
            restored.restore_state(&decoded).unwrap();
            assert_eq!(restored, cpu);
            restored.step(&mut bus, Lines::default());
            assert_eq!(bus.pending.take(), Some(trap));
            assert_eq!(restored, cpu);
            assert!(bus.ram.log.is_empty());
        }
    }
}

#[test]
fn a920_rejects_bad_modes_and_banks_before_changing_the_cpu() {
    let (mut cpu, _) = program(true, THUMB_SWI);
    let initial = cpu.clone();
    for bits in 0..32 {
        let bank = match bits {
            0x10 | 0x1F => Some(0),
            0x11 => Some(1),
            0x12 => Some(2),
            0x13 => Some(3),
            0x17 => Some(4),
            0x1B => Some(5),
            _ => None,
        };
        let mut saved = Core::new().snapshot();
        saved.regs.cpsr = bits;
        for slot in 0..=u8::MAX {
            saved.regs.slot = slot;
            if bank == Some(slot) {
                assert_eq!(Core::validate(&saved, &()), Ok(()));
            } else {
                assert_eq!(cpu.restore_state(&saved), Err(StateError::InvalidScalar));
            }
        }
    }
    assert_eq!(cpu, initial);
}

mod memory;
