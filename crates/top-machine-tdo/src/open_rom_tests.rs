// SPDX-License-Identifier: MPL-2.0
//! Tests of the project's open boot ROM (`firmware/tdo-open`, issue #905).
//!
//! The expected words are the resident contract of
//! `docs/specs/3do-open-firmware-boot.md` §5.4 and §6, at the addresses the
//! image puts them. A change of the ROM source moves the pinned digest and
//! may move the two resident addresses below.

use alloc::{boxed::Box, format, vec, vec::Vec};
use core::num::NonZeroU64;

use sha2::{Digest as _, Sha256};
use top_bus::av::SourceId;
use top_clio::VdlDmaControl;
use top_core::{RunOutcome, System};
use top_madam::mctl;

use super::{
    ROM_LEN, Tdo, TdoConfig, TdoFirmware, TdoFirmwareClass, TdoProfile,
    prelude::*,
    tests::{run_to, tamper},
    video_tests::DotLog,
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
    let budget = system.tdo_timebase().ticks_per_second() / 40;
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
    // Slot 0 returns 1 and restores the caller's status: movs pc, lr.
    assert_eq!(system.tdo_peek_word(target(0)), 0xE3A0_0001);
    assert_eq!(system.tdo_peek_word(target(0) + 4), 0xE1B0_F00E);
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
    assert_eq!(registers.r[13], 0x0000_0B34);
    assert!(registers.r[13] <= 0xD800);
    let park = rom_address(PARK);
    assert!((park..=park + 8).contains(&registers.r[15]));
}

// Spec §8.3. Portfolio writes messages here before replacing the list.
const FRAME: u32 = 0x002C_0000;
const VDL: u32 = FRAME + 320 * 240 * 2;
const VIDEO_GATES: u32 = mctl::CLUT_DMA | mctl::VIDEO_DMA;

fn assert_display_handoff(system: &System<Tdo>) {
    assert_eq!(system.tdo_madam().vdl_head(), VDL);
    assert_eq!(system.tdo_peek_word(0x0340_0080), 0xC6);
    assert_eq!(system.tdo_peek_word(0x0330_0008) & VIDEO_GATES, 0);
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

#[test]
fn cold_boot_clears_only_the_message_buffer_and_installs_the_list() {
    let mut system = power_on(TdoFirmware::topemu_open_rom());
    // Dirty the entire region including one guard word on each side.
    let dirty = vec![0xA5; 4 + 320 * 240 * 2 + 50 * 4 + 4];
    assert!(system.tdo_write_host_ram(FRAME - 4, &dirty));
    let budget = system.tdo_timebase().ticks_per_second() / 40;
    run_to(&mut system, budget);
    assert_display_handoff(&system);
    assert_eq!(system.tdo_peek_word(FRAME - 4), 0xA5A5_A5A5);
    assert!(
        (FRAME..VDL)
            .step_by(4)
            .all(|a| system.tdo_peek_word(a) == 0)
    );
    assert_eq!(system.tdo_peek_word(VDL + 50 * 4), 0xA5A5_A5A5);
}

#[test]
fn kernel_can_enable_video_and_draw_to_both_ends_of_the_frame() {
    let mut system = boot();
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

// --- Loader and kernel entry on synthetic systems -------------------------
//
// The drive reader does not exist yet, so nothing in the ROM calls
// `load_system`. These tests patch a copy of the image: the parked branch
// goes to a stub in unused ROM space, which loads the arguments and enters
// the loader. The two system components sit in ROM space too, which stands
// for the scratch area. The patched image is a fixture (class
// `OpenFirmware`), never the project ROM.

/// ROM offsets of two labels of `boot.s`. They move with the ROM source.
const PARK: usize = 0x9F4;
const LOAD_SYSTEM: u32 = 0x0300_0A6C;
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
    // Component 0x10: header, one file, signature trailer.
    let at = put_file(
        &mut rom,
        HELPER_COMPONENT + 8,
        stored[0],
        relocatable,
        version,
        0,
        MARKERS[0],
    );
    let helper_len = u32::try_from(at + 64 - HELPER_COMPONENT).unwrap();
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
        u32::from_be_bytes(rom[PARK..PARK + 4].try_into().unwrap()),
        SPIN,
        "PARK no longer names the parked branch"
    );
    put(&mut rom, PARK, branch(rom_address(PARK), rom_address(STUB)));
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
    assert_eq!(regs.r[13], 0xB34, "{case}");
    assert_eq!(system.tdo_peek_word(0x28), 0, "{case}");
    assert_eq!(system.tdo_peek_word(OS_VERSION), 0, "{case}");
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
    assert_eq!(registers.r[13], 0x0000_0B34);
    assert_eq!(registers.r[15] & !0xF, placed[1], "spinning in the kernel");
    // Supervisor mode with both interrupt masks set.
    assert_eq!(registers.cpsr & 0xDF, 0xD3);
    assert_eq!(system.tdo_peek_word(0x28), placed[1]);
}

/// Label buffer and boot data of the resident part.
const LABEL: u32 = 0x0000_02B0;
const BOOT_DATA: u32 = 0x0000_02A4;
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
