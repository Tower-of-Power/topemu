// SPDX-License-Identifier: MPL-2.0
use alloc::{boxed::Box, vec, vec::Vec};
use top_6502::{AccessKind, Direction};
use top_state::file::PowerOn;

use super::*;

fn mapper(scheme: Scheme, bank_size: usize, banks: u8) -> Mapper {
    let rom = (0..banks)
        .flat_map(|bank| core::iter::repeat_n(bank, bank_size))
        .collect();
    Mapper::new(scheme, rom, [4, 0, 0, 0], PowerOn::default(), false).unwrap()
}

fn cycle(mapper: &mut Mapper, address: u16, direction: Direction, kind: AccessKind, bus: u8) -> u8 {
    let proposal = Proposal {
        id: 0,
        logical_address: address,
        pin_address: address & 0x1fff,
        direction,
        kind,
        logical_sync: false,
        pin_sync: None,
        hold_eligible: direction == Direction::Read,
    };
    mapper.address(proposal);
    let byte = match direction {
        Direction::Write(byte) => byte,
        Direction::Read if proposal.pin_address & 0x1000 != 0 => {
            mapper.read(proposal.pin_address, bus)
        }
        Direction::Read => bus,
    };
    mapper.data(proposal, byte);
    byte
}

fn dummy_read(mapper: &mut Mapper, address: u16, bus: u8) -> u8 {
    cycle(mapper, address, Direction::Read, AccessKind::DummyRead, bus)
}

fn write(mapper: &mut Mapper, address: u16, byte: u8) {
    cycle(
        mapper,
        address,
        Direction::Write(byte),
        AccessKind::DataWrite,
        0,
    );
}

#[test]
fn flat_mirroring_and_padding() {
    let mut image = vec![0x31; 1536];
    image[0] = 0xa5;
    let mut cart = Mapper::new(
        Scheme::Rom2K,
        image.into(),
        [0; 4],
        PowerOn::default(),
        false,
    )
    .unwrap();
    assert_eq!(cart.peek(0x1600, 0xff), 0);
    assert_eq!(dummy_read(&mut cart, 0x1800, 0), 0xa5);
    assert_eq!(cart.peek(0x1000, 0), 0xa5);
    let mut cart = mapper(Scheme::Rom4K, 4096, 1);
    write(&mut cart, 0x1ff8, 0xff);
    assert_eq!(cart.peek(0x1ff8, 0xff), 0);
    assert_eq!(cart.banks()[0].unwrap().bank, Bank::Rom(0));
}

#[test]
fn linear_hotspots_drive_the_new_bank_on_the_dummy_read() {
    for (scheme, banks, base, start) in [
        (Scheme::F8, 2, 0x1ff8, 1),
        (Scheme::F8Sc, 2, 0x1ff8, 1),
        (Scheme::F6, 4, 0x1ff6, 0),
        (Scheme::F6Sc, 4, 0x1ff6, 0),
        (Scheme::F4, 8, 0x1ff4, 0),
        (Scheme::F4Sc, 8, 0x1ff4, 0),
        (Scheme::Fa, 3, 0x1ff8, 2),
    ] {
        let mut cart = mapper(scheme, 4096, banks);
        cart.set_hotspot_logging(true);
        assert_eq!(cart.peek(base, 0xff), start);
        assert!(cart.hotspots().unwrap().is_empty());
        for bank in 0..banks {
            assert_eq!(
                dummy_read(&mut cart, base + u16::from(bank) + 0xe000, 0xff),
                bank
            );
            assert_eq!(cart.peek(0x1400, 0xff), bank);
        }
        write(&mut cart, base, 0xff);
        assert_eq!(cart.peek(0x1400, 0xff), 0);
        let hit = cart.hotspots().unwrap().front().unwrap();
        assert_eq!(hit.cycle.kind, AccessKind::DummyRead);
        assert_eq!(hit.window.bank, Bank::Rom(0));
    }
}

fn check_split_ports(cart: &mut Mapper, write_port: u16, read_port: u16) {
    write(cart, write_port, 0x42);
    assert_eq!(dummy_read(cart, read_port, 0), 0x42);
    write(cart, read_port, 0xff);
    assert_eq!(dummy_read(cart, read_port, 0), 0x42);
    assert_eq!(cart.peek(write_port, 0x77), 0x77);
    assert_eq!(cart.peek(read_port, 0), 0x42);
    assert_eq!(dummy_read(cart, write_port, 0x91), 0x91);
    assert_eq!(cart.peek(read_port, 0), 0x91);
}

#[test]
fn superchip_and_fa_ram_ports() {
    for (scheme, banks) in [
        (Scheme::Rom4KSc, 1),
        (Scheme::F8Sc, 2),
        (Scheme::F6Sc, 4),
        (Scheme::F4Sc, 8),
    ] {
        let mut cart = mapper(scheme, 4096, banks);
        assert_eq!(cart.ram().len(), 128);
        check_split_ports(&mut cart, 0x107f, 0x10ff);
        dummy_read(&mut cart, 0x1ff8, 0);
        assert_eq!(cart.peek(0x10ff, 0), 0x91);
    }
    let mut cart = mapper(Scheme::Fa, 4096, 3);
    check_split_ports(&mut cart, 0x10ff, 0x11ff);
    dummy_read(&mut cart, 0x1ff8, 0);
    assert_eq!(cart.peek(0x11ff, 0), 0x91);
}

#[test]
fn cv_short_and_preloaded_ram() {
    let mut cart = mapper(Scheme::Cv, 1024, 4);
    assert_eq!(cart.peek(0x1000, 0xff), 0);
    assert_eq!(cart.peek(0x1800, 0xff), 2);
    assert_eq!(cart.peek(0x1c00, 0xff), 3);
    check_split_ports(&mut cart, 0x17ff, 0x13ff);
    let mut cart = mapper(Scheme::Cv, 512, 1);
    assert_eq!(cart.peek(0x1800, 0xff), 0);
    assert_eq!(cart.peek(0x1e00, 0xff), 0);
    check_split_ports(&mut cart, 0x1400, 0x1000);
}

#[test]
fn cv_non_power_of_two_image_is_zero_padded() {
    let rom = vec![0xa5; 1536].into_boxed_slice();
    let cart = Mapper::new(Scheme::Cv, rom, [0; 4], PowerOn::default(), false).unwrap();
    assert_eq!(cart.peek(0x1800, 0xff), 0xa5);
    assert_eq!(cart.peek(0x1dff, 0xff), 0xa5);
    assert_eq!(cart.peek(0x1e00, 0xff), 0);
    assert_eq!(cart.peek(0x1fff, 0xff), 0);
}

#[test]
fn e0_windows_and_fixed_top() {
    let mut cart = mapper(Scheme::E0, 1024, 8);
    let starts = [0x1000, 0x1400, 0x1800, 0x1c00];
    assert_eq!(starts.map(|addr| cart.peek(addr, 0xff)), [4, 5, 6, 7]);
    for (slot, &addr) in (0_u16..).zip(&starts[..3]) {
        for bank in [7, 0] {
            assert_eq!(
                dummy_read(&mut cart, 0x1fe0 + slot * 8 + u16::from(bank), 0xff),
                7
            );
            assert_eq!(cart.peek(addr, 0xff), bank);
            assert_eq!(cart.peek(0x1c00, 0xff), 7);
        }
    }
}

#[test]
fn e7_short_decode_and_independent_ram_windows() {
    for (banks, expected) in [
        (4, [2, 2, 2, 2, 0, 1, 2, 3]),
        (6, [0, 1, 0, 1, 2, 3, 4, 5]),
        (8, [0, 1, 2, 3, 4, 5, 6, 7]),
    ] {
        let mut cart = mapper(Scheme::E7, 2048, banks);
        assert_eq!(cart.peek(0x1a00, 0xff), banks - 1);
        if banks == 4 {
            // Select a nonzero bank before checking the inert hotspots.
            dummy_read(&mut cart, 0x1fe6, 0xff);
            assert_eq!(cart.peek(0x1000, 0xff), 2);
        }
        for (i, bank) in (0_u16..).zip(expected) {
            assert_eq!(dummy_read(&mut cart, 0x1fe0 + i, 0xff), banks - 1);
            let low = cart.banks()[0].unwrap().bank;
            assert_eq!(
                low,
                if i == 7 {
                    Bank::Ram(0)
                } else {
                    Bank::Rom(bank)
                }
            );
        }
        check_split_ports(&mut cart, 0x13ff, 0x17ff);
        for high in 0..4 {
            dummy_read(&mut cart, 0x1fe8 + u16::from(high), 0xff);
            write(&mut cart, 0x18ff, high + 0x40);
            assert_eq!(cart.peek(0x17ff, 0), 0x91);
        }
        dummy_read(&mut cart, 0x1fe9, 0);
        assert_eq!(cart.peek(0x19ff, 0), 0x41);
        check_split_ports(&mut cart, 0x18ff, 0x19ff);
        dummy_read(&mut cart, 0x1fe4, 0);
        assert_eq!(cart.peek(0x19ff, 0), 0x91);
    }
}

