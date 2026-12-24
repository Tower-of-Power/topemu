// SPDX-License-Identifier: MPL-2.0

use alloc::{vec, vec::Vec};
use top_core::av::{
    Aperture, FieldInfo, FrameSink, Parity, PixelCode, SourceId, Span, VideoStandard,
};
use top_host_api::{AudioSink, Effect, EffectSink, Probe};

use super::*;

fn boot() -> PceSession {
    let mut rom = vec![0; 8192];
    rom[..3].copy_from_slice(&[0x4c, 0x00, 0xe0]);
    rom[0x1ffe..].copy_from_slice(&0xe000u16.to_le_bytes());
    PceSession::boot(PceProfile::default(), &rom, NonZeroU64::MIN).unwrap()
}

#[derive(Default)]
struct Audio {
    first: Option<u64>,
    samples: Vec<[i16; 2]>,
}

impl AudioSink for Audio {
    fn push(&mut self, batch: PcmBatch<'_>) {
        assert_eq!(batch.rate, PCM_RATE);
        assert_eq!(
            *self.first.get_or_insert(batch.first) + self.samples.len() as u64,
            batch.first
        );
        self.samples.extend_from_slice(batch.frames);
    }
}

struct Effects;
impl EffectSink for Effects {
    fn stage(&mut self, _: Effect) {
        unreachable!("HuCard emitted a host effect")
    }
}

fn frame(session: &mut PceSession, audio: &mut Audio) -> top_host_api::FieldInfo {
    let mut out = FrameOutputs {
        video: VideoOut::None,
        audio,
        effects: &mut Effects,
    };
    assert_eq!(
        session.run_frame(
            RunControl {
                video: true,
                audio: true,
                audio_never_needed: false,
                phase: ExecutionPhase::Retained,
            },
            &mut out
        ),
        RunOutcome::FrameDone
    );
    let VideoOut::Software(frame) = out.video else {
        panic!("expected a PC Engine frame")
    };
    *frame.field.unwrap()
}

fn state(session: &mut PceSession, ctx: StateContext) -> Vec<u8> {
    session.save_bytes(ctx).unwrap().to_vec()
}

struct BreakAtEntry;

impl top_core::Observer for BreakAtEntry {
    const ENABLED: bool = true;
    type Reason = Vec<top_core::RuleMatch<()>>;

    fn event(&mut self, _: u8, _: &top_core::Event) {}
    fn apply(&mut self, _: u16, _: &top_core::Apply) {}

    fn probe(&mut self, event: &top_core::ProbeEvent, _: bool) -> top_core::Flow<Self::Reason> {
        if matches!(event, top_core::ProbeEvent::Insn { pc: 0xe000, .. }) {
            top_core::Flow::Stop(vec![top_core::RuleMatch {
                rule_id: 1,
                reason: (),
            }])
        } else {
            top_core::Flow::Continue
        }
    }
}

impl top_core::Rewind for BreakAtEntry {
    type Mark = ();

    fn mark(&mut self) -> Self::Mark {}
    fn rewind(&mut self, (): &Self::Mark) {}
}

#[test]
fn armed_entry_keeps_the_committed_av_prefix() {
    let mut plain = boot();
    let mut armed = boot();
    let mut inspect = top_core::Inspect::trace(BreakAtEntry, top_core::TableKind::Exact);
    inspect.stopping = true;
    let outcome = armed
        .inspect_to(&mut inspect, Time::pce(Grid::LINE))
        .unwrap();
    let top_core::RunOutcome::Stopped { cut, stops } = outcome else {
        panic!("expected a CPU entry breakpoint");
    };
    assert_eq!(armed.cut(), cut);
    assert!(!stops.is_empty());
    assert!(frame(&mut armed, &mut Audio::default()).complete);
    frame(&mut plain, &mut Audio::default());
    assert_eq!(armed.state_hash().unwrap(), plain.state_hash().unwrap());
    assert_eq!(armed.digests(), plain.digests());
}

#[test]
fn checkpoint_keeps_prefix_file_load_drops_it_and_rejection_is_atomic() {
    let mut direct = boot();
    let mut split = boot();
    let mut audio = Audio::default();
    frame(&mut direct, &mut audio);
    let expected = direct.digests();
    let hash = direct.state_hash().unwrap();
    assert!(expected.is_some());
    assert_eq!(audio.first, Some(0));
    assert_eq!(audio.samples.len() as u64, (Grid::FIELD - 1) / Grid::PCM);

    split
        .advance_to(Time::pce(Grid::LINE * 15 + Grid::PCM))
        .unwrap();
    let mut slot = split.checkpoint().unwrap();
    let file = state(&mut split, StateContext::File);
    let positional = state(&mut split, StateContext::SameBinary);
    let prefix_root = split.state_hash().unwrap();
    let mut bad = file.clone();
    *bad.last_mut().unwrap() ^= 1;
    assert!(split.load_bytes(StateContext::File, &bad).is_err());
    assert_eq!(split.state_hash().unwrap(), prefix_root);
    assert!(frame(&mut split, &mut Audio::default()).complete);
    assert_eq!(split.digests(), expected);
    split.restore_checkpoint(&mut slot).unwrap();
    assert!(frame(&mut split, &mut Audio::default()).complete);
    assert_eq!(split.digests(), expected);

    for (context, bytes) in [
        (StateContext::SameBinary, positional),
        (StateContext::File, file),
    ] {
        split.load_bytes(context, &bytes).unwrap();
        assert_eq!(split.state_hash().unwrap(), prefix_root);
        assert!(!frame(&mut split, &mut Audio::default()).complete);
        assert_eq!(split.digests(), None);
        assert_eq!(split.state_hash().unwrap(), hash);
    }
}

#[test]
fn run_ahead_keeps_authoritative_audio_and_rewind_repeats_digests() {
    let mut direct = boot();
    let mut predict = boot();
    predict.set_run_ahead(NonZeroU8::new(1));
    assert!(predict.configure_rewind(8 << 20, 4));
    predict.capture_rewind().unwrap().unwrap();
    let mut plain_audio = Audio::default();
    let mut predicted_audio = Audio::default();
    for index in 0..2 {
        let plain = frame(&mut direct, &mut plain_audio);
        let ahead = frame(&mut predict, &mut predicted_audio);
        assert_eq!(plain.index, index);
        assert_eq!(ahead.index, index + 1);
        assert_eq!(
            predict.retained_picture().unwrap().field.unwrap().index,
            index
        );
        assert_eq!(predict.digests(), direct.digests());
        assert_eq!(predict.state_hash().unwrap(), direct.state_hash().unwrap());
        predict.capture_rewind().unwrap().unwrap();
    }
    assert_eq!(plain_audio.first, predicted_audio.first);
    assert_eq!(plain_audio.samples, predicted_audio.samples);
    predict.rewind(1).unwrap();
    assert_eq!(predict.cut(), Time::pce(Grid::FIELD));
    assert_eq!(predict.retained_picture().unwrap().field.unwrap().index, 0);
    let mut replayed_audio = Audio::default();
    frame(&mut predict, &mut replayed_audio);
    assert_eq!(predict.digests(), direct.digests());
    assert_eq!(predict.state_hash().unwrap(), direct.state_hash().unwrap());
    let first = usize::try_from(replayed_audio.first.unwrap()).unwrap();
    assert_eq!(replayed_audio.samples, plain_audio.samples[first..]);
}

