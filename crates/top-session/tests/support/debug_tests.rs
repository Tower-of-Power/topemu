// SPDX-License-Identifier: MPL-2.0
use super::{fixture, *};
use crate::{DebugSession, M68K, M68K_SPACE, VDP, Z80, Z80_SPACE};
use top_host_api::{DebugError, Rule, RuleSelector, StepUnit};

fn journey() -> Vec<u8> {
    let mut rom = fixture::header();
    fixture::emit(&mut rom, &[0x7001, 0x7202]);
    fixture::sound_boot(&mut rom, &[0x3c, 0x06, 0x52, 0x18, 0xfe]);
    fixture::emit(&mut rom, &[0x60fe]);
    rom
}

fn frame(session: &mut DebugSession, audio: &mut Sink) -> RunOutcome {
    session.run_frame(
        RUN,
        &mut FrameOutputs {
            video: VideoOut::None,
            audio,
            effects: &mut Effects,
        },
    )
}
fn next_stop(session: &mut DebugSession, audio: &mut Sink) -> StopReason {
    let RunOutcome::Stopped(reason) = frame(session, audio) else {
        panic!("expected debugger stop")
    };
    reason
}
fn hash(md: &mut System<Md>) -> top_core::StateHash {
    let (mut scratch, mut cache) = md.hash_tools();
    md.state_hash(&mut scratch, &mut cache).unwrap()
}

#[test]
fn debugger_stop_after_the_cut_preserves_the_last_active_row() {
    for (mode, warmup, width, tail_start) in [(0x8c00, 1, 342, 289), (0x8c81, 3, 1710, 1417)] {
        let mut rom = fixture::header();
        fixture::write(&mut rom, 0xc0_0004, 0x8144, true);
        fixture::write(&mut rom, 0xc0_0004, mode, true);
        fixture::emit(&mut rom, &[0x60fe]);
        let mut debug = DebugSession::new(fixture::machine(Board::EARLY_NTSC, &rom, 1));
        debug
            .push_event(HostEvent {
                at: None,
                kind: HostEventKind::Option {
                    key: APERTURE_KEY.into(),
                    value: "aperture".into(),
                },
            })
            .unwrap();
        debug.set_dac_profile(SYNTHETIC);
        debug.defer_video(None);
        let mut audio = Sink {
            first: 0,
            frames: Vec::new(),
        };
        for _ in 0..warmup {
            assert_eq!(frame(&mut debug, &mut audio), RunOutcome::FrameDone);
        }
        // The H40 row below is one colour, so it cannot place the tail by
        // itself. Bind the opening cut to the head of a captured aligned field.
        if let Some(complete) = debug.field().filter(|field| field.info.aligned) {
            let cut = complete.info.start_cut.unwrap();
            let [first, next, .., last] = complete.lines else {
                panic!("mode {mode:#06x} has no wrapped raster");
            };
            let head = complete.info.end.edge - last.origin.edge;
            let tail = next.origin.edge - first.origin.edge;
            assert_eq!(last.raster, cut.raster, "mode {mode:#06x}");
            assert_eq!(cut.offset, head, "mode {mode:#06x}");
            assert_eq!(cut.line_ticks, head + tail, "mode {mode:#06x}");
        } else {
            assert_eq!(warmup, 1, "mode {mode:#06x} needs an aligned field");
        }
        let previous = debug.sealed_video().unwrap();
        let mut direct = Surface::md();
        let row = |frame: top_host_api::FrameRef<'_>| {
            let pitch = frame.pitch as usize;
            frame.pixels[(27 + 223) * pitch..][..pitch].to_vec()
        };
        let mut expected = row(previous.resolve(&mut direct));
        assert_eq!(expected.len(), width * 4);
        let colour = 0x0011_2233_u32.to_ne_bytes();
        assert_eq!(&expected[width * 2..][..4], &colour, "mode {mode:#06x}");
        // The first H32 picture has only the head of raster 223.
        let tail = &mut expected[tail_start * 4..][..4];
        assert_eq!(tail, if warmup == 1 { &[0; 4] } else { &colour });

        let cut = debug.cut();
        debug.step(StepUnit::Instruction { master: M68K }).unwrap();
        let stop = next_stop(&mut debug, &mut audio);
        assert!(stop.cut.edge > cut.edge && !stop.field_finalized);
        let partial = debug.field().unwrap();
        assert_eq!(partial.info.start, cut);
        assert!(!partial.info.aligned && !partial.info.complete);
        assert_eq!(partial.lines.len(), 1);
        assert_eq!(partial.lines[0].raster, 223);
        assert_eq!(partial.lines[0].origin, cut);
        if warmup == 1 {
            let dots = usize::from(partial.spans[0].count);
            for pixel in expected[tail_start * 4..][..dots * 4].chunks_exact_mut(4) {
                pixel.copy_from_slice(&colour);
            }
        }

        let paused = debug.sealed_video().unwrap();
        assert!(
            row(paused.resolve(&mut Surface::md())) == expected,
            "sealed row 223 moved in mode {mode:#06x}",
        );
        direct.resolve(&partial, SYNTHETIC);
        assert!(
            row(direct.frame(&partial.info)) == expected,
            "direct row 223 moved in mode {mode:#06x}",
        );
    }
}

#[test]
fn label_break_and_step_on_both_cpus_retains_every_cut_and_field() {
    let rom = journey();
    let mut debug = DebugSession::new(fixture::machine(Board::EARLY_NTSC, &rom, 1));
    let mut play = fixture::machine(Board::EARLY_NTSC, &rom, 2);
    let mut reference = DebugSession::new(fixture::machine(Board::EARLY_NTSC, &rom, 3));
    let mut anchor = play.slot();
    let mut audio = Sink {
        first: 0,
        frames: Vec::new(),
    };
    let mut expected = Sink {
        first: 0,
        frames: Vec::new(),
    };
    debug
        .symbols()
        .add_map("journey.sym", include_str!("journey.sym"))
        .unwrap();
    let mut target = None;
    for (name, master, space, start, bytes, next) in [
        (
            "main",
            M68K,
            M68K_SPACE,
            0x100,
            &[0x70, 1][..],
            &[0x72, 2][..],
        ),
        ("sound", Z80, Z80_SPACE, 0, &[0x3c][..], &[0x06, 0x52][..]),
    ] {
        let bp = debug.break_at_label(name).unwrap();
        for stepping in [false, true] {
            let id = if stepping {
                debug.step(StepUnit::Instruction { master }).unwrap()
            } else {
                bp
            };
            let stop = next_stop(&mut debug, &mut audio);
            assert_eq!(stop.field_target, *target.get_or_insert(stop.field_target));
            assert!(!stop.field_finalized && !stop.step_pending);
            assert_eq!(stop.stops.len(), 1);
            let hit = &stop.stops[0];
            assert_eq!((hit.source, hit.rule_id), (master, id));
            let offset = if stepping {
                u32::try_from(bytes.len()).unwrap()
            } else {
                0
            };
            let location = hit.location.as_ref().unwrap();
            assert_eq!(location.pc, start + offset);
            assert_eq!(location.bytes, if stepping { next } else { bytes });
            assert_eq!(location.label, Some((name.into(), offset)));
            let cut = debug.pause().unwrap();
            let field = debug.field().unwrap();
            assert_eq!(field.info.end, cut);
            assert!(!field.info.complete);
            let mut read = vec![0; location.bytes.len()];
            debug.peek(space, location.pc.into(), &mut read).unwrap();
            assert_eq!(read, location.bytes);
            assert!(!debug.registers(master).unwrap().is_empty());
            assert!(audio.frames.is_empty());
            assert_eq!(
                play.run_with_sinks(&mut Play, cut, &mut anchor, &mut (), &mut ()),
                top_core::RunOutcome::Reached(cut)
            );
            assert_eq!(hash(&mut play), hash(&mut debug.system));
        }
        debug.clear_rule(bp).unwrap();
    }
    let field_step = debug.step(StepUnit::Field).unwrap();
    let rule = debug
        .set_rule(Rule {
            source: VDP,
            selector: RuleSelector::Field { index: 0 },
        })
        .unwrap();
    let stop = next_stop(&mut debug, &mut audio);
    assert!(stop.field_finalized && !stop.step_pending);
    assert_eq!(stop.cut, target.unwrap());
    assert!(stop.stops.iter().any(|s| s.rule_id == field_step));
    assert!(stop.stops.iter().any(|s| s.rule_id == rule));
    debug.clear_rule(rule).unwrap();
    for index in 0..2 {
        if index == 1 {
            assert_eq!(frame(&mut debug, &mut audio), RunOutcome::FrameDone);
        }
        assert_eq!(frame(&mut reference, &mut expected), RunOutcome::FrameDone);
        assert!(reference.digests().is_some());
        assert_eq!(reference.digests(), debug.digests());
        assert_eq!(audio.frames, expected.frames);
        assert_eq!(hash(&mut reference.system), hash(&mut debug.system));
    }
}

#[test]
fn partial_peek_and_refused_commands_leave_the_caller_and_rules_intact() {
    let mut debug = DebugSession::new(fixture::machine(Board::EARLY_NTSC, &journey(), 1));
    let mut bytes = [0x55; 2];
    assert_eq!(
        debug.peek(Z80_SPACE, 0x3fff, &mut bytes),
        Err(DebugError::Unavailable)
    );
    assert_eq!(bytes, [0x55; 2]);
    let first = debug.step(StepUnit::Instruction { master: M68K }).unwrap();
    assert_eq!(debug.step(StepUnit::Line), Err(DebugError::Unsupported));
    for (source, pc) in [(M68K, 0x0100_0000), (Z80, 0x1_0000)] {
        let selector = RuleSelector::Instruction { pc };
        assert_eq!(
            debug.set_rule(Rule { source, selector }),
            Err(DebugError::InvalidTarget)
        );
    }
    let mut audio = Sink {
        first: 0,
        frames: Vec::new(),
    };
    debug.pause_handle().unwrap().request();
    let paused = next_stop(&mut debug, &mut audio);
    assert!(paused.step_pending);
    assert_eq!(paused.cut, Time::md(0));
    assert_eq!(next_stop(&mut debug, &mut audio).stops[0].rule_id, first);
    debug.integrity_gate.forced = true;
    assert!(debug.probe().is_none());
    assert_eq!(debug.step(StepUnit::Field), Err(DebugError::Refused));
}

/// The stoppable entry costs more than Play and gives the same digests, so
/// only the slot it allocates tells the two apart.
#[test]
fn an_unarmed_session_never_takes_the_stoppable_entry() {
    let mut debug = DebugSession::new(fixture::machine(Board::EARLY_NTSC, &journey(), 1));
    let mut audio = Sink {
        first: 0,
        frames: Vec::new(),
    };
    for _ in 0..2 {
        assert_eq!(frame(&mut debug, &mut audio), RunOutcome::FrameDone);
        assert!(!debug.staging.debug.took_stoppable_entry());
    }
    // A pause handle alone changes the chunk length, not the entry.
    let handle = debug.pause_handle().unwrap();
    assert_eq!(frame(&mut debug, &mut audio), RunOutcome::FrameDone);
    assert!(!debug.staging.debug.took_stoppable_entry());
    drop(handle);
    debug.step(StepUnit::Instruction { master: M68K }).unwrap();
    next_stop(&mut debug, &mut audio);
    assert!(debug.staging.debug.took_stoppable_entry());
}

