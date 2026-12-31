// SPDX-License-Identifier: MPL-2.0
//! Movies of the PC Engine `HuCard` family on the common `TOPM` v2 container
//! (ADR-0042 §4 step 12).
use std::sync::Arc;

use top_content::mmi::{self, MmiSet};
use top_core::{
    CdMedia, CdSector, CdTrack,
    pce::{
        PceAccessories, PceBase, PceController, PceDevice, PceMapper, PcePad3Switch, PcePad6Mode,
        PceProfile, PceRegion, PceRevision, PceSaveStore, PceTurbo,
        cd::{CdBoard, CdBoot, CdUnit, FirmwareRole},
        ld::{LdBoot, LdBootMedia, NEC_PAC_BIOS_LEN, NecPacRegion},
    },
};
use top_host_api::ControlError;
use top_session::{PcePadSwitches, PceSession, pce::PCE_TURBO_I_KEY, pce::PceLdVideo};
use top_time::PceTimebase as Grid;

use super::*;
use crate::launch::{
    ld,
    pce::{
        CD_FIRMWARE_ROLE, CD_UNIT, DISC, FIRMWARE, HUCARD, LD_SIDE, LD_VIDEO, PceCdMedia,
        PceLdMedia, PceMedia, ReplayLaunchError, from_cd_movie, from_ld_movie_authored, from_movie,
    },
};

const VI_HOST_BIT: u16 = 1 << 11;
const I_HOST_BIT: u16 = 1 << 8;
const II_HOST_BIT: u16 = 1 << 0;
const RUN_HOST_BIT: u16 = 1 << 3;

/// A small synthetic `HuCard` ROM that maps I/O and WRAM and latches pressed
/// joypad buttons into `$2000`.
pub(super) fn reader_rom(fill: u8) -> Vec<u8> {
    let mut rom = vec![fill; 0x2000];
    let program = [
        0xa9, 0xff, // LDA #$FF
        0x53, 0x04, // TAM #$04 (I/O at $4000-$5FFF)
        0xa9, 0xf8, // LDA #$F8
        0x53, 0x02, // TAM #$02 (WRAM at $2000-$3FFF)
        0x9c, 0x00, 0x20, // STZ $2000
        0xad, 0x00, 0x50, // LDA $5000 (joypad, active low)
        0x49, 0xff, // EOR #$FF (active high)
        0x0d, 0x00, 0x20, // ORA $2000
        0x8d, 0x00, 0x20, // STA $2000
        0x4c, 0x0b, 0xe0, // JMP $E00B
    ];
    rom[..program.len()].copy_from_slice(&program);
    rom[0x1ffe..].copy_from_slice(&0xe000u16.to_le_bytes());
    rom
}

pub(super) fn boot_pce(profile: PceProfile, rom: &[u8], accessories: PceAccessories) -> PceSession {
    PceSession::boot_with_accessories(profile, rom, accessories, NonZeroU64::MIN).unwrap()
}

type SessionState = (Time, u64, Option<top_session::FrameDigests>);

fn session_state(rig: &mut Rig<'_>) -> SessionState {
    let session = &mut rig.driver.session;
    (
        session.cut(),
        session.state_hash().unwrap(),
        session.frame_digests(),
    )
}

fn send(rig: &mut Rig<'_>, event: HostEvent) {
    rig.driver.command(Command::Input(event)).unwrap();
}

fn replay(movie: &BenchMovie, rom: &[u8]) -> (MovieEvent, SessionState) {
    let movie = BenchMovie::decode(&movie.encode().unwrap()).unwrap();
    let clock = VirtualClock::default();
    let session = from_movie(&movie, PceMedia { rom }).unwrap();
    let mut player = rig(&clock, session, None);
    player.play(&movie).unwrap();
    (player.paused_by(), session_state(&mut player))
}

