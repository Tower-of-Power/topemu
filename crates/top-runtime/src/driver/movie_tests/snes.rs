// SPDX-License-Identifier: MPL-2.0
//! Movies of the Super Nintendo, replayed on the console that the manifest
//! describes (ADR-0042 §2.13).
use std::num::NonZeroU8;

use top_content::{
    firmware::snes::chips::ChipFirmware,
    snes::{SnesLoadOptions, SnesLoaderKind},
};
use top_core::snes::{
    NecChip, RtcPersistRecord, cart::Mapper, snes_cx4_synthetic_data_rom,
    snes_nec_digest_firmware_pair,
};
use top_host_api::{
    DevicePath, GunInput,
    clock::{CivilTime, ClockAct, ClockChoice, ClockStart, HostInstant},
};
use top_session::{SNES_PORT_KEYS, SnesBoot, SnesPeripheral, SnesSession};
use top_workbench::Mark;

use super::*;
use crate::{
    launch::snes::{CHIP_DATA, CHIP_PROGRAM, NEC, RTC, ReplayLaunchError, SnesMedia, from_movie},
    movie::RecordOffer,
    snes::{
        Board, BootMode, IplRequest, PowerOnPolicy, RtcChipKind, SnesLaunch,
        build_snes_session_from_bytes, rtc_image, start_rtc,
    },
    tests::Scratch,
};

const SAVE: [u8; 0x2000] = [0x3c; 0x2000];

/// Folds what the automatic read of the ports gives in each field into a
/// history byte, so that it matters when a button was held. It also counts the
/// fields, in the save as well, and the resets.
pub(super) fn reader_rom() -> Vec<u8> {
    let mut code = vec![
        0x78, // sei
        0xee, 0x11, 0x01, // inc $0111
        0xa9, 0x01, 0x8d, 0x00, 0x42, // the automatic read is on
    ];
    let field = 0x8000 + u16::try_from(code.len()).unwrap();
    code.extend([
        0xad, 0x12, 0x42, 0x10, 0xfb, // wait for the vertical blank
        0xad, 0x12, 0x42, 0x29, 0x01, 0xf0, 0xf9, // wait until the read starts
        0xad, 0x12, 0x42, 0x29, 0x01, 0xd0, 0xf9, // wait until it is over
        // Nine turns of a byte in each field, so that the next one is shifted.
        0xad, 0x12, 0x01, 0x0a, 0x69, 0x00, 0x8d, 0x12, 0x01,
    ]);
    for port in 0x18..0x20 {
        code.extend([
            0xad, 0x12, 0x01, // lda $0112
            0x0a, 0x69, 0x00, // asl a; adc #0
            0x4d, port, 0x42, // eor $4218 and up
            0x8d, 0x12, 0x01, // sta $0112
        ]);
    }
    code.extend([
        0xee, 0x10, 0x01, // inc $0110
        0xad, 0x10, 0x01, 0x8f, 0x00, 0x00, 0x70, // and to $70:0000
        0xad, 0x12, 0x42, 0x30, 0xfb, // wait for the end of the blank
        0x4c,
    ]);
    code.extend(field.to_le_bytes());

    let mut rom = vec![0; 0x8000];
    rom[..code.len()].copy_from_slice(&code);
    rom[0x7fc0..0x7fd5].copy_from_slice(b"TOPEMU MOVIE TEST    ");
    // LoROM with a battery, 32 KiB and 8 KiB of RAM.
    rom[0x7fd5..0x7fd9].copy_from_slice(&[0x20, 0x02, 0x05, 0x03]);
    rom[0x7fdc..0x7fe0].copy_from_slice(&[0x55, 0xaa, 0xaa, 0x55]);
    rom[0x7ffc..0x7ffe].copy_from_slice(&0x8000u16.to_le_bytes());
    rom
}

pub(super) fn console(board: Board) -> SnesSession {
    let launch = SnesLaunch {
        board,
        power: PowerOnPolicy::Seeded(7),
        initial_sram: Some(&SAVE),
        ..SnesLaunch::default()
    };
    build_snes_session_from_bytes(&reader_rom(), &SnesLoadOptions::default(), &launch)
        .unwrap()
        .0
}

