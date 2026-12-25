// SPDX-License-Identifier: MPL-2.0
//! Trace, the instruction address breakpoint, the pending floating-point
//! condition and the observer.

use top_ppc::reg::{fpscr, msr, spr};
use top_ppc::{Exception, Observer, Op, ProgramCause, Registers, Step};

use super::{CODE, Machine, d, x};

const NOP: u32 = 0x6000_0000;
const ISYNC: u32 = 0x4C00_012C;
const RFI: u32 = 0x4C00_0064;
const SC: u32 = 0x4400_0002;
const TRAP: u32 = 0x7FE0_0008;
const MTMSR_R3: u32 = 146 << 1 | 31 << 26 | 3 << 21;
/// Branches 8 forward: always, and if CR0[EQ] is set.
const B: u32 = 0x4800_0008;
const BEQ: u32 = 0x4182_0008;

fn in_state(state: u32) -> Machine {
    let mut m = Machine::new();
    m.cpu.reg.set_msr(msr::ME | state);
    m
}

#[test]
fn single_step_traces_what_completes() {
    let mut m = in_state(msr::SE | msr::EE | msr::RI);
    assert_eq!(m.step(d(14, 5, 0, 7)), Step::Traced(Op::Addi));
    assert_eq!(m.gpr(5), 7);
    let reg = &m.cpu.reg;
    assert_eq!((reg.pc, reg.srr0), (0xD00, CODE + 4));
    let state = msr::ME | msr::SE | msr::EE | msr::RI;
    assert_eq!((reg.srr1, reg.msr), (state, msr::ME));
    // The handler is not traced, nor its return; the next instruction is.
    m.run(NOP);
    m.run(RFI);
    assert_eq!((m.cpu.reg.pc, m.cpu.reg.msr), (CODE + 4, state));
    assert_eq!(m.step(B), Step::Traced(Op::B));
    assert_eq!(m.cpu.reg.srr0, CODE + 12);

    in_state(msr::SE).run(ISYNC);
    // Another exception replaces the trace.
    let trap = Exception::Program(ProgramCause::Trap);
    for (word, exception) in [
        (SC, Exception::SystemCall),
        (TRAP, trap),
        (d(32, 3, 0, 0x4000), Exception::MachineCheck),
    ] {
        let mut m = in_state(msr::SE);
        assert_eq!(m.step(word), Step::Exception(exception));
        assert_eq!(m.cpu.reg.pc, exception.vector());
    }
}

#[test]
fn a_write_of_the_trace_bit_counts_from_the_next_instruction() {
    let mut m = in_state(0);
    m.cpu.reg.gpr[3] = msr::ME | msr::SE;
    m.run(MTMSR_R3);
    assert_eq!(m.step(NOP), Step::Traced(Op::Ori));
}

#[test]
fn branch_trace_only_traces_branches() {
    for (word, op, next) in [
        (B, Op::B, CODE + 8),
        // Not taken.
        (BEQ, Op::Bc, CODE + 4),
        (0x4E80_0020, Op::Bclr, 0x40),
        (0x4E80_0420, Op::Bcctr, 0x80),
    ] {
        let mut m = in_state(msr::BE);
        (m.cpu.reg.lr, m.cpu.reg.ctr) = (0x40, 0x80);
        assert_eq!(m.step(word), Step::Traced(op));
        assert_eq!((m.cpu.reg.pc, m.cpu.reg.srr0), (0xD00, next));
    }
    in_state(msr::BE).run(NOP);
}

#[test]
fn the_breakpoint_precedes_its_instruction() {
    let set = x(467, 3, 0, 0) | (spr::IABR & 31) << 16 | (spr::IABR >> 5) << 11;
    // The bit below the enable bit does not matter.
    for enable in [2, 3] {
        let mut m = in_state(msr::SE | msr::RI);
        m.cpu.reg.gpr[3] = (CODE + 8) | enable;
        assert_eq!(m.step(set), Step::Traced(Op::Mtspr));
        m.cpu.reg.set_msr(msr::ME | msr::SE | msr::RI);
        m.cpu.reg.pc = CODE + 8;
        // Neither the system call nor the trace happens.
        assert_eq!(
            m.step(SC),
            Step::Exception(Exception::InstructionBreakpoint)
        );
        let reg = &m.cpu.reg;
        assert_eq!((reg.pc, reg.srr0), (0x1300, CODE + 8));
        assert_eq!((reg.srr1, reg.msr), (msr::ME | msr::SE | msr::RI, msr::ME));
    }
    for (value, pc) in [(CODE, CODE), (CODE | 1, CODE), (CODE | 2, CODE + 4)] {
        let mut m = in_state(0);
        m.cpu.reg.iabr = value;
        m.cpu.reg.pc = pc;
        m.run(NOP);
    }
}

