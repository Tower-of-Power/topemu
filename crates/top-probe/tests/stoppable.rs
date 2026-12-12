// SPDX-License-Identifier: MPL-2.0
use top_bus::av::{AudioSink, FrameSink, PcmBatch, PixelCode, Span};
use top_bus::{Apply, Event, Flow, InputKind, Observer, ProbeEvent, Reservation, SourceId};
use top_core::{
    Board, Inspect, MasterSlot, Md, MdDebug, MdDebugReason, MdMemoryRegion, PAGE, Play, Rewind,
    RuleMatch, RunOutcome, Slot, StateHash, StopRequest, StopSite, System, TableKind, Time,
};

mod support;
use support::{emit, header, machine, sound_boot, write};

#[derive(Default, Debug, Eq, PartialEq)]
struct Video(Vec<(Span, Vec<PixelCode>)>);

impl FrameSink for Video {
    fn span(&mut self, span: Span, codes: &[PixelCode]) {
        self.0.push((span, codes.to_vec()));
    }
}

impl Video {
    fn dots(&self) -> impl Iterator<Item = (u16, u64, PixelCode)> + '_ {
        self.0.iter().flat_map(|(span, codes)| {
            codes.iter().enumerate().map(|(i, &code)| {
                (
                    span.raster,
                    span.start + i as u64 * u64::from(span.period),
                    code,
                )
            })
        })
    }
}

#[derive(Default, Debug, Eq, PartialEq)]
struct Audio(Vec<(u64, [i16; 2])>);

impl AudioSink for Audio {
    fn push(&mut self, batch: PcmBatch<'_>) {
        self.0.extend(
            batch
                .frames
                .iter()
                .enumerate()
                .map(|(i, &pcm)| (batch.first + i as u64, pcm)),
        );
    }
}

#[derive(Default)]
struct Recorder {
    rules: Vec<(ProbeEvent, u64)>,
    probes: Vec<(ProbeEvent, bool)>,
    events: Vec<(u8, Event)>,
    applications: Vec<(u16, Apply)>,
    reservations: Vec<(u16, Reservation)>,
}

impl Observer for Recorder {
    type Reason = Vec<RuleMatch<()>>;
    const ENABLED: bool = true;

    fn event(&mut self, master: u8, event: &Event) {
        self.events.push((master, *event));
    }
    fn apply(&mut self, resource: u16, event: &Apply) {
        self.applications.push((resource, *event));
    }
    fn reserve(&mut self, resource: u16, event: &Reservation) {
        self.reservations.push((resource, *event));
    }
    fn probe(&mut self, event: &ProbeEvent, resumed: bool) -> Flow<Self::Reason> {
        self.probes.push((*event, resumed));
        let matches: Vec<_> = self
            .rules
            .iter()
            .filter(|(site, _)| site == event)
            .map(|&(_, rule_id)| RuleMatch {
                rule_id,
                reason: (),
            })
            .collect();
        if matches.is_empty() {
            Flow::Continue
        } else {
            Flow::Stop(matches)
        }
    }
}

impl Rewind for Recorder {
    type Mark = [usize; 4];

    fn mark(&mut self) -> Self::Mark {
        [
            self.probes.len(),
            self.events.len(),
            self.applications.len(),
            self.reservations.len(),
        ]
    }

    fn rewind(&mut self, &[probes, events, applications, reservations]: &Self::Mark) {
        self.probes.truncate(probes);
        self.events.truncate(events);
        self.applications.truncate(applications);
        self.reservations.truncate(reservations);
    }
}

struct Workspace {
    recovery: Slot<top_core::MdMachine>,
    equality: Slot<top_core::MdMachine>,
    video: Video,
    audio: Audio,
}

impl Workspace {
    fn new(md: &System<Md>) -> Self {
        Self {
            recovery: md.slot(),
            equality: md.slot(),
            video: Video::default(),
            audio: Audio::default(),
        }
    }

    fn run<O, R>(
        &mut self,
        md: &mut System<Md>,
        exec: &mut Inspect<O>,
        target: u64,
    ) -> RunOutcome<R>
    where
        O: Observer<Reason = Vec<RuleMatch<R>>> + Rewind,
    {
        md.run_stoppable(
            exec,
            Time::md(target),
            &mut self.recovery,
            &mut self.equality,
            &mut self.video,
            &mut self.audio,
        )
    }

    fn play(&mut self, md: &mut System<Md>, target: u64) {
        assert_eq!(
            md.run_with_sinks(
                &mut Play,
                Time::md(target),
                &mut self.recovery,
                &mut self.video,
                &mut self.audio
            ),
            RunOutcome::Reached(Time::md(target))
        );
    }
}

fn hash(md: &mut System<Md>) -> StateHash {
    let (mut scratch, mut cache) = md.hash_tools();
    md.state_hash(&mut scratch, &mut cache).unwrap()
}

fn stopped<R: core::fmt::Debug>(outcome: RunOutcome<R>) -> (u64, Vec<StopRequest<R>>) {
    let RunOutcome::Stopped { cut, stops } = outcome else {
        panic!("{outcome:?}")
    };
    (cut.edge, stops)
}

fn dual_loop() -> Vec<u8> {
    let mut rom = header();
    sound_boot(&mut rom, &[0x3c, 0x18, 0xfd]); // INC A / JR back
    emit(&mut rom, &[0x7001, 0x60fc]); // MOVEQ #1,D0 / BRA.S back
    rom
}

fn trace(md: &mut System<Md>, end: u64, table: TableKind) -> Recorder {
    let mut exec = Inspect::trace(Recorder::default(), table);
    if table == TableKind::Exact {
        exec.steps = core::num::NonZeroU32::MIN;
    }
    assert_eq!(
        md.run_until(&mut exec, Time::md(end), &mut md.slot()),
        RunOutcome::Reached(Time::md(end))
    );
    exec.obs
}

