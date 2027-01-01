// SPDX-License-Identifier: MPL-2.0
//! Movies of the PC-FX and the PC-FXGA, replayed on the console that the
//! manifest describes (ADR-0042 §2.13). The boot ROMs are of this project.
use std::num::NonZeroU8;

use top_core::{
    CdMedia, CdTrack, System,
    pcfx::{HuExeProgram, PcfxBios, PcfxPortDevice, PcfxProfile, PcfxSaveStore, PcfxTimebase},
};
use top_session::{PCFX_MOUSE, PcfxBoot, PcfxSession};
use top_workbench::SeatManifest;

use super::{
    a2600::state,
    jag::on_a_large_stack,
    mcd::{boot, edited, first_difference, saves},
    *,
};
use crate::{
    launch::pcfx::{
        BIOS, BOARD, DISC, FIRST_DISC, FXBMP, PORTS, PROGRAM, PcfxMedia, RecordedStart,
        ReplayLaunchError, from_manifest, from_movie,
    },
    pcfx::PcfxRuntimeSession,
    v810_fixture as fixture,
};

/// A program that folds the words of both controller ports into main RAM for
/// ever. With `save`, it first writes `$12` to the internal backup memory.
fn program(save: bool) -> Vec<u8> {
    const MOVEA: u8 = 0x28;
    const IN_H: u8 = 0x39;
    const OUT_H: u8 = 0x3d;

    let mut asm = fixture::Asm::new();
    if save {
        asm.op32(MOVEA, 0, 3, 1);
        asm.op32(OUT_H, 0, 3, 0xc80); // The backup gate.
        asm.op32(0x2f, 0, 4, 0xe000); // MOVHI
        asm.op32(MOVEA, 0, 3, 0x12);
        asm.op32(0x34, 4, 3, 0x100); // ST.B
    }
    asm.op32(MOVEA, 0, 1, 0x1000);
    asm.op32(MOVEA, 0, 2, 0);
    asm.op32(MOVEA, 0, 5, 0);
    let start = asm.offset();
    asm.op32(MOVEA, 0, 3, 5); // An input transfer.
    asm.op32(OUT_H, 0, 3, 0);
    asm.op32(OUT_H, 0, 3, 0x80);
    let wait = asm.offset();
    asm.op32(IN_H, 0, 3, 0x80);
    asm.op32(0x2d, 3, 3, 8); // ANDI: the end of the second transfer.
    back(&mut asm, 2, wait); // BE
    // The low halves are last, because they end the transfers.
    for port in [0x42, 0xc2, 0x40, 0xc0] {
        asm.op32(IN_H, 0, 3, port);
        asm.op16(0x01, 3, 2); // ADD r3, r2
        asm.op16(0x01, 2, 5); // ADD r2, r5
    }
    asm.op32(0x37, 1, 5, 0); // ST.W
    back(&mut asm, 5, start); // BR
    asm.finish()
}

fn back(asm: &mut fixture::Asm, condition: u8, target: usize) {
    let distance = i16::try_from(asm.offset() - target).unwrap();
    asm.branch(condition, -distance);
}

pub(super) fn boot_rom(save: bool) -> Vec<u8> {
    fixture::boot_image(&program(save))
}

fn bios(save: bool) -> PcfxBios {
    PcfxBios::synthetic(boot_rom(save).into()).unwrap()
}

/// A disc without sectors and without a fingerprint.
fn unnamed(number: u8) -> CdMedia {
    let track = CdTrack {
        start: 0,
        index_one: 150,
        data: false,
    };
    CdMedia::try_new(vec![track].into_boxed_slice(), 152 + u32::from(number)).unwrap()
}

/// Discs without sectors, each named by its number.
fn discs(numbers: &[u8]) -> Vec<CdMedia> {
    let disc = |&number: &u8| unnamed(number).with_fingerprint([number; 32]);
    numbers.iter().map(disc).collect()
}

fn program_file() -> Vec<u8> {
    let data = program(false);
    let size = u32::try_from(data.len()).unwrap();
    fixture::huexe_image(0x8000, size, &data)
}

fn upload() -> HuExeProgram {
    HuExeProgram::parse([program_file()]).unwrap()
}

/// A movie of a direct upload and its two files. Its card has [`boot_rom`]
/// without a save.
pub(super) fn upload_of_two_files() -> (BenchMovie, [Vec<u8>; 2]) {
    let files = [
        fixture::huexe_image(0x2_0000, 4, &[1, 2, 3, 4]),
        program_file(),
    ];
    let program = HuExeProgram::parse(&files).unwrap();
    let boot = PcfxBoot::huexe(bios(false), false, program);
    (short_movie(console(boot)), files)
}

