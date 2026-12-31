// SPDX-License-Identifier: MPL-2.0
//! Movies recorded and played from the desktop (ADR-0042 §2.10).
use top_content::Family;
use top_host_api::{ExecutionProfile::Play, ExecutionReport};
use top_runtime::movie::{MovieMode, MovieStart};
use top_ui::shell::MovieOffer;

use super::*;
use crate::launch::{mars_fixture, neogeo, neogeo_fixture};

/// The machine has answered every movie command.
fn answered(app: &mut Desktop) {
    deliver_until(app, "the answer to a movie command", |app| {
        let game = app.game.as_ref().unwrap();
        !(game.pending.values()).any(|pending| matches!(pending, Pending::Movie))
    });
    barrier(app);
}

fn mode(app: &mut Desktop) -> Option<MovieMode> {
    let status = game(app).core.runtime.status();
    status.movie.map(|movie| movie.mode)
}

fn run_fields(app: &mut Desktop, fields: usize) {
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
        _ => healthy_cartridge(family).unwrap(),
    };
    app.open(&write(dir, &name, &bytes)).unwrap();
    barrier(app);
}

/// End the recording and read the file that the notice offers.
fn saved(app: &mut Desktop) -> top_runtime::movie::BenchMovie {
    app.toggle_movie().unwrap();
    deliver_until(app, "the saved movie", |app| app.copy_path.is_some());
    barrier(app);
    let path = app.screenshot_file.clone().unwrap();
    assert_eq!(app.copy_path, Some(path.display().to_string()));
    assert_eq!(path.extension().unwrap(), "topmovie");
    *movies::read_movie(&path).unwrap()
}

/// The game starts again and is recorded, so it has not run when the movie
/// begins. The file then plays to its end.
fn records_from_power_on_and_plays(app: &mut Desktop, what: &str) {
    let before = game(app).id;
    app.record_movie_from_start().unwrap();
    answered(app);
    assert_ne!(game(app).id, before, "{what}");
    assert_eq!(mode(app), Some(MovieMode::Recording), "{what}");
    run_fields(app, 3);
    let movie = saved(app);
    assert!(matches!(movie.start, MovieStart::PowerOn { .. }), "{what}");

    app.play_movie(movie).unwrap();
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
        Family::PcEngine,
        Family::SuperGrafx,
        Family::Snes,
        Family::NeoGeo,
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
    open(&mut app, &scratch.0, Family::Nes);
    let running = game(&mut app);
    // A family that learns to record moves this test to another one.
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
    let lighter = Some(MovieOffer::LighterExecution);
    assert_eq!(movies::record_offer(running), lighter);
    assert_eq!(movies::start_offer(running), lighter);
    assert!(!movies::can_play(running));
    app.close().unwrap();
}