#[test]
fn a_packed_rewind_picture_is_small_and_comes_back_exactly() {
    let mut session = boot();
    session.set_viewport(PceViewport::FullRaster);
    assert!(session.configure_rewind(8 << 20, 4));
    frame(&mut session, &mut Audio::default());
    let shown = session.retained_picture().unwrap();
    let (pixels, info) = (shown.pixels.to_vec(), *shown.field.unwrap());
    let shape = (shown.width, shown.height, shown.pitch);

    let capture = session.capture_rewind().unwrap().unwrap();
    let raw = session.rewind_storage().1;
    assert!(raw > pixels.len());
    assert!(session.accept_rewind(capture.compress().unwrap()));
    let packed = session.rewind_storage().1;
    assert!(packed + pixels.len() / 2 < raw, "{packed} of {raw}");

    frame(&mut session, &mut Audio::default());
    // The next capture counts what the packed picture takes.
    let counters = session.capture_rewind().unwrap().unwrap().counters();
    assert!(counters.picture_bytes < 2 * pixels.len());
    session.rewind(1).unwrap();
    let back = session.retained_picture().unwrap();
    assert_eq!((back.width, back.height, back.pitch), shape);
    assert_eq!(*back.field.unwrap(), info);
    assert_eq!(back.pixels, pixels.as_slice());
}

#[test]
fn movie_replays_timed_pad_and_reset_in_acceptance_order() {
    let mut recorded = boot();
    let mut replayed = boot();
    let admission = Time::pce(Grid::PCM + 5);
    let effect = Time::pce(Grid::LINE + 13);
    let pad = |buttons| HostEventKind::Pad { port: 0, buttons };
    recorded
        .push_event(HostEvent {
            at: Some(effect),
            kind: pad(1 << 8),
        })
        .unwrap();
    recorded.begin_movie().unwrap();
    recorded.advance_to(admission).unwrap();
    for kind in [pad(1), HostEventKind::Reset(ResetKind::Soft), pad(1 << 3)] {
        recorded
            .push_event(HostEvent {
                at: Some(effect),
                kind,
            })
            .unwrap();
    }
    assert_eq!(
        recorded.push_event(HostEvent {
            at: Some(Time::nes(1)),
            kind: pad(0)
        }),
        Err(EventError::Unsupported)
    );
    let movie = recorded.finish_movie().unwrap();
    assert_eq!(
        movie
            .entries()
            .iter()
            .map(|event| event.ordinal)
            .collect::<Vec<_>>(),
        [1, 2, 3]
    );
    let movie = PceMovie::decode(&movie.encode().unwrap()).unwrap();
    movie.restore_start(&mut replayed).unwrap();
    let mut cursor = 0;
    movie.replay_due(&mut replayed, &mut cursor).unwrap();
    assert_eq!(cursor, 0);
    replayed.advance_to(admission).unwrap();
    movie.replay_due(&mut replayed, &mut cursor).unwrap();
    assert_eq!(cursor, 3);
    assert_eq!(
        recorded.state_hash().unwrap(),
        replayed.state_hash().unwrap()
    );
    frame(&mut recorded, &mut Audio::default());
    frame(&mut replayed, &mut Audio::default());
    assert_eq!(
        recorded.state_hash().unwrap(),
        replayed.state_hash().unwrap()
    );
    assert_eq!(recorded.digests(), replayed.digests());
}

#[test]
fn master_clock_raster_preserves_mixed_dots_and_both_heights() {
    let mut cap = Capture::new(Time::pce(0), 0);
    let tag = SourceId::PceVce.pixel_tag();
    let red = PixelCode(tag | (7 << 3));
    let gray = PixelCode(tag | 0x600 | 7);
    let border_blue = PixelCode(tag | 0x200 | 7);
    let raster = 14;
    let start = u64::from(raster) * Grid::LINE + 120 * Grid::MASTER;
    cap.span(
        Span {
            raster,
            start,
            period: Grid::DOT[0],
        },
        &[red],
    );
    cap.span(
        Span {
            raster,
            start: start + 4 * Grid::MASTER,
            period: Grid::DOT[1],
        },
        &[gray, border_blue],
    );
    for lines in [262, 263] {
        let field = cap.field(FieldInfo {
            index: 0,
            start: 0,
            end: lines * Grid::LINE,
            parity: Parity::Progressive,
            standard: VideoStandard::Ntsc,
            aperture: Aperture::FullRaster,
            aligned: true,
            complete: true,
            start_cut: None,
        });
        let picture = Picture::render(&field);
        let full = picture.frame(PceViewport::FullRaster);
        let cropped = picture.frame(PceViewport::Active);
        assert_eq!((full.width, u64::from(full.height)), (1365, lines));
        assert_eq!((cropped.width, cropped.height), (1216, 242));
        assert_eq!(cropped.aspect, ratio(1216 * 5, 242 * 16));
        let expected = [0xff_0000u32; 4]
            .into_iter()
            .chain([0x1d_1d1d; 3])
            .chain([0x00_00ff; 3])
            .chain([0]);
        for (pixel, expected) in cropped.pixels.chunks_exact(4).zip(expected) {
            assert_eq!(pixel, expected.to_ne_bytes());
        }
        assert_eq!(field.spans[0].start, 120 * Grid::MASTER);
    }
}

