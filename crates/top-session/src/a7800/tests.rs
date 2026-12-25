// SPDX-License-Identifier: MPL-2.0
use super::*;
use top_core::{
    SubmitError,
    a7800::A7800StateExt,
    cartridge::a7800::{Controller, Region},
};

struct Sink;
impl top_host_api::AudioSink for Sink {
    fn push(&mut self, _: PcmBatch<'_>) {}
}
impl top_host_api::EffectSink for Sink {
    fn stage(&mut self, _: top_host_api::Effect) {}
}

fn fixture(change: impl FnOnce(&mut Config)) -> A7800Session {
    let mut config = Config::default();
    change(&mut config);
    A7800Session::dma_fixture(config, NonZeroU64::MIN).unwrap()
}

fn run(session: &mut A7800Session) -> FrameDigests {
    step(session);
    session.digests().unwrap()
}

fn step(session: &mut A7800Session) {
    let outcome = session.run_frame(
        RunControl {
            video: true,
            audio: true,
            audio_never_needed: false,
            phase: ExecutionPhase::Retained,
        },
        &mut FrameOutputs {
            video: VideoOut::None,
            audio: &mut Sink,
            effects: &mut Sink,
        },
    );
    assert_eq!(outcome, RunOutcome::FrameDone);
}

#[test]
fn compatibility_movie_replays_through_handoff_and_detected_tia_fields() {
    use top_core::{a7800::FrameEnd, av::SourceId};

    let launch = || {
        let board = System::a7800_compatibility_fixture(NonZeroU64::MIN).unwrap();
        A7800Session::from_system(board, [0; 32])
    };
    let mut recorded = launch();
    recorded.begin_movie().unwrap();
    step(&mut recorded);
    let handoff = recorded.system.a7800_boundary().unwrap();
    assert_eq!(handoff.reason, FrameEnd::Atari2600HandOff);
    assert!(!handoff.aligned);
    assert!(recorded.tia_regime());
    assert_eq!(recorded.av_info().width, 160);
    assert!(recorded.digests().is_none());

    recorded
        .push_event(HostEvent {
            at: Some(recorded.cut()),
            kind: HostEventKind::AtariPause { pressed: true },
        })
        .unwrap();
    let first = run(&mut recorded);
    assert_eq!(recorded.native_field().unwrap().source, SourceId::Tia);
    let second = run(&mut recorded);
    assert!(recorded.last_field.unwrap().aligned);
    assert_eq!(
        recorded
            .system
            .a7800_peek(top_core::a7800::BusMaster::Sally, 0x8f)
            & 8,
        0
    );

    let movie = A7800Movie::decode(&recorded.finish_movie().unwrap().encode().unwrap()).unwrap();
    assert!(movie.restore_start(&mut fixture(|_| {})).is_err());
    let mut replay = launch();
    movie.restore_start(&mut replay).unwrap();
    step(&mut replay);
    assert_eq!(replay.system.a7800_boundary(), Some(handoff));
    let mut cursor = 0;
    movie.replay_due(&mut replay, &mut cursor).unwrap();
    assert_eq!(cursor, 1);
    assert_eq!(run(&mut replay), first);
    assert_eq!(run(&mut replay), second);
    assert_eq!(recorded.state_hash(), replay.state_hash());

    let mut claim = launch();
    claim.qualification.catalogued = true;
    assert!(
        claim
            .enter_integrity_claim(IntegrityClaim::Hardcore, None)
            .is_err()
    );
    claim
        .enter_integrity_claim(IntegrityClaim::Ranked, Some(claim.claim_identity()))
        .unwrap();
    step(&mut claim);
    assert!(claim.tia_regime());
}

#[test]
fn rewind_and_prediction_keep_the_authoritative_cut_and_digests() {
    let mut left = fixture(|_| {});
    let mut right = fixture(|_| {});
    right.set_run_ahead(NonZeroU8::new(2));
    assert!(left.configure_rewind(4 * 1024 * 1024, 8));
    for _ in 0..3 {
        assert_eq!(run(&mut left), run(&mut right));
        assert_eq!(left.state_hash(), right.state_hash());
        let Some(capture) = left.capture_rewind().unwrap() else {
            panic!("no rewind cut")
        };
        if let Some(result) = capture.compress() {
            assert!(left.accept_rewind(result));
        }
    }
    left.rewind(1).unwrap();
    assert_eq!(run(&mut left), right.digests().unwrap());
    assert_eq!(left.state_hash(), right.state_hash());
}

#[test]
fn a_power_cycle_empties_the_history_and_the_next_cuts_are_kept() {
    let mut session = fixture(|_| {});
    assert!(session.configure_rewind(8 << 20, 4));
    for _ in 0..2 {
        run(&mut session);
        session.capture_rewind().unwrap().unwrap();
    }
    let instance = NonZeroU64::new(2).unwrap();
    let new = A7800Session::dma_fixture(Config::default(), instance).unwrap();
    session.system = new.system;
    session.states.power_cycled(&session.system);
    assert_eq!(session.rewind_available(), 0);
    run(&mut session);
    let first = session.state_hash().unwrap();
    session.capture_rewind().unwrap().unwrap();
    run(&mut session);
    session.rewind(1).unwrap();
    assert_eq!(session.state_hash().unwrap(), first);
}

#[test]
fn a_rewind_cut_keeps_the_picture_as_packed_codes() {
    let mut session = fixture(|_| {});
    assert!(session.configure_rewind(8 << 20, 4));
    run(&mut session);
    let shown = session.retained_picture().unwrap();
    let pixels = shown.pixels.to_vec();
    let shape = (shown.width, shown.height, shown.pitch, shown.field.copied());

    let capture = session.capture_rewind().unwrap().unwrap();
    let codes = session.picture.codes.clone();
    let raw = session.rewind_storage().1;
    assert!(session.accept_rewind(capture.compress().unwrap()));
    let packed = session.rewind_storage().1;
    assert!(packed + 2 * codes.len() < raw, "{packed} of {raw}");

    run(&mut session);
    session.rewind(1).unwrap();
    assert_eq!(session.picture.codes, codes);
    let back = session.retained_picture().unwrap();
    assert_eq!(
        (back.width, back.height, back.pitch, back.field.copied()),
        shape
    );
    assert_eq!(back.pixels, pixels.as_slice());
}

#[test]
fn a_non_speculative_load_clears_the_pre_load_picture() {
    use super::debug::mutation::BASE_RAM;
    use top_host_api::{RegisterPoke, Rule, RuleSelector, SourceId};

    let slot_thumb = |picture: Option<top_host_api::FrameRef<'_>>| {
        let slot = crate::wrap_slot(0, [0; 32], "test", picture, &[]).unwrap();
        let mut dir = top_state::file::Directory::new(128);
        crate::inspect_slot(&slot, &mut dir)
            .unwrap()
            .thumbnail_rgb
            .to_vec()
    };

    // Run a copy of the synthetic fixture with P0C1 set to $84 instead of $3f
    // so its picture differs from the default live session's frame.
    let alt_program = [
        0xa9, 0x02, 0x85, 0x08, // Enable MARIA.
        0xa9, 0x07, 0x85, 0x08, // Lock MARIA and select the cartridge.
        0xa9, 0x01, 0x8d, 0x00, 0x80, // Select cartridge bank 1.
        0xa9, 0xc0, 0x85, 0x2c, // DPPH = $C0.
        0xa9, 0x00, 0x85, 0x30, // DPPL = $00.
        0xa9, 0x40, 0x85, 0x3c, // Enable DMA.
        0xa9, 0x84, 0x85, 0x21, // P0C1 = $84 (different from default $3f).
        0x4c, 0x29, 0xf0, // Jump to the fixture's idle loop.
    ];
    let mut target = fixture(|_| {});
    let cpu = SourceId(0);
    let debug = target.open_debugger().unwrap();
    let entry = debug
        .set_rule(Rule {
            source: cpu,
            selector: RuleSelector::Instruction { pc: 0xf000 },
        })
        .unwrap();
    target.edit_memory(BASE_RAM, 0, &alt_program).unwrap();
    let RunOutcome::Stopped(stop) = run_debug_frame(&mut target) else {
        panic!("no stop at the first opcode");
    };
    assert_eq!(stop.stops[0].rule_id, entry);
    target.clear_rule(entry).unwrap();
    target
        .poke_registers(&[RegisterPoke {
            master: cpu,
            name: "PC",
            value: 0x1800,
        }])
        .unwrap();
    // Field 1 mixes TIA at reset with MARIA after INPTCTRL is written, so
    // Capture::finish returns no picture; run field 2 for a full MARIA frame.
    run(&mut target);
    run(&mut target);
    let target_thumb = slot_thumb(target.retained_picture());
    assert!(
        target_thumb.iter().any(|&b| b != 0),
        "loaded state picture must not be black"
    );
    let target_hash = target.state_hash();

