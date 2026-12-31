// SPDX-License-Identifier: MPL-2.0
//! Movies of the NES, the Famicom and the Famicom Disk System, replayed on the
//! console that the manifest describes (ADR-0042 §2.13).
use top_host_api::GunInput;
use top_session::{
    NES_CONSOLE_KEY, NES_EXPANSION_AUDIO_MOD_KEY, NES_JOYPAD, NES_OVERSCAN_CROP_KEY, NES_PORT_KEYS,
    NES_POWER_ON_RAM_KEY, NES_REGION_KEY, NES_SPRITE_LIMIT_KEY, NES_ZAPPER, NesConsoleChoice,
    NesCropPreset, NesPowerOnRamChoice, NesRegionChoice, NesSession, nes_port_device_from_option,
};
use top_workbench::Mark;

use super::{snes::edited, *};
use crate::{
    launch::nes::{CROP, NesMedia, from_movie},
    movie::RecordOffer,
    nes::{NesLaunch, build_nes_session_from_bytes, fds_tests as fds},
    tests::Scratch,
};

const SAVE: [u8; 0x2000] = [0x3c; 0x2000];

/// Folds every read of both ports into a history byte, 32 of each in every
/// field, so that it matters when a button was held. It also counts the
/// resets, and the fields in the RAM with the battery.
///
/// The history is a sum modulo 255 that doubles before each read. A line that
/// is held for whole fields does not cancel itself out in it.
pub(super) fn reader_rom() -> Vec<u8> {
    let mut code = vec![0x78, 0xd8, 0xe6, 0x11]; // sei; cld; inc $11
    let field = 0xc000 + u16::try_from(code.len()).unwrap();
    code.extend([
        0x2c, 0x02, 0x20, 0x10, 0xfb, // wait for the vertical blank
        0xa9, 0x01, 0x8d, 0x16, 0x40, // strobe the ports
        0xa9, 0x00, 0x8d, 0x16, 0x40, //
        0xa2, 0x20, // ldx #32
    ]);
    let read = code.len();
    for port in [0x16, 0x17] {
        code.extend([
            0xa5, 0x10, // lda $10
            0x0a, 0x69, 0x00, // asl a; adc #0
            0x6d, port, 0x40, // adc $4016 or $4017
            0x69, 0x00, // adc #0
            0x85, 0x10, // sta $10
        ]);
    }
    code.push(0xca); // dex
    let back = i8::try_from(read).unwrap() - i8::try_from(code.len() + 2).unwrap();
    code.extend([0xd0, back.cast_unsigned()]); // bne to the first read
    code.extend([
        // Once more, so that the next field finds it doubled.
        0xa5, 0x10, 0x0a, 0x69, 0x00, 0x85, 0x10, //
        0xee, 0x00, 0x60, // inc $6000
        0x4c,
    ]);
    code.extend(field.to_le_bytes());
    let rti = 0xc000 + u16::try_from(code.len()).unwrap();
    code.push(0x40);

    // 16 KiB of program, RAM for the tiles, and 8 KiB with a battery.
    let mut rom = vec![0xea; 16 + 0x4000];
    rom[..16].copy_from_slice(b"NES\x1a\x01\x00\x02\x00\x01\0\0\0\0\0\0\0");
    rom[16..16 + code.len()].copy_from_slice(&code);
    for (slot, vector) in rom[16 + 0x3ffa..]
        .chunks_exact_mut(2)
        .zip([rti, 0xc000, rti])
    {
        slot.copy_from_slice(&vector.to_le_bytes());
    }
    rom
}

/// The number of the session is not one that a replay gives.
fn settings() -> NesLaunch<'static> {
    NesLaunch {
        power_on_ram: NesPowerOnRamChoice::Seeded,
        initial_battery: Some(&SAVE),
        instance: NonZeroU64::new(9).unwrap(),
        ..NesLaunch::default()
    }
}

fn boot(launch: &NesLaunch<'_>) -> NesSession {
    build_nes_session_from_bytes(&reader_rom(), launch).unwrap()
}