/// A load starts a new history, so a pause asked for in the old one is gone.
#[test]
fn a_load_drops_a_pending_pause_request() {
    let mut debug = DebugSession::new(fixture::machine(Board::EARLY_NTSC, &journey(), 1));
    let mut audio = Sink {
        first: 0,
        frames: Vec::new(),
    };
    assert_eq!(frame(&mut debug, &mut audio), RunOutcome::FrameDone);
    let handle = debug.pause_handle().unwrap();
    for context in [StateContext::SameBinary, StateContext::File] {
        let mut image = Image::default();
        debug.save_state(context, &mut image).unwrap();
        handle.request();
        debug
            .load_state(context, StateSource::Bytes(&image.0))
            .unwrap();
        audio.first = debug.system.audio_position();
        audio.frames.clear();
        assert_eq!(frame(&mut debug, &mut audio), RunOutcome::FrameDone);
    }
    // The same request without a load does stop the run.
    handle.request();
    assert!(next_stop(&mut debug, &mut audio).stops.is_empty());
}

#[test]
fn a_field_rule_stops_at_the_end_of_its_own_field_only() {
    let mut debug = DebugSession::new(fixture::machine(Board::EARLY_NTSC, &journey(), 1));
    let rule = debug
        .set_rule(Rule {
            source: VDP,
            selector: RuleSelector::Field { index: 1 },
        })
        .unwrap();
    let mut audio = Sink {
        first: 0,
        frames: Vec::new(),
    };
    assert_eq!(frame(&mut debug, &mut audio), RunOutcome::FrameDone);
    let stop = next_stop(&mut debug, &mut audio);
    assert!(stop.field_finalized && stop.cut == stop.field_target);
    assert_eq!(stop.stops.len(), 1);
    assert_eq!(stop.stops[0].rule_id, rule);
    assert_eq!(frame(&mut debug, &mut audio), RunOutcome::FrameDone);
}

fn dual_loop() -> Vec<u8> {
    let mut rom = fixture::header();
    fixture::sound_boot(&mut rom, &[0x3c, 0x18, 0xfd]);
    fixture::emit(&mut rom, &[0x7001, 0x60fc]);
    rom
}

// Admit a pause after exactly one chunk. This lets the session exercise the
// same interior cuts as stoppable.rs without a second public run entry.
fn pause_at(debug: &mut DebugSession, edge: u64) {
    let handle = debug.pause_handle().unwrap();
    let mut sink = Sink {
        first: 0,
        frames: Vec::new(),
    };
    let result = debug.run_frame_parts(
        RUN,
        &mut FrameOutputs {
            video: VideoOut::None,
            audio: &mut sink,
            effects: &mut Effects,
        },
        |_, _| {
            handle.request();
            Time::md(edge)
        },
    );
    assert!(matches!(result,RunOutcome::Stopped(s) if s.cut==Time::md(edge) && s.stops.is_empty()));
}

#[derive(Default)]
struct Image(Vec<u8>);
impl StateSink for Image {
    fn write(&mut self, bytes: &[u8]) -> Result<(), StateError> {
        self.0.extend_from_slice(bytes);
        Ok(())
    }
}

fn programmed_audio() -> (Vec<u8>, u32) {
    fn fm(rom: &mut Vec<u8>, bank: u32, register: u16, value: u16) {
        fixture::write(rom, 0xa0_4000 + bank * 2, register, false);
        fixture::emit(rom, &[0x4e71; 40]);
        fixture::write(rom, 0xa0_4001 + bank * 2, value, false);
        fixture::emit(rom, &[0x4e71; 140]);
    }

    let mut rom = fixture::header();
    fixture::write(&mut rom, 0xa1_1100, 0x100, true);
    fixture::write(&mut rom, 0xa1_1200, 0x100, true);
    // BTST #0,$A11100 / BNE.S poll. Keep the 68000 in control of the sound bus.
    fixture::emit(&mut rom, &[0x0839, 0, 0x00a1, 0x1100, 0x66f6]);
    for (offset, level) in [(0, 0x03), (8, 0x24), (4, 0x45), (12, 0x66)] {
        for (reg, value) in [(0x30, 1), (0x40, level), (0x50, 0x1f), (0x80, 0x0f)] {
            fm(&mut rom, 0, reg + offset, value);
        }
    }
    for (bank, reg, value) in [
        (0, 0xa4, 0x2b),
        (0, 0xa0, 0x42),
        (0, 0xb0, 0x2f),
        (0, 0xb4, 0xa3),
        (0, 0xac, 0x09),
        (0, 0xa8, 0x10),
        (0, 0xad, 0x12),
        (0, 0xa9, 0x20),
        (0, 0xae, 0x1b),
        (0, 0xaa, 0x30),
        (1, 0xa6, 0x24),
        (1, 0xa2, 0xa5),
        (0, 0x28, 0x30),
        (0, 0x24, 0xff),
        (0, 0x25, 0x03),
        (0, 0x26, 0xff),
        (0, 0x27, 0x4f),
        (0, 0x2a, 0x00),
        (0, 0x2c, 0x08),
        (0, 0x2b, 0x80),
        (0, 0x21, 0x40), // Port reads now return diagnostics and retain the byte.
    ] {
        fm(&mut rom, bank, reg, value);
    }
    for byte in [0x85, 0x12, 0x93, 0xc7, 0x04, 0xd4, 0xe7, 0xf2] {
        fixture::write(&mut rom, 0xc0_0011, byte, false);
    }
    // Let both timers overflow and the PSG commit its final write.
    fixture::emit(&mut rom, &[0x303c, 0x0400, 0x5340, 0x66fc]);
    let pc = u32::try_from(rom.len()).unwrap();
    fm(&mut rom, 0, 0x28, 0x00);
    fm(&mut rom, 0, 0x2b, 0x00);
    fixture::write(&mut rom, 0xc0_0011, 0xf9, false);
    fixture::emit(&mut rom, &[0x60fe]);
    (rom, pc)
}

#[test]
fn md_audio_probe_reads_live_chips_without_changing_state_or_pcm() {
    use top_host_api::MdFmEnvelopeStage;

    let (rom, pc) = programmed_audio();
    let new = |id| DebugSession::new(fixture::machine(Board::EARLY_NTSC, &rom, id));
    let (mut debug, mut play) = (new(1), new(2));
    let sink = || Sink {
        first: 0,
        frames: Vec::new(),
    };
    let (mut actual, mut expected) = (sink(), sink());
    let read = |s: &mut DebugSession| s.probe().unwrap().md_audio_view().unwrap();
    let save = |s: &mut DebugSession| {
        let mut image = Image::default();
        s.save_state(StateContext::SameBinary, &mut image).unwrap();
        image.0
    };
    let assert_same_save = |actual: &[u8], expected: &[u8]| {
        assert_eq!(actual.len(), expected.len());
        assert_eq!(actual.iter().zip(expected).position(|(a, b)| a != b), None);
    };

    let cold = read(&mut debug);
    assert!(!debug.armed());
    assert_eq!(cold.cut, debug.cut());
    assert_eq!(cold.opn2.channels[0].operators[0].envelope_level, 1023);
    assert_eq!(cold.psg.tones.map(|tone| tone.attenuation), [15; 3]);
    let id = debug
        .set_rule(Rule {
            source: M68K,
            selector: RuleSelector::Instruction { pc },
        })
        .unwrap();
    let stop = next_stop(&mut debug, &mut actual);
    assert_eq!(stop.stops[0].rule_id, id);

    let before = save(&mut debug);
    let view = read(&mut debug);
    assert_eq!(view.cut, stop.cut);
    for _ in 0..4 {
        assert_eq!(read(&mut debug), view);
    }
    assert_same_save(&save(&mut debug), &before);

    let fm = view.opn2;
    let ch1 = fm.channels[0];
    let ch6 = fm.channels[5];
    assert_eq!((ch1.pitch.f_number, ch1.pitch.block), (0x342, 5));
    assert_eq!((ch6.pitch.f_number, ch6.pitch.block), (0x4a5, 4));
    assert_eq!((ch1.algorithm, ch1.feedback), (7, 5));
    assert_eq!(ch1.pan, [true, false]);
    assert_eq!((ch1.am_sensitivity, ch1.pm_sensitivity), (2, 3));
    assert_eq!(
        ch1.operators.map(|op| op.registers[1]),
        [3, 0x24, 0x45, 0x66]
    );
    assert_eq!(
        ch1.operators.map(|op| op.manual_key),
        [true, true, false, false]
    );
    assert_eq!(ch1.operators.map(|op| op.key), [true, true, false, false]);
    let o1 = ch1.operators[0];
    assert_eq!(o1.envelope_stage, MdFmEnvelopeStage::Sustain);
    assert_eq!((o1.envelope_level, o1.effective_attenuation), (0, 24));
    assert!(o1.phase_increment > 0);
    assert_eq!(
        fm.ch3_split_pitches.map(|pitch| pitch.f_number),
        [0x220, 0x330, 0x110]
    );
    assert_eq!(fm.ch3_split_pitches.map(|pitch| pitch.block), [2, 3, 1]);
    assert_eq!((fm.timer_a.preload, fm.timer_b.preload), (1023, 255));
    assert!(fm.timer_a.running && fm.timer_b.running);
    assert!(fm.timer_a.overflow && fm.timer_b.overflow && fm.irq);
    assert_eq!(fm.timer_control, 0x4f);
    assert!(fm.dac.enabled && !fm.dac.test_override);
    assert_eq!(fm.dac.sample, -255);

    let psg = view.psg;
    assert_eq!(psg.tones.map(|tone| tone.period), [0x125, 0, 0x047]);
    assert_eq!(psg.tones.map(|tone| tone.attenuation), [3, 15, 4]);
    assert_eq!(
        psg.tones.map(|tone| tone.gated),
        psg.tones.map(|tone| tone.polarity)
    );
    assert_eq!((psg.noise.control, psg.noise.attenuation), (7, 2));
    assert!(psg.noise.lfsr != 0);
    assert_eq!(psg.noise.gated, psg.noise.output);
    assert_eq!(psg.latched_register, 7);

    debug.clear_rule(id).unwrap();
    assert!(!debug.armed());
    for _ in 0..2 {
        assert_eq!(frame(&mut debug, &mut actual), RunOutcome::FrameDone);
        assert_eq!(frame(&mut play, &mut expected), RunOutcome::FrameDone);
        let latest = read(&mut debug);
        assert_eq!(latest.cut, debug.cut());
        assert_eq!(
            latest.opn2.channels[0].operators[0].envelope_stage,
            MdFmEnvelopeStage::Release
        );
        assert!(!latest.opn2.dac.enabled);
        assert_eq!(latest.psg.noise.attenuation, 9);
        assert_eq!(hash(&mut debug.system), hash(&mut play.system));
    }
    assert_same_save(&save(&mut debug), &save(&mut play));
    assert_eq!(actual.frames, expected.frames);
    assert!(actual.frames.windows(2).any(|pair| pair[0] != pair[1]));
}

#[test]
fn md_audio_probe_refuses_integrity_mode_and_power_base_converter() {
    let mut pbc = super::pbc_battery();
    let probe = pbc.probe().unwrap();
    assert_eq!(probe.md_audio_view(), Err(DebugError::Unsupported));
    assert_eq!(
        probe.md_ext().unwrap().md_sound_ram(),
        Err(DebugError::Unsupported)
    );
    let mut native = DebugSession::new(fixture::machine(Board::EARLY_NTSC, &journey(), 1));
    native.integrity_gate.forced = true;
    assert!(native.probe().is_none());
    assert_eq!(native.md_audio_view(), Err(DebugError::Refused));
}

