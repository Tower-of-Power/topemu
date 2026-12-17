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
    let mut cart = mapper(Scheme::Fe, 4096, 2);
    dummy_read(&mut cart, 0x01fe, 0x20);
    assert_eq!(cart.peek(0x1000, 0), 0);
    assert_eq!(dummy_read(&mut cart, 0x1000, 0x20), 0);
    assert_eq!(cart.peek(0x1000, 0), 1);
    dummy_read(&mut cart, 0x01fe, 0);
    dummy_read(&mut cart, 0x01fe, 0x20);
    assert_eq!(cart.peek(0x1000, 0), 0);
    dummy_read(&mut cart, 0x0080, 0);
    assert_eq!(cart.peek(0x1000, 0), 0);
    write(&mut cart, 0x01fe, 0x20);
    write(&mut cart, 0x0080, 0x00);
    assert_eq!(cart.peek(0x1000, 0), 1);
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
