// SPDX-License-Identifier: MPL-2.0
//! Movies of standalone Game Boy and Game Boy Color sessions: power-on record
//! and replay, dropped/reordered mutants, Pocket Camera and MBC7 tilt events,
//! Barcode Boy cards and Pocket Sonar profiles, boot ROM SHA-256 identity, and
//! refusals for RTC (ADR-0042 §4 step 12, §2.13).
use sha2::{Digest as _, Sha256};
use top_core::{
    System,
    gb::{BootSource, GbCartConfig, GbConfig, GbExt, GbProfile, MONO_BOOT_LEN, MapperKind},
};
use top_host_api::{
    DevicePath, GB_CAMERA_PIXELS, HostEvent, HostEventKind, Time,
    clock::{
        BOOT_AWAY, BOOT_START, CivilTime, ClockAct, ClockChoice, ClockSource, ClockStart,
        HostInstant,
    },
    gb::{BarcodeDigits, SonarSamples},
};
use top_session::GbSession;
use top_workbench::DigestScheme;

use super::*;
use crate::launch::gb::{
    BARCODE_BOY, BOOT_CLASS, BOOT_ROM, CARTRIDGE, FIXED_CLOCK, GbDesktop, GbLaunchParams,
    GbLcdCorrection, GbMedia, GbPalette, GbPresentation, GbScreen, PROFILE, ReplayLaunchError,
    SEED, from_manifest, from_movie, inspect_cartridge, parse_custom_palette,
};

pub(super) const EPOCH: u64 = 1_700_000_000;

pub(super) fn rom(mapper: u8, ram_code: u8, cgb_flag: u8, program: &[u8]) -> Vec<u8> {
    const LOGO: [u8; 48] = [
        0xce, 0xed, 0x66, 0x66, 0xcc, 0x0d, 0x00, 0x0b, 0x03, 0x73, 0x00, 0x83, 0x00, 0x0c, 0x00,
        0x0d, 0x00, 0x08, 0x11, 0x1f, 0x88, 0x89, 0x00, 0x0e, 0xdc, 0xcc, 0x6e, 0xe6, 0xdd, 0xdd,
        0xd9, 0x99, 0xbb, 0xbb, 0x67, 0x63, 0x6e, 0x0e, 0xec, 0xcc, 0xdd, 0xdc, 0x99, 0x9f, 0xbb,
        0xb9, 0x33, 0x3e,
    ];
    let mut bytes = vec![0; 0x8000];
    bytes[0x104..0x134].copy_from_slice(&LOGO);
    bytes[0x134..0x13c].copy_from_slice(b"MOVIETST");
    bytes[0x143] = cgb_flag;
    bytes[0x147] = mapper;
    bytes[0x149] = ram_code;
    bytes[0x100..0x103].copy_from_slice(&[0xc3, 0x50, 0x01]); // JP $0150
    bytes[0x150..0x150 + program.len()].copy_from_slice(program);
    bytes[0x14d] = bytes[0x134..0x14d]
        .iter()
        .fold(0u8, |sum, &byte| sum.wrapping_sub(byte).wrapping_sub(1));
    bytes
}

pub(super) fn boot_dmg(rom: &[u8]) -> GbSession {
    GbSession::boot(
        GbConfig::dmg_handover(),
        rom.to_vec().into_boxed_slice(),
        NonZeroU64::MIN,
    )
    .unwrap()
}

fn boot_sonar(program: &[u8]) -> GbSession {
    let bytes = rom(0x01, 0, 0, program);
    let cart_config = GbCartConfig {
        mapper: MapperKind::PocketSonar,
        rom_banks: 2,
        ram_bytes: 0,
        battery: false,
        cgb_flag: 0,
        header_checksum: bytes[0x14d],
        menu_at_start: false,
    };
    let system = System::gb_power_on_with_cart_config(
        GbConfig::dmg_handover(),
        cart_config,
        bytes.into_boxed_slice(),
        None,
        NonZeroU64::MIN,
    )
    .unwrap();
    GbSession::from_system(system)
}

