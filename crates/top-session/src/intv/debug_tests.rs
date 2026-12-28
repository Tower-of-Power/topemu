// SPDX-License-Identifier: MPL-2.0
use alloc::vec;
use core::num::NonZeroU64;

use top_core::intv::{BoardProfile, Firmware, Model, VideoStandard};
use top_host_api::{
    CoreSession, FrameOutputs, IntvSoundLevel, IntvSticWindow, PcmBatch, ResetKind, RunControl,
    RunOutcome, VideoOut,
};

use super::*;
use crate::intv::IntvBoot;

#[path = "cheat_tests.rs"]
mod cheats;

/// Calls a routine that takes a word behind the call, counts in R1 and stores
/// the count at `$0200`. The main loop counts in R2.
fn session() -> IntvSession {
    let main: &[u16] = &[
        0x02be, 0x0300, // $1020: MVII #$0300, R6
        0x0004, 0x0110, 0x0030, // $1022: JSR R5, $1030
        0x0007, // the argument
        0x000a, // $1026: INCR R2
        0x0220, 0x0006, // $1027: B $1022
    ];
    let routine: &[u16] = &[
        0x02ab, // $1030: MVI@ R5, R3
        0x0009, // $1031: INCR R1
        0x0241, 0x0200, // $1032: MVO R1, $0200
        0x00af, // $1034: MOVR R5, R7
        0x0001, // $1035: SDBD
        0x02bc, 0x0034, 0x0012, // $1036: MVII #$1234, R4
        0x0000, // $1039: HLT
    ];
    let mut executive = vec![0; 4096];
    // $1000: B $1020.
    for (at, code) in [
        (0, [0x0200, 0x001e].as_slice()),
        (0x20, main),
        (0x30, routine),
    ] {
        executive[at..at + code.len()].copy_from_slice(code);
    }
    IntvSession::boot(
        IntvBoot {
            profile: BoardProfile {
                model: Model::MasterComponent,
                video: VideoStandard::Ntsc,
                voice: false,
                ecs: false,
            },
            firmware: Firmware {
                executive: executive.into(),
                grom: vec![0x5a; 2048].into(),
                extension: None,
                ecs_rom: None,
            },
            units: crate::intv::Units::default(),
        },
        NonZeroU64::MIN,
    )
    .unwrap()
}

struct Sound(usize);

impl top_host_api::AudioSink for Sound {
    fn push(&mut self, batch: PcmBatch<'_>) {
        self.0 += batch.frames.len();
    }
}

struct NoEffects;

impl top_host_api::EffectSink for NoEffects {
    fn stage(&mut self, _: top_host_api::Effect) {}
}

/// Run and return the stop, if one came, and the number of sound frames.
fn run(session: &mut IntvSession) -> (Option<StopReason>, usize) {
    let mut sound = Sound(0);
    let control = RunControl {
        video: true,
        audio: true,
        audio_never_needed: false,
        phase: top_host_api::ExecutionPhase::Retained,
    };
    let mut out = FrameOutputs {
        video: VideoOut::None,
        audio: &mut sound,
        effects: &mut NoEffects,
    };
    let stop = match session.run_frame(control, &mut out) {
        RunOutcome::FrameDone => None,
        RunOutcome::Stopped(stop) => Some(stop),
    };
    (stop, sound.0)
}

fn stop(session: &mut IntvSession) -> StopReason {
    run(session).0.expect("a stop")
}

fn breakpoint(pc: u32) -> Rule {
    Rule {
        source: CPU,
        selector: RuleSelector::Instruction { pc },
    }
}

fn filter(address: u64, kind: AccessKind) -> AccessFilter {
    AccessFilter {
        space: AccessSpace::Architectural(BUS),
        addresses: address..=address,
        kind,
        lanes: 0,
        phase: AccessPhase::Post,
        value: None,
        status: None,
    }
}

fn watch(access: AccessFilter) -> Rule {
    Rule {
        source: CPU,
        selector: RuleSelector::ConditionalAccess {
            access,
            options: RuleOptions::default(),
        },
    }
}

/// R2 of the main loop and R1 of the routine.
fn counts(session: &IntvSession) -> [u16; 2] {
    let registers = session.machine().cpu().registers();
    [registers.r[2], registers.r[1]]
}