fn assert_streams(a: &Recorder, b: &Recorder) {
    for master in 0..3 {
        let events = |rec: &Recorder| {
            rec.events
                .iter()
                .filter(|(id, _)| *id == master)
                .copied()
                .collect::<Vec<_>>()
        };
        assert_eq!(events(a), events(b), "master {master}");
    }
    let mut applies = [a.applications.clone(), b.applications.clone()];
    for seq in &mut applies {
        seq.sort_by_key(|row| row.0);
    }
    assert_eq!(applies[0].len(), applies[1].len());
    for (a, b) in applies[0].iter().zip(&applies[1]) {
        assert_eq!(a, b);
    }
    let mut reservations = [a.reservations.clone(), b.reservations.clone()];
    for seq in &mut reservations {
        seq.sort_by_key(|row| row.0);
    }
    assert_eq!(reservations[0], reservations[1]);
}

fn reload_stop_in_fresh_machine(source: &mut System<Md>, destination: &mut System<Md>) {
    let mut tools = source.file_tools(0).unwrap();
    let mut bytes = vec![0; tools.size_bound()];
    let len = source.save_file(&mut bytes, &mut tools).unwrap();
    let mut tools = destination.file_tools(0).unwrap();
    destination.load_file(&bytes[..len], &mut tools).unwrap();
    assert_eq!(hash(source), hash(destination));
}

fn resume_at_seeded_cuts(
    debugged: &mut System<Md>,
    play: &mut System<Md>,
    work: &mut Workspace,
    reference: &mut Workspace,
    exec: &mut Inspect<Recorder>,
    end: u64,
) {
    let mut seed = 0x13_dba_u32;
    while debugged.cut().edge < end {
        seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        let target = (debugged.cut().edge + 1 + u64::from(seed % 4000)).min(end);
        assert_eq!(
            work.run(debugged, exec, target),
            RunOutcome::Reached(Time::md(target))
        );
        reference.play(play, target);
        assert_eq!(hash(debugged), hash(play), "at {target}");
    }
}

#[test]
#[allow(clippy::too_many_lines)] // Keep the rank, table and horizon matrix together.
fn tied_starts_resume_and_file_load_are_canonical() {
    const END: u64 = 20_000;
    let rom = dual_loop();
    for reverse_priority in [false, true] {
        let board = Board {
            reverse_priority,
            ..Board::EARLY_NTSC
        };
        let build = |id| machine(board, &rom, id);
        let mut exact = build(1);
        let expected = trace(&mut exact, END, TableKind::Exact);
        let mut uninterrupted = build(6);
        let mut uninterrupted_output = Workspace::new(&uninterrupted);
        uninterrupted_output.play(&mut uninterrupted, END);
        let final_hash = hash(&mut uninterrupted);
        let (at, main, sound) = expected
            .probes
            .iter()
            .find_map(|&(main, _)| {
                let ProbeEvent::Insn { master: 0, at, .. } = main else {
                    return None;
                };
                expected.probes.iter().find_map(|&(sound, _)| {
                matches!(sound, ProbeEvent::Insn { master: 1, at: sound_at, .. } if sound_at == at)
                    .then_some((at, main, sound))
            })
            })
            .expect("the authored loops eventually start together");
        for table in [TableKind::Fast, TableKind::Exact, TableKind::Audit] {
            for horizon in [at, at + 2000] {
                let (mut md, mut play, mut fresh) = (build(2), build(3), build(4));
                let (mut work, mut reference, mut resumed) = (
                    Workspace::new(&md),
                    Workspace::new(&play),
                    Workspace::new(&fresh),
                );
                let mut exec = Inspect::trace(
                    Recorder {
                        rules: vec![(main, 9), (main, 1), (main, 1), (sound, 4)],
                        ..Recorder::default()
                    },
                    table,
                );
                exec.stopping = true;
                if table == TableKind::Exact {
                    exec.steps = core::num::NonZeroU32::MIN;
                }
                assert_eq!(
                    work.run(&mut md, &mut exec, at - 1),
                    RunOutcome::Reached(Time::md(at - 1))
                );
                let (cut, stops) = stopped(work.run(&mut md, &mut exec, horizon));
                assert_eq!(cut, at);
                let ids: Vec<_> = stops.iter().map(|stop| stop.rule_id).collect();
                // The Z80 start is pending. The 68000 has just committed
                // at this same edge and its two rules belong to the next cut.
                assert_eq!(ids, [4]);
                assert!(stops[0].pending);
                assert!(
                    stops
                        .iter()
                        .all(|stop| matches!(stop.source, SourceId::Master(0 | 1)))
                );
                reference.play(&mut play, at);
                assert_eq!(hash(&mut md), hash(&mut play));
                assert!(
                    !exec
                        .obs
                        .probes
                        .iter()
                        .any(|&(probe, _)| probe == main || probe == sound)
                );

                reload_stop_in_fresh_machine(&mut md, &mut fresh);
                exec.resume.replace(&stops);
                let (shared, hits) = stopped(work.run(&mut md, &mut exec, at + 1));
                assert_eq!(shared, at + 1);
                assert_eq!(hits.iter().map(|s| s.rule_id).collect::<Vec<_>>(), [1, 9]);
                assert!(hits.iter().all(|s| !s.pending && s.at == Time::md(at)));
                reference.play(&mut play, shared);
                assert_eq!(hash(&mut md), hash(&mut play));
                exec.resume.replace(&hits);
                resume_at_seeded_cuts(
                    &mut md,
                    &mut play,
                    &mut work,
                    &mut reference,
                    &mut exec,
                    END,
                );
                assert_eq!(
                    exec.obs
                        .probes
                        .iter()
                        .filter(|&&(p, resumed)| resumed && (p == main || p == sound))
                        .count(),
                    1
                );
                resumed.play(&mut fresh, END);
                assert_eq!(hash(&mut md), final_hash);
                assert_eq!(hash(&mut md), hash(&mut fresh));
                assert_eq!(work.audio, uninterrupted_output.audio);
                assert!(work.video.dots().eq(uninterrupted_output.video.dots()));
                let mut observer_reference = build(5);
                let uninterrupted = trace(&mut observer_reference, END, table);
                assert_streams(&exec.obs, &uninterrupted);
            }
        }
    }
}

