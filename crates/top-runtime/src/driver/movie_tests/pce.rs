// SPDX-License-Identifier: MPL-2.0
//! Movies of the PC Engine `HuCard` family on the common `TOPM` v2 container
//! (ADR-0042 §4 step 12).
use top_core::pce::{
    PceAccessories, PceBase, PceController, PceDevice, PceMapper, PcePad3Switch, PcePad6Mode,
    PceProfile, PceRegion, PceRevision, PceSaveStore, PceTurbo,
};
use top_session::{PcePadSwitches, PceSession, pce::PCE_TURBO_I_KEY};
use top_time::PceTimebase as Grid;

use super::*;
use crate::launch::pce::{HUCARD, PceMedia, ReplayLaunchError, from_movie};

const VI_HOST_BIT: u16 = 1 << 11;
const I_HOST_BIT: u16 = 1 << 8;
const II_HOST_BIT: u16 = 1 << 0;
const RUN_HOST_BIT: u16 = 1 << 3;

/// A small synthetic `HuCard` ROM that maps I/O and WRAM and latches pressed
/// joypad buttons into `$2000`.
fn reader_rom(fill: u8) -> Vec<u8> {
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

fn boot_pce(profile: PceProfile, rom: &[u8], accessories: PceAccessories) -> PceSession {
    PceSession::boot_with_accessories(profile, rom, accessories, NonZeroU64::MIN).unwrap()
}

fn session_state(rig: &mut Rig<'_>) -> (Time, u64, Option<top_session::FrameDigests>) {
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

fn replay(
    movie: &BenchMovie,
    rom: &[u8],
) -> (MovieEvent, (Time, u64, Option<top_session::FrameDigests>)) {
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
