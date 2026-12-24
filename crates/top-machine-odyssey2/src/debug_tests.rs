// SPDX-License-Identifier: MPL-2.0
//! Events and stops, on the program of the run tests. Its main loop has
//! `MOV R0,#5; MOVX A,@R0; INC A; MOVX @R0,A` at `$35`, with the RAM selected.

use alloc::{string::ToString, vec, vec::Vec};

use top_bus::{
    Apply, CycleKind, Event, Observer, ProbeEvent,
    av::{FrameSink, PcmBatch, PixelCode, Retain, Span},
};
use top_core::{
    Flow, Inspect, Rewind, RuleMatch, RunOutcome, StopRequest, System, TableKind,
    run::StopWorkspace,
};
use top_time::Time;

use crate::{
    Model, Odyssey2, Odyssey2Ext,
    debug::{Space, access_address},
    run_tests::{hash, power_on, run_to},
};

/// The `MOVX @R0,A` that writes RAM byte 5, and the byte's event address.
const STORE: u16 = 0x39;
const COUNT: u32 = access_address(Space::External, 5);

#[derive(Clone, Copy, PartialEq)]
enum Want {
    Nothing,
    Pc(u16),
    Write(u32),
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
            ) => addr == want,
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
    raster: Vec<(u16, u64, PixelCode)>,
    pcm: Vec<(u64, [i16; 2])>,
}

impl FrameSink for Capture {
    fn span(&mut self, span: Span, codes: &[PixelCode]) {
        self.raster.extend(
            (0..)
                .zip(codes)
                .map(|(index, &code)| (span.raster, span.start + index * span.period, code)),
        );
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
    system: System<Odyssey2>,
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
            system: power_on(Model::Odyssey2),
            inspect,
            output: Capture::default(),
        }
    }

    /// Runs to a tick on the grid of cuts, or to a stop.
    fn to(&mut self, tick: u64) -> Vec<StopRequest<()>> {
        let mut recovery = self.system.slot();
        let target = Time::odyssey2(tick);
        let outcome = if self.inspect.stopping {
            let mut equality = self.system.slot();
            let workspace = StopWorkspace {
                recovery: &mut recovery,
                equality: &mut equality,
                receipts: None,
            };
            self.system.run_odyssey2_stoppable(
                &mut self.inspect,
                target,
                workspace,
                &mut self.output,
            )
        } else {
            let outcome = self.system.run_odyssey2_with_output(
                &mut self.inspect,
                target,
                &mut recovery,
                &mut self.output,
            );
            assert!(matches!(outcome, RunOutcome::Reached(cut) if cut == target));
            return Vec::new();
        };
        match outcome {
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
        self.system.machine().cpu().registers().pc
    }

    fn count(&self) -> u8 {
        self.system.machine().peek(Space::External, 5).unwrap()
    }
}

fn target(system: &System<Odyssey2>, lines: u64) -> u64 {
    let grid = system.machine().timebase();
    (lines * grid.line()).next_multiple_of(grid.machine_cycle())
}

#[test]
fn events_name_the_storage_and_the_instruction() {
    let mut run = Run::new(Want::Nothing);
    let end = target(&run.system, 300);
    run.to(end);
    // Observing changes nothing.
    let mut plain = power_on(Model::Odyssey2);
    run_to(&mut plain, end);
    assert_eq!(hash(&mut run.system), hash(&mut plain));

    let journal = &run.inspect.obs.journal;
    let accesses = |address: u32, wanted: CycleKind| {
        journal
            .iter()
            .filter_map(move |event| match *event {
                ProbeEvent::After {
                    addr,
                    pc,
                    data,
                    kind,
                    ..
                } if addr == address && kind == wanted => Some((pc.unwrap(), data)),
                _ => None,
            })
            .collect::<Vec<_>>()
    };
    let writes = accesses(COUNT, CycleKind::Write);
    assert_eq!(writes.len(), usize::from(run.count()));
    assert!((1..).zip(&writes).all(|(n, &write)| write == (0x39, n)));
    let reads = accesses(COUNT, CycleKind::Read);
    assert_eq!(reads.len(), writes.len());
    assert!((0..).zip(&reads).all(|(n, &(_, data))| data == n));
    // The background colour register, port 1 and R0 of bank 0.
    for (space, address, pc) in [
        (Space::Video, 0xa3, 0x31),
        (Space::Port, 1, 0x34),
        (Space::Internal, 0, 0x35),
    ] {
        let writes = accesses(access_address(space, address), CycleKind::Write);
        assert!(writes.iter().any(|&(at, _)| at == pc), "{space:?}");
    }
    // The latch counts, and works while port 1 bit 0 is low.
    let banks = accesses(access_address(Space::Port, 0), CycleKind::Write);
    assert!(!banks.is_empty());
    assert!(banks.windows(2).all(|pair| pair[0].1 != pair[1].1));
    let last = banks.last().unwrap().1;
    assert_eq!(run.system.machine().cartridge_bank(), last);
    // One start for each end, but for the interrupt entry.
    let starts = |wanted: u32| {
        journal
            .iter()
            .filter(|event| matches!(event, ProbeEvent::Insn { pc, .. } if *pc == wanted))
            .count()
    };
    assert_eq!(starts(3), 1);
    let (mut all, mut ends) = (0, 0);
    for event in journal {
        all += usize::from(matches!(event, ProbeEvent::Insn { .. }));
        ends += usize::from(matches!(event, ProbeEvent::InsnEnd { .. }));
    }
    assert_eq!(ends, all + 1);
}