    for context in [StateContext::File, StateContext::SameBinary] {
        let saved = target.save_bytes(context).unwrap();
        let mut live = fixture(|_| {});
        run(&mut live);
        run(&mut live);
        let before_thumb = slot_thumb(live.retained_picture());
        assert!(
            before_thumb.iter().any(|&b| b != 0),
            "live picture must not be black"
        );
        assert_ne!(before_thumb, target_thumb);

        // A rejected load leaves the live picture intact.
        assert!(live.load_bytes(context, &saved[..saved.len() - 1]).is_err());
        assert_eq!(slot_thumb(live.retained_picture()), before_thumb);

        // A non-speculative load clears the pre-load picture so a save right
        // after the load carries no stale frame and top-runtime's loaded-slot
        // thumbnail fallback can take effect.
        assert!(!live.speculative);
        live.load_bytes(context, &saved).unwrap();
        assert_eq!(live.state_hash(), target_hash);
        assert!(live.retained_picture().is_none());
        assert!(live.picture.codes.is_empty());
        assert!(slot_thumb(live.retained_picture()).iter().all(|&b| b == 0));
    }
}

#[test]
fn file_and_positional_refusals_are_atomic() {
    for context in [StateContext::File, StateContext::SameBinary] {
        let mut original = fixture(|_| {});
        run(&mut original);
        let bytes = original.save_bytes(context).unwrap();
        let mismatches: [fn(&mut Config); 5] = [
            |config| config.seed ^= 1,
            |config| config.left_difficulty_a = true,
            |config| config.right_difficulty_a = true,
            |config| config.cartridge.region = Region::Pal,
            |config| config.cartridge.controllers[0] = Controller::None,
        ];
        for change in mismatches {
            let mut other = fixture(change);
            let before = other.state_hash();
            assert_eq!(
                other.load_bytes(context, &bytes),
                Err(StateError::Incompatible)
            );
            assert_eq!(other.state_hash(), before);
            assert_eq!(other.cut(), Time::a7800(0));
        }
        let mut same = fixture(|_| {});
        let before = same.state_hash();
        assert!(same.load_bytes(context, &bytes[..bytes.len() - 1]).is_err());
        assert_eq!(same.state_hash(), before);
        same.load_bytes(context, &bytes).unwrap();
        assert_eq!(same.state_hash(), original.state_hash());
    }
}

#[test]
fn movie_keeps_future_inputs_and_same_edge_order() {
    let mut original = fixture(|config| config.cartridge.controllers[0] = Controller::LightGun);
    let at = Time::a7800(44);
    let press = HostEventKind::AtariPause { pressed: true };
    original.submit_input(at, press.clone()).unwrap();
    original.begin_movie().unwrap();
    assert_eq!(
        original.submit_input(
            at,
            HostEventKind::Pad {
                port: 0,
                buttons: 1
            }
        ),
        Err(SubmitError::Invalid)
    );
    original
        .submit_input(at, HostEventKind::AtariPause { pressed: false })
        .unwrap();
    original
        .submit_input(
            at,
            HostEventKind::Gun {
                port: 0,
                secondary: false,
                input: top_host_api::GunInput::default(),
            },
        )
        .unwrap();
    let movie = original.finish_movie().unwrap();
    let movie = A7800Movie::decode(&movie.encode().unwrap()).unwrap();
    assert_eq!(movie.entries().len(), 2);
    assert_eq!(movie.entries()[1].ordinal, 1);
    let mut replay = fixture(|config| config.cartridge.controllers[0] = Controller::LightGun);
    movie.restore_start(&mut replay).unwrap();
    movie.replay_due(&mut replay, &mut 0).unwrap();
    assert_eq!(run(&mut original), run(&mut replay));
    assert_eq!(original.state_hash(), replay.state_hash());
}

#[test]
fn presentation_is_outside_movie_and_state_identity() {
    let mut stock = fixture(|_| {});
    let mut full = fixture(|_| {});
    full.set_presentation(Presentation {
        crop: Crop::Full,
        palette: Some([[0x10, 0x20, 0x30]; 256]),
        ..Presentation::default()
    });
    assert_eq!(stock.replay_identity(), full.replay_identity());
    assert_eq!(run(&mut stock), run(&mut full));
    assert_ne!(stock.av_info().width, full.av_info().width);
    assert_eq!(stock.state_hash(), full.state_hash());
}

#[test]
fn the_palette_option_is_read_back_and_leaves_the_machine_alone() {
    let mut stock = fixture(|_| {});
    let mut chosen = fixture(|_| {});
    for value in ["ntsc", "pal", "auto"] {
        chosen.set_option(PALETTE_KEY, value).unwrap();
        assert_eq!(chosen.value(PALETTE_KEY), Some(value));
    }
    chosen.set_option(PALETTE_KEY, "pal").unwrap();
    assert_eq!(run(&mut stock), run(&mut chosen));
    assert_eq!(stock.state_hash(), chosen.state_hash());
}

#[test]
fn the_artifact_option_is_read_back_and_leaves_the_machine_alone() {
    let mut stock = fixture(|_| {});
    let mut chosen = fixture(|_| {});
    assert_eq!(chosen.value(ARTIFACT_KEY), Some("off"));
    for value in ["normal", "off", "reversed"] {
        chosen.set_option(ARTIFACT_KEY, value).unwrap();
        assert_eq!(chosen.value(ARTIFACT_KEY), Some(value));
    }
    assert_eq!(stock.replay_identity(), chosen.replay_identity());
    // The frame digests cover native codes, never the presented surface.
    assert_eq!(run(&mut stock), run(&mut chosen));
    assert_eq!(stock.state_hash(), chosen.state_hash());
}

#[test]
fn a_controller_swap_applies_live_and_replays() {
    let mut original = fixture(|_| {});
    let identity = original.replay_identity();
    run(&mut original);
    original.begin_movie().unwrap();
    original.set_option(A7800_PORT_KEYS[0], "driving").unwrap();
    assert_eq!(original.value(A7800_PORT_KEYS[0]), Some("driving"));
    assert_eq!(original.device(0), Some(769));
    original
        .submit_input(
            Time {
                edge: original.cut().edge + 2,
                ..original.cut()
            },
            HostEventKind::AtariDriving {
                port: 0,
                steps: 1,
                fire: true,
            },
        )
        .unwrap();
    assert_eq!(original.replay_identity(), identity);
    let movie = original.finish_movie().unwrap();
    let movie = A7800Movie::decode(&movie.encode().unwrap()).unwrap();
    assert_eq!(movie.entries().len(), 2);

    let mut replay = fixture(|_| {});
    movie.restore_start(&mut replay).unwrap();
    movie.replay_due(&mut replay, &mut 0).unwrap();
    assert_eq!(run(&mut original), run(&mut replay));
    assert_eq!(original.state_hash(), replay.state_hash());
    assert_eq!(replay.device(0), Some(769));

    // "From the game" brings back what the session started with.
    original.set_option(A7800_PORT_KEYS[0], "auto").unwrap();
    assert_eq!(original.value(A7800_PORT_KEYS[0]), Some("proline"));
}

#[test]
fn a_state_carries_the_controller() {
    let mut original = fixture(|_| {});
    original.set_option(A7800_PORT_KEYS[1], "joystick").unwrap();
    run(&mut original);
    for context in [StateContext::File, StateContext::SameBinary] {
        let bytes = original.save_bytes(context).unwrap();
        let mut restored = fixture(|_| {});
        restored.load_bytes(context, &bytes).unwrap();
        assert_eq!(restored.value(A7800_PORT_KEYS[1]), Some("joystick"));
    }
}

#[test]
fn a_save_device_the_session_started_without_waits_for_the_next_start() {
    let mut session = fixture(|_| {});
    session.set_option(A7800_PORT_KEYS[1], "atarivox").unwrap();
    assert_eq!(session.value(A7800_PORT_KEYS[1]), Some("proline"));
    assert!(session.set_device(1, 1792).is_err());

    let mut fitted = fixture(|config| config.cartridge.controllers[1] = Controller::AtariVox);
    fitted.set_option(A7800_PORT_KEYS[1], "joystick").unwrap();
    fitted.set_option(A7800_PORT_KEYS[1], "atarivox").unwrap();
    assert_eq!(fitted.value(A7800_PORT_KEYS[1]), Some("atarivox"));
    assert_eq!(
        fitted.set_option(A7800_PORT_KEYS[0], "atarivox"),
        Err(EventError::Unsupported)
    );
}