fn record_gb(rig: &mut Rig<'_>) {
    let system = "gb".into();
    rig.movie(MovieCommand::RecordFromPowerOn { system })
        .unwrap();
}

pub(super) fn state(rig: &mut Rig<'_>) -> (Time, u64) {
    let session = &mut rig.driver.session;
    (session.cut(), session.state_hash().unwrap())
}

fn replay_gb(movie: &BenchMovie, media: GbMedia<'_>) -> (MovieEvent, (Time, u64)) {
    let movie = BenchMovie::decode(&movie.encode().unwrap()).unwrap();
    let clock = VirtualClock::default();
    let mut player = rig(&clock, from_movie(&movie, media).unwrap(), None);
    player.play(&movie).unwrap();
    (player.paused_by(), state(&mut player))
}

pub(super) fn send_event(rig: &mut Rig<'_>, event: HostEvent) {
    rig.driver.command(Command::Input(event)).unwrap();
}

fn pad_event(at: Option<Time>, buttons: u16) -> HostEvent {
    HostEvent {
        at,
        kind: HostEventKind::Pad { port: 0, buttons },
    }
}

pub(super) fn rebuild_movie(movie: &BenchMovie, order: &[usize]) -> BenchMovie {
    let (manifest, start) = (movie.manifest.clone(), movie.start.clone());
    let mut out = Recorder::new(manifest, start, ANCHOR_INTERVAL).unwrap();
    for turn in 0..movie.end {
        for &index in order {
            let record = &movie.log.records()[index];
            if let Record::Input { seat, event, .. } = record
                && record.turn() == turn
            {
                out.input(*seat, Time::gb(0), event.clone());
            }
        }
        out.end_turn();
    }
    let last = movie.anchors.last().unwrap().seats.clone();
    out.finish(Some(last)).unwrap()
}

fn assert_mismatches(clock: &VirtualClock, bytes: &[u8], movie: &BenchMovie) {
    let mut other_rom = bytes.to_vec();
    other_rom[0x15a] ^= 1;
    let mut wrong = rig(clock, boot_dmg(&other_rom), None);
    assert_eq!(
        refusal(wrong.play(movie)),
        MovieRefusal::Mismatch(Mismatch::Medium(CARTRIDGE.into()))
    );

    let mgb = GbSession::boot(
        GbConfig {
            profile: GbProfile::Mgb,
            ..GbConfig::dmg_handover()
        },
        bytes.to_vec().into_boxed_slice(),
        NonZeroU64::MIN,
    )
    .unwrap();
    let mut wrong_profile = rig(clock, mgb, None);
    assert_eq!(
        refusal(wrong_profile.play(movie)),
        MovieRefusal::Mismatch(Mismatch::Boot(PROFILE.into()))
    );

    let seeded = GbSession::boot(
        GbConfig {
            seed: GbConfig::DEFAULT_SEED.wrapping_add(1),
            ..GbConfig::dmg_handover()
        },
        bytes.to_vec().into_boxed_slice(),
        NonZeroU64::MIN,
    )
    .unwrap();
    let mut wrong_seed = rig(clock, seeded, None);
    assert_eq!(
        refusal(wrong_seed.play(movie)),
        MovieRefusal::Mismatch(Mismatch::Boot(SEED.into()))
    );
}

fn guest_write(program: &mut Vec<u8>, addr: u16, value: u8) {
    let [lo, hi] = addr.to_le_bytes();
    program.extend([0x3e, value, 0xea, lo, hi]);
}