#[test]
fn movie_replays_port_device_inputs() {
    use top_core::pce::{
        PceButtons, PceController, PceDevice, PceDeviceInput, PceHostInput, PceProfile, PceTurbo,
    };

    let tap = PceController::TurboTap([
        PceDevice::AvenuePad6,
        PceDevice::Mouse,
        PceDevice::Empty,
        PceDevice::Empty,
        PceDevice::Empty,
    ]);
    let boot = || {
        let profile = PceProfile {
            controller: tap,
            ..PceProfile::default()
        };
        let mut rom = vec![0; 8192];
        rom[..3].copy_from_slice(&[0x4c, 0x00, 0xe0]);
        rom[0x1ffe..].copy_from_slice(&0xe000u16.to_le_bytes());
        PceSession::boot(profile, &rom, NonZeroU64::MIN).unwrap()
    };
    let mut recorded = boot();
    let mut replayed = boot();
    recorded.begin_movie().unwrap();
    let inputs = [
        PceHostInput::Pad(PceButtons(PceButtons::VI)),
        PceHostInput::Device {
            slot: 0,
            input: PceDeviceInput::Turbo {
                one: PceTurbo::Fast,
                two: PceTurbo::Off,
            },
        },
        PceHostInput::Device {
            slot: 1,
            input: PceDeviceInput::Mouse {
                dx: -300,
                dy: 7,
                buttons: 2,
            },
        },
        PceHostInput::Reset,
    ];
    for input in inputs {
        recorded.push_input(None, input).unwrap();
    }
    let movie = recorded.finish_movie().unwrap();
    let movie = PceMovie::decode(&movie.encode().unwrap()).unwrap();
    assert_eq!(
        movie
            .entries()
            .iter()
            .map(|entry| entry.input)
            .collect::<Vec<_>>(),
        inputs
    );
    movie.restore_start(&mut replayed).unwrap();
    let mut cursor = 0;
    movie.replay_due(&mut replayed, &mut cursor).unwrap();
    frame(&mut recorded, &mut Audio::default());
    frame(&mut replayed, &mut Audio::default());
    assert_eq!(
        recorded.state_hash().unwrap(),
        replayed.state_hash().unwrap()
    );
}

#[test]
fn debugger_breakpoint_stops_once_per_pass_and_leaves_the_machine_untouched() {
    use top_host_api::{Rule, RuleSelector};

    let mut plain = boot();
    let mut debugged = boot();
    frame(&mut plain, &mut Audio::default());
    let rule = Rule {
        source: PCE_CPU_SOURCE,
        selector: RuleSelector::Instruction { pc: 0xe000 },
    };
    let probe = debugged.probe().expect("the PC Engine has a debugger");
    let id = probe.set_rule(rule.clone()).unwrap();
    assert_eq!(probe.set_rule(rule).unwrap(), id);
    assert!(probe.armed());

    let mut audio = Audio::default();
    let mut run = |session: &mut PceSession| {
        let mut out = FrameOutputs {
            video: VideoOut::None,
            audio: &mut audio,
            effects: &mut Effects,
        };
        session.run_frame(
            RunControl {
                video: true,
                audio: true,
                audio_never_needed: false,
                phase: ExecutionPhase::Retained,
            },
            &mut out,
        )
    };
    let RunOutcome::Stopped(first) = run(&mut debugged) else {
        panic!("expected the entry breakpoint");
    };
    assert_eq!(first.stops[0].rule_id, id);
    let registers = debugged.probe().unwrap().registers(PCE_CPU_SOURCE).unwrap();
    assert!(
        registers
            .iter()
            .any(|register| register.name == "PC" && register.value == 0xe000)
    );
    // The loop comes back to the same address on its next pass, later.
    let RunOutcome::Stopped(second) = run(&mut debugged) else {
        panic!("expected the breakpoint again");
    };
    assert_ne!(first.stops[0].at, second.stops[0].at);

    debugged.probe().unwrap().clear_rule(id).unwrap();
    assert_eq!(run(&mut debugged), RunOutcome::FrameDone);
    assert_eq!(debugged.state_hash().unwrap(), plain.state_hash().unwrap());
    assert_eq!(debugged.digests(), plain.digests());
}

#[test]
fn supergrafx_session_exposes_both_vdcs_after_a_frame() {
    let mut rom = vec![0; 8192];
    rom[..2].copy_from_slice(&[0x80, 0xfe]);
    rom[0x1ffe..].copy_from_slice(&0xe000u16.to_le_bytes());
    let profile = PceProfile::supergrafx();
    let mut session = PceSession::boot(profile, &rom, NonZeroU64::MIN).unwrap();
    let info = frame(&mut session, &mut Audio::default());
    assert!(info.complete);
    assert_eq!(session.profile(), profile);
    let core = session.machine();
    assert_eq!(
        core.pce_vdc(0).unwrap().raster.beam,
        core.pce_vdc(1).unwrap().raster.beam
    );
    assert_eq!(core.pce_vpc().unwrap().widths, [0; 2]);
}

#[test]
fn run_ahead_discards_a_predicted_bram_write() {
    // Map I/O and F7, poll button I, then open the gate and store a byte.
    let mut rom = vec![0; 8192];
    let program = [
        0xa9, 0xff, 0x53, 0x04, 0xa9, 0xf7, 0x53, 0x08, 0xad, 0, 0x50, 0x29, 1, 0xd0, 0xf9, 0xa9,
        0x80, 0x8d, 7, 0x58, 0xa9, 0x72, 0x8d, 0x40, 0x60, 0x80, 0xfe,
    ];
    rom[..program.len()].copy_from_slice(&program);
    rom[0x1ffe..].copy_from_slice(&0xe000u16.to_le_bytes());
    let mut session = PceSession::boot_with_accessories(
        PceProfile::default(),
        &rom,
        PceAccessories {
            tennokoe2: true,
            ..PceAccessories::default()
        },
        NonZeroU64::MIN,
    )
    .unwrap();
    session.set_run_ahead(NonZeroU8::new(1));
    let next = session.machine().pce_field_end().unwrap();
    session
        .system
        .pce_input(Some(next), PceHostInput::Pad(PceButtons(PceButtons::I)))
        .unwrap();
    let store = PceSaveStore::Bram;
    frame(&mut session, &mut Audio::default());
    assert!(session.states.predicted_picture.is_some());
    assert_eq!(session.cut(), next);
    assert_eq!(session.export_save(store).unwrap()[0x40], 0);
    assert_eq!(session.primary_save(store).unwrap()[0x40], 0);
    assert!(session.save_write(store).is_none());
    frame(&mut session, &mut Audio::default());
    assert_eq!(session.primary_save(store).unwrap()[0x40], 0x72);
    assert!(session.save_write(store).is_some());
}

#[test]
fn only_file_restore_detaches_and_the_notice_identifies_the_private_store() {
    let rom = vec![0; 8192];
    let mut session = PceSession::boot_with_accessories(
        PceProfile::default(),
        &rom,
        PceAccessories {
            tennokoe2: true,
            memory_base: true,
        },
        NonZeroU64::MIN,
    )
    .unwrap();
    let store = PceSaveStore::Bram;
    let original = session.primary_save(store).unwrap().to_vec();
    let mut changed = original.clone();
    changed[0x40] = 0x55;
    let file = state(&mut session, StateContext::File);
    let positional = state(&mut session, StateContext::SameBinary);
    session.load_initial_save(store, &changed).unwrap();
    session
        .load_bytes(StateContext::SameBinary, &positional)
        .unwrap();
    assert!(session.save_detach(store).is_none());
    session.load_bytes(StateContext::File, &file).unwrap();
    let notice = session.take_save_detach().unwrap();
    assert_eq!(notice.store, store);
    assert_eq!(notice.reason, PceSaveDetachReason::UserRestore);
    assert_eq!(notice.cut, session.cut());
    assert!(session.take_save_detach().is_none());
    assert!(session.save_detach(PceSaveStore::MemoryBase).is_none());
    session.import_primary_save(store, &changed).unwrap();
    assert_eq!(session.export_save(store).unwrap(), original);
    assert_eq!(session.primary_save(store).unwrap(), changed);
    assert!(session.save_write(store).is_none());
}