#[test]
fn fe_consumes_the_next_bus_byte_after_resolving_its_read() {
    // $1001 holds a byte that selects the other bank.
    let mut rom = vec![0; 8192];
    rom[1] = 0xd0;
    rom[4096] = 1;
    rom[4097] = 0xf1;
    let mut cart = Mapper::new(
        Scheme::Fe,
        rom.into(),
        [4, 0, 0, 0],
        PowerOn::default(),
        false,
    )
    .unwrap();
    dummy_read(&mut cart, 0x01fe, 0x20);
    assert_eq!(cart.peek(0x1000, 0), 0);
    assert_eq!(dummy_read(&mut cart, 0x1001, 0), 0xd0);
    assert_eq!(cart.peek(0x1000, 0), 1);
    dummy_read(&mut cart, 0x01fe, 0);
    assert_eq!(dummy_read(&mut cart, 0x1001, 0), 0xf1);
    assert_eq!(cart.peek(0x1000, 0), 0);
    dummy_read(&mut cart, 0x01fe, 0);
    dummy_read(&mut cart, 0x0080, 0xd0);
    assert_eq!(cart.peek(0x1000, 0), 1);
    dummy_read(&mut cart, 0x01fe, 0);
    dummy_read(&mut cart, 0x01fe, 0xf0);
    assert_eq!(cart.peek(0x1000, 0), 0);
    dummy_read(&mut cart, 0x0080, 0xd0);
    assert_eq!(cart.peek(0x1000, 0), 0);
    write(&mut cart, 0x01fe, 0x20);
    write(&mut cart, 0x0080, 0xd0);
    assert_eq!(cart.peek(0x1000, 0), 1);
}

#[test]
fn fe_keeps_the_bank_unless_d7_and_d6_are_high() {
    let mut cart = mapper(Scheme::Fe, 4096, 2);
    for (byte, bank) in [
        (0x00, 0),
        (0x40, 0),
        (0x80, 0),
        (0xc0, 1),
        (0x20, 1),
        (0x60, 1),
        (0xa0, 1),
        (0xe0, 0),
    ] {
        dummy_read(&mut cart, 0x01fe, 0);
        dummy_read(&mut cart, 0x0080, byte);
        assert_eq!(cart.peek(0x1000, 0), bank, "{byte:#04x}");
        // The arm lasts one cycle, whatever the byte was.
        dummy_read(&mut cart, 0x0080, if bank == 0 { 0xd0 } else { 0xf0 });
        assert_eq!(cart.peek(0x1000, 0), bank, "{byte:#04x} kept the arm");
    }
}

#[test]
fn three_f_only_snoops_writes_and_wraps_by_bank_count() {
    let mut cart = mapper(Scheme::ThreeF, 2048, 5);
    dummy_read(&mut cart, 0x003f, 0x07);
    write(&mut cart, 0x0040, 0x07);
    assert_eq!(cart.peek(0x1000, 0), 0);
    cycle(
        &mut cart,
        0xe032,
        Direction::Write(7),
        AccessKind::DummyWrite,
        0,
    );
    assert_eq!(cart.peek(0x1000, 0), 2);
    assert_eq!(cart.peek(0x1800, 0), 4);
}

#[test]
fn ua_and_0840_decode_a12_low_aliases_without_driving_the_bus() {
    for (scheme, first, last) in [
        (Scheme::Ua, 0x0fa1, 0x0fc1),
        (Scheme::UaSw, 0x0fc1, 0x0fa1),
        (Scheme::S0840, 0x0fbd, 0x0ffd),
    ] {
        let mut cart = mapper(scheme, 4096, 2);
        assert_eq!(dummy_read(&mut cart, last, 0x35), 0x35);
        assert_eq!(cart.peek(0x1000, 0), 1);
        dummy_read(&mut cart, last | 0x1000, 0xff);
        assert_eq!(cart.peek(0x1000, 0), 1);
        write(&mut cart, first, 0x92);
        assert_eq!(cart.peek(0x1000, 0), 0);
    }
}

#[test]
fn hotspot_history_is_bounded_and_opt_in() {
    let mut cart = mapper(Scheme::F8, 4096, 2);
    dummy_read(&mut cart, 0x1ff8, 0);
    assert!(cart.hotspots().is_none());
    cart.set_hotspot_logging(true);
    for address in [0x1ff8, 0x1ff9].into_iter().cycle().take(65) {
        dummy_read(&mut cart, address, 0);
    }
    let log = cart.hotspots().unwrap();
    assert_eq!(log.len(), 64);
    assert_eq!(
        log.iter()
            .take(2)
            .map(|hit| hit.window.bank)
            .collect::<Vec<_>>(),
        [Bank::Rom(1), Bank::Rom(0)]
    );
    cart.set_hotspot_logging(false);
    assert!(cart.hotspots().is_none());
}

fn bank_of(cart: &Mapper) -> u8 {
    cart.peek(0x1400, 0xff)
}

#[test]
fn large_linear_boards_switch_on_their_hotspot_ranges() {
    for (scheme, banks, base, start) in [
        (Scheme::Ef, 16, 0x1fe0, 1),
        (Scheme::EfSc, 16, 0x1fe0, 15),
        (Scheme::Df, 32, 0x1fc0, 15),
        (Scheme::DfSc, 32, 0x1fc0, 15),
        (Scheme::Bf, 64, 0x1f80, 1),
        (Scheme::BfSc, 64, 0x1f80, 15),
    ] {
        let mut cart = mapper(scheme, 4096, banks);
        assert_eq!(bank_of(&cart), start, "{scheme} start");
        assert_eq!(
            cart.ram().len(),
            if scheme.id().ends_with("SC") { 128 } else { 0 }
        );
        // The hotspot ranges are exactly `banks` wide.
        dummy_read(&mut cart, base + u16::from(banks) + 0xe000, 0xff);
        assert_eq!(bank_of(&cart), start);
        for bank in 0..banks {
            dummy_read(&mut cart, base + u16::from(bank), 0xff);
            assert_eq!(bank_of(&cart), bank, "{scheme} bank {bank}");
        }
        write(&mut cart, base + 3, 0xff);
        assert_eq!(bank_of(&cart), 3);
        if scheme.id().ends_with("SC") {
            check_split_ports(&mut cart, 0x107f, 0x10ff);
            dummy_read(&mut cart, base, 0);
            assert_eq!(cart.peek(0x10ff, 0), 0x91);
            // ROM starts after the RAM ports.
            assert_eq!(cart.banks()[1].unwrap().start, 0x1100);
        }
    }
}

#[test]
fn f0_increments_modulo_sixteen_on_any_access() {
    let mut cart = mapper(Scheme::F0, 4096, 16);
    assert_eq!(bank_of(&cart), 15);
    dummy_read(&mut cart, 0x1ff0, 0);
    assert_eq!(bank_of(&cart), 0);
    write(&mut cart, 0x1ff0, 0);
    dummy_read(&mut cart, 0x1ff1, 0);
    dummy_read(&mut cart, 0x1fef, 0);
    assert_eq!(bank_of(&cart), 1);
    for _ in 0..15 {
        dummy_read(&mut cart, 0x1ff0, 0);
    }
    assert_eq!(bank_of(&cart), 0);
}