#[test]
fn power_on_record_replay_and_mutants_with_timed_pad() {
    let bytes = rom(
        0,
        0,
        0,
        &[
            0x3e, 0x10, 0xe0, 0x00, // Select action buttons in JOYP.
            0xf0, 0x00, // Latch initial JOYP after turn-0 inputs.
            0xea, 0x00, 0xc0, // LD ($C000), A
            0xf0, 0x00, // LDH A, (JOYP)
            0xea, 0x01, 0xc0, // LD ($C001), A
            0x18, 0xf9, // JR -7
        ],
    );
    let media = GbMedia {
        cartridge: &bytes,
        boot: &[],
    };
    let clock = VirtualClock::default();
    let mut recorder = rig(&clock, boot_dmg(&bytes), None);
    record_gb(&mut recorder);
    send_event(&mut recorder, pad_event(None, 1 << 8));
    send_event(&mut recorder, pad_event(None, 1));
    recorder.run(1);
    send_event(&mut recorder, pad_event(Some(Time::gb(300_000)), 1 << 3));
    recorder.run(3);
    let end = state(&mut recorder);
    let movie = recorder.stop();
    assert_eq!((movie.end, movie.log.records().len()), (4, 3));
    let Manifest::Bound { seats, .. } = &movie.manifest else {
        panic!("expected bound manifest");
    };
    let console = &seats[0].consoles[0];
    assert_eq!(console.media[0].role, CARTRIDGE);
    assert!(console.firmware.is_empty());
    assert!(console.durable.is_empty());
    for key in [PROFILE, SEED, BOOT_CLASS] {
        assert!(console.boot.iter().any(|(name, _)| name == key));
    }

    assert_eq!(replay_gb(&movie, media), (REPRODUCED, end));

    // A dropped record and two reordered records on turn 0 must both diverge.
    assert_eq!(
        replay_gb(&rebuild_movie(&movie, &[0, 1, 2]), media).0,
        REPRODUCED
    );
    for order in [&[0, 1][..], &[1, 0, 2][..]] {
        let (event, _) = replay_gb(&rebuild_movie(&movie, order), media);
        assert!(
            matches!(&event, MovieEvent::Diverged(divergence) if divergence.at.turns == movie.end),
            "{order:?}: {event:?}"
        );
    }

    assert_mismatches(&clock, &bytes, &movie);
}

#[test]
fn pocket_camera_movie_replays_captured_frame() {
    let program: &[u8] = &[
        0x3e, 0x10, 0xea, 0x00, 0x40, // Map camera registers.
        0x3e, 0x1f, 0xea, 0x01, 0xa0, // Gain 31, N=0.
        0x3e, 0x08, 0xea, 0x02, 0xa0, // Exposure high.
        0xaf, 0xea, 0x03, 0xa0, // Exposure low.
        0xea, 0x04, 0xa0, // No invert/edge.
        0x3e, 0x01, 0xea, 0x00, 0xa0, // Start capture.
        0xfa, 0x00, 0xa0, 0xe6, 0x01, 0x20, 0xf9, // Wait for capture end.
        0xaf, 0xea, 0x00, 0x40, // SRAM bank 0.
        0x18, 0xfe,
    ];
    let bytes = rom(0xfc, 4, 0, program);
    let media = GbMedia {
        cartridge: &bytes,
        boot: &[],
    };
    let record_with = |bias: u8| {
        let mut pixels = Box::new([0u8; GB_CAMERA_PIXELS]);
        for (i, pixel) in pixels.iter_mut().enumerate() {
            *pixel = [20u8, 100, 180, 255][((i % 128) / 32) & 3].saturating_add(bias);
        }
        let clock = VirtualClock::default();
        let mut recorder = rig(&clock, boot_dmg(&bytes), None);
        record_gb(&mut recorder);
        send_event(
            &mut recorder,
            HostEvent {
                at: None,
                kind: HostEventKind::GbCameraFrame { seat: 0, pixels },
            },
        );
        recorder.run(5);
        (state(&mut recorder), recorder.stop())
    };
    let (end_a, movie_a) = record_with(0);
    let (end_b, _) = record_with(60);
    assert_ne!(end_a, end_b);
    assert_eq!(replay_gb(&movie_a, media), (REPRODUCED, end_a));
}