#[test]
fn forward_attachment_and_reloaded_cut_have_the_documented_retirements() {
    for armed in [false, true] {
        for reload in [false, true] {
            let mut debug = DebugSession::new(fixture::machine(Board::EARLY_NTSC, &dual_loop(), 1));
            if armed {
                debug
                    .set_rule(Rule {
                        source: M68K,
                        selector: RuleSelector::Instruction { pc: 0x00ab_cdef },
                    })
                    .unwrap();
            }
            assert_eq!(debug.location(M68K), Err(DebugError::Unavailable));
            assert!(
                debug
                    .registers(M68K)
                    .unwrap()
                    .iter()
                    .all(|r| r.name != "PC")
            );
            pause_at(&mut debug, 2185);
            let owed = debug.location(M68K).unwrap();
            let raw = debug
                .registers(M68K)
                .unwrap()
                .into_iter()
                .find(|r| r.name == "PC")
                .unwrap()
                .value;
            assert_ne!(u64::from(owed.pc), raw);

            if reload {
                let mut image = Image::default();
                debug
                    .save_state(StateContext::SameBinary, &mut image)
                    .unwrap();
                debug
                    .load_state(StateContext::SameBinary, StateSource::Bytes(&image.0))
                    .unwrap();
            }
            assert_eq!(
                u64::from(debug.location(M68K).unwrap().pc),
                if reload { raw } else { owed.pc.into() }
            );
            let id = debug.step(StepUnit::Instruction { master: M68K }).unwrap();
            let reason = next_stop(
                &mut debug,
                &mut Sink {
                    first: 0,
                    frames: Vec::new(),
                },
            );
            assert_eq!(reason.stops[0].rule_id, id);
            assert_eq!(reason.cut, Time::md(if reload { 2395 } else { 2226 }));
        }
    }
}

#[test]
fn pending_pc_admits_new_ids_and_a_load_reopens_the_site() {
    let mut debug = DebugSession::new(fixture::machine(Board::EARLY_NTSC, &dual_loop(), 1));
    let rule = Rule {
        source: M68K,
        selector: RuleSelector::Instruction { pc: 0x11a },
    };
    let mut audio = Sink {
        first: 0,
        frames: Vec::new(),
    };
    let first = debug.set_rule(rule.clone()).unwrap();
    let second = debug.set_rule(rule.clone()).unwrap();
    let held = next_stop(&mut debug, &mut audio);
    assert_eq!(
        held.stops.iter().map(|s| s.rule_id).collect::<Vec<_>>(),
        [first, second]
    );
    assert!(held.stops.iter().all(|s| s.pending));
    let third = debug.set_rule(rule).unwrap();
    let added = next_stop(&mut debug, &mut audio);
    assert_eq!(held.cut, added.cut);
    assert_eq!(added.stops.len(), 1);
    assert_eq!(added.stops[0].rule_id, third);
    debug.clear_rule(second).unwrap();
    let mut file = Image::default();
    debug.save_state(StateContext::File, &mut file).unwrap();
    debug
        .load_state(StateContext::File, StateSource::Bytes(&file.0))
        .unwrap();
    let reopened = next_stop(&mut debug, &mut audio);
    assert_eq!(reopened.cut, held.cut);
    assert_eq!(
        reopened.stops.iter().map(|s| s.rule_id).collect::<Vec<_>>(),
        [first, third]
    );
    debug.reset(ResetKind::Soft).unwrap();
    assert_eq!(next_stop(&mut debug, &mut audio).cut, held.cut);
}

#[test]
fn a_field_step_interrupted_at_a_palette_change_seals_one_retained_field() {
    let mut rom = fixture::header();
    fixture::write(&mut rom, 0xc0_0004, 0x8144, true);
    for color in [0x000e, 0x00e0] {
        fixture::write(&mut rom, 0xc0_0004, 0xc000, true);
        fixture::write(&mut rom, 0xc0_0004, 0, true);
        fixture::write(&mut rom, 0xc0_0000, color, true);
    }
    fixture::emit(&mut rom, &[0x60fe]);
    let mut debug = DebugSession::new(fixture::machine(Board::EARLY_NTSC, &rom, 1));
    let mut baseline = DebugSession::new(fixture::machine(Board::EARLY_NTSC, &rom, 2));
    let bp = debug
        .set_rule(Rule {
            source: M68K,
            selector: RuleSelector::Instruction { pc: 0x130 },
        })
        .unwrap();
    let id = debug.step(StepUnit::Field).unwrap();
    let mut audio = Sink {
        first: 0,
        frames: Vec::new(),
    };
    let stopped = next_stop(&mut debug, &mut audio);
    assert!(stopped.step_pending && !stopped.field_finalized);
    assert_eq!(stopped.stops[0].rule_id, bp);
    let sealed = next_stop(&mut debug, &mut audio);
    assert_eq!(sealed.stops[0].rule_id, id);
    assert!(sealed.field_finalized && !sealed.step_pending);
    let mut expected = Sink {
        first: 0,
        frames: Vec::new(),
    };
    assert_eq!(frame(&mut baseline, &mut expected), RunOutcome::FrameDone);
    let captured = debug.field().unwrap();
    let direct = baseline.field().unwrap();
    assert_eq!(captured.info, direct.info);
    assert_eq!(captured.lines, direct.lines);
    assert_eq!(captured.spans, direct.spans);
    assert_eq!(captured.codes, direct.codes);
    assert_eq!(audio.frames, expected.frames);
    assert_eq!(debug.digests(), baseline.digests());
}

#[test]
fn strict_vdp_fault_preserves_the_field_and_names_the_missing_hack() {
    let mut rom = fixture::header();
    fixture::write(&mut rom, 0xc0_0004, 0x8104, true);
    fixture::write(&mut rom, 0xc0_001c, 0x01c0, true);
    fixture::emit(&mut rom, &[0x60fe]);
    let machine = System::load_image(
        Board::EARLY_NTSC,
        &rom,
        Format::Raw,
        Box::new([]),
        &[],
        MdOptions {
            strict_video: true,
            ..Default::default()
        },
        NonZeroU64::MIN,
    )
    .unwrap();
    let mut debug = DebugSession::new(machine);
    let mut audio = Sink {
        first: 0,
        frames: Vec::new(),
    };
    let fault = next_stop(&mut debug, &mut audio);
    let err = &fault.device_errors[0];
    assert_eq!((err.source, err.code), (VDP, 1));
    assert_eq!(err.diagnostics, [Diagnostic::Value((1 << 8) | (1 << 3))]);
    let prefix = debug.field().unwrap().codes.to_vec();
    debug.step(StepUnit::Field).unwrap();
    let repeated = next_stop(&mut debug, &mut audio);
    assert!(repeated.step_pending && !repeated.field_finalized);
    assert_eq!(repeated.device_errors, fault.device_errors);
    assert_eq!(repeated.cut, fault.cut);
    assert_eq!(repeated.field_target, fault.field_target);
    assert_eq!(debug.field().unwrap().codes, prefix);
    assert!(audio.frames.is_empty());
}

#[test]
fn shared_edge_keeps_both_address_register_changes() {
    let mut rom = fixture::header();
    fixture::emit(
        &mut rom,
        &[
            0x207c, 0x00ff, 0x0100, 0x203c, 0x00ff, 0x0101, 0x2040, 0x1220, 0x60fe,
        ],
    );
    let mut debug = DebugSession::new(fixture::machine(Board::EARLY_NTSC, &rom, 1));
    debug
        .set_rule(Rule {
            source: M68K,
            selector: RuleSelector::Instruction { pc: 0x10e },
        })
        .unwrap();
    let stop = next_stop(
        &mut debug,
        &mut Sink {
            first: 0,
            frames: Vec::new(),
        },
    );
    let hit = &stop.stops[0];
    assert_eq!(stop.cut.edge, hit.at.edge + 1);
    let changes = &hit.activity.as_ref().unwrap().address_registers;
    assert_eq!(
        changes
            .iter()
            .map(|r| (r.name, r.before, r.after))
            .collect::<Vec<_>>(),
        [
            ("A0", 0x00ff_0100, 0x00ff_0101),
            ("A0", 0x00ff_0101, 0x00ff_0100)
        ]
    );
}

#[test]
fn irq_step_reports_acceptance_and_handler_on_both_cpus() {
    for master in [M68K, Z80] {
        let mut rom = fixture::header();
        let handler = if master == M68K {
            rom[0x78..0x7c].copy_from_slice(&0x112_u32.to_be_bytes());
            fixture::write(&mut rom, 0xc0_0004, 0x8164, true);
            fixture::emit(
                &mut rom,
                &[0x46fc, 0x2000, 0x4e72, 0x2000, 0x60fe, 0x7042, 0x4e73],
            );
            0x112
        } else {
            let mut sound = [0; 0x3b];
            sound[..6].copy_from_slice(&[0x3e, 0x10, 0xed, 0x56, 0xfb, 0x76]);
            sound[0x38..].copy_from_slice(&[0x3c, 0xed, 0x4d]);
            fixture::sound_boot(&mut rom, &sound);
            fixture::emit(&mut rom, &[0x60fe]);
            0x38
        };
        let mut debug = DebugSession::new(fixture::machine(Board::EARLY_NTSC, &rom, 1));
        pause_at(&mut debug, 1_000_000);
        let id = debug.step(StepUnit::Instruction { master }).unwrap();
        let mut audio = Sink {
            first: 0,
            frames: Vec::new(),
        };
        let mut result = frame(&mut debug, &mut audio);
        if result == RunOutcome::FrameDone {
            result = frame(&mut debug, &mut audio);
        }
        let RunOutcome::Stopped(stop) = result else {
            panic!("missing IRQ stop")
        };
        let hit = &stop.stops[0];
        assert_eq!(hit.rule_id, id);
        assert!(
            matches!(hit.detail,top_host_api::StopDetail::HandlerEntry{pc,accepted_at:Some(at)} if pc==handler && at.edge<hit.at.edge)
        );
        assert_eq!(hit.location.as_ref().unwrap().pc, handler);
    }
}

#[test]
fn single_view_probe_lends_only_the_original_field() {
    use top_host_api::{ViewId, ViewSet};

    let mut debug = DebugSession::new(fixture::machine(Board::EARLY_NTSC, &journey(), 1));
    pause_at(&mut debug, 1_000_000);
    let probe = debug.probe().unwrap();
    assert_eq!(probe.view_set(), ViewSet::Single);
    assert!(probe.field_for_view(ViewId::RIGHT).is_none());
    let first = probe.field_for_view(ViewId::FIRST).unwrap();
    let original = probe.field().unwrap();
    assert_eq!(first.info, original.info);
    assert_eq!(first.lines, original.lines);
    assert_eq!(first.spans, original.spans);
    assert_eq!(first.codes, original.codes);
    assert_eq!(first.select, original.select);
}

#[test]
fn file_load_inside_a_field_omits_only_the_incomplete_digest() {
    let mut debug = DebugSession::new(fixture::machine(Board::EARLY_NTSC, &journey(), 1));
    pause_at(&mut debug, 1_000_000);
    let mut image = Image::default();
    debug.save_state(StateContext::File, &mut image).unwrap();
    // The load starts a new history: the armed step and the retained view go.
    debug.step(StepUnit::Instruction { master: M68K }).unwrap();
    assert!(debug.field().is_some());
    debug
        .load_state(StateContext::File, StateSource::Bytes(&image.0))
        .unwrap();
    assert!(debug.field().is_none());
    let mut audio = Sink {
        first: debug.system.audio_position(),
        frames: Vec::new(),
    };
    assert_eq!(frame(&mut debug, &mut audio), RunOutcome::FrameDone);
    assert!(!debug.field().unwrap().info.complete);
    assert!(debug.digests().is_none());
    assert_eq!(frame(&mut debug, &mut audio), RunOutcome::FrameDone);
    assert!(debug.field().unwrap().info.complete);
    assert!(debug.digests().is_some());
}

