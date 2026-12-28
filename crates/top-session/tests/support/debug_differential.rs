// SPDX-License-Identifier: MPL-2.0
//! ADR-0013's proof obligation at the session boundary, added in the review
//! of F4b (prior discussion). Seeded command sequences run against three independent
//! oracles: Play run directly to every reported cut (the machine), an
//! uninterrupted session (the confirmed output), and a trace of every
//! instruction start and retirement (what a stop may report, and what it may
//! not skip).
use super::{fixture, *};
use crate::{DebugSession, M68K, M68K_SPACE, Z80, Z80_SPACE};
use std::collections::{BTreeMap, BTreeSet};
use top_core::{Apply, Event, Flow, Inspect, Observer, ProbeEvent, Rewind, TableKind};
use top_host_api::{Rule, RuleId, RuleSelector, StepUnit, StopDetail, StopReason};

const SOUND_HANDLER: u32 = 0x38;

struct Program {
    rom: Vec<u8>,
    sound: [u8; 0x3c],
    handler: u32,
}

/// Both CPUs run mixed-length instructions and take the vertical interrupt.
/// The 68000 calls a routine and changes the backdrop colour twice per pass,
/// so every line holds dots from before and after a cut.
fn program() -> Program {
    let mut rom = fixture::header();
    let mut sound = [0; 0x3c];
    // LD A,$10 / IM 1 / LD SP,$2000 / EI
    // loop: INC A / LD ($1000),A / LD HL,$1000 / INC (HL) / JR loop
    sound[..0x12].copy_from_slice(&[
        0x3e, 0x10, 0xed, 0x56, 0x31, 0x00, 0x20, 0xfb, 0x3c, 0x32, 0x00, 0x10, 0x21, 0x00, 0x10,
        0x34, 0x18, 0xf6,
    ]);
    sound[0x38..].copy_from_slice(&[0x3c, 0xfb, 0xed, 0x4d]); // INC A / EI / RETI
    fixture::sound_boot(&mut rom, &sound);
    fixture::write(&mut rom, 0xc0_0004, 0x8164, true);
    // MOVE #$2000,SR / MOVEA.L #$ff0100,A0
    fixture::emit(&mut rom, &[0x46fc, 0x2000, 0x207c, 0x00ff, 0x0100]);
    let top = rom.len();
    let colour = |rom: &mut Vec<u8>, value| {
        fixture::write(rom, 0xc0_0004, 0xc000, true);
        fixture::write(rom, 0xc0_0004, 0, true);
        fixture::write(rom, 0xc0_0000, value, true);
    };
    colour(&mut rom, 0x000e);
    let call = rom.len();
    fixture::emit(&mut rom, &[0x4eb9, 0, 0]); // JSR routine
    colour(&mut rom, 0x00e0);
    // MOVE.L D0,-(SP) / MOVE.L (SP)+,D3 / MOVE.B -(A0),D1 / ADDQ.L #1,A0
    fixture::emit(&mut rom, &[0x2f00, 0x261f, 0x1220, 0x5288]);
    let back = u8::try_from(rom.len() + 2 - top).unwrap().wrapping_neg();
    fixture::emit(&mut rom, &[0x6000 | u16::from(back)]); // BRA.S top
    let routine = u32::try_from(rom.len()).unwrap();
    rom[call + 2..call + 6].copy_from_slice(&routine.to_be_bytes());
    fixture::emit(&mut rom, &[0x5284, 0xc2c0, 0x4e75]); // ADDQ.L #1,D4 / MULU D0,D1 / RTS
    let handler = u32::try_from(rom.len()).unwrap();
    fixture::emit(&mut rom, &[0x5285, 0x4e73]); // ADDQ.L #1,D5 / RTE
    rom[0x78..0x7c].copy_from_slice(&handler.to_be_bytes());
    Program {
        rom,
        sound,
        handler,
    }
}

/// Every instruction start and retirement of both CPUs, by edge.
#[derive(Default)]
struct Trace {
    starts: [Vec<(u64, u32)>; 2],
    ends: [Vec<u64>; 2],
}

