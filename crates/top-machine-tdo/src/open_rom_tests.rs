// SPDX-License-Identifier: MPL-2.0
//! Tests of the project's open boot ROM (`firmware/tdo-open`, issue #905).
//!
//! The expected words are the resident contract of
//! `docs/specs/3do-open-firmware-boot.md` §5.4, §6 and §7, at the addresses the
//! image puts them. A change of the ROM source moves the pinned digest and
//! may move the pinned addresses below.

use alloc::{boxed::Box, format, string::String, sync::Arc, vec, vec::Vec};
use core::num::NonZeroU64;

use sha2::{Digest as _, Sha256};
use top_bus::av::SourceId;
use top_clio::VdlDmaControl;
use top_core::{
    CdMedia, CdSector, CdTrack, Frame, FrameSource, MediaFault, RunOutcome, SectorKind, System,
};
use top_madam::mctl;

use super::{
    DriveMotion, PREGAP_FRAMES, ROM_LEN, Tdo, TdoConfig, TdoDisc, TdoFirmware, TdoFirmwareClass,
    TdoProfile, frame_to_msf,
    prelude::*,
    tests::{run_to, tamper},
    video_tests::DotLog,
    xbus::SENSE_OK,
};

/// Address of the service table (spec §6).
const TABLE: u32 = 0x0000_0200;
/// `b` instruction at `from` to `to`.
const fn branch(from: u32, to: u32) -> u32 {
    0xEA00_0000 | ((to.wrapping_sub(from + 8) >> 2) & 0x00FF_FFFF)
}

fn power_on(firmware: TdoFirmware) -> System<Tdo> {
    System::<Tdo>::tdo_power_on(
        TdoConfig::stock(TdoProfile::Fz1Usa),
        firmware,
        NonZeroU64::MIN,
    )
    .unwrap()
}

fn boot() -> System<Tdo> {
    let mut system = power_on(TdoFirmware::topemu_open_rom());
    // Include the ARM's drawing time at reset ROM timing.
    let budget = system.tdo_timebase().ticks_per_second() / 8;
    run_to(&mut system, budget);
    system
}

#[test]
fn image_is_its_own_class_and_matches_the_pinned_digest() {
    let firmware = TdoFirmware::topemu_open_rom();
    assert_eq!(firmware.class(), TdoFirmwareClass::TopEmuOpenRom);
    assert_eq!(firmware.class() as u8, 3);
    assert_eq!(firmware.rom1().len(), ROM_LEN);
    assert_eq!(firmware.rom1_sha256(), top_tdo::open_rom::SHA256);
    let hash = Sha256::digest(firmware.rom1());
    assert_eq!(
        format!("{hash:x}"),
        include_str!("../../../firmware/tdo-open/sha256").trim()
    );
    let digest: [u8; 32] = hash.into();
    assert_eq!(digest, top_tdo::open_rom::SHA256);
    // Big-endian reset vector: a branch, condition "always".
    assert_eq!(firmware.rom1()[0], 0xEA);
    // Stock admission never accepts it, and the fixture class is not used.
    assert!(
        TdoFirmware::from_stock_bytes(TdoProfile::Fz1Usa, top_tdo::open_rom::image(), None)
            .is_err()
    );
    assert_ne!(firmware.class(), TdoFirmwareClass::OpenFirmware);
}

#[test]
fn cold_boot_installs_the_resident_service_table() {
    let system = boot();
    // Slots 0 to 5 and 7 to 10 are one branch each; slot 6 is the count.
    for slot in [0, 1, 2, 3, 4, 5, 7, 8, 9, 10] {
        let word = system.tdo_peek_word(TABLE + slot * 4);
        assert_eq!(word >> 24, 0xEA, "slot {slot} is not a branch: {word:08X}");
    }
    assert_eq!(system.tdo_peek_word(TABLE + 6 * 4), 11);
    // Slots 1 and 2 share one routine, as do 5 and 7 to 9.
    let target = |slot: u32| {
        let at = TABLE + slot * 4;
        let offset = (system.tdo_peek_word(at) & 0x00FF_FFFF) << 2;
        at + 8 + offset
    };
    assert_eq!(target(1), target(2));
    // Slot 4 answers "unknown tag" to everything: mvn r0, #0.
    assert_eq!(system.tdo_peek_word(target(4)), 0xE3E0_0000);
    // Slot 3 (spec §6) answers two tags in R0 and falls into slot 4's routine
    // for the others: tag 0x10001 gives 60, tag 0x30002 gives 0.
    let query = target(3);
    assert_eq!(query + 0x20, target(4));
    let expected = [
        0xE240_0801, // sub   r0, r0, #0x10000
        0xE350_0001, // cmp   r0, #1
        0x03A0_003C, // moveq r0, #60
        0x01A0_F00E, // moveq pc, lr
        0xE240_0802, // sub   r0, r0, #0x20000
        0xE350_0002, // cmp   r0, #2
        0x03A0_0000, // moveq r0, #0
        0x01A0_F00E, // moveq pc, lr
    ];
    for (word, at) in expected.into_iter().zip((query..).step_by(4)) {
        assert_eq!(system.tdo_peek_word(at), word, "slot 3 at {at:08X}");
    }
    assert_eq!(target(5), target(7));
    assert_eq!(target(8), target(9));
    // Slot 1 answers "valid": mov r0, #1 then mov pc, lr.
    assert_eq!(system.tdo_peek_word(target(1)), 0xE3A0_0001);
    assert_eq!(system.tdo_peek_word(target(1) + 4), 0xE1A0_F00E);
    // Slot 0 loads the permanent ROM entry from its adjacent literal.
    assert_eq!(system.tdo_peek_word(target(0)), 0xE51F_F004);
    assert_eq!(system.tdo_peek_word(target(0) + 4), WARM_DIPIR);
}

#[test]
fn cold_boot_sets_the_low_words_and_parks() {
    let system = boot();
    // No kernel yet; the ROM's record table is one terminator record.
    assert_eq!(system.tdo_peek_word(0x28), 0);
    let table = system.tdo_peek_word(0x2C);
    assert_eq!(table, 0x0000_0284);
    for word in 0..8 {
        assert_eq!(system.tdo_peek_word(table + word * 4), 0);
    }
    // Word 0x30 branches to the resident restart stub.
    assert_eq!(system.tdo_peek_word(0x30), branch(0x30, 0x0000_0274));
    assert_eq!(system.tdo_peek_word(0x38) & 1, 0);
    // Boot data: structure version 1 and a pointer to the label buffer.
    assert_eq!(system.tdo_peek_word(0x0000_02A4), 1);
    assert_eq!(system.tdo_peek_word(0x0000_02A8), 0x0000_02B0);
    // The resident part ends below the limit that fixed kernels impose.
    let registers = system.tdo_registers();
    assert_eq!(registers.r[13], STACK_TOP);
    assert!(registers.r[13] <= 0xD800);
    assert_status_screen(&system, BOOT_NO_DISC);
}

// Spec §8.3. Portfolio writes messages here before replacing the list.
const FRAME: u32 = 0x002C_0000;
const VDL: u32 = FRAME + 320 * 240 * 2;
const VIDEO_GATES: u32 = mctl::CLUT_DMA | mctl::VIDEO_DMA;

fn assert_display_list(system: &System<Tdo>) {
    assert_eq!(system.tdo_madam().vdl_head(), VDL);
    assert_eq!(system.tdo_peek_word(0x0340_0080), 0xC6);
    let pre = VdlDmaControl(system.tdo_peek_word(VDL));
    assert_eq!(pre.persistence(), 16);
    assert!(!pre.enabled(VdlDmaControl::BITMAP));
    let active = system.tdo_peek_word(VDL + 12);
    assert_eq!(active, VDL + (4 + 34) * 4);
    let dma = VdlDmaControl(system.tdo_peek_word(active));
    assert_eq!(dma.persistence(), 240);
    assert_eq!(dma.modulo_words(), Some(320));
    assert!(dma.enabled(VdlDmaControl::BITMAP));
    assert!(dma.enabled(VdlDmaControl::LOAD_CURRENT));
    assert!(dma.enabled(VdlDmaControl::LOAD_PREVIOUS));
    assert_eq!(system.tdo_peek_word(active + 4), FRAME);
    assert_eq!(system.tdo_peek_word(active + 8), FRAME);
    let end = system.tdo_peek_word(active + 12);
    assert_eq!(end, active + (4 + 2) * 4);
    let blank = VdlDmaControl(system.tdo_peek_word(end));
    assert_eq!(blank.persistence(), 0);
    assert!(!blank.enabled(VdlDmaControl::BITMAP));
    assert_eq!(system.tdo_peek_word(end + 12), end);
}

fn assert_display_handoff(system: &System<Tdo>) {
    assert_display_list(system);
    assert_eq!(system.tdo_madam().mctl() & VIDEO_GATES, 0);
    assert!(
        (FRAME..VDL)
            .step_by(4)
            .all(|a| system.tdo_peek_word(a) == 0)
    );
}

#[test]
fn cold_boot_clears_only_the_message_buffer_and_installs_the_list() {
    let blocks = make_boot_disc_blocks((24, 225), true, b"DISPLAY", None);
    let mut system = power_on_with_disc(single_track_disc(&blocks, true));
    // Dirty the entire region including one guard word on each side.
    let dirty = vec![0xA5; 4 + 320 * 240 * 2 + 50 * 4 + 4];
    assert!(system.tdo_write_host_ram(FRAME - 4, &dirty));
    let budget = system.tdo_timebase().ticks_per_second();
    run_to(&mut system, budget);
    assert_entered(&system, RELOCATABLE, 0x101, BOOT_DATA);
    assert_eq!(system.tdo_peek_word(FRAME - 4), 0xA5A5_A5A5);
    assert_eq!(system.tdo_peek_word(VDL + 50 * 4), 0xA5A5_A5A5);
}