#[test]
fn restore_detaches_only_a_divergent_battery_branch() {
    use top_core::cartridge::a7800::{Ram, RamDecode, Window};

    let mut session = fixture(|config| {
        config.cartridge.window = Window::Ram(Ram {
            capacity: 16_384,
            decode: RamDecode::Full,
            battery: true,
        });
    });
    let cold = session.system.a7800_cartridge_battery().unwrap().to_vec();
    session.battery = Some(Battery::new([1; 32], &cold));
    let mut checkpoint = session.checkpoint().unwrap();
    let mut wrong = session.save_bytes(StateContext::SameBinary).unwrap();
    wrong[8] ^= 1;
    assert_eq!(
        session.load_bytes(StateContext::SameBinary, &wrong),
        Err(StateError::Incompatible)
    );
    assert!(!session.battery_detached());
    assert!(session.battery_write().is_none());

    // A confirmed change has a distinct durable baseline. A save/load of a
    // different working image from that baseline branches privately.
    let mut confirmed = cold;
    confirmed[0] = 0x42;
    session.battery.as_mut().unwrap().writer.confirm(&confirmed);
    assert!(session.battery_write().is_some());
    session.restore_checkpoint(&mut checkpoint).unwrap();
    assert!(session.battery_detached());
    assert!(session.battery_write().is_none());
}

#[test]
fn file_restore_inside_a_raster_publishes_the_available_native_suffix() {
    let mut original = fixture(|_| {});
    let at = Time::a7800(50_000);
    original
        .capture
        .run(&mut original.system, at, true)
        .unwrap();
    let mut checkpoint = original.checkpoint().unwrap();
    let file = original.save_bytes(StateContext::File).unwrap();
    let expected = run(&mut original);

    original.restore_checkpoint(&mut checkpoint).unwrap();
    assert_eq!(run(&mut original), expected);

    original.load_bytes(StateContext::File, &file).unwrap();
    let outcome = original.run_frame(
        RunControl {
            video: true,
            audio: false,
            audio_never_needed: false,
            phase: ExecutionPhase::Retained,
        },
        &mut FrameOutputs {
            video: VideoOut::None,
            audio: &mut Sink,
            effects: &mut Sink,
        },
    );
    assert_eq!(outcome, RunOutcome::FrameDone);
    assert_eq!(original.digests(), None);
    let partial = original.native_field().unwrap();
    assert!(!partial.info.complete);
    assert!(partial.spans[0].start > 0);
    assert!(partial.lines[0].origin + partial.spans[0].start >= at.edge);
}

fn run_debug_frame(session: &mut A7800Session) -> RunOutcome {
    session.run_frame(
        RunControl {
            video: true,
            audio: true,
            audio_never_needed: false,
            phase: ExecutionPhase::Retained,
        },
        &mut FrameOutputs {
            video: VideoOut::None,
            audio: &mut Sink,
            effects: &mut Sink,
        },
    )
}

#[test]
fn debugger_zero_cut_ties_resume_once_and_retain_one_frame() {
    use super::debug::{cpu_bus, display_list};
    use top_core::a7800::BoardEvent;
    use top_host_api::{
        A7800Page, AccessKind, AccessPhase, AccessSpace, Rule, RuleAction, RuleSelector, SourceId,
    };

    let mut play = fixture(|_| {});
    let mut observed = fixture(|_| {});
    let start = observed.state_hash().unwrap();
    let probe = observed.open_debugger().unwrap();
    probe.set_a7800_capture(A7800Page::CpuBus, true).unwrap();
    probe
        .set_a7800_capture(A7800Page::DisplayList, true)
        .unwrap();

    let watch = Rule {
        source: SourceId(0),
        selector: RuleSelector::Access {
            space: AccessSpace::Architectural(AddressSpace(0)),
            addresses: 0..=u64::from(u16::MAX),
            kind: AccessKind::Read,
            lanes: 1,
            phase: AccessPhase::Pre,
            value: None,
            status: None,
            action: RuleAction::Stop,
        },
    };
    let one = probe.set_rule(watch.clone()).unwrap();
    let two = probe.set_rule(watch).unwrap();
    let RunOutcome::Stopped(first) = run_debug_frame(&mut observed) else {
        panic!("no first stop")
    };
    assert_eq!(first.cut, Time::a7800(0));
    assert!(!first.field_finalized);
    assert_eq!(
        first
            .stops
            .iter()
            .map(|hit| hit.rule_id)
            .collect::<Vec<_>>(),
        [one, two]
    );
    assert!(first.stops.iter().all(|hit| hit.pending));
    assert_eq!(observed.state_hash().unwrap(), start);
    assert!(
        cpu_bus::capture(Probe::a7800(&observed).unwrap())
            .unwrap()
            .events()
            .is_empty()
    );

    let RunOutcome::Stopped(second) = run_debug_frame(&mut observed) else {
        panic!("no next stop")
    };
    assert!(second.cut.edge > first.cut.edge);
    let captured = cpu_bus::capture(Probe::a7800(&observed).unwrap()).unwrap();
    assert_eq!(
        captured
            .events()
            .iter()
            .filter(|e| matches!(e.0, BoardEvent::CpuIssue { at: 0, .. }))
            .count(),
        1
    );
    observed.clear_rule(one).unwrap();
    observed.clear_rule(two).unwrap();

    assert_eq!(run(&mut observed), run(&mut play));
    assert_eq!(observed.state_hash(), play.state_hash());
    assert_eq!(
        observed.native_pcm().unwrap().frames,
        play.native_pcm().unwrap().frames
    );
    let lists = display_list::capture(Probe::a7800(&observed).unwrap()).unwrap();
    assert!(
        lists
            .events()
            .iter()
            .any(|e| matches!(e.0, BoardEvent::DmaRead { zone: Some(_), .. }))
    );
    assert_eq!(lists.dropped(), 0);
}

#[test]
fn debugger_checks_an_exclusive_field_end_and_finalizes_it_once() {
    use top_host_api::StepUnit;

    let mut play = fixture(|_| {});
    let mut debug = fixture(|_| {});
    let target = debug.nominal_maria_field_ticks();
    debug
        .capture
        .run(&mut debug.system, Time::a7800(target - 1), true)
        .unwrap();
    let id = debug.open_debugger().unwrap().step(StepUnit::Line).unwrap();

    let RunOutcome::Stopped(stop) = run_debug_frame(&mut debug) else {
        panic!("no line stop")
    };
    assert_eq!(stop.cut, Time::a7800(target));
    assert!(stop.field_finalized);
    assert!(!stop.step_pending);
    assert_eq!(stop.stops[0].rule_id, id);
    assert!(stop.stops[0].pending);
    assert_eq!(debug.digests(), Some(run(&mut play)));
    assert_eq!(debug.state_hash(), play.state_hash());
    assert_eq!(run(&mut debug), run(&mut play));
}

#[test]
fn opening_the_atari_7800_debugger_ends_the_claim() {
    use top_host_api::{A7800Page, DebugError, WorkspaceCommand};

    let mut session = fixture(|_| {});
    assert!(session.set_integrity_mode(true).is_err());
    // The synthetic fixture has no catalogue entry. Inject only the host's
    // eligibility result to exercise claim admission and the workspace command.
    session.qualification.catalogued = true;
    let approved = crate::a7800::claims::HardcoreApproval {
        build: env!("CARGO_PKG_VERSION"),
        title: session.content_identity,
        configuration: session.system.a7800_fingerprint(),
    };
    session
        .enter_claim_approved_by(crate::IntegrityClaim::Hardcore, None, &[approved])
        .unwrap();
    assert_eq!(
        session.active_integrity_claim(),
        Some(crate::IntegrityClaim::Hardcore)
    );

    let probe = CoreSession::probe(&mut session).unwrap();
    assert!(probe.a7800().is_none());
    assert_eq!(
        probe.set_a7800_capture(A7800Page::Guest, true),
        Err(DebugError::Refused)
    );
    WorkspaceCommand::A7800OpenDebugger.apply(probe).unwrap();

    assert_eq!(session.active_integrity_claim(), None);
    assert!(session.a7800().is_some());
    session.set_a7800_capture(A7800Page::Guest, true).unwrap();
    assert!(session.set_integrity_mode(true).is_err());
}

#[test]
fn hsc_confirms_only_retained_frames_and_detaches_after_divergent_restore() {
    use top_core::cartridge::a7800::Expansion;

    for expansion in [Expansion::HighScore, Expansion::Xm] {
        assert_hsc_retained_write(fixture(|config| config.cartridge.expansion = expansion));
    }
}

