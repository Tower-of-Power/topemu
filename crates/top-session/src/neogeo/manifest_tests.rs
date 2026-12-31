// SPDX-License-Identifier: MPL-2.0
//! Tests of what a movie needs of a [`NeoGeoSession`]: its start, the acts at
//! the cabinet and the gate of `Verify`. The recorder and the player are tested
//! in `top-runtime`.

use alloc::{boxed::Box, vec::Vec};

use super::{tests::*, *};
use crate::{VerifyGate, state::Buffer, verify::proof::only_the_movie_reaches};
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

/// The switches that several hosts share: coins in the low half, start and
/// select in the high half.
fn switches(session: &NeoGeoSession) -> u8 {
    let held = session.system.neogeo_held_controls(session.cut().edge).0;
    held.coins | (held.start_select << 4)
}

/// A new machine with the state of `session`.
fn loaded(session: &mut NeoGeoSession) -> NeoGeoSession {
    let mut bytes = Buffer(Vec::new());
    session.save_state(StateContext::File, &mut bytes).unwrap();
    let mut other = boot_mvs_with_saves(ClockChoice::Fixed(BASE_CAL));
    other
        .load_state(StateContext::File, StateSource::Bytes(&bytes.0))
        .unwrap();
    other
}

#[test]
fn presses_that_overlap_each_last_two_fields_also_after_a_load() {
    let pairs = [
        ([CabinetSwitch::Coin1, CabinetSwitch::Coin2], [0x01, 0x02]),
        (
            [CabinetSwitch::NextGame, CabinetSwitch::PreviousGame],
            [0x20, 0x80],
        ),
    ];
    for (pair, lines) in pairs {
        for (gap, load) in [(0, false), (0, true), (1, false), (1, true)] {
            let mut session = boot_mvs_with_saves(ClockChoice::Fixed(BASE_CAL));
            for field in 0..5 {
                let starts = [0, gap];
                for (switch, start) in pair.into_iter().zip(starts) {
                    if field == start {
                        session.push_event(act(CabinetAct::Press(switch))).unwrap();
                    }
                }
                if load && field == gap {
                    session = loaded(&mut session);
                }
                let expected = lines
                    .into_iter()
                    .zip(starts)
                    .filter(|&(_, start)| (start..start + 2).contains(&field))
                    .fold(0, |closed, (line, _)| closed | line);
                assert_eq!(
                    switches(&session),
                    expected,
                    "{pair:?}, {gap} fields apart, load {load}, field {field}"
                );
                run_one_field(&mut session);
            }
        }
    }
}

#[test]
fn a_switch_that_is_closed_refuses_another_press_until_it_was_open() {
    let coin = || act(CabinetAct::Press(CabinetSwitch::Coin1));
    let mut session = boot_mvs_with_saves(ClockChoice::Fixed(BASE_CAL));
    session.push_event(coin()).unwrap();
    // At the same instant, one field later and at the instant it opens.
    for field in 0..3 {
        let before = session.state_hash();
        assert_eq!(
            session.push_event(coin()),
            Err(EventError::Refused),
            "field {field}"
        );
        assert_eq!(session.state_hash(), before);
        assert_eq!(switches(&session), u8::from(field < 2));
        assert_eq!(
            loaded(&mut session).push_event(coin()),
            Err(EventError::Refused)
        );
        run_one_field(&mut session);
    }
    session.push_event(coin()).unwrap();
    assert_eq!(switches(&session), 1);
}