#[test]
fn fc_stages_two_writes_and_commits_on_a_read_of_1ffc() {
    let mut cart = mapper(Scheme::Fc, 4096, 8);
    write(&mut cart, 0x1ff8, 0x03);
    write(&mut cart, 0x1ff9, 0x01);
    assert_eq!(bank_of(&cart), 0);
    write(&mut cart, 0x1ffc, 0);
    assert_eq!(bank_of(&cart), 0);
    // The commit read already returns the new bank's data.
    assert_eq!(dummy_read(&mut cart, 0x1ffc, 0), 7);
    assert_eq!(bank_of(&cart), 7);
    // A second byte whose shift leaves the image is the raw bank number.
    write(&mut cart, 0x1ff8, 0x01);
    write(&mut cart, 0x1ff9, 0x0d);
    dummy_read(&mut cart, 0x1ffc, 0);
    assert_eq!(bank_of(&cart), 5);
    // A later $1FF9 write adds to whatever is staged, without a new low part.
    write(&mut cart, 0x1ff9, 0x01);
    dummy_read(&mut cart, 0x1ffc, 0);
    assert_eq!(bank_of(&cart), 1);
}

#[test]
fn fc_commit_reduces_a_lone_low_part_modulo_the_bank_count() {
    let mut cart = mapper(Scheme::Fc, 4096, 1);
    write(&mut cart, 0x1ff8, 0x03);
    dummy_read(&mut cart, 0x1ffc, 0);
    assert_eq!(bank_of(&cart), 0);
    let mut cart = mapper(Scheme::Fc, 4096, 2);
    write(&mut cart, 0x1ff8, 0x03);
    dummy_read(&mut cart, 0x1ffc, 0);
    assert_eq!(bank_of(&cart), 1);
}

#[test]
fn mdm_selects_in_the_menu_window_and_high_selections_lock() {
    let mut cart = mapper(Scheme::Mdm, 4096, 4);
    assert_eq!(dummy_read(&mut cart, 0x0905, 0x35), 0x35);
    assert_eq!(bank_of(&cart), 1);
    dummy_read(&mut cart, 0x0802, 0);
    assert_eq!(bank_of(&cart), 2);
    write(&mut cart, 0x0b7f, 0);
    assert_eq!(bank_of(&cart), 3);
    // A12-high addresses are not decoded.
    dummy_read(&mut cart, 0x1801, 0);
    assert_eq!(bank_of(&cart), 3);
    // 128..=255 commits modulo the bank count, then locks.
    dummy_read(&mut cart, 0x0885, 0);
    assert_eq!(bank_of(&cart), 1);
    dummy_read(&mut cart, 0x0800, 0);
    assert_eq!(bank_of(&cart), 1);
    assert!(Latches::valid(
        cart.latches,
        Scheme::Mdm,
        Geometry {
            banks: 4,
            ram_banks: 0
        }
    ));
}

#[test]
fn sb_decodes_the_low_bits_of_the_bank_window() {
    for banks in [32_u8, 64] {
        let mut cart = mapper(Scheme::Sb, 4096, banks);
        assert_eq!(bank_of(&cart), banks - 1);
        for bank in [0, 5, banks - 1, 1] {
            dummy_read(&mut cart, 0x0800 | u16::from(bank), 0);
            assert_eq!(bank_of(&cart), bank);
        }
        // Higher address bits are ignored; A12 and the A11 select are required.
        dummy_read(&mut cart, 0x0840 | 3, 0);
        assert_eq!(bank_of(&cart), 3);
        dummy_read(&mut cart, 0x0002, 0);
        dummy_read(&mut cart, 0x1802, 0);
        assert_eq!(bank_of(&cart), 3);
    }
}

#[test]
fn x07_decodes_a_selector_and_toggles_between_the_last_two_banks() {
    let mut cart = mapper(Scheme::X07, 4096, 16);
    assert_eq!(bank_of(&cart), 0);
    // A6 only matters once bank 14 or 15 is selected.
    dummy_read(&mut cart, 0x0040, 0);
    assert_eq!(bank_of(&cart), 0);
    dummy_read(&mut cart, 0x080d | (14 << 4), 0);
    assert_eq!(bank_of(&cart), 14);
    dummy_read(&mut cart, 0x0040, 0);
    assert_eq!(bank_of(&cart), 15);
    dummy_read(&mut cart, 0x0000, 0);
    assert_eq!(bank_of(&cart), 14);
    // A7 or A11 set leaves the bank alone, as does a wrong low nibble.
    dummy_read(&mut cart, 0x00c0, 0);
    dummy_read(&mut cart, 0x08c0, 0);
    dummy_read(&mut cart, 0x080c | (3 << 4), 0);
    assert_eq!(bank_of(&cart), 14);
    dummy_read(&mut cart, 0x080d | (3 << 4), 0);
    assert_eq!(bank_of(&cart), 3);
    dummy_read(&mut cart, 0x0040, 0);
    assert_eq!(bank_of(&cart), 3);
}

fn three_e_image(banks: u8, header: Option<u8>) -> Box<[u8]> {
    let mut rom: Vec<u8> = (0..banks)
        .flat_map(|bank| core::iter::repeat_n(bank, 2048))
        .collect();
    if let Some(ram_banks) = header {
        let at = rom.len() - 6;
        rom[at] = ram_banks;
    }
    rom.into()
}

#[test]
fn three_e_selects_rom_and_ram_with_split_ports() {
    let mut cart = Mapper::new(
        Scheme::ThreeE,
        three_e_image(5, None),
        [4, 0, 0, 0],
        PowerOn::default(),
        false,
    )
    .unwrap();
    assert_eq!(cart.ram().len(), 32 * 1024);
    assert_eq!(cart.peek(0x1000, 0), 0);
    assert_eq!(cart.peek(0x1800, 0), 4);
    // ROM commands wrap by bank count; the high half stays on the last bank.
    write(&mut cart, 0x003f, 7);
    assert_eq!(cart.peek(0x1000, 0), 2);
    assert_eq!(cart.peek(0x1fff, 0), 4);
    // Other TIA addresses and reads select nothing.
    write(&mut cart, 0x003d, 1);
    dummy_read(&mut cart, 0x003e, 3);
    assert_eq!(cart.peek(0x1000, 0), 2);
    assert_eq!(cart.banks()[0].unwrap().bank, Bank::Rom(2));
    // RAM command: D4-D0 pick one of 32 banks, read $1000-13FF, write $1400-17FF.
    write(&mut cart, 0x003e, 0x20 | 5);
    assert_eq!(cart.banks()[0].unwrap().bank, Bank::Ram(5));
    check_split_ports(&mut cart, 0x1400, 0x1000);
    write(&mut cart, 0x003e, 6);
    assert_eq!(cart.banks()[0].unwrap().bank, Bank::Ram(6));
    assert_ne!(cart.ram()[6 * 1024], 0x91);
    write(&mut cart, 0x003e, 5);
    assert_eq!(cart.peek(0x1000, 0), 0x91);
    // The window returns to ROM, leaving the RAM contents alone.
    write(&mut cart, 0x003f, 1);
    assert_eq!(cart.peek(0x1000, 0), 1);
    assert_eq!(cart.ram()[5 * 1024], 0x91);
}

#[test]
fn three_ex_ram_size_comes_from_the_header() {
    let mut cart = Mapper::new(
        Scheme::ThreeEx,
        three_e_image(4, Some(63)),
        [4, 0, 0, 0],
        PowerOn::default(),
        false,
    )
    .unwrap();
    assert_eq!(cart.ram().len(), 64 * 1024);
    assert_eq!(cart.ram_bank_count(), 64);
    write(&mut cart, 0x003e, 63);
    write(&mut cart, 0x1400, 0x77);
    assert_eq!(cart.ram()[63 * 1024], 0x77);
    // Selection is modulo the RAM bank count, here 64.
    write(&mut cart, 0x003e, 0xc0 | 1);
    assert_eq!(cart.banks()[0].unwrap().bank, Bank::Ram(1));
    let mut one = Mapper::new(
        Scheme::ThreeEx,
        three_e_image(4, Some(0)),
        [4, 0, 0, 0],
        PowerOn::default(),
        false,
    )
    .unwrap();
    write(&mut one, 0x003e, 9);
    assert_eq!(one.banks()[0].unwrap().bank, Bank::Ram(0));
}

