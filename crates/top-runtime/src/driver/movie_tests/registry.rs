// SPDX-License-Identifier: MPL-2.0
//! Movies of every family opened from files on disk through the one registry,
//! and the text of each refusal.
use std::{
    fs,
    path::{Path, PathBuf},
};

use sha2::{Digest as _, Sha256};
use top_core::gb::{
    BootSource, GbConfig, GbProfile, MONO_BOOT_LEN, dmg07::Dmg07Options, pair::GbPairOptions,
};
use top_session::{Format, GbSession, MdSettings, SmsBios, SmsBoard, SmsSettings};

use super::*;
use crate::{
    Runtime, RuntimeOptions,
    gb_quad::LinkedGbQuad,
    launch::replay::{ReplayError, ReplayFiles, ReplayMachine, cores, hex, inspect, open},
    nes::fds_tests as fds,
};

/// A folder for media with another one for firmware in it.
struct Shelf(tempfile::TempDir);

impl Shelf {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        fs::create_dir(dir.path().join("bios")).unwrap();
        Self(dir)
    }

    fn file(&self, name: &str, bytes: &[u8]) -> PathBuf {
        let path = self.0.path().join(name);
        fs::write(&path, bytes).unwrap();
        path
    }

    fn open(&self, movie: &BenchMovie, media: &[PathBuf]) -> Result<ReplayMachine, ReplayError> {
        open(
            movie,
            ReplayFiles {
                media,
                firmware: &self.0.path().join("bios"),
                staging: self.0.path(),
                saves: None,
            },
        )
    }

    fn refusal(&self, movie: &BenchMovie, media: &[PathBuf]) -> String {
        self.open(movie, media).unwrap_err().to_string()
    }
}

fn record<S: RuntimeSession + 'static>(session: S) -> BenchMovie {
    let clock = VirtualClock::default();
    let mut recorder = rig(&clock, session, None);
    recorder.record();
    recorder.run(4);
    BenchMovie::decode(&recorder.stop().encode().unwrap()).unwrap()
}

/// Play on a runtime of its own until the playback pauses.
fn play(machine: ReplayMachine, movie: &BenchMovie) -> MovieEvent {
    let (runtime, _frames) = machine.spawn(RuntimeOptions::default()).unwrap();
    send(
        &runtime,
        Command::Movie(MovieCommand::Play {
            movie: Box::new(movie.clone()),
            unchecked: false,
        }),
    );
    for _ in 0..=movie.end {
        if let Some(event) = send(&runtime, Command::RunField) {
            return event;
        }
    }
    panic!("the playback did not pause")
}

fn send(runtime: &Runtime, command: Command) -> Option<MovieEvent> {
    runtime.send(1, command).unwrap();
    let mut paused = None;
    loop {
        match runtime.events().recv().unwrap() {
            Event::Command { result, .. } => {
                result.unwrap();
                return paused;
            }
            Event::Movie(event) => paused = Some(event),
            _ => {}
        }
    }
}

fn mega_drive(rom: &[u8]) -> DebugSession {
    MdSettings::default()
        .load_with_save(
            rom,
            Format::Auto,
            Box::default(),
            &[],
            NonZeroU64::MIN,
            None,
        )
        .unwrap()
}

fn sha256(bytes: &[u8]) -> String {
    hex(&Sha256::digest(bytes))
}

/// These need a retail image that no test may hold: the BIOS of a 7800 and of a
/// Sega PAC, the ROMs of a Channel F and of a Pippin, the wave ROM of a Jaguar,
/// and the BIOS of a PC-FX. No test here opens their movies.
const RETAIL_FIRMWARE: [&str; 6] = ["a7800", "channelf", "jag", "mld", "pcfx", "pippin"];

/// The core of a machine, its movie and the files of its media.
type Case<'a> = (&'static str, BenchMovie, Vec<&'a [u8]>);