#[test]
fn the_raster_log_records_each_line_once_and_changes_nothing() {
    let mut plain = boot();
    let mut logged = boot();
    logged.set_pce_raster_tracking(true).unwrap();
    for _ in 0..3 {
        frame(&mut plain, &mut Audio::default());
        frame(&mut logged, &mut Audio::default());
    }
    assert_eq!(logged.state_hash().unwrap(), plain.state_hash().unwrap());
    assert_eq!(logged.digests(), plain.digests());
    let log = logged.pce_raster_log().unwrap();
    let field = log.fields.first().expect("a complete field");
    let lines: Vec<_> = field.lines[0].iter().map(|row| row.line).collect();
    assert_eq!(lines, (0u16..).take(lines.len()).collect::<Vec<_>>());
    assert!(field.lines[1].is_empty());
    let view = logged.pce_video_view(0).unwrap();
    assert_eq!((view.chip, view.chips), (0, 1));
    assert!(logged.pce_video_view(1).is_err());
    logged.set_pce_raster_tracking(false).unwrap();
    assert!(logged.pce_raster_log().is_err());
}

#[test]
fn memory_base_state_reloads_in_front_of_a_tap() {
    use top_core::pce::{PceController, PceDevice};

    // Map I/O, then hold SEL high on the controller port.
    let mut rom = vec![0; 8192];
    let program = [
        0xa9, 0xff, 0x53, 0x04, 0xa9, 0x01, 0x8d, 0, 0x50, 0x80, 0xfe,
    ];
    rom[..program.len()].copy_from_slice(&program);
    rom[0x1ffe..].copy_from_slice(&0xe000u16.to_le_bytes());
    let profile = PceProfile {
        controller: PceController::TurboTap([PceDevice::Pad; 5]),
        ..PceProfile::default()
    };
    let accessories = PceAccessories {
        memory_base: true,
        ..PceAccessories::default()
    };
    let mut session =
        PceSession::boot_with_accessories(profile, &rom, accessories, NonZeroU64::MIN).unwrap();
    frame(&mut session, &mut Audio::default());
    for ctx in [StateContext::File, StateContext::SameBinary] {
        let saved = state(&mut session, ctx);
        session.load_bytes(ctx, &saved).unwrap();
    }
}

fn run_debug(session: &mut PceSession, audio: &mut Audio) -> RunOutcome {
    session.run_frame(
        RunControl {
            video: false,
            audio: true,
            audio_never_needed: false,
            phase: ExecutionPhase::Retained,
        },
        &mut FrameOutputs {
            video: VideoOut::None,
            audio,
            effects: &mut Effects,
        },
    )
}

#[test]
fn debugger_qualifies_strobes_and_replays_same_cut_edits() {
    use top_host_api::{
        AccessFilter, AccessKind, AccessPhase, AccessSpace, LastWriter, PCE_MPR_SPACE,
        PceBankAddress, PceCodeAddress, RegisterPoke, Rule, RuleOptions, RuleSelector, StopDetail,
        WriterOrigin,
    };

    let mut rom = vec![0; 8192];
    rom[..12].copy_from_slice(&[
        0xa9, 0xf8, // LDA #$F8
        0x53, 0x02, // TAM #$02
        0xa9, 0x42, // LDA #$42
        0x8d, 0x00, 0x20, // STA $2000
        0x4c, 0x09, 0xe0, // JMP $E009
    ]);
    rom[0x1ffe..].copy_from_slice(&0xe000u16.to_le_bytes());
    let mut session = PceSession::boot(PceProfile::default(), &rom, NonZeroU64::MIN).unwrap();
    let mut audio = Audio::default();
    session.set_last_writer_tracking(true).unwrap();
    let id = session
        .set_rule(Rule {
            source: PCE_CPU_SOURCE,
            selector: RuleSelector::ConditionalAccess {
                access: AccessFilter {
                    space: AccessSpace::Architectural(PCE_MPR_SPACE),
                    addresses: 1..=1,
                    kind: AccessKind::Write,
                    lanes: 1,
                    phase: AccessPhase::Post,
                    value: Some(0x42),
                    status: Some(0),
                },
                options: RuleOptions {
                    condition: Some("cpu.MPR1 == $f8 && peek8(physical, physical) == value".into()),
                    once: true,
                    ..RuleOptions::default()
                },
            },
        })
        .unwrap();
    let RunOutcome::Stopped(stop) = run_debug(&mut session, &mut audio) else {
        panic!("watchpoint")
    };
    assert_eq!(stop.stops[0].rule_id, id);
    assert!(!stop.stops[0].pending);
    assert!(matches!(
        stop.stops[0].detail,
        StopDetail::Access {
            address: 1,
            value: Some(0x42),
            ..
        }
    ));
    assert!(session.rule_status(id).unwrap().disabled);
    let LastWriter::Covered { write, .. } = session.last_writer(PCE_LOGICAL_SPACE, 0x2000).unwrap()
    else {
        panic!("retained writer")
    };
    let physical = PceCodeAddress::Physical(PceBankAddress::new(0, 6).unwrap()).pc();
    assert_eq!(write.origin, WriterOrigin::Instruction { pc: physical });
    assert_eq!(
        session.listing(PCE_CPU_SOURCE, physical, 1).unwrap()[0].text,
        "STA $2000"
    );

    let pc = PceCodeAddress::Physical(PceBankAddress::new(0, 9).unwrap()).pc();
    let id = session
        .set_rule(Rule {
            source: PCE_CPU_SOURCE,
            selector: RuleSelector::Instruction { pc },
        })
        .unwrap();
    let RunOutcome::Stopped(stop) = run_debug(&mut session, &mut audio) else {
        panic!("execute rule")
    };
    assert_eq!(stop.stops[0].rule_id, id);
    session.clear_rule(id).unwrap();
    session
        .poke_register(RegisterPoke {
            master: PCE_CPU_SOURCE,
            name: "MPR1",
            value: 0xf9,
        })
        .unwrap();
    session.undo_mutation().unwrap();
    assert_eq!(session.system.pce_cpu().registers.mpr[1], 0xf8);
    session.redo_mutation().unwrap();
    assert_eq!(session.system.pce_cpu().registers.mpr[1], 0xf9);

    session.edit_memory(PCE_WRAM_SPACE, 0, &[0x7b]).unwrap();
    session.undo_mutation().unwrap();
    let mut byte = [0];
    session.peek(PCE_WRAM_SPACE, 0, &mut byte).unwrap();
    assert_eq!(byte, [0x42]);
    session.redo_mutation().unwrap();
    session.peek(PCE_WRAM_SPACE, 0, &mut byte).unwrap();
    assert_eq!(byte, [0x7b]);
}

