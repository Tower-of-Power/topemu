// SPDX-License-Identifier: MPL-2.0
//! Movies recorded and played from the desktop (ADR-0042 §2.10).
use sha2::{Digest as _, Sha256};
use top_content::Family;
use top_host_api::{
    DeviceInput, DevicePath, ExecutionIdentity, ExecutionProfile::Play, ExecutionReport, HostEvent,
    HostEventKind,
};
use top_runtime::{
    Reply,
    movie::{MovieMode, MovieStart, Record, recorded_profile},
};
use top_ui::shell::MovieOffer;

use super::*;
use crate::launch::{jag, mars_fixture, neogeo, neogeo_fixture};

/// The machine has answered every movie command.
pub(super) fn answered(app: &mut Desktop) {
    deliver_until(app, "the answer to a movie command", |app| {
        let game = app.game.as_ref().unwrap();
        !(game.pending.values()).any(|pending| matches!(pending, Pending::Movie))
    });
    barrier(app);
}

pub(super) fn mode(app: &mut Desktop) -> Option<MovieMode> {
    let status = game(app).core.runtime.status();
    status.movie.map(|movie| movie.mode)
}

pub(super) fn run_fields(app: &mut Desktop, fields: usize) {
    let core = &mut game(app).core;
    command(core, Command::Pause);
    for _ in 0..fields {
        command(core, Command::RunField);
    }
}

fn open(app: &mut Desktop, dir: &Path, family: Family) {
    let (name, bytes) = match family {
        // The code of both runs on the boot ROMs of a fixture.
        Family::S32x => ("a.32x".into(), mars_fixture::cartridge()),
        Family::NeoGeo => ("a.neo".into(), neogeo_fixture::cartridge()),
        Family::NeoGeoPocket | Family::NeoGeoPocketColor => {
            let (name, mut bytes) = healthy_cartridge(family).unwrap();
            bytes[0x40..0x42].copy_from_slice(&[0x68, 0xfe]); // JR to itself
            (name, bytes)
        }
        _ => healthy_cartridge(family).unwrap(),
    };
    app.open(&write(dir, &name, &bytes)).unwrap();
    barrier(app);
}

/// End the recording and read the file that the notice offers.
pub(super) fn saved(app: &mut Desktop) -> top_runtime::movie::BenchMovie {
    // The notice of an earlier movie may still be up.
    app.copy_path = None;
    app.toggle_movie().unwrap();
    deliver_until(app, "the saved movie", |app| app.copy_path.is_some());
    barrier(app);
    let path = app.screenshot_file.clone().unwrap();
    assert_eq!(app.copy_path, Some(path.display().to_string()));
    assert_eq!(path.extension().unwrap(), "topmovie");
    *movies::read_movie(&path).unwrap()
}

/// The movie holds one change to the second side and no other input. The fields
/// that ran meanwhile put the pads in the log too.
pub(super) fn assert_side_change(movie: &top_runtime::movie::BenchMovie) {
    let changes: Vec<_> = (movie.log.records().iter())
        .filter_map(|record| match record {
            Record::Input { event, .. } => Some(event.kind.clone()),
            _ => None,
        })
        .filter(|kind| !matches!(kind, HostEventKind::Pad { .. }))
        .collect();
    assert_eq!(
        changes,
        [
            HostEventKind::DiscEjected(true),
            HostEventKind::DiscIndex(1),
            HostEventKind::DiscEjected(false),
        ]
    );
}

/// The game starts again and is recorded, so it has not run when the movie
/// begins. The file then plays to its end.
fn records_from_power_on_and_plays(app: &mut Desktop, what: &str) {
    let movie = records_from_power_on(app, what, |_| {});
    plays(app, movie, what);
}

fn records_from_power_on(
    app: &mut Desktop,
    what: &str,
    during: impl FnOnce(&mut Desktop),
) -> top_runtime::movie::BenchMovie {
    let before = game(app).id;
    app.record_movie_from_start().unwrap();
    answered(app);
    assert_ne!(game(app).id, before, "{what}");
    assert_eq!(mode(app), Some(MovieMode::Recording), "{what}");
    during(app);
    run_fields(app, 3);
    let movie = saved(app);
    assert!(matches!(movie.start, MovieStart::PowerOn { .. }), "{what}");
    movie
}

