// SPDX-License-Identifier: MPL-2.0
//! Movies of Game Boy Advances on a link: every console in the manifest,
//! records that are missing or late, and what is refused (ADR-0042 §2.12).
use std::{collections::BTreeMap, fs, path::Path};

use top_content::gba::Overrides;
use top_core::gba::{GbaConsole, GbaTimebase, cart::RtcSeed, link::GbaLinkTopology};
use top_host_api::{
    AudioSink, DevicePath, Effect, EffectSink, ExecutionPhase, FrameOutputs, PcmBatch, RunControl,
    VideoOut,
    clock::{CivilTime, ClockAct, ClockChoice, HostInstant},
};
use top_session::gba::{
    GbaCartInputs, GbaFirmware, GbaGamePak,
    link::{GbaLinkSeatBoot, GbaLinkSession},
};

use super::{
    a2600::state,
    gba::{ask, console, image, media, params, reader, row, saver, send, without},
    mcd::{edited, first_difference},
    *,
};
use crate::{
    MonotonicClock, Runtime, RuntimeOptions,
    launch::gba::{
        GBA_FIXED_CLOCK, GBA_LINK_AUDIO_FOCUS_KEY, GbaEntry, GbaFirmwareSource, GbaLinkDesktop,
        GbaLinkSeatLaunch,
        replay::{
            BIOS, BOARD, CARTRIDGE, GbaMedia, RTC, ReplayLaunchError, SAVE, from_movie,
            link::{TOPOLOGY, from_link_manifest, from_link_movie},
        },
        resolve_firmware,
    },
    session::{checkpoint, restore},
};

/// Folds the own keys, and what the last transfer of Multiplayer mode brought,
/// into work RAM for ever. The first console starts the transfers. The others
/// cannot, and no console waits for one.
const EXCHANGER: [u32; 19] = [
    0xe3a0_0301, // mov r0, #0x04000000
    0xe280_0c01, // add r0, r0, #0x100
    0xe3a0_1403, // mov r1, #0x03000000
    0xe3a0_3000, // mov r3, #0
    0xe1c0_33b4, // strh r3, [r0, #0x34]
    0xe3a0_4a02, // mov r4, #0x2000
    0xe384_4003, // orr r4, r4, #3
    0xe1c0_42b8, // strh r4, [r0, #0x28]
    0xe384_5080, // orr r5, r4, #0x80
    0xe1d0_23b0, // ldrh r2, [r0, #0x30]
    0xe1c0_22ba, // strh r2, [r0, #0x2a]
    0xe082_3fe3, // add r3, r2, r3, ror #31
    0xe590_2020, // ldr r2, [r0, #0x20]
    0xe082_3fe3, // add r3, r2, r3, ror #31
    0xe581_3000, // str r3, [r1]
    0xe1d0_22b8, // ldrh r2, [r0, #0x28]
    0xe312_0080, // tst r2, #0x80
    0x01c0_52b8, // strheq r5, [r0, #0x28]
    0xeaff_fff5, // b to the ldrh of the keys
];

pub(super) fn exchanger() -> Vec<u8> {
    image(&EXCHANGER, 0, 0x400)
}

/// A link launch needs more stack than the thread of a test has.
pub(super) fn on_large_stack(test: fn()) {
    std::thread::Builder::new()
        .stack_size(8 * 1024 * 1024)
        .spawn(test)
        .unwrap()
        .join()
        .unwrap();
}

fn with_clock() -> Overrides {
    Overrides {
        rtc: Some(true),
        ..Overrides::default()
    }
}

fn seat(rom: Option<&[u8]>, board: Overrides, clock: ClockChoice) -> GbaLinkSeatLaunch {
    let mut params = params(board, clock);
    if rom.is_none() {
        let folder = Path::new("/nonexistent");
        let (source, entry) = (GbaFirmwareSource::Open, GbaEntry::Intro);
        params.bios = resolve_firmware(source, entry, None, folder).unwrap();
    }
    GbaLinkSeatLaunch {
        params,
        rom: rom.map(<[u8]>::to_vec),
    }
}

fn open_in(folder: &Path, seats: Vec<GbaLinkSeatLaunch>) -> GbaLinkDesktop {
    GbaLinkDesktop::open(seats, folder).unwrap().0
}

