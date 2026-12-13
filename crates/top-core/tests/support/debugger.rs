// SPDX-License-Identifier: MPL-2.0
use super::*;
use alloc::boxed::Box;
use core::num::{NonZeroU32, NonZeroU64};
use top_bus::{Apply, Event, ProbeEvent::Insn};

use crate::{Board, Play, TableKind};

// BTST #8,D0's final internal clocks leave the next PC pending here.
const FIRST: u64 = 1050;

fn machine() -> System<Md> {
    let mut rom = alloc::vec![0; 0x108];
    rom[..8].copy_from_slice(&[0, 0xff, 0xff, 0xf0, 0, 0, 1, 0]);
    rom[0x100..].copy_from_slice(&[0x08, 0, 0, 8, 0x70, 1, 0x60, 0xf8]);
    System::power_on(
        Board::EARLY_NTSC,
        rom.into_boxed_slice(),
        Box::new([]),
        NonZeroU64::MIN,
    )
    .unwrap()
}

fn run(md: &mut System<Md>, exec: &mut Inspect<Counts>, at: u64) -> RunOutcome<()> {
    md.run_stoppable(
        exec,
        Time::md(at),
        &mut md.slot(),
        &mut md.slot(),
        &mut (),
        &mut (),
    )
}

#[derive(Default)]
struct Counts {
    marks: usize,
    rewinds: usize,
    seen: Vec<(ProbeEvent, bool)>,
    breaks: bool,
    step: bool,
}

impl Rewind for Counts {
    type Mark = usize;

    fn mark(&mut self) -> usize {
        self.marks += 1;
        self.seen.len()
    }

    fn rewind(&mut self, to: &usize) {
        self.rewinds += 1;
        self.seen.truncate(*to);
    }
}

impl Observer for Counts {
    type Reason = Vec<RuleMatch<()>>;
    const ENABLED: bool = true;

    fn event(&mut self, _: u8, _: &Event) {}
    fn apply(&mut self, _: u16, _: &Apply) {}

    fn probe(&mut self, probe: &ProbeEvent, resumed: bool) -> Flow<Self::Reason> {
        self.seen.push((*probe, resumed));
        if self.step && matches!(probe, ProbeEvent::InsnEnd { master: 0, .. }) {
            Flow::Stop(alloc::vec![RuleMatch {
                rule_id: 1,
                reason: ()
            }])
        } else if self.breaks
            && matches!(
                probe,
                Insn {
                    master: 0,
                    pc: 0x104,
                    ..
                }
            )
        {
            Flow::Stop(
                [7, 3, 3]
                    .into_iter()
                    .map(|rule_id| RuleMatch {
                        rule_id,
                        reason: (),
                    })
                    .collect(),
            )
        } else {
            Flow::Continue
        }
    }
}

fn hash(md: &mut System<Md>) -> crate::StateHash {
    let (mut scratch, mut cache) = md.hash_tools();
    md.state_hash(&mut scratch, &mut cache).unwrap()
}

#[test]
fn miss_and_trace_keep_their_first_pass() {
    // At 30 the second H32 dot is due. There is no frontier at 1.
    for (edge, counts) in [(1, (1, 0)), (30, (2, 1))] {
        let mut md = machine();
        let mut exec = Inspect::trace(Counts::default(), TableKind::Fast);
        exec.stopping = true;
        assert_eq!(
            run(&mut md, &mut exec, edge),
            RunOutcome::Reached(Time::md(edge))
        );
        assert_eq!((exec.obs.marks, exec.obs.rewinds), counts, "at {edge}");
        let mut reference = machine();
        exec.stopping = false;
        exec.obs = Counts::default();
        let end = Time::md(edge);
        assert_eq!(
            reference.run_until(&mut exec, end, &mut reference.slot()),
            RunOutcome::Reached(end)
        );
        assert_eq!((exec.obs.marks, exec.obs.rewinds), (1, 0));
        assert_eq!(hash(&mut md), hash(&mut reference));
    }
}

