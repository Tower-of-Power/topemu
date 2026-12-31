// SPDX-License-Identifier: MPL-2.0
//! Tests of what a movie needs of a [`NeoGeoSession`]: its start, the acts at
//! the cabinet and the gate of `Verify`. The recorder and the player are tested
//! in `top-runtime`.

use alloc::boxed::Box;

use super::{tests::*, *};
use crate::{VerifyGate, verify::proof::only_the_movie_reaches};
use top_core::neogeo::BoardVariant;
use top_host_api::{
    clock::{ClockChoice, ClockStart},
    neogeo::CARD_BYTES,
};

const fn act(act: CabinetAct) -> HostEvent {
    HostEvent {
        at: None,
        kind: HostEventKind::NeoGeoCabinet(act),
    }
}

/// The same machine, built from what the manifest of `session` holds.
fn rebuilt(session: &NeoGeoSession) -> NeoGeoSession {
    let data = session.manifest_data().unwrap();
    let mut slots = alloc::vec![None; usize::from(session.slot_count())];
    for media in &data.media {
        slots[usize::from(media.slot)] = Some(media.cartridge.clone());
    }
    let seed = data.rtc_seed.map(|seed| {
        let chip = data.start.cabinet.rtc.to_battery_bytes(0);
        let chip = top_core::neogeo::Upd4990a::from_battery_bytes(&chip).unwrap();
        let start = ClockStart::from_boot(&seed.start().to_boot())
            .unwrap()
            .unwrap();
        RtcSeed::from_start(&start, chip)
    });
    let mut start = data.start.clone();
    if let Some(seed) = &seed {
        start.cabinet.rtc = seed.rtc;
    }
    NeoGeoSession::boot_wired(
        data.wiring,
        data.firmware.clone(),
        slots,
        &start,
        seed,
        data.settings.clone(),
    )
    .unwrap()
}

#[test]
fn the_start_of_a_session_builds_the_same_machine_again() {
    let sessions = vec![
        boot_mvs_with_saves(ClockChoice::Fixed(BASE_CAL)),
        boot_aes(),
        boot_mvs_variant_controller(BoardVariant::Mv1C, ControllerKind::Kizuna4p),
    ];
    for mut session in sessions {
        let mut again = rebuilt(&session);
        assert_eq!(again.replay_identity(), session.replay_identity());
        assert_eq!(again.state_hash(), session.state_hash());
        for _ in 0..2 {
            assert_eq!(run_one_field(&mut session).0, RunOutcome::FrameDone);
            assert_eq!(run_one_field(&mut again).0, RunOutcome::FrameDone);
        }
        assert_eq!(again.state_hash(), session.state_hash());
        // The start stays what it was while the machine runs.
        assert_eq!(rebuilt(&session).cut().edge, 0);
    }
}

#[test]
fn the_start_holds_a_card_that_a_frontend_brought_before_the_first_field() {
    let mut session = boot_aes();
    let image = [0x78; MEMCARD_BYTES];
    let start = |session: &NeoGeoSession| session.manifest_data().unwrap().start.card.clone();
    assert!(start(&session).image.is_none());
    session.import_libretro_card(&image);
    assert_eq!(start(&session).image.as_deref(), Some(image.as_slice()));

    run_one_field(&mut session);
    session.import_libretro_card(&[0x79; MEMCARD_BYTES]);
    assert_eq!(start(&session).image.as_deref(), Some(image.as_slice()));

    // A session around a machine that ran cannot say how it started.
    let mut ran = boot_aes();
    run_one_field(&mut ran);
    let late = NeoGeoSession::from_neogeo_system(ran.system);
    assert!(late.manifest_data().is_none());
}

#[test]
fn a_press_holds_its_switch_for_two_fields() {
    let mut session = boot_mvs_with_saves(ClockChoice::Fixed(BASE_CAL));
    let held = |session: &NeoGeoSession| {
        let at = session.cut().edge;
        session.system.neogeo_held_controls(at).0
    };
    for (switch, coins, service, test, starts) in [
        (CabinetSwitch::Coin1, 1, false, false, 0),
        (CabinetSwitch::Coin4, 8, false, false, 0),
        (CabinetSwitch::Service, 0, true, false, 0),
        (CabinetSwitch::Test, 0, false, true, 0),
        (CabinetSwitch::NextGame, 0, false, false, 2),
        (CabinetSwitch::PreviousGame, 0, false, false, 8),
    ] {
        session.push_event(act(CabinetAct::Press(switch))).unwrap();
        for field in 0..4 {
            let now = held(&session);
            let expected = if field < 2 {
                (coins, service, test, starts)
            } else {
                (0, false, false, 0)
            };
            let seen = (now.coins, now.service, now.test, now.start_select);
            assert_eq!(seen, expected, "{switch:?}, field {field}");
            run_one_field(&mut session);
        }
    }
}

