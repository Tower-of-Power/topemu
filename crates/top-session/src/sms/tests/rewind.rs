// SPDX-License-Identifier: MPL-2.0
use super::*;
use crate::{HostedRewindPicture, PaletteEdit, cd_rewind::FieldPicture};
use top_host_api::FieldInfo;

const FIELDS: usize = 10;
const BYTES: usize = 64 << 20;

/// Count in work RAM without end. Write each count to cartridge RAM and to
/// the backdrop colour.
const COUNT: &[u8] = &[
    0x3e, 0x08, 0x32, 0xfc, 0xff, // LD A,8; LD ($fffc),A: map cartridge RAM.
    0x21, 0x00, 0xc0, // LD HL,$c000.
    0x34, // INC (HL).
    0x3e, 0x10, 0xd3, 0xbf, 0x3e, 0xc0, 0xd3, 0xbf, // Address CRAM 16.
    0x7e, 0xd3, 0xbe, 0xd3, 0xbe, // LD A,(HL); OUT ($be),A twice.
    0x32, 0x00, 0x80, // LD ($8000),A.
    0x18, 0xea, // JR to LD HL.
];

fn counter(board: crate::SmsBoard) -> SmsSession {
    let cartridge =
        (!board.is_discrete_ti()).then(|| Board::sega(SegaWiring::Pages3, Some(SramSize::KiB8)));
    SmsSettings::new(board)
        .load(COUNT.into(), cartridge, None, NonZeroU64::MIN)
        .unwrap()
}

/// Everything a restored cut must bring back.
#[derive(PartialEq)]
struct Cut {
    state: Vec<u8>,
    slot: Option<Vec<u8>>,
    picture: Option<(FieldInfo, HostedRewindPicture)>,
}

impl Cut {
    fn of(session: &mut SmsSession) -> Self {
        Self {
            state: bytes(session, StateContext::SameBinary),
            slot: session
                .slot_ready()
                .then(|| session.save_named_slot("").unwrap()),
            picture: session
                .retained_picture()
                .and_then(|frame| FieldPicture::new(&frame)?.restore()),
        }
    }
}

/// Run fields, capturing each cut and packing it as the worker does.
fn play(session: &mut SmsSession, fields: usize) -> Vec<(Pcm, Cut)> {
    (0..fields)
        .map(|_| {
            let pcm = capture(session, ExecutionPhase::Retained);
            let job = session.capture_rewind().unwrap().expect("a new cut");
            assert!(session.capture_rewind().unwrap().is_none());
            let raw = session.rewind_storage().1;
            assert!(session.accept_rewind(job.compress().expect("the state packs")));
            assert!(session.rewind_storage().1 < raw);
            (pcm, Cut::of(session))
        })
        .collect()
}

/// A session with its power-on cut and `FIELDS` more in the history.
fn played(board: crate::SmsBoard) -> (SmsSession, Cut, Vec<(Pcm, Cut)>) {
    let mut session = counter(board);
    assert!(session.configure_rewind(BYTES, 100));
    session.capture_rewind().unwrap().expect("the power-on cut");
    let start = Cut::of(&mut session);
    let cuts = play(&mut session, FIELDS);
    (session, start, cuts)
}

#[test]
fn a_restored_cut_repeats_state_slot_picture_and_sound() {
    for board in [SMS, GG, PAL1, crate::SmsBoard::Sg1000Ntsc] {
        let (mut session, start, cuts) = played(board);
        assert!(cuts.iter().all(|(_, cut)| cut.picture.is_some()));
        for target in [7, 4, 1, 0] {
            assert_eq!(session.rewind_available(), FIELDS);
            session.rewind(FIELDS - target).unwrap();
            let expected = target.checked_sub(1).map_or(&start, |at| &cuts[at].1);
            assert!(Cut::of(&mut session) == *expected, "{board:?} {target}");
            assert_eq!(session.rewind_available(), target);
            let again = play(&mut session, FIELDS - target);
            assert!(again == cuts[target..], "{board:?} after {target}");
        }
        assert_eq!(session.rewind(0), Err(StateError::Invalid));
        assert_eq!(session.rewind(FIELDS + 1), Err(StateError::Invalid));
    }
}

#[test]
fn a_stop_inside_a_field_goes_back_to_its_start() {
    let (mut session, _, cuts) = played(SMS);
    let stop = Time::md(session.cut().edge + 40_123);
    session
        .system
        .play(stop, &mut session.staging, &mut (), &mut ())
        .unwrap();
    assert!(session.capture_rewind().unwrap().is_none());
    assert_eq!(session.rewind_available(), FIELDS + 1);
    session.rewind(1).unwrap();
    assert!(Cut::of(&mut session) == cuts[FIELDS - 1].1);
}

#[test]
fn a_late_worker_result_does_not_enter_another_branch() {
    let (mut session, ..) = played(SMS);
    capture(&mut session, ExecutionPhase::Retained);
    let job = session.capture_rewind().unwrap().unwrap();
    session.rewind(1).unwrap();
    assert!(!session.accept_rewind(job.compress().unwrap()));
}

#[test]
fn the_save_file_follows_the_restored_cartridge_ram() {
    let (mut session, ..) = played(SMS);
    let offer = session.save_write().expect("the game saves").id();
    assert!(session.acknowledge_save(offer, WriteAck::Complete));
    let newest = session.battery_ram().unwrap().bytes[0];
    session.rewind(3).unwrap();
    let restored = session.battery_ram().unwrap().bytes[0];
    assert_ne!(restored, newest);
    let offer = session.save_write().expect("the restored save").clone();
    assert_eq!(offer.pages()[0].bytes[0], restored);
}

#[test]
fn a_palette_lock_survives_a_rewind() {
    let (mut session, ..) = played(SMS);
    let edit = PaletteEdit::Set {
        index: 0,
        word: 3,
        locked: true,
    };
    session.edit_palette(edit).unwrap();
    play(&mut session, 1);
    assert_eq!(session.sms_vdp().unwrap().cram[0], 3);
    session.rewind(2).unwrap();
    assert_eq!(session.sms_vdp().unwrap().cram[0], 0);
    // The end of the first field finds the drift. The next one applies the lock.
    play(&mut session, 2);
    assert_eq!(session.sms_vdp().unwrap().cram[0], 3);
}

#[test]
fn a_load_clears_the_history_and_integrity_mode_ends_it() {
    let (mut session, _, cuts) = played(SMS);
    let input = StateSource::Bytes(&cuts[2].1.state);
    session.load_state(StateContext::SameBinary, input).unwrap();
    assert_eq!(session.rewind_available(), 0);
    assert_eq!(session.rewind(1), Err(StateError::Invalid));
    session.capture_rewind().unwrap().expect("the loaded cut");
    play(&mut session, 2);
    assert_eq!(session.rewind_available(), 2);

    session.set_integrity_mode(true).unwrap();
    assert_eq!(session.rewind_storage(), (0, 0, false));
    assert_eq!(session.rewind(1), Err(StateError::Refused));
    assert!(!session.configure_rewind(BYTES, 100));
    session.set_integrity_mode(false).unwrap();
    assert!(session.configure_rewind(BYTES, 100));
    assert!(!session.configure_rewind(session.positional_len(), 100));
}