#[test]
fn three_e_plus_remaps_four_kilobyte_segments() {
    let rom: Vec<u8> = (0..8_u8)
        .flat_map(|bank| core::iter::repeat_n(bank, 1024))
        .collect();
    let mut cart = Mapper::new(
        Scheme::ThreeEPlus,
        rom.into(),
        [4, 0, 0, 0],
        PowerOn::default(),
        false,
    )
    .unwrap();
    assert_eq!(cart.ram().len(), 32 * 1024);
    assert_eq!(cart.banks()[3].unwrap().bank, Bank::Rom(0));
    for slot in 0..4_u8 {
        write(&mut cart, 0x003f, slot << 6 | (6 - slot));
    }
    let seen = [0x1000, 0x1400, 0x1800, 0x1c00].map(|addr| cart.peek(addr, 0));
    assert_eq!(seen, [6, 5, 4, 3]);
    // An absent ROM bank wraps into RAM: (index - 8) modulo 64.
    write(&mut cart, 0x003f, 0x4a);
    assert_eq!(cart.banks()[1].unwrap().bank, Bank::Ram(2));
    // Each RAM segment reads its low 512 bytes and writes its high 512.
    write(&mut cart, 0x003e, 0x40 | 9);
    write(&mut cart, 0x17ff, 0x5a);
    assert_eq!(cart.ram()[9 * 512 + 511], 0x5a);
    assert_eq!(cart.peek(0x17ff, 0x11), 0x11);
    assert_eq!(cart.peek(0x15ff, 0x11), 0x5a);
    write(&mut cart, 0x1400, 0xff);
    assert_eq!(cart.peek(0x1400, 0), cart.ram()[9 * 512]);
    // Both commands share the segment selector, and the same RAM bank can be
    // mapped in two segments.
    write(&mut cart, 0x003e, 0x80 | 9);
    assert_eq!(cart.peek(0x19ff, 0), 0x5a);
    write(&mut cart, 0x003f, 0xc0 | 7);
    assert_eq!(cart.peek(0x1c00, 0), 7);
    assert!(
        cart.banks()
            .iter()
            .flatten()
            .all(|window| window.end - window.start == 1023)
    );
}

#[test]
fn three_e_plus_powers_on_with_segment_three_in_rom_bank_zero() {
    let rom: Vec<u8> = (0..8_u8)
        .flat_map(|bank| core::iter::repeat_n(bank, 1024))
        .collect();
    let a = Mapper::new(
        Scheme::ThreeEPlus,
        rom.clone().into(),
        [4, 0, 0, 0],
        PowerOn::default(),
        false,
    )
    .unwrap();
    let b = Mapper::new(
        Scheme::ThreeEPlus,
        rom.into(),
        [4, 0, 0, 0],
        PowerOn {
            seed: 7,
            ..PowerOn::default()
        },
        false,
    )
    .unwrap();
    for cart in [&a, &b] {
        assert_eq!(cart.peek(0x1c00, 0), 0);
        for window in cart.banks().into_iter().flatten() {
            assert!(matches!(window.bank, Bank::Rom(bank) if bank < 8));
        }
    }
}

fn multicart(scheme: Scheme, slice: usize, game: u8) -> Mapper {
    let games = scheme.multicart_games().unwrap();
    let rom: Vec<u8> = (0..games)
        .flat_map(|game| core::iter::repeat_n(game + 1, slice))
        .collect();
    Mapper::with_game(
        scheme,
        rom.into(),
        [4, 0, 0, 0],
        PowerOn::default(),
        false,
        game,
    )
    .unwrap()
}

#[test]
fn multicarts_mount_one_slice_and_advance_on_power_cycles() {
    for (scheme, slice) in [
        (Scheme::TwoInOne, 2048),
        (Scheme::FourInOne, 4096),
        (Scheme::EightInOne, 8192),
        (Scheme::SixteenInOne, 2048),
        (Scheme::ThirtyTwoInOne, 2048),
        (Scheme::SixtyFourInOne, 2048),
        (Scheme::OneTwentyEightInOne, 2048),
    ] {
        let games = scheme.multicart_games().unwrap();
        let mut cart = multicart(scheme, slice, 0);
        assert_eq!(cart.peek(0x1000, 0), 1);
        // Reset and the mapper itself never change the slice.
        write(&mut cart, 0x003f, 1);
        assert_eq!(cart.peek(0x1000, 0), 1);
        for expected in 1..=games {
            cart.power_cycle(PowerOn::default());
            let game = expected % games;
            assert_eq!(cart.peek(0x1000, 0), game + 1, "{scheme} game {game}");
            assert_eq!(cart.peek(0x1fff, 0), game + 1);
        }
        let selected = multicart(scheme, slice, games - 1);
        assert_eq!(selected.peek(0x1000, 0), games);
    }
}

#[test]
fn multicart_slices_run_their_own_board() {
    // 4 KiB slices are flat. 8 KiB slices boot as F8 on bank 1 and keep
    // their hotspots.
    let cart = multicart(Scheme::FourInOne, 4096, 2);
    assert_eq!(cart.banks()[0].unwrap().bank, Bank::Rom(0));
    let mut f8 = multicart(Scheme::FourInOne, 8192, 2);
    assert_eq!(f8.bank_count(), 2);
    assert_eq!(f8.peek(0x1000, 0), 3);
    assert_eq!(f8.banks()[0].unwrap().bank, Bank::Rom(1));
    dummy_read(&mut f8, 0x1ff8, 0);
    assert_eq!(f8.banks()[0].unwrap().bank, Bank::Rom(0));
    // A 32 KiB slice is F4, and the latch survives a power cycle by reset.
    let rom: Vec<u8> = (0..16_u8)
        .flat_map(|half| core::iter::repeat_n(half, 4096))
        .collect();
    let mut f4 = Mapper::with_game(
        Scheme::TwoInOne,
        rom.into(),
        [4, 0, 0, 0],
        PowerOn::default(),
        false,
        1,
    )
    .unwrap();
    assert_eq!(f4.bank_count(), 8);
    assert_eq!(f4.peek(0x1400, 0), 8);
    dummy_read(&mut f4, 0x1ff6, 0);
    assert_eq!(f4.peek(0x1400, 0), 10);
    dummy_read(&mut f4, 0x1ffb, 0);
    assert_eq!(f4.peek(0x1400, 0), 15);
    f4.power_cycle(PowerOn::default());
    assert_eq!(f4.peek(0x1400, 0), 0);
}

#[test]
fn multicart_geometry_requires_equal_supported_slices() {
    let build = |scheme: Scheme, len: usize, game: u8| {
        Mapper::with_game(
            scheme,
            vec![0; len].into(),
            [4, 0, 0, 0],
            PowerOn::default(),
            false,
            game,
        )
    };
    assert!(build(Scheme::F8, 8192, 1).is_err());
    assert!(build(Scheme::FourInOne, 16_384, 3).is_ok());
    assert!(matches!(
        build(Scheme::FourInOne, 16_384, 4),
        Err(MapperError::InvalidImage { .. })
    ));
    assert!(build(Scheme::FourInOne, 4 * 1024, 0).is_err());
    assert!(build(Scheme::FourInOne, 3 * 4096, 0).is_err());
    assert!(build(Scheme::TwoInOne, 4 * 1024, 1).is_ok());
    assert!(build(Scheme::TwoInOne, 72 * 1024, 0).is_err());
    assert!(build(Scheme::OneTwentyEightInOne, 128 * 1024, 0).is_err());
    assert!(build(Scheme::OneTwentyEightInOne, 256 * 1024, 127).is_ok());
}

#[test]
fn restored_latches_stay_within_the_mapper_geometry() {
    let geometry = |banks, ram_banks| Geometry { banks, ram_banks };
    let base = mapper(Scheme::Fc, 4096, 8).latches;
    assert!(base.valid(Scheme::Fc, geometry(8, 0)));
    let mut bad = base;
    bad.staged = 3;
    assert!(bad.valid(Scheme::Fc, geometry(1, 0)));
    bad.staged = 8;
    assert!(!bad.valid(Scheme::Fc, geometry(8, 0)));
    let mut bad = base;
    bad.staged = 1;
    assert!(!bad.valid(Scheme::F6, geometry(8, 0)));
    let mut bad = base;
    bad.flags = 1;
    assert!(!bad.valid(Scheme::F6, geometry(8, 0)));
    assert!(bad.valid(Scheme::Mdm, geometry(8, 0)));
    let mut bad = base;
    bad.game = 1;
    assert!(!bad.valid(Scheme::Fc, geometry(8, 0)));
    assert!(bad.valid(Scheme::TwoInOne, geometry(8, 0)));
    let mut cart = mapper(Scheme::ThreeEx, 2048, 4);
    write(&mut cart, 0x003e, 1);
    assert!(cart.latches.valid(Scheme::ThreeEx, geometry(4, 4)));
    assert!(!cart.latches.valid(Scheme::ThreeEx, geometry(4, 1)));
    assert!(!cart.latches.valid(Scheme::ThreeF, geometry(4, 4)));
    let mut plus = mapper(Scheme::ThreeEPlus, 1024, 8).latches;
    assert!(plus.valid(Scheme::ThreeEPlus, geometry(8, 64)));
    plus.seg[0] = 8;
    assert!(!plus.valid(Scheme::ThreeEPlus, geometry(8, 64)));
    plus.seg[0] = 0x100 | 64;
    assert!(!plus.valid(Scheme::ThreeEPlus, geometry(8, 64)));
    plus.seg[0] = 0x100 | 63;
    assert!(plus.valid(Scheme::ThreeEPlus, geometry(8, 64)));
}

