// SPDX-License-Identifier: MPL-2.0
use top_core::jag::CdSpeed;

use super::*;
use crate::{IntegrityClaim, state::Buffer};

fn boot(options: JagOptions) -> JagSession {
    let console = &[0, 0x20, 0, 0, 0, 0xe0, 0, 8, 0x60, 0xfe, 0x4e, 0x71];
    JagSession::boot_with_options(
        Firmware::synthetic(console),
        None,
        Arc::from([]),
        0,
        NonZeroU64::MIN,
        ("Jaguar", &Default::default()),
        options,
    )
    .unwrap()
}

#[test]
fn state_movie_and_peer_identity_refuse_different_launch_options() {
    let stock = JagOptions::default();
    for enhanced in [
        JagOptions {
            clock_scale: ClockScale::FiveFour,
            ..stock
        },
        JagOptions {
            idle_loop_skip: true,
            ..stock
        },
    ] {
        let mut source = boot(stock);
        let mut target = boot(enhanced);
        assert!(
            target
                .integrity()
                .enhancements
                .contains(&EnhancementClass::MachineAltering)
        );
        assert_eq!(
            target.check_peer(&source.netplay_identity().unwrap()),
            Err(StateError::IncompatibleOption(STATE_SETTINGS))
        );
        let mut peer = boot(enhanced).netplay_identity().unwrap();
        assert_eq!(target.check_peer(&peer), Ok(()));
        peer.initial_state ^= 1;
        assert_eq!(target.check_peer(&peer), Err(StateError::Incompatible));

        for context in [
            StateContext::SameBinary,
            StateContext::File,
            StateContext::Netplay,
        ] {
            let mut image = Buffer(Vec::new());
            source.save_state(context, &mut image).unwrap();
            let identity = target.replay_identity();
            assert_eq!(
                target.load_state(context, StateSource::Bytes(&image.0)),
                Err(StateError::IncompatibleOption(STATE_SETTINGS)),
            );
            assert_eq!(target.replay_identity(), identity);
            assert_eq!(target.cut(), Time::jag(0));
            assert!(
                boot(stock)
                    .load_state(context, StateSource::Bytes(&image.0))
                    .is_ok()
            );
        }
        source.begin_movie().unwrap();
        let movie = Arc::new(source.finish_movie().unwrap());
        assert_eq!(
            target.play_movie(movie.clone()),
            Err(StateError::IncompatibleOption(STATE_SETTINGS)),
        );
        assert!(source.play_movie(movie).is_ok());
    }
}

#[test]
fn file_load_names_the_required_jaguar_profile() {
    let mut exact = boot(JagOptions::default());
    let mut play = boot(JagOptions {
        execution: top_core::jag::ExecutionProfile::Play,
        ..Default::default()
    });
    let exact_file = image(&mut exact, StateContext::File);
    let play_file = image(&mut play, StateContext::File);
    for (target, bytes, required) in [
        (&mut exact, play_file, STATE_REQUIRES_PLAY),
        (&mut play, exact_file, STATE_REQUIRES_EXACT),
    ] {
        let before = native(target);
        assert_eq!(
            target.load_state(StateContext::File, StateSource::Bytes(&bytes)),
            Err(StateError::IncompatibleOption(required))
        );
        assert_eq!(native(target), before);
    }
}

#[test]
fn play_refuses_breakpoints_without_changing_pc_or_state() {
    use top_host_api::{DebugError, Probe, Rule, RuleSelector, StepUnit};

    let mut session = boot(JagOptions {
        execution: top_core::jag::ExecutionProfile::Play,
        ..Default::default()
    });
    let initial = native(&session);
    let pc = session.system.jag_debug_gpu().pc();
    let refusal = DebugError::RefusedBecause(TIMING_DEBUGGER_REQUIRES_EXACT);
    assert_eq!(
        session.set_rule(Rule {
            source: GPU,
            selector: RuleSelector::Instruction { pc }
        }),
        Err(refusal)
    );
    assert_eq!(
        session.step(StepUnit::Instruction { master: GPU }),
        Err(refusal)
    );
    assert_eq!(session.set_profiler(true), Err(refusal));
    assert!(!session.armed());
    assert!(session.rules().is_empty());
    assert_eq!(session.system.jag_debug_gpu().pc(), pc);
    assert_eq!(session.location(GPU), Err(refusal));
    assert_eq!(session.listing(GPU, pc, 1), Err(refusal));
    assert_eq!(session.registers(GPU), Err(refusal));
    assert_eq!(session.peek(GPU_SPACE, 0, &mut [0]), Err(refusal));
    assert_eq!(session.memory_search_clear(), Err(refusal));
    assert_eq!(session.set_kdebug_console(true), Err(refusal));
    assert!(session.jag_ext().is_none());
    assert!(session.jag_audio_view().is_none());
    assert_eq!(native(&session), initial);
}

#[test]
fn claims_refuse_each_machine_option_and_unqualified_stock() {
    let stock = JagOptions::default();
    assert_eq!(options::option_claim_refusal(stock), None);
    for speed in [CdSpeed::X1, CdSpeed::X2] {
        assert_eq!(
            options::option_claim_refusal(JagOptions {
                cd_speed: speed,
                ..stock
            }),
            Some(CD_SPEED_CLAIM_REFUSAL)
        );
    }
    for (settings, reason) in [
        (stock, UNQUALIFIED_CLAIM_REFUSAL),
        (
            JagOptions {
                clock_scale: ClockScale::FiveFour,
                ..stock
            },
            CLOCK_SCALE_CLAIM_REFUSAL,
        ),
        (
            JagOptions {
                idle_loop_skip: true,
                ..stock
            },
            IDLE_LOOP_CLAIM_REFUSAL,
        ),
        (
            JagOptions {
                execution: top_core::jag::ExecutionProfile::Play,
                ..stock
            },
            PLAY_CLAIM_REFUSAL,
        ),
    ] {
        let session = boot(settings);
        for claim in [
            IntegrityClaim::Hardcore,
            IntegrityClaim::Ranked,
            IntegrityClaim::Verify,
        ] {
            assert_eq!(
                session.enter_integrity_claim(claim),
                Err(top_host_api::DebugError::IntegrityOption(reason))
            );
        }
    }
}

#[test]
fn a_development_cartridge_is_reported_and_refused_for_claims() {
    for (cartridge, name, sends_text) in [
        (Cartridge::skunkboard(&[0; 0x2000]), "skunkboard", false),
        (Cartridge::gamedrive(&[0; 0x2000]), "gamedrive", true),
        (
            Cartridge::skunkboard(&[0; 0x2000]).map(Cartridge::with_host_console),
            "skunkboard",
            true,
        ),
    ] {
        let mut session = JagSession::boot_cartridge(
            Firmware::synthetic(&[0, 0x20, 0, 0, 0, 0xe0, 0, 8, 0x60, 0xfe, 0x4e, 0x71]),
            Some(cartridge.unwrap()),
            0,
            NonZeroU64::MIN,
            "Jaguar",
            &Default::default(),
        )
        .unwrap();
        // Predicted text is dropped, and retained text is shown once.
        session.video.text.push((5, b'x'));
        session.collect_text(ExecutionPhase::Speculative);
        session.video.text.extend([(6, b'o'), (7, b'k'), (8, 0x0c)]);
        session.collect_text(ExecutionPhase::Retained);
        let view = session.kdebug_console();
        assert_eq!(view.is_some(), sends_text);
        if let Some(view) = view {
            assert_eq!(view.lines.len(), 1);
            assert_eq!(view.lines[0].text.as_ref(), "ok");
            session.clear_kdebug_console().unwrap();
            assert!(session.kdebug_console().unwrap().lines.is_empty());
        }

        let report = session.integrity();
        assert!(
            report
                .options
                .contains(&(CARTRIDGE_BOARD_KEY.into(), name.into()))
        );
        assert!(
            report
                .enhancements
                .contains(&EnhancementClass::MachineAltering)
        );
        assert_eq!(
            session.enter_integrity_claim(IntegrityClaim::Hardcore),
            Err(top_host_api::DebugError::IntegrityOption(
                DEVELOPMENT_BOARD_CLAIM_REFUSAL
            ))
        );
    }
}