fn replayer(cartridge: &[u8], movie: &BenchMovie) -> SnesSession {
    let movie = BenchMovie::decode(&movie.encode().unwrap()).unwrap();
    from_movie(
        &movie,
        SnesMedia {
            cartridge,
            ..SnesMedia::default()
        },
    )
    .unwrap()
}

fn replay_on(session: SnesSession, movie: &BenchMovie) -> (MovieEvent, u64) {
    let clock = VirtualClock::default();
    let mut player = rig(&clock, session, None);
    player.play(movie).unwrap();
    let event = player.paused_by();
    (event, hash(&mut player))
}

fn replay(movie: &BenchMovie) -> (MovieEvent, u64) {
    replay_on(replayer(&reader_rom(), movie), movie)
}

fn hash(rig: &mut Rig<'_>) -> u64 {
    rig.driver.session.state_hash().unwrap()
}

fn input(rig: &mut Rig<'_>, kind: HostEventKind) {
    let event = HostEvent { at: None, kind };
    rig.driver.command(Command::Input(event)).unwrap();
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
    for board in [Board::Ntsc3Chip213, Board::Pal1Chip213] {
        for here in [false, true] {
            let clock = VirtualClock::default();
            let start = || {
                let mut rig = rig(&clock, console(board), None);
                if here {
                    rig.run(2);
                    rig.pad(&[Button::Left]);
                    rig.run(1);
                }
                rig
            };
            let mut recorder = start();
            if here {
                let system = "test".into();
                let command = MovieCommand::RecordFromHere { system };
                recorder.movie(command).unwrap();
            } else {
                recorder.record();
            }
            let end = play(&mut recorder, true);
            let movie = recorder.stop();
            assert_eq!(matches!(movie.start, MovieStart::Cut(_)), here);
            assert_ne!(play(&mut start(), false), end, "the pad reaches the state");

            // The game counts its fields in the first byte, so a movie from
            // here has the save as the game left it, not as it was loaded.
            let session = replayer(&reader_rom(), &movie);
            let save = session.battery_ram().unwrap();
            assert_eq!(save[0] != SAVE[0], here);
            assert_eq!(save[1..], SAVE[1..]);
            assert_eq!(replay_on(session, &movie), (REPRODUCED, end));
        }
    }
}

/// Every device goes in while the game runs, is used, and comes out again.
#[test]
fn each_device_and_its_change_replay() {
    let clock = VirtualClock::default();
    let mouse = |port| HostEventKind::Mouse {
        port,
        dx: -23,
        dy: 17,
        buttons: 3,
    };
    let gun = |secondary| HostEventKind::Gun {
        port: 1,
        secondary,
        input: GunInput {
            x: 64,
            y: 100,
            offscreen: false,
            buttons: 1,
        },
    };
    let third_player = HostEventKind::TapPad {
        ea: false,
        port: 1,
        socket: 1,
        buttons: 1 << (Button::Up as u8),
    };
    let cases = [
        (0, "mouse", mouse(0)),
        (1, "mouse", mouse(1)),
        (1, "multitap", third_player),
        (1, "super-scope", gun(false)),
        (1, "justifier", gun(false)),
        (1, "dual-justifier", gun(true)),
    ];
    for (port, device, used) in cases {
        let change = |value: &str| HostEventKind::Option {
            key: SNES_PORT_KEYS[port].into(),
            value: value.into(),
        };
        let with_device = |rig: &mut Rig<'_>, used: Option<&HostEventKind>| {
            rig.run(1);
            input(rig, change(device));
            if let Some(used) = used {
                input(rig, used.clone());
            }
            rig.run(3);
            hash(rig)
        };
        let mut recorder = rig(&clock, console(Board::default()), None);
        recorder.record();
        let seen = with_device(&mut recorder, Some(&used));
        input(&mut recorder, change("pad"));
        recorder.run(2);
        let end = hash(&mut recorder);
        let movie = recorder.stop();
        assert_eq!(movie.log.records().len(), 3, "{device}");

        let mut unused = rig(&clock, console(Board::default()), None);
        assert_ne!(with_device(&mut unused, None), seen, "{device} is used");
        assert_eq!(replay(&movie), (REPRODUCED, end), "{device}");
    }
}

