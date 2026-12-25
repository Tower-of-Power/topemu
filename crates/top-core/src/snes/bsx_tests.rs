// SPDX-License-Identifier: MPL-2.0
//! Synthetic integration fixtures for `crates/top-snes/src/chips/bsx_st.rs`
//! §Fixture list (BS-X MCC latch & priority, PSRAM & Town SRAM, Type 1 flash
//! modes & erase, offline receiver & clock, irregular cuts, boot selection
//! & broadcast catalog, and composition identity / rejection). Zero retail ROM
//! or firmware bytes.

use crate::snes::WithMachine;
use alloc::{vec, vec::Vec};
use core::num::NonZeroU64;
use sha2::{Digest, Sha256};
use top_cart::snes::{
    BSX_BASE_JP_REV1, BSX_BASE_JP_REV1_ROLE_ID, BSX_FLASH_BLOCK_BYTES, BSX_FLASH_BYTES,
    BSX_PSRAM_BYTES, BSX_REQ_ZELDA_AST, BSX_TOWN_SRAM_BYTES, BsxBaseRomError, BsxBaseRomInput,
    BsxBootProfile, BsxBroadcastStatus, BsxCatalogEntry, BsxDirectEntry, BsxDurableFlash,
    BsxExecutionTarget, BsxPackInput, BsxPackKind, BsxPackMapMode, Mapper, SlotMediaRole,
    parse_bsx_pack_header, slot_media_role,
};
use top_state::file::Directory;
use top_time::{
    Time,
    civil::{Civil, CivilTime, ClockAct},
};

use crate::{
    System,
    snes::{
        Board, BootError, BootMode, BsxBootError, BsxComposition, DebugRequest, IplRequest, Memory,
        Snes, SnesDebugExt, SnesExt, SnesLogicalTarget, SnesRunExt, SnesStateExt, StopOutcome,
        board::PowerOnPolicy, snes_bsx_admit_stock_base_rom, snes_bsx_digest_base_rom,
        snes_bsx_format_clock_packet, snes_bsx_receiver_tick_cycles, snes_bsx_synthetic_base_rom,
    },
};

const INSTANCE: NonZeroU64 = NonZeroU64::new(0x9350_0001).unwrap();
const SYNTH_ROLE: &str = "snes-bsx-synth-test";

struct SynthOpts<'a> {
    board: Board,
    pack: BsxPackInput<'a>,
    receiver: bool,
    boot: BsxBootProfile,
    now: CivilTime,
    catalog: &'a [BsxCatalogEntry],
    power: PowerOnPolicy,
}

impl Default for SynthOpts<'_> {
    fn default() -> Self {
        Self {
            board: Board::Ntsc3Chip213,
            pack: BsxPackInput::Empty,
            receiver: false,
            boot: BsxBootProfile::Town,
            now: fixed_date(),
            catalog: &[],
            power: PowerOnPolicy::Zeroed,
        }
    }
}

fn date(year: u16, month: u8, day: u8, hour: u8, minute: u8, second: u8) -> CivilTime {
    CivilTime::from_civil(&Civil {
        year,
        month,
        day,
        weekday: 0,
        hour,
        minute,
        second,
    })
    .unwrap()
}

fn fixed_date() -> CivilTime {
    date(1995, 4, 23, 18, 30, 45)
}

fn make_synth_pack(
    map: BsxPackMapMode,
    target: BsxExecutionTarget,
    mute: bool,
    intro: bool,
) -> Vec<u8> {
    let mut pack = vec![0xFFu8; 0x2_0000];
    pack[0x0010] = 0xB0;
    pack[0x8010] = 0xB8;
    pack[0x1_0010] = 0xC0;
    pack[0x1_8010] = 0xC8;

    let base = map.header_offset();
    pack[base + 0x10..base + 0x20].copy_from_slice(b"SYNTH BSX PACK  ");
    pack[base + 0x20..base + 0x24].copy_from_slice(&[0x03, 0x00, 0x00, 0x00]);
    pack[base + 0x24..base + 0x26].copy_from_slice(&0x0005u16.to_le_bytes());
    pack[base + 0x26] = 0x40;
    pack[base + 0x27] = 23 << 3;
    pack[base + 0x28] = match map {
        BsxPackMapMode::LoRom => 0x20,
        BsxPackMapMode::HiRom => 0x21,
    };
    let target_bits = match target {
        BsxExecutionTarget::Flash => 0u8,
        BsxExecutionTarget::Psram => 1u8,
        BsxExecutionTarget::Invalid(v) => v & 3,
    };
    let exec_byte = (target_bits << 5) | (u8::from(mute) << 4) | (u8::from(intro) << 7) | 0x03;
    pack[base + 0x29] = exec_byte;
    pack[base + 0x2C..base + 0x2E].copy_from_slice(&0xAA55u16.to_le_bytes());
    pack[base + 0x2E..base + 0x30].copy_from_slice(&0x55AAu16.to_le_bytes());
    let code_off = match map {
        BsxPackMapMode::LoRom => 0x0000,
        BsxPackMapMode::HiRom => 0x8000,
    };
    pack[code_off..code_off + 6].copy_from_slice(&[0xA9, 0x77, 0x8D, 0x20, 0x01, 0xDB]);
    pack[base + 0x4C..base + 0x4E].copy_from_slice(&0x8000u16.to_le_bytes());
    pack
}