#[test]
fn adding_a_rule_at_the_pending_start_returns_the_same_cut() {
    let rom = dual_loop();
    let mut canonical = machine(Board::EARLY_NTSC, &rom, 1);
    let logged = trace(&mut canonical, 7000, TableKind::Fast);
    let (pc, at) = logged
        .probes
        .iter()
        .find_map(|&(site, _)| match site {
            ProbeEvent::Insn { master: 1, pc, at } => Some((pc, at)),
            _ => None,
        })
        .unwrap();
    let mut md = machine(Board::EARLY_NTSC, &rom, 2);
    let mut workspace = Workspace::new(&md);
    workspace.play(&mut md, at);
    let state = hash(&mut md);
    let video = workspace.video.0.len();
    let audio = workspace.audio.0.len();
    let mut exec = Inspect::trace(MdDebug::default(), TableKind::Fast);
    exec.stopping = true;
    assert!(exec.break_on_pc(5, MasterSlot::Z80, pc));
    assert_eq!(
        workspace.run(&mut md, &mut exec, at),
        RunOutcome::Reached(Time::md(at))
    );
    let (cut, stops) = stopped(workspace.run(&mut md, &mut exec, at + 2000));
    assert_eq!(cut, at);
    assert_eq!(stops.len(), 1);
    assert_eq!(stops[0].reason, MdDebugReason::Breakpoint);
    assert_eq!(hash(&mut md), state);
    assert_eq!(
        (workspace.video.0.len(), workspace.audio.0.len()),
        (video, audio)
    );
    exec.resume.replace(&stops);
    let (later, hits) = stopped(workspace.run(&mut md, &mut exec, at + 2000));
    assert!(later > at);
    assert_eq!(hits[0].rule_id, 5);
}

#[test]
fn two_rules_at_the_same_pending_pc_each_stop_once() {
    let mut rom = header();
    emit(&mut rom, &[0x0800, 8, 0x7001, 0x60f8]);
    let mut md = machine(Board::EARLY_NTSC, &rom, 1);
    let mut work = Workspace::new(&md);
    let mut exec = Inspect::trace(MdDebug::default(), TableKind::Fast);
    exec.stopping = true;
    exec.break_on_pc(101, MasterSlot::M68000, 0x104);
    let (cut, stops) = stopped(work.run(&mut md, &mut exec, 12_000));
    assert_eq!(cut, 1050);
    assert_eq!(stops[0].rule_id, 101);
    exec.resume.replace(&stops);

    exec.break_on_pc(102, MasterSlot::M68000, 0x104);
    let (cut, stops) = stopped(work.run(&mut md, &mut exec, 12_000));
    assert_eq!(cut, 1050);
    assert_eq!(stops[0].rule_id, 102);
    exec.resume.replace(&stops);

    let (cut, stops) = stopped(work.run(&mut md, &mut exec, 12_000));
    assert!(cut > 1050);
    assert_eq!(
        stops.iter().map(|s| s.rule_id).collect::<Vec<_>>(),
        [101, 102]
    );
}

#[test]
fn newly_armed_step_matches_an_advance_announced_retirement() {
    let rom = dual_loop();
    let mut md = machine(Board::EARLY_NTSC, &rom, 1);
    let mut work = Workspace::new(&md);
    let mut exec = Inspect::trace(MdDebug::default(), TableKind::Fast);
    exec.stopping = true;
    assert_eq!(
        work.run(&mut md, &mut exec, 2185),
        RunOutcome::Reached(Time::md(2185))
    );
    exec.step_instruction(103, MasterSlot::M68000);
    // The announced edge lies inside this command's horizon.
    let (cut, stops) = stopped(work.run(&mut md, &mut exec, 4000));
    assert_eq!(cut, 2226);
    assert_eq!(stops.len(), 1);
    assert_eq!(stops[0].reason, MdDebugReason::InstructionStep);
    assert_eq!(
        stops[0].site,
        StopSite::Probe(ProbeEvent::InsnEnd {
            master: 0,
            at: 2226
        })
    );
    assert!(!stops[0].pending);

    let mut play = machine(Board::EARLY_NTSC, &rom, 2);
    Workspace::new(&play).play(&mut play, cut);
    assert_eq!(hash(&mut md), hash(&mut play));

    let mut attached = machine(Board::EARLY_NTSC, &rom, 3);
    let mut work = Workspace::new(&attached);
    work.play(&mut attached, 2185);
    // A second Play call ends before the receipt becomes eligible.
    work.play(&mut attached, 2200);
    let mut fresh = Inspect::trace(MdDebug::default(), TableKind::Fast);
    fresh.stopping = true;
    fresh.step_instruction(103, MasterSlot::M68000);
    assert_eq!(
        stopped(work.run(&mut attached, &mut fresh, 4000)),
        (cut, stops)
    );
    assert_eq!(hash(&mut attached), hash(&mut play));
}

#[test]
fn rematching_an_advance_announced_boundary_keeps_one_trace_record() {
    let rom = dual_loop();
    let mut md = machine(Board::EARLY_NTSC, &rom, 1);
    let mut work = Workspace::new(&md);
    let mut exec = Inspect::trace(Recorder::default(), TableKind::Fast);
    exec.stopping = true;
    let retirement = ProbeEvent::InsnEnd {
        master: 0,
        at: 2226,
    };
    assert_eq!(
        work.run(&mut md, &mut exec, 2185),
        RunOutcome::Reached(Time::md(2185))
    );
    exec.obs.rules.push((retirement, 107));
    let (cut, stops) = stopped(work.run(&mut md, &mut exec, 2226));
    assert_eq!(cut, 2226);
    assert_eq!(stops[0].rule_id, 107);
    assert_eq!(
        exec.obs
            .probes
            .iter()
            .filter(|&&(p, _)| p == retirement)
            .count(),
        1
    );
}

