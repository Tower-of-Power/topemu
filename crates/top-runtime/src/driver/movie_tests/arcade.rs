// SPDX-License-Identifier: MPL-2.0
//! Arcade movies through the driver. Every cabinet has synthetic chips.

use std::{collections::BTreeMap, fs, path::Path};

use sha2::{Digest as _, Sha256};
use top_host_api::{
    DeviceInput, DevicePath, ExecutionProfile,
    clock::{ClockChoice, HostInstant},
};
use top_session::arcade::{CPS3_SIMMS, EEPROM, MIE_EEPROM, NVRAM};

use super::*;
use crate::{
    family::arcade::{
        Console as Cabinet, Start,
        fixtures::{
            atomiswave, cps3_diagnostic, cps3_disc, naomi, psikyo, synthetic_system32, test_board,
        },
    },
    movie::recorded_profile,
    start::FamilyStart as _,
    tests::Scratch,
};

/// Boards whose states hold no program.
fn from_any_state() -> [Start; 4] {
    [
        test_board(),
        synthetic_system32("holo"),
        psikyo(),
        cps3_diagnostic(),
    ]
}

/// Boards that record from power-on alone.
fn from_power_on() -> [Start; 3] {
    [naomi(), atomiswave(0x5a).0, cps3_disc()]
}

fn record(game: &mut Rig<'_>, here: bool) {
    let system = top_content::Family::Arcade.label().into();
    let command = if here {
        MovieCommand::RecordFromHere { system }
    } else {
        MovieCommand::RecordFromPowerOn { system }
    };
    game.movie(command).unwrap();
    // The shared driver test covers the cadence of 600 turns.
    let recorder = game.driver.movie.recorder().unwrap();
    *recorder = Recorder::resume(
        recorder.movie().clone(),
        recorder.position(),
        NonZeroU64::new(2).unwrap(),
    )
    .unwrap();
}

fn coin(game: &mut Rig<'_>, down: bool) {
    let input = DeviceInput {
        actions: u32::from(down),
        ..DeviceInput::default()
    };
    let path = DevicePath::CONSOLE;
    let kind = HostEventKind::Device { path, input };
    let event = HostEvent { at: None, kind };
    game.driver.command(Command::Input(event)).unwrap();
}

/// Four fields with a stick and, if `paid`, a coin from the second one on.
fn session(game: &mut Rig<'_>, here: bool, paid: bool) -> (BenchMovie, u64) {
    record(game, here);
    game.run(1);
    game.pad(&[Button::Left]);
    if paid {
        coin(game, true);
    }
    game.run(2);
    game.pad(&[]);
    game.run(1);
    let end = game.driver.session.state_hash().unwrap();
    let movie = game.stop();
    (BenchMovie::decode(&movie.encode().unwrap()).unwrap(), end)
}

fn played(movie: &BenchMovie, console: Cabinet) -> (MovieEvent, u64) {
    let clock = VirtualClock::default();
    let mut player = rig(&clock, console, None);
    player.play(movie).unwrap();
    let event = player.paused_by();
    (event, player.driver.session.state_hash().unwrap())
}

fn row(movie: &BenchMovie) -> &Console {
    let Manifest::Bound { seats, .. } = &movie.manifest else {
        panic!("expected a bound movie");
    };
    &seats[0].consoles[0]
}

/// The names and digests of the files in a folder.
fn files(folder: &Path) -> BTreeMap<String, [u8; 32]> {
    fs::read_dir(folder)
        .unwrap()
        .map(|entry| {
            let path = entry.unwrap().path();
            let name = path.file_name().unwrap().to_str().unwrap().to_owned();
            (name, Sha256::digest(fs::read(path).unwrap()).into())
        })
        .collect()
}

#[test]
fn arcade_movies_replay_on_each_board_and_a_lost_coin_diverges() {
    let clock = VirtualClock::default();
    for start in from_any_state().into_iter().chain(from_power_on()) {
        let make = |paid| {
            let mut game = rig(&clock, start.boot(None).unwrap(), None);
            session(&mut game, false, paid)
        };
        let (mut movie, end) = make(true);
        let name = row(&movie).name.clone();
        assert!(row(&movie).durable.is_empty(), "{name}");
        assert_eq!(recorded_profile(&movie), Some("exact"), "{name}");
        let rebuilt = start.rebuild(&movie, None).unwrap();
        assert_eq!(played(&movie, rebuilt), (REPRODUCED, end), "{name}");

        movie.log = make(false).0.log;
        let (event, _) = played(&movie, start.rebuild(&movie, None).unwrap());
        let MovieEvent::Diverged(error) = event else {
            panic!("{name}: the coin must change the state, not {event:?}");
        };
        assert_eq!(error.at, movie.anchors[1].at, "{name}");
    }
}