pub(super) fn console() -> NesSession {
    boot(&settings())
}

fn replayer(media: NesMedia<'_>, movie: &BenchMovie) -> NesSession {
    let movie = BenchMovie::decode(&movie.encode().unwrap()).unwrap();
    from_movie(&movie, media).unwrap()
}

fn cartridge_replayer(movie: &BenchMovie) -> NesSession {
    let media = NesMedia {
        image: &reader_rom(),
        bios: &[],
    };
    replayer(media, movie)
}

fn disk_replayer(movie: &BenchMovie) -> NesSession {
    let media = NesMedia {
        image: &fds::disk(),
        bios: &fds::bios(),
    };
    replayer(media, movie)
}

fn replay_on(session: NesSession, movie: &BenchMovie) -> (MovieEvent, u64) {
    let clock = VirtualClock::default();
    let mut player = rig(&clock, session, None);
    player.play(movie).unwrap();
    let event = player.paused_by();
    (event, hash(&mut player))
}

fn replay(movie: &BenchMovie) -> (MovieEvent, u64) {
    replay_on(cartridge_replayer(movie), movie)
}

fn hash(rig: &mut Rig<'_>) -> u64 {
    rig.driver.session.state_hash().unwrap()
}

fn record_from_here(rig: &mut Rig<'_>) {
    let system = "test".into();
    rig.movie(MovieCommand::RecordFromHere { system }).unwrap();
}

fn give(rig: &mut Rig<'_>, kind: HostEventKind) -> Result<Reply, CommandError> {
    let event = HostEvent { at: None, kind };
    rig.driver.command(Command::Input(event))
}

fn input(rig: &mut Rig<'_>, kind: HostEventKind) {
    give(rig, kind).unwrap();
}

fn option(key: &str, value: &str) -> HostEventKind {
    HostEventKind::Option {
        key: key.into(),
        value: value.into(),
    }
}

fn gun(x: u16, y: u16) -> HostEventKind {
    HostEventKind::Gun {
        port: 1,
        secondary: false,
        input: GunInput {
            x,
            y,
            offscreen: false,
            buttons: 1,
        },
    }
}

/// Eight fields. The pad is held in the middle ones, or not at all.
fn play(rig: &mut Rig<'_>, held: bool) -> u64 {
    rig.run(3);
    rig.pad(if held { &[Button::Up] } else { &[] });
    rig.run(3);
    rig.pad(&[]);
    rig.run(2);
    hash(rig)
}

#[test]
fn recordings_from_power_on_and_from_a_state_replay_on_the_console_of_the_manifest() {
    let regions = [NesRegionChoice::Auto, NesRegionChoice::Pal];
    let consoles = [NesConsoleChoice::FamicomRf, NesConsoleChoice::AvFamicom];
    let regions = regions.map(|region| NesLaunch {
        region,
        ..settings()
    });
    let consoles = consoles.map(|console| NesLaunch {
        console,
        ..settings()
    });
    for launch in regions.into_iter().chain(consoles) {
        for here in [false, true] {
            let clock = VirtualClock::default();
            let start = || {
                let mut rig = rig(&clock, boot(&launch), None);
                if here {
                    rig.run(2);
                    rig.pad(&[Button::Left]);
                    rig.run(1);
                }
                rig
            };
            let mut recorder = start();
            if here {
                record_from_here(&mut recorder);
            } else {
                recorder.record();
            }
            let end = play(&mut recorder, true);
            let movie = recorder.stop();
            assert_eq!(matches!(movie.start, MovieStart::Cut(_)), here);
            assert_ne!(play(&mut start(), false), end, "the pad reaches the state");

            // Also in a movie from here: the game has already written there,
            // and those bytes are in the state.
            let session = cartridge_replayer(&movie);
            assert_eq!(session.power_on_save(), Some(&SAVE[..]));
            assert_eq!(replay_on(session, &movie), (REPRODUCED, end));
        }
    }
}