#[test]
fn z80_store_step_reports_the_shared_edge_and_main_long_push_is_visible() {
    let mut rom = fixture::header();
    fixture::emit(&mut rom, &[0x203c, 0x1234, 0x5678, 0xb040, 0x2f00, 0x7207]);
    fixture::sound_boot(&mut rom, &[0x3e, 0x5a, 0x32, 0, 0x10, 0x00, 0x18, 0xfe]);
    fixture::emit(&mut rom, &[0x60fe]);
    let mut debug = DebugSession::new(fixture::machine(Board::EARLY_NTSC, &rom, 1));
    let bp = debug
        .set_rule(Rule {
            source: M68K,
            selector: RuleSelector::Instruction { pc: 0x10a },
        })
        .unwrap();
    let mut audio = Sink {
        first: 0,
        frames: Vec::new(),
    };
    assert_eq!(next_stop(&mut debug, &mut audio).stops[0].rule_id, bp);
    let mut pushed = [0; 4];
    debug.peek(M68K_SPACE, 0x00ff_ffec, &mut pushed).unwrap();
    assert_eq!(pushed, 0x1234_5678u32.to_be_bytes());
    for pc in [2, 5] {
        let id = debug.step(StepUnit::Instruction { master: Z80 }).unwrap();
        let stop = next_stop(&mut debug, &mut audio);
        assert_eq!(stop.stops[0].rule_id, id);
        assert_eq!(stop.stops[0].location.as_ref().unwrap().pc, pc);
        if pc == 5 {
            assert_eq!(stop.cut.edge, stop.stops[0].at.edge + 1);
            let access = stop.stops[0].activity.as_ref().unwrap().access.unwrap();
            assert_eq!(access.address, 5);
        }
        let mut stored = [0];
        debug.peek(Z80_SPACE, 0x1000, &mut stored).unwrap();
        assert_eq!(stored, [if pc == 5 { 0x5a } else { 0 }]);
    }
}

#[test]
fn simultaneous_cpu_breaks_preserve_rank_and_both_rule_ids() {
    let mut rom = fixture::header();
    fixture::sound_boot(&mut rom, &[0x3c, 0x32, 0, 0x10, 0x18, 0xfa]);
    let main = u32::try_from(rom.len()).unwrap() + 2; // BRA after MOVEQ.
    fixture::emit(&mut rom, &[0x7001, 0x60fc]);
    for reverse_priority in [false, true] {
        let board = Board {
            reverse_priority,
            ..Board::EARLY_NTSC
        };
        let mut debug = DebugSession::new(fixture::machine(board, &rom, 1));
        let mut play = fixture::machine(board, &rom, 2);
        let mut anchor = play.slot();
        let bp = Rule {
            source: M68K,
            selector: RuleSelector::Instruction { pc: main },
        };
        let first = debug.set_rule(bp.clone()).unwrap();
        let sound = debug
            .set_rule(Rule {
                source: Z80,
                selector: RuleSelector::Instruction { pc: 4 },
            })
            .unwrap();
        let second = debug.set_rule(bp).unwrap();
        let mut audio = Sink {
            first: 0,
            frames: Vec::new(),
        };
        loop {
            let stop = next_stop(&mut debug, &mut audio);
            assert!(stop.cut.edge < 300_000);
            if stop.stops.len() == 3 {
                let ids = stop.stops.iter().map(|s| s.rule_id).collect::<Vec<_>>();
                assert_eq!(
                    ids,
                    if reverse_priority {
                        [sound, first, second]
                    } else {
                        [first, second, sound]
                    }
                );
                assert!(
                    stop.stops
                        .iter()
                        .all(|s| !s.pending && s.at.edge + 1 == stop.cut.edge)
                );
                assert_eq!(
                    play.run_with_sinks(&mut Play, stop.cut, &mut anchor, &mut (), &mut ()),
                    top_core::RunOutcome::Reached(stop.cut)
                );
                assert_eq!(hash(&mut play), hash(&mut debug.system));
                assert!(next_stop(&mut debug, &mut audio).cut.edge > stop.cut.edge);
                break;
            }
        }
    }
}

#[test]
fn label_break_uses_the_24_bit_address_pins() {
    // Execute a routine in work RAM via a sign-extended 68000 address.
    let mut rom = fixture::header();
    fixture::write(&mut rom, 0x00ff_0000, 0x7003, true);
    fixture::write(&mut rom, 0x00ff_0002, 0x60fe, true);
    fixture::emit(&mut rom, &[0x4ef9, 0xffff, 0x0000]);
    let mut debug = DebugSession::new(fixture::machine(Board::EARLY_NTSC, &rom, 1));
    debug
        .symbols()
        .add_map("work.sym", "m68k ff0000 work")
        .unwrap();
    debug.break_at_label("work").unwrap();
    let mut audio = Sink {
        first: 0,
        frames: Vec::new(),
    };
    debug.integrity_gate.forced = true;
    let refused = next_stop(&mut debug, &mut audio);
    assert_eq!(refused.cut, Time::md(0));
    debug.integrity_gate.forced = false;
    let hit = next_stop(&mut debug, &mut audio).stops.remove(0);
    let at = hit.location.unwrap();
    assert_eq!(at.pc, 0xff_0000);
    assert_eq!(at.bytes, [0x70, 3]);
    assert!(at.complete);
}

#[test]
fn a_listing_goes_on_through_data_and_ends_where_storage_does() {
    let mut rom = fixture::header();
    // MOVEQ #1,D0 / a line-F word, which is no instruction / BRA.S to the MOVEQ
    fixture::emit(&mut rom, &[0x7001, 0xffff, 0x60fa]);
    rom.resize(0x200, 0);
    let end = u32::try_from(rom.len()).unwrap();
    fixture::emit(&mut rom, &[0x7202, 0x23fc]);
    let mut debug = DebugSession::new(fixture::machine(Board::EARLY_NTSC, &rom, 1));
    debug
        .symbols()
        .add_map("data.sym", "m68k 100 main")
        .unwrap();
    assert!(!debug.armed());
    let rows = debug.listing(M68K, 0x100, 3).unwrap();
    let texts: Vec<_> = rows.iter().map(|r| (r.pc, r.text.as_str())).collect();
    assert_eq!(
        texts,
        [
            (0x100, "MOVEQ #1,D0"),
            (0x102, "DC.W $FFFF"),
            (0x104, "BRA.B $000100")
        ]
    );
    assert_eq!(rows[1].bytes, [0xff, 0xff]);
    assert_eq!(rows[1].label, Some(("main".into(), 2)));
    assert_eq!(rows[2].target, Some(("main".into(), 0)));
    assert_eq!(rows[0].target, None);
    // The last word starts a MOVE.L whose operands lie beyond the image.
    // That is the end of what can be read, and no data row.
    let rows = debug.listing(M68K, end, 8).unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!((rows[0].pc, rows[0].text.as_str()), (end, "MOVEQ #2,D1"));
    let id = debug.step(StepUnit::Field).unwrap();
    assert!(debug.armed());
    debug.clear_rule(id).unwrap();
    assert!(!debug.armed());
}

#[test]
fn rewind_discards_the_partial_field_and_armed_step_but_keeps_rules() {
    let mut debug = DebugSession::new(load(&idle(), false, 1));
    assert!(debug.enable_rewind(1024 * 1024));
    debug.capture_rewind().unwrap().unwrap();
    let id = debug
        .set_rule(Rule {
            source: VDP,
            selector: RuleSelector::Field { index: 0 },
        })
        .unwrap();
    debug.step(StepUnit::Field).unwrap();
    pause_at(&mut debug, 500);
    assert!(debug.staging.debug.step_pending());
    assert!(debug.capture_rewind().unwrap().is_none());
    assert_eq!(debug.rewind_available(), 1);
    debug.rewind(1).unwrap();
    assert!(!debug.staging.debug.step_pending());
    let mut audio = Sink {
        first: 0,
        frames: Vec::new(),
    };
    let stop = next_stop(&mut debug, &mut audio);
    assert!(stop.field_finalized);
    assert!(stop.stops.iter().any(|stop| stop.rule_id == id));
    assert!(debug.digests().is_some());
}

fn memory_program() -> Vec<u8> {
    let mut rom = fixture::header();
    rom.resize(0x200, 0);
    rom[4..8].copy_from_slice(&0x200_u32.to_be_bytes());
    fixture::write(&mut rom, 0xff_0004, 0x1234, true);
    fixture::sound_boot(&mut rom, &[0x76, 0x56, 0x78]);
    fixture::write(&mut rom, 0xa1_30f1, 1, false);
    fixture::write(&mut rom, 0x20_0003, 0xab, false);
    fixture::write(&mut rom, 0x20_0005, 0xcd, false);
    fixture::write(&mut rom, 0xa1_30f1, 0, false);
    fixture::write(&mut rom, 0xc0_0004, 0x8104, true);
    for (command, code, word) in [
        (0x4004, 0, 0x3456),
        (0xc002, 0, 0x0a4e),
        (0x4006, 0x0010, 0x02da),
    ] {
        fixture::write(&mut rom, 0xc0_0004, command, true);
        fixture::write(&mut rom, 0xc0_0004, code, true);
        fixture::write(&mut rom, 0xc0_0000, word, true);
    }
    fixture::emit(&mut rom, &[0x60fe]);

    // Odd-lane SRAM at $200001..=$200007. The storage view is dense and
    // stays readable after the test program closes the save gate.
    rom[0x1b0..0x1bc].copy_from_slice(b"RA\xf8\x20\x00\x20\x00\x01\x00\x20\x00\x07");
    rom
}

