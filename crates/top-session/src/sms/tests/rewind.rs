// SPDX-License-Identifier: MPL-2.0
use super::*;
use crate::IntegrityClaim;

/// Counts in work RAM and shows the count as the backdrop colour.
const COUNTER: &[u8] = &[
    0x21, 0x00, 0xc0, // ld hl,$c000
    0x34, // inc (hl)
    0x3e, 0x10, 0xd3, 0xbf, 0x3e, 0xc0, 0xd3, 0xbf, // point at CRAM 16
    0x7e, 0xd3, 0xbe, // ld a,(hl); out ($be),a
    0x18, 0xf2, // jr to inc
];
const BYTES: usize = 16 << 20;

fn pixels(session: &SmsSession) -> Vec<u8> {
    let info = session.field_info.unwrap();
    session.shown_frame(&info).pixels.to_vec()
}

#[test]
fn rewind_restores_state_picture_and_the_fields_after_it() {
    for board in [SMS, GG, PAL2, crate::SmsBoard::Sg1000Ntsc] {
        let mut session = boot(board, COUNTER, 1);
        assert!(session.configure_rewind(BYTES, 8));
        session.capture_rewind().unwrap().unwrap();
        let mut cuts = Vec::new();
        for field in 0..5 {
            let pcm = capture(&mut session, ExecutionPhase::Retained);
            let state = bytes(&mut session, StateContext::SameBinary);
            cuts.push((session.cut(), state, pixels(&session), pcm));
            let job = session.capture_rewind().unwrap().unwrap();
            // Half of the history stays raw, as with a busy worker.
            if field % 2 == 0 {
                let before = session.rewind_storage().1;
                assert!(session.accept_rewind(job.compress().unwrap()));
                assert!(session.rewind_storage().1 < before);
            }
        }
        if board == SMS {
            assert!(cuts.windows(2).any(|pair| pair[0].2 != pair[1].2));
        }
        assert!(session.capture_rewind().unwrap().is_none());
        assert_eq!(session.rewind_storage().0, 6);
        assert_eq!(session.rewind_available(), 5);
        assert!(session.restored_picture().is_none());

        // The worker packed cut 2 but not cut 1.
        for (back, target) in [(2, 2), (1, 1)] {
            session.rewind(back).unwrap();
            let (cut, state, picture, _) = &cuts[target];
            assert_eq!(session.cut(), *cut);
            assert_eq!(bytes(&mut session, StateContext::SameBinary), *state);
            let shown = session.restored_picture().unwrap();
            assert_eq!(shown.field.unwrap().end, *cut);
            assert_eq!(shown.pixels, picture.as_slice());
            assert!(session.slot_ready());
            session.save_named_slot("rewound").unwrap();
        }
        for (cut, state, picture, pcm) in &cuts[2..] {
            assert_eq!(capture(&mut session, ExecutionPhase::Retained), *pcm);
            assert_eq!(session.cut(), *cut);
            assert!(session.restored_picture().is_none());
            assert_eq!(bytes(&mut session, StateContext::SameBinary), *state);
            assert_eq!(pixels(&session), *picture);
        }
        // The cut at power-on has no picture.
        session.rewind(session.rewind_available()).unwrap();
        assert_eq!(session.cut(), Time::md(0));
        assert!(session.restored_picture().is_none());
    }
}

#[test]
fn a_load_a_reset_and_an_integrity_claim_end_the_history() {
    let mut session = boot(SMS, COUNTER, 1);
    let mut claimed = boot(SMS, COUNTER, 1);
    assert!(session.configure_rewind(BYTES, 8));
    capture(&mut session, ExecutionPhase::Retained);
    let state = bytes(&mut session, StateContext::File);
    for clear in [
        |session: &mut SmsSession, state: &[u8]| {
            session
                .load_state(StateContext::File, StateSource::Bytes(state))
                .unwrap();
        },
        |session: &mut SmsSession, _: &[u8]| session.reset(ResetKind::Soft).unwrap(),
    ] {
        session.capture_rewind().unwrap();
        capture(&mut session, ExecutionPhase::Retained);
        assert_eq!(session.rewind_available(), 1);
        clear(&mut session, &state);
        assert_eq!(session.rewind_available(), 0);
        // The history goes on from here without being configured again.
        assert!(session.capture_rewind().unwrap().is_some());
    }

    assert!(claimed.configure_rewind(BYTES, 8));
    claimed
        .enter_integrity_claim(IntegrityClaim::Hardcore)
        .unwrap();
    assert!(!claimed.configure_rewind(BYTES, 8));
    assert_eq!(claimed.rewind(1), Err(StateError::Refused));
}

#[test]
fn the_battery_image_follows_a_rewind() {
    let mut session = battery(SMS, SramSize::KiB8, 0x44, None);
    assert!(session.configure_rewind(BYTES, 8));
    session.capture_rewind().unwrap().unwrap();
    capture(&mut session, ExecutionPhase::Retained);
    let written = session.save_write().unwrap().id();
    assert!(session.acknowledge_save(written, WriteAck::Complete));
    assert_eq!(session.persisted_save()[0], 0x44);
    session.rewind(1).unwrap();
    assert_ne!(session.save_write().unwrap().pages()[0].bytes[0], 0x44);
}