/// A console, a port, a device for it and an input of that device.
type Device = (NesConsoleChoice, usize, &'static str, HostEventKind);

fn devices() -> Vec<Device> {
    use NesConsoleChoice::{AvFamicom, FamicomRf, Nes001};

    let mouse = |port| HostEventKind::Mouse {
        port,
        dx: -23,
        dy: 17,
        buttons: 1,
    };
    let mat = |port| HostEventKind::Pad {
        port,
        buttons: 0x05a5,
    };
    let paddle = HostEventKind::Paddle {
        port: 1,
        position: 0x80,
        fire: true,
    };
    let pad = |port, socket| HostEventKind::TapPad {
        ea: port == 0,
        port,
        socket,
        buttons: 1 << (Button::Up as u8),
    };
    vec![
        (Nes001, 1, "zapper", gun(64, 100)),
        (Nes001, 0, "four-score", pad(0, 2)),
        (Nes001, 1, "vaus", paddle.clone()),
        (Nes001, 0, "power-pad-a", mat(0)),
        (Nes001, 1, "power-pad-b", mat(1)),
        (Nes001, 0, "snes-mouse", mouse(0)),
        (FamicomRf, 1, "zapper", gun(64, 100)),
        (FamicomRf, 1, "hori-4p", pad(1, 3)),
        (FamicomRf, 1, "vaus", paddle),
        (FamicomRf, 1, "family-trainer-a", mat(1)),
        (FamicomRf, 1, "family-trainer-b", mat(1)),
        (FamicomRf, 1, "snes-mouse", mouse(1)),
        (AvFamicom, 0, "four-score", pad(0, 3)),
        (AvFamicom, 1, "hori-4p", pad(1, 1)),
        (AvFamicom, 1, "snes-mouse", mouse(1)),
    ]
}

/// Every device goes in while the game runs, is used, and comes out again. A
/// movie that begins with the device in its port replays too.
#[test]
fn each_device_and_its_change_replay() {
    let clock = VirtualClock::default();
    for (console, port, device, used) in devices() {
        let what = format!("{console:?}, {device}");
        let start = || {
            let launch = NesLaunch {
                console,
                ..settings()
            };
            rig(&clock, boot(&launch), None)
        };
        let change = |value| option(NES_PORT_KEYS[port], value);
        let with_device = |rig: &mut Rig<'_>, used: Option<&HostEventKind>| {
            rig.run(1);
            input(rig, change(device));
            if let Some(used) = used {
                input(rig, used.clone());
            }
            rig.run(3);
            hash(rig)
        };
        let mut recorder = start();
        recorder.record();
        let seen = with_device(&mut recorder, Some(&used));
        input(&mut recorder, change("pad"));
        recorder.run(2);
        let end = hash(&mut recorder);
        let movie = recorder.stop();
        assert_eq!(movie.log.records().len(), 3, "{what}");
        assert_ne!(with_device(&mut start(), None), seen, "{what} is used");
        assert_eq!(replay(&movie), (REPRODUCED, end), "{what}");

        let mut recorder = start();
        with_device(&mut recorder, None);
        record_from_here(&mut recorder);
        input(&mut recorder, used);
        recorder.run(3);
        let end = hash(&mut recorder);
        let movie = recorder.stop();
        assert_eq!(replay(&movie), (REPRODUCED, end), "{what} from here");
    }
}

