// SPDX-License-Identifier: MPL-2.0
//! Abort delivery on synthetic memory with refused words.

extern crate alloc;

use alloc::vec::Vec;
use top_state::Stateful;

use super::{AbortModel, Faults};
use crate::cpu::{BIT_F, BIT_I, BIT_T, FLAG_C, FLAG_Z};
use crate::level::sealed::Sealed;
use crate::tests::Ram;
use crate::v6::{decode::Added, psr};
use crate::{
    Arch, Arm920T, ArmCore, Bus, CostClass, Cycle, Dir, Kind, Level, Lines, Mode, Trap, TrapAnswer,
    TrapKind, V4T, V6,
};

const START: u32 = 0x100;
const DATA: u32 = 0x400;
const NONE: Lines = Lines {
    irq: false,
    fiq: false,
};

/// The ARM7TDMI with its abort pin connected: the base-updated model.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
struct Updated;

impl Sealed for Updated {
    const ADDED: &'static [Added; 4096] = V4T::ADDED;
    type Extra = Faults;
    const EMPTY_EXTRA: Faults = Faults::NONE;

    fn faults(extra: &Faults) -> Option<&Faults> {
        Some(extra)
    }

    fn faults_mut(extra: &mut Faults) -> Option<&mut Faults> {
        Some(extra)
    }
}

impl Level for Updated {
    const ARCH: Arch = Arch::V4T;
    const COPROCESSORS: bool = false;
    const ABORTS: AbortModel = AbortModel::BaseUpdated;
}

/// Memory that refuses the words listed in `bad`. A refused write changes nothing, and a
/// refused read returns rubbish that must not be used.
struct Guarded {
    ram: Ram,
    bad: Vec<u32>,
    leave: bool,
    traps: Vec<Trap>,
    costs: Vec<(CostClass, u32)>,
    checked: bool,
}

impl Guarded {
    fn data(&self) -> Vec<(u32, Dir)> {
        let data = |c: &&Cycle| !c.fetch && c.kind != Kind::I;
        self.ram
            .log
            .iter()
            .filter(data)
            .map(|c| (c.address, c.dir))
            .collect()
    }
}

impl Bus for Guarded {
    fn cycle(&mut self, cycle: Cycle, value: u32) -> u32 {
        assert!(
            !self.checked || cycle.kind == Kind::I,
            "transfer without a check"
        );
        self.ram.cycle(cycle, value)
    }

    fn cycle_checked(&mut self, cycle: Cycle, value: u32) -> (u32, bool) {
        assert!(self.checked, "a level without aborts asked");
        if self.bad.contains(&(cycle.address & !3)) {
            self.ram.log.push(cycle);
            return (0xDEAD_BEEF, true);
        }
        (self.ram.cycle(cycle, value), false)
    }

    fn trap(&mut self, trap: &Trap) -> TrapAnswer {
        self.traps.push(*trap);
        if self.leave {
            TrapAnswer::Leave
        } else {
            TrapAnswer::Vector
        }
    }

    fn cost(&mut self, class: CostClass, beats: u32) {
        self.costs.push((class, beats));
    }
}

/// A user program at `START`. R2 points to four words, and R4 to R7 hold known values.
fn boot<L: Level>(thumb: bool, ops: &[u32], bad: &[u32]) -> (ArmCore<L>, Guarded) {
    let mut ram = Ram::new();
    if thumb {
        let ops: Vec<u16> = ops.iter().map(|op| *op as u16).collect();
        ram.thumb(START, &ops);
    } else {
        ram.arm(START, ops);
    }
    ram.arm(DATA, &[0x1111_1111, 0x2222_2222, 0x3333_3333, 0x4444_4444]);
    let mut bus = Guarded {
        ram,
        bad: bad.to_vec(),
        leave: false,
        traps: Vec::new(),
        costs: Vec::new(),
        checked: !matches!(L::ABORTS, AbortModel::None),
    };
    let mut cpu = ArmCore::<L>::new();
    cpu.set_cpsr(Mode::User as u32 | FLAG_C);
    cpu.state.r[2] = DATA;
    cpu.state.r[4..8].copy_from_slice(&[40, 50, 60, 70]);
    cpu.state.r[13] = 0x8000;
    cpu.state.r[14] = 0x4321;
    cpu.state.bank[4] = [0xAB00, 0x5678];
    cpu.branch_exchange(&mut bus, START | u32::from(thumb));
    bus.ram.log.clear();
    (cpu, bus)
}