/// The file plays to its end on the machine that it was recorded on.
fn plays(app: &mut Desktop, movie: top_runtime::movie::BenchMovie, what: &str) {
    app.play_movie(movie).unwrap();
    reproduces(app, what);
}

/// The movie that has just been started ends as it was recorded.
pub(super) fn reproduces(app: &mut Desktop, what: &str) {
    let gone_on = top_i18n::t!("shell-notice-movie-go-on");
    deliver_until(app, "the end of the movie", |app| {
        let ended = |(said, _): &(String, f64)| said.contains(&gone_on);
        app.dialog.is_some() || app.notice.as_ref().is_some_and(ended)
    });
    let said = app.notice.take().unwrap().0;
    assert!(
        said.contains(&top_i18n::t!("shell-notice-movie-reproduced")),
        "{what}: {said}"
    );
}

#[test]
fn a_game_records_from_power_on_or_from_here_and_plays_the_file() {
    for family in [
        Family::MegaDrive,
        Family::S32x,
        Family::MasterSystem,
        Family::GameGear,
        Family::Atari2600,
        Family::GameBoy,
        Family::GameBoyColor,
        Family::GameBoyAdvance,
        Family::Nes,
        Family::PcEngine,
        Family::SuperGrafx,
        Family::Snes,
        Family::NeoGeo,
        Family::NeoGeoPocket,
        Family::NeoGeoPocketColor,
    ] {
        let scratch = Scratch::new("movie-families");
        let config = scratch.0.join("config");
        if family == Family::S32x {
            fs::create_dir(&config).unwrap();
            mars_fixture::install(&config);
        }
        if family == Family::NeoGeo {
            neogeo_fixture::install(&config);
        }
        let mut app = desktop(&config);
        // The Neo Geo Pocket needs no BIOS file with the built-in one.
        let options = &mut app.config.settings.options;
        options.insert("ngp.hle_bios".into(), "on".into());
        open(&mut app, &scratch.0, family);
        let running = game(&mut app);
        assert!(movies::can_record(running), "{family:?}");
        assert_eq!(movies::start_offer(running), Some(MovieOffer::Ready));
        assert!(movies::can_play(running), "{family:?}");
        run_fields(&mut app, 2);

        app.toggle_movie().unwrap();
        answered(&mut app);
        assert_eq!(mode(&mut app), Some(MovieMode::Recording), "{family:?}");
        run_fields(&mut app, 2);
        assert!(matches!(saved(&mut app).start, MovieStart::Cut(_)));

        records_from_power_on_and_plays(&mut app, &format!("{family:?}"));
        app.close().unwrap();
    }
}

/// No Jaguar starts without its wave ROM, which no test may hold, so these
/// games are staged on a blank one.
#[test]
fn a_jaguar_cartridge_plays_on_the_console_of_the_movie() {
    let scratch = Scratch::new("movie-jaguar");
    let mut app = desktop(&scratch.0.join("config"));
    let rom = write(&scratch.0, "a.j64", &jag::tests::authored_cartridge());
    let stage = |app: &Desktop| {
        let staged = jag::tests::stage_authored(&app.config.settings, &app.folders, &rom);
        staged.unwrap_or_else(|refusal| panic!("{}", refusal.problem.summary))
    };
    let staged = stage(&app);
    app.finish_open(Ok(staged)).unwrap();
    barrier(&mut app);
    let running = game(&mut app);
    assert!(movies::can_record(running));
    assert_eq!(movies::start_offer(running), Some(MovieOffer::Ready));
    assert!(movies::can_play(running));
    run_fields(&mut app, 2);
    app.toggle_movie().unwrap();
    answered(&mut app);
    run_fields(&mut app, 2);
    let here = saved(&mut app);
    assert!(matches!(here.start, MovieStart::Cut(_)));

    let mut staged = stage(&app);
    staged.record_from_start();
    app.start_with_movie(staged, None).unwrap();
    answered(&mut app);
    assert_eq!(mode(&mut app), Some(MovieMode::Recording));
    run_fields(&mut app, 3);
    let start = saved(&mut app);
    assert!(matches!(start.start, MovieStart::PowerOn { .. }));

    // The devices and the options are the movie's and not the player's.
    let options = &mut app.config.settings.options;
    options.insert(jag::PORTS[1].into(), "tap".into());
    options.insert("jag_clock_scale".into(), "5/4".into());
    for (what, movie) in [("from here", here), ("from power-on", start.clone())] {
        let mut staged = stage(&app);
        let folders = &app.folders;
        staged
            .set_movie(movie, &app.config.settings, folders)
            .unwrap();
        assert_eq!(staged.jag_boot_fallback(), None, "{what}");
        app.start_with_movie(staged, None).unwrap();
        reproduces(&mut app, what);
    }

    // The console of the other standard is not the movie's, and there is no
    // wave ROM to build that one from.
    let options = &mut app.config.settings.options;
    options.insert("jag_region".into(), "pal".into());
    let mut staged = stage(&app);
    let refused = staged.set_movie(start, &app.config.settings, &app.folders);
    let text = refused.unwrap_err().to_string();
    assert!(text.contains("58117e11fd6478c521fbd3fdbe157f39567552f0"));
    app.close().unwrap();
}

