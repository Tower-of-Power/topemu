// SPDX-License-Identifier: MPL-2.0
//! Tests of the IC card slot.

use alloc::vec;

use super::*;

/// A card where each 1 KiB is filled with its number.
fn card(units: usize, protected: bool) -> MemoryCard {
    let bytes = (0..units * CARD_UNIT)
        .map(|at| (at / CARD_UNIT) as u8)
        .collect();
    MemoryCard::new(bytes, protected).expect("a valid size")
}

// The values that a console without a card gives, `single-source (FMT)`.
#[test]
fn an_empty_slot_reads_ones() {
    let mut slot = CardSlot::POWER_ON;
    assert_eq!(slot.read_port(STATUS, None), 0x07);
    assert_eq!(slot.read_port(STATUS, None), 0x07);
    for bank in 0..4 {
        slot.write_port(BANK, bank);
        assert_eq!(slot.read_port(BANK, None), bank);
        assert_eq!(slot.read(0, false, None), 0x00ff);
        assert_eq!(slot.read(0x0ffe, true, None), 0xffff);
    }
    slot.write_port(SPACE, 0x01);
    assert_eq!(slot.read_port(SPACE, None), 0x01);
    assert_eq!(slot.read(0, true, None), 0xffff);
    slot.write(0, 0x1234, true, None);
    assert_eq!(slot.read(0, true, None), 0xffff);
}

// `consensus` \[3]\[4].
#[test]
fn a_status_read_clears_the_change() {
    let mut slot = CardSlot::POWER_ON;
    let card = card(1, false);
    assert_eq!(slot.read_port(STATUS, Some(&card)), 0x00);
    slot.changed();
    assert_eq!(slot.peek_port(STATUS, Some(&card)), 0x80);
    assert_eq!(slot.read_port(BANK, Some(&card)), 0x00);
    slot.write_port(STATUS, 0xff);
    assert_eq!(slot.read_port(STATUS, Some(&card)), 0x80);
    assert_eq!(slot.read_port(STATUS, Some(&card)), 0x00);
    slot.changed();
    assert_eq!(slot.read_port(STATUS, None), 0x87);
    assert_eq!(slot.read_port(STATUS, None), 0x07);
}

// `consensus` \[3]\[4]; the size of the card is a `choice` of this test.
#[test]
fn the_bank_moves_the_window_over_the_card() {
    let mut slot = CardSlot::POWER_ON;
    // One window and 3 KiB.
    let mut card = card(1027, false);
    assert_eq!(slot.read(0x0400, true, Some(&card)), 0x0101);
    slot.write_port(BANK, 0xc1);
    assert_eq!(slot.peek_port(BANK, Some(&card)), 0x01);
    // Unit 1026 is the last one; its number is 2 in a byte.
    assert_eq!(slot.read(0x0bfe, true, Some(&card)), 0x0202);
    assert_eq!(slot.read(0x0c00, true, Some(&card)), 0xffff);

    slot.write(0x0802, 0xbeef, true, Some(&mut card));
    slot.write(0x0805, 0x0077, false, Some(&mut card));
    slot.write(0x0c00, 0x1234, true, Some(&mut card));
    assert_eq!(
        card.bytes()[0x10_0800..0x10_0808],
        [2, 2, 0xef, 0xbe, 2, 0x77, 2, 2]
    );
    assert_eq!(card.bytes()[0x0802], 2);
    assert_eq!(slot.read(0x0802, true, Some(&card)), 0xbeef);
    assert_eq!(slot.read(0x0802, false, Some(&card)), 0x00ef);
    assert_eq!(slot.read(0x0803, false, Some(&card)), 0x00be);
    slot.write_port(BANK, 0x02);
    assert_eq!(slot.read(0, true, Some(&card)), 0xffff);
}

#[test]
fn a_protected_card_keeps_its_bytes() {
    let mut slot = CardSlot::POWER_ON;
    let mut card = card(1, true);
    assert_eq!(slot.read_port(STATUS, Some(&card)), 0x01);
    slot.write(0, 0xbeef, true, Some(&mut card));
    assert_eq!(slot.read(0, true, Some(&card)), 0x0000);
}

// U-4753.
#[test]
fn attribute_memory_reads_ones_and_takes_no_write() {
    let mut slot = CardSlot::POWER_ON;
    let mut card = card(1, false);
    slot.write_port(SPACE, 0xff);
    assert_eq!(slot.peek_port(SPACE, Some(&card)), 0x01);
    assert_eq!(slot.read(0, true, Some(&card)), 0xffff);
    slot.write(0, 0xbeef, true, Some(&mut card));
    slot.write_port(SPACE, 0xfe);
    assert_eq!(slot.peek_port(SPACE, Some(&card)), 0x00);
    assert_eq!(slot.read(0, true, Some(&card)), 0x0000);
}

// `single-source (Geartowns)`.
#[test]
fn a_board_reset_keeps_the_change() {
    let mut slot = CardSlot::POWER_ON;
    slot.write_port(BANK, 5);
    slot.write_port(SPACE, 1);
    slot.changed();
    slot.reset();
    assert_eq!(slot.peek_port(BANK, None), 0);
    assert_eq!(slot.peek_port(SPACE, None), 0);
    assert_eq!(slot.peek_port(STATUS, None), 0x87);
}

#[test]
fn a_card_has_whole_units() {
    for size in [0, 1, CARD_UNIT - 1, CARD_UNIT + 1, MAX_CARD + CARD_UNIT] {
        assert!(MemoryCard::new(vec![0; size].into(), false).is_none());
    }
    for size in [CARD_UNIT, 3 * CARD_UNIT, MAX_CARD] {
        assert!(MemoryCard::new(vec![0; size].into(), false).is_some());
    }
}

#[test]
fn a_loaded_bank_is_checked() {
    let mut slot = CardSlot::POWER_ON;
    slot.write_port(BANK, 0xff);
    assert_eq!(slot.peek_port(BANK, None), 0x3f);
    assert!(slot.validate().is_ok());
    slot.bank = 0x40;
    assert!(slot.validate().is_err());
}