/// The devices that were chosen before the start wait in the queue of the
/// console, so a replay has to queue the same changes.
#[test]
fn devices_that_were_chosen_before_the_start_replay() {
    use NesConsoleChoice::{AvFamicom, Nes001};

    let tap = |port, socket| HostEventKind::TapPad {
        ea: port == 0,
        port,
        socket,
        buttons: 1 << (Button::Up as u8),
    };
    let alone = devices().into_iter().map(|(console, port, device, used)| {
        let mut ports = ["pad"; 2];
        ports[port] = device;
        (console, ports, used)
    });
    let pairs = [
        (Nes001, ["pad", "four-score"], tap(1, 2)),
        (Nes001, ["four-score", "four-score"], tap(0, 3)),
        (Nes001, ["zapper", "four-score"], tap(0, 2)),
        (Nes001, ["four-score", "zapper"], gun(64, 100)),
        (Nes001, ["power-pad-a", "zapper"], gun(64, 100)),
        (AvFamicom, ["four-score", "hori-4p"], tap(0, 2)),
        (AvFamicom, ["four-score", "zapper"], gun(64, 100)),
    ];
    let clock = VirtualClock::default();
    for (console, ports, used) in alone.chain(pairs) {
        let what = format!("{console:?}, {ports:?}");
        let launch = NesLaunch {
            console,
            port_devices: ports.map(|device| nes_port_device_from_option(device).unwrap()),
            ..settings()
        };
        let play = |rig: &mut Rig<'_>, given: bool| {
            rig.run(1);
            if given {
                input(rig, used.clone());
            }
            rig.run(3);
            hash(rig)
        };
        let mut recorder = rig(&clock, boot(&launch), None);
        recorder.record();
        let end = play(&mut recorder, true);
        let movie = recorder.stop();
        let mut unused = rig(&clock, boot(&launch), None);
        assert_ne!(play(&mut unused, false), end, "{what} is used");
        assert_eq!(replay(&movie), (REPRODUCED, end), "{what}");
    }
}

#[test]
fn the_microphone_of_a_famicom_and_a_soft_reset_replay() {
    let clock = VirtualClock::default();
    let microphone = HostEventKind::Pad {
        port: 1,
        buttons: 1 << (Button::X as u8),
    };
    for used in [microphone, HostEventKind::Reset(ResetKind::Soft)] {
        let start = || {
            let launch = NesLaunch {
                console: NesConsoleChoice::FamicomRf,
                ..settings()
            };
            rig(&clock, boot(&launch), None)
        };
        let play = |rig: &mut Rig<'_>, given: bool| {
            rig.run(2);
            if given {
                input(rig, used.clone());
            }
            rig.run(3);
            hash(rig)
        };
        let mut recorder = start();
        recorder.record();
        let end = play(&mut recorder, true);
        let movie = recorder.stop();
        assert_ne!(play(&mut start(), false), end, "{used:?}");
        assert_eq!(replay(&movie), (REPRODUCED, end), "{used:?}");
    }
}

/// A gun points inside the part of the picture that is shown, so that part and
/// its changes belong to the movie.
#[test]
fn the_crop_that_a_light_gun_points_inside_replays() {
    let clock = VirtualClock::default();
    let mut seen = Vec::new();
    for crop in [NesCropPreset::Off, NesCropPreset::All8] {
        let launch = NesLaunch {
            crop,
            port_devices: [NES_JOYPAD, NES_ZAPPER],
            ..settings()
        };
        let mut recorder = rig(&clock, boot(&launch), None);
        recorder.record();
        recorder.run(1);
        input(&mut recorder, gun(64, 100));
        recorder.run(2);
        seen.push(hash(&mut recorder));
        input(&mut recorder, option(NES_OVERSCAN_CROP_KEY, "ntsc-8"));
        input(&mut recorder, gun(32, 100));
        recorder.run(2);
        let end = hash(&mut recorder);
        let movie = recorder.stop();

        let Manifest::Bound { seats, .. } = &movie.manifest else {
            panic!("a recorded movie has a bound manifest");
        };
        let shown = (CROP.to_owned(), crop.as_str().as_bytes().to_vec());
        assert!(seats[0].consoles[0].boot.contains(&shown));
        assert_eq!(replay(&movie), (REPRODUCED, end), "{crop:?}");
    }
    assert_ne!(seen[0], seen[1], "the crop moves the aim");
}

/// The sprite limit may be off from the start or change on the way.
#[test]
fn the_sprite_limit_replays() {
    let clock = VirtualClock::default();
    for off in [false, true] {
        let mut launch = settings();
        if off {
            launch
                .machine_altering_options
                .push(NES_SPRITE_LIMIT_KEY.into());
        }
        let mut recorder = rig(&clock, boot(&launch), None);
        recorder.record();
        recorder.run(2);
        let other = if off { "off" } else { "on" };
        input(&mut recorder, option(NES_SPRITE_LIMIT_KEY, other));
        recorder.run(2);
        let end = hash(&mut recorder);
        let movie = recorder.stop();
        assert_eq!(replay(&movie), (REPRODUCED, end));
    }
}