/// The name of a file decides how the desktop fits it, and the movie wins.
#[test]
fn a_jaguar_file_without_a_boot_header_plays_under_another_name() {
    let scratch = Scratch::new("movie-jaguar-name");
    let mut app = desktop(&scratch.0.join("config"));
    let program = &jag::tests::authored_cartridge()[0x2000..];
    let stage = |app: &Desktop, name| {
        let path = write(&scratch.0, name, program);
        let staged = jag::tests::stage_authored(&app.config.settings, &app.folders, &path);
        staged.unwrap_or_else(|refusal| panic!("{}", refusal.problem.summary))
    };
    let mut staged = stage(&app, "a.rom");
    staged.record_from_start();
    app.start_with_movie(staged, None).unwrap();
    answered(&mut app);
    run_fields(&mut app, 2);
    let movie = saved(&mut app);

    let mut staged = stage(&app, "a.j64");
    let folders = &app.folders;
    staged
        .set_movie(movie, &app.config.settings, folders)
        .unwrap();
    app.start_with_movie(staged, None).unwrap();
    reproduces(&mut app, "another name");
    app.close().unwrap();
}

pub(super) fn disc_state(app: &mut Desktop) -> (bool, u32, u32) {
    let tray = game(app).core.runtime.status().cd_tray;
    tray.expect("a drive").state()
}

fn backup_ram(app: &mut Desktop) -> Vec<u8> {
    let Reply::State(bytes) = command(&mut game(app).core, Command::ExportCdBram) else {
        panic!("backup RAM reply");
    };
    bytes
}

/// The movie has the tray and the disc. The playback starts from the movie's
/// backup RAM and leaves the player's as it is.
#[test]
fn a_disc_records_its_tray_and_plays_without_the_players_backup_ram() {
    for x32cd in [false, true] {
        let what = if x32cd { "32X CD" } else { "Mega CD" };
        let scratch = Scratch::new("movie-discs");
        let config = scratch.0.join("config");
        let mut app = desktop(&config);
        crate::launch::no_disc_tests::x32cd_bios(&mut app.config.settings, &scratch.0);
        crate::disc_target::tests::cue(&scratch.0, "First", x32cd);
        let (_, second) = crate::disc_target::tests::cue(&scratch.0, "Second", false);
        let mut track = fs::read(&second).unwrap();
        track[0x400] = 1;
        fs::write(&second, track).unwrap();
        let set = write(&scratch.0, "Set.m3u", b"First.cue\nSecond.cue\n");
        app.open(&set).unwrap();
        barrier(&mut app);
        assert!(app.dialog.is_none(), "{what}");
        assert_eq!(game(&mut app).cd.as_ref().unwrap().x32cd, x32cd);
        assert!(movies::can_record(game(&mut app)), "{what}");
        assert!(movies::can_play(game(&mut app)), "{what}");

        let movie = records_from_power_on(&mut app, what, |app| {
            run_fields(app, 1);
            app.game_command(ShellCommand::CdTray(true)).unwrap();
            app.game_command(ShellCommand::CdDisc(1)).unwrap();
            run_fields(app, 1);
            app.game_command(ShellCommand::CdTray(false)).unwrap();
        });
        assert_eq!(disc_state(&mut app), (false, 2, 1), "{what}");

        let players = vec![42; top_core::CD_BRAM_LEN];
        let import = Command::ImportCdBram(players.clone());
        command(&mut game(&mut app).core, import);
        plays(&mut app, movie, what);
        assert_eq!(disc_state(&mut app), (false, 2, 1), "{what}");
        assert_eq!(game(&mut app).cd.as_ref().unwrap().x32cd, x32cd);
        assert_ne!(backup_ram(&mut app)[1..], players[1..], "{what}");
        app.close().unwrap();
        let file = config.join("Saves/mega-cd-usa.brm");
        assert_eq!(fs::read(file).unwrap(), players, "{what}");
    }
}