#[test]
fn a_condition_that_cannot_be_evaluated_disables_the_rule() {
    use top_host_api::{Rule, RuleHitCategory, RuleOptions, RuleSelector, RuleTrigger};

    let mut session = boot();
    let mut audio = Audio::default();
    frame(&mut session, &mut audio);
    let start = state(&mut session, StateContext::SameBinary);
    let id = session
        .set_rule(Rule {
            source: PCE_CPU_SOURCE,
            selector: RuleSelector::Conditional {
                trigger: RuleTrigger::Pc(0xe000),
                options: RuleOptions {
                    condition: Some("cpu.A / 0 == 0".into()),
                    ..RuleOptions::default()
                },
            },
        })
        .unwrap();
    // The loop meets the address again, but the rule fails only once.
    for _ in 0..2 {
        assert_eq!(run_debug(&mut session, &mut audio), RunOutcome::FrameDone);
        let status = session.rule_status(id).unwrap();
        assert!(status.disabled);
        assert_eq!((status.unavailable, status.matches), (1, 0));
        assert!(matches!(
            status.last.unwrap().category,
            RuleHitCategory::Unavailable {
                reason: "division by zero",
                ..
            }
        ));
        assert_eq!(session.rule_hits().len(), 1);
        assert!(!session.armed());
    }
    session
        .load_bytes(StateContext::SameBinary, &start)
        .unwrap();
    assert!(session.armed());
    assert!(session.rule_hits().is_empty());
    let mut audio = Audio::default();
    assert_eq!(run_debug(&mut session, &mut audio), RunOutcome::FrameDone);
    assert_eq!(session.rule_status(id).unwrap().unavailable, 1);
}

#[test]
fn debugger_steps_over_out_line_and_field() {
    use top_host_api::{Rule, RuleSelector, StepUnit, StopDetail};

    let mut rom = vec![0; 8192];
    rom[..10].copy_from_slice(&[0x20, 0x06, 0xe0, 0x4c, 0x00, 0xe0, 0xea, 0x60, 0xea, 0xea]);
    rom[0x1ffe..].copy_from_slice(&0xe000u16.to_le_bytes());
    let mut session = PceSession::boot(PceProfile::default(), &rom, NonZeroU64::MIN).unwrap();
    let mut audio = Audio::default();
    let bp = session
        .set_rule(Rule {
            source: PCE_CPU_SOURCE,
            selector: RuleSelector::Instruction { pc: 0xe000 },
        })
        .unwrap();
    assert!(matches!(
        run_debug(&mut session, &mut audio),
        RunOutcome::Stopped(_)
    ));
    session.clear_rule(bp).unwrap();
    session
        .poke_register(top_host_api::RegisterPoke {
            master: PCE_CPU_SOURCE,
            name: "MPR1",
            value: 0xf8,
        })
        .unwrap();
    let mut step = |session: &mut PceSession, unit: StepUnit| {
        let id = session.step(unit).unwrap();
        let RunOutcome::Stopped(stop) = run_debug(session, &mut audio) else {
            panic!("step {unit:?}")
        };
        assert_eq!(stop.stops[0].rule_id, id);
        assert_eq!(stop.stops[0].detail, StopDetail::Step(unit));
        stop
    };
    let master = PCE_CPU_SOURCE;
    step(&mut session, StepUnit::Over { master });
    assert_eq!(session.system.pce_cpu().registers.pc, 0xe003);
    step(&mut session, StepUnit::RunTo { master, pc: 0xe006 });
    step(&mut session, StepUnit::Out { master });
    assert_eq!(session.system.pce_cpu().registers.pc, 0xe003);
    step(&mut session, StepUnit::Line);
    assert_eq!(session.cut().edge % Grid::LINE, 0);
    assert!(step(&mut session, StepUnit::Field).field_finalized);
}

#[test]
fn a_freeze_arms_the_probe_and_a_search_does_not() {
    use top_host_api::{
        MemorySearchEndian, MemorySearchFormat, MemorySearchInitial, MemorySearchRequest,
        MemorySearchSignedness, MemorySearchWidth, Probe as _,
    };

    let mut session = boot();
    frame(&mut session, &mut Audio::default());
    assert!(!session.armed());
    let request = MemorySearchRequest {
        space: PCE_WRAM_SPACE,
        address: 7,
        len: 32,
        format: MemorySearchFormat {
            width: MemorySearchWidth::Byte,
            endian: MemorySearchEndian::Little,
            signedness: MemorySearchSignedness::Unsigned,
        },
        initial: MemorySearchInitial::Unknown,
    };
    session.memory_search_start(request).unwrap();
    assert!(session.memory_search_page(0, 1).is_ok());
    assert!(!session.armed());

    let id = session.add_freeze(PCE_WRAM_SPACE, 7, 1).unwrap();
    assert!(session.armed());
    frame(&mut session, &mut Audio::default());
    assert!(session.armed());
    session.remove_freeze(id).unwrap();
    assert!(!session.armed());
}

#[test]
fn debugger_freezes_a_current_physical_search_result() {
    use top_host_api::{
        DebugError, MemorySearchEndian, MemorySearchFormat, MemorySearchInitial,
        MemorySearchRequest, MemorySearchSignedness, MemorySearchWidth,
    };

    let mut session = boot();
    // First run admits reset, whose RAM initialization precedes the freeze.
    frame(&mut session, &mut Audio::default());
    session.edit_memory(PCE_WRAM_SPACE, 7, &[0x2a]).unwrap();
    let result = session
        .memory_search_start(MemorySearchRequest {
            space: PCE_WRAM_SPACE,
            address: 0,
            len: 16,
            format: MemorySearchFormat {
                width: MemorySearchWidth::Byte,
                endian: MemorySearchEndian::Little,
                signedness: MemorySearchSignedness::Unsigned,
            },
            initial: MemorySearchInitial::Exact(0x2a),
        })
        .unwrap();
    assert_eq!(session.memory_search_page(0, 1).unwrap().rows[0].address, 7);
    session
        .freeze_memory_search_result(&result.revision, 7)
        .unwrap();
    session.edit_memory(PCE_WRAM_SPACE, 7, &[0x19]).unwrap();
    assert_eq!(
        session.freeze_memory_search_result(&result.revision, 7),
        Err(DebugError::Unavailable)
    );
    frame(&mut session, &mut Audio::default());
    let mut byte = [0];
    session.peek(PCE_WRAM_SPACE, 7, &mut byte).unwrap();
    assert_eq!(byte, [0x2a]);
    assert!(!session.mutation_transcript().unwrap().can_undo);
}