#[test]
fn a_press_and_the_controls_of_a_player_keep_each_other() {
    const START: u16 = 1 << 3;
    const SELECT: u16 = 1 << 2;
    let pad = |port, buttons| HostEvent {
        at: None,
        kind: HostEventKind::Pad { port, buttons },
    };
    let next = || act(CabinetAct::Press(CabinetSwitch::NextGame));
    let boot = || boot_mvs_with_saves(ClockChoice::Fixed(BASE_CAL));

    // Player 1 holds start and player 2 lets go of it during the press.
    let mut session = boot();
    session.push_event(pad(0, START)).unwrap();
    session.push_event(pad(1, START)).unwrap();
    session.push_event(next()).unwrap();
    assert_eq!(switches(&session), 0x70);
    run_one_field(&mut session);
    session.push_event(pad(1, 0)).unwrap();
    session.push_event(pad(0, START)).unwrap();
    assert_eq!(switches(&session), 0x30);
    run_one_field(&mut session);
    assert_eq!(switches(&session), 0x10);
    run_one_field(&mut session);
    assert_eq!(switches(&session), 0x10);

    // The select button of player 1 is the same line.
    let mut session = boot();
    session.push_event(next()).unwrap();
    session.push_event(pad(0, SELECT)).unwrap();
    for _ in 0..4 {
        assert_eq!(switches(&session), 0x20);
        run_one_field(&mut session);
    }
    assert_eq!(session.push_event(next()), Err(EventError::Refused));
    session.push_event(pad(0, 0)).unwrap();
    assert_eq!(switches(&session), 0);

    // The panel of a cabinet sends all of its switches each time.
    let mut session = boot();
    session.enable_jamma();
    let panel = HostEvent {
        at: None,
        kind: HostEventKind::Device {
            path: DevicePath::CONSOLE,
            input: top_host_api::DeviceInput::default(),
        },
    };
    let coin = act(CabinetAct::Press(CabinetSwitch::Coin2));
    session.push_event(coin).unwrap();
    session.push_event(panel.clone()).unwrap();
    assert_eq!(switches(&session), 0x02);
    run_one_field(&mut session);
    session.push_event(panel).unwrap();
    assert_eq!(switches(&session), 0x02);
    run_one_field(&mut session);
    assert_eq!(switches(&session), 0);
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
    // Each of these may come twice in a row. A press may not and has its own test.
    for input in [
        HostEventKind::NeoGeoCabinet(CabinetAct::CardOut),
        HostEventKind::Option {
            key: NEOGEO_DIP_FREEZE_KEY.into(),
            value: "on".into(),
        },
        HostEventKind::Pad {
            port: 0,
            buttons: 1,
        },
        HostEventKind::Clock {
            path: DevicePath::CONSOLE,
            act: ClockAct::Advance(86_400),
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

#[test]
fn only_the_movie_presses_a_switch_under_verify() {
    let press = |switch| act(CabinetAct::Press(switch));
    let coin = || press(CabinetSwitch::Coin1);
    let mut session = boot_mvs_with_saves(ClockChoice::Fixed(BASE_CAL));
    let hold = session.enter_verify().unwrap();
    let before = session.state_hash();
    assert_eq!(session.push_event(coin()), Err(EventError::Refused));
    assert_eq!(session.state_hash(), before);

    session.feed_verified(&hold, coin()).unwrap();
    assert_eq!(switches(&session), 1);
    // The rule for a switch that is closed holds for the movie too.
    let pressed = session.state_hash();
    assert_eq!(
        session.feed_verified(&hold, coin()),
        Err(EventError::Refused)
    );
    assert_eq!(session.state_hash(), pressed);

    // Then the player has the switches again. The first one is still closed.
    session.leave_verify(hold);
    assert_eq!(session.push_event(coin()), Err(EventError::Refused));
    session.push_event(press(CabinetSwitch::Coin2)).unwrap();
    assert_eq!(switches(&session), 3);
}

#[test]
fn a_verified_movie_may_ask_for_run_ahead_and_does_not_get_it() {
    let mut session = boot_mvs_with_saves(ClockChoice::Fixed(BASE_CAL));
    let hold = session.enter_verify().unwrap();
    let ahead = HostEvent {
        at: None,
        kind: HostEventKind::Option {
            key: NEOGEO_RUN_AHEAD_KEY.into(),
            value: "2".into(),
        },
    };
    let before = session.state_hash();
    assert_eq!(session.push_event(ahead.clone()), Err(EventError::Refused));
    session.feed_verified(&hold, ahead).unwrap();
    assert_eq!(session.run_ahead, None);
    assert_eq!(session.state_hash(), before);
    session.leave_verify(hold);
}