struct Discard;
impl top_host_api::AudioSink for Discard {
    fn push(&mut self, _: top_host_api::PcmBatch<'_>) {}
}

const CONTROL: RunControl = RunControl {
    video: false,
    audio: false,
    audio_never_needed: true,
    phase: ExecutionPhase::Retained,
};

fn frame(session: &mut JagSession) {
    assert_eq!(
        session.advance(CONTROL, &mut Discard),
        RunOutcome::FrameDone
    );
}

fn image(session: &mut JagSession, context: StateContext) -> Vec<u8> {
    let mut out = Buffer(Vec::new());
    session.save_state(context, &mut out).unwrap();
    out.0
}

fn native(session: &JagSession) -> Vec<u8> {
    let mut bytes = alloc::vec![0; session.system.jag_positional_len()];
    session
        .system
        .jag_encode(&mut bytes, &mut session.system.state_scratch())
        .unwrap();
    bytes
}

fn push(session: &mut JagSession, kind: HostEventKind) {
    session.push_event(HostEvent { at: None, kind }).unwrap();
}

#[test]
fn a_movie_with_live_device_changes_replays_identically() {
    let mut live = boot(JagOptions::default());
    frame(&mut live);
    live.begin_movie().unwrap();
    live.set_device(0, u32::from(Controller::TeamTap as u8))
        .unwrap();
    push(
        &mut live,
        HostEventKind::TapPad {
            ea: false,
            port: 0,
            socket: 2,
            buttons: 0x200,
        },
    );
    push(
        &mut live,
        HostEventKind::JagTapSocket {
            port: 0,
            socket: 3,
            connected: false,
        },
    );
    frame(&mut live);
    push(
        &mut live,
        HostEventKind::JagAttach {
            port: 1,
            device: Controller::MouseSt as u8,
        },
    );
    push(
        &mut live,
        HostEventKind::Mouse {
            port: 1,
            dx: 500,
            dy: -3,
            buttons: 1,
        },
    );
    frame(&mut live);
    let movie = live.finish_movie().unwrap();

    let mut replay = boot(JagOptions::default());
    replay.play_movie(Arc::new(movie)).unwrap();
    frame(&mut replay);
    let mut checkpoint = replay.checkpoint().unwrap();
    frame(&mut replay);
    assert!(replay.movie_finished());
    assert_eq!(replay.device(1), live.device(1));
    assert_eq!(native(&replay), native(&live));
    replay.restore_checkpoint(&mut checkpoint).unwrap();
    assert!(!replay.movie_finished());
    frame(&mut replay);
    assert!(replay.movie_finished());
    assert_eq!(native(&replay), native(&live));
}

fn cd(order: [u32; 2]) -> JagSession {
    cd_with_options(order, JagOptions::default())
}

fn cd_with_options(order: [u32; 2], options: JagOptions) -> JagSession {
    let discs = order.map(|lead_out| {
        top_core::CdMedia::new(
            alloc::vec![top_core::CdTrack {
                start: 0,
                index_one: 150,
                data: false
            }]
            .into_boxed_slice(),
            lead_out,
        )
        .unwrap()
    });
    let console = &[0, 0x20, 0, 0, 0, 0xe0, 0, 8, 0x60, 0xfe, 0x4e, 0x71];
    JagSession::boot_with_options(
        Firmware::synthetic_cd(console, &[]),
        None,
        Arc::from(discs),
        0,
        NonZeroU64::MIN,
        ("Jaguar CD", &Default::default()),
        options,
    )
    .unwrap()
}

#[test]
fn cartridge_and_cd_bind_the_schedule_before_movie_peer_and_claim_admission() {
    use top_host_api::ExecutionReport;

    for with_cd in [false, true] {
        let start = |options| {
            if with_cd {
                cd_with_options([152, 153], options)
            } else {
                boot(options)
            }
        };
        let mut exact = start(JagOptions::default());
        let mut play = start(JagOptions {
            execution: top_core::jag::ExecutionProfile::Play,
            ..Default::default()
        });
        assert_eq!(exact.execution(), Some(ExecutionReport::EXACT));
        let report = play.execution().unwrap();
        assert_eq!(report.identity.tag(), "jag-play");
        assert_eq!(report.selected, top_host_api::ExecutionProfile::Fast);
        let offer = exact.lighter_execution().unwrap();
        assert_eq!(offer.report, report);
        assert_eq!(offer.differences, ["execution-fast-note-jag"]);
        assert!(play.lighter_execution().is_none());
        let before = native(&play);
        assert!(play.probe().is_none());
        assert!(!play.caps().probe);
        for master in [GPU, DSP] {
            assert!(exact.steps_branch_delay_slot(master));
            assert!(!play.steps_branch_delay_slot(master));
        }
        assert_eq!(play.netplay_identity(), Err(StateError::Refused));
        let mut peer = exact.netplay_identity().unwrap();
        peer.execution = report;
        assert_eq!(exact.check_peer(&peer), Err(StateError::Refused));
        peer.machine = play.replay_identity();
        assert_eq!(play.check_peer(&peer), Err(StateError::Refused));
        assert_eq!(
            play.save_state(StateContext::Netplay, &mut Buffer(Vec::new())),
            Err(StateError::Refused)
        );
        assert_eq!(
            play.load_state(StateContext::Netplay, StateSource::Bytes(&[])),
            Err(StateError::Refused)
        );
        assert_eq!(play.begin_movie(), Err(StateError::Refused));
        let matched = Arc::new(play.movie_checkpoint().unwrap());
        assert_eq!(play.play_movie(matched), Err(StateError::Refused));
        exact.begin_movie().unwrap();
        let movie = Arc::new(exact.finish_movie().unwrap());
        assert_eq!(play.play_movie(movie), Err(StateError::Refused));
        for claim in [
            IntegrityClaim::Hardcore,
            IntegrityClaim::Ranked,
            IntegrityClaim::Verify,
        ] {
            assert!(play.enter_integrity_claim(claim).is_err());
        }
        assert_eq!(native(&play), before);
    }
}

#[test]
fn movie_replays_equal_cut_tray_and_disc_changes_with_private_saves() {
    let mut live = cd([152, 153]);
    live.begin_movie().unwrap();
    live.set_ejected(true).unwrap();
    live.set_image_index(1).unwrap();
    frame(&mut live);
    live.set_ejected(false).unwrap();
    frame(&mut live);
    let movie = Arc::new(live.finish_movie().unwrap());

    let mut wrong_order = cd([153, 152]);
    assert_eq!(
        wrong_order.play_movie(Arc::clone(&movie)),
        Err(StateError::Incompatible)
    );
    let mut replay = cd([152, 153]);
    let bytes = movie.encode().unwrap();
    assert!(matches!(
        wrong_order.decode_movie(&bytes),
        Err(StateError::Incompatible)
    ));
    assert!(matches!(
        replay.decode_movie(&bytes[..bytes.len() - 1]),
        Err(StateError::Invalid)
    ));
    let movie = replay.decode_movie(&bytes).unwrap();
    replay.play_movie(Arc::new(movie)).unwrap();
    frame(&mut replay);
    assert_eq!(replay.system.jag_cd_tray(), Some((true, Some(1))));
    frame(&mut replay);
    assert!(replay.movie_finished());
    assert_eq!(replay.system.jag_cd_tray(), Some((false, Some(1))));
    assert_eq!(native(&replay), native(&live));
    replay.stop_movie();
    let file = image(&mut replay, StateContext::File);
    let mut reopened = cd([152, 153]);
    reopened
        .load_state(StateContext::File, StateSource::Bytes(&file))
        .unwrap();
    assert!(reopened.private);
    assert!(reopened.save_offer(SaveKind::CdUnit).is_none());
}

#[test]
fn partial_field_and_pending_inputs_survive_all_three_state_forms() {
    let mut session = boot(JagOptions::default());
    let at = Time::jag(session.system.jag_nominal_field_ticks() / 4);
    session
        .push_event(HostEvent {
            at: Some(at),
            kind: HostEventKind::JagAttach {
                port: 0,
                device: Controller::TeamTap as u8,
            },
        })
        .unwrap();
    session
        .step(top_host_api::StepUnit::Instruction {
            master: crate::M68K,
        })
        .unwrap();
    assert!(matches!(
        session.advance(CONTROL, &mut Discard),
        RunOutcome::Stopped(_)
    ));
    assert!(session.cut().edge > 0 && session.cut().edge < at.edge);
    assert!(session.field.is_some());
    let positional = image(&mut session, StateContext::SameBinary);
    let file = image(&mut session, StateContext::File);
    let token = session
        .save_state(StateContext::SameInstanceManaged, &mut Buffer(Vec::new()))
        .unwrap();
    let StateToken::Managed(token) = token else {
        panic!("managed Slot required")
    };
    frame(&mut session);
    let expected = native(&session);
    for (context, state) in [
        (
            StateContext::SameInstanceManaged,
            StateSource::Managed(token),
        ),
        (StateContext::SameBinary, StateSource::Bytes(&positional)),
        (StateContext::File, StateSource::Bytes(&file)),
    ] {
        session.load_state(context, state).unwrap();
        assert_eq!(session.events.front().map(|(at, _)| *at), Some(at));
        assert!(session.field.is_some());
        frame(&mut session);
        assert_eq!(native(&session), expected);
    }
    session.release_state(StateToken::Managed(token));
    assert_eq!(
        session.load_state(
            StateContext::SameInstanceManaged,
            StateSource::Managed(token)
        ),
        Err(StateError::Invalid)
    );
}

#[test]
fn rejection_preserves_the_live_machine_and_host_prefix() {
    let mut session = cd([152, 153]);
    frame(&mut session);
    push(&mut session, HostEventKind::DiscEjected(true));
    let before = image(&mut session, StateContext::SameBinary);
    let file = image(&mut session, StateContext::File);
    let mut corrupt = before.clone();
    let middle = corrupt.len() / 2;
    corrupt[middle] ^= 1;
    let mut stale = before.clone();
    // At a field boundary JHS2 encodes the first event after the identity,
    // policy byte, field-presence byte and u16 event count.
    let event = 4 + 3 * 32 + 2 + 2;
    stale[event..event + 8].fill(0);
    let body = stale.len() - 8;
    let checksum = top_state::xxh64(0, &stale[..body]);
    stale[body..].copy_from_slice(&checksum.to_le_bytes());
    let foreign_file = image(&mut cd([153, 152]), StateContext::File);

    let mut different_save = cd([152, 153]);
    different_save
        .initialize_save(SaveKind::CdUnit, &[0x42; 128])
        .unwrap();
    let different_file = image(&mut different_save, StateContext::File);
    let mut foreign_slot = cd([152, 153]).checkpoint().unwrap();
    assert_eq!(
        session.restore_checkpoint(&mut foreign_slot),
        Err(StateError::Incompatible)
    );
    for (context, bytes, error) in [
        (
            StateContext::File,
            &file[..file.len() - 1],
            StateError::Invalid,
        ),
        (
            StateContext::File,
            foreign_file.as_slice(),
            StateError::Incompatible,
        ),
        (
            StateContext::File,
            different_file.as_slice(),
            StateError::IncompatibleOption(STATE_SAVES),
        ),
        (
            StateContext::SameBinary,
            corrupt.as_slice(),
            StateError::Invalid,
        ),
        (
            StateContext::SameBinary,
            stale.as_slice(),
            StateError::Invalid,
        ),
    ] {
        assert_eq!(
            session.load_state(context, StateSource::Bytes(bytes)),
            Err(error)
        );
        assert_eq!(image(&mut session, StateContext::SameBinary), before);
    }
    assert!(session.ejected());
}

#[test]
fn prediction_rolls_back_queued_cd_changes_and_rewind_branches_privately() {
    let mut session = cd([152, 153]);
    assert!(session.configure_rewind(12 * 1024 * 1024, 4));
    assert_eq!(session.rewind_available(), 0);
    frame(&mut session);
    assert!(session.capture_rewind().unwrap().is_some());
    let cut = session.cut();
    let at = Time::jag(cut.edge + session.system.jag_nominal_field_ticks() / 2);
    session
        .push_event(HostEvent {
            at: Some(at),
            kind: HostEventKind::DiscEjected(true),
        })
        .unwrap();
    let before = image(&mut session, StateContext::SameBinary);
    let _ = session.predict(NonZeroU8::MIN);
    assert_eq!(image(&mut session, StateContext::SameBinary), before);
    frame(&mut session);
    assert_eq!(session.system.jag_cd_tray(), Some((true, Some(0))));
    assert!(session.capture_rewind().unwrap().is_some());
    session.rewind(1).unwrap();
    assert_eq!(session.cut(), cut);
    assert!(session.private);
    assert_eq!(session.system.jag_cd_tray(), Some((false, Some(0))));
    frame(&mut session);
    assert!(session.save_offer(SaveKind::CdUnit).is_none());
}

#[test]
fn bus_timeline_subscription_shares_writers_without_leaving_capture_armed() {
    let mut session = boot(JagOptions::default());
    let identity = session.replay_identity();
    assert!(session.jag_bus_timeline_supported());
    assert!(!session.debug.active());

    session.set_jag_bus_timeline(true).unwrap();
    assert!(session.debug.active());
    assert!(session.jag_bus_timeline(Some(0)).unwrap().writer.is_some());
    assert_eq!(session.last_writer_tracking(), Some(false));
    session.set_jag_bus_timeline(false).unwrap();
    assert!(!session.debug.active());

    session.set_last_writer_tracking(true).unwrap();
    session.set_jag_bus_timeline(true).unwrap();
    session.set_jag_bus_timeline(false).unwrap();
    assert_eq!(session.last_writer_tracking(), Some(true));
    assert!(session.debug.active());
    session.set_last_writer_tracking(false).unwrap();
    assert!(!session.debug.active());
    assert_eq!(session.replay_identity(), identity);
}

/// Boot a CD board that copies stubs over the CD BIOS jump table and then runs
/// `title` from `TITLE`. A stub is placed by its DRAM address, below `$3200`.
fn cd_bios(stubs: &[(usize, &[u16])], title: &[u16]) -> JagSession {
    cd_bios_with_discs(stubs, title, Arc::from([]))
}

fn cd_bios_with_discs(
    stubs: &[(usize, &[u16])],
    title: &[u16],
    discs: Arc<[CdMedia]>,
) -> JagSession {
    const IMAGE: usize = 0x200;
    let mut rom = alloc::vec![0x4e71_u16; IMAGE];
    let setup = [
        0x0020, 0x0000, 0x00e0, 0x0008, // SSP, PC
        0x33fc, 0x0019, 0x00f0, 0x0000, // MOVE.W #$19,MEMCON1
        0x33fc, 0x100c, 0x00f0, 0x0002, // MOVE.W #$100C,MEMCON2
        0x41f9, 0x00e0, 0x0200, // LEA $E00200,A0
        0x43f9, 0x0000, 0x3000, // LEA $3000,A1
        0x303c, 0x00ff, // MOVE.W #$FF,D0
        0x32d8, // MOVE.W (A0)+,(A1)+
        0x51c8, 0xfffc, // DBRA D0,*-2
    ];
    rom[..setup.len()].copy_from_slice(&setup);
    assert_eq!(0xe0_0000 + 2 * setup.len(), TITLE as usize);
    rom[setup.len()..][..title.len()].copy_from_slice(title);
    let image = &mut rom[IMAGE / 2..];
    for slot in 0..19 {
        image[3 * slot] = 0x4e75; // RTS
    }
    image[2] = 0x0405; // The version word in slot 0.
    for &(address, words) in stubs {
        image[(address - 0x3000) / 2..][..words.len()].copy_from_slice(words);
    }
    let console: Vec<u8> = rom.iter().flat_map(|word| word.to_be_bytes()).collect();
    JagSession::boot_with_discs(
        Firmware::synthetic_cd(&console, &[]),
        None,
        discs,
        0,
        NonZeroU64::MIN,
        "Jaguar CD",
        &Default::default(),
    )
    .unwrap()
}

const TITLE: u32 = 0xe0_002e;

fn cd_bios_calls(session: &JagSession) -> Vec<top_host_api::JagCdBiosRow> {
    let view = Probe::jag_ext(session).unwrap().jag_cd_bios_view().unwrap();
    assert_eq!(view.calls.omitted, 0);
    view.calls.entries
}

/// One call of every entry, in table order, then a stop in place.
fn every_cd_bios_call() -> JagSession {
    let mut title = alloc::vec![
        0x203c, 0x0001, 0x0203, // MOVE.L #$10203,D0
        0x7205, 0x7400, // MOVEQ #5,D1; MOVEQ #0,D2
        0x23fc, 0x1234, 0x5678, 0x0000, 0x3e00, // MOVE.L #$12345678,$3E00
    ];
    for slot in 0..19 {
        title.extend([0x4eb9, 0, 0x3000 + 6 * slot]); // JSR
    }
    title.push(0x60fe);
    // CD_jeri changes the stack pointer in its first instruction:
    // MOVE.L D0,-(SP); ADDQ.L #4,SP; RTS.
    cd_bios(&[(0x3012, &[0x2f00, 0x588f, 0x4e75])], &title)
}

#[test]
fn cd_bios_trace_names_every_call_and_leaves_the_machine_alone() {
    use top_host_api::{JagCdBiosCall, JagCdBiosEnd, JagCdBiosResult, JagDeviceCapture};

    let mut traced = every_cd_bios_call();
    let mut reference = every_cd_bios_call();
    traced
        .set_jag_device_capture(Some(JagDeviceCapture::CdBios))
        .unwrap();
    frame(&mut traced);
    frame(&mut reference);
    assert_eq!(native(&traced), native(&reference));

    let calls = cd_bios_calls(&traced);
    let names: Vec<_> = calls.iter().map(|row| row.call).collect();
    assert_eq!(names, JagCdBiosCall::ALL);
    // Independent of the enum and ALL, in ascending address order.
    assert_eq!(
        calls.iter().map(|row| row.call.name()).collect::<Vec<_>>(),
        [
            "CD_init",
            "CD_mode",
            "CD_ack",
            "CD_jeri",
            "CD_spin",
            "CD_stop",
            "CD_mute",
            "CD_umute",
            "CD_paus",
            "CD_upaus",
            "CD_read",
            "CD_uread",
            "CD_setup",
            "CD_ptr",
            "CD_osamp",
            "CD_getoc",
            "CD_initm",
            "CD_initf",
            "CD_switch",
        ]
    );
    let mut last = 0;
    for (index, row) in (0..).zip(&calls) {
        assert_eq!(row.return_pc, Some(TITLE + 20 + 6 * (index + 1)));
        assert_eq!(row.data, [0x1_0203, 5, 0]);
        assert_eq!(row.version, Some(0x0405));
        let JagCdBiosEnd::Returned { at, result } = row.end else {
            panic!("{row:?}");
        };
        assert!(row.start > last && at > row.start);
        last = at;
        let expected = if row.call == JagCdBiosCall::Pointer {
            JagCdBiosResult::Pointers(row.address)
        } else if row.call.sets_err_flag() {
            JagCdBiosResult::ErrFlag(0x1234_5678)
        } else {
            JagCdBiosResult::None
        };
        assert_eq!(result, expected);
    }

    let state = image(&mut traced, StateContext::SameBinary);
    traced
        .load_state(StateContext::SameBinary, StateSource::Bytes(&state))
        .unwrap();
    assert!(cd_bios_calls(&traced).is_empty());
    traced.set_jag_device_capture(None).unwrap();
    assert!(!traced.debug.active());
    assert!(traced.jag_ext().unwrap().jag_cd_bios_view().is_none());
}

fn boot_cd_player() -> JagSession {
    let disc = CdMedia::new(
        alloc::vec![top_core::CdTrack {
            start: 0,
            index_one: 150,
            data: false,
        }]
        .into_boxed_slice(),
        152,
    )
    .unwrap();
    cd_bios_with_discs(
        &[
            (0x3012, &[0x4ef9, 0, 0x3100]), // CD_jeri: JMP $3100
            (
                0x3100,
                &[
                    0x33fc, 3, 0x00df, 0xff12, // Route to Jerry.
                    0x33fc, 0x00f2, 0x00df, 0xff16, // Arm Q.
                    0x4ef9, 0, 0x300c, // Tail jump to CD_ack.
                ],
            ),
        ],
        &[
            0x7001, 0x4eb9, 0, 0x3012, // MOVEQ #1,D0; JSR CD_jeri
            0x33fc, 6, 0x00df, 0xff00, // Hold the drive in reset with I2CNTRL still set.
            0x4eb9, 0, 0x3048, // JSR CD_setup
            0x33fc, 4, 0x00df, 0xff00, // Release the drive.
            0x33fc, 0, 0x00df, 0xff12, // Disconnect Jerry.
            0x33fc, 1, 0x00df, 0xff04, // Enable DSA.
            0x33fc, 0x5180, 0x00df, 0xff0a, // Set drive volume.
            0x60fe,
        ],
        Arc::from([disc]),
    )
}

#[test]
fn cd_bios_player_snapshots_follow_tail_jumps_without_changing_time_or_saves() {
    use top_host_api::{JagCdTransport, JagDeviceCapture, JagDsaWord};

    let mut reference = boot_cd_player();
    let mut traced = boot_cd_player();
    let initial = image(&mut traced, StateContext::SameBinary);
    traced
        .set_jag_device_capture(Some(JagDeviceCapture::CdBios))
        .unwrap();
    let view = |s: &JagSession| s.jag_ext().unwrap().jag_cd_bios_view().unwrap();
    assert_eq!(view(&traced).live.transport, JagCdTransport::SpinUp);
    assert_eq!(image(&mut traced, StateContext::SameBinary), initial);
    frame(&mut reference);
    frame(&mut traced);
    let first = view(&traced);
    let calls = &first.calls.entries;
    assert_eq!(calls.len(), 3);
    assert_eq!(calls[0].call.name(), "CD_jeri");
    assert_eq!(calls[1].call.name(), "CD_ack");
    assert_eq!(calls[0].return_pc, Some(TITLE + 8));
    assert_eq!(calls[0].return_pc, calls[1].return_pc);
    assert!(calls[0].start < calls[1].start);
    assert!(calls[0].end.at().unwrap() > calls[1].start);
    assert_eq!(calls[0].end.at(), calls[1].end.at());
    assert!(!calls[0].player.to_jerry);
    assert_eq!(calls[0].player.sub_control, 0);
    assert!(calls[1].player.to_jerry);
    assert_eq!(calls[1].player.sub_control, 0xf2);
    assert_eq!(calls[1].player.volume, 255);
    assert_eq!(calls[2].call.name(), "CD_setup");
    assert_eq!(calls[2].player.transport, JagCdTransport::Reset);
    assert!(!calls[2].player.to_jerry);
    assert!(calls[2].end.at().is_some());
    assert_ne!(first.live.transport, JagCdTransport::Reset);
    assert!(!first.live.to_jerry);
    assert_eq!(first.live.volume, 128);
    assert_eq!(first.live.position, None);
    assert!(matches!(
        first.dsa.entries.as_slice(),
        [
            (_, JagDsaWord::Command(0x5180)),
            (_, JagDsaWord::Response(0x5180))
        ]
    ));
    assert_eq!(traced.cut(), reference.cut());
    assert_eq!(traced.replay_identity(), reference.replay_identity());
    assert_eq!(native(&traced), native(&reference));
    for context in [
        StateContext::SameBinary,
        StateContext::File,
        StateContext::Netplay,
    ] {
        assert_eq!(image(&mut traced, context), image(&mut reference, context));
    }

    traced
        .load_state(StateContext::SameBinary, StateSource::Bytes(&initial))
        .unwrap();
    let restored = view(&traced);
    assert!(restored.calls.entries.is_empty() && restored.dsa.entries.is_empty());
    assert_eq!(restored.live.volume, 255);
    frame(&mut traced);
    let replay = view(&traced);
    assert_eq!(replay.calls.entries, *calls);
    assert_eq!(replay.live, first.live);
    assert_eq!(replay.dsa.entries, first.dsa.entries);
    assert_eq!(traced.cut(), reference.cut());
    assert_eq!(native(&traced), native(&reference));
}

#[test]
fn cd_bios_trace_records_a_call_once_across_a_stop_on_its_edges() {
    use top_host_api::{JagCdBiosEnd, JagDeviceCapture, Rule, RuleSelector};

    let mut session = every_cd_bios_call();
    session
        .set_jag_device_capture(Some(JagDeviceCapture::CdBios))
        .unwrap();
    // The entry of the second call and its return address.
    for pc in [0x3006, TITLE + 20 + 12] {
        session
            .set_rule(Rule {
                source: crate::M68K,
                selector: RuleSelector::Instruction { pc },
            })
            .unwrap();
    }
    assert!(matches!(
        session.advance(CONTROL, &mut Discard),
        RunOutcome::Stopped(_)
    ));
    assert_eq!(cd_bios_calls(&session).len(), 1);
    assert!(matches!(
        session.advance(CONTROL, &mut Discard),
        RunOutcome::Stopped(_)
    ));
    let calls = cd_bios_calls(&session);
    assert_eq!(calls.len(), 2);
    assert_eq!(calls[1].end, JagCdBiosEnd::Running);
    frame(&mut session);
    let calls = cd_bios_calls(&session);
    assert_eq!(calls.len(), 19);
    assert!(calls.iter().all(|row| row.end.at().is_some()));
}

#[test]
fn cd_bios_trace_follows_waiting_nested_and_reset_calls() {
    use top_host_api::{JagCdBiosCall, JagCdBiosEnd, JagDeviceCapture};

    let mut session = cd_bios(
        &[
            (0x300c, &[0x4ef9, 0, 0x3100]), // CD_ack: JMP $3100
            (0x301e, &[0x4ef9, 0, 0x3110]), // CD_stop: JMP $3110
            (0x306c, &[0x4ef9, 0, 0x3120]), // CD_switch: JMP $3120
            // MOVE.W #$40,D7; DBRA D7 to itself; RTS.
            (0x3100, &[0x3e3c, 0x0040, 0x51cf, 0xfffe, 0x4e75]),
            (0x3110, &[0x4eb9, 0, 0x300c, 0x4e75]), // JSR CD_ack; RTS
            (0x3120, &[0x60fe]),
        ],
        &[
            0x4eb9, 0, 0x300c, // CD_ack
            0x4eb9, 0, 0x3100, // Past the table: no row.
            0x4eb9, 0, 0x301e, // CD_stop
            0x4eb9, 0, 0x306c, // CD_switch
        ],
    );
    session
        .set_jag_device_capture(Some(JagDeviceCapture::CdBios))
        .unwrap();
    frame(&mut session);
    let calls = cd_bios_calls(&session);
    let names: Vec<_> = calls.iter().map(|row| row.call).collect();
    let expected = [
        JagCdBiosCall::Ack,
        JagCdBiosCall::Stop,
        JagCdBiosCall::Ack,
        JagCdBiosCall::SwitchDisc,
    ];
    assert_eq!(names, expected);
    // The delay loop alone takes more than 65 times 10 clocks of the 68000.
    assert!(calls[0].end.at().unwrap() - calls[0].start > 650);
    assert!(calls[2].end.at().unwrap() < calls[1].end.at().unwrap());
    assert_eq!(calls[3].end, JagCdBiosEnd::Running);

    push(&mut session, HostEventKind::Reset(ResetKind::Soft));
    let at = session.cut().edge;
    frame(&mut session);
    let calls = cd_bios_calls(&session);
    assert_eq!(calls.len(), 8);
    assert!(matches!(calls[3].end, JagCdBiosEnd::Reset { at: end } if end >= at));
    assert_eq!(calls[7].end, JagCdBiosEnd::Running);
}

#[test]
fn cd_bios_trace_needs_a_cd_unit_and_the_exact_profile() {
    use top_host_api::{DebugError, JagDeviceCapture};

    let page = Some(JagDeviceCapture::CdBios);
    let mut cartridge = boot(JagOptions::default());
    assert_eq!(
        cartridge.set_jag_device_capture(page),
        Err(DebugError::Unsupported)
    );
    assert!(cartridge.jag_ext().unwrap().jag_cd_bios_view().is_none());
    let mut play = boot(JagOptions {
        execution: top_core::jag::ExecutionProfile::Play,
        ..Default::default()
    });
    assert_eq!(
        play.set_jag_device_capture(page),
        Err(DebugError::RefusedBecause(TIMING_DEBUGGER_REQUIRES_EXACT))
    );
}

#[test]
fn memory_search_reads_dram_and_ends_with_the_timeline() {
    use top_host_api::{
        DebugError, MemorySearchEndian, MemorySearchFormat, MemorySearchInitial,
        MemorySearchRefinement, MemorySearchRequest, MemorySearchSignedness, MemorySearchWidth,
        Probe,
    };

    let request = MemorySearchRequest {
        space: debug::DRAM,
        address: 0x100,
        len: 0x10,
        format: MemorySearchFormat {
            width: MemorySearchWidth::Word,
            endian: MemorySearchEndian::Big,
            signedness: MemorySearchSignedness::Unsigned,
        },
        initial: MemorySearchInitial::Unknown,
    };
    let mut session = boot(JagOptions::default());
    assert_eq!(session.searchable_spaces(), [debug::DRAM]);
    assert!(session.editable_spaces().is_empty());
    assert_eq!(
        session.memory_search_page(0, 1),
        Err(DebugError::Unavailable)
    );
    assert_eq!(
        session.memory_search_start(MemorySearchRequest {
            space: GPU_SPACE,
            ..request
        }),
        Err(DebugError::InvalidTarget)
    );

    assert_eq!(session.memory_search_start(request).unwrap().total, 15);
    // A search only reads, so it does not arm the debugger.
    assert!(!session.debug.active());
    let unchanged = session.memory_search_refine(MemorySearchRefinement::Unchanged);
    assert_eq!(unchanged.unwrap().total, 15);
    assert_eq!(
        session.memory_search_page(14, 8).unwrap().rows[0].address,
        0x10e
    );
    push(&mut session, HostEventKind::Reset(ResetKind::Soft));
    assert_eq!(
        session.memory_search_page(0, 1),
        Err(DebugError::Unavailable)
    );

    session.memory_search_start(request).unwrap();
    let state = image(&mut session, StateContext::SameInstance);
    session
        .load_state(StateContext::SameInstance, StateSource::Bytes(&state))
        .unwrap();
    assert_eq!(
        session.memory_search_page(0, 1),
        Err(DebugError::Unavailable)
    );
}

#[test]
fn jag_declared_keys_match_legacy_events_on_port_and_team_tap() {
    let mut old = boot(JagOptions::default());
    let mut new = boot(JagOptions::default());
    frame(&mut old);
    frame(&mut new);
    old.begin_movie().unwrap();
    new.begin_movie().unwrap();

    // Direct pad on port 0 (`1` + `#`), rotary on port 1 (`*` + `0`).
    for session in [&mut old, &mut new] {
        session
            .set_device(1, u32::from(Controller::Rotary as u8))
            .unwrap();
    }
    assert!(new.keys(DevicePath::port(0)).is_some() && new.keys(DevicePath::port(1)).is_some());
    push(
        &mut old,
        HostEventKind::AtariKeypad {
            port: 0,
            rows: [0b001, 0, 0, 0b100],
        },
    );
    push(
        &mut old,
        HostEventKind::AtariKeypad {
            port: 1,
            rows: [0, 0, 0, 0b011],
        },
    );
    push(
        &mut new,
        HostEventKind::Keys {
            path: DevicePath::port(0),
            down: KeySet::EMPTY.with(0).with(11),
        },
    );
    push(
        &mut new,
        HostEventKind::Keys {
            path: DevicePath::port(1),
            down: KeySet::EMPTY.with(9).with(10),
        },
    );
    assert_eq!(
        new.key_state(DevicePath::port(0)),
        Some(KeySet::EMPTY.with(0).with(11))
    );
    frame(&mut old);
    frame(&mut new);
    assert_eq!(native(&old), native(&new));
    assert_eq!(
        new.key_state(DevicePath::port(1)),
        Some(KeySet::EMPTY.with(9).with(10))
    );

    // Team Tap on port 0: tap itself has no keys; sockets 1..=4 each have KEYPAD.
    for session in [&mut old, &mut new] {
        session
            .set_device(0, u32::from(Controller::TeamTap as u8))
            .unwrap();
    }
    assert!(new.keys(DevicePath::port(0)).is_none());
    let sock = |s| DevicePath {
        port: 0,
        sockets: [s, 0, 0],
    };
    for s in 1..=4 {
        assert!(new.keys(sock(s)).is_some());
        assert_eq!(new.socket_device(sock(s)), Some(1));
    }
    for (socket, rows) in [(0, [0b010, 0, 0, 0]), (2, [0, 0b100, 0, 0])] {
        push(
            &mut old,
            HostEventKind::JagTapKeypad {
                port: 0,
                socket,
                rows,
            },
        );
    }
    for (socket, code) in [(1, 1), (3, 5)] {
        push(
            &mut new,
            HostEventKind::Keys {
                path: sock(socket),
                down: KeySet::EMPTY.with(code),
            },
        );
    }
    frame(&mut old);
    frame(&mut new);
    assert_eq!(native(&old), native(&new));
    assert_eq!(new.key_state(sock(1)), Some(KeySet::EMPTY.with(1)));
    assert_eq!(new.key_state(sock(3)), Some(KeySet::EMPTY.with(5)));
    assert_eq!(
        old.finish_movie().unwrap().encode().unwrap(),
        new.finish_movie().unwrap().encode().unwrap()
    );
}

#[test]
fn jag_declared_keys_refuse_invalid_events_and_restore_on_load() {
    let mut session = boot(JagOptions::default());
    frame(&mut session);
    let cut = session.cut();
    let send = |s: &mut JagSession, at, path, down| {
        s.push_event(HostEvent {
            at: Some(at),
            kind: HostEventKind::Keys { path, down },
        })
    };
    // Past -> Past; future, wrong domain, or undeclared code -> Refused.
    assert_eq!(
        send(
            &mut session,
            Time::jag(cut.edge - 1),
            DevicePath::port(0),
            KeySet::EMPTY
        ),
        Err(EventError::Past)
    );
    for (at, down) in [
        (Time::jag(cut.edge + 1), KeySet::EMPTY),
        (Time::md(cut.edge), KeySet::EMPTY),
        (cut, KeySet::EMPTY.with(12)),
        (cut, KeySet::EMPTY.with(63)),
    ] {
        assert_eq!(
            send(&mut session, at, DevicePath::port(0), down),
            Err(EventError::Refused)
        );
    }
    // Paths without keys -> Unsupported.
    session
        .set_device(1, u32::from(Controller::MouseSt as u8))
        .unwrap();
    session
        .set_device(0, u32::from(Controller::TeamTap as u8))
        .unwrap();
    push(
        &mut session,
        HostEventKind::JagTapSocket {
            port: 0,
            socket: 3,
            connected: false,
        },
    );
    for path in [
        DevicePath::CONSOLE,
        DevicePath::port(0),
        DevicePath::port(1),
        DevicePath {
            port: 0,
            sockets: [4, 0, 0],
        },
    ] {
        assert!(session.keys(path).is_none(), "{path:?}");
        assert_eq!(
            send(&mut session, cut, path, KeySet::EMPTY),
            Err(EventError::Unsupported),
            "{path:?}"
        );
    }
    // Savestate round-trip preserves keypad state on a Team Tap socket.
    let sock2 = DevicePath {
        port: 0,
        sockets: [2, 0, 0],
    };
    let held = KeySet::EMPTY.with(4).with(11);
    push(
        &mut session,
        HostEventKind::Keys {
            path: sock2,
            down: held,
        },
    );
    frame(&mut session);
    // Queueing an unchanged `connected: true` socket event must preserve held keys.
    push(
        &mut session,
        HostEventKind::JagTapSocket {
            port: 0,
            socket: 1,
            connected: true,
        },
    );
    assert_eq!(session.key_state(sock2), Some(held));
    frame(&mut session);
    assert_eq!(session.key_state(sock2), Some(held));
    let saved = image(&mut session, StateContext::File);
    push(
        &mut session,
        HostEventKind::Keys {
            path: sock2,
            down: KeySet::EMPTY,
        },
    );
    frame(&mut session);
    assert_eq!(session.key_state(sock2), Some(KeySet::EMPTY));
    session
        .load_state(StateContext::File, StateSource::Bytes(&saved))
        .unwrap();
    assert_eq!(session.key_state(sock2), Some(held));
}

/// Send blocks from the second buffer, read replies from the first. The
/// program writes the first word of the typed line to "x", reopens it,
/// requests just two bytes, then prints the word it actually got back.
fn skunkboard_echo() -> Firmware {
    const ADDRESS: u32 = 0xc0_0000;
    const DATA: u32 = 0x80_0000;
    fn store(code: &mut Vec<u8>, port: u32, word: u16) {
        code.extend([0x33, 0xfc]); // MOVE.W #word,(port).L
        code.extend(word.to_be_bytes());
        code.extend(port.to_be_bytes());
    }
    fn wait(code: &mut Vec<u8>, at: u16, expected: u16) {
        store(code, ADDRESS, at);
        code.extend([0x0c, 0x79]); // CMPI.W #expected,(DATA).L
        code.extend(expected.to_be_bytes());
        code.extend(DATA.to_be_bytes());
        code.extend([0x66, 0xee]); // BNE.S back to setting the address
    }
    fn send(code: &mut Vec<u8>, words: &[u16], from_d0: bool, len: u16) {
        wait(code, 0x37ea, 0xffff);
        store(code, ADDRESS, 0x2800);
        if from_d0 && words.is_empty() {
            code.extend([0x33, 0xc0]); // MOVE.W D0,(DATA).L
            code.extend(DATA.to_be_bytes());
            store(code, DATA, 0x0a00);
        } else {
            for &word in words {
                store(code, DATA, word);
            }
            if from_d0 {
                code.extend([0x33, 0xc0]);
                code.extend(DATA.to_be_bytes());
            }
        }
        store(code, ADDRESS, 0x37ea);
        store(code, DATA, len);
    }
    fn receive(code: &mut Vec<u8>, len: u16) {
        wait(code, 0x27ea, len);
        store(code, ADDRESS, 0x1800);
        code.extend([0x30, 0x39]); // MOVE.W (DATA).L,D0
        code.extend(DATA.to_be_bytes());
        store(code, ADDRESS, 0x27ea);
        store(code, DATA, 0);
        wait(code, 0x27ea, 0xffff);
    }

    let mut code = Vec::from([0, 0x20, 0, 0, 0, 0xe0, 0, 8]);
    store(&mut code, 0xf0_0000, 0x001b);
    store(&mut code, 0xf0_0002, 0x100c);
    store(&mut code, ADDRESS, 0x7bad);
    store(&mut code, ADDRESS, 0x4004);
    send(&mut code, &[0xffff, 2], false, 4);
    receive(&mut code, 3);
    send(&mut code, &[0xffff, 3, 0x7800], false, 6);
    send(&mut code, &[0xffff, 5], true, 6);
    send(&mut code, &[0xffff, 7], false, 4);
    send(&mut code, &[0xffff, 4, 0x7800], false, 6);
    send(&mut code, &[0xffff, 6], false, 2);
    receive(&mut code, 2);
    send(&mut code, &[], true, 4);
    code.extend([0x60, 0xfe]);
    Firmware::synthetic(&code)
}

#[test]
fn skunkboard_typed_line_file_and_console_survive_state_and_movie() {
    use top_core::jag::{ExecutionProfile, HostFileImage};
    use top_host_api::{DebugError, FamilyCommand, JagCommand, JagProbeExt, WorkspaceCommand};

    for execution in [ExecutionProfile::Exact, ExecutionProfile::Play] {
        let start = || {
            let cart = Cartridge::skunkboard(&[0; 0x2000])
                .unwrap()
                .with_host_files(HostFileImage::empty());
            JagSession::boot_with_options(
                skunkboard_echo(),
                Some(cart),
                Arc::from([]),
                0,
                NonZeroU64::MIN,
                ("Jaguar", &Default::default()),
                JagOptions {
                    execution,
                    ..Default::default()
                },
            )
            .unwrap()
        };
        let mut live = start();
        if execution == ExecutionProfile::Exact {
            live.set_kdebug_console(false).unwrap();
            assert!(!live.kdebug_console().unwrap().enabled);
            assert_eq!(live.jag_host_view(true).unwrap().input_space, Some(4));
            live.set_kdebug_console(true).unwrap();
            live.begin_movie().unwrap();
            assert_eq!(
                live.jag_skunkboard_line("bad\n"),
                Err(DebugError::InvalidTarget)
            );
            WorkspaceCommand::Family(FamilyCommand::Jag(JagCommand::SkunkboardLine("OK".into())))
                .apply(&mut live)
                .unwrap();
            assert_eq!(live.jag_host_view(false).unwrap().input_space, Some(3));
            assert!(live.jag_host_view(false).unwrap().files.is_none());
        } else {
            assert!(live.jag_host_view(true).is_none());
            assert!(live.jag_skunkboard_line("OK").is_err());
            assert_eq!(live.begin_movie(), Err(StateError::Refused));
            // Exercise the state codec with queued input without attaching a debugger.
            live.enqueue_input(live.cut(), Input::skunkboard_line(b"OK").unwrap())
                .unwrap();
        }
        let pending = image(&mut live, StateContext::File);
        let positional = image(&mut live, StateContext::SameBinary);
        frame(&mut live);
        let movie = live.finish_movie();
        let expected = native(&live);
        let check = |session: &JagSession| {
            assert_eq!(
                session.system.jag_host_files().unwrap(),
                alloc::vec![(String::from("x"), b"OK".to_vec())]
            );
            let console = session.console.as_ref().unwrap().view();
            assert_eq!(console.lines.len(), 1);
            assert_eq!(console.lines[0].text.as_ref(), "OK");
            assert_eq!(native(session), expected);
        };
        check(&live);
        assert_eq!(movie.is_some(), execution == ExecutionProfile::Exact);
        if let Some(movie) = movie {
            let mut replay = start();
            let decoded = replay.decode_movie(&movie.encode().unwrap()).unwrap();
            replay.play_movie(Arc::new(decoded)).unwrap();
            assert_eq!(replay.jag_skunkboard_line("NO"), Err(DebugError::Refused));
            frame(&mut replay);
            assert!(replay.movie_finished());
            check(&replay);
        }
        for (context, bytes) in [
            (StateContext::File, pending),
            (StateContext::SameBinary, positional),
        ] {
            let mut restored = start();
            restored
                .load_state(context, StateSource::Bytes(&bytes))
                .unwrap();
            frame(&mut restored);
            check(&restored);
        }
        if execution == ExecutionProfile::Exact {
            for _ in 0..4 {
                live.jag_skunkboard_line("").unwrap();
            }
            assert_eq!(
                live.jag_skunkboard_line("extra"),
                Err(DebugError::QueueFull)
            );
        }
    }
}

mod objects {
    use super::*;
    use top_core::jag::ExecutionProfile;