#[test]
fn shared_tick_retirement_reports_the_next_prefetch_in_flight() {
    let rom = dual_loop();
    let mut md = machine(Board::EARLY_NTSC, &rom, 1);
    let mut work = Workspace::new(&md);
    let retirement = ProbeEvent::InsnEnd {
        master: 0,
        at: 1260,
    };
    let mut exec = Inspect::trace(Recorder::default(), TableKind::Fast);
    exec.stopping = true;
    let fetch = ProbeEvent::Before {
        master: 0,
        at: 1260,
        addr: 0x10c,
        kind: top_bus::CycleKind::Fetch,
    };
    exec.obs.rules.extend([(retirement, 104), (fetch, 105)]);
    assert_eq!(
        work.run(&mut md, &mut exec, 1260),
        RunOutcome::Reached(Time::md(1260))
    );
    let before = md.main_registers();
    let work_ram = md.work_ram().to_vec();
    let sound_ram = md.sound_ram().to_vec();

    let (cut, stops) = stopped(work.run(&mut md, &mut exec, 2000));
    assert_eq!(cut, 1261);
    assert_eq!(stops.len(), 2);
    assert_eq!(stops[1].site, StopSite::Probe(fetch));
    assert!(!stops[1].pending);
    assert_eq!(stops[1].at, Time::md(1260));
    assert_eq!(stops[1].activity, stops[0].activity);
    assert!(stops[0].activity.as_ref().unwrap().access.unwrap().pending);
    assert_eq!(stops[0].at, Time::md(1260));
    assert_eq!(stops[0].site, StopSite::Probe(retirement));
    assert!(!stops[0].pending);
    assert_eq!(
        stops[0]
            .activity
            .as_ref()
            .unwrap()
            .access
            .map(|access| access.address),
        Some(0x10c)
    );

    let after = md.main_registers();
    assert_eq!(after.d, before.d);
    assert_eq!(after.a, before.a);
    assert_eq!(
        (after.usp, after.ssp, after.sr),
        (before.usp, before.ssp, before.sr)
    );
    assert_eq!(before.au, 0x10a);
    assert_eq!(after.au, 0x10c);
    assert_eq!(md.work_ram(), work_ram);
    assert_eq!(md.sound_ram(), sound_ram);
    assert!(exec.obs.probes.iter().any(|&(probe, _)| matches!(
        probe,
        ProbeEvent::Before {
            master: 0,
            addr: 0x10c,
            kind: top_bus::CycleKind::Fetch,
            at: 1260
        }
    )));
    assert!(!exec.obs.probes.iter().any(|&(probe, _)| matches!(
        probe,
        ProbeEvent::After {
            master: 0,
            at: 1260,
            addr: 0x10c,
            ..
        }
    )));
    // The following MOVE.W would write the Z80 reset register.
    assert!(!exec.obs.probes.iter().any(|&(probe, _)| matches!(
        probe,
        ProbeEvent::After {
            master: 0,
            addr: 0xa1_1200,
            ..
        }
    )));
}

#[test]
fn shared_tick_step_and_continue_match_uninterrupted_play() {
    let mut rom = dual_loop();
    // The following instruction would visibly change D1 once it executes.
    rom[0x108..0x10a].copy_from_slice(&0x7242_u16.to_be_bytes());
    rom[0x10a..0x10c].copy_from_slice(&0x60fe_u16.to_be_bytes());
    let mut md = machine(Board::EARLY_NTSC, &rom, 1);
    let mut play = machine(Board::EARLY_NTSC, &rom, 2);
    let mut work = Workspace::new(&md);
    let mut baseline = Workspace::new(&play);
    let mut exec = Inspect::trace(MdDebug::default(), TableKind::Fast);
    exec.stopping = true;
    exec.step_instruction(105, MasterSlot::M68000);
    let (cut, stops) = stopped(work.run(&mut md, &mut exec, 2000));
    assert_eq!(cut, 1261);
    assert_eq!(stops[0].at, Time::md(1260));
    assert_eq!(md.main_registers().d[1], 0);
    exec.clear_rule(105);
    assert_eq!(
        work.run(&mut md, &mut exec, 2000),
        RunOutcome::Reached(Time::md(2000))
    );
    baseline.play(&mut play, 2000);
    assert_eq!(md.main_registers().d[1], 0x42);
    assert_eq!(hash(&mut md), hash(&mut play));
    assert_eq!(work.audio, baseline.audio);
    assert!(work.video.dots().eq(baseline.video.dots()));
}

#[test]
fn z80_step_over_a_memory_write_stops_past_the_shared_edge() {
    let mut rom = header();
    // LD A,$5A / LD ($1000),A / NOP / JR self. The write's effect, the
    // end of its M-cycle and the retirement share one edge.
    sound_boot(&mut rom, &[0x3e, 0x5a, 0x32, 0x00, 0x10, 0x00, 0x18, 0xfe]);
    emit(&mut rom, &[0x60fe]);
    let mut md = machine(Board::EARLY_NTSC, &rom, 1);
    let mut play = machine(Board::EARLY_NTSC, &rom, 2);
    let (mut work, mut baseline) = (Workspace::new(&md), Workspace::new(&play));
    let mut exec = Inspect::trace(MdDebug::default(), TableKind::Fast);
    exec.stopping = true;
    assert!(exec.step_instruction(1, MasterSlot::Z80));
    let (_, loaded) = stopped(work.run(&mut md, &mut exec, 200_000));
    assert!(matches!(
        loaded[0].site,
        StopSite::Probe(ProbeEvent::InsnEnd { master: 1, .. })
    ));
    assert_eq!(md.sound_registers().a, 0x5a);
    assert_eq!(md.sound_ram()[0x1000], 0);

    let (cut, stops) = stopped(work.run(&mut md, &mut exec, 200_000));
    assert_eq!(stops.len(), 1);
    let edge = stops[0].at.edge;
    assert_eq!(
        stops[0].site,
        StopSite::Probe(ProbeEvent::InsnEnd {
            master: 1,
            at: edge
        })
    );
    assert_eq!(cut, edge + 1);
    assert!(!stops[0].pending);
    assert_eq!(
        stops[0]
            .activity
            .as_ref()
            .unwrap()
            .access
            .map(|access| access.address),
        Some(5)
    );
    assert_eq!(md.sound_ram()[0x1000], 0x5a);
    baseline.play(&mut play, cut);
    assert_eq!(hash(&mut md), hash(&mut play));

    // The next step retires the NOP and nothing else.
    let (later, stops) = stopped(work.run(&mut md, &mut exec, 200_000));
    assert!(later > cut);
    assert_eq!(stops.len(), 1);
    baseline.play(&mut play, later);
    assert_eq!(hash(&mut md), hash(&mut play));
}