#[allow(clippy::result_large_err, clippy::needless_pass_by_value)]
fn boot_synth(base_bytes: &[u8], opts: SynthOpts<'_>) -> Result<System<Snes>, BootError> {
    let spec = snes_bsx_digest_base_rom(SYNTH_ROLE, base_bytes);
    System::snes_boot_with_bsx_spec(
        opts.board,
        &spec,
        false,
        BsxComposition {
            base_rom: BsxBaseRomInput::Image {
                role_id: SYNTH_ROLE,
                bytes: base_bytes,
            },
            pack: opts.pack,
            receiver: opts.receiver,
            boot: opts.boot,
            now: opts.now,
            catalog: opts.catalog,
        },
        opts.power,
        INSTANCE,
        IplRequest::OpenIpl,
        BootMode::Play,
    )
}

fn run_to(sys: &mut System<Snes>, master: u64) {
    let end = Time::snes_master(master);
    assert_eq!(
        sys.run_snes(end, DebugRequest::default(), &mut ()),
        StopOutcome::Reached(end)
    );
}

fn expose_pack_hirom(sys: &mut System<Snes>) {
    sys.with_machine(|m| {
        for bank in [0x03u32, 0x04, 0x07, 0x08, 0x09, 0x0A] {
            m.write((bank << 16) | 0x5000, 0x00, 0, false);
        }
        m.write(0x0E_5000, 0x00, 0, false);
    });
}

#[test]
fn bsx_mcc_latch_and_uncommitted_snapshot() {
    let base = snes_bsx_synthetic_base_rom(&[0xDB], 0x8000, 0xA1);
    let pack = make_synth_pack(
        BsxPackMapMode::HiRom,
        BsxExecutionTarget::Flash,
        false,
        false,
    );
    let make = || {
        boot_synth(
            &base,
            SynthOpts {
                pack: BsxPackInput::FlashType1 {
                    source: &pack,
                    durable: None,
                },
                receiver: true,
                ..SynthOpts::default()
            },
        )
        .unwrap()
    };
    let mut sys = make();

    // Verify reset D7 bits against open bus MDR = 0x55 and $5001 open bus.
    sys.with_machine(|m| {
        let expected_d7: [bool; 16] = [
            true, true, true, true, false, true, true, true, true, true, false, true, false, false,
            false, false,
        ];
        for (bank, &d7) in expected_d7.iter().enumerate() {
            let addr = (u32::try_from(bank).unwrap() << 16) | 0x5000;
            m.state.mdr = 0x55;
            assert_eq!(m.read(addr), (u8::from(d7) << 7) | 0x55);
        }
        m.state.mdr = 0x3C;
        assert_eq!(m.read(0x00_5001), 0x3C);
        m.write(0x00_5001, 0x00, 0, false);
        assert_eq!(m.peek(0x00_5000) & 0x80, 0x80);
        assert_eq!(m.peek(0x00_FFE0), 0xA1);

        // Stage LoROM + no BIOS + no PSRAM + hole at $00-$1F:$8000; Mesen2 keeps pending on applied write.
        for (bank, val) in [
            (0x02u32, 0x00),
            (0x07, 0x00),
            (0x03, 0x00),
            (0x0B, 0x00),
            (0x07, 0x80),
        ] {
            m.write((bank << 16) | 0x5000, val, 0, false);
        }
        assert_eq!(m.peek(0x00_FFE0), 0xA1);
    });

    // Save File snapshot with uncommitted change, commit, then restore and commit again.
    let mut scratch = sys.state_scratch();
    let (size, entries) = sys.snes_file_requirements(&mut scratch).unwrap();
    let mut file = vec![0u8; size];
    let len = sys.save_snes_file(&mut file, &mut scratch).unwrap();

    sys.with_machine(|m| m.write(0x0E_5000, 0x00, 0, false));
    sys.with_machine(|m| m.state.mdr = 0x6A);
    assert_eq!(sys.with_machine(|m| m.read(0x00_8010)), 0x6A);
    assert_eq!(
        sys.snes_logical_target(0x00_8010),
        Some(SnesLogicalTarget::Unmapped)
    );

    let mut restored = make();
    restored
        .load_snes_file(&file[..len], &mut scratch, &mut Directory::new(entries))
        .unwrap();
    assert_eq!(restored.snes_peek(0x00_FFE0), Some(0xA1));
    restored.with_machine(|m| m.write(0x0E_5000, 0x00, 0, false));
    restored.with_machine(|m| m.state.mdr = 0x6A);
    assert_eq!(restored.with_machine(|m| m.read(0x00_8010)), 0x6A);
}