#[test]
fn card_acts_change_the_slot_and_no_longer_write_to_the_old_card() {
    let mut session = boot_mvs_with_saves(ClockChoice::Fixed(BASE_CAL));
    let image = Box::new([0x5a; CARD_BYTES]);
    let card_in = act(CabinetAct::CardIn {
        image,
        write_protected: true,
    });
    session.push_event(card_in.clone()).unwrap();
    run_one_field(&mut session);
    assert!(session.card_inserted() && session.card_write_protected());
    assert_eq!(session.export_card(), [0x5a; MEMCARD_BYTES]);
    let old = session.saves_mut().unwrap().writer().newest_card(&CARD_1);
    assert!(old.is_none_or(|card| card.bytes != [0x5a; MEMCARD_BYTES]));

    session
        .push_event(act(CabinetAct::CardProtect(false)))
        .unwrap();
    session.push_event(act(CabinetAct::CardOut)).unwrap();
    run_one_field(&mut session);
    assert!(!session.card_inserted() && !session.card_write_protected());

    let later = Time {
        edge: session.cut().edge + 1,
        ..session.cut()
    };
    let late = HostEvent {
        at: Some(later),
        ..card_in.clone()
    };
    let before = session.state_hash();
    assert_eq!(session.push_event(late), Err(EventError::Refused));
    assert_eq!(session.state_hash(), before);

    // This board has no card slot.
    let mut bare = boot_mvs_variant_controller(BoardVariant::Mv1B, ControllerKind::Standard);
    assert!(!bare.has_card_slot());
    assert_eq!(bare.push_event(card_in), Err(EventError::Unsupported));
}

#[test]
fn an_event_that_does_not_fit_in_the_queue_leaves_nothing_behind() {
    let mut session = boot_mvs_with_saves(ClockChoice::Fixed(BASE_CAL));
    let at = Time {
        edge: session.cut().edge + 1,
        ..session.cut()
    };
    while session.system.neogeo_host_room() > 1 {
        session.submit_input(at, Input::Dips(0xff)).unwrap();
    }
    let before = session.state_hash();
    let card = session.export_card();
    let events = [
        HostEventKind::Pad {
            port: 0,
            buttons: 1,
        },
        HostEventKind::NeoGeoCabinet(CabinetAct::Press(CabinetSwitch::Coin1)),
        HostEventKind::NeoGeoCabinet(CabinetAct::CardIn {
            image: Box::new([1; CARD_BYTES]),
            write_protected: false,
        }),
    ];
    for kind in events {
        let event = HostEvent { at: None, kind };
        assert_eq!(session.push_event(event), Err(EventError::Full));
    }
    assert_eq!(session.state_hash(), before);
    assert_eq!(session.export_card(), card);
}

#[test]
fn only_the_movie_reaches_a_machine_under_verify() {
    for input in [
        HostEventKind::NeoGeoCabinet(CabinetAct::Press(CabinetSwitch::Coin1)),
        HostEventKind::NeoGeoCabinet(CabinetAct::CardOut),
        HostEventKind::Option {
            key: NEOGEO_DIP_FREEZE_KEY.into(),
            value: "on".into(),
        },
        HostEventKind::Pad {
            port: 0,
            buttons: 1,
        },
    ] {
        let mut session = boot_mvs_with_saves(ClockChoice::Fixed(BASE_CAL));
        let hold = session.enter_verify().unwrap();
        assert!(session.holds_verify());
        let at = session.cut();
        assert_eq!(
            session.submit_input(at, Input::Reset),
            Err(EventError::Refused)
        );
        only_the_movie_reaches(&mut session, hold, &input, false);
        assert!(!session.holds_verify());
    }
}
