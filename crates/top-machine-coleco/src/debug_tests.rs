// SPDX-License-Identifier: MPL-2.0
//! Stops leave the machine, its picture and its sound as a run without them.

use alloc::{vec, vec::Vec};
use core::num::NonZeroU64;

use top_bus::{
    Apply, CycleKind, Event, Observer, ProbeEvent,
    av::{FrameSink, PcmBatch, PixelCode, Retain, Span},
};
use top_coleco::{memory::FIRMWARE_LEN, timing};
use top_core::{
    Flow, Inspect, Rewind, RuleMatch, RunOutcome, StopRequest, System, TableKind,
    run::StopWorkspace,
};
use top_time::Time;
use top_z80::DebugRegister;

use crate::{
    Cartridge, Coleco, ColecoExt, Config, ControllerChange, ControllerInput, ControllerPort,
    Expansion, debug::Storage,
};

const LINE: u64 = timing::LINE_TICKS as u64;

/// Counts at `$7000` and plays the count; the video interrupt counts at
/// `$7001`. The main loop is at `$0010`.
fn power_on() -> System<Coleco> {
    let mut rom = vec![0; FIRMWARE_LEN];
    for (at, code) in [
        (
            0x00,
            &[
                0x31, 0x00, 0x74, // LD SP,$7400
                0x3e, 0xe0, 0xd3, 0xbf, // register 1 = $E0
                0x3e, 0x81, 0xd3, 0xbf, //
            ][..],
        ),
        (
            0x10,
            &[
                0x3a, 0x00, 0x70, // $10: LD A,($7000)
                0x3c, // $13: INC A
                0x32, 0x00, 0x70, // $14: LD ($7000),A
                0xd3, 0xe0, // $17: OUT ($E0),A
                0xcd, 0x20, 0x00, // $19: CALL $0020
                0x18, 0xf2, // $1C: JR $0010
            ],
        ),
        (0x20, &[0xdb, 0xfc, 0xc9]), // IN A,($FC); RET
        (
            0x66,
            &[
                0xf5, 0x3a, 0x01, 0x70, 0x3c, 0x32, 0x01, 0x70, // count
                0xdb, 0xbf, 0xf1, 0xed, 0x45, // status; POP AF; RETN
            ],
        ),
    ] {
        rom[at..at + code.len()].copy_from_slice(code);
    }
    let config = Config {
        expansion: Expansion::SuperGameModule,
        ..Config::default()
    };
    Coleco::power_on(config, Some(rom.into()), Cartridge::Empty, NonZeroU64::MIN).unwrap()
}

#[derive(Clone, Copy, PartialEq)]
enum Want {
    Nothing,
    Pc(u32),
    EveryInstruction,
    /// Before (`false`) or after (`true`) an access of this kind.
    Access(CycleKind, u32, bool),
}

struct Watch(Want);

impl Observer for Watch {
    type Reason = Vec<RuleMatch<()>>;
    const ENABLED: bool = true;
    const BUS_STREAMS: bool = false;

    fn event(&mut self, _: u8, _: &Event) {}
    fn apply(&mut self, _: u16, _: &Apply) {}

