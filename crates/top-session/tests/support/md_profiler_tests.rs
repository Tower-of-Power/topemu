// SPDX-License-Identifier: MPL-2.0
use super::{fixture, *};
use crate::{M68K, Z80};
use top_host_api::{
    CdlConfig, DebugError, Probe, ProfileAddress, ProfileCost, ProfileCpu, ProfileFunction, Rule,
    RuleSelector,
};

fn program() -> Vec<u8> {
    let mut sound = vec![
        0x31, 0xf0, 0x1f, // LD SP,$1FF0
        0xaf, // XOR A
        0xc4, 0x30, 0, // CALL NZ,$0030 (untaken)
        0xcc, 0x30, 0, // CALL Z,$0030 (taken)
        0xcd, 0, 0x83, // CALL $8300 in bank 0
        0x3e, 1, 0x32, 0, 0x60, // Shift in one set bit.
        0xaf, 0x06, 8, // XOR A; LD B,8
        0x32, 0, 0x60, 0x10, 0xfb, // Shift in eight clear bits, selecting bank 1.
        0xcd, 0, 0x83, // CALL $8300 in bank 1
        0x76, // HALT
    ];
    sound.resize(0x30, 0);
    sound.extend([0, 0xc0, 0xc8]); // NOP; RET NZ (untaken); RET Z

    let mut rom = fixture::header();
    rom[0x80..0x84].copy_from_slice(&0x420_u32.to_be_bytes()); // TRAP #0 vector
    fixture::sound_boot(&mut rom, &sound);
    fixture::emit(&mut rom, &[0x4eb9, 0, 0x0400, 0x4e72, 0x2700]); // JSR; STOP
    assert!(rom.len() <= 0x300);
    rom.resize(0x300, 0);
    rom.extend([0, 0xc9]); // Z80 bank 0: NOP; RET
    rom.resize(0x400, 0);
    // BSR.S $408; TRAP #0; RTS; NOP; NOP; RTS
    fixture::emit(&mut rom, &[0x6106, 0x4e40, 0x4e75, 0x4e71, 0x4e71, 0x4e75]);
    rom.resize(0x420, 0);
    fixture::emit(&mut rom, &[0x4e71, 0x4e73]); // TRAP handler: NOP; RTE
    rom.resize(0x8300, 0);
    rom.extend([0, 0xc9]); // Z80 bank 1: NOP; RET
    rom
}

fn new_session(rom: &[u8], id: u64) -> NativeSession<Md> {
    let mut session = NativeSession::new(fixture::machine(Board::EARLY_NTSC, rom, id));
    session
        .symbols()
        .add_map(
            "profile.map",
            "m68k 100 boot\nm68k 400 main_sub\nm68k 408 leaf\nm68k 420 trap\n\
         m68k 300 bank_zero\nm68k 8300 bank_one\nz80 0 sound_boot\nz80 30 local_sub",
        )
        .unwrap();
    session
}

fn run(session: &mut NativeSession<Md>, audio: &mut Sink, phase: ExecutionPhase) -> RunOutcome {
    session.run_frame(
        RunControl {
            phase,
            audio: phase == ExecutionPhase::Retained,
            ..RUN
        },
        &mut FrameOutputs {
            video: VideoOut::None,
            audio,
            effects: &mut Effects,
        },
    )
}

fn sink() -> Sink {
    Sink {
        first: 0,
        frames: Vec::new(),
    }
}

fn hash(session: &mut NativeSession<Md>) -> top_core::StateHash {
    let (mut scratch, mut cache) = session.system.hash_tools();
    session.system.state_hash(&mut scratch, &mut cache).unwrap()
}

fn function<'a>(cpu: &'a ProfileCpu, name: &str, executions: u64) -> &'a ProfileFunction {
    let row = cpu
        .functions
        .iter()
        .find(|row| row.symbol.as_deref() == Some(name))
        .unwrap();
    assert_eq!(row.self_cost.executions, executions, "{row:?}");
    assert_eq!(row.entries, 1, "{row:?}");
    assert_eq!(row.approximate_self, ProfileCost::default(), "{row:?}");
    row
}

