// SPDX-License-Identifier: MPL-2.0
//! Atmark movies through the single-seat driver, including a sealed restart
//! with a saved Cuda clock. All inputs are synthetic.

use std::fs;

use top_core::{
    CdMedia, CdSector, CdTrack,
    pippin::{DiscSet, Model, ROM_BYTES},
};
use top_host_api::{
    DeviceInput, DevicePath, KeySet,
    clock::{CivilTime, ClockChoice, ClockSource, ClockStart, HostInstant},
};
use top_session::{
    FrameDigests,
    pippin::{ADB_KEYBOARD, ADB_MOUSE, APPLEJACK, EXPANSION_KEY, FLASH, MODEL_KEY, PARAMETER_RAM},
};
use top_workbench::SeatManifest;

use super::*;
use crate::{family::pippin::Console as Atmark, tests::Scratch};

const FIXED: ClockChoice = ClockChoice::Fixed(CivilTime::Y2000);

/// Set up an 8 by 3 raster, program one flash byte, then count in the
/// second bank of the 2 MiB module. The count survives a soft reset.
fn program() -> Box<[u8]> {
    let mut words = Vec::new();
    let mut store = |address: u32, value: u32| {
        words.extend([
            0x3c60_0000 | address >> 16,      // lis r3,high
            0x6063_0000 | (address & 0xffff), // ori r3,r3,low
            0x3c80_0000 | value >> 16,
            0x6084_0000 | (value & 0xffff),
            0x9083_0000, // stw r4,0(r3)
        ]);
    };
    for (offset, value) in [(0x5555, 0xaa_u8), (0x2aaa, 0x55), (0x5555, 0xa0), (3, 0x0f)] {
        store(
            0x4000_0000 + 4 * offset,
            u32::from(value.reverse_bits()) << 24,
        );
    }
    for (offset, value) in [
        (0x04, 16),
        (0x34, 10),
        (0x3c, 18),
        (0x40, 200),
        (0x54, 2),
        (0x58, 5),
        (0x64, 10),
    ] {
        store(0xf080_0000 + offset, value << 20);
    }
    store(0xf080_0020, 1 << 24);
    words.extend([
        0x3c60_0300, // lis r3,0x0300
        0x8083_0000, // lwz r4,0(r3)
        0x3884_0001, // addi r4,r4,1
        0x9083_0000, // stw r4,0(r3)
        0x4bff_fff4, // b -12
    ]);
    let mut image = vec![0; ROM_BYTES];
    for (out, word) in image[0x30_0100..].chunks_exact_mut(4).zip(words) {
        out.copy_from_slice(&word.to_be_bytes());
    }
    image.into()
}

/// Same sector bytes and length. Only the two track maps differ.
fn discs(order: [u32; 2]) -> DiscSet {
    let make = |index_one| {
        let first = CdTrack {
            start: 0,
            index_one: 150,
            data: false,
        };
        let second = CdTrack {
            start: 152,
            index_one,
            data: false,
        };
        let sector = CdSector {
            raw: [0; 2352],
            subcode: [0; 96],
        };
        let disc = CdMedia::new([first, second].into(), 160)
            .unwrap()
            .with_sectors(vec![sector; 160].into())
            .unwrap();
        let digest = disc.media_digest();
        disc.with_fingerprint(digest)
    };
    DiscSet::new(order.map(make).into()).unwrap()
}

fn console() -> Atmark {
    Atmark::authored(program(), discs([152, 155]), FIXED, None)
}

fn replay(movie: &BenchMovie) -> io::Result<Atmark> {
    Atmark::from_authored_movie(movie, program(), discs([152, 155]))
}

fn record(game: &mut Rig<'_>, here: bool) {
    let system = top_content::Family::Pippin.label().into();
    game.movie(if here {
        MovieCommand::RecordFromHere { system }
    } else {
        MovieCommand::RecordFromPowerOn { system }
    })
    .unwrap();
}

fn send(game: &mut Rig<'_>, kind: HostEventKind) {
    let at = Some(game.driver.session.cut());
    game.driver
        .command(Command::Input(HostEvent { at, kind }))
        .unwrap();
}