/// Consoles on a cable or an adapter.
fn linked_cases<'a>([first, second]: [&'a [u8]; 2], lynx: &'a [u8]) -> [Case<'a>; 4] {
    let pair = |roms: [&[u8]; 2]| {
        let pair = gb_link::couple(roms.map(gb_link::handover), GbPairOptions::default());
        record(crate::session::linked_gb(pair))
    };
    let consoles = [first, second].map(gb_link::handover);
    let quad = gb_link::couple_quad(consoles, Dmg07Options::default());
    let comlynx = lynx::launch_link(lynx, 2, top_session::LynxSeat::A);
    [
        ("gb-link", pair([first, second]), vec![first, second]),
        // Two consoles with the same cartridge need its file once.
        ("gb-link", pair([first, first]), vec![first]),
        (
            "gb-dmg07",
            record(LinkedGbQuad::without_saves(quad)),
            vec![first, second],
        ),
        (
            "lynx-link",
            record(crate::session::linked_lynx(comlynx)),
            vec![lynx],
        ),
    ]
}

#[test]
fn each_family_opens_its_movie_from_files() {
    let shelf = Shelf::new();
    let md = md_compositions::md_rom(0x1000, None);
    let vcs = a2600::kernel(false);
    let a5200 = a5200::cartridge();
    let game_boy = gb::rom(0, 0, 0, &[0x18, 0xfe]);
    let other_boy = gb::rom(0, 0, 0, &[0x00, 0x18, 0xfd]);
    let advance = gba::reader();
    let lynx = lynx::bll(lynx::PAD_READER);
    let hucard = pce::reader_rom(0);
    // A copier header is not part of the card.
    let with_header = [&[0; 512][..], &hucard].concat();
    let snes = snes::reader_rom();
    // Neither is it part of a cartridge.
    let copied = [&[0; 512][..], &snes].concat();
    let nes = nes::reader_rom();
    let pocket = ngp::reader();
    let sms = sms::reader_rom(0);
    let boot = sms::reader_rom(1);
    shelf.file("bios/boot.bin", &boot);
    let pal = SmsBoard::Sms1ExportPal;
    let boot = SmsBios::new(pal, boot.into()).unwrap();
    let console = |board, bios| record(sms::console(SmsSettings::new(board), bios));

    let mut cases: Vec<Case<'_>> = vec![
        ("md", record(mega_drive(&md)), vec![&md]),
        ("a2600", record(a2600::reader()), vec![&vcs]),
        (
            "a5200",
            record(a5200::console(
                &a5200,
                top_core::a5200::Config::default(),
                top_core::a5200::FirmwareRole::Open,
                None,
                top_session::A5200Seed::Default,
            )),
            vec![&a5200],
        ),
        ("gb", record(gb::boot_dmg(&game_boy)), vec![&game_boy]),
        ("gba", record(gba::console(&advance)), vec![&advance]),
        (
            "lynx",
            record(lynx::standalone(
                &lynx,
                top_core::lynx::LynxConfig::default(),
            )),
            vec![&lynx],
        ),
        (
            "odyssey",
            record(odyssey::console(
                top_core::odyssey::Card::Card4,
                top_core::odyssey::VerticalLock::Locked,
            )),
            vec![],
        ),
        (
            "pce",
            record(pce::boot_pce(
                top_core::pce::PceProfile::default(),
                &hucard,
                top_core::pce::PceAccessories::default(),
            )),
            vec![&with_header],
        ),
        ("sms", console(pal, Some(&boot)), vec![&sms]),
        (
            "sms",
            console(SmsBoard::GameGear3155378Ntsc, None),
            vec![&sms],
        ),
        (
            "snes",
            record(snes::console(crate::snes::Board::default())),
            vec![&copied],
        ),
        ("nes", record(nes::console()), vec![&nes]),
        ("ngp", record(ngp::console(&pocket)), vec![&pocket]),
    ];
    cases.extend(linked_cases([&game_boy, &other_boy], &lynx));
    // These have tests of their own, for their boot ROMs and discs, and for the
    // stack that a link needs.
    let own = ["32x", "mcd", "32xcd", "neogeo", "gba-link", "arcade"];
    let tested: Vec<_> = cases.iter().map(|case| case.0).chain(own).collect();
    for core in cores() {
        assert_ne!(
            tested.contains(&core),
            RETAIL_FIRMWARE.contains(&core),
            "{core}"
        );
    }
    for (core, movie, media) in cases {
        let Manifest::Bound { seats, .. } = &movie.manifest else {
            panic!("a recorded movie has a bound manifest");
        };
        assert_eq!(seats[0].law.core, core);
        let media: Vec<_> = media
            .iter()
            .enumerate()
            .map(|(number, bytes)| shelf.file(&format!("{core}-{number}.bin"), bytes))
            .collect();
        let machine = shelf
            .open(&movie, &media)
            .unwrap_or_else(|error| panic!("{core}: {error}"));
        assert_eq!(play(machine, &movie), REPRODUCED, "{core}");
    }
}