fn media(numbers: &[u8]) -> PcfxMedia {
    PcfxMedia {
        bios: bios(false),
        discs: discs(numbers),
        program: None,
    }
}

fn console(boot: PcfxBoot) -> PcfxRuntimeSession {
    let session = PcfxSession::boot(boot, NonZeroU64::MIN).unwrap();
    PcfxRuntimeSession::from(session)
}

/// A console whose memory depends on when each control was held.
fn plain() -> PcfxRuntimeSession {
    console(PcfxBoot::disc(bios(false), false, Vec::new()))
}

fn row(movie: &BenchMovie) -> SeatManifest {
    let Manifest::Bound { seats, .. } = &movie.manifest else {
        panic!("a recorded movie has a bound manifest");
    };
    seats[0].clone()
}

fn mismatch(result: Result<PcfxRuntimeSession, ReplayLaunchError>) -> Mismatch {
    match result.err() {
        Some(ReplayLaunchError::Mismatch(mismatch)) => mismatch,
        other => panic!("expected a mismatch, got {other:?}"),
    }
}

/// Play `movie` on a console from its manifest.
fn replay(movie: &BenchMovie, media: PcfxMedia, lead: u8) -> (MovieEvent, (Time, u64)) {
    let movie = BenchMovie::decode(&movie.encode().unwrap()).unwrap();
    let mut console = from_movie(&movie, media).unwrap();
    let lead = NonZeroU8::new(lead);
    console.session().set_run_ahead(lead).unwrap();
    let clock = VirtualClock::default();
    let mut player = rig(&clock, console, None);
    player.play(&movie).unwrap();
    (player.paused_by(), state(&mut player))
}

fn send(rig: &mut Rig<'_>, kind: HostEventKind) {
    let event = HostEvent { at: None, kind };
    rig.driver.command(Command::Input(event)).unwrap();
}

fn plug(rig: &mut Rig<'_>, port: u32, device: u32) {
    let change = Command::SetPortDevice { port, device };
    rig.driver.command(change).unwrap();
}

/// The records of `movie` without the one at `dropped`, each at its own turn.
fn without(movie: &BenchMovie, dropped: usize) -> Vec<(usize, u64)> {
    let records = movie.log.records().iter().enumerate();
    records
        .filter(|(index, _)| *index != dropped)
        .map(|(index, record)| (index, record.turn()))
        .collect()
}

fn short_movie(session: PcfxRuntimeSession) -> BenchMovie {
    let clock = VirtualClock::default();
    let mut recorder = rig(&clock, session, None);
    recorder.record();
    recorder.pad(&[Button::Down]);
    recorder.run(2);
    recorder.stop()
}

#[test]
fn a_reset_the_controls_and_a_change_of_device_replay_with_run_ahead() {
    on_a_large_stack(|| {
        let clock = VirtualClock::default();
        let mut recorder = rig(&clock, plain(), None);
        recorder.record();
        recorder.run(1);
        // The program forgets what was before the reset, so it comes first.
        send(&mut recorder, HostEventKind::Reset(ResetKind::Soft));
        recorder.run(1);
        recorder.pad(&[Button::Left]);
        recorder.run(1);
        // Inside the field.
        let cut = recorder.driver.session.cut();
        let mut inside = pad(&[Button::Up]);
        inside.at = Some(Time::pcfx(cut.edge + 100 * PcfxTimebase::LINE));
        recorder.driver.command(Command::Input(inside)).unwrap();
        recorder.run(1);
        plug(&mut recorder, 1, PCFX_MOUSE);
        let motion = HostEventKind::Mouse {
            port: 1,
            dx: 5,
            dy: -3,
            buttons: 1,
        };
        send(&mut recorder, motion);
        recorder.run(2);
        plug(&mut recorder, 0, 0);
        recorder.run(2);
        let end = state(&mut recorder);
        let movie = recorder.stop();
        assert_eq!((movie.end, movie.log.records().len()), (8, 6));
        // The devices at power-on, and not those of the end.
        assert_eq!(boot(&movie, PORTS[0]), Some(&[1][..]));
        assert_eq!(boot(&movie, PORTS[1]), Some(&[0][..]));

        for lead in [0, 2] {
            assert_eq!(replay(&movie, media(&[]), lead), (REPRODUCED, end));
        }
        for dropped in 0..6 {
            let mutant = edited(&movie, &without(&movie, dropped));
            let (event, _) = replay(&mutant, media(&[]), 0);
            if dropped == 3 {
                // The motion has no mouse to go to.
                assert!(matches!(event, MovieEvent::Refused { .. }), "{event:?}");
            } else {
                assert_eq!(first_difference(&event), 8, "{dropped}");
            }
        }
        let mut late = without(&movie, 5);
        late.push((5, 7));
        let (event, _) = replay(&edited(&movie, &late), media(&[]), 0);
        assert_eq!(first_difference(&event), 8);
    });
}