    // Two rows of four RGB16 texels. The native samples are red and
    // green, so both of the skipped colours have a witness on that line.
    fn scene(profile: ExecutionProfile, scale: u16, mode: u16) -> JagSession {
        let mut code = Vec::from([0, 0x20, 0, 0, 0, 0xe0, 0, 8]);
        let mut store = |address: u32, value: u16| {
            code.extend([0x33, 0xfc]);
            code.extend(value.to_be_bytes());
            code.extend(address.to_be_bytes());
        };
        store(0xf0_0000, 0x001b);
        store(0xf0_0002, 0x100c);
        let header = (0x1200_u64 << 40) | ((0x1120 / 8) << 24) | (2 << 14) | 1;
        let attributes = (1_u64 << 28) | (1 << 18) | (1 << 15) | (4 << 12);
        for (addr, phrase) in [
            (0x1100, header),
            (0x1108, attributes),
            (0x1110, u64::from(scale)),
            (0x1120, 4),
            (0x1200, 0xf800_003f_003f_f800),
            (0x1208, 0x003f_f800_f800_003f),
        ] {
            for (offset, pair) in (0..8).step_by(2).zip(phrase.to_be_bytes().chunks_exact(2)) {
                store(addr + offset, u16::from_be_bytes([pair[0], pair[1]]));
            }
        }
        store(0xf0_0020, 0x1100);
        store(0xf0_002e, 255);
        store(0xf0_003c, 48);
        store(0xf0_003e, 63);
        store(0xf0_0048, 8);
        store(0xf0_0028, mode);
        code.extend([0x60, 0xfe]);
        JagSession::boot_with_options(
            Firmware::synthetic(&code),
            None,
            Arc::from([]),
            0,
            NonZeroU64::MIN,
            ("Jaguar", &Default::default()),
            JagOptions {
                execution: profile,
                ..Default::default()
            },
        )
        .unwrap()
    }

