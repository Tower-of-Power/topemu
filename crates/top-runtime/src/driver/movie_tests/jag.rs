// SPDX-License-Identifier: MPL-2.0
//! Movies of the Jaguar with a cartridge, replayed on the console that the
//! manifest describes (ADR-0042 §2.13). The boot ROMs are of this project.
use std::{fs, thread};

use top_core::jag::{
    Cartridge, CartridgeFormat, ClockScale, Console as Class, Controller, Executable,
    ExecutionProfile, Firmware, JagOptions, JagStandard, Sideload,
};
use top_workbench::SeatManifest;

use super::{
    a2600::state,
    mcd::{boot, edited, first_difference, saves},
    *,
};
use crate::launch::jag::{
    JagLaunch, JagRuntime,
    replay::{
        BOOT_ROM, CARTRIDGE, CLOCK_SCALE, CONSOLE, EEPROM, IDLE_LOOP_SKIP, PORTS, RecordedFirmware,
        ReplayLaunchError, STANDARD, cartridge, cartridge_of_movie, from_manifest, from_movie,
    },
};

/// `MOVE.W #value,(address).L`
fn store(code: &mut Vec<u8>, address: u32, value: u16) {
    code.extend([0x33, 0xfc]);
    code.extend(value.to_be_bytes());
    code.extend(address.to_be_bytes());
}

/// One command to the EEPROM of the cartridge, the first bit of `bits` first.
fn eeprom(code: &mut Vec<u8>, bits: u32, count: u32) {
    store(code, 0xf1_5000, 0);
    for bit in (0..count).rev() {
        store(code, 0xf1_4800, u16::from((bits >> bit) & 1 != 0));
    }
}

/// A boot ROM that folds what both ports answer into RAM for ever, with four
/// rows of each port and one row of each of two sockets of a Team Tap. With
/// `save`, it first writes `$1234` to the first word of the EEPROM.
fn boot_rom(save: bool) -> Vec<u8> {
    let mut code = vec![0, 0x20, 0, 0, 0, 0xe0, 0, 8]; // SP and PC
    for (address, value) in [
        (0xf0_0000, 0x001b), // MEMCON1
        (0xf0_0002, 0x100c), // MEMCON2
        (0xf0_002e, 844),    // clocks of a half line
        (0xf0_003e, 523),    // half lines of a field
        (0xf0_0028, 1),
    ] {
        store(&mut code, address, value);
    }
    if save {
        eeprom(&mut code, 0b1_0011_0000, 9); // EWEN
        eeprom(&mut code, (0b1_0100_0000 << 16) | 0x1234, 25); // WRITE
    }
    code.extend([0x72, 0, 0x74, 0]); // MOVEQ #0,D1; MOVEQ #0,D2
    let start = code.len();
    for rows in [0x817e, 0x81bd, 0x81db, 0x81e7, 0x81f4, 0x81fa] {
        store(&mut code, 0xf1_4000, rows);
        code.extend([0x20, 0x39, 0, 0xf1, 0x40, 0]); // MOVE.L $F14000,D0
        code.extend([0xe3, 0x99, 0xd2, 0x80]); // ROL.L #1,D1; ADD.L D0,D1
        code.extend([0xd4, 0x81]); // ADD.L D1,D2
    }
    code.extend([0x23, 0xc2, 0, 0, 0x40, 0]); // MOVE.L D2,$4000
    let back = i16::try_from(start).unwrap() - i16::try_from(code.len() + 2).unwrap();
    code.extend([0x60, 0]); // BRA.W to the first store
    code.extend(back.to_be_bytes());
    code
}

/// The file of the cartridge in the consoles below.
pub(super) fn image() -> Vec<u8> {
    vec![0x5a; 0x2000]
}

fn parsed(image: &[u8]) -> Cartridge {
    Cartridge::parse(image, CartridgeFormat::Raw).unwrap()
}

