// SPDX-License-Identifier: MPL-2.0
//! Events and stops, on a small program with a loop, a routine and an
//! exception handler.

use alloc::{boxed::Box, vec, vec::Vec};
use core::num::NonZeroU64;

use top_bus::{
    Apply, CycleKind, Event, Observer, ProbeEvent, Size,
    av::{FrameSink, PcmBatch, PixelCode, Retain, Span},
};
use top_core::{
    Flow, Inspect, Play, Rewind, RuleMatch, RunOutcome, StopRequest, System, TableKind,
    run::StopWorkspace,
};
use top_disc::DiscSet;
use top_psx::{Board as Model, ConsoleProfile, ConsoleRegion};
use top_state::StateHash;
use top_time::Time;

use super::{EXECUTED, FLOW, Register, Space, storage_address};
use crate::{Machine, Psx, PsxExt, tests::Program};

const PROFILE: ConsoleProfile = ConsoleProfile::new(Model::Pu18, ConsoleRegion::NorthAmerica);

/// The loop counts in T2.
const CALL: u32 = 0xbfc0_001c;
const BYTE_STORE: u32 = 0xbfc0_0024;
const SYSCALL: u32 = 0xbfc0_0030;
const BRANCH: u32 = 0xbfc0_0034;
const ROUTINE: u32 = 0xbfc0_0040;
/// The handler that the firmware vector selects.
const HANDLER: u32 = 0xbfc0_0180;

const LOOP: [u32; 14] = [
    0x3c08_8000, // $14: LUI T0, $8000
    0x3508_1000, // $18: ORI T0, T0, $1000
    0x0ff0_0010, // $1C: JAL $40
    0x254a_0001, // $20: ADDIU T2, T2, 1
    0xa10a_0001, // $24: SB T2, 1(T0)
    0xa90a_0001, // $28: SWL T2, 1(T0)
    0x8d0b_0000, // $2C: LW T3, 0(T0)
    0x0000_000c, // $30: SYSCALL
    0x1000_fff9, // $34: B $1C
    0x0000_0000, // $38: NOP
    0x0000_0000, // $3C
    0xad0a_0004, // $40: SW T2, 4(T0)
    0x03e0_0008, // $44: JR RA
    0x0000_0000, // $48: NOP
];
const RETURN: [u32; 5] = [
    0x401a_7000, // MFC0 K0, EPC
    0x0000_0000, // NOP
    0x275a_0004, // ADDIU K0, K0, 4
    0x0340_0008, // JR K0
    0x4200_0010, // RFE
];

fn image() -> Box<[u8]> {
    let mut program = Program::start();
    assert_eq!(program.0.len(), 5);
    program.0.extend(LOOP);
    program.0.resize(0x60, 0);
    program.0.extend(RETURN);
    program.image()
}

fn power_on() -> System<Psx> {
    Psx::power_on(PROFILE, image(), DiscSet::default(), NonZeroU64::MIN).unwrap()
}

fn hash(system: &mut System<Psx>) -> StateHash {
    let (mut scratch, mut cache) = system.hash_tools();
    system.state_hash(&mut scratch, &mut cache).unwrap()
}

/// The picture and the sound of a run.
#[derive(Debug, Default, Eq, PartialEq)]
pub(crate) struct Log {
    spans: Vec<(u64, u16, u64, u64, usize)>,
    frames: Vec<[i16; 2]>,
}

impl Log {
    pub(crate) fn heard(&self) -> usize {
        self.frames.len()
    }
}

impl FrameSink for Log {
    fn span(&mut self, _: Span, _: &[PixelCode]) {
        panic!("every span has a line origin")
    }

    fn raster_span(&mut self, origin: u64, span: Span, codes: &[PixelCode]) {
        let Span {
            raster,
            start,
            period,
        } = span;
        self.spans
            .push((origin, raster, start, period, codes.len()));
    }

    fn pcm(&mut self, batch: PcmBatch<'_>) {
        self.frames.extend(batch.frames);
    }
}

impl Retain for Log {
    type Mark = (usize, usize);

    fn mark(&self) -> Self::Mark {
        (self.spans.len(), self.frames.len())
    }

    fn resume(&mut self, (spans, frames): Self::Mark) {
        self.spans.truncate(spans);
        self.frames.truncate(frames);
    }
}