fn assert_hsc_retained_write(mut session: A7800Session) {
    let mut initial = session.checkpoint().unwrap();
    let outcome = session.run_frame(
        RunControl {
            video: false,
            audio: false,
            audio_never_needed: false,
            phase: ExecutionPhase::Speculative,
        },
        &mut FrameOutputs {
            video: VideoOut::None,
            audio: &mut Sink,
            effects: &mut Sink,
        },
    );
    assert_eq!(outcome, RunOutcome::FrameDone);
    assert_eq!(session.system.a7800_hsc_sram().unwrap()[0], 0x42);
    assert!(session.hsc_write().is_none());

    session.restore_checkpoint(&mut initial).unwrap();
    run(&mut session);
    let (write, base) = session.hsc_write().unwrap();
    assert_eq!(base, &[0xff; 2048]);
    let page = write.pages().first().unwrap();
    assert_eq!((page.offset, page.bytes[0]), (0, 0x42));
    let id = write.id();
    assert!(session.acknowledge_hsc(id, crate::WriteAck::Complete));
    assert!(session.hsc_write().is_none());

    session.restore_checkpoint(&mut initial).unwrap();
    assert_eq!(session.system.a7800_hsc_sram().unwrap()[0], 0xff);
    run(&mut session);
    assert!(session.hsc_write().is_none());
}

#[test]
fn tier_b_movies_replay_the_same_queued_input_edges() {
    use top_host_api::TrackballInput;

    let cases = [
        (
            [Controller::Snes2Atari, Controller::Trackball],
            [
                HostEventKind::Pad {
                    port: 0,
                    buttons: 0x0a53,
                },
                HostEventKind::Trackball {
                    port: 1,
                    input: TrackballInput {
                        delta: [1, -2],
                        buttons: 1,
                    },
                },
            ],
        ),
        (
            [Controller::Driving, Controller::Keypad],
            [
                HostEventKind::AtariDriving {
                    port: 0,
                    steps: -3,
                    fire: true,
                },
                HostEventKind::AtariKeypad {
                    port: 1,
                    rows: [1, 2, 4, 7],
                },
            ],
        ),
        (
            [Controller::StMouse, Controller::AmigaMouse],
            [
                HostEventKind::Mouse {
                    port: 0,
                    dx: 38_001,
                    dy: i32::MIN,
                    buttons: 1,
                },
                HostEventKind::Mouse {
                    port: 1,
                    dx: -1,
                    dy: 1,
                    buttons: 0,
                },
            ],
        ),
    ];
    for (controllers, events) in cases {
        let config = |config: &mut Config| config.cartridge.controllers = controllers;
        let mut original = fixture(config);
        let mut replay = fixture(config);
        original.begin_movie().unwrap();
        for event in &events {
            original
                .submit_input(Time::a7800(100), event.clone())
                .unwrap();
        }
        let movie = original.finish_movie().unwrap();
        let movie = A7800Movie::decode(&movie.encode().unwrap()).unwrap();
        movie.restore_start(&mut replay).unwrap();
        let mut cursor = 0;
        movie.replay_due(&mut replay, &mut cursor).unwrap();
        assert_eq!(
            movie
                .entries()
                .iter()
                .map(|entry| &entry.event)
                .collect::<Vec<_>>(),
            events.iter().collect::<Vec<_>>()
        );
        assert_eq!(cursor, events.len());
        assert_eq!(run(&mut original), run(&mut replay));
        assert_eq!(original.state_hash(), replay.state_hash());
    }
}

#[test]
fn debugger_physical_edit_undo_redo_and_freeze_are_journaled() {
    use super::debug::mutation::{BASE_RAM, RIOT_RAM};
    use top_host_api::{DebugError, MutationOrigin};

    let mut session = fixture(|_| {});
    let mut original = [0; 2];
    session.peek(BASE_RAM, 0, &mut original).unwrap();
    let edited = original.map(|byte| !byte);
    session.edit_memory(BASE_RAM, 0, &edited).unwrap();
    session.edit_memory(BASE_RAM, 0, &edited).unwrap();
    assert_eq!(session.outside_writes(), 1);
    assert_eq!(
        session.edit_memory(RIOT_RAM, 127, &[1, 2]),
        Err(DebugError::InvalidTarget)
    );
    assert_eq!(session.outside_writes(), 1);

    session.undo_mutation().unwrap();
    let mut bytes = [0; 2];
    session.peek(BASE_RAM, 0, &mut bytes).unwrap();
    assert_eq!(bytes, original);
    session.redo_mutation().unwrap();
    session.peek(BASE_RAM, 0, &mut bytes).unwrap();
    assert_eq!(bytes, edited);

    session.add_freeze(BASE_RAM, 0, 2).unwrap();
    session.edit_memory(BASE_RAM, 0, &original).unwrap();
    run(&mut session);
    session.peek(BASE_RAM, 0, &mut bytes).unwrap();
    assert_eq!(bytes, edited);
    let transcript = session.mutation_transcript().unwrap();
    assert_eq!(transcript.entries.len(), 5);
    assert_eq!(
        transcript.entries.last().unwrap().origin,
        MutationOrigin::Freeze
    );
    assert!(
        !transcript.can_undo,
        "the freeze was applied at the preceding cut"
    );
}

#[test]
fn debugger_edit_keeps_high_score_bytes_private() {
    use super::debug::mutation::HSC_SRAM;

    let mut session = fixture(|config| {
        config.cartridge.expansion = top_core::cartridge::a7800::Expansion::HighScore;
    });
    session.edit_memory(HSC_SRAM, 1, &[0x23]).unwrap();
    run(&mut session);
    let mut byte = [0];
    session.peek(HSC_SRAM, 1, &mut byte).unwrap();
    assert_eq!(byte, [0x23]);
    assert!(session.hsc_write().is_none());
}

#[test]
fn debugger_register_transaction_retargets_an_unstrobed_fetch() {
    use top_host_api::{RegisterPoke, Rule, RuleSelector, SourceId};

    let mut session = fixture(|_| {});
    let debug = session.open_debugger().unwrap();
    let cpu = SourceId(0);
    let id = debug
        .set_rule(Rule {
            source: cpu,
            selector: RuleSelector::Instruction { pc: 0xf000 },
        })
        .unwrap();
    let RunOutcome::Stopped(stop) = run_debug_frame(&mut session) else {
        panic!("no stop at the first opcode");
    };
    assert_eq!(stop.stops[0].rule_id, id);
    session.clear_rule(id).unwrap();
    session
        .poke_registers(&[
            RegisterPoke {
                master: cpu,
                name: "PC",
                value: 0xf002,
            },
            RegisterPoke {
                master: cpu,
                name: "A",
                value: 2,
            },
        ])
        .unwrap();
    let r = session.system.a7800_registers();
    assert_eq!((r.pc, r.a), (0xf002, 2));
    session.undo_mutation().unwrap();
    assert_eq!(session.system.a7800_registers().pc, 0xf000);
    session.redo_mutation().unwrap();
    assert_eq!(session.system.a7800_registers().pc, 0xf002);
    run(&mut session);
}

#[test]
fn maria_display_list_selects_the_writer_one_line_after_dma() {
    use top_host_api::A7800Page;

    let mut session = fixture(|_| {});
    let probe = session.open_debugger().unwrap();
    probe
        .set_a7800_capture(A7800Page::DisplayList, true)
        .unwrap();
    run(&mut session);
    let view = session.a7800_display_list().unwrap();
    let zone = &view.zones[0];
    assert_eq!((zone.dll, zone.list, zone.height), (0xc000, 0xc100, 16));
    assert!(!zone.dli && !zone.hole_8 && !zone.hole_16);
    assert_eq!(view.hit(16, 0), None);
    assert_eq!(view.hit(15, 1), Some((0, None)));
    assert_eq!(view.hit(16, 1), Some((0, Some(0))));
    assert_eq!(view.hit(263, 1), Some((0, Some(0))));
    assert_eq!(view.hit(264, 1), Some((0, None)));
    let object = &view.rows[1].objects[0];
    assert_eq!(
        (object.header, object.source, object.width, object.x),
        (0xc100, 0x8000, 31, 8)
    );
    assert_eq!(object.preview, vec![Some(1); 31 * 8]);
    session
        .set_a7800_capture(A7800Page::DisplayList, false)
        .unwrap();
    assert!(session.a7800_display_list().is_none());
}

