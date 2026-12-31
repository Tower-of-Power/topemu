// SPDX-License-Identifier: MPL-2.0
//! Movies of the Neo Geo Pocket, replayed on the console that the manifest
//! describes (ADR-0042 §2.13). The BIOS and the cartridges are of this project.
use std::{fs, num::NonZeroU8, path::Path};

use top_core::ngp::Model;
use top_host_api::{
    DevicePath,
    clock::{CivilTime, ClockAct, ClockChoice},
};
use top_session::{NgpBoot, NgpSession};
use top_workbench::SeatManifest;

use super::{
    a2600::state,
    mcd::{boot, edited, first_difference, saves},
    *,
};
use crate::{
    ConsoleOff, NgpDesktop, NgpLaunch,
    launch::ngp::{
        BIOS, CARTRIDGE, FLASH, HLE_BIOS, MODEL, NgpMedia, PROFILE, RTC, RTC_BACKUP,
        ReplayLaunchError, from_manifest, from_movie, movie_bios,
    },
    ngp_desktop::{self, FIXED_CLOCK},
};

/// Folds the keys into work RAM for ever. It runs at any address.
const READER: [u8; 23] = [
    0x32, 0x00, 0x00, // LD DE,0
    0xf1, 0x6f, 0x00, 0x00, 0x4e, // loop: LD (006Fh),4Eh: the watchdog
    0xc1, 0xb0, 0x00, 0x21, // LD A,(00B0h)
    0xda, 0xe8, 0x01, // RLC 1,DE
    0xc9, 0x85, // ADD E,A
    0xf1, 0x00, 0x40, 0x52, // LD (4000h),DE
    0x68, 0xec, // JR loop
];

/// What the cartridges below find at `$FF0200`.
#[derive(Clone, Copy)]
enum Routine {
    /// Programs `$42` at `$210010` of the cartridge and goes on as [`READER`].
    /// The CPU never fetches from the chip that it commands.
    Save,
    /// Switches the console off.
    Shutdown,
}

/// `LD (address),value` with an address of 16 bits.
fn store(address: u16, value: u8) -> [u8; 5] {
    let [low, high] = address.to_le_bytes();
    [0xf1, low, high, 0, value]
}

/// A reset stub that starts the cartridge. Every other vector returns.
fn stub(routine: Routine) -> Vec<u8> {
    let mut bios = vec![0xff; 0x1_0000];
    let reset = [
        6, 7, 0x47, 0, 0x6c, 0, 0, 0x08, 0x3c, 0x20, 0x08, 0x3d, 0xff, 0x08, 0x3e, 0x80, 0x08,
        0x3f, 0x7f, 0x08, 0x5c, 0xff, 0x08, 0x5d, 0xff, 0x08, 0x68, 0x17, 0x08, 0x69, 0x17, 0x08,
        0x6a, 0x10, 0xf1, 0, 0x40, 0, 0, 0xe2, 0x1c, 0, 0x20, 0x20, 0xb0, 0xd8,
    ];
    bios[..reset.len()].copy_from_slice(&reset);
    for vector in bios[0xff00..].chunks_exact_mut(4) {
        vector.copy_from_slice(&[0, 3, 0xff, 0]);
    }
    bios[0xff00..0xff04].copy_from_slice(&[0, 0, 0xff, 0]);
    bios[0x300] = 0x07; // RETI
    let mut code = Vec::new();
    match routine {
        Routine::Save => {
            for (address, value) in [
                (0x20_5555_u32, 0xaa),
                (0x20_2aaa, 0x55),
                (0x20_5555, 0xa0),
                (0x21_0010, 0x42),
            ] {
                let [low, middle, high, _] = address.to_le_bytes();
                code.extend([0xf2, low, middle, high, 0, value]);
            }
            code.extend(READER);
        }
        Routine::Shutdown => {
            for (address, value) in [(0x6e, 4), (0x6f, 0xb1), (0xb6, 0x05), (0xb6, 0x50)] {
                code.extend(store(address, value));
            }
            code.extend([0x05, 0x68, 0xfe]); // HALT; JR to itself
        }
    }
    bios[0x200..0x200 + code.len()].copy_from_slice(&code);
    bios
}