#[test]
fn run_ahead_changes_nothing_in_a_movie() {
    on_a_large_stack(|| {
        let record = |lead| {
            let mut console = plain();
            let lead = NonZeroU8::new(lead);
            console.session().set_run_ahead(lead).unwrap();
            let clock = VirtualClock::default();
            let mut recorder = rig(&clock, console, None);
            recorder.record();
            recorder.pad(&[Button::Down]);
            recorder.run(2);
            recorder.pad(&[Button::Left]);
            recorder.run(2);
            let end = state(&mut recorder);
            (recorder.stop(), end)
        };
        let (_, end) = record(0);
        let (movie, ahead_end) = record(2);
        assert_eq!(ahead_end, end);
        for lead in [0, 2] {
            assert_eq!(replay(&movie, media(&[]), lead), (REPRODUCED, end));
        }
    });
}

#[test]
fn a_movie_from_here_goes_back_by_rewind_and_by_state() {
    on_a_large_stack(|| {
        let clock = VirtualClock::default();
        let mut recorder = rig(&clock, plain(), None);
        recorder.pad(&[Button::Right]);
        recorder.run(2);
        // The manifest keeps the devices of the start.
        plug(&mut recorder, 1, PCFX_MOUSE);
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
        assert_eq!(boot(&movie, PORTS[1]), Some(&[0][..]));

        for lead in [0, 2] {
            assert_eq!(replay(&movie, media(&[]), lead), (REPRODUCED, end));
        }
        // The edit itself keeps the turns of a movie that starts from a state.
        let same = edited(&movie, &without(&movie, usize::MAX));
        assert_eq!(replay(&same, media(&[]), 0), (REPRODUCED, end));
        for dropped in 0..3 {
            let mutant = edited(&movie, &without(&movie, dropped));
            let (event, _) = replay(&mutant, media(&[]), 0);
            assert_eq!(first_difference(&event), 11, "{dropped}");
        }
    });
}

#[test]
fn a_change_of_disc_and_a_power_cycle_replay() {
    on_a_large_stack(|| {
        let ports = [PcfxPortDevice::Pad, PcfxPortDevice::Mouse];
        let start = PcfxBoot::disc(bios(false), false, discs(&[1, 2]));
        let clock = VirtualClock::default();
        let mut recorder = rig(&clock, console(start.starting_with(ports, 1)), None);
        recorder.record();
        recorder.run(1);
        for kind in [
            HostEventKind::DiscEjected(true),
            HostEventKind::DiscIndex(0),
            HostEventKind::DiscEjected(false),
        ] {
            send(&mut recorder, kind);
        }
        plug(&mut recorder, 1, 1);
        recorder.run(2);
        let before = state(&mut recorder);
        // The console keeps what is in the tray and in the ports now.
        send(&mut recorder, HostEventKind::Reset(ResetKind::PowerOn));
        assert_eq!(recorder.driver.session.cut(), Time::pcfx(0));
        recorder.pad(&[Button::Left]);
        recorder.run(2);
        send(&mut recorder, HostEventKind::DiscEjected(true));
        recorder.run(1);
        let end = state(&mut recorder);
        let movie = recorder.stop();
        assert_eq!((movie.end, movie.log.records().len()), (6, 7));
        assert_eq!(boot(&movie, FIRST_DISC), Some(&[0, 0, 0, 1][..]));
        assert_eq!(boot(&movie, PORTS[1]), Some(&[2][..]));

        for lead in [0, 2] {
            assert_eq!(replay(&movie, media(&[1, 2]), lead), (REPRODUCED, end));
        }
        let mut player = rig(&clock, from_movie(&movie, media(&[1, 2])).unwrap(), None);
        player.play(&movie).unwrap();
        player.run(3);
        assert_eq!(state(&mut player), before);
        assert_eq!(player.paused_by(), REPRODUCED);
        let core = player.driver.session.core();
        let tray = core.media().unwrap();
        assert_eq!((tray.ejected(), tray.image_index()), (true, 0));
        for dropped in [5, 6] {
            let mutant = edited(&movie, &without(&movie, dropped));
            let (event, _) = replay(&mutant, media(&[1, 2]), 0);
            assert_eq!(first_difference(&event), 6, "{dropped}");
        }
    });
}