#[test]
fn debugger_psg_mute_only_changes_host_playback() {
    // Program channel 0 for direct DAC output, then loop at $E019.
    let mut rom = vec![0; 8192];
    let code = [
        0xa9, 0xff, 0x53, 0x04, // MPR2 = I/O
        0xa9, 0x00, 0x8d, 0x00, 0x48, // Select channel 0
        0xa9, 0xff, 0x8d, 0x01, 0x48, // Master balance
        0x8d, 0x05, 0x48, // Channel balance
        0x8d, 0x04, 0x48, // Enable direct DAC with full volume
        0xa9, 0x1f, 0x8d, 0x06, 0x48, // Set DAC code
        0x4c, 0x19, 0xe0, // JMP to itself
    ];
    rom[..code.len()].copy_from_slice(&code);
    rom[0x1ffe..].copy_from_slice(&0xe000u16.to_le_bytes());
    let start = || PceSession::boot(PceProfile::default(), &rom, NonZeroU64::MIN).unwrap();
    let mut plain = start();
    let mut muted = start();
    let mut other = start();
    let channel_zero = [true, false, false, false, false, false];
    let channel_one = [false, true, false, false, false, false];
    top_host_api::WorkspaceCommand::PcePsgMute(channel_zero)
        .apply(&mut muted)
        .unwrap();
    top_host_api::WorkspaceCommand::PcePsgMute(channel_one)
        .apply(&mut other)
        .unwrap();
    let mut expected = Audio::default();
    let mut silent = Audio::default();
    let mut unchanged = Audio::default();
    frame(&mut plain, &mut expected);
    frame(&mut muted, &mut silent);
    frame(&mut other, &mut unchanged);
    assert!(expected.samples.iter().any(|&pair| pair != [0; 2]));
    assert_eq!(silent.first, expected.first);
    assert_eq!(silent.samples.len(), expected.samples.len());
    assert!(silent.samples.iter().all(|&pair| pair == [0; 2]));
    assert_eq!(unchanged.samples, expected.samples);
    assert_eq!(plain.digests(), muted.digests());
    assert_eq!(plain.state_hash().unwrap(), muted.state_hash().unwrap());
    assert_eq!(
        state(&mut plain, StateContext::File),
        state(&mut muted, StateContext::File)
    );
    let view = top_host_api::Probe::pce_audio_view(&muted).unwrap();
    assert_eq!(view.muted, channel_zero);
    assert!(view.voices[0].enabled && view.voices[0].dda_mode);
    assert!(view.adpcm.is_none());
}

#[test]
fn debugger_arcade_apertures_only_exist_on_fitted_cd_sessions() {
    use top_core::{
        CdMedia, CdSector, CdTrack,
        pce::cd::{CdBoard, CdUnit, FirmwareRole},
    };
    use top_host_api::{AddressSpace, DebugError, Probe};

    let ram = AddressSpace(18);
    let ports = AddressSpace(19);
    let card = boot();
    assert!(matches!(card.pce_cd_debug(), Err(DebugError::Unsupported)));
    assert!(card.memory_len(ram).is_none());
    assert!(card.memory_len(ports).is_none());

    let firmware = vec![0; 0x4_0000];
    let track = CdTrack {
        start: 0,
        index_one: 150,
        data: true,
    };
    let sectors = vec![
        CdSector {
            raw: [0; 2352],
            subcode: [0; 96]
        };
        151
    ];
    let disc = CdMedia::new(Box::new([track]), 151)
        .unwrap()
        .with_sectors(sectors.into_boxed_slice())
        .unwrap();
    let mut cd = PceSession::boot_cd(
        PceProfile::default(),
        CdBoot {
            board: CdBoard {
                unit: CdUnit::Duo,
                firmware: FirmwareRole::ArcadeDuo,
            },
            firmware: &firmware,
            discs: Box::new([disc]),
            bram: None,
        },
        PceAccessories::default(),
        NonZeroU64::MIN,
    )
    .unwrap();
    assert_eq!(cd.memory_len(ram), Some(0x20_0000));
    assert_eq!(cd.memory_len(ports), Some(0x100));
    assert!(cd.address_spaces().iter().any(|&(space, _)| space == ram));
    let before = cd.state_hash().unwrap();
    cd.set_pce_cd_trace(true).unwrap();
    let snapshot = cd.pce_cd_debug().unwrap();
    assert_eq!(snapshot.lead_out, Some(151));
    assert_eq!(snapshot.tracks[0].index_one, 150);
    assert_eq!(snapshot.phases.len(), 1);
    assert!(snapshot.arcade.is_some());
    assert!(cd.pce_audio_view().unwrap().adpcm.is_some());
    let mut bytes = [0xff; 2];
    cd.peek(ports, 0xfe, &mut bytes).unwrap();
    assert_eq!(bytes, [0x10, 0x51]);
    cd.peek(ram, 0x1f_fffe, &mut bytes).unwrap();
    assert_eq!(bytes, [0; 2]);
    assert!(matches!(
        cd.peek(ram, 0x1f_ffff, &mut bytes),
        Err(DebugError::InvalidTarget)
    ));
    assert_eq!(cd.state_hash().unwrap(), before);
}

#[test]
fn an_imported_file_is_offered_at_once_unless_the_store_is_detached() {
    let rom = vec![0; 8192];
    let mut session = PceSession::boot_with_accessories(
        PceProfile::default(),
        &rom,
        PceAccessories {
            tennokoe2: true,
            ..PceAccessories::default()
        },
        NonZeroU64::MIN,
    )
    .unwrap();
    let store = PceSaveStore::Bram;
    let mut file = session.primary_save(store).unwrap().to_vec();
    file[0x40] = 0x55;
    session.replace_save(store, &file).unwrap();
    assert_eq!(session.export_save(store).unwrap(), file);
    assert_eq!(session.primary_save(store).unwrap(), file);
    assert!(session.save_write(store).is_some());
    assert!(session.replace_save(store, &file[1..]).is_err());
    session.detach_save_conflict(store, None);
    assert!(session.replace_save(store, &file).is_err());
}