/// A console without a Game Pak needs no file, and two with the same one need
/// it once.
#[test]
fn linked_advances_take_one_file_for_each_game_pak() {
    gba_link::on_large_stack(|| {
        let shelf = Shelf::new();
        let first = gba::reader();
        let second = gba_link::exchanger();
        let first_file = shelf.file("first.gba", &first);
        let second_file = shelf.file("second.gba", &second);
        let cases = [
            (vec![Some(&first), Some(&first)], vec![first_file.clone()]),
            (
                vec![Some(&first), None, Some(&second)],
                vec![first_file.clone(), second_file.clone()],
            ),
        ];
        for (roms, media) in cases {
            let roms: Vec<_> = roms.into_iter().map(|rom| rom.map(Vec::as_slice)).collect();
            let movie = record(gba_link::desk(&roms));
            let machine = shelf.open(&movie, &media).unwrap();
            assert_eq!(play(machine, &movie), REPRODUCED);
        }

        let movie = record(gba_link::desk(&[Some(&first), Some(&second)]));
        let text = shelf.refusal(&movie, &[second_file.clone(), first_file.clone()]);
        for part in [&sha256(&first), &sha256(&second)] {
            assert!(text.contains(part), "{part} is not in: {text}");
        }
    });
}

/// The movie has only the digests of the strips, so their files are given too.
#[test]
fn an_e_reader_takes_its_cards_from_files() {
    let shelf = Shelf::new();
    let rom = gba::ereader_rom();
    let clock = VirtualClock::default();
    let mut recorder = rig(&clock, gba::ereader(&rom), None);
    let strips = [0, 4].map(gba::strip);
    recorder.record();
    recorder.run(1);
    // The first strip goes through the reader again later.
    for swiped in [vec![strips[0].clone()], strips.to_vec()] {
        let swipe = Command::SwipeGbaCards(swiped);
        recorder.driver.command(swipe).unwrap();
        recorder.run(1);
    }
    let movie = recorder.stop();
    assert_eq!(movie.log.records().len(), 3);

    let game = shelf.file("game.gba", &rom);
    let files = [0, 4].map(gba::card_file);
    let both = shelf.file("both.raw", &files.concat());
    let [first, second] = &files;
    let [first, second] = [("a", first), ("b", second)].map(|(name, file)| shelf.file(name, file));
    let other = shelf.file("other", &gba::card_file(9));

    // No file at all: the movie says all that it needs.
    let digests = strips.each_ref().map(|strip| hex(&strip.id().sha256));
    let text = shelf.refusal(&movie, &[]);
    let needs = "needs 1 media file(s), then the file(s) of 2 card strip(s), and 0 were given";
    for part in [needs, &sha256(&rom), &digests[0], &digests[1]] {
        assert!(text.contains(part), "{part} is not in: {text}");
    }
    // The missing strips are all in one text, each with its place, and so is
    // what a file that helps nothing holds.
    let text = shelf.refusal(&movie, &[game.clone(), other.clone()]);
    let unknown = hex(&gba::strip(9).id().sha256);
    for part in [
        "2 e-Reader card strip(s)",
        &digests[0],
        "first swiped in field 1",
        &digests[1],
        "first swiped in field 2",
        other.to_str().unwrap(),
        &unknown,
    ] {
        assert!(text.contains(part), "{part} is not in: {text}");
    }
    let text = shelf.refusal(&movie, &[game.clone(), second.clone()]);
    assert!(text.contains(&digests[0]), "{text}");
    assert!(!text.contains(&digests[1]), "{text}");
    let broken = shelf.file("broken", &[0; 17]);
    let text = shelf.refusal(&movie, &[game.clone(), broken.clone()]);
    assert!(text.contains(broken.to_str().unwrap()), "{text}");

    // One file with both strips is enough, and the order of two is free.
    for media in [vec![game.clone(), both], vec![game, second, first]] {
        let machine = shelf.open(&movie, &media).unwrap();
        assert_eq!(play(machine, &movie), REPRODUCED);
    }
}