/// Ported from `pce/tests.rs::movie_replays_timed_pad_and_reset_in_acceptance_order`.
/// Per ADR-0042 L3, timed events are admitted at the turn boundary instead of
/// mid-field.
#[test]
fn timed_pad_and_reset_replay_in_acceptance_order() {
    let rom = reader_rom(0);
    let clock = VirtualClock::default();
    let mut recorder = rig(
        &clock,
        boot_pce(PceProfile::default(), &rom, PceAccessories::default()),
        None,
    );
    let effect = Time::pce(Grid::LINE + 13);
    let timed_pad = |buttons| HostEvent {
        at: Some(effect),
        kind: HostEventKind::Pad { port: 0, buttons },
    };

    recorder.record();
    recorder
        .driver
        .command(Command::Input(timed_pad(I_HOST_BIT)))
        .unwrap();
    for kind in [
        HostEventKind::Pad {
            port: 0,
            buttons: II_HOST_BIT,
        },
        HostEventKind::Reset(ResetKind::Soft),
        HostEventKind::Pad {
            port: 0,
            buttons: RUN_HOST_BIT,
        },
    ] {
        send(
            &mut recorder,
            HostEvent {
                at: Some(effect),
                kind,
            },
        );
    }
    assert!(matches!(
        recorder.driver.command(Command::Input(HostEvent {
            at: Some(Time::nes(1)),
            kind: HostEventKind::Pad {
                port: 0,
                buttons: 0,
            },
        })),
        Err(CommandError::Input(top_host_api::EventError::Unsupported))
    ));
    recorder.run(4);
    let end = session_state(&mut recorder);
    let movie = recorder.stop();
    assert_eq!((movie.end, movie.log.records().len()), (4, 4));
    assert_eq!(replay(&movie, &rom), (REPRODUCED, end));
}

/// Ported from `pce/tests.rs::movie_replays_port_device_inputs`.
#[test]
fn port_device_inputs_replay_on_turbotap() {
    let rom = reader_rom(0);
    let tap = PceController::TurboTap([
        PceDevice::AvenuePad6,
        PceDevice::Mouse,
        PceDevice::Empty,
        PceDevice::Empty,
        PceDevice::Empty,
    ]);
    let profile = PceProfile {
        controller: tap,
        ..PceProfile::default()
    };
    let clock = VirtualClock::default();
    let mut recorder = rig(
        &clock,
        boot_pce(profile, &rom, PceAccessories::default()),
        None,
    );
    recorder.record();
    send(
        &mut recorder,
        HostEvent {
            at: None,
            kind: HostEventKind::Pad {
                port: 0,
                buttons: VI_HOST_BIT,
            },
        },
    );
    send(
        &mut recorder,
        HostEvent {
            at: None,
            kind: HostEventKind::Option {
                key: PCE_TURBO_I_KEY.into(),
                value: "fast".into(),
            },
        },
    );
    send(
        &mut recorder,
        HostEvent {
            at: None,
            kind: HostEventKind::Mouse {
                port: 0,
                dx: -300,
                dy: 7,
                buttons: 2,
            },
        },
    );
    send(
        &mut recorder,
        HostEvent {
            at: None,
            kind: HostEventKind::Reset(ResetKind::Soft),
        },
    );
    recorder.run(4);
    let end = session_state(&mut recorder);
    let movie = recorder.stop();
    assert_eq!((movie.end, movie.log.records().len()), (4, 4));
    assert_eq!(replay(&movie, &rom), (REPRODUCED, end));
}

#[test]
fn power_on_recording_replays_and_rejects_mutants() {
    let rom = reader_rom(0);
    let clock = VirtualClock::default();
    let mut recorder = rig(
        &clock,
        boot_pce(PceProfile::default(), &rom, PceAccessories::default()),
        None,
    );
    recorder.record();
    recorder.run(4);
    send(
        &mut recorder,
        HostEvent {
            at: None,
            kind: HostEventKind::Pad {
                port: 0,
                buttons: I_HOST_BIT,
            },
        },
    );
    send(
        &mut recorder,
        HostEvent {
            at: None,
            kind: HostEventKind::Pad {
                port: 0,
                buttons: RUN_HOST_BIT,
            },
        },
    );
    recorder.run(4);
    send(
        &mut recorder,
        HostEvent {
            at: None,
            kind: HostEventKind::Pad {
                port: 0,
                buttons: 0,
            },
        },
    );
    recorder.run(4);
    let end = session_state(&mut recorder);
    let movie = recorder.stop();
    assert_eq!((movie.end, movie.log.records().len()), (12, 3));
    assert_eq!(replay(&movie, &rom), (REPRODUCED, end));

    let with_order = |order: &[usize]| {
        let (manifest, start) = (movie.manifest.clone(), movie.start.clone());
        let mut out = Recorder::new(manifest, start, ANCHOR_INTERVAL).unwrap();
        for turn in 0..movie.end {
            for &index in order {
                let record = &movie.log.records()[index];
                if let Record::Input { seat, event, .. } = record
                    && record.turn() == turn
                {
                    out.input(*seat, Time::pce(0), event.clone());
                }
            }
            out.end_turn();
        }
        let last = movie.anchors.last().unwrap().seats.clone();
        out.finish(Some(last)).unwrap()
    };

    assert_eq!(replay(&with_order(&[0, 1, 2]), &rom).0, REPRODUCED);
    for mutant in [&[0, 2][..], &[1, 0, 2][..]] {
        let movie = with_order(mutant);
        let clock = VirtualClock::default();
        let session = from_movie(&movie, PceMedia { rom: &rom }).unwrap();
        let mut player = rig(&clock, session, None);
        player.play(&movie).unwrap();
        match player.paused_by() {
            MovieEvent::Diverged(divergence) => {
                assert_eq!(divergence.at.turns, 12, "mutant {mutant:?}");
            }
            other => panic!("mutant {mutant:?}: expected divergence at turn 12, got {other:?}"),
        }
    }
}

