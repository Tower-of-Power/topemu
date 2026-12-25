// SPDX-License-Identifier: MPL-2.0
use super::*;
use top_cheats::{Kind, Patch, decode};
use top_core::gb::{CartInspect, GbCutReason, RtcSnapshot, cart::RtcWarning};
use top_host_api::{
    CoreSession, DevicePath, FrameOutputs, GB_CAMERA_PIXELS, HostEvent, RunControl, RunOutcome,
    StateContext, VideoOut,
    clock::{CivilTime, ClockAct, ClockChoice, ClockSource, HostInstant},
};

const EPOCH: u64 = 1_700_000_000;
const FIXED: ClockChoice = ClockChoice::Fixed(CivilTime::Y2000);

fn host(utc: u64) -> ClockChoice {
    ClockChoice::Host(HostInstant {
        utc,
        offset_seconds: 0,
    })
}

fn boot(mapper: u8, ram_code: u8, lcd_off: bool) -> GbSession {
    let program: &[u8] = if lcd_off {
        // XOR A, LDH ($40),A, JR to itself.
        &[0xaf, 0xe0, 0x40, 0x18, 0xfe]
    } else {
        &[0x18, 0xfe] // JR to itself
    };
    boot_program(mapper, ram_code, program)
}

fn boot_program(mapper: u8, ram_code: u8, program: &[u8]) -> GbSession {
    let mut rom = vec![0; 0x8000];
    rom[0x147] = mapper;
    rom[0x149] = ram_code;
    rom[0x100..0x103].copy_from_slice(&[0xc3, 0x50, 0x01]); // JP $0150
    rom[0x150..0x150 + program.len()].copy_from_slice(program);
    rom[0x14d] = rom[0x134..0x14d]
        .iter()
        .fold(0u8, |sum, &byte| sum.wrapping_sub(byte).wrapping_sub(1));
    GbSession::boot(
        GbConfig::dmg_handover(),
        rom.into_boxed_slice(),
        NonZeroU64::MIN,
    )
    .unwrap()
}

struct Sink;