/// The core is at the vector with everything of the caller banked.
fn assert_entered<L: Level>(cpu: &ArmCore<L>, caller: &crate::State, vector: u32, lr: u32) {
    let a = if L::ARCH >= Arch::V6 { psr::A } else { 0 };
    assert_eq!(cpu.next_address(), vector);
    assert_eq!(cpu.mode(), Some(Mode::Abort));
    let kept = caller.cpsr & (FLAG_C | FLAG_Z | BIT_F);
    assert_eq!(cpu.state.cpsr, kept | BIT_I | a | Mode::Abort as u32);
    assert_eq!(cpu.spsr(), Some(caller.cpsr));
    assert_eq!((cpu.state.r[13], cpu.state.r[14]), (0xAB00, lr));
    assert_eq!(cpu.reg_in(Mode::User, 13), caller.r[13]);
    assert_eq!(cpu.reg_in(Mode::User, 14), caller.r[14]);
    assert_eq!(cpu.state.r[..13], caller.r[..13]);
}

fn prefetch_entry<L: Level>() {
    for thumb in [false, true] {
        // Three instructions in, so the refused word arrives through the pipeline.
        let nop = if thumb { 0x1C00 } else { 0xE1A0_0000 };
        let width = if thumb { 2 } else { 4 };
        let (mut cpu, mut bus) = boot::<L>(thumb, &[nop; 8], &[START + 8]);
        while cpu.next_address() != START + 8 {
            assert_eq!(cpu.mode(), Some(Mode::User));
            cpu.step(&mut bus, NONE);
        }
        let caller = cpu.state;
        assert_eq!(caller.pipe[0], 0, "error data in the pipeline");
        bus.ram.log.clear();
        cpu.step(&mut bus, NONE);
        assert_entered(&cpu, &caller, 0x0C, START + 12);
        // One wasted fetch and the refill at the vector.
        let at: Vec<u32> = bus.ram.log.iter().map(|c| c.address).collect();
        assert_eq!(at, [START + 8 + 2 * width, 0x0C, 0x10]);
    }
}

#[test]
fn prefetch_abort_enters_when_the_refused_word_would_execute() {
    prefetch_entry::<V6>();
    prefetch_entry::<Arm920T>();
    prefetch_entry::<Updated>();
}

fn dropped_prefetch<L: Level>() {
    // b START + 0x20 with the two words behind it refused.
    let (mut cpu, mut bus) = boot::<L>(false, &[0xEA00_0006], &[START + 4, START + 8]);
    bus.ram.arm(START + 0x20, &[0xE3A0_0007]); // mov r0, #7
    cpu.step(&mut bus, NONE);
    cpu.step(&mut bus, NONE);
    assert_eq!(cpu.mode(), Some(Mode::User));
    assert_eq!(cpu.state.r[0], 7);
    // An interrupt comes before the abort and drops the mark. Returning finds it again.
    let (mut cpu, mut bus) = boot::<L>(false, &[], &[START]);
    bus.ram.arm(0x18, &[0xE25E_F004]); // subs pc, lr, #4
    let caller = cpu.state;
    let irq = Lines {
        irq: true,
        fiq: false,
    };
    cpu.step(&mut bus, irq);
    assert_eq!(cpu.mode(), Some(Mode::Irq));
    assert!(!cpu.fetch_aborted());
    cpu.step(&mut bus, NONE);
    assert_eq!(cpu.next_address(), START);
    cpu.step(&mut bus, NONE);
    assert_entered(&cpu, &caller, 0x0C, START + 4);
}

#[test]
fn a_branch_or_an_interrupt_drops_a_refused_prefetch() {
    dropped_prefetch::<V6>();
    dropped_prefetch::<Arm920T>();
    dropped_prefetch::<Updated>();
}