#[test]
fn durable_save_and_switches_round_trip_through_movie() {
    let rom = reader_rom(0);
    let profile = PceProfile {
        base: PceBase::TurboGrafx16,
        region: PceRegion::UnitedStates,
        revision: PceRevision::Huc6280A,
        mapper: PceMapper::Linear,
        controller: PceController::TurboTap([
            PceDevice::AvenuePad3,
            PceDevice::AvenuePad6,
            PceDevice::Empty,
            PceDevice::Empty,
            PceDevice::Empty,
        ]),
        boot_seed: 0xfeed_face_cafe_babe,
    };
    let accessories = PceAccessories {
        tennokoe2: true,
        memory_base: true,
    };
    let switches = PcePadSwitches {
        turbo: [PceTurbo::Slow, PceTurbo::Fast],
        avenue3: PcePad3Switch::Run,
        avenue6: PcePad6Mode::SixButton,
    };
    let mut session = boot_pce(profile, &rom, accessories);
    let mut bram = session.primary_save(PceSaveStore::Bram).unwrap().to_vec();
    bram[0x40] = 0x72;
    session
        .load_initial_save(PceSaveStore::Bram, &bram)
        .unwrap();
    session.set_pad_switches(switches).unwrap();

    let clock = VirtualClock::default();
    let mut recorder = rig(&clock, session, None);
    recorder.record();
    recorder.run(4);
    let end = session_state(&mut recorder);
    let movie = recorder.stop();
    assert_eq!(replay(&movie, &rom), (REPRODUCED, end));
}

#[test]
fn mismatched_rom_and_profile_are_refused() {
    let rom = reader_rom(0);
    let other_rom = reader_rom(0xea);
    let clock = VirtualClock::default();
    let mut recorder = rig(
        &clock,
        boot_pce(PceProfile::default(), &rom, PceAccessories::default()),
        None,
    );
    recorder.record();
    recorder.run(2);
    let movie = recorder.stop();

    assert!(matches!(
        from_movie(&movie, PceMedia { rom: &other_rom }),
        Err(ReplayLaunchError::Mismatch(Mismatch::Medium(role))) if role == HUCARD
    ));

    let mut wrong_profile = rig(
        &clock,
        boot_pce(PceProfile::supergrafx(), &rom, PceAccessories::default()),
        None,
    );
    assert!(matches!(
        refusal(wrong_profile.play(&movie)),
        MovieRefusal::Mismatch(Mismatch::Epoch(_))
    ));
}

fn synthetic_disc(marker: u8) -> CdMedia {
    let track = CdTrack {
        start: 0,
        index_one: 150,
        data: true,
    };
    let mut sectors = vec![
        CdSector {
            raw: [0; 2352],
            subcode: [0; 96],
        };
        151
    ];
    sectors[150].raw[0] = marker;
    CdMedia::new(Box::new([track]), 151)
        .unwrap()
        .with_sectors(sectors.into_boxed_slice())
        .unwrap()
}

fn cd_firmware() -> Vec<u8> {
    let mut firmware = vec![0; 0x4_0000];
    let program = [
        0xa9, 0xff, // LDA #$FF
        0x53, 0x04, // TAM #$04 (I/O)
        0x4c, 0x04, 0xe0, // JMP $E004
    ];
    firmware[..program.len()].copy_from_slice(&program);
    firmware[0x1ffe..0x2000].copy_from_slice(&0xe000u16.to_le_bytes());
    firmware
}