#[test]
fn mbc7_tilt_movie_replays_guest_latch() {
    let mut program = Vec::new();
    guest_write(&mut program, 0, 0x0a);
    guest_write(&mut program, 0x4000, 0x40);
    guest_write(&mut program, 0xa000, 0x55);
    guest_write(&mut program, 0xa010, 0xaa);
    program.extend([0x18, 0xfe]);
    let bytes = rom(0x22, 0, 0, &program);
    let media = GbMedia {
        cartridge: &bytes,
        boot: &[],
    };
    let clock = VirtualClock::default();
    let mut recorder = rig(&clock, boot_dmg(&bytes), None);
    record_gb(&mut recorder);
    send_event(
        &mut recorder,
        HostEvent {
            at: None,
            kind: HostEventKind::GbTilt {
                seat: 0,
                x: -8192,
                y: 8192,
            },
        },
    );
    recorder.run(2);
    let end = state(&mut recorder);
    let movie = recorder.stop();
    assert_eq!(movie.log.records().len(), 1);
    assert_eq!(replay_gb(&movie, media), (REPRODUCED, end));
}

#[test]
fn gb_desktop_movie_records_and_replays() {
    let bytes = rom(0, 0, 0x80, &[0x18, 0xfe]);
    let summary = inspect_cartridge(&bytes, Some("gbc"), true).unwrap();
    let parsed = parse_custom_palette("#e0f8d0, #88c070, #346856, #081820").unwrap();
    let params = GbLaunchParams {
        profile: GbProfile::DEFAULT_CGB,
        seed: GbConfig::cgb_handover().seed,
        boot: BootSource::DeterministicHandover,
        board: summary.board_profile(),
        presentation: GbPresentation {
            palette: GbPalette::Custom(parsed),
            correction: GbLcdCorrection::Cgb,
            blend: 128,
            crop: [0; 4],
            screen: GbScreen::Native,
        },
        custom_palette: parsed,
        palette_auto: false,
        run_ahead: 0,
    };
    let desktop = GbDesktop::open(params, bytes.clone(), None, FIXED_CLOCK).unwrap();
    let clock = VirtualClock::default();
    let mut recorder = rig(&clock, desktop, None);
    record_gb(&mut recorder);
    send_event(
        &mut recorder,
        HostEvent {
            at: None,
            kind: HostEventKind::Pad {
                port: 0,
                buttons: 1 << 8,
            },
        },
    );
    recorder.run(2);
    let end = state(&mut recorder);
    let movie = recorder.stop();
    let media = GbMedia {
        cartridge: &bytes,
        boot: &[],
    };
    assert_eq!(replay_gb(&movie, media), (REPRODUCED, end));
}

#[test]
fn boot_rom_sha256_and_from_system_manifest_gate() {
    let bytes = rom(0, 0, 0, &[0x18, 0xfe]);
    let mut stub = vec![0u8; MONO_BOOT_LEN];
    stub[..4].copy_from_slice(&[0x3e, 0x01, 0xe0, 0x50]); // LD A,1; LDH ($50),A
    let config = GbConfig {
        profile: GbProfile::DEFAULT_DMG,
        seed: GbConfig::DEFAULT_SEED,
        boot: BootSource::TestStub(stub.clone().into_boxed_slice()),
    };
    let mut session =
        GbSession::boot(config, bytes.clone().into_boxed_slice(), NonZeroU64::MIN).unwrap();
    let row = crate::movie::seat_manifest(&mut session, "gb", &[]).unwrap();
    let fw = &row.consoles[0].firmware[0];
    assert_eq!(fw.role, BOOT_ROM);
    assert_eq!(fw.scheme, DigestScheme::Sha256);
    assert_eq!(fw.digest, <[u8; 32]>::from(Sha256::digest(&stub)));
    assert_eq!(fw.size, MONO_BOOT_LEN as u64);

    assert!(
        from_manifest(
            &row,
            GbMedia {
                cartridge: &bytes,
                boot: &stub,
            },
        )
        .is_ok()
    );
    let mut bad_stub = stub.clone();
    bad_stub[10] ^= 1;
    assert!(matches!(
        from_manifest(
            &row,
            GbMedia {
                cartridge: &bytes,
                boot: &bad_stub,
            },
        )
        .err(),
        Some(crate::launch::gb::ReplayLaunchError::Mismatch(
            Mismatch::Firmware(role)
        )) if role == BOOT_ROM
    ));

    // A session built through `from_system` without boot ROM bytes cannot record.
    let system = System::gb_power_on(
        GbConfig {
            profile: GbProfile::DEFAULT_DMG,
            seed: GbConfig::DEFAULT_SEED,
            boot: BootSource::TestStub(stub.into_boxed_slice()),
        },
        bytes.into_boxed_slice(),
        None,
        NonZeroU64::MIN,
    )
    .unwrap();
    let mut bare = GbSession::from_system(system);
    assert!(bare.manifest_consoles().is_none());
}

