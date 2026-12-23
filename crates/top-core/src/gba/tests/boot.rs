// SPDX-License-Identifier: MPL-2.0
//! Board firmware gates for #498. The SWI expectations come from the open
//! BIOS README's independent acceptance vectors and the STOP timing from ADR-0034.

extern crate std;

use alloc::{boxed::Box, vec};
use sha2::{Digest, Sha256};

use super::{Samples, cut, fixture_config, setup};
use crate::{
    System,
    gba::{
        BiosImage, Gba, GbaBoot, GbaConfigError, GbaContent, GbaCut, GbaDebugExt, GbaEntry, GbaExt,
        GbaFieldExt, GbaFirmwareError, GbaFirmwareSource, GbaInput, GbaInputEvent, GbaStateExt,
        KeyMask, MediaId, OPEN_BIOS_SHA256, STOCK_BIOS_SHA256, SeatId, SioPins, open_gba_bios,
        resolve_gba_firmware,
    },
};
use top_bus::Size;
use top_state::file::Directory;

const LOOP: u32 = 0xeaff_fffe;
const MARK: u32 = 0xe3a0_8042;
const MARK_VALUE: u32 = 0x42;

fn code(words: &[u32]) -> Box<[u8]> {
    words.iter().flat_map(|word| word.to_le_bytes()).collect()
}

fn machine(
    words: &[u32],
    source: GbaFirmwareSource,
    entry: GbaEntry,
    stock: Option<&[u8]>,
) -> System<Gba> {
    let (boot, bios) = resolve_gba_firmware(source, entry, stock).unwrap();
    System::new_gba(fixture_config(code(words), boot, bios)).unwrap()
}

pub(super) fn direct(words: &[u32]) -> System<Gba> {
    machine(words, GbaFirmwareSource::Open, GbaEntry::DirectCart, None)
}

fn peek(machine: &System<Gba>, address: u32, size: Size) -> u32 {
    machine
        .debug_peek(machine.gba_cut(), address, size)
        .unwrap()
}

fn input(machine: &mut System<Gba>, at: GbaCut, seq: u64, input: GbaInput) {
    machine
        .queue_input(GbaInputEvent {
            at,
            seat: SeatId(0),
            seq,
            input,
        })
        .unwrap();
}

#[test]
fn firmware_resolution_and_direct_presets() {
    assert_eq!(
        <[u8; 32]>::from(Sha256::digest(open_gba_bios())),
        OPEN_BIOS_SHA256
    );
    assert_eq!(
        resolve_gba_firmware(GbaFirmwareSource::Stock, GbaEntry::Intro, None),
        Err(GbaFirmwareError::MissingStock),
    );
    let invalid = vec![0; 0x4000];
    assert_eq!(
        resolve_gba_firmware(GbaFirmwareSource::Stock, GbaEntry::Intro, Some(&invalid)),
        Err(GbaFirmwareError::InvalidStock),
    );
    let (boot, bios) =
        resolve_gba_firmware(GbaFirmwareSource::Auto, GbaEntry::Intro, Some(&invalid)).unwrap();
    assert_eq!(boot, GbaBoot::OpenIntro(OPEN_BIOS_SHA256));
    let mut config = fixture_config(code(&[LOOP]), boot, bios);
    config.bios[0] ^= 1;
    assert!(matches!(
        System::new_gba(config),
        Err(GbaConfigError::Firmware)
    ));

    let sys = direct(&[LOOP]);
    let regs = sys.gba_cpu().architecture;
    assert_eq!(
        (regs.cpsr, regs.r[13], regs.r[15]),
        (0x1f, 0x0300_7f00, 0x0800_0000)
    );
    assert_eq!(
        (regs.bank[2][0], regs.bank[3][0]),
        (0x0300_7fa0, 0x0300_7fe0)
    );
    assert_eq!(peek(&sys, 0x0400_0300, Size::Word), 1);
    assert_eq!(peek(&sys, 0x0400_0000, Size::Word), 0x80);
    assert_eq!(peek(&sys, 0x0400_0088, Size::Word), 0x0200);

    let (boot, bios) =
        resolve_gba_firmware(GbaFirmwareSource::Open, GbaEntry::DirectMultiboot, None).unwrap();
    let mut image = vec![0; 0xc8].into_boxed_slice();
    image[0xc0..0xc4].copy_from_slice(&LOOP.to_le_bytes());
    let mut config = fixture_config(image, boot, bios);
    let GbaContent::Cartridge(MediaId { len, sha256 }) = config.identity.content else {
        unreachable!()
    };
    config.identity.content = GbaContent::Multiboot(MediaId { len, sha256 });
    let mut sys = System::new_gba(config).unwrap();
    assert_eq!(sys.gba_cpu().next_fetch, 0x0200_00c0);
    assert_eq!(peek(&sys, 0x0200_00c4, Size::Word), 0x0103);
    assert_eq!(peek(&sys, 0x0300_7ffa, Size::Byte), 1);
    input(&mut sys, cut(100), 0, GbaInput::Reset);
    sys.run_to(cut(100), &mut ()).unwrap();
    assert_eq!(sys.gba_cpu().execute_address, 0x0200_00c0);
    sys.run_to(GbaCut::new(cut(100).edge() + 1), &mut ())
        .unwrap();
    assert_eq!(sys.gba_cpu().pending.unwrap().addr, 0x0200_00c0);
}