fn pc(cpu: &ProfileCpu, pc: u32, bank: Option<u16>) -> ProfileCost {
    cpu.pcs
        .iter()
        .find(|row| {
            row.address
                == (ProfileAddress {
                    context: None,
                    pc,
                    bank,
                })
        })
        .unwrap()
        .cost
}

#[test]
fn md_profiler_attributes_calls_returns_exceptions_symbols_and_bank_timing() {
    let mut session = new_session(&program(), 1);
    assert_eq!(session.md_profiler_enabled(), Some(false));
    assert_eq!(session.md_profiler_view(), Err(DebugError::Unavailable));
    session.set_md_profiler(true).unwrap();
    let mut audio = sink();
    assert_eq!(
        run(&mut session, &mut audio, ExecutionPhase::Retained),
        RunOutcome::FrameDone
    );
    let view = session.md_profiler_view().unwrap();
    let main = function(&view.m68k, "main_sub", 3);
    let leaf = function(&view.m68k, "leaf", 2);
    let trap = function(&view.m68k, "trap", 2);
    assert_eq!(main.inclusive_cost.executions, 7);
    assert_eq!(
        main.inclusive_cost.ticks,
        main.self_cost.ticks + leaf.self_cost.ticks + trap.self_cost.ticks
    );
    assert_eq!(
        leaf.self_cost.ticks,
        pc(&view.m68k, 0x408, None).ticks + pc(&view.m68k, 0x40a, None).ticks
    );
    assert_eq!(
        pc(&view.m68k, 0x408, None),
        ProfileCost {
            executions: 1,
            ticks: 4 * 21,
        }
    );
    assert_eq!(
        pc(&view.m68k, 0x40a, None),
        ProfileCost {
            executions: 1,
            ticks: 16 * 21,
        }
    );
    assert_eq!(view.m68k.loss.stack_discontinuities, 0);

    let local = function(&view.z80, "local_sub", 3);
    assert_eq!(local.self_cost.ticks, 20 * 45); // 4 T + 5 T + 11 T in private RAM.
    assert_eq!(
        pc(&view.z80, 0x30, None),
        ProfileCost {
            executions: 1,
            ticks: 4 * 45
        }
    );
    for (bank, name) in [(0, "bank_zero"), (1, "bank_one")] {
        let row = function(&view.z80, name, 2);
        assert_eq!(
            row.entry,
            ProfileAddress {
                context: None,
                pc: 0x8300,
                bank: Some(bank)
            }
        );
        assert_eq!(
            row.self_cost.ticks,
            pc(&view.z80, 0x8300, Some(bank)).ticks + pc(&view.z80, 0x8301, Some(bank)).ticks
        );
    }
    assert_eq!(view.z80.loss.stack_discontinuities, 0);

    let halted = (view.m68k.total, view.z80.total);
    assert_eq!(
        run(&mut session, &mut audio, ExecutionPhase::Retained),
        RunOutcome::FrameDone
    );
    let view = session.md_profiler_view().unwrap();
    assert_eq!((view.m68k.total, view.z80.total), halted);
}