impl Observer for Trace {
    type Reason = ();
    const ENABLED: bool = true;
    fn event(&mut self, _: u8, _: &Event) {}
    fn apply(&mut self, _: u16, _: &Apply) {}
    fn probe(&mut self, event: &ProbeEvent, _: bool) -> Flow<()> {
        match *event {
            ProbeEvent::Insn { master, pc, at } => {
                self.starts[usize::from(master)].push((at, pc & 0x00ff_ffff));
            }
            ProbeEvent::InsnEnd { master, at } => self.ends[usize::from(master)].push(at),
            _ => {}
        }
        Flow::Continue
    }
}

impl Rewind for Trace {
    type Mark = [usize; 4];
    fn mark(&mut self) -> [usize; 4] {
        [
            self.starts[0].len(),
            self.starts[1].len(),
            self.ends[0].len(),
            self.ends[1].len(),
        ]
    }
    fn rewind(&mut self, to: &[usize; 4]) {
        self.starts[0].truncate(to[0]);
        self.starts[1].truncate(to[1]);
        self.ends[0].truncate(to[2]);
        self.ends[1].truncate(to[3]);
    }
}

impl Trace {
    fn record(board: Board, rom: &[u8], end: u64) -> Self {
        let mut md = fixture::machine(board, rom, 9);
        let mut exec = Inspect::trace(Self::default(), TableKind::Fast);
        let mut slot = md.slot();
        assert_eq!(
            md.run_until(&mut exec, Time::md(end), &mut slot),
            top_core::RunOutcome::Reached(Time::md(end))
        );
        exec.obs
    }
    /// The first instruction a CPU starts at or after an edge.
    fn next_start(&self, master: usize, edge: u64) -> u32 {
        let starts = &self.starts[master];
        starts[starts.partition_point(|&(at, _)| at < edge)].1
    }
    fn next_end(&self, master: usize, edge: u64) -> u64 {
        let ends = &self.ends[master];
        ends[ends.partition_point(|&at| at < edge)]
    }
}

struct Reference {
    info: top_host_api::FieldInfo,
    lines: Vec<top_host_api::Line>,
    spans: Vec<top_host_api::Span>,
    codes: Vec<top_host_api::PixelCode>,
    digests: Option<FrameDigests>,
    records: Vec<top_host_api::observe::ObservationRecord>,
    /// PCM frames delivered through this field.
    heard: usize,
}

/// The same fields from a session that is never stopped or asked anything.
struct Uninterrupted {
    fields: Vec<Reference>,
    audio: Sink,
}

impl Uninterrupted {
    fn run(board: Board, rom: &[u8]) -> Self {
        let mut session = DebugSession::new(fixture::machine(board, rom, 3));
        session.attach_observation(1).unwrap();
        let mut audio = Sink {
            first: 0,
            frames: Vec::new(),
        };
        let mut fields = Vec::new();
        for _ in 0..FIELDS {
            let outcome = session.run_frame(
                RUN,
                &mut FrameOutputs {
                    video: VideoOut::None,
                    audio: &mut audio,
                    effects: &mut Effects,
                },
            );
            assert_eq!(outcome, RunOutcome::FrameDone);
            let field = session.field().unwrap();
            assert!(session.digests().is_some());
            fields.push(Reference {
                info: field.info,
                lines: field.lines.to_vec(),
                spans: field.spans.to_vec(),
                codes: field.codes.to_vec(),
                digests: session.digests(),
                heard: audio.frames.len(),
                records: session
                    .observation()
                    .unwrap()
                    .latest
                    .unwrap()
                    .records
                    .clone(),
            });
        }
        Self { fields, audio }
    }
}

struct Hasher {
    scratch: top_core::Scratch<top_core::MdMachine>,
    cache: top_core::HashCache,
}

impl Hasher {
    fn new(md: &System<Md>) -> Self {
        let (scratch, cache) = md.hash_tools();
        Self { scratch, cache }
    }
    fn hash(&mut self, md: &mut System<Md>) -> top_core::StateHash {
        md.state_hash(&mut self.scratch, &mut self.cache).unwrap()
    }
}

