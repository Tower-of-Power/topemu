// SPDX-License-Identifier: MPL-2.0
//! Synthetic admission fixture: the guest of the session tests (open BIOS,
//! direct entry) with the stock-boot qualification forced on. It proves the
//! gate, not the stock image.

use top_core::gba::{CartInput, GbaCut, GbaInput, KeyMask, SensorSample};
use top_host_api::{
    CoreSession, DevicePath, EnhancementClass, EventError, HostEvent, HostEventKind, StateContext,
    clock::ClockAct,
};

use super::{BOOT, CHEATS, CLAIMED, GbaClaimError};
use crate::{
    IntegrityClaim, VerifyGate,
    gba::{
        GbaNetplay, GbaNetplayError, GbaNetplayPolicy, GbaSession,
        tests::{launch, run},
    },
};

fn admitted(instance: u64) -> GbaSession {
    let mut session = launch(instance);
    session.admit_synthetic_boot();
    session
}

fn claim(session: &mut GbaSession, kind: IntegrityClaim) -> Result<(), GbaClaimError> {
    let evidence = session.claim_evidence().unwrap();
    session.enter_integrity_claim(kind, &evidence)
}

fn cheat() -> crate::gba::GbaRawPatch {
    top_cheats::gba::decode_raw(top_cheats::Kind::Ram, "02000000:12345678").unwrap()
}

#[test]
fn open_bios_and_direct_boot_are_refused_and_downgraded() {
    let mut session = launch(1);
    for kind in [IntegrityClaim::Hardcore, IntegrityClaim::Ranked] {
        assert_eq!(claim(&mut session, kind), Err(GbaClaimError::Refused(BOOT)));
    }
    assert!(session.hardcore_lookup_image().is_none());
    assert!(
        session
            .integrity()
            .enhancements
            .contains(&EnhancementClass::MachineAltering)
    );
    assert!(!session.integrity_mode());
}

#[test]
fn evidence_records_the_cold_inputs_and_must_match() {
    let mut session = admitted(1);
    let evidence = session.claim_evidence().unwrap();
    assert_eq!(evidence.content.len, 8);
    assert_eq!(evidence.rtc.second, 37);
    assert_eq!(session.hardcore_lookup_image().unwrap().len(), 8);
    let mut other = evidence;
    other.rtc.second = 38;
    assert_eq!(
        session.enter_integrity_claim(IntegrityClaim::Ranked, &other),
        Err(GbaClaimError::Evidence)
    );
    assert_eq!(claim(&mut session, IntegrityClaim::Hardcore), Ok(()));
    assert_eq!(session.claim_evidence(), Some(evidence));
}

#[test]
fn claim_closes_every_mutation_path_until_left() {
    let mut session = admitted(1);
    let state = session.save_bytes(StateContext::File).unwrap();
    claim(&mut session, IntegrityClaim::Hardcore).unwrap();
    assert!(session.debugger().is_err());
    assert!(session.set_live_cheats(session.cut(), &[cheat()]).is_err());
    assert!(session.load_bytes(StateContext::File, &state).is_err());
    assert!(!session.configure_rewind(4 * 1024 * 1024, 4));
    assert!(
        session
            .push_input(
                GbaCut::new(0),
                GbaInput::Cartridge(CartInput::Sensors(SensorSample::default()))
            )
            .is_err()
    );
    session
        .push_input(GbaCut::new(0), GbaInput::Keys(KeyMask::new(1).unwrap()))
        .unwrap();
    session.leave_integrity_claim();
    session.load_bytes(StateContext::File, &state).unwrap();
    assert_eq!(
        claim(&mut session, IntegrityClaim::Hardcore),
        Err(GbaClaimError::RequiresColdBoot)
    );
}

#[test]
fn touched_sessions_cannot_claim() {
    let mut cheated = admitted(1);
    cheated.set_live_cheats(cheated.cut(), &[cheat()]).unwrap();
    assert_eq!(
        run(&mut cheated, false).0,
        top_host_api::RunOutcome::FrameDone
    );
    assert_eq!(
        claim(&mut cheated, IntegrityClaim::Hardcore),
        Err(GbaClaimError::Refused(CHEATS))
    );

    let mut loaded = admitted(2);
    let state = loaded.save_bytes(StateContext::File).unwrap();
    loaded.load_bytes(StateContext::File, &state).unwrap();
    assert_eq!(
        claim(&mut loaded, IntegrityClaim::Ranked),
        Err(GbaClaimError::RequiresColdBoot)
    );

    let mut inspected = admitted(3);
    inspected.debugger().unwrap();
    inspected.detach_debugger();
    assert_eq!(
        claim(&mut inspected, IntegrityClaim::Ranked),
        Err(GbaClaimError::RequiresColdBoot)
    );
}

