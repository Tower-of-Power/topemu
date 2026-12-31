// SPDX-License-Identifier: MPL-2.0
//! Movies of the Master System and the Game Gear, replayed on the console
//! that the manifest describes (ADR-0042 §2.13).
use sha2::{Digest as _, Sha256};
use top_core::cartridge::sms::{Board, SegaWiring, SramSize};
use top_host_api::{GunInput, TrackballInput};
use top_session::{
    SMS_PORT_KEYS, SMS_SPORTS_PAD, SmsBatterySave, SmsBios, SmsBoard, SmsSaveKey, SmsSession,
    SmsSettings,
};

use super::*;
use crate::launch::sms::{SmsMedia, from_movie, movie_bios};

const WIRING: Board = Board::sega(SegaWiring::Pages3, Some(SramSize::KiB8));

/// Folds pad port `$DC` into work RAM. `fill` tells two images apart.
pub(super) fn reader_rom(fill: u8) -> Vec<u8> {
    let mut rom = vec![fill; 0x400];
    rom[..13].copy_from_slice(&[
        0x06, 0x00, // ld b,0
        0xdb, 0xdc, // in a,($dc)
        0xcb, 0x00, // rlc b
        0x80, // add a,b
        0x47, // ld b,a
        0x32, 0x00, 0xc0, // ld ($c000),a
        0x18, 0xf5, // jr to the in
    ]);
    rom
}

/// Keeps in work RAM each low level that it saw on `$DC` and `$DD`, and how
/// often Pause was pressed. `de` counts the loops since the last reset.
fn witness_rom() -> Vec<u8> {
    let mut rom = vec![0; 0x400];
    rom[..55].copy_from_slice(&[
        0x31, 0xf0, 0xdf, // ld sp,$dff0
        0x11, 0x00, 0x00, // ld de,0
        0x3e, 0x04, 0xd3, 0xbf, 0x3e, 0x80, 0xd3, 0xbf, // VDP register 0: mode 4
        0x3e, 0x00, 0xd3, 0xbf, 0x3e, 0x81, 0xd3, 0xbf, // VDP register 1: only the backdrop
        0x3e, 0x10, 0xd3, 0xbf, 0x3e, 0xc0, 0xd3, 0xbf, // CRAM address 16
        0x3e, 0x3f, 0xd3, 0xbe, // white, which the Light Phaser sees
        0x21, 0x01, 0xc1, // ld hl,$c101
        0x36, 0xff, // ld (hl),$ff
        0x2d, // dec l
        0x36, 0xff, // ld (hl),$ff
        // One loop is 76 cycles. A pulse of the Light Phaser is 89.
        0xdb, 0xdc, // in a,($dc)
        0xa6, // and (hl)
        0x77, // ld (hl),a
        0x2c, // inc l
        0xdb, 0xdd, // in a,($dd)
        0xa6, // and (hl)
        0x77, // ld (hl),a
        0x2d, // dec l
        0x13, // inc de
        0x18, 0xf3, // jr to the first in
    ]);
    rom[0x66..0x71].copy_from_slice(&[
        0xf5, // push af
        0x3a, 0x02, 0xc1, // ld a,($c102)
        0x3c, // inc a
        0x32, 0x02, 0xc1, // ld ($c102),a
        0xf1, // pop af
        0xed, 0x45, // retn
    ]);
    rom
}

pub(super) fn console(settings: SmsSettings, bios: Option<&SmsBios>) -> SmsSession {
    console_with(reader_rom(0), settings, bios)
}

fn console_with(rom: Vec<u8>, settings: SmsSettings, bios: Option<&SmsBios>) -> SmsSession {
    let save = vec![0x3c; SramSize::KiB8.bytes()];
    let key = SmsSaveKey {
        system: settings.board().cartridge_system(),
        sha256: Sha256::digest(&rom).into(),
        geometry: WIRING.geometry().unwrap(),
    };
    settings
        .load_with_firmware(
            rom.into(),
            Some(WIRING),
            Some(SmsBatterySave { key, bytes: &save }),
            bios.cloned(),
            NonZeroU64::MIN,
        )
        .unwrap()
}

fn replay(movie: &BenchMovie, bios: Option<&SmsBios>) -> (MovieEvent, u64) {
    replay_with(&reader_rom(0), movie, bios)
}

/// A user whose own console is none of the recorded ones.
fn replay_with(cartridge: &[u8], movie: &BenchMovie, bios: Option<&SmsBios>) -> (MovieEvent, u64) {
    let movie = BenchMovie::decode(&movie.encode().unwrap()).unwrap();
    let media = SmsMedia { cartridge, bios };
    let user = SmsSettings::new(SmsBoard::SmsJapanNtsc);
    let clock = VirtualClock::default();
    let mut player = rig(&clock, from_movie(&movie, media, &user).unwrap(), None);
    player.play(&movie).unwrap();
    let event = player.paused_by();
    let hash = player.driver.session.state_hash().unwrap();
    (event, hash)
}