#[test]
fn open_intro_boots_valid_synthetic_header() {
    let (boot, bios) =
        resolve_gba_firmware(GbaFirmwareSource::Open, GbaEntry::Intro, None).unwrap();
    let mut rom = vec![0; 0xc0].into_boxed_slice();
    rom[..4].copy_from_slice(&LOOP.to_le_bytes());
    rom[0xb2] = 0x96;
    rom[0xbd] = 0x51; // -(0x96 + 0x19) mod 256
    let mut sys = System::new_gba(fixture_config(rom, boot, bios)).unwrap();
    assert_eq!(sys.gba_cpu().architecture.cpsr, 0xd3);
    assert_eq!(peek(&sys, 0x0400_0300, Size::Byte), 0);
    sys.run_to(cut(100_000), &mut ()).unwrap();
    assert_eq!(sys.gba_cpu().execute_address, 0x0800_0000);
    assert_eq!(peek(&sys, 0x0400_0300, Size::Byte), 1);
    let word = peek(&sys, 0, Size::Long);
    assert_eq!(peek(&sys, 2, Size::Word), word >> 16);
    assert_eq!(peek(&sys, 0, Size::Long), word);
}

#[test]
fn protected_word_uses_full_bios_fetch_and_survives_restore() {
    let mut sys = super::synthetic(&[0xfffe, 0xeaff]);
    setup(&mut sys, |m| {
        m.bios[..16].copy_from_slice(&code(&[
            0xe3a0_0302, // mov r0, #08000000
            0xe1a0_f000, // mov pc, r0
            0xe1a0_0000,
            0xe1a0_1001, // final BIOS lead fetch before leaving
        ]));
    });
    sys.run_to(cut(100), &mut ()).unwrap();
    assert_eq!(peek(&sys, 0, Size::Long), 0xe1a0_1001);
    assert_eq!(peek(&sys, 1, Size::Byte), 0x10);
    let mut slot = sys.gba_slot();
    sys.save_gba_slot(&mut slot).unwrap();
    setup(&mut sys, |m| m.firmware.protected_word = 0);
    sys.load_gba_slot(&mut slot).unwrap();
    assert_eq!(peek(&sys, 2, Size::Word), 0xe1a0);
}

fn swi_div(source: GbaFirmwareSource, stock: Option<&[u8]>) -> [u32; 3] {
    let words = [
        0xe59f_0008, // ldr r0, [pc, #8]
        0xe3a0_100a, // mov r1, #10
        0xef06_0000, // swi Div
        LOOP,
        0xffff_fb2e, // -1234
    ];
    let mut sys = machine(&words, source, GbaEntry::DirectCart, stock);
    sys.run_to(cut(2000), &mut ()).unwrap();
    let snapshot = sys.gba_cpu();
    assert_eq!(snapshot.execute_address, 0x0800_000c);
    assert_eq!(snapshot.architecture.cpsr & 0x3f, 0x1f);
    let r = snapshot.architecture.r;
    [r[0], r[1], r[3]]
}