#[test]
fn md_probe_reads_physical_storage_by_byte_offset() {
    let mut rom = memory_program();
    let mut debug = DebugSession::new(fixture::machine(Board::EARLY_NTSC, &rom, 2));
    debug
        .symbols()
        .add_map("memory.sym", "m68k ff0004 value\nz80 0001 sound")
        .unwrap();
    assert_eq!(
        frame(
            &mut debug,
            &mut Sink {
                first: 0,
                frames: Vec::new()
            }
        ),
        RunOutcome::FrameDone,
    );
    let mut before = Image::default();
    debug
        .save_state(StateContext::SameBinary, &mut before)
        .unwrap();
    let probe = debug.probe().unwrap();
    let space = |name| {
        probe
            .address_spaces()
            .iter()
            .find(|&&(_, label)| name == label)
            .unwrap()
            .0
    };
    let sram = space("SRAM");
    let mut out = [0xff; 2];
    for (name, length, offset, expected) in [
        ("ROM", rom.len() as u64, 0x200, [0x33, 0xfc]),
        ("68000 work RAM", 65536, 4, [0x12, 0x34]),
        ("SRAM", 4, 1, [0xab, 0xcd]),
        ("Z80 RAM", 8192, 1, [0x56, 0x78]),
        ("VRAM", 65536, 4, [0x56, 0x34]),
        ("CRAM", 128, 2, [0x0a, 0x4e]),
        ("VSRAM", 80, 6, [0x02, 0xda]),
    ] {
        let space = space(name);
        assert_eq!(probe.memory_len(space), Some(length), "{name}");
        assert_eq!(probe.peek(space, offset, &mut out), Ok(()), "{name}");
        assert_eq!(out, expected, "{name}");
        assert_eq!(
            probe.peek(space, length - 1, &mut out),
            Err(DebugError::Unavailable),
            "{name}"
        );
        assert_eq!(out, expected, "{name}");
        assert!(probe.peek(space, u64::MAX, &mut out).is_err(), "{name}");
        assert_eq!(
            probe.evaluate_address(space, "value"),
            Err(DebugError::Unsupported)
        );
    }
    assert_eq!(probe.evaluate_address(M68K_SPACE, "value"), Ok(0xff_0004));
    assert_eq!(
        probe.evaluate_address(M68K_SPACE, "peek16be(m68k, m68k:value) + 2"),
        Ok(0x1236)
    );
    assert_eq!(probe.evaluate_address(Z80_SPACE, "z80:sound + 1"), Ok(2));
    assert_eq!(
        probe.evaluate_address(Z80_SPACE, "$10000"),
        Err(DebugError::InvalidTarget)
    );
    assert_eq!(
        probe.evaluate_address(M68K_SPACE, "peek8(m68k, $C00000)"),
        Err(DebugError::Unavailable)
    );
    let mut after = Image::default();
    debug
        .save_state(StateContext::SameBinary, &mut after)
        .unwrap();
    assert_eq!(before.0, after.0);
    assert!(!debug.armed());
    drop(debug);

    rom[0x1b0..0x1bc].fill(0);
    let mut no_save = DebugSession::new(fixture::machine(Board::EARLY_NTSC, &rom, 1));
    let probe = no_save.probe().unwrap();
    assert_eq!(probe.memory_len(sram), None);
    assert!(
        !probe
            .address_spaces()
            .iter()
            .any(|&(space, _)| space == sram)
    );
    out.fill(0xff);
    assert_eq!(probe.peek(sram, 0, &mut out), Err(DebugError::Unavailable));
    assert_eq!(out, [0xff; 2]);
}

#[test]
fn vdp_probe_is_side_effect_free_at_a_running_cut() {
    let mut debug = DebugSession::new(fixture::machine(Board::EARLY_NTSC, &journey(), 1));
    frame(
        &mut debug,
        &mut Sink {
            first: 0,
            frames: Vec::new(),
        },
    );
    let mut before = Image::default();
    debug
        .save_state(StateContext::SameBinary, &mut before)
        .unwrap();
    for _ in 0..4 {
        let v = debug.probe().unwrap().vdp().unwrap();
        assert_eq!(
            (v.vram.len(), v.cram.len(), v.vsram.len()),
            (65536, 128, 80)
        );
        assert_eq!(v.sat_cache.len(), 80);
    }
    let mut after = Image::default();
    debug
        .save_state(StateContext::SameBinary, &mut after)
        .unwrap();
    assert_eq!(
        before.0, after.0,
        "every serialized device and memory block must stay identical"
    );
    assert!(!debug.armed());
}

#[test]
fn palette_edits_wait_for_a_field_boundary_and_locks_override_game_writes() {
    use crate::PaletteEdit;
    let mut session = DebugSession::new(fixture::machine(Board::EARLY_NTSC, &journey(), 1));
    session.set_dac_profile(SYNTHETIC);
    let mut audio = Sink {
        first: 0,
        frames: Vec::new(),
    };
    session
        .step(StepUnit::Instruction { master: M68K })
        .unwrap();
    let stop = next_stop(&mut session, &mut audio);
    assert!(!stop.field_finalized);
    let before = session.vdp().unwrap().cram[2..4].to_vec();
    session
        .edit_palette(PaletteEdit::Set {
            index: 1,
            word: 0xe24,
            locked: true,
        })
        .unwrap();
    assert_eq!(&session.vdp().unwrap().cram[2..4], &before);
    assert_eq!(frame(&mut session, &mut audio), RunOutcome::FrameDone);
    assert_eq!(&session.vdp().unwrap().cram[2..4], &0xe24_u16.to_be_bytes());
    assert_eq!(session.vdp_palette_locks()[1], Some(0xe24));
    // Synthetic game overwrite through the same dirty-stamped storage barrier.
    session.system.debug_set_cram(1, 0x444);
    assert_eq!(frame(&mut session, &mut audio), RunOutcome::FrameDone);
    assert_eq!(&session.vdp().unwrap().cram[2..4], &0xe24_u16.to_be_bytes());
    assert!(session.outside_writes() > 0);
    assert!(
        session
            .integrity()
            .enhancements
            .contains(&top_host_api::EnhancementClass::MachineAltering)
    );
    session.edit_palette(PaletteEdit::ResetLocks).unwrap();
    assert_eq!(session.vdp_palette_locks(), [None; 64]);
    assert_eq!(&session.vdp().unwrap().cram[2..4], &0xe24_u16.to_be_bytes());
    session.system.debug_set_cram(1, 0x444);
    assert_eq!(frame(&mut session, &mut audio), RunOutcome::FrameDone);
    assert_eq!(&session.vdp().unwrap().cram[2..4], &0x444_u16.to_be_bytes());
    session.set_integrity_mode(true).unwrap();
    assert_eq!(
        session.edit_palette(PaletteEdit::Set {
            index: 1,
            word: 0,
            locked: false
        }),
        Err(DebugError::Refused)
    );
}

#[test]
fn palette_live_changes_coalesce_to_one_write_per_entry_at_a_field_boundary() {
    use crate::PaletteEdit;
    let mut session = DebugSession::new(fixture::machine(Board::EARLY_NTSC, &journey(), 1));
    let before = session.vdp().unwrap().cram[2..4].to_vec();
    for word in [0x222, 0x444, 0x666] {
        session
            .edit_palette(PaletteEdit::Set {
                index: 1,
                word,
                locked: false,
            })
            .unwrap();
    }
    assert_eq!(&session.vdp().unwrap().cram[2..4], &before);
    assert!(
        session
            .staging
            .debug
            .apply_boundary_locks(&mut session.system, true)
    );
    assert_eq!(&session.vdp().unwrap().cram[2..4], &0x666_u16.to_be_bytes());
    assert!(
        !session
            .staging
            .debug
            .apply_boundary_locks(&mut session.system, true)
    );
    session
        .edit_palette(PaletteEdit::Set {
            index: 1,
            word: 0x888,
            locked: true,
        })
        .unwrap();
    assert!(
        session
            .staging
            .debug
            .apply_boundary_locks(&mut session.system, true)
    );
    assert!(
        !session
            .staging
            .debug
            .apply_boundary_locks(&mut session.system, false),
        "field-end lock enforcement must not duplicate the live write"
    );
    session.system.debug_set_cram(1, 0x222);
    assert!(
        session
            .staging
            .debug
            .apply_boundary_locks(&mut session.system, false)
    );
    assert_eq!(&session.vdp().unwrap().cram[2..4], &0x888_u16.to_be_bytes());
    // Revert is another live value and unlocks the entry.
    let original = u16::from_be_bytes(before.try_into().unwrap()) & 0xeee;
    session
        .edit_palette(PaletteEdit::Set {
            index: 1,
            word: original,
            locked: false,
        })
        .unwrap();
    assert!(
        session
            .staging
            .debug
            .apply_boundary_locks(&mut session.system, true)
    );
    assert_eq!(&session.vdp().unwrap().cram[2..4], &original.to_be_bytes());
    assert_eq!(session.vdp_palette_locks()[1], None);
}

#[test]
fn palette_capture_is_opt_in_matches_presented_raster_and_preserves_state_and_digests() {
    for mode in [0x8c00, 0x8c81, 0x8c06, 0x8c87] {
        let mut rom = fixture::header();
        fixture::write(&mut rom, 0xc0_0004, 0x8144, true);
        fixture::write(&mut rom, 0xc0_0004, mode, true);
        fixture::write(&mut rom, 0xc0_0004, 0x8721, true);
        fixture::emit(&mut rom, &[0x60fe]);
        let mut plain = DebugSession::new(fixture::machine(Board::EARLY_NTSC, &rom, 1));
        let mut captured = DebugSession::new(fixture::machine(Board::EARLY_NTSC, &rom, 1));
        assert!(plain.palette.is_none());
        assert!(plain.palette_pixels().is_none());
        let before = hash(&mut captured.system);
        captured.capture_palette_pixels(true).unwrap();
        assert_eq!(hash(&mut captured.system), before);
        captured.defer_video(None);
        plain.defer_video(None);
        let mut a = Sink {
            first: 0,
            frames: Vec::new(),
        };
        let mut b = Sink {
            first: 0,
            frames: Vec::new(),
        };
        for _ in 0..3 {
            assert_eq!(frame(&mut plain, &mut a), RunOutcome::FrameDone);
            assert_eq!(frame(&mut captured, &mut b), RunOutcome::FrameDone);
            assert_eq!(plain.digests(), captured.digests());
            assert_eq!(hash(&mut plain.system), hash(&mut captured.system));
            assert!(plain.palette.is_none());
            assert_eq!(plain.staging.output.palette_capture_capacity(), 0);
            let pixels = captured.palette_pixels().unwrap();
            let packet = captured.sealed_video().unwrap();
            let mut surface = Surface::md();
            let image = packet.resolve(&mut surface);
            assert_eq!([pixels.width, pixels.height], [image.width, image.height]);
            assert_eq!(pixels.field, *image.field.unwrap());
            assert_eq!(packet.palette_pixels().unwrap().dots, pixels.dots);
            assert!(pixels.dots.iter().any(|dot| dot & (512 | 63) == 512 | 0x21));
        }
        // A provisional instruction-stop replay must discard its attribution,
        // just as it discards speculative colour codes, before retaining output.
        assert_eq!(frame(&mut plain, &mut a), RunOutcome::FrameDone);
        captured
            .step(StepUnit::Instruction { master: M68K })
            .unwrap();
        let stop = next_stop(&mut captured, &mut b);
        assert!(!stop.field_finalized);
        assert!(captured.sealed_video().unwrap().palette_pixels().is_none());
        captured.step(StepUnit::Field).unwrap();
        assert!(next_stop(&mut captured, &mut b).field_finalized);
        assert_eq!(plain.digests(), captured.digests());
        assert_eq!(hash(&mut plain.system), hash(&mut captured.system));
        assert_eq!(
            captured.palette_pixels().unwrap().field,
            captured.field().unwrap().info
        );
        captured
            .edit_palette(crate::PaletteEdit::Set {
                index: 33,
                word: 0xeee,
                locked: false,
            })
            .unwrap();
        assert_eq!(frame(&mut captured, &mut b), RunOutcome::FrameDone);
        assert!(
            captured
                .field()
                .unwrap()
                .codes
                .iter()
                .any(|code| code.0 & 0x0fff == 0xeee)
        );
        let before = hash(&mut captured.system);
        captured.capture_palette_pixels(false).unwrap();
        assert!(captured.palette.is_none());
        assert_eq!(captured.staging.output.palette_capture_capacity(), 0);
        assert_eq!(hash(&mut captured.system), before);
    }
}

fn ram_watch(
    source: SourceId,
    addresses: core::ops::RangeInclusive<u64>,
    value: Option<u64>,
    action: top_host_api::RuleAction,
) -> Rule {
    use top_host_api::{AccessKind, AccessPhase, AccessSpace};
    Rule {
        source,
        selector: RuleSelector::Access {
            space: AccessSpace::Architectural(if source == M68K {
                M68K_SPACE
            } else {
                Z80_SPACE
            }),
            addresses,
            kind: AccessKind::Write,
            phase: AccessPhase::Post,
            lanes: if source == M68K { 3 } else { 1 },
            value,
            status: None,
            action,
        },
    }
}

