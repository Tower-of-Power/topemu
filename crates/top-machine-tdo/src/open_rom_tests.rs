// SPDX-License-Identifier: MPL-2.0
//! Tests of the project's open boot ROM (`firmware/tdo-open`, issue #905).
//!
//! The expected words are the resident contract of
//! `docs/specs/3do-open-firmware-boot.md` §5.4 and §6, at the addresses the
//! image puts them. A change of the ROM source moves the pinned digest and
//! may move the two resident addresses below.

use core::num::NonZeroU64;

use sha2::{Digest as _, Sha256};
use top_core::System;

use super::{
    ROM_LEN, Tdo, TdoConfig, TdoFirmware, TdoFirmwareClass, TdoProfile, prelude::*, tests::run_to,
};

/// Address of the service table (spec §6).
const TABLE: u32 = 0x0000_0200;
/// `b` instruction at `from` to `to`.
const fn branch(from: u32, to: u32) -> u32 {
    0xEA00_0000 | ((to.wrapping_sub(from + 8) >> 2) & 0x00FF_FFFF)
}

fn boot() -> System<Tdo> {
    let mut system = System::<Tdo>::tdo_power_on(
        TdoConfig::stock(TdoProfile::Fz1Usa),
        TdoFirmware::topemu_open_rom(),
        NonZeroU64::MIN,
    )
    .unwrap();
    // The cold path is under three thousand instructions; 25 ms is ample.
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
    let digest: [u8; 32] = Sha256::digest(firmware.rom1()).into();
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
    // Slots 1 and 2 share one routine, as do 3 and 4, and 5 with 7 to 9.
    let target = |slot: u32| {
        let at = TABLE + slot * 4;
        let offset = (system.tdo_peek_word(at) & 0x00FF_FFFF) << 2;
        at + 8 + offset
    };
    assert_eq!(target(1), target(2));
    assert_eq!(target(3), target(4));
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
    assert_eq!(table, 0x0000_0264);
    for word in 0..8 {
        assert_eq!(system.tdo_peek_word(table + word * 4), 0);
    }
    // Word 0x30 branches to the resident restart stub.
    assert_eq!(system.tdo_peek_word(0x30), branch(0x30, 0x0000_0254));
    assert_eq!(system.tdo_peek_word(0x38) & 1, 0);
    // Boot data: structure version 1 and a pointer to the label buffer.
    assert_eq!(system.tdo_peek_word(0x0000_0284), 1);
    assert_eq!(system.tdo_peek_word(0x0000_0288), 0x0000_0290);
    // The resident part ends below the limit that fixed kernels impose.
    let registers = system.tdo_registers();
    assert_eq!(registers.r[13], 0x0000_0B14);
    assert!(registers.r[13] <= 0xD800);
}