/// ARM opcodes with the refused word, the first refused address and direction, and the base
/// that the base-updated model leaves in R2.
const TRANSFERS: [(u32, u32, u32, bool, u32); 14] = [
    (0xE592_1000, DATA, DATA, false, DATA), // ldr r1, [r2]
    (0xE5B2_1004, DATA + 4, DATA + 4, false, DATA + 4), // ldr r1, [r2, #4]!
    (0xE492_1004, DATA, DATA, false, DATA + 4), // ldr r1, [r2], #4
    (0xE4B2_2004, DATA, DATA, false, DATA + 4), // ldrt r2, [r2], #4
    (0xE592_F000, DATA, DATA, false, DATA), // ldr pc, [r2]
    (0xE4D2_1001, DATA, DATA, false, DATA + 1), // ldrb r1, [r2], #1
    (0xE0D2_10B2, DATA, DATA, false, DATA + 2), // ldrh r1, [r2], #2
    (0xE0D2_10F2, DATA, DATA, false, DATA + 2), // ldrsh r1, [r2], #2
    (0xE482_4004, DATA, DATA, true, DATA + 4), // str r4, [r2], #4
    (0xE4C2_4001, DATA, DATA, true, DATA + 1), // strb r4, [r2], #1
    (0xE0C2_40B2, DATA, DATA, true, DATA + 2), // strh r4, [r2], #2
    (0xE102_1094, DATA, DATA, false, DATA), // swp r1, r4, [r2]
    (0xE8B2_80F0, DATA, DATA, false, DATA + 20), // ldmia r2!, {r4-r7, pc}
    (0xE8A2_00F0, DATA, DATA, true, DATA + 16), // stmia r2!, {r4-r7}
];

fn data_entry<L: Level>() {
    for (op, bad, address, write, updated) in TRANSFERS {
        let (mut cpu, mut bus) = boot::<L>(false, &[op], &[bad]);
        let memory = bus.ram.mem.clone();
        let mut caller = cpu.state;
        cpu.step(&mut bus, NONE);
        if matches!(L::ABORTS, AbortModel::BaseUpdated) {
            caller.r[2] = updated;
        } else {
            assert_eq!(bus.data().len(), 1, "{op:08x} went on after the refusal");
            assert_eq!(bus.ram.mem, memory, "{op:08x}");
        }
        assert_entered(&cpu, &caller, 0x10, START + 8);
        assert_eq!(
            bus.data()[0],
            (address, if write { Dir::Write } else { Dir::Read })
        );
        assert!(!cpu.data_aborted());
    }
}

#[test]
fn data_abort_keeps_the_destination_and_treats_the_base_by_level() {
    data_entry::<V6>();
    data_entry::<Arm920T>();
    data_entry::<Updated>();
}

fn thumb_data_entry<L: Level>() {
    for op in [0x6811, 0x7811, 0x8811, 0x6014, 0x7014, 0x8014, 0xCAF0] {
        // ldr, ldrb, ldrh r1, [r2]; str, strb, strh r4, [r2]; ldmia r2!, {r4-r7}
        let (mut cpu, mut bus) = boot::<L>(true, &[op], &[DATA]);
        let mut caller = cpu.state;
        if op == 0xCAF0 && matches!(L::ABORTS, AbortModel::BaseUpdated) {
            caller.r[2] += 16;
        }
        cpu.step(&mut bus, NONE);
        assert_entered(&cpu, &caller, 0x10, START + 8);
    }
}

#[test]
fn thumb_data_abort_saves_the_same_return_offset() {
    thumb_data_entry::<V6>();
    thumb_data_entry::<Arm920T>();
    thumb_data_entry::<Updated>();
}

#[test]
fn a_block_load_that_aborts_midway_follows_the_abort_model() {
    // ldmia r2!, {r1, r2, r4, r5} with the third word refused.
    let op = 0xE8B2_0036;
    let (mut cpu, mut bus) = boot::<Arm920T>(false, &[op], &[DATA + 8]);
    let caller = cpu.state;
    cpu.step(&mut bus, NONE);
    assert_entered(&cpu, &caller, 0x10, START + 8);
    assert_eq!(bus.data().len(), 3);

    let (mut cpu, mut bus) = boot::<Updated>(false, &[op], &[DATA + 8]);
    let mut caller = cpu.state;
    cpu.step(&mut bus, NONE);
    // R1 is loaded, R2 gets the modified base back, and nothing is loaded from the fault on.
    caller.r[1] = 0x1111_1111;
    caller.r[2] = DATA + 16;
    assert_entered(&cpu, &caller, 0x10, START + 8);
    assert_eq!(bus.data().len(), 4);
}