fn intrwait(source: GbaFirmwareSource, stock: Option<&[u8]>, vblank: bool) {
    let words = if vblank {
        [0xef05_0000, MARK, LOOP, LOOP, LOOP]
    } else {
        [0xe3a0_0000, 0xe3a0_1001, 0xef04_0000, MARK, LOOP]
    };
    let mut sys = machine(&words, source, GbaEntry::DirectCart, stock);
    setup(&mut sys, |m| {
        assert!(m.iwram.write(0x7ff8, &[9, 0]));
        assert!(m.iwram.write(0x7ffc, &0x0300_0000_u32.to_le_bytes()));
        assert!(m.iwram.write(
            0,
            &code(&[
                0xe59f_0018, // ldr r0, =04000200
                0xe3a0_1001, // mov r1, #1
                0xe1c0_10b2, // strh r1, [r0, #2]
                0xe59f_0010, // ldr r0, =03007ff8
                0xe1d0_10b0, // ldrh r1, [r0]
                0xe381_1001, // orr r1, r1, #1
                0xe1c0_10b0, // strh r1, [r0]
                0xe12f_ff1e, // bx lr
                0x0400_0200,
                0x0300_7ff8,
            ]),
        ));
        m.seed_firmware_io(0x004, Size::Word, 8);
        m.seed_firmware_io(0x200, Size::Word, 1);
    });
    if vblank {
        sys.run_to(cut(199_810), &mut ()).unwrap();
        assert_eq!(sys.gba_cpu().architecture.r[8], 0);
        assert_eq!(peek(&sys, 0x0300_7ff8, Size::Word) & 1, 0);
    }
    sys.run_to(cut(if vblank { 200_100 } else { 2000 }), &mut ())
        .unwrap();
    assert_eq!(sys.gba_cpu().architecture.r[8], MARK_VALUE);
    assert_eq!(peek(&sys, 0x0300_7ff8, Size::Word), 8);
}

#[test]
fn open_swis_follow_independent_vectors() {
    assert_eq!(
        swi_div(GbaFirmwareSource::Open, None),
        [0xffff_ff85, 0xffff_fffc, 123]
    );
    intrwait(GbaFirmwareSource::Open, None, false);
    intrwait(GbaFirmwareSource::Open, None, true);
}

#[test]
fn stock_swi_oracle_when_supplied() {
    let Some(path) = std::env::var_os("TOP_GBA_BIOS") else {
        return;
    };
    let bytes = std::fs::read(path).unwrap();
    let (boot, _) =
        resolve_gba_firmware(GbaFirmwareSource::Stock, GbaEntry::Intro, Some(&bytes)).unwrap();
    assert_eq!(boot, GbaBoot::StockIntro(STOCK_BIOS_SHA256));
    let (boot, _) =
        resolve_gba_firmware(GbaFirmwareSource::Stock, GbaEntry::DirectCart, Some(&bytes)).unwrap();
    assert_eq!(boot.image(), BiosImage::Stock(STOCK_BIOS_SHA256));
    assert_eq!(
        swi_div(GbaFirmwareSource::Stock, Some(&bytes)),
        swi_div(GbaFirmwareSource::Open, None)
    );
    intrwait(GbaFirmwareSource::Stock, Some(&bytes), true);
}

#[test]
fn halt_keeps_timers_running_with_ime_clear() {
    let mut sys = direct(&[0xef02_0000, MARK, LOOP]);
    setup(&mut sys, |m| {
        m.seed_firmware_io(0x200, Size::Word, 8);
        m.seed_firmware_io(0x100, Size::Long, 0x00c0_f000);
    });
    sys.run_to(cut(2000), &mut ()).unwrap();
    assert!(sys.machine().firmware.power.halted);
    assert_eq!(sys.gba_cpu().architecture.r[8], 0);
    sys.run_to(cut(5000), &mut ()).unwrap();
    assert_eq!(sys.gba_cpu().architecture.r[8], MARK_VALUE);
    assert_eq!(peek(&sys, 0x0400_0202, Size::Word) & 8, 8);
}