/// Consoles that store nothing. `None` is one without a Game Pak.
pub(super) fn desk(roms: &[Option<&[u8]>]) -> GbaLinkDesktop {
    let folder = tempfile::tempdir().unwrap();
    let seats = roms.iter().map(|rom| {
        let board = if rom.is_some() {
            with_clock()
        } else {
            Overrides::default()
        };
        seat(*rom, board, GBA_FIXED_CLOCK)
    });
    open_in(folder.path(), seats.collect())
}

fn files(roms: &[Option<&[u8]>]) -> Vec<GbaMedia> {
    roms.iter().map(|rom| media(rom.unwrap_or(&[]))).collect()
}

fn pad_on(port: u32, buttons: &[Button]) -> HostEventKind {
    let HostEventKind::Pad { buttons, .. } = pad(buttons).kind else {
        unreachable!()
    };
    HostEventKind::Pad { port, buttons }
}

fn player<'a>(clock: &'a VirtualClock, movie: &BenchMovie, media: Vec<GbaMedia>) -> Rig<'a> {
    let movie = BenchMovie::decode(&movie.encode().unwrap()).unwrap();
    let mut player = rig(clock, from_link_movie(&movie, media).unwrap(), None);
    player.play(&movie).unwrap();
    player
}

fn replay(movie: &BenchMovie, roms: &[Option<&[u8]>]) -> (MovieEvent, (Time, u64)) {
    let clock = VirtualClock::default();
    let mut player = player(&clock, movie, files(roms));
    (player.paused_by(), state(&mut player))
}

struct Discard;

impl AudioSink for Discard {
    fn push(&mut self, _: PcmBatch<'_>) {}
}

impl EffectSink for Discard {
    fn stage(&mut self, _: Effect) {}
}

/// The same, and before each field the machine runs two others that it then
/// takes back, as run-ahead does.
fn replay_ahead(movie: &BenchMovie, roms: &[Option<&[u8]>]) -> (MovieEvent, (Time, u64)) {
    let clock = VirtualClock::default();
    let mut player = player(&clock, movie, files(roms));
    for _ in 0..movie.end {
        let session = &mut *player.driver.session;
        let before = checkpoint(session).unwrap();
        for _ in 0..2 {
            let _ = session.core().run_frame(
                RunControl {
                    video: false,
                    audio: false,
                    audio_never_needed: false,
                    phase: ExecutionPhase::Speculative,
                },
                &mut FrameOutputs {
                    video: VideoOut::None,
                    audio: &mut Discard,
                    effects: &mut Discard,
                },
            );
        }
        restore(session, &before).unwrap();
        player.run(1);
    }
    (player.paused_by(), state(&mut player))
}

fn mismatch(result: Result<GbaLinkDesktop, ReplayLaunchError>) -> Mismatch {
    match result.err() {
        Some(ReplayLaunchError::Mismatch(mismatch)) => mismatch,
        other => panic!("expected a mismatch, got {other:?}"),
    }
}

fn value<'a>(console: &'a Console, key: &str) -> Option<&'a [u8]> {
    let (_, value) = console.boot.iter().find(|(name, _)| name == key)?;
    Some(value)
}

/// Keys of two consoles, one of them inside a field, and both clocks.
fn play_a_script(recorder: &mut Rig<'_>) {
    send(recorder, pad_on(1, &[Button::Left]));
    send(recorder, pad_on(0, &[Button::Up]));
    recorder.run(1);
    let now = recorder.driver.session.cut();
    let timed = HostEvent {
        at: Some(Time::gba(now.edge + 100_000 * GbaTimebase::MASTER_CYCLE)),
        kind: pad_on(1, &[Button::Down]),
    };
    recorder.driver.command(Command::Input(timed)).unwrap();
    recorder.run(1);
    let date = CivilTime::new(CivilTime::Y2000.seconds() + 86_400).unwrap();
    for (port, act) in [(1, ClockAct::Set(date)), (0, ClockAct::Advance(90))] {
        let path = DevicePath::port(port);
        send(recorder, HostEventKind::Clock { path, act });
    }
    recorder.run(2);
    send(recorder, pad_on(1, &[]));
    send(recorder, pad_on(0, &[]));
    recorder.run(2);
}