#[test]
fn wd_layout_commits_on_the_first_read_after_three_cycles() {
    let mut cart = mapper(Scheme::Wd, 1024, 8);
    let windows =
        |cart: &Mapper| [0x1000, 0x1400, 0x1800, 0x1c00].map(|addr| cart.peek(addr | 0x200, 0));
    assert_eq!(windows(&cart), [0, 0, 1, 3]);
    // The hotspot read and the three cycles after it keep the old mapping.
    dummy_read(&mut cart, 0x0032, 0);
    for _ in 0..3 {
        dummy_read(&mut cart, 0x0001, 0);
        assert_eq!(windows(&cart), [0, 0, 1, 3]);
    }
    // The next read, even in TIA space, commits before it is sourced.
    dummy_read(&mut cart, 0x0001, 0);
    assert_eq!(windows(&cart), [4, 5, 6, 7]);
    assert_eq!(
        cart.banks().map(|w| w.unwrap().bank),
        [4, 5, 6, 7].map(Bank::Rom)
    );
    // The low nibble is reduced modulo eight.
    dummy_read(&mut cart, 0x003f, 0);
    for _ in 0..4 {
        dummy_read(&mut cart, 0x1400, 0);
    }
    assert_eq!(windows(&cart), [6, 0, 5, 1]);
    // Writes count as cycles but never commit; a later hotspot read replaces
    // the pending layout and its timestamp.
    dummy_read(&mut cart, 0x0031, 0);
    for _ in 0..6 {
        write(&mut cart, 0x0002, 0);
    }
    assert_eq!(windows(&cart), [6, 0, 5, 1]);
    // An expired request commits before a new hotspot read is applied.
    dummy_read(&mut cart, 0x0033, 0);
    assert_eq!(windows(&cart), [0, 1, 2, 3]);
    for _ in 0..3 {
        dummy_read(&mut cart, 0x0001, 0);
    }
    assert_eq!(windows(&cart), [0, 1, 2, 3]);
    dummy_read(&mut cart, 0x0001, 0);
    assert_eq!(windows(&cart), [7, 4, 2, 3]);
    // A hotspot read inside the delay replaces the selection and the clock.
    dummy_read(&mut cart, 0x0034, 0);
    dummy_read(&mut cart, 0x0035, 0);
    for _ in 0..3 {
        dummy_read(&mut cart, 0x0001, 0);
    }
    assert_eq!(windows(&cart), [7, 4, 2, 3]);
    dummy_read(&mut cart, 0x0001, 0);
    assert_eq!(windows(&cart), [0, 1, 7, 6]);
}

#[test]
fn wd_ram_ports_overlay_every_layout() {
    let mut cart = mapper(Scheme::Wd, 1024, 8);
    assert_eq!(cart.ram().len(), 64);
    check_split_ports(&mut cart, 0x1040, 0x1000);
    check_split_ports(&mut cart, 0x107f, 0x103f);
    dummy_read(&mut cart, 0x0032, 0);
    for _ in 0..4 {
        dummy_read(&mut cart, 0x1400, 0);
    }
    assert_eq!(cart.peek(0x103f, 0), 0x91);
    assert_eq!(cart.peek(0x1080, 0), 4);
}

#[test]
fn wd_swapped_image_trades_its_second_and_third_blocks() {
    let mut rom = vec![0xee; 8195];
    for block in 0..8 {
        rom[block * 1024..][..1024].fill(u8::try_from(block).unwrap());
    }
    let cart = Mapper::new(
        Scheme::WdSw,
        rom.into(),
        [4, 0, 0, 0],
        PowerOn::default(),
        false,
    )
    .unwrap();
    assert_eq!(cart.bank_count(), 8);
    // Layout 0 shows banks 0, 0, 1, 3 and the swap puts block 2 behind bank 3.
    assert_eq!(
        [0x1080, 0x1480, 0x1800, 0x1c00].map(|addr| cart.peek(addr, 0)),
        [0, 0, 1, 2]
    );
}

fn fa2_image(banks: u8, len: usize, offset: usize) -> Box<[u8]> {
    let mut rom = vec![0; len];
    rom[..offset].fill(0xaa);
    for bank in 0..usize::from(banks) {
        rom[offset + bank * 4096..][..4096].fill(u8::try_from(bank).unwrap() + 1);
    }
    rom.into()
}

fn fa2(banks: u8, len: usize, offset: usize) -> Mapper {
    Mapper::new(
        Scheme::Fa2,
        fa2_image(banks, len, offset),
        [4, 0, 0, 0],
        PowerOn::default(),
        false,
    )
    .unwrap()
}

#[test]
fn fa2_containers_and_hotspots() {
    for (banks, len, offset) in [
        (6, 24_576, 0),
        (7, 28_672, 0),
        (7, 29_696, 1024),
        (7, 32_768, 1024),
    ] {
        let mut cart = fa2(banks, len, offset);
        assert_eq!(cart.bank_count(), u16::from(banks));
        assert_eq!(cart.peek(0x1400, 0), 1);
        for bank in 0..banks {
            dummy_read(&mut cart, 0x1ff5 + u16::from(bank), 0);
            assert_eq!(
                cart.peek(0x1400, 0),
                bank % banks.min(6 + u8::from(banks == 7)) + 1
            );
        }
        check_split_ports(&mut cart, 0x10ff, 0x11ff);
    }
    // Stella-style wrap: $1FFB selects bank 0 on a six-bank image.
    let mut cart = fa2(6, 24_576, 0);
    dummy_read(&mut cart, 0x1ff8, 0);
    dummy_read(&mut cart, 0x1ffb, 0);
    assert_eq!(cart.peek(0x1400, 0), 1);
    // A 32 KiB container must be zero from 29 KiB.
    let mut image = fa2_image(7, 32_768, 1024).into_vec();
    image[30_000] = 1;
    assert!(
        Mapper::new(
            Scheme::Fa2,
            image.into(),
            [4, 0, 0, 0],
            PowerOn::default(),
            false
        )
        .is_err()
    );
}

#[test]
fn fa2_flash_commands_complete_after_their_budget() {
    let mut cart = fa2(7, 28_672, 0);
    assert_eq!(cart.flash.as_ref().unwrap().bytes(), [0xff; 256]);
    let wait = |cart: &mut Mapper, cycles: u64| {
        for _ in 0..cycles {
            dummy_read(cart, 0x1500, 0);
        }
    };
    // Flash write: RAM offset 255 holds the command, offset 0 the data.
    write(&mut cart, 0x1000, 0x42);
    write(&mut cart, 0x10ff, 2);
    assert_eq!(cart.peek(0x1ff4, 0) & 0x40, 0);
    let first = dummy_read(&mut cart, 0x1ff4, 0);
    assert_eq!(first, 0x41, "D6 reports busy, other bits come from ROM");
    wait(&mut cart, 120_512 - 2);
    assert_eq!(dummy_read(&mut cart, 0x1ff4, 0), 0x41);
    assert_eq!(cart.flash.as_ref().unwrap().bytes()[0], 0xff);
    assert_eq!(dummy_read(&mut cart, 0x1ff4, 0), 0x01);
    assert_eq!(cart.flash.as_ref().unwrap().bytes()[0], 0x42);
    assert_eq!(cart.ram()[255], 0);
    // Flash read brings the data back after 0.5 ms.
    write(&mut cart, 0x1000, 0x99);
    write(&mut cart, 0x10ff, 1);
    dummy_read(&mut cart, 0x1ff4, 0);
    wait(&mut cart, 597 - 2);
    assert_eq!(dummy_read(&mut cart, 0x1ff4, 0), 0x41);
    assert_eq!(dummy_read(&mut cart, 0x1ff4, 0), 0x01);
    assert_eq!(cart.ram()[0], 0x42);
    assert_eq!(cart.ram()[255], 0);
    // Other command bytes start nothing.
    write(&mut cart, 0x10ff, 7);
    assert_eq!(dummy_read(&mut cart, 0x1ff4, 0), 0x01);
    // Six-bank images have no flash port.
    let mut six = fa2(6, 24_576, 0);
    write(&mut six, 0x10ff, 2);
    assert_eq!(dummy_read(&mut six, 0x1ff4, 0), 1);
    assert!(six.flash.is_some());
}