#[test]
fn kernel_can_enable_video_and_draw_to_both_ends_of_the_frame() {
    let mut system = boot_system(system_image((24, 225), true));
    assert_display_handoff(&system);
    // Packed even/odd lines, first and last column of the outer row pairs.
    assert!(system.tdo_write_host_ram(FRAME, &0x7C00_03E0_u32.to_be_bytes()));
    // The last pixel uses pen 16 on all three channels, verifying that
    // the palette replicates high bits even away from the endpoints.
    assert!(system.tdo_write_host_ram(VDL - 4, &0x001F_4210_u32.to_be_bytes()));
    // As at kernel startup, change only the gates, leaving the ROM's head.
    tamper(&mut system, |m| m.bus.madam.write_word(8, VIDEO_GATES));
    let edge = system.next_tdo_field_cut().edge;
    run_to(&mut system, edge);
    let mut slot = system.slot();
    // CLIO note 11 models the forced transfer at line 5, one line earlier
    // than the hardware. Both parities must restart at the same row.
    for _ in 0..2 {
        let field = system.tdo_field();
        let mut dots = DotLog::default();
        assert_eq!(
            system.run_tdo_field(field, &mut slot, &mut dots),
            RunOutcome::Reached(field.target)
        );
        let lit: Vec<_> = dots
            .0
            .iter()
            .filter_map(|&(line, _, code)| {
                let rgb = code.rgb_components(SourceId::TdoClio)?;
                (rgb != [0; 3]).then_some((line, rgb))
            })
            .take(9)
            .collect();
        assert_eq!(
            lit,
            [
                (21, [255, 0, 0]),
                (21, [255, 0, 0]),
                (22, [0, 255, 0]),
                (22, [0, 255, 0]),
                (259, [0, 0, 255]),
                (259, [0, 0, 255]),
                (260, [132, 132, 132]),
                (260, [132, 132, 132]),
            ]
        );
    }
}

// Cold refusal contract (spec §3.4). Both missing components use reason 5.
const BOOT_NO_DISC: (u32, &str) = (1, "INSERT A 3DO DISC");
const BOOT_NOT_3DO_DISC: (u32, &str) = (2, "NOT A 3DO DISC");
const BOOT_BAD_LABEL: (u32, &str) = (3, "VOLUME LABEL ERROR");
const BOOT_BAD_TABLE: (u32, &str) = (4, "BOOT TABLE ERROR");
const BOOT_MISSING_OS: (u32, &str) = (5, "MISSING DISC OS");
const BOOT_MISSING_HELPER: (u32, &str) = (5, "MISSING HELPER CODE");
const BOOT_BAD_COMP: (u32, &str) = (6, "COMPONENT ERROR");
const BOOT_LOAD_FAILED: (u32, &str) = (7, "SYSTEM LOAD FAILED");

// Check the complete packed buffer, including the spaces and black margins.
// Only the lettering comes from the ROM. Derive placement from the expected
// text independently of the caption records and the ARM's drawing loop.
fn assert_status_screen(system: &System<Tdo>, (reason, message): (u32, &str)) {
    let regs = system.tdo_registers();
    let park = rom_address(PARK);
    assert!((park..=park + 8).contains(&regs.r[15]), "{message}");
    assert_eq!(regs.r[0], reason, "{message}");
    assert_display_list(system);
    assert_eq!(system.tdo_madam().mctl() & VIDEO_GATES, VIDEO_GATES);

    let mut expected = vec![0_u32; 320 * 120];
    for (text, top, scale, ink) in [
        ("TOPEMU", 52, 4, 0x1F9F_1F9F),
        (message, 114, 2, 0x7FFF_7FFF),
        ("RESET TO TRY AGAIN", 164, 2, 0x5298_5298),
    ] {
        let left = (320 - (text.len() * 6 - 1) * scale) / 2;
        for (index, letter) in text.bytes().enumerate() {
            let glyph = match letter {
                b' ' => continue,
                b'3' => 0,
                b'A'..=b'Z' => usize::from(letter - b'A' + 1),
                _ => panic!("unsupported character in {text}"),
            };
            let x = left + index * 6 * scale;
            for y in 0..7 * scale / 2 {
                let bits = system.tdo_peek_byte(rom_address(GLYPHS + glyph * 8 + y * 2 / scale));
                assert!((1..32).contains(&bits), "empty or invalid row in {text}");
                let offset = (top / 2 + y) * 320 + x;
                for column in 0..5 * scale {
                    if bits & (16 >> (column / scale)) != 0 {
                        expected[offset + column] = ink;
                    }
                }
            }
        }
    }
    for (addr, word) in (FRAME..VDL).step_by(4).zip(expected) {
        assert_eq!(system.tdo_peek_word(addr), word, "{message} at {addr:08X}");
    }
}

#[test]
fn insert_disc_screen_scans_out_on_both_fields_without_kernel_assistance() {
    let mut system = power_on(TdoFirmware::topemu_open_rom());
    tamper(&mut system, |m| {
        m.bus.madam.write_word(8, mctl::FENCE_LAYOUT);
    });
    let dirty = vec![0xA5; 4 + 320 * 240 * 2 + 50 * 4 + 4];
    assert!(system.tdo_write_host_ram(FRAME - 4, &dirty));
    let budget = system.tdo_timebase().ticks_per_second() / 8;
    run_to(&mut system, budget);
    assert_status_screen(&system, BOOT_NO_DISC);
    assert_eq!(system.tdo_madam().mctl(), mctl::FENCE_LAYOUT | VIDEO_GATES);
    assert_eq!(system.tdo_peek_word(FRAME - 4), 0xA5A5_A5A5);
    assert_eq!(system.tdo_peek_word(VDL + 50 * 4), 0xA5A5_A5A5);

    let edge = system.next_tdo_field_cut().edge;
    run_to(&mut system, edge);
    let mut slot = system.slot();
    for _ in 0..2 {
        let field = system.tdo_field();
        let mut dots = DotLog::default();
        assert_eq!(
            system.run_tdo_field(field, &mut slot, &mut dots),
            RunOutcome::Reached(field.target)
        );
        // The active buffer starts at line 21. Every row of each caption
        // must light up in its own colour, with only black between them.
        let mut rows = [false; 240];
        for (line, _, code) in dots.0 {
            let Some(rgb) = code.rgb_components(SourceId::TdoClio) else {
                continue;
            };
            if rgb != [0; 3] {
                let expected = match line {
                    73..=100 => [57, 231, 255],
                    135..=148 => [255; 3],
                    185..=198 => [165, 165, 198],
                    _ => panic!("unexpected lit line {line}"),
                };
                assert_eq!(rgb, expected, "line {line}");
                rows[usize::from(line - 21)] = true;
            }
        }
        assert_eq!(rows.into_iter().filter(|&lit| lit).count(), 28 + 14 + 14);
    }
}

// --- Direct loader and kernel-entry fixtures on synthetic components ------
//
// Alongside the end-to-end synthetic disc boot tests below, these isolated
// fixtures patch a copy of the image so the refusal branch (reached with no
// disc mounted) jumps to a stub that invokes `load_system` directly with
// components in unused ROM space. That keeps edge-case placement and module
// checks fast and decoupled from CD timing. The patched image is a fixture
// (class `OpenFirmware`), never the project ROM.

/// Labels in `boot.s`. They move with the ROM source.
const REFUSAL: usize = 0xA00;
const SHOW_STATUS: usize = 0x1B84;
const PARK: usize = 0x1BC4;
const GLYPHS: usize = 0x1DA8;
const LOAD_SYSTEM: u32 = 0x0300_0A78;
const WARM_DIPIR: u32 = 0x0300_19A8;
const ROM_BASE: u32 = 0x0300_0000;
const STUB: usize = 0x4_0000;
const OS_COMPONENT: usize = 0x8_0000;
const HELPER_COMPONENT: usize = 0xC_0000;
/// Stored size of every synthetic file: two headers and one marker word.
const FILE_LEN: u32 = 0x104;
const FILE_BYTES: usize = 0x104;
const KERNEL_IMAGE: usize = OS_COMPONENT + 16;
const OPERATOR_IMAGE: usize = KERNEL_IMAGE + FILE_BYTES + 8;
const FILESYSTEM_IMAGE: usize = OPERATOR_IMAGE + FILE_BYTES + 8;
const NAME: usize = 0xC0;
/// Memory size of every synthetic file: read-only 0x200, zero-initialised 0x100.
const FILE_MEM: u32 = 0x300;
const SPIN: u32 = 0xEAFF_FFFE;

/// Guest address of a ROM offset.
fn rom_address(offset: usize) -> u32 {
    ROM_BASE + u32::try_from(offset).unwrap()
}

fn put(rom: &mut [u8], offset: usize, word: u32) {
    rom[offset..offset + 4].copy_from_slice(&word.to_be_bytes());
}

/// Writes one file of a component list at `offset` and returns the offset
/// after it. The image spins at its first word, as a kernel stand-in.
fn put_file(
    rom: &mut [u8],
    offset: usize,
    address: u32,
    relocatable: bool,
    version: (u8, u8),
    stack: u32,
    marker: u32,
) -> usize {
    put(rom, offset, address);
    put(rom, offset + 4, FILE_LEN);
    let image = offset + 8;
    put(rom, image, SPIN);
    put(
        rom,
        image + 0x04,
        if relocatable {
            0xEB00_0000
        } else {
            0xE1A0_0000
        },
    );
    put(rom, image + 0x14, 0x200);
    put(rom, image + 0x18, 0);
    put(rom, image + 0x20, 0x100);
    put(rom, image + 0x28, address);
    rom[image + 0x94] = version.0;
    rom[image + 0x95] = version.1;
    put(rom, image + 0xA8, stack);
    put(rom, image + 0x100, marker);
    image + FILE_BYTES
}

/// Addresses stored in front of the files, in the order helper code, kernel,
/// operator, filesystem: the two layouts of spec §4.3.
const FIXED: [u32; 4] = [0x0001_E000, 0x0001_0000, 0x0002_0000, 0x0002_8000];
const RELOCATABLE: [u32; 4] = [0x0001_4000, 0x0001_8000, 0x0002_8000, 0x0003_8000];
const MARKERS: [u32; 4] = [0x4845_4C50, 0x4B45_524E, 0x4F50_4552, 0x4653_5953];