struct Rng(u64);
impl Rng {
    fn below(&mut self, n: u64) -> u64 {
        self.0 = self
            .0
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        (self.0 >> 33) % n
    }
}

const FIELDS: usize = 2;

struct Harness<'a> {
    program: &'a Program,
    trace: &'a Trace,
    /// Instruction starts and the ends of each routine, per CPU.
    boundaries: [BTreeSet<u32>; 2],
    whole: &'a Uninterrupted,
    debug: DebugSession,
    observed: DebugSession,
    play: System<Md>,
    anchor: top_core::Slot<top_core::MdMachine>,
    hashers: Vec<Hasher>,
    audio: Sink,
    rules: BTreeMap<RuleId, (usize, u32)>,
    reported: BTreeSet<(RuleId, u64)>,
    step: Option<(RuleId, StepUnit, u64, Option<u32>)>,
    /// The least edge at which each CPU can next retire an instruction.
    floor: [u64; 2],
    /// A pause request that no run has admitted yet.
    waiting: bool,
    done: usize,
    stops: usize,
    /// Breakpoints, steps and handler entries per CPU, field ends, pauses,
    /// and per CPU the steps armed where the location is not the PC
    /// register: in a 68000 instruction's idle clocks, inside a Z80 one.
    seen: [usize; 10],
}

impl<'a> Harness<'a> {
    fn new(program: &'a Program, trace: &'a Trace, whole: &'a Uninterrupted, board: Board) -> Self {
        let mut debug = DebugSession::new(fixture::machine(board, &program.rom, 1));
        debug.attach_observation(1).unwrap();
        let mut observed = DebugSession::new(fixture::machine(board, &program.rom, 4));
        observed.attach_observation(1).unwrap();
        let mut play = fixture::machine(board, &program.rom, 2);
        // The bare machine starts in bypass. Match the session's VA3
        // setting because the full File comparison includes filter history.
        play.set_board_filter(top_core::MdBoardFilter::COMMON);
        let mut boundaries = [BTreeSet::new(), BTreeSet::new()];
        for (master, starts) in trace.starts.iter().enumerate() {
            boundaries[master].extend(starts.iter().map(|&(_, pc)| pc));
        }
        boundaries[0].insert(u32::try_from(program.rom.len()).unwrap());
        boundaries[1].extend([0x12, 0x3c]);
        Self {
            program,
            trace,
            boundaries,
            hashers: vec![Hasher::new(&debug.system), Hasher::new(&play)],
            anchor: play.slot(),
            whole,
            observed,
            debug,
            play,
            audio: Sink {
                first: 0,
                frames: Vec::new(),
            },
            rules: BTreeMap::new(),
            reported: BTreeSet::new(),
            step: None,
            floor: [0; 2],
            waiting: false,
            done: 0,
            stops: 0,
            seen: [0; 10],
        }
    }