#[test]
fn the_manifest_builds_the_console_and_not_the_files_alone() {
    on_a_large_stack(|| {
        let ports = [PcfxPortDevice::Mouse, PcfxPortDevice::Pad];
        let start = PcfxBoot::disc(bios(false), true, discs(&[1, 2, 3]));
        let movie = short_movie(console(start.starting_with(ports, 2)));
        for (key, value) in [
            (BOARD, &[0][..]),
            (FXBMP, &[1]),
            (FIRST_DISC, &[0, 0, 0, 2]),
            (PORTS[0], &[2]),
            (PORTS[1], &[1]),
        ] {
            assert_eq!(boot(&movie, key), Some(value), "{key}");
        }
        assert!(saves(&movie).is_empty(), "freshly formatted memories");
        let recorded = RecordedStart::of_movie(&movie).unwrap();
        assert_eq!((recorded.first, recorded.ports), (2, ports));
        assert!(recorded.fxbmp);
        assert_eq!(recorded.bios, bios(false).identity().0);
        for lead in [0, 2] {
            assert_eq!(replay(&movie, media(&[1, 2, 3]), lead).0, REPRODUCED);
        }

        let bare = short_movie(plain());
        for key in [FXBMP, FIRST_DISC] {
            assert_eq!(boot(&bare, key), None);
        }
        // The card is part of the state schema, which is compared first.
        for (card, first) in [
            (false, Mismatch::Schema),
            (true, Mismatch::Medium(DISC.into())),
        ] {
            let clock = VirtualClock::default();
            let other = console(PcfxBoot::disc(bios(false), card, Vec::new()));
            let mut player = rig(&clock, other, None);
            assert_eq!(
                refusal(player.play(&movie)),
                MovieRefusal::Mismatch(first),
                "{card}"
            );
        }
    });
}

#[test]
fn a_direct_upload_replays_on_the_card() {
    on_a_large_stack(|| {
        let start = || PcfxBoot::huexe(bios(false), false, upload());
        let movie = short_movie(console(start()));
        assert_eq!(boot(&movie, BOARD), Some(&[1][..]));
        let [file] = &row(&movie).consoles[0].media[..] else {
            panic!("one file")
        };
        assert_eq!(file.role, PROGRAM);
        let host = |program| PcfxMedia {
            program,
            ..media(&[])
        };
        for lead in [0, 2] {
            assert_eq!(replay(&movie, host(Some(upload())), lead).0, REPRODUCED);
        }
        let other = HuExeProgram::parse([fixture::huexe_image(0x8000, 2, &[0, 0])]).unwrap();
        for program in [None, Some(other)] {
            assert_eq!(
                mismatch(from_movie(&movie, host(program))),
                Mismatch::Medium(PROGRAM.into())
            );
        }
    });
}

#[test]
fn other_files_and_a_damaged_row_are_refused() {
    on_a_large_stack(|| {
        let start = PcfxBoot::disc(bios(false), false, discs(&[1, 2]));
        let movie = short_movie(console(start));
        for numbers in [&[][..], &[1], &[2, 1], &[1, 2, 3]] {
            assert_eq!(
                mismatch(from_movie(&movie, media(numbers))),
                Mismatch::Medium(DISC.into()),
                "{numbers:?}"
            );
        }
        let host = PcfxMedia {
            bios: bios(true),
            ..media(&[1, 2])
        };
        assert_eq!(
            mismatch(from_movie(&movie, host)),
            Mismatch::Firmware(BIOS.into())
        );

        // No digest stands for a disc without a fingerprint.
        let mut zero = row(&movie);
        zero.consoles[0].media[0].digest = [0; 32];
        let mut host = media(&[1, 2]);
        host.discs[0] = unnamed(1);
        assert_eq!(
            mismatch(from_manifest(&zero, host)),
            Mismatch::Medium(DISC.into())
        );

        let good = row(&movie);
        let with = |key: &str, value: &[u8]| {
            let mut row = good.clone();
            let record = &mut row.consoles[0].boot;
            record.retain(|(name, _)| name != key);
            record.push((key.into(), value.to_vec()));
            from_manifest(&row, media(&[1, 2]))
        };
        for (key, value) in [
            (BOARD, &[2][..]),
            (FXBMP, &[0]),
            (FIRST_DISC, &[0, 0, 1]),
            (FIRST_DISC, &[0, 0, 1, 0]),
            (PORTS[0], &[3]),
            (PORTS[1], &[]),
        ] {
            let result = with(key, value).err();
            assert!(
                matches!(result, Some(ReplayLaunchError::Unsupported)),
                "{key}: {result:?}"
            );
        }
        assert!(matches!(
            with(FIRST_DISC, &[0, 0, 0, 2]).err(),
            Some(ReplayLaunchError::Boot(_))
        ));
        for (key, value) in [(BOARD, 1), ("other", 0)] {
            assert!(matches!(mismatch(with(key, &[value])), Mismatch::Boot(_)));
        }
        let mut twice = good.clone();
        twice.consoles[0].boot.push((BOARD.into(), vec![0]));
        assert!(matches!(
            from_manifest(&twice, media(&[1, 2])).err(),
            Some(ReplayLaunchError::Unsupported)
        ));
    });
}