fn motion(actions: u32, x: i32) -> HostEventKind {
    HostEventKind::Device {
        path: DevicePath::port(0),
        input: DeviceInput {
            actions,
            axes: [x, -7, 0, 0, 0, 0, 0, 0],
        },
    }
}

fn point(game: &mut Rig<'_>) -> (Time, u64, FrameDigests) {
    let session = &mut game.driver.session;
    (
        session.cut(),
        session.state_hash().unwrap(),
        session.frame_digests().unwrap(),
    )
}

fn round_trip(movie: &BenchMovie) -> BenchMovie {
    BenchMovie::decode(&movie.encode().unwrap()).unwrap()
}

fn seat(movie: &BenchMovie) -> &SeatManifest {
    let Manifest::Bound { seats, .. } = &movie.manifest else {
        panic!("expected a bound movie");
    };
    &seats[0]
}

#[test]
fn pippin_movie_replays_ordered_tray_and_adb_events_across_both_resets() {
    let clock = VirtualClock::default();
    let mut source = console();
    source.set_port_device(1, ADB_KEYBOARD).unwrap();
    let mut game = rig(&clock, source, None);
    record(&mut game, false);
    game.run(1);
    let refused = HostEvent {
        at: None,
        kind: HostEventKind::DiscIndex(1),
    };
    assert!(matches!(
        game.driver.command(Command::Input(refused)),
        Err(CommandError::Input(EventError::Refused))
    ));
    for kind in [
        HostEventKind::DiscEjected(true),
        HostEventKind::DiscIndex(1),
        HostEventKind::DiscEjected(false),
        HostEventKind::Reset(ResetKind::Soft),
    ] {
        send(&mut game, kind);
    }
    game.run(2);
    let before_power = point(&mut game);
    send(&mut game, HostEventKind::Reset(ResetKind::PowerOn));
    assert_eq!(game.driver.session.cut(), Time::pippin(0));
    send(&mut game, motion(0x1_0001, 21));
    let path = DevicePath::port(1);
    let down = KeySet::EMPTY.with(0x37).with(0x00);
    send(&mut game, HostEventKind::Keys { path, down });
    game.run(2);
    let end = point(&mut game);
    let movie = round_trip(&game.stop());
    assert_eq!((movie.end, movie.log.records().len()), (5, 7));
    let row = seat(&movie);
    assert_eq!(row.law.core, "pippin");
    assert_eq!(row.law.profile, "exact");
    assert!(
        row.entries
            .iter()
            .any(|e| e.id == EXPANSION_KEY && e.value == "2mib")
    );
    let board = &row.consoles[0];
    assert!(board.durable.is_empty());
    assert_eq!(board.firmware.len(), 1);
    assert_eq!(board.media.len(), 2);
    assert_ne!(board.media[0].digest, board.media[1].digest);

    let mut player = rig(&clock, replay(&movie).unwrap(), None);
    player.play(&movie).unwrap();
    player.run(3);
    assert_eq!(point(&mut player), before_power);
    assert_eq!(player.paused_by(), REPRODUCED);
    assert_eq!(point(&mut player), end);
    let core = player.driver.session.core();
    assert_eq!(core.ports().key_state(path), Some(down));
    assert_eq!(core.media().unwrap().image_index(), 1);
}