fn cart(program: &[u8]) -> Vec<u8> {
    let mut cart = vec![0xff; 0x8_0000];
    cart[..64].fill(0);
    cart[..28].copy_from_slice(b" LICENSED BY SNK CORPORATION");
    cart[28..32].copy_from_slice(&0x20_0040u32.to_le_bytes());
    cart[35] = 0x10;
    cart[36..48].copy_from_slice(b"TOPEMU MOVIE");
    cart[64..64 + program.len()].copy_from_slice(program);
    cart
}

/// A cartridge that depends on when each key was held.
pub(super) fn reader() -> Vec<u8> {
    cart(&READER)
}

/// A cartridge that runs the [`Routine`] of the BIOS.
fn caller() -> Vec<u8> {
    cart(&[0x1b, 0x00, 0x02, 0xff]) // JP FF0200h
}

fn open(model: Model, bios: Option<&[u8]>, image: &[u8], clock: ClockChoice) -> NgpDesktop {
    let session = NgpSession::boot(NgpBoot {
        model,
        bios: bios.map(Into::into),
        cartridge: Some(ngp_desktop::cartridge(image.to_vec())),
        clock,
        loaded: None,
        factory: false,
        instance: NonZeroU64::MIN,
    })
    .unwrap();
    NgpDesktop::new(session, None)
}

/// A console with the built-in HLE BIOS, which needs no file.
pub(super) fn console(image: &[u8]) -> NgpDesktop {
    open(Model::Ngpc, None, image, FIXED_CLOCK)
}

fn stubbed(routine: Routine, image: &[u8]) -> NgpDesktop {
    open(Model::Ngpc, Some(&stub(routine)), image, FIXED_CLOCK)
}

fn media(image: &[u8], bios: Option<&[u8]>) -> NgpMedia {
    NgpMedia {
        image: image.to_vec(),
        bios: bios.map(Into::into),
    }
}

fn row(movie: &BenchMovie) -> SeatManifest {
    let Manifest::Bound { seats, .. } = &movie.manifest else {
        panic!("a recorded movie has a bound manifest");
    };
    seats[0].clone()
}

fn mismatch(result: Result<NgpDesktop, ReplayLaunchError>) -> Mismatch {
    match result.err() {
        Some(ReplayLaunchError::Mismatch(mismatch)) => mismatch,
        other => panic!("expected a mismatch, got {other:?}"),
    }
}

/// Play `movie` on a console from its manifest.
fn replay(movie: &BenchMovie, media: NgpMedia, lead: u8) -> (MovieEvent, (Time, u64)) {
    let movie = BenchMovie::decode(&movie.encode().unwrap()).unwrap();
    let mut desktop = from_movie(&movie, media).unwrap();
    desktop.set_run_ahead(NonZeroU8::new(lead));
    let clock = VirtualClock::default();
    let mut player = rig(&clock, desktop, None);
    player.play(&movie).unwrap();
    (player.paused_by(), state(&mut player))
}

fn send(rig: &mut Rig<'_>, kind: HostEventKind) {
    let event = HostEvent { at: None, kind };
    rig.driver.command(Command::Input(event)).unwrap();
}

/// The records of `movie` without the one at `dropped`, each at its own turn.
fn without(movie: &BenchMovie, dropped: usize) -> Vec<(usize, u64)> {
    let records = movie.log.records().iter().enumerate();
    records
        .filter(|(index, _)| *index != dropped)
        .map(|(index, record)| (index, record.turn()))
        .collect()
}