#[test]
fn cm_snoops_swcha_for_bank_and_ram() {
    let mut cart = mapper(Scheme::Cm, 4096, 4);
    assert_eq!(cart.banks()[0].unwrap().bank, Bank::Rom(3));
    assert_eq!(cart.peek(0x1000, 0), 3);
    write(&mut cart, 0x0280, 0x12);
    assert_eq!(cart.peek(0x1000, 0), 2);
    assert_eq!(cart.banks()[1].unwrap().bank, Bank::Rom(2));
    // D4 low maps RAM over the upper half for reads only.
    write(&mut cart, 0x0280, 0x02);
    assert_eq!(cart.banks()[1].unwrap().bank, Bank::Ram(0));
    let seeded = cart.peek(0x1800, 0);
    write(&mut cart, 0x1800, seeded ^ 0xff);
    assert_eq!(cart.peek(0x1800, 0), seeded);
    assert_eq!(cart.peek(0x1000, 0), 2);
    // D5 high also enables writes, and the same address is read and written.
    write(&mut cart, 0x0280, 0x22);
    write(&mut cart, 0x1fff, 0x5a);
    assert_eq!(cart.peek(0x1fff, 0), 0x5a);
    assert_eq!(cart.ram()[0x7ff], 0x5a);
    dummy_read(&mut cart, 0x1fff, 0x11);
    assert_eq!(cart.ram()[0x7ff], 0x5a);
    // D5 without D4 low does nothing, and only exactly $0280 is decoded.
    write(&mut cart, 0x0280, 0x30);
    assert_eq!(cart.peek(0x1fff, 0), 0);
    write(&mut cart, 0x0281, 0x00);
    write(&mut cart, 0x0680, 0x00);
    assert_eq!(cart.banks()[1].unwrap().bank, Bank::Rom(0));
}

fn four_a_fifty() -> Mapper {
    // Low 64 KiB: page p holds p. High 64 KiB: page p holds 255 - p.
    let mut rom = vec![0; 131_072];
    for page in 0..256_usize {
        rom[page * 256..][..256].fill(u8::try_from(page).unwrap());
        rom[65_536 + page * 256..][..256].fill(255 - u8::try_from(page).unwrap());
    }
    Mapper::new(
        Scheme::S4A50,
        rom.into(),
        [4, 0, 0, 0],
        PowerOn::default(),
        false,
    )
    .unwrap()
}

fn arm(cart: &mut Mapper) {
    // A previous write in $0000-01FF with D7-D5 = 011.
    write(cart, 0x0080, 0x60);
}

#[test]
fn four_a_fifty_decodes_console_accesses_after_a_011_cycle() {
    let mut cart = four_a_fifty();
    assert_eq!(cart.peek(0x1000, 0), 0);
    assert_eq!(cart.peek(0x1800, 0), 255);
    assert_eq!(cart.peek(0x1e00, 0), 255);
    assert_eq!(cart.peek(0x1f00, 0), 0, "the last H page is fixed");
    // Without the arming cycle nothing is decoded.
    dummy_read(&mut cart, 0x0e03, 0);
    assert_eq!(cart.peek(0x1000, 0), 0);
    // Previous D7-D5 other than 011, or a previous address in console space
    // outside $0000-01FF, leaves the bank alone.
    write(&mut cart, 0x0080, 0x40);
    dummy_read(&mut cart, 0x0e03, 0);
    write(&mut cart, 0x0280, 0x60);
    dummy_read(&mut cart, 0x0e03, 0);
    assert_eq!(cart.peek(0x1000, 0), 0);
    arm(&mut cart);
    dummy_read(&mut cart, 0x0e03, 0);
    assert_eq!(cart.peek(0x1000, 0), 24, "low slice 3 of L");
    // A cartridge-space previous cycle also arms it, and the arming lasts one cycle.
    write(&mut cart, 0x1000, 0x60);
    dummy_read(&mut cart, 0x0c05, 0);
    assert_eq!(cart.peek(0x1e00, 0), 250);
    dummy_read(&mut cart, 0x0c09, 0);
    assert_eq!(cart.peek(0x1e00, 0), 250);
    arm(&mut cart);
    dummy_read(&mut cart, 0x0f02, 0);
    assert_eq!(cart.peek(0x1800, 0), 255 - 16);
    assert_eq!(cart.banks()[1].unwrap().bank, Bank::Rom(2));
    // Toggles flip bits 11 and 12 of the slice offset.
    for (address, window, expected) in [
        (0x0400, 0x1000, 16),
        (0x0500, 0x1000, 0),
        (0x0800, 0x1800, 231),
        (0x0900, 0x1800, 247),
    ] {
        arm(&mut cart);
        dummy_read(&mut cart, address, 0);
        assert_eq!(cart.peek(window, 0), expected, "{address:04x}");
    }
}

#[test]
fn four_a_fifty_ram_windows_and_aliases() {
    let mut cart = four_a_fifty();
    assert_eq!(cart.ram().len(), 32 * 1024);
    arm(&mut cart);
    dummy_read(&mut cart, 0x0e43, 0);
    assert_eq!(cart.banks()[0].unwrap().bank, Bank::Ram(3));
    write(&mut cart, 0x1005, 0x77);
    assert_eq!(cart.ram()[3 * 2048 + 5], 0x77);
    assert_eq!(cart.peek(0x1005, 0), 0x77);
    arm(&mut cart);
    dummy_read(&mut cart, 0x0f42, 0);
    assert_eq!(cart.banks()[1].unwrap().bank, Bank::Ram(2));
    write(&mut cart, 0x1dff, 0x31);
    assert_eq!(cart.ram()[2 * 2048 + 0x5ff], 0x31);
    arm(&mut cart);
    dummy_read(&mut cart, 0x0d05, 0);
    assert_eq!(cart.banks()[2].unwrap().bank, Bank::Ram(5));
    write(&mut cart, 0x1e10, 0x44);
    assert_eq!(cart.ram()[5 * 256 + 0x10], 0x44);
    // The fixed page is always ROM and a write there changes nothing.
    write(&mut cart, 0x1f00, 0x99);
    assert_eq!(cart.peek(0x1f00, 0), 0);
    // A fixed-page access after an arming cycle rewrites the page's low nibble
    // from A3 and A6-A4 and keeps RAM.
    arm(&mut cart);
    dummy_read(&mut cart, 0x1f58, 0);
    assert_eq!(cart.banks()[2].unwrap().bank, Bank::Ram(0x0d));
    // Unconditional aliases: $0074/$0075 pick the high page from the data
    // and $0078 the low or middle slice from D7-D4.
    write(&mut cart, 0x0074, 0x07);
    assert_eq!(cart.banks()[2].unwrap().bank, Bank::Rom(7));
    write(&mut cart, 0x0075, 0xff);
    assert_eq!(cart.banks()[2].unwrap().bank, Bank::Ram(0x7f));
    write(&mut cart, 0x0078, 0x02);
    assert_eq!(cart.banks()[0].unwrap().bank, Bank::Rom(2));
    write(&mut cart, 0x007b, 0x45);
    assert_eq!(cart.banks()[0].unwrap().bank, Bank::Ram(5));
    write(&mut cart, 0x0078, 0x95);
    assert_eq!(cart.banks()[1].unwrap().bank, Bank::Rom(21));
    write(&mut cart, 0x0078, 0xc3);
    assert_eq!(cart.banks()[1].unwrap().bank, Bank::Ram(3));
    write(&mut cart, 0x0078, 0x2f);
    assert_eq!(cart.banks()[1].unwrap().bank, Bank::Ram(3));
}