#[test]
fn pippin_movie_restores_the_cut_before_more_relative_motion_and_an_empty_tray() {
    let clock = VirtualClock::default();
    let mut source = console();
    source.set_port_device(0, ADB_MOUSE).unwrap();
    let mut game = rig(&clock, source, None);
    send(&mut game, motion(1, 97));
    send(&mut game, HostEventKind::DiscEjected(true));
    game.run(2);
    let initial = point(&mut game);
    record(&mut game, true);
    send(&mut game, motion(0, -31));
    send(&mut game, HostEventKind::DiscIndex(2));
    send(&mut game, HostEventKind::DiscEjected(false));
    game.run(2);
    let end = point(&mut game);
    let movie = round_trip(&game.stop());
    assert!(matches!(movie.start, MovieStart::Cut(_)));
    // The guest programmed flash before the cut. Only the checkpoint
    // should contain the change.
    assert!(seat(&movie).consoles[0].durable.is_empty());
    let mut player = rig(&clock, replay(&movie).unwrap(), None);
    player.play(&movie).unwrap();
    let session = &mut player.driver.session;
    assert_eq!(session.cut(), initial.0);
    assert_eq!(session.state_hash().unwrap(), initial.1);
    assert!(session.core().media().unwrap().ejected());
    assert_eq!(session.core().ports().device(0), Some(ADB_MOUSE));
    assert_eq!(player.paused_by(), REPRODUCED);
    assert_eq!(point(&mut player), end);
    let tray = player.driver.session.core().media().unwrap();
    assert_eq!(tray.image_index(), tray.image_count());
    assert!(!tray.ejected());
}

#[test]
fn pippin_movie_detects_changed_input_at_the_first_periodic_anchor() {
    let clock = VirtualClock::default();
    let make = |pressed, fields| {
        let mut game = rig(&clock, console(), None);
        record(&mut game, false);
        // The shared driver test covers the 600-turn cadence. Keep the
        // power-on anchor and shorten the interval for the emulated 603.
        let recorder = game.driver.movie.recorder().unwrap();
        *recorder = Recorder::resume(
            recorder.movie().clone(),
            recorder.position(),
            NonZeroU64::new(2).unwrap(),
        )
        .unwrap();
        send(&mut game, motion(pressed, 1));
        game.run(fields);
        game.stop()
    };
    let mut movie = make(1, 3);
    let turns: Vec<_> = movie.anchors.iter().map(|anchor| anchor.at.turns).collect();
    assert_eq!(turns, [0, 2, 3]);
    let mut player = rig(&clock, replay(&movie).unwrap(), None);
    player.play(&movie).unwrap();
    assert_eq!(player.paused_by(), REPRODUCED);

    movie.log = make(0, 1).log;
    let mut changed = rig(&clock, replay(&movie).unwrap(), None);
    changed.play(&movie).unwrap();
    let MovieEvent::Diverged(error) = changed.paused_by() else {
        panic!("a different AppleJack contact must change the state");
    };
    assert_eq!(error.at, movie.anchors[1].at);
    assert_eq!(error.last_match, Some(movie.anchors[0].at));
    assert_eq!(changed.driver.field, 2);
    assert_ne!(error.expected.unwrap().state, error.actual.unwrap().state);
}

fn with_battery(dir: &Scratch, choice: ClockChoice) -> Atmark {
    let ram = dir.0.join("pippin-parameter-ram-atmark.sav");
    fs::write(&ram, [0x23; 256]).unwrap();
    let mut clock = (u32::MAX - 2).to_be_bytes().to_vec();
    clock.extend(10_u64.to_be_bytes());
    fs::write(ram.with_extension("rtc"), clock).unwrap();
    let mut flash = vec![0xff; 128 * 1024];
    flash[57] = 0x85;
    fs::write(dir.0.join("pippin-flash-atmark.sav"), flash).unwrap();
    Atmark::authored(
        program(),
        DiscSet::default(),
        choice,
        Some(dir.0.clone().into()),
    )
}