#[test]
fn under_verify_only_the_movie_reaches_the_machine() {
    let mut session = admitted(1);
    let hold = session.enter_verify().unwrap();
    let pad = HostEventKind::Pad {
        port: 0,
        buttons: 1 << 3,
    };
    let keys = GbaInput::Keys(KeyMask::new(1).unwrap());
    assert!(session.push_input(GbaCut::new(0), keys).is_err());
    crate::verify::proof::only_the_movie_reaches(&mut session, hold, &pad, false);
}

#[test]
fn a_verification_takes_sensors_clock_and_pad_from_its_movie() {
    let event = |kind| HostEvent { at: None, kind };
    let sensors = HostEventKind::GbaSensors {
        seat: 0,
        solar: 3,
        gyro_z: 4,
        tilt_x: 5,
        tilt_y: 6,
    };
    let clock = HostEventKind::Clock {
        path: DevicePath::CONSOLE,
        act: ClockAct::Advance(3_600),
    };
    let plug = |port, device| HostEventKind::PortDevice { port, device };
    let mut free = admitted(1);
    let mut session = admitted(2);
    let hold = session.enter_verify().unwrap();
    for kind in [sensors, clock] {
        assert_eq!(
            session.push_event(event(kind.clone())),
            Err(EventError::Refused)
        );
        session.feed_verified(&hold, event(kind.clone())).unwrap();
        free.push_event(event(kind)).unwrap();
    }
    assert_eq!(session.feed_verified(&hold, event(plug(0, 1))), Ok(()));
    for (port, device) in [(0, 2), (1, 1)] {
        assert_eq!(
            session.feed_verified(&hold, event(plug(port, device))),
            Err(EventError::Unsupported)
        );
    }
    run(&mut free, false);
    run(&mut session, false);
    assert_eq!(session.state_hash().unwrap(), free.state_hash().unwrap());
    assert!(session.holds_verify());
}

#[test]
fn ranked_desync_ends_the_claim_before_resync() {
    let peer = admitted(1).netplay_identity().unwrap();
    let mut hardcore = admitted(2);
    claim(&mut hardcore, IntegrityClaim::Hardcore).unwrap();
    assert!(matches!(
        GbaNetplay::new(hardcore, &peer, GbaNetplayPolicy::default()),
        Err(GbaNetplayError::Refused)
    ));

    let source = GbaNetplay::new(admitted(3), &peer, GbaNetplayPolicy::default()).unwrap();
    let mut session = admitted(4);
    claim(&mut session, IntegrityClaim::Ranked).unwrap();
    let mut ranked = GbaNetplay::new(session, &peer, GbaNetplayPolicy::default()).unwrap();
    assert!(matches!(
        ranked.install_resync(source.resync_snapshot()),
        Err(GbaNetplayError::Refused)
    ));
    assert_eq!(
        ranked.active_integrity_claim(),
        Some(IntegrityClaim::Ranked)
    );
    ranked.request_resync();
    assert_eq!(ranked.active_integrity_claim(), None);
    ranked.install_resync(source.resync_snapshot()).unwrap();
}

#[test]
fn a_ranked_claim_is_not_replaced_by_another() {
    let mut session = admitted(2);
    claim(&mut session, IntegrityClaim::Ranked).unwrap();
    assert_eq!(
        session.set_integrity_mode(true),
        Err(GbaClaimError::Refused(CLAIMED))
    );
    assert!(session.enter_verify().is_err());
}

#[test]
fn a_clock_change_ends_eligibility() {
    let act = ClockAct::Advance(3_600);
    for kind in [IntegrityClaim::Hardcore, IntegrityClaim::Ranked] {
        let mut session = admitted(1);
        claim(&mut session, kind).unwrap();
        assert_eq!(session.change_clock(act), Err(EventError::Refused));
    }
    let mut changed = admitted(2);
    changed.change_clock(act).unwrap();
    assert_eq!(
        claim(&mut changed, IntegrityClaim::Ranked),
        Err(GbaClaimError::RequiresColdBoot)
    );
}