#[test]
fn a_block_store_keeps_the_words_accepted_before_the_fault() {
    // stmia r2!, {r4-r7} with the second word refused.
    let (mut cpu, mut bus) = boot::<V6>(false, &[0xE8A2_00F0], &[DATA + 4]);
    let caller = cpu.state;
    cpu.step(&mut bus, NONE);
    assert_entered(&cpu, &caller, 0x10, START + 8);
    let words = [0, 4, 8, 12].map(|at| bus.ram.get32(DATA + at));
    assert_eq!(words, [40, 0x2222_2222, 0x3333_3333, 0x4444_4444]);

    let (mut cpu, mut bus) = boot::<Updated>(false, &[0xE8A2_00F0], &[DATA + 4]);
    cpu.step(&mut bus, NONE);
    let words = [0, 4, 8, 12].map(|at| bus.ram.get32(DATA + at));
    assert_eq!(words, [40, 0x2222_2222, 60, 70]);
    assert_eq!(cpu.state.r[2], DATA + 16);
}

#[test]
fn armv6_pairs_return_state_and_split_words_commit_nothing() {
    for (op, bad, count) in [
        (0xE0C2_40D8, DATA + 4, 2), // ldrd r4, [r2], #8
        (0xE0C2_40F8, DATA + 4, 2), // strd r4, [r2], #8
        (0xF8B2_0A00, DATA + 4, 2), // rfeia r2!
        (0xF8B2_0A00, DATA, 1),
        (0xE5B2_1002, DATA + 4, 3), // ldr r1, [r2, #2]! in bytes
        (0xE5A2_4002, DATA + 4, 3), // str r4, [r2, #2]! in bytes
    ] {
        let (mut cpu, mut bus) = boot::<V6>(false, &[op], &[bad]);
        cpu.set_unaligned(true);
        cpu.switch_mode(Mode::System as u32);
        let caller = cpu.state;
        cpu.step(&mut bus, NONE);
        assert_entered(&cpu, &caller, 0x10, START + 8);
        assert_eq!(bus.data().len(), count, "{op:08x}");
        assert_eq!(bus.data()[count - 1].0 & !3, bad);
        assert_eq!(bus.costs, [(CostClass::TakenBranch, 1)]);
    }
    // srsia sp!, #svc leaves the stack pointer.
    let (mut cpu, mut bus) = boot::<V6>(false, &[0xF8ED_0513], &[DATA + 4]);
    cpu.switch_mode(Mode::Supervisor as u32);
    cpu.state.r[13] = DATA;
    cpu.step(&mut bus, NONE);
    assert_eq!(cpu.next_address(), 0x10);
    assert_eq!(cpu.reg_in(Mode::Supervisor, 13), DATA);
}

const LDREX: u32 = 0xE192_1F9F; // ldrex r1, [r2]
const STREX: u32 = 0xE182_0F94; // strex r0, r4, [r2]

#[test]
fn a_misaligned_exclusive_aborts_before_the_bus() {
    for op in [LDREX, STREX] {
        for offset in 1..4 {
            for unaligned in [false, true] {
                let (mut cpu, mut bus) = boot::<V6>(false, &[LDREX, op], &[]);
                cpu.set_unaligned(unaligned);
                cpu.step(&mut bus, NONE);
                assert!(cpu.snapshot().monitor.is_some());
                cpu.state.r[2] += offset;
                cpu.state.cpsr |= psr::E | psr::Q;
                let caller = cpu.state;
                bus.ram.log.clear();
                bus.costs.clear();
                cpu.step(&mut bus, NONE);
                assert_eq!(cpu.spsr(), Some(caller.cpsr));
                assert_eq!(cpu.state.cpsr & psr::E, 0);
                cpu.state.cpsr &= !psr::Q;
                let mut plain = caller;
                plain.cpsr &= !(psr::E | psr::Q);
                cpu.set_spsr(plain.cpsr);
                assert_entered(&cpu, &plain, 0x10, START + 12);
                assert!(bus.data().is_empty());
                assert_eq!(cpu.snapshot().monitor, None);
                assert_eq!(bus.ram.get32(DATA), 0x1111_1111);
                assert_eq!(bus.costs, [(CostClass::TakenBranch, 1)]);
            }
        }
    }
    // A failed condition asks for nothing.
    let (mut cpu, mut bus) = boot::<V6>(false, &[LDREX & 0x0FFF_FFFF], &[]);
    cpu.state.r[2] += 1;
    cpu.step(&mut bus, NONE);
    assert_eq!(cpu.next_address(), START + 4);
}