#[test]
fn steps_retire_an_instruction_on_each_master() {
    let rom = dual_loop();
    let mut oracle = machine(Board::EARLY_NTSC, &rom, 1);
    let expected = trace(&mut oracle, 12_000, TableKind::Exact);
    for master in [MasterSlot::M68000, MasterSlot::Z80] {
        let (mut md, mut play) = (
            machine(Board::EARLY_NTSC, &rom, 2),
            machine(Board::EARLY_NTSC, &rom, 3),
        );
        let (mut work, mut baseline) = (Workspace::new(&md), Workspace::new(&play));
        let mut exec = Inspect::trace(MdDebug::default(), TableKind::Fast);
        exec.stopping = true;
        assert!(exec.step_instruction(3, master));
        let retirements = expected.probes.iter().filter_map(|&(site, _)| match site {
            ProbeEvent::InsnEnd { master: id, at } if id == master as u8 => Some(at),
            _ => None,
        });
        for edge in retirements.take(8) {
            // One-tick horizons around the last commit also exercise an
            // InsnEnd announced ahead of its eligible edge.
            for target in [edge - 2, edge - 1] {
                if md.cut().edge < target {
                    assert_eq!(
                        work.run(&mut md, &mut exec, target),
                        RunOutcome::Reached(Time::md(target))
                    );
                    baseline.play(&mut play, target);
                    assert_eq!(hash(&mut md), hash(&mut play));
                }
            }
            let outcome = work.run(&mut md, &mut exec, edge);
            let (cut, stops) = if outcome == RunOutcome::Reached(Time::md(edge)) {
                let (cut, stops) = stopped(work.run(&mut md, &mut exec, edge + 1));
                assert_eq!(cut, edge + 1);
                (cut, stops)
            } else {
                let (cut, stops) = stopped(outcome);
                assert_eq!(cut, edge);
                (cut, stops)
            };
            if master == MasterSlot::M68000 && edge == 1260 {
                // The final prefetch effect and boundary coincide.
                assert_eq!(cut, 1261);
            }
            assert_eq!(stops.len(), 1);
            assert_eq!(
                stops[0].site,
                StopSite::Probe(ProbeEvent::InsnEnd {
                    master: master as u8,
                    at: edge
                })
            );
            assert!(!stops[0].pending);
            baseline.play(&mut play, cut);
            assert_eq!(hash(&mut md), hash(&mut play));
        }
        assert_eq!(work.audio, baseline.audio);
        assert!(work.video.dots().eq(baseline.video.dots()));
    }
}

#[test]
fn audit_steps_keep_start_promises_made_under_the_longer_horizon() {
    let rom = dual_loop();
    for master in [MasterSlot::M68000, MasterSlot::Z80] {
        let (mut md, mut play) = (
            machine(Board::EARLY_NTSC, &rom, 1),
            machine(Board::EARLY_NTSC, &rom, 2),
        );
        let (mut work, mut baseline) = (Workspace::new(&md), Workspace::new(&play));
        let mut exec = Inspect::trace(MdDebug::default(), TableKind::Audit);
        exec.stopping = true;
        assert!(exec.step_instruction(3, master));
        // Each retirement lowers the exclusive ceiling below start
        // frontiers that Audit promised under the caller's horizon.
        while md.cut().edge < 6000 {
            let (cut, stops) = stopped(work.run(&mut md, &mut exec, 12_000));
            assert_eq!(stops[0].reason, MdDebugReason::InstructionStep);
            baseline.play(&mut play, cut);
            assert_eq!(hash(&mut md), hash(&mut play));
        }
    }
}

#[test]
fn irq_step_ends_at_the_pending_handler_instruction() {
    let mut rom = header();
    rom[0x78..0x7c].copy_from_slice(&0x0000_0112_u32.to_be_bytes());
    write(&mut rom, 0xc0_0004, 0x8164, true);
    emit(
        &mut rom,
        &[0x46fc, 0x2000, 0x4e72, 0x2000, 0x60fe, 0x7042, 0x4e73],
    );
    let build = |id| machine(Board::EARLY_NTSC, &rom, id);
    let mut reference = build(1);
    let logged = trace(&mut reference, 3 * 3420 * 226, TableKind::Fast);
    let accepted = logged
        .probes
        .iter()
        .find_map(|&(site, _)| match site {
            ProbeEvent::Accept {
                master: 0,
                kind: InputKind::Interrupt,
                at,
            } => Some(at),
            _ => None,
        })
        .expect("vblank IRQ");
    let handler = logged
        .probes
        .iter()
        .find_map(|&(site, _)| match site {
            ProbeEvent::HandlerEntry {
                master: 0,
                pc: 0x112,
                at,
            } => Some(at),
            _ => None,
        })
        .expect("vblank handler");
    let mut at_irq = build(3);
    let mut work = Workspace::new(&at_irq);
    let mut irq = Inspect::trace(Recorder::default(), TableKind::Fast);
    irq.stopping = true;
    irq.obs.rules.push((
        ProbeEvent::Accept {
            master: 0,
            kind: InputKind::Interrupt,
            at: accepted,
        },
        9,
    ));
    let (cut, hits) = stopped(work.run(&mut at_irq, &mut irq, accepted + 10));
    assert_eq!(cut, accepted + 1);
    assert!(hits[0].activity.as_ref().unwrap().interrupt_accepted);
    for (start, split) in [(accepted, false), (accepted + 1, false), (accepted, true)] {
        let mut md = build(2);
        let mut work = Workspace::new(&md);
        work.play(&mut md, start);
        let mut exec = Inspect::trace(MdDebug::default(), TableKind::Fast);
        exec.stopping = true;
        assert!(exec.step_instruction(7, MasterSlot::M68000));
        if split {
            assert_eq!(
                work.run(&mut md, &mut exec, accepted + 1),
                RunOutcome::Reached(Time::md(accepted + 1))
            );
        }
        let (cut, stops) = stopped(work.run(&mut md, &mut exec, handler + 1000));
        assert!(cut == handler || cut == handler + 1);
        assert_eq!(stops.len(), 1);
        assert_eq!(
            stops[0].site,
            StopSite::HandlerEntry {
                master: 0,
                pc: 0x112,
                accepted_at: Some(Time::md(accepted)),
            }
        );
        assert_eq!(md.main_registers().d[0], 0);
        let (cut, stops) = stopped(work.run(&mut md, &mut exec, handler + 1000));
        assert!(cut > handler);
        assert!(matches!(
            stops[0].site,
            StopSite::Probe(ProbeEvent::InsnEnd { .. })
        ));
        assert_eq!(md.main_registers().d[0], 0x42);
    }
}