fn launch(save: bool) -> JagLaunch {
    JagLaunch::bare(Firmware::synthetic(&boot_rom(save)), parsed(&image()))
}

/// A console whose memory depends on when each control was held.
pub(super) fn console() -> JagRuntime {
    launch(false).without_saves().unwrap()
}

/// The frames of a machine that is built without optimization exceed the
/// 2 MiB stack of a test thread. The runtime has the same size as this.
pub(super) fn on_a_large_stack(test: impl FnOnce() + Send + 'static) {
    let builder = thread::Builder::new().stack_size(8 << 20);
    builder.spawn(test).unwrap().join().unwrap();
}

fn row(movie: &BenchMovie) -> SeatManifest {
    let Manifest::Bound { seats, .. } = &movie.manifest else {
        panic!("a recorded movie has a bound manifest");
    };
    seats[0].clone()
}

fn mismatch(result: Result<JagRuntime, ReplayLaunchError>) -> Mismatch {
    match result.err() {
        Some(ReplayLaunchError::Mismatch(mismatch)) => mismatch,
        other => panic!("expected a mismatch, got {other:?}"),
    }
}

/// Play `movie` on a console from its manifest.
fn replay(movie: &BenchMovie, mut host: JagLaunch, lead: u8) -> (MovieEvent, (Time, u64)) {
    let movie = BenchMovie::decode(&movie.encode().unwrap()).unwrap();
    host.run_ahead = lead;
    let clock = VirtualClock::default();
    let mut player = rig(&clock, from_movie(&movie, host).unwrap(), None);
    player.play(&movie).unwrap();
    (player.paused_by(), state(&mut player))
}

fn send(rig: &mut Rig<'_>, kind: HostEventKind) {
    let event = HostEvent { at: None, kind };
    rig.driver.command(Command::Input(event)).unwrap();
}

fn attach(rig: &mut Rig<'_>, port: u32, device: Controller) {
    let device = device as u8;
    send(rig, HostEventKind::JagAttach { port, device });
}

/// The records of `movie` without the one at `dropped`, each at its own turn.
fn without(movie: &BenchMovie, dropped: usize) -> Vec<(usize, u64)> {
    let records = movie.log.records().iter().enumerate();
    records
        .filter(|(index, _)| *index != dropped)
        .map(|(index, record)| (index, record.turn()))
        .collect()
}

fn short_movie(launch: JagLaunch) -> BenchMovie {
    let clock = VirtualClock::default();
    let mut recorder = rig(&clock, launch.without_saves().unwrap(), None);
    recorder.record();
    recorder.pad(&[Button::Down]);
    recorder.run(2);
    recorder.stop()
}

#[test]
fn a_reset_the_controls_and_a_change_of_device_replay_with_run_ahead() {
    on_a_large_stack(|| {
        let clock = VirtualClock::default();
        let mut recorder = rig(&clock, console(), None);
        recorder.record();
        recorder.run(1);
        // The program forgets what was before the reset, so it comes first.
        send(&mut recorder, HostEventKind::Reset(ResetKind::Soft));
        recorder.run(1);
        recorder.pad(&[Button::Left]);
        recorder.run(1);
        // Inside the field.
        let cut = recorder.driver.session.cut();
        let keypad = HostEvent {
            at: Some(Time::jag(cut.edge + 100_000)),
            kind: HostEventKind::AtariKeypad {
                port: 0,
                rows: [0b001, 0, 0, 0b100],
            },
        };
        recorder.driver.command(Command::Input(keypad)).unwrap();
        recorder.run(1);
        attach(&mut recorder, 0, Controller::TeamTap);
        let left = HostEventKind::TapPad {
            ea: false,
            port: 0,
            socket: 2,
            buttons: 1 << (Button::Left as u8),
        };
        send(&mut recorder, left);
        recorder.run(1);
        attach(&mut recorder, 1, Controller::MouseSt);
        let motion = HostEventKind::Mouse {
            port: 1,
            dx: 5,
            dy: -3,
            buttons: 1,
        };
        send(&mut recorder, motion);
        recorder.run(2);
        let unplugged = HostEventKind::JagTapSocket {
            port: 0,
            socket: 2,
            connected: false,
        };
        send(&mut recorder, unplugged);
        recorder.run(2);
        let end = state(&mut recorder);
        let movie = recorder.stop();
        assert_eq!((movie.end, movie.log.records().len()), (9, 8));
        // The devices at power-on, and not those of the end.
        for port in PORTS {
            assert_eq!(boot(&movie, port), Some(&[Controller::Pad as u8][..]));
        }

        for lead in [0, 2] {
            assert_eq!(replay(&movie, launch(false), lead), (REPRODUCED, end));
        }
        for dropped in 0..8 {
            let mutant = edited(&movie, &without(&movie, dropped));
            let (event, _) = replay(&mutant, launch(false), 0);
            assert_eq!(first_difference(&event), 9, "{dropped}");
        }
        let mut late = without(&movie, 7);
        late.push((7, 8));
        let (event, _) = replay(&edited(&movie, &late), launch(false), 0);
        assert_eq!(first_difference(&event), 9);
    });
}