#[test]
fn debugger_steps_source_and_binds_an_image_bank_independently_of_the_mpr_page() {
    use alloc::sync::Arc;
    use top_host_api::{PceCodeAddress, Rule, RuleSelector, SourceView, StepUnit, StopDetail};
    use top_probe::symbols::pce::{ImageLayout, PceSymbols};

    let mut rom = vec![0xea; 0x4000];
    rom[..12].copy_from_slice(&[
        0xa2, 0xff, // LDX #$FF
        0x9a, // TXS
        0xa9, 0x01, // LDA #$01
        0x53, 0x04, // TAM #$04 (MPR2)
        0x4c, 0x00, 0x40, // JMP $4000
        0xea, 0xea,
    ]);
    rom[0x1ffe..0x2000].copy_from_slice(&0xe000u16.to_le_bytes());
    rom[0x2000..0x2003].copy_from_slice(&[0xea, 0x80, 0xfd]);
    let dbg = concat!(
        "version\tmajor=2,minor=0\n",
        "file\tid=0,name=\"src/demo.s\"\n",
        "seg\tid=0,name=\"CODE\",start=0xe000,size=12,ooffs=0\n",
        "seg\tid=1,name=\"BANK1\",start=0x4000,size=3,ooffs=8192\n",
        "span\tid=0,seg=0,start=0,size=10\n",
        "span\tid=1,seg=1,start=0,size=1\n",
        "span\tid=2,seg=1,start=1,size=2\n",
        "line\tfile=0,line=1,type=0,span=0\n",
        "line\tfile=0,line=3,type=0,span=1\n",
        "line\tfile=0,line=4,type=0,span=2\n",
        "sym\tid=0,name=\"loop\",val=0x4000,seg=1,type=lab\n",
    );
    let (mut symbols, diagnostics) =
        PceSymbols::import(vec![("demo.dbg", dbg)], ImageLayout::HuCard { len: 0x4000 });
    assert!(diagnostics.is_empty(), "{diagnostics:?}");
    symbols.load_sources(|_, _| Ok("setup\n\nloop: nop\n bra loop\n".into()));
    let mut session = PceSession::boot(PceProfile::default(), &rom, NonZeroU64::MIN).unwrap();
    session.set_pce_symbols(Arc::new(symbols));
    assert!(!session.armed());
    let mut audio = Audio::default();
    let bp = session
        .set_rule(Rule {
            source: PCE_CPU_SOURCE,
            selector: RuleSelector::Instruction { pc: 0xe000 },
        })
        .unwrap();
    assert!(matches!(
        run_debug(&mut session, &mut audio),
        RunOutcome::Stopped(_)
    ));
    session.clear_rule(bp).unwrap();
    let source_step = StepUnit::Source {
        master: PCE_CPU_SOURCE,
    };
    session.step(source_step).unwrap();
    let RunOutcome::Stopped(stop) = run_debug(&mut session, &mut audio) else {
        panic!("source step")
    };
    assert_eq!(stop.stops[0].detail, StopDetail::Step(source_step));
    assert_eq!(stop.stops[0].location.as_ref().unwrap().pc, 0x4000);
    assert_eq!(
        session.location(PCE_CPU_SOURCE).unwrap().label.unwrap().0,
        "loop"
    );
    assert_eq!(
        session.symbol_at(PCE_CPU_SOURCE, 0x4000, Some(1)),
        Some(("loop".into(), 0)),
    );
    assert_eq!(session.symbol_at(PCE_CPU_SOURCE, 0x4000, Some(0)), None);
    let Some(SourceView::Excerpt {
        lines,
        current_line,
        ..
    }) = session.source_view(PCE_CPU_SOURCE, None, true)
    else {
        panic!("source excerpt")
    };
    assert_eq!(current_line, 3);
    assert_eq!(lines[2].listing[0].pc, PceCodeAddress::Rom(0x2000).pc());
    let bp = session
        .set_rule(Rule {
            source: PCE_CPU_SOURCE,
            selector: RuleSelector::SourceLine {
                file: "demo.s".into(),
                line: 4,
                bound_line: None,
            },
        })
        .unwrap();
    let RunOutcome::Stopped(stop) = run_debug(&mut session, &mut audio) else {
        panic!("source breakpoint")
    };
    assert_eq!(stop.stops[0].rule_id, bp);
    assert_eq!(
        stop.stops[0].detail,
        StopDetail::Instruction {
            pc: PceCodeAddress::Rom(0x2001).pc()
        }
    );
}

#[test]
fn debugger_console_keeps_only_retired_print_writes() {
    use top_host_api::{PceCodeAddress, Rule, RuleSelector};
    let mut rom = vec![0xea; 0x2000];
    rom[..14].copy_from_slice(&[
        0xa9, b'A', 0x8d, 0x00, 0x22, // print A
        0xa9, b'\n', 0x8d, 0x00, 0x22, // print newline
        0x4c, 0x0a, 0xe0, // idle
        0xea,
    ]);
    rom[0x1ffe..].copy_from_slice(&0xe000u16.to_le_bytes());
    let mut session = PceSession::boot(PceProfile::default(), &rom, NonZeroU64::MIN).unwrap();
    session
        .set_pce_print_address(Some(PceCodeAddress::Logical(0x2200)))
        .unwrap();
    let mut audio = Audio::default();
    let id = session
        .set_rule(Rule {
            source: PCE_CPU_SOURCE,
            selector: RuleSelector::Instruction { pc: 0xe005 },
        })
        .unwrap();
    assert!(matches!(
        run_debug(&mut session, &mut audio),
        RunOutcome::Stopped(_)
    ));
    assert_eq!(
        session.kdebug_console().unwrap().lines[0].text.as_ref(),
        "A"
    );
    session.clear_rule(id).unwrap();
    let id = session
        .set_rule(Rule {
            source: PCE_CPU_SOURCE,
            selector: RuleSelector::Instruction { pc: 0xe00a },
        })
        .unwrap();
    assert!(matches!(
        run_debug(&mut session, &mut audio),
        RunOutcome::Stopped(_)
    ));
    let output = session.kdebug_console().unwrap();
    assert_eq!(output.lines.len(), 1);
    assert_eq!(output.lines[0].text.as_ref(), "A");
    session.clear_rule(id).unwrap();
    session.set_pce_print_address(None).unwrap();
    assert!(!session.armed());
}

#[test]
fn debugger_uses_the_captured_sf2_chunk_for_trace_symbols() {
    use alloc::sync::Arc;
    use top_core::pce::PceMapper;
    use top_probe::symbols::pce::{ImageLayout, PceSymbols, qualified_bank};

    let mut rom = vec![0; 0x28_0000];
    rom[0x1ffe..0x2000].copy_from_slice(&0xe000u16.to_le_bytes());
    let profile = PceProfile {
        mapper: PceMapper::Sf2,
        ..PceProfile::default()
    };
    let mut session = PceSession::boot(profile, &rom, NonZeroU64::MIN).unwrap();
    let (symbols, diagnostics) = PceSymbols::import(
        vec![(
            "demo.sym",
            "Bank Addr Label\n40 4000 entry\n01:40 4000 overlay\n",
        )],
        ImageLayout::HuCard { len: 0x28_0000 },
    );
    assert!(diagnostics.is_empty(), "{diagnostics:?}");
    session.set_pce_symbols(Arc::new(symbols));
    let rom = session
        .system
        .pce_debug_storage_id(top_core::pce::PceSpace::Card)
        .unwrap();
    let captured = qualified_bank(
        0x8_0000,
        Some(rom),
        Some(top_core::pce::StorageByte {
            id: rom,
            offset: 0x10_0000,
            lane: 0,
        }),
    );
    assert_eq!(
        session.symbol_at(PCE_CPU_SOURCE, 0x4000, Some(0x40)),
        Some(("entry".into(), 0)),
    );
    assert_eq!(
        session.symbol_at(PCE_CPU_SOURCE, 0x4000, Some(captured)),
        Some(("overlay".into(), 0)),
    );
}