impl top_host_api::AudioSink for Sink {
    fn push(&mut self, _: top_host_api::PcmBatch<'_>) {}
}

impl top_host_api::EffectSink for Sink {
    fn stage(&mut self, _: top_host_api::Effect) {}
}

fn run(session: &mut GbSession, phase: ExecutionPhase) {
    let mut out = FrameOutputs {
        video: VideoOut::None,
        audio: &mut Sink,
        effects: &mut Sink,
    };
    assert_eq!(
        session.run_frame(
            RunControl {
                video: true,
                audio: true,
                audio_never_needed: false,
                phase,
            },
            &mut out
        ),
        RunOutcome::FrameDone
    );
    assert!(matches!(out.video, VideoOut::Software(_)));
}

fn evidence(session: &mut GbSession) -> (Time, u64, Option<FrameDigests>) {
    (
        session.cut(),
        session.state_hash().unwrap(),
        session.digests(),
    )
}

#[test]
fn same_rtc_seed_split_runs_and_private_prefixes_match() {
    let mut plain = boot(0x10, 2, false);
    let mut split = boot(0x10, 2, false);
    let start = RtcSnapshot {
        live: [51, 59, 23, 255, 1],
        phase: 7,
        ..RtcSnapshot::default()
    };
    for session in [&mut plain, &mut split] {
        session.system.gb_set_rtc_start(start).unwrap();
    }
    run(&mut plain, ExecutionPhase::Retained);
    assert_eq!(split.advance_to(Time::gb(12_022)).unwrap(), None);
    let mut checkpoint = split.checkpoint().unwrap();
    run(&mut split, ExecutionPhase::Retained);
    assert_eq!(evidence(&mut split), evidence(&mut plain));
    split.restore_checkpoint(&mut checkpoint).unwrap();
    run(&mut split, ExecutionPhase::Retained);
    assert_eq!(evidence(&mut split), evidence(&mut plain));
}

#[test]
fn run_ahead_and_rewind_leave_retained_evidence_unchanged() {
    let mut reference = boot(0, 0, false);
    let mut ahead = boot(0, 0, false);
    let mut digests = Vec::new();
    assert!(ahead.configure_rewind(2_000_000, 10));
    ahead.set_run_ahead(2).unwrap();
    for _ in 0..4 {
        run(&mut reference, ExecutionPhase::Retained);
        run(&mut ahead, ExecutionPhase::Retained);
        assert!(ahead.capture_rewind().unwrap().is_some());
        let sample = evidence(&mut reference);
        assert_eq!(evidence(&mut ahead), sample);
        digests.push(sample);
    }
    ahead.rewind(2).unwrap();
    run(&mut ahead, ExecutionPhase::Retained);
    assert_eq!(evidence(&mut ahead), digests[2]);
    run(&mut ahead, ExecutionPhase::Retained);
    assert_eq!(evidence(&mut ahead), digests[3]);
}

#[test]
fn rewind_restores_the_battery_image_and_keeps_saving_without_a_notice() {
    use crate::WriteAck;

    let program = [
        0x3e, 0x0a, 0xea, 0x00, 0x00, // Enable cartridge RAM.
        0x3e, 0x10, 0xe0, 0x00, // Select action buttons in JOYP.
        0xf0, 0x00, 0xe6, 0x03, 0xfe, 0x03, 0x28, 0xf8, // Wait for A or B.
        0xea, 0x00, 0xa0, 0x18, 0xf3, // Save the button bits, then poll again.
    ];
    let mut session = boot_program(0x13, 2, &program);
    let initial = vec![0x37; 8192];
    session.import_save(&initial, FIXED).unwrap();
    let mut battery = initial.clone();
    let publish = |session: &mut GbSession, battery: &mut Vec<u8>| {
        let write = session.take_save_write().unwrap();
        let id = write.id();
        *battery = write.into_bytes();
        assert!(session.acknowledge_save(id, WriteAck::Complete));
    };
    let save_with_button = |session: &mut GbSession, buttons| {
        session
            .push_event(HostEvent {
                at: None,
                kind: HostEventKind::Pad { port: 0, buttons },
            })
            .unwrap();
        run(session, ExecutionPhase::Retained);
    };

    assert!(session.configure_rewind(2_000_000, 10));
    run(&mut session, ExecutionPhase::Retained);
    assert!(session.capture_rewind().unwrap().is_some());
    let state = session.save_bytes(StateContext::File).unwrap();
    save_with_button(&mut session, 1 << 8);
    publish(&mut session, &mut battery);
    assert_eq!(battery[0], 2);

    session.rewind(1).unwrap();
    assert!(session.take_save_notice().is_none());
    publish(&mut session, &mut battery);
    assert_eq!(battery, initial);

    save_with_button(&mut session, 1);
    publish(&mut session, &mut battery);
    assert_eq!(battery[0], 1);

    session.load_bytes(StateContext::File, &state).unwrap();
    assert!(session.take_save_notice().is_some());
    assert!(session.take_save_notice().is_none());
    save_with_button(&mut session, 1 << 8);
    assert!(session.take_save_write().is_none());
    assert_eq!(battery[0], 1);
}

#[test]
fn lcd_off_keeps_synthetic_blank_intervals_and_file_load_marks_missing_prefix() {
    let mut session = boot(0, 0, true);
    assert_eq!(session.advance_to(Time::gb(20_000)).unwrap(), None);
    let bytes = session.save_bytes(StateContext::File).unwrap();
    let mut restored = boot(0, 0, true);
    restored.load_bytes(StateContext::File, &bytes).unwrap();
    run(&mut restored, ExecutionPhase::Retained);
    assert!(restored.digests().is_none());
    run(&mut restored, ExecutionPhase::Retained);
    let boundary = restored.system().gb_last_frame_boundary().unwrap();
    assert_eq!(boundary.reason, GbCutReason::SyntheticBlank);
    assert!(boundary.blanked);
    let frame = restored.retained_picture().unwrap();
    assert!(
        frame
            .pixels
            .chunks_exact(4)
            .all(|p| p == 0x00ff_ffff_u32.to_ne_bytes())
    );
    assert!(restored.digests().is_some());
}

#[test]
fn rtc_reopen_records_consumed_delta_and_advances_once() {
    let mut session = boot(0x10, 2, false);
    let mut bytes = vec![0xff; 0x2000];
    bytes.extend(mbc3_footer(48, EPOCH));
    session.import_save(&bytes, host(EPOCH + 70)).unwrap();
    let clock = session.clock_start().unwrap();
    assert_eq!(clock.source, ClockSource::Host);
    assert_eq!(clock.away("cartridge"), Some(70));
    let rtc = session.system().gb_cart().rtc_snapshot().unwrap();
    assert_eq!(&rtc.live[..2], &[0, 2]);
    run(&mut session, ExecutionPhase::Retained);
}

#[test]
fn compares_game_genie_and_applies_banked_game_shark_at_frame_open() {
    let mut session = boot(3, 3, false);
    let code = decode(top_cheats::System::GameBoy, Kind::GameGenie, "AA1-00F-4FA").unwrap();
    assert_eq!(
        code,
        Patch::RomByte {
            address: 0x0100,
            value: 0xaa,
            compare: Some(0x28)
        }
    );
    let game_shark = decode(top_cheats::System::GameBoy, Kind::Par, "825A00A0").unwrap();
    session.set_cheats(&[code, game_shark]).unwrap();
    assert_eq!(session.system().gb_peek(0x100), 0xc3);
    session
        .set_cheats(&[
            Patch::RomByte {
                address: 0x0200,
                value: 0x12,
                compare: Some(0),
            },
            game_shark,
        ])
        .unwrap();
    assert_eq!(session.system().gb_peek(0x200), 0x12);
    run(&mut session, ExecutionPhase::Retained);
    let cart = session.system().gb_cart();
    assert_eq!(cart.ram_bytes()[0x4000], 0x5a);
    assert_eq!(cart.ram_bytes()[0], 0xff);
    session.set_integrity_mode(true);
    assert_eq!(session.set_cheats(&[game_shark]), Err(EventError::Refused));
    assert_eq!(session.set_run_ahead(1), Err(EventError::Refused));
}

fn mbc3_footer(size: usize, epoch: u64) -> Vec<u8> {
    let mut footer = vec![0; size];
    match size {
        44 | 48 => {
            footer[0] = 50;
            footer[20] = 12;
            footer[40..].copy_from_slice(&epoch.to_le_bytes()[..size - 40]);
        }
        9 | 13 => {
            footer[0] = 50;
            footer[5..].copy_from_slice(&epoch.to_le_bytes()[..size - 5]);
        }
        _ => {}
    }
    footer
}

#[test]
fn mbc3_imports_all_footer_widths_and_clamps_regressed_or_malformed_epochs() {
    for size in [9, 13, 44, 48] {
        let mut session = boot(0x0f, 0, false);
        assert!(
            session
                .import_save(&mbc3_footer(size, EPOCH), host(EPOCH + 15))
                .unwrap()
                .warning
                .is_none()
        );
        let rtc = session.system().gb_cart().rtc_snapshot().unwrap();
        assert_eq!(&rtc.live[..2], &[5, 1]);
        assert_eq!(rtc.latched[0], if size <= 13 { 50 } else { 12 });
        let saved = session.export_save(Some(EPOCH + 15)).unwrap().unwrap();
        assert_eq!(saved.len(), 48);
        assert_eq!(&saved[40..48], &(EPOCH + 15).to_le_bytes());
        let mut reopened = boot(0x0f, 0, false);
        let report = reopened.import_save(&saved, host(EPOCH)).unwrap();
        assert_eq!(report.warning, Some(RtcWarning::ClockRegression));
        assert_eq!(reopened.system().gb_cart().rtc_snapshot(), Some(rtc));
    }
    let mut damaged = boot(0x10, 2, false);
    let mut malformed = vec![0x71; 8192];
    malformed.extend(mbc3_footer(48, 1));
    let report = damaged.import_save(&malformed, host(EPOCH)).unwrap();
    assert_eq!(report.warning, Some(RtcWarning::MalformedRtcFooter));
    let cart = damaged.system().gb_cart();
    assert_eq!(cart.ram_bytes()[8191], 0x71);
    assert_eq!(cart.rtc_snapshot().unwrap().live[4], 0x80);
}

#[test]
fn confirmed_writer_retries_and_blocks_speculation_for_each_mounted_medium() {
    for (mapper, ram, rtc, offset) in [
        (3, 2, false, 0),
        (0x10, 2, true, 0),
        (0xfe, 2, true, 0),
        (0xfd, 0, true, 0),
        (0x20, 3, false, 0x8000),
    ] {
        let new = || boot(mapper, ram, false);
        let mut seed = new();
        let initial = seed.export_save(Some(EPOCH)).unwrap().unwrap();
        seed.import_save(&initial, host(EPOCH)).unwrap();
        assert_eq!(seed.export_save(Some(EPOCH)).unwrap().unwrap(), initial);
        let mut speculative = new();
        speculative.import_save(&initial, host(EPOCH)).unwrap();
        let mut candidate = new();
        candidate.import_save(&initial, host(EPOCH)).unwrap();
        if !rtc {
            let code = Patch::RamByte {
                address: 0xa000,
                value: 42,
            };
            speculative.set_cheats(&[code]).unwrap();
            candidate.set_cheats(&[code]).unwrap();
            assert!(offset < initial.len());
        }
        run(&mut speculative, ExecutionPhase::Speculative);
        run(&mut speculative, ExecutionPhase::Retained);
        assert!(speculative.take_save_write().is_none());
        candidate.set_run_ahead(1).unwrap();
        run(&mut candidate, ExecutionPhase::Retained);
        if rtc {
            // It only ticked, and that is written at the end.
            assert!(candidate.take_save_write().is_none());
            candidate.save_clock();
        }
        let interrupted = candidate.take_save_write().unwrap();
        assert!(candidate.take_save_write().is_none());
        assert!(
            !candidate
                .acknowledge_save(interrupted.id().wrapping_add(1), crate::WriteAck::Complete)
        );
        assert!(candidate.acknowledge_save(interrupted.id(), crate::WriteAck::Incomplete));
        let retry = candidate.take_save_write().unwrap();
        assert_eq!(retry.bytes(), interrupted.bytes());
        assert!(candidate.acknowledge_save(retry.id(), crate::WriteAck::Complete));
        let mut reopened = new();
        reopened.import_save(retry.bytes(), host(EPOCH)).unwrap();
        assert_eq!(
            reopened.export_save(Some(EPOCH)).unwrap().unwrap(),
            retry.bytes()
        );
    }
}

#[test]
fn eeprom_round_trips_native_and_raw_byte_orders() {
    for capacity in [256, 512] {
        let mut raw = vec![0xff; capacity];
        raw[..2].copy_from_slice(&[0x12, 0x34]);
        let packed = gb_eeprom_encode(&raw, GbEepromOrder::Big).unwrap();
        let canonical = gb_eeprom_decode(&packed, GbEepromOrder::Little).unwrap();
        assert_eq!(&canonical[..2], &[0x34, 0x12]);
        assert_eq!(
            gb_eeprom_decode(&raw, GbEepromOrder::Big).unwrap(),
            canonical
        );
        assert_eq!(
            gb_eeprom_interchange(&canonical, GbEepromOrder::Big).unwrap(),
            raw
        );
    }
    assert!(gb_eeprom_decode(&[0; 255], GbEepromOrder::Little).is_err());
}

#[test]
fn presentation_changes_pixels_without_changing_machine_or_digests() {
    let mut plain = boot(0, 0, false);
    let mut styled = boot(0, 0, false);
    styled
        .set_presentation(GbPresentation {
            palette: GbPalette::Custom([[22, 33, 44]; 4]),
            blend: 96,
            crop: [2, 3, 4, 5],
            ..GbPresentation::default()
        })
        .unwrap();
    run(&mut plain, ExecutionPhase::Retained);
    run(&mut styled, ExecutionPhase::Retained);
    assert_eq!(evidence(&mut styled), evidence(&mut plain));
    let frame = styled.retained_picture().unwrap();
    assert_eq!((frame.width, frame.height), (154, 136));
}

#[test]
fn split_flash_import_preserves_both_arrays_in_the_confirmed_format() {
    let mut session = boot(0x20, 3, false);
    let sram = vec![0x33; 0x8000];
    let flash = vec![0x44; top_core::gb::MBC6_FLASH_BYTES];
    assert!(session.import_mbc6_split(&sram, &flash[..100]).is_err());
    session.import_mbc6_split(&sram, &flash).unwrap();
    let output = session.export_save(Some(EPOCH)).unwrap().unwrap();
    let save = top_core::gb::decode_mbc6_save(&output).unwrap();
    assert_eq!(save.sram, sram);
    assert_eq!(save.flash, flash);
    assert!(!save.sector_zero_protected);
}

fn boot_camera_rom() -> GbSession {
    let mut rom = vec![0; 0x8000];
    rom[0x147] = 0xfc;
    rom[0x149] = 4; // 128 KiB battery SRAM
    rom[0x100..0x103].copy_from_slice(&[0xc3, 0x50, 0x01]); // JP $0150
    let program: &[u8] = &[
        0x3e, 0x10, 0xea, 0x00, 0x40, // LD A,$10; LD ($4000),A (map CAM regs)
        0x3e, 0x1f, 0xea, 0x01, 0xa0, // LD A,$1F; LD ($A001),A (gain=31, N=0)
        0x3e, 0x08, 0xea, 0x02, 0xa0, // LD A,$08; LD ($A002),A (exp_hi=$08)
        0xaf, 0xea, 0x03, 0xa0, // XOR A; LD ($A003),A (exp_lo=$00)
        0xea, 0x04, 0xa0, // LD ($A004),A (no invert/edge)
        0x21, 0x06, 0xa0, // LD HL,$A006
        0x06, 0x10, // LD B,16
        0x3e, 0x40, 0x22, // LD A,64; LD (HL+),A
        0x3e, 0x80, 0x22, // LD A,128; LD (HL+),A
        0x3e, 0xc0, 0x22, // LD A,192; LD (HL+),A
        0x05, 0x20, 0xf4, // DEC B; JR NZ,-12
        0x3e, 0x01, 0xea, 0x00, 0xa0, // LD A,1; LD ($A000),A (start capture)
        0xfa, 0x00, 0xa0, // LD A,($A000)
        0xe6, 0x01, // AND 1
        0x20, 0xf9, // JR NZ,-7
        0xaf, 0xea, 0x00, 0x40, // XOR A; LD ($4000),A (SRAM bank 0)
        0x18, 0xfe, // JR -2
    ];
    rom[0x150..0x150 + program.len()].copy_from_slice(program);
    rom[0x14d] = rom[0x134..0x14d]
        .iter()
        .fold(0u8, |sum, &byte| sum.wrapping_sub(byte).wrapping_sub(1));
    GbSession::boot(
        GbConfig::dmg_handover(),
        rom.into_boxed_slice(),
        NonZeroU64::MIN,
    )
    .unwrap()
}

fn camera_test_frame(bias: u8) -> Box<[u8; GB_CAMERA_PIXELS]> {
    let mut pixels = Box::new([0u8; GB_CAMERA_PIXELS]);
    for y in 0..112usize {
        for x in 0..128usize {
            let band = [20u8, 100, 180, 255][(x / 32) & 3];
            pixels[y * 128 + x] = band.saturating_add(bias);
        }
    }
    pixels
}

#[test]
fn pocket_camera_capture_is_deterministic_across_split() {
    let frame_a = camera_test_frame(0);
    let frame_b = camera_test_frame(60);

    let mut record = boot_camera_rom();
    record.push_camera_frame(frame_a.clone()).unwrap();
    for _ in 0..5 {
        run(&mut record, ExecutionPhase::Retained);
    }
    assert!(!record.system().gb_cart().camera_capturing());
    let tiles_a = record.system().gb_cart().ram_bytes()[0x0100..0x0f00].to_vec();
    assert!(tiles_a.iter().any(|&b| b != 0xff));
    assert!(tiles_a.iter().any(|&b| b != 0x00));
    let save_write = record.take_save_write().unwrap();
    assert_eq!(save_write.bytes().len(), 131_072);
    assert_eq!(&save_write.bytes()[0x0100..0x0f00], tiles_a.as_slice());

    // Split run with checkpoint/restore matches unbroken run identically.
    let mut split = boot_camera_rom();
    split.push_camera_frame(frame_a).unwrap();
    assert_eq!(split.advance_to(Time::gb(12_022)).unwrap(), None);
    let mut checkpoint = split.checkpoint().unwrap();
    for _ in 0..5 {
        run(&mut split, ExecutionPhase::Retained);
    }
    assert_eq!(evidence(&mut split), evidence(&mut record));
    assert_eq!(
        &split.system().gb_cart().ram_bytes()[0x0100..0x0f00],
        tiles_a.as_slice()
    );
    split.restore_checkpoint(&mut checkpoint).unwrap();
    for _ in 0..5 {
        run(&mut split, ExecutionPhase::Retained);
    }
    assert_eq!(evidence(&mut split), evidence(&mut record));

    // Distinct host input frame produces distinct captured SRAM output.
    let mut other = boot_camera_rom();
    other.push_camera_frame(frame_b).unwrap();
    for _ in 0..5 {
        run(&mut other, ExecutionPhase::Retained);
    }
    assert_ne!(
        &other.system().gb_cart().ram_bytes()[0x0100..0x0f00],
        tiles_a.as_slice()
    );
}

fn guest_write(program: &mut Vec<u8>, addr: u16, value: u8) {
    let [lo, hi] = addr.to_le_bytes();
    program.extend([0x3e, value, 0xea, lo, hi]); // LD A,d8 / LD (a16),A
}

fn guest_microwire(program: &mut Vec<u8>, value: u16, count: u8) {
    for shift in (0..count).rev() {
        let pins = 0x80 | if (value >> shift) & 1 != 0 { 2 } else { 0 };
        guest_write(program, 0xa080, pins);
        guest_write(program, 0xa080, pins | 0x40);
    }
}

#[test]
fn mbc7_eeprom_writer_ignores_speculative_programming() {
    // Wait for the first VBlank before programming, so one frame of
    // run-ahead reaches the write while the first retained frame has not.
    let mut program = vec![0xf0, 0x44, 0xfe, 144, 0x38, 0xfa]; // LDH A,(LY) / CP / JR C
    guest_write(&mut program, 0, 0x0a);
    guest_write(&mut program, 0x4000, 0x40);
    guest_microwire(&mut program, 0x4c0, 11); // EWEN
    guest_write(&mut program, 0xa080, 0);
    guest_microwire(&mut program, 0x5ff, 11); // WRITE final word
    guest_microwire(&mut program, 0x1234, 16);
    program.extend([0x18, 0xfe]);
    let new = || boot_program(0x22, 0, &program);
    let mut session = new();
    session.set_run_ahead(1).unwrap();
    run(&mut session, ExecutionPhase::Retained);
    assert!(session.take_save_write().is_none());
    assert_eq!(&session.system().gb_cart().ram_bytes()[254..], &[0xff; 2]);
    run(&mut session, ExecutionPhase::Retained);
    let write = session.take_save_write().unwrap();
    assert!(write.bytes().starts_with(b"GBEE\x01\x00"));
    assert_eq!(&write.bytes()[260..], &[0x34, 0x12]);
    assert!(session.acknowledge_save(write.id(), crate::WriteAck::Incomplete));
    let retry = session.take_save_write().unwrap();
    assert_eq!(retry.bytes(), write.bytes());
    assert!(session.acknowledge_save(retry.id(), crate::WriteAck::Complete));

    let mut reopened = new();
    assert!(reopened.import_save(&[0xff; 512], FIXED).is_err());
    reopened.import_save(retry.bytes(), FIXED).unwrap();
    assert_eq!(
        reopened.export_save(Some(EPOCH)).unwrap().unwrap(),
        retry.bytes()
    );
    let big = reopened.export_eeprom_raw(GbEepromOrder::Big).unwrap();
    assert_eq!(&big[254..], &[0x12, 0x34]);
    let mut raw = new();
    raw.import_eeprom_save(&big, GbEepromOrder::Big).unwrap();
    assert_eq!(
        raw.export_save(Some(EPOCH)).unwrap().unwrap(),
        retry.bytes()
    );

    let mut speculative = new();
    run(&mut speculative, ExecutionPhase::Retained);
    run(&mut speculative, ExecutionPhase::Speculative);
    assert_eq!(
        &speculative.system().gb_cart().ram_bytes()[254..],
        &[0x34, 0x12]
    );
    run(&mut speculative, ExecutionPhase::Retained);
    assert!(speculative.take_save_write().is_none());
}

#[test]
fn mbc7_tilt_updates_the_guest_latch() {
    let mut program = Vec::new();
    guest_write(&mut program, 0, 0x0a);
    guest_write(&mut program, 0x4000, 0x40);
    guest_write(&mut program, 0xa000, 0x55);
    guest_write(&mut program, 0xa010, 0xaa);
    program.extend([0x18, 0xfe]);
    let new = || boot_program(0x22, 0, &program);
    let mut record = new();
    assert_eq!(
        record.push_event(HostEvent {
            at: Some(Time::gb(1)),
            kind: HostEventKind::GbTilt {
                seat: 0,
                x: 1,
                y: 1
            },
        }),
        Err(EventError::Unsupported)
    );
    let tilt = HostEventKind::GbTilt {
        seat: 0,
        x: -8192,
        y: 8192,
    };
    record
        .push_event(HostEvent {
            at: None,
            kind: tilt,
        })
        .unwrap();
    run(&mut record, ExecutionPhase::Retained);
    assert_eq!(record.system().gb_peek(0xa020), 0x60);
    assert_eq!(record.system().gb_peek(0xa030), 0x81);
    assert_eq!(record.system().gb_peek(0xa040), 0x40);
    assert_eq!(record.system().gb_peek(0xa050), 0x82);
}

fn boot_sonar_program(program: &[u8]) -> GbSession {
    let mut rom = vec![0u8; 0x8000];
    rom[0x147] = 0x01;
    rom[0x100..0x103].copy_from_slice(&[0xc3, 0x50, 0x01]);
    rom[0x150..0x150 + program.len()].copy_from_slice(program);
    rom[0x14d] = rom[0x134..0x14d]
        .iter()
        .fold(0u8, |sum, &byte| sum.wrapping_sub(byte).wrapping_sub(1));
    let cart_config = top_core::gb::GbCartConfig {
        mapper: top_core::gb::MapperKind::PocketSonar,
        rom_banks: 2,
        ram_bytes: 0,
        battery: false,
        cgb_flag: 0,
        header_checksum: rom[0x14d],
        menu_at_start: false,
    };
    let sys = System::gb_power_on_with_cart_config(
        GbConfig::dmg_handover(),
        cart_config,
        rom.into_boxed_slice(),
        None,
        NonZeroU64::MIN,
    )
    .unwrap();
    GbSession::from_system(sys)
}

#[test]
fn barcode_and_sonar_peripheral_validation_and_state_round_trip() {
    // Pocket Sonar program: enable sonar mode ($6000=1), ping ($4000=1 then 0),
    // read 3 samples from $A000..$A002 into WRAM $C000..$C002, then spin.
    let mut sonar_program = Vec::new();
    guest_write(&mut sonar_program, 0x6000, 0x01);
    guest_write(&mut sonar_program, 0x4000, 0x01);
    guest_write(&mut sonar_program, 0x4000, 0x00);
    // LD A,($A000); LD ($C000),A; LD A,($A001); LD ($C001),A; LD A,($BFFF); LD ($C002),A; JR -2
    sonar_program.extend([
        0xfa, 0x00, 0xa0, 0xea, 0x00, 0xc0, 0xfa, 0x01, 0xa0, 0xea, 0x01, 0xc0, 0xfa, 0xff, 0xbf,
        0xea, 0x02, 0xc0, 0x18, 0xfe,
    ]);

    let mut record = boot_sonar_program(&sonar_program);
    // Invalid length (>256) and wrong seat are rejected atomically.
    assert_eq!(
        record.submit_sonar_profile(None, 0, &[0x07; 257]),
        Err(EventError::Unsupported)
    );
    assert_eq!(
        record.submit_sonar_profile(None, 1, &[0x07]),
        Err(EventError::Unsupported)
    );
    // Omitted timestamp resolves once at the current cut (0).
    let resolved = record
        .submit_sonar_profile(None, 0, &[0x87, 0x01, 0x00])
        .unwrap();
    assert_eq!(resolved, Time::gb(0));
    run(&mut record, ExecutionPhase::Retained);
    assert_eq!(record.system().gb_peek(0xc000), 0x87);
    assert_eq!(record.system().gb_peek(0xc001), 0x01);
    assert_eq!(record.system().gb_peek(0xc002), 0x00);

    // Barcode Boy session attach, timestamp resolution, checkpoint,
    // save_bytes/load_bytes, and rewind preservation.
    let mut bc = boot(0, 0, false);
    assert_eq!(
        bc.submit_barcode_swipe(None, 0, b"4907892052024"),
        Err(EventError::Unsupported)
    );
    bc.attach_barcode_boy().unwrap();
    assert!(bc.barcode_boy_attached());
    assert!(bc.configure_rewind(2_000_000, 8));
    let future = Time::gb(100_000);
    assert_eq!(
        bc.submit_barcode_swipe(Some(future), 0, b"4907892052024")
            .unwrap(),
        future
    );
    assert_eq!(
        bc.submit_barcode_swipe(None, 0, b"490789205202X"),
        Err(EventError::Unsupported)
    );

    let saved = bc.save_bytes(StateContext::File).unwrap();
    let mut checkpoint = bc.checkpoint().unwrap();
    run(&mut bc, ExecutionPhase::Retained);
    bc.capture_rewind().unwrap().unwrap();
    assert_eq!(bc.system().gb_barcode_boy().pending_swipes(), 0);
    run(&mut bc, ExecutionPhase::Retained);
    bc.capture_rewind().unwrap().unwrap();
    bc.rewind(2).unwrap();
    assert!(bc.barcode_boy_attached());
    assert_eq!(bc.system().gb_barcode_boy().pending_swipes(), 1);

    bc.detach_barcode_boy().unwrap();
    assert!(!bc.barcode_boy_attached());
    bc.load_bytes(StateContext::File, &saved).unwrap();
    assert!(bc.barcode_boy_attached());
    assert_eq!(bc.system().gb_barcode_boy().pending_swipes(), 1);

    bc.detach_barcode_boy().unwrap();
    bc.restore_checkpoint(&mut checkpoint).unwrap();
    assert!(bc.barcode_boy_attached());
    assert_eq!(bc.system().gb_barcode_boy().pending_swipes(), 1);
}

/// Without a reader the hash is that of the machine alone, as it was before
/// the reader was part of it.
#[test]
fn the_state_hash_covers_the_barcode_boy_only_while_it_is_attached() {
    let machine = |session: &mut GbSession| {
        let (mut scratch, mut cache) = session.system.hash_tools();
        session.system.state_hash(&mut scratch, &mut cache).unwrap()
    };
    let mut plain = boot(0, 0, false);
    let mut reader = boot(0, 0, false);
    reader.attach_barcode_boy().unwrap();
    for _ in 0..3 {
        assert_eq!(plain.state_hash().unwrap(), machine(&mut plain));
        assert_ne!(reader.state_hash().unwrap(), machine(&mut reader));
        run(&mut plain, ExecutionPhase::Retained);
        run(&mut reader, ExecutionPhase::Retained);
    }

    // This program never talks to the reader, so a card changes nothing else.
    let (before, inside) = (reader.state_hash().unwrap(), machine(&mut reader));
    reader
        .submit_barcode_swipe(None, 0, b"4907892052024")
        .unwrap();
    assert_eq!(machine(&mut reader), inside);
    let queued = reader.state_hash().unwrap();
    assert_ne!(queued, before);

    // The card that waits comes back with a rewind, a checkpoint and a file.
    assert!(reader.configure_rewind(16 << 20, 8));
    assert!(reader.capture_rewind().unwrap().is_some());
    let mut checkpoint = reader.checkpoint().unwrap();
    let file = reader.save_bytes(StateContext::File).unwrap();
    run(&mut reader, ExecutionPhase::Retained);
    assert_ne!(reader.state_hash().unwrap(), queued);
    reader.rewind(1).unwrap();
    assert_eq!(reader.state_hash().unwrap(), queued);
    run(&mut reader, ExecutionPhase::Retained);
    reader.restore_checkpoint(&mut checkpoint).unwrap();
    assert_eq!(reader.state_hash().unwrap(), queued);
    run(&mut reader, ExecutionPhase::Retained);
    reader.load_bytes(StateContext::File, &file).unwrap();
    assert_eq!(reader.state_hash().unwrap(), queued);

    reader.detach_barcode_boy().unwrap();
    assert_eq!(reader.state_hash().unwrap(), machine(&mut reader));
}

#[test]
fn claim_eligibility_requires_official_boot_and_stock_inputs() {
    assert_eq!(
        check_claim_eligibility(BootClass::Official, false, false, false),
        Ok(())
    );
    for class in [
        BootClass::DeterministicHandover,
        BootClass::Open,
        BootClass::TestStub,
    ] {
        assert_eq!(
            check_claim_eligibility(class, false, false, false),
            Err(DebugError::IntegrityOption(
                "Game Boy integrity claims require an official boot ROM."
            ))
        );
    }
    for (cheats, run_ahead, entered) in [
        (true, false, false),
        (false, true, false),
        (false, false, true),
    ] {
        assert_eq!(
            check_claim_eligibility(BootClass::Official, cheats, run_ahead, entered),
            Err(DebugError::IntegrityOption(
                "Game Boy claim requires stock launch inputs."
            ))
        );
    }
}

#[test]
fn claims_refuse_active_cheats_on_entry_and_while_held() {
    let cheat = decode(top_cheats::System::GameBoy, Kind::Par, "825A00A0").unwrap();
    for claim in [
        IntegrityClaim::Hardcore,
        IntegrityClaim::Ranked,
        IntegrityClaim::Verify,
    ] {
        // Active cheat refuses entry with the named IntegrityOption before cold-boot taint.
        let mut cheated = boot(0, 0, false);
        cheated.set_cheats(&[cheat]).unwrap();
        assert_eq!(
            cheated.enter_integrity_claim(claim),
            Err(DebugError::IntegrityOption(CLAIM_CHEATS))
        );
        assert_eq!(cheated.active_integrity_claim(), None);

        // Clearing the cheat leaves the timeline tainted and refuses entry.
        cheated.set_cheats(&[]).unwrap();
        assert_eq!(
            cheated.enter_integrity_claim(claim),
            Err(DebugError::IntegrityRequiresColdBoot)
        );
        assert_eq!(cheated.active_integrity_claim(), None);

        // Enabling a cheat while the claim is held is refused without dropping the claim.
        let mut held = boot(0, 0, false);
        held.gate.enter(claim);
        assert_eq!(held.set_cheats(&[cheat]), Err(EventError::Refused));
        assert!(held.cheats().is_empty());
        assert_eq!(held.active_integrity_claim(), Some(claim));
    }
}

#[test]
fn shoulder_presses_switch_the_gba_view_and_leave_the_game_boy_view_alone() {
    const L: u16 = 1 << 10;
    const R: u16 = 1 << 11;
    let press = |session: &mut GbSession, buttons| {
        session
            .push_event(HostEvent {
                at: None,
                kind: HostEventKind::Pad { port: 0, buttons },
            })
            .unwrap();
        session.presentation().screen
    };
    let mut session = boot(0, 0, false);
    assert_eq!(press(&mut session, L), GbScreen::Native);
    press(&mut session, 0);
    session
        .set_presentation(GbPresentation {
            screen: GbScreen::Centred,
            ..session.presentation()
        })
        .unwrap();
    assert_eq!(press(&mut session, L), GbScreen::Stretched);
    // Holding the button, or adding A, is not another press.
    assert_eq!(press(&mut session, L | 1 << 8), GbScreen::Stretched);
    assert_eq!(press(&mut session, 0), GbScreen::Stretched);
    assert_eq!(press(&mut session, R), GbScreen::Centred);
}

/// The schema the running session publishes, which the active-entry list
/// reads, not the one of the settings page.
#[test]
fn every_session_option_has_a_class() {
    for def in super::host::option_schema() {
        assert!(def.enhancement.is_some(), "{} has no class", def.key);
        if def.key.ends_with("run_ahead") {
            assert_eq!(
                def.enhancement,
                Some(top_host_api::EnhancementClass::InformedPresentation)
            );
        }
    }
}

/// The fixture's boot handover alters the machine by itself, so the classes
/// are also checked without it.
#[test]
fn run_ahead_does_not_alter_the_machine() {
    use top_host_api::EnhancementClass::{InformedPresentation, MachineAltering};
    assert_eq!(
        super::host::enhancements(false, true, false),
        [InformedPresentation]
    );
    let mut session = boot(0, 0, false);
    let mut expected = session.integrity().enhancements;
    assert_eq!(expected, [MachineAltering], "the boot handover");
    session.set_run_ahead(2).unwrap();
    expected.insert(0, InformedPresentation);
    assert_eq!(session.integrity().enhancements, expected);
}

/// A TAMA5 clock with every cell set, one second before midnight on 28
/// February of a leap year.
fn tama5_footer(epoch: u64) -> Vec<u8> {
    let mut registers = [0; 64];
    for (cell, value) in registers.iter_mut().enumerate() {
        *value = u8::try_from(cell % 2).unwrap();
    }
    registers[..13].copy_from_slice(&[9, 5, 9, 5, 3, 2, 1, 8, 2, 2, 0, 4, 2]);
    registers[0x0d..0x10].fill(0);
    registers[0x1a..0x20].copy_from_slice(&[1, 0, 0, 0, 0, 0]);
    top_core::cartridge::gb::encode_tama5_rtc(&registers, epoch).to_vec()
}

fn stamp(save: &[u8]) -> u64 {
    u64::from_le_bytes(save[save.len() - 8..].try_into().unwrap())
}

/// Run to a cut this many emulated seconds after the start.
fn advance(session: &mut GbSession, seconds: u64) {
    let cut = Time::gb(seconds * video::NATIVE_HZ.get());
    while session.cut().edge < cut.edge {
        session.advance_to(cut).unwrap();
    }
}

fn publish(session: &mut GbSession) -> Vec<u8> {
    let write = session.take_save_write().unwrap();
    assert!(session.acknowledge_save(write.id(), crate::WriteAck::Complete));
    write.into_bytes()
}

#[test]
fn a_fixed_date_leaves_the_clock_of_the_file_alone() {
    let mut mbc3 = vec![0x11; 8192];
    mbc3.extend(mbc3_footer(48, EPOCH));
    let mut old_mbc3 = vec![0x22; 8192];
    old_mbc3.extend(mbc3_footer(9, EPOCH));
    let mut tama5 = vec![0x33; 32];
    tama5.extend(tama5_footer(EPOCH));
    let bare = vec![0x44; 8192];
    for (mapper, ram, file) in [
        (0x10, 2, mbc3),
        (0x10, 2, old_mbc3),
        (0xfd, 0, tama5),
        (0x10, 2, bare),
    ] {
        let mut session = boot(mapper, ram, false);
        session.import_save(&file, FIXED).unwrap();
        session.set_save_epoch(Some(EPOCH + 500));
        assert!(!session.system().gb_cart().battery_dirty());
        run(&mut session, ExecutionPhase::Retained);
        session.save_clock();
        assert!(session.take_save_write().is_none());
        assert_eq!(session.export_save(None).unwrap().unwrap(), file);
        let start = session.clock_start().unwrap();
        assert_eq!(
            (start.source, start.now),
            (ClockSource::Fixed, CivilTime::Y2000)
        );
    }
}

#[test]
fn only_tama5_starts_at_a_typed_date() {
    let typed = CivilTime::new(EPOCH).unwrap();
    let mut file = vec![0; 32];
    file.extend(tama5_footer(EPOCH));
    let mut session = boot(0xfd, 0, false);
    session
        .import_save(&file, ClockChoice::Entered(typed))
        .unwrap();
    assert!(session.clock.entered());
    session.set_save_epoch(Some(EPOCH + 9));
    run(&mut session, ExecutionPhase::Retained);
    let saved = publish(&mut session);
    // 2023-11-14 22:13:20. The free cells stay as the file had them.
    let cells =
        |save: &[u8]| top_core::cartridge::gb::decode_tama5_rtc(&save[32..], [0; 64]).registers;
    let (now, before) = (cells(&saved), cells(&file));
    assert_eq!(now[..13], [0, 2, 3, 1, 2, 2, 2, 4, 1, 1, 1, 3, 2]);
    assert_eq!(now[32..], before[32..]);
    assert_eq!(stamp(&saved), EPOCH + 9);

    let mut file = vec![0; 8192];
    file.extend(mbc3_footer(48, EPOCH));
    let mut session = boot(0x10, 2, false);
    session
        .import_save(&file, ClockChoice::Entered(typed))
        .unwrap();
    let rtc = session.system().gb_cart().rtc_snapshot().unwrap();
    assert_eq!(rtc.live, [50, 0, 0, 0, 0]);
}

#[test]
fn a_clock_is_saved_when_the_game_sets_it_and_at_the_end() {
    // Wait for the first picture, then set the seconds.
    let mut program = vec![0xf0, 0x44, 0xfe, 144, 0x38, 0xfa];
    guest_write(&mut program, 0, 0x0a);
    guest_write(&mut program, 0x4000, 8);
    guest_write(&mut program, 0xa000, 30);
    program.extend([0x18, 0xfe]);
    let mut session = boot_program(0x10, 2, &program);
    session.start_clock(host(EPOCH)).unwrap();
    assert!(session.start_clock(host(EPOCH)).is_err());
    // The program waits, so the host is an hour ahead at the write.
    session.set_save_epoch(Some(EPOCH + 3600));
    session.set_run_ahead(1).unwrap();
    run(&mut session, ExecutionPhase::Retained);
    assert!(session.take_save_write().is_none());
    session.set_run_ahead(0).unwrap();
    advance(&mut session, 1);
    let first = publish(&mut session);
    assert_eq!(first[8192], 30);
    assert_eq!(stamp(&first), EPOCH + 3600);

    // Ten seconds that took the host two: no stamp in the future. The host
    // then stands still for a minute: the stamp stays with the clock.
    advance(&mut session, 10);
    assert!(session.take_save_write().is_none());
    session.set_save_epoch(Some(EPOCH + 3602));
    session.save_clock();
    let fast = publish(&mut session);
    assert_eq!((fast[8192], stamp(&fast)), (39, EPOCH + 3602));
    session.set_save_epoch(Some(EPOCH + 3672));
    session.save_clock();
    let paused = publish(&mut session);
    assert_eq!(paused[8192], 39);
    let ran = stamp(&paused) - (EPOCH + 3600);
    assert!((9..=10).contains(&ran), "{ran}");

    // The next start makes up for the pause.
    let mut next = boot_program(0x10, 2, &program);
    let import = next.import_save(&paused, host(EPOCH + 3672)).unwrap();
    assert_eq!(import.warning, None);
    let away = next.clock_start().unwrap().away("cartridge").unwrap();
    assert_eq!(away, 72 - ran);
    let rtc = next.system().gb_cart().rtc_snapshot().unwrap();
    let now = u64::from(rtc.live[0]) + 60 * u64::from(rtc.live[1]);
    assert_eq!(now, 39 + away);
}

#[test]
fn a_prediction_and_a_rewind_do_not_write_a_clock_that_ticked() {
    let mut file = vec![0; 8192];
    file.extend(mbc3_footer(48, EPOCH));
    let mut session = boot(0x10, 2, false);
    session.import_save(&file, host(EPOCH)).unwrap();
    assert!(session.configure_rewind(2_000_000, 10));
    session.set_run_ahead(1).unwrap();
    for _ in 0..70 {
        run(&mut session, ExecutionPhase::Retained);
        session.capture_rewind().unwrap().unwrap();
    }
    assert_eq!(
        session.system().gb_cart().rtc_snapshot().unwrap().live[0],
        51
    );
    session.rewind(5).unwrap();
    run(&mut session, ExecutionPhase::Retained);
    assert!(session.take_save_write().is_none());
}

#[test]
fn a_debugger_run_keeps_the_fields_that_end_inside_it() {
    let mut plain = boot(0, 0, false);
    let mut cuts = vec![(plain.cut(), plain.state_hash().unwrap())];
    for _ in 0..4 {
        run(&mut plain, ExecutionPhase::Retained);
        cuts.push((plain.cut(), plain.state_hash().unwrap()));
    }
    let mut session = boot(0, 0, false);
    assert!(session.configure_rewind(2_000_000, 10));
    session.attach_debugger().unwrap();
    let inside = Time::gb(plain.cut().edge + 1_000);
    assert!(session.debug_run_until(inside).unwrap().is_none());
    assert_eq!(session.rewind_available(), cuts.len());
    for &cut in cuts.iter().rev() {
        session.rewind(1).unwrap();
        assert_eq!((session.cut(), session.state_hash().unwrap()), cut);
    }
}

#[test]
fn a_clock_without_a_known_host_time_is_not_saved() {
    let program = [
        0x3e, 0x0a, 0xea, 0x00, 0x00, // Enable cartridge RAM.
        0x3e, 0x5a, 0xea, 0x00, 0xa0, 0x18, 0xfe,
    ];
    let mut session = boot_program(0x10, 2, &program);
    session
        .start_clock(ClockChoice::Entered(CivilTime::Y2000))
        .unwrap();
    run(&mut session, ExecutionPhase::Retained);
    session.save_clock();
    let saved = publish(&mut session);
    assert_eq!((saved.len(), saved[0]), (8192, 0x5a));
}

#[test]
fn a_state_of_an_older_version_brings_no_clock_record() {
    let mut session = boot(0x10, 2, false);
    let state = session.save_bytes(StateContext::File).unwrap();
    assert_eq!(state[8..33], [0; 25]);
    for (flags, fields, loads) in [
        (0, [0, 0, 0], true),
        (0, [1, 0, 0], false),
        (1, [EPOCH, 0, 0], true),
        (1, [EPOCH, 1, 0], false),
        (2, [0, 0, 0], false),
        (3, [EPOCH, 70, EPOCH + 70], true),
        (8, [0, 0, 0], false),
    ] {
        let mut old = state.clone();
        old[8] = flags;
        for (field, value) in old[9..33].chunks_exact_mut(8).zip(fields) {
            field.copy_from_slice(&value.to_le_bytes());
        }
        let mut other = boot(0x10, 2, false);
        assert_eq!(
            other.load_bytes(StateContext::File, &old).is_ok(),
            loads,
            "{flags} {fields:?}"
        );
        assert!(other.clock_start().is_none());
    }
}

fn clock(act: ClockAct) -> HostEvent {
    HostEvent {
        at: None,
        kind: HostEventKind::Clock {
            path: DevicePath::CONSOLE,
            act,
        },
    }
}

#[test]
fn a_clock_event_is_admitted_at_the_cut_by_a_session_with_a_clock() {
    let set = ClockAct::Set(CivilTime::Y2000);
    let minute = ClockAct::Advance(60);
    let mut mbc3 = boot(0x10, 2, false);
    run(&mut mbc3, ExecutionPhase::Retained);
    let cut = mbc3.cut().edge;
    for (at, path, error) in [
        (cut - 1, DevicePath::CONSOLE, EventError::Past),
        (cut + 1, DevicePath::CONSOLE, EventError::Refused),
        (cut, DevicePath::port(0), EventError::Unsupported),
    ] {
        let event = HostEvent {
            at: Some(Time::gb(at)),
            kind: HostEventKind::Clock { path, act: minute },
        };
        assert_eq!(mbc3.push_event(event), Err(error));
    }
    // It counts days, so it takes no date.
    assert_eq!(mbc3.push_event(clock(set)), Err(EventError::Unsupported));
    let before = mbc3.system().gb_cart().rtc_snapshot().unwrap().live;
    mbc3.push_event(clock(minute)).unwrap();
    let after = mbc3.system().gb_cart().rtc_snapshot().unwrap().live;
    assert_eq!((after[0], after[1]), (before[0], before[1] + 1));

    let mut bare = boot(3, 3, false);
    assert_eq!(bare.push_event(clock(minute)), Err(EventError::Unsupported));
    assert_eq!(bare.gate.check_entry(0), Ok(()));

    let mut tama5 = boot(0xfd, 0, false);
    tama5.push_event(clock(set)).unwrap();
    // No claim starts after it, and a claim refuses it.
    assert!(tama5.gate.check_entry(0).is_err());
    for claim in [
        IntegrityClaim::Hardcore,
        IntegrityClaim::Ranked,
        IntegrityClaim::Verify,
    ] {
        let mut claimed = boot(0xfd, 0, false);
        claimed.gate.enter(claim);
        assert_eq!(claimed.push_event(clock(set)), Err(EventError::Refused));
    }
}

#[test]
fn verify_takes_its_input_from_the_movie_only() {
    use crate::verify::{VerifyGate as _, VerifyHold, proof::only_the_movie_reaches};
    let event = |kind| HostEvent { at: None, kind };
    // The movie also brings what the peripherals see.
    let tilt = HostEventKind::GbTilt {
        seat: 0,
        x: 100,
        y: -100,
    };
    let picture = HostEventKind::GbCameraFrame {
        seat: 0,
        pixels: Box::new([7; GB_CAMERA_PIXELS]),
    };
    let set = clock(ClockAct::Set(CivilTime::Y2000)).kind;
    let only_fed = |mut session: GbSession, kind: HostEventKind| {
        for claim in [IntegrityClaim::Hardcore, IntegrityClaim::Verify] {
            session.gate.enter(claim);
            assert_eq!(
                session.push_event(event(kind.clone())),
                Err(EventError::Refused)
            );
        }
        let hold = VerifyHold::mint();
        session.feed_verified(&hold, event(kind)).unwrap();
        session.leave_verify(hold);
    };
    only_fed(boot(0xfd, 0, false), set);
    only_fed(boot(0x22, 0, false), tilt);
    only_fed(boot_camera_rom(), picture);
    let mut reader = boot(0, 0, false);
    reader.attach_barcode_boy().unwrap();
    let digits = top_host_api::gb::BarcodeDigits::new(b"4902776804927").unwrap();
    only_fed(reader, HostEventKind::GbBarcodeSwipe { seat: 0, digits });
    let samples = top_host_api::gb::SonarSamples::new(&[1, 2, 3]).unwrap();
    only_fed(
        boot_sonar_program(&[0x18, 0xfe]),
        HostEventKind::GbSonarProfile { seat: 0, samples },
    );

    let mut session = boot(3, 3, false);
    // The handover start has no official boot ROM.
    assert!(session.enter_verify().is_err());
    session.gate.enter(IntegrityClaim::Verify);
    let input = HostEventKind::Pad {
        port: 0,
        buttons: 1,
    };
    only_the_movie_reaches(&mut session, VerifyHold::mint(), &input, false);
}

#[test]
fn a_date_of_the_player_takes_the_host_time_of_its_moment() {
    let mut session = boot(0xfd, 0, false);
    session.start_clock(host(EPOCH)).unwrap();
    session.set_save_epoch(Some(EPOCH));
    run(&mut session, ExecutionPhase::Retained);
    let _ = session.take_save_write();
    // Two hours of pause. An advance leaves them to be made up for.
    session.set_save_epoch(Some(EPOCH + 7200));
    session.push_event(clock(ClockAct::Advance(60))).unwrap();
    run(&mut session, ExecutionPhase::Retained);
    assert!((EPOCH..EPOCH + 2).contains(&stamp(&publish(&mut session))));
    // The date is right for the moment at which the player sets it.
    let date = CivilTime::new(EPOCH).unwrap();
    session.push_event(clock(ClockAct::Set(date))).unwrap();
    run(&mut session, ExecutionPhase::Retained);
    assert_eq!(stamp(&publish(&mut session)), EPOCH + 7200);
}