#[test]
fn ram_writes_stop_once_at_the_effect_successor_and_continue_like_play() {
    use top_host_api::{
        AccessKind, AccessPhase,
        RuleAction::{Mark, Stop},
        RuleHitCategory, StopDetail,
    };
    let mut rom = fixture::header();
    fixture::write(&mut rom, 0xff_0040, 0x1234, true);
    fixture::write(&mut rom, 0xff_0041, 0xa5, false);
    // LD A,$5A / LD ($3020),A / JR $
    fixture::sound_boot(&mut rom, &[0x3e, 0x5a, 0x32, 0x20, 0x30, 0x18, 0xfe]);
    fixture::emit(&mut rom, &[0x60fe]);
    for capture in [false, true] {
        let new = |id| DebugSession::new(fixture::machine(Board::EARLY_NTSC, &rom, id));
        let mut debug = new(1);
        let mut uninterrupted = new(2);
        let sink = || Sink {
            first: 0,
            frames: Vec::new(),
        };
        let mut audio = sink();
        let mut expected = sink();
        if capture {
            debug.attach_observation(1).unwrap();
            debug
                .set_rule(Rule {
                    source: M68K,
                    selector: RuleSelector::Conditional {
                        trigger: top_host_api::RuleTrigger::Pc(0xff_fffe),
                        options: top_host_api::RuleOptions::default(),
                    },
                })
                .unwrap();
        }
        let watch = ram_watch(M68K, 0xff_0041..=0xff_0041, None, Stop);
        let main = debug.set_rule(watch).unwrap();
        let mark = debug
            .set_rule(ram_watch(M68K, 0xff_0040..=0xff_0042, Some(0x1234), Mark))
            .unwrap();
        let miss = debug
            .set_rule(ram_watch(Z80, 0x3020..=0x3020, Some(0x55), Stop))
            .unwrap();
        let sound = debug
            .set_rule(ram_watch(Z80, 0x301f..=0x3021, Some(0x5a), Stop))
            .unwrap();
        for (id, pc, addr, data, mask) in [
            (main, 0x100, 0xff_0040, 0x1234, 3),
            (main, 0x108, 0xff_0041, 0xa5, 1),
            (sound, 2, 0x3020, 0x5a, 1),
        ] {
            let stop = next_stop(&mut debug, &mut audio);
            assert_eq!(stop.stops.len(), 1);
            let hit = &stop.stops[0];
            assert_eq!(hit.rule_id, id);
            assert!(!hit.pending);
            assert_eq!(stop.cut, Time::md(hit.at.edge + 1));
            assert_eq!(hit.location.as_ref().unwrap().pc, pc);
            assert!(matches!(hit.detail, StopDetail::Access {
                address, lanes, value: Some(value), kind: AccessKind::Write, phase: AccessPhase::Post, ..
            } if (address, lanes, value) == (addr, mask, data)));
            let mut direct = fixture::machine(Board::EARLY_NTSC, &rom, 3);
            let mut slot = direct.slot();
            assert_eq!(
                direct.run_until(&mut Play, stop.cut, &mut slot),
                top_core::RunOutcome::Reached(stop.cut)
            );
            assert_eq!(hash(&mut direct), hash(&mut debug.system));
            let mut byte = [0];
            let (space, at) = if id == main {
                (M68K_SPACE, 0xff_0041)
            } else {
                (Z80_SPACE, 0x1020)
            };
            debug.peek(space, at, &mut byte).unwrap();
            assert_eq!(byte[0], data.to_le_bytes()[0]);
        }
        assert_eq!(frame(&mut debug, &mut audio), RunOutcome::FrameDone);
        assert_eq!(
            frame(&mut uninterrupted, &mut expected),
            RunOutcome::FrameDone
        );
        assert_eq!(hash(&mut uninterrupted.system), hash(&mut debug.system));
        assert_eq!(audio.frames, expected.frames);
        assert_eq!(debug.digests(), uninterrupted.digests());
        assert_eq!(debug.rule_status(miss).unwrap().matches, 0);
        let hits = debug.rule_hits();
        assert_eq!(
            hits.iter().map(|h| h.rule_id).collect::<Vec<_>>(),
            [main, mark, main, sound]
        );
        assert_eq!(hits[1].category, RuleHitCategory::Mark);
        assert_eq!(hits[1].at, hits[0].at);
    }
}

#[test]
#[allow(clippy::too_many_lines)] // Keep the hand-checked replay and provenance assertions together.
fn last_writer_publishes_only_retained_physical_ram_bytes() {
    use top_host_api::{LastWriter, RuleAction::Stop, WriterOrigin};

    let mut rom = fixture::header();
    fixture::write(&mut rom, 0xe0_0040, 0x1234, true);
    fixture::write(&mut rom, 0xff_0041, 0xa5, false);
    fixture::sound_boot(&mut rom, &[0x3e, 0x5a, 0x32, 0x20, 0x30, 0x18, 0xfe]);
    fixture::emit(&mut rom, &[0x60fe]);
    let new = |id| DebugSession::new(fixture::machine(Board::EARLY_NTSC, &rom, id));
    let mut reference = new(1);
    reference
        .set_rule(ram_watch(M68K, 0xff_0041..=0xff_0041, Some(0xa5), Stop))
        .unwrap();
    let mut audio = Sink {
        first: 0,
        frames: Vec::new(),
    };
    let effect = next_stop(&mut reference, &mut audio).stops[0].at;

    let mut debug = new(2);
    let work = debug.last_writer_storage(M68K_SPACE, 0xe0_0040).unwrap().0;
    let sound = debug.last_writer_storage(Z80_SPACE, 0x3020).unwrap().0;
    assert_eq!(
        debug.last_writer_storage(M68K_SPACE, 0xff_0041),
        Some((work, 0x41))
    );
    assert_eq!(
        debug.last_writer_storage(Z80_SPACE, 0x1020),
        Some((sound, 0x1020))
    );
    assert_eq!(debug.last_writer_tracking(), Some(false));
    assert_eq!(debug.last_writer(work, 0x41), Err(DebugError::Unavailable));
    debug.set_last_writer_tracking(true).unwrap();
    let rule = debug
        .set_rule(Rule {
            source: M68K,
            selector: RuleSelector::Instruction { pc: 0xff_fffe },
        })
        .unwrap();
    let run_to = |s: &mut DebugSession, target| {
        s.staging
            .debug
            .run(
                &mut s.system,
                target,
                &mut s.staging.recovery,
                &mut s.staging.output,
                None,
                &mut (),
                &mut (),
            )
            .unwrap();
    };
    let covered = |s: &DebugSession, space, offset| {
        let LastWriter::Covered {
            from,
            through,
            write,
        } = s.last_writer(space, offset).unwrap()
        else {
            panic!("expected a retained write")
        };
        assert_eq!(from, Time::md(0));
        assert_eq!(through, s.cut());
        assert!(write.at.edge < through.edge);
        write
    };

    // Armed execution checks equality on disposable state and runs the byte
    // write at H. That write must leave the preceding word as the last writer.
    run_to(&mut debug, effect);
    assert_eq!(debug.staging.debug.writer_counts(), (2, 1));
    for (offset, value) in [(0x40, 0x12), (0x41, 0x34)] {
        let write = covered(&debug, work, offset);
        assert_eq!((write.source, write.lanes, write.value), (M68K, 3, value));
        assert_eq!(write.origin, WriterOrigin::Instruction { pc: 0x100 });
    }
    assert_eq!(
        debug.last_writer(sound, 0x1020).unwrap(),
        LastWriter::UnknownBeforeCoverage {
            from: Time::md(0),
            through: effect
        }
    );

    // The following stop retains the strict successor after applying the byte.
    debug.clear_rule(rule).unwrap();
    debug
        .set_rule(ram_watch(M68K, 0xff_0041..=0xff_0041, Some(0xa5), Stop))
        .unwrap();
    audio.first = debug.system.audio_position();
    audio.frames.clear();
    let stop = next_stop(&mut debug, &mut audio);
    assert_eq!(stop.cut, Time::md(effect.edge + 1));
    assert_eq!(debug.staging.debug.writer_counts().1, 2);
    let write = covered(&debug, work, 0x41);
    assert_eq!((write.lanes, write.value, write.at), (1, 0xa5, effect));
    assert_eq!(write.origin, WriterOrigin::Instruction { pc: 0x108 });
    assert_eq!(covered(&debug, work, 0x40).value, 0x12);

    // With no rules, the tracking-only pass observes the Z80 and bridge.
    debug.clear_rule(stop.stops[0].rule_id).unwrap();
    assert_eq!(frame(&mut debug, &mut audio), RunOutcome::FrameDone);
    let write = covered(&debug, sound, 0x1020);
    assert_eq!((write.source, write.lanes, write.value), (Z80, 1, 0x5a));
    assert_eq!(write.origin, WriterOrigin::Instruction { pc: 2 });
    assert_eq!(covered(&debug, sound, 0).source, M68K);

    let state = debug.save_slot("writer coverage").unwrap();
    debug.load_slot(&state).unwrap();
    assert_eq!(debug.last_writer_tracking(), Some(true));
    assert_eq!(
        debug.last_writer(work, 0x41).unwrap(),
        LastWriter::UnknownBeforeCoverage {
            from: debug.cut(),
            through: debug.cut()
        }
    );
}

#[test]
fn last_writer_coverage_resets_on_rewind_and_eviction() {
    use top_host_api::LastWriter;
    let mut rom = fixture::header();
    fixture::write(&mut rom, 0xff_0000, 0x7f, false);
    fixture::emit(&mut rom, &[0x60f6]); // Branch back to the write.
    let mut debug = DebugSession::new(fixture::machine(Board::EARLY_NTSC, &rom, 1));
    let offset = debug.last_writer_storage(M68K_SPACE, 0xff_0000).unwrap();
    debug.set_last_writer_tracking(true).unwrap();
    assert!(debug.configure_rewind(4 * 1024 * 1024, 1));
    let mut audio = Sink {
        first: 0,
        frames: Vec::new(),
    };
    let covered = |s: &DebugSession| {
        assert!(matches!(
            s.last_writer(offset.0, offset.1),
            Ok(LastWriter::Covered { .. })
        ));
    };
    let cleared = |s: &DebugSession| {
        assert_eq!(
            s.last_writer(offset.0, offset.1).unwrap(),
            LastWriter::UnknownBeforeCoverage {
                from: s.cut(),
                through: s.cut(),
            }
        );
    };
    for _ in 0..2 {
        assert_eq!(frame(&mut debug, &mut audio), RunOutcome::FrameDone);
        covered(&debug);
        assert!(debug.capture_rewind().unwrap().is_some());
        covered(&debug);
    }
    debug.rewind(1).unwrap();
    cleared(&debug);
    for _ in 0..2 {
        audio.first = debug.system.audio_position();
        audio.frames.clear();
        assert_eq!(frame(&mut debug, &mut audio), RunOutcome::FrameDone);
        covered(&debug);
        assert!(debug.capture_rewind().unwrap().is_some());
    }
    cleared(&debug);
    assert_eq!(debug.last_writer_tracking(), Some(true));
}