#[test]
fn a_breakpoint_stops_before_the_instruction_each_time() {
    let mut session = session();
    let id = session.set_rule(breakpoint(0x1026)).unwrap();
    for round in 0..3 {
        let reason = stop(&mut session);
        assert!(!reason.field_finalized);
        assert_eq!(reason.stops.len(), 1);
        assert_eq!(reason.stops[0].rule_id, id);
        assert_eq!(
            reason.stops[0].detail,
            StopDetail::Instruction { pc: 0x1026 }
        );
        let location = reason.stops[0].location.as_ref().unwrap();
        assert_eq!((location.pc, &location.bytes[..]), (0x1026, &[0, 0x0a][..]));
        assert_eq!(counts(&session), [round, round + 1]);
    }
    let status = session.rule_status(id).unwrap();
    assert_eq!([status.matches, status.actions], [3, 3]);
    assert_eq!(session.rule_hits().len(), 3);
}

#[test]
fn a_field_with_stops_equals_a_field_without() {
    let mut plain = session();
    let mut stopped = session();
    let id = stopped.set_rule(breakpoint(0x1030)).unwrap();
    for _ in 0..5 {
        assert!(!stop(&mut stopped).field_finalized);
        assert!(Probe::field(&stopped).is_none());
    }
    stopped.clear_rule(id).unwrap();
    assert!(!stopped.armed());
    for _ in 0..2 {
        let (none, frames) = run(&mut plain);
        assert!(none.is_none());
        assert_eq!(run(&mut stopped), (None, frames));
        assert_eq!(plain.cut(), stopped.cut());
        assert_eq!(counts(&plain), counts(&stopped));
        assert_eq!(plain.digests, stopped.digests);
        let field = Probe::field(&stopped).unwrap();
        assert_eq!(field.codes, Probe::field(&plain).unwrap().codes);
    }
    assert!(plain.digests.is_some());
}

#[test]
fn a_watchpoint_takes_a_word_address_and_has_the_word() {
    let mut session = session();
    let id = session
        .set_rule(watch(filter(0x0200, AccessKind::Write)))
        .unwrap();
    for want in 1..4 {
        let reason = stop(&mut session);
        assert!(matches!(
            reason.stops[0].detail,
            StopDetail::Access { address: 0x0200, kind: AccessKind::Write, value: Some(seen), .. }
                if seen == want
        ));
    }
    session.clear_rule(id).unwrap();
    // The argument is data, and one value can be picked.
    let mut read = filter(0x1025, AccessKind::Read);
    read.value = Some(7);
    session.set_rule(watch(read.clone())).unwrap();
    stop(&mut session);
    assert_eq!(counts(&session)[1], 3);
    session.debugger.timeline_changed();
    let ids: Vec<_> = session.rules().into_iter().map(|(id, _)| id).collect();
    read.value = Some(8);
    session.replace_rule(ids[0], watch(read)).unwrap();
    assert!(run(&mut session).0.is_none());
}

#[test]
fn speech_probe_distinguishes_the_pending_command_and_both_serial_cursors() {
    let bare = session();
    assert!(!bare.intv_speech_attached());
    assert_eq!(bare.intv_speech(), Err(DebugError::Unavailable));

    for command in [0_u8, 1] {
        let mut fitted = crate::intv::tests::speech_session(true, u16::from(command));
        assert!(fitted.intv_speech_attached());
        let cold = fitted.intv_speech().unwrap();
        assert!(cold.standby && cold.fifo.is_empty());
        assert_eq!(cold.ports, [0, 0]);

        // The CP1610 has loaded the three words and ALD, but the first
        // converter edge has yet to take the command.
        fitted
            .step(StepUnit::RunTo {
                master: CPU,
                pc: 0x1010,
            })
            .unwrap();
        stop(&mut fitted);
        let pending = fitted.intv_speech().unwrap();
        assert_eq!(pending.ports, [0x8000, 0]);
        assert_eq!(pending.pending_command, Some(command));
        assert!(!pending.standby);
        assert_eq!(pending.fifo, [0x017f, 0x004e, 0]);
        assert_eq!(pending.fifo_bit, 0);

        // Line two has crossed exactly one edge. The same 22-bit load
        // advances either two bytes and six bits or two words and two bits.
        fitted.step(StepUnit::Line).unwrap();
        stop(&mut fitted);
        let before = fitted.state_hash().unwrap();
        let playing = fitted.intv_speech().unwrap();
        assert_eq!(playing.ports, [0, 0]);
        assert_eq!(playing.pending_command, None);
        assert!(!playing.standby);
        assert_eq!(playing.parameters[..2], [0xe4, 4]);
        assert_eq!(playing.output, 32);
        if command == 0 {
            assert_eq!((playing.address, playing.rom_bit), (0x1800, None));
            assert_eq!(playing.fifo, [0]);
            assert_eq!(playing.fifo_bit, 2);
        } else {
            assert_eq!((playing.address, playing.rom_bit), (0x1004, Some(6)));
            assert_eq!(playing.fifo, pending.fifo);
            assert_eq!(playing.fifo_bit, 0);
        }
        assert_eq!(fitted.intv_speech().unwrap(), playing);
        assert_eq!(fitted.state_hash().unwrap(), before);
    }
}