    fn set(session: &mut JagSession, value: &str) -> Result<(), EventError> {
        session.push_event(HostEvent {
            at: None,
            kind: HostEventKind::Option {
                key: OBJECT_RESOLUTION_KEY.into(),
                value: value.into(),
            },
        })
    }

    #[test]
    fn object_resolution_is_live_default_off_and_refused_for_all_claims() {
        let mut session = boot(JagOptions::default());
        let schema = session
            .schema()
            .iter()
            .find(|row| row.key == OBJECT_RESOLUTION_KEY)
            .unwrap();
        assert_eq!(schema.default, "off");
        assert!(!schema.takes_effect_on_load);
        assert_eq!(
            schema.enhancement,
            Some(EnhancementClass::InformedPresentation)
        );
        assert_eq!(session.value(OBJECT_RESOLUTION_KEY), Some("off"));
        let original = session.integrity();
        assert!(
            !original
                .options
                .iter()
                .any(|(key, _)| key == OBJECT_RESOLUTION_KEY)
        );
        let peer = session.netplay_identity().unwrap();
        let initial = image(&mut session, StateContext::File);
        assert_eq!(set(&mut session, "3x"), Err(EventError::Unsupported));
        for value in ["2x", "4x"] {
            set(&mut session, value).unwrap();
            assert_eq!(session.value(OBJECT_RESOLUTION_KEY), Some(value));
            assert_eq!(session.check_peer(&peer), Ok(()));
            assert_eq!(initial, image(&mut session, StateContext::File));
            let report = session.integrity();
            assert!(
                report
                    .enhancements
                    .contains(&EnhancementClass::InformedPresentation)
            );
            assert!(
                report
                    .options
                    .iter()
                    .any(|(key, v)| key == OBJECT_RESOLUTION_KEY && v == value)
            );
            for claim in [
                IntegrityClaim::Hardcore,
                IntegrityClaim::Ranked,
                IntegrityClaim::Verify,
            ] {
                assert_eq!(
                    session.enter_integrity_claim(claim),
                    Err(top_host_api::DebugError::IntegrityOption(
                        OBJECT_RESOLUTION_CLAIM_REFUSAL
                    ))
                );
            }
        }
        set(&mut session, "off").unwrap();
        assert_eq!(session.integrity().options, original.options);
        assert_eq!(session.integrity().enhancements, original.enhancements);
    }

