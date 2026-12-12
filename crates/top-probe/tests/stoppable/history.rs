// SPDX-License-Identifier: MPL-2.0
//! Review gates for reference 264 (ADR-0013 §3, clarification of 2026-12-03).
use super::*;

/// Both CPUs run mixed-length instructions and take the vertical interrupt.
fn busy_rom() -> Vec<u8> {
    let mut rom = header();
    let mut sound = [0; 0x3c];
    // LD A,$10 / IM 1 / LD SP,$2000 / EI
    // loop: INC A / LD ($1000),A / LD HL,$1000 / INC (HL) / JR loop
    sound[..0x12].copy_from_slice(&[
        0x3e, 0x10, 0xed, 0x56, 0x31, 0x00, 0x20, 0xfb, 0x3c, 0x32, 0x00, 0x10, 0x21, 0x00, 0x10,
        0x34, 0x18, 0xf6,
    ]);
    sound[0x38..].copy_from_slice(&[0x3c, 0xfb, 0xed, 0x4d]); // INC A / EI / RETI
    sound_boot(&mut rom, &sound);
    write(&mut rom, 0xc0_0004, 0x8164, true);
    // MOVE #$2000,SR / MOVEA.L #$ff0100,A0
    emit(&mut rom, &[0x46fc, 0x2000, 0x207c, 0x00ff, 0x0100]);
    let top = rom.len();
    // BTST #8,D0 / MOVEQ #1,D0 / MULU D0,D1 / ASL.L #7,D2 / MOVE.L D0,-(SP) /
    // MOVE.L (SP)+,D3 / MOVE.B -(A0),D1 / ADDQ.L #1,A0 / NOP
    emit(
        &mut rom,
        &[
            0x0800, 8, 0x7001, 0xc2c0, 0xef82, 0x2f00, 0x261f, 0x1220, 0x5288, 0x4e71,
        ],
    );
    // BRA.S back to `top`: an eight-bit displacement from the extension PC.
    let back = u8::try_from(rom.len() + 2 - top).unwrap().wrapping_neg();
    emit(&mut rom, &[0x6000 | u16::from(back)]);
    let handler = u32::try_from(rom.len()).unwrap();
    emit(&mut rom, &[0x5285, 0x4e73]); // ADDQ.L #1,D5 / RTE
    rom[0x78..0x7c].copy_from_slice(&handler.to_be_bytes());
    rom
}

fn first<T>(log: &Recorder, pick: impl Fn(ProbeEvent) -> Option<T>) -> T {
    log.probes
        .iter()
        .find_map(|&(event, _)| pick(event))
        .expect("authored event")
}

struct Session {
    md: System<Md>,
    work: Workspace,
    base: Slot<top_core::MdMachine>,
    from: u64,
}

impl Session {
    fn new(rom: &[u8], id: u64, from: u64) -> Self {
        let mut md = machine(Board::EARLY_NTSC, rom, id);
        let mut work = Workspace::new(&md);
        work.play(&mut md, from);
        let mut base = md.slot();
        md.save(&mut base).unwrap();
        Self {
            md,
            work,
            base,
            from,
        }
    }

    fn rewind(&mut self) {
        self.md.load(&mut self.base).unwrap();
    }

    fn armed(&mut self, exec: &mut Inspect<MdDebug>, to: u64) {
        assert_eq!(
            self.work.run(&mut self.md, exec, to),
            RunOutcome::Reached(Time::md(to))
        );
    }
}

fn debugger() -> Inspect<MdDebug> {
    let mut exec = Inspect::trace(MdDebug::default(), TableKind::Fast);
    exec.stopping = true;
    exec
}

type Report = (u64, Vec<StopRequest<MdDebugReason>>);