#[test]
fn stop_freezes_oscillator_and_resumes_after_an_async_cut() {
    for sio in [false, true] {
        let mut sys = direct(&[0xef03_0000, MARK, LOOP]);
        let wake_flag = if sio { 1 << 7 } else { 1 << 12 };
        setup(&mut sys, |m| {
            m.seed_firmware_io(0x200, Size::Word, wake_flag | 8);
            m.seed_firmware_io(0x132, Size::Word, 0x4001);
            m.seed_firmware_io(0x100, Size::Long, 0x00c0_f000);
            if sio {
                m.seed_firmware_io(0x134, Size::Word, 0x8100);
            } else {
                m.seed_firmware_io(0x128, Size::Word, 0x4081);
            }
        });
        let mut samples = Samples::default();
        sys.run_to(cut(200), &mut samples).unwrap();
        assert!(sys.machine().firmware.power.stopped);
        let tick = sys.machine().board.tick;
        let frozen_timer = peek(&sys, 0x0400_0100, Size::Word);
        assert_eq!(
            peek(&sys, 0x0400_0128, Size::Word) & 0x80,
            if sio { 0 } else { 0x80 }
        );
        let mut slot = sys.gba_slot();
        sys.save_gba_slot(&mut slot).unwrap();
        let mut scratch = sys.gba_state_scratch();
        let (bytes, chunks) = sys.gba_file_requirements(&mut scratch).unwrap();
        let mut file = vec![0; bytes];
        let len = sys.save_gba_file(&mut file, &mut scratch).unwrap();

        let wake = GbaCut::new(cut(10_000).edge() + 1);
        let resume = cut(10_001);
        let signal = if sio {
            GbaInput::ExternalSio(SioPins {
                sc: true,
                sd: true,
                si: false,
                so: true,
            })
        } else {
            GbaInput::Keys(KeyMask::new(1).unwrap())
        };
        input(&mut sys, wake, 0, signal);
        sys.run_to(wake, &mut samples).unwrap();
        assert_eq!(sys.machine().board.tick, tick);
        assert_eq!(peek(&sys, 0x0400_0100, Size::Word), frozen_timer);
        assert_eq!(peek(&sys, 0x0400_0202, Size::Word), 0);
        assert_eq!(
            peek(&sys, 0x0400_0128, Size::Word) & 0x80,
            if sio { 0 } else { 0x80 }
        );
        // The exclusive edge 3,750,001 includes 28 of the 131,072-edge PCM boundaries.
        assert_eq!(samples.0.len(), 28);
        assert!(samples.0.iter().all(|(_, pcm)| *pcm == [0, 0]));
        sys.run_to(resume, &mut ()).unwrap();
        assert_eq!(sys.machine().board.tick, tick);
        sys.run_to(GbaCut::new(resume.edge() + 1), &mut ()).unwrap();
        assert_eq!(sys.machine().board.tick, tick + 1);
        assert_eq!(peek(&sys, 0x0400_0202, Size::Word), 0);
        sys.run_to(GbaCut::new(cut(10_002).edge() + 1), &mut ())
            .unwrap();
        assert_eq!(peek(&sys, 0x0400_0202, Size::Word), wake_flag);
        sys.run_to(cut(11_000), &mut ()).unwrap();
        assert_eq!(sys.gba_cpu().architecture.r[8], MARK_VALUE);

        sys.load_gba_slot(&mut slot).unwrap();
        sys.load_gba_file(&file[..len], &mut scratch, &mut Directory::new(chunks))
            .unwrap();
        assert_eq!(sys.machine().board.tick, tick);
        let field = sys.gba_field();
        let mut arena = crate::gba::GbaVideoArena::default();
        let mut writer = arena.writer();
        let end = sys.run_gba_field(field, &mut writer).unwrap();
        assert_eq!(end, cut(280_896 + 200));
        let result = sys.finish_gba_field(field, writer).unwrap();
        assert!(!result.info.aligned);
        assert!(!result.info.complete);
        assert_eq!(sys.machine().board.tick, tick);
    }
}

#[test]
fn native_audio_keeps_its_sample_grid_while_the_pwm_clock_stops() {
    let mut sys = direct(&[
        0xe3a0_40ff, // mov r4, #255
        0xe254_4001, // subs r4, r4, #1
        0x1aff_fffd, // bne to subs
        0xef03_0000, // swi Stop
        MARK,
        LOOP,
    ]);
    setup(&mut sys, |m| {
        m.seed_firmware_io(0x200, Size::Word, 1 << 12);
        m.seed_firmware_io(0x132, Size::Word, 0x4001);
        m.seed_firmware_io(0x084, Size::Byte, 0x80);
        m.seed_firmware_io(0x082, Size::Word, 0x0304);
        // An eighth word would empty the full FIFO.
        for _ in 0..7 {
            m.seed_firmware_io(0x0a0, Size::Long, 0x4040_4040);
        }
        m.seed_firmware_io(0x100, Size::Long, 0x0080_fc00);
    });

    let mut output = Samples::default();
    sys.run_to(cut(10_000), &mut output).unwrap();
    assert!(sys.machine().firmware.power.stopped);
    assert!(output.0.iter().any(|(_, frame)| *frame == [16_384; 2]));
    let next_latch = sys.gba_sound().next_deadline();
    let mut stopped = Samples::default();
    sys.run_to(cut(20_000), &mut stopped).unwrap();
    assert_eq!(sys.gba_sound().next_deadline(), next_latch);
    assert_eq!(stopped.0.first(), Some(&(28, [0; 2])));
    assert!(stopped.0.iter().all(|(_, frame)| *frame == [0; 2]));

    input(
        &mut sys,
        cut(20_000),
        0,
        GbaInput::Keys(KeyMask::new(1).unwrap()),
    );
    let mut resumed = Samples::default();
    sys.run_to(cut(22_000), &mut resumed).unwrap();
    assert_eq!(resumed.0.first().unwrap().0, 57);
    assert!(resumed.0.iter().any(|(_, frame)| *frame == [16_384; 2]));
    assert_eq!(sys.gba_cpu().architecture.r[8], MARK_VALUE);
}