#[test]
fn rtc_cartridge_replays_same_digest_with_different_host_start() {
    // Enable SRAM, latch RTC, copy seconds and minutes into WRAM so the hash
    // depends on the starting clock.
    let mut program = Vec::new();
    guest_write(&mut program, 0x0000, 0x0a);
    guest_write(&mut program, 0x6000, 0x00);
    guest_write(&mut program, 0x6000, 0x01);
    guest_write(&mut program, 0x4000, 0x08);
    program.extend([0xfa, 0x00, 0xa0, 0xea, 0x00, 0xc0]);
    guest_write(&mut program, 0x4000, 0x09);
    program.extend([0xfa, 0x00, 0xa0, 0xea, 0x01, 0xc0, 0x18, 0xfe]);
    let bytes = rom(0x10, 2, 0, &program);
    let media = GbMedia {
        cartridge: &bytes,
        boot: &[],
    };
    let mut save = vec![0xff; 0x2000];
    let mut footer = vec![0; 48];
    footer[0] = 50;
    footer[20] = 12;
    footer[40..48].copy_from_slice(&EPOCH.to_le_bytes());
    save.extend(footer);

    let clock = VirtualClock::default();
    let mut session = boot_dmg(&bytes);
    session
        .import_save(
            &save,
            ClockChoice::Host(HostInstant {
                utc: EPOCH + 70,
                offset_seconds: 0,
            }),
        )
        .unwrap();
    let mut recorder = rig(&clock, session, None);
    record_gb(&mut recorder);
    recorder.run(3);
    let end = state(&mut recorder);
    let movie = recorder.stop();
    let Manifest::Bound { seats, .. } = &movie.manifest else {
        panic!("expected bound manifest");
    };
    let recorded_clock = ClockStart::from_boot(&seats[0].consoles[0].boot)
        .unwrap()
        .unwrap();
    assert_eq!(recorded_clock.source, ClockSource::Host);
    assert_eq!(recorded_clock.away("cartridge"), Some(70));
    let away_key = format!("{BOOT_AWAY}cartridge");
    assert!(
        seats[0].consoles[0]
            .boot
            .iter()
            .any(|(key, _)| *key == away_key)
    );

    // Playback rebuilds from the manifest's clock record and ignores any host clock.
    assert_eq!(replay_gb(&movie, media), (REPRODUCED, end));

    // A live session started with another host clock is refused by `clock.start`.
    let mut other = boot_dmg(&bytes);
    other
        .import_save(
            &save,
            ClockChoice::Host(HostInstant {
                utc: EPOCH + 5_000,
                offset_seconds: 0,
            }),
        )
        .unwrap();
    let mut wrong = rig(&clock, other, None);
    assert_eq!(
        refusal(wrong.play(&movie)),
        MovieRefusal::Mismatch(Mismatch::Boot(BOOT_START.into()))
    );

    // Starting a fresh clock with FIXED_CLOCK also records and replays cleanly.
    let mut fresh = boot_dmg(&bytes);
    fresh.start_clock(FIXED_CLOCK).unwrap();
    let mut fresh_rec = rig(&clock, fresh, None);
    record_gb(&mut fresh_rec);
    fresh_rec.run(2);
    let fresh_end = state(&mut fresh_rec);
    let fresh_movie = fresh_rec.stop();
    assert_eq!(replay_gb(&fresh_movie, media), (REPRODUCED, fresh_end));
}