/// The game's own file does not name the disc beside it.
#[test]
fn a_cartridge_starts_again_with_the_disc_beside_it() {
    let scratch = Scratch::new("movie-companion");
    let mut app = desktop(&scratch.0.join("config"));
    let rom = write(&scratch.0, "Concert.md", &synthetic_cartridge());
    write(&scratch.0, "Concert.cue", CUE);
    write(&scratch.0, "track.bin", &[7; 2352]);
    stand_in(&mut app, &scratch.0);
    app.open(&rom).unwrap();
    finish_import(&mut app);
    barrier(&mut app);
    assert!(game(&mut app).cd.is_some());
    let media = game(&mut app).core.media;
    assert!(media.is_some());

    records_from_power_on_and_plays(&mut app, "companion disc");
    let running = game(&mut app);
    assert!(running.cd.is_some() && running.companion.is_some());
    assert_eq!(running.core.media, media);
    app.close().unwrap();
}

/// No single file gives a cabinet of several games again.
#[test]
fn a_saved_neo_geo_cabinet_starts_again_for_a_movie() {
    let scratch = Scratch::new("movie-cabinet");
    let config = scratch.0.join("config");
    neogeo_fixture::install(&config);
    let mut app = desktop(&config);
    let file = write(&scratch.0, "a.neo", &neogeo_fixture::cartridge());
    let slot = Some(file.display().to_string());
    let cabinet = neogeo::SavedCabinet {
        id: [7; 16],
        name: "Cabinet".into(),
        variant: "mv-2f".into(),
        slots: vec![slot.clone(), slot],
    };
    let cabinets = std::slice::from_ref(&cabinet);
    neogeo::save_cabinets(&app.neogeo_store_dir(), cabinets).unwrap();
    app.open_neogeo_cabinet(&cabinet).unwrap();
    barrier(&mut app);
    let key = game(&mut app).key.clone();
    records_from_power_on_and_plays(&mut app, "cabinet");
    assert_eq!(game(&mut app).key, key);
    app.close().unwrap();
}

#[test]
fn a_notice_after_the_saved_movie_offers_no_file() {
    let scratch = Scratch::new("movie-notice");
    let mut app = desktop(&scratch.0.join("config"));
    open(&mut app, &scratch.0, Family::MegaDrive);
    app.toggle_movie().unwrap();
    answered(&mut app);
    run_fields(&mut app, 1);
    saved(&mut app);
    app.notify("another".into(), 1.);
    assert_eq!(app.copy_path, None);
    assert_eq!(app.screenshot_file, None);
    app.close().unwrap();
}

#[test]
fn what_keeps_a_game_from_a_movie_is_named() {
    let scratch = Scratch::new("movie-offers");
    let mut app = desktop(&scratch.0.join("config"));
    open(&mut app, &scratch.0, Family::VirtualBoy);
    let running = game(&mut app);
    // A family that learns to record moves this test to another one, which has
    // to start without firmware.
    assert_eq!(movies::record_offer(running), Some(MovieOffer::NotHere));
    assert_eq!(movies::start_offer(running), None);
    assert!(!movies::can_play(running));
    let id = running.id;
    app.toggle_movie().unwrap();
    app.record_movie_from_start().unwrap();
    assert!(game(&mut app).pending.is_empty());
    assert_eq!(game(&mut app).id, id);

    open(&mut app, &scratch.0, Family::MegaDrive);
    let running = game(&mut app);
    // A patched image is not in the game's file.
    running.patched = Some(std::sync::Arc::default());
    assert_eq!(movies::record_offer(running), Some(MovieOffer::Ready));
    assert_eq!(movies::start_offer(running), Some(MovieOffer::NoRestart));
    assert!(!movies::can_play(running));
    running.patched = None;
    running.no_disc = true;
    assert_eq!(movies::record_offer(running), None);
    assert_eq!(movies::start_offer(running), None);
    assert!(!movies::can_play(running));
    running.no_disc = false;
    running.core.execution = Some(ExecutionReport {
        selected: Play,
        ..ExecutionReport::EXACT
    });
    // Balanced on the timeline of Accurate.
    let ready = Some(MovieOffer::Ready);
    assert_eq!(movies::record_offer(running), ready);
    assert_eq!(movies::start_offer(running), ready);
    assert!(movies::can_play(running));
    running.core.execution = Some(ExecutionReport {
        selected: Play,
        identity: ExecutionIdentity::Scheduled {
            tag: "play",
            version: 1,
            parameters: Vec::new(),
            data: Vec::new(),
        },
    });
    let lighter = Some(MovieOffer::LighterExecution);
    assert_eq!(movies::record_offer(running), lighter);
    assert_eq!(movies::start_offer(running), lighter);
    assert!(!movies::can_play(running));
    app.close().unwrap();
}