#[test]
fn bsx_mcc_layout_halves_and_window_priority() {
    let base = snes_bsx_synthetic_base_rom(&[0xDB], 0x8000, 0xA1);
    let pack = make_synth_pack(
        BsxPackMapMode::HiRom,
        BsxExecutionTarget::Flash,
        false,
        false,
    );
    let mut sys = boot_synth(
        &base,
        SynthOpts {
            pack: BsxPackInput::FlashType1 {
                source: &pack,
                durable: None,
            },
            ..SynthOpts::default()
        },
    )
    .unwrap();
    expose_pack_hirom(&mut sys);

    sys.with_machine(|m| {
        // HiROM pack upper/lower halves.
        assert_eq!((m.peek(0x40_0010), m.peek(0x40_8010)), (0xB0, 0xB8));
        assert_eq!((m.peek(0x00_8010), m.peek(0x41_0010)), (0xB8, 0xC0));

        // Switch to LoROM and check pack upper/lower halves.
        m.write(0x02_5000, 0x00, 0, false);
        m.write(0x0E_5000, 0x00, 0, false);
        assert_eq!((m.peek(0x00_8010), m.peek(0x40_0010)), (0xB0, 0xB0));
        assert_eq!((m.peek(0x01_8010), m.peek(0x41_0010)), (0xB8, 0xB8));

        // Priority check in HiROM: BIOS > PSRAM > Hole > Pack at $00:$8000-$FFFF.
        for (bank, val) in [
            (0x02u32, 0x80),
            (0x09, 0x80),
            (0x0B, 0x00),
            (0x03, 0x80),
            (0x05, 0x00),
            (0x06, 0x00),
            (0x0E, 0x00),
        ] {
            m.write((bank << 16) | 0x5000, val, 0, false);
        }
        m.write(0x00_8010, 0x5E, 0, false);
        assert_eq!(m.peek(0x00_8010), 0x5E);
        m.write(0x07_5000, 0x80, 0, false);
        m.write(0x0E_5000, 0x00, 0, false);
        assert_eq!(m.peek(0x00_FFE0), 0xA1);
    });
}

#[test]
fn bsx_psram_aliases_town_sram_and_power_cycle_semantics() {
    let base = snes_bsx_synthetic_base_rom(&[0xDB], 0x8000, 0xA2);
    let pack_a = make_synth_pack(
        BsxPackMapMode::HiRom,
        BsxExecutionTarget::Flash,
        false,
        false,
    );
    let mut pack_b = pack_a.clone();
    pack_b[0x0010] = 0xD1;

    let mut sys = boot_synth(
        &base,
        SynthOpts {
            pack: BsxPackInput::FlashType1 {
                source: &pack_a,
                durable: None,
            },
            ..SynthOpts::default()
        },
    )
    .unwrap();

    sys.with_machine(|m| {
        m.write(0x70_0123, 0x4E, 0, false);
        m.write(0x70_6005, 0x99, 0, false);
        assert_eq!((m.peek(0x70_0123), m.peek(0x20_6005)), (0x4E, 0x99));

        m.write(0x04_5000, 0x80, 0, false);
        m.write(0x0E_5000, 0x00, 0, false);
        assert_eq!((m.peek(0xF0_0123), m.peek(0xA0_6005)), (0x4E, 0x99));

        m.write(0x02_5000, 0x00, 0, false);
        m.write(0x0E_5000, 0x00, 0, false);
        assert_eq!((m.peek(0x70_0123), m.peek(0xF0_0123)), (0x4E, 0x4E));
        m.state.mdr = 0x22;
        assert_eq!(m.read(0x20_6005), 0x22);

        m.write(0x10_5005, 0xC3, 0, false);
        assert_eq!(m.peek(0x18_5005), 0xC3);
    });
    assert_eq!(
        sys.snes_logical_target(0x18_5005),
        Some(SnesLogicalTarget::Sram(5))
    );
    let saved_town = sys.snes_bsx_town_sram().unwrap().to_vec();
    assert_eq!(saved_town.len(), BSX_TOWN_SRAM_BYTES);

    let mut slot = sys.slot();
    sys.save(&mut slot).unwrap();
    sys.with_machine(|m| m.write(0x70_0123, 0x00, 0, false));
    sys.load(&mut slot).unwrap();
    assert_eq!(sys.snes_peek(0x70_0123), Some(0x4E));

    assert!(sys.snes_reset_at(Time::snes_master(0)));
    run_to(&mut sys, 2);
    assert_eq!(sys.snes_bsx_psram().unwrap()[0x0123], 0x4E);
    assert_eq!(sys.snes_bsx_town_sram().unwrap()[5], 0xC3);

    let mut swapped = boot_synth(
        &base,
        SynthOpts {
            pack: BsxPackInput::FlashType1 {
                source: &pack_b,
                durable: None,
            },
            power: PowerOnPolicy::Seeded(0x1234_5678),
            ..SynthOpts::default()
        },
    )
    .unwrap();
    swapped.snes_import_initial_sram(&saved_town).unwrap();
    assert_eq!(swapped.snes_bsx_town_sram().unwrap()[5], 0xC3);
    assert_eq!(swapped.snes_bsx_psram().unwrap().len(), BSX_PSRAM_BYTES);
    assert!(swapped.snes_bsx_psram().unwrap().iter().any(|&b| b != 0));
}