#[test]
fn steps_go_over_into_and_out_of_a_call_with_an_argument() {
    let mut session = session();
    let step = |session: &mut IntvSession, unit| {
        let id = session.step(unit).unwrap();
        let reason = stop(session);
        assert!(!reason.step_pending);
        assert_eq!(reason.stops.len(), 1);
        assert_eq!(reason.stops[0].rule_id, id);
        assert_eq!(reason.stops[0].detail, StopDetail::Step(unit));
        assert!(!session.armed());
        session.pc()
    };
    let into = StepUnit::Instruction { master: CPU };
    let over = StepUnit::Over { master: CPU };
    let out = StepUnit::Out { master: CPU };
    // The reset sequence first.
    let path = [0x1000, 0x1020, 0x1022].map(|_| step(&mut session, into));
    assert_eq!(path, [0x1000, 0x1020, 0x1022]);
    assert_eq!(step(&mut session, over), 0x1026);
    assert_eq!(counts(&session), [0, 1]);
    assert_eq!(step(&mut session, over), 0x1027);
    assert_eq!(step(&mut session, into), 0x1022);
    assert_eq!(step(&mut session, into), 0x1030);
    assert_eq!(step(&mut session, over), 0x1031);
    assert_eq!(step(&mut session, out), 0x1026);
    let to = StepUnit::RunTo {
        master: CPU,
        pc: 0x1034,
    };
    assert_eq!(step(&mut session, to), 0x1034);
    assert_eq!(counts(&session), [2, 3]);
}

#[test]
fn line_and_field_steps_end_on_the_raster() {
    let mut session = session();
    let start = session.beam().unwrap();
    // Power-on is 24 lines before the first boundary.
    assert_eq!((start.frame, start.line, start.clock), (0, 238, 0));
    for line in 239..242 {
        session.step(StepUnit::Line).unwrap();
        assert!(!stop(&mut session).field_finalized);
        let beam = session.beam().unwrap();
        assert_eq!((beam.line, beam.clock), (line, 0));
    }
    let end = session.field_target().unwrap().target;
    session.step(StepUnit::Field).unwrap();
    let reason = stop(&mut session);
    assert!(reason.field_finalized);
    assert_eq!([reason.cut, session.cut()], [end; 2]);
    assert!(Probe::field(&session).is_some());
    let beam = session.beam().unwrap();
    assert_eq!((beam.frame, beam.line, beam.clock), (1, 0, 0));
}

#[test]
fn a_step_without_a_goal_ends() {
    let mut session = session();
    let unit = StepUnit::RunTo {
        master: CPU,
        pc: 0x5000,
    };
    session.step(unit).unwrap();
    for _ in 1..STEP_FIELDS {
        assert!(run(&mut session).0.is_none());
    }
    let reason = stop(&mut session);
    assert!(reason.field_finalized);
    assert!(matches!(
        reason.stops[0].detail,
        StopDetail::StepLimit {
            fields: STEP_FIELDS,
            ..
        }
    ));
    assert!(!session.armed());
}