fn boot_cd(firmware: &[u8], discs: &[CdMedia], bram: Option<&[u8; 2048]>) -> PceSession {
    PceSession::boot_cd(
        PceProfile::default(),
        CdBoot {
            board: CdBoard {
                unit: CdUnit::Duo,
                firmware: FirmwareRole::ArcadeDuo,
            },
            firmware,
            discs: discs.to_vec().into_boxed_slice(),
            bram,
        },
        PceAccessories::default(),
        NonZeroU64::MIN,
    )
    .unwrap()
}

fn replay_cd(movie: &BenchMovie, media: PceCdMedia<'_>) -> (MovieEvent, SessionState, (bool, u32)) {
    let movie = BenchMovie::decode(&movie.encode().unwrap()).unwrap();
    let clock = VirtualClock::default();
    let session = from_cd_movie(&movie, media).unwrap();
    let mut player = rig(&clock, session, None);
    player.play(&movie).unwrap();
    let event = player.paused_by();
    let tray = {
        let m = player.driver.session.core().media().unwrap();
        (m.ejected(), m.image_index())
    };
    (event, session_state(&mut player), tray)
}

fn rebuild_cd_movie(movie: &BenchMovie, order: &[usize]) -> BenchMovie {
    let mut out =
        Recorder::new(movie.manifest.clone(), movie.start.clone(), ANCHOR_INTERVAL).unwrap();
    for turn in 0..movie.end {
        for &index in order {
            let record = &movie.log.records()[index];
            if let Record::Input { seat, event, .. } = record
                && record.turn() == turn
            {
                out.input(*seat, Time::pce(0), event.clone());
            }
        }
        out.end_turn();
    }
    let last = movie.anchors.last().unwrap().seats.clone();
    out.finish(Some(last)).unwrap()
}

fn send_tray_movie(recorder: &mut Rig<'_>) {
    recorder.record();
    recorder.run(2);
    for kind in [
        HostEventKind::DiscEjected(true),
        HostEventKind::DiscIndex(1),
        HostEventKind::DiscEjected(false),
    ] {
        send(recorder, HostEvent { at: None, kind });
    }
    recorder.run(2);
    for kind in [
        HostEventKind::DiscEjected(true),
        HostEventKind::DiscIndex(2),
    ] {
        send(recorder, HostEvent { at: None, kind });
    }
    recorder.run(2);
}

#[test]
fn cd_tray_swaps_record_replay_and_reject_mutants() {
    let firmware = cd_firmware();
    let discs = [synthetic_disc(1), synthetic_disc(2)];
    let mut bram = [0; 2048];
    bram[0..4].copy_from_slice(b"HUBM");
    bram[0x40] = 0x33;

    let clock = VirtualClock::default();
    let mut recorder = rig(&clock, boot_cd(&firmware, &discs, Some(&bram)), None);
    {
        let media = recorder.driver.session.core().media().unwrap();
        assert!(!media.ejected());
        assert_eq!(media.image_count(), 2);
        assert_eq!(media.image_index(), 0);
        assert_eq!(media.set_image_index(1), Err(ControlError::Refused));
        assert_eq!(media.set_image_index(3), Err(ControlError::Invalid));
    }

    send_tray_movie(&mut recorder);
    let end = session_state(&mut recorder);
    let tray = {
        let media = recorder.driver.session.core().media().unwrap();
        (media.ejected(), media.image_index())
    };
    assert_eq!(tray, (true, 2));
    let movie = recorder.stop();
    assert_eq!((movie.end, movie.log.records().len()), (6, 5));

    let media = PceCdMedia {
        firmware: &firmware,
        discs: &discs,
    };
    assert_eq!(replay_cd(&movie, media), (REPRODUCED, end, tray));

    // Drop DiscIndex(2) at turn 4: tray stays on disc 1 instead of empty.
    let dropped = rebuild_cd_movie(&movie, &[0, 1, 2, 3]);
    let mut player = rig(&clock, from_cd_movie(&dropped, media).unwrap(), None);
    player.play(&dropped).unwrap();
    match player.paused_by() {
        MovieEvent::Diverged(divergence) => assert_eq!(divergence.at.turns, 6),
        other => panic!("expected divergence at turn 6, got {other:?}"),
    }

    // Reorder DiscIndex(1) before DiscEjected(true) at turn 2: refused while closed.
    let reordered = rebuild_cd_movie(&movie, &[1, 0, 2, 3, 4]);
    let mut player = rig(&clock, from_cd_movie(&reordered, media).unwrap(), None);
    player.play(&reordered).unwrap();
    assert_eq!(
        player.paused_by(),
        MovieEvent::Refused {
            turn: 2,
            error: top_host_api::EventError::Refused,
        }
    );

    let mut other_firmware = firmware.clone();
    other_firmware[0x10] = 0xea;
    assert!(matches!(
        from_cd_movie(
            &movie,
            PceCdMedia {
                firmware: &other_firmware,
                discs: &discs,
            },
        ),
        Err(ReplayLaunchError::Mismatch(Mismatch::Firmware(role))) if role == FIRMWARE
    ));
    assert!(matches!(
        from_cd_movie(
            &movie,
            PceCdMedia {
                firmware: &firmware,
                discs: &[synthetic_disc(1), synthetic_disc(7)],
            },
        ),
        Err(ReplayLaunchError::Mismatch(Mismatch::Medium(role))) if role == DISC
    ));
}

