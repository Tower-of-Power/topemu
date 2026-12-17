// SPDX-License-Identifier: MPL-2.0
use alloc::{vec, vec::Vec};
use top_6502::{AccessKind, Direction};
use top_state::file::PowerOn;

use super::*;

fn mapper(scheme: Scheme, bank_size: usize, banks: usize) -> Mapper {
    let rom = (0..banks)
        .flat_map(|bank| core::iter::repeat_n(u8::try_from(bank).unwrap(), bank_size))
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
        for bank in 0..u16::try_from(banks).unwrap() {
            assert_eq!(
                dummy_read(&mut cart, base + bank + 0xe000, 0xff),
                u8::try_from(bank).unwrap()
            );
            assert_eq!(cart.peek(0x1400, 0xff), u8::try_from(bank).unwrap());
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
    for (slot, &addr) in starts[..3].iter().enumerate() {
        for bank in [7, 0] {
            assert_eq!(
                dummy_read(
                    &mut cart,
                    0x1fe0 + u16::try_from(slot).unwrap() * 8 + bank,
                    0xff
                ),
                7
            );
            assert_eq!(cart.peek(addr, 0xff), u8::try_from(bank).unwrap());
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
        assert_eq!(cart.peek(0x1a00, 0xff), u8::try_from(banks).unwrap() - 1);
        if banks == 4 {
            // Select a nonzero bank before checking the inert hotspots.
            dummy_read(&mut cart, 0x1fe6, 0xff);
            assert_eq!(cart.peek(0x1000, 0xff), 2);
        }
        for (i, bank) in expected.into_iter().enumerate() {
            assert_eq!(
                dummy_read(&mut cart, 0x1fe0 + u16::try_from(i).unwrap(), 0xff),
                u8::try_from(banks).unwrap() - 1
            );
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
            dummy_read(&mut cart, 0x1fe8 + high, 0xff);
            write(&mut cart, 0x18ff, u8::try_from(high).unwrap() + 0x40);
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