#[test]
fn a_clean_retirement_hit_retains_the_original_prefix() {
    let mut md = machine();
    // The following MOVEQ retires on a shared edge with no equality pass.
    md.run_until(&mut Play, Time::md(FIRST), &mut md.slot());
    let mut exec = Inspect::trace(
        Counts {
            step: true,
            ..Counts::default()
        },
        TableKind::Fast,
    );
    exec.stopping = true;
    let result = run(&mut md, &mut exec, 3000);
    let RunOutcome::Stopped { cut, stops } = result else {
        panic!("{result:?}")
    };
    assert_eq!(stops.len(), 1);
    assert!(!stops[0].pending);
    assert_eq!(exec.obs.rewinds, 0);
    let mut reference = machine();
    reference.run_until(&mut Play, cut, &mut reference.slot());
    assert_eq!(md.main_registers().d[0], 1);
    assert_eq!(hash(&mut md), hash(&mut reference));
}

#[test]
fn replay_when_a_pre_phase_writes_its_announcement() {
    let mut reference = machine();
    assert_eq!(
        reference.run_until(&mut Play, Time::md(FIRST), &mut reference.slot()),
        RunOutcome::Reached(Time::md(FIRST))
    );
    let expect = hash(&mut reference);

    for (edge, rewinds) in [(FIRST, 1), (FIRST + 100, 2)] {
        let mut md = machine();
        let mut exec = Inspect::trace(
            Counts {
                breaks: true,
                ..Counts::default()
            },
            TableKind::Exact,
        );
        exec.steps = NonZeroU32::MIN;
        exec.stopping = true;
        let result = run(&mut md, &mut exec, edge);
        let RunOutcome::Stopped { cut, stops } = result else {
            panic!("{result:?}")
        };
        assert_eq!(cut, Time::md(FIRST));
        assert_eq!(exec.obs.rewinds, rewinds);
        assert_eq!(
            stops.iter().map(|stop| stop.rule_id).collect::<Vec<_>>(),
            [3, 7]
        );
        assert_eq!(hash(&mut md), expect);
        assert!(
            exec.obs
                .seen
                .iter()
                .all(|(probe, _)| !matches!(probe, Insn { at: FIRST, .. }))
        );
    }
}

#[test]
fn device_stop_keeps_other_eligible_sources_at_the_fault_cut() {
    for horizon in [FIRST, FIRST + 100] {
        let mut md = machine();
        let mut reference = machine();
        let mut exec = Inspect::trace(
            Counts {
                breaks: true,
                ..Counts::default()
            },
            TableKind::Fast,
        );
        exec.stopping = true;
        md.machine.sys.chips.fault_at = Some(FIRST);
        reference.run_until(&mut Play, Time::md(FIRST), &mut reference.slot());
        let result = run(&mut md, &mut exec, horizon);
        let RunOutcome::DeviceStopped { cut, errors, stops } = result else {
            panic!("{result:?}")
        };
        assert_eq!(cut, Time::md(FIRST));
        assert_eq!(
            errors,
            [(
                super::super::VDP_FAULT_SOURCE,
                top_vdp::RenderError::UnknownClock
            )]
        );
        assert_eq!(
            stops.iter().map(|stop| stop.rule_id).collect::<Vec<_>>(),
            [3, 7]
        );
        assert!(
            stops
                .iter()
                .all(|stop| stop.pending && stop.source == SourceId::Master(0))
        );
        assert_eq!(hash(&mut md), hash(&mut reference));
        assert!(
            exec.obs
                .seen
                .iter()
                .all(|(probe, _)| !matches!(probe, Insn { at: FIRST, .. }))
        );
    }
}

#[test]
fn invalid_inputs_leave_observer_and_cut_unmodified() {
    let mut md = machine();
    let mut exec = Inspect::trace(Counts::default(), TableKind::Fast);
    let initial = hash(&mut md);
    assert_eq!(run(&mut md, &mut exec, 1), RunOutcome::InvalidPolicy);
    exec.stopping = true;
    assert_eq!(
        md.run_until(&mut exec, Time::md(1), &mut md.slot()),
        RunOutcome::InvalidPolicy
    );
    assert_eq!(run(&mut md, &mut exec, 0), RunOutcome::Reached(Time::md(0)));
    assert_eq!(exec.obs.marks, 0);
    assert_eq!(hash(&mut md), initial);
}