#[test]
fn tama5_clock_change_event_records_and_replays() {
    let bytes = rom(0xfd, 0, 0, &[0x18, 0xfe]);
    let media = GbMedia {
        cartridge: &bytes,
        boot: &[],
    };
    let clock = VirtualClock::default();
    let mut session = boot_dmg(&bytes);
    session
        .start_clock(ClockChoice::Host(HostInstant {
            utc: EPOCH,
            offset_seconds: 0,
        }))
        .unwrap();
    let mut recorder = rig(&clock, session, None);
    record_gb(&mut recorder);
    recorder.run(1);
    let date = CivilTime::new(EPOCH + 86_400).unwrap();
    for act in [ClockAct::Set(date), ClockAct::Advance(90)] {
        send_event(
            &mut recorder,
            HostEvent {
                at: None,
                kind: HostEventKind::Clock {
                    path: DevicePath::CONSOLE,
                    act,
                },
            },
        );
    }
    recorder.run(1);
    let end = state(&mut recorder);
    let movie = recorder.stop();
    assert_eq!(movie.log.records().len(), 2);
    assert_eq!(replay_gb(&movie, media), (REPRODUCED, end));
}

/// Find the reader, take the 30 bytes of one card into `$C010`, then spin.
fn read_card() -> Vec<u8> {
    let mut program = vec![0x21, 0x00, 0xc0]; // LD HL,$C000
    for tx in [0x10, 0x07, 0x10, 0x07] {
        program.extend([0xaf, 0xe0, 0x0f]); // Clear IF.
        program.extend([0x3e, tx, 0xe0, 0x01, 0x3e, 0x81, 0xe0, 0x02]); // Send.
        program.extend([0xf0, 0x0f, 0xcb, 0x5f, 0x28, 0xfa]); // Wait for IF.3.
        program.extend([0xf0, 0x01, 0x22]); // LD (HL+),SB
    }
    program.extend([0x21, 0x10, 0xc0, 0x06, 30]); // LD HL,$C010; LD B,30
    program.extend([0xaf, 0xe0, 0x0f, 0x3e, 0x80, 0xe0, 0x02]); // Receive.
    program.extend([0xf0, 0x0f, 0xcb, 0x5f, 0x28, 0xfa]);
    program.extend([0xf0, 0x01, 0x22, 0x05, 0x20, 0xed]); // Next byte.
    program.extend([0x18, 0xfe]);
    program
}

fn swipe(at: Option<Time>, digits: &[u8]) -> HostEvent {
    let digits = BarcodeDigits::new(digits).unwrap();
    HostEvent {
        at,
        kind: HostEventKind::GbBarcodeSwipe { seat: 0, digits },
    }
}