#[test]
fn write_marks_do_not_pause_and_invalid_replacements_preserve_the_rule() {
    use top_host_api::{AccessKind, AccessPhase, RuleAction::Mark};
    let mut rom = fixture::header();
    fixture::write(&mut rom, 0xe0_0000, 0x42, false);
    fixture::emit(&mut rom, &[0x60fe]);
    let mut debug = DebugSession::new(fixture::machine(Board::EARLY_NTSC, &rom, 1));
    let watch = ram_watch(M68K, 0xe0_0000..=0xe0_0000, Some(0x42), Mark);
    let id = debug.set_rule(watch.clone()).unwrap();
    for kind in [AccessKind::Read, AccessKind::Write, AccessKind::Execute] {
        let mut bad = watch.clone();
        if let RuleSelector::Access {
            kind: k, phase: p, ..
        } = &mut bad.selector
        {
            *k = kind;
            *p = AccessPhase::Pre;
        }
        assert_eq!(debug.replace_rule(id, bad), Err(DebugError::Unsupported));
    }
    for (cpu, address) in [
        (M68K, 0x100),
        (M68K, 0xc0_0024),
        (Z80, 0x6100),
        (Z80, 0x7f12),
    ] {
        assert_eq!(
            debug.set_rule(ram_watch(cpu, address..=address, None, Mark)),
            Err(DebugError::Unsupported)
        );
    }
    assert_eq!(debug.rules(), [(id, watch)]);
    let mut audio = Sink {
        first: 0,
        frames: Vec::new(),
    };
    assert_eq!(frame(&mut debug, &mut audio), RunOutcome::FrameDone);
    assert_eq!(debug.rule_status(id).unwrap().matches, 1);
    assert_eq!(debug.rule_hits().len(), 1);
    debug.clear_rule(id).unwrap();
    assert!(!debug.armed());
    assert!(debug.rule_hits().is_empty());
}

#[path = "md_access_tests.rs"]
mod access;

mod navigation {
    use super::*;
    use top_host_api::{RuleAction, SourceId, StopDetail, observe::StackFlow};

    struct Journey {
        debug: DebugSession,
        audio: Sink,
        rom: Vec<u8>,
    }
    impl Journey {
        fn new(rom: Vec<u8>) -> Self {
            Self {
                debug: DebugSession::new(fixture::machine(Board::EARLY_NTSC, &rom, 1)),
                audio: Sink {
                    first: 0,
                    frames: Vec::new(),
                },
                rom,
            }
        }
        fn stop(&mut self, id: u64, pending: bool) -> StopReason {
            let stop = (0..3)
                .find_map(|_| match frame(&mut self.debug, &mut self.audio) {
                    RunOutcome::Stopped(stop) => Some(stop),
                    RunOutcome::FrameDone => None,
                })
                .expect("no navigation stop in three fields");
            assert_eq!(stop.stops.len(), 1, "{stop:?}");
            assert_eq!(
                (stop.stops[0].rule_id, stop.step_pending),
                (id, pending),
                "{stop:?}"
            );
            let mut direct = fixture::machine(Board::EARLY_NTSC, &self.rom, 2);
            let mut slot = direct.slot();
            assert_eq!(
                direct.run_until(&mut Play, stop.cut, &mut slot),
                top_core::RunOutcome::Reached(stop.cut)
            );
            assert_eq!(hash(&mut direct), hash(&mut self.debug.system));
            stop
        }
        fn step(&mut self, unit: StepUnit, pc: u32) {
            let id = self.debug.step(unit).unwrap();
            let stop = self.stop(id, false);
            assert_eq!(stop.stops[0].detail, StopDetail::Step(unit), "{stop:?}");
            assert_eq!(stop.stops[0].location.as_ref().unwrap().pc, pc, "{stop:?}");
            assert_eq!(self.debug.clear_rule(id), Err(DebugError::UnknownRule));
        }
        fn finish(mut self) {
            assert_eq!(
                frame(&mut self.debug, &mut self.audio),
                RunOutcome::FrameDone
            );
            let mut reference =
                DebugSession::new(fixture::machine(Board::EARLY_NTSC, &self.rom, 3));
            let mut audio = Sink {
                first: 0,
                frames: Vec::new(),
            };
            while reference.cut().edge < self.debug.cut().edge {
                assert_eq!(frame(&mut reference, &mut audio), RunOutcome::FrameDone);
            }
            assert_eq!(hash(&mut reference.system), hash(&mut self.debug.system));
            assert_eq!(self.debug.digests(), reference.digests());
            assert_eq!(self.audio.frames, audio.frames);
        }
    }

    fn recursive() -> Journey {
        let mut rom = fixture::header();
        // MOVEQ #3,D0 / BSR routine / loop / NOP
        // routine: SUBQ.B #1,D0 / BEQ done / BSR routine / done: RTS
        fixture::emit(
            &mut rom,
            &[
                0x7003, 0x6104, 0x60fe, 0x4e71, 0x5300, 0x6702, 0x61fa, 0x4e75,
            ],
        );
        Journey::new(rom)
    }

    fn run_to(master: SourceId, pc: u32) -> StepUnit {
        StepUnit::RunTo { master, pc }
    }

    #[test]
    fn recursive_return_pc_requires_the_original_sp_even_after_a_break() {
        let mut j = recursive();
        j.step(run_to(M68K, 0x10c), 0x10c);
        let bp = j
            .debug
            .set_rule(Rule {
                source: M68K,
                selector: RuleSelector::Instruction { pc: 0x10e },
            })
            .unwrap();
        let over = j.debug.step(StepUnit::Over { master: M68K }).unwrap();
        j.stop(bp, true);
        j.debug.clear_rule(bp).unwrap();
        let stop = j.stop(over, false);
        assert_eq!(stop.stops[0].location.as_ref().unwrap().pc, 0x10e);
        assert_eq!(j.debug.system.main_registers().ssp, 0xff_ffec);
        let history = j.debug.call_history(M68K).unwrap();
        assert_eq!(history.events.len(), 5, "{history:?}");
        j.step(StepUnit::Out { master: M68K }, 0x104);
        j.finish();
    }

    #[test]
    fn conditional_z80_call_watch_and_return() {
        let mut rom = fixture::header();
        // LD SP,$1800 / XOR A / CALL NZ,12 / CALL Z,12 / JR $
        // RST $10 / RET / padding / RET NZ (not taken) / RET Z
        fixture::sound_boot(
            &mut rom,
            &[
                0x31, 0, 0x18, 0xaf, 0xc4, 12, 0, 0xcc, 12, 0, 0x18, 0xfe, 0xd7, 0xc9, 0, 0, 0xc0,
                0xc8,
            ],
        );
        fixture::emit(&mut rom, &[0x60fe]);
        for out in [false, true] {
            let mut j = Journey::new(rom.clone());
            j.debug.attach_observation(1).unwrap();
            j.step(run_to(Z80, 3), 3);
            j.step(StepUnit::Over { master: Z80 }, 4);
            j.step(StepUnit::Over { master: Z80 }, 7);
            assert!(j.debug.call_history(Z80).unwrap().events.is_empty());
            if out {
                j.step(run_to(Z80, 12), 12);
                j.step(StepUnit::Out { master: Z80 }, 10);
            } else {
                let watch = j
                    .debug
                    .set_rule(ram_watch(Z80, 0x17ff..=0x17ff, None, RuleAction::Stop))
                    .unwrap();
                let over = j.debug.step(StepUnit::Over { master: Z80 }).unwrap();
                j.stop(watch, true);
                j.debug.clear_rule(watch).unwrap();
                let stop = j.stop(over, false);
                assert_eq!(stop.stops[0].location.as_ref().unwrap().pc, 10, "{stop:?}");
            }
            let history = j.debug.call_history(Z80).unwrap();
            assert_eq!(history.events.len(), 4, "{history:?}");
            j.finish();
        }
    }

    #[test]
    fn trap_returns_after_a_nested_vblank_interrupt() {
        let mut rom = fixture::header();
        rom[0x80..0x84].copy_from_slice(&0x110_u32.to_be_bytes());
        rom[0x78..0x7c].copy_from_slice(&0x116_u32.to_be_bytes());
        fixture::write(&mut rom, 0xc0_0004, 0x8164, true);
        // TRAP #0 / loop / padding. Trap handler waits for level 6 and
        // returns. VBlank handler sets D0 and returns into the trap handler.
        fixture::emit(
            &mut rom,
            &[
                0x4e40, 0x60fe, 0x4e71, 0x4e71, 0x4e72, 0x2000, 0x4e73, 0x7042, 0x4e73,
            ],
        );
        let mut j = Journey::new(rom);
        j.step(run_to(M68K, 0x108), 0x108);
        j.step(StepUnit::Over { master: M68K }, 0x10a);
        assert_eq!(j.debug.system.main_registers().d[0], 0x42);
        let history = j.debug.call_history(M68K).unwrap();
        assert!(
            matches!(history.events.as_slice(), [(trap,_),(irq,_),(inner,_),(outer,_)]
            if matches!(trap.flow, StackFlow::Exception { vector: 32, .. })
            && irq.flow == StackFlow::Interrupt && matches!(inner.flow, StackFlow::Return { .. })
            && matches!(outer.flow, StackFlow::Return { .. })),
            "{history:?}"
        );
        j.finish();
    }

    #[test]
    fn jsr_and_direct_stack_move_survive_history_loss() {
        let mut rom = fixture::header();
        // NOP / MOVEA.L #$FF8000,A7 / JSR $110.L / BRA.S * / RTS
        fixture::emit(
            &mut rom,
            &[
                0x4e71, 0x2e7c, 0xff, 0x8000, 0x4eb9, 0, 0x110, 0x60fe, 0x4e75,
            ],
        );
        let mut j = Journey::new(rom);
        j.step(run_to(M68K, 0x108), 0x108);
        assert!(j.debug.call_history(M68K).unwrap().approximate);
        j.step(StepUnit::Over { master: M68K }, 0x10e);
        let mut image = Image::default();
        j.debug.save_state(StateContext::File, &mut image).unwrap();
        j.debug.step(run_to(M68K, 0x110)).unwrap();
        j.debug
            .load_state(StateContext::File, StateSource::Bytes(&image.0))
            .unwrap();
        assert!(!j.debug.armed());
        assert_eq!(
            j.debug.call_history(M68K).unwrap(),
            top_host_api::CallHistory::default()
        );
    }

    #[test]
    fn rewind_pause_and_replacement_remove_only_the_private_rule() {
        let mut j = recursive();
        assert!(j.debug.enable_rewind(8 * 1024 * 1024));
        j.debug.capture_rewind().unwrap().unwrap();
        let bp = j
            .debug
            .set_rule(Rule {
                source: M68K,
                selector: RuleSelector::Instruction { pc: 0x108 },
            })
            .unwrap();
        let cursor = j.debug.step(run_to(M68K, 0x104)).unwrap();
        let stop = j.stop(bp, true);
        assert!(!j.debug.call_history(M68K).unwrap().events.is_empty());
        assert_eq!(j.debug.pause().unwrap(), stop.cut);
        assert_eq!(j.debug.clear_rule(cursor), Err(DebugError::UnknownRule));
        let out = j.debug.step(StepUnit::Out { master: M68K }).unwrap();
        assert_eq!(
            j.debug.step(run_to(Z80, 0x1_0000)),
            Err(DebugError::InvalidTarget)
        );
        j.debug.pause_handle().unwrap().request();
        assert!(!next_stop(&mut j.debug, &mut j.audio).step_pending);
        assert_eq!(j.debug.clear_rule(out), Err(DebugError::UnknownRule));
        let cursor = j.debug.step(run_to(M68K, 0x104)).unwrap();
        j.debug.step(StepUnit::Over { master: M68K }).unwrap();
        assert_eq!(j.debug.clear_rule(cursor), Err(DebugError::UnknownRule));
        j.debug.rewind(1).unwrap();
        assert_eq!(
            j.debug.call_history(M68K).unwrap(),
            top_host_api::CallHistory::default()
        );
        j.stop(bp, false);
        j.debug.clear_rule(bp).unwrap();
        assert!(!j.debug.armed());
        j.finish();
    }

