// SPDX-License-Identifier: MPL-2.0
//! Events and stops, on the program of the run tests. Its main loop starts at
//! `$1029`: it counts at `$0200`, copies the count to `$9000` and reads the
//! left hand controller at `$01FF`. Its interrupt handler is at `$1004`.

use alloc::{string::ToString, vec, vec::Vec};

use top_bus::{
    Apply, CycleKind, Event, Observer, ProbeEvent,
    av::{FrameSink, PcmBatch, PixelCode, Retain, Span},
};
use top_core::{
    Flow, Inspect, Rewind, RuleMatch, RunOutcome, StopRequest, System, TableKind,
    run::StopWorkspace,
};
use top_cp1610::Activity;
use top_intv::profile::NTSC_TICKS_PER_CYCLE;
use top_time::Time;

use crate::{
    Intellivision, IntellivisionExt,
    debug::FLOW,
    run::tests::{FRAME, hash, intellicart, power_on, ram_cartridge, run_to},
};

/// The `MVO R2, $0200` that stores the count.
const STORE: u16 = 0x102c;
const COUNT: u16 = 0x0200;

#[derive(Clone, Copy, PartialEq)]
enum Want {
    Nothing,
    Pc(u16),
    Write(u16),
    /// The first instruction that ends after a tick.
    End(u64),
}

struct Watch {
    want: Want,
    journal: Vec<ProbeEvent>,
}

impl Observer for Watch {
    type Reason = Vec<RuleMatch<()>>;
    const ENABLED: bool = true;
    const BUS_STREAMS: bool = false;

    fn event(&mut self, _: u8, _: &Event) {}
    fn apply(&mut self, _: u16, _: &Apply) {}

    fn probe(&mut self, event: &ProbeEvent, resumed: bool) -> Flow<Self::Reason> {
        self.journal.push(*event);
        let hit = match (self.want, *event) {
            (Want::Pc(want), ProbeEvent::Insn { pc, .. }) => pc == u32::from(want),
            (
                Want::Write(want),
                ProbeEvent::After {
                    addr,
                    kind: CycleKind::Write,
                    ..
                },
            ) => addr == u32::from(want),
            (Want::End(start), ProbeEvent::InsnEnd { at, .. }) => at > start,
            _ => false,
        };
        if hit && !resumed {
            Flow::Stop(vec![RuleMatch {
                rule_id: 1,
                reason: (),
            }])
        } else {
            Flow::Continue
        }
    }
}

impl Rewind for Watch {
    type Mark = usize;
    fn mark(&mut self) -> usize {
        self.journal.len()
    }
    fn rewind(&mut self, mark: &usize) {
        self.journal.truncate(*mark);
    }
}

#[derive(Default, PartialEq)]
struct Capture {
    raster: Vec<(u16, u64, Vec<PixelCode>)>,
    pcm: Vec<(u64, [i16; 2])>,
}

impl FrameSink for Capture {
    fn span(&mut self, span: Span, codes: &[PixelCode]) {
        self.raster.push((span.raster, span.start, codes.to_vec()));
    }

    fn pcm(&mut self, batch: PcmBatch<'_>) {
        self.pcm
            .extend((batch.first..).zip(batch.frames.iter().copied()));
    }
}

impl Retain for Capture {
    type Mark = (usize, usize);

    fn mark(&self) -> Self::Mark {
        (self.raster.len(), self.pcm.len())
    }

    fn resume(&mut self, (raster, pcm): Self::Mark) {
        self.raster.truncate(raster);
        self.pcm.truncate(pcm);
    }
}

struct Run {
    system: System<Intellivision>,
    inspect: Inspect<Watch>,
    output: Capture,
}

impl Run {
    fn new(want: Want) -> Self {
        let watch = Watch {
            want,
            journal: Vec::new(),
        };
        let mut inspect = Inspect::trace(watch, TableKind::Exact);
        inspect.stopping = want != Want::Nothing;
        Self {
            system: power_on(ram_cartridge()),
            inspect,
            output: Capture::default(),
        }
    }

