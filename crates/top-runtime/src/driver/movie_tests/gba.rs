// SPDX-License-Identifier: MPL-2.0
//! Movies of the Game Boy Advance, replayed on the console that the manifest
//! describes (ADR-0042 §2.13).
use std::{fs, num::NonZeroU8, path::Path};

use top_cheats::{Kind, gba::decode_list};
use top_content::gba::Overrides;
use top_core::gba::{
    CardId, GbaTimebase,
    cart::{EReader, GpioReadback},
};
use top_host_api::{
    DevicePath,
    clock::{CivilTime, ClockAct, ClockChoice, HostInstant},
};
use top_session::gba::cards::{self, CardFormat, Swipe};
use top_workbench::SeatManifest;

use super::{
    a2600::state,
    mcd::{boot, edited, first_difference, saves},
    *,
};
use crate::{
    MonotonicClock, Runtime, RuntimeOptions,
    launch::gba::{
        GBA_FIXED_CLOCK, GbaDesktop, GbaEntry, GbaFirmwareSource, GbaLaunchParams, GbaLinkDesktop,
        GbaLinkSeatLaunch, GbaPresentation,
        replay::{
            BIOS, BOARD, CARTRIDGE, ENTRY, GbaMedia, LOG_PORTS, PRESET, RTC, ReplayLaunchError,
            SAVE, from_manifest, from_movie,
        },
        resolve_firmware,
    },
    movie::{self, RecordOffer},
};

/// Folds the keys into work RAM for ever. It runs at any address.
const READER: [u32; 8] = [
    0xe3a0_0301, // mov r0, #0x04000000
    0xe280_0f4c, // add r0, r0, #0x130
    0xe3a0_1403, // mov r1, #0x03000000
    0xe3a0_3000, // mov r3, #0
    0xe1d0_20b0, // ldrh r2, [r0]
    0xe082_3fe3, // add r3, r2, r3, ror #31
    0xe581_3000, // str r3, [r1]
    0xeaff_fffb, // b to the ldrh
];

/// The same, and each sum goes to the save memory too.
const SAVER: [u32; 10] = [
    READER[0],
    READER[1],
    READER[2],
    READER[3],
    0xe3a0_440e, // mov r4, #0x0e000000
    READER[4],
    READER[5],
    READER[6],
    0xe5c4_3000, // strb r3, [r4]
    0xeaff_fffa, // b to the ldrh
];

fn image(program: &[u32], at: usize, len: usize) -> Vec<u8> {
    let mut image = vec![0; len];
    for (word, code) in image[at..].chunks_exact_mut(4).zip(program) {
        word.copy_from_slice(&code.to_le_bytes());
    }
    image
}

/// A cartridge that depends on when each key was held.
pub(super) fn reader() -> Vec<u8> {
    image(&READER, 0, 0x400)
}

fn saver() -> Vec<u8> {
    let mut rom = image(&SAVER, 0, 0x400);
    rom[0x200..0x209].copy_from_slice(b"SRAM_V113");
    rom
}

fn params(overrides: Overrides, clock: ClockChoice) -> GbaLaunchParams {
    let entry = GbaEntry::DirectCart;
    let folder = Path::new("/nonexistent");
    GbaLaunchParams {
        bios: resolve_firmware(GbaFirmwareSource::Open, entry, None, folder).unwrap(),
        overrides,
        clock,
        presentation: GbaPresentation::default(),
        log_ports: false,
    }
}

pub(super) fn console(rom: &[u8]) -> GbaDesktop {
    let params = params(Overrides::default(), GBA_FIXED_CLOCK);
    GbaDesktop::open(params, rom.to_vec(), None, None).unwrap()
}

/// A cartridge on a board with an e-Reader.
pub(super) fn ereader_rom() -> Vec<u8> {
    let mut rom = image(&READER, 0, 0x80_0000);
    rom[0xb2] = 0x96;
    rom
}

