// SPDX-License-Identifier: MPL-2.0
//! Savestate of the processor.

use top_ppc::mmu::{PTE_C, PTE_R, compare_word};
use top_ppc::reg::{fpscr, msr};
use top_ppc::{Cpu, CpuState, Registers, Tlb, Transfer};
use top_state::{StateError, Stateful};

use super::{Machine, d, x};

pub(super) fn save(cpu: &Cpu) -> CpuState {
    let mut state = CpuState {
        revision: 0,
        reg: Registers::reset(),
        itlb: Tlb::new(),
        dtlb: Tlb::new(),
        lines: Cpu::new(0).lines,
        transfer: Transfer::IDLE,
    };
    cpu.save_scalars(&mut state);
    state
}

/// A machine with a reservation, a loaded TLB, hidden registers and
/// pending requests.
fn busy() -> Machine {
    let mut m = Machine::with(&[(3, 0xCAFE), (4, 0x1010)]);
    m.run(x(20, 6, 0, 4)); // lwarx
    m.cpu.reg.shadow = [1, 2, 3, 4];
    m.cpu.reg.sr[2] = 0x123;
    let entry = 0x1000 | PTE_R | PTE_C | 2;
    let compare = compare_word(0x123, 0x2000_5000);
    m.cpu.dtlb.load(0x2000_5000, true, compare, entry);
    m.cpu.reg.tb = 0x1_0000_0000;
    m.cpu.reg.dec = 0;
    m.cpu.advance_timebase(1);
    m.cpu.lines.external = true;
    m
}

#[test]
fn a_restored_processor_continues_the_same() {
    let mut m = busy();
    let state = save(&m.cpu);
    assert_eq!(Cpu::validate(&state, m.cpu.config()), Ok(()));
    let mut copy = Machine::new();
    copy.ram.0.clone_from(&m.ram.0);
    copy.cpu.load_scalars(&state);
    assert_eq!(copy.cpu, m.cpu);
    let enable = msr::ME | msr::EE | msr::DR | msr::TGPR;
    for machine in [&mut m, &mut copy] {
        machine.run(x(150, 3, 0, 4) | 1); // stwcx.
        machine.cpu.reg.set_msr(enable);
        machine.step(d(14, 3, 3, 1)); // the external interrupt comes first
    }
    assert_eq!(copy.cpu, m.cpu);
    assert_eq!(copy.ram.0, m.ram.0);
    assert_eq!((m.word(0x1010), m.cpu.reg.pc), (0xCAFE, 0x500));
}

#[test]
fn unreachable_states_are_refused() {
    let good = save(&busy().cpu);
    let refuse = |change: fn(&mut CpuState), error| {
        let mut state = good;
        change(&mut state);
        assert_eq!(Cpu::validate(&state, &0), Err(error));
    };
    refuse(|s| s.revision = 1, StateError::Identity);
    let changes: [fn(&mut CpuState); 9] = [
        |s| s.reg.pc |= 2,
        |s| s.reg.msr |= 0x80,
        |s| s.reg.xer |= 0x80,
        |s| s.reg.ear |= 0x10,
        |s| s.reg.reserve_address |= 1,
        // The summary without its reason, and the reason without it.
        |s| s.reg.fpscr |= fpscr::VX,
        |s| s.reg.fpscr |= fpscr::VXSNAN,
        |s| s.itlb.entry[3][1].vsid = 0x0100_0000,
        |s| s.dtlb.entry[0][0].page = 1,
    ];
    for change in changes {
        refuse(change, StateError::InvalidScalar);
    }
}

#[test]
fn the_layout_is_registered() {
    let lock = include_str!("../../../../schemas/shared.lock");
    let digest = top_state::file::layout::<CpuState>();
    let row = format!("50363033 {} {digest:016x}", Cpu::VERSION);
    assert!(lock.lines().any(|line| line == row), "{row}");
}