#[test]
fn sally_source_step_runs_through_two_opcodes_on_the_initial_line() {
    use super::debug::symbols;
    use top_host_api::{A7800Page, Rule, RuleSelector, SourceId, StepUnit, StopDetail};

    // The DMA fixture executes LDA at $F008 and STA at $F00A from its fixed
    // bank, then begins its next source line at $F00D.
    let mut session = fixture(|_| {});
    let mut symbols = symbols::A7800Symbols::default();
    symbols
        .add_ld65(
            "fixture.dbg",
            "version\tmajor=2,minor=0\n\
        seg\tid=0,name=\"CODE\",start=0xf008,size=7,ooffs=126984\n\
        file\tid=0,name=\"fixture.s\"\n\
        span\tid=0,seg=0,start=0,size=5\n\
        span\tid=1,seg=0,start=5,size=2\n\
        line\tid=0,file=0,line=1,span=0\n\
        line\tid=1,file=0,line=2,span=1\n",
        )
        .unwrap();
    session.set_symbols(symbols);
    let probe = session.open_debugger().unwrap();
    let master = SourceId(0);
    probe.set_a7800_capture(A7800Page::Symbols, true).unwrap();
    let first = probe
        .set_rule(Rule {
            source: master,
            selector: RuleSelector::SourceLine {
                file: "fixture.s".into(),
                line: 1,
                bound_line: None,
            },
        })
        .unwrap();
    let RunOutcome::Stopped(start) = run_debug_frame(&mut session) else {
        panic!("source breakpoint did not stop");
    };
    assert_eq!(start.stops[0].rule_id, first);
    session.clear_rule(first).unwrap();
    let unit = StepUnit::Source { master };
    let step = session.step(unit).unwrap();
    let RunOutcome::Stopped(next) = run_debug_frame(&mut session) else {
        panic!("source step did not stop");
    };
    assert!(next.cut.edge > start.cut.edge);
    assert_eq!(next.stops[0].rule_id, step);
    assert_eq!(next.stops[0].detail, StopDetail::Step(unit));
    assert_eq!(session.location(master).unwrap().pc, 0xf00d);

    let capture = symbols::capture(Probe::a7800(&session).unwrap()).unwrap();
    for (pc, offset) in [(0xf008, 0x1f008), (0xf00a, 0x1f00a)] {
        assert_eq!(
            capture
                .events()
                .iter()
                .filter(|event| event.place() == Some((pc, Some(offset))))
                .count(),
            1
        );
    }
}

#[test]
fn memory_page_logs_physical_cpu_and_maria_usage_across_fields() {
    use super::debug::memory::{self, CdlFlags};
    use top_host_api::{A7800MemoryRegion, A7800Page};

    let mut session = fixture(|_| {});
    let mut play = fixture(|_| {});
    session.set_a7800_capture(A7800Page::Memory, true).unwrap();

    assert_eq!(run(&mut session), run(&mut play));
    assert_eq!(session.state_hash(), play.state_hash());
    let board = session.a7800().unwrap();
    let (first, lost) = memory::cdl(board).unwrap();
    assert_eq!(lost, 0);
    // The CPU's fixed-bank instruction at F008 executes after the BIOS
    // drops out. DMA uses both the fixed bank and the selected bank 1.
    assert_eq!(first[&0x1f008].bits(), CdlFlags::CPU_OPCODE.bits());
    assert_eq!(first[&0x1f009].bits(), CdlFlags::CPU_OPERAND.bits());
    assert_eq!(first[&0x1c000].bits(), CdlFlags::MARIA_DLL.bits());
    assert_eq!(first[&0x1c100].bits(), CdlFlags::MARIA_DL.bits());
    assert_eq!(first[&0x4000].bits(), CdlFlags::MARIA_GRAPHICS.bits());
    assert_eq!(
        board.region_byte(A7800MemoryRegion::CartridgeRom, 0x4000),
        Some(0x55)
    );

    assert_eq!(run(&mut session), run(&mut play));
    let (second, lost) = memory::cdl(session.a7800().unwrap()).unwrap();
    assert_eq!(lost, 0);
    for (offset, flags) in first {
        assert_eq!(second[&offset].bits() & flags.bits(), flags.bits());
    }

    session.set_a7800_capture(A7800Page::Memory, false).unwrap();
    assert!(memory::cdl(session.a7800().unwrap()).is_none());
}

#[test]
fn dma_budget_capture_replays_at_a_pending_opcode_and_releases_when_disabled() {
    use top_host_api::{
        A7800DmaCapture, A7800DmaEventKind, A7800Page, Probe, Rule, RuleSelector, SourceId,
    };

    let mut plain = fixture(|_| {});
    let mut stopped = fixture(|_| {});
    for session in [&mut plain, &mut stopped] {
        session
            .open_debugger()
            .unwrap()
            .set_a7800_capture(A7800Page::DmaBudget, true)
            .unwrap();
    }
    let rule = stopped
        .set_rule(Rule {
            source: SourceId(0),
            // The synthetic BIOS reset vector enters at $F000.
            selector: RuleSelector::Instruction { pc: 0xf000 },
        })
        .unwrap();
    let RunOutcome::Stopped(stop) = run_debug_frame(&mut stopped) else {
        panic!("no opcode stop");
    };
    let capture = A7800DmaCapture::from_probe(stopped.a7800().unwrap()).unwrap();
    assert_eq!(capture.cut, stop.cut.edge);
    assert!(
        capture
            .events
            .iter()
            .all(|event| event.edge < stop.cut.edge)
    );
    stopped.clear_rule(rule).unwrap();
    assert_eq!(run(&mut plain), run(&mut stopped));
    let expected = A7800DmaCapture::from_probe(plain.a7800().unwrap()).unwrap();
    let actual = A7800DmaCapture::from_probe(stopped.a7800().unwrap()).unwrap();
    assert_eq!(actual, expected);
    assert_eq!(actual.dropped, 0);
    for device in [
        top_host_api::A7800RegisterDevice::Bank,
        top_host_api::A7800RegisterDevice::Maria,
        top_host_api::A7800RegisterDevice::Tia,
    ] {
        assert!(actual.events.iter().any(|e| matches!(
            e.kind, A7800DmaEventKind::Register { device: selected, write: true, .. }
                if selected == device
        ) && e.pc.is_some()));
    }
    assert!(
        actual
            .events
            .iter()
            .any(|e| matches!(e.kind, A7800DmaEventKind::Release))
    );
    assert!(
        actual
            .budgets()
            .iter()
            .any(|row| row.charged_dots > 0 && row.halt_ticks > 0)
    );
    assert!(
        actual
            .budgets()
            .iter()
            .all(|row| { row.cpu_ticks + row.halt_ticks + row.wsync_ticks == row.observed_ticks })
    );
    stopped
        .set_a7800_capture(A7800Page::DmaBudget, false)
        .unwrap();
    assert!(A7800DmaCapture::from_probe(stopped.a7800().unwrap()).is_none());
    assert!(!stopped.debug_active());
}

#[test]
fn atari7800_listening_mix_preserves_native_pcm_and_state() {
    use top_host_api::{A7800AudioMix, WorkspaceCommand};

    #[derive(Default)]
    struct Playback(Vec<[i16; 2]>);
    impl top_host_api::AudioSink for Playback {
        fn push(&mut self, batch: PcmBatch<'_>) {
            self.0.extend_from_slice(batch.frames);
        }
    }

    fn listen(session: &mut A7800Session) -> Vec<[i16; 2]> {
        let mut audio = Playback::default();
        let outcome = session.run_frame(
            RunControl {
                video: true,
                audio: true,
                audio_never_needed: false,
                phase: ExecutionPhase::Retained,
            },
            &mut FrameOutputs {
                video: VideoOut::None,
                audio: &mut audio,
                effects: &mut Sink,
            },
        );
        assert_eq!(outcome, RunOutcome::FrameDone);
        audio.0
    }

    let mut plain = fixture(|_| {});
    let mut monitored = fixture(|_| {});
    WorkspaceCommand::A7800AudioPanel(true)
        .apply(&mut monitored)
        .unwrap();
    WorkspaceCommand::A7800AudioMix(A7800AudioMix { muted: 3, solo: 1 })
        .apply(&mut monitored)
        .unwrap();

    let canonical = listen(&mut plain);
    let muted = listen(&mut monitored);
    assert_eq!(canonical.len(), muted.len());
    assert!(canonical.iter().any(|&sample| sample != [0; 2]));
    assert!(muted.iter().all(|&sample| sample == [0; 2]));
    assert_eq!(monitored.native_pcm().unwrap().frames, canonical);
    assert_eq!(monitored.digests(), plain.digests());
    assert_eq!(monitored.state_hash(), plain.state_hash());

    WorkspaceCommand::A7800AudioPanel(false)
        .apply(&mut monitored)
        .unwrap();
    assert_eq!(listen(&mut monitored), listen(&mut plain));
}