#[test]
fn a_master_can_be_the_only_frontier_at_the_horizon() {
    // The first reset vector bus start is at 336. No transaction is
    // pending yet, the VDP dot frontier skips it and no host change is due.
    let mut md = machine();
    let mut exec = Inspect::trace(Counts::default(), TableKind::Fast);
    exec.stopping = true;
    assert_eq!(
        run(&mut md, &mut exec, 336),
        RunOutcome::Reached(Time::md(336))
    );
    assert_eq!((exec.obs.marks, exec.obs.rewinds), (2, 1));
}

#[test]
fn an_announced_start_counts_as_work_at_the_candidate_edge() {
    let mut exec = Inspect::trace(
        Counts {
            breaks: true,
            ..Counts::default()
        },
        TableKind::Fast,
    );
    exec.stopping = true;
    let mut run = Execution::new(&mut exec, 100, Md::table(TableKind::Fast));
    run.pass = Pass::Armed;
    run.with_matches();
    run.probe(&Insn {
        master: 0,
        pc: 0x104,
        at: 40,
    });
    assert_eq!(run.target, 40);
    assert_eq!(run.through, Some(40));
}

#[test]
fn deferred_events_do_not_pick_a_later_cut_over_an_earlier_probe() {
    let mut exec = Inspect::trace(
        Counts {
            breaks: true,
            ..Counts::default()
        },
        TableKind::Fast,
    );
    exec.stopping = true;
    let mut run = Execution::new(&mut exec, 100, Md::table(TableKind::Fast));
    run.pass = Pass::Armed;
    run.with_matches();
    for at in [90, 40, 35, 40] {
        run.probe(&Insn {
            master: 0,
            pc: 0x104,
            at,
        });
    }
    assert_eq!(run.target, 35);
    assert_eq!(run.stop_at, 35);
    assert!(run.through.is_some_and(|edge| edge >= 35));
    let mut tied = Vec::new();
    take_ties(&mut run.requests, 35, &mut tied);
    assert_eq!(tied.len(), 1);
    assert_eq!(tied[0].at, Time::md(35));
}

#[test]
fn an_equal_host_change_can_remove_a_reported_pending_start() {
    let mut md = machine();
    let mut reference = machine();
    let mut exec = Inspect::trace(
        Counts {
            breaks: true,
            ..Counts::default()
        },
        TableKind::Fast,
    );
    exec.stopping = true;
    let RunOutcome::Stopped { cut, stops } = run(&mut md, &mut exec, FIRST) else {
        panic!("initial start");
    };
    assert_eq!(cut, Time::md(FIRST));
    exec.resume.replace(&stops);
    assert_eq!(
        reference.run_until(&mut Play, cut, &mut reference.slot()),
        RunOutcome::Reached(cut)
    );
    for machine in [&mut md, &mut reference] {
        machine.machine.sys.island.board.capture_host_reset_at_write = true;
        machine.submit_reset(cut, true).unwrap();
        machine.submit_reset(Time::md(FIRST + 420), false).unwrap();
    }
    let result = run(&mut md, &mut exec, FIRST + 4000);
    let RunOutcome::Stopped { cut, stops } = result else {
        panic!("start after reset: {result:?}");
    };
    assert!(cut.edge > FIRST + 420);
    assert_eq!(stops.len(), 2);
    assert!(
        exec.obs
            .seen
            .iter()
            .all(|(probe, resumed)| !resumed && !matches!(probe, Insn { at: FIRST, .. }))
    );
    assert_eq!(
        reference.run_until(&mut Play, cut, &mut reference.slot()),
        RunOutcome::Reached(cut)
    );
    assert_eq!(hash(&mut md), hash(&mut reference));
}

#[test]
fn the_earlier_breakpoint_wins_over_the_device_fault() {
    let mut md = machine();
    md.machine.sys.chips.fault_at = Some(FIRST + 30);
    let mut exec = Inspect::trace(
        Counts {
            breaks: true,
            ..Counts::default()
        },
        TableKind::Fast,
    );
    exec.stopping = true;
    assert!(matches!(
        run(&mut md, &mut exec, FIRST + 1000),
        RunOutcome::Stopped { cut, stops } if cut.edge == FIRST && stops.len() == 2
    ));
}