#[test]
fn every_core_is_listed_once() {
    let mut listed: Vec<_> = cores().collect();
    listed.sort_unstable();
    let count = listed.len();
    listed.dedup();
    assert_eq!(listed.len(), count);
}

#[test]
fn a_wrong_file_is_named_with_both_digests() {
    let shelf = Shelf::new();
    let rom = md_compositions::md_rom(0x1000, None);
    let movie = record(mega_drive(&rom));
    let mut other = rom.clone();
    other[0x300] ^= 1;
    let path = shelf.file("other.md", &other);
    let text = shelf.refusal(&movie, std::slice::from_ref(&path));
    for part in [&sha256(&rom), &sha256(&other), path.to_str().unwrap()] {
        assert!(text.contains(part), "{part} is not in: {text}");
    }
}

/// The console of the movie runs a boot ROM and a wave ROM of this project, so
/// no folder has them, and the second is not a wave ROM of a real console.
#[test]
fn the_firmware_of_a_jaguar_is_named_when_a_file_is_missing() {
    jag::on_a_large_stack(|| {
        let shelf = Shelf::new();
        let movie = record(jag::console());
        let game = shelf.file("game.j64", &jag::image());
        let Manifest::Bound { seats, .. } = &movie.manifest else {
            panic!("a recorded movie has a bound manifest");
        };
        let text = shelf.refusal(&movie, std::slice::from_ref(&game));
        for medium in &seats[0].consoles[0].firmware {
            assert!(text.contains(&hex(&medium.digest)), "{text}");
        }
        let text = shelf.refusal(&movie, &[]);
        assert!(text.contains(&sha256(&jag::image())), "{text}");
    });
}

/// The card takes only its retail BIOS. So the refusal of the one in the folder
/// is how far a movie with the right files comes.
#[test]
fn the_files_of_a_pcfx_upload_are_named_when_one_is_missing_or_misplaced() {
    jag::on_a_large_stack(|| {
        let shelf = Shelf::new();
        shelf.file("bios/card.rom", &pcfx::boot_rom(false));
        let (movie, files) = pcfx::upload_of_two_files();
        let digests = files.each_ref().map(|file| sha256(file));
        let [library, program] = [("library.ex", &files[0]), ("program.ex", &files[1])]
            .map(|(name, file)| shelf.file(name, file));

        let text = shelf.refusal(&movie, std::slice::from_ref(&program));
        for part in ["needs 2 media file(s) and 1", &digests[0], &digests[1]] {
            assert!(text.contains(part), "{part} is not in: {text}");
        }
        let text = shelf.refusal(&movie, &[program.clone(), library.clone()]);
        let paths = [&program, &library].map(|path| path.to_str().unwrap());
        for part in paths.into_iter().chain(digests.iter().map(String::as_str)) {
            assert!(text.contains(part), "{part} is not in: {text}");
        }
        let text = shelf.refusal(&movie, &[library, program]);
        assert_eq!(text, top_session::PcfxBiosError::Unknown.to_string());
    });
}

