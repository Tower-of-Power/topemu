// SPDX-License-Identifier: MPL-2.0
//! ARM1136 user accesses from the register map in the parent module.

use super::Cp15;
use crate::tests::Ram;
use crate::{ArmCore, Bus, CoprocessorCall, CostClass, Cycle, Level, Lines, Mode, V4T, V6};

const FLUSH: u32 = 0xEE07_0F95; // mcr p15,0,r0,c7,c5,4
const DSB: u32 = 0xEE07_0F9A; // mcr p15,0,r0,c7,c10,4
const DMB: u32 = 0xEE07_0FBA; // mcr p15,0,r0,c7,c10,5
const STOP: u32 = 0xEE07_0FBC; // mcr p15,0,r0,c7,c12,5
const STATUS: u32 = 0xEE17_0F9C; // mrc p15,0,r0,c7,c12,4
const CLEAN: u32 = 0xEC42_1F0C; // mcrr p15,0,r1,r2,c12
const PREFETCH_I: u32 = 0xEC42_1F1C; // mcrr p15,1,r1,r2,c12
const PREFETCH_D: u32 = 0xEC42_1F2C; // mcrr p15,2,r1,r2,c12

fn call(opcode: u32) -> CoprocessorCall {
    CoprocessorCall {
        opcode,
        sent: [0; 2],
        privileged: false,
    }
}

#[test]
fn only_the_user_operations_answer() {
    let cp15 = Cp15::default();
    let disabled = Cp15 {
        block_transfers_disabled: true,
    };
    // Vary bits 23:16 and 7:0 independently, including CDP and both directions.
    for fields in 0..=0xFFFF {
        let op = 0xEE00_0F00 | ((fields & 0xFF00) << 8) | (fields & 0xFF);
        let expected = [FLUSH, DSB, DMB, STOP, STATUS]
            .contains(&op)
            .then_some([0; 2]);
        let mut request = call(op);
        assert_eq!(cp15.access(request), expected, "{op:08x}");
        // RV leaves all single-register operations, including status and stop, alone.
        assert_eq!(disabled.access(request), expected, "{op:08x}");
        request.privileged = true;
        assert_eq!(cp15.access(request), expected, "{op:08x}");
    }
    for fields in 0..=0x1FF {
        let op = 0xEC42_1F00 | ((fields & 0x100) << 12) | (fields & 0xFF);
        let expected = [CLEAN, PREFETCH_I, PREFETCH_D]
            .contains(&op)
            .then_some([0; 2]);
        let mut request = call(op);
        assert_eq!(cp15.access(request), expected, "{op:08x}");
        assert_eq!(disabled.access(request), None, "{op:08x}");
        request.privileged = true;
        assert_eq!(cp15.access(request), expected, "{op:08x}");
    }
}

#[test]
fn alternate_spaces_and_unpredictable_registers_are_refused() {
    for op in [DMB, STATUS, PREFETCH_I] {
        // Condition 1111 or p14.
        for bit in [0x1000_0000, 0x100] {
            assert_eq!(Cp15::default().access(call(op ^ bit)), None);
        }
    }
    for op in [
        DMB | 0xF000,
        STATUS | 0xF000,
        CLEAN | 0xF000,
        CLEAN | 0xF_0000,
        0xEC41_1F0C, // mcrr p15,0,r1,r1,c12
        0xED07_0FBA, // memory transfer with the same low bits as DMB
    ] {
        assert_eq!(Cp15::default().access(call(op)), None, "{op:08x}");
    }
}

struct Machine {
    ram: Ram,
    cp15: Cp15,
    request: Option<CoprocessorCall>,
    cost: Option<(CostClass, u32)>,
}

impl Bus for Machine {
    fn cycle(&mut self, cycle: Cycle, value: u32) -> u32 {
        self.ram.cycle(cycle, value)
    }

    fn coprocessor(&mut self, request: CoprocessorCall) -> Option<[u32; 2]> {
        assert!(self.request.replace(request).is_none());
        self.cp15.access(request)
    }