#[test]
fn barcode_boy_movie_replays_its_cards() {
    let bytes = rom(0, 0, 0, &read_card());
    let media = GbMedia {
        cartridge: &bytes,
        boot: &[],
    };
    let clock = VirtualClock::default();
    let record = |cards: &[(Option<Time>, &[u8])]| {
        let mut session = boot_dmg(&bytes);
        session.attach_barcode_boy().unwrap();
        let mut recorder = rig(&clock, session, None);
        record_gb(&mut recorder);
        recorder.run(1);
        for (at, card) in cards {
            send_event(&mut recorder, swipe(*at, card));
        }
        recorder.run(9);
        (state(&mut recorder), recorder.stop())
    };
    let card = b"4907892052024";
    // The second card comes while the reader still sends the first one. The
    // guest never sees it.
    let late = Some(Time::gb(400_000));
    let (end, movie) = record(&[(None, card), (late, b"0001234567890")]);
    assert_eq!(movie.log.records().len(), 2);
    assert_eq!(replay_gb(&movie, media), (REPRODUCED, end));
    assert_ne!(record(&[(None, b"0001234567890"), (late, card)]).0, end);

    // The guest has the card in its memory.
    let mut session = boot_dmg(&bytes);
    session.attach_barcode_boy().unwrap();
    let mut live = rig(&clock, session, None);
    live.run(1);
    send_event(&mut live, swipe(None, card));
    live.run(9);
    let memory = live.driver.session.core().memory().view(0).unwrap();
    assert_eq!(memory[0x10], 0x02);
    assert_eq!(&memory[0x11..0x1e], card);
    assert_eq!(&memory[0x20..0x2d], card);

    // Without either record the machine ends elsewhere.
    for order in [&[1][..], &[0][..], &[][..]] {
        let (event, _) = replay_gb(&rebuild_movie(&movie, order), media);
        assert!(
            matches!(&event, MovieEvent::Diverged(at) if at.at.turns == movie.end),
            "{order:?}: {event:?}"
        );
    }

    // The manifest names the reader.
    let mut bare = rig(&clock, boot_dmg(&bytes), None);
    assert_eq!(
        refusal(bare.play(&movie)),
        MovieRefusal::Mismatch(Mismatch::Boot(BARCODE_BOY.into()))
    );
    let Manifest::Bound { mut seats, .. } = movie.manifest else {
        panic!("expected bound manifest");
    };
    assert!(
        from_manifest(&seats[0], media)
            .unwrap()
            .barcode_boy_attached()
    );
    let boot = &mut seats[0].consoles[0].boot;
    let reader = boot.iter_mut().find(|(key, _)| key == BARCODE_BOY).unwrap();
    reader.1 = vec![0];
    assert!(matches!(
        from_manifest(&seats[0], media).err(),
        Some(ReplayLaunchError::Unsupported)
    ));
}

#[test]
fn pocket_sonar_movie_replays_its_profiles() {
    // Ping and copy four samples to WRAM, for ever.
    let mut program = Vec::new();
    guest_write(&mut program, 0x6000, 1);
    let again = program.len();
    guest_write(&mut program, 0x4000, 1);
    guest_write(&mut program, 0x4000, 0);
    for low in 0..4 {
        program.extend([0xfa, 0x00, 0xa0, 0xea, low, 0xc0]);
    }
    let back = again.wrapping_sub(program.len() + 2).to_le_bytes()[0];
    program.extend([0x18, back]);
    let profile = |samples: &[u8]| HostEvent {
        at: None,
        kind: HostEventKind::GbSonarProfile {
            seat: 0,
            samples: SonarSamples::new(samples).unwrap(),
        },
    };
    let sonar = boot_sonar(&program);
    let bytes = sonar.system().gb_cart().rom().to_vec();
    let media = GbMedia {
        cartridge: &bytes,
        boot: &[],
    };
    let clock = VirtualClock::default();
    let mut recorder = rig(&clock, sonar, None);
    record_gb(&mut recorder);
    send_event(&mut recorder, profile(&[0x87, 1, 2, 3]));
    recorder.run(2);
    send_event(&mut recorder, profile(&[0x91, 5, 6, 0]));
    recorder.run(2);
    let memory = recorder.driver.session.core().memory().view(0).unwrap();
    assert_eq!(memory[..4], [0x91, 5, 6, 0]);
    let end = state(&mut recorder);
    let movie = recorder.stop();
    assert_eq!(movie.log.records().len(), 2);
    assert_eq!(replay_gb(&movie, media), (REPRODUCED, end));

    for order in [&[0][..], &[1][..]] {
        let (event, _) = replay_gb(&rebuild_movie(&movie, order), media);
        assert!(
            matches!(event, MovieEvent::Diverged(_)),
            "{order:?}: {event:?}"
        );
    }
}
