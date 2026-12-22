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
        ("Jaguar", "Pad"),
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