#[test]
fn another_super_nintendo_cartridge_is_named_with_both_digests() {
    let shelf = Shelf::new();
    let rom = snes::reader_rom();
    let movie = record(snes::console(crate::snes::Board::default()));
    let mut other = rom.clone();
    other[0x4000] ^= 1;
    let no_cartridge = vec![0x5a; 0x123];
    for file in [other, no_cartridge] {
        let path = shelf.file("other.sfc", &file);
        let text = shelf.refusal(&movie, std::slice::from_ref(&path));
        for part in [&sha256(&rom), &sha256(&file), path.to_str().unwrap()] {
            assert!(text.contains(part), "{part} is not in: {text}");
        }
    }
}

#[test]
fn another_nes_cartridge_is_named_with_both_digests() {
    let shelf = Shelf::new();
    let rom = nes::reader_rom();
    let movie = record(nes::console());
    let mut other = rom.clone();
    other[0x2000] ^= 1;
    // The header is part of the file, and it says how the board is wired.
    let mut mirrored = rom.clone();
    mirrored[6] ^= 1;
    let no_cartridge = vec![0x5a; 0x123];
    for file in [other, mirrored, no_cartridge] {
        let path = shelf.file("other.nes", &file);
        let text = shelf.refusal(&movie, std::slice::from_ref(&path));
        for part in [&sha256(&rom), &sha256(&file), path.to_str().unwrap()] {
            assert!(text.contains(part), "{part} is not in: {text}");
        }
    }
}

#[test]
fn a_disk_takes_the_bios_of_its_adapter_from_the_folder() {
    let shelf = Shelf::new();
    let disk = fds::disk();
    let movie = record(fds::session(&disk, None));
    let media = [shelf.file("game.fds", &disk)];
    let text = shelf.refusal(&movie, &media);
    assert!(text.contains(&sha256(&fds::bios())), "{text}");

    shelf.file("bios/disksys.rom", &fds::bios());
    let machine = shelf.open(&movie, &media).unwrap();
    assert_eq!(play(machine, &movie), REPRODUCED);

    let mut other = disk.clone();
    other[16] ^= 1;
    let path = shelf.file("other.fds", &other);
    let text = shelf.refusal(&movie, std::slice::from_ref(&path));
    for part in [&sha256(&disk), &sha256(&other), path.to_str().unwrap()] {
        assert!(text.contains(part), "{part} is not in: {text}");
    }
}

#[test]
fn a_wrong_number_of_files_lists_what_the_movie_needs() {
    let shelf = Shelf::new();
    let rom = md_compositions::md_rom(0x1000, None);
    let movie = record(mega_drive(&rom));
    let text = shelf.refusal(&movie, &[]);
    assert!(text.contains("needs 1 media file(s) and 0"), "{text}");
    assert!(text.contains(&sha256(&rom)), "{text}");
}

#[test]
fn a_media_path_that_is_no_file_is_refused_before_it_is_read() {
    let shelf = Shelf::new();
    let movie = record(mega_drive(&md_compositions::md_rom(0x1000, None)));
    let missing = shelf.0.path().join("missing.md");
    let folder = shelf.0.path().join("bios");
    let mut paths = vec![missing, folder];
    if cfg!(unix) {
        paths.push("/dev/null".into());
    }
    for path in paths {
        let text = shelf.refusal(&movie, std::slice::from_ref(&path));
        let expected = format!("there is no media file at {}", path.display());
        assert_eq!(text, expected);
    }
}

#[test]
fn firmware_is_found_by_its_digest_and_named_when_it_is_missing() {
    let shelf = Shelf::new();
    let rom = gb::rom(0, 0, 0, &[0x18, 0xfe]);
    let mut boot = vec![0; MONO_BOOT_LEN];
    boot[..4].copy_from_slice(&[0x3e, 0x01, 0xe0, 0x50]); // LD A,1; LDH ($50),A
    let config = GbConfig {
        profile: GbProfile::DEFAULT_DMG,
        seed: GbConfig::DEFAULT_SEED,
        boot: BootSource::TestStub(boot.clone().into()),
    };
    let movie = record(GbSession::boot(config, rom.clone().into(), NonZeroU64::MIN).unwrap());
    let media = [shelf.file("game.gb", &rom)];

    let text = shelf.refusal(&movie, &media);
    assert!(text.contains(&sha256(&boot)), "{text}");

    shelf.file("bios/a name that says nothing.bin", &boot);
    let machine = shelf.open(&movie, &media).unwrap();
    assert_eq!(play(machine, &movie), REPRODUCED);
}