    #[test]
    fn unreachable_cursor_expires_at_the_sixtieth_field_end() {
        let mut rom = fixture::header();
        fixture::emit(&mut rom, &[0x4e72, 0x2700]);
        let mut j = Journey::new(rom);
        let unit = run_to(M68K, 0x200);
        let id = j.debug.step(unit).unwrap();
        for _ in 1..60 {
            assert_eq!(frame(&mut j.debug, &mut j.audio), RunOutcome::FrameDone);
        }
        let stop = next_stop(&mut j.debug, &mut j.audio);
        assert!(stop.field_finalized && !stop.step_pending);
        assert_eq!(stop.stops[0].rule_id, id);
        assert_eq!(
            stop.stops[0].detail,
            StopDetail::StepLimit { unit, fields: 60 }
        );
        assert!(!j.debug.armed());
    }

    #[test]
    fn z80_must_restore_the_callers_bank() {
        let mut rom = fixture::header();
        // Return with the right PC and SP but bank $100. Shift in nine
        // zeroes and revisit the same PC. Only the second visit qualifies.
        let mut z = vec![0x31, 0, 0x18, 0xcd, 0x30, 0, 0xaf];
        for _ in 0..9 {
            z.extend([0x32, 0, 0x60]);
        }
        z.extend([0xc3, 6, 0]);
        z.resize(0x30, 0);
        z.extend([0x3e, 1, 0x32, 0, 0x60, 0xc9]);
        fixture::sound_boot(&mut rom, &z);
        fixture::emit(&mut rom, &[0x60fe]);
        let mut j = Journey::new(rom);
        j.step(run_to(Z80, 3), 3);
        j.step(StepUnit::Over { master: Z80 }, 6);
        assert_eq!(j.debug.system.sound_registers().a, 0);
        j.finish();
    }

    #[test]
    fn z80_step_out_ignores_nested_interrupt_and_recursive_returns() {
        let mut rom = fixture::header();
        // LD SP,$1800 / LD B,3 / CALL 10 / JR $
        // DEC B / CALL NZ,10 / RET NZ / IM 1 / EI / HALT / RET
        // Only the innermost frame waits. The handler's OR 1 clears Z
        // so the two outer frames take their conditional returns.
        let mut sound = [0; 0x3c];
        sound[..20].copy_from_slice(&[
            0x31, 0, 0x18, 6, 3, 0xcd, 10, 0, 0x18, 0xfe, 5, 0xc4, 10, 0, 0xc0, 0xed, 0x56, 0xfb,
            0x76, 0xc9,
        ]);
        sound[0x38..].copy_from_slice(&[0xf6, 1, 0xed, 0x4d]);
        fixture::sound_boot(&mut rom, &sound);
        fixture::emit(&mut rom, &[0x60fe]);
        let mut j = Journey::new(rom);
        j.step(run_to(Z80, 10), 10);
        j.step(StepUnit::Out { master: Z80 }, 8);
        let history = j.debug.call_history(Z80).unwrap();
        assert_eq!(history.events.len(), 8, "{history:?}");
        assert!(
            history
                .events
                .iter()
                .any(|(b, _)| b.flow == StackFlow::Interrupt)
        );
        j.finish();
    }
}

fn kdebug_fixture() -> Vec<u8> {
    fn word(rom: &mut Vec<u8>, word: u16) {
        fixture::write(rom, 0xc0_0004, word, true);
    }
    fn alert(rom: &mut Vec<u8>, bytes: &[u8]) {
        for byte in bytes.iter().copied().chain([0]) {
            word(rom, 0x9e00 | u16::from(byte));
        }
    }

    let mut rom = fixture::header();
    alert(&mut rom, b"before");
    alert(&mut rom, b"0000CAFE"); // The eight character writes of AlertNumber.
    word(&mut rom, 0x9f80);
    fixture::emit(&mut rom, &[0x4e71, 0x4e71]); // NOP; NOP.
    word(&mut rom, 0x9f40);
    word(&mut rom, 0x9d00);
    alert(&mut rom, b"after");
    fixture::emit(&mut rom, &[0x60fe]); // BRA.S to itself.
    rom
}

#[test]
fn kdebug_halt_replays_to_the_write_and_publishes_only_retained_lines() {
    use top_host_api::StopDetail;

    let rom = kdebug_fixture();
    let new = |id| DebugSession::new(fixture::machine(Board::EARLY_NTSC, &rom, id));
    let mut debug = new(1);
    let mut play = new(2);
    let mut audio = Sink {
        first: 0,
        frames: Vec::new(),
    };
    assert!(!debug.kdebug_console().unwrap().enabled);
    debug.set_kdebug_console(true).unwrap();

    // Discovery runs past Halt and the following alert before it selects
    // the halt's post-write cut. The retained replay ends before that alert.
    let stop = next_stop(&mut debug, &mut audio);
    let [hit] = stop.stops.as_slice() else {
        panic!("expected one KDebug stop")
    };
    assert_eq!(hit.source, M68K);
    assert_eq!(hit.detail, StopDetail::KDebugHalt);
    assert_eq!(stop.cut, Time::md(hit.at.edge + 1));
    assert!(!hit.pending);
    let view = debug.kdebug_console().unwrap();
    let lines: Vec<_> = view.lines.iter().map(|line| line.text.as_ref()).collect();
    assert_eq!(
        lines,
        [
            "before",
            "0000CAFE",
            "Timer: 90 68000 cycles (630 MD ticks)"
        ]
    );
    assert!(
        view.lines
            .windows(2)
            .all(|pair| pair[0].at.edge < pair[1].at.edge)
    );
    assert!(view.lines.last().unwrap().at.edge < hit.at.edge);

    // Direct Play reaches the same cut with identical canonical state.
    let mut slot = play.system.slot();
    assert_eq!(
        play.system.run_until(&mut Play, stop.cut, &mut slot),
        top_core::RunOutcome::Reached(stop.cut)
    );
    assert_eq!(hash(&mut debug.system), hash(&mut play.system));
    assert!(play.kdebug_console().unwrap().lines.is_empty());

    assert_eq!(frame(&mut debug, &mut audio), RunOutcome::FrameDone);
    let view = debug.kdebug_console().unwrap();
    assert_eq!(view.lines.len(), 4);
    assert_eq!(view.lines[3].text.as_ref(), "after");
    assert!(view.lines[3].at.edge > hit.at.edge);

    debug.clear_kdebug_console().unwrap();
    let cleared = debug.kdebug_console().unwrap();
    assert!(cleared.enabled && cleared.lines.is_empty() && cleared.dropped == 0);

    let mut disabled = new(3);
    let mut audio = Sink {
        first: 0,
        frames: Vec::new(),
    };
    assert_eq!(frame(&mut disabled, &mut audio), RunOutcome::FrameDone);
    assert!(!disabled.kdebug_console().unwrap().enabled);
    assert_eq!(hash(&mut debug.system), hash(&mut disabled.system));
}

#[test]
fn kdebug_ignores_speculative_and_replayed_fields() {
    for phase in [ExecutionPhase::Speculative, ExecutionPhase::Replay] {
        let rom = kdebug_fixture();
        let mut debug = DebugSession::new(fixture::machine(Board::EARLY_NTSC, &rom, 1));
        debug.set_kdebug_console(true).unwrap();
        let mut state = Image::default();
        debug
            .save_state(StateContext::SameBinary, &mut state)
            .unwrap();
        let mut audio = Sink {
            first: 0,
            frames: Vec::new(),
        };
        assert_eq!(
            debug.run_frame(
                RunControl { phase, ..RUN },
                &mut FrameOutputs {
                    video: VideoOut::None,
                    audio: &mut audio,
                    effects: &mut Effects,
                },
            ),
            RunOutcome::FrameDone
        );
        assert!(debug.kdebug_console().unwrap().lines.is_empty());
        debug
            .load_state(StateContext::SameBinary, StateSource::Bytes(&state.0))
            .unwrap();
        audio.first = debug.system.audio_position();
        audio.frames.clear();
        assert_eq!(next_stop(&mut debug, &mut audio).stops.len(), 1);
        assert_eq!(debug.kdebug_console().unwrap().lines.len(), 3);
    }
}

#[test]
fn kdebug_halt_ties_with_a_breakpoint_on_the_same_vdp_write() {
    use top_host_api::{
        RuleOptions, RuleTrigger, StopDetail,
        observe::{CLAIM_VDP_CONTROL, KIND_VDP_CONTROL},
    };

    let rom = kdebug_fixture();
    let mut debug = DebugSession::new(fixture::machine(Board::EARLY_NTSC, &rom, 1));
    debug.set_kdebug_console(true).unwrap();
    let rule = debug
        .set_rule(Rule {
            source: M68K,
            selector: RuleSelector::Conditional {
                trigger: RuleTrigger::Event {
                    kind: KIND_VDP_CONTROL,
                    claim: Some(CLAIM_VDP_CONTROL),
                },
                options: RuleOptions {
                    condition: Some("value == $9d00".into()),
                    action: top_host_api::RuleAction::Stop,
                    ..RuleOptions::default()
                },
            },
        })
        .unwrap();
    let mut audio = Sink {
        first: 0,
        frames: Vec::new(),
    };
    let stop = next_stop(&mut debug, &mut audio);
    let [halt, breakpoint] = stop.stops.as_slice() else {
        panic!("expected both KDebug halt and breakpoint");
    };
    assert_eq!(halt.detail, StopDetail::KDebugHalt);
    assert_eq!(breakpoint.rule_id, rule);
    assert_eq!(breakpoint.at, halt.at);
    assert_eq!(stop.cut, Time::md(halt.at.edge + 1));
    assert_eq!(frame(&mut debug, &mut audio), RunOutcome::FrameDone);
}

#[test]
fn kdebug_soft_reset_discards_only_unfinished_decoder_state() {
    let mut rom = fixture::header();
    // The restarted program first issues the terminators that would reveal
    // any partial message or timer that survived the reset.
    for word in [
        0x9f40, 0x9e00, 0x9e4f, 0x9e4b, 0x9e00, 0x9f80, 0x9e78, 0x9d00,
    ] {
        fixture::write(&mut rom, 0xc0_0004, word, true);
    }
    fixture::emit(&mut rom, &[0x60fe]);
    for delay in [0, 32] {
        let mut debug = DebugSession::new(fixture::machine(Board::EARLY_NTSC, &rom, 1));
        debug.set_kdebug_console(true).unwrap();
        let mut audio = Sink {
            first: 0,
            frames: Vec::new(),
        };
        let before = next_stop(&mut debug, &mut audio);
        assert_eq!(debug.kdebug_console().unwrap().lines.len(), 1);
        debug
            .push_event(HostEvent {
                at: Some(Time::md(before.cut.edge + delay)),
                kind: HostEventKind::Reset(top_host_api::ResetKind::Soft),
            })
            .unwrap();
        let after = next_stop(&mut debug, &mut audio);
        assert!(after.cut.edge > before.cut.edge);
        assert_eq!(after.stops[0].detail, top_host_api::StopDetail::KDebugHalt);
        let view = debug.kdebug_console().unwrap();
        let lines: Vec<_> = view.lines.iter().map(|line| line.text.as_ref()).collect();
        assert_eq!(lines, ["OK", "OK"]);
        assert!(view.lines[0].at.edge < before.cut.edge);
        assert!(view.lines[1].at.edge > before.cut.edge);
    }
}