fn ld_firmware() -> Vec<u8> {
    let mut firmware = vec![0; NEC_PAC_BIOS_LEN];
    let program = [
        0xa9, 0xff, // LDA #$FF
        0x53, 0x04, // TAM #$04 (I/O)
        0x4c, 0x04, 0xe0, // JMP $E004
    ];
    firmware[..program.len()].copy_from_slice(&program);
    firmware[0x1ffe..0x2000].copy_from_slice(&0xe000u16.to_le_bytes());
    firmware
}

fn synth_ldrom2(title: &str) -> (tempfile::TempDir, Arc<MmiSet>) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("nec-pac-movie.mmi");
    let mut spec = top_mmi_synth::MmiSpec::two_side_reversed_cav_clv();
    "LDROM2".clone_into(&mut spec.system);
    title.clone_into(&mut spec.title);
    top_mmi_synth::write_mmi_to_path(&path, &spec).unwrap();
    let set = Arc::new(MmiSet::open(&path, dir.path()).unwrap());
    (dir, set)
}

fn boot_ld_authored(
    firmware: &[u8],
    mmi: &Arc<MmiSet>,
    hucard: Option<&[u8]>,
    with_video: bool,
) -> PceSession {
    let video = with_video.then(|| {
        let mmi = Arc::clone(mmi);
        let decoder: PceLdVideo = Arc::new(move |slot, index| {
            let side = mmi.sides().get(usize::from(slot))?;
            Some(mmi::decode(side, index).ok()?.pixels.into())
        });
        decoder
    });
    PceSession::from_authored_ld(
        NecPacRegion::Japan,
        LdBoot {
            firmware: Some(firmware),
            hucard,
            media: LdBootMedia::LaserDisc(ld::sides_from_mmi(mmi).into_boxed_slice()),
        },
        PceAccessories::default(),
        NonZeroU64::MIN,
        video,
    )
    .unwrap()
}

fn replay_ld(
    movie: &BenchMovie,
    media: &PceLdMedia<'_>,
) -> (MovieEvent, SessionState, (bool, u32)) {
    let movie = BenchMovie::decode(&movie.encode().unwrap()).unwrap();
    let clock = VirtualClock::default();
    let session = from_ld_movie_authored(NecPacRegion::Japan, &movie, media).unwrap();
    let mut player = rig(&clock, session, None);
    player.play(&movie).unwrap();
    let event = player.paused_by();
    let tray = {
        let m = player.driver.session.core().media().unwrap();
        (m.ejected(), m.image_index())
    };
    (event, session_state(&mut player), tray)
}