    /// One `run_frame`, optionally cut into parts with a pause after the first.
    fn run(&mut self, part: Option<u64>) {
        // A pause is waiting, or will be asked for inside the run.
        let asked = self.waiting || part.is_some();
        let expected = &self.whole.fields[self.done];
        let target = expected.info.end;
        let from = self.debug.cut();
        let heard = self.audio.frames.len();
        let mut outputs = FrameOutputs {
            video: VideoOut::Duplicate,
            audio: &mut self.audio,
            effects: &mut Effects,
        };
        let outcome = if let Some(part) = part {
            let handle = self.debug.pause_handle().unwrap();
            self.debug.run_frame_parts(RUN, &mut outputs, |at, target| {
                handle.request();
                Time::md(at.edge.saturating_add(part).min(target.edge))
            })
        } else {
            self.debug.run_frame(RUN, &mut outputs)
        };
        let shown = matches!(outputs.video, VideoOut::Software(_));
        assert!(shown || matches!(outputs.video, VideoOut::None));
        let (reason, finalized) = match outcome {
            RunOutcome::FrameDone => (None, true),
            RunOutcome::Stopped(reason) => {
                let finalized = reason.field_finalized;
                (Some(reason), finalized)
            }
        };
        let cut = self.debug.cut();
        assert!(from.edge <= cut.edge && cut.edge <= target.edge);
        assert_eq!(finalized, cut == target, "a field ends once, at its target");
        assert_eq!(shown, finalized, "a picture is delivered with its field");

        // The machine: Play, run directly to the same cut.
        if self.play.cut() != cut {
            assert_eq!(
                self.play
                    .run_with_sinks(&mut Play, cut, &mut self.anchor, &mut (), &mut ()),
                top_core::RunOutcome::Reached(cut)
            );
        }
        assert_eq!(
            self.hashers[0].hash(&mut self.debug.system),
            self.hashers[1].hash(&mut self.play),
            "machine at {cut:?}"
        );

        self.check_observation(cut, finalized);
        self.check_rules(from.edge, cut.edge, reason.as_ref());
        // Only a pause stops a run without a reason, and only inside a field.
        // A request that a stop or the end of the field overtook waits for
        // the next run, and stops it before it moves.
        let paused = reason.as_ref().is_some_and(|r| r.stops.is_empty());
        assert!(
            !paused || (asked && !finalized),
            "an unexplained stop at {cut:?}"
        );
        assert!(!self.waiting || (paused && cut == from));
        self.waiting = asked && !paused;
        if let Some(reason) = &reason {
            self.stops += 1;
            assert_eq!((reason.cut, reason.field_target), (cut, target));
            assert_eq!(reason.step_pending, self.step.is_some());
            assert!(reason.device_errors.is_empty());
            self.seen[7] += usize::from(reason.stops.is_empty());
        }

        // The output: nothing is confirmed inside a field, and a completed
        // field equals the uninterrupted one whatever cut it.
        let index = self.done;
        let field = self.debug.field().unwrap();
        if finalized {
            assert_eq!(field.info, expected.info, "field {index}");
            assert!(field.lines == expected.lines.as_slice(), "lines of {index}");
            assert!(field.spans == expected.spans.as_slice(), "spans of {index}");
            assert!(field.codes == expected.codes.as_slice(), "codes of {index}");
            assert!(expected.digests.is_some());
            assert_eq!(self.debug.digests(), expected.digests);
            self.done += 1;
            assert!(expected.heard > heard);
            assert_eq!(self.audio.frames, self.whole.audio.frames[..expected.heard]);
        } else {
            assert_eq!(self.audio.frames.len(), heard, "PCM before its field");
            assert!(!field.info.complete);
            assert_eq!(field.info.end, cut);
            let dots = field.codes.len();
            assert!(field.codes == &expected.codes[..dots], "retained dots");
            assert!(self.debug.digests().is_none());
        }
    }

    /// Every stop names a real event of the trace, and no event an armed
    /// rule matches lies strictly inside the interval that was run.
    fn check_observation(&mut self, cut: Time, finalized: bool) {
        let expected = &self.whole.fields[self.done];
        let mut tools = self.play.file_tools(0).unwrap();
        let mut plain = vec![0; tools.size_bound()];
        let mut captured = vec![0; tools.size_bound()];
        let n = self.play.save_file(&mut plain, &mut tools).unwrap();
        let m = self
            .debug
            .system
            .save_file(&mut captured, &mut tools)
            .unwrap();
        assert_eq!(n, m, "save length at {cut:?}");
        assert!(plain[..n] == captured[..m], "save bytes at {cut:?}");
        // A Z80 boundary may still owe a decision sampled before the cut.
        // Compare facts actually reported by execution to that same horizon.
        if self.observed.cut() != cut {
            let pause = self.observed.pause_handle().unwrap();
            let mut pcm = Sink {
                first: self.observed.system.audio_position(),
                frames: Vec::new(),
            };
            self.observed.run_frame_parts(
                top_host_api::RunControl {
                    audio: false,
                    ..RUN
                },
                &mut FrameOutputs {
                    video: VideoOut::None,
                    audio: &mut pcm,
                    effects: &mut Effects,
                },
                |_, target| {
                    if cut.edge < target.edge {
                        pause.request();
                    }
                    cut
                },
            );
        }
        let actual = self
            .debug
            .observation()
            .unwrap()
            .latest
            .map_or(&[][..], |p| &p.records);
        let reference = self
            .observed
            .observation()
            .unwrap()
            .latest
            .map_or(&[][..], |p| &p.records);
        assert_eq!(actual.len(), reference.len(), "record count at {cut:?}");
        for (a, b) in actual.iter().zip(reference) {
            assert_eq!(a, b, "retained fact at {cut:?}");
        }
        if finalized {
            assert_eq!(actual.len(), expected.records.len());
            for (a, b) in actual.iter().zip(&expected.records) {
                assert_eq!(a, b, "uninterrupted field at {cut:?}");
            }
        }
    }