#[test]
fn resuming_one_rule_does_not_waive_the_other_rule() {
    let mut md = machine();
    let mut exec = Inspect::trace(
        Counts {
            breaks: true,
            ..Counts::default()
        },
        TableKind::Fast,
    );
    exec.stopping = true;
    let RunOutcome::Stopped { stops, .. } = run(&mut md, &mut exec, FIRST) else {
        panic!("initial breakpoint");
    };
    assert_eq!(stops.len(), 2);
    exec.resume.replace(&stops[..1]);
    let RunOutcome::Stopped { cut, stops } = run(&mut md, &mut exec, FIRST + 100) else {
        panic!("the remaining rule should stop");
    };
    assert_eq!(cut, Time::md(FIRST));
    assert_eq!(stops.len(), 1);
    assert_eq!(stops[0].rule_id, 7);
}

// Frontend plan Q19 and Q35: a refused load changes nothing, so the resume
// keys of a stop survive it; an accepted load replaces the machine and
// drops them. A load is refused for damaged bytes or, later, by the
// composition's checks (`validate_image`) for scalars from two instants.
#[test]
fn a_refused_load_keeps_the_resume_keys_and_an_accepted_load_drops_them() {
    #[derive(Clone, Copy, Debug, PartialEq)]
    enum Image {
        Damaged,
        Mixed,
        Valid,
    }
    // A File of the same machine at an earlier instant.
    let earlier = {
        let mut md = machine();
        let at = Time::md(FIRST / 2);
        assert_eq!(
            md.run_until(&mut Play, at, &mut md.slot()),
            RunOutcome::Reached(at)
        );
        let mut tools = md.file_tools(0).unwrap();
        let mut image = alloc::vec![0; tools.size_bound()];
        let used = md.save_file(&mut image, &mut tools).unwrap();
        image.truncate(used);
        image
    };
    for file in [false, true] {
        for kind in [Image::Damaged, Image::Mixed, Image::Valid] {
            let mut md = machine();
            let mut exec = Inspect::trace(
                Counts {
                    breaks: true,
                    ..Counts::default()
                },
                TableKind::Fast,
            );
            exec.stopping = true;
            let RunOutcome::Stopped { cut, stops } = run(&mut md, &mut exec, FIRST) else {
                panic!("initial breakpoint");
            };
            assert_eq!(cut, Time::md(FIRST));
            exec.resume.replace(&stops);
            let loaded = if file {
                let mut tools = md.file_tools(0).unwrap();
                let mut image = alloc::vec![0; tools.size_bound()];
                let used = md.save_file(&mut image, &mut tools).unwrap();
                image.truncate(used);
                match kind {
                    Image::Damaged => *image.last_mut().unwrap() ^= 1,
                    Image::Mixed => transplant(&mut image, &earlier, *b"M68K"),
                    Image::Valid => {}
                }
                let loaded = md.load_file(&image, &mut tools);
                if kind == Image::Mixed {
                    assert_eq!(
                        loaded,
                        Err(top_state::file::Error::Scalar(
                            top_state::StateError::InvalidScalar
                        ))
                    );
                }
                loaded.is_ok()
            } else {
                let mut scratch = md.state_scratch();
                let mut image = alloc::vec![0; md.positional_len()];
                md.encode(&mut image, &mut scratch).unwrap();
                match kind {
                    Image::Damaged => image[0] ^= 0x80,
                    // The cut of another instant over these scalars.
                    Image::Mixed => {
                        let at = image[38..48]
                            .windows(8)
                            .position(|edge| edge == FIRST.to_be_bytes())
                            .unwrap()
                            + 38;
                        image[at..at + 8].copy_from_slice(&(FIRST / 2).to_be_bytes());
                    }
                    Image::Valid => {}
                }
                let loaded = md.decode(&image, &mut scratch);
                if kind == Image::Mixed {
                    assert_eq!(loaded, Err(top_state::StateError::InvalidScalar));
                }
                loaded.is_ok()
            };
            let accept = kind == Image::Valid;
            assert_eq!(loaded, accept, "file {file}, {kind:?}");
            let RunOutcome::Stopped { cut, .. } = run(&mut md, &mut exec, FIRST + 4000) else {
                panic!("the loop reaches the breakpoint again");
            };
            assert_eq!(cut == Time::md(FIRST), accept, "file {file}, {kind:?}");
        }
    }
}