#[test]
fn keys_the_clock_and_the_power_button_replay_with_run_ahead() {
    let (rom, bios) = (reader(), stub(Routine::Save));
    let clock = VirtualClock::default();
    let mut recorder = rig(&clock, stubbed(Routine::Save, &rom), None);
    recorder.record();
    recorder.pad(&[Button::Left]);
    recorder.run(1);
    // Inside the field.
    let cut = recorder.driver.session.cut();
    let mut timed = pad(&[Button::Up]);
    timed.at = Some(Time::ngp(cut.edge + 100_000));
    recorder.driver.command(Command::Input(timed)).unwrap();
    recorder.run(1);
    let next_day = CivilTime::new(CivilTime::Y2000.seconds() + 86_400).unwrap();
    for act in [ClockAct::Set(next_day), ClockAct::Advance(90)] {
        let path = DevicePath::CONSOLE;
        send(&mut recorder, HostEventKind::Clock { path, act });
    }
    recorder.run(1);
    let (key, value) = (top_session::NGP_POWER_KEY.into(), "press".into());
    send(&mut recorder, HostEventKind::Option { key, value });
    recorder.run(1);
    recorder.pad(&[]);
    recorder.run(2);
    let end = state(&mut recorder);
    let movie = recorder.stop();
    assert_eq!((movie.end, movie.log.records().len()), (6, 6));

    let files = || media(&rom, Some(&bios));
    for lead in [0, 2] {
        assert_eq!(replay(&movie, files(), lead), (REPRODUCED, end));
    }
    for dropped in 0..6 {
        let mutant = edited(&movie, &without(&movie, dropped));
        let (event, _) = replay(&mutant, files(), 0);
        assert_eq!(first_difference(&event), 6, "{dropped}");
    }
    let mut late = without(&movie, 5);
    late.push((5, 5));
    let (event, _) = replay(&edited(&movie, &late), files(), 0);
    assert_eq!(first_difference(&event), 6);
}

#[test]
fn a_movie_from_here_goes_back_by_rewind_and_by_state() {
    let rom = reader();
    let clock = VirtualClock::default();
    let mut recorder = rig(&clock, console(&rom), None);
    recorder.pad(&[Button::Right]);
    recorder.run(3);
    let system = "test".into();
    let start = MovieCommand::RecordFromHere { system };
    recorder.movie(start).unwrap();
    recorder.pad(&[Button::Left]);
    recorder.run(4);
    recorder.pad(&[Button::Down]);
    recorder.run(4);
    for fields in [1, 5] {
        let command = Command::Rewind { fields };
        recorder.driver.command(command).unwrap();
    }
    let status = recorder.driver.movie.status().unwrap();
    assert_eq!((status.turn, status.rerecords), (5, 1));

    recorder.pad(&[Button::Up]);
    recorder.run(2);
    let label = "slot".into();
    let Reply::State(file) = recorder.driver.command(Command::Save { label }).unwrap() else {
        panic!("no state")
    };
    recorder.pad(&[Button::Down]);
    recorder.run(3);
    recorder.driver.command(Command::Load(file)).unwrap();
    let status = recorder.driver.movie.status().unwrap();
    assert_eq!((status.turn, status.rerecords), (7, 2));
    recorder.pad(&[]);
    recorder.run(4);
    let end = state(&mut recorder);
    let movie = recorder.stop();
    assert!(matches!(movie.start, MovieStart::Cut(_)));
    assert_eq!((movie.end, movie.log.records().len()), (11, 3));

    for lead in [0, 2] {
        assert_eq!(replay(&movie, media(&rom, None), lead), (REPRODUCED, end));
    }
    // The edit itself keeps the turns of a movie that starts from a state.
    let same = edited(&movie, &without(&movie, usize::MAX));
    assert_eq!(replay(&same, media(&rom, None), 0), (REPRODUCED, end));
    for dropped in 0..3 {
        let mutant = edited(&movie, &without(&movie, dropped));
        let (event, _) = replay(&mutant, media(&rom, None), 0);
        assert_eq!(first_difference(&event), 11, "{dropped}");
    }
}