#[test]
fn bsx_flash_program_modes_and_status() {
    let base = snes_bsx_synthetic_base_rom(&[0xDB], 0x8000, 0xA3);
    let source = vec![0xFFu8; 0x2_0000];
    let mut sys = boot_synth(
        &base,
        SynthOpts {
            pack: BsxPackInput::FlashType1 {
                source: &source,
                durable: None,
            },
            ..SynthOpts::default()
        },
    )
    .unwrap();
    expose_pack_hirom(&mut sys);

    // Byte programming clears only 1 bits; snapshot after arming $40 restores armed state.
    sys.with_machine(|m| {
        m.write(0x40_0000, 0x10, 0, false);
        m.write(0x40_0020, 0xF0, 0, false);
        assert_eq!(m.read(0x40_0020), 0xF0);
        m.write(0x40_0000, 0x40, 0, false);
    });
    let mut slot = sys.slot();
    sys.save(&mut slot).unwrap();
    sys.with_machine(|m| m.write(0x40_0020, 0xAF, 0, false));
    assert_eq!(sys.with_machine(|m| m.read(0x40_0020)), 0xA0);
    sys.load(&mut slot).unwrap();
    sys.with_machine(|m| m.write(0x40_0020, 0xAF, 0, false));
    assert_eq!(sys.with_machine(|m| m.read(0x40_0020)), 0xA0);

    // One-shot $70, $71 extended status priority, $75 Type 1 record, $FF array return.
    sys.with_machine(|m| {
        m.write(0x40_0000, 0x70, 0, false);
        m.write(0x40_0000, 0x71, 0, false);
        assert_eq!(m.peek(0x40_0020), 0x80);
        assert_eq!((m.read(0x40_0002), m.read(0x40_0004)), (0xC0, 0x82));
        assert_eq!((m.read(0x40_0020), m.read(0x40_0020)), (0x80, 0xA0));
        m.write(0x40_0000, 0x75, 0, false);
        assert_eq!(
            [
                m.read(0x40_7F00),
                m.read(0x40_7F01),
                m.read(0x40_7F02),
                m.read(0x40_7F06),
                m.read(0x40_7F13),
            ],
            [b'M', 0x00, b'P', 0x1A, 0x00]
        );
        m.write(0x40_0000, 0xFF, 0, false);
        assert_eq!((m.read(0x40_0002), m.read(0x40_0020)), (0xFF, 0xA0));

        // $77/$D0 exposes no lock effect in baseline.
        m.write(0x40_0000, 0x77, 0, false);
        m.write(0x40_0000, 0xD0, 0, false);
        m.write(0x40_0000, 0x40, 0, false);
        m.write(0x40_0021, 0x33, 0, false);
        assert_eq!(m.read(0x40_0021), 0x33);
    });
}

#[test]
fn bsx_flash_erase_and_durable_reopen() {
    let base = snes_bsx_synthetic_base_rom(&[0xDB], 0x8000, 0xA3);
    let mut source = vec![0xFFu8; 0x2_0000];
    source[0x0100] = 0x55;
    source[0x1_0100] = 0x66;
    let source_digest: [u8; 32] = Sha256::digest(&source).into();
    let save_key = [0xABu8; 32];

    let mut sys = boot_synth(
        &base,
        SynthOpts {
            pack: BsxPackInput::FlashType1 {
                source: &source,
                durable: Some(BsxDurableFlash {
                    save_key,
                    initial_bytes: None,
                }),
            },
            ..SynthOpts::default()
        },
    )
    .unwrap();
    expose_pack_hirom(&mut sys);

    // Program byte 0x21 and export durable flash image.
    sys.with_machine(|m| m.write(0x40_0000, 0x40, 0, false));
    sys.with_machine(|m| m.write(0x40_0021, 0x33, 0, false));
    let durable = sys.snes_bsx_flash_writable().unwrap().to_vec();
    assert_eq!(durable.len(), BSX_FLASH_BYTES);

    // Reopen durable flash via BsxDurableFlash AND via snes_bsx_import_flash; source digest stays intact.
    let mut reopened = boot_synth(
        &base,
        SynthOpts {
            pack: BsxPackInput::FlashType1 {
                source: &source,
                durable: Some(BsxDurableFlash {
                    save_key,
                    initial_bytes: None,
                }),
            },
            ..SynthOpts::default()
        },
    )
    .unwrap();
    reopened.snes_bsx_import_flash(&durable).unwrap();
    assert_eq!(
        reopened
            .snes_bsx_boot_identity()
            .unwrap()
            .pack_source_sha256,
        source_digest
    );
    assert_eq!(reopened.snes_bsx_flash().unwrap()[0x0021], 0x33);

    // Mismatched erase, block-0 erase, and chip erase.
    sys.with_machine(|m| {
        m.write(0x40_0000, 0x20, 0, false);
        m.write(0x40_0000, 0x55, 0, false);
        assert_eq!((m.read(0x40_0100), m.read(0x41_0100)), (0x55, 0x66));
        m.write(0x40_0000, 0x20, 0, false);
        m.write(0x40_0000, 0xD0, 0, false);
        assert_eq!((m.read(0x40_0100), m.read(0x41_0100)), (0xFF, 0x66));
    });
    assert!(
        sys.snes_bsx_flash().unwrap()[..BSX_FLASH_BLOCK_BYTES]
            .iter()
            .all(|&b| b == 0xFF)
    );
    sys.with_machine(|m| m.write(0x40_0000, 0xA7, 0, false));
    sys.with_machine(|m| m.write(0x40_0000, 0xD0, 0, false));
    assert_eq!(sys.with_machine(|m| m.read(0x41_0100)), 0xFF);
}