#[test]
fn pippin_movie_resumes_wrapped_battery_time_once_and_never_owns_a_save_writer() {
    let clock = VirtualClock::default();
    let dir = Scratch::new();
    let choice = ClockChoice::Host(HostInstant {
        utc: 17,
        offset_seconds: 0,
    });
    let mut game = rig(&clock, with_battery(&dir, choice), None);
    let initial = game.driver.session.state_hash().unwrap();
    record(&mut game, false);
    game.run(2);
    let end = point(&mut game);
    let movie = round_trip(&game.stop());
    let board = &seat(&movie).consoles[0];
    assert_eq!(board.durable.len(), 2);
    assert_eq!(board.durable[0].bytes[3], 0xff);
    assert_eq!(board.durable[0].bytes[57], 0x85);
    assert_eq!(board.durable[1].bytes, [0x23; 256]);
    let start = ClockStart::from_boot(&board.boot).unwrap().unwrap();
    assert_eq!(start.source, ClockSource::Host);
    assert_eq!(start.away("parameter-ram"), Some(7));
    assert_eq!(refusal(game.play(&movie)), MovieRefusal::Saves);
    game.driver.close_saves(false).unwrap();

    let mut built = Atmark::from_authored_movie(&movie, program(), DiscSet::default()).unwrap();
    assert_eq!(built.state_hash().unwrap(), initial);
    assert!(built.take_save_store().is_none());
    let mut player = rig(&clock, built, None);
    player.play(&movie).unwrap();
    assert_eq!(player.paused_by(), REPRODUCED);
    assert_eq!(point(&mut player), end);
    let session = &mut player.driver.session;
    assert_eq!(session.save_clock(PARAMETER_RAM, 123), None);
    let saves = session.saves().unwrap();
    assert_eq!(saves.image(FLASH).unwrap()[3], 0x0f);
    assert!(saves.offer(FLASH).is_none());
    assert!(saves.offer(PARAMETER_RAM).is_none());
}

#[test]
fn pippin_movie_fixed_start_discards_the_sidecar_and_checks_durable_bytes() {
    use crate::movie::BadManifest;

    let clock = VirtualClock::default();
    let dir = Scratch::new();
    let mut game = rig(&clock, with_battery(&dir, FIXED), None);
    record(&mut game, false);
    game.run(1);
    let mut movie = round_trip(&game.stop());
    game.driver.close_saves(false).unwrap();
    let board = &seat(&movie).consoles[0];
    assert!(!board.boot.iter().any(|(key, _)| key == "pippin.rtc_cuda"));
    let build =
        |movie: &BenchMovie| Atmark::from_authored_movie(movie, program(), DiscSet::default());
    let mut player = rig(&clock, build(&movie).unwrap(), None);
    player.play(&movie).unwrap();
    assert_eq!(player.paused_by(), REPRODUCED);
    let Manifest::Bound { seats, .. } = &mut movie.manifest else {
        unreachable!()
    };
    seats[0].consoles[0].durable[1].bytes[0] ^= 1;
    let error = build(&movie).err().unwrap();
    assert!(matches!(
        error.get_ref().unwrap().downcast_ref::<BadManifest>(),
        Some(BadManifest::Durable(_))
    ));
}

fn mismatch(result: io::Result<Atmark>) -> Mismatch {
    let error = result.err().unwrap();
    error
        .get_ref()
        .unwrap()
        .downcast_ref::<Mismatch>()
        .unwrap()
        .clone()
}

#[test]
fn pippin_movie_requires_the_selected_local_rom_and_ordered_disc_maps() {
    let clock = VirtualClock::default();
    let mut game = rig(&clock, console(), None);
    record(&mut game, false);
    game.run(1);
    let movie = game.stop();
    let firmware = Scratch::new();
    let missing = Atmark::from_movie(&movie, &firmware.0, discs([152, 155]))
        .err()
        .unwrap();
    assert_eq!(missing.kind(), io::ErrorKind::NotFound);
    let message = missing.to_string();
    for &hash in top_content::firmware::pippin::CATALOG[1].sha1() {
        assert!(message.contains(hash));
    }
    let mut changed = program();
    changed[0] ^= 1;
    assert_eq!(
        mismatch(Atmark::from_authored_movie(
            &movie,
            changed,
            discs([152, 155])
        )),
        Mismatch::Firmware("pippin.rom".into())
    );
    for set in [discs([155, 152]), DiscSet::default()] {
        assert_eq!(
            mismatch(Atmark::from_authored_movie(&movie, program(), set)),
            Mismatch::Medium("disc".into())
        );
    }
    let mut other = console();
    other.set_port_device(1, APPLEJACK).unwrap();
    let mut player = rig(&clock, other, None);
    assert_eq!(
        refusal(player.play(&movie)),
        MovieRefusal::Mismatch(Mismatch::Boot("adb".into()))
    );
}