#[test]
fn keys_and_clocks_of_each_console_replay() {
    on_large_stack(|| {
        let rom = exchanger();
        let roms = [Some(&rom[..]); 2];
        let clock = VirtualClock::default();
        let mut recorder = rig(&clock, desk(&roms), None);
        recorder.record();
        play_a_script(&mut recorder);
        let end = state(&mut recorder);
        let movie = recorder.stop();
        assert_eq!((movie.end, movie.log.records().len()), (6, 7));

        assert_eq!(replay(&movie, &roms), (REPRODUCED, end));
        assert_eq!(replay_ahead(&movie, &roms), (REPRODUCED, end));
        for dropped in 0..7 {
            let mutant = edited(&movie, &without(&movie, dropped));
            let (event, _) = replay(&mutant, &roms);
            assert_eq!(first_difference(&event), 6, "{dropped}");
        }
        let mut late = without(&movie, 5);
        late.push((5, 5));
        let (event, _) = replay(&edited(&movie, &late), &roms);
        assert_eq!(first_difference(&event), 6);
    });
}

/// The console whose sound plays is a choice of the player.
#[test]
fn the_audio_focus_does_not_matter() {
    on_large_stack(|| {
        let rom = exchanger();
        let roms = [Some(&rom[..]); 2];
        let focus = || HostEventKind::Option {
            key: GBA_LINK_AUDIO_FOCUS_KEY.into(),
            value: "1".into(),
        };
        let clock = VirtualClock::default();
        let mut recorder = rig(&clock, desk(&roms), None);
        recorder.record();
        recorder.run(1);
        send(&mut recorder, focus());
        recorder.run(1);
        let end = state(&mut recorder);
        let movie = recorder.stop();
        assert_eq!(replay(&movie, &roms), (REPRODUCED, end));
        assert_eq!(replay(&edited(&movie, &[]), &roms), (REPRODUCED, end));
    });
}

#[test]
fn a_recording_from_a_loaded_state_replays() {
    on_large_stack(|| {
        let rom = exchanger();
        let roms = [Some(&rom[..]); 2];
        let clock = VirtualClock::default();
        let mut first = rig(&clock, desk(&roms), None);
        send(&mut first, pad_on(1, &[Button::Right]));
        first.run(3);
        let label = "slot".into();
        let Reply::State(file) = first.driver.command(Command::Save { label }).unwrap() else {
            panic!("no state")
        };

        let mut recorder = rig(&clock, desk(&roms), None);
        recorder.driver.command(Command::Load(file)).unwrap();
        let system = "gba".into();
        let start = MovieCommand::RecordFromHere { system };
        recorder.movie(start).unwrap();
        play_a_script(&mut recorder);
        let end = state(&mut recorder);
        let movie = recorder.stop();
        assert!(matches!(movie.start, MovieStart::Cut(_)));
        assert_eq!(movie.log.records().len(), 7);
        assert_eq!(replay(&movie, &roms), (REPRODUCED, end));
        assert_eq!(replay_ahead(&movie, &roms), (REPRODUCED, end));
    });
}

#[test]
fn three_and_four_consoles_replay_with_an_empty_slot_among_them() {
    on_large_stack(|| {
        let (talker, plain) = (exchanger(), reader());
        let (talker, plain) = (Some(&talker[..]), Some(&plain[..]));
        for roms in [
            vec![talker, talker, None],
            vec![talker, None, plain, talker],
        ] {
            let clock = VirtualClock::default();
            let mut recorder = rig(&clock, desk(&roms), None);
            recorder.record();
            recorder.run(1);
            for port in (0u32..)
                .zip(&roms)
                .filter_map(|(port, rom)| rom.map(|_| port))
            {
                send(&mut recorder, pad_on(port, &[Button::A]));
            }
            recorder.run(2);
            let end = state(&mut recorder);
            let movie = recorder.stop();
            assert_eq!(replay(&movie, &roms), (REPRODUCED, end));
            for dropped in 0..movie.log.records().len() {
                let mutant = edited(&movie, &without(&movie, dropped));
                let (event, _) = replay(&mutant, &roms);
                assert_eq!(first_difference(&event), 3, "{dropped}");
            }

            let consoles = row(&movie).consoles;
            assert_eq!(consoles.len(), roms.len());
            for ((port, console), rom) in (0u32..).zip(&consoles).zip(&roms) {
                assert_eq!(console.ports, [port]);
                assert_eq!(console.media.len(), usize::from(rom.is_some()));
                assert_eq!(value(console, BOARD).is_some(), rom.is_some());
                assert_eq!(value(console, TOPOLOGY).is_some(), port == 0);
            }
        }
    });
}