    fn cost(&mut self, class: CostClass, beats: u32) {
        assert!(self.cost.replace((class, beats)).is_none());
    }
}

fn program<L: Level>(ops: &[u32]) -> (ArmCore<L>, Machine) {
    let mut bus = Machine {
        ram: Ram::new(),
        cp15: Cp15::default(),
        request: None,
        cost: None,
    };
    bus.ram.arm(0x100, ops);
    let mut cpu = ArmCore::<L>::new();
    cpu.switch_mode(Mode::User as u32);
    cpu.jump_to(&mut bus, 0x100);
    bus.ram.log.clear();
    (cpu, bus)
}

#[test]
fn user_barriers_and_ranges_retire_without_data_cycles() {
    let ops = [FLUSH, DSB, DMB, CLEAN, PREFETCH_I, PREFETCH_D, STATUS, STOP];
    let (mut cpu, mut bus) = program::<V6>(&ops);
    cpu.state.r[1] = 0x2FF;
    cpu.state.r[2] = 0x200;
    let flags = cpu.state.cpsr;
    for op in ops {
        if op == STATUS {
            cpu.state.r[0] = u32::MAX;
        }
        let pc = cpu.next_address();
        cpu.step(&mut bus, Lines::default());
        let mut expected = call(op);
        if [CLEAN, PREFETCH_I, PREFETCH_D].contains(&op) {
            expected.sent = [0x2FF, 0x200];
        }
        assert_eq!(bus.request.take(), Some(expected));
        assert_eq!(bus.cost.take(), Some((CostClass::Coprocessor, 1)));
        assert_eq!(cpu.next_address(), pc + 4);
        assert_eq!(cpu.state.cpsr, flags);
        assert_eq!(&cpu.state.r[..3], &[0, 0x2FF, 0x200]);
    }
    assert_eq!(bus.ram.log.len(), ops.len());
    assert!(bus.ram.log.iter().all(|cycle| cycle.fetch));
}

#[test]
fn refused_operations_vector_without_changing_control_or_destination() {
    for op in [
        0xEE10_0F10, // read main ID
        0xEE11_0F10, // read control
        0xEE01_0F10, // write control
        0xEE1D_0F70, // read ARMv6K thread ID
        0xEE07_0F3A, // clean a single data cache line
        0xEE07_0F90, // wait for interrupt
        CLEAN,
        PREFETCH_I,
        PREFETCH_D,
    ] {
        let (mut cpu, mut bus) = program::<V6>(&[op]);
        bus.cp15.block_transfers_disabled = true;
        cpu.state.r[0] = 1 << 22; // c1.U
        cpu.step(&mut bus, Lines::default());
        assert_eq!(bus.request.unwrap().opcode, op);
        assert_eq!(bus.cost, Some((CostClass::TakenBranch, 1)));
        assert_eq!(cpu.mode(), Some(Mode::Undefined));
        assert_eq!(cpu.next_address(), 4);
        assert_eq!(cpu.state.r[14], 0x104);
        assert_eq!(cpu.state.r[0], 1 << 22);
        assert!(!cpu.unaligned());
    }
}

#[test]
fn condition_failure_and_armv4t_bypass_the_port() {
    let (mut cpu, mut bus) = program::<V6>(&[DMB & 0x0FFF_FFFF, DMB ^ 0xF000_0000]); // EQ, NE
    bus.cp15.block_transfers_disabled = true;
    cpu.step(&mut bus, Lines::default());
    assert_eq!(bus.request, None);
    assert_eq!(bus.cost.take(), Some((CostClass::NotExecuted, 1)));
    cpu.step(&mut bus, Lines::default());
    assert_eq!(bus.cost, Some((CostClass::Coprocessor, 1)));
    assert_eq!(cpu.next_address(), 0x108);

    let (mut cpu, mut bus) = program::<V4T>(&[DMB]);
    cpu.step(&mut bus, Lines::default());
    assert_eq!(cpu.mode(), Some(Mode::Undefined));
    assert_eq!(cpu.next_address(), 4);
    assert_eq!(bus.request, None);
    assert_eq!(bus.cost, None);
}
