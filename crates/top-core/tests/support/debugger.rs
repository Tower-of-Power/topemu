// SPDX-License-Identifier: MPL-2.0
use super::*;
use crate::md::MdPass;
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
    svp: Option<u32>,
    svp_step: bool,
    bus_events: usize,
    input_events: usize,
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

    fn event(&mut self, _: u8, event: &Event) {
        match event {
            Event::Input { .. } => self.input_events += 1,
            _ => self.bus_events += 1,
        }
    }
    fn apply(&mut self, _: u16, _: &Apply) {}

    fn wants_svp_probes(&self) -> bool {
        self.svp.is_some() || self.svp_step
    }

    fn probe(&mut self, probe: &ProbeEvent, resumed: bool) -> Flow<Self::Reason> {
        self.seen.push((*probe, resumed));
        if matches!(*probe, Insn { master: crate::SSP1601_MASTER, pc, .. } if Some(pc) == self.svp)
        {
            return Flow::Stop(
                [9, 2, 9]
                    .into_iter()
                    .map(|rule_id| RuleMatch {
                        rule_id,
                        reason: (),
                    })
                    .collect(),
            );
        }
        if self.svp_step
            && matches!(
                probe,
                ProbeEvent::InsnEnd {
                    master: crate::SSP1601_MASTER,
                    ..
                }
            )
        {
            return Flow::Stop(alloc::vec![RuleMatch {
                rule_id: 8,
                reason: ()
            }]);
        }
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

/// A `Counts` probe matcher that consumes no bus streams, like the
/// shipping MD debugger observers: the scheduler must skip bus-record
/// construction and may batch quiet VDP dots.
struct QuietCounts {
    inner: Counts,
}

impl Rewind for QuietCounts {
    type Mark = usize;

    fn mark(&mut self) -> usize {
        self.inner.mark()
    }

    fn rewind(&mut self, to: &usize) {
        self.inner.rewind(to);
    }
}

impl Observer for QuietCounts {
    type Reason = Vec<RuleMatch<()>>;
    const ENABLED: bool = true;
    const BUS_STREAMS: bool = false;

    fn event(&mut self, _: u8, event: &Event) {
        match event {
            Event::Input { .. } => self.inner.input_events += 1,
            _ => self.inner.bus_events += 1,
        }
    }
    fn apply(&mut self, _: u16, _: &Apply) {}

    fn probe(&mut self, probe: &ProbeEvent, resumed: bool) -> Flow<Self::Reason> {
        self.inner.probe(probe, resumed)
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
        md.machine.sys.chips.console.fault_at = Some(FIRST);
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
fn deferred_quiet_dots_keep_the_device_stop_at_the_horizon() {
    // Parity for a `!BUS_STREAMS` shipping observer: quiet VDP dots may
    // batch, but a `RenderError` fault keeps the exact stop cut, the
    // eligible tie stops and the canonical hash of the streaming
    // observer, including when the fault lands exactly on the horizon.
    for horizon in [FIRST, FIRST + 100] {
        let mut reference = machine();
        reference.run_until(&mut Play, Time::md(FIRST), &mut reference.slot());
        let expect = hash(&mut reference);

        let mut streaming_md = machine();
        streaming_md.machine.sys.chips.console.fault_at = Some(FIRST);
        let mut streaming = Inspect::trace(
            Counts {
                breaks: true,
                ..Counts::default()
            },
            TableKind::Fast,
        );
        streaming.stopping = true;
        let streaming_result = run(&mut streaming_md, &mut streaming, horizon);

        let mut quiet_md = machine();
        quiet_md.machine.sys.chips.console.fault_at = Some(FIRST);
        let mut quiet = Inspect::trace(
            QuietCounts {
                inner: Counts {
                    breaks: true,
                    ..Counts::default()
                },
            },
            TableKind::Fast,
        );
        quiet.stopping = true;
        let quiet_result = quiet_md.run_stoppable(
            &mut quiet,
            Time::md(horizon),
            &mut quiet_md.slot(),
            &mut quiet_md.slot(),
            &mut (),
            &mut (),
        );

        for (result, md) in [
            (&streaming_result, &mut streaming_md),
            (&quiet_result, &mut quiet_md),
        ] {
            let RunOutcome::DeviceStopped { cut, errors, stops } = result else {
                panic!("{result:?}")
            };
            assert_eq!(*cut, Time::md(FIRST), "horizon {horizon}");
            assert_eq!(
                *errors,
                [(
                    super::super::VDP_FAULT_SOURCE,
                    top_vdp::RenderError::UnknownClock
                )]
            );
            assert_eq!(
                stops.iter().map(|stop| stop.rule_id).collect::<Vec<_>>(),
                [3, 7]
            );
            assert_eq!(hash(md), expect, "horizon {horizon}");
        }
        // The streaming observer really consumed bus records; the quiet
        // one received none (input acceptances are a separate stream).
        assert!(streaming.obs.bus_events > 0, "horizon {horizon}");
        assert_eq!(quiet.obs.inner.bus_events, 0, "horizon {horizon}");
        assert!(
            quiet
                .obs
                .inner
                .seen
                .iter()
                .all(|(probe, _)| !matches!(probe, Insn { at: FIRST, .. }))
        );
    }
}

fn fault_machine() -> System<Md> {
    let mut rom = alloc::vec![0; 0x11a];
    rom[..8].copy_from_slice(&[0, 0xff, 0xff, 0xf0, 0, 0, 1, 0]);
    let words: [u16; 13] = [
        0x33fc, 0x8144, 0x00c0, 0x0004, // MOVE.W #$8144,($00C00004).L
        0x7023, 0x51c8, 0xfffe, // MOVEQ #35,D0; DBRA D0,-2 (wait into HBlank)
        0x33fc, 0x9004, 0x00c0, 0x0004, // MOVE.W #$9004,($00C00004).L
        0x4e72, 0x2700, // STOP #$2700
    ];
    for (i, word) in words.iter().enumerate() {
        rom[0x100 + i * 2..0x102 + i * 2].copy_from_slice(&word.to_be_bytes());
    }
    System::load_image(
        Board::EARLY_NTSC,
        &rom,
        crate::cartridge::Format::Raw,
        Box::new([]),
        &[],
        crate::MdOptions::default(),
        NonZeroU64::MIN,
    )
    .unwrap()
}

#[test]
fn deferred_quiet_dot_render_error_stops_at_horizon_with_batched_prefix() {
    // Mode 5 + invalid R16 ($04 => `plane_size = None`) + `STOP #$2700`:
    // early quiet dots (`h = 1..=9`) batch while active `Access::NameA`
    // raises `UnsupportedPlaneSize` with zero CPU source at `fault_cut`.
    let mut discover_md = fault_machine();
    let mut discover = Inspect::trace(Counts::default(), TableKind::Fast);
    discover.stopping = true;
    let RunOutcome::DeviceStopped {
        cut: fault_cut,
        errors,
        ..
    } = run(&mut discover_md, &mut discover, 500_000)
    else {
        panic!("expected UnsupportedPlaneSize stop");
    };
    assert_eq!(
        errors,
        [(
            super::super::VDP_FAULT_SOURCE,
            top_vdp::RenderError::UnsupportedPlaneSize,
        )]
    );
    assert!(
        fault_cut.edge > 1_200,
        "unexpected early fault {fault_cut:?}"
    );

    for horizon in [fault_cut.edge, fault_cut.edge + 100] {
        let mut streaming_md = fault_machine();
        let mut streaming = Inspect::trace(Counts::default(), TableKind::Fast);
        streaming.stopping = true;
        let streaming_result = run(&mut streaming_md, &mut streaming, horizon);

        let mut quiet_md = fault_machine();
        let mut quiet = Inspect::trace(
            QuietCounts {
                inner: Counts::default(),
            },
            TableKind::Fast,
        );
        quiet.stopping = true;
        let quiet_result = quiet_md.run_stoppable(
            &mut quiet,
            Time::md(horizon),
            &mut quiet_md.slot(),
            &mut quiet_md.slot(),
            &mut (),
            &mut (),
        );

        let expect_hash = hash(&mut streaming_md);
        for (result, md) in [
            (&streaming_result, &mut streaming_md),
            (&quiet_result, &mut quiet_md),
        ] {
            let RunOutcome::DeviceStopped { cut, errors, stops } = result else {
                panic!("horizon {horizon}: unexpected {result:?}");
            };
            assert_eq!(*cut, fault_cut, "horizon {horizon}");
            assert_eq!(
                *errors,
                [(
                    super::super::VDP_FAULT_SOURCE,
                    top_vdp::RenderError::UnsupportedPlaneSize,
                )],
                "horizon {horizon}"
            );
            assert!(stops.is_empty(), "horizon {horizon}");
            assert_eq!(hash(md), expect_hash, "horizon {horizon}");
        }
        assert!(streaming.obs.bus_events > 0, "horizon {horizon}");
        assert_eq!(quiet.obs.inner.bus_events, 0, "horizon {horizon}");
        assert!(
            quiet.obs.inner.seen.iter().all(|(probe, _)| {
                !matches!(
                    probe,
                    Insn { at, .. } | ProbeEvent::InsnEnd { at, .. } if *at >= fault_cut.edge - 100
                )
            }),
            "horizon {horizon}: expected zero CPU events near {fault_cut:?}"
        );
    }
}

#[test]
fn svp_board_stays_non_deferred_under_a_quiet_observer() {
    // Deferred quiet-dot batching is disabled on SVP boards (the deferred
    // deadline skips `svp.next_edge()`); a `!BUS_STREAMS` armed run must
    // still land on the Play hash.
    fn svp_machine() -> System<Md> {
        let mut rom = alloc::vec![0; 0x100];
        rom[..8].copy_from_slice(&[0, 0xff, 0xff, 0xf0, 0, 0, 1, 0]);
        rom.extend([0x60, 0xfe]);
        rom.resize(0x800, 0);
        rom[0x1c8..0x1ca].copy_from_slice(b"SV");
        let mut bytes = [0_u8; 2048];
        bytes[0x7f8..0x7fa].copy_from_slice(&0xfc00_u16.to_be_bytes());
        bytes[2..6].copy_from_slice(&[0x4c, 0, 0xfc, 0]);
        System::load_image(
            Board::EARLY_NTSC,
            &rom,
            crate::cartridge::Format::Raw,
            Box::new([]),
            &bytes,
            crate::MdOptions::default(),
            NonZeroU64::MIN,
        )
        .unwrap()
    }

    let target = Time::md(10_001);
    let mut reference = svp_machine();
    assert!(reference.machine.sys.island.board.svp);
    assert_eq!(
        reference.run_until(&mut Play, target, &mut reference.slot()),
        RunOutcome::Reached(target)
    );
    let expect = hash(&mut reference);

    let mut quiet_md = svp_machine();
    let mut quiet = Inspect::trace(
        QuietCounts {
            inner: Counts::default(),
        },
        TableKind::Fast,
    );
    quiet.stopping = true;
    assert_eq!(
        quiet_md.run_stoppable(
            &mut quiet,
            target,
            &mut quiet_md.slot(),
            &mut quiet_md.slot(),
            &mut (),
            &mut (),
        ),
        RunOutcome::Reached(target)
    );
    assert_eq!(hash(&mut quiet_md), expect);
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
    md.machine.sys.chips.console.fault_at = Some(FIRST + 30);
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

#[test]
#[allow(clippy::too_many_lines)] // One §4.1 table walk.
fn debug_poke_registers_m68k_admission_and_pc_refill() {
    use crate::md::{DebugRegisterId, DebugRegisterPoke, DebugRegisterPokeError};
    use top_m68000::DebugRegister as M;
    // Park at a genuine Boundary x Running cut (see the memory refill
    // test above for why the session parks cannot serve here).
    let park = |pc: u32| -> System<Md> {
        let mut md = machine();
        let mut regs = crate::md::initial_main();
        regs.au = pc.wrapping_add(4);
        regs.ird = 0x60fe;
        regs.irc = 0x0000;
        regs.usp = 0x1111;
        regs.ssp = 0x2222;
        md.machine.sys.island.main =
            top_m68000::M68000::from_registers(crate::md::MAIN_CONFIG, regs, 0);
        md
    };
    let poke = |id, value| DebugRegisterPoke {
        id: DebugRegisterId::M68k(id),
        value,
    };
    let mut md = park(0xff_2000);
    let _ = md
        .machine
        .sys
        .island
        .board
        .work
        .write(0x1000, &[0x70, 0x01, 0x60, 0xfe]);
    // Plain data/address pokes: one epoch bump for the batch.
    let changes = md
        .debug_poke_registers(&[poke(M::D(0), 0xdead_beef), poke(M::A(0), 0x1234)])
        .unwrap();
    assert_eq!(changes.len(), 2);
    assert_eq!(md.main_registers().d[0], 0xdead_beef);
    assert_eq!(md.main_registers().a[0], 0x1234);
    assert_eq!(md.debug_epoch(), 1);
    // Identical poke is a no-op: no changes, no epoch movement.
    let changes = md
        .debug_poke_registers(&[poke(M::D(0), 0xdead_beef)])
        .unwrap();
    assert!(changes.is_empty());
    assert_eq!(md.debug_epoch(), 1);
    // SR masking: bits outside 0xa71f are discarded, not refused.
    let changes = md.debug_poke_registers(&[poke(M::Sr, 0xffff)]).unwrap();
    assert_eq!(changes.len(), 1);
    assert_eq!(md.main_registers().sr, 0xa71f);
    assert_eq!(md.debug_epoch(), 2);
    // Combined SR+A7+USP+SSP in pinned order: SR flips to user mode
    // first, USP names the post-flip active slot, A7 (last) wins it,
    // SSP names the inactive slot directly.
    let changes = md
        .debug_poke_registers(&[
            poke(M::A7, 0xaaaa),
            poke(M::Usp, 0xbbbb),
            poke(M::Sr, 0x0700),
            poke(M::Ssp, 0xcccc),
        ])
        .unwrap();
    let regs = md.main_registers();
    assert_eq!(regs.sr & 0x2000, 0);
    assert_eq!(regs.usp, 0xaaaa, "A7 last wins the active (user) slot");
    assert_eq!(regs.ssp, 0xcccc);
    assert!(changes.iter().any(|c| c.id == DebugRegisterId::M68k(M::Sr)));
    // PC poke at Boundary x Running: refill words and au move coherently.
    let epoch = md.debug_epoch();
    let changes = md.debug_poke_registers(&[poke(M::Pc, 0xff_1000)]).unwrap();
    assert_eq!(changes.len(), 1);
    assert_eq!(md.debug_epoch(), epoch + 1);
    assert_eq!(md.main_debug_pc(), 0xff_1000);
    let regs = md.main_registers();
    assert_eq!(regs.ird, 0x7001);
    assert_eq!(regs.irc, 0x60fe);
    assert_eq!(regs.au, 0xff_1004);
    // Odd / out-of-range PC and device-port PC refuse atomically.
    for (value, expected) in [
        (0xff_1001u64, DebugRegisterPokeError::InvalidTarget),
        (0xc0_0000u64, DebugRegisterPokeError::Unavailable),
    ] {
        assert_eq!(
            md.debug_poke_registers(&[poke(M::Pc, value)]),
            Err(expected),
            "pc {value:#x}"
        );
        assert_eq!(md.main_debug_pc(), 0xff_1000, "refusal leaves PC alone");
        assert_eq!(md.debug_epoch(), epoch + 1);
    }
    // One million exceeds 24 bits.
    assert_eq!(
        md.debug_poke_registers(&[poke(M::Pc, 0x100_0000)]),
        Err(DebugRegisterPokeError::InvalidTarget)
    );
    // Direct prefetch-register pokes are refused outright.
    for reg in [M::Ird, M::Irc, M::Au] {
        assert_eq!(
            md.debug_poke_registers(&[poke(reg, 0)]),
            Err(DebugRegisterPokeError::Refused),
            "{reg:?}"
        );
    }
    // PC = $FFFFFE wraps the 24-bit prefetch window: bytes 2..4 come
    // from $000000/$000001 (the cartridge header, readable storage).
    let _ = md
        .machine
        .sys
        .island
        .board
        .work
        .write(0xfffe, &[0x12, 0x34]);
    md.debug_poke_registers(&[poke(M::Pc, 0x00ff_fffe)])
        .unwrap();
    assert_eq!(md.main_debug_pc(), 0x00ff_fffe);
    let regs = md.main_registers();
    assert_eq!(regs.ird, 0x1234);
    assert_eq!(regs.irc, 0x00ff, "wrapped window bytes from $000000");
    assert_eq!(regs.au, 0x0100_0002);
    // Mixed batch with one bad component applies nothing at all.
    let before = md.main_registers();
    let epoch = md.debug_epoch();
    assert_eq!(
        md.debug_poke_registers(&[poke(M::D(1), 0x99), poke(M::Pc, 0xff_1001)]),
        Err(DebugRegisterPokeError::InvalidTarget)
    );
    assert_eq!(md.main_registers().d, before.d);
    assert_eq!(md.debug_epoch(), epoch);
}

#[test]
fn debug_poke_registers_z80_admission() {
    use crate::md::{DebugRegisterId, DebugRegisterPoke, DebugRegisterPokeError};
    use top_z80::DebugRegister as Z;
    let poke = |id, value| DebugRegisterPoke {
        id: DebugRegisterId::Z80(id),
        value,
    };
    // A fresh machine's Z80 is held in Reset: every poke refuses.
    let mut md = machine();
    assert_eq!(
        md.debug_poke_registers(&[poke(Z::Bc, 0x1234)]),
        Err(DebugRegisterPokeError::Unavailable)
    );
    assert_eq!(md.debug_epoch(), 0);
    // Park the sound CPU at a plain boundary.
    md.machine.sys.island.sound =
        top_z80::Z80::new(crate::md::SOUND_CONFIG, top_z80::Registers::power_on(), 0);
    let changes = md
        .debug_poke_registers(&[
            poke(Z::Bc, 0x1234),
            poke(Z::Pc, 0x8000),
            poke(Z::Iff1, 1),
            poke(Z::R, 0x80),
            poke(Z::Im, 2),
            poke(Z::AfAlt, 0xbeef),
        ])
        .unwrap();
    assert_eq!(changes.len(), 6);
    assert_eq!(md.debug_epoch(), 1);
    let regs = md.sound_registers();
    assert_eq!(regs.bc, 0x1234);
    assert_eq!(regs.pc, 0x8000);
    assert!(regs.iff1 && !regs.ei, "IFF1 poke never sets the ei latch");
    assert_eq!(regs.r, 0x80, "R writes all 8 bits");
    assert_eq!(regs.im, 2);
    assert_eq!(regs.af_alt, 0xbeef);
    // IM = 3 refuses the whole batch atomically.
    assert_eq!(
        md.debug_poke_registers(&[poke(Z::Bc, 0x9999), poke(Z::Im, 3)]),
        Err(DebugRegisterPokeError::InvalidTarget)
    );
    assert_eq!(md.sound_registers().bc, 0x1234);
    assert_eq!(md.debug_epoch(), 1);
    // Internal latches refuse.
    for reg in [Z::Wz, Z::Q, Z::Ei, Z::P] {
        assert_eq!(
            md.debug_poke_registers(&[poke(reg, 1)]),
            Err(DebugRegisterPokeError::Refused),
            "{reg:?}"
        );
    }
    // Identical poke is a no-op.
    let changes = md.debug_poke_registers(&[poke(Z::Bc, 0x1234)]).unwrap();
    assert!(changes.is_empty());
    assert_eq!(md.debug_epoch(), 1);
}

#[test]
fn debug_poke_registers_matches_handbuilt_equivalent() {
    use crate::md::{DebugRegisterId, DebugRegisterPoke};
    use top_m68000::DebugRegister as M;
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
    let mut poked = park(0xff_2000);
    let _ = poked
        .machine
        .sys
        .island
        .board
        .work
        .write(0x1000, &[0x70, 0x01, 0x60, 0xfe]);
    let _ = poked
        .debug_poke_registers(&[
            DebugRegisterPoke {
                id: DebugRegisterId::M68k(M::D(0)),
                value: 7,
            },
            DebugRegisterPoke {
                id: DebugRegisterId::M68k(M::Pc),
                value: 0xff_1000,
            },
        ])
        .unwrap();
    // Hand-built equivalent: same storage, registers installed directly.
    let mut hand = park(0xff_1000);
    let _ = hand
        .machine
        .sys
        .island
        .board
        .work
        .write(0x1000, &[0x70, 0x01, 0x60, 0xfe]);
    hand.machine.sys.island.main =
        top_m68000::M68000::from_registers(crate::md::MAIN_CONFIG, poked.main_registers(), 0);
    let hash = |md: &mut System<Md>| {
        let (mut scratch, mut cache) = md.hash_tools();
        md.state_hash(&mut scratch, &mut cache).unwrap()
    };
    // debug_epoch is session metadata, not machine state: the hashes
    // compare machine state, which must be identical by construction.
    assert_eq!(hash(&mut poked), hash(&mut hand));
    // Resume both to the same edge: canonical state stays identical.
    let mut exec_a = Inspect::trace(Counts::default(), TableKind::Fast);
    let mut exec_b = Inspect::trace(Counts::default(), TableKind::Fast);
    let _ = run(&mut poked, &mut exec_a, 200_000);
    let _ = run(&mut hand, &mut exec_b, 200_000);
    assert_eq!(poked.main_registers(), hand.main_registers());
    assert_eq!(poked.work_ram(), hand.work_ram());
    assert_eq!(hash(&mut poked), hash(&mut hand));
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

// Same host program as machine(). RESET at 7, then one IROM NOP per
// seven ticks from 14 until the two-word LDI at the 68000's FIRST.
fn svp_tie_machine() -> System<Md> {
    let mut rom = alloc::vec![0; 0x800];
    rom[..8].copy_from_slice(&[0, 0xff, 0xff, 0xf0, 0, 0, 1, 0]);
    rom[0x100..0x108].copy_from_slice(&[0x08, 0, 0, 8, 0x70, 1, 0x60, 0xf8]);
    rom[0x1c8..0x1ca].copy_from_slice(b"SV");
    let mut irom = [0; 2048];
    irom[0x7f8..0x7fa].copy_from_slice(&0xfc00_u16.to_be_bytes());
    irom[0x128..0x130].copy_from_slice(&[0x08, 0x10, 0xbe, 0xef, 0x4c, 0x00, 0xfc, 0x94]);
    System::load_image(
        Board::EARLY_NTSC,
        &rom,
        crate::cartridge::Format::Raw,
        Box::new([]),
        &irom,
        crate::MdOptions::default(),
        NonZeroU64::MIN,
    )
    .unwrap()
}

// Normalize span and batch boundaries across independently retained prefixes.
#[derive(Default, Debug, Eq, PartialEq)]
struct Pixels(Vec<(crate::av::Span, crate::av::PixelCode)>);

impl crate::av::FrameSink for Pixels {
    fn span(&mut self, mut span: crate::av::Span, codes: &[crate::av::PixelCode]) {
        for &code in codes {
            self.0.push((span, code));
            span.start += span.period;
        }
    }
}

#[derive(Default, Debug, Eq, PartialEq)]
struct Samples(Vec<(u64, [i16; 2])>);

impl crate::av::AudioSink for Samples {
    fn push(&mut self, batch: crate::av::PcmBatch<'_>) {
        assert_eq!(batch.rate, 48_000);
        self.0
            .extend((batch.first..).zip(batch.frames.iter().copied()));
    }
}

#[derive(Default, Debug, Eq, PartialEq)]
struct SvpOutput(Pixels, Samples);

impl SvpOutput {
    fn run(&mut self, md: &mut System<Md>, exec: &mut Inspect<Counts>, at: u64) -> RunOutcome<()> {
        md.run_stoppable(
            exec,
            Time::md(at),
            &mut md.slot(),
            &mut md.slot(),
            &mut self.0,
            &mut self.1,
        )
    }

    fn play(&mut self, md: &mut System<Md>, cut: Time) {
        assert_eq!(
            md.run_with_sinks(&mut Play, cut, &mut md.slot(), &mut self.0, &mut self.1),
            RunOutcome::Reached(cut)
        );
    }

    fn assert_same_as_play(&self, md: &mut System<Md>) {
        fn image(md: &System<Md>) -> Vec<u8> {
            let mut bytes = alloc::vec![0; md.positional_len()];
            md.encode(&mut bytes, &mut md.state_scratch()).unwrap();
            bytes
        }
        let mut plain = svp_tie_machine();
        let cut = md.cut();
        let mut output = Self::default();
        output.play(&mut plain, cut);
        assert_eq!(self, &output, "output prefix at {cut:?}");
        assert_eq!(hash(md), hash(&mut plain), "at {cut:?}");
        assert!(image(md) == image(&plain), "MD and SVP bytes at {cut:?}");
    }
}

#[test]
fn svp_mid_batch_replay_and_resume_match_play_at_every_cut() {
    use crate::md::chips::SVP_BATCH;
    let mut plain = svp_tie_machine();
    SVP_BATCH.set(None);
    let end = Time::md(10_001);
    assert_eq!(
        plain.run_until(&mut Play, end, &mut plain.slot()),
        RunOutcome::Reached(end)
    );
    let (first, before) = SVP_BATCH
        .get()
        .expect("Play batched three or more DSP clocks");
    let at = first + 7;
    assert!((14..FIRST).contains(&at) && at + 7 < before);
    let pc = 0xfc00 + u32::try_from((at - 14) / 7).unwrap();
    let mut md = svp_tie_machine();
    let mut exec = Inspect::trace(
        Counts {
            svp: Some(pc),
            ..Counts::default()
        },
        TableKind::Fast,
    );
    exec.stopping = true;
    let mut output = SvpOutput::default();
    let RunOutcome::Stopped { cut, stops } = output.run(&mut md, &mut exec, end.edge) else {
        panic!()
    };
    assert_eq!(cut, Time::md(at));
    assert_eq!(exec.obs.rewinds, 2, "replay and disposable equality");
    assert_eq!(stops.iter().map(|s| s.rule_id).collect::<Vec<_>>(), [2, 9]);
    assert!(
        stops
            .iter()
            .all(|s| s.pending && s.at == cut && s.occurrence == 0)
    );
    assert!(
        !exec
            .obs
            .seen
            .iter()
            .any(|(e, _)| matches!(e, Insn { at: t, .. } if *t == at))
    );
    output.assert_same_as_play(&mut md);
    exec.resume.replace(&stops);
    exec.obs.svp_step = true;
    for tick in (at..before + 7).step_by(7) {
        let RunOutcome::Stopped { cut, stops } = output.run(&mut md, &mut exec, end.edge) else {
            panic!()
        };
        assert_eq!(stops.len(), 1);
        assert_eq!(stops[0].rule_id, 8);
        assert!(!stops[0].pending);
        assert_eq!(cut.edge, tick + 1);
        assert_eq!(stops[0].at.edge, tick);
        output.assert_same_as_play(&mut md);
    }
    assert_eq!(
        exec.obs
            .seen
            .iter()
            .filter(|(e, _)| {
                matches!(e, Insn { master: crate::SSP1601_MASTER, at: t, .. } if *t == at)
            })
            .count(),
        1
    );
    exec.obs.svp_step = false;
    exec.obs.svp = None;
    assert!(md.cut().edge > before);
    output.play(&mut md, end);
    assert!(!output.0.0.is_empty() && !output.1.0.is_empty());
    output.assert_same_as_play(&mut md);
}

#[test]
fn svp_least_cut_ties_with_68000_and_steps_over_extension() {
    for horizon in [FIRST, FIRST + 100] {
        let mut md = svp_tie_machine();
        let mut exec = Inspect::trace(
            Counts {
                breaks: true,
                svp: Some(0xfc94),
                ..Counts::default()
            },
            TableKind::Fast,
        );
        exec.stopping = true;
        let mut output = SvpOutput::default();
        let RunOutcome::Stopped { cut, stops } = output.run(&mut md, &mut exec, horizon) else {
            panic!()
        };
        assert_eq!(cut, Time::md(FIRST));
        assert_eq!(
            stops.iter().map(|s| s.rule_id).collect::<Vec<_>>(),
            [3, 7, 2, 9]
        );
        assert!(stops.iter().all(|s| s.pending && s.at == cut));
        assert_eq!(md.debug_svp().unwrap().registers.x, 0);
        output.assert_same_as_play(&mut md);
        exec.resume.replace(&stops);
        exec.obs.svp_step = true;
        assert_eq!(
            output.run(&mut md, &mut exec, FIRST + 4),
            RunOutcome::Reached(Time::md(FIRST + 4))
        );
        let dsp = md.debug_svp().unwrap();
        assert_eq!(dsp.pipeline, "extension");
        assert_eq!(
            (dsp.instruction_pc, dsp.registers.pc),
            (Some(0xfc94), 0xfc95)
        );
        output.assert_same_as_play(&mut md);
        let RunOutcome::Stopped { cut, stops } = output.run(&mut md, &mut exec, FIRST + 100) else {
            panic!()
        };
        assert_eq!(cut, Time::md(FIRST + 8));
        assert_eq!(stops[0].at, Time::md(FIRST + 7));
        assert_eq!(md.debug_svp().unwrap().registers.x, 0xbeef);
        output.assert_same_as_play(&mut md);
        exec.obs.svp_step = false;
        let RunOutcome::Stopped { cut, stops } = output.run(&mut md, &mut exec, FIRST + 100) else {
            panic!()
        };
        assert_eq!(cut, Time::md(FIRST + 28));
        assert_eq!(stops.iter().map(|s| s.rule_id).collect::<Vec<_>>(), [2, 9]);
        output.assert_same_as_play(&mut md);
    }
}
