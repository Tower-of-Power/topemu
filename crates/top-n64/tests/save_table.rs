// SPDX-License-Identifier: MPL-2.0
//! Tests for the PCB-verified cartridge save and lockout-chip table.

use top_n64::cartridge::SaveKind;
use top_n64::flash::Model;
use top_n64::pif::Cic;
use top_n64::save_table::{ENTRIES, SOURCE_COMMIT, boot_chip, lookup};

#[test]
fn entries_are_strictly_sorted_and_unique() {
    assert_eq!(SOURCE_COMMIT.len(), 40);
    assert!(!ENTRIES.is_empty());
    for pair in ENTRIES.windows(2) {
        assert!(
            pair[0].sha1 < pair[1].sha1,
            "entries out of order or duplicated: {:02x?} >= {:02x?}",
            pair[0].sha1,
            pair[1].sha1
        );
    }
}

#[test]
fn every_entry_round_trips_and_covers_all_save_kinds() {
    let mut seen_none = false;
    let mut seen_eeprom4k = false;
    let mut seen_eeprom16k = false;
    let mut seen_sram = false;
    let mut seen_sram_banked = false;
    let mut seen_mx1100 = false;
    let mut seen_mx1101a = false;
    let mut seen_mn63 = false;

    for entry in ENTRIES {
        assert_eq!(lookup(&entry.sha1), Some(*entry));
        match entry.save {
            SaveKind::None => seen_none = true,
            SaveKind::Eeprom4k => seen_eeprom4k = true,
            SaveKind::Eeprom16k => seen_eeprom16k = true,
            SaveKind::Sram => seen_sram = true,
            SaveKind::SramBanked => seen_sram_banked = true,
            SaveKind::Flash(Model::Mx29L1100) => seen_mx1100 = true,
            SaveKind::Flash(Model::Mx29L1101A) => seen_mx1101a = true,
            SaveKind::Flash(Model::Mn63F8Mpn) => seen_mn63 = true,
            SaveKind::Flash(_) => {}
        }
    }

    assert!(seen_none);
    assert!(seen_eeprom4k);
    assert!(seen_eeprom16k);
    assert!(seen_sram);
    assert!(seen_sram_banked);
    assert!(seen_mx1100);
    assert!(seen_mx1101a);
    assert!(seen_mn63);
}

#[test]
fn unknown_digest_returns_none() {
    assert_eq!(lookup(&[0; 20]), None);
    assert_eq!(lookup(&[0xff; 20]), None);
    assert_eq!(boot_chip(&[], &[0; 20]), None);
    assert_eq!(boot_chip(&[0; 0x1000], &[0; 20]), None);
}

#[test]
fn boot_chip_falls_back_to_table_when_boot_code_is_unknown() {
    let entry = ENTRIES
        .iter()
        .find(|entry| entry.cic == Some(Cic::Nus6103))
        .expect("table contains a 6103 entry");
    // All-zero boot code is not recognised by any known checksum.
    assert_eq!(boot_chip(&[0; 0x1000], &entry.sha1), Some(Cic::Nus6103));
    assert_eq!(boot_chip(&[], &entry.sha1), Some(Cic::Nus6103));
}