pub(super) fn ereader(rom: &[u8]) -> GbaDesktop {
    let board = Overrides {
        ereader: Some(EReader::NorthAmerica),
        ..Overrides::default()
    };
    let params = params(board, GBA_FIXED_CLOCK);
    GbaDesktop::open(params, rom.to_vec(), None, None).unwrap()
}

/// The RAW file of a strip of this project. Strips with other markers differ.
pub(super) fn card_file(marker: u8) -> Vec<u8> {
    let mut legacy = vec![0; 1308];
    legacy[..12].copy_from_slice(&[0, 0, 0, 0, 0x22, 4, 0, 2, 2, 0, 0, 0]);
    legacy[12] = marker;
    let strips = cards::import(&legacy, CardFormat::Bin).unwrap();
    strips[0].raw().unwrap().to_vec()
}

pub(super) fn strip(marker: u8) -> Swipe {
    let strips = cards::import(&card_file(marker), CardFormat::Raw).unwrap();
    strips[0].swipe().clone()
}

fn media(image: &[u8]) -> GbaMedia {
    GbaMedia {
        image: image.to_vec(),
        bios: None,
    }
}

fn row(movie: &BenchMovie) -> SeatManifest {
    let Manifest::Bound { seats, .. } = &movie.manifest else {
        panic!("a recorded movie has a bound manifest");
    };
    seats[0].clone()
}

fn mismatch(result: Result<GbaDesktop, ReplayLaunchError>) -> Mismatch {
    match result.err() {
        Some(ReplayLaunchError::Mismatch(mismatch)) => mismatch,
        other => panic!("expected a mismatch, got {other:?}"),
    }
}

