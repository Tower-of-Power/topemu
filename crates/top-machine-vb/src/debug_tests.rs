// SPDX-License-Identifier: MPL-2.0
//! Events, stops and edits, on the program of the run tests.

use alloc::{vec, vec::Vec};

use top_bus::{
    Apply, CycleKind, Event, Observer, PcfxRetirement, ProbeEvent,
    av::{FrameSink, PcmBatch, PixelCode, Retain, Span, ViewId},
};
use top_cart::vb::Pak;
use top_core::{
    Flow, Inspect, Rewind, RuleMatch, RunOutcome, StopRequest, System, TableKind,
    run::StopWorkspace,
};
use top_state::StateError;
use top_time::Time;
use top_v810::Event as V810Event;

use crate::{
    CLOCK, VirtualBoy, VirtualBoyExt,
    bus::PAK_RAM,
    button,
    debug::EXCEPTION,
    machine::Machine,
    run_tests::{hash, power_on, run_to},
};

/// Where the main loop starts, its increment and its store of the count.
const LOOP: u32 = 0x0700_0046;
const STORE: u32 = LOOP + 6;
/// The count in work RAM, and the low halfword that the store writes.
const COUNT: u32 = 0x0500_0000;
/// The count's register.
const COUNTER: usize = 6;
/// The first instruction of the timer handler.
const HANDLER: u32 = 0xffff_fe10;

#[derive(Clone, Copy, PartialEq)]
enum Want {
    Nothing,
    Pc(u32),
    Write(u32),
    /// The first instruction that starts after a tick.
    After(u64),
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Seen {
    Probe(ProbeEvent),
    /// Address of a retired instruction and of the next one.
    Retired(u32, u32),
    /// Exception code and handler.
    Exception(u32, u32),
}

struct Watch {
    want: Want,
    journal: Vec<Seen>,
}

impl Observer for Watch {
    type Reason = Vec<RuleMatch<()>>;
    const ENABLED: bool = true;
    const BUS_STREAMS: bool = false;

    fn event(&mut self, _: u8, _: &Event) {}

    fn apply(&mut self, resource: u16, event: &Apply) {
        assert_eq!(resource, EXCEPTION);
        self.journal
            .push(Seen::Exception(event.written, event.sampled));
    }

    fn pcfx_retired(&mut self, retired: PcfxRetirement) {
        self.journal
            .push(Seen::Retired(retired.pc, retired.next_pc));
    }

    fn probe(&mut self, event: &ProbeEvent, resumed: bool) -> Flow<Self::Reason> {
        self.journal.push(Seen::Probe(*event));
        let hit = match (self.want, *event) {
            (Want::Pc(want), ProbeEvent::Insn { pc, .. }) => pc == want,
            (Want::Write(want), ProbeEvent::After { addr, kind, .. }) => {
                addr == want && kind == CycleKind::Write
            }
            (Want::After(start), ProbeEvent::Insn { at, .. }) => at > start,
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
    rows: Vec<(ViewId, u16, Vec<PixelCode>)>,
    pcm: Vec<(u64, [i16; 2])>,
}

impl FrameSink for Capture {
    fn span(&mut self, _: Span, _: &[PixelCode]) {
        panic!("both eyes are views");
    }

    fn view_span(&mut self, view: ViewId, _: u64, span: Span, codes: &[PixelCode]) {
        self.rows.push((view, span.raster, codes.to_vec()));
    }

    fn pcm(&mut self, batch: PcmBatch<'_>) {
        self.pcm
            .extend((batch.first..).zip(batch.frames.iter().copied()));
    }
}

impl Retain for Capture {
    type Mark = (usize, usize);

    fn mark(&self) -> Self::Mark {
        (self.rows.len(), self.pcm.len())
    }

    fn resume(&mut self, (rows, pcm): Self::Mark) {
        self.rows.truncate(rows);
        self.pcm.truncate(pcm);
    }
}

struct Run {
    system: System<VirtualBoy>,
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
            system: power_on(),
            inspect,
            output: Capture::default(),
        }
    }