/// The prefix to `cut` in each kind of session, then a step armed there.
fn step_after(s: &mut Session, kind: u8, cut: u64, master: MasterSlot, end: u64) -> Report {
    s.rewind();
    let mut exec = debugger();
    // The interior cut of a split prefix moves with the cut under test.
    let split = s.from + 1 + (cut.wrapping_mul(2_654_435_761) >> 7) % (cut - s.from);
    match kind {
        // One Play call.
        0 => s.work.play(&mut s.md, cut),
        // Two Play calls.
        1 => {
            s.work.play(&mut s.md, split);
            s.work.play(&mut s.md, cut);
        }
        // One armed call whose rule cannot match.
        2 => {
            exec.break_on_pc(90, master, 0xffff_fffe);
            s.armed(&mut exec, cut);
        }
        // Armed calls at irregular cuts.
        3 => {
            exec.break_on_pc(90, master, 0xffff_fffe);
            let mut seed = u32::try_from(cut).unwrap() ^ 0x9e37_79b9;
            while s.md.cut().edge < cut {
                seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                let to = (s.md.cut().edge + 1 + u64::from(seed % 700)).min(cut);
                s.armed(&mut exec, to);
            }
        }
        // A trace-only observer, then a new debugger.
        4 => {
            let mut trace = Inspect::trace(MdDebug::default(), TableKind::Fast);
            assert_eq!(
                s.md.run_with_sinks(
                    &mut trace,
                    Time::md(cut),
                    &mut s.work.recovery,
                    &mut s.work.video,
                    &mut s.work.audio
                ),
                RunOutcome::Reached(Time::md(cut))
            );
        }
        // Steps of the other CPU up to the cut, then Play for the rest.
        _ => {
            let other = if master == MasterSlot::M68000 {
                MasterSlot::Z80
            } else {
                MasterSlot::M68000
            };
            exec.step_instruction(91, other);
            while s.md.cut().edge < split {
                let _ = s.work.run(&mut s.md, &mut exec, split);
            }
            exec.clear_rule(91);
            if s.md.cut().edge < cut {
                s.armed(&mut exec, cut);
            }
        }
    }
    assert_eq!(s.md.cut().edge, cut);
    exec.step_instruction(7, master);
    stopped(s.work.run(&mut s.md, &mut exec, end))
}

/// reference 264, defect 2. A step report is a function of the cut, the rules and the
/// accepted execution: the kind of calls that reached the cut cannot move it.
#[test]
fn a_step_report_does_not_depend_on_how_the_session_reached_the_cut() {
    let rom = busy_rom();
    let mut oracle = machine(Board::EARLY_NTSC, &rom, 1);
    let log = trace(&mut oracle, 3 * 3420 * 226, TableKind::Fast);
    let accepted = [0, 1].map(|cpu| {
        first(&log, |event| match event {
            ProbeEvent::Accept {
                master,
                kind: InputKind::Interrupt,
                at,
            } if master == cpu => Some(at),
            _ => None,
        })
    });
    let running = first(&log, |event| match event {
        ProbeEvent::Insn {
            master: 1,
            pc: 8,
            at,
        } => Some(at),
        _ => None,
    });
    // Every tick of a window takes minutes unoptimized. The stride is coprime
    // to both CPU clock dividers; `TOP_STEP_HISTORY_STRIDE=1` runs them all.
    let stride = std::env::var("TOP_STEP_HISTORY_STRIDE")
        .ok()
        .map_or(53, |text| text.parse::<usize>().unwrap());
    let windows = [
        (running + 4000, 3000),
        (accepted[0].min(accepted[1]) - 600, 3600),
    ];
    for (from, length) in windows {
        let end = from + length + 4000;
        let mut sessions: Vec<_> = (0..6).map(|id| Session::new(&rom, 10 + id, from)).collect();
        for master in [MasterSlot::M68000, MasterSlot::Z80] {
            // The reference session keeps the step armed from the start.
            let mut reference = Session::new(&rom, 20, from);
            reference.rewind();
            let mut exec = debugger();
            exec.step_instruction(7, master);
            let mut expected: Vec<(Report, StateHash)> = Vec::new();
            while reference.md.cut().edge < end - 1000 {
                let report = stopped(reference.work.run(&mut reference.md, &mut exec, end));
                expected.push((report, hash(&mut reference.md)));
            }
            let (mut kinds, mut carried) = ([0; 6], 0);
            for cut in (from + 1..from + length).step_by(stride) {
                let (want, state) = expected
                    .iter()
                    .find(|((stop, _), _)| *stop > cut)
                    .expect("a later boundary");
                // The boundary was announced before the cut: only the kept
                // receipt can report it.
                carried += u32::from(want.1[0].at.edge > cut && want.0 == want.1[0].at.edge);
                for (kind, session) in (0..).zip(&mut sessions) {
                    let got = step_after(session, kind, cut, master, end);
                    assert_eq!(&got, want, "{master:?} from {cut}, prefix {kind}");
                    assert_eq!(hash(&mut session.md), *state, "{master:?} from {cut}");
                    kinds[usize::from(kind)] += 1;
                }
            }
            assert!(kinds.iter().all(|&count| count > 20), "{kinds:?}");
            assert!(carried > 0, "no cut fell between a commit and its boundary");
        }
    }
}