fn hash(rig: &mut Rig<'_>) -> u64 {
    rig.driver.session.state_hash().unwrap()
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
    let pal = SmsBoard::Sms1ExportPal;
    let bios = SmsBios::new(pal, reader_rom(1).into()).unwrap();
    let cases = [
        (SmsSettings::new(SmsBoard::Sms2ExportNtsc), None),
        (SmsSettings::new(SmsBoard::GameGear3155378Ntsc), None),
        (SmsSettings::new(pal).with_enhanced_psg(true), Some(&bios)),
    ];
    for (settings, bios) in cases {
        for here in [false, true] {
            let clock = VirtualClock::default();
            let start = || {
                let mut rig = rig(&clock, console(settings.clone(), bios), None);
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
            let named = bios.map(|bios| (settings.board(), bios.sha256()));
            assert_eq!(movie_bios(&movie), named);
            assert_eq!(matches!(movie.start, MovieStart::Cut(_)), here);
            assert_ne!(play(&mut start(), false), end, "the pad reaches the state");
            assert_eq!(replay(&movie, bios), (REPRODUCED, end));
        }
    }
}

#[test]
fn a_controller_that_is_changed_while_recording_replays() {
    let clock = VirtualClock::default();
    let settings = SmsSettings::new(SmsBoard::Sms2ExportNtsc).with_device(1, "paddle");
    let mut rig = rig(&clock, console(settings, None), None);
    rig.record();
    rig.run(1);
    let events = [
        HostEventKind::Option {
            key: SMS_PORT_KEYS[0].into(),
            value: "sports-pad".into(),
        },
        HostEventKind::Trackball {
            port: 0,
            input: TrackballInput {
                delta: [5, -3],
                buttons: 1,
            },
        },
        HostEventKind::Paddle {
            port: 1,
            position: 0x5a,
            fire: true,
        },
    ];
    for kind in events {
        let event = HostEvent { at: None, kind };
        rig.driver.command(Command::Input(event)).unwrap();
    }
    assert_eq!(rig.driver.session.port_one_device(), Some(SMS_SPORTS_PAD));
    rig.run(3);
    let end = hash(&mut rig);
    let movie = rig.stop();
    assert_eq!(movie.log.records().len(), 3);
    assert_eq!(replay(&movie, None), (REPRODUCED, end));
}

/// Each input is let go again, so only what the program saw of it is left. The
/// reset has a movie of its own because it clears the work RAM.
#[test]
fn the_light_phaser_pause_and_a_warm_reset_replay() {
    let clock = VirtualClock::default();
    let start = || {
        let settings = SmsSettings::new(SmsBoard::Sms2ExportNtsc).with_device(0, "phaser");
        rig(&clock, console_with(witness_rom(), settings, None), None)
    };
    let phaser = |lit: bool, trigger: bool| HostEventKind::Gun {
        port: 0,
        secondary: false,
        input: GunInput {
            x: 64,
            y: 100,
            offscreen: !lit,
            buttons: trigger.into(),
        },
    };
    let cases = [
        (phaser(true, false), Some(phaser(false, false))),
        (phaser(false, true), Some(phaser(false, false))),
        (pad(&[Button::Start]).kind, Some(pad(&[]).kind)),
        (HostEventKind::Reset(ResetKind::Soft), None),
    ];
    for (input, release) in cases {
        let play = |rig: &mut Rig<'_>, used: bool| {
            for kind in [Some(&input), release.as_ref()] {
                rig.run(2);
                if used && let Some(kind) = kind {
                    let kind = kind.clone();
                    let event = HostEvent { at: None, kind };
                    rig.driver.command(Command::Input(event)).unwrap();
                }
            }
            rig.run(2);
            hash(rig)
        };
        let mut recorder = start();
        recorder.record();
        let end = play(&mut recorder, true);
        let movie = recorder.stop();
        let unused = play(&mut start(), false);
        assert_ne!(unused, end, "{input:?} reaches the program");
        let replayed = replay_with(&witness_rom(), &movie, None);
        assert_eq!(replayed, (REPRODUCED, end), "{input:?}");
    }
}

#[test]
fn a_dropped_record_diverges_and_another_console_is_refused() {
    let clock = VirtualClock::default();
    let settings = || SmsSettings::new(SmsBoard::Sms2ExportNtsc);
    let mut recorder = rig(&clock, console(settings(), None), None);
    recorder.record();
    play(&mut recorder, true);
    let movie = recorder.stop();

    let mut empty =
        Recorder::new(movie.manifest.clone(), movie.start.clone(), ANCHOR_INTERVAL).unwrap();
    empty.anchor(movie.anchors[0].seats.clone(), None).unwrap();
    for _ in 0..movie.end {
        empty.end_turn();
    }
    let last = movie.anchors.last().unwrap().seats.clone();
    let empty = empty.finish(Some(last)).unwrap();
    assert!(matches!(replay(&empty, None).0, MovieEvent::Diverged(_)));

    let gear = SmsSettings::new(SmsBoard::GameGear3155378Ntsc);
    let enhanced = settings().with_enhanced_psg(true);
    for other in [gear, enhanced] {
        let mut wrong = rig(&clock, console(other, None), None);
        assert!(matches!(
            refusal(wrong.play(&movie)),
            MovieRefusal::Mismatch(_)
        ));
    }
}