#[test]
fn a_soft_reset_replays() {
    let clock = VirtualClock::default();
    let play = |rig: &mut Rig<'_>, reset: bool| {
        rig.run(2);
        if reset {
            input(rig, HostEventKind::Reset(ResetKind::Soft));
        }
        rig.run(3);
        hash(rig)
    };
    let mut recorder = rig(&clock, console(Board::default()), None);
    recorder.record();
    let end = play(&mut recorder, true);
    let movie = recorder.stop();
    let mut without = rig(&clock, console(Board::default()), None);
    assert_ne!(play(&mut without, false), end);
    assert_eq!(replay(&movie), (REPRODUCED, end));
}

/// The movie with another anchor in the middle, and each record at the turn
/// that `turn` gives for its own. `None` drops it.
pub(super) fn edited(
    movie: &BenchMovie,
    (middle, marks): (u64, &[Option<Mark>]),
    turn: impl Fn(u64) -> Option<u64>,
) -> BenchMovie {
    let (manifest, start) = (movie.manifest.clone(), movie.start.clone());
    let mut recorder = Recorder::new(manifest, start, ANCHOR_INTERVAL).unwrap();
    let first = movie.anchors[0].seats.clone();
    recorder.anchor(first, None).unwrap();
    for now in 0..movie.end {
        if now == middle {
            recorder.anchor(marks.to_vec(), None).unwrap();
        }
        for record in movie.log.records() {
            if let Record::Input { seat, event, .. } = record
                && turn(record.turn()) == Some(now)
            {
                recorder.input(*seat, Time::snes_master(0), event.clone());
            }
        }
        recorder.end_turn();
    }
    let last = movie.anchors.last().unwrap().seats.clone();
    recorder.finish(Some(last)).unwrap()
}

#[test]
fn a_dropped_or_moved_record_diverges_at_the_first_anchor_after_it() {
    let clock = VirtualClock::default();
    let record = |rest| {
        let mut recorder = rig(&clock, console(Board::default()), None);
        recorder.record();
        recorder.run(2);
        recorder.pad(&[Button::Up]);
        recorder.run(3);
        recorder.pad(&[]);
        recorder.run(rest);
        recorder.stop()
    };
    let (short, long) = (record(5), record(15));
    let middle = (short.end, &short.anchors.last().unwrap().seats[..]);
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
        let mut session = console(Board::default());
        session.set_run_ahead(NonZeroU8::new(recorded));
        let mut recorder = rig(&clock, session, None);
        recorder.record();
        let end = play(&mut recorder, true);
        let movie = recorder.stop();

        let mut plain = rig(&clock, console(Board::default()), None);
        assert_eq!(play(&mut plain, true), end);
        let mut session = replayer(&reader_rom(), &movie);
        session.set_run_ahead(NonZeroU8::new(played));
        assert_eq!(replay_on(session, &movie), (REPRODUCED, end));
    }
}

/// A game with an S-RTC that was stored a day ago, as the launcher starts it.
/// Gives its ROM too, and what the host told the session of its clock.
fn clock_console() -> (Vec<u8>, SnesSession, ClockStart) {
    let chip = RtcChipKind::SharpSrtc;
    let stored = rtc_image(RtcPersistRecord::set_to(chip, CivilTime::Y2000), 400_000);
    let host = ClockChoice::Host(HostInstant {
        utc: 486_400,
        offset_seconds: 3600,
    });
    let start = start_rtc(chip, Some(&stored), host).unwrap();
    // The board looks at the last megabyte too, so the program is everywhere.
    let rom = reader_rom().repeat(160);
    let boot = SnesBoot {
        board: Board::default(),
        mapper: Mapper::SharpRtc,
        rom: rom.clone().into(),
        sram_len: SAVE.len(),
        battery_backed: true,
        initial_sram: Some(&SAVE),
        power: PowerOnPolicy::Zeroed,
        instance: NonZeroU64::MIN,
        ipl: IplRequest::OpenIpl,
        mode: BootMode::Play,
        peripherals: [SnesPeripheral::Pad; 2],
        machine_altering_options: Vec::new(),
    };
    let mut session = SnesSession::boot_with_rtc(boot, start.boot).unwrap();
    session.keep_rtc(start.keep.unwrap());
    session.set_clock_origin(start.origin.unwrap());
    let start = start.start.unwrap();
    session.set_clock_start(start.clone());
    (rom, session, start)
}

fn change_clock(rig: &mut Rig<'_>, act: ClockAct) {
    let path = DevicePath::CONSOLE;
    input(rig, HostEventKind::Clock { path, act });
}