/// Rule 1 moves a probe only past its own CPU's commit, and probes that
/// share the resulting cut are still ordered by rank. CPU edges lie on a
/// three-tick grid, so two CPUs meet at T+1 only when both committed at T.
#[test]
fn starts_after_both_commits_tie_at_the_successor_in_rank_order() {
    const END: u64 = 300_000;
    // The Z80 loop takes an odd number of clocks, so its starts drift across
    // the 68000's: INC A / LD ($1000),A / JR back. The JR starts on the edge
    // where the store commits.
    let mut rom = header();
    sound_boot(&mut rom, &[0x3c, 0x32, 0x00, 0x10, 0x18, 0xfa]);
    emit(&mut rom, &[0x7001, 0x60fc]);
    for reverse_priority in [false, true] {
        let board = Board {
            reverse_priority,
            ..Board::EARLY_NTSC
        };
        let mut exact = machine(board, &rom, 1);
        let log = trace(&mut exact, END, TableKind::Exact);
        let (at, main, sound) = log
            .probes
            .iter()
            .find_map(|&(main, _)| {
                let ProbeEvent::Insn { master: 0, at, .. } = main else {
                    return None;
                };
                let sound = ProbeEvent::Insn {
                    master: 1,
                    pc: 4,
                    at,
                };
                (at > 20_000 && log.probes.contains(&(sound, false))).then_some((at, main, sound))
            })
            .expect("the authored loops eventually start together");
        let (mut md, mut play) = (machine(board, &rom, 2), machine(board, &rom, 3));
        let mut work = Workspace::new(&md);
        let mut exec = Inspect::trace(Recorder::default(), TableKind::Fast);
        exec.stopping = true;
        exec.obs.rules.extend([(sound, 4), (main, 9), (main, 1)]);
        let (cut, stops) = stopped(work.run(&mut md, &mut exec, END));
        assert_eq!(cut, at + 1);
        let ids: Vec<_> = stops.iter().map(|stop| stop.rule_id).collect();
        assert_eq!(
            ids,
            if reverse_priority {
                [4, 1, 9]
            } else {
                [1, 9, 4]
            }
        );
        for stop in &stops {
            assert!(!stop.pending);
            assert_eq!(stop.at, Time::md(at));
            // Each report is the CPU's own: the Z80 has its opcode fetch in
            // flight, and BRA.S begins with an internal step.
            let issued = stop.activity.as_ref().unwrap().access;
            if stop.rule_id == 4 {
                let fetch = issued.unwrap();
                assert_eq!((fetch.address, fetch.pending), (4, true));
            } else {
                assert_eq!(issued, None);
            }
        }
        assert_eq!(md.sound_ram()[0x1000], md.sound_registers().a);
        Workspace::new(&play).play(&mut play, cut);
        assert_eq!(hash(&mut md), hash(&mut play));
        // Neither start is still due: a continue does not report them again.
        exec.resume.replace(&stops);
        let mark = exec.obs.probes.len();
        assert_eq!(
            work.run(&mut md, &mut exec, cut + 2),
            RunOutcome::Reached(Time::md(cut + 2))
        );
        assert!(
            exec.obs.probes[mark..]
                .iter()
                .all(|&(event, _)| event != main && event != sound)
        );
    }
}

