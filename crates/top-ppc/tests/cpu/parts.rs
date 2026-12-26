// SPDX-License-Identifier: MPL-2.0
//! The parts of a step: how many there are, that each makes at most one
//! access, and that the processor can be saved between any two of them.

use top_ppc::exception::{TlbMiss, machine_check};
use top_ppc::reg::msr;
use top_ppc::{Access, Bus, BusFault, Cpu, CpuState, Exception, Op, Size, Step};
use top_state::{StateError, Stateful};

use super::manual::{EA, mapped};
use super::state::save;
use super::{CODE, END, Machine, Ram, d, x};

const LSWX: u32 = 533;
const LSWI: u32 = 597;
const STSWI: u32 = 725;
const DCBZ: u32 = 1014;
const LWARX: u32 = 20;
const STWCX: u32 = 150 << 1 | 1;

struct Counting<'a>(&'a mut Ram, usize);

impl Bus for Counting<'_> {
    fn read(&mut self, address: u32, size: Size, access: Access) -> Result<u64, BusFault> {
        self.1 += 1;
        self.0.read(address, size, access)
    }

    fn write(&mut self, address: u32, size: Size, value: u64) -> Result<(), BusFault> {
        self.1 += 1;
        self.0.write(address, size, value)
    }
}

/// A machine in real mode, ready to execute `word`. The memory is not zero.
fn ready(registers: &[(usize, u32)], word: u32) -> Machine {
    prepare(Machine::with(registers), word)
}

fn prepare(mut m: Machine, word: u32) -> Machine {
    for (at, byte) in m.ram.0.iter_mut().enumerate() {
        *byte = (at % 251) as u8 + 1;
    }
    let at = m.cpu.reg.pc as usize;
    m.ram.0[at..at + 4].copy_from_slice(&word.to_be_bytes());
    m
}

fn part(m: &mut Machine) -> Step {
    m.cpu.step(&mut m.ram)
}

/// Run the instruction part by part, each with at most one access. Save
/// before every part and finish from the saved state too: the end is the
/// same. Returns the last step and the number of parts.
fn check(mut m: Machine) -> (Step, usize, Machine) {
    let mut saved = Vec::new();
    let last = loop {
        let state = save(&m.cpu);
        assert_eq!(Cpu::validate(&state, &0), Ok(()));
        saved.push((state, m.ram.0.clone()));
        let mut bus = Counting(&mut m.ram, 0);
        let step = m.cpu.step(&mut bus);
        assert!(bus.1 <= 1, "{step:?} made {} accesses", bus.1);
        if !matches!(step, Step::Continues(_)) {
            break step;
        }
        assert!(!m.cpu.at_boundary());
        assert_eq!(m.cpu.reg.pc, CODE);
    };
    assert!(m.cpu.at_boundary());
    let parts = saved.len();
    for (state, memory) in saved {
        let mut copy = Machine::new();
        copy.cpu.load_scalars(&state);
        copy.ram.0 = memory;
        assert_eq!(copy.cpu.run_instruction(&mut copy.ram), last);
        assert_eq!(copy.cpu, m.cpu);
        assert_eq!(copy.ram.0, m.ram.0);
    }
    (last, parts, m)
}

#[test]
fn every_part_makes_one_access_and_can_be_saved() {
    let indexed = |extended, count| x(extended, 3, 4, count);
    for (word, r4, op, parts) in [
        (d(14, 3, 4, 1), 0x1000, Op::Addi, 1),
        (d(32, 3, 4, 0), 0x1002, Op::Lwz, 2),
        (d(33, 3, 4, 0), 0x0FFE, Op::Lwzu, 5),
        (d(45, 3, 4, 0), 0x0FFF, Op::Sthu, 3),
        (d(50, 3, 4, 0), 0x0FFC, Op::Lfd, 9),
        (d(54, 3, 4, 0), 0x0FFC, Op::Stfd, 9),
        (d(46, 3, 4, 0), 0x1000, Op::Lmw, 30),
        (d(47, 3, 4, 0), 0x0FF8, Op::Stmw, 30),
        (indexed(LSWI, 7), 0x0FFD, Op::Lswi, 8),
        (indexed(STSWI, 0), 0x0FF1, Op::Stswi, 33),
        // `XER` holds a count of zero.
        (indexed(LSWX, 0), 0x1000, Op::Lswx, 2),
        (x(DCBZ, 0, 0, 4), 0x1024, Op::Dcbz, 9),
        (x(LWARX, 3, 0, 4), 0x1000, Op::Lwarx, 2),
        (31 << 26 | 3 << 21 | 4 << 11 | STWCX, 0x1000, Op::Stwcx, 2),
    ] {
        let mut m = ready(&[(4, r4)], word);
        m.cpu.reg.set_msr(msr::ME | msr::FP);
        m.cpu.reg.reserve_valid = true;
        let (step, count, _) = check(m);
        assert_eq!((step, count), (Step::Executed(op), parts), "{word:08x}");
    }
}