#[test]
fn a_refused_exclusive_arms_nothing_and_writes_no_status() {
    let (mut cpu, mut bus) = boot::<V6>(false, &[LDREX], &[DATA]);
    let caller = cpu.state;
    cpu.step(&mut bus, NONE);
    assert_entered(&cpu, &caller, 0x10, START + 8);
    assert_eq!(cpu.snapshot().monitor, None);

    let (mut cpu, mut bus) = boot::<V6>(false, &[LDREX, STREX], &[]);
    cpu.step(&mut bus, NONE);
    cpu.state.r[0] = 9;
    bus.bad.push(DATA);
    let caller = cpu.state;
    cpu.step(&mut bus, NONE);
    assert_entered(&cpu, &caller, 0x10, START + 12);
    assert_eq!(bus.ram.get32(DATA), 0x1111_1111);
    assert_eq!(cpu.snapshot().monitor, None);
}

#[test]
fn a_handler_repairs_the_fault_and_returns_to_the_same_instruction() {
    for thumb in [false, true] {
        let op = if thumb { 0x6811 } else { 0xE592_1000 }; // ldr r1, [r2]
        let (mut cpu, mut bus) = boot::<V6>(thumb, &[op], &[DATA]);
        let caller = cpu.state.cpsr;
        bus.ram.arm(0x10, &[0xE25E_F008]); // subs pc, lr, #8
        cpu.step(&mut bus, NONE);
        bus.bad.clear();
        cpu.step(&mut bus, NONE);
        assert_eq!((cpu.next_address(), cpu.state.cpsr), (START, caller));
        cpu.step(&mut bus, NONE);
        assert_eq!(cpu.state.r[1], 0x1111_1111);
        assert_eq!(cpu.thumb(), thumb);
    }
}

#[test]
fn a_fast_interrupt_that_arrives_with_a_data_abort_is_taken_from_the_vector() {
    let (mut cpu, mut bus) = boot::<V6>(false, &[0xE592_1000], &[DATA]);
    cpu.step(&mut bus, NONE);
    assert_eq!(cpu.state.cpsr & BIT_F, 0);
    let fiq = Lines {
        irq: true,
        fiq: true,
    };
    cpu.step(&mut bus, fiq);
    assert_eq!(cpu.mode(), Some(Mode::Fiq));
    assert_eq!(cpu.state.r[14], 0x14);
}

#[test]
fn leaving_a_data_abort_puts_the_core_back_and_step_runs_it_again() {
    for (thumb, op) in [
        (false, 0xE8B2_00F0), // ldmia r2!, {r4-r7}
        (false, 0xE8A2_00F0), // stmia r2!, {r4-r7}
        (false, 0xE492_1004), // ldr r1, [r2], #4
        (true, 0xCAF0),       // ldmia r2!, {r4-r7}
    ] {
        let bad = if op == 0xE492_1004 { DATA } else { DATA + 8 };
        let (mut cpu, mut bus) = boot::<Arm920T>(thumb, &[op], &[bad, START + 8]);
        let (mut clean, mut clean_bus) = boot::<Arm920T>(thumb, &[op], &[START + 8]);
        let before = cpu.clone();
        bus.leave = true;
        cpu.step(&mut bus, NONE);
        let trap = Trap {
            kind: TrapKind::DataAbort {
                address: bad,
                write: op == 0xE8A2_00F0,
            },
            address: START,
            opcode: op,
        };
        assert_eq!(bus.traps, [trap]);
        assert_eq!(cpu, before);

        // Delivering is the same as never having left.
        let mut delivered = cpu.clone();
        delivered.deliver(&mut bus, &trap);
        let (mut direct, mut direct_bus) = boot::<Arm920T>(thumb, &[op], &[bad, START + 8]);
        direct.step(&mut direct_bus, NONE);
        assert_eq!(delivered, direct);

        bus.bad.retain(|at| *at != bad);
        cpu.step(&mut bus, NONE);
        clean.step(&mut clean_bus, NONE);
        assert_eq!(cpu, clean);
        assert_eq!(bus.ram.mem, clean_bus.ram.mem);
        assert_eq!(bus.traps.len(), 1);
    }
}