#[test]
fn arcade_movies_start_from_here_only_without_data_of_the_game() {
    let clock = VirtualClock::default();
    for start in from_any_state() {
        let mut game = rig(&clock, start.boot(None).unwrap(), None);
        coin(&mut game, true);
        game.run(2);
        let (movie, end) = session(&mut game, true, false);
        assert!(matches!(movie.start, MovieStart::Cut(_)));
        let rebuilt = start.rebuild(&movie, None).unwrap();
        assert_eq!(played(&movie, rebuilt), (REPRODUCED, end));
    }
    for start in from_power_on() {
        let mut game = rig(&clock, start.boot(None).unwrap(), None);
        game.run(1);
        let system = "test".into();
        let refused = refusal(game.movie(MovieCommand::RecordFromHere { system }));
        assert!(matches!(refused, MovieRefusal::GameData(_)), "{refused:?}");
        let said = refused.to_string();
        assert!(said.ends_with("record from power-on"), "{said}");
        // The refusal leaves the machine without a movie.
        assert_eq!(game.mode(), None);
    }
}

/// Balanced claims no difference that a game can see, so its movies have the
/// law of Accurate.
#[test]
fn arcade_movies_cross_between_balanced_and_accurate() {
    use ExecutionProfile::{Exact, Play};
    let clock = VirtualClock::default();
    for start in [cps3_diagnostic(), synthetic_system32("holo"), psikyo()] {
        for (made, shown) in [(Play, Exact), (Exact, Play)] {
            let console = start.in_profile(made).boot(None).unwrap();
            let (movie, end) = session(&mut rig(&clock, console, None), false, true);
            let name = &row(&movie).name;
            assert_eq!(recorded_profile(&movie), Some(made.key()), "{name}");
            let mut rebuilt = start.in_profile(shown).rebuild(&movie, None).unwrap();
            let selected = rebuilt.core().execution().unwrap().selected;
            assert_eq!(selected, shown, "{name}");
            assert_eq!(played(&movie, rebuilt), (REPRODUCED, end), "{name}");
        }
    }
}

#[test]
fn arcade_movies_bind_the_saves_of_their_start_and_never_write_a_file() {
    let clock = VirtualClock::default();
    let mut kinds = Vec::new();
    for start in [test_board(), cps3_diagnostic(), naomi(), atomiswave(0x5a).0] {
        let folder = Scratch::new();
        let open = || start.boot(Some(folder.0.clone().into())).unwrap();
        // A first visit leaves what the board writes by itself.
        let mut game = rig(&clock, open(), None);
        coin(&mut game, true);
        game.run(2);
        game.driver.close_saves(false).unwrap();
        drop(game);
        if row_name(&start) == "naomi_diag" {
            fs::write(start.file(&folder.0, EEPROM), [0x3c; 128]).unwrap();
            fs::write(start.file(&folder.0, MIE_EEPROM), [0xc3; 128]).unwrap();
        }

        let mut game = rig(&clock, open(), None);
        let (movie, end) = session(&mut game, false, true);
        game.driver.close_saves(false).unwrap();
        drop(game);
        let bytes = movie.encode().unwrap();
        let path = folder.0.to_str().unwrap().as_bytes();
        assert!(!bytes.windows(path.len()).any(|part| part == path));
        let row = row(&movie);
        let roles: Vec<_> = row.durable.iter().map(|image| image.role.clone()).collect();
        assert!(!roles.is_empty(), "{}", row.name);
        kinds.push((row.name.clone(), roles.len()));

        // The player has other saves by now.
        if row.name == "test_board" {
            fs::write(start.file(&folder.0, NVRAM), [0x11; 256]).unwrap();
        }
        let before = files(&folder.0);
        let saves = Some(folder.0.as_path());
        let mut rebuilt = start.rebuild(&movie, saves).unwrap();
        assert!(rebuilt.take_save_store().is_none());
        assert_eq!(played(&movie, rebuilt), (REPRODUCED, end), "{}", row.name);
        assert_eq!(files(&folder.0), before);

        // Closed half way, after an error and refused before the start.
        let mut player = rig(&clock, start.rebuild(&movie, saves).unwrap(), None);
        player.play(&movie).unwrap();
        player.run(2);
        player.driver.close_saves(false).unwrap();
        drop(player);
        assert_eq!(files(&folder.0), before);
        let mut other = movie.clone();
        other.anchors[1].seats[0].as_mut().unwrap().state ^= 1;
        let (event, _) = played(&other, start.rebuild(&other, saves).unwrap());
        assert!(matches!(event, MovieEvent::Diverged(_)), "{event:?}");
        let Manifest::Bound { seats, .. } = &mut other.manifest else {
            unreachable!()
        };
        seats[0].consoles[0].durable[0].bytes[0] ^= 1;
        let error = start.rebuild(&other, saves).err().unwrap();
        assert!(error.to_string().contains("save"), "{error}");
        assert_eq!(files(&folder.0), before);

        // A session that owns the files of the player takes no movie.
        let mut live = rig(&clock, open(), None);
        assert_eq!(refusal(live.play(&movie)), MovieRefusal::Saves);
    }
    let counts: Vec<_> = kinds.iter().map(|(name, n)| (name.as_str(), *n)).collect();
    assert_eq!(
        counts,
        [
            ("test_board", 1),
            ("cps3_test", 3),
            ("naomi_diag", 2),
            ("aw_diag", 2)
        ]
    );
}

