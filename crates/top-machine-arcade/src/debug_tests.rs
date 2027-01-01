// SPDX-License-Identifier: MPL-2.0
//! Events, stops and edits on the diagnostic program of Atari System 2. Its
//! main loop writes the handlebar position to the work RAM at 0200 and 0202.

use alloc::{vec, vec::Vec};
use core::num::NonZeroU64;

use top_arcade_atarisy2::{FIELD, Space};
use top_core::{
    Apply, CycleKind, Event, Flow, Inspect, Observer, Play, ProbeEvent, Rewind, RuleMatch,
    RunOutcome, Size, StopRequest, System, TableKind, run::StopWorkspace,
};
use top_time::Time;

use crate::{
    Arcade, ArcadeExt, REGISTRY, Sink, assemble_regions, atarisy2,
    debug::{EditError, Retain, STACK, event_address},
    tests::atari_regions,
};

/// The `MOV R0,@#0200` of the main loop, and the event address of that word.
const STORE: u16 = 0x81a6;
const WORD: u32 = event_address(Space::Work as u8, 0x200);

#[derive(Clone, Copy, PartialEq)]
enum Want {
    Nothing,
    Pc(u8, u16),
    Write(u32),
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
            (Want::Pc(cpu, want), ProbeEvent::Insn { master, pc, .. }) => {
                (master, pc) == (cpu, want.into())
            }
            (
                Want::Write(want),
                ProbeEvent::After {
                    addr,
                    kind: CycleKind::Write,
                    ..
                },
            ) => addr == want,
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

#[derive(Default, Debug, PartialEq)]
struct Capture {
    frames: Vec<(u64, Vec<u32>)>,
    samples: Vec<(u64, [i16; 2])>,
}

impl Sink for Capture {
    fn frame(&mut self, tick: u64, pixels: &[u32]) {
        self.frames.push((tick, pixels.to_vec()));
    }
    fn audio(&mut self, tick: u64, sample: [i16; 2]) {
        self.samples.push((tick, sample));
    }
}

impl Retain for Capture {
    type Mark = (usize, usize);
    fn mark(&self) -> Self::Mark {
        (self.frames.len(), self.samples.len())
    }
    fn rewind(&mut self, &(frames, samples): &Self::Mark) {
        self.frames.truncate(frames);
        self.samples.truncate(samples);
    }
}

fn power_on() -> System<Arcade> {
    let game = &atarisy2::DIAGNOSTIC;
    let mut system =
        Arcade::from_game(game, &atari_regions(), &[0, 0xc0], None, NonZeroU64::MIN).unwrap();
    system.arcade_set_yoke([0x40, 0xc0]).unwrap();
    system
}

fn state(system: &mut System<Arcade>) -> Vec<u8> {
    let mut bytes = vec![0; system.arcade_positional_len()];
    let mut scratch = system.state_scratch();
    system.arcade_encode(&mut bytes, &mut scratch).unwrap();
    bytes
}

struct Run {
    system: System<Arcade>,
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