/// Play `movie` on a console from its manifest, with these cards at hand.
fn replay(
    movie: &BenchMovie,
    image: &[u8],
    cards: &[Swipe],
    lead: u8,
) -> (MovieEvent, (Time, u64)) {
    let movie = BenchMovie::decode(&movie.encode().unwrap()).unwrap();
    let mut desktop = from_movie(&movie, media(image)).unwrap();
    desktop.session_mut().set_run_ahead(NonZeroU8::new(lead));
    for card in cards {
        desktop.attach_gba_card(card).unwrap();
    }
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

/// A console whose board has a clock and every sensor. No override chooses
/// one, so it starts from a manifest that names the board.
fn sensor_console(rom: &[u8]) -> GbaDesktop {
    let board = Overrides {
        rtc: Some(true),
        ..Overrides::default()
    };
    let plain = params(board, GBA_FIXED_CLOCK);
    let mut plain = GbaDesktop::open(plain, rom.to_vec(), None, None).unwrap();
    let mut wiring = plain.session().wiring().unwrap();
    wiring.tilt = true;
    let gpio = wiring.gpio.as_mut().unwrap();
    gpio.solar = true;
    gpio.gyro = true;
    gpio.rumble = true;
    // A board with a gyro or a motor always reads back this way.
    gpio.readback = GpioReadback::Merged;
    let mut row = movie::seat_manifest(&mut plain, "gba", &[]).unwrap();
    let boot = &mut row.consoles[0].boot;
    let board = boot.iter_mut().find(|(key, _)| key == BOARD).unwrap();
    board.1 = wiring.record().into();
    let desktop = from_manifest(&row, media(rom)).unwrap();
    assert_eq!(desktop.session().wiring(), Some(wiring));
    desktop
}

#[test]
fn keys_sensors_and_the_clock_replay_with_run_ahead() {
    let rom = reader();
    let clock = VirtualClock::default();
    let mut recorder = rig(&clock, sensor_console(&rom), None);
    recorder.record();
    recorder.pad(&[Button::Left]);
    send(
        &mut recorder,
        HostEventKind::GbaSensors {
            seat: 0,
            solar: 0x40,
            gyro_z: 0x7a0,
            tilt_x: 0x2b0,
            tilt_y: 0x470,
        },
    );
    recorder.run(1);
    // Inside the field.
    let cut = recorder.driver.session.cut();
    let mut timed = pad(&[Button::Up]);
    timed.at = Some(Time::gba(cut.edge + 100_000 * GbaTimebase::MASTER_CYCLE));
    recorder.driver.command(Command::Input(timed)).unwrap();
    recorder.run(1);
    let date = CivilTime::new(CivilTime::Y2000.seconds() + 86_400).unwrap();
    for act in [ClockAct::Set(date), ClockAct::Advance(90)] {
        let path = DevicePath::CONSOLE;
        send(&mut recorder, HostEventKind::Clock { path, act });
    }
    recorder.run(2);
    recorder.pad(&[]);
    recorder.run(2);
    let end = state(&mut recorder);
    let movie = recorder.stop();
    assert_eq!(movie.end, 6);
    assert_eq!(movie.log.records().len(), 6);

    for lead in [0, 2] {
        assert_eq!(replay(&movie, &rom, &[], lead), (REPRODUCED, end));
    }
    for dropped in 0..6 {
        let mutant = edited(&movie, &without(&movie, dropped));
        let (event, _) = replay(&mutant, &rom, &[], 0);
        assert_eq!(first_difference(&event), 6, "{dropped}");
    }
    let mut late = without(&movie, 5);
    late.push((5, 5));
    let (event, _) = replay(&edited(&movie, &late), &rom, &[], 0);
    assert_eq!(first_difference(&event), 6);
}

#[test]
fn cheat_lists_replay_with_two_of_them_in_one_field() {
    let set = |rig: &mut Rig<'_>, text: &str| {
        let list = if text.is_empty() {
            Box::default()
        } else {
            Box::new(decode_list(Kind::Ram, text).unwrap())
        };
        rig.driver.command(Command::SetGbaCheats(list)).unwrap();
    };
    let rom = reader();
    let clock = VirtualClock::default();
    let mut recorder = rig(&clock, console(&rom), None);
    // The host sends its list when a game starts, and here it is empty.
    set(&mut recorder, "");
    recorder.record();
    recorder.run(1);
    set(&mut recorder, "02000000:01");
    set(&mut recorder, "02000000:02");
    recorder.run(2);
    let list = recorder.driver.session.cheat_texts();
    assert_eq!(list.len(), 1);
    set(&mut recorder, "");
    recorder.run(1);
    assert!(recorder.driver.session.cheat_texts().is_empty());
    let end = state(&mut recorder);
    let movie = recorder.stop();
    let lists: Vec<_> = movie
        .log
        .records()
        .iter()
        .map(|record| match record {
            Record::Input { turn, event, .. } => match &event.kind {
                HostEventKind::Cheats { codes } => (*turn, codes.len()),
                other => panic!("not a list: {other:?}"),
            },
            other => panic!("not an input: {other:?}"),
        })
        .collect();
    assert_eq!(lists, [(1, 1), (1, 1), (3, 0)]);

    for lead in [0, 2] {
        assert_eq!(replay(&movie, &rom, &[], lead), (REPRODUCED, end));
    }
    // Without the second list the first one stays, and without the third the
    // second one does.
    for dropped in [1, 2] {
        let mutant = edited(&movie, &without(&movie, dropped));
        let (event, _) = replay(&mutant, &rom, &[], 0);
        assert_eq!(first_difference(&event), 4, "{dropped}");
    }
}

#[test]
fn a_cheat_list_follows_the_place_in_the_log() {
    let rom = reader();
    let program = decode_list(Kind::Ram, "02000000:01").unwrap();
    let change = || Command::SetGbaCheats(Box::new(program.clone()));
    let clock = VirtualClock::default();
    let mut recorder = rig(&clock, console(&rom), None);
    recorder.record();
    recorder.run(2);
    let label = "slot".into();
    let Reply::State(before) = recorder.driver.command(Command::Save { label }).unwrap() else {
        panic!("no state")
    };
    recorder.driver.command(change()).unwrap();
    recorder.run(2);
    let list = recorder.driver.session.cheat_texts();
    assert_eq!(list.len(), 1);

    recorder.driver.load_state(&before).unwrap();
    assert!(recorder.driver.session.cheat_texts().is_empty());
    recorder.run(1);
    recorder.driver.command(change()).unwrap();
    recorder.run(2);
    let end = state(&mut recorder);
    let movie = recorder.stop();
    assert_eq!((movie.end, movie.log.records().len()), (5, 1));
    assert_eq!(replay(&movie, &rom, &[], 0), (REPRODUCED, end));

    // A movie does not start with a list.
    let mut cheater = rig(&clock, console(&rom), None);
    cheater.driver.command(change()).unwrap();
    let system = "gba".into();
    let refused = cheater.movie(MovieCommand::RecordFromPowerOn { system });
    assert_eq!(refusal(refused), MovieRefusal::Cheats);
}