fn row_name(start: &Start) -> String {
    let clock = VirtualClock::default();
    let mut game = rig(&clock, start.boot(None).unwrap(), None);
    record(&mut game, false);
    row(&game.stop()).name.clone()
}

/// The changes of the flash memory are then the game itself.
#[test]
fn an_installed_disc_set_is_bound_by_digest_and_comes_from_the_player() {
    let clock = VirtualClock::default();
    let start = cps3_disc();
    let folder = Scratch::new();
    start.install(&folder.0, 0xa7);
    let console = start.boot(Some(folder.0.clone().into())).unwrap();
    let mut game = rig(&clock, console, None);
    let installed = game.driver.session.saves().unwrap();
    let installed = installed.image(CPS3_SIMMS).unwrap().to_vec();
    assert_eq!(installed[installed.len() - 64..], [0xa7; 64]);
    let (movie, end) = session(&mut game, false, true);
    game.driver.close_saves(false).unwrap();
    drop(game);

    let row = row(&movie);
    let roles: Vec<_> = row.media.iter().map(|medium| &*medium.role).collect();
    assert_eq!(roles, ["set", "disc", "cps3-simms"]);
    assert_eq!(row.media[2].size, installed.len() as u64);
    assert!(row.durable.iter().all(|image| image.role != "cps3-simms"));
    let bytes = movie.encode().unwrap();
    assert!(!bytes.windows(64).any(|part| part == [0xa7; 64]));

    let before = files(&folder.0);
    let rebuilt = start.rebuild(&movie, Some(&folder.0)).unwrap();
    assert_eq!(played(&movie, rebuilt), (REPRODUCED, end));
    assert_eq!(files(&folder.0), before);

    let other = Scratch::new();
    let refused = |saves| start.rebuild(&movie, saves).err().unwrap().to_string();
    for saves in [None, Some(other.0.as_path())] {
        let said = refused(saves);
        assert!(said.contains("is not installed"), "{said}");
    }
    assert!(files(&other.0).is_empty());
    start.install(&other.0, 0x7a);
    let said = refused(Some(other.0.as_path()));
    assert!(said.contains("another installation"), "{said}");
}

#[test]
fn an_arcade_movie_names_its_set_to_another_one() {
    let clock = VirtualClock::default();
    let holo = synthetic_system32("holo");
    let mut game = rig(&clock, holo.boot(None).unwrap(), None);
    let (movie, _) = session(&mut game, false, true);
    let other = synthetic_system32("spidman");
    let said = other.rebuild(&movie, None).err().unwrap().to_string();
    assert_eq!(
        said,
        "the movie is of the set holo, and this one is spidman"
    );
    // The player started the other set by hand.
    let mut live = rig(&clock, other.boot(None).unwrap(), None);
    assert_eq!(
        refusal(live.play(&movie)),
        MovieRefusal::Mismatch(Mismatch::Consoles)
    );
}

/// The clock chips of these boards start at the same time on every host.
#[test]
fn no_arcade_board_takes_the_date_of_the_host() {
    for start in from_any_state().into_iter().chain(from_power_on()) {
        let [first, second] = [0, 1_800_000_000].map(|utc| {
            let mut start = start.clone();
            start.set_clock(ClockChoice::Host(HostInstant {
                utc,
                offset_seconds: 0,
            }));
            let clock = VirtualClock::default();
            let mut game = rig(&clock, start.boot(None).unwrap(), None);
            game.run(2);
            game.driver.session.state_hash().unwrap()
        });
        assert_eq!(first, second);
    }
}