#[test]
fn bsx_empty_erased_and_mask_rom_packs() {
    let base = snes_bsx_synthetic_base_rom(&[0xDB], 0x8000, 0xA3);

    let mut empty = boot_synth(&base, SynthOpts::default()).unwrap();
    expose_pack_hirom(&mut empty);
    empty.with_machine(|m| m.state.mdr = 0x7E);
    assert_eq!(empty.with_machine(|m| m.read(0x40_0000)), 0x7E);
    assert!(empty.snes_bsx_flash().is_none());

    let mut erased = boot_synth(
        &base,
        SynthOpts {
            pack: BsxPackInput::ErasedFlash { durable: None },
            ..SynthOpts::default()
        },
    )
    .unwrap();
    expose_pack_hirom(&mut erased);
    erased.with_machine(|m| m.state.mdr = 0x12);
    assert_eq!(erased.with_machine(|m| m.read(0x40_0000)), 0xFF);

    let mut mask_rom = vec![0x11u8; 0x1_0000];
    mask_rom[0x0020] = 0x42;
    let mut mask_sys = boot_synth(
        &base,
        SynthOpts {
            pack: BsxPackInput::MaskRom(&mask_rom),
            ..SynthOpts::default()
        },
    )
    .unwrap();
    assert_eq!(
        mask_sys.snes_bsx_boot_identity().unwrap().pack_kind,
        BsxPackKind::MaskRom
    );
    assert!(mask_sys.snes_bsx_flash_writable().is_none());
    expose_pack_hirom(&mut mask_sys);
    for cmd in [0x70u8, 0x75, 0xA7, 0xD0] {
        mask_sys.with_machine(|m| m.write(0x40_0000, cmd, 0, false));
    }
    assert_eq!(mask_sys.with_machine(|m| m.read(0x40_0020)), 0x42);
    assert_eq!(mask_sys.with_machine(|m| m.read(0x41_0020)), 0x42);
}

#[test]
fn bsx_receiver_expansion_port_shared_regs_and_absent_channel() {
    let base = snes_bsx_synthetic_base_rom(&[0xDB], 0x8000, 0xA4);

    // SNN-CPU-01 omits the 28-pin expansion port and rejects receiver attachment.
    assert_eq!(
        boot_synth(
            &base,
            SynthOpts {
                board: Board::NtscJr213,
                receiver: true,
                ..SynthOpts::default()
            },
        )
        .err(),
        Some(BootError::Bsx(BsxBootError::ExpansionPortUnavailable(
            Board::NtscJr213
        )))
    );
    assert!(
        boot_synth(
            &base,
            SynthOpts {
                board: Board::NtscJr213,
                receiver: false,
                ..SynthOpts::default()
            },
        )
        .is_ok()
    );

    let mut sys = boot_synth(
        &base,
        SynthOpts {
            receiver: true,
            ..SynthOpts::default()
        },
    )
    .unwrap();
    sys.with_machine(|m| {
        assert_eq!(
            [
                m.read(0x2194),
                m.read(0x2195),
                m.read(0x2196),
                m.read(0x2197),
                m.read(0x2198),
                m.read(0x2199),
                m.read(0x219A),
            ],
            [0x00, 0x00, 0x10, 0xFF, 0x80, 0x01, 0x10]
        );
        m.write(0x2197, 0x3A, 0, false);
        assert_eq!(m.read(0x2197), 0x3A);
        m.state.mdr = 0x5C;
        assert_eq!(m.read(0x219B), 0x5C);
        m.write(0x2180, 0xE7, 0, false);
        assert_eq!(m.peek(0x7E_0000), 0xE7);
        assert_eq!(
            [
                m.read(0x218A),
                m.read(0x218B),
                m.read(0x218C),
                m.read(0x2190),
                m.read(0x2191),
                m.read(0x2192),
            ],
            [0; 6]
        );

        // Stream 2: absent nonzero channel $0123 and $2194 D0 read-clear.
        m.write(0x218E, 0x23, 0, false);
        m.write(0x218F, 0x01, 0, false);
        assert_eq!((m.read(0x218E), m.read(0x218F)), (0x23, 0x01));
        m.write(0x2191, 0x01, 0, false);
        m.write(0x2192, 0x01, 0, false);
        assert_eq!(
            (m.read(0x2190), m.read(0x2191), m.read(0x2193)),
            (0, 0x0F, 0x0F)
        );
        assert_eq!(m.read(0x2193), 0x0F);
        m.write(0x2194, 0x01, 0, false);
        assert_eq!(
            (m.read(0x2193), m.read(0x2193), m.read(0x2192)),
            (0x0F, 0, 0)
        );
    });
}