fn system_image(version: (u8, u8), relocatable: bool) -> Box<[u8]> {
    let stored = if relocatable { RELOCATABLE } else { FIXED };
    let mut rom = top_tdo::open_rom::image();
    // Component 0x07: header, three files, terminator, signature trailer.
    let mut at = OS_COMPONENT + 8;
    at = put_file(&mut rom, at, stored[1], relocatable, version, 0, MARKERS[1]);
    at = put_file(
        &mut rom,
        at,
        stored[2],
        relocatable,
        version,
        0x1000,
        MARKERS[2],
    );
    at = put_file(&mut rom, at, stored[3], relocatable, version, 0, MARKERS[3]);
    if relocatable {
        rom[OPERATOR_IMAGE + NAME..][..8].copy_from_slice(b"oPeRaToR");
        rom[FILESYSTEM_IMAGE + NAME..][..10].copy_from_slice(b"FILESYSTEM");
    }
    let os_len = u32::try_from(at + 4 + 64 - OS_COMPONENT).unwrap();
    // Component 0x10: header, one file, terminator, signature trailer.
    let at = put_file(
        &mut rom,
        HELPER_COMPONENT + 8,
        stored[0],
        relocatable,
        version,
        0,
        MARKERS[0],
    );
    let helper_len = u32::try_from(at + 4 + 64 - HELPER_COMPONENT).unwrap();
    // Five literal loads and a call. A rejected load returns to the spin
    // with its error in R0. Successful loads never return.
    for (index, word) in [
        0xE59F_0014,
        0xE59F_1014,
        0xE59F_2014,
        0xE59F_3014,
        0xE59F_4014,
        branch(rom_address(STUB + 20), LOAD_SYSTEM) | (1 << 24),
        SPIN,
        rom_address(OS_COMPONENT),
        os_len,
        rom_address(HELPER_COMPONENT),
        helper_len,
        rom_address(OS_COMPONENT),
    ]
    .into_iter()
    .enumerate()
    {
        put(&mut rom, STUB + index * 4, word);
    }
    assert_eq!(
        u32::from_be_bytes(rom[REFUSAL..REFUSAL + 4].try_into().unwrap()),
        branch(rom_address(REFUSAL), rom_address(SHOW_STATUS)),
        "REFUSAL no longer branches to show_status"
    );
    put(
        &mut rom,
        REFUSAL,
        branch(rom_address(REFUSAL), rom_address(STUB)),
    );
    rom
}

fn boot_system(rom: Box<[u8]>) -> System<Tdo> {
    let mut system = power_on(TdoFirmware::synthetic(rom, None).unwrap());
    // Clearing the memory takes more than a quarter of a second.
    let budget = system.tdo_timebase().ticks_per_second();
    run_to(&mut system, budget);
    system
}

fn assert_rejected(rom: Box<[u8]>, case: &str) {
    let mut system = power_on(TdoFirmware::synthetic(rom, None).unwrap());
    // Include the gaps and all destinations, even when a test moves one.
    let untouched = vec![0xA5; 0x3_0000];
    assert!(system.tdo_write_host_ram(0x1_0000, &untouched));
    let budget = system.tdo_timebase().ticks_per_second() / 40;
    run_to(&mut system, budget);
    let regs = system.tdo_registers();
    let returned = rom_address(STUB + 24);
    assert!((returned..=returned + 8).contains(&regs.r[15]), "{case}");
    assert_eq!(regs.r[0], 1, "{case}");
    assert_eq!(regs.r[13], STACK_TOP, "{case}");
    assert_eq!(system.tdo_peek_word(0x28), 0, "{case}");
    assert_eq!(system.tdo_peek_word(OS_VERSION), 0, "{case}");
    assert_eq!(system.tdo_peek_word(DISC_DIGEST), 0, "{case}");
    assert!(system.tdo_dram()[0x1_0000..0x4_0000] == untouched, "{case}");
}

#[test]
fn relocatable_system_requires_both_exact_module_names_before_copy() {
    for (offset, byte, case) in [
        (OPERATOR_IMAGE + NAME, 0, "missing operator"),
        (OPERATOR_IMAGE + NAME + 7, b'X', "wrong operator"),
        (OPERATOR_IMAGE + NAME + 8, b' ', "operator suffix"),
        (FILESYSTEM_IMAGE + NAME + 9, 0, "short filesystem"),
        (FILESYSTEM_IMAGE + NAME + 10, b'X', "filesystem suffix"),
    ] {
        let mut rom = system_image((24, 225), true);
        rom[offset] = byte;
        assert_rejected(rom, case);
    }
}

#[test]
fn relocation_word_controls_the_name_check() {
    // A BL with a nonzero displacement still requires the names even if
    // the version suggests a fixed kernel. Neither B nor NV BL is valid.
    let mut rom = system_image((20, 20), true);
    put(&mut rom, KERNEL_IMAGE + 4, 0xEB00_0123);
    rom[OPERATOR_IMAGE + NAME] = 0;
    assert_rejected(rom, "BL without names");
    for (word, case) in [
        (0xEA00_0123, "branch without link"),
        (0xFB00_0123, "never executed"),
    ] {
        let mut rom = system_image((24, 225), true);
        put(&mut rom, KERNEL_IMAGE + 4, word);
        assert_rejected(rom, case);
    }
}

#[test]
fn relocatable_helper_must_stay_in_reserved_memory() {
    let mut rom = system_image((24, 225), true);
    // Clear of all images and stacks, but the kernel frees this page.
    put(&mut rom, HELPER_COMPONENT + 8, 0x3_C000);
    assert_rejected(rom, "helper above filesystem");

    // Non-zero word in the helper component's terminator position (spec §4.1).
    let mut unterminated = system_image((24, 225), true);
    put(&mut unterminated, HELPER_COMPONENT + 8 + 8 + FILE_BYTES, 1);
    assert_rejected(unterminated, "unterminated helper component");
}

#[test]
fn relocatable_modules_must_be_reachable_by_forward_page_search() {
    for (offset, word, case) in [
        (OPERATOR_IMAGE - 8, 0x2_8004, "off-page operator"),
        (FILESYSTEM_IMAGE - 8, 0x3_8004, "off-page filesystem"),
        (OPERATOR_IMAGE - 8, 0x1_0000, "operator below kernel"),
        (FILESYSTEM_IMAGE - 8, 0x2_0000, "filesystem below operator"),
        (OPERATOR_IMAGE + 0xA8, 0x1_0001 - FILE_MEM, "stack overrun"),
        (OPERATOR_IMAGE + 0xA8, u32::MAX, "stack size wrap"),
    ] {
        let mut rom = system_image((23, 10), true);
        put(&mut rom, offset, word);
        assert_rejected(rom, case);
    }
}

/// Checks that the four files were copied to `placed`, the address stored in
/// front of each (spec §4.3), and that the kernel
/// stand-in runs with the registers of spec §5.1.
fn assert_entered(system: &System<Tdo>, placed: [u32; 4], form: u32, pointer: u32) {
    assert_display_handoff(system);
    for (dest, marker) in placed.into_iter().zip(MARKERS) {
        assert_eq!(system.tdo_peek_word(dest), SPIN, "file at {dest:08X}");
        assert_eq!(system.tdo_peek_word(dest + 0x100), marker);
        // The zero-initialised part after the stored file is cleared.
        assert_eq!(system.tdo_peek_word(dest + FILE_LEN), 0);
        assert_eq!(system.tdo_peek_word(dest + FILE_MEM - 4), 0);
    }
    let registers = system.tdo_registers();
    assert_eq!(registers.r[6], form, "boot form in R6");
    assert_eq!(registers.r[7], pointer, "R7");
    assert_eq!(registers.r[8], placed[0], "helper code in R8");
    assert_eq!(registers.r[13], STACK_TOP);
    assert_eq!(registers.r[15] & !0xF, placed[1], "spinning in the kernel");
    // Supervisor mode with both interrupt masks set.
    assert_eq!(registers.cpsr & 0xDF, 0xD3);
    assert_eq!(system.tdo_peek_word(0x28), placed[1]);
}

/// Label buffer and boot data of the resident part.
const LABEL: u32 = 0x0000_02B0;
const BOOT_DATA: u32 = 0x0000_02A4;
const DISC_DIGEST: u32 = LABEL + 132;
const SECTOR: u32 = DISC_DIGEST + 8;
const STACK_TOP: u32 = SECTOR + 2048 + 2048;
/// Slot 10 reads this word.
const OS_VERSION: u32 = 0x0000_027C;

#[test]
fn relocatable_version_24_gets_boot_data() {
    let system = boot_system(system_image((24, 225), true));
    assert_entered(&system, RELOCATABLE, 0x101, BOOT_DATA);
    assert_eq!(system.tdo_peek_word(OS_VERSION), 24 * 256 + 225);
    // The gap below each next file is cleared, the kernel's stack room included.
    assert_eq!(system.tdo_peek_word(0x0001_7FFC), 0);
    assert_eq!(system.tdo_peek_word(0x0002_7FFC), 0);
    assert_eq!(system.tdo_peek_word(0x0003_7FFC), 0);
}

#[test]
fn relocatable_version_23_gets_the_old_form() {
    let mut rom = system_image((23, 10), true);
    // The stack may end exactly at the filesystem page. Bytes beyond
    // the NUL are outside the comparison.
    put(&mut rom, KERNEL_IMAGE + 4, 0xEB00_0123);
    put(&mut rom, OPERATOR_IMAGE + 0xA8, 0x1_0000 - FILE_MEM);
    rom[FILESYSTEM_IMAGE + NAME + 11] = 0xFF;
    let system = boot_system(rom);
    assert_entered(&system, RELOCATABLE, 0x100, LABEL);
    assert_eq!(system.tdo_peek_word(OS_VERSION), 23 * 256 + 10);
}

#[test]
fn fixed_kernel_gets_the_old_form() {
    let system = boot_system(system_image((20, 20), false));
    assert_entered(&system, FIXED, 0x100, LABEL);
    assert_eq!(system.tdo_peek_word(OS_VERSION), 20 * 256 + 20);
    // In address order: kernel, helper code, operator, filesystem.
    assert_eq!(system.tdo_peek_word(0x0001_DFFC), 0);
    assert_eq!(system.tdo_peek_word(0x0001_FFFC), 0);
    assert_eq!(system.tdo_peek_word(0x0002_7FFC), 0);
}

// --- End-to-end unpatched open ROM boot from synthetic OperaFS discs ------

fn power_on_with_disc(disc: TdoDisc) -> System<Tdo> {
    System::<Tdo>::tdo_power_on_with_disc(
        TdoConfig::stock(TdoProfile::Fz1Usa),
        TdoFirmware::topemu_open_rom(),
        disc,
        NonZeroU64::MIN,
    )
    .unwrap()
}

fn wrap_mode1_sector(lba: u32, payload: &[u8; 2048]) -> CdSector {
    let mut raw = [0u8; 2352];
    raw[0..12].copy_from_slice(&[
        0x00, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0x00,
    ]);
    let (m, s, f) = frame_to_msf(lba + PREGAP_FRAMES);
    raw[12] = ((m / 10) << 4) | (m % 10);
    raw[13] = ((s / 10) << 4) | (s % 10);
    raw[14] = ((f / 10) << 4) | (f % 10);
    raw[15] = 0x01;
    raw[16..2064].copy_from_slice(payload);
    CdSector {
        raw,
        subcode: [0; 96],
    }
}