#[test]
fn a_movie_from_here_goes_back_by_rewind_and_by_state() {
    on_a_large_stack(|| {
        let clock = VirtualClock::default();
        let mut recorder = rig(&clock, console(), None);
        recorder.pad(&[Button::Right]);
        recorder.run(2);
        // The manifest keeps the devices of the start.
        attach(&mut recorder, 1, Controller::Rotary);
        recorder.run(1);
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
        for port in PORTS {
            assert_eq!(boot(&movie, port), Some(&[Controller::Pad as u8][..]));
        }

        for lead in [0, 2] {
            assert_eq!(replay(&movie, launch(false), lead), (REPRODUCED, end));
        }
        // The edit itself keeps the turns of a movie that starts from a state.
        let same = edited(&movie, &without(&movie, usize::MAX));
        assert_eq!(replay(&same, launch(false), 0), (REPRODUCED, end));
        for dropped in 0..3 {
            let mutant = edited(&movie, &without(&movie, dropped));
            let (event, _) = replay(&mutant, launch(false), 0);
            assert_eq!(first_difference(&event), 11, "{dropped}");
        }
    });
}

#[test]
fn the_manifest_builds_the_console_and_not_the_settings_of_the_host() {
    on_a_large_stack(|| {
        let recorded = JagLaunch {
            machine_options: JagOptions {
                clock_scale: ClockScale::FiveFour,
                idle_loop_skip: true,
                ..JagOptions::default()
            },
            ports: [Controller::TeamTap as u32, Controller::MouseAmiga as u32],
            ..launch(false)
        };
        let movie = short_movie(recorded);
        let open = Class::Open as u8;
        for (key, value) in [
            (CONSOLE, open),
            (STANDARD, 0),
            (CLOCK_SCALE, 1),
            (IDLE_LOOP_SKIP, 1),
            (PORTS[0], Controller::TeamTap as u8),
            (PORTS[1], Controller::MouseAmiga as u8),
        ] {
            assert_eq!(boot(&movie, key), Some(&[value][..]), "{key}");
        }
        assert!(saves(&movie).is_empty(), "an erased EEPROM");
        for lead in [0, 2] {
            assert_eq!(replay(&movie, launch(false), lead).0, REPRODUCED);
        }

        let plain = short_movie(launch(false));
        for key in [CLOCK_SCALE, IDLE_LOOP_SKIP] {
            assert_eq!(boot(&plain, key), None);
        }
        let clock = VirtualClock::default();
        let mut player = rig(&clock, console(), None);
        assert!(matches!(
            refusal(player.play(&movie)),
            MovieRefusal::Mismatch(Mismatch::Boot(_))
        ));
    });
}