    /// Runs to a tick or to a stop.
    fn to(&mut self, tick: u64) -> Vec<StopRequest<()>> {
        let mut recovery = self.system.slot();
        let target = Time::arcade(tick);
        if !self.inspect.stopping {
            let outcome = self.system.run_arcade_with_output(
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
        let outcome = self.system.run_arcade_stoppable(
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
            RunOutcome::Stopped { cut, stops } => {
                assert_eq!(cut, self.system.cut());
                assert_eq!(cut, self.system.machine().now());
                self.inspect.resume.replace(&stops);
                stops
            }
            _ => panic!("the run failed"),
        }
    }

    fn register(&self, cpu: u8, name: &str) -> u16 {
        let board = self.system.machine().debuggable().unwrap();
        let registers = board.registers(cpu);
        registers
            .iter()
            .find(|(known, _)| *known == name)
            .unwrap()
            .1
    }

    fn word(&self) -> [u8; 2] {
        let board = self.system.machine().debuggable().unwrap();
        [0x200, 0x201].map(|at| board.peek(Space::Work as u8, at).unwrap())
    }
}

#[test]
fn events_name_the_bus_the_memory_and_the_instruction() {
    let mut run = Run::new(Want::Nothing);
    run.to(FIELD * 2);
    // Observing changes nothing.
    let mut plain = power_on();
    let mut output = Capture::default();
    let mut slot = plain.slot();
    let target = Time::arcade(FIELD * 2);
    let outcome = plain.run_arcade_with_output(&mut Play, target, &mut slot, &mut output);
    assert_eq!(outcome, RunOutcome::Reached(target));
    assert_eq!(run.output, output);
    assert_eq!(state(&mut run.system), state(&mut plain));

    let journal = &run.inspect.obs.journal;
    let writes = |address: u32| {
        journal
            .iter()
            .filter_map(|event| match *event {
                ProbeEvent::After {
                    master,
                    addr,
                    size,
                    pc,
                    data,
                    kind: CycleKind::Write,
                    ..
                } if addr == address => Some((master, size, pc, data & 0xff)),
                _ => None,
            })
            .collect::<Vec<_>>()
    };
    let stores = writes(WORD);
    assert!(stores.len() > 2);
    let expected = (0, Size::Word, Some(STORE.into()), 0x40);
    assert!(stores.iter().all(|&store| store == expected));
    let bus = event_address(Space::MainBus as u8, 0x200);
    assert_eq!(writes(bus), stores);
    // The POKEY has no space of its own.
    let pokey = event_address(Space::SoundBus as u8, 0x180f);
    assert_eq!(writes(pokey), [(1, Size::Byte, Some(0xf007), 3)]);
    // The stack pointer and the opcode go with each instruction.
    let starts = journal
        .iter()
        .filter(|event| matches!(event, ProbeEvent::Insn { .. }))
        .count();
    assert_eq!(writes(event_address(STACK, 0)).len(), starts);
    let opcodes: Vec<_> = journal
        .windows(2)
        .filter_map(|pair| match *pair {
            [
                ProbeEvent::After { addr, data, .. },
                ProbeEvent::Insn { pc, .. },
            ] if addr == event_address(STACK, 0) && pc == u32::from(STORE) => Some(data >> 16),
            _ => None,
        })
        .collect();
    assert!(!opcodes.is_empty());
    assert!(opcodes.iter().all(|&opcode| opcode == 0o010_037));
}

#[test]
fn wheels_turn_the_same_under_observation() {
    let boot = || {
        let game = &atarisy2::SSPRINT;
        let regions = atari_regions();
        let mut system = Arcade::from_game(game, &regions, &[0, 0], None, NonZeroU64::MIN).unwrap();
        system.arcade_set_wheel(0, [0xff, 0x3f]).unwrap();
        system.arcade_set_wheel(2, [0xa0, 0x10]).unwrap();
        system
    };
    let mut plain = boot();
    let start = state(&mut plain);
    let mut output = Capture::default();
    let mut slot = plain.slot();
    let target = Time::arcade(FIELD * 2 + 5);
    let outcome = plain.run_arcade_with_output(&mut Play, target, &mut slot, &mut output);
    assert_eq!(outcome, RunOutcome::Reached(target));
    let expected = state(&mut plain);
    assert_ne!(expected, start);
    for want in [Want::Nothing, Want::Pc(0, STORE), Want::Write(WORD)] {
        let mut run = Run::new(want);
        run.system = boot();
        while !run.to(FIELD * 2 + 5).is_empty() {}
        assert_eq!(state(&mut run.system), expected);
        assert_eq!(run.output, output);
    }
}

#[test]
fn a_breakpoint_stops_before_the_instruction_of_either_processor() {
    for (cpu, pc) in [(0, STORE), (1, 0xf014)] {
        let mut run = Run::new(Want::Pc(cpu, pc));
        for _ in 0..3 {
            let before = run.system.cut().edge;
            let stops = run.to(FIELD * 3);
            assert_eq!(stops.len(), 1);
            assert!(stops[0].pending);
            assert!(run.system.cut().edge > before);
            assert_eq!(run.register(cpu, "PC"), pc);
            let board = run.system.machine().debuggable().unwrap();
            assert!(board.between_instructions(cpu));
            assert_eq!(board.next_at(cpu), run.system.cut().edge);
        }
    }
}

#[test]
fn a_watchpoint_stops_after_the_access() {
    let mut run = Run::new(Want::Write(WORD));
    assert_eq!(run.word(), [0, 0]);
    for _ in 0..3 {
        let stops = run.to(FIELD * 3);
        assert_eq!(stops.len(), 1);
        assert!(!stops[0].pending);
        assert_eq!(run.system.cut().edge, stops[0].at.edge + 1);
        assert_eq!(run.word()[0], 0x40);
        assert_eq!(run.register(0, "PC"), STORE + 4);
    }
}

#[test]
fn stops_leave_the_output_and_the_state_as_they_were() {
    let mut whole = Run::new(Want::Nothing);
    whole.to(FIELD * 2);
    let expected = state(&mut whole.system);
    let picture = whole.system.machine().frame_rgb();
    for want in [Want::Pc(0, STORE), Want::Write(WORD)] {
        let mut run = Run::new(want);
        let mut stops = 0;
        while !run.to(FIELD * 2).is_empty() {
            if stops == 0 {
                // A later read must not give this part of a picture again.
                assert_ne!(run.system.machine().frame_rgb(), picture);
            }
            stops += 1;
        }
        assert!(stops > 2);
        assert_eq!(run.system.machine().frame_rgb(), picture);
        assert_eq!(state(&mut run.system), expected);
        assert_eq!(run.output, whole.output);
        assert_eq!(run.inspect.obs.journal, whole.inspect.obs.journal);
    }
}

#[test]
fn edits_reach_the_board_and_bad_ones_change_nothing() {
    let mut run = Run::new(Want::Pc(0, STORE));
    run.to(FIELD * 2);
    run.system
        .arcade_edit(|board| {
            board.set_register(0, "R0", 0x1234)?;
            assert!(board.poke(Space::Eeprom as u8, 5, 0x42));
            Ok(())
        })
        .unwrap();
    assert_eq!(run.system.machine().nvram()[5], 0x42);
    // The instruction that follows stores the new value.
    run.inspect.obs.want = Want::Write(WORD);
    run.to(FIELD * 2);
    assert_eq!(run.word(), [0x34, 0x12]);

    let before = state(&mut run.system);
    for (name, value) in [("R9", 0), ("R0", 0x1_0000), ("PC", 0x8001)] {
        let result = run
            .system
            .arcade_edit(|board| board.set_register(0, name, value));
        assert_eq!(result, Err(EditError::Invalid));
    }
    let board = run.system.machine().debuggable().unwrap();
    for (index, space) in (0..).zip(board.spaces()) {
        assert!(board.peek(index, space.size - 1).is_some());
        assert_eq!(board.peek(index, space.size), None);
    }
    assert_eq!(state(&mut run.system), before);
}

#[test]
fn a_board_without_debugger_access_refuses() {
    let layout = REGISTRY
        .resolve(REGISTRY.game("test_board").unwrap().set)
        .unwrap();
    let regions = assemble_regions(&layout, &[][..]).unwrap();
    let board = crate::BoardId::TestBoard;
    let mut system = Arcade::power_on(board, &regions, 0, None, NonZeroU64::MIN).unwrap();
    assert!(system.machine().debuggable().is_none());
    assert_eq!(system.arcade_edit(|_| Ok(())), Err(EditError::Invalid));
    let (mut recovery, mut equality) = (system.slot(), system.slot());
    let workspace = StopWorkspace {
        recovery: &mut recovery,
        equality: &mut equality,
        receipts: None,
    };
    let mut inspect = Run::new(Want::Pc(0, 0)).inspect;
    let mut output = Capture::default();
    let outcome =
        system.run_arcade_stoppable(&mut inspect, Time::arcade(1), workspace, &mut output);
    assert!(matches!(outcome, RunOutcome::InvalidPolicy));
    assert_eq!(system.cut(), Time::arcade(0));
}