#[derive(Clone, Copy)]
pub(crate) enum Want {
    Nothing,
    Pc(u32),
    /// A write to this byte, through any segment.
    Write(u32),
    /// The end of a step that started before.
    End(u64),
}

pub(crate) struct Watch {
    want: Want,
    journal: Vec<ProbeEvent>,
    pub(crate) cd: Vec<super::CdEvent>,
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
            (Want::Pc(want), ProbeEvent::Insn { pc, .. }) => pc == want,
            (
                Want::Write(want),
                ProbeEvent::After {
                    addr,
                    kind: CycleKind::Write,
                    ..
                },
            ) => storage_address(addr) == storage_address(want),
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
    type Mark = (usize, usize);

    fn mark(&mut self) -> Self::Mark {
        (self.journal.len(), self.cd.len())
    }

    fn rewind(&mut self, mark: &Self::Mark) {
        self.journal.truncate(mark.0);
        self.cd.truncate(mark.1);
    }
}

pub(crate) fn watch(want: Want) -> Inspect<Watch> {
    let watch = Watch {
        want,
        journal: Vec::new(),
        cd: Vec::new(),
    };
    Inspect::trace(watch, TableKind::Exact)
}

fn play(system: &mut System<Psx>, tick: u64, log: &mut Log) {
    let mut recovery = system.slot();
    let at = Time::psx(tick);
    let outcome = system.run_psx_with_output(&mut Play, at, &mut recovery, log);
    assert_eq!(outcome, RunOutcome::Reached(at));
}

pub(crate) fn seek(
    system: &mut System<Psx>,
    inspect: &mut Inspect<Watch>,
    tick: u64,
    log: &mut Log,
) -> RunOutcome<()> {
    let (mut recovery, mut equality) = (system.slot(), system.slot());
    inspect.stopping = true;
    let workspace = StopWorkspace {
        recovery: &mut recovery,
        equality: &mut equality,
        receipts: None,
    };
    system.run_psx_stoppable_observed(
        inspect,
        Time::psx(tick),
        workspace,
        log,
        Some(|watch, event| watch.cd.push(*event)),
    )
}

/// Runs to a stop and returns it.
fn stop(
    system: &mut System<Psx>,
    inspect: &mut Inspect<Watch>,
    tick: u64,
    log: &mut Log,
) -> StopRequest<()> {
    let RunOutcome::Stopped { cut, mut stops } = seek(system, inspect, tick, log) else {
        panic!("no stop");
    };
    assert_eq!(stops.len(), 1);
    assert_eq!(system.cut(), cut);
    inspect.resume.replace(&stops);
    stops.remove(0)
}

fn clocks(count: u64) -> u64 {
    let time = power_on().machine().board().timebase();
    count * time.system_clock()
}

/// What the events say, without their ticks.
#[derive(Debug, Eq, PartialEq)]
enum Said {
    Starts(u32),
    Ran(u32, u32),
    Moved(char, Size, u32, u32),
    Level(u32),
}
use Said::{Level, Moved, Ran, Starts};

fn said(journal: &[ProbeEvent]) -> Vec<Said> {
    let said = journal.iter().filter_map(|event| match *event {
        ProbeEvent::Insn { pc, .. } => Some(Starts(pc)),
        ProbeEvent::After {
            addr: EXECUTED,
            data,
            pc,
            ..
        } => Some(Ran(pc.unwrap(), data)),
        ProbeEvent::After {
            addr: FLOW, data, ..
        } => Some(Level(data)),
        ProbeEvent::After {
            addr,
            size,
            data,
            kind,
            ..
        } => {
            let kind = if kind == CycleKind::Write { 'w' } else { 'r' };
            Some(Moved(kind, size, addr, data))
        }
        _ => None,
    });
    said.collect()
}