/// Give an edited row consistent seat digests, so the test reaches the
/// family's reader and the comparison with the rebuilt machine.
fn edited(movie: &BenchMovie, edit: impl FnOnce(&mut SeatManifest)) -> BenchMovie {
    let mut changed = movie.clone();
    let Manifest::Bound { seats, identity } = &mut changed.manifest else {
        unreachable!()
    };
    edit(&mut seats[0]);
    identity.seats[0].seat = seat_identity(&seats[0]);
    changed
}

#[test]
fn pippin_movie_rejects_malformed_boot_and_a_different_execution_law() {
    let clock = VirtualClock::default();
    let mut game = rig(&clock, console(), None);
    record(&mut game, false);
    game.run(1);
    let movie = game.stop();
    let bad_boot = |key: &str, bytes: &[u8]| {
        let changed = edited(&movie, |seat| {
            let boot = &mut seat.consoles[0].boot;
            boot.iter_mut().find(|(k, _)| k == key).unwrap().1 = bytes.into();
        });
        assert_eq!(mismatch(replay(&changed)), Mismatch::Boot(key.into()));
    };
    bad_boot("adb", &[1]);
    bad_boot("adb", &[1, 200]);
    bad_boot("clock.start", &[0]);
    bad_boot("pippin.rom", b"unknown");
    bad_boot("power", &[0; 9]);
    let module = edited(&movie, |seat| {
        let entry = seat
            .entries
            .iter_mut()
            .find(|e| e.id == EXPANSION_KEY)
            .unwrap();
        entry.value = "3mib".into();
    });
    assert_eq!(
        mismatch(replay(&module)),
        Mismatch::Entry(EXPANSION_KEY.into())
    );
    let other = edited(&movie, |seat| seat.law.schema ^= 1);
    assert_eq!(mismatch(replay(&other)), Mismatch::Schema);
    let other = edited(&movie, |seat| seat.law.field_cut += 1);
    assert_eq!(mismatch(replay(&other)), Mismatch::FieldCut);
    let other = edited(&movie, |seat| seat.law.profile = "play".into());
    assert_eq!(mismatch(replay(&other)), Mismatch::Profile("play".into()));
}

#[test]
fn pippin_movie_replays_atworld_and_kmp2000_and_rejects_model_mismatch() {
    let clock = VirtualClock::default();
    for chosen in [Model::AtWorld, Model::Kmp2000] {
        let source = Atmark::authored_model(chosen, 2, program(), discs([152, 155]), FIXED, None);
        let mut game = rig(&clock, source, None);
        record(&mut game, false);
        game.run(2);
        let end = point(&mut game);
        let movie = round_trip(&game.stop());
        let row = seat(&movie);
        assert_eq!(row.consoles[0].name, chosen.id());
        assert!(
            row.entries
                .iter()
                .any(|e| e.id == MODEL_KEY && e.value == chosen.id())
        );

        let rebuilt = Atmark::from_authored_movie(&movie, program(), discs([152, 155])).unwrap();
        let mut player = rig(&clock, rebuilt, None);
        player.play(&movie).unwrap();
        assert_eq!(player.paused_by(), REPRODUCED);
        assert_eq!(point(&mut player), end);

        let bad_model = edited(&movie, |seat| {
            let entry = seat.entries.iter_mut().find(|e| e.id == MODEL_KEY).unwrap();
            entry.value = "unknown".into();
        });
        assert_eq!(
            mismatch(replay(&bad_model)),
            Mismatch::Entry(MODEL_KEY.into())
        );

        let disagree = edited(&movie, |seat| {
            let entry = seat.entries.iter_mut().find(|e| e.id == MODEL_KEY).unwrap();
            entry.value = Model::Atmark.id().into();
        });
        assert_eq!(mismatch(replay(&disagree)), Mismatch::Consoles);

        let mut wrong_player = rig(&clock, console(), None);
        assert!(matches!(
            refusal(wrong_player.play(&movie)),
            MovieRefusal::Mismatch(Mismatch::Consoles | Mismatch::Entry(_))
        ));
    }
}
