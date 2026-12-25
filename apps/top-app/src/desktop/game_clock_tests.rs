// SPDX-License-Identifier: MPL-2.0
//! The clocks of the running game (ADR-0069 step 10).

use top_host_api::{
    DevicePath,
    clock::{CivilTime, ClockAct, ClockNotice, ClockOrigin, ClockReading, ClockSource, ClockValue},
};
use top_runtime::{
    Reply,
    launch::gba::{GBA_CLOCK_KEY, GBA_RTC_KEY},
};
use top_ui::clock::Action;

use super::*;

const DAY: u64 = 24 * 60 * 60;

/// Starts a cartridge that jumps to itself. `clock` says whether it has one.
fn start(app: &mut Desktop, folder: &Path, clock: &str) {
    let mut rom = vec![0; 0x400];
    rom[..4].copy_from_slice(&0xeaff_fffe_u32.to_le_bytes());
    let options = &mut app.config.settings.options;
    options.insert(GBA_CLOCK_KEY.into(), clock.into());
    options.insert(GBA_RTC_KEY.into(), "fixed".into());
    let path = write(folder, "clock.gba", &rom);
    app.open(&path).unwrap();
}

/// Two games on one timeline share a date, and then each change of it.
#[test]
fn the_same_clock_reaches_both_games_and_waits_for_both() {
    use top_ui::shell::{CompareCommand as C, Screen, SlotNumber};
    let scratch = Scratch::new("game-clock-same");
    let mut app = desktop(&scratch.0.join("config"));
    start(&mut app, &scratch.0, "on");
    let mut rom = vec![0; 0x400];
    rom[..4].copy_from_slice(&0xeaff_fffe_u32.to_le_bytes());
    rom[0x200] = 1;
    let second = write(&scratch.0, "second.gba", &rom);
    app.open_compare(&top_content::Source::file(&second));
    let pump = |app: &mut Desktop| {
        app.refresh_game();
        app.refresh_compare();
        app.poll_clocks();
    };
    let send = |app: &mut Desktop, command| {
        app.bench_command(command, SlotNumber::default()).unwrap();
    };
    let same = |app: &Desktop| {
        let locked = app.compare_model().and_then(|model| model.locked);
        locked.and_then(|locked| locked.same_clock)
    };
    let date = |app: &Desktop| match app.clocks.rows.as_deref() {
        Some([clock]) => match clock.value {
            ClockValue::Date(Some(date)) => date.seconds(),
            _ => 0,
        },
        _ => 0,
    };
    wait_for("both screens", || {
        pump(&mut app);
        app.compare.is_some()
    });
    send(&mut app, C::LockTime(true));
    wait_for("both clocks, each on its own", || {
        pump(&mut app);
        same(&app) == Some(false) && !app.bench_rejoining()
    });

    let before = crate::launch::clock::host_now().unwrap().civil().seconds();
    send(&mut app, C::SameClock(true));
    app.toggle_clock();
    wait_for("the time of the host", || {
        pump(&mut app);
        same(&app) == Some(true) && date(&app) >= before
    });

    send(&mut app, C::Wait(Screen::Two, true));
    wait_for("screen 2 to wait", || {
        pump(&mut app);
        app.compare_model().unwrap().sides[1].waiting
    });
    app.notice = None;
    app.change_clock(Action::Change(DevicePath::CONSOLE, ClockAct::Advance(DAY)))
        .unwrap();
    wait_for("the refusal", || {
        pump(&mut app);
        let notice = app.notice.as_ref().map(|(text, _)| text.as_str());
        notice == Some(top_i18n::t!("shell-compare-clock-waits").as_str())
    });
    assert!(date(&app) < before + DAY, "nothing moved");
    app.close().unwrap();
}

fn events(app: &mut Desktop) {
    let mut events = Vec::new();
    game(app).core.drain(&mut events);
    for event in events {
        app.event(event);
    }
    app.poll_clocks();
}

fn shown(app: &mut Desktop) -> u64 {
    events(app);
    match app.clocks.rows.as_deref() {
        Some(
            [
                ClockReading {
                    value: ClockValue::Date(Some(date)),
                    ..
                },
            ],
        ) => date.seconds(),
        _ => 0,
    }
}

#[test]
fn a_change_of_the_running_clock_is_one_event_and_shows_in_the_window() {
    let scratch = Scratch::new("game-clock-live");
    let mut app = desktop(&scratch.0.join("config"));
    start(&mut app, &scratch.0, "on");
    // One question after the start, with the window closed.
    let start = CivilTime::Y2000.seconds();
    wait_for("the clock", || shown(&mut app) >= start);
    assert!(app.clocks.any());
    assert!(shown(&mut app) < start + DAY);

    app.toggle_clock();
    let path = DevicePath::CONSOLE;
    app.change_clock(Action::Change(path, ClockAct::Advance(DAY)))
        .unwrap();
    wait_for("the next day", || shown(&mut app) >= start + DAY);
    assert!(shown(&mut app) < start + 2 * DAY, "one press, one event");

    let date = CivilTime::new(1_709_251_199).unwrap();
    app.change_clock(Action::Change(path, ClockAct::Set(date)))
        .unwrap();
    wait_for("the date", || {
        (date.seconds()..date.seconds() + DAY).contains(&shown(&mut app))
    });

    let before = crate::launch::clock::host_now().unwrap().civil().seconds();
    app.change_clock(Action::SetToNow(path)).unwrap();
    wait_for("the time of the host", || shown(&mut app) >= before);
    assert!(shown(&mut app) < before + DAY);
    // A host without sound has said so before.
    let notice = app.notice.as_ref().map(|(text, _)| text.as_str());
    assert_ne!(notice, Some(top_i18n::t!("clock-refused").as_str()));
    app.close().unwrap();
    assert!(!app.clocks.any() && !app.clocks.window.is_open());
}

#[test]
fn a_game_without_a_clock_has_no_clock_window() {
    let scratch = Scratch::new("game-clock-none");
    let mut app = desktop(&scratch.0.join("config"));
    start(&mut app, &scratch.0, "off");
    app.toggle_clock();
    wait_for("the answer", || {
        events(&mut app);
        app.clocks.rows.is_some()
    });
    assert!(!app.clocks.any() && !app.clocks.window.is_open());
    app.close().unwrap();
}

#[test]
fn the_player_hears_once_that_the_clock_did_not_catch_up() {
    let scratch = Scratch::new("game-clock-notice");
    let mut app = desktop(&scratch.0.join("config"));
    for (notice, words) in [
        (ClockNotice::HostWentBack, "earlier than at the last save"),
        (ClockNotice::NoStamp, "does not say when it was written"),
    ] {
        app.clocks = super::super::game_clock::Clocks::default();
        app.notice = None;
        let reading = ClockReading {
            path: DevicePath::CONSOLE,
            origin: Some(ClockOrigin {
                source: ClockSource::Host,
                away: Some(0),
                notice: Some(notice),
            }),
            value: ClockValue::Date(Some(CivilTime::Y2000)),
        };
        for told in [true, false] {
            app.clocks_read(Ok(Reply::Clocks(vec![reading])));
            app.poll_clocks();
            let text = app.notice.take().map(|(text, _)| text);
            assert_eq!(text.is_some_and(|text| text.contains(words)), told);
        }
    }
}