#[test]
fn the_events_tell_what_the_program_does() {
    let mut system = power_on();
    let mut inspect = watch(Want::Nothing);
    inspect.stopping = false;
    let mut recovery = system.slot();
    let end = Time::psx(clocks(3_000));
    let outcome = system.run_psx_with_output(&mut inspect, end, &mut recovery, &mut ());
    assert_eq!(outcome, RunOutcome::Reached(end));

    let journal = said(&inspect.obs.journal);
    let first = journal.iter().position(|it| *it == Starts(CALL)).unwrap();
    let expected = [
        Starts(CALL),
        Ran(CALL, LOOP[2]),
        Level(1),
        Starts(CALL + 4),
        Ran(CALL + 4, LOOP[3]),
        Starts(ROUTINE),
        Ran(ROUTINE, LOOP[11]),
        Moved('w', Size::Long, 0x8000_1004, 1),
        Starts(ROUTINE + 4),
        Ran(ROUTINE + 4, LOOP[12]),
        // The return takes effect behind its delay slot.
        Starts(ROUTINE + 8),
        Ran(ROUTINE + 8, 0),
        Level(0),
        Starts(BYTE_STORE),
        Ran(BYTE_STORE, LOOP[4]),
        Moved('w', Size::Byte, 0x8000_1001, 1),
        Starts(BYTE_STORE + 4),
        Ran(BYTE_STORE + 4, LOOP[5]),
        // Two bytes of the word, from the top of the register.
        Moved('w', Size::Byte, 0x8000_1000, 0),
        Moved('w', Size::Byte, 0x8000_1001, 0),
        Starts(BYTE_STORE + 8),
        Ran(BYTE_STORE + 8, LOOP[6]),
        Moved('r', Size::Long, 0x8000_1000, 0),
        Starts(SYSCALL),
        Ran(SYSCALL, LOOP[7]),
        Level(1),
        Starts(HANDLER),
        Ran(HANDLER, RETURN[0]),
        Starts(HANDLER + 4),
        Ran(HANDLER + 4, RETURN[1]),
        Starts(HANDLER + 8),
        Ran(HANDLER + 8, RETURN[2]),
        Starts(HANDLER + 12),
        Ran(HANDLER + 12, RETURN[3]),
        Starts(HANDLER + 16),
        Ran(HANDLER + 16, RETURN[4]),
        Level(0),
        Starts(BRANCH),
        Ran(BRANCH, LOOP[8]),
    ];
    assert_eq!(journal[first..first + expected.len()], expected);

    // Looking changes nothing.
    let mut plain = power_on();
    play(&mut plain, end.edge, &mut Log::default());
    assert_eq!(hash(&mut plain), hash(&mut system));
}

/// An interrupt entry is a step without an instruction.
#[test]
fn an_interrupt_entry_names_no_instruction() {
    let mut system = power_on();
    let end = clocks(2_000);
    let mut log = Log::default();
    stop(&mut system, &mut watch(Want::Pc(CALL)), end, &mut log);
    // A software request, with the vectors in the firmware.
    let edits = [(Register::Status, 0x0040_0101), (Register::Cause, 0x0100)];
    system.psx_write_registers(&edits).unwrap();
    let mut inspect = watch(Want::Pc(HANDLER));
    stop(&mut system, &mut inspect, end, &mut log);
    // The handler's own event comes again when the run goes on.
    assert_eq!(said(&inspect.obs.journal), [Level(1)]);
    assert_eq!(system.machine().cpu().pc(), HANDLER);
    assert_eq!(system.machine().cpu().cop0(14), Some(CALL));
}

/// Stops at every pass of the breakpoint, before the instruction, and leaves
/// the machine and the output of a run without stops.
#[test]
fn a_breakpoint_stops_before_its_instruction() {
    let end = clocks(20_000);
    let mut whole = power_on();
    let mut expected = Log::default();
    play(&mut whole, end, &mut expected);

    let mut system = power_on();
    let mut inspect = watch(Want::Pc(ROUTINE));
    let mut log = Log::default();
    for count in 1..=5 {
        let hit = stop(&mut system, &mut inspect, end, &mut log);
        assert_eq!(hit.at, system.cut());
        assert_eq!(system.machine().now(), system.cut());
        assert_eq!(system.machine().cpu().pc(), ROUTINE);
        assert_eq!(system.machine().cpu().registers()[10], count);
        let mut plain = power_on();
        play(&mut plain, hit.at.edge, &mut Log::default());
        assert_eq!(hash(&mut plain), hash(&mut system));
    }
    inspect.obs.want = Want::Nothing;
    let outcome = seek(&mut system, &mut inspect, end, &mut log);
    assert_eq!(outcome, RunOutcome::Reached(Time::psx(end)));
    assert_eq!(hash(&mut system), hash(&mut whole));
    assert_eq!(log, expected);
    assert!(!log.frames.is_empty() && !log.spans.is_empty());
}