/// The list came with a loaded state, so the host of the recording has never
/// sent one. A host that plays the movie may have switched its own off.
#[test]
fn a_movie_from_here_keeps_the_list_of_its_start_state() {
    let rom = reader();
    let set = |rig: &mut Rig<'_>, list| {
        rig.driver.command(Command::SetGbaCheats(list)).unwrap();
    };
    let save = |rig: &mut Rig<'_>| {
        let label = "slot".into();
        let Reply::State(file) = rig.driver.command(Command::Save { label }).unwrap() else {
            panic!("no state")
        };
        file
    };
    let holds_a_list = |file: &[u8]| {
        let mut probe = console(&rom);
        let file = top_session::slot_file(file).unwrap();
        probe.load_user(file).unwrap();
        probe.session().live_cheats()
    };
    let clock = VirtualClock::default();
    let mut cheater = rig(&clock, console(&rom), None);
    let list = decode_list(Kind::Ram, "02000000:01").unwrap();
    set(&mut cheater, Box::new(list));
    cheater.run(1);
    let file = save(&mut cheater);
    assert!(holds_a_list(&file));

    let mut recorder = rig(&clock, console(&rom), None);
    recorder.driver.command(Command::Load(file)).unwrap();
    let system = "gba".into();
    let start = MovieCommand::RecordFromHere { system };
    recorder.movie(start).unwrap();
    recorder.run(2);
    let end = state(&mut recorder);
    let movie = recorder.stop();
    assert_eq!((movie.end, movie.log.records().len()), (2, 0));

    for switched_off in [false, true] {
        let desktop = from_movie(&movie, media(&rom)).unwrap();
        let mut player = rig(&clock, desktop, None);
        if switched_off {
            set(&mut player, Box::default());
        }
        player.play(&movie).unwrap();
        let played = (player.paused_by(), state(&mut player));
        assert_eq!(played, (REPRODUCED, end), "{switched_off}");
        assert!(holds_a_list(&save(&mut player)));
    }
}

fn ask(runtime: &Runtime, command: Command) -> Reply {
    runtime.send(1, command).unwrap();
    loop {
        if let Event::Command { result, .. } = runtime.events().recv().unwrap() {
            return result.unwrap();
        }
    }
}

/// What the host has written to its files is not part of the machine. A replay
/// has no files.
#[test]
fn a_flush_of_the_save_and_the_clock_during_a_recording_does_not_matter() {
    let folder = tempfile::tempdir().unwrap();
    let [save, rtc] = ["game.sav", "game.rtc"].map(|name| folder.path().join(name));
    let before = vec![0x5a; 0x8000];
    fs::write(&save, &before).unwrap();
    let rom = saver();
    let board = Overrides {
        rtc: Some(true),
        ..Overrides::default()
    };
    let host = ClockChoice::Host(HostInstant {
        utc: 1_700_000_000,
        offset_seconds: 0,
    });
    let (launch, cartridge) = (params(board, host), rom.clone());
    let (runtime, _frames) = Runtime::spawn_gba(
        MonotonicClock::default(),
        Some(save.clone()),
        Some(rtc.clone()),
        RuntimeOptions::default(),
        move |save, rtc| GbaDesktop::open(launch, cartridge, save, rtc),
    )
    .unwrap();
    let system = "gba".into();
    let start = MovieCommand::RecordFromPowerOn { system };
    ask(&runtime, Command::Movie(start));
    let fields = |count| {
        for _ in 0..count {
            ask(&runtime, Command::RunField);
        }
    };
    fields(3);
    runtime.commit_save().unwrap().recv().unwrap().unwrap();
    assert_ne!(fs::read(&save).unwrap(), before);
    assert!(rtc.exists());
    fields(3);
    let Reply::Movie(movie) = ask(&runtime, Command::Movie(MovieCommand::Stop)) else {
        panic!("no movie");
    };
    runtime.shutdown().unwrap();

    // The movie starts with the save of before the recording.
    assert_eq!(movie.end, 6);
    assert_eq!(saves(&movie), [(SAVE, &before[..])]);
    let files = [&save, &rtc].map(|path| fs::read(path).unwrap());
    for lead in [0, 2] {
        assert_eq!(replay(&movie, &rom, &[], lead).0, REPRODUCED);
    }
    assert_eq!([&save, &rtc].map(|path| fs::read(path).unwrap()), files);
}

