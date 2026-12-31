// SPDX-License-Identifier: MPL-2.0
//! Movies of the Magnavox Odyssey: knobs that stay where they are left, a card
//! that is not a file, and a power switch that starts the time again.
use top_core::odyssey::{Card, Config, VerticalLock};
use top_host_api::{DeviceInput, DevicePath};
use top_session::OdysseySession;

use super::*;
use crate::launch::odyssey::from_movie;

pub(super) fn console(card: Card, lock: VerticalLock) -> OdysseySession {
    let config = Config {
        links: card.links(),
        lock,
        ..Config::default()
    };
    OdysseySession::boot(config, NonZeroU64::MIN).unwrap()
}

fn knobs(path: DevicePath, actions: u32, levels: &[i32]) -> Command {
    let mut input = DeviceInput {
        actions,
        ..DeviceInput::default()
    };
    input.axes[..levels.len()].copy_from_slice(levels);
    let kind = HostEventKind::Device { path, input };
    Command::Input(HostEvent { at: None, kind })
}

fn send(rig: &mut Rig<'_>, command: Command) {
    rig.driver.command(command).unwrap();
}

fn switch(rig: &mut Rig<'_>) {
    let kind = HostEventKind::Reset(ResetKind::PowerOn);
    send(rig, Command::Input(HostEvent { at: None, kind }));
}

fn session(rig: &mut Rig<'_>) -> (Time, u64) {
    let session = &mut rig.driver.session;
    (session.cut(), session.state_hash().unwrap())
}

/// The end of a movie on the console that its own manifest builds, after a
/// trip through the file.
fn replay(movie: &BenchMovie) -> (MovieEvent, (Time, u64)) {
    let movie = BenchMovie::decode(&movie.encode().unwrap()).unwrap();
    let clock = VirtualClock::default();
    let mut player = rig(&clock, from_movie(&movie).unwrap(), None);
    player.play(&movie).unwrap();
    (player.paused_by(), session(&mut player))
}

#[test]
fn turned_knobs_replay_on_the_console_of_the_manifest() {
    for lock in [VerticalLock::Locked, VerticalLock::Free] {
        let clock = VirtualClock::default();
        let mut rig = rig(&clock, console(Card::Card4, lock), None);
        rig.record();
        send(&mut rig, knobs(DevicePath::port(0), 0, &[9_000, 40_000, 7]));
        rig.run(20);
        send(&mut rig, knobs(DevicePath::port(1), 1, &[65_535, 1, 300]));
        send(&mut rig, knobs(DevicePath::CONSOLE, 0, &[60_000, 12_345]));
        rig.run(20);
        send(&mut rig, knobs(DevicePath::port(1), 0, &[65_535, 1, 300]));
        rig.run(20);
        let end = session(&mut rig);
        let movie = rig.stop();
        assert_eq!((movie.end, movie.log.records().len()), (60, 4));
        assert_eq!(replay(&movie), (REPRODUCED, end));

        // Another card or another profile is not this movie's console.
        let refusals = [
            (Card::Card5, lock, Mismatch::Medium("card".into())),
            (
                Card::Card4,
                match lock {
                    VerticalLock::Locked => VerticalLock::Free,
                    VerticalLock::Free => VerticalLock::Locked,
                },
                Mismatch::Entry("odyssey_vertical".into()),
            ),
        ];
        for (card, lock, mismatch) in refusals {
            let mut other = self::rig(&clock, console(card, lock), None);
            let result = other.play(&movie);
            assert_eq!(refusal(result), MovieRefusal::Mismatch(mismatch));
        }
    }
}

/// The light is in the sample, so the replay needs no picture and no pointer.
#[test]
fn a_rifle_shot_replays_with_the_light_it_saw() {
    let clock = VirtualClock::default();
    let config = Config {
        links: Card::Card9.links(),
        rifle: true,
        ..Config::default()
    };
    let console = OdysseySession::boot(config, NonZeroU64::MIN).unwrap();
    let mut rig = rig(&clock, console, None);
    let dark = |rig: &mut Rig<'_>| {
        let probe = rig.driver.session.core().probe().unwrap();
        let signals = probe.odyssey_ext().unwrap().odyssey_signals().unwrap();
        signals.spots[1].dark
    };
    let jack = DevicePath::port(2);
    rig.record();
    for (actions, light, hit) in [
        (1, 0x4040, false),
        (0, 0, false),
        (1, 65_535, true),
        (0, 0, true),
        (2, 0, false),
        (1, 50_000, true),
    ] {
        send(&mut rig, knobs(jack, actions, &[light]));
        rig.run(4);
        assert_eq!(dark(&mut rig), hit, "{actions} {light}");
    }
    // The trigger is still held, and the switch does not fire it again.
    switch(&mut rig);
    rig.run(4);
    assert!(!dark(&mut rig));
    let end = session(&mut rig);
    let movie = rig.stop();
    assert_eq!(replay(&movie), (REPRODUCED, end));
}

#[test]
fn going_back_rerecords_a_knob() {
    let clock = VirtualClock::default();
    let mut rig = rig(&clock, console(Card::Card1, VerticalLock::Free), None);
    rig.run(5);
    let system = "test".into();
    rig.movie(MovieCommand::RecordFromHere { system }).unwrap();
    rig.run(4);
    send(&mut rig, knobs(DevicePath::port(0), 0, &[1, 2, 3]));
    rig.run(6);
    send(&mut rig, Command::Rewind { fields: 8 });
    assert_eq!(rig.driver.movie.status().unwrap().turn, 7);
    let path = DevicePath::port(0);
    let ports = rig.driver.session.core().ports();
    let before = ports.device_state(path).unwrap();
    assert_ne!(before.axes[..3], [1, 2, 3]);
    send(&mut rig, knobs(path, 0, &[4, 5, 6]));
    rig.run(3);
    let end = session(&mut rig);
    let movie = rig.stop();
    assert_eq!((movie.end, movie.log.records().len()), (10, 1));
    assert_eq!(replay(&movie), (REPRODUCED, end));
}

/// The switch puts the clock back to zero, so the cuts after it have the times
/// of cuts before it.
#[test]
fn a_power_cycle_is_in_the_movie_and_hides_what_came_before() {
    let clock = VirtualClock::default();
    let mut rig = rig(&clock, console(Card::Card1, VerticalLock::Locked), None);
    rig.record();
    send(&mut rig, knobs(DevicePath::port(0), 0, &[9_000, 40_000, 7]));
    rig.run(8);
    switch(&mut rig);
    assert_eq!(session(&mut rig).0.edge, 0);
    assert!(rig.driver.command(Command::Rewind { fields: 1 }).is_err());
    rig.run(5);
    // Two fields after the switch, not two fields after the start.
    send(&mut rig, Command::Rewind { fields: 3 });
    assert_eq!(rig.driver.movie.status().unwrap().turn, 10);
    rig.run(4);
    let end = session(&mut rig);
    let movie = rig.stop();
    assert_eq!((movie.end, movie.log.records().len()), (14, 2));
    assert_eq!(replay(&movie), (REPRODUCED, end));
}