    struct Effects;
    impl top_host_api::EffectSink for Effects {
        fn stage(&mut self, _: top_host_api::Effect) {}
    }

    fn display(session: &mut JagSession) -> crate::HostedRewindPicture {
        let mut output = FrameOutputs {
            video: VideoOut::None,
            audio: &mut Discard,
            effects: &mut Effects,
        };
        assert_eq!(
            session.run_frame(
                RunControl {
                    video: true,
                    ..CONTROL
                },
                &mut output
            ),
            RunOutcome::FrameDone
        );
        let VideoOut::Software(frame) = output.video else {
            panic!("expected Jaguar picture")
        };
        crate::HostedRewindPicture::copy_of(&frame)
    }

    #[test]
    fn scaled_object_frame_recovers_skipped_texels_in_both_profiles() {
        for profile in [ExecutionProfile::Exact, ExecutionProfile::Play] {
            let mut plain = scene(profile, 0x1010, 0x87);
            let normal = display(&mut plain);
            let pitch = normal.pitch as usize;
            let red = &normal.pixels[pitch..pitch + 4];
            let green = &normal.pixels[pitch + 4..pitch + 8];
            assert_ne!(red, green);
            for (value, n) in [("2x", 2_u32), ("4x", 4)] {
                let mut session = scene(profile, 0x1010, 0x87);
                set(&mut session, value).unwrap();
                let picture = display(&mut session);
                assert_eq!(session.execution(), plain.execution());
                assert_eq!(native(&plain), native(&session));
                assert_eq!(picture.width, normal.width * n);
                assert_eq!(picture.height, normal.height * n);
                assert_eq!(picture.aspect, normal.aspect);
                let pitch = picture.pitch as usize;
                let side = n as usize;
                let first = side * pitch;
                assert_eq!(&picture.pixels[first..first + 4], red);
                let right = first + side * 2;
                let below = first + side / 2 * pitch;
                assert_eq!(&picture.pixels[right..right + 4], green);
                assert_eq!(&picture.pixels[below..below + 4], green);
                assert_eq!(
                    session.video.native_frame().unwrap().pixels,
                    normal.pixels.as_ref()
                );
                let mut checkpoint = session.checkpoint().unwrap();
                session.restore_checkpoint(&mut checkpoint).unwrap();
                assert_eq!(session.retained_picture().unwrap().width, normal.width);
                assert_eq!(session.value(OBJECT_RESOLUTION_KEY), Some(value));
            }
        }
    }

    #[test]
    fn object_resolution_leaves_unsupported_and_unscaled_fields_native() {
        for (scale, mode) in [(0x2020, 0x87), (0x1010, 7), (0x2000, 0x87), (16, 0x87)] {
            let mut plain = scene(ExecutionProfile::Exact, scale, mode);
            let mut enabled = scene(ExecutionProfile::Exact, scale, mode);
            set(&mut enabled, "4x").unwrap();
            let a = display(&mut plain);
            let b = display(&mut enabled);
            assert_eq!((a.width, a.height), (b.width, b.height));
            assert_eq!(a.pixels, b.pixels);
            assert_eq!(native(&plain), native(&enabled));
        }
    }
}