/// The desk joins its consoles with one kind of cable. A movie names the kind.
#[test]
fn each_kind_of_link_replays() {
    on_large_stack(|| {
        let rom = reader();
        let roms = [Some(&rom[..]); 2];
        let wiring = console(&rom).session().wiring().unwrap();
        for topology in [
            GbaLinkTopology::Crossed,
            GbaLinkTopology::Chain,
            GbaLinkTopology::Wireless,
        ] {
            let seats = [(); 2].map(|()| {
                let bios = params(Overrides::default(), GBA_FIXED_CLOCK).bios;
                GbaLinkSeatBoot {
                    console: GbaConsole::Agb001,
                    firmware: GbaFirmware {
                        boot: bios.boot,
                        bytes: bios.bytes,
                    },
                    pak: Some(GbaGamePak::on_board(rom.clone().into(), wiring).unwrap()),
                    cold: GbaCartInputs {
                        save: None,
                        rtc: RtcSeed::default(),
                    },
                }
            });
            let session = GbaLinkSession::launch(NonZeroU64::MIN, topology, seats.into()).unwrap();
            let desk = GbaLinkDesktop::without_store(Box::new(session), vec![None; 2]);
            let clock = VirtualClock::default();
            let mut recorder = rig(&clock, desk, None);
            recorder.record();
            send(&mut recorder, pad_on(1, &[Button::B]));
            recorder.run(2);
            let end = state(&mut recorder);
            let movie = recorder.stop();
            let first = &row(&movie).consoles[0];
            assert_eq!(value(first, TOPOLOGY), Some(&[topology as u8][..]));
            assert_eq!(replay(&movie, &roms), (REPRODUCED, end));
        }
    });
}

fn contents(folder: &Path) -> BTreeMap<String, Vec<u8>> {
    let entries = fs::read_dir(folder).unwrap().map(Result::unwrap);
    entries
        .map(|entry| {
            let name = entry.file_name().into_string().unwrap();
            (name, fs::read(entry.path()).unwrap())
        })
        .collect()
}

/// What the host has written to the files of a console is not part of the
/// machine. A replay has no files.
#[test]
fn a_flush_of_the_saves_and_clocks_during_a_recording_does_not_matter() {
    on_large_stack(|| {
        let folder = tempfile::tempdir().unwrap();
        let rom = saver();
        let roms = [Some(&rom[..]); 2];
        let host = ClockChoice::Host(HostInstant {
            utc: 1_700_000_000,
            offset_seconds: 0,
        });
        let start = || {
            let seats = vec![seat(roms[0], with_clock(), host); 2];
            let clock = MonotonicClock::default();
            let options = RuntimeOptions::default();
            Runtime::spawn_gba_link(clock, seats, folder.path(), options).unwrap()
        };
        let fields = |runtime: &Runtime, count| {
            for _ in 0..count {
                ask(runtime, Command::RunField);
            }
        };
        // The first game leaves the files that the second one starts with.
        let (runtime, _frames, _notices) = start();
        fields(&runtime, 1);
        runtime.commit_save().unwrap().recv().unwrap().unwrap();
        runtime.shutdown().unwrap();
        let files = contents(folder.path());
        assert_eq!(files.len(), 4);
        // The game never stores these bytes, so a write shows in each save.
        let before = [("-s0-", 0x5a_u8), ("-s1-", 0xa5)].map(|(console, fill)| {
            let mut names = files.keys().filter(|name| name.ends_with(".sav"));
            let name = names.find(|name| name.contains(console)).unwrap();
            let bytes = vec![fill; files[name].len()];
            fs::write(folder.path().join(name), &bytes).unwrap();
            (name, bytes)
        });

        let (runtime, _frames, _notices) = start();
        let system = "gba".into();
        let record = MovieCommand::RecordFromPowerOn { system };
        ask(&runtime, Command::Movie(record));
        fields(&runtime, 3);
        runtime.commit_save().unwrap().recv().unwrap().unwrap();
        let written = contents(folder.path());
        for (name, bytes) in &before {
            assert!(written[*name] != *bytes, "{name} was not written");
        }
        fields(&runtime, 3);
        let Reply::Movie(movie) = ask(&runtime, Command::Movie(MovieCommand::Stop)) else {
            panic!("no movie");
        };
        runtime.shutdown().unwrap();
        assert_eq!(movie.end, 6);
        // Each console starts with its own save of before the recording.
        for (console, (name, bytes)) in row(&movie).consoles.iter().zip(&before) {
            let [save] = &console.durable[..] else {
                panic!("each console has one save");
            };
            assert_eq!(save.role, SAVE);
            assert!(save.bytes == *bytes, "{name} is not in its console");
        }

        let after = contents(folder.path());
        assert_eq!(replay(&movie, &roms).0, REPRODUCED);
        assert_eq!(replay_ahead(&movie, &roms).0, REPRODUCED);
        assert_eq!(contents(folder.path()), after);

        // Consoles with files of the user do not play a movie.
        let clock = VirtualClock::default();
        let seats = vec![seat(roms[0], with_clock(), host); 2];
        let mut own = rig(&clock, open_in(folder.path(), seats), None);
        assert_eq!(refusal(own.play(&movie)), MovieRefusal::Saves);
    });
}