    /// Runs to a machine cycle, or to a stop.
    fn to(&mut self, cycle: u64) -> Vec<StopRequest<()>> {
        let mut recovery = self.system.slot();
        let target = Time::md(cycle * NTSC_TICKS_PER_CYCLE);
        if !self.inspect.stopping {
            let outcome = self.system.run_intv_with_output(
                &mut self.inspect,
                target,
                &mut recovery,
                &mut self.output,
            );
            assert!(matches!(outcome, RunOutcome::Reached(cut) if cut == target));
            return Vec::new();
        }
        let mut equality = self.system.slot();
        let workspace = StopWorkspace {
            recovery: &mut recovery,
            equality: &mut equality,
            receipts: None,
        };
        match self
            .system
            .run_intv_stoppable(&mut self.inspect, target, workspace, &mut self.output)
        {
            RunOutcome::Reached(cut) => {
                assert_eq!(cut, target);
                Vec::new()
            }
            RunOutcome::Stopped { cut, stops } => {
                assert_eq!(cut, self.system.cut());
                self.inspect.resume.replace(&stops);
                stops
            }
            _ => panic!("the run failed"),
        }
    }

    fn pc(&self) -> u16 {
        self.system.machine().cpu().registers().r[7]
    }

    fn count(&self) -> u16 {
        self.system.machine().board().peek(COUNT)
    }

    fn upcoming(&self) -> Activity {
        let machine = self.system.machine();
        machine.cpu().upcoming(machine.board().lines())
    }
}

/// Program counter, address, word and direction of every access.
fn accesses(journal: &[ProbeEvent]) -> Vec<(Option<u32>, u32, u32, CycleKind)> {
    journal
        .iter()
        .filter_map(|event| match *event {
            ProbeEvent::After {
                pc,
                addr,
                data,
                kind,
                ..
            } => Some((pc, addr, data, kind)),
            _ => None,
        })
        .collect()
}

#[test]
fn events_name_the_word_and_the_instruction() {
    let mut run = Run::new(Want::Nothing);
    let end = 2 * FRAME + 400;
    run.to(end);
    // Observing changes nothing.
    let mut plain = power_on(ram_cartridge());
    run_to(&mut plain, end);
    assert_eq!(hash(&mut run.system), hash(&mut plain));

    let all = accesses(&run.inspect.obs.journal);
    let words = |address: u32, pc: Option<u32>, wanted: CycleKind| {
        all.iter()
            .filter(|access| (access.0, access.1, access.3) == (pc, address, wanted))
            .map(|access| access.2)
            .collect::<Vec<_>>()
    };
    let stored = words(COUNT.into(), Some(STORE.into()), CycleKind::Write);
    assert!((1..).zip(&stored).all(|(n, &word)| word == n));
    assert_eq!(stored.last(), Some(&run.count().into()));
    let read = words(COUNT.into(), Some(0x1029), CycleKind::Read);
    assert!((0..).zip(&read).all(|(n, &word)| word == n));
    assert!(read.len() - stored.len() < 2);
    // Through a pointer, and a port with nothing pressed.
    let copied = words(0x9000, Some(0x1032), CycleKind::Write);
    assert_eq!(copied, stored[..copied.len()]);
    let port = words(0x01ff, Some(0x1033), CycleKind::Read);
    assert!(port.len() > 100 && port.iter().all(|&word| word == 0x00ff));
    // The interrupt stores a return address, and PULR takes it back.
    let pushed = words(0x0300, None, CycleKind::Write);
    assert_eq!(pushed.len(), 3);
    assert_eq!(words(0x0300, Some(0x100f), CycleKind::Read), pushed);
    let levels = |deeper: u32| {
        let level = |access: &&(_, u32, u32, _)| (access.1, access.2) == (FLOW, deeper);
        all.iter().filter(level).count()
    };
    assert_eq!([levels(1), levels(0)], [pushed.len(); 2]);
    // The words of the program are no accesses.
    assert!(
        all.iter()
            .all(|access| !(0x1000..0x2000).contains(&access.1))
    );

    // One start for each end, but for the interrupt entries.
    let journal = &run.inspect.obs.journal;
    let count = |matches: fn(&ProbeEvent) -> bool| journal.iter().filter(|&e| matches(e)).count();
    let starts = count(|event| matches!(event, ProbeEvent::Insn { .. }));
    let ends = count(|event| matches!(event, ProbeEvent::InsnEnd { .. }));
    assert_eq!(ends, starts + pushed.len());
}

#[test]
fn a_breakpoint_stops_before_the_instruction_and_resumes_once() {
    let mut run = Run::new(Want::Pc(STORE));
    for count in 0..3 {
        let stops = run.to(1_000);
        assert_eq!(stops.len(), 1);
        assert!(stops[0].pending);
        assert_eq!((run.pc(), run.count()), (STORE, count));
        assert!(run.system.machine().between_instructions());
    }
}