    fn check_rules(&mut self, from: u64, cut: u64, reason: Option<&StopReason>) {
        for stop in reason.map_or(&[][..], |reason| &reason.stops) {
            let edge = stop.at.edge;
            if stop.detail == StopDetail::FieldEnd {
                let (id, unit, ..) = self.step.take().expect("only the field step ends a field");
                assert_eq!((stop.rule_id, unit), (id, StepUnit::Field));
                assert_eq!((edge, stop.pending), (cut, false));
                self.seen[6] += 1;
                continue;
            }
            let master = usize::from(stop.source == Z80);
            assert!(stop.source == M68K || stop.source == Z80);
            assert!(cut == edge || cut == edge + 1);
            // Only a start can still be due at the cut. A retirement or a
            // handler entry has happened, with or without a commit on its edge.
            let start = matches!(stop.detail, StopDetail::Instruction { .. });
            assert_eq!(stop.pending, start && cut == edge, "{stop:?} at {cut}");
            let location = stop.location.as_ref().unwrap();
            match stop.detail {
                StopDetail::Instruction { pc } => {
                    assert_eq!(self.rules[&stop.rule_id], (master, pc));
                    assert!(self.trace.starts[master].contains(&(edge, pc)));
                    assert!(self.reported.insert((stop.rule_id, edge)), "reported twice");
                    assert_eq!(location.pc, pc);
                    if stop.pending {
                        // The instruction before a start that is still due has retired.
                        self.floor[master] = edge + 1;
                    }
                    self.seen[master] += 1;
                }
                StopDetail::Step(unit) => {
                    let (id, armed, at, shown) = self.step.take().expect("an armed step");
                    assert_eq!((stop.rule_id, unit), (id, armed));
                    // No retirement is reported twice and none is skipped. One
                    // on the arming cut is this step's if its instruction was
                    // still committing there, and the previous step's if not.
                    let first = self.trace.next_end(master, at.max(self.floor[master]));
                    let second = (first == at).then(|| self.trace.next_end(master, at + 1));
                    assert!(edge == first || Some(edge) == second, "one instruction");
                    // Q54 names the instruction that actually retired, on either
                    // CPU, including the idle clocks after its final bus cycle.
                    if let Some(shown) = shown {
                        let starts = &self.trace.starts[master];
                        let retired = starts[starts.partition_point(|&(at, _)| at < edge) - 1];
                        assert_eq!(
                            shown, retired.1,
                            "CPU {master}, armed at {at}, retired at {edge}"
                        );
                    }
                    self.floor[master] = edge + 1;
                    // An interrupt accepted on the retirement edge is reported
                    // as activity, and the location is the PC it interrupts.
                    let next = self.trace.next_start(master, edge);
                    if location.pc != next {
                        assert_eq!(next, [self.program.handler, SOUND_HANDLER][master]);
                        assert!(stop.activity.as_ref().is_none_or(|a| a.interrupt_accepted));
                    }
                    self.seen[2 + master] += 1;
                }
                StopDetail::HandlerEntry { pc, accepted_at } => {
                    let (id, ..) = self.step.take().expect("an armed step");
                    assert_eq!(stop.rule_id, id);
                    let handler = [self.program.handler, SOUND_HANDLER][master];
                    assert_eq!((pc, location.pc), (handler, handler));
                    assert!(accepted_at.is_some_and(|at| at.edge < edge));
                    assert_eq!(self.trace.next_start(master, edge), handler);
                    self.floor[master] = edge + 1;
                    self.seen[4 + master] += 1;
                }
                _ => panic!("unexpected stop {stop:?}"),
            }
            // The bytes are the whole instruction at that address.
            let image = [&self.program.rom[..], &self.program.sound[..]][master];
            let start = location.pc as usize;
            let end = start + location.bytes.len();
            assert!(location.complete && !location.bytes.is_empty());
            assert_eq!(location.bytes, image[start..end]);
            assert!(self.boundaries[master].contains(&location.pc));
            assert!(self.boundaries[master].contains(&u32::try_from(end).unwrap()));
            let space = [M68K_SPACE, Z80_SPACE][master];
            let mut read = vec![0; location.bytes.len()];
            self.debug
                .peek(space, location.pc.into(), &mut read)
                .unwrap();
            assert_eq!(read, location.bytes);
        }
        for (&id, &(master, pc)) in &self.rules {
            let starts = &self.trace.starts[master];
            let first = starts.partition_point(|&(at, _)| at < from);
            for &(at, start) in &starts[first..] {
                if at + 1 >= cut {
                    break;
                }
                assert!(
                    start != pc || self.reported.contains(&(id, at)),
                    "rule {id} missed ${pc:X} at {at}, running {from}..{cut}"
                );
            }
        }
    }