#[test]
fn reset_stop_reports_the_decision_and_waits_for_the_free_edge() {
    let rom = dual_loop();
    let mut md = machine(Board::EARLY_NTSC, &rom, 1);
    let mut play = machine(Board::EARLY_NTSC, &rom, 2);
    let mut work = Workspace::new(&md);
    let mut baseline = Workspace::new(&play);
    for system in [&mut md, &mut play] {
        system.submit_reset(Time::md(4816), true).unwrap();
    }
    let decision = ProbeEvent::Accept {
        master: 1,
        kind: InputKind::Reset,
        at: 4905,
    };
    let mut exec = Inspect::trace(Recorder::default(), TableKind::Fast);
    exec.stopping = true;
    exec.obs.rules.push((decision, 106));

    // The Z80 decides while its granted M-cycle still owns the bus.
    for horizon in [4906, 4995] {
        assert_eq!(
            work.run(&mut md, &mut exec, horizon),
            RunOutcome::Reached(Time::md(horizon))
        );
        baseline.play(&mut play, horizon);
        assert_eq!(hash(&mut md), hash(&mut play));
    }
    // The deferred cut lies inside this command's horizon.
    let (cut, stops) = stopped(work.run(&mut md, &mut exec, 6000));
    assert_eq!(cut, 4996);
    assert_eq!(stops.len(), 1);
    assert_eq!(stops[0].site, StopSite::Probe(decision));
    assert_eq!(stops[0].at, Time::md(4905));
    assert!(!stops[0].pending);
    assert_eq!(
        exec.obs
            .probes
            .iter()
            .filter(|&&(p, _)| p == decision)
            .count(),
        1
    );
    baseline.play(&mut play, cut);
    assert_eq!(hash(&mut md), hash(&mut play));
}

#[test]
fn reset_written_at_the_cut_invalidates_resume_keys() {
    let rom = dual_loop();
    let mut oracle = machine(Board::EARLY_NTSC, &rom, 1);
    let logged = trace(&mut oracle, 9000, TableKind::Fast);
    let at = logged
        .probes
        .iter()
        .find_map(|&(site, _)| match site {
            ProbeEvent::Insn {
                master: 0,
                pc: 0x11a,
                at,
            } => Some(at),
            _ => None,
        })
        .unwrap();
    let (mut md, mut play) = (
        machine(Board::EARLY_NTSC, &rom, 2),
        machine(Board::EARLY_NTSC, &rom, 3),
    );
    let (mut work, mut reference) = (Workspace::new(&md), Workspace::new(&play));
    let mut exec = Inspect::trace(MdDebug::default(), TableKind::Fast);
    exec.stopping = true;
    assert!(exec.break_on_pc(8, MasterSlot::M68000, 0x11a));
    let (cut, stops) = stopped(work.run(&mut md, &mut exec, at));
    assert_eq!(cut, at);
    exec.resume.replace(&stops);
    reference.play(&mut play, at);
    for system in [&mut md, &mut play] {
        system.submit_reset(Time::md(at), true).unwrap();
        system.submit_reset(Time::md(at + 2000), false).unwrap();
    }
    // The front-panel reset crosses a receiving stage. The phase at the
    // write edge survives and can stop again under the new input history.
    let (cut, repeated) = stopped(work.run(&mut md, &mut exec, at + 1000));
    assert_eq!(cut, at);
    assert_eq!(repeated, stops);
    exec.resume.replace(&repeated);
    assert_eq!(
        work.run(&mut md, &mut exec, at + 1000),
        RunOutcome::Reached(Time::md(at + 1000))
    );
    reference.play(&mut play, at + 1000);
    assert_eq!(hash(&mut md), hash(&mut play));
    let (cut, stops) = stopped(work.run(&mut md, &mut exec, at + 5000));
    assert!(cut > at + 2000);
    assert_eq!(
        stops[0].site,
        StopSite::Probe(ProbeEvent::Insn {
            master: 0,
            pc: 0x11a,
            at: cut
        })
    );
    reference.play(&mut play, cut);
    assert_eq!(hash(&mut md), hash(&mut play));
    assert_eq!(work.audio, reference.audio);
    assert!(work.video.dots().eq(reference.video.dots()));
}