#[test]
fn a_reset_keeps_the_rules_and_drops_the_open_field() {
    let mut session = session();
    let id = session.set_rule(breakpoint(0x1026)).unwrap();
    stop(&mut session);
    assert!(session.partial.is_some());
    session.step(StepUnit::Field).unwrap();
    session.reset(ResetKind::PowerOn).unwrap();
    assert!(session.partial.is_none());
    assert!(session.rule_hits().is_empty());
    assert_eq!(session.rules().len(), 1);
    let reason = stop(&mut session);
    assert!(!reason.step_pending);
    assert_eq!(reason.stops[0].rule_id, id);
    assert_eq!(counts(&session), [0, 1]);
}

/// The button resets only the processor: the raster and the sound run on, so
/// the open field has what came before it and what comes after.
#[test]
fn the_reset_button_leaves_the_open_field_open() {
    let mut plain = session();
    let (_, frames) = run(&mut plain);
    let mut session = session();
    let end = session.field_target().unwrap().target;
    let id = session.set_rule(breakpoint(0x1026)).unwrap();
    stop(&mut session);
    assert!(session.partial.is_some());
    session.clear_rule(id).unwrap();
    session.reset(ResetKind::Soft).unwrap();
    assert_eq!(session.field_target().unwrap().target, end);
    assert_eq!(run(&mut session), (None, frames));
    assert_eq!(session.cut(), end);
}

#[test]
fn what_the_machine_cannot_report_is_refused() {
    let mut session = session();
    let mut refuse = |rule| session.set_rule(rule).unwrap_err();
    assert_eq!(refuse(breakpoint(0x1_0000)), DebugError::InvalidTarget);
    let outside = filter(0x1_0000, AccessKind::Write);
    assert_eq!(refuse(watch(outside)), DebugError::InvalidTarget);
    let mut view = filter(0, AccessKind::Write);
    view.space = AccessSpace::Architectural(AddressSpace(2));
    assert_eq!(refuse(watch(view)), DebugError::InvalidTarget);
    let mut wide = filter(0x0200, AccessKind::Write);
    wide.value = Some(0x1_0000);
    assert_eq!(refuse(watch(wide)), DebugError::InvalidTarget);
    let mut before = filter(0x0200, AccessKind::Write);
    before.phase = AccessPhase::Pre;
    assert_eq!(refuse(watch(before)), DebugError::Unsupported);
    let execute = filter(0x1030, AccessKind::Execute);
    assert_eq!(refuse(watch(execute)), DebugError::Unsupported);
    assert_eq!(session.clear_rule(99), Err(DebugError::UnknownRule));
    assert!(!session.armed());
}

#[test]
fn a_view_counts_bytes_with_the_high_one_first() {
    let mut session = session();
    let view = |name| {
        let mut spaces = SPACES.iter();
        spaces.find(|(_, shown)| *shown == name).unwrap().0
    };
    let read = |session: &IntvSession, space, address| {
        let mut seen = [0; 4];
        session.peek(space, address, &mut seen).unwrap();
        seen
    };
    // $1022: JSR R5, $1030.
    assert_eq!(read(&session, BUS, 0x2044), [0x00, 0x04, 0x01, 0x10]);
    assert_eq!(read(&session, view("Graphics ROM"), 0x07fc), [0x5a; 4]);
    // Nothing answers at the end of the bus.
    assert_eq!(read(&session, view("Bus $8000-$FFFF"), 0xfffc), [0xff; 4]);

    let system = view("System RAM");
    session.edit_memory(system, 3, &[0x34, 0x56]).unwrap();
    assert_eq!(read(&session, system, 2), [0x00, 0x34, 0x56, 0x00]);
    assert_eq!(read(&session, BUS, 0x0402), [0x00, 0x34, 0x56, 0x00]);
    let at = session.cut();
    session.write(BUS, 0x0402, 3, 0xbeef, at).unwrap();
    assert_eq!(read(&session, system, 2)[..2], [0xbe, 0xef]);
    // Eight bits wide: one byte for each word in its own view.
    let scratch = view("Scratch RAM");
    session.edit_memory(scratch, 1, &[0x12, 0x34]).unwrap();
    assert_eq!(read(&session, scratch, 0), [0, 0x12, 0x34, 0]);
    assert_eq!(read(&session, BUS, 0x0202), [0, 0x12, 0, 0x34]);

    for space in session.editable_spaces() {
        let end = session.memory_len(space).unwrap();
        let past = session.edit_memory(space, end - 1, &[0, 0]);
        assert_eq!(past, Err(DebugError::InvalidTarget));
        let mut seen = [0x77; 2];
        assert!(session.peek(space, end - 1, &mut seen).is_err());
        assert_eq!(seen, [0x77; 2]);
    }
    // Registers of the video chip, the Executive and the graphics ROM.
    for (space, address) in [(BUS, 0), (BUS, 0x2000), (view("Graphics ROM"), 0)] {
        let refused = session.edit_memory(space, address, &[1]);
        assert_eq!(refused, Err(DebugError::Refused));
    }
}