#[test]
fn a_breakpoint_stops_before_the_instruction_and_resumes_once() {
    let mut run = Run::new(Want::Pc(STORE));
    let end = target(&run.system, 300);
    for count in 0..3 {
        let stops = run.to(end);
        assert_eq!(stops.len(), 1);
        assert!(stops[0].pending);
        assert_eq!((run.pc(), run.count()), (STORE, count));
        assert!(run.system.machine().between_instructions());
    }
}

#[test]
fn a_watchpoint_stops_at_the_end_of_the_cycle_that_writes() {
    let mut run = Run::new(Want::Write(COUNT));
    let end = target(&run.system, 300);
    for count in 1..4 {
        let stops = run.to(end);
        assert_eq!(stops.len(), 1);
        assert!(!stops[0].pending);
        let cycle = run.system.machine().timebase().machine_cycle();
        assert_eq!(run.system.cut().edge, stops[0].at.edge + cycle);
        assert_eq!((run.pc(), run.count()), (STORE + 1, count));
    }
}

#[test]
fn steps_visit_every_instruction_and_enter_the_interrupt() {
    let mut whole = Run::new(Want::Nothing);
    let end = target(&whole.system, 262);
    whole.to(end);
    let from = target(&whole.system, 240);
    let expected: Vec<u16> = whole
        .inspect
        .obs
        .journal
        .iter()
        .filter_map(|event| match *event {
            ProbeEvent::Insn { pc, at, .. } if at > from => u16::try_from(pc).ok(),
            _ => None,
        })
        .collect();

    let mut run = Run::new(Want::End(from));
    let mut visited = Vec::new();
    while !run.to(end).is_empty() {
        // An interrupt is a step of its own, from the instruction it delays.
        // The run without stops does not see what starts at its end.
        let interrupt = run.system.machine().cpu().takes_interrupt();
        if !interrupt && run.system.cut().edge < end {
            visited.push(run.pc());
        }
        run.inspect.obs.want = Want::End(run.system.cut().edge);
    }
    assert!(visited.contains(&3));
    assert_eq!(visited, expected);
}

#[test]
fn stops_leave_the_output_and_the_state_as_they_were() {
    let mut whole = Run::new(Want::Nothing);
    let end = target(&whole.system, 263);
    whole.to(end);
    for want in [Want::Pc(STORE), Want::Write(COUNT)] {
        let mut run = Run::new(want);
        let mut stops = 0;
        while !run.to(end).is_empty() {
            stops += 1;
        }
        assert!(stops > 20);
        assert_eq!(hash(&mut run.system), hash(&mut whole.system));
        assert!(run.output == whole.output);
        assert_eq!(run.inspect.obs.journal, whole.inspect.obs.journal);
    }
}

#[test]
fn edits_of_the_processor_are_checked() {
    let mut run = Run::new(Want::Nothing);
    let end = target(&run.system, 20);
    run.to(end);
    let mut registers = run.system.machine().cpu().snapshot();
    registers.a = 0x12;
    registers.ram[0x20] = 0x34;
    run.system.odyssey2_edit_cpu(&registers).unwrap();
    assert_eq!(run.system.machine().cpu().registers().a, 0x12);
    assert_eq!(run.system.machine().peek(Space::Internal, 0x20), Some(0x34));
    let before = hash(&mut run.system);
    registers.pc = 0x1000;
    assert!(run.system.odyssey2_edit_cpu(&registers).is_err());
    assert_eq!(hash(&mut run.system), before);
}

#[test]
fn peeks_end_with_the_space_and_code_follows_the_bank() {
    let run = Run::new(Want::Nothing);
    let machine = run.system.machine();
    for space in Space::ALL {
        assert!(machine.peek(space, space.addresses() - 1).is_some());
        assert_eq!(machine.peek(space, space.addresses()), None);
    }
    assert_eq!(machine.instruction_at(0x35).to_string(), "MOV R0,#05H");
    assert_eq!(machine.cartridge_offset(0x35), None);
    // All bank lines are high after power-on: the last bank of the dump.
    let offset = machine.cartridge_offset(0x700).unwrap();
    let bank = u8::try_from(offset / 0x800).unwrap();
    assert_eq!(machine.peek(Space::Program, 0x701), Some(bank));
}