/// A resume key says "this stop was already shown at this cut". It is
/// only true of the state it was made in: a mirror page imported at the
/// cut, or a Positional image decoded there, makes the machine's content
/// come from outside, and the same site must be able to stop again.
#[test]
fn state_brought_in_at_the_cut_invalidates_resume_keys() {
    let rom = dual_loop();
    let mut oracle = machine(Board::EARLY_NTSC, &rom, 1);
    let logged = trace(&mut oracle, 9000, TableKind::Fast);
    let at = logged
        .probes
        .iter()
        .find_map(|&(site, _)| match site {
            ProbeEvent::Insn {
                master: 0,
                pc: 0x11a,
                at,
            } => Some(at),
            _ => None,
        })
        .unwrap();
    // Stop at the breakpoint, acknowledge it, change the machine from
    // outside, and ask for one more edge.
    let after = |outside: &dyn Fn(&mut System<Md>)| {
        let mut md = machine(Board::EARLY_NTSC, &rom, 2);
        let mut work = Workspace::new(&md);
        let mut exec = Inspect::trace(MdDebug::default(), TableKind::Fast);
        exec.stopping = true;
        assert!(exec.break_on_pc(8, MasterSlot::M68000, 0x11a));
        let (cut, stops) = stopped(work.run(&mut md, &mut exec, at));
        assert_eq!(cut, at);
        exec.resume.replace(&stops);
        outside(&mut md);
        (work.run(&mut md, &mut exec, at + 1), stops)
    };
    let page = |md: &System<Md>| md.memory(MdMemoryRegion::WorkRam).unwrap()[..PAGE].to_vec();

    // Nothing from outside: the acknowledged stop is passed.
    let (outcome, _) = after(&|_| {});
    assert_eq!(outcome, RunOutcome::Reached(Time::md(at + 1)));
    // A mirror page equal to the machine's is not an import.
    let (outcome, _) = after(&|md| {
        let same = page(md);
        assert_eq!(md.import_ram(MdMemoryRegion::WorkRam, 0, &same), Ok(None));
    });
    assert_eq!(outcome, RunOutcome::Reached(Time::md(at + 1)));

    let (outcome, stops) = after(&|md| {
        let mut changed = page(md);
        changed[0x80] ^= 0xff;
        assert!(
            md.import_ram(MdMemoryRegion::WorkRam, 0, &changed)
                .unwrap()
                .is_some()
        );
    });
    assert_eq!(stopped(outcome), (at, stops));

    let (outcome, stops) = after(&|md| {
        let mut scratch = md.state_scratch();
        let mut image = vec![0; md.positional_len()];
        md.encode(&mut image, &mut scratch).unwrap();
        md.decode(&image, &mut scratch).unwrap();
    });
    assert_eq!(stopped(outcome), (at, stops));

    let (outcome, stops) = after(&|md| {
        let mut tools = md.file_tools(0).unwrap();
        let mut image = vec![0; tools.size_bound()];
        let used = md.save_file(&mut image, &mut tools).unwrap();
        md.load_file(&image[..used], &mut tools).unwrap();
    });
    assert_eq!(stopped(outcome), (at, stops));
}

#[test]
fn z80_irq_step_stops_before_the_handler_changes_a() {
    let mut rom = header();
    let mut sound = [0; 0x3b];
    sound[..6].copy_from_slice(&[0x3e, 0x10, 0xed, 0x56, 0xfb, 0x76]); // LD A,$10 / IM 1 / EI / HALT
    sound[0x38..].copy_from_slice(&[0x3c, 0xed, 0x4d]); // INC A / RETI
    sound_boot(&mut rom, &sound);
    emit(&mut rom, &[0x60fe]);
    let build = |id| machine(Board::EARLY_NTSC, &rom, id);
    let mut reference = build(1);
    let logged = trace(&mut reference, 3 * 3420 * 226, TableKind::Fast);
    let accept = logged
        .probes
        .iter()
        .find_map(|&(site, _)| match site {
            ProbeEvent::Accept {
                master: 1,
                kind: InputKind::Interrupt,
                at,
            } => Some(at),
            _ => None,
        })
        .expect("VDP interrupt pulse to Z80");
    let mut md = build(2);
    let mut work = Workspace::new(&md);
    work.play(&mut md, accept);
    let mut exec = Inspect::trace(MdDebug::default(), TableKind::Fast);
    exec.stopping = true;
    assert!(exec.step_instruction(6, MasterSlot::Z80));
    let (cut, stops) = stopped(work.run(&mut md, &mut exec, accept + 3000));
    assert!(cut > accept);
    assert_eq!(
        stops[0].site,
        StopSite::HandlerEntry {
            master: 1,
            pc: 0x38,
            accepted_at: Some(Time::md(accept))
        }
    );
    assert_eq!(md.sound_registers().a, 0x10);
    let (later, _) = stopped(work.run(&mut md, &mut exec, cut + 1000));
    assert!(later > cut);
    assert_eq!(md.sound_registers().a, 0x11);
}

#[test]
fn the_retained_output_joins_across_a_midline_palette_change() {
    let mut rom = header();
    write(&mut rom, 0xc0_0004, 0x8144, true);
    for color in [0x000e, 0x00e0] {
        write(&mut rom, 0xc0_0004, 0xc000, true);
        write(&mut rom, 0xc0_0004, 0, true);
        write(&mut rom, 0xc0_0000, color, true);
    }
    emit(&mut rom, &[0x60fe]);
    let build = |id| machine(Board::EARLY_NTSC, &rom, id);
    let (mut md, mut play) = (build(1), build(2));
    let (mut work, mut reference) = (Workspace::new(&md), Workspace::new(&play));
    let mut exec = Inspect::trace(MdDebug::default(), TableKind::Fast);
    exec.stopping = true;
    assert!(exec.break_on_pc(4, MasterSlot::M68000, 0x130)); // Second CRAM data write.
    let (cut, stops) = stopped(work.run(&mut md, &mut exec, 9000));
    reference.play(&mut play, cut);
    assert_eq!(hash(&mut play), hash(&mut md));
    exec.resume.replace(&stops);
    assert_eq!(
        work.run(&mut md, &mut exec, 9000),
        RunOutcome::Reached(Time::md(9000))
    );
    reference.play(&mut play, 9000);
    assert_eq!(hash(&mut play), hash(&mut md));
    assert_eq!(work.audio, reference.audio);
    assert!(work.video.dots().eq(reference.video.dots()));
    let before = work.video.dots().filter(|dot| dot.1 < cut).last().unwrap();
    let after = work
        .video
        .dots()
        .find(|dot| dot.0 == before.0 && dot.1 > cut + 650)
        .unwrap();
    assert_ne!(before.2, after.2);
}