#[test]
fn debug_write_memory_boundary_prefetch_refill_and_straddle() {
    use crate::md::{DebugMemorySpace, DebugMemoryWrite, DebugWriteMemoryError};
    // Park the 68000 at a genuine Boundary x Running cut (the session
    // run loop's own parks are mid-instruction).
    let park = |pc: u32| -> System<Md> {
        let mut md = machine();
        let mut regs = crate::md::initial_main();
        regs.au = pc.wrapping_add(4);
        regs.ird = 0x60fe;
        regs.irc = 0x0000;
        md.machine.sys.island.main =
            top_m68000::M68000::from_registers(crate::md::MAIN_CONFIG, regs, 0);
        md
    };
    // Refill: poking the opcode word at pc re-derives ir/ird/irc.
    let mut md = park(0xff_1000);
    assert_eq!(md.main_debug_pc(), 0xff_1000);
    let _ = md
        .machine
        .sys
        .island
        .board
        .work
        .write(0x1000, &[0x4e, 0x71, 0x60, 0xfe]);
    let changes = md
        .debug_write_memory(&[DebugMemoryWrite {
            space: DebugMemorySpace::WorkRam,
            address: 0x1000,
            bytes: alloc::vec![0x70],
        }])
        .unwrap();
    assert_eq!(changes.len(), 1);
    assert_eq!(md.main_registers().ird, 0x7071);
    assert_eq!(md.main_registers().irc, 0x60fe);
    assert_eq!(md.debug_epoch(), 1);
    // Straddle: at pc = $A03FFE (Z80 RAM held by the 68000), window
    // bytes 2..4 land on the YM port at $A04000 and are unreadable
    // storage, so an aliased poke of the mirrored sound-RAM byte
    // refuses the whole batch atomically.
    let mut md = park(0xa0_3ffe);
    md.machine.sys.island.board.state.busack.level = 1;
    md.machine.sys.island.board.state.busreq.level = 1;
    md.machine.sys.island.board.state.reset[1].level = 0;
    let _ = md.machine.sys.island.board.sound.set(0x1ffe, 0x60);
    let _ = md.machine.sys.island.board.sound.set(0x1fff, 0xfe);
    let result = md.debug_write_memory(&[DebugMemoryWrite {
        space: DebugMemorySpace::SoundRam,
        address: 0x1ffe,
        bytes: alloc::vec![0x61],
    }]);
    assert_eq!(result, Err(DebugWriteMemoryError::Unavailable));
    assert_eq!(md.machine.sys.island.board.sound.bytes()[0x1ffe], 0x60);
    assert_eq!(md.debug_epoch(), 0);
    // An unrelated poke outside pc..pc+4 succeeds in the same park,
    // even though the window itself is unreadable.
    let changes = md
        .debug_write_memory(&[DebugMemoryWrite {
            space: DebugMemorySpace::SoundRam,
            address: 0x1000,
            bytes: alloc::vec![0x42],
        }])
        .unwrap();
    assert_eq!(changes.len(), 1);
}

// Replace the chunk `tag` of the File image `into` with the same chunk of
// `from`. Each chunk carries its own checksum, so the result is well formed.
fn transplant(into: &mut [u8], from: &[u8], tag: [u8; 4]) {
    let find = |bytes: &[u8]| {
        let mut at = 22;
        loop {
            let len = u32::from_be_bytes(bytes[at + 19..at + 23].try_into().unwrap()) as usize;
            if bytes[at..at + 4] == tag {
                break at..at + 23 + len + 8;
            }
            at += 23 + len + 8;
        }
    };
    let (to, src) = (find(into), find(from));
    assert_eq!(to.len(), src.len());
    into[to].copy_from_slice(&from[src]);
}