#[test]
fn bsx_receiver_clock_rollover_and_mid_reply_restore() {
    let base = snes_bsx_synthetic_base_rom(&[0xDB], 0x8000, 0xA4);
    let rollover = date(2000, 2, 28, 23, 59, 59);
    let mut sys = boot_synth(
        &base,
        SynthOpts {
            receiver: true,
            now: rollover,
            ..SynthOpts::default()
        },
    )
    .unwrap();

    // Stream 1: channel 0 clock reply after exact receiver tick and mid-reply snapshot.
    sys.with_machine(|m| {
        m.write(0x218B, 0x01, 0, false);
        m.write(0x218C, 0x01, 0, false);
        assert_eq!(m.read(0x218A), 0x00);
    });
    let tick = snes_bsx_receiver_tick_cycles(Board::Ntsc3Chip213);
    assert_eq!(
        (tick, snes_bsx_receiver_tick_cycles(Board::Pal3Chip213)),
        (21_477, 21_281)
    );

    run_to(&mut sys, tick - 1);
    assert_eq!(sys.with_machine(|m| m.read(0x218A)), 0x00);
    run_to(&mut sys, tick);
    assert_eq!(sys.with_machine(|m| m.read(0x218A)), 0x01);
    assert_eq!(sys.with_machine(|m| m.read(0x218B)), 0x90);
    assert_eq!(sys.with_machine(|m| m.read(0x218A)), 0x00);

    let mut first = [0u8; 11];
    for byte in &mut first {
        *byte = sys.with_machine(|m| m.read(0x218C));
    }
    let mut slot = sys.slot();
    sys.save(&mut slot).unwrap();
    let mut direct_tail = [0u8; 11];
    for byte in &mut direct_tail {
        *byte = sys.with_machine(|m| m.read(0x218C));
    }
    sys.load(&mut slot).unwrap();
    let mut restored_tail = [0u8; 11];
    for byte in &mut restored_tail {
        *byte = sys.with_machine(|m| m.read(0x218C));
    }
    assert_eq!(direct_tail, restored_tail);

    let mut packet = [0u8; 22];
    packet[..11].copy_from_slice(&first);
    packet[11..].copy_from_slice(&direct_tail);
    assert_eq!(packet, snes_bsx_format_clock_packet(rollover, tick, false));
    assert_eq!(&packet[..10], &[0, 0, 0, 0, 0x10, 1, 1, 0, 0, 0]);
    assert_eq!(&packet[10..18], &[59, 59, 23, 2, 28, 2, 0xD0, 0x07]);
    assert_eq!(&packet[18..22], &[0; 4]);

    let leap_day = snes_bsx_format_clock_packet(rollover, 21_477_273, false);
    assert_eq!(&leap_day[10..18], &[0, 0, 0, 3, 29, 2, 0xD0, 0x07]);
    let march_1 = CivilTime::new(rollover.seconds() + 86_401).unwrap();
    assert_eq!(
        &snes_bsx_format_clock_packet(march_1, 0, false)[10..18],
        &[0, 0, 0, 4, 1, 3, 0xD0, 0x07]
    );
}

#[test]
fn bsx_irregular_cuts_match_uninterrupted_execution() {
    // 65C816 program: write Town SRAM, enable stream 1 ch 0, poll $218A until nonzero,
    // read prefix ($218B) into $0100, read 22 data bytes ($218C) into $0101..$0116, STP.
    let prog = [
        0xA9, 0x33, 0x8F, 0x00, 0x50, 0x10, // STA $105000 (Town SRAM)
        0xA9, 0x01, 0x8D, 0x8B, 0x21, // STA $218B (prefix latch)
        0x8D, 0x8C, 0x21, // STA $218C (data latch)
        0xAD, 0x8A, 0x21, // poll: LDA $218A
        0xF0, 0xFB, // BEQ poll (-5)
        0xAD, 0x8B, 0x21, // LDA $218B (prefix $90)
        0x8D, 0x00, 0x01, // STA $0100
        0xA2, 0x00, // LDX #$00
        0xAD, 0x8C, 0x21, // loop: LDA $218C
        0x9D, 0x01, 0x01, // STA $0101,X
        0xE8, // INX
        0xE0, 0x16, // CPX #22
        0xD0, 0xF5, // BNE loop (-11)
        0xDB, // STP
    ];
    let base = snes_bsx_synthetic_base_rom(&prog, 0x8000, 0xA6);
    let make = || {
        boot_synth(
            &base,
            SynthOpts {
                receiver: true,
                now: fixed_date(),
                ..SynthOpts::default()
            },
        )
        .unwrap()
    };

    let mut uninterrupted = make();
    run_to(&mut uninterrupted, 40_000);

    let mut cut_run = make();
    for cut in [
        Time::snes_master(137),
        Time::snes_apu(500),
        Time::snes_master(21_476),
        Time::snes_master(21_477),
        Time::snes_master(22_000),
        Time::snes_master(40_000),
    ] {
        assert_eq!(
            cut_run.run_snes(cut, DebugRequest::default(), &mut ()),
            StopOutcome::Reached(cut)
        );
        if cut == Time::snes_master(22_000) {
            let mut scratch = cut_run.state_scratch();
            let mut pos = vec![0u8; cut_run.snes_positional_len()];
            cut_run
                .save_snes_positional(&mut pos, &mut scratch)
                .unwrap();
            cut_run.load_snes_positional(&pos, &mut scratch).unwrap();
        }
    }

    assert_eq!(
        uninterrupted.snes_memory(Memory::Wram)[0x0100..0x0117],
        cut_run.snes_memory(Memory::Wram)[0x0100..0x0117]
    );
    assert_eq!(uninterrupted.snes_memory(Memory::Wram)[0x0100], 0x90);
    assert_eq!(
        &uninterrupted.snes_memory(Memory::Wram)[0x0101..0x0117],
        &snes_bsx_format_clock_packet(fixed_date(), 22_000, false)
    );
    assert_eq!(uninterrupted.snes_bsx_town_sram().unwrap()[0], 0x33);
    assert_eq!(uninterrupted.snes_bsx_scalars(), cut_run.snes_bsx_scalars());
    for reset_at in [None, Some(25_001), Some(39_375)] {
        super::assert_play_matches_reference(make, reset_at);
    }
}