fn swipe_event(card: &Swipe, seat: u8) -> Command {
    let CardId { len, sha256 } = card.id();
    let kind = HostEventKind::GbaCardSwipe { seat, len, sha256 };
    Command::Input(HostEvent { at: None, kind })
}

#[test]
fn card_swipes_are_recorded_when_the_reader_takes_them() {
    let cards = [strip(0), strip(4)];
    assert_ne!(cards[0], cards[1]);
    let clock = VirtualClock::default();
    let mut plain = rig(&clock, console(&reader()), None);
    plain.record();
    let swipe = Command::SwipeGbaCards(cards.to_vec());
    assert!(plain.driver.command(swipe).is_err());
    plain.run(1);
    assert!(plain.stop().log.records().is_empty());

    let rom = ereader_rom();
    let mut recorder = rig(&clock, ereader(&rom), None);
    recorder.record();
    // Nobody gave the session this strip.
    let unknown = recorder.driver.command(swipe_event(&cards[0], 0));
    assert!(matches!(
        unknown,
        Err(CommandError::Input(top_host_api::EventError::Unsupported))
    ));
    recorder.run(1);
    let swipe = Command::SwipeGbaCards(cards.to_vec());
    recorder.driver.command(swipe).unwrap();
    // One console has no second seat.
    assert!(recorder.driver.command(swipe_event(&cards[0], 1)).is_err());
    recorder.run(2);
    let end = state(&mut recorder);
    let movie = recorder.stop();
    assert_eq!((movie.end, movie.log.records().len()), (3, 2));

    for lead in [0, 2] {
        assert_eq!(replay(&movie, &rom, &cards, lead), (REPRODUCED, end));
    }
    for dropped in [0, 1] {
        let mutant = edited(&movie, &without(&movie, dropped));
        let (event, _) = replay(&mutant, &rom, &cards, 0);
        assert_eq!(first_difference(&event), 3, "{dropped}");
    }
    assert_eq!(
        replay(&movie, &rom, &cards[..1], 0).0,
        MovieEvent::Refused {
            turn: 1,
            error: top_host_api::EventError::Unsupported,
        }
    );

    // The start would need the data of the card that waits in the reader.
    let system = "gba".into();
    let refused = recorder.movie(MovieCommand::RecordFromHere { system });
    assert_eq!(refusal(refused), MovieRefusal::CardInReader);
}

#[test]
fn consoles_on_a_link_cable_refuse_a_recording_by_name() {
    // A link needs more stack than a test has.
    let test = || {
        let folder = tempfile::tempdir().unwrap();
        let seat = GbaLinkSeatLaunch {
            params: params(Overrides::default(), GBA_FIXED_CLOCK),
            rom: Some(reader()),
        };
        let (desktop, _notices) = GbaLinkDesktop::open(vec![seat; 2], folder.path()).unwrap();
        let clock = VirtualClock::default();
        let mut linked = rig(&clock, desktop, None);
        assert_eq!(linked.driver.record_offer(), RecordOffer::Linked);
        let system = "gba".into();
        let refused = linked.movie(MovieCommand::RecordFromPowerOn { system });
        assert_eq!(refusal(refused), MovieRefusal::Linked);
    };
    std::thread::Builder::new()
        .stack_size(8 * 1024 * 1024)
        .spawn(test)
        .unwrap()
        .join()
        .unwrap();
}

