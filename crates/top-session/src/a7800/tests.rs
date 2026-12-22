// SPDX-License-Identifier: MPL-2.0
use super::*;
use top_core::{
    SubmitError,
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
    session.digests().unwrap()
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
    let mut session = fixture(|config| {
        config.cartridge.expansion = top_core::cartridge::a7800::Expansion::HighScore;
    });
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

mod claims {
    use super::*;
    use crate::{IntegrityClaim, a7800::claims::HardcoreApproval};
    use top_host_api::{CoreSession, DebugError, EventError, HostEvent, HostEventKind};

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
            A7800Session::record_debug_mutation,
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
        session.record_debug_mutation();
        assert_eq!(session.active_integrity_claim(), None);
    }
}