/// The date of a stored clock, the time it was away and what the player sets
/// while the game runs all come from the movie.
#[test]
fn the_clock_of_the_cartridge_comes_from_the_movie() {
    let (rom, session, start) = clock_console();
    let clock = VirtualClock::default();
    let mut recorder = rig(&clock, session, None);
    recorder.record();
    for act in [
        ClockAct::Set(CivilTime::new(1_709_251_199).unwrap()),
        ClockAct::Advance(1),
    ] {
        recorder.run(1);
        change_clock(&mut recorder, act);
    }
    recorder.run(2);
    let end = hash(&mut recorder);
    let movie = recorder.stop();
    assert_eq!(movie.log.records().len(), 2);

    let Manifest::Bound { seats, .. } = &movie.manifest else {
        panic!("a recorded movie has a bound manifest");
    };
    let boot = &seats[0].consoles[0].boot;
    assert!(boot.iter().any(|(key, _)| key == RTC));
    for pair in start.to_boot() {
        assert!(boot.contains(&pair), "{pair:?}");
    }

    let session = replayer(&rom, &movie);
    assert_eq!(session.clock_start(), Some(&start));
    assert_eq!(session.battery_ram(), Some(&SAVE[..]));
    assert_eq!(replay_on(session, &movie), (REPRODUCED, end));
}

/// The disk answers at the host's time. A replay has no file, so the answer
/// must not reach the machine.
#[test]
fn a_clock_that_goes_to_its_file_while_a_movie_records_replays_without_one() {
    let (rom, session, _) = clock_console();
    let dir = Scratch::new();
    let path = dir.0.join("game.rtc");
    let clock = VirtualClock::default();
    let mut recorder = rig(&clock, session, None);
    let mut file = SaveRam::new(GgSeat::A, SaveWorker::start_writing(path.clone()).unwrap());
    file.auxiliary = Some(AuxiliarySave::SnesRtc);
    recorder.driver.saves.push(file);
    // Whether the clock is on its way to the file.
    let offered = |rig: &mut Rig<'_>| {
        rig.driver.poll_save(Duration::ZERO).unwrap();
        rig.driver.saves[0].pending
    };

    recorder.record();
    recorder.run(2);
    assert!(!offered(&mut recorder), "a tick is no reason to write");
    let date = CivilTime::new(1_709_251_199).unwrap();
    change_clock(&mut recorder, ClockAct::Set(date));
    recorder.run(1);
    assert!(offered(&mut recorder));
    let before = hash(&mut recorder);
    recorder.driver.settle_save();
    assert_eq!(hash(&mut recorder), before);
    assert!(!offered(&mut recorder), "the file has the date");
    assert!(path.exists());
    recorder.run(3);
    let end = hash(&mut recorder);
    let movie = recorder.stop();
    recorder.driver.close_saves(false).unwrap();

    // The last anchor is after the answer of the disk.
    assert_eq!(movie.anchors.last().unwrap().at.turns, movie.end);
    assert_eq!(replay_on(replayer(&rom, &movie), &movie), (REPRODUCED, end));
}

/// A cartridge with a chip and the images made for it, which have digests of
/// their own.
fn chip_cartridges() -> [(Vec<u8>, ChipFirmware); 2] {
    let mut dsp = reader_rom();
    dsp[0x7fd6] = 0x05;
    let chip = NecChip::Dsp1b;
    let pair = chip.canonical_pair();
    // The DSP counts through its program, which does nothing.
    let (program, data) = (vec![0; pair.program_bytes], vec![1; pair.data_bytes]);
    let nec = ChipFirmware::Nec {
        chip,
        expected: snes_nec_digest_firmware_pair(
            pair.stem,
            pair.program_role_id,
            pair.data_role_id,
            &program,
            &data,
        ),
        program,
        data,
    };

    let mut cx4 = reader_rom();
    cx4.resize(0x20_0000, 0);
    // Type $F3 with subtype $10, 2 MiB and no RAM.
    cx4[0x7fbf] = 0x10;
    cx4[0x7fd6..0x7fd9].copy_from_slice(&[0xf3, 0x0b, 0]);
    let (data, expected) = snes_cx4_synthetic_data_rom(&[0x12_3456]);
    [(dsp, nec), (cx4, ChipFirmware::Cx4 { expected, data })]
}