#[test]
fn a_32x_takes_its_three_boot_roms_from_the_folder() {
    let shelf = Shelf::new();
    let movie = record(x32::console::<true>(&[]));
    let media = [shelf.file("game.32x", &x32::cartridge())];
    let boot = crate::tests::mars::firmware();
    let images = [&boot.overlay[..], &boot.master[..], &boot.slave[..]];

    let text = shelf.refusal(&movie, &media);
    for image in images {
        assert!(text.contains(&sha256(image)), "{text}");
    }

    for (number, image) in images.into_iter().enumerate() {
        shelf.file(&format!("bios/{number}.bin"), image);
    }
    let machine = shelf.open(&movie, &media).unwrap();
    assert_eq!(play(machine, &movie), REPRODUCED);
}

/// The firmware is on disk in the form of real files, not as the board reads it.
#[test]
fn a_neo_geo_takes_its_firmware_from_the_folder_and_one_file_for_each_slot() {
    let shelf = Shelf::new();
    let mut cases = Vec::new();
    for (machine, files) in neogeo::machines_with_files() {
        let movie = record(machine);
        assert_eq!(neogeo::seat(&movie).law.core, "neogeo");
        let case = cases.len();
        let files = files.iter().enumerate();
        let media: Vec<_> = files
            .map(|(slot, bytes)| shelf.file(&format!("{case}-{slot}.neo"), bytes))
            .collect();
        cases.push((movie, media));
    }

    for (movie, media) in &cases {
        let text = shelf.refusal(movie, media);
        for image in &neogeo::seat(movie).consoles[0].firmware {
            assert!(text.contains(&hex(&image.digest)), "{text}");
        }
    }

    for (number, image) in neogeo::firmware_files().iter().enumerate() {
        shelf.file(&format!("bios/{number}.rom"), image);
    }
    for (movie, media) in &cases {
        let machine = shelf.open(movie, media).unwrap();
        assert_eq!(play(machine, movie), REPRODUCED);
    }

    // The files go by slot, and each one is named when it is in the wrong slot.
    let (movie, media) = cases.last().unwrap();
    let text = shelf.refusal(movie, &[]);
    for part in ["needs 2 media file(s) and 0", "1. slot1.p", "2. slot2.p"] {
        assert!(text.contains(part), "{part} is not in: {text}");
    }
    let swapped: Vec<_> = media.iter().rev().cloned().collect();
    let text = shelf.refusal(movie, &swapped);
    let files = media.iter().map(|path| path.to_str().unwrap());
    for part in files.chain(["slot1.p", "slot2.p"]) {
        assert!(text.contains(part), "{part} is not in: {text}");
    }
}

/// The movie names the set. The player gives its file or its folder.
#[test]
fn an_arcade_set_opens_from_its_file_or_its_folder() {
    use top_content::arcade::{CPS3_MARKER, MARKER};
    use top_session::arcade::NVRAM;

    let shelf = Shelf::new();
    let start = crate::family::arcade::fixtures::test_board();
    let movie = record(start.boot(None).unwrap());
    assert_eq!(neogeo::seat(&movie).law.core, "arcade");
    let folder = shelf.0.path().join("test_board");
    fs::create_dir(&folder).unwrap();
    shelf.file("test_board/board.arc", MARKER);
    for media in [shelf.file("board.arc", MARKER), folder] {
        let machine = shelf.open(&movie, &[media]).unwrap();
        assert_eq!(play(machine, &movie), REPRODUCED);
    }

    // The player's memory is another one, and it stays so.
    let media = [shelf.file("board.arc", MARKER)];
    let saves = shelf.0.path().join("saves");
    fs::create_dir(&saves).unwrap();
    let battery = start.file(&saves, NVRAM);
    fs::write(&battery, [0x11; 256]).unwrap();
    let files = ReplayFiles {
        media: &media,
        firmware: &shelf.0.path().join("bios"),
        staging: shelf.0.path(),
        saves: Some(&saves),
    };
    assert_eq!(play(open(&movie, files).unwrap(), &movie), REPRODUCED);
    assert_eq!(fs::read(&battery).unwrap(), [0x11; 256]);
    assert_eq!(fs::read_dir(&saves).unwrap().count(), 1);

    let other = shelf.file("other.arc", CPS3_MARKER);
    let text = shelf.refusal(&movie, &[other]);
    assert!(text.contains("not of the Arcade set test_board"), "{text}");

    // A name that is no set of ours is not repeated.
    let mut unknown = movie.clone();
    let Manifest::Bound { identity, seats } = &mut unknown.manifest else {
        panic!("a recorded movie has a bound manifest");
    };
    seats[0].consoles[0].name = "nobody".into();
    identity.seats[0].seat = seat_identity(&seats[0]);
    let text = shelf.refusal(&unknown, &media);
    assert_eq!(text, "the movie has other consoles");
}