#[test]
fn four_a_fifty_mirrors_short_images() {
    let rom = vec![0x5a; 32_768];
    let cart = Mapper::new(
        Scheme::S4A50,
        rom.into(),
        [4, 0, 0, 0],
        PowerOn::default(),
        false,
    )
    .unwrap();
    assert_eq!(cart.peek(0x1f00, 0), 0x5a);
    assert!(
        Mapper::new(
            Scheme::S4A50,
            vec![0; 40_000].into(),
            [4, 0, 0, 0],
            PowerOn::default(),
            false
        )
        .is_err()
    );
}

#[test]
fn tier2_latches_are_bounded() {
    let geometry = |banks, ram_banks| Geometry { banks, ram_banks };
    let mut wd = mapper(Scheme::Wd, 1024, 8).latches;
    assert!(wd.valid(Scheme::Wd, geometry(8, 0)));
    wd.flags = 1;
    assert!(!wd.valid(Scheme::Wd, geometry(8, 0)) || wd.seg[0] == 0);
    wd.stamp = 5;
    wd.mark = 9;
    assert!(!wd.valid(Scheme::Wd, geometry(8, 0)));
    wd.mark = 4;
    wd.seg[0] = 8;
    assert!(!wd.valid(Scheme::Wd, geometry(8, 0)));
    wd.seg[0] = 7;
    assert!(wd.valid(Scheme::Wd, geometry(8, 0)));
    assert!(!wd.valid(Scheme::Cm, geometry(4, 0)));
    let mut fa = fa2(7, 28_672, 0).latches;
    assert!(fa.valid(Scheme::Fa2, geometry(7, 0)));
    fa.flags = 1;
    assert!(!fa.valid(Scheme::Fa2, geometry(7, 0)));
    fa.seg[0] = 2;
    fa.mark = 1;
    assert!(fa.valid(Scheme::Fa2, geometry(7, 0)));
    let mut cm = mapper(Scheme::Cm, 4096, 4).latches;
    cm.flags = 2;
    assert!(!cm.valid(Scheme::Cm, geometry(4, 0)));
    cm.flags = 3;
    assert!(cm.valid(Scheme::Cm, geometry(4, 0)));
    let mut big = four_a_fifty().latches;
    assert!(big.valid(Scheme::S4A50, geometry(32, 0)));
    big.seg[0] = 0x0801;
    assert!(!big.valid(Scheme::S4A50, geometry(32, 0)));
    big.seg[0] = 0x8000;
    assert!(big.valid(Scheme::S4A50, geometry(32, 0)));
    big.flags = 1;
    assert!(!big.valid(Scheme::S4A50, geometry(32, 0)));
    big.seg[0] = 0x7800;
    assert!(big.valid(Scheme::S4A50, geometry(32, 0)));
    big.last_addr = 0x2000;
    assert!(!big.valid(Scheme::S4A50, geometry(32, 0)));
    let mut plain = mapper(Scheme::F8, 4096, 2).latches;
    plain.stamp = 1;
    assert!(!plain.valid(Scheme::F8, geometry(2, 0)));
}

/// Two program banks filled with $10 and $20, then a display ROM whose byte k
/// is `7 * k + 3` modulo 256.
fn dpc_image() -> Box<[u8]> {
    let mut rom = vec![0x10; 4096];
    rom.extend([0x20; 4096]);
    rom.extend((0..2048_usize).map(|k| u8::try_from((7 * k + 3) % 256).unwrap()));
    rom.into()
}

fn display(k: usize) -> u8 {
    u8::try_from((7 * k + 3) % 256).unwrap()
}

fn dpc() -> Mapper {
    Mapper::new(
        Scheme::Dpc,
        dpc_image(),
        [4, 0, 0, 0],
        PowerOn::default(),
        false,
    )
    .unwrap()
}

/// Ticks per second at which one oscillator clock is exactly eight ticks.
const DPC_TICKS: u64 = 160_000;

/// Read a chip register or ROM address with the data bus at `bus`.
fn dpc_read(cart: &mut Mapper, address: u16) -> u8 {
    dummy_read(cart, address, 0xaa)
}

/// The next random value after `r`, from the feedback rule of note 10.
fn next_random(r: u8) -> u8 {
    let tap = |bit: u8| (r >> bit) & 1;
    let feedback = 1 ^ (tap(7) ^ tap(5) ^ tap(4) ^ tap(3));
    (r << 1) | feedback
}

#[test]
fn dpc_image_geometry_and_program_banks() {
    for len in [10_240, 10_495, 10_496] {
        let image: Box<[u8]> = vec![0; len].into();
        assert!(Mapper::new(Scheme::Dpc, image, [4; 4], PowerOn::default(), false).is_ok());
    }
    for len in [8192, 10_239, 10_497] {
        let image: Box<[u8]> = vec![0; len].into();
        assert!(matches!(
            Mapper::new(Scheme::Dpc, image, [4; 4], PowerOn::default(), false),
            Err(MapperError::InvalidImage { .. })
        ));
    }
    // The trailing bytes of a 10 495-byte dump belong to no board.
    let mut long = dpc_image().into_vec();
    long.extend([0xee; 255]);
    let trailing =
        Mapper::new(Scheme::Dpc, long.into(), [4; 4], PowerOn::default(), false).unwrap();
    let mut cart = dpc();
    for address in [0x1080, 0x1ff0, 0x1fc0] {
        assert_eq!(trailing.peek(address, 0), cart.peek(address, 0));
    }
    // Bank 1 is mapped at power-on; $1FF8 and $1FF9 select the banks.
    assert_eq!(cart.peek(0x1080, 0), 0x20);
    assert_eq!(
        cart.banks()[0],
        Some(BankWindow {
            start: 0x1080,
            end: 0x1fff,
            bank: Bank::Rom(1)
        })
    );
    assert_eq!(dummy_read(&mut cart, 0x1ff8, 0), 0x10);
    assert_eq!(cart.peek(0x1400, 0), 0x10);
    assert_eq!(dummy_read(&mut cart, 0x1ff9, 0), 0x20);
    assert_eq!(cart.peek(0x1400, 0), 0x20);
    assert_eq!(cart.dpc_music_level(), Some(0));
    assert_eq!(mapper(Scheme::F8, 4096, 2).dpc_music_level(), None);
}

#[test]
fn dpc_random_numbers_clock_on_cartridge_accesses() {
    let mut cart = dpc();
    let mut expected = 1;
    for i in 0..300_u16 {
        expected = next_random(expected);
        // $1000–1003 all show the generator.
        assert_eq!(dpc_read(&mut cart, 0x1000 + (i & 3)), expected, "{i}");
    }
    assert_eq!(next_random(1), 3);
    write(&mut cart, 0x1070, 0x55);
    assert_eq!(cart.latches.dpc.rng, 1);
    assert_eq!(dpc_read(&mut cart, 0x1001), 3);
    assert_eq!(dpc_read(&mut cart, 0x1002), 7);
    // Ordinary program reads, A12-low cycles and peeks leave it alone.
    dpc_read(&mut cart, 0x1400);
    dpc_read(&mut cart, 0x1fbf);
    dummy_read(&mut cart, 0x0080, 0);
    write(&mut cart, 0x0080, 1);
    cart.peek(0x1000, 0);
    assert_eq!(cart.latches.dpc.rng, 7);
    // The last 64 bytes of the program window, cartridge writes and the
    // other registers each clock it once.
    dpc_read(&mut cart, 0x1fc0);
    assert_eq!(cart.latches.dpc.rng, next_random(7));
    write(&mut cart, 0x1500, 0);
    write(&mut cart, 0x1040, 0);
    dpc_read(&mut cart, 0x1004);
    dpc_read(&mut cart, 0x1008);
    dpc_read(&mut cart, 0x1ff0);
    let mut r = next_random(7);
    for _ in 0..5 {
        r = next_random(r);
    }
    assert_eq!(cart.latches.dpc.rng, r);
    write(&mut cart, 0x1077, 0);
    assert_eq!(cart.latches.dpc.rng, 1);
    // Writes to $1078–107F and $1060–106F do not reseed.
    for address in [0x1078, 0x107f, 0x1060, 0x106f] {
        write(&mut cart, address, 0);
    }
    assert_eq!(
        cart.latches.dpc.rng,
        next_random(next_random(next_random(next_random(1))))
    );
}