#[test]
fn another_cartridge_or_boot_rom_and_a_damaged_row_are_refused() {
    on_a_large_stack(|| {
        let movie = short_movie(launch(false));
        let mut other = image();
        other[0x300] ^= 1;
        let cartridges = [None, Some(parsed(&other))];
        for cartridge in cartridges {
            let host = JagLaunch {
                cartridge,
                ..launch(false)
            };
            assert_eq!(
                mismatch(from_movie(&movie, host)),
                Mismatch::Medium(CARTRIDGE.into())
            );
        }
        assert_eq!(
            mismatch(from_movie(&movie, launch(true))),
            Mismatch::Firmware(BOOT_ROM.into())
        );

        let good = row(&movie);
        for (key, value) in [(CONSOLE, 6), (STANDARD, 2)] {
            let mut damaged = good.clone();
            let record = &mut damaged.consoles[0].boot;
            let entry = record.iter_mut().find(|(name, _)| name == key);
            entry.unwrap().1 = vec![value];
            let result = from_manifest(&damaged, launch(false)).err();
            assert!(
                matches!(result, Some(ReplayLaunchError::Unsupported)),
                "{key}: {result:?}"
            );
        }
        // A mouse fits the second port only.
        let mut damaged = good.clone();
        let record = &mut damaged.consoles[0].boot;
        let entry = record.iter_mut().find(|(name, _)| name == PORTS[0]);
        entry.unwrap().1 = vec![Controller::MouseSt as u8];
        assert!(matches!(
            from_manifest(&damaged, launch(false)).err(),
            Some(ReplayLaunchError::Boot(_))
        ));
        let mut twice = good.clone();
        twice.consoles[0].boot.push((CONSOLE.into(), vec![0]));
        assert!(matches!(
            from_manifest(&twice, launch(false)).err(),
            Some(ReplayLaunchError::Unsupported)
        ));
        let mut surplus = good;
        surplus.consoles[0].boot.push(("other".into(), vec![0]));
        assert!(matches!(
            mismatch(from_manifest(&surplus, launch(false))),
            Mismatch::Boot(_)
        ));
    });
}

#[test]
fn the_boot_rom_of_topemu_replays_on_the_standard_of_the_movie() {
    on_a_large_stack(|| {
        let launch = |standard| {
            let firmware = Firmware::synthetic_topemu(standard);
            JagLaunch::bare(firmware, parsed(&image()))
        };
        let movie = short_movie(launch(JagStandard::Pal));
        let recorded = RecordedFirmware::of_movie(&movie).unwrap();
        assert_eq!(
            (recorded.console, recorded.standard),
            (Class::TopEmu, JagStandard::Pal)
        );
        assert!(!recorded.needs_boot_rom());
        assert_eq!(replay(&movie, launch(JagStandard::Pal), 0).0, REPRODUCED);
        assert_eq!(
            mismatch(from_movie(&movie, launch(JagStandard::Ntsc))),
            Mismatch::Boot(STANDARD.into())
        );
    });
}

#[test]
fn a_file_without_a_boot_header_is_fitted_as_in_the_movie() {
    on_a_large_stack(|| {
        let file = [0x4e, 0x71, 0x60, 0xfe];
        let fitted = Executable::headerless(&file).unwrap().cartridge().unwrap();
        for wanted in [fitted, parsed(&file)] {
            let firmware = Firmware::synthetic(&boot_rom(false));
            let movie = short_movie(JagLaunch::bare(firmware, wanted.clone()));
            let found = cartridge(&row(&movie).consoles[0], &file).unwrap();
            assert_eq!(found.bytes(), wanted.bytes());
            let found = cartridge_of_movie(&movie, &file).unwrap();
            assert_eq!(found.bytes(), wanted.bytes());
            assert!(cartridge_of_movie(&movie, &file[2..]).is_none());
        }
    });
}