/// The files of the player's saves, each with its digest.
fn saves(config: &Path) -> Vec<(PathBuf, Vec<u8>)> {
    let mut files: Vec<_> = fs::read_dir(config.join("Saves"))
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .filter(|path| path.is_file())
        .map(|path| {
            let bytes = fs::read(&path).unwrap();
            (path, Sha256::digest(bytes).to_vec())
        })
        .collect();
    files.sort_unstable();
    files
}

/// Balanced is chosen for the system. The first board has Accurate alone.
fn arcade(config: &Path, set: &Path) -> Desktop {
    let mut app = desktop(config);
    let options = &mut app.config.settings.options;
    options.insert("execution_profile.arcade".into(), "play".into());
    app.open(set).unwrap();
    barrier(&mut app);
    app
}

#[test]
fn an_arcade_board_records_and_replays_without_a_write_to_the_players_saves() {
    use top_content::arcade::{CPS3_MARKER, MARKER};

    for (marker, profile, label) in [
        (MARKER, "exact", "execution-exact"),
        (CPS3_MARKER, "play", "execution-play"),
    ] {
        let scratch = Scratch::new("movie-arcade");
        let config = scratch.0.join("config");
        let set = write(&scratch.0, "board.arc", marker);
        let mut app = arcade(&config, &set);
        let running = game(&mut app);
        assert!(movies::can_record(running), "{profile}");
        assert_eq!(movies::start_offer(running), Some(MovieOffer::Ready));
        assert!(movies::can_play(running), "{profile}");
        let movie = records_from_power_on(&mut app, profile, |app| {
            let kind = HostEventKind::Device {
                path: DevicePath::CONSOLE,
                input: DeviceInput {
                    actions: 1,
                    ..DeviceInput::default()
                },
            };
            let coin = HostEvent { at: None, kind };
            command(&mut game(app).core, Command::Input(coin));
            run_fields(app, 20);
        });
        assert_eq!(recorded_profile(&movie), Some(profile));
        app.close().unwrap();

        // The game leaves its own saves before the movie starts.
        let mut app = arcade(&config, &set);
        app.play_movie(movie.clone()).unwrap();
        answered(&mut app);
        let before = saves(&config);
        assert!(!before.is_empty(), "{profile}");
        reproduces(&mut app, profile);

        let mut other = movie.clone();
        let mark = other.anchors.last_mut().unwrap().seats[0].as_mut();
        mark.unwrap().state ^= 1;
        app.play_movie(other).unwrap();
        deliver_until(&mut app, "the difference", |app| app.dialog.is_some());
        let lines = app.dialog.take().unwrap().lines;
        let label = top_i18n::t!(label);
        assert!(lines[2].contains(&label), "{profile}: {lines:?}");
        assert_eq!(saves(&config), before, "{profile}");

        // Closed on the way.
        app.play_movie(movie).unwrap();
        run_fields(&mut app, 1);
        app.close().unwrap();
        assert_eq!(saves(&config), before, "{profile}");
    }
}

/// The program of this board writes its flash memory, which holds data of the
/// game on every other CPS-3.
#[test]
fn a_recording_from_here_that_would_hold_game_data_says_why() {
    let scratch = Scratch::new("movie-arcade-data");
    let config = scratch.0.join("config");
    let set = write(&scratch.0, "board.arc", top_content::arcade::CPS3_MARKER);
    let mut app = arcade(&config, &set);
    run_fields(&mut app, 3);
    app.notice = None;
    app.toggle_movie().unwrap();
    answered(&mut app);
    let (said, _) = app.notice.take().unwrap();
    assert!(said.contains("record from power-on"), "{said}");
    assert_eq!(mode(&mut app), None);
    records_from_power_on_and_plays(&mut app, "after the refusal");
    app.close().unwrap();
}
