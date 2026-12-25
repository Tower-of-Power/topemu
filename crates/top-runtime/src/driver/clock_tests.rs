// SPDX-License-Identifier: MPL-2.0
//! What the desktop reads of the clocks, and that a change shows.
use super::{cheat_tests::driver, *};
use crate::{family::clock_tests::advance, launch::gba::GBA_FIXED_CLOCK, tests::VirtualClock};
use top_host_api::{
    DevicePath,
    clock::{CivilTime, ClockAct, ClockValue},
};

fn values(driver: &mut Driver<'_>) -> Vec<ClockValue> {
    let Reply::Clocks(clocks) = driver.command(Command::ReadClocks).unwrap() else {
        panic!("no clocks in the answer")
    };
    clocks.into_iter().map(|clock| clock.value).collect()
}

#[test]
fn a_change_of_the_clock_shows_in_the_next_reading() {
    let clock = VirtualClock::default();
    let mut game = driver(&clock, advance("on", GBA_FIXED_CLOCK));
    let date = |seconds| [ClockValue::Date(CivilTime::new(seconds))];
    assert_eq!(values(&mut game), date(CivilTime::Y2000.seconds()));

    let set = CivilTime::new(1_709_251_199).unwrap();
    for (act, shown) in [
        (ClockAct::Set(set), set.seconds()),
        (ClockAct::Advance(86_400), set.seconds() + 86_400),
    ] {
        let kind = HostEventKind::Clock {
            path: DevicePath::CONSOLE,
            act,
        };
        let event = HostEvent { at: None, kind };
        game.command(Command::Input(event)).unwrap();
        assert_eq!(values(&mut game), date(shown));
    }

    let mut without = driver(&clock, advance("off", GBA_FIXED_CLOCK));
    assert_eq!(values(&mut without), []);
}