#[test]
fn a_movie_starts_with_the_players_save_and_leaves_its_file_alone() {
    on_a_large_stack(|| {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("eeprom.srm");
        let first = [0x11; 128];
        fs::write(&path, first).unwrap();
        let open = || {
            let others = ["cd.srm", "track.srm"].map(|name| folder.path().join(name));
            let [cd, track] = others;
            let launch = JagLaunch {
                save_paths: [path.clone(), cd, track],
                ..launch(true)
            };
            launch.open_with_discs(Arc::from([])).unwrap()
        };
        let clock = VirtualClock::default();
        let mut recorder = rig(&clock, open(), None);
        recorder.record();
        recorder.pad(&[Button::Down]);
        recorder.run(4);
        let end = state(&mut recorder);
        let movie = recorder.stop();
        // The save of the start is also the start of a movie from later on.
        let system = "test".into();
        let start = MovieCommand::RecordFromHere { system };
        recorder.movie(start).unwrap();
        recorder.pad(&[Button::Up]);
        recorder.run(3);
        let later_end = state(&mut recorder);
        let later = recorder.stop();
        recorder.driver.session.commit_durable().unwrap();
        drop(recorder);

        let mut written = first;
        written[..2].copy_from_slice(&[0x12, 0x34]);
        assert_eq!(fs::read(&path).unwrap(), written);
        for (movie, end) in [(&movie, end), (&later, later_end)] {
            assert_eq!(saves(movie), [(EEPROM, &first[..])]);
            for lead in [0, 2] {
                assert_eq!(replay(movie, launch(true), lead), (REPRODUCED, end));
            }
        }
        let mut damaged = row(&movie);
        damaged.consoles[0].durable[0].bytes.pop();
        assert_eq!(
            mismatch(from_manifest(&damaged, launch(true))),
            Mismatch::Durable(EEPROM.into())
        );
        // The console of the player would write to its file.
        let mut player = rig(&clock, open(), None);
        assert_eq!(refusal(player.play(&movie)), MovieRefusal::Saves);
        drop(player);
        assert_eq!(fs::read(&path).unwrap(), written);
    });
}

/// The refusal of a recording, from power-on and from the current state.
fn no_recording(launch: JagLaunch) -> MovieRefusal {
    let clock = VirtualClock::default();
    let mut recorder = rig(&clock, launch.without_saves().unwrap(), None);
    let system = String::from("test");
    let here = MovieCommand::RecordFromHere {
        system: system.clone(),
    };
    let here = refusal(recorder.movie(here));
    let start = refusal(recorder.movie(MovieCommand::RecordFromPowerOn { system }));
    assert_eq!(here, start);
    start
}

#[test]
fn what_has_no_manifest_is_refused_by_its_name() {
    on_a_large_stack(|| {
        let fast = JagLaunch {
            machine_options: JagOptions {
                execution: ExecutionProfile::Play,
                ..JagOptions::default()
            },
            ..launch(false)
        };
        assert_eq!(no_recording(fast), MovieRefusal::CannotRecord);

        let disc_console = JagLaunch {
            firmware: Firmware::synthetic_cd(&boot_rom(false), &[]),
            ..launch(false)
        };
        let firmware = Firmware::synthetic(&boot_rom(false));
        let program = Executable::headerless(&[0x60, 0xfe]).unwrap();
        let upload = JagLaunch {
            sideload: Some(Sideload::new(&firmware, program, 0x00e0_0008).unwrap()),
            cartridge: None,
            ..launch(false)
        };
        let board = |cartridge| JagLaunch {
            cartridge: Some(cartridge),
            ..launch(false)
        };
        for (launch, part) in [
            (disc_console, "Jaguar CD"),
            (upload, "development upload"),
            (
                board(Cartridge::skunkboard(&image()).unwrap()),
                "Skunkboard",
            ),
            (
                board(Cartridge::gamedrive(&image()).unwrap()),
                "Jaguar GameDrive",
            ),
        ] {
            assert_eq!(no_recording(launch), MovieRefusal::Part(part));
        }
    });
}