#[test]
fn ld_side_swaps_record_replay_and_reject_mutants() {
    let firmware = ld_firmware();
    let (_dir, mmi) = synth_ldrom2("Synthetic LD-ROM² Set A");
    let clock = VirtualClock::default();
    let mut recorder = rig(&clock, boot_ld_authored(&firmware, &mmi, None, true), None);
    {
        let media = recorder.driver.session.core().media().unwrap();
        assert!(!media.ejected());
        assert_eq!(media.image_count(), 2);
        assert_eq!(media.image_index(), 0);
    }

    send_tray_movie(&mut recorder);
    let end = session_state(&mut recorder);
    let tray = {
        let media = recorder.driver.session.core().media().unwrap();
        (media.ejected(), media.image_index())
    };
    assert_eq!(tray, (true, 2));
    let movie = recorder.stop();
    let Manifest::Bound { seats, .. } = &movie.manifest else {
        panic!("expected bound manifest");
    };
    let console = &seats[0].consoles[0];
    assert_eq!(console.media.len(), 2);
    assert!(console.media.iter().all(|m| m.role == LD_SIDE));
    assert_eq!(console.media, ld::side_media_from_mmi(&mmi));
    assert!(
        console
            .boot
            .iter()
            .any(|(k, v)| k == CD_UNIT && v == &[CdUnit::Duo as u8])
    );
    assert!(
        console
            .boot
            .iter()
            .any(|(k, v)| k == CD_FIRMWARE_ROLE && v == &[FirmwareRole::NecPac as u8])
    );
    assert!(console.boot.iter().any(|(k, v)| k == LD_VIDEO && v == &[1]));

    let media = PceLdMedia {
        firmware: &firmware,
        mmi: Arc::clone(&mmi),
        hucard: None,
    };
    assert_eq!(replay_ld(&movie, &media), (REPRODUCED, end, tray));

    // Drop DiscIndex(2) at turn 4: side 1 stays selected instead of empty.
    let dropped = rebuild_cd_movie(&movie, &[0, 1, 2, 3]);
    let mut player = rig(
        &clock,
        from_ld_movie_authored(NecPacRegion::Japan, &dropped, &media).unwrap(),
        None,
    );
    player.play(&dropped).unwrap();
    match player.paused_by() {
        MovieEvent::Diverged(divergence) => assert_eq!(divergence.at.turns, 6),
        other => panic!("expected divergence at turn 6, got {other:?}"),
    }

    // Reorder DiscIndex(1) before DiscEjected(true) at turn 2: refused while closed.
    let reordered = rebuild_cd_movie(&movie, &[1, 0, 2, 3, 4]);
    let mut player = rig(
        &clock,
        from_ld_movie_authored(NecPacRegion::Japan, &reordered, &media).unwrap(),
        None,
    );
    player.play(&reordered).unwrap();
    assert_eq!(
        player.paused_by(),
        MovieEvent::Refused {
            turn: 2,
            error: top_host_api::EventError::Refused,
        }
    );
}

#[test]
fn ld_manifest_binds_slot_hucard_video_and_firmware() {
    let firmware = ld_firmware();
    let (_dir, mmi) = synth_ldrom2("Synthetic LD-ROM² Set A");
    let card = reader_rom(0);
    let clock = VirtualClock::default();

    let mut with_card = rig(
        &clock,
        boot_ld_authored(&firmware, &mmi, Some(&card), true),
        None,
    );
    with_card.record();
    with_card.run(2);
    let movie = with_card.stop();
    let Manifest::Bound { seats, .. } = &movie.manifest else {
        panic!("expected bound manifest");
    };
    let media_rows = &seats[0].consoles[0].media;
    assert_eq!(media_rows.len(), 3);
    assert_eq!(media_rows[2].role, HUCARD);

    let mut other_firmware = firmware.clone();
    other_firmware[0x10] = 0xea;
    assert!(matches!(
        from_ld_movie_authored(
            NecPacRegion::Japan,
            &movie,
            &PceLdMedia {
                firmware: &other_firmware,
                mmi: Arc::clone(&mmi),
                hucard: Some(&card),
            },
        ),
        Err(ReplayLaunchError::Mismatch(Mismatch::Firmware(role))) if role == FIRMWARE
    ));
    let other_card = reader_rom(0xea);
    assert!(matches!(
        from_ld_movie_authored(
            NecPacRegion::Japan,
            &movie,
            &PceLdMedia {
                firmware: &firmware,
                mmi: Arc::clone(&mmi),
                hucard: Some(&other_card),
            },
        ),
        Err(ReplayLaunchError::Mismatch(Mismatch::Medium(role))) if role == HUCARD
    ));

    // A recording made without a video decoder cannot replay with an MmiSet.
    let mut no_video = rig(&clock, boot_ld_authored(&firmware, &mmi, None, false), None);
    no_video.record();
    no_video.run(1);
    let no_video_movie = no_video.stop();
    assert!(matches!(
        from_ld_movie_authored(
            NecPacRegion::Japan,
            &no_video_movie,
            &PceLdMedia {
                firmware: &firmware,
                mmi,
                hucard: None,
            },
        ),
        Err(ReplayLaunchError::Mismatch(Mismatch::Boot(key))) if key == LD_VIDEO
    ));
}