#[test]
fn registers_change_between_two_instructions() {
    let mut session = session();
    session.set_rule(breakpoint(0x1026)).unwrap();
    stop(&mut session);
    let poke = |name, value| RegisterPoke {
        master: CPU,
        name,
        value,
    };
    session
        .poke_registers(&[poke("R1", 0x1234), poke("SW", 0x90), poke("R7", 0x1027)])
        .unwrap();
    let shown = session.registers(CPU).unwrap();
    let value = |name| shown.iter().find(|r| r.name == name).unwrap().value;
    assert_eq!(["R1", "SW", "R7"].map(value), [0x1234, 0x90, 0x1027]);
    assert_eq!(session.register_flags(CPU, "SW").len(), 4);
    let refused = [("R1", 0x1_0000), ("I", 2), ("R8", 0)];
    for (name, value) in refused {
        let result = session.poke_registers(&[poke(name, value)]);
        assert_eq!(result, Err(DebugError::InvalidTarget), "{name}");
    }
    // The processor has no such flag.
    assert!(session.poke_registers(&[poke("SW", 1)]).is_err());
    // The increment was skipped.
    stop(&mut session);
    assert_eq!(counts(&session), [0, 0x1235]);
}

#[test]
fn a_listing_follows_the_code_and_its_prefix() {
    let session = session();
    let rows = session.listing(CPU, 0x1032, 5).unwrap();
    let texts: Vec<_> = rows.iter().map(|row| (row.pc, row.text.as_str())).collect();
    assert_eq!(
        texts,
        [
            (0x1032, "MVO R1, $0200"),
            (0x1034, "MOVR R5, R7"),
            (0x1035, "SDBD"),
            (0x1036, "MVII #$1234, R4"),
            (0x1039, "HLT"),
        ]
    );
    assert_eq!(rows[3].bytes, [0x02, 0xbc, 0x00, 0x34, 0x00, 0x12]);
    for row in rows {
        let text = session.disassemble(CPU, row.pc, &row.bytes);
        assert_eq!(text.as_deref(), Some(row.text.as_str()));
    }
    // Too few words.
    assert_eq!(session.disassemble(CPU, 0x1032, &[0x02, 0x41]), None);
    // A listing can start right behind the prefix.
    let row = &session.listing(CPU, 0x1036, 1).unwrap()[0];
    assert_eq!((row.text.as_str(), row.bytes.len()), ("MVII #$1234, R4", 6));
}

#[test]
fn the_video_chip_is_shown_as_it_stands() {
    let mut session = session();
    // Card 0 of the character RAM, white, at the second place of the table.
    session.edit_memory(BUS, 0x0402, &[0x08, 0x07]).unwrap();
    session.edit_memory(BUS, 0x7001, &[0xf0]).unwrap();
    let view = session.intv_ext().unwrap().intv_stic().unwrap();
    assert_eq!((view.cells.len(), view.cards.len()), (240, 320));
    assert_eq!(view.cells[1].word, 0x0807);
    assert_eq!([view.cards[0][0], view.cards[256][0]], [0x5a, 0xf0]);
    assert_eq!(view.background.len(), 160 * 96);
    assert_eq!(view.background[8..16], [7, 7, 7, 7, 0, 0, 0, 0]);
    let frame = view.frame;
    assert_eq!((frame.cycle, frame.window), (0, IntvSticWindow::Registers));
    assert!(frame.interrupt && !frame.requested && !frame.picture);
    assert_eq!(frame.rows[..2], [3939, 3939 + 912]);
    // Looking changes nothing.
    assert_eq!(session.intv_ext().unwrap().intv_stic().unwrap(), view);
    session.set_rule(breakpoint(0x1026)).unwrap();
    stop(&mut session);
    let later = session.intv_ext().unwrap().intv_stic().unwrap().frame;
    assert!(later.cycle > 0);
}

