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
            target.check_peer(source.replay_identity()),
            Err(StateError::IncompatibleOption(STATE_SETTINGS))
        );
        assert_eq!(target.check_peer(boot(enhanced).replay_identity()), Ok(()));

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
    let pc = session.location(GPU).unwrap().pc;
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
    assert_eq!(session.location(GPU).unwrap().pc, pc);
    assert!(!session.listing(GPU, pc, 1).unwrap().is_empty());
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
    JagSession::boot_with_discs(
        Firmware::synthetic_cd(console, &[]),
        None,
        Arc::from(discs),
        0,
        NonZeroU64::MIN,
        "Jaguar CD",
        &Default::default(),
    )
    .unwrap()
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
