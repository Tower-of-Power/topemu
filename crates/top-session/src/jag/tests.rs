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
fn a_movie_with_live_device_changes_replays_identically() {
    struct Discard;
    impl top_host_api::AudioSink for Discard {
        fn push(&mut self, _: top_host_api::PcmBatch<'_>) {}
    }
    fn frame(session: &mut JagSession) {
        let control = RunControl {
            video: false,
            audio: false,
            audio_never_needed: true,
            phase: ExecutionPhase::Retained,
        };
        assert_eq!(
            session.advance(control, &mut Discard),
            RunOutcome::FrameDone
        );
    }
    fn state(session: &mut JagSession) -> Vec<u8> {
        let mut out = Buffer(Vec::new());
        session
            .save_state(StateContext::SameBinary, &mut out)
            .unwrap();
        out.0
    }
    fn push(session: &mut JagSession, kind: HostEventKind) {
        session.push_event(HostEvent { at: None, kind }).unwrap();
    }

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
    while replay.cut() != live.cut() {
        frame(&mut replay);
    }
    assert_eq!(replay.device(1), live.device(1));
    assert_eq!(state(&mut replay), state(&mut live));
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