    fn probe(&mut self, event: &ProbeEvent, _: bool) -> Flow<Self::Reason> {
        let hit = match (self.0, *event) {
            (Want::EveryInstruction, ProbeEvent::Insn { .. }) => true,
            (Want::Pc(want), ProbeEvent::Insn { pc, .. }) => pc == want,
            (Want::Access(want, at, false), ProbeEvent::Before { kind, addr, .. })
            | (Want::Access(want, at, true), ProbeEvent::After { kind, addr, .. }) => {
                kind == want && addr & 0xff == at & 0xff
            }
            _ => false,
        };
        if hit {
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
    type Mark = ();
    fn mark(&mut self) {}
    fn rewind(&mut self, (): &()) {}
}

#[derive(Default, PartialEq)]
struct Capture {
    dots: Vec<(u64, PixelCode)>,
    pcm: Vec<(u64, [i16; 2])>,
}

impl FrameSink for Capture {
    fn span(&mut self, span: Span, codes: &[PixelCode]) {
        let ticks = (0..).map(|dot| span.start + dot * span.period);
        self.dots.extend(ticks.zip(codes.iter().copied()));
    }

    fn pcm(&mut self, batch: PcmBatch<'_>) {
        self.pcm
            .extend((batch.first..).zip(batch.frames.iter().copied()));
    }
}

impl Retain for Capture {
    type Mark = (usize, usize);

    fn mark(&self) -> Self::Mark {
        (self.dots.len(), self.pcm.len())
    }

    fn resume(&mut self, (dots, pcm): Self::Mark) {
        self.dots.truncate(dots);
        self.pcm.truncate(pcm);
    }
}

struct Run {
    system: System<Coleco>,
    inspect: Inspect<Watch>,
    output: Capture,
}

impl Run {
    fn new(want: Want) -> Self {
        let mut inspect = Inspect::trace(Watch(want), TableKind::Exact);
        inspect.stopping = want != Want::Nothing;
        Self {
            system: power_on(),
            inspect,
            output: Capture::default(),
        }
    }

    /// Run to a tick, or to a stop.
    fn to(&mut self, tick: u64) -> Vec<StopRequest<()>> {
        let target = Time::md(tick);
        let mut recovery = self.system.slot();
        if !self.inspect.stopping {
            let outcome = self.system.run_coleco_with_output(
                &mut self.inspect,
                target,
                &mut recovery,
                &mut self.output,
            );
            assert_eq!(outcome, RunOutcome::Reached(target));
            return Vec::new();
        }
        let mut equality = self.system.slot();
        let workspace = StopWorkspace {
            recovery: &mut recovery,
            equality: &mut equality,
            receipts: None,
        };
        let outcome = self.system.run_coleco_stoppable(
            &mut self.inspect,
            target,
            workspace,
            &mut self.output,
        );
        match outcome {
            RunOutcome::Reached(cut) => {
                assert_eq!(cut, target);
                Vec::new()
            }
            RunOutcome::Stopped { stops, .. } => {
                self.inspect.resume.replace(&stops);
                stops
            }
            _ => panic!("the run failed"),
        }
    }

    fn hash(&mut self) -> top_state::StateHash {
        let (mut scratch, mut cache) = self.system.hash_tools();
        self.system.state_hash(&mut scratch, &mut cache).unwrap()
    }

    fn registers(&self) -> top_z80::Registers {
        *self.system.machine().cpu_registers()
    }
}

#[test]
fn a_run_with_stops_equals_a_run_without() {
    // Over the first video interrupt, at line 192 or so.
    let end = 200 * LINE;
    let mut plain = Run::new(Want::Nothing);
    plain.to(end);
    let expected = plain.hash();
    let board = plain.system.machine().board();
    assert!(!plain.output.dots.is_empty() && !plain.output.pcm.is_empty());
    assert_ne!(board.memory().read_ram(0), 0);
    for want in [
        Want::EveryInstruction,
        Want::Pc(0x13),
        Want::Pc(0x66),
        Want::Access(CycleKind::Write, 0x7000, false),
        Want::Access(CycleKind::Write, 0x7000, true),
        Want::Access(CycleKind::IoWrite, 0xe0, true),
        Want::Access(CycleKind::Fetch, 0x10, true),
    ] {
        let mut run = Run::new(want);
        let mut stops = 0;
        while !run.to(end).is_empty() {
            stops += 1;
            assert!(stops < 20_000, "no progress");
        }
        assert!(stops > 0);
        assert_eq!(run.system.cut(), Time::md(end));
        assert_eq!(run.hash(), expected);
        assert!(run.output == plain.output);
    }
}

#[test]
fn an_instruction_stop_comes_before_it_and_an_access_stop_after_the_byte() {
    let end = 10 * LINE;
    // $14 follows a register instruction, $17 a memory write.
    for (pc, late) in [(0x14, 0), (0x17, 1)] {
        let mut run = Run::new(Want::Pc(pc));
        let mut last = None;
        for _ in 0..3 {
            let stops = run.to(end);
            assert_eq!(stops.len(), 1);
            assert_eq!(run.system.cut().edge, stops[0].at.edge + late);
            assert_eq!(u32::from(run.system.coleco_instruction_address()), pc);
            assert_eq!(u32::from(run.registers().pc), pc);
            // The count of the loop in A, stored behind $14 only.
            let stored = run.system.machine().board().memory().read_ram(0);
            let count = run.registers().a;
            assert_eq!(count.wrapping_sub(stored), u8::from(pc == 0x14));
            assert!(last.is_none_or(|last: u8| last.wrapping_add(1) == count));
            last = Some(count);
        }
    }
    let mut before = Run::new(Want::Access(CycleKind::Write, 0x7000, false));
    before.to(end);
    let mut after = Run::new(Want::Access(CycleKind::Write, 0x7000, true));
    after.to(end);
    let stored = |run: &Run| run.system.machine().board().memory().read_ram(0);
    assert_eq!(stored(&after), after.registers().a);
    // The write is the last cycle of the instruction, which still runs.
    assert_eq!(after.registers().pc, 0x17);
    for run in [&before, &after] {
        assert_eq!(run.system.coleco_instruction_address(), 0x14);
    }
    assert_eq!(stored(&after), stored(&before).wrapping_add(1));
}

#[test]
fn an_input_at_a_stop_does_not_repeat_it() {
    let end = 10 * LINE;
    let mut run = Run::new(Want::Pc(0x14));
    run.to(end);
    let first = run.system.cut();
    let change = ControllerChange::Step { forward: true };
    let input = ControllerInput {
        connector: ControllerPort::One,
        change,
    };
    run.system.coleco_push_inputs(&[(first, input)]).unwrap();
    run.system.coleco_push_reset(&[]).unwrap();
    assert_eq!(run.to(end).len(), 1);
    assert!(run.system.cut().edge > first.edge);
}

#[test]
fn edits_reach_ram_and_registers_between_instructions_only() {
    let mut run = Run::new(Want::Pc(0x14));
    let end = 10 * LINE;
    run.to(end);
    let system = &mut run.system;
    let writes = [
        (Storage::Ram, 0x3ff, 0x5a),
        (Storage::ModuleRam, 0x7fff, 0xa5),
    ];
    system.coleco_write_ram(&writes).unwrap();
    let board = system.machine().board();
    assert_eq!(board.peek_memory(0x73ff), Some(0x5a));
    assert_eq!(board.storage(Storage::ModuleRam).unwrap()[0x7fff], 0xa5);
    for (storage, offset) in [
        (Storage::Ram, 0x400),
        (Storage::ModuleRam, 0x8000),
        (Storage::Video, 0),
    ] {
        let writes = [(Storage::Ram, 0, 0x77), (storage, offset, 0x77)];
        assert!(system.coleco_write_ram(&writes).is_err());
    }
    assert_ne!(system.machine().board().memory().read_ram(0), 0x77);
    system
        .coleco_edit_registers(&[(DebugRegister::A, 0x40)])
        .unwrap();
    run.inspect.obs.0 = Want::Pc(0x17);
    run.to(end);
    assert_eq!(run.system.machine().board().memory().read_ram(0), 0x40);
    // One tick into the fetch.
    let refused = run.system.coleco_edit_registers(&[(DebugRegister::A, 0)]);
    assert!(refused.is_err());
}

#[test]
fn a_peek_changes_nothing_and_sees_the_map() {
    let system = power_on();
    let board = system.machine().board();
    assert_eq!(board.peek_memory(0x0010), Some(0x3a));
    assert_eq!(board.peek_memory(0x2000), None);
    assert_eq!(board.peek_memory(0x8000), None);
    assert_eq!(board.ram_at(0x6401), Some((Storage::Ram, 1)));
    assert_eq!(board.ram_at(0x0010), None);
    assert_eq!(board.cartridge_bank(), None);
    assert_eq!(board.module_sound_registers(), Some((0, [0; 16])));
}