fn write_volume_label(block: &mut [u8; 2048], vol_blocks: u32, vol_id: &[u8]) {
    block.fill(0);
    block[0] = 0x01;
    block[1..6].copy_from_slice(&[0x5A; 5]);
    block[6] = 0x01;
    let id_len = vol_id.len().min(32);
    block[0x28..0x28 + id_len].copy_from_slice(&vol_id[..id_len]);
    put(block, 0x4C, 2048);
    put(block, 0x50, vol_blocks);
}

#[derive(Clone, Copy)]
struct BootRec {
    subsys: u8,
    kind: u8,
    offset: u32,
    size: u32,
    extra0: u32,
}

fn write_boot_record(table: &mut [u8; 2048], index: usize, rec: BootRec) {
    let base = index * 32;
    table[base..base + 32].fill(0);
    table[base] = rec.subsys;
    table[base + 1] = rec.kind;
    put(table, base + 8, rec.offset);
    put(table, base + 12, rec.size);
    put(table, base + 16, rec.extra0);
}

fn build_os_component(version: (u8, u8), relocatable: bool) -> (Vec<u8>, u32) {
    let stored = if relocatable { RELOCATABLE } else { FIXED };
    let mut buf = vec![0u8; 2048];
    let mut at = 8;
    at = put_file(&mut buf, at, stored[1], relocatable, version, 0, MARKERS[1]);
    let op_image = at + 8;
    at = put_file(
        &mut buf,
        at,
        stored[2],
        relocatable,
        version,
        0x1000,
        MARKERS[2],
    );
    let fs_image = at + 8;
    at = put_file(&mut buf, at, stored[3], relocatable, version, 0, MARKERS[3]);
    if relocatable {
        buf[op_image + NAME..][..8].copy_from_slice(b"oPeRaToR");
        buf[fs_image + NAME..][..10].copy_from_slice(b"FILESYSTEM");
    }
    let size = u32::try_from(at + 4 + 64).unwrap();
    (buf, size)
}

fn build_helper_component(version: (u8, u8), relocatable: bool) -> (Vec<u8>, u32) {
    let stored = if relocatable { RELOCATABLE } else { FIXED };
    let mut buf = vec![0u8; 2048];
    let at = put_file(&mut buf, 8, stored[0], relocatable, version, 0, MARKERS[0]);
    let size = u32::try_from(at + 4 + 64).unwrap();
    (buf, size)
}

fn put_big_file(buf: &mut [u8], offset: usize, address: u32, stack: u32, marker: u32) -> usize {
    const BIG_FILE: usize = 0x704;
    const BIG_MEM: u32 = 0x800;
    put(buf, offset, address);
    put(buf, offset + 4, u32::try_from(BIG_FILE).unwrap());
    let image = offset + 8;
    put(buf, image, SPIN);
    put(buf, image + 0x04, 0xEB00_0000);
    put(buf, image + 0x14, BIG_MEM - 0x100);
    put(buf, image + 0x18, 0);
    put(buf, image + 0x20, 0x100);
    put(buf, image + 0x28, address);
    buf[image + 0x94] = 24;
    buf[image + 0x95] = 225;
    put(buf, image + 0xA8, stack);
    put(buf, image + 0x100, marker);
    put(buf, image + BIG_FILE - 4, marker ^ 0xFFFF_FFFF);
    image + BIG_FILE
}

fn build_multi_sector_os_component() -> (Vec<[u8; 2048]>, u32) {
    let mut raw = vec![0u8; 3 * 2048];
    let mut at = 8;
    at = put_big_file(&mut raw, at, RELOCATABLE[1], 0, MARKERS[1]);
    let op_image = at + 8;
    at = put_big_file(&mut raw, at, RELOCATABLE[2], 0x1000, MARKERS[2]);
    let fs_image = at + 8;
    at = put_big_file(&mut raw, at, RELOCATABLE[3], 0, MARKERS[3]);
    raw[op_image + NAME..][..8].copy_from_slice(b"Operator");
    raw[fs_image + NAME..][..10].copy_from_slice(b"FileSystem");
    let size = u32::try_from(at + 4 + 64).unwrap();
    assert!(size > 4096 && size <= 3 * 2048);
    let mut blocks = vec![[0u8; 2048]; 3];
    for (idx, block) in blocks.iter_mut().enumerate() {
        block.copy_from_slice(&raw[idx * 2048..(idx + 1) * 2048]);
    }
    (blocks, size)
}

fn blocks_to_sectors(blocks: &[[u8; 2048]]) -> Vec<CdSector> {
    let total = usize::try_from(PREGAP_FRAMES).unwrap() + blocks.len();
    let mut sectors = Vec::with_capacity(total);
    for _ in 0..PREGAP_FRAMES {
        sectors.push(CdSector {
            raw: [0; 2352],
            subcode: [0; 96],
        });
    }
    for (idx, payload) in blocks.iter().enumerate() {
        let lba = u32::try_from(idx).unwrap();
        sectors.push(wrap_mode1_sector(lba, payload));
    }
    sectors
}

fn single_track_disc(blocks: &[[u8; 2048]], data: bool) -> TdoDisc {
    let vol_blocks = u32::try_from(blocks.len()).unwrap();
    let lead_out = PREGAP_FRAMES + vol_blocks;
    let tracks = vec![CdTrack {
        start: 0,
        index_one: PREGAP_FRAMES,
        data,
    }]
    .into_boxed_slice();
    let media = CdMedia::try_new(tracks, lead_out)
        .unwrap()
        .with_sectors(blocks_to_sectors(blocks).into_boxed_slice())
        .unwrap();
    TdoDisc::from_media(media).unwrap()
}

fn make_boot_disc_blocks(
    version: (u8, u8),
    relocatable: bool,
    vol_id: &[u8],
    permissions: Option<u32>,
) -> Vec<[u8; 2048]> {
    let mut blocks = vec![[0u8; 2048]; 8];
    write_volume_label(&mut blocks[0], 8, vol_id);
    let (os_buf, os_size) = build_os_component(version, relocatable);
    let (helper_buf, helper_size) = build_helper_component(version, relocatable);
    blocks[3].copy_from_slice(&os_buf);
    blocks[5].copy_from_slice(&helper_buf);
    write_boot_record(
        &mut blocks[1],
        0,
        BootRec {
            subsys: 0x0F,
            kind: 0x07,
            offset: 2,
            size: os_size,
            extra0: 0,
        },
    );
    write_boot_record(
        &mut blocks[1],
        1,
        BootRec {
            subsys: 0x0F,
            kind: 0x10,
            offset: 4,
            size: helper_size,
            extra0: 0,
        },
    );
    if let Some(perm) = permissions {
        write_boot_record(
            &mut blocks[1],
            2,
            BootRec {
                subsys: 0x0F,
                kind: 0x17,
                offset: 0,
                size: 0,
                extra0: perm,
            },
        );
    }
    blocks
}

// --- Warm DIPIR through a real ARM reset from a synthetic kernel (§7) ----

const CALLER: u32 = RELOCATABLE[1];
const RESUME: u32 = CALLER + 17 * 4;

fn warm_system() -> (System<Tdo>, Vec<[u8; 2048]>, u64) {
    let blocks = make_boot_disc_blocks((24, 225), true, b"WARM", Some(1));
    let mut system = power_on_with_disc(single_track_disc(&blocks, true));
    let second = system.tdo_timebase().ticks_per_second();
    run_to(&mut system, second);
    assert_entered(&system, RELOCATABLE, 0x101, BOOT_DATA);

    // Three records and their terminator. Neither sector's padding nor the
    // signature following the table participates in this change detector.
    let digest = blocks[0][..132]
        .iter()
        .chain(&blocks[1][..128])
        .fold(0x811C_9DC5_u32, |hash, &byte| {
            (hash ^ u32::from(byte)).wrapping_mul(0x0100_0193)
        });
    assert_eq!(system.tdo_peek_word(DISC_DIGEST), digest);
    (system, blocks, second)
}

fn change_disc(system: &mut System<Tdo>, blocks: &[[u8; 2048]]) {
    system.tdo_open_tray();
    let disc = single_track_disc(blocks, true);
    tamper(system, |m| {
        assert!(m.bus.drive.replace_disc_while_open(Some(disc)));
    });
    system.tdo_close_tray();
}

// Replace the running test kernel's spin in RAM. The unmodified ROM must
// get here again via R14_svc with the caller's flags, stacks and vector.
fn request_dipir(system: &mut System<Tdo>, flags: u8, selection: u8) {
    assert!(system.tdo_write_host_ram(CALLER + 0xA4, &[flags]));
    assert!(system.tdo_write_host_ram(0x10, &SPIN.to_be_bytes()));
    assert!(system.tdo_write_host_ram(0x20, &[0xA5; 8]));
    tamper(system, |m| {
        let _ = m.bus.clio.write_word(0x84, 0x22); // audio enabled
        m.bus.madam.write_word(0x08, mctl::FENCE_EN);
    });
    let program = [
        0xE321_F0D7, // msr cpsr_c, #0xd7 (Abt32)
        0xE3A0_D80A, // mov sp, #0xa0000
        0xE321_F0D3, // msr cpsr_c, #0xd3 (Svc32)
        0xE3A0_D809, // mov sp, #0x90000
        0xE3A0_C05A, // mov r12, #0x5a
        0xE3A0_250D, // mov r2, #0x03400000
        0xE3A0_3000 | u32::from(selection),
        0xE582_3500, // str r3, [r2, #SEL]
        0xE592_3540, // ldr r3, [r2, #POLL]
        0xE582_3540, // str r3, [r2, #POLL] (acknowledge MDAFF if set)
        0xE3A0_0030, // mov r0, #SOFTRES | CLRDIP
        0xE350_0030, // cmp r0, #0x30 (Z and C)
        0xE582_0028, // str r0, [r2, #CSTATBITS]
        0xE1A0_0000, // nop (allow for reset PC uncertainty, U-1021)
        0xE1A0_0000,
        0xE1A0_0000,
        0xE1A0_0000,
        SPIN,
    ];
    for (word, address) in program.into_iter().zip((CALLER..).step_by(4)) {
        assert!(system.tdo_write_host_ram(address, &word.to_be_bytes()));
    }
}