#[test]
fn md_profiler_replay_and_composed_capture_match_unarmed_and_play() {
    let rom = program();
    let mut play = new_session(&rom, 1);
    let mut direct = new_session(&rom, 2);
    let mut stopped = new_session(&rom, 3);
    direct.set_md_profiler(true).unwrap();
    stopped.set_md_profiler(true).unwrap();
    stopped.set_last_writer_tracking(true).unwrap();
    stopped.set_bus_irq_telemetry(true).unwrap();
    stopped.set_cdl_logging(Some(CdlConfig::default())).unwrap();
    stopped.attach_observation(1).unwrap();
    let mut rules = [(Z80, 0x30), (M68K, 0x408)]
        .map(|(source, pc)| {
            stopped
                .set_rule(Rule {
                    source,
                    selector: RuleSelector::Instruction { pc },
                })
                .unwrap()
        })
        .to_vec();
    let mut stopped_audio = sink();
    loop {
        match run(&mut stopped, &mut stopped_audio, ExecutionPhase::Retained) {
            RunOutcome::FrameDone => break,
            RunOutcome::Stopped(reason) => {
                assert!(
                    !reason.stops.is_empty() && reason.device_errors.is_empty(),
                    "{reason:?}"
                );
                for stop in reason.stops {
                    stopped.clear_rule(stop.rule_id).unwrap();
                    rules.retain(|rule| *rule != stop.rule_id);
                }
            }
        }
    }
    assert!(rules.is_empty());
    let mut direct_audio = sink();
    let mut play_audio = sink();
    assert_eq!(
        run(&mut direct, &mut direct_audio, ExecutionPhase::Retained),
        RunOutcome::FrameDone
    );
    assert_eq!(
        run(&mut play, &mut play_audio, ExecutionPhase::Retained),
        RunOutcome::FrameDone
    );
    assert_eq!(stopped.md_profiler_view(), direct.md_profiler_view());
    assert_eq!(stopped.digests(), direct.digests());
    assert_eq!(play.digests(), direct.digests());
    assert_eq!(hash(&mut play), hash(&mut direct));
    assert_eq!(hash(&mut stopped), hash(&mut direct));
    assert_eq!(stopped_audio.frames, direct_audio.frames);
    assert_eq!(play_audio.frames, direct_audio.frames);
}

#[test]
fn md_profiler_excludes_speculation_and_resets_on_rewind_and_integrity() {
    let rom = program();
    let mut session = new_session(&rom, 1);
    session.set_md_profiler(true).unwrap();
    session.configure_rewind(16 * 1024 * 1024, 1);
    session.capture_rewind().unwrap();
    let initial = session.md_profiler_view().unwrap();
    assert_eq!(
        run(&mut session, &mut sink(), ExecutionPhase::Speculative),
        RunOutcome::FrameDone
    );
    assert_eq!(session.md_profiler_view(), Ok(initial.clone()));

    let mut audio = Sink {
        first: session.system.audio_position(),
        frames: Vec::new(),
    };
    assert_eq!(
        run(&mut session, &mut audio, ExecutionPhase::Retained),
        RunOutcome::FrameDone
    );
    let after_gap = session.md_profiler_view().unwrap();
    assert_eq!(after_gap.gaps, 1);
    assert_eq!(after_gap.m68k.total, ProfileCost::default());
    assert_eq!(after_gap.z80.total, ProfileCost::default());

    session.rewind(1).unwrap();
    let after_rewind = session.md_profiler_view().unwrap();
    assert_eq!(after_rewind.epoch, initial.epoch + 1);
    assert_eq!(after_rewind.gaps, 0);
    let mut audio = sink();
    assert_eq!(
        run(&mut session, &mut audio, ExecutionPhase::Retained),
        RunOutcome::FrameDone
    );
    let before_reset = session.md_profiler_view().unwrap();
    session.reset(ResetKind::Soft).unwrap();
    assert_eq!(
        run(&mut session, &mut audio, ExecutionPhase::Retained),
        RunOutcome::FrameDone
    );
    let after_reset = session.md_profiler_view().unwrap();
    assert_eq!(after_reset.epoch, before_reset.epoch);
    assert_eq!(after_reset.m68k.resets, before_reset.m68k.resets + 1);
    assert_eq!(pc(&after_reset.m68k, 0x100, None).executions, 2);

    session.clear_md_profiler().unwrap();
    assert_eq!(session.md_profiler_view().unwrap().epoch, initial.epoch + 2);
    session.set_md_profiler(false).unwrap();
    assert_eq!(session.md_profiler_view(), Err(DebugError::Unavailable));
    session.set_md_profiler(true).unwrap();
    session.set_integrity_mode(true).unwrap();
    assert_eq!(session.md_profiler_enabled(), None);
    assert_eq!(session.set_md_profiler(true), Err(DebugError::Refused));
    assert_eq!(session.md_profiler_view(), Err(DebugError::Refused));
    assert_eq!(session.clear_md_profiler(), Err(DebugError::Refused));
    session.set_integrity_mode(false).unwrap();
    assert_eq!(session.md_profiler_enabled(), Some(false));

    let mut pbc = pbc_battery();
    assert_eq!(pbc.md_profiler_enabled(), None);
    assert_eq!(pbc.set_md_profiler(true), Err(DebugError::Unsupported));
    assert_eq!(pbc.md_profiler_view(), Err(DebugError::Unsupported));
    assert_eq!(pbc.clear_md_profiler(), Err(DebugError::Unsupported));
}