#[test]
fn a_freeze_arms_the_probe_and_a_search_does_not() {
    use top_host_api::{
        MemorySearchEndian, MemorySearchFormat, MemorySearchInitial, MemorySearchRequest,
        MemorySearchSignedness, MemorySearchWidth, Probe as _,
    };

    let mut session = fixture(|_| {});
    assert!(!session.armed());
    let request = MemorySearchRequest {
        space: super::debug::mutation::BASE_RAM,
        address: 0,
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

    let id = session
        .add_freeze(super::debug::mutation::BASE_RAM, 0, 1)
        .unwrap();
    assert!(session.armed());
    run(&mut session);
    assert!(session.armed());
    session.remove_freeze(id).unwrap();
    assert!(!session.armed());
}

#[test]
fn debugger_search_refines_physical_ram_samples_and_clears_results() {
    use super::debug::mutation::BASE_RAM;
    use top_host_api::{DebugError, MemorySearchRefinement, MemorySearchRequest};

    let mut session = fixture(|_| {});
    session.edit_memory(BASE_RAM, 4, &[7, 7, 8]).unwrap();
    let cut = session.cut();
    let writes = session.outside_writes();
    let initial = session
        .memory_search_start(MemorySearchRequest {
            space: BASE_RAM,
            address: 4,
            len: 3,
            format: top_host_api::MemorySearchFormat {
                width: top_host_api::MemorySearchWidth::Byte,
                endian: top_host_api::MemorySearchEndian::Little,
                signedness: top_host_api::MemorySearchSignedness::Unsigned,
            },
            initial: top_host_api::MemorySearchInitial::Exact(7),
        })
        .unwrap();
    assert_eq!(initial.total, 2);
    let page = session.memory_search_page(1, 1).unwrap();
    assert_eq!(page.rows.len(), 1);
    assert_eq!((page.rows[0].address, page.rows[0].value), (5, 7));
    assert_eq!(session.cut(), cut);
    assert_eq!(session.outside_writes(), writes);

    session.edit_memory(BASE_RAM, 4, &[7, 9, 7]).unwrap();
    let refined = session
        .memory_search_refine(MemorySearchRefinement::Changed)
        .unwrap();
    assert_eq!(refined.total, 1);
    let page = session.memory_search_page(0, 8).unwrap();
    assert_eq!((page.rows[0].address, page.rows[0].value), (5, 9));

    session.memory_search_clear().unwrap();
    assert_eq!(
        session.memory_search_page(0, 8),
        Err(DebugError::Unavailable)
    );
    assert_eq!(
        session.memory_search_refine(MemorySearchRefinement::Changed),
        Err(DebugError::Unavailable)
    );
}

#[test]
fn sally_breaks_at_a_unique_label_and_rejects_unknown_or_ambiguous_names() {
    use super::debug::symbols::A7800Symbols;
    use top_host_api::{DebugError, SourceId};

    let mut session = fixture(|_| {});
    let mut symbols = A7800Symbols::default();
    symbols
        .add_ld65(
            "fixture.dbg",
            "version\tmajor=2,minor=0\n\
        seg\tid=0,name=\"CODE\",start=0xf008,size=7,ooffs=126984\n\
        seg\tid=1,name=\"OTHER\",start=0xf008,size=7,ooffs=8\n\
        sym\tid=0,name=\"main\",val=0xf008,seg=0,type=lab\n\
        sym\tid=1,name=\"other\",val=0xf008,seg=1,type=lab\n\
        sym\tid=2,name=\"duplicate\",val=0xf008,seg=0,type=lab\n\
        sym\tid=3,name=\"duplicate\",val=0xf008,seg=1,type=lab\n",
        )
        .unwrap();
    session.set_symbols(symbols);
    let probe = session.open_debugger().unwrap();
    assert!(probe.supports_labels(SourceId(0)));
    assert_eq!(
        probe.break_at_label("missing"),
        Err(DebugError::InvalidTarget)
    );
    assert_eq!(
        probe.break_at_label("duplicate"),
        Err(DebugError::InvalidTarget)
    );
    assert!(probe.rules().is_empty());

    probe.break_at_label("other").unwrap();
    let id = probe.break_at_label("main").unwrap();
    let RunOutcome::Stopped(stop) = run_debug_frame(&mut session) else {
        panic!("label breakpoint missed");
    };
    assert_eq!(stop.stops.len(), 1);
    assert_eq!(stop.stops[0].rule_id, id);
}

#[test]
fn sally_condition_and_bus_capture_retain_only_completed_fetches() {
    use core::num::NonZeroU32;
    use top_host_api::{
        A7800Page, Rule, RuleOptions, RuleSelector, RuleTrigger, SourceId, StepUnit,
    };

    let mut session = fixture(|_| {});
    let debug = session.open_debugger().unwrap();
    debug.set_a7800_capture(A7800Page::CpuBus, true).unwrap();
    let cpu = SourceId(0);
    let id = debug
        .set_rule(Rule {
            source: cpu,
            selector: RuleSelector::Conditional {
                trigger: RuleTrigger::Pc(0xf008),
                options: RuleOptions {
                    condition: Some(
                        "frame == 0 && line == 0 && cycle > 0 && peek8(sally, $f008) == $a9".into(),
                    ),
                    every: NonZeroU32::new(1),
                    ..RuleOptions::default()
                },
            },
        })
        .unwrap();

    let RunOutcome::Stopped(stop) = run_debug_frame(&mut session) else {
        panic!("conditional breakpoint missed");
    };
    assert_eq!(stop.stops[0].rule_id, id);
    let view = session.a7800_cpu_bus().unwrap();
    assert!(
        view.instructions
            .iter()
            .all(|instruction| instruction.pc != 0xf008)
    );

    session.clear_rule(id).unwrap();
    let step_id = session.step(StepUnit::Instruction { master: cpu }).unwrap();
    let RunOutcome::Stopped(stop) = run_debug_frame(&mut session) else {
        panic!("instruction step missed");
    };
    assert_eq!(stop.stops[0].rule_id, step_id);
    let view = session.a7800_cpu_bus().unwrap();
    let instruction = view
        .instructions
        .iter()
        .find(|row| row.pc == 0xf008)
        .unwrap();
    assert_eq!(instruction.bytes[0].unwrap().payload_offset, Some(0x1f008));
    assert_eq!(instruction.bytes[1].unwrap().payload_offset, Some(0x1f009));
    assert!(instruction.disassembly.is_some());

    let id = session.step(StepUnit::MariaZone).unwrap();
    let RunOutcome::Stopped(stop) = run_debug_frame(&mut session) else {
        panic!("zone step missed");
    };
    assert_eq!(stop.stops[0].rule_id, id);
    assert!(!stop.stops[0].pending);

    session.set_a7800_capture(A7800Page::CpuBus, false).unwrap();
    assert!(session.a7800_cpu_bus().is_none());
}

#[test]
fn a_condition_that_cannot_be_evaluated_is_recorded_and_disables_the_rule() {
    use top_host_api::{
        Rule, RuleHitCategory, RuleOptions, RuleSelector, RuleStatus, RuleTrigger, SourceId,
    };

    let mut session = fixture(|_| {});
    let start = session.save_bytes(StateContext::SameBinary).unwrap();
    let debug = session.open_debugger().unwrap();
    let failing = debug
        .set_rule(Rule {
            source: SourceId(0),
            selector: RuleSelector::Conditional {
                trigger: RuleTrigger::Pc(0xf008),
                options: RuleOptions {
                    condition: Some("frame / 0 == 0".into()),
                    ..RuleOptions::default()
                },
            },
        })
        .unwrap();
    let plain = debug
        .set_rule(Rule {
            source: SourceId(0),
            selector: RuleSelector::Instruction { pc: 0xf008 },
        })
        .unwrap();

    // Both rules meet the same fetch. It starts where the previous cycle ends, so
    // the machine is past it at this stop and the next run does not meet it again.
    let RunOutcome::Stopped(stop) = run_debug_frame(&mut session) else {
        panic!("breakpoint missed");
    };
    assert_eq!(stop.stops.len(), 1);
    assert_eq!(stop.stops[0].rule_id, plain);
    assert_eq!(session.rule_status(plain).unwrap().actions, 1);
    assert!(!stop.stops[0].pending);
    assert_eq!(session.rule_status(failing).unwrap().unavailable, 1);
    session.clear_rule(plain).unwrap();

    for _ in 0..2 {
        assert_eq!(run_debug_frame(&mut session), RunOutcome::FrameDone);
        let status = session.rule_status(failing).unwrap();
        assert!(status.disabled);
        assert_eq!((status.unavailable, status.matches), (1, 0));
        assert!(matches!(
            status.last.unwrap().category,
            RuleHitCategory::Unavailable {
                reason: "division by zero",
                ..
            }
        ));
        assert_eq!(session.rule_hits().last(), status.last.as_ref());
        assert!(!session.armed());
    }

    // A loaded state keeps the rule and starts its history again.
    session
        .load_bytes(StateContext::SameBinary, &start)
        .unwrap();
    assert!(session.armed());
    assert!(session.rule_hits().is_empty());
    assert_eq!(session.rule_status(failing), Some(RuleStatus::default()));
    assert_eq!(run_debug_frame(&mut session), RunOutcome::FrameDone);
    assert_eq!(session.rule_status(failing).unwrap().unavailable, 1);
}

#[test]
fn sally_debug_transport_write_uses_the_physical_mutation_journal() {
    let mut session = fixture(|_| {});
    let bus = AddressSpace(0);
    let mut original = [0; 2];
    session.peek(bus, 0x0180, &mut original).unwrap();
    let edited = original.map(|byte| !byte);
    session
        .write_bytes(bus, 0x0180, &edited, session.cut())
        .unwrap();
    let mut read = [0; 2];
    session.peek(bus, 0x0180, &mut read).unwrap();
    assert_eq!(read, edited);
    assert_eq!(
        session.mutation_transcript().unwrap().entries[0].origin,
        top_host_api::MutationOrigin::GdbWrite
    );
    session.undo_mutation().unwrap();
    session.peek(bus, 0x0180, &mut read).unwrap();
    assert_eq!(read, original);
}

#[test]
fn disassembly_export_reads_retained_cdl_and_maria_records() {
    use top_host_api::{A7800Page, DebugError, Probe};

    let mut session = fixture(|_| {});
    assert_eq!(
        session.a7800_disassembly_export(),
        Err(DebugError::Unavailable)
    );
    session.set_a7800_capture(A7800Page::Memory, true).unwrap();
    run(&mut session);
    let hash = session.state_hash();
    let export = session.a7800_disassembly_export().unwrap();
    assert!(export.source.contains("MariaDll_01C000"));
    assert!(export.source.contains("MariaDl_01C100"));
    assert!(export.source.contains("DL $C100"));
    assert_eq!(session.a7800_disassembly_export().unwrap(), export);
    assert_eq!(session.state_hash(), hash);

    session.set_a7800_capture(A7800Page::Memory, false).unwrap();
    assert_eq!(
        session.a7800_disassembly_export(),
        Err(DebugError::Unavailable)
    );
}

#[test]
fn memory_page_hsc_edit_and_freeze_use_the_workspace_journal() {
    use top_host_api::{A7800MemoryRegion as Region, MutationOrigin, WorkspaceCommand};

    let mut plain = fixture(|_| {});
    let debug = plain.open_debugger().unwrap();
    assert_eq!(debug.a7800_memory_edit_space(Region::HscSram), None);
    assert_eq!(debug.a7800_memory_edit_space(Region::Bios), None);

    let mut session = fixture(|config| {
        config.cartridge.expansion = top_core::cartridge::a7800::Expansion::HighScore;
    });
    session.open_debugger().unwrap();
    let space = session.a7800_memory_edit_space(Region::HscSram).unwrap();
    WorkspaceCommand::Write(space, 1, vec![0x25, 0x10])
        .apply(&mut session)
        .unwrap();
    WorkspaceCommand::Freeze(space, 1, 2)
        .apply(&mut session)
        .unwrap();
    let id = session.freezes()[0].id;
    WorkspaceCommand::Write(space, 1, vec![0x99, 0x00])
        .apply(&mut session)
        .unwrap();

    run(&mut session);
    let probe = session.a7800().unwrap();
    assert_eq!(probe.region_byte(Region::HscSram, 1), Some(0x25));
    assert_eq!(probe.region_byte(Region::HscSram, 2), Some(0x10));
    assert_eq!(
        session
            .mutation_transcript()
            .unwrap()
            .entries
            .last()
            .unwrap()
            .origin,
        MutationOrigin::Freeze,
    );
    assert!(session.hsc_write().is_none());

    WorkspaceCommand::RemoveFreeze(id)
        .apply(&mut session)
        .unwrap();
    assert!(session.freezes().is_empty());
}

mod claims {
    use super::*;
    use crate::{IntegrityClaim, a7800::claims::HardcoreApproval};
    use top_host_api::{CoreSession, DebugError, EventError, HostEvent, HostEventKind, Probe};

    /// The DMA fixture standing in for catalogued content, which tests cannot
    /// ship.
    fn qualified() -> A7800Session {
        let mut session = fixture(|_| {});
        session.qualification.catalogued = true;
        session
    }

    fn pad(buttons: u16) -> HostEventKind {
        HostEventKind::Pad { port: 0, buttons }
    }

    fn event(kind: HostEventKind) -> HostEvent {
        HostEvent { at: None, kind }
    }

    fn option(key: &str, value: &str) -> HostEvent {
        event(HostEventKind::Option {
            key: key.into(),
            value: value.into(),
        })
    }

    fn ranked(session: &mut A7800Session) -> Result<(), DebugError> {
        let peer = session.claim_identity();
        session.enter_integrity_claim(IntegrityClaim::Ranked, Some(peer))
    }

    fn approval(session: &A7800Session) -> HardcoreApproval {
        HardcoreApproval {
            build: env!("CARGO_PKG_VERSION"),
            title: session.content_identity,
            configuration: session.system.a7800_fingerprint(),
        }
    }

    fn record() -> (A7800Movie, A7800Sealed) {
        let mut session = qualified();
        session.begin_movie().unwrap();
        session.submit_input(session.cut(), pad(1)).unwrap();
        for _ in 0..2 {
            run(&mut session);
        }
        session.submit_input(session.cut(), pad(0)).unwrap();
        run(&mut session);
        let end = A7800Sealed {
            cut: session.cut(),
            state: session.state_hash().unwrap(),
        };
        (session.finish_movie().unwrap(), end)
    }

    #[test]
    fn ranked_admits_a_matching_peer_and_only_its_input() {
        let mut session = qualified();
        let identity = session.claim_identity();
        let mut foreign = identity;
        foreign.saves[0] ^= 1;
        for peer in [None, Some(foreign)] {
            assert!(matches!(
                session.enter_integrity_claim(IntegrityClaim::Ranked, peer),
                Err(DebugError::IntegrityOption(_))
            ));
        }
        ranked(&mut session).unwrap();
        assert_eq!(
            session.push_confirmed_peer_event(foreign, event(pad(1))),
            Err(EventError::Refused)
        );
        session
            .push_confirmed_peer_event(identity, event(pad(1)))
            .unwrap();
        run(&mut session);
        assert_eq!(
            session.active_integrity_claim(),
            Some(IntegrityClaim::Ranked)
        );
    }

    #[test]
    fn hardcore_needs_an_approval_of_build_title_and_configuration() {
        let mut session = qualified();
        assert!(matches!(
            session.enter_integrity_claim(IntegrityClaim::Hardcore, None),
            Err(DebugError::IntegrityOption(_))
        ));
        let good = approval(&session);
        for wrong in [
            HardcoreApproval { build: "0", ..good },
            HardcoreApproval {
                title: [0; 32],
                ..good
            },
            HardcoreApproval {
                configuration: [0; 16],
                ..good
            },
        ] {
            assert!(
                session
                    .enter_claim_approved_by(IntegrityClaim::Hardcore, None, &[wrong])
                    .is_err()
            );
        }
        session
            .enter_claim_approved_by(IntegrityClaim::Hardcore, None, &[good])
            .unwrap();
        assert_eq!(
            session.active_integrity_claim(),
            Some(IntegrityClaim::Hardcore)
        );
    }

    #[test]
    fn verify_reproduces_a_sealed_movie() {
        let (movie, end) = record();
        let mut session = qualified();
        assert!(
            session
                .enter_integrity_claim(IntegrityClaim::Verify, None)
                .is_err()
        );
        session.start_verification(movie, end).unwrap();
        assert_eq!(session.push_event(event(pad(1))), Err(EventError::Refused));
        assert_eq!(
            session.submit_input(session.cut(), pad(1)),
            Err(SubmitError::Invalid)
        );
        assert_eq!(session.begin_movie(), Err(StateError::Refused));
        for _ in 0..3 {
            assert_eq!(session.verification_result(), Ok(false));
            run(&mut session);
        }
        assert_eq!(session.verification_result(), Ok(true));
    }

    #[test]
    fn verify_rejects_a_foreign_end_and_a_foreign_start() {
        let (movie, end) = record();
        let mut session = qualified();
        let wrong = A7800Sealed {
            state: session.state_hash().unwrap(),
            ..end
        };
        session.start_verification(movie, wrong).unwrap();
        for _ in 0..3 {
            run(&mut session);
        }
        assert!(session.verification_result().is_err());
        assert_eq!(session.active_integrity_claim(), None);

        let mut late = qualified();
        run(&mut late);
        late.begin_movie().unwrap();
        let movie = late.finish_movie().unwrap();
        assert!(matches!(
            qualified().start_verification(movie, end),
            Err(DebugError::IntegrityOption(_))
        ));
    }

    #[test]
    fn each_machine_altering_option_refuses_entry() {
        let changes: [fn(&mut A7800Session); 5] = [
            |s| s.qualification.catalogued = false,
            |s| s.qualification.forced_standard = true,
            |s| s.qualification.stock_seed = false,
            |s| {
                s.patches = top_cheats::Patches::from_patches([top_cheats::Patch::RamByte {
                    address: 0x1800,
                    value: 1,
                }]);
            },
            |s| s.begin_movie().unwrap(),
        ];
        for change in changes {
            let mut session = qualified();
            change(&mut session);
            assert!(matches!(
                ranked(&mut session),
                Err(DebugError::IntegrityOption(_))
            ));
            assert_eq!(session.active_integrity_claim(), None);
        }
    }

    #[test]
    fn a_touched_timeline_refuses_entry() {
        let changes: [fn(&mut A7800Session); 4] = [
            |s| {
                run(s);
            },
            |s| s.submit_input(s.cut(), pad(1)).unwrap(),
            |s| {
                let bytes = s.save_bytes(StateContext::File).unwrap();
                s.load_bytes(StateContext::File, &bytes).unwrap();
            },
            |s| {
                let mut byte = [0];
                s.peek(crate::a7800::debug::mutation::BASE_RAM, 0, &mut byte)
                    .unwrap();
                s.edit_memory(crate::a7800::debug::mutation::BASE_RAM, 0, &[!byte[0]])
                    .unwrap();
            },
        ];
        for change in changes {
            let mut session = qualified();
            change(&mut session);
            assert_eq!(
                ranked(&mut session),
                Err(DebugError::IntegrityRequiresColdBoot)
            );
        }
    }

    #[test]
    fn a_claim_refuses_cheats() {
        let mut session = qualified();
        ranked(&mut session).unwrap();
        assert_eq!(
            session.set_cheats(&super::ram_cheat(0x1800, 1)),
            top_cheats::Support::NONE
        );
        assert!(session.cheats().is_empty());
        assert_eq!(
            session.active_integrity_claim(),
            Some(IntegrityClaim::Ranked)
        );
    }

    #[test]
    fn a_claim_refuses_mutation_and_keeps_presentation() {
        let mut session = qualified();
        session.set_run_ahead(NonZeroU8::new(2));
        ranked(&mut session).unwrap();
        session.set_run_ahead(NonZeroU8::new(1));
        assert!(session.run_ahead.is_none());
        assert_eq!(
            session.push_event(option(RUN_AHEAD_KEY, "1")),
            Err(EventError::Refused)
        );
        let bytes = session.save_bytes(StateContext::File).unwrap();
        assert_eq!(
            session.load_bytes(StateContext::File, &bytes),
            Err(StateError::Refused)
        );
        assert_eq!(session.rewind(1), Err(StateError::Refused));
        assert_eq!(
            session.reset(top_host_api::ResetKind::PowerOn),
            Err(EventError::Refused)
        );
        session.push_event(option(CROP_KEY, "full")).unwrap();
        assert_eq!(
            session.active_integrity_claim(),
            Some(IntegrityClaim::Ranked)
        );
        // Probe writes are refused and the claim stands.
        assert_eq!(
            session.edit_memory(crate::a7800::debug::mutation::BASE_RAM, 0, &[0x5a]),
            Err(DebugError::Refused)
        );
        assert_eq!(
            session.poke_registers(&[top_host_api::RegisterPoke {
                master: top_host_api::SourceId(0),
                name: "A",
                value: 1,
            }]),
            Err(DebugError::Refused)
        );
        assert_eq!(session.outside_writes(), 0);
        assert_eq!(
            session.active_integrity_claim(),
            Some(IntegrityClaim::Ranked)
        );
        // Entering the debugger is what ends it.
        session.open_debugger().unwrap();
        assert_eq!(session.active_integrity_claim(), None);
    }

    #[test]
    fn debug_freezes_refuse_entry() {
        let mut session = qualified();
        session
            .add_freeze(crate::a7800::debug::mutation::BASE_RAM, 0, 1)
            .unwrap();
        assert!(matches!(
            ranked(&mut session),
            Err(DebugError::IntegrityOption(_))
        ));
    }
}

#[test]
fn atari7800_audio_inspector_shows_only_fitted_xm_chips() {
    use top_core::cartridge::a7800::Expansion;

    let plain = fixture(|_| {});
    let view = plain.a7800_audio().unwrap();
    assert!(view.xm_pokey.is_none());
    assert!(view.ym2151.is_none());
    assert!(view.bupchip.is_none());

    let xm = fixture(|config| config.cartridge.expansion = Expansion::Xm);
    let view = xm.a7800_audio().unwrap();
    assert!(view.xm_pokey.is_some());
    let ym = view.ym2151.unwrap();
    assert_eq!(ym.stereo, [0; 2]);
    assert!(
        ym.channels
            .iter()
            .all(|channel| channel.key_on == [false; 4])
    );
}

fn ram_cheat(address: u32, value: u8) -> top_cheats::Patches {
    top_cheats::Patches::from_patches([top_cheats::Patch::RamByte { address, value }])
}

#[test]
fn ram_cheats_switch_on_and_off_during_play() {
    let mut session = fixture(|_| {});
    run(&mut session);
    // The last byte of the SRAM, which the fixture's program leaves alone.
    let before = session.system.a7800_sram()[0xfff];
    let support = session.set_cheats(&ram_cheat(0x27ff, !before));
    assert!(support.ram && !support.rom);
    run(&mut session);
    assert_eq!(session.system.a7800_sram()[0xfff], !before);
    assert!(
        session
            .integrity()
            .enhancements
            .contains(&top_host_api::EnhancementClass::MachineAltering)
    );

    assert!(session.set_cheats(&top_cheats::Patches::new()).ram);
    assert!(session.cheats().is_empty());
    session.system.a7800_edit_sram(0xfff, before);
    run(&mut session);
    assert_eq!(session.system.a7800_sram()[0xfff], before);
}

#[test]
fn a_cheat_outside_the_sram_is_dropped() {
    let mut session = fixture(|_| {});
    session.set_cheats(&ram_cheat(0x80, 1));
    assert!(session.cheats().is_empty());
    let word = top_cheats::Patch::RamWord {
        address: 0x1800,
        value: 1,
    };
    session.set_cheats(&top_cheats::Patches::from_patches([word]));
    assert!(session.cheats().is_empty());
    assert_eq!(session.outside_writes(), 0);
    run(&mut session);
}

#[test]
fn a_saved_state_loads_under_another_set_of_cheats() {
    for context in [StateContext::File, StateContext::SameBinary] {
        let mut session = fixture(|_| {});
        let plain = session.save_bytes(context).unwrap();
        session.set_cheats(&ram_cheat(0x27ff, 7));
        session.load_bytes(context, &plain).unwrap();
        run(&mut session);
        let cheated = session.save_bytes(context).unwrap();
        let hash = session.state_hash();
        session.set_cheats(&top_cheats::Patches::new());
        run(&mut session);
        session.load_bytes(context, &cheated).unwrap();
        assert_eq!(session.state_hash(), hash);
    }
}

#[test]
fn a_changed_cheat_set_ends_the_recording() {
    let mut session = fixture(|_| {});
    session.begin_movie().unwrap();
    session.set_cheats(&top_cheats::Patches::new());
    assert!(session.movie.is_some());
    session.set_cheats(&ram_cheat(0x27ff, 7));
    assert!(session.finish_movie().is_none());

    session.begin_movie().unwrap();
    let movie = session.finish_movie().unwrap();
    session.set_cheats(&top_cheats::Patches::new());
    assert_eq!(
        movie.restore_start(&mut session),
        Err(StateError::Incompatible)
    );
}

/// Builds before live cheats hashed the RAM codes into the prefix.
#[test]
fn a_state_with_ram_codes_in_its_prefix_is_refused() {
    for context in [StateContext::File, StateContext::SameBinary] {
        let mut session = fixture(|_| {});
        session.set_cheats(&ram_cheat(0x27ff, 7));
        run(&mut session);
        let mut old = session.save_bytes(context).unwrap();
        old[8..40].copy_from_slice(&session.replay_identity());
        run(&mut session);
        let before = session.state_hash();
        assert_eq!(
            session.load_bytes(context, &old),
            Err(StateError::Incompatible)
        );
        assert_eq!(session.state_hash(), before);
    }
}

/// The schema the running session publishes, which the active-entry list
/// reads, not the one of the settings page.
#[test]
fn every_session_option_has_a_class() {
    for def in super::options::schema() {
        assert!(def.enhancement.is_some(), "{} has no class", def.key);
        if def.key.ends_with("run_ahead") {
            assert_eq!(
                def.enhancement,
                Some(top_host_api::EnhancementClass::InformedPresentation)
            );
        }
    }
}

/// A movie recorded with run-ahead on stays standard.
#[test]
fn run_ahead_does_not_alter_the_machine() {
    let mut session = fixture(|_| {});
    session.set_run_ahead(NonZeroU8::new(2));
    let entries = top_host_api::entry_list(&[], &session.integrity());
    assert!(
        entries
            .iter()
            .all(|entry| entry.class != top_host_api::EnhancementClass::MachineAltering)
    );
    assert!(
        entries
            .iter()
            .any(|entry| entry.class == top_host_api::EnhancementClass::InformedPresentation)
    );
}