    /// Runs to a clock, or to a stop.
    fn to(&mut self, clock: u64) -> Vec<StopRequest<()>> {
        let mut recovery = self.system.slot();
        let target = Time::pcfx(clock * CLOCK);
        if !self.inspect.stopping {
            let outcome = self.system.run_vb_with_output(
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
        let outcome =
            self.system
                .run_vb_stoppable(&mut self.inspect, target, workspace, &mut self.output);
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
            RunOutcome::StateError(error) => panic!("the run failed: {error:?}"),
            _ => panic!("the run failed"),
        }
    }

    fn pc(&self) -> u32 {
        self.system.machine().settled_cpu().pc()
    }

    /// The count in the register and in memory.
    fn counts(&self) -> [u32; 2] {
        let machine = self.system.machine();
        let settled = machine.settled();
        let count = [0, 1].map(|at| machine.settled_byte(&settled, COUNT + at));
        [
            settled.cpu.registers()[COUNTER],
            u16::from_le_bytes(count).into(),
        ]
    }
}

fn started(seen: &Seen) -> Option<(u32, u64)> {
    match *seen {
        Seen::Probe(ProbeEvent::Insn { pc, at, .. }) => Some((pc, at)),
        _ => None,
    }
}

#[test]
fn events_name_the_beat_the_instruction_and_the_exception() {
    let mut run = Run::new(Want::Nothing);
    run.to(20_000);
    // Observing changes nothing.
    let mut plain = power_on();
    run_to(&mut plain, 20_000);
    assert_eq!(hash(&mut run.system), hash(&mut plain));

    let journal = &run.inspect.obs.journal;
    let writes: Vec<_> = journal
        .iter()
        .filter_map(|seen| match *seen {
            Seen::Probe(ProbeEvent::After {
                addr: COUNT,
                pc,
                data,
                kind: CycleKind::Write,
                ..
            }) => Some((pc, data)),
            _ => None,
        })
        .collect();
    assert!(writes.len() > 10);
    assert!(
        (1..)
            .zip(&writes)
            .all(|(n, &write)| write == (Some(STORE), n))
    );
    let entries = journal
        .iter()
        .filter(|&&seen| seen == Seen::Exception(0xfe10, HANDLER))
        .count();
    assert!(entries > 2);
    let handlers = journal
        .iter()
        .filter_map(started)
        .filter(|&(pc, _)| pc == HANDLER);
    assert_eq!(handlers.count(), entries);
    // Every retired instruction started where the one before said, but for
    // the interrupts.
    let mut next = None;
    for seen in journal {
        match *seen {
            Seen::Retired(_, after) => next = Some(after),
            Seen::Exception(_, handler) => next = Some(handler),
            Seen::Probe(ProbeEvent::Insn { pc, .. }) => assert!(next.is_none_or(|at| at == pc)),
            Seen::Probe(_) => {}
        }
    }
}

#[test]
fn a_breakpoint_stops_before_the_instruction_and_resumes_once() {
    let mut run = Run::new(Want::Pc(STORE));
    for count in 0..3 {
        let stops = run.to(20_000);
        assert_eq!(stops.len(), 1);
        assert!(stops[0].pending);
        assert_eq!(stops[0].at, run.system.cut());
        assert_eq!(run.pc(), STORE);
        // The addition before it is done, and the store is not.
        assert_eq!(run.counts(), [count + 1, count]);
        // A button in between does not make it stop here again.
        run.system.vb_set_buttons(button::A).unwrap();
    }
}

#[test]
fn a_watchpoint_stops_one_clock_after_the_beat() {
    let mut run = Run::new(Want::Write(COUNT));
    for count in 1..4 {
        let stops = run.to(20_000);
        assert_eq!(stops.len(), 1);
        assert!(!stops[0].pending);
        assert_eq!(run.system.cut().edge, stops[0].at.edge + CLOCK);
        assert_eq!(run.counts(), [count; 2]);
    }
}

#[test]
fn steps_visit_every_instruction_and_enter_the_interrupt() {
    let (from, end) = (3_000, 6_000);
    let mut whole = Run::new(Want::Nothing);
    whole.to(end);
    let expected: Vec<_> = whole
        .inspect
        .obs
        .journal
        .iter()
        .filter_map(started)
        .filter(|&(_, at)| at > from * CLOCK)
        .collect();

    let mut run = Run::new(Want::After(from * CLOCK));
    let mut visited = Vec::new();
    while !run.to(end).is_empty() {
        let at = run.system.cut().edge;
        // The run without stops does not see what starts at its end.
        if at < end * CLOCK {
            visited.push((run.pc(), at));
        }
        run.inspect.obs.want = Want::After(at);
    }
    assert!(visited.iter().any(|&(pc, _)| pc == HANDLER));
    assert_eq!(visited, expected);
}

/// Both eyes and the sound of a frame, with stops all over it.
#[test]
fn stops_leave_the_output_and_the_state_as_they_were() {
    const END: u64 = 400_000;
    let mut whole = Run::new(Want::Nothing);
    whole.to(END);
    assert_eq!(whole.output.rows.len(), 2 * 224);
    let mut run = Run::new(Want::Pc(HANDLER));
    let mut stops = 0;
    while !run.to(END).is_empty() {
        stops += 1;
    }
    assert!(stops > 100);
    assert_eq!(hash(&mut run.system), hash(&mut whole.system));
    assert!(run.output == whole.output);
    let same = run.inspect.obs.journal == whole.inspect.obs.journal;
    assert!(same, "the events differ");
}

/// The word reaches the memory at the clock where the next instruction starts.
/// A stop there shows the store as done, and an edit there neither loses it nor
/// is undone by it.
#[test]
fn a_stop_after_a_store_has_the_store() {
    let mut run = Run::new(Want::Pc(STORE));
    run.to(20_000);
    let edited = run.system.vb_edit_cpu(|cpu| {
        let register = COUNTER.to_le_bytes()[0];
        cpu.set_register(register, 0x1234_5678)
    });
    edited.unwrap();
    run.inspect.obs.want = Want::Pc(STORE + 4);
    run.to(20_000);
    let word = |run: &Run| {
        let machine = run.system.machine();
        let settled = machine.settled();
        let owed = !settled.writes.is_empty();
        // Through a mirror of the work RAM.
        let bytes = [0, 1, 2, 3].map(|at| machine.settled_byte(&settled, 0xfd00_0000 + at));
        (u32::from_le_bytes(bytes), owed)
    };
    assert_eq!(run.pc(), STORE + 4);
    assert_eq!(word(&run), (0x1234_5678, true));
    assert_eq!(run.system.machine().parts().read_half(COUNT + 2), 0);

    run.system.vb_edit_cpu(|_| true).unwrap();
    assert_eq!(run.pc(), STORE + 4);
    assert_eq!(word(&run), (0x1234_5678, false));

    for want in [STORE, STORE + 4] {
        run.inspect.obs.want = Want::Pc(want);
        run.to(20_000);
    }
    assert_eq!(word(&run), (0x1234_5679, true));
    run.system.vb_edit_memory(COUNT + 2, &[0xab]).unwrap();
    assert_eq!(word(&run), (0x12ab_5679, false));
    run.inspect.obs.want = Want::Pc(STORE);
    run.to(20_000);
    assert_eq!(word(&run).0, 0x12ab_5679);
    assert_eq!(
        run.system.machine().settled_cpu().registers()[COUNTER],
        0x12ab_567a
    );
}

#[test]
fn an_edit_acts_before_the_instruction() {
    let mut run = Run::new(Want::Pc(STORE));
    run.to(20_000);
    let machine = run.system.machine();
    // The edit starts from the settled processor.
    assert_ne!(machine.cpu().registers(), machine.settled_cpu().registers());
    run.system
        .vb_edit_cpu(|cpu| cpu.set_register(COUNTER.to_le_bytes()[0], 0x1234))
        .unwrap();
    assert_eq!(run.pc(), STORE);
    run.inspect.obs.want = Want::Write(COUNT);
    run.to(20_000);
    assert_eq!(run.counts(), [0x1234; 2]);
    let before = hash(&mut run.system);
    let refused = run.system.vb_edit_cpu(|cpu| {
        cpu.set_pc(0);
        false
    });
    assert_eq!(refused, Err(StateError::InvalidScalar));
    assert_eq!(hash(&mut run.system), before);
}

#[test]
fn only_memory_can_be_edited_and_all_of_it_or_none() {
    let mut system = power_on();
    // Work RAM, a mirror of it, battery RAM, video memory and its mirror of
    // the characters.
    for address in [
        0x0500_1001,
        0xfd00_2003,
        0x0600_0101,
        0x0002_0801,
        0x0007_8001,
    ] {
        system.vb_edit_memory(address, &[0xa5, 0x5a]).unwrap();
        let parts = system.machine().parts();
        assert_eq!(parts.read_byte(address), 0xa5, "{address:#x}");
        assert_eq!(parts.read_byte(address + 1), 0x5a, "{address:#x}");
    }
    let before = hash(&mut system);
    // The sound chip, a video register, a board register, the ROM and the end
    // of the video memory.
    for (address, bytes) in [
        (0x0100_0000, &[1][..]),
        (0x0005_f824, &[1]),
        (0x0200_0024, &[1]),
        (0x0700_0000, &[1]),
        (0x0003_ffff, &[1, 1]),
    ] {
        let refused = system.vb_edit_memory(address, bytes);
        assert_eq!(refused, Err(StateError::InvalidScalar), "{address:#x}");
    }
    assert_eq!(hash(&mut system), before);
}

/// A bit string gives its registers new values before it ends.
#[test]
fn the_settled_processor_has_the_progress_of_a_bit_string() {
    const LENGTH: usize = 28;
    let program: [u16; 10] = [
        0xbfa0, 0x0500, // MOVHI 0x0500, r0, r29: to work RAM
        0xbfc0, 0x0700, // MOVHI 0x0700, r0, r30: from the ROM
        0xa380, 96, // MOVEA 96, r0, r28
        0x4340, 0x4360, // MOV 0, r26 and MOV 0, r27
        0x7c0b, // MOVBSU
        0x8a00, // BR to itself
    ];
    let reset: [u16; 3] = [0xbfe0, 0x0700, 0x181f]; // MOVHI 0x0700, r0, r31; JMP [r31]
    let mut rom = vec![0; 0x400].into_boxed_slice();
    for (start, code) in [(0, &program[..]), (0x3f0, &reset)] {
        for (pair, word) in rom[start..].chunks_exact_mut(2).zip(code) {
            pair.copy_from_slice(&word.to_le_bytes());
        }
    }
    let mut machine = Machine::new(Pak::new(rom, None, PAK_RAM).unwrap());
    let mut left = Vec::new();
    for _ in 0..5_000 {
        let before = machine.cpu().registers()[LENGTH];
        let settled = machine.settled_cpu().registers()[LENGTH];
        if machine.step(&mut ()) == V810Event::StringProgress {
            assert_eq!(settled, machine.cpu().registers()[LENGTH]);
            left.push([before, settled]);
        }
    }
    assert_eq!(left, [[96, 64], [64, 32], [32, 0]]);
}