fn short_movie(desktop: NgpDesktop) -> BenchMovie {
    let clock = VirtualClock::default();
    let mut recorder = rig(&clock, desktop, None);
    recorder.record();
    recorder.pad(&[Button::Down]);
    recorder.run(2);
    recorder.stop()
}

#[test]
fn both_consoles_replay_on_the_built_in_bios_without_a_file() {
    let rom = reader();
    for model in [Model::Ngp, Model::Ngpc] {
        let movie = short_movie(open(model, None, &rom, FIXED_CLOCK));
        assert_eq!(boot(&movie, MODEL), Some(&[model as u8][..]));
        assert_eq!(boot(&movie, HLE_BIOS), Some(&[1][..]));
        assert_eq!(movie_bios(&movie), None);
        for lead in [0, 2] {
            assert_eq!(replay(&movie, media(&rom, None), lead).0, REPRODUCED);
        }
        let (event, _) = replay(&edited(&movie, &[]), media(&rom, None), 0);
        assert_eq!(first_difference(&event), 2, "{model:?}");
    }
}

#[test]
fn the_manifest_names_the_cartridge_the_bios_and_the_clock() {
    let (rom, bios) = (reader(), stub(Routine::Save));
    let movie = short_movie(stubbed(Routine::Save, &rom));
    assert_eq!(boot(&movie, MODEL), Some(&[1][..]));
    assert_eq!(boot(&movie, HLE_BIOS), None);
    assert_eq!(boot(&movie, RTC).map(<[u8]>::len), Some(16));
    assert_eq!(boot(&movie, RTC_BACKUP), None);
    assert!(saves(&movie).is_empty(), "a virgin console");
    let digest = row(&movie).consoles[0].firmware[0].digest;
    assert_eq!(movie_bios(&movie), Some((Model::Ngpc, digest)));
    assert_eq!(replay(&movie, media(&rom, Some(&bios)), 0).0, REPRODUCED);

    let mut other = rom.clone();
    other[0x300] ^= 1;
    assert_eq!(
        mismatch(from_movie(&movie, media(&other, Some(&bios)))),
        Mismatch::Medium(CARTRIDGE.into())
    );
    let shutdown = stub(Routine::Shutdown);
    for bios in [None, Some(&shutdown[..])] {
        assert_eq!(
            mismatch(from_movie(&movie, media(&rom, bios))),
            Mismatch::Firmware(BIOS.into())
        );
    }
    // The date is in two keys. A movie that has two dates does not start.
    let later = CivilTime::new(CivilTime::Y2000.seconds() + 60).unwrap();
    let mut two_dates = row(&movie);
    let record = &mut two_dates.consoles[0].boot;
    let start = record.iter_mut().find(|(key, _)| key == "clock.start");
    let (_, value) = start.unwrap();
    value[1..].copy_from_slice(&later.seconds().to_be_bytes());
    assert_eq!(
        mismatch(from_manifest(&two_dates, media(&rom, Some(&bios)))),
        Mismatch::Boot(RTC.into())
    );
    let live = open(Model::Ngpc, Some(&bios), &rom, ClockChoice::Fixed(later));
    let clock = VirtualClock::default();
    let mut player = rig(&clock, live, None);
    assert_eq!(
        refusal(player.play(&movie)),
        MovieRefusal::Mismatch(Mismatch::Boot(RTC.into()))
    );
}

/// The files of a folder, in the order of their names.
fn files(folder: &Path) -> Vec<(std::ffi::OsString, Vec<u8>)> {
    let entries = fs::read_dir(folder).unwrap().map(Result::unwrap);
    let mut files: Vec<_> = entries
        .filter(|entry| entry.file_type().unwrap().is_file())
        .map(|entry| (entry.file_name(), fs::read(entry.path()).unwrap()))
        .collect();
    files.sort();
    files
}

