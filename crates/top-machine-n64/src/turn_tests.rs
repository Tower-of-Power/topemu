// SPDX-License-Identifier: MPL-2.0
//! Consecutive processor parts against the one-part scheduler.

use super::*;
use top_bus::work::Serial;
use top_n64::ram::Ram;

#[derive(Default)]
struct Commits<const GROUP: bool> {
    parts: u64,
    ticks: Vec<u64>,
}

impl<const GROUP: bool> Caller for Commits<GROUP> {
    const GROUP_PARTS: bool = GROUP;

    fn each(&mut self, _: &mut Machine, unit: Unit, tick: u64, parts: u64) {
        if unit == Unit::Processor {
            self.parts += parts;
            self.ticks.push(tick);
        }
    }

    fn workers(&self) -> &dyn Workers {
        &Serial
    }
}

/// NOPs in uncached main memory. The fetch waits zero clocks, so each
/// processor clock has two parts at the same tick.
fn straight_line(enabled: bool) -> Machine {
    let mut machine = Program::default().machine();
    machine.processor_turns = enabled;
    machine.cpu.registers.pc = 0xffff_ffff_a000_0000;
    machine.board.ram.write(0, &vec![0; 0x3000]);
    machine
}

/// A cached store hits, then a conflicting load writes the line back.
/// The loop counts its completed iterations in the branch delay slot.
fn evictions(expansion_pak: bool) -> System<N64> {
    let mut launch = Program::default().launch();
    launch.expansion_pak = expansion_pak;
    let mut machine = Machine::new(launch).unwrap();
    let cached = 0xffff_ffff_8000_0000;
    machine.cpu.registers.pc = cached;
    machine.cpu.registers.set(2, cached + 0x1000);
    let ram = &mut machine.board.ram;
    ram.boot();
    ram.write(0x1000, &[0; 16]);
    let words = [
        0x8c43_0000_u32, // LW r3, 0(r2)
        0x2463_0001,     // ADDIU r3, r3, 1
        0xac43_0000,     // SW r3, 0(r2)
        0x8c44_2000,     // LW r4, 0x2000(r2)
        0x400a_4800,     // MFC0 r10, Count
        0x0401_fffa,     // BGEZ r0, back to the first load
        0x24c6_0001,     // ADDIU r6, r6, 1
    ];
    for (address, word) in (0..).step_by(4).zip(words) {
        ram.write(address, &word.to_be_bytes());
    }
    N64::start(machine, NonZeroU64::MIN).unwrap()
}

#[test]
fn cached_parts_match_stepping_and_rewind_dirty_evictions() {
    use top_core::{Inspect, Silent};

    for expanded in [false, true] {
        let mut live = evictions(expanded);
        let mut reference = evictions(expanded);
        let mut stepped = Inspect::trace(Silent, TableKind::Exact);
        let mut recovery = reference.slot();
        let mut mirror = live.slot();
        let clock = live.machine().time().cpu_clock();
        // The first SW retires at 91. Its dirty line leaves at 92.
        let before = Time::n64(92 * clock);
        let wait = Time::n64(before.edge + 1);
        // First iteration takes 177 clocks including the instruction
        // fill. The next two cost 129 each.
        let end = Time::n64((177 + 2 * 129) * clock);
        let mut run = |live: &mut System<N64>, mirror: &mut Slot<Machine>, target| {
            assert_eq!(
                live.run_n64_with_output(&mut Play, target, mirror, &mut ()),
                RunOutcome::Reached(target)
            );
            assert_eq!(
                reference.run_n64_with_output(&mut stepped, target, &mut recovery, &mut ()),
                RunOutcome::Reached(target)
            );
            assert_eq!(live.machine().stop(), None);
            assert_eq!(
                live.machine().cpu().registers.get(6),
                reference.machine().cpu().registers.get(6)
            );
            assert_eq!(hash(live), hash(&mut reference));
        };
        run(&mut live, &mut mirror, before);
        assert_eq!(live.machine().board.ram.bytes()[0x1003], 0);
        let dirty = hash(&mut live);
        live.save(&mut mirror).unwrap();
        mirror.hold();
        run(&mut live, &mut mirror, wait);
        assert!(!live.machine().cpu().between_instructions());
        assert_eq!(live.machine().board.ram.bytes()[0x1003], 1);
        run(&mut live, &mut mirror, end);
        assert_eq!(live.machine().cpu().registers.get(6), 3);
        let expected = hash(&mut live);
        let record = live.save_with_undo(&mut mirror).unwrap();
        assert_eq!(record.pages(), 2); // RDRAM and the corresponding ninth bits.
        live.undo(&mut mirror, &record).unwrap();
        live.load(&mut mirror).unwrap();
        assert_eq!(hash(&mut live), dirty);
        run_to(&mut live, end.edge);
        assert_eq!(hash(&mut live), expected);
    }
}