#[test]
fn main_pc_breaks_show_flags_and_the_complete_long_push() {
    // MOVE.L #$12345678,D0 / CMP.W D0,D0 / MOVE.L D0,-(SP) /
    // MOVEQ #7,D1 / MOVEQ #8,D2. Each successor distinguishes a step.
    let mut rom = header();
    emit(
        &mut rom,
        &[
            0x203c, 0x1234, 0x5678, 0xb040, 0x2f00, 0x7207, 0x7408, 0x60fe,
        ],
    );
    let mut md = machine(Board::EARLY_NTSC, &rom, 1);
    let mut play = machine(Board::EARLY_NTSC, &rom, 2);
    let mut work = Workspace::new(&md);
    let mut reference = Workspace::new(&play);
    let mut exec = Inspect::trace(MdDebug::default(), TableKind::Fast);
    exec.stopping = true;
    for pc in [0x108, 0x10a] {
        exec.break_on_pc(1, MasterSlot::M68000, pc);
        let (cut, hits) = stopped(work.run(&mut md, &mut exec, 12000));
        assert_eq!(hits.len(), 1);
        assert_eq!(cut, hits[0].at.edge + 1);
        assert!(!hits[0].pending);
        if pc == 0x108 {
            assert_ne!(md.main_registers().sr & 4, 0);
        } else {
            assert_eq!(md.main_registers().ssp, 0x00ff_ffec);
            assert_eq!(
                &md.work_ram()[0xffec..0xfff0],
                &0x1234_5678u32.to_be_bytes()
            );
        }
        exec.resume.replace(&hits);
        reference.play(&mut play, cut);
        assert_eq!(hash(&mut md), hash(&mut play));
    }
    exec.step_instruction(2, MasterSlot::M68000);
    let (cut, hits) = stopped(work.run(&mut md, &mut exec, 12000));
    assert_eq!(hits[0].reason, MdDebugReason::InstructionStep);
    assert_eq!(md.main_registers().d[1..3], [7, 0]);
    reference.play(&mut play, cut);
    assert_eq!(hash(&mut md), hash(&mut play));
}

#[test]
fn sound_pc_break_shows_the_store_and_steps_one_successor() {
    let mut rom = header();
    // LD A,$5A / LD ($1000),A / INC A / INC A / JR self
    sound_boot(
        &mut rom,
        &[0x3e, 0x5a, 0x32, 0, 0x10, 0x3c, 0x3c, 0x18, 0xfe],
    );
    emit(&mut rom, &[0x60fe]);
    let mut md = machine(Board::EARLY_NTSC, &rom, 1);
    let mut work = Workspace::new(&md);
    let mut exec = Inspect::trace(MdDebug::default(), TableKind::Fast);
    exec.stopping = true;
    exec.break_on_pc(1, MasterSlot::Z80, 5);
    let (cut, hits) = stopped(work.run(&mut md, &mut exec, 200_000));
    assert_eq!(cut, hits[0].at.edge + 1);
    assert!(!hits[0].pending);
    assert_eq!(md.sound_ram()[0x1000], 0x5a);
    exec.resume.replace(&hits);
    exec.step_instruction(2, MasterSlot::Z80);
    let (_, hits) = stopped(work.run(&mut md, &mut exec, 200_000));
    assert_eq!(hits[0].reason, MdDebugReason::InstructionStep);
    assert_eq!(md.sound_registers().a, 0x5b);
}

#[test]
fn main_reports_predecrement_started_on_the_retirement_edge() {
    let mut rom = header();
    // MOVEA.L #$ff0100,A0 / NOP / MOVE.B -(A0),D1 / BRA self
    emit(&mut rom, &[0x207c, 0x00ff, 0x0100, 0x4e71, 0x1220, 0x60fe]);
    let mut md = machine(Board::EARLY_NTSC, &rom, 1);
    let mut work = Workspace::new(&md);
    let mut exec = Inspect::trace(MdDebug::default(), TableKind::Fast);
    exec.stopping = true;
    exec.break_on_pc(1, MasterSlot::M68000, 0x108);
    let (cut, hits) = stopped(work.run(&mut md, &mut exec, 12000));
    assert_eq!(cut, hits[0].at.edge + 1);
    let activity = hits[0].activity.as_ref().unwrap();
    assert_eq!(
        activity.address_registers,
        [top_core::RegisterChange {
            register: top_core::AddressRegister::Main(0),
            before: 0x00ff_0100,
            after: 0x00ff_00ff
        }]
    );
    assert_eq!(md.main_registers().a[0], 0x00ff_00ff);
}

#[test]
fn odd_attempt_after_a_commit_reports_the_exception_and_no_issued_access() {
    // MOVEA.L #$ff0001,A0 / MOVE.W (A0),D1
    let mut rom = header();
    emit(&mut rom, &[0x207c, 0x00ff, 1, 0x3210, 0x60fe]);
    let mut oracle = machine(Board::EARLY_NTSC, &rom, 1);
    let logged = trace(&mut oracle, 5000, TableKind::Exact);
    let fault = logged
        .probes
        .iter()
        .find_map(|&(e, _)| matches!(e, ProbeEvent::AddressError { .. }).then_some(e))
        .unwrap();
    let mut md = machine(Board::EARLY_NTSC, &rom, 2);
    let mut work = Workspace::new(&md);
    let mut exec = Inspect::trace(Recorder::default(), TableKind::Fast);
    exec.stopping = true;
    exec.obs.rules.push((fault, 7));
    let (cut, hits) = stopped(work.run(&mut md, &mut exec, 5000));
    assert_eq!(hits[0].at.edge + 1, cut);
    assert!(!hits[0].pending);
    let activity = hits[0].activity.as_ref().unwrap();
    assert_eq!(activity.exception_vector, Some(3));
    assert_eq!(activity.access, None);
}

#[test]
fn shared_edge_keeps_opposite_writebacks_of_one_address_register() {
    // MOVEA.L #$ff0100,A0 / MOVE.L #$ff0101,D0 / MOVEA.L D0,A0 / MOVE.B -(A0),D1.
    let mut rom = header();
    emit(
        &mut rom,
        &[
            0x207c, 0x00ff, 0x0100, 0x203c, 0x00ff, 0x0101, 0x2040, 0x1220, 0x60fe,
        ],
    );
    let mut md = machine(Board::EARLY_NTSC, &rom, 1);
    let mut work = Workspace::new(&md);
    let mut exec = Inspect::trace(MdDebug::default(), TableKind::Fast);
    exec.stopping = true;
    exec.break_on_pc(1, MasterSlot::M68000, 0x10e);
    let (_, hits) = stopped(work.run(&mut md, &mut exec, 12000));
    let changes = &hits[0].activity.as_ref().unwrap().address_registers;
    assert_eq!(
        changes
            .iter()
            .map(|c| (c.register, c.before, c.after))
            .collect::<Vec<_>>(),
        [
            (top_core::AddressRegister::Main(0), 0x00ff_0100, 0x00ff_0101),
            (top_core::AddressRegister::Main(0), 0x00ff_0101, 0x00ff_0100),
        ]
    );
}