#[test]
fn a_movie_starts_with_the_players_saves_and_leaves_their_store_alone() {
    let store = tempfile::tempdir().unwrap();
    let (rom, bios) = (caller(), stub(Routine::Save));
    let launch = || {
        let launch = NgpLaunch {
            model: Model::Ngpc,
            bios: Some(bios.clone().into()),
            cartridge: Some(ngp_desktop::cartridge(rom.clone())),
            clock: FIXED_CLOCK,
            factory: false,
        };
        NgpDesktop::open(store.path(), launch).unwrap()
    };
    let clock = VirtualClock::default();
    // The first game leaves a console profile and a cartridge save.
    let mut first = rig(&clock, launch(), None);
    first.pad(&[Button::Left]);
    first.run(4);
    first.driver.session.commit_durable().unwrap();
    drop(first);

    let mut recorder = rig(&clock, launch(), None);
    recorder.record();
    recorder.pad(&[Button::Down]);
    recorder.run(4);
    let end = state(&mut recorder);
    let movie = recorder.stop();
    recorder.driver.session.commit_durable().unwrap();
    drop(recorder);

    let images = saves(&movie);
    let roles: Vec<_> = images.iter().map(|(role, _)| *role).collect();
    assert_eq!(roles, [PROFILE, FLASH]);
    assert_eq!(images[0].1.len(), 0x4000);
    assert_eq!(boot(&movie, RTC_BACKUP).map(<[u8]>::len), Some(18));
    // The byte that the game wrote, as the difference to the erased chip, and
    // no text of the game.
    let patch = images[1].1;
    assert!(patch.contains(&(0x42 ^ 0xff)));
    assert!(!patch.windows(6).any(|bytes| bytes == b"TOPEMU"));

    let before = files(store.path());
    assert!(!before.is_empty());
    for lead in [0, 2] {
        let media = media(&rom, Some(&bios));
        assert_eq!(replay(&movie, media, lead), (REPRODUCED, end));
    }
    let mut damaged = row(&movie);
    damaged.consoles[0].durable[1].bytes.pop();
    assert_eq!(
        mismatch(from_manifest(&damaged, media(&rom, Some(&bios)))),
        Mismatch::Durable(FLASH.into())
    );
    // The console of the player would write to its files.
    let mut player = rig(&clock, launch(), None);
    assert_eq!(refusal(player.play(&movie)), MovieRefusal::Saves);
    drop(player);
    assert_eq!(files(store.path()), before);
}

/// What the driver says of the power of the console in one pass of its loop.
fn power_events(rig: &mut Rig<'_>, clock: &VirtualClock) -> Vec<ConsoleOff> {
    rig.driver.poll_save(clock.now()).unwrap();
    std::iter::from_fn(|| rig.events.try_recv().ok())
        .filter_map(|event| match event {
            Event::ConsoleOff(off) => Some(off),
            _ => None,
        })
        .collect()
}

/// The host closes a game that switches the console off. A movie goes on, and
/// the player who goes on after it finds the console off.
#[test]
fn a_console_that_switches_off_in_a_movie_ends_the_game_after_the_playback() {
    let (rom, bios) = (caller(), stub(Routine::Shutdown));
    let clock = VirtualClock::default();
    let mut recorder = rig(&clock, stubbed(Routine::Shutdown, &rom), None);
    recorder.record();
    recorder.run(6);
    let off = [ConsoleOff::PoweredOff];
    assert_eq!(power_events(&mut recorder, &clock), off);
    let end = state(&mut recorder);
    let movie = recorder.stop();
    assert_eq!(movie.end, 6);

    let desktop = from_movie(&movie, media(&rom, Some(&bios))).unwrap();
    let mut player = rig(&clock, desktop, None);
    player.play(&movie).unwrap();
    player.run(5);
    assert_eq!(power_events(&mut player, &clock), []);
    assert_eq!((player.paused_by(), state(&mut player)), (REPRODUCED, end));
    assert_eq!(power_events(&mut player, &clock), []);
    player.run(1);
    assert_eq!(player.mode(), None);
    assert_eq!(power_events(&mut player, &clock), off);
    assert_eq!(power_events(&mut player, &clock), []);
}