#[test]
fn a_load_may_replace_its_own_base() {
    let (_, _, m) = check(ready(&[(30, 0x1000)], d(46, 28, 30, 0))); // lmw
    let expected = [0, 1, 2, 3].map(|n| m.word(0x1000 + 4 * n));
    assert_eq!([28, 29, 30, 31].map(|n| m.gpr(n)), expected);

    let (_, _, m) = check(ready(&[(4, 0x1000)], x(LSWI, 4, 4, 6)));
    let expected = [m.word(0x1000), m.word(0x1004) & 0xFFFF_0000];
    assert_eq!([m.gpr(4), m.gpr(5)], expected);
}

#[test]
fn a_later_part_can_raise_the_exception() {
    let miss = |store| {
        Step::Exception(Exception::TlbMiss(TlbMiss {
            instruction: false,
            store,
            way: false,
        }))
    };
    let next_page = (EA | 0xFFF) + 1;
    // Six bytes reach the end of the page, the seventh misses.
    let mut m = mapped(2);
    m.cpu.reg.gpr[4] = next_page - 6;
    let before = prepare(m, x(STSWI, 3, 4, 8));
    let old = before.ram.0.clone();
    let (step, parts, m) = check(before);
    assert_eq!((step, parts), (miss(true), 8));
    assert_eq!((m.cpu.reg.dmiss, m.cpu.reg.srr0), (next_page, CODE));
    assert_eq!(m.ram.0[0x1FFA..], [0, 0, 0xCA, 0xFE, 0x20, 0x00]);
    assert_eq!(m.ram.0[..0x1FFA], old[..0x1FFA]);

    // One datum across the pages translates both before it moves a byte.
    let mut m = mapped(2);
    m.cpu.reg.gpr[4] = next_page - 2;
    let before = prepare(m, d(36, 3, 4, 0));
    let old = before.ram.0.clone();
    let (step, parts, m) = check(before);
    assert_eq!((step, parts), (miss(true), 2));
    assert_eq!(m.ram.0, old);
}

#[test]
fn bus_error_on_the_second_page_of_a_split_access() {
    // Both translations succeed in real mode. RAM accepts the first byte
    // and signals TEA when the second byte reaches the next page.
    for (opcode, stored_byte) in [(41, 0x9A), (45, 0x12)] {
        let start = END - 1;
        let mut m = ready(&[(3, 0x1234), (4, start - 1)], d(opcode, 3, 4, 1));
        m.ram.0[start as usize] = 0x9A;
        let (step, parts, m) = check(m);
        assert_eq!((step, parts), (Step::Exception(Exception::MachineCheck), 3));
        assert_eq!((m.cpu.reg.pc, m.cpu.reg.srr0), (0x200, CODE));
        assert_eq!(m.cpu.reg.srr1, msr::ME | machine_check::TEA);
        assert_eq!((m.gpr(3), m.gpr(4)), (0x1234, start - 1));
        // Pin the emulator's committed bus write, as silicon behaviour
        // for cross-page stores remains U-5010.
        assert_eq!(m.ram.0[start as usize], stored_byte);
    }
}

#[test]
fn an_interrupt_waits_for_the_last_part() {
    let mut m = ready(&[(4, 0x1000)], d(46, 29, 4, 0));
    m.cpu.reg.set_msr(msr::ME | msr::EE);
    assert_eq!(part(&mut m), Step::Continues(Op::Lmw));
    m.cpu.lines.external = true;
    assert_eq!(part(&mut m), Step::Continues(Op::Lmw));
    assert_eq!(part(&mut m), Step::Continues(Op::Lmw));
    assert_eq!(part(&mut m), Step::Executed(Op::Lmw));
    assert_eq!(part(&mut m), Step::Exception(Exception::External));
    assert_eq!(m.cpu.reg.srr0, CODE + 4);
}