#[test]
fn a_mega_cd_takes_its_discs_and_boot_roms_from_files() {
    let shelf = Shelf::new();
    let discs = ["first", "second"].map(|name| {
        shelf.file(
            &format!("{name}.bin"),
            &name.repeat(4096).as_bytes()[..8192],
        );
        let sheet = format!("FILE {name}.bin BINARY\nTRACK 01 MODE1/2048\nINDEX 01 00:00:00\n");
        shelf.file(&format!("{name}.cue"), sheet.as_bytes())
    });
    let import = |path: &PathBuf| {
        let streams = top_content::StreamOptions::default();
        top_content::stream_disc(path, &top_content::ImportOptions::new(), &streams).unwrap()
    };
    let tray = || {
        discs
            .iter()
            .map(|path| import(path).into_parts().0)
            .collect()
    };
    let bios = mcd::bios_image();
    let adapter = crate::tests::mars::firmware();
    let mega_cd = record(mcd::mega_cd(tray(), Some(0), false, None));
    let x32_cd = record(mcd::x32_cd(&[], tray(), None));

    let images = [
        &bios[..],
        &adapter.overlay[..],
        &adapter.master[..],
        &adapter.slave[..],
    ];
    let text = shelf.refusal(&mega_cd, &discs);
    assert!(text.contains(&sha256(&bios)), "{text}");
    let text = shelf.refusal(&x32_cd, &discs);
    for image in images {
        assert!(text.contains(&sha256(image)), "{text}");
    }

    for (number, image) in images.into_iter().enumerate() {
        shelf.file(&format!("bios/{number}.bin"), image);
    }
    let [first, second] = &discs;
    let swapped = [second.clone(), first.clone()];
    for movie in [&mega_cd, &x32_cd] {
        let machine = shelf.open(movie, &discs).unwrap();
        assert_eq!(play(machine, movie), REPRODUCED);
        let text = shelf.refusal(movie, &swapped);
        for path in &discs {
            let digest = hex(&import(path).fingerprint());
            for part in [digest.as_str(), path.to_str().unwrap()] {
                assert!(text.contains(part), "{part} is not in: {text}");
            }
        }
    }
}

#[test]
fn a_hucard_is_read_in_the_order_that_gives_the_card_of_the_movie() {
    let shelf = Shelf::new();
    let mut card = pce::reader_rom(0);
    // This reset vector is possible in both orders, so the player chose one.
    card.copy_within(..0x20, 0x7e7);
    card[0x1ffe..].fill(0xe7);
    let profile = top_core::pce::PceProfile::default();
    let accessories = top_core::pce::PceAccessories::default();
    let movie = record(pce::boot_pce(profile, &card, accessories));
    let reversed: Vec<u8> = card.iter().map(|byte| byte.reverse_bits()).collect();
    for (name, file) in [("cpu.pce", &card), ("reversed.pce", &reversed)] {
        let machine = shelf.open(&movie, &[shelf.file(name, file)]).unwrap();
        assert_eq!(play(machine, &movie), REPRODUCED, "{name}");
    }
}