/// The clarification's remaining 68000 examples: the first phase of
/// `ADDX -(A0),-(A1)` and an interrupt taken at the retirement edge.
#[test]
fn the_edge_report_shows_addx_predecrement_and_interrupt_acceptance() {
    // MOVEA.L #$ff0100,A0 / MOVEA.L #$ff0200,A1 / NOP / ADDX.B -(A0),-(A1)
    let mut rom = header();
    emit(
        &mut rom,
        &[
            0x207c, 0x00ff, 0x0100, 0x227c, 0x00ff, 0x0200, 0x4e71, 0xd308, 0x60fe,
        ],
    );
    let mut md = machine(Board::EARLY_NTSC, &rom, 1);
    let mut play = machine(Board::EARLY_NTSC, &rom, 2);
    let mut work = Workspace::new(&md);
    let mut exec = debugger();
    exec.break_on_pc(1, MasterSlot::M68000, 0x10e);
    let (cut, hits) = stopped(work.run(&mut md, &mut exec, 12_000));
    assert_eq!(cut, hits[0].at.edge + 1);
    assert!(!hits[0].pending);
    assert_eq!(
        hits[0].activity.as_ref().unwrap().address_registers,
        [top_core::RegisterChange {
            register: top_core::AddressRegister::Main(0),
            before: 0x00ff_0100,
            after: 0x00ff_00ff
        }]
    );
    let registers = md.main_registers();
    assert_eq!(registers.a[..2], [0x00ff_00ff, 0x00ff_0200]);
    Workspace::new(&play).play(&mut play, cut);
    assert_eq!(hash(&mut md), hash(&mut play));

    // MOVE #$2000,SR / BRA self, with the vertical interrupt enabled.
    let mut rom = header();
    rom[0x78..0x7c].copy_from_slice(&0x0000_0110_u32.to_be_bytes());
    write(&mut rom, 0xc0_0004, 0x8164, true);
    emit(&mut rom, &[0x46fc, 0x2000, 0x60fe, 0x4e71, 0x7042, 0x4e73]);
    let build = |id| machine(Board::EARLY_NTSC, &rom, id);
    let mut reference = build(1);
    let log = trace(&mut reference, 3 * 3420 * 226, TableKind::Fast);
    let accepted = first(&log, |event| match event {
        ProbeEvent::Accept {
            master: 0,
            kind: InputKind::Interrupt,
            at,
        } => Some(at),
        _ => None,
    });
    let retirement = ProbeEvent::InsnEnd {
        master: 0,
        at: accepted,
    };
    assert!(log.probes.contains(&(retirement, false)));
    let (mut md, mut play) = (build(2), build(3));
    let mut work = Workspace::new(&md);
    work.play(&mut md, accepted - 500);
    let mut exec = Inspect::trace(Recorder::default(), TableKind::Fast);
    exec.stopping = true;
    exec.obs.rules.push((retirement, 5));
    let (cut, hits) = stopped(work.run(&mut md, &mut exec, accepted + 500));
    assert_eq!(cut, accepted + 1);
    assert!(!hits[0].pending);
    let activity = hits[0].activity.as_ref().unwrap();
    assert!(activity.interrupt_accepted);
    assert_eq!(activity.exception_vector, None);
    Workspace::new(&play).play(&mut play, cut);
    assert_eq!(hash(&mut md), hash(&mut play));
}