fn assert_resumed(system: &System<Tdo>, result: u32) {
    let regs = system.tdo_registers();
    assert!((RESUME..=RESUME + 8).contains(&regs.r[15]));
    assert!((CALLER + 13 * 4..=RESUME).contains(&regs.r[14]));
    assert_eq!(regs.cpsr, 0x6000_00D3);
    assert_eq!(regs.spsr[1], regs.cpsr);
    assert_eq!(regs.r[0], result);
    assert_eq!(regs.r[2], 0x0340_0000);
    assert_eq!(regs.r[12], 0x5A);
    assert_eq!(regs.r[13], 0x9_0000);
    assert_eq!(regs.bank[4][0], 0xA_0000);
    assert_eq!(system.tdo_peek_word(0x10), SPIN);
    assert_eq!(system.tdo_peek_word(0x20), 0xA5A5_A5A5);
    assert_eq!(system.tdo_peek_word(0x24), 0xA5A5_A5A5);
    assert_eq!(system.tdo_peek_word(0x28), CALLER);
    assert!(!system.tdo_overlay_active());
    assert_eq!(system.tdo_clio().peek_word(0x28) & 0x40, 0);
    assert!(system.tdo_clio().audio_enabled());
    assert_eq!(system.tdo_madam().mctl(), mctl::FENCE_EN | VIDEO_GATES);
}

#[test]
fn warm_dipir_without_latches_resumes_even_a_disc_bound_application() {
    let (mut system, _, second) = warm_system();
    // The cold OLDDPR must disappear on a fresh reset with no active DPR.
    assert_eq!(system.tdo_clio().peek_word(0x410), 0x4000);
    let drive = *system.tdo_drive().state();
    request_dipir(&mut system, 0x08, 0);
    run_to(&mut system, second + second / 100);
    assert_resumed(&system, 1);
    assert_eq!(system.tdo_clio().peek_word(0x410), 0);
    assert_eq!(system.tdo_clio().peek_word(0x414), 0);
    assert_eq!(*system.tdo_drive().state(), drive);
}

#[test]
fn warm_dipir_second_latch_rereads_only_metadata_and_preserves_kernel_ram() {
    let (mut system, mut blocks, second) = warm_system();
    blocks[0][132] = 0xCC;
    blocks[1][128] = 0xAA;
    blocks[3].fill(0);
    change_disc(&mut system, &blocks);
    tamper(&mut system, |m| {
        // An absent device occupies DIPIR1. Unit 0 with alternate timing
        // must be found in DIPIR2 and selected with its full address.
        assert!(m.bus.clio.record_dipir(3));
    });
    request_dipir(&mut system, 0, 0x80);
    let before = system.tdo_dram().to_vec();
    run_to(&mut system, second + second / 4);
    assert_eq!(system.tdo_clio().peek_word(0x410), 0x4003);
    assert_eq!(system.tdo_clio().peek_word(0x414), 0x4080);
    assert_eq!(system.tdo_peek_word(SECTOR), 0x0F07_0000);
    assert_eq!(system.tdo_drive().state().head_frame, PREGAP_FRAMES);
    run_to(&mut system, second + second * 3 / 5);
    assert_resumed(&system, 1);
    assert_eq!(system.tdo_clio().xbus_dev_sel(), 0x80);
    assert_eq!(system.tdo_drive().state().head_frame, PREGAP_FRAMES + 1);
    assert_eq!(system.tdo_drive().peek_data_len(), 0);
    assert_eq!(system.tdo_drive().peek_status_len(), 0);
    assert!(!system.tdo_drive().peek_media_access());
    let sector = usize::try_from(SECTOR).unwrap();
    let top = usize::try_from(STACK_TOP).unwrap();
    let after = system.tdo_dram();
    // Report the first changed address without printing the entire DRAM.
    let changed = (0..sector)
        .chain(top..before.len())
        .find(|&at| before[at] != after[at]);
    assert_eq!(changed, None, "write outside the DIPIR buffer and stack");
    assert_eq!(&after[sector..sector + 2048], &blocks[1]);
}

fn assert_hard_reset(system: &System<Tdo>) {
    assert!(!system.tdo_clio().audio_enabled());
    assert!(system.tdo_clio().xbus_in_reset());
    assert!(!system.tdo_clio().force_watchdog());
    assert_eq!(system.tdo_peek_word(0x28), CALLER);
    assert_eq!(system.tdo_peek_word(BOOT_DATA + 8), 1);
}

#[test]
fn warm_dipir_changed_record_starts_watchdog_and_boots_the_replacement() {
    let (mut system, mut blocks, second) = warm_system();
    let digest = system.tdo_peek_word(DISC_DIGEST);
    put(&mut blocks[1], 2 * 32 + 16, 0x1234_5678);
    change_disc(&mut system, &blocks);
    request_dipir(&mut system, 0, 0);
    run_to(&mut system, second + second * 3 / 5);
    assert_hard_reset(&system);
    assert_eq!(system.tdo_peek_word(DISC_DIGEST), digest);
    // CLIO note 17: natural expiry takes 189 fields. Leave time for the
    // cold reader and loader to re-enter the kernel after ROD.
    run_to(&mut system, second * 6);
    assert_entered(&system, RELOCATABLE, 0x101, BOOT_DATA);
    assert!(!system.tdo_clio().xbus_in_reset());
    assert_eq!(system.tdo_clio().peek_word(0x28) & 0x43, 0);
    assert_eq!(system.tdo_peek_word(BOOT_DATA + 8), 0x1234_5678);
    assert_ne!(system.tdo_peek_word(DISC_DIGEST), digest);
}

#[test]
fn warm_dipir_changed_label_alone_resets_even_with_the_same_kernel() {
    let (mut system, mut blocks, second) = warm_system();
    blocks[0][131] ^= 1;
    change_disc(&mut system, &blocks);
    request_dipir(&mut system, 0, 0);
    run_to(&mut system, second + second * 3 / 5);
    assert_hard_reset(&system);
    assert_eq!(system.tdo_peek_byte(LABEL + 131), 0);
}

#[test]
fn warm_dipir_checks_application_flags_before_probing_the_drive() {
    let (mut system, _, second) = warm_system();
    system.tdo_open_tray();
    request_dipir(&mut system, 0x08, 0);
    run_to(&mut system, second + second / 100);
    assert_hard_reset(&system);

    let (mut system, _, second) = warm_system();
    system.tdo_open_tray();
    request_dipir(&mut system, 0x18, 0);
    run_to(&mut system, second + second / 2);
    assert_resumed(&system, 3);
    assert_eq!(system.tdo_drive().peek_motion(), DriveMotion::Open);
}

#[test]
fn warm_dipir_launched_application_accepts_data_labels_but_resets_for_boot_media() {
    for flag in [0x01, 0x04, 0] {
        let (mut system, mut blocks, second) = warm_system();
        blocks[0][7] = flag;
        if flag != 0 {
            blocks[1].fill(0); // a data disc need not carry Portfolio
        }
        change_disc(&mut system, &blocks);
        request_dipir(&mut system, 0x28, 0);
        run_to(&mut system, second + second / 2);
        if flag == 0 {
            assert_hard_reset(&system);
        } else {
            assert_resumed(&system, 2);
            assert_eq!(system.tdo_peek_byte(LABEL + 7), 0);
        }
    }
}

#[test]
fn warm_dipir_without_a_system_restarts_into_the_rom_refusal_screen() {
    let (mut system, mut blocks, second) = warm_system();
    blocks[1].fill(0);
    change_disc(&mut system, &blocks);
    request_dipir(&mut system, 0, 0);
    run_to(&mut system, second * 2);
    assert_status_screen(&system, BOOT_BAD_TABLE);
    assert_eq!(system.tdo_peek_word(0x28), 0);
    assert_eq!(system.tdo_peek_word(DISC_DIGEST), 0);
}

#[test]
fn warm_dipir_cliot_restores_the_caller_and_rearms_the_next_reset() {
    let (mut system, _, second) = warm_system();
    system.tdo_open_tray();
    system.tdo_close_tray();
    request_dipir(&mut system, 0, 0);
    // Interrupt a WR_COM sequence after the 300 ms settling delay.
    let mut edge = second + second * 29 / 100;
    let step = u64::from(system.tdo_timebase().dspp()) * 200;
    while edge < second + second / 3 {
        run_to(&mut system, edge);
        if system.tdo_drive().state().cmd_len > 0 {
            break;
        }
        edge += step;
    }
    assert!(system.tdo_drive().state().cmd_len > 0);
    system.tdo_open_tray();
    run_to(&mut system, edge + second / 20);
    assert_eq!(system.tdo_clio().peek_word(0x410), 0x8000);
    assert_eq!(system.tdo_madam().peek_word(0x20), 0);
    assert_ne!(system.tdo_drive().peek_poll() & 8, 0);
    run_to(&mut system, edge + second / 5);
    assert_eq!(system.tdo_drive().peek_poll() & 8, 0);
    assert!(system.tdo_drive().peek_media_access());
    run_to(&mut system, edge + second * 4 / 5);
    assert_resumed(&system, 0);
    assert!(!system.tdo_drive().peek_media_access());
    assert_eq!(system.tdo_clio().peek_word(0x410), 0x8000);
    // Repeat the request from RAM. An empty latch would falsely return 1.
    assert!(system.tdo_write_host_ram(RESUME, &branch(RESUME, CALLER).to_be_bytes()));
    run_to(&mut system, edge + second * 9 / 10);
    assert_eq!(system.tdo_clio().peek_word(0x410), 0x4000);
    assert!(system.tdo_write_host_ram(RESUME, &SPIN.to_be_bytes()));
    run_to(&mut system, edge + second * 6 / 5);
    assert_resumed(&system, 3);
}

