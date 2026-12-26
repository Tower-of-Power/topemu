// SPDX-License-Identifier: MPL-2.0
//! Synthetic admission fixture: the guest of the session tests (open BIOS,
//! direct entry) with the stock-boot qualification forced on. It proves the
//! gate, not the stock image.

use alloc::boxed::Box;
use top_core::gba::{CartInput, GbaCut, GbaInput, KeyMask, SensorSample};
use top_host_api::{CoreSession, EnhancementClass, EventError, StateContext, clock::ClockAct};

use super::{BOOT, CHEATS, CLAIMED, GbaClaimError, MOVIE, VERIFY};
use crate::{
    IntegrityClaim,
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
    assert_eq!(
        session.enter_integrity_claim(IntegrityClaim::Verify, &evidence),
        Err(GbaClaimError::Refused(VERIFY))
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
fn verify_replays_from_cold_and_rejects_a_mismatch() {
    let mut source = admitted(1);
    source.start_recording().unwrap();
    source
        .push_input(GbaCut::new(0), GbaInput::Keys(KeyMask::new(0x20).unwrap()))
        .unwrap();
    run(&mut source, false);
    let movie = source.finish_recording().unwrap();
    let end = source.state_hash().unwrap();

    for (expected, result) in [(end, Ok(true)), (end ^ 1, Err(GbaClaimError::Mismatch))] {
        let mut verifier = admitted(2);
        verifier
            .start_verification(movie.clone(), expected)
            .unwrap();
        assert_eq!(
            verifier.active_integrity_claim(),
            Some(IntegrityClaim::Verify)
        );
        assert_eq!(verifier.verification_result(), Ok(false));
        run(&mut verifier, false);
        assert_eq!(verifier.verification_result(), result);
        assert_eq!(verifier.active_integrity_claim().is_some(), result.is_ok());
    }

    let mut cheated = movie;
    cheated.events[0].mutation = crate::gba::GbaMutation::Cheats(Box::new([cheat()]));
    assert_eq!(
        admitted(3).start_verification(cheated, end),
        Err(GbaClaimError::Refused(MOVIE))
    );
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
fn active_claim_refuses_playback() {
    let mut source = admitted(1);
    source.start_recording().unwrap();
    source.set_live_cheats(source.cut(), &[cheat()]).unwrap();
    run(&mut source, false);
    let movie = source.finish_recording().unwrap();

    let mut session = admitted(2);
    claim(&mut session, IntegrityClaim::Ranked).unwrap();
    assert_eq!(
        session.start_playback(movie),
        Err(crate::gba::GbaMovieError::Busy)
    );
    assert_eq!(
        session.set_integrity_mode(true),
        Err(GbaClaimError::Refused(CLAIMED))
    );
    session.start_recording().unwrap();
}

#[test]
fn a_clock_change_ends_eligibility_and_only_the_sealed_log_brings_one() {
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

    let mut source = admitted(3);
    source.start_recording().unwrap();
    source.change_clock(act).unwrap();
    run(&mut source, false);
    let movie = source.finish_recording().unwrap();
    let end = source.state_hash().unwrap();
    let mut verifier = admitted(4);
    verifier.start_verification(movie, end).unwrap();
    assert_eq!(verifier.change_clock(act), Err(EventError::Refused));
    run(&mut verifier, false);
    assert_eq!(verifier.verification_result(), Ok(true));
}