/// The movie has the chip, its ports and the digests of its images.
#[test]
fn a_cartridge_with_a_chip_replays_on_its_own_images_only() {
    for (rom, firmware) in chip_cartridges() {
        let (program, data) = match &firmware {
            ChipFirmware::Nec { program, data, .. } => (&program[..], &data[..]),
            ChipFirmware::Cx4 { data, .. } => (&[][..], &data[..]),
        };
        let is_nec = !program.is_empty();
        let launch = SnesLaunch {
            power: PowerOnPolicy::Seeded(7),
            initial_sram: is_nec.then_some(&SAVE[..]),
            chip: Some(&firmware),
            ..SnesLaunch::default()
        };
        for here in [false, true] {
            let options = SnesLoadOptions::default();
            let (session, _) = build_snes_session_from_bytes(&rom, &options, &launch).unwrap();
            let clock = VirtualClock::default();
            let mut recorder = rig(&clock, session, None);
            if here {
                recorder.run(2);
                let system = "test".into();
                let command = MovieCommand::RecordFromHere { system };
                recorder.movie(command).unwrap();
            } else {
                recorder.record();
            }
            let end = play(&mut recorder, true);
            let movie = recorder.stop();

            let Manifest::Bound { seats, .. } = &movie.manifest else {
                panic!("a recorded movie has a bound manifest");
            };
            let console = &seats[0].consoles[0];
            let roles: Vec<_> = console.firmware.iter().map(|image| &image.role).collect();
            let boot = &console.boot;
            let nec = boot.iter().find(|(key, _)| key == NEC);
            if is_nec {
                assert_eq!(roles, [CHIP_PROGRAM, CHIP_DATA]);
                // The DSP-1B in $20-3F.
                assert_eq!(nec.map(|(_, value)| &value[..]), Some(&[2, 1][..]));
            } else {
                assert_eq!(roles, [CHIP_DATA]);
                assert_eq!(nec, None);
            }

            let media = SnesMedia {
                cartridge: &rom,
                chip_program: program,
                chip_data: data,
                ..SnesMedia::default()
            };
            let session = from_movie(&movie, media).unwrap();
            assert_eq!(replay_on(session, &movie), (REPRODUCED, end));

            let missing = SnesMedia {
                chip_data: &[],
                ..media
            };
            assert!(matches!(
                from_movie(&movie, missing),
                Err(ReplayLaunchError::MissingMedia(CHIP_DATA))
            ));
            let zeros = vec![0; data.len()];
            let other = SnesMedia {
                chip_data: &zeros,
                ..media
            };
            assert!(matches!(
                from_movie(&movie, other),
                Err(ReplayLaunchError::Mismatch(Mismatch::Firmware(role))) if role == CHIP_DATA
            ));
        }
    }
}

#[test]
fn a_console_with_a_part_that_no_movie_holds_is_refused_by_name() {
    use crate::snes::{
        SnesXbandLaunch, XbandFirmwareProfile, build_snes_xband_session_with_spec,
        resolve_snes_for_loader,
    };
    use top_core::snes::{snes_xband_digest_firmware, snes_xband_synthetic_rom};

    let profile = XbandFirmwareProfile::UsaV101;
    let firmware = snes_xband_synthetic_rom(profile, &[0x80, 0xfe], 0x8000, 0x10);
    let spec = snes_xband_digest_firmware("movie-xband", profile, &firmware);
    let options = SnesLoadOptions::default();
    let game = resolve_snes_for_loader(&reader_rom(), &options, SnesLoaderKind::Headless).unwrap();
    let launch = SnesXbandLaunch::default();
    let session =
        build_snes_xband_session_with_spec(&spec, false, &firmware, &game, &launch).unwrap();

    let clock = VirtualClock::default();
    let mut rig = rig(&clock, session, None);
    rig.driver.debug_status();
    rig.driver.publish_status();
    assert_eq!(rig.driver.status.record_offer, RecordOffer::Part("XBAND"));
    let system = "test".into();
    let refused = refusal(rig.movie(MovieCommand::RecordFromPowerOn { system }));
    assert_eq!(refused, MovieRefusal::Part("XBAND"));
    assert_eq!(refused.to_string(), "movies cannot hold XBAND yet");
}
