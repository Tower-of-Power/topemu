// SPDX-License-Identifier: MPL-2.0
//! Instruction charges are observations at a step boundary, including through &mut Bus.

use super::{Core, NO_LINES, boot};
use crate::tests::Ram;
use crate::{Bus, CoprocessorCall, CostClass, Cpu, Cycle, Kind, Lines, Mode};

struct Meter {
    ram: Ram,
    charge: Option<(CostClass, u32)>,
    answer: bool,
}

impl Bus for Meter {
    fn cycle(&mut self, cycle: Cycle, value: u32) -> u32 {
        assert!(self.charge.is_none(), "transfer after cost");
        self.ram.cycle(cycle, value)
    }

    fn cost(&mut self, class: CostClass, beats: u32) {
        assert!(
            self.charge.replace((class, beats)).is_none(),
            "charged twice"
        );
    }

    fn coprocessor(&mut self, _: CoprocessorCall) -> Option<[u32; 2]> {
        self.answer.then_some([1, 2])
    }
}

fn metered(op: u32, thumb: bool) -> (Core, Meter) {
    let mut ram = Ram::new();
    if thumb {
        ram.thumb(0x100, &[op as u16]);
    } else {
        ram.arm(0x100, &[op]);
    }
    let mut cpu = boot(&mut ram, thumb);
    cpu.switch_mode(Mode::Supervisor as u32);
    (
        cpu,
        Meter {
            ram,
            charge: None,
            answer: true,
        },
    )
}

fn check(op: u32, thumb: bool, class: CostClass, beats: u32) {
    let (mut cpu, mut bus) = metered(op, thumb);
    // Exercise Bus for &mut B, including its cost and coprocessor forwarding.
    cpu.step(&mut &mut bus, NO_LINES);
    assert_eq!(bus.charge, Some((class, beats)), "{op:08x}");
    assert!(bus.ram.log.iter().all(|c| c.kind != Kind::I), "{op:08x}");
    assert_eq!(cpu.extra.cost, None);
}

#[test]
fn arm_cost_by_executed_class_without_internal_cycles() {
    for (op, class) in [
        (0x0592_1000, CostClass::NotExecuted), // ldreq, Z clear
        (0xE1A0_0000, CostClass::Alu),
        (0xE6BF_1F32, CostClass::Alu), // rev
        (0xE1A0_0211, CostClass::AluRegisterShift),
        (0xE000_0291, CostClass::Multiply),
        (0xE081_0392, CostClass::LongMultiply),
        (0xE101_43A2, CostClass::Multiply),     // smlatb
        (0xE142_14C3, CostClass::LongMultiply), // smlalbt
        (0xE042_1493, CostClass::LongMultiply), // umaal
        (0xE701_F312, CostClass::Multiply),     // smuad
        (0xE742_1433, CostClass::LongMultiply), // smlaldx
        (0xE751_4332, CostClass::Multiply),     // smmlar
        (0xE592_1000, CostClass::Load),
        (0xE592_F000, CostClass::Load), // ldr pc
        (0xE582_1000, CostClass::Store),
        (0xE1D2_10B0, CostClass::Load),
        (0xE1C2_10B0, CostClass::Store),
        (0xE1E4_20D8, CostClass::Load),  // ldrd
        (0xE004_20F6, CostClass::Store), // strd
        (0xE192_1F9F, CostClass::Load),
        (0xE182_0F93, CostClass::Store),       // failed strex
        (0xEAFF_FFFF, CostClass::TakenBranch), // b to the next word
        (0xE1A0_F00E, CostClass::TakenBranch), // mov pc, lr
        (0xFA00_0000, CostClass::TakenBranch), // blx
        (0xEE33_2FB4, CostClass::Coprocessor),
        (0xFE33_2FB4, CostClass::Coprocessor),
        (0xEC43_2F37, CostClass::Coprocessor),
        (0xEF00_0000, CostClass::TakenBranch), // swi
        (0xF57F_F01F, CostClass::TakenBranch), // undefined on V6
    ] {
        check(op, false, class, 1);
    }
    for (op, beats) in [
        (0xE884_0107, 4), // stmia
        (0xE894_8003, 3), // ldmia including pc
        (0xE894_0000, 1), // empty list transfers pc alone
        (0xF96D_0513, 2), // srsdb
        (0xF8B3_0A00, 2), // rfeia
    ] {
        check(op, false, CostClass::BlockTransfer, beats);
    }
}

#[test]
fn thumb_cost_counts_push_pop_extras_and_taken_conditions() {
    for (op, class) in [
        (0x2105, CostClass::Alu),
        (0x4088, CostClass::AluRegisterShift),
        (0x4348, CostClass::Multiply),
        (0x6848, CostClass::Load),
        (0x6048, CostClass::Store),
        (0xD000, CostClass::NotExecuted),
        (0xD100, CostClass::TakenBranch),
        (0x4770, CostClass::TakenBranch),
        (0xF000, CostClass::Alu), // first half only sets lr
        (0xF800, CostClass::TakenBranch),
        (0xE800, CostClass::TakenBranch),
    ] {
        check(op, true, class, 1);
    }
    for (op, beats) in [(0xB507, 4), (0xBD03, 3), (0xC40F, 4), (0xCC01, 1)] {
        check(op, true, CostClass::BlockTransfer, beats);
    }
}

#[test]
fn cost_separates_host_refills_interrupts_and_refused_calls() {
    let (mut cpu, mut bus) = metered(0xEE33_2FB4, false);
    bus.answer = false;
    cpu.reset(&mut bus);
    cpu.jump_to(&mut bus, 0x100);
    cpu.branch_exchange(&mut bus, 0x100);
    assert_eq!(bus.charge, None);
    cpu.step(&mut bus, NO_LINES);
    assert_eq!(cpu.mode(), Some(Mode::Undefined));
    assert_eq!(bus.charge.take(), Some((CostClass::TakenBranch, 1)));

    let mut cpu = boot(&mut bus.ram, false);
    cpu.step(
        &mut bus,
        Lines {
            irq: false,
            fiq: true,
        },
    );
    assert_eq!(cpu.mode(), Some(Mode::Fiq));
    assert_eq!(bus.charge.take(), Some((CostClass::TakenBranch, 1)));
    assert!(bus.ram.log.iter().all(|c| c.kind != Kind::I));
}

#[test]
fn armv4t_keeps_internal_cycles_and_never_charges_instructions() {
    let (_, mut bus) = metered(0xE592_1000, false);
    let mut cpu = Cpu::new();
    cpu.jump_to(&mut bus, 0x100);
    bus.ram.log.clear();
    cpu.step(&mut bus, NO_LINES);
    assert_eq!(bus.charge, None);
    assert_eq!(bus.ram.log.len(), 3);
    assert_eq!(bus.ram.log[2].kind, Kind::I);
}