#[test]
fn a_watchpoint_stops_at_the_end_of_the_cycle_that_writes() {
    let mut run = Run::new(Want::Write(COUNT));
    for count in 1..4 {
        let stops = run.to(1_000);
        assert_eq!(stops.len(), 1);
        assert!(!stops[0].pending);
        let cut = run.system.cut().edge;
        assert_eq!(cut, stops[0].at.edge + NTSC_TICKS_PER_CYCLE);
        assert_eq!((run.pc(), run.count()), (STORE + 2, count));
    }
}

#[test]
fn steps_visit_every_instruction_across_interrupts_and_bus_requests() {
    // The reset, the first interrupt and the first bus request.
    let end = 4_100;
    let mut whole = Run::new(Want::Nothing);
    whole.to(end);
    let expected: Vec<u16> = whole
        .inspect
        .obs
        .journal
        .iter()
        .filter_map(|event| match *event {
            ProbeEvent::Insn { pc, .. } => u16::try_from(pc).ok(),
            _ => None,
        })
        .collect();

    let mut run = Run::new(Want::End(0));
    let (mut visited, mut interrupts) = (Vec::new(), 0);
    while !run.to(end).is_empty() {
        match run.upcoming() {
            // A step of its own, from the instruction it delays.
            Activity::MaskableInterrupt => interrupts += 1,
            Activity::Instruction if run.system.cut().edge < end * NTSC_TICKS_PER_CYCLE => {
                visited.push(run.pc());
            }
            Activity::Instruction => {}
            other => panic!("stopped before {other:?}"),
        }
        run.inspect.obs.want = Want::End(run.system.cut().edge);
    }
    assert_eq!(interrupts, 1);
    assert_eq!(visited, expected);
    // The first row of the picture was copied, so the processor let the bus go.
    assert_eq!(whole.system.machine().board().frame().table_row, 1);
}

#[test]
fn stops_leave_the_output_and_the_state_as_they_were() {
    let mut whole = Run::new(Want::Nothing);
    let end = FRAME + 5_000;
    whole.to(end);
    assert!(!whole.output.raster.is_empty() && !whole.output.pcm.is_empty());
    for want in [Want::Pc(STORE), Want::Write(COUNT)] {
        let mut run = Run::new(want);
        let mut stops = 0;
        while !run.to(end).is_empty() {
            stops += 1;
        }
        assert!(stops > 100);
        assert_eq!(hash(&mut run.system), hash(&mut whole.system));
        assert!(run.output == whole.output);
        assert_eq!(run.inspect.obs.journal, whole.inspect.obs.journal);
    }
}

#[test]
fn a_halted_processor_still_ends_a_step() {
    let mut run = Run::new(Want::Pc(STORE));
    run.to(1_000);
    // HLT in RAM, and the program counter on it.
    let mut registers = *run.system.machine().cpu().registers();
    registers.r[7] = 0x0240;
    run.system.intv_write_ram(&[(0x0240, 0)]).unwrap();
    run.system.intv_edit_registers(&registers).unwrap();
    for _ in 0..3 {
        let from = run.system.cut().edge;
        run.inspect.obs.want = Want::End(from);
        assert_eq!(run.to(2_000).len(), 1);
        assert!(run.system.cut().edge > from);
    }
    assert!(run.system.machine().cpu().halted());
    let starts = |event: &&ProbeEvent| matches!(event, ProbeEvent::Insn { pc: 0x0240, .. });
    assert_eq!(run.inspect.obs.journal.iter().filter(starts).count(), 1);
}