#[test]
fn a_dropped_or_moved_record_diverges_at_the_first_anchor_after_it() {
    let clock = VirtualClock::default();
    let record = |rest| {
        let mut recorder = rig(&clock, console(), None);
        recorder.record();
        recorder.run(2);
        recorder.pad(&[Button::Up]);
        recorder.run(3);
        recorder.pad(&[]);
        recorder.run(rest);
        recorder.stop()
    };
    let (short, long) = (record(5), record(15));
    let marks: &[Option<Mark>] = &short.anchors.last().unwrap().seats;
    let middle = (short.end, marks);
    assert_eq!((short.end, long.end), (10, 20));

    let same = edited(&long, middle, Some);
    assert_eq!(replay(&same).0, REPRODUCED);
    let dropped = edited(&long, middle, |turn| (turn != 2).then_some(turn));
    let moved = edited(&long, middle, |turn| Some(turn + u64::from(turn == 5)));
    for movie in [dropped, moved] {
        let MovieEvent::Diverged(divergence) = replay(&movie).0 else {
            panic!("another input gives the same machine");
        };
        assert_eq!(divergence.at.turns, 10);
        assert_eq!(divergence.last_match.map(|at| at.turns), Some(0));
    }
}

#[test]
fn run_ahead_changes_nothing_in_a_movie() {
    let clock = VirtualClock::default();
    for (recorded, played) in [(0, 2), (2, 0), (2, 2)] {
        let mut session = console();
        session.set_run_ahead(recorded).unwrap();
        let mut recorder = rig(&clock, session, None);
        recorder.record();
        let end = play(&mut recorder, true);
        let movie = recorder.stop();

        let mut plain = rig(&clock, console(), None);
        assert_eq!(play(&mut plain, true), end);
        let mut session = cartridge_replayer(&movie);
        session.set_run_ahead(played).unwrap();
        assert_eq!(replay_on(session, &movie), (REPRODUCED, end));
    }
}

/// The disk answers at the host's time. A replay has no file, so the answer
/// must not reach the machine.
#[test]
fn a_save_that_goes_to_its_file_while_a_movie_records_replays_without_one() {
    type Replayer = fn(&BenchMovie) -> NesSession;
    let disk = fds::session(&fds::disk(), None);
    let cases: [(_, Replayer); 2] = [(console(), cartridge_replayer), (disk, disk_replayer)];
    for (session, replayer) in cases {
        let opening = session.power_on_save().unwrap().to_vec();
        let dir = Scratch::new();
        let path = dir.0.join("game.sav");
        let clock = VirtualClock::default();
        let mut recorder = rig(&clock, session, None);
        let worker = SaveWorker::start_writing(path.clone()).unwrap();
        recorder.driver.saves.push(SaveRam::new(GgSeat::A, worker));

        recorder.record();
        recorder.run(4);
        recorder.driver.poll_save(Duration::ZERO).unwrap();
        assert!(recorder.driver.saves[0].pending, "the game has written");
        let before = hash(&mut recorder);
        recorder.driver.settle_save();
        assert_eq!(hash(&mut recorder), before);
        let written = std::fs::read(&path).unwrap();
        assert_ne!(written, opening);
        recorder.run(3);
        let end = hash(&mut recorder);
        let movie = recorder.stop();
        recorder.driver.close_saves(false).unwrap();

        // The last anchor is after the answer of the disk.
        assert_eq!(movie.anchors.last().unwrap().at.turns, movie.end);
        let session = replayer(&movie);
        assert_eq!(session.power_on_save(), Some(&opening[..]));
        assert_eq!(replay_on(session, &movie), (REPRODUCED, end));
        assert_eq!(std::fs::read(&path).unwrap(), written);
    }
}