#[test]
fn md_profiler_restores_interrupted_functions_and_ignores_private_prediction() {
    fn record(depth: Option<core::num::NonZeroU8>) -> top_host_api::MdProfilerView {
        let mut sound = vec![
            0x31, 0xf0, 0x1f, // LD SP,$1FF0
            0xed, 0x56, // IM 1
            0xcd, 0x20, 0, // CALL $0020
            0xf3, 0x76, // DI; HALT
        ];
        sound.resize(0x20, 0);
        sound.extend([0xfb, 0x76, 0, 0xc9]); // EI; HALT; NOP; RET
        sound.resize(0x38, 0);
        sound.extend([0xed, 0x4d]); // RETI
        let mut rom = fixture::header();
        rom[0x78..0x7c].copy_from_slice(&0x420_u32.to_be_bytes());
        fixture::write(&mut rom, 0xc0_0004, 0x8164, true);
        fixture::sound_boot(&mut rom, &sound);
        fixture::emit(&mut rom, &[0x4eb9, 0, 0x0400, 0x4e72, 0x2700]); // JSR; STOP
        rom.resize(0x400, 0);
        fixture::emit(&mut rom, &[0x4e72, 0x2000, 0x4e71, 0x4e75]); // STOP; NOP; RTS
        rom.resize(0x420, 0);
        fixture::emit(&mut rom, &[0x4e71, 0x4e73]); // VINT: NOP; RTE
        let mut session = NativeSession::new(fixture::machine(Board::EARLY_NTSC, &rom, 1));
        session
            .symbols()
            .add_map(
                "irq.map",
                "m68k 400 main_sub\nm68k 420 main_vint\nz80 20 sound_sub\nz80 38 z80_vint",
            )
            .unwrap();
        session.set_md_profiler(true).unwrap();
        let mut journal = crate::EffectJournal::default();
        let mut audio = sink();
        for index in 0..3 {
            assert_eq!(
                session.run_native_field(
                    depth,
                    &mut journal,
                    index,
                    RUN,
                    &mut FrameOutputs {
                        video: VideoOut::None,
                        audio: &mut audio,
                        effects: &mut Effects
                    },
                ),
                RunOutcome::FrameDone
            );
        }
        session.md_profiler_view().unwrap()
    }
    let view = record(None);
    assert_eq!(
        function(&view.m68k, "main_sub", 3)
            .inclusive_cost
            .executions,
        5
    );
    function(&view.m68k, "main_vint", 2);
    assert_eq!(
        function(&view.z80, "sound_sub", 4)
            .inclusive_cost
            .executions,
        5
    );
    function(&view.z80, "z80_vint", 1);
    assert_eq!(view.m68k.loss.stack_discontinuities, 0);
    assert_eq!(view.z80.loss.stack_discontinuities, 0);
    assert_eq!(view, record(core::num::NonZeroU8::new(1)));
}