fn assert_disc_rejected(disc: TdoDisc, expected: (u32, &str), case: &str) -> System<Tdo> {
    let mut system = power_on_with_disc(disc);
    let untouched = vec![0xA5; 0x3_0000];
    assert!(system.tdo_write_host_ram(0x1_0000, &untouched));
    // Under reset SLTIME = 0, a 4-sector late rejection (optical latency plus
    // PIO ROM fetches) takes ~150-170 ms; 500 ms leaves ample headroom.
    let budget = system.tdo_timebase().ticks_per_second() / 2;
    run_to(&mut system, budget);
    let regs = system.tdo_registers();
    assert_status_screen(&system, expected);
    assert_eq!(regs.r[13], STACK_TOP, "{case}");
    assert_eq!(regs.cpsr & 0xDF, 0xD3, "{case}");
    assert_eq!(system.tdo_peek_word(0x10), 0, "{case}");
    assert_eq!(system.tdo_peek_word(0x20), 0, "{case}");
    assert_eq!(system.tdo_peek_word(0x24), 0, "{case}");
    assert_eq!(system.tdo_peek_word(0x28), 0, "{case}");
    assert_eq!(system.tdo_peek_word(OS_VERSION), 0, "{case}");
    assert_eq!(system.tdo_peek_word(DISC_DIGEST), 0, "{case}");
    assert_eq!(system.tdo_peek_word(BOOT_DATA + 8), 0, "{case}");
    let label_off = usize::try_from(LABEL).unwrap();
    assert_eq!(
        &system.tdo_dram()[label_off..label_off + 132],
        &[0u8; 132],
        "{case}"
    );
    assert!(system.tdo_dram()[0x1_0000..0x4_0000] == untouched, "{case}");
    system
}

struct SparseDiscSource {
    label: [u8; 2048],
    table: [u8; 2048],
}

impl FrameSource for SparseDiscSource {
    fn identity(&self) -> [u8; 32] {
        [0x53; 32]
    }

    fn media_digest(&self) -> [u8; 32] {
        [0x54; 32]
    }

    fn read(&self, frame: u32, out: &mut Frame) -> Result<(), MediaFault> {
        let payload = if frame == PREGAP_FRAMES {
            &self.label
        } else if frame == PREGAP_FRAMES + 1 {
            &self.table
        } else {
            &[0u8; 2048]
        };
        let sector = wrap_mode1_sector(frame.saturating_sub(PREGAP_FRAMES), payload);
        out.raw.copy_from_slice(&sector.raw);
        out.subcode.copy_from_slice(&sector.subcode);
        out.kind = SectorKind::Mode1;
        Ok(())
    }
}

struct FaultingDiscSource {
    fail_frame: u32,
    sectors: Vec<CdSector>,
}

impl FrameSource for FaultingDiscSource {
    fn identity(&self) -> [u8; 32] {
        [0x3D; 32]
    }

    fn media_digest(&self) -> [u8; 32] {
        [0xD0; 32]
    }

    fn read(&self, frame: u32, out: &mut Frame) -> Result<(), MediaFault> {
        if frame == self.fail_frame {
            return Err(MediaFault {
                frame,
                container: String::from("synthetic"),
                path: String::new(),
                code: 1,
                reason: String::from("injected sector read fault"),
            });
        }
        let idx = usize::try_from(frame).unwrap();
        let sector = &self.sectors[idx];
        out.raw.copy_from_slice(&sector.raw);
        out.subcode.copy_from_slice(&sector.subcode);
        out.kind = SectorKind::Mode1;
        Ok(())
    }
}

#[test]
fn disc_boot_enters_relocatable_v24_kernel_with_label_and_permissions() {
    let mut blocks = vec![[0u8; 2048]; 10];
    write_volume_label(&mut blocks[0], 10, b"TOPEMU_V24_DISC");
    let (os_buf, os_size) = build_os_component((24, 225), true);
    let (helper_buf, helper_size) = build_helper_component((24, 225), true);
    blocks[4].copy_from_slice(&os_buf);
    blocks[6].copy_from_slice(&helper_buf);
    // Subsystem 0x10 must be ignored; first matching 0x0F record must win.
    for (idx, rec) in [
        BootRec {
            subsys: 0x10,
            kind: 0x07,
            offset: 99,
            size: 9999,
            extra0: 0,
        },
        BootRec {
            subsys: 0x0F,
            kind: 0x07,
            offset: 3,
            size: os_size,
            extra0: 0,
        },
        BootRec {
            subsys: 0x0F,
            kind: 0x07,
            offset: 99,
            size: 9999,
            extra0: 0,
        },
        BootRec {
            subsys: 0x0F,
            kind: 0x10,
            offset: 5,
            size: helper_size,
            extra0: 0,
        },
        BootRec {
            subsys: 0x0F,
            kind: 0x17,
            offset: 0,
            size: 0,
            extra0: 1,
        },
        BootRec {
            subsys: 0x0F,
            kind: 0x17,
            offset: 0,
            size: 0,
            extra0: 0xDEAD_BEEF,
        },
    ]
    .into_iter()
    .enumerate()
    {
        write_boot_record(&mut blocks[1], idx, rec);
    }

    let mut system = power_on_with_disc(single_track_disc(&blocks, true));
    // Start from non-default speed (1x) and wire sector length (2352 bytes) so
    // the 0x09 mode commands are proven to take effect before reads and handoff.
    tamper(&mut system, |m| {
        let mut st = *m.bus.drive.state();
        st.double_speed = false;
        st.mode_pages[3][0] = 0x00;
        st.mode_pages[0] = [0x00, 0x09, 0x30, 0x00, 0x00];
        m.bus.drive.load_state(st).unwrap();
    });
    let budget = system.tdo_timebase().ticks_per_second();
    run_to(&mut system, budget);

    assert_entered(&system, RELOCATABLE, 0x101, BOOT_DATA);
    assert_eq!(system.tdo_peek_word(OS_VERSION), 24 * 256 + 225);
    assert_eq!(system.tdo_peek_word(BOOT_DATA + 8), 1);
    let label_off = usize::try_from(LABEL).unwrap();
    assert_eq!(
        &system.tdo_dram()[label_off..label_off + 132],
        &blocks[0][..132]
    );
    // Spec §8.2: spinning, double speed, 2048-byte Mode 1, idle, FIFOs empty,
    // cold media-access cleared and no active DIPIR latches.
    let drive = system.tdo_drive();
    assert_eq!(drive.peek_motion(), DriveMotion::Ready);
    assert!(drive.peek_spindle_up());
    assert!(drive.peek_double_speed());
    assert_eq!(drive.state().mode_pages[0], [0x00, 0x08, 0x00, 0x00, 0x00]);
    assert_eq!(drive.state().mode_pages[3][0], 0x80);
    assert_eq!(drive.state().cmd_len, 0);
    assert!(!drive.state().read_active);
    assert_eq!(drive.peek_status_len(), 0);
    assert_eq!(drive.peek_data_len(), 0);
    assert!(!drive.peek_media_access());
    assert_eq!(system.tdo_clio().peek_word(0x0410) & 0x8000, 0);
    assert_eq!(system.tdo_clio().peek_word(0x0414) & 0x8000, 0);
}

#[test]
fn disc_boot_enters_fixed_v20_and_relocatable_v23_and_spins_up_stopped_drive() {
    for (version, relocatable, placed) in [((20, 20), false, FIXED), ((23, 10), true, RELOCATABLE)]
    {
        let blocks = make_boot_disc_blocks(version, relocatable, b"OLD_FORM_DISC", None);
        let mut system = power_on_with_disc(single_track_disc(&blocks, true));
        // Exercise the 0x02 spin-up path on a closed tray with stopped spindle.
        tamper(&mut system, |m| {
            let mut st = *m.bus.drive.state();
            st.spindle_up = false;
            st.motion = DriveMotion::Stopped;
            m.bus.drive.load_state(st).unwrap();
        });
        let budget = system.tdo_timebase().ticks_per_second();
        run_to(&mut system, budget);

        assert_entered(&system, placed, 0x100, LABEL);
        assert_eq!(
            system.tdo_peek_word(OS_VERSION),
            u32::from(version.0) * 256 + u32::from(version.1)
        );
        assert_eq!(system.tdo_peek_word(BOOT_DATA + 8), 0);
    }
}

#[test]
fn disc_boot_old_form_0x0f_only_boots_kernel_0_0_and_rejects_newer() {
    let mut blocks_0_0 = vec![[0u8; 2048]; 6];
    write_volume_label(&mut blocks_0_0[0], 6, b"KERNEL_ZERO");
    let (os_buf, os_size) = build_os_component((0, 0), false);
    blocks_0_0[3].copy_from_slice(&os_buf);
    write_boot_record(
        &mut blocks_0_0[1],
        0,
        BootRec {
            subsys: 0x0F,
            kind: 0x07,
            offset: 2,
            size: os_size,
            extra0: 0,
        },
    );
    write_boot_record(
        &mut blocks_0_0[1],
        1,
        BootRec {
            subsys: 0x0F,
            kind: 0x0F,
            offset: 4,
            size: 256,
            extra0: 0,
        },
    );

    let mut system = power_on_with_disc(single_track_disc(&blocks_0_0, true));
    let budget = system.tdo_timebase().ticks_per_second();
    run_to(&mut system, budget);

    assert_display_handoff(&system);
    let regs = system.tdo_registers();
    assert_eq!(regs.r[6], 0x100);
    assert_eq!(regs.r[7], LABEL);
    assert_eq!(regs.r[8], 0);
    assert_eq!(regs.r[13], STACK_TOP);
    assert_eq!(regs.r[15] & !0xF, FIXED[1]);
    assert_eq!(regs.cpsr & 0xDF, 0xD3);
    assert_eq!(system.tdo_peek_word(0x28), FIXED[1]);
    assert_eq!(system.tdo_peek_word(OS_VERSION), 0);
    assert_eq!(system.tdo_peek_word(FIXED[1] + 0x100), MARKERS[1]);
    assert_eq!(system.tdo_peek_word(FIXED[2] + 0x100), MARKERS[2]);
    assert_eq!(system.tdo_peek_word(FIXED[3] + 0x100), MARKERS[3]);

    // Same 0x0F-only table with any non-0.0 kernel (0.1 or 20.20) must be refused.
    for (version, case) in [
        ((0, 1), "0x0F-only with kernel 0.1"),
        ((20, 20), "0x0F-only with kernel 20.20"),
    ] {
        let mut blocks_bad = vec![[0u8; 2048]; 6];
        write_volume_label(&mut blocks_bad[0], 6, b"KERNEL_NONZERO");
        let (os_bad_buf, os_bad_size) = build_os_component(version, false);
        blocks_bad[3].copy_from_slice(&os_bad_buf);
        write_boot_record(
            &mut blocks_bad[1],
            0,
            BootRec {
                subsys: 0x0F,
                kind: 0x07,
                offset: 2,
                size: os_bad_size,
                extra0: 0,
            },
        );
        write_boot_record(
            &mut blocks_bad[1],
            1,
            BootRec {
                subsys: 0x0F,
                kind: 0x0F,
                offset: 4,
                size: 256,
                extra0: 0,
            },
        );
        assert_disc_rejected(single_track_disc(&blocks_bad, true), BOOT_LOAD_FAILED, case);
    }
}