#[test]
fn soft_reset_survives_a_save_during_a_load_multiple() {
    let mut m = ready(&[(4, 0x1000)], d(46, 30, 4, 0));
    assert_eq!(part(&mut m), Step::Continues(Op::Lmw));
    assert_eq!(part(&mut m), Step::Continues(Op::Lmw));
    m.cpu.lines.set_soft_reset(true);
    let state = save(&m.cpu);
    assert_eq!(Cpu::validate(&state, &0), Ok(()));
    m.cpu.reset();
    m.cpu.load_scalars(&state);
    assert_eq!(part(&mut m), Step::Executed(Op::Lmw));
    assert_eq!(m.gpr(31), m.word(0x1004));
    let mut bus = Counting(&mut m.ram, 0);
    let step = m.cpu.step(&mut bus);
    assert_eq!((step, bus.1), (Step::Exception(Exception::SystemReset), 0));
    assert_eq!(m.cpu.reg.srr0, CODE + 4);
    // The restored input is still asserted, but its edge has been consumed.
    m.cpu.lines.set_soft_reset(true);
    m.run(0x6000_0000);
}

#[test]
fn a_machine_check_during_a_load_precedes_soft_reset() {
    let mut m = ready(&[(4, END)], d(32, 3, 4, 0));
    assert_eq!(part(&mut m), Step::Continues(Op::Lwz));
    m.cpu.lines.set_soft_reset(true);
    assert_eq!(part(&mut m), Step::Exception(Exception::MachineCheck));
    assert_eq!(m.cpu.reg.srr0, CODE);
    assert_eq!(part(&mut m), Step::Exception(Exception::SystemReset));
    assert_eq!(m.cpu.reg.srr0, 0x200);
}

#[test]
fn a_reservation_lost_after_the_fetch_stops_the_store() {
    let word = 31 << 26 | 3 << 21 | 4 << 11 | STWCX;
    let mut m = ready(&[(3, 0xCAFE), (4, 0x1000)], word);
    m.cpu.reg.reserve_address = 0x1000;
    m.cpu.reg.reserve_valid = true;
    let old = m.word(0x1000);
    assert_eq!(part(&mut m), Step::Continues(Op::Stwcx));
    m.cpu.snoop_write(0x101C, 4);
    assert_eq!(part(&mut m), Step::Executed(Op::Stwcx));
    assert_eq!((m.word(0x1000), m.cpu.reg.cr >> 28), (old, 0));
}

#[test]
fn a_reset_drops_the_open_instruction() {
    let mut m = ready(&[(4, 0x1000)], d(46, 3, 4, 0));
    part(&mut m);
    part(&mut m);
    m.cpu.lines.set_soft_reset(true);
    m.cpu.reset();
    assert_eq!(m.cpu, Cpu::new(0));
}

#[test]
fn unreachable_transfers_are_refused() {
    let after = |word, r4, parts| {
        let mut m = ready(&[(4, r4)], word);
        m.cpu.reg.set_msr(msr::ME | msr::FP);
        for _ in 0..parts {
            part(&mut m);
        }
        let state = save(&m.cpu);
        assert_eq!(Cpu::validate(&state, &0), Ok(()));
        state
    };
    let refuse = |state: CpuState, change: fn(&mut CpuState)| {
        let mut state = state;
        change(&mut state);
        assert_eq!(Cpu::validate(&state, &0), Err(StateError::InvalidScalar));
    };
    let idle = after(d(14, 3, 4, 1), 0, 1);
    refuse(idle, |s| s.transfer.word = 1);
    refuse(idle, |s| s.transfer.active = true);
    let fetched = after(d(32, 3, 4, 0), 0x1000, 1);
    refuse(fetched, |s| s.transfer.address = 4);
    refuse(fetched, |s| s.transfer.value = 1);
    refuse(fetched, |s| s.transfer.index = 4);
    let crossing = after(d(32, 3, 4, 0), 0x0FFE, 3);
    refuse(crossing, |s| s.transfer.value |= 0x1_0000);
    refuse(crossing, |s| s.transfer.address = 4);
    let multiple = after(d(46, 30, 4, 0), 0x1000, 2);
    refuse(multiple, |s| s.transfer.index = 2);
    refuse(multiple, |s| s.transfer.address |= 1);
    let block = after(x(DCBZ, 0, 0, 4), 0x1000, 2);
    refuse(block, |s| s.transfer.index = 8);
    refuse(block, |s| s.transfer.address |= 4);
}