    fn arm(&mut self, master: usize) {
        let unit = StepUnit::Instruction {
            master: [M68K, Z80][master],
        };
        let source = [M68K, Z80][master];
        let shown = self.debug.location(source).ok().map(|l| l.pc);
        // The Z80 always has an instruction to name here: no File made by
        // an older revision is loaded, and its reset leaves the PC at 0.
        assert!(master == 0 || shown.is_some(), "no Z80 location");
        if let Some(pc) = shown {
            let registers = self.debug.registers(source).unwrap();
            let raw = registers.iter().find(|r| r.name == "PC").unwrap();
            self.seen[8 + master] += usize::from(raw.value != u64::from(pc));
        }
        let cut = self.debug.cut().edge;
        self.step = Some((self.debug.step(unit).unwrap(), unit, cut, shown));
    }

    fn command(&mut self, rng: &mut Rng) {
        let cut = self.debug.cut().edge;
        match rng.below(16) {
            0..=2 if self.rules.len() < 3 => {
                let master = usize::try_from(rng.below(2)).unwrap();
                // Mostly the loops, sometimes the boot code or nothing at all.
                let pc = if rng.below(8) == 0 {
                    0x00ab_cdee & [0xff_ffff, 0xffff][master]
                } else {
                    let starts = &self.trace.starts[master];
                    let tail = usize::try_from(rng.below(64)).unwrap();
                    starts[starts.len() - 1 - tail].1
                };
                let id = self
                    .debug
                    .set_rule(Rule {
                        source: [M68K, Z80][master],
                        selector: RuleSelector::Instruction { pc },
                    })
                    .unwrap();
                self.rules.insert(id, (master, pc));
            }
            3..=5 if !self.rules.is_empty() => {
                let nth = usize::try_from(rng.below(self.rules.len() as u64)).unwrap();
                let id = *self.rules.keys().nth(nth).unwrap();
                self.debug.clear_rule(id).unwrap();
                self.rules.remove(&id);
            }
            6..=9 => self.arm(usize::try_from(rng.below(2)).unwrap()),
            10 => {
                self.step = Some((
                    self.debug.step(StepUnit::Field).unwrap(),
                    StepUnit::Field,
                    cut,
                    None,
                ));
            }
            11 => {
                // Reads change nothing: the next cut is compared with Play.
                let mut bytes = [0; 8];
                let _ = self.debug.peek(M68K_SPACE, 0x00ff_00f8, &mut bytes);
                let _ = self.debug.peek(Z80_SPACE, 0x0ffc, &mut bytes);
                assert_eq!(
                    self.debug.registers(M68K).unwrap().len(),
                    22 + usize::from(self.debug.location(M68K).is_ok())
                );
                assert_eq!(self.debug.registers(Z80).unwrap().len(), 19);
                assert_eq!(self.debug.pause().unwrap().edge, cut);
                self.waiting = false;
            }
            12 => {
                // A pause asked for between runs is admitted with no progress.
                self.debug.pause_handle().unwrap().request();
                self.waiting = true;
                self.run(None);
                assert_eq!(self.debug.cut().edge, cut);
                // One that the driver acknowledges itself stops no later run.
                self.debug.pause_handle().unwrap().request();
                assert_eq!(self.debug.pause().unwrap().edge, cut);
            }
            13 | 14 => {
                // Stop a little before a CPU takes the vertical interrupt,
                // then step it into the handler.
                let master = usize::try_from(rng.below(2)).unwrap();
                let handler = [self.program.handler, SOUND_HANDLER][master];
                let entry = self.trace.starts[master]
                    .iter()
                    .find(|&&(at, pc)| pc == handler && at > cut + 2_000)
                    .map(|&(at, _)| at);
                if let Some(entry) =
                    entry.filter(|&at| at < self.whole.fields[self.done].info.end.edge)
                {
                    self.run(Some(entry - cut - 1 - rng.below(1_500)));
                    let entered = self.seen[4 + master];
                    for _ in 0..24 {
                        if self.seen[4 + master] != entered || self.debug.cut().edge > entry {
                            break;
                        }
                        self.arm(master);
                        self.run(None);
                    }
                    return;
                }
            }
            _ => {}
        }
        // Half of the runs are cut after an irregular first part, and nearly
        // every run that nothing else would stop: a whole field per command
        // would leave few cuts to compare.
        let idle = self.rules.is_empty() && self.step.is_none();
        let part = (rng.below(if idle { 8 } else { 2 }) != 1).then(|| {
            let bits = 4 + rng.below(13);
            1 + rng.below(1 << bits)
        });
        self.run(part);
    }
}