#[test]
fn a_movie_starts_with_the_saves_of_the_player() {
    on_a_large_stack(|| {
        let fresh = plain();
        let mut first = fresh.export_cd_bram().unwrap().to_vec();
        first[0x200] = 0x5a;
        let mut card = vec![0; PcfxSaveStore::FxBmp.capacity()];
        card[7] = 9;
        let boot = PcfxBoot::disc(bios(true), true, Vec::new());
        let session = PcfxSession::boot_with_backups(
            boot,
            NonZeroU64::MIN,
            Some(first.as_slice()),
            Some(card.as_slice()),
        );
        let clock = VirtualClock::default();
        let mut recorder = rig(&clock, PcfxRuntimeSession::from(session.unwrap()), None);
        recorder.record();
        recorder.pad(&[Button::Down]);
        recorder.run(4);
        let end = state(&mut recorder);
        let movie = recorder.stop();
        // The saves of the start are also the start of a movie from later on.
        let system = "test".into();
        let start = MovieCommand::RecordFromHere { system };
        recorder.movie(start).unwrap();
        recorder.pad(&[Button::Up]);
        recorder.run(3);
        let later_end = state(&mut recorder);
        let later = recorder.stop();
        let written = recorder.driver.session.export_cd_bram().unwrap();
        assert_ne!(written, first);

        let host = || PcfxMedia {
            bios: bios(true),
            ..media(&[])
        };
        let names = PcfxSaveStore::ALL.map(PcfxSaveStore::name);
        for (movie, end) in [(&movie, end), (&later, later_end)] {
            assert_eq!(
                saves(movie),
                [(names[0], first.as_slice()), (names[1], card.as_slice())]
            );
            for lead in [0, 2] {
                assert_eq!(replay(movie, host(), lead), (REPRODUCED, end));
            }
        }

        for (index, name) in names.into_iter().enumerate() {
            let mut damaged = row(&movie);
            damaged.consoles[0].durable[index].bytes.pop();
            assert_eq!(
                mismatch(from_manifest(&damaged, host())),
                Mismatch::Durable(name.into())
            );
        }
        let mut twice = row(&movie);
        let again = twice.consoles[0].durable[0].clone();
        twice.consoles[0].durable.push(again);
        assert!(matches!(
            from_manifest(&twice, host()).err(),
            Some(ReplayLaunchError::Unsupported)
        ));
    });
}

/// The refusal of a recording, from power-on and from the current state.
fn no_recording(session: PcfxSession) -> MovieRefusal {
    let clock = VirtualClock::default();
    let mut recorder = rig(&clock, PcfxRuntimeSession::from(session), None);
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
fn what_has_no_manifest_is_refused() {
    on_a_large_stack(|| {
        let boot = PcfxBoot::disc(bios(false), false, vec![unnamed(0)]);
        let session = PcfxSession::boot(boot, NonZeroU64::MIN).unwrap();
        let part = "a disc without a fingerprint";
        assert_eq!(no_recording(session), MovieRefusal::Part(part));

        let bios = bios(false);
        let profile = PcfxProfile::console(&bios, false);
        let system = System::pcfx_power_on(profile, bios, NonZeroU64::MIN).unwrap();
        let session = PcfxSession::from_pcfx_system(system);
        assert_eq!(no_recording(session), MovieRefusal::CannotRecord);
    });
}