fn make_multi_sector_boot_blocks() -> Vec<[u8; 2048]> {
    let (os_blocks, os_size) = build_multi_sector_os_component();
    let (helper_buf, helper_size) = build_helper_component((24, 225), true);
    let mut blocks = vec![[0u8; 2048]; 10];
    write_volume_label(&mut blocks[0], 10, b"MULTI_SECTOR_OS");
    blocks[3].copy_from_slice(&os_blocks[0]);
    blocks[4].copy_from_slice(&os_blocks[1]);
    blocks[5].copy_from_slice(&os_blocks[2]);
    blocks[7].copy_from_slice(&helper_buf);
    write_boot_record(
        &mut blocks[1],
        0,
        BootRec {
            subsys: 0x0F,
            kind: 0x07,
            offset: 2,
            size: os_size,
            extra0: 0,
        },
    );
    write_boot_record(
        &mut blocks[1],
        1,
        BootRec {
            subsys: 0x0F,
            kind: 0x10,
            offset: 6,
            size: helper_size,
            extra0: 0,
        },
    );
    blocks
}

#[test]
fn disc_boot_multi_sector_component_and_mid_component_fault() {
    let blocks = make_multi_sector_boot_blocks();

    // 1. Successful multi-sector OS component load across three 2 KiB sectors.
    let mut system = power_on_with_disc(single_track_disc(&blocks, true));
    let budget = system.tdo_timebase().ticks_per_second();
    run_to(&mut system, budget);
    assert_display_handoff(&system);
    let regs = system.tdo_registers();
    assert_eq!(regs.r[6], 0x101);
    assert_eq!(regs.r[7], BOOT_DATA);
    assert_eq!(regs.r[8], RELOCATABLE[0]);
    assert_eq!(regs.r[15] & !0xF, RELOCATABLE[1]);
    for (idx, dest) in RELOCATABLE[1..].iter().copied().enumerate() {
        let marker = MARKERS[idx + 1];
        assert_eq!(system.tdo_peek_word(dest + 0x100), marker);
        assert_eq!(system.tdo_peek_word(dest + 0x700), marker ^ 0xFFFF_FFFF);
    }

    // 2. Fault on the second sector of the 3-sector OS component -> BOOT_BAD_COMP.
    let lead_out = PREGAP_FRAMES + 10;
    let tracks = vec![CdTrack {
        start: 0,
        index_one: PREGAP_FRAMES,
        data: true,
    }]
    .into_boxed_slice();
    let fault_media = CdMedia::try_new(tracks, lead_out)
        .unwrap()
        .with_frame_source(Arc::new(FaultingDiscSource {
            fail_frame: PREGAP_FRAMES + 4,
            sectors: blocks_to_sectors(&blocks),
        }))
        .unwrap();
    assert_disc_rejected(
        TdoDisc::from_media(fault_media).unwrap(),
        BOOT_BAD_COMP,
        "mid-component sector fault",
    );
}

#[test]
fn disc_boot_mid_read_tray_open_exits_cleanly_without_hanging() {
    let disc = single_track_disc(&make_multi_sector_boot_blocks(), true);
    let mut tray_sys = power_on_with_disc(disc);
    let untouched = vec![0xA5; 0x3_0000];
    assert!(tray_sys.tdo_write_host_ram(0x1_0000, &untouched));
    let tps = tray_sys.tdo_timebase().ticks_per_second();
    // Advance in 2 ms slices until the 3-sector OS read at LBA 3 (frame 153)
    // is active and its first sector has begun draining into scratch RAM
    // (0x200000 - 4 * 2048 = 0x1FE000).
    let step = tps / 500;
    let mut edge = 0u64;
    let mut saw_os_sector0 = false;
    for _ in 0..200 {
        edge += step;
        run_to(&mut tray_sys, edge);
        let st = tray_sys.tdo_drive().state();
        if st.read_active
            && st.read_next_frame >= PREGAP_FRAMES + 4
            && st.read_remaining > 0
            && tray_sys.tdo_peek_word(0x001F_E008) == RELOCATABLE[1]
        {
            saw_os_sector0 = true;
            break;
        }
    }
    assert!(
        saw_os_sector0,
        "expected active OS read with sector 0 in scratch"
    );
    tray_sys.tdo_schedule_tray_open(edge + 1000);
    run_to(&mut tray_sys, edge + tps / 8);
    let tray_regs = tray_sys.tdo_registers();
    assert_status_screen(&tray_sys, BOOT_NO_DISC);
    assert_eq!(tray_regs.r[13], STACK_TOP);
    assert_eq!(tray_regs.cpsr & 0xDF, 0xD3);
    assert_eq!(tray_sys.tdo_drive().peek_motion(), DriveMotion::Open);
    assert_eq!(tray_sys.tdo_peek_word(0x10), 0);
    assert_eq!(tray_sys.tdo_peek_word(0x28), 0);
    assert_eq!(tray_sys.tdo_peek_word(BOOT_DATA + 8), 0);
    let label_off = usize::try_from(LABEL).unwrap();
    assert_eq!(
        &tray_sys.tdo_dram()[label_off..label_off + 132],
        &[0u8; 132]
    );
    assert_eq!(tray_sys.tdo_dram()[0x1_0000..0x4_0000], untouched);
}

#[test]
fn disc_boot_mid_command_tray_open_recovers_from_cliot_abort() {
    let disc = single_track_disc(
        &make_boot_disc_blocks((24, 225), true, b"MID_CMD", None),
        true,
    );
    let mut sys = power_on_with_disc(disc);
    let tps = sys.tdo_timebase().ticks_per_second();
    // Step in fine increments until the ROM is mid-way through writing a
    // 7-byte MEI command, then open the tray so the next WR_COM triggers CLIOT.
    let step = u64::from(sys.tdo_timebase().dspp()) * 200;
    let mut edge = 0u64;
    let mut caught_mid_cmd = false;
    for _ in 0..1000 {
        edge += step;
        run_to(&mut sys, edge);
        if sys.tdo_drive().state().cmd_len > 0 {
            caught_mid_cmd = true;
            break;
        }
    }
    assert!(
        caught_mid_cmd,
        "expected to observe mid-command transmission"
    );
    sys.tdo_open_tray();
    run_to(&mut sys, edge + tps / 8);
    let regs = sys.tdo_registers();
    assert_status_screen(&sys, BOOT_NO_DISC);
    assert_eq!(regs.r[13], STACK_TOP);
    assert_eq!(regs.cpsr & 0xDF, 0xD3);
    // DIPIR1 bit 15 latched on unit 0 proves the blocked WR_COM actually hit
    // the CLIOT abort path and bd_abort_handler cleared MADAM.ABORT.
    assert_eq!(sys.tdo_clio().peek_word(0x0410), 0x8000);
    assert_eq!(sys.tdo_madam().peek_word(0x20), 0);
    assert_eq!(sys.tdo_peek_word(0x10), 0);
}

#[test]
fn disc_boot_tray_open_during_placement_aborts_kernel_entry() {
    let disc = single_track_disc(
        &make_boot_disc_blocks((24, 225), true, b"PLACEMENT_OPEN", Some(1)),
        true,
    );
    let mut sys = power_on_with_disc(disc);
    let tps = sys.tdo_timebase().ticks_per_second();
    // Advance until load_system has copied the first destination file (helper)
    // while kernel handoff word 0x28 is still zero (mid copy/clear).
    let step = tps / 200;
    let mut edge = 0u64;
    let mut saw_mid_placement = false;
    for _ in 0..100 {
        edge += step;
        run_to(&mut sys, edge);
        if sys.tdo_peek_word(RELOCATABLE[0] + 0x100) == MARKERS[0] && sys.tdo_peek_word(0x28) == 0 {
            saw_mid_placement = true;
            break;
        }
    }
    assert!(
        saw_mid_placement,
        "expected to observe mid-placement window"
    );
    sys.tdo_open_tray();
    run_to(&mut sys, edge + tps / 2);
    let regs = sys.tdo_registers();
    assert_status_screen(&sys, BOOT_NO_DISC);
    assert_eq!(regs.r[13], STACK_TOP);
    assert_eq!(regs.cpsr & 0xDF, 0xD3);
    assert_eq!(sys.tdo_peek_word(0x28), 0);
    assert_eq!(sys.tdo_peek_word(OS_VERSION), 0);
    assert_eq!(sys.tdo_peek_word(BOOT_DATA + 8), 0);
    let label_off = usize::try_from(LABEL).unwrap();
    assert_eq!(&sys.tdo_dram()[label_off..label_off + 132], &[0u8; 132]);
}

#[test]
fn disc_boot_stalled_drive_exits_via_poll_timeout() {
    let disc = single_track_disc(
        &make_boot_disc_blocks((24, 225), true, b"STALLED", None),
        true,
    );
    let mut sys = power_on_with_disc(disc);
    let tps = sys.tdo_timebase().ticks_per_second();
    let step = tps / 500;
    let mut edge = 0u64;
    let mut armed = false;
    for _ in 0..100 {
        edge += step;
        run_to(&mut sys, edge);
        let st = sys.tdo_drive().state();
        if st.read_active && st.read_remaining > 0 {
            armed = true;
            break;
        }
    }
    assert!(armed, "expected active label read");
    tamper(&mut sys, |m| {
        let mut st = *m.bus.drive.state();
        st.next_sector_at = edge + 10 * tps;
        m.bus.drive.load_state(st).unwrap();
    });
    // POLL_TIMEOUT (65,536 iterations) expires in ~1.21 s on empty data polling
    // under reset SLTIME = 0.
    run_to(&mut sys, edge + 2 * tps);
    let regs = sys.tdo_registers();
    assert_status_screen(&sys, BOOT_NO_DISC);
    assert_eq!(regs.r[13], STACK_TOP);
    assert_eq!(sys.tdo_peek_word(0x10), 0);
}