#[test]
fn bsx_firmware_admission_and_composition_guards() {
    assert_eq!(
        slot_media_role(Some("bs")),
        Some(SlotMediaRole::BsxMemoryPack)
    );
    assert_eq!(
        System::snes_boot(
            Board::Ntsc3Chip213,
            Mapper::Bsx {
                receiver: true,
                direct: false,
            },
            vec![0; 0x8000].into_boxed_slice(),
            BSX_TOWN_SRAM_BYTES,
            PowerOnPolicy::Zeroed,
            INSTANCE,
        )
        .err(),
        Some(BootError::Bsx(BsxBootError::CompositionRequired))
    );

    assert!(matches!(
        snes_bsx_admit_stock_base_rom(BsxBaseRomInput::Missing),
        Err(BsxBaseRomError::MissingFirmware {
            role_id: BSX_BASE_JP_REV1_ROLE_ID,
            expected_bytes: 1_048_576,
            ..
        })
    ));
    assert_eq!(
        snes_bsx_admit_stock_base_rom(BsxBaseRomInput::Image {
            role_id: "snes-sufami-turbo-jp",
            bytes: &[0; 16],
        }),
        Err(BsxBaseRomError::WrongRole {
            expected_role: BSX_BASE_JP_REV1_ROLE_ID,
            actual_role: "snes-sufami-turbo-jp",
        })
    );
    assert_eq!(
        snes_bsx_admit_stock_base_rom(BsxBaseRomInput::Image {
            role_id: BSX_BASE_JP_REV1_ROLE_ID,
            bytes: &vec![0; 0x8000],
        }),
        Err(BsxBaseRomError::LengthMismatch {
            role_id: BSX_BASE_JP_REV1_ROLE_ID,
            expected: BSX_BASE_JP_REV1.bytes,
            actual: 0x8000,
        })
    );
    let wrong_1m = vec![0u8; BSX_BASE_JP_REV1.bytes];
    assert!(matches!(
        snes_bsx_admit_stock_base_rom(BsxBaseRomInput::Image {
            role_id: BSX_BASE_JP_REV1_ROLE_ID,
            bytes: &wrong_1m,
        }),
        Err(BsxBaseRomError::DigestMismatch {
            role_id: BSX_BASE_JP_REV1_ROLE_ID,
            ..
        })
    ));
}

#[test]
fn bsx_boot_selection_flags_and_broadcast_catalog() {
    let base_prog = [
        0xA9, 0x5A, 0x8D, 0x00, 0x01, // LDA #$5A; STA $0100
        0xA9, 0x00, 0x8F, 0x00, 0x50, 0x09, // STA $095000 (clear hole)
        0x8F, 0x00, 0x50, 0x0E, // STA $0E5000 (commit)
        0xAF, 0xD9, 0xFF, 0x40, // LDA $40FFD9
        0x8D, 0x10, 0x01, // STA $0110
        0xDB, // STP
    ];
    let base = snes_bsx_synthetic_base_rom(&base_prog, 0x8000, 0xA5);
    let flash_pack = make_synth_pack(BsxPackMapMode::HiRom, BsxExecutionTarget::Flash, true, true);
    let psram_pack = make_synth_pack(
        BsxPackMapMode::LoRom,
        BsxExecutionTarget::Psram,
        false,
        true,
    );

    let hdr_flash = parse_bsx_pack_header(&flash_pack, BsxPackMapMode::HiRom).unwrap();
    assert_eq!(hdr_flash.execution_target, BsxExecutionTarget::Flash);
    assert!(hdr_flash.mute_soundlink && hdr_flash.skip_intro && hdr_flash.valid_checksum());
    assert_eq!(
        (hdr_flash.download_month(), hdr_flash.download_day()),
        (4, 23)
    );
    let hdr_psram = parse_bsx_pack_header(&psram_pack, BsxPackMapMode::LoRom).unwrap();
    assert_eq!(hdr_psram.execution_target, BsxExecutionTarget::Psram);

    let catalog = [BsxCatalogEntry {
        sha256: Sha256::digest(&flash_pack).into(),
        bytes: flash_pack.len(),
        status: BsxBroadcastStatus::RequiresBroadcast(BSX_REQ_ZELDA_AST),
    }];
    let mut town_sys = boot_synth(
        &base,
        SynthOpts {
            pack: BsxPackInput::FlashType1 {
                source: &flash_pack,
                durable: None,
            },
            receiver: true,
            catalog: &catalog,
            ..SynthOpts::default()
        },
    )
    .unwrap();
    assert_eq!(
        town_sys.snes_bsx_broadcast_status(),
        Some(BsxBroadcastStatus::RequiresBroadcast(BSX_REQ_ZELDA_AST))
    );
    assert!(
        town_sys
            .snes_bsx_broadcast_status()
            .unwrap()
            .requires_broadcast()
    );
    run_to(&mut town_sys, 2000);
    assert_eq!(town_sys.snes_memory(Memory::Wram)[0x0100], 0x5A);
    assert_eq!(
        town_sys.snes_memory(Memory::Wram)[0x0110],
        hdr_flash.execution_byte
    );
}