#[test]
fn leaving_a_prefetch_abort_survives_a_state_and_needs_a_new_fetch() {
    for thumb in [false, true] {
        let op = if thumb { 0x2007 } else { 0xE3A0_0007 }; // mov r0, #7
        let (mut cpu, mut bus) = boot::<Arm920T>(thumb, &[op], &[START]);
        let before = cpu.clone();
        bus.leave = true;
        cpu.step(&mut bus, NONE);
        let trap = Trap {
            kind: TrapKind::PrefetchAbort,
            address: START,
            opcode: 0,
        };
        assert_eq!(bus.traps, [trap]);
        assert_eq!(cpu, before);
        assert!(bus.ram.log.is_empty());

        // The restored core asks the same question, even after the repair.
        let mut restored = ArmCore::<Arm920T>::new();
        restored.restore_state(&cpu.snapshot()).unwrap();
        assert_eq!(restored, cpu);
        bus.bad.clear();
        restored.step(&mut bus, NONE);
        assert_eq!(bus.traps, [trap, trap]);

        restored.jump_to(&mut bus, trap.address);
        restored.step(&mut bus, NONE);
        assert_eq!(
            (restored.state.r[0], restored.mode()),
            (7, Some(Mode::User))
        );

        cpu.deliver(&mut bus, &trap);
        assert_entered(&cpu, &before.state, 0x0C, START + 4);
        assert!(!cpu.fetch_aborted());
    }
}

#[test]
fn armv6_state_keeps_the_mark_of_a_refused_prefetch() {
    let (mut cpu, mut bus) = boot::<V6>(false, &[0xE1A0_0000], &[START + 4]);
    let mut saved = ArmCore::<V6>::new().snapshot();
    cpu.save_scalars(&mut saved);
    assert_eq!(saved.fetch_aborts, [false, true]);
    let mut restored = ArmCore::<V6>::new();
    restored.restore_state(&saved).unwrap();
    for core in [&mut cpu, &mut restored] {
        core.step(&mut bus, NONE);
        core.step(&mut bus, NONE);
        assert_eq!(core.next_address(), 0x0C);
    }
    assert_eq!(cpu, restored);
}

/// Without a fault every level issues the cycles and leaves the registers of `Cpu`, which
/// never asks: `Guarded` panics if it does.
#[test]
fn levels_without_a_fault_match_the_core_that_never_asks() {
    fn run<L: Level>(thumb: bool, op: u32) -> (crate::State, Vec<u8>, Vec<Cycle>) {
        let (mut cpu, mut bus) = boot::<L>(thumb, &[op, op], &[]);
        cpu.step(&mut bus, NONE);
        cpu.step(&mut bus, NONE);
        (cpu.state, bus.ram.mem, bus.ram.log)
    }
    let arm = TRANSFERS.iter().map(|row| (false, row.0));
    let others = [
        (false, 0xE082_1004), // add r1, r2, r4
        (false, 0xE001_0594), // mul r1, r4, r5
        (false, 0xEB00_0002), // bl
        (false, 0xEF00_0000), // swi
        (true, 0x6811),
        (true, 0xCAF0),
        (true, 0xB5F0), // push {r4-r7, lr}
        (true, 0x4354), // mul r4, r2
        (true, 0xDF00), // swi
    ];
    for (thumb, op) in arm.chain(others) {
        let plain = run::<V4T>(thumb, op);
        assert_eq!(run::<Updated>(thumb, op), plain, "{op:08x}");
        assert_eq!(run::<Arm920T>(thumb, op), plain, "{op:08x}");
    }
}

#[test]
fn armv4t_ignores_refusals() {
    let (mut cpu, mut bus) = boot::<V4T>(false, &[0xE592_1000], &[START, DATA]);
    cpu.step(&mut bus, NONE);
    assert_eq!(cpu.state.r[1], 0x1111_1111);
    assert_eq!(cpu.state.cpsr & (BIT_T | 0x1F), Mode::User as u32);
}