/// A stop at a store stands behind the instruction, also when the run was to
/// end inside it.
#[test]
fn a_store_stops_behind_its_instruction() {
    let far = clocks(20_000);
    // The store of the routine, through another segment.
    let want = Want::Write(0xa000_1004);
    let mut system = power_on();
    let mut log = Log::default();
    let hit = stop(&mut system, &mut watch(want), far, &mut log);
    assert_eq!(system.machine().cpu().pc(), ROUTINE + 4);
    assert_eq!(system.cut().edge, hit.at.edge + 1);
    assert!(system.machine().now().edge > system.cut().edge);
    let expected = hash(&mut system);

    let mut short = power_on();
    let mut inspect = watch(want);
    let again = stop(&mut short, &mut inspect, hit.at.edge + 1, &mut log);
    assert_eq!(again.at, hit.at);
    assert_eq!(hash(&mut short), expected);
    // The next one is a pass of the loop later.
    let next = stop(&mut short, &mut inspect, far, &mut log);
    assert!(next.at.edge > hit.at.edge);
    assert_eq!(short.machine().cpu().registers()[10], 2);
}

#[test]
fn a_step_ends_at_the_next_instruction() {
    let mut system = power_on();
    let mut log = Log::default();
    for step in 1..20 {
        let start = system.cut().edge;
        let hit = stop(
            &mut system,
            &mut watch(Want::End(start)),
            clocks(5_000),
            &mut log,
        );
        assert_eq!(hit.at, system.cut());
        let mut machine = Machine::new(PROFILE, image(), DiscSet::default()).unwrap();
        for _ in 0..step {
            machine.step().unwrap();
        }
        assert_eq!(system.machine().now(), machine.now());
        assert_eq!(system.machine().cpu().pc(), machine.cpu().pc());
    }
}

#[test]
fn a_debugger_reads_and_writes_storage() {
    let mut system = power_on();
    let mut log = Log::default();
    stop(
        &mut system,
        &mut watch(Want::Pc(CALL)),
        clocks(2_000),
        &mut log,
    );
    system
        .psx_write_memory(Space::Ram, 0x1000, &[1, 2, 3, 4])
        .unwrap();
    system
        .psx_write_memory(Space::Scratchpad, 0x3ff, &[9])
        .unwrap();
    let board = system.machine().board();
    // Every segment and the mirrors of the RAM.
    for address in [0x1002, 0x8000_1002, 0xa000_1002, 0x8060_1002] {
        assert_eq!(board.peek(address), Some(3), "{address:#x}");
    }
    assert_eq!(board.peek(0x1f80_03ff), Some(9));
    assert_eq!(board.peek(0xbfc0_001f), Some(0x0f));
    // A device, and the scratchpad where it does not answer.
    assert_eq!(board.peek(0x1f80_1070), None);
    assert_eq!(board.peek(0xbf80_0000), None);
    assert_eq!(system.machine().instruction_word(CALL), Some(LOOP[2]));
    assert_eq!(system.machine().instruction_word(CALL + 1), None);
    assert_eq!(system.machine().instruction_word(0x1f80_0000), None);
    for (space, offset) in [
        (Space::Firmware, 0),
        (Space::Ram, 0x1f_ffff),
        (Space::Video, 0x10_0000),
        (Space::Sound, 0x08_0000),
    ] {
        assert!(system.psx_write_memory(space, offset, &[0; 2]).is_err());
    }

    let edits = [
        (Register::General(10), 40),
        (Register::Lo, 7),
        (Register::Pc, CALL + 4),
    ];
    system.psx_write_registers(&edits).unwrap();
    let cpu = system.machine().cpu();
    assert_eq!((cpu.registers()[10], cpu.hi_lo().1), (40, 7));
    assert_eq!((cpu.pc(), cpu.delay_slot()), (CALL + 4, None));
    // All or nothing.
    let edits = [(Register::Hi, 1), (Register::General(0), 1)];
    assert!(system.psx_write_registers(&edits).is_err());
    assert_eq!(system.machine().cpu().hi_lo().0, 0);
}