#[test]
fn a_movie_that_no_family_here_opens_says_why() {
    let shelf = Shelf::new();
    let rom = md_compositions::md_rom(0x1000, None);
    let movie = record(mega_drive(&rom));
    let media = [shelf.file("game.md", &rom)];

    let mut unbound = movie.clone();
    unbound.manifest = Manifest::Unbound;
    let mut unknown = movie.clone();
    let Manifest::Bound { identity, seats } = &mut unknown.manifest else {
        panic!("a recorded movie has a bound manifest");
    };
    seats[0].law.core = "toaster".into();
    identity.seats[0].seat = seat_identity(&seats[0]);

    for (movie, part) in [
        (&unbound, "which machine"),
        (&unknown, "movies of toaster cannot be opened yet"),
    ] {
        let text = shelf.refusal(movie, &media);
        assert!(text.contains(part), "{text}");
        let report = serde_json::to_value(inspect(movie)).unwrap();
        assert_eq!(report["replay"]["supported"], false);
        assert_eq!(report["replay"]["reason"], text);
    }
}

#[test]
fn a_changed_anchor_stops_the_playback_at_its_field() {
    let shelf = Shelf::new();
    let rom = md_compositions::md_rom(0x1000, None);
    let mut movie = record(mega_drive(&rom));
    let mark = movie.anchors.last_mut().unwrap().seats[0].as_mut().unwrap();
    mark.state ^= 1;
    let machine = shelf.open(&movie, &[shelf.file("game.md", &rom)]).unwrap();
    let MovieEvent::Diverged(divergence) = play(machine, &movie) else {
        panic!("the changed anchor matched");
    };
    assert_eq!(divergence.at.turns, 4);
    assert_eq!(divergence.last_match.unwrap().turns, 0);
}

#[test]
fn the_report_names_the_machine_the_media_and_the_debugger() {
    let rom = md_compositions::md_rom(0x1000, None);
    let clock = VirtualClock::default();
    let mut recorder = rig(&clock, mega_drive(&rom), None);
    recorder.record();
    recorder.pad(&[Button::Up]);
    recorder.run(2);
    probe(&mut recorder, |probe| {
        probe
            .edit_memory(top_host_api::AddressSpace(3), 0x1000, &[1])
            .unwrap();
    })
    .unwrap();
    recorder.run(1);
    let movie = recorder.stop();

    let report = inspect(&movie);
    assert_eq!(report.title().unwrap().0, "test");
    let report = serde_json::to_value(report).unwrap();
    assert_eq!(report["start"]["kind"], "powerOn");
    assert_eq!(
        (&report["fields"], &report["endField"]),
        (&3.into(), &3.into())
    );
    let machine = &report["machines"][0];
    assert_eq!(machine["core"], "md");
    let image = &machine["consoles"][0]["media"][0];
    assert_eq!(image["scheme"], "SHA-256");
    assert_eq!(image["digest"], sha256(&rom));
    assert_eq!(image["size"], rom.len());
    assert_eq!(report["replay"]["mediaFiles"][0], *image);
    assert_eq!(report["replay"]["supported"], true);
    let fields: Vec<_> = report["anchors"]
        .as_array()
        .unwrap()
        .iter()
        .map(|anchor| anchor["field"].as_u64().unwrap())
        .collect();
    assert_eq!(fields, [0, 3]);
    assert_eq!(report["taint"][0]["field"], 2);
    assert_eq!(report["taint"][0]["reason"], "debugger");
}

/// The staging folder is the user's, so a test must not need it to exist.
#[test]
fn a_cartridge_movie_needs_no_staging_folder() {
    let shelf = Shelf::new();
    let rom = md_compositions::md_rom(0x1000, None);
    let movie = record(mega_drive(&rom));
    let media = [shelf.file("game.md", &rom)];
    let files = ReplayFiles {
        media: &media,
        firmware: Path::new("missing"),
        staging: Path::new("missing"),
        saves: None,
    };
    assert!(open(&movie, files).is_ok());
}