#[test]
fn turns_group_commits_at_the_clock_boundary_and_respect_the_caller() {
    let mut exact = straight_line(false);
    let clock = exact.time().cpu_clock();
    let end = 2049 * clock;
    let mut reference = Commits::<true>::default();
    exact.run(end, &mut reference);
    assert_eq!(reference.parts, 4098);
    assert_eq!(reference.ticks.len(), 4098);

    let mut grouped = straight_line(true);
    let mut commits = Commits::<true>::default();
    grouped.run(end, &mut commits);
    assert_eq!(commits.parts, reference.parts);
    assert_eq!(commits.ticks, [2047 * clock, 2048 * clock]);
    assert_eq!(grouped.cpu(), exact.cpu());
    assert_eq!(grouped.schedule, exact.schedule);

    let mut observed = Commits::<false>::default();
    straight_line(true).run(end, &mut observed);
    assert_eq!(observed.ticks, reference.ticks);
    assert_eq!(observed.parts, reference.parts);
}

#[test]
fn a_timer_match_or_restart_during_a_turn_waits_for_the_instruction() {
    use top_vr4300::cp0::{cause, status};

    let cached = 0xffff_ffff_8000_0000;
    for restart in [false, true] {
        let mut exact = straight_line(false);
        let mut grouped = straight_line(true);
        let clock = exact.time().cpu_clock();
        for machine in [&mut exact, &mut grouped] {
            machine.cpu.registers.pc = cached;
            machine.cpu.cp0.status = status::IE | cause::IP7;
            machine.cpu.cp0.count = 0;
            machine.cpu.cp0.count_phase = false;
            machine.cpu.cp0.compare = 3;
            let mut commits = Commits::<true>::default();
            machine.run(1, &mut commits);
            assert_eq!(machine.schedule.get(Unit::Processor), 48 * clock);
            machine.restart = restart;
            machine.run(49 * clock + 1, &mut commits);
            // The NOP retires at 48. A restart takes priority over Compare.
            if restart {
                assert_eq!(machine.cpu.cp0.error_epc, cached + 4);
            } else {
                assert_eq!(machine.cpu.cp0.epc, cached + 4);
            }
        }
        assert_eq!(grouped.cpu(), exact.cpu());
        assert_eq!(grouped.schedule, exact.schedule);
    }
}

#[test]
fn signal_wins_the_tie_then_starts_dma_and_interrupts_the_processor() {
    let start = |enabled| {
        let mut machine = straight_line(enabled);
        // The CPU reads signal memory at clock 3, when the RSP writes it.
        machine.cpu.registers.set(8, 0xffff_ffff_a400_0000);
        machine.board.ram.write(12, &0x8d09_0000_u32.to_be_bytes());
        let at = 3 * machine.time().cpu_clock();
        let board = &mut machine.board;
        board.signal.core.registers.set(1, 42);
        board.write_device(0x0400_1000, 0xac01_0000); // SW r1, 0(r0)
        board.write_device(0x0400_1004, 0x4080_1000); // MTC0 r0, SP_RD_LEN
        board.write_device(0x0400_1008, 0x0000_000d); // BREAK
        board.write_device(0x0408_0000, 0);
        board.write_device(0x0404_0010, 0x101); // Clear halt, interrupt on break.
        board.write_device(0x0430_000c, 2); // Unmask SP at the MI.
        machine.schedule.set(Unit::Signal, at);
        N64::start(machine, NonZeroU64::MIN).unwrap()
    };
    let mut exact = start(false);
    let mut grouped = start(true);
    let cycle = exact.machine().time().rcp_clock();
    let tie = 2 * cycle;
    for cut in [
        tie,
        tie + 1,
        3 * cycle + 1,
        4 * cycle + 1,
        5 * cycle,
        5 * cycle + 1,
    ] {
        assert_eq!(run_to(&mut grouped, cut), run_to(&mut exact, cut));
        assert_eq!(hash(&mut grouped), hash(&mut exact), "cut {cut}");
        let machine = grouped.machine();
        if cut > tie {
            assert_eq!(machine.cpu.registers.get(9), 42);
        }
        assert_eq!(machine.board.mi.line(), cut > 4 * cycle);
        if cut == 5 * cycle {
            assert_eq!(machine.schedule.get(Unit::SignalTransfer), cut);
            assert_eq!(machine.board.signal.data[3], 42);
        }
    }
    assert_eq!(grouped.machine().board.signal.data[3], 0);
}

#[test]
fn turns_match_the_model_across_device_events_and_file_restores() {
    let paths = FastPaths {
        processor_turns: true,
        ..FastPaths::default()
    };
    compare_paths(&busy(), paths, |machine| {
        assert!(machine.board.signal_running());
        assert!(machine.board.signal.timing.clock > 0);
    });
}