fn short_movie(desktop: GbaDesktop) -> BenchMovie {
    let clock = VirtualClock::default();
    let mut recorder = rig(&clock, desktop, None);
    recorder.record();
    recorder.pad(&[Button::Down]);
    recorder.run(2);
    recorder.stop()
}

#[test]
fn the_manifest_names_the_board_the_bios_and_the_clock() {
    let rom = saver();
    let board = Overrides {
        rtc: Some(true),
        ..Overrides::default()
    };
    let open = |clock, log_ports| {
        let mut params = params(board, clock);
        params.log_ports = log_ports;
        GbaDesktop::open(params, rom.clone(), None, None).unwrap()
    };
    let desktop = open(GBA_FIXED_CLOCK, false);
    let wiring = desktop.session().wiring().unwrap();
    let movie = short_movie(desktop);
    assert_eq!(boot(&movie, ENTRY), Some(&[1][..]));
    assert_eq!(boot(&movie, BIOS), Some(&[1][..]));
    assert_eq!(boot(&movie, BOARD), Some(&wiring.record()[..]));
    assert_eq!(boot(&movie, PRESET).map(<[u8]>::len), Some(2));
    assert_eq!(boot(&movie, RTC).map(<[u8]>::len), Some(12));
    assert_eq!(boot(&movie, LOG_PORTS), None);
    assert_eq!(replay(&movie, &rom, &[], 0).0, REPRODUCED);

    let mut other = rom.clone();
    other[0x300] ^= 1;
    assert_eq!(
        mismatch(from_movie(&movie, media(&other))),
        Mismatch::Medium(CARTRIDGE.into())
    );
    // The stock BIOS is a file of the user.
    let mut stock = row(&movie);
    let boot_record = &mut stock.consoles[0].boot;
    let bios = boot_record.iter_mut().find(|(key, _)| key == BIOS).unwrap();
    bios.1 = vec![0];
    assert_eq!(
        mismatch(from_manifest(&stock, media(&rom))),
        Mismatch::Firmware(BIOS.into())
    );
    let clock = VirtualClock::default();
    let later = CivilTime::new(CivilTime::Y2000.seconds() + 60).unwrap();
    let mut player = rig(&clock, open(ClockChoice::Fixed(later), false), None);
    assert_eq!(
        refusal(player.play(&movie)),
        MovieRefusal::Mismatch(Mismatch::Boot(RTC.into()))
    );

    let movie = short_movie(open(GBA_FIXED_CLOCK, true));
    assert_eq!(boot(&movie, LOG_PORTS), Some(&[1][..]));
    assert_eq!(replay(&movie, &rom, &[], 0).0, REPRODUCED);
}

#[test]
fn a_multiboot_program_replays_without_a_board() {
    // The preset writes the transfer mode after the first word.
    let mut program = image(&READER, 0xe0, 0x200);
    program[0xc0..0xc4].copy_from_slice(&0xea00_0006_u32.to_le_bytes());
    let entry = GbaEntry::DirectMultiboot;
    let folder = Path::new("/nonexistent");
    let mut params = params(Overrides::default(), GBA_FIXED_CLOCK);
    params.bios = resolve_firmware(GbaFirmwareSource::Open, entry, None, folder).unwrap();
    let movie = short_movie(GbaDesktop::open(params, program.clone(), None, None).unwrap());
    assert_eq!(boot(&movie, ENTRY), Some(&[2][..]));
    assert_eq!((boot(&movie, BOARD), boot(&movie, RTC)), (None, None));
    for lead in [0, 2] {
        assert_eq!(replay(&movie, &program, &[], lead).0, REPRODUCED);
    }
    let (event, _) = replay(&edited(&movie, &[]), &program, &[], 0);
    assert_eq!(first_difference(&event), 2);
}