#[test]
fn the_sides_of_a_disk_and_their_changes_replay() {
    let clock = VirtualClock::default();
    let start = || rig(&clock, fds::session(&fds::disk(), None), None);
    let change = |rig: &mut Rig<'_>, side| {
        rig.run(1);
        input(rig, HostEventKind::DiscEjected(true));
        input(rig, HostEventKind::DiscIndex(side));
        rig.run(1);
        input(rig, HostEventKind::DiscEjected(false));
        rig.run(4);
        hash(rig)
    };
    for here in [false, true] {
        let mut recorder = start();
        if here {
            // The other side is in the drive, and the program has written.
            change(&mut recorder, 1);
            record_from_here(&mut recorder);
        } else {
            recorder.record();
        }
        let end = change(&mut recorder, u32::from(!here));
        let movie = recorder.stop();
        assert_eq!(movie.log.records().len(), 3);
        let replayed = replay_on(disk_replayer(&movie), &movie);
        assert_eq!(replayed, (REPRODUCED, end), "from here: {here}");
    }
    assert_ne!(change(&mut start(), 0), change(&mut start(), 1));
}

/// These options turn the console off and on again. The battery then holds
/// what the host has confirmed, which no movie says.
#[test]
fn a_choice_that_starts_the_console_again_is_refused_while_a_movie_records() {
    let clock = VirtualClock::default();
    let mut recorder = rig(&clock, console(), None);
    recorder.record();
    recorder.run(3);
    let before = hash(&mut recorder);
    for (key, value) in [
        (NES_REGION_KEY, "pal"),
        (NES_CONSOLE_KEY, "famicom"),
        (NES_POWER_ON_RAM_KEY, "all-ff"),
        (NES_EXPANSION_AUDIO_MOD_KEY, "nes001-mod"),
    ] {
        let refused = refusal(give(&mut recorder, option(key, value)));
        assert_eq!(refused, MovieRefusal::Restart, "{key}");
        assert_eq!(
            refused.to_string(),
            "this starts the console again, which no movie can hold yet"
        );
        assert_eq!(hash(&mut recorder), before, "{key}");
    }
    assert_eq!(recorder.mode(), Some(MovieMode::Recording));
    recorder.run(3);
    let end = hash(&mut recorder);
    let movie = recorder.stop();
    assert!(movie.log.records().is_empty());
    assert_eq!(replay(&movie), (REPRODUCED, end));
}

/// Without a movie the console starts again, and a movie from there is of the
/// console that it became.
#[test]
fn a_console_that_was_started_again_records_from_here() {
    let clock = VirtualClock::default();
    for (key, value) in [
        (NES_REGION_KEY, "pal"),
        (NES_CONSOLE_KEY, "famicom"),
        (NES_POWER_ON_RAM_KEY, "all-ff"),
        (NES_EXPANSION_AUDIO_MOD_KEY, "nes001-mod"),
    ] {
        let mut recorder = rig(&clock, console(), None);
        recorder.run(3);
        input(&mut recorder, option(key, value));
        recorder.run(2);
        record_from_here(&mut recorder);
        let end = play(&mut recorder, true);
        let movie = recorder.stop();
        assert_eq!(replay(&movie), (REPRODUCED, end), "{key}");
    }
}

#[test]
fn a_console_with_a_part_that_no_movie_holds_is_refused_by_name() {
    let clock = VirtualClock::default();
    let launch = NesLaunch {
        console: NesConsoleChoice::FamicomRf,
        family_basic: true,
        ..settings()
    };
    let mut rig = rig(&clock, boot(&launch), None);
    rig.driver.debug_status();
    rig.driver.publish_status();
    let part = "Family BASIC";
    assert_eq!(rig.driver.status.record_offer, RecordOffer::Part(part));
    let system = "test".into();
    let refused = refusal(rig.movie(MovieCommand::RecordFromPowerOn { system }));
    assert_eq!(refused, MovieRefusal::Part(part));
    assert_eq!(refused.to_string(), "movies cannot hold Family BASIC yet");
}