#[test]
fn dpc_fetchers_count_down_and_raise_flags() {
    let mut cart = dpc();
    write(&mut cart, 0x1050, 0x05);
    write(&mut cart, 0x1058, 0x01);
    write(&mut cart, 0x1040, 5);
    write(&mut cart, 0x1048, 2);
    assert_eq!(cart.latches.dpc.counter[0], 0x105);
    // The low byte equals top: the flag rises before the data is returned.
    assert_eq!(dpc_read(&mut cart, 0x1008), display(2047 - 0x105));
    assert_eq!(cart.latches.dpc.counter[0], 0x104);
    assert_eq!(dpc_read(&mut cart, 0x1010), display(2047 - 0x104));
    // The flag read shows $FF until the low byte reaches bottom.
    assert_eq!(dpc_read(&mut cart, 0x1038), 0xff);
    assert_eq!(cart.latches.dpc.counter[0], 0x102);
    // Low byte two equals bottom: the flag falls.
    assert_eq!(dpc_read(&mut cart, 0x1038), 0);
    assert_eq!(dpc_read(&mut cart, 0x1010), 0);
    assert_eq!(dpc_read(&mut cart, 0x1038), 0);
    assert_eq!(cart.latches.dpc.counter[0], 0x0ff);
    // The zero functions still count.
    assert_eq!(dpc_read(&mut cart, 0x1018), 0);
    assert_eq!(dpc_read(&mut cart, 0x1020), 0);
    assert_eq!(cart.latches.dpc.counter[0], 0x0fd);
    // Other fetchers are separate; the index is the low address bits.
    write(&mut cart, 0x1052, 0x40);
    assert_eq!(dpc_read(&mut cart, 0x100a), display(2047 - 0x40));
    assert_eq!(cart.latches.dpc.counter[2], 0x3f);
    assert_eq!(cart.latches.dpc.counter[0], 0x0fd);
    // A top write clears the flag; an equal top and bottom raises it.
    write(&mut cart, 0x1040, 0x77);
    write(&mut cart, 0x1048, 0x77);
    write(&mut cart, 0x1050, 0x77);
    dpc_read(&mut cart, 0x1038);
    assert_eq!(cart.latches.dpc.flags & 1, 1);
    write(&mut cart, 0x1040, 0x10);
    assert_eq!(cart.latches.dpc.flags & 1, 0);
    // The counter wraps modulo 2048 and a high write keeps the low byte.
    write(&mut cart, 0x1050, 0);
    write(&mut cart, 0x1058, 0);
    dpc_read(&mut cart, 0x1038);
    assert_eq!(cart.latches.dpc.counter[0], 0x7ff);
    write(&mut cart, 0x1058, 0xfe);
    assert_eq!(cart.latches.dpc.counter[0], 0x6ff);
    // Debugger peeks change nothing and see the current state.
    let before = cart.latches.dpc.counter;
    assert_eq!(cart.peek(0x1008, 0), display(2047 - 0x6ff));
    assert_eq!(cart.latches.dpc.counter, before);
    // Registers not read at $1040 and up come from the open bus.
    assert_eq!(dpc_read(&mut cart, 0x1040), 0xaa);
}

#[test]
fn dpc_music_fetchers_follow_the_oscillator() {
    let mut cart = dpc();
    for (fetcher, top, bottom) in [(5_u16, 3, 1), (6, 3, 0), (7, 3, 0)] {
        write(&mut cart, 0x1040 + fetcher, top);
        write(&mut cart, 0x1048 + fetcher, bottom);
        write(&mut cart, 0x1058 + fetcher, 0x10);
        // In music mode the low write selects the top value.
        write(&mut cart, 0x1050 + fetcher, 0x77);
        assert_eq!(cart.latches.dpc.counter[usize::from(fetcher)], 3);
    }
    let level = |cart: &mut Mapper, at: u64| {
        cart.clock(at, DPC_TICKS);
        let level = dpc_read(cart, 0x1004);
        for i in 5..8 {
            assert_eq!(dpc_read(cart, 0x1000 + i), level);
        }
        level
    };
    // Eight ticks per clock: fetcher 5 counts 3, 2, 1, 0, 3 and is gated
    // above its bottom of one; the others are gated above zero.
    assert_eq!(level(&mut cart, 0), 15);
    assert_eq!(level(&mut cart, 8), 15);
    assert_eq!(level(&mut cart, 16), 11);
    assert_eq!(level(&mut cart, 24), 0);
    assert_eq!(level(&mut cart, 32), 15);
    assert_eq!(cart.dpc_music_level(), Some(15));
    // Many clocks at once land on the same phase as stepping.
    assert_eq!(level(&mut cart, 32 + 8 * 4000 + 16), 11);
    assert_eq!(cart.latches.dpc.counter[5], 1);
    // Reading a music fetcher's data does not move its counter.
    dpc_read(&mut cart, 0x100d);
    assert_eq!(cart.latches.dpc.counter[5], 1);
    // Fetcher 6 leaves music mode: it counts on reads and drops out of the sum.
    write(&mut cart, 0x105e, 0x00);
    assert_eq!(level(&mut cart, 32 + 8 * 4000 + 16), 6);
    dpc_read(&mut cart, 0x100e);
    assert_eq!(cart.latches.dpc.counter[6], 0);
}

#[test]
fn dpc_oscillator_is_independent_of_how_reads_split_time() {
    let setup = || {
        let mut cart = dpc();
        write(&mut cart, 0x1045, 100);
        write(&mut cart, 0x104d, 30);
        write(&mut cart, 0x105d, 0x15);
        write(&mut cart, 0x1055, 0);
        assert_eq!(cart.latches.dpc.counter[5], 0x564);
        cart
    };
    let mut stepped = setup();
    for tick in (5..=40_000).step_by(5) {
        stepped.clock(tick, DPC_TICKS);
        dpc_read(&mut stepped, 0x1004);
    }
    let mut once = setup();
    once.clock(40_000, DPC_TICKS);
    dpc_read(&mut once, 0x1004);
    // 5 000 clocks of period 101 from 100: 5000 mod 101 is 51, so 100 - 51.
    assert_eq!(once.latches.dpc.counter[5], 0x531);
    assert_eq!(stepped.latches.dpc.counter, once.latches.dpc.counter);
    assert_eq!(stepped.latches.dpc.phase, once.latches.dpc.phase);
    assert_eq!(stepped.latches.dpc.flags, once.latches.dpc.flags);
    // A top of zero holds zero; a start above top runs down through zero.
    let mut cart = setup();
    write(&mut cart, 0x1045, 0);
    cart.clock(80, DPC_TICKS);
    assert_eq!(dpc_read(&mut cart, 0x1004), 0);
    assert_eq!(cart.latches.dpc.counter[5], 0x500);
    write(&mut cart, 0x1045, 9);
    write(&mut cart, 0x1055, 0);
    assert_eq!(cart.latches.dpc.counter[5], 0x509);
    // Eleven clocks down from nine wrap once, through zero and back to top.
    cart.clock(80 + 8 * 11, DPC_TICKS);
    dpc_read(&mut cart, 0x1004);
    assert_eq!(cart.latches.dpc.counter[5] & 0xff, 8);
}

#[test]
fn dpc_latches_are_bounded() {
    let geometry = Geometry {
        banks: 2,
        ram_banks: 0,
    };
    let mut cart = dpc();
    assert!(cart.latches.valid(Scheme::Dpc, geometry));
    let base = cart.latches;
    let mut bad = base;
    bad.dpc.counter[3] = 2048;
    assert!(!bad.valid(Scheme::Dpc, geometry));
    bad.dpc.counter[3] = 2047;
    assert!(bad.valid(Scheme::Dpc, geometry));
    bad.dpc.music = 1;
    assert!(!bad.valid(Scheme::Dpc, geometry));
    bad.dpc.music = 0x80;
    assert!(bad.valid(Scheme::Dpc, geometry));
    let mut bad = base;
    bad.dpc.phase = 161_079_525;
    assert!(!bad.valid(Scheme::Dpc, geometry));
    // Another board carries no chip state; the chip needs its seed state.
    assert!(!base.valid(Scheme::F8, geometry));
    let plain = mapper(Scheme::F8, 4096, 2).latches;
    assert!(plain.valid(Scheme::F8, geometry));
    assert_eq!(plain.dpc.rng, 0);
    // A restore round-trips the chip state.
    write(&mut cart, 0x1050, 9);
    let saved = cart.latches;
    write(&mut cart, 0x1050, 1);
    cart.restore(&saved);
    assert_eq!(cart.latches.dpc.counter[0], 9);
}