#[test]
fn enabling_a_pending_floating_point_condition_raises_it() {
    let pending = Exception::Program(ProgramCause::PendingFloatingPoint);
    let state = fpscr::FX | fpscr::FEX | fpscr::ZX | fpscr::ZE;
    for mode in [msr::FE0, msr::FE1, msr::FE0 | msr::FE1] {
        let new = msr::ME | msr::FP | mode;
        let mut m = in_state(0);
        m.cpu.reg.fpscr = state;
        m.cpu.reg.gpr[3] = new;
        assert_eq!(m.step(MTMSR_R3), Step::Exception(pending));
        let reg = &m.cpu.reg;
        assert_eq!((reg.pc, reg.srr0), (0x700, CODE + 4));
        assert_eq!((reg.srr1, reg.msr), (new | 0x0011_0000, msr::ME));

        let mut m = in_state(0);
        m.cpu.reg.fpscr = state;
        (m.cpu.reg.srr0, m.cpu.reg.srr1) = (0x40, new);
        assert_eq!(m.step(RFI), Step::Exception(pending));
        assert_eq!((m.cpu.reg.pc, m.cpu.reg.srr0), (0x700, 0x40));
    }
    // Nothing pending, or no mode enabled.
    for (status, new) in [(fpscr::FX | fpscr::ZX, msr::FE0), (state, msr::FP)] {
        let mut m = in_state(0);
        m.cpu.reg.fpscr = status;
        m.cpu.reg.gpr[3] = msr::ME | new;
        m.run(MTMSR_R3);
    }
}

#[derive(Default)]
struct Log(Vec<(u32, Result<u32, Exception>)>);

impl Observer for Log {
    fn instruction(&mut self, reg: &Registers, word: u32) {
        self.0.push((reg.pc, Ok(word)));
    }

    fn exception(&mut self, reg: &Registers, exception: Exception) {
        self.0.push((reg.pc, Err(exception)));
    }
}

#[test]
fn an_observer_sees_every_step_and_changes_nothing() {
    let program = [(CODE, NOP), (CODE + 4, SC), (0xC00, B), (0xD00, NOP)];
    let machine = || {
        let mut m = in_state(msr::BE);
        for (at, word) in program {
            m.ram.0[at as usize..][..4].copy_from_slice(&word.to_be_bytes());
        }
        m
    };
    let (mut plain, mut seen, mut log) = (machine(), machine(), Log::default());
    for step in 0..5 {
        if step == 2 {
            // The branch in the handler is traced too.
            plain.cpu.reg.set_msr(msr::ME | msr::BE);
            seen.cpu.reg.set_msr(msr::ME | msr::BE);
        }
        if step == 4 {
            plain.cpu.lines.external = true;
            seen.cpu.lines.external = true;
            plain.cpu.reg.set_msr(msr::ME | msr::EE);
            seen.cpu.reg.set_msr(msr::ME | msr::EE);
        }
        let expected = plain.cpu.run_instruction(&mut plain.ram);
        let step = seen.cpu.step_observed(&mut seen.ram, &mut log);
        assert_eq!((step, &seen.cpu), (expected, &plain.cpu));
    }
    let expected = [
        (CODE, Ok(NOP)),
        (CODE + 4, Ok(SC)),
        (0xC00, Err(Exception::SystemCall)),
        (0xC00, Ok(B)),
        (0xD00, Err(Exception::Trace)),
        (0xD00, Ok(NOP)),
        (0x500, Err(Exception::External)),
    ];
    assert_eq!(log.0, expected);
}