#[test]
fn the_sound_chip_is_shown_in_machine_address_order() {
    // Write tone A period = $00FE (254) via $01F0/$01F4, noise = 9 via $01F9,
    // R7 = $38 (all three tones enabled, noise disabled, ports input) via $01F8,
    // channel A fixed 15 via $01FB, channel B env/2 via $01FC, envelope shape
    // $0E via $01FA, then halt.
    let program: &[u16] = &[
        0x02b8, 0x00fe, 0x0240, 0x01f0, // MVII #$FE, R0; MVO R0, $01F0 (R0)
        0x02b8, 0x0000, 0x0240, 0x01f4, // MVII #$00, R0; MVO R0, $01F4 (R1)
        0x02b8, 0x0038, 0x0240, 0x01f8, // MVII #$38, R0; MVO R0, $01F8 (R7)
        0x02b8, 0x0009, 0x0240, 0x01f9, // MVII #$09, R0; MVO R0, $01F9 (R6)
        0x02b8, 0x000e, 0x0240, 0x01fa, // MVII #$0E, R0; MVO R0, $01FA (R13)
        0x02b8, 0x000f, 0x0240, 0x01fb, // MVII #$0F, R0; MVO R0, $01FB (R8)
        0x02b8, 0x0020, 0x0240, 0x01fc, // MVII #$20, R0; MVO R0, $01FC (R9)
        0x0000, // HLT
    ];
    let mut executive = vec![0; 4096];
    executive[..program.len()].copy_from_slice(program);
    let mut session = IntvSession::boot(
        IntvBoot {
            profile: BoardProfile {
                model: Model::MasterComponent,
                video: VideoStandard::Ntsc,
                voice: false,
                ecs: false,
            },
            firmware: Firmware {
                executive: executive.into(),
                grom: vec![0; 2048].into(),
                extension: None,
                ecs_rom: None,
            },
            units: crate::intv::Units::default(),
        },
        NonZeroU64::MIN,
    )
    .unwrap();
    let cold = session.intv_ext().unwrap().intv_sound().unwrap();
    assert_eq!(cold.main.base_address, 0x01f0);
    assert_eq!(cold.main.channels[0].period, 4096);
    assert_eq!((cold.main.port_a, cold.main.port_b), (0xff, 0xff));

    // Run up to HLT at $101C (28 words = 14 two-word instructions) so every PSG write lands.
    session.set_rule(breakpoint(0x101c)).unwrap();
    stop(&mut session);
    let view = session.intv_ext().unwrap().intv_sound().unwrap();
    let psg = view.main;
    assert_eq!(psg.registers[0], 0xfe);
    assert_eq!(psg.registers[4], 0x00);
    assert_eq!(psg.registers[8], 0x38);
    assert_eq!(psg.registers[9], 0x09);
    assert_eq!(psg.registers[10], 0x0e);
    assert_eq!(psg.registers[11], 0x0f);
    assert_eq!(psg.registers[12], 0x20);
    assert_eq!(psg.registers[14], 0xff);
    assert_eq!(psg.registers[15], 0xff);
    assert_eq!(psg.channels[0].period, 254);
    assert_eq!(psg.channels[0].pitch_millihz, 440_397);
    assert!(psg.channels[0].tone_enabled);
    assert!(!psg.channels[0].noise_enabled);
    assert_eq!(psg.channels[0].level, IntvSoundLevel::Fixed(15));
    assert_eq!(psg.channels[1].period, 4096);
    assert_eq!(psg.channels[1].level, IntvSoundLevel::Envelope { shift: 1 });
    assert_eq!((psg.noise_raw_period, psg.noise_period), (9, 9));
    assert_eq!(psg.envelope_shape, 0x0e);
    assert!(psg.envelope_rising);
    assert!(!psg.envelope_holding);
    // Reading has no side effects.
    assert_eq!(session.intv_ext().unwrap().intv_sound().unwrap(), view);
}