#[test]
fn timing_capture_observes_video_waits_and_transfers_without_changing_state() {
    use top_host_api::{PceAddress, Probe, WorkspaceCommand};

    // Map video at $4000, then CSH, CSL, ST0, TIA $e100,$4004,$0002,
    // and JMP $e00f.
    let mut rom = vec![0; 8192];
    rom[..18].copy_from_slice(&[
        0xa9, 0xff, 0x53, 0x04, 0xd4, 0x54, 0x03, 0x02, 0xe3, 0x00, 0xe1, 0x04, 0x40, 0x02, 0x00,
        0x4c, 0x0f, 0xe0,
    ]);
    rom[0x1ffe..].copy_from_slice(&0xe000u16.to_le_bytes());
    let mut traced = PceSession::boot(PceProfile::default(), &rom, NonZeroU64::MIN).unwrap();
    let mut plain = PceSession::boot(PceProfile::default(), &rom, NonZeroU64::MIN).unwrap();
    WorkspaceCommand::PceTiming(true)
        .apply(&mut traced)
        .unwrap();
    frame(&mut traced, &mut Audio::default());
    frame(&mut plain, &mut Audio::default());
    assert_eq!(traced.state_hash().unwrap(), plain.state_hash().unwrap());
    assert_eq!(traced.digests(), plain.digests());
    assert!(plain.pce_timing().unwrap().instructions.is_empty());
    let timing = traced.pce_timing().unwrap();
    let csl = timing
        .instructions
        .iter()
        .find(|row| row.opcode == 0x54)
        .unwrap();
    assert_eq!(csl.end.edge - csl.start.edge, 18 * Grid::MASTER);
    let st = timing
        .waits
        .iter()
        .find(|row| row.address == PceAddress::St(0))
        .unwrap();
    assert_eq!(st.fixed_master_clocks, 12);
    assert_eq!(st.end.edge - st.strobe.edge, 12 * Grid::MASTER);
    let block = timing
        .instructions
        .iter()
        .find(|row| row.opcode == 0xe3)
        .unwrap();
    assert_eq!((block.block_reads, block.block_writes), (2, 2));
    assert_eq!(block.video_wait_master_clocks, 24);
}

#[test]
fn retained_pce_trace_and_cdl_keep_banks_distinct_in_the_function_profile() {
    use top_core::pce::PceSpace;
    use top_host_api::{
        AddressSpace, CdlConfig, CdlFlags, PCE_CPU_SOURCE, PCE_TRACE_CPU, Probe, StepUnit,
        TraceConfig, TraceRegisters, WorkspaceCommand,
    };

    let mut rom = vec![0; 3 * 0x2000];
    // Map stack RAM, call logical $8000 in banks 1 and 2, then loop.
    let start = [
        0xa9, 0xf8, 0x53, 0x02, 0xa9, 1, 0x53, 0x10, 0x20, 0x00, 0x80, 0xa9, 2, 0x53, 0x10, 0x20,
        0x00, 0x80, 0x4c, 0x12, 0xe0,
    ];
    rom[..start.len()].copy_from_slice(&start);
    rom[0x1ffe..0x2000].copy_from_slice(&0xe000u16.to_le_bytes());
    rom[0x2000..0x2003].copy_from_slice(&[0xa2, 0x11, 0x60]);
    rom[0x4000..0x4003].copy_from_slice(&[0xa2, 0x22, 0x60]);
    let mut session = PceSession::boot(PceProfile::default(), &rom, NonZeroU64::MIN).unwrap();
    WorkspaceCommand::Trace(Some(TraceConfig {
        capture_registers: true,
        ..TraceConfig::for_cpus(PCE_TRACE_CPU)
    }))
    .apply(&mut session)
    .unwrap();
    WorkspaceCommand::Cdl(Some(CdlConfig {
        cpus: PCE_TRACE_CPU,
    }))
    .apply(&mut session)
    .unwrap();
    WorkspaceCommand::Profiler(true)
        .apply(&mut session)
        .unwrap();
    session
        .step(StepUnit::RunTo {
            master: PCE_CPU_SOURCE,
            pc: 0xe00f,
        })
        .unwrap();
    let mut out = FrameOutputs {
        video: VideoOut::None,
        audio: &mut Audio::default(),
        effects: &mut Effects,
    };
    assert!(matches!(
        session.run_frame(
            RunControl {
                video: false,
                audio: false,
                audio_never_needed: false,
                phase: ExecutionPhase::Retained,
            },
            &mut out,
        ),
        RunOutcome::Stopped(_),
    ));
    session.advance_to(Time::pce(1024 * Grid::MASTER)).unwrap();

    let trace = session.trace_log().unwrap();
    let entries: Vec<_> = trace
        .entries
        .iter()
        .filter(|row| row.pc == 0x8000)
        .collect();
    assert_eq!(entries.len(), 2);
    for (row, bank, data) in [(entries[0], 1, 0x11), (entries[1], 2, 0x22)] {
        assert_eq!(row.bank, Some(bank));
        assert_eq!(row.instruction_bytes(), &[0xa2, data]);
        assert!(
            matches!(row.registers, Some(TraceRegisters::Huc6280 { mpr, .. }) if u16::from(mpr[4]) == bank)
        );
    }
    let profile = session.profiler_view().unwrap();
    let functions = &profile.cpu(PCE_CPU_SOURCE).unwrap().functions;
    for bank in [1, 2] {
        assert!(functions.iter().any(|row| {
            row.entry.pc == 0x8000 && row.entry.bank == Some(bank) && row.entries == 1
        }));
    }
    for offset in [0x2000, 0x4000] {
        let flags = session
            .cdl_read(AddressSpace(PceSpace::Card as u32), offset, 3)
            .unwrap();
        assert_eq!(flags, [CdlFlags::CODE, CdlFlags::OPERAND, CdlFlags::CODE]);
    }
    let source = session.cdl_export_source().unwrap();
    assert!(source.contains(".segment \"PCE_001\""));
    assert!(source.contains(".segment \"PCE_002\""));
}

#[test]
fn integrity_mode_keeps_installed_cheats_out_of_work_ram() {
    const CELL: u32 = 0x1f_0010;
    let mut session = boot();
    session
        .set_cheats(Patches::from_patches([top_cheats::Patch::RamByte {
            address: CELL,
            value: 0xa5,
        }]))
        .unwrap();
    session.set_pce_integrity_mode(true);
    let stock = session.system.pce_peek_physical(CELL);
    frame(&mut session, &mut Audio::default());
    assert_eq!(session.system.pce_peek_physical(CELL), stock);

    session.set_pce_integrity_mode(false);
    frame(&mut session, &mut Audio::default());
    assert_ne!(session.system.pce_peek_physical(CELL), stock);
}