#[test]
fn a_link_that_is_not_the_one_of_the_movie_is_refused_by_name() {
    on_large_stack(|| {
        let (first, second) = (exchanger(), reader());
        let roms = [Some(&first[..]), Some(&second[..])];
        let clock = VirtualClock::default();
        let record = |roms: &[Option<&[u8]>]| {
            let mut recorder = rig(&clock, desk(roms), None);
            recorder.record();
            recorder.run(1);
            recorder.stop()
        };
        let movie = record(&roms);
        let seat = row(&movie);
        assert_eq!(seat.law.core, "gba-link");
        for console in &seat.consoles {
            assert_eq!(value(console, BIOS), Some(&[1][..]));
            assert_eq!(value(console, RTC).map(<[u8]>::len), Some(12));
        }

        let swapped = files(&[roms[1], roms[0]]);
        assert_eq!(
            mismatch(from_link_movie(&movie, swapped)),
            Mismatch::Medium(CARTRIDGE.into())
        );
        // The stock BIOS of the second console is a file of the user.
        let mut stock = seat.clone();
        let boot = &mut stock.consoles[1].boot;
        boot.iter_mut().find(|(key, _)| key == BIOS).unwrap().1 = vec![0];
        assert_eq!(
            mismatch(from_link_manifest(&stock, files(&roms))),
            Mismatch::Firmware(BIOS.into())
        );
        let mut crossed = seat;
        let boot = &mut crossed.consoles[0].boot;
        boot.iter_mut().find(|(key, _)| key == TOPOLOGY).unwrap().1 = vec![0];
        let crossed = from_link_manifest(&crossed, files(&roms)).unwrap();
        assert_eq!(
            refusal(rig(&clock, crossed, None).play(&movie)),
            MovieRefusal::Mismatch(Mismatch::Boot(TOPOLOGY.into()))
        );
        let mut more = rig(&clock, desk(&[roms[0], roms[1], None]), None);
        assert_eq!(
            refusal(more.play(&movie)),
            MovieRefusal::Mismatch(Mismatch::Consoles)
        );

        // One console is no link, and a link is not one console.
        let unsupported = |error: Option<ReplayLaunchError>| {
            matches!(error, Some(ReplayLaunchError::Unsupported))
        };
        assert!(unsupported(
            from_link_movie(&movie, files(&roms[..1])).err()
        ));
        assert!(unsupported(from_movie(&movie, media(&first)).err()));
        let mut alone = rig(&clock, console(&first), None);
        alone.record();
        alone.run(1);
        let alone = alone.stop();
        assert!(unsupported(
            from_link_movie(&alone, files(&roms[..1])).err()
        ));
    });
}