#[test]
fn bsx_direct_boot_identity_and_execution() {
    let base = snes_bsx_synthetic_base_rom(&[0xDB], 0x8000, 0xA5);
    let flash_pack = make_synth_pack(BsxPackMapMode::HiRom, BsxExecutionTarget::Flash, true, true);
    let psram_pack = make_synth_pack(
        BsxPackMapMode::LoRom,
        BsxExecutionTarget::Psram,
        false,
        true,
    );

    assert_eq!(
        boot_synth(
            &base,
            SynthOpts {
                pack: BsxPackInput::FlashType1 {
                    source: &flash_pack,
                    durable: None,
                },
                receiver: true,
                boot: BsxBootProfile::Direct(None),
                ..SynthOpts::default()
            },
        )
        .err(),
        Some(BootError::Bsx(BsxBootError::UndeclaredDirectEntry))
    );

    let town_sys = boot_synth(
        &base,
        SynthOpts {
            pack: BsxPackInput::FlashType1 {
                source: &flash_pack,
                durable: None,
            },
            receiver: true,
            ..SynthOpts::default()
        },
    )
    .unwrap();
    let mut direct_sys = boot_synth(
        &base,
        SynthOpts {
            pack: BsxPackInput::FlashType1 {
                source: &psram_pack,
                durable: None,
            },
            receiver: true,
            boot: BsxBootProfile::Direct(Some(BsxDirectEntry {
                map_mode: BsxPackMapMode::LoRom,
                reset_vector: 0x8000,
                execution_target: BsxExecutionTarget::Psram,
            })),
            ..SynthOpts::default()
        },
    )
    .unwrap();
    assert_eq!(
        direct_sys.snes_mapper(),
        Mapper::Bsx {
            receiver: true,
            direct: true,
        }
    );
    assert_ne!(
        direct_sys.snes_state_identity().0,
        town_sys.snes_state_identity().0
    );
    assert_eq!(
        direct_sys.snes_bsx_broadcast_status(),
        Some(BsxBroadcastStatus::Unknown)
    );
    run_to(&mut direct_sys, 2000);
    assert_eq!(direct_sys.snes_memory(Memory::Wram)[0x0120], 0x77);
}

#[test]
fn bsx_snapshot_identity_rejects_composition_changes() {
    let base = snes_bsx_synthetic_base_rom(&[0xDB], 0x8000, 0xA5);
    let flash_pack = make_synth_pack(BsxPackMapMode::HiRom, BsxExecutionTarget::Flash, true, true);
    let town_sys = boot_synth(
        &base,
        SynthOpts {
            pack: BsxPackInput::FlashType1 {
                source: &flash_pack,
                durable: None,
            },
            receiver: true,
            ..SynthOpts::default()
        },
    )
    .unwrap();

    let mut scratch = town_sys.state_scratch();
    let (size, entries) = town_sys.snes_file_requirements(&mut scratch).unwrap();
    let mut file = vec![0u8; size];
    let len = town_sys.save_snes_file(&mut file, &mut scratch).unwrap();
    for other_opts in [
        SynthOpts {
            pack: BsxPackInput::Empty,
            receiver: true,
            ..SynthOpts::default()
        },
        SynthOpts {
            pack: BsxPackInput::FlashType1 {
                source: &flash_pack,
                durable: None,
            },
            ..SynthOpts::default()
        },
    ] {
        let mut other = boot_synth(&base, other_opts).unwrap();
        let initial_cut = other.cut();
        assert!(
            other
                .load_snes_file(
                    &file[..len],
                    &mut other.state_scratch(),
                    &mut Directory::new(entries),
                )
                .is_err()
        );
        assert_eq!(other.cut(), initial_cut);
    }

    // Without the receiver a machine has no block for the date.
    let mut without = boot_synth(&base, SynthOpts::default()).unwrap();
    assert!(without.with_machine(|m| m.bsx.as_ref().unwrap().clock.is_none()));

    // The date of the start is no identity, and the state brings its own.
    let mut later = boot_synth(
        &base,
        SynthOpts {
            pack: BsxPackInput::FlashType1 {
                source: &flash_pack,
                durable: None,
            },
            receiver: true,
            now: date(1996, 1, 1, 0, 0, 0),
            ..SynthOpts::default()
        },
    )
    .unwrap();
    let start =
        |sys: &mut System<Snes>| sys.with_machine(|m| m.bsx.as_ref().unwrap().clock_start());
    assert_ne!(start(&mut later), fixed_date());
    later
        .load_snes_file(&file[..len], &mut scratch, &mut Directory::new(entries))
        .unwrap();
    assert_eq!(start(&mut later), fixed_date());
}

#[test]
fn the_player_changes_the_date_of_a_running_receiver() {
    let base = snes_bsx_synthetic_base_rom(&[0xDB], 0x8000, 0xA1);
    let boot = |receiver| {
        let opts = SynthOpts {
            receiver,
            ..SynthOpts::default()
        };
        boot_synth(&base, opts).unwrap()
    };
    let packet = |sys: &mut System<Snes>, now| {
        let start = sys.with_machine(|m| m.bsx.as_ref().unwrap().clock_start());
        snes_bsx_format_clock_packet(start, now, false)
    };
    let mut sys = boot(true);
    let date = date(2030, 5, 6, 7, 8, 9);
    let hour = 3_600 * 21_477_273;
    sys.with_machine(|m| {
        assert!(
            m.bsx
                .as_mut()
                .unwrap()
                .change_clock(ClockAct::Set(date), hour, false)
        );
    });
    assert_eq!(packet(&mut sys, hour)[10..18], [9, 8, 7, 2, 6, 5, 0xee, 7]);
    sys.snes_change_clock(ClockAct::Advance(60)).unwrap();
    assert_eq!(packet(&mut sys, hour)[10..13], [9, 9, 7]);
    sys.snes_change_clock(ClockAct::Advance(u64::MAX)).unwrap();
    assert_eq!(packet(&mut sys, hour)[10..18], [0; 8]);
    assert_eq!(
        boot(false).snes_change_clock(ClockAct::Advance(60)),
        Err(crate::SubmitError::Invalid)
    );
}