#[test]
fn erasing_debugger_commands_leaves_every_cut_and_every_field_unchanged() {
    // TOP_DEBUG_SEEDS widens the campaign; the default is sized for the gate.
    let seeds = env::var("TOP_DEBUG_SEEDS").map_or(3, |n| n.parse().unwrap());
    let program = program();
    let mut stops = 0;
    let mut seen = [0; 10];
    for pal in [false, true] {
        let board = Board {
            pal,
            ..Board::EARLY_NTSC
        };
        let whole = Uninterrupted::run(board, &program.rom);
        // A stop at the last edge still names the instruction that follows.
        let end = whole.fields[FIELDS - 1].info.end.edge;
        let trace = Trace::record(board, &program.rom, end + 100_000);
        for seed in 0..seeds {
            let mut harness = Harness::new(&program, &trace, &whole, board);
            let mut rng = Rng(seed * 2 + u64::from(pal));
            for _ in 0..60 {
                if harness.done == FIELDS {
                    break;
                }
                harness.command(&mut rng);
            }
            // Finish in Play, or armed with a rule that never matches.
            for id in core::mem::take(&mut harness.rules).into_keys() {
                harness.debug.clear_rule(id).unwrap();
            }
            if let Some((id, ..)) = harness.step.take() {
                harness.debug.clear_rule(id).unwrap();
            }
            if seed % 2 == 1 {
                let never = Rule {
                    source: M68K,
                    selector: RuleSelector::Instruction { pc: 0x00ab_cdee },
                };
                harness.debug.set_rule(never).unwrap();
            }
            while harness.done < FIELDS {
                harness.run(None);
            }
            assert_eq!(harness.debug.cut().edge, end);
            stops += harness.stops;
            for (total, kind) in seen.iter_mut().zip(harness.seen) {
                *total += kind;
            }
        }
    }
    // The sequences really stop inside fields, many times each.
    assert!(stops as u64 >= 30 * 2 * seeds, "{stops} stops");
    // The 68000's idle clocks are rare at these sizes (22 in 2,330 steps):
    // the forward-attachment test pins that case at a known cut.
    let required = seen.iter().enumerate().filter(|(i, _)| *i != 8);
    assert!(required.clone().all(|(_, &kind)| kind != 0), "{seen:?}");
    std::println!("{stops} stops: {seen:?}");
}