#[test]
fn disc_boot_falls_back_to_offset_225_only_on_read_error() {
    let vol_blocks = 232usize;
    let mut blocks = vec![[0u8; 2048]; vol_blocks];
    write_volume_label(
        &mut blocks[225],
        u32::try_from(vol_blocks).unwrap(),
        b"FALLBACK_225",
    );
    let (os_buf, os_size) = build_os_component((24, 225), true);
    let (helper_buf, helper_size) = build_helper_component((24, 225), true);
    blocks[228].copy_from_slice(&os_buf);
    blocks[230].copy_from_slice(&helper_buf);
    write_boot_record(
        &mut blocks[226],
        0,
        BootRec {
            subsys: 0x0F,
            kind: 0x07,
            offset: 2,
            size: os_size,
            extra0: 0,
        },
    );
    write_boot_record(
        &mut blocks[226],
        1,
        BootRec {
            subsys: 0x0F,
            kind: 0x10,
            offset: 4,
            size: helper_size,
            extra0: 0,
        },
    );

    // Case A: read error at track 1 start advances to First + 225.
    let lead_out = PREGAP_FRAMES + u32::try_from(vol_blocks).unwrap();
    let tracks = vec![CdTrack {
        start: 0,
        index_one: PREGAP_FRAMES,
        data: true,
    }]
    .into_boxed_slice();
    let fault_media = CdMedia::try_new(tracks, lead_out)
        .unwrap()
        .with_frame_source(Arc::new(FaultingDiscSource {
            fail_frame: PREGAP_FRAMES,
            sectors: blocks_to_sectors(&blocks),
        }))
        .unwrap();
    let mut system = power_on_with_disc(TdoDisc::from_media(fault_media).unwrap());
    let budget = system.tdo_timebase().ticks_per_second();
    run_to(&mut system, budget);
    assert_entered(&system, RELOCATABLE, 0x101, BOOT_DATA);

    // Case B: readable garbage at First stops immediately without trying +225.
    blocks[0][0] = 0xFF;
    assert_disc_rejected(
        single_track_disc(&blocks, true),
        BOOT_BAD_LABEL,
        "readable garbage at First must not fall back",
    );
}

#[test]
fn disc_boot_rejects_open_tray_and_non_3do_discs() {
    let valid = single_track_disc(
        &make_boot_disc_blocks((24, 225), true, b"VALID", None),
        true,
    );
    let mut open_sys = power_on_with_disc(valid);
    open_sys.tdo_open_tray();
    let budget = open_sys.tdo_timebase().ticks_per_second() / 8;
    run_to(&mut open_sys, budget);
    assert_status_screen(&open_sys, BOOT_NO_DISC);

    // Single audio track.
    let audio_blocks = [[0u8; 2048]; 4];
    assert_disc_rejected(
        single_track_disc(&audio_blocks, false),
        BOOT_NOT_3DO_DISC,
        "audio track 1",
    );

    // Two-track disc.
    let lead_out = PREGAP_FRAMES + 8;
    let tracks = vec![
        CdTrack {
            start: 0,
            index_one: PREGAP_FRAMES,
            data: true,
        },
        CdTrack {
            start: PREGAP_FRAMES + 4,
            index_one: PREGAP_FRAMES + 4,
            data: false,
        },
    ]
    .into_boxed_slice();
    let multi_blocks = [[0u8; 2048]; 8];
    let multi_media = CdMedia::try_new(tracks, lead_out)
        .unwrap()
        .with_sectors(blocks_to_sectors(&multi_blocks).into_boxed_slice())
        .unwrap();
    assert_disc_rejected(
        TdoDisc::from_media(multi_media).unwrap(),
        BOOT_NOT_3DO_DISC,
        "two-track disc",
    );
}

#[test]
fn disc_boot_rejects_malformed_labels_tables_and_components() {
    // Bad label: wrong structure version and wrong block size.
    let mut bad_ver = make_boot_disc_blocks((24, 225), true, b"BAD_VER", None);
    bad_ver[0][6] = 2;
    assert_disc_rejected(
        single_track_disc(&bad_ver, true),
        BOOT_BAD_LABEL,
        "label version",
    );

    let mut bad_blk = make_boot_disc_blocks((24, 225), true, b"BAD_BLK", None);
    put(&mut bad_blk[0], 0x4C, 4096);
    assert_disc_rejected(
        single_track_disc(&bad_blk, true),
        BOOT_BAD_LABEL,
        "label block size",
    );

    // Bad table: fewer than 2 records; no terminator before byte 1952.
    let mut short_tbl = make_boot_disc_blocks((24, 225), true, b"SHORT_TBL", None);
    short_tbl[1][32..64].fill(0);
    assert_disc_rejected(
        single_track_disc(&short_tbl, true),
        BOOT_BAD_TABLE,
        "one record",
    );

    let mut no_term = make_boot_disc_blocks((24, 225), true, b"NO_TERM", Some(1));
    for rec in 0..61 {
        no_term[1][rec * 32] = 0x0F;
        if rec > 2 {
            no_term[1][rec * 32 + 1] = 0x08;
        }
    }
    assert_disc_rejected(
        single_track_disc(&no_term, true),
        BOOT_BAD_TABLE,
        "unterminated table",
    );

    // Missing required component: no 0x07; 0x07 without 0x10 or 0x0F.
    let mut no_os = make_boot_disc_blocks((24, 225), true, b"NO_OS", Some(1));
    no_os[1][1] = 0x14;
    assert_disc_rejected(
        single_track_disc(&no_os, true),
        BOOT_MISSING_OS,
        "missing 0x07",
    );

    let mut no_helper = make_boot_disc_blocks((24, 225), true, b"NO_HELPER", Some(1));
    no_helper[1][32 + 1] = 0x14;
    assert_disc_rejected(
        single_track_disc(&no_helper, true),
        BOOT_MISSING_HELPER,
        "missing helper",
    );

    // Load failure: relocatable OS missing Operator module name.
    let mut bad_os = make_boot_disc_blocks((24, 225), true, b"BAD_OS", Some(1));
    let op_name_off = 8 + (8 + FILE_BYTES) + 8 + NAME;
    bad_os[3][op_name_off] = 0;
    assert_disc_rejected(
        single_track_disc(&bad_os, true),
        BOOT_LOAD_FAILED,
        "bad OS name",
    );
}

fn sparse_disc(vol_blocks: u32, recs: &[BootRec]) -> TdoDisc {
    let mut label = [0u8; 2048];
    write_volume_label(&mut label, vol_blocks, b"SPARSE_DISC");
    let mut table = [0u8; 2048];
    for (idx, &rec) in recs.iter().enumerate() {
        write_boot_record(&mut table, idx, rec);
    }
    let tracks = vec![CdTrack {
        start: 0,
        index_one: PREGAP_FRAMES,
        data: true,
    }]
    .into_boxed_slice();
    let media = CdMedia::try_new(tracks, PREGAP_FRAMES + vol_blocks)
        .unwrap()
        .with_frame_source(Arc::new(SparseDiscSource { label, table }))
        .unwrap();
    TdoDisc::from_media(media).unwrap()
}

#[test]
fn disc_boot_rejects_out_of_bounds_and_oversized_component_records() {
    let assert_parser_rejected = |disc: TdoDisc, case: &str| {
        let sys = assert_disc_rejected(disc, BOOT_BAD_COMP, case);
        // Prove the parser rejected before issuing any component 0x10 read.
        assert_eq!(
            sys.tdo_drive().peek_head_frame(),
            PREGAP_FRAMES + 1,
            "{case}"
        );
        assert_eq!(sys.tdo_drive().peek_last_sense(), SENSE_OK, "{case}");
    };

    let mut off_zero = make_boot_disc_blocks((24, 225), true, b"OFF_ZERO", Some(1));
    put(&mut off_zero[1], 8, 0);
    assert_parser_rejected(single_track_disc(&off_zero, true), "offset 0");

    let mut tiny_comp = make_boot_disc_blocks((24, 225), true, b"TINY", Some(1));
    put(&mut tiny_comp[1], 12, 75);
    assert_parser_rejected(single_track_disc(&tiny_comp, true), "size < 76");

    // Past volume block count while still inside disc lead-out.
    let mut past_vol = make_boot_disc_blocks((24, 225), true, b"PAST_VOL", Some(1));
    put(&mut past_vol[0], 0x50, 5);
    assert_parser_rejected(
        single_track_disc(&past_vol, true),
        "past volume block count",
    );

    // Past disc lead-out while still inside declared volume block count.
    let mut past_lead_out = make_boot_disc_blocks((24, 225), true, b"PAST_LO", Some(1));
    put(&mut past_lead_out[0], 0x50, 64);
    put(&mut past_lead_out[1], 8, 7);
    assert_parser_rejected(single_track_disc(&past_lead_out, true), "past lead-out");

    let mut wrap_off = make_boot_disc_blocks((24, 225), true, b"WRAP_OFF", Some(1));
    put(&mut wrap_off[1], 8, u32::MAX);
    assert_parser_rejected(single_track_disc(&wrap_off, true), "wrapping offset");

    // Wrapping size (u32::MAX): without the individual size <= SCRATCH_LIMIT
    // guard in check_comp_range, (u32::MAX + 2047) >> 11 would wrap to 0 blocks
    // and bypass both range and aggregate scratch checks.
    assert_parser_rejected(
        sparse_disc(
            2000,
            &[
                BootRec {
                    subsys: 0x0F,
                    kind: 0x07,
                    offset: 2,
                    size: u32::MAX,
                    extra0: 0,
                },
                BootRec {
                    subsys: 0x0F,
                    kind: 0x10,
                    offset: 800,
                    size: 256,
                    extra0: 0,
                },
            ],
        ),
        "wrapping size > scratch limit",
    );

    // Individual component larger than SCRATCH_LIMIT (0x160000) while fitting
    // comfortably inside both volume block count and disc lead-out.
    assert_parser_rejected(
        sparse_disc(
            2000,
            &[
                BootRec {
                    subsys: 0x0F,
                    kind: 0x07,
                    offset: 2,
                    size: 0x0016_0001,
                    extra0: 0,
                },
                BootRec {
                    subsys: 0x0F,
                    kind: 0x10,
                    offset: 800,
                    size: 256,
                    extra0: 0,
                },
            ],
        ),
        "size > scratch limit",
    );

    // Combined OS + helper exceeds SCRATCH_LIMIT while each individually fits.
    assert_parser_rejected(
        sparse_disc(
            2000,
            &[
                BootRec {
                    subsys: 0x0F,
                    kind: 0x07,
                    offset: 2,
                    size: 0x0010_0000,
                    extra0: 0,
                },
                BootRec {
                    subsys: 0x0F,
                    kind: 0x10,
                    offset: 520,
                    size: 0x0007_0000,
                    extra0: 0,
                },
            ],
        ),
        "combined OS + helper > scratch limit",
    );
}