#[test]
fn edits_are_checked_and_leave_no_trace_when_refused() {
    let mut run = Run::new(Want::Pc(STORE));
    run.to(1_000);
    let mut registers = *run.system.machine().cpu().registers();
    registers.r[2] = 0x1234;
    run.system.intv_edit_registers(&registers).unwrap();
    assert_eq!(run.system.machine().cpu().registers().r[2], 0x1234);
    let writes = [
        (0x0150, 0x0177),
        (0x0210, 0xabcd),
        (0x3801, 0x0156),
        (0x9001, 0x8001),
    ];
    run.system.intv_write_ram(&writes).unwrap();
    let board = run.system.machine().board();
    let read = writes.map(|(address, _)| board.peek(address));
    assert_eq!(read, [0x77, 0xabcd, 0x56, 0x8001]);

    let before = hash(&mut run.system);
    // Registers of the STIC and of the sound chip, ROM, GROM and nothing.
    for address in [0x0000, 0x01f0, 0x1000, 0x3000, 0x5000, 0xa000] {
        let writes = [(0x0151, 1), (address, 1)];
        assert!(run.system.intv_write_ram(&writes).is_err(), "{address:04x}");
    }
    registers.flags = 1;
    assert!(run.system.intv_edit_registers(&registers).is_err());
    assert_eq!(hash(&mut run.system), before);
    // Inside an instruction the registers have copies.
    let cycle = run.system.cut().edge / NTSC_TICKS_PER_CYCLE + 5;
    run_to(&mut run.system, cycle);
    registers.flags = 0;
    assert!(run.system.intv_edit_registers(&registers).is_err());
}

#[test]
fn a_peek_changes_nothing_and_ignores_the_access_windows() {
    let mut system = power_on(ram_cartridge());
    // The picture is on and the graphics memories are closed.
    run_to(&mut system, FRAME + 8_000);
    let before = hash(&mut system);
    let board = system.machine().board();
    let words = [
        0x002c, 0x0150, 0x01f8, 0x01ff, 0x3000, 0x1004, 0x5000, 0xa000,
    ]
    .map(|address| board.peek(address));
    assert_eq!(words[1], 2);
    assert_eq!(words[0], 0x3ff2);
    assert_eq!(words[2..5], [0x0038, 0x00ff, 0x005a]);
    assert_eq!(words[5..], [0x0280, 0x0123, 0xffff]);
    for address in 0..=u16::MAX {
        let _ = board.peek(address);
    }
    assert_eq!(hash(&mut system), before);
}

#[test]
fn cartridge_words_have_a_position_in_the_image() {
    let mapped = power_on(ram_cartridge());
    let board = mapped.machine().board();
    assert_eq!(board.cartridge_offset(0x5000), Some(0));
    for address in [0x0200, 0x1000, 0x3000, 0x5001, 0x9000] {
        assert_eq!(board.cartridge_offset(address), None, "{address:04x}");
    }
    let container = power_on(intellicart());
    let board = container.machine().board();
    let offset = board.cartridge_offset(0x9010).unwrap();
    assert_eq!(board.cartridge_offset(0x9000), Some(offset - 0x10));
}

#[test]
fn an_immediate_operand_is_longer_behind_sdbd() {
    let mut run = Run::new(Want::Pc(0x102f));
    let machine = run.system.machine();
    let short = machine.instruction_at(0x1022);
    assert_eq!(
        (short.to_string().as_str(), short.words().len()),
        ("MVII #$0038, R1", 2)
    );
    let prefix = machine.instruction_at(0x102e);
    let long = machine.instruction_after(&prefix);
    assert_eq!(
        (prefix.to_string().as_str(), long.address()),
        ("SDBD", 0x102f)
    );
    assert_eq!(
        (long.to_string().as_str(), long.words().len()),
        ("MVII #$9000, R4", 3)
    );
    assert_eq!(machine.instruction_at(0x102f), long);
    assert_eq!(machine.instruction_after(&long).address(), 0x1032);
    // At the program counter the latch of the processor decides.
    run.to(1_000);
    let mut registers = *run.system.machine().cpu().registers();
    assert_eq!(run.system.machine().instruction_at(0x102f), long);
    registers.double_byte = false;
    run.system.intv_edit_registers(&registers).unwrap();
    assert_eq!(run.system.machine().instruction_at(0x102f).words().len(), 2);
}

#[test]
fn an_operand_with_the_code_of_sdbd_is_no_prefix() {
    let mut run = Run::new(Want::Nothing);
    // NOPs, then MVII #$0001, R1 and MVII #$0034, R4.
    let code = [0x02b9, 0x0001, 0x02bc, 0x0034, 0x0012];
    let words = core::iter::repeat_n(0x0034, 16).chain(code);
    let words: Vec<(u16, u16)> = (0x0230..).zip(words).collect();
    run.system.intv_write_ram(&words).unwrap();
    let machine = run.system.machine();
    let instruction = machine.instruction_at(0x0242);
    assert_eq!(instruction.to_string(), "MVII #$0034, R4");
    assert_eq!(instruction.words().len(), 2);
}
