// SPDX-License-Identifier: MPL-2.0
use alloc::{vec, vec::Vec};
use core::num::NonZeroU64;

use top_bus::HackId;
use top_cart::lynx::{
    Eeprom, EepromChip, EepromOrg, Geometry, HeaderError, ResolveError, ResolveOptions, SaveError,
    SaveWarning, e2p_read_word_le, resolve,
};
use top_state::file::Error;

use super::{
    super::{
        Lynx, LynxBoot, LynxClaim, LynxConfig, LynxError, LynxInput, LynxModel, check_lynx_claim,
        tests::{before_access, boot, check_tie, positional, until},
    },
    Cart, CartAccess, CartPins, EEPROM_BUSY_POLLS, EepromPhase, LynxSaveError,
};
use crate::System;

fn pins(strobe: bool, serial_data: bool, audin: Option<bool>) -> CartPins {
    CartPins {
        strobe,
        serial_data,
        audin,
    }
}

fn shift(cart: &mut Cart, block: u8, audin: Option<bool>) {
    for bit in (0..8).rev() {
        let data = block & (1 << bit) != 0;
        cart.pins(pins(false, data, audin));
        cart.pins(pins(true, data, audin));
    }
    cart.pins(pins(false, false, audin));
}

fn fixture(payload: &[u8], geometry: Geometry) -> Cart {
    let checked = resolve(
        payload,
        ResolveOptions {
            geometry: Some(geometry),
            ..ResolveOptions::default()
        },
    )
    .unwrap();
    Cart::from_resolved(&checked)
}

#[test]
fn lynx_cartridge_rom_addressing_all_geometries() {
    const BLOCK: u8 = 0xa5;
    for page in [256, 512, 1024, 2048] {
        let size = usize::from(page) * 256;
        let block = usize::from(BLOCK) * usize::from(page);
        for audin in [false, true] {
            let mut payload = vec![0; if audin { 2 * size } else { size }];
            payload[block] = 0x21;
            payload[block + usize::from(page) - 1] = 0x32;
            if audin {
                payload[size + block] = 0x43;
                payload[size + block + usize::from(page) - 1] = 0x54;
            }
            let mut cart = fixture(&payload, Geometry::standard(page, 0, audin));
            shift(&mut cart, BLOCK, Some(true));
            for offset in 0..2048 {
                let value = match offset & (page - 1) {
                    0 if audin => 0x43,
                    0 => 0x21,
                    last if last == page - 1 && audin => 0x54,
                    last if last == page - 1 => 0x32,
                    _ => 0,
                };
                assert_eq!(cart.access(0, CartAccess::Read), value);
            }
            assert_eq!(cart.counter.offset, 0);
            cart.pins(pins(false, false, None)); // U-2253 provisional input behavior.
            assert_eq!(cart.peek(0), 0x21);
            assert_eq!(cart.access(1, CartAccess::Read), 0xff);
            assert_eq!(cart.counter.offset, 1);
        }
    }
}

#[test]
fn lynx_cart0_cart1_and_audin_select_independent_banks() {
    let mut payload = vec![0; 2 * (65_536 + 131_072)];
    // The legacy container stores Bank 0, Bank 1, Bank 0A, Bank 1A.
    for (offset, marker) in [(0, 0x20), (65_536, 0x30), (196_608, 0x40), (262_144, 0x50)] {
        payload[offset] = marker;
        payload[offset + 1] = marker + 1;
    }
    let mut cart = fixture(&payload, Geometry::standard(256, 512, true));
    assert_eq!(cart.peek(0), 0x20);
    assert_eq!(cart.peek(1), 0x30);
    cart.pins(pins(false, false, Some(true)));
    assert_eq!(cart.access(0, CartAccess::Read), 0x40);
    assert_eq!(cart.access(1, CartAccess::Read), 0x51);
    cart.pins(pins(true, false, Some(true)));
    assert_eq!(cart.peek(1), 0x50);
    cart.pins(pins(true, false, None));
    assert_eq!(cart.peek(1), 0x30);
}

#[test]
fn lynx_short_payload_is_virtually_padded() {
    let mut cart = fixture(&[0x42, 0x43], Geometry::standard(256, 0, true));
    cart.pins(pins(false, false, Some(true))); // Missing alternate falls back.
    assert_eq!(cart.access(0, CartAccess::Read), 0x42);
    assert_eq!(cart.access(0, CartAccess::Read), 0x43);
    assert_eq!(cart.access(0, CartAccess::Read), 0xff);
    assert_eq!(cart.payload.as_ref(), &[0x42, 0x43]);
}

#[test]
fn lnx2_rom_disconnected_pins_wrap_within_bank() {
    let mut image = vec![0; 64 + 64];
    image[..8].copy_from_slice(&[b'L', b'N', b'X', b'2', 0xc1, 0, 0, 0]);
    image[8] = 1;
    image[64 + 32] = 0x42;
    let checked = resolve(&image, ResolveOptions::default()).unwrap();
    let mut cart = Cart::from_resolved(&checked);
    shift(&mut cart, 0xa5, None);
    assert_eq!(cart.access(0, CartAccess::Read), 0x42);
}

const CPU_SEQUENCE: &[u8] = &[
    0xa9, 0x10, 0x8d, 0x8a, 0xfd, // IODIR.4 drives AUDIN.
    0xa9, 0x12, 0x8d, 0x8b, 0xfd, // IODAT.4 high, serial data high.
    0x9c, 0xb3, 0xfc, // Write an absent bank, incrementing the counter.
    0xa9, 0x03, 0x8d, 0x87, 0xfd, // Raise the strobe and shift the serial bit.
    0xad, 0xb2, 0xfc, // Read while high.
    0x9c, 0xb3, 0xfc, // Write while high.
    0xa9, 0x03, 0x8d, 0x87, 0xfd, // Repeated high holds the state.
    0xa9, 0x02, 0x8d, 0x87, 0xfd, // Drop the strobe with power held.
    0xad, 0xb2, 0xfc, // Read while low.
    0x9c, 0xb2, 0xfc, // Write while low.
    0x80, 0xfe,
];

fn sequence() -> System<Lynx> {
    let mut payload = vec![0; 65_536];
    payload[256] = 0x42;
    boot(LynxModel::LynxII, 0x396, CPU_SEQUENCE, &payload)
}

fn latches(system: &System<Lynx>) -> (u8, u16, bool, bool) {
    let counter = system.machine.sys.bus.cart.counter;
    (counter.block, counter.offset, counter.strobe, counter.audin)
}

#[test]
fn lynx_tie_cart_sysctl1_strobe_and_rcart_counter() {
    let mut locate = sequence();
    for (addr, before, after) in [
        (0xfcb3, (0, 0, false, true), (0, 1, false, true)),
        (0xfd87, (0, 1, false, true), (1, 0, true, true)),
        (0xfcb2, (1, 0, true, true), (1, 0, true, true)),
        (0xfcb3, (1, 0, true, true), (1, 0, true, true)),
        (0xfd87, (1, 0, true, true), (1, 0, true, true)),
        (0xfd87, (1, 0, true, true), (1, 0, false, true)),
        (0xfcb2, (1, 0, false, true), (1, 1, false, true)),
        (0xfcb2, (1, 1, false, true), (1, 2, false, true)),
    ] {
        let tick = before_access(&mut locate, addr);
        check_tie(sequence, tick, |system, effected| {
            assert_eq!(latches(system), if effected { after } else { before });
            if addr == 0xfcb2 && !effected && before.1 == 0 {
                assert_eq!(system.lynx_peek(0xfcb2), 0x42);
            }
        });
        until(&mut locate, tick + 1);
    }
}

#[test]
fn lynx_lxct_v1_slot_positional_file_roundtrip() {
    let mut system = sequence();
    let first_read = before_access(&mut system, 0xfcb2);
    until(&mut system, first_read + 1);
    let next_read = before_access(&mut system, 0xfcb2);
    until(&mut system, next_read + 1);

    let expected = positional(&system);
    let mut slot = system.slot();
    system.save(&mut slot).unwrap();
    let mut tools = system.lynx_file_tools().unwrap();
    let mut file = vec![0; tools.bound];
    let written = system.lynx_save_file(&mut file, &mut tools);
    let later = next_read + 100;

    until(&mut system, later);
    assert_eq!(latches(&system), (1, 2, false, true));
    system.load(&mut slot).unwrap();
    assert_eq!(latches(&system), (1, 1, false, true));
    assert_eq!(positional(&system), expected);

    until(&mut system, later);
    system
        .lynx_decode(&expected, &mut system.state_scratch())
        .unwrap();
    assert_eq!(latches(&system), (1, 1, false, true));
    assert_eq!(positional(&system), expected);

    match written {
        Ok(len) => {
            until(&mut system, later);
            system.lynx_load_file(&file[..len], &mut tools).unwrap();
            assert_eq!(latches(&system), (1, 1, false, true));
            assert_eq!(positional(&system), expected);
        }
        Err(Error::SchemaDrift(key)) => {
            assert!(matches!(
                &key.tag,
                b"LXBD" | b"65SC" | b"MIKY" | b"SUZY" | b"LXCT"
            ));
        }
        Err(error) => panic!("unexpected File error: {error:?}"),
    }
}

fn lnx_image(bank0: u16, bank1: u16, eeprom: Eeprom, payload: &[u8]) -> Vec<u8> {
    let mut image = vec![0u8; 64];
    image[..4].copy_from_slice(b"LYNX");
    image[4..6].copy_from_slice(&bank0.to_le_bytes());
    image[6..8].copy_from_slice(&bank1.to_le_bytes());
    image[8] = 1;
    image[0x3c] = match eeprom {
        Eeprom::None => 0,
        Eeprom::Microwire(chip, org) => chip.lnx_code() | org.lnx_code(),
    };
    image.extend_from_slice(payload);
    image
}

fn synthetic_boot_rom(code: &[u8]) -> LynxBoot {
    let mut rom = [0xea; 512];
    rom[..code.len()].copy_from_slice(code);
    rom[0x1fc..0x1fe].copy_from_slice(&0xfe00_u16.to_le_bytes());
    LynxBoot::synthetic(rom)
}

fn bll_image(load_addr: u16, total_len: u16, payload: &[u8]) -> Vec<u8> {
    let mut image = Vec::with_capacity(10 + payload.len());
    image.extend_from_slice(&[0x80, 0x08]);
    image.extend_from_slice(&load_addr.to_be_bytes());
    image.extend_from_slice(&total_len.to_be_bytes());
    image.extend_from_slice(b"BS93");
    image.extend_from_slice(payload);
    image
}

fn eeprom_drop_cs(cart: &mut Cart) {
    cart.pins(pins(true, false, None));
    cart.pins(pins(false, false, None));
}

fn eeprom_raise_cs(cart: &mut Cart) {
    eeprom_drop_cs(cart);
    for _ in 0..128 {
        cart.access(0, CartAccess::Write(0));
    }
    assert_eq!(cart.counter.offset, 0x80);
}

fn eeprom_clock_bit(cart: &mut Cart, di: Option<bool>) -> bool {
    cart.pins(pins(false, false, di));
    // Two accesses advance offset from ...00 -> ...10 (rising A1 CLK edge).
    cart.access(0, CartAccess::Write(0));
    cart.access(0, CartAccess::Write(0));
    let sampled_do = cart.audin_out();
    // Two more accesses return A1 to 0 (...10 -> ...00).
    cart.access(0, CartAccess::Write(0));
    cart.access(0, CartAccess::Write(0));
    sampled_do
}

fn eeprom_send_command(cart: &mut Cart, opcode: u8, addr: u16, addr_bits: u8) -> bool {
    eeprom_raise_cs(cart);
    // Start bit = 1.
    eeprom_clock_bit(cart, Some(true));
    // 2-bit opcode MSB-first.
    eeprom_clock_bit(cart, Some((opcode & 2) != 0));
    eeprom_clock_bit(cart, Some((opcode & 1) != 0));
    // N-bit address MSB-first.
    let mut last_do = true;
    for bit in (0..addr_bits).rev() {
        last_do = eeprom_clock_bit(cart, Some((addr & (1 << bit)) != 0));
    }
    last_do
}

fn eeprom_ewen(cart: &mut Cart, chip: EepromChip, org: EepromOrg) {
    let addr_bits = chip.address_bits(org);
    let sub = 0b11u16 << (addr_bits - 2);
    eeprom_send_command(cart, 0b00, sub, addr_bits);
    eeprom_drop_cs(cart);
}

fn eeprom_ewds(cart: &mut Cart, chip: EepromChip, org: EepromOrg) {
    let addr_bits = chip.address_bits(org);
    eeprom_send_command(cart, 0b00, 0, addr_bits);
    eeprom_drop_cs(cart);
}

fn eeprom_write(cart: &mut Cart, chip: EepromChip, org: EepromOrg, addr: u16, value: u16) {
    let addr_bits = chip.address_bits(org);
    let data_bits = match org {
        EepromOrg::X16 => 16,
        EepromOrg::X8 => 8,
    };
    eeprom_send_command(cart, 0b01, addr, addr_bits);
    for bit in (0..data_bits).rev() {
        eeprom_clock_bit(cart, Some((value & (1 << bit)) != 0));
    }
    eeprom_drop_cs(cart);
}

fn eeprom_erase(cart: &mut Cart, chip: EepromChip, org: EepromOrg, addr: u16) {
    let addr_bits = chip.address_bits(org);
    eeprom_send_command(cart, 0b11, addr, addr_bits);
    eeprom_drop_cs(cart);
}

fn eeprom_read(cart: &mut Cart, chip: EepromChip, org: EepromOrg, addr: u16) -> (bool, u16) {
    let addr_bits = chip.address_bits(org);
    let data_bits = match org {
        EepromOrg::X16 => 16,
        EepromOrg::X8 => 8,
    };
    let dummy_bit = eeprom_send_command(cart, 0b10, addr, addr_bits);
    let mut word = 0u16;
    for _ in 0..data_bits {
        let bit = eeprom_clock_bit(cart, None);
        word = (word << 1) | u16::from(bit);
    }
    eeprom_drop_cs(cart);
    (dummy_bit, word)
}

fn eeprom_drain_busy(cart: &mut Cart) {
    assert!(!cart.audin_out());
    for remaining in (1..=EEPROM_BUSY_POLLS).rev() {
        assert_eq!(cart.eeprom.busy_polls, remaining);
        assert!(!cart.poll_audin());
    }
    assert_eq!(cart.eeprom.busy_polls, 0);
    assert!(cart.audin_out());
}

const EEPROM_CLK_SEQ: &[u8] = &[
    0xa2, 0x80, // LDX #$80
    0x9c, 0xb2, 0xfc, // STZ $FCB2 (128x -> offset = $80, A7 = 1, A1 = 0)
    0xca, // DEX
    0xd0, 0xfa, // BNE -6
    0xa9, 0x10, // LDA #$10
    0x8d, 0x8a, 0xfd, // STA $FD8A (IODIR.4 = 1 output)
    0x8d, 0x8b, 0xfd, // STA $FD8B (IODAT.4 = 1 -> DI = 1)
    0x9c, 0xb2, 0xfc, // STZ $FCB2 (offset $80 -> $81, A1 = 0)
    0x9c, 0xb2, 0xfc, // STZ $FCB2 (offset $81 -> $82, A1 0->1 rising CLK!)
    0x80, 0xfe, // BRA *
];

const EEPROM_BUSY_SEQ: &[u8] = &[
    0xa9, 0x10, // LDA #$10
    0x8d, 0x8a, 0xfd, // STA $FD8A (IODIR.4 = 1 output)
    0xad, 0x8b, 0xfd, // LDA $FD8B (must NOT decrement busy_polls)
    0x9c, 0x8a, 0xfd, // STZ $FD8A (IODIR.4 = 0 input)
    0xa2, 0x64, // LDX #100
    0xad, 0x8b, 0xfd, // LDA $FD8B (live poll #1..#100)
    0xca, // DEX
    0xd0, 0xfa, // BNE -6
    0xad, 0x8b, 0xfd, // LDA $FD8B (poll #101 observes DO = 1)
    0x85, 0x80, // STA $80
    0x80, 0xfe, // BRA *
];

fn check_eeprom_clk_tie(eeprom_lnx: &[u8]) {
    let make_clk = || {
        System::<Lynx>::lynx_power_on(
            LynxConfig::default(),
            synthetic_boot_rom(EEPROM_CLK_SEQ),
            eeprom_lnx,
            NonZeroU64::MIN,
        )
        .unwrap()
    };
    let mut locate = make_clk();
    while !(locate.machine.sys.bus.cart.counter.offset == 0x80
        && locate.machine.sys.bus.cart.counter.audin)
    {
        let next = locate.cut().edge + 4;
        until(&mut locate, next);
    }
    let tick_80_81 = before_access(&mut locate, 0xfcb2);
    check_tie(make_clk, tick_80_81, |s, effected| {
        let cart = &s.machine.sys.bus.cart;
        assert_eq!(cart.counter.offset, if effected { 0x81 } else { 0x80 });
        assert_eq!(cart.eeprom.phase, EepromPhase::Idle);
        assert!(cart.eeprom.prev_cs);
        assert!(!cart.eeprom.prev_clk);
    });
    until(&mut locate, tick_80_81 + 1);
    let tick_81_82 = before_access(&mut locate, 0xfcb2);
    check_tie(make_clk, tick_81_82, |s, effected| {
        let cart = &s.machine.sys.bus.cart;
        assert_eq!(cart.counter.offset, if effected { 0x82 } else { 0x81 });
        assert_eq!(
            cart.eeprom.phase,
            if effected {
                EepromPhase::Command
            } else {
                EepromPhase::Idle
            }
        );
        assert_eq!(cart.eeprom.bits_remaining, if effected { 8 } else { 0 });
        assert_eq!(cart.eeprom.prev_clk, effected);
    });
}

fn check_eeprom_busy_poll_tie(eeprom_lnx: &[u8]) {
    let make_busy = || {
        let mut s = System::<Lynx>::lynx_power_on(
            LynxConfig::default(),
            synthetic_boot_rom(EEPROM_BUSY_SEQ),
            eeprom_lnx,
            NonZeroU64::MIN,
        )
        .unwrap();
        let cart = &mut s.machine.sys.bus.cart;
        eeprom_ewen(cart, EepromChip::C46, EepromOrg::X16);
        eeprom_erase(cart, EepromChip::C46, EepromOrg::X16, 0);
        assert_eq!(cart.eeprom.busy_polls, EEPROM_BUSY_POLLS);
        s
    };
    let mut locate_busy = make_busy();
    for _ in 0..10 {
        assert_eq!(locate_busy.lynx_peek(0xfd8b) & 0x10, 0);
        assert_eq!(
            locate_busy.machine.sys.bus.cart.eeprom.busy_polls,
            EEPROM_BUSY_POLLS
        );
    }
    let read_dir_out = before_access(&mut locate_busy, 0xfd8b);
    until(&mut locate_busy, read_dir_out + 1);
    assert_eq!(
        locate_busy.machine.sys.bus.cart.eeprom.busy_polls,
        EEPROM_BUSY_POLLS
    );
    let poll_1 = before_access(&mut locate_busy, 0xfd8b);
    check_tie(make_busy, poll_1, |s, effected| {
        for _ in 0..3 {
            assert_eq!(s.lynx_peek(0xfd8b) & 0x10, 0);
        }
        assert_eq!(
            s.machine.sys.bus.cart.eeprom.busy_polls,
            if effected { 99 } else { 100 }
        );
    });
    while locate_busy.machine.sys.bus.cart.eeprom.busy_polls > 1 {
        let next = locate_busy.cut().edge + 4;
        until(&mut locate_busy, next);
    }
    let poll_100 = before_access(&mut locate_busy, 0xfd8b);
    check_tie(make_busy, poll_100, |s, effected| {
        assert_eq!(
            s.machine.sys.bus.cart.eeprom.busy_polls,
            u8::from(!effected)
        );
        assert_eq!(s.lynx_peek(0xfd8b) & 0x10, if effected { 0x10 } else { 0 });
    });
    until(&mut locate_busy, poll_100 + 100);
    assert_eq!(locate_busy.lynx_ram()[0x80] & 0x10, 0x10);
}

#[test]
fn lynx_tie_eeprom_iodat_and_microwire_clk() {
    let eeprom_lnx = lnx_image(
        256,
        0,
        Eeprom::Microwire(EepromChip::C46, EepromOrg::X16),
        &[0xaa; 64],
    );
    check_eeprom_clk_tie(&eeprom_lnx);
    check_eeprom_busy_poll_tie(&eeprom_lnx);
}

#[allow(clippy::too_many_lines)] // Round-trips every 93Cxx Microwire chip and org variant.
fn check_eeprom_chip_roundtrip(chip: EepromChip, org: EepromOrg) {
    let image = lnx_image(256, 0, Eeprom::Microwire(chip, org), &[0x11; 64]);
    let mut s = System::<Lynx>::lynx_power_on(
        LynxConfig::default(),
        synthetic_boot_rom(&[0x80, 0xfe]),
        &image,
        NonZeroU64::MIN,
    )
    .unwrap();
    assert!(!s.lynx_battery_dirty());
    assert_eq!(s.lynx_eeprom_bytes().unwrap().len(), chip.byte_len());
    assert!(s.lynx_eeprom_bytes().unwrap().iter().all(|&b| b == 0xff));

    let last_addr = u16::try_from(chip.word_count(org) - 1).unwrap();
    let (val0, val_last, blank) = match org {
        EepromOrg::X16 => (0x1234u16, 0xabcd, 0xffff),
        EepromOrg::X8 => (0x005au16, 0x00c3, 0x00ff),
    };

    // Write-protect reset default (EWDS): WRITE ignored, stays clean.
    eeprom_write(&mut s.machine.sys.bus.cart, chip, org, 0, val0);
    assert!(!s.lynx_battery_dirty());
    assert_eq!(s.machine.sys.bus.cart.eeprom.busy_polls, 0);
    assert_eq!(
        eeprom_read(&mut s.machine.sys.bus.cart, chip, org, 0),
        (false, blank)
    );

    // EWEN -> WRITE addr 0 & last_addr -> 100 busy polls -> READ.
    eeprom_ewen(&mut s.machine.sys.bus.cart, chip, org);
    eeprom_write(&mut s.machine.sys.bus.cart, chip, org, 0, val0);
    assert!(s.lynx_battery_dirty());
    eeprom_drain_busy(&mut s.machine.sys.bus.cart);
    assert_eq!(
        eeprom_read(&mut s.machine.sys.bus.cart, chip, org, 0),
        (false, val0)
    );
    eeprom_write(&mut s.machine.sys.bus.cart, chip, org, last_addr, val_last);
    eeprom_drain_busy(&mut s.machine.sys.bus.cart);
    assert_eq!(
        eeprom_read(&mut s.machine.sys.bus.cart, chip, org, last_addr),
        (false, val_last)
    );

    let raw = s.lynx_eeprom_bytes().unwrap();
    match org {
        EepromOrg::X16 => {
            assert_eq!(&raw[..2], &[0x34, 0x12]);
            assert_eq!(
                e2p_read_word_le(raw, usize::from(last_addr)),
                Some(val_last)
            );
        }
        EepromOrg::X8 => {
            assert_eq!(raw[0], 0x5a);
            assert_eq!(raw[usize::from(last_addr)], 0xc3);
        }
    }

    // Confirmed-write snapshot, failed flush, stale generation, and rewind isolation.
    let snap = s.lynx_durable_snapshot().unwrap();
    let e2p_saved = snap.eeprom.clone().unwrap();
    assert!(snap.nvram.is_none());
    assert!(s.lynx_battery_dirty());
    assert!(!s.lynx_confirm_saved(snap.generation.wrapping_sub(1)));
    assert!(s.lynx_confirm_saved(snap.generation));
    assert!(!s.lynx_battery_dirty());
    assert!(s.lynx_durable_snapshot().is_none());

    let mut clean_slot = s.slot();
    s.save(&mut clean_slot).unwrap();
    eeprom_erase(&mut s.machine.sys.bus.cart, chip, org, 0);
    eeprom_drain_busy(&mut s.machine.sys.bus.cart);
    assert!(s.lynx_battery_dirty());
    s.load(&mut clean_slot).unwrap();
    assert!(!s.lynx_battery_dirty());
    assert_eq!(s.lynx_eeprom_bytes().unwrap(), e2p_saved.as_ref());

    // ERASE -> EWDS -> protected WRITE ignored; re-import into fresh machine.
    eeprom_erase(&mut s.machine.sys.bus.cart, chip, org, 0);
    eeprom_drain_busy(&mut s.machine.sys.bus.cart);
    assert_eq!(
        eeprom_read(&mut s.machine.sys.bus.cart, chip, org, 0),
        (false, blank)
    );
    eeprom_ewds(&mut s.machine.sys.bus.cart, chip, org);
    eeprom_write(&mut s.machine.sys.bus.cart, chip, org, 0, val0);
    assert_eq!(
        eeprom_read(&mut s.machine.sys.bus.cart, chip, org, 0),
        (false, blank)
    );

    let mut fresh = System::<Lynx>::lynx_power_on(
        LynxConfig::default(),
        synthetic_boot_rom(&[0x80, 0xfe]),
        &image,
        NonZeroU64::MIN,
    )
    .unwrap();
    assert_eq!(fresh.lynx_import_eeprom(Some(&e2p_saved)), Ok(None));
    assert!(!fresh.lynx_battery_dirty());
    assert_eq!(
        eeprom_read(&mut fresh.machine.sys.bus.cart, chip, org, 0),
        (false, val0)
    );
    assert_eq!(
        fresh.lynx_import_eeprom(Some(&[0x22])),
        Ok(Some(SaveWarning::ShortFile {
            expected: chip.byte_len(),
            found: 1,
        }))
    );
    assert_eq!(
        fresh.lynx_import_eeprom(Some(&vec![0; chip.byte_len() + 1])),
        Err(LynxSaveError::Format(SaveError::Oversized {
            expected: chip.byte_len(),
            found: chip.byte_len() + 1,
        }))
    );
    assert_eq!(fresh.lynx_eeprom_bytes().unwrap()[0], 0x22);
}

fn check_nvram_and_lnx2_ram_roundtrip() {
    let eob_lnx = lnx_image(2048, 32, Eeprom::None, &[0x55; 256]);
    let mut eob = System::<Lynx>::lynx_power_on(
        LynxConfig::default(),
        synthetic_boot_rom(&[0x80, 0xfe]),
        &eob_lnx,
        NonZeroU64::MIN,
    )
    .unwrap();
    assert!(!eob.lynx_battery_dirty());
    assert_eq!(eob.machine.sys.bus.cart.peek(1), 0x00);
    assert_eq!(
        eob.machine.sys.bus.cart.access(1, CartAccess::Write(0x9a)),
        0xff
    );
    assert!(eob.lynx_battery_dirty());
    let snap = eob.lynx_durable_snapshot().unwrap();
    assert!(snap.eeprom.is_none());
    let nvram_saved = snap.nvram.unwrap();
    assert_eq!(nvram_saved.len(), 8192);
    assert_eq!(nvram_saved[0], 0x9a);
    assert_eq!(nvram_saved[1], 0x00);
    assert!(eob.lynx_confirm_saved(snap.generation));
    assert!(!eob.lynx_battery_dirty());
    let before = eob.cut();
    eob.submit_lynx(before, LynxInput::PowerOn).unwrap();
    until(&mut eob, before.edge + 1);
    assert_eq!(eob.machine.sys.bus.cart.peek(1), 0x9a);

    let mut lnx2 = vec![0u8; 64 + 64];
    lnx2[..8].copy_from_slice(&[b'L', b'N', b'X', b'2', 0xc1, 0, 0x80, 0]);
    lnx2[8] = 1;
    let mut ram_sys = System::<Lynx>::lynx_power_on(
        LynxConfig::default(),
        synthetic_boot_rom(&[0x80, 0xfe]),
        &lnx2,
        NonZeroU64::MIN,
    )
    .unwrap();
    assert_eq!(ram_sys.machine.sys.bus.cart.peek(1), 0xff);
    ram_sys
        .machine
        .sys
        .bus
        .cart
        .access(1, CartAccess::Write(0x33));
    assert!(!ram_sys.lynx_battery_dirty());
    ram_sys.machine.sys.bus.cart.pins(pins(true, false, None));
    ram_sys.machine.sys.bus.cart.pins(pins(false, false, None));
    assert_eq!(ram_sys.machine.sys.bus.cart.peek(1), 0x33);
    let cut = ram_sys.cut();
    ram_sys.submit_lynx(cut, LynxInput::PowerOn).unwrap();
    until(&mut ram_sys, cut.edge + 1);
    assert_eq!(ram_sys.machine.sys.bus.cart.peek(1), 0xff);
}

#[test]
fn lynx_eeprom_and_nvram_confirmed_persistence_roundtrip() {
    for chip in [
        EepromChip::C46,
        EepromChip::C56,
        EepromChip::C66,
        EepromChip::C76,
        EepromChip::C86,
    ] {
        for org in [EepromOrg::X16, EepromOrg::X8] {
            check_eeprom_chip_roundtrip(chip, org);
        }
    }
    check_nvram_and_lnx2_ram_roundtrip();
}

// Position-independent 65SC02 payload matching testroms/lynx/mailbox.s:
// writes [0x54, 0x4F, 0x50, 0x01, 0x42] ("TOP", 1, $17+$2B) to $0080..=$0084.
const MAILBOX_CODE: &[u8] = &[
    0x78, // SEI
    0xd8, // CLD
    0x64, 0x80, // STZ $80
    0xa9, 0x4f, // LDA #'O'
    0x85, 0x81, // STA $81
    0xa9, 0x50, // LDA #'P'
    0x85, 0x82, // STA $82
    0xa9, 0x01, // LDA #$01
    0x85, 0x83, // STA $83
    0x18, // CLC
    0xa9, 0x17, // LDA #$17
    0x69, 0x2b, // ADC #$2B -> $42
    0x85, 0x84, // STA $84
    0xa9, 0x54, // LDA #'T'
    0x85, 0x80, // STA $80
    0x80, 0xfe, // BRA *
];

const SYNTH_MAILBOX_BOOT: &[u8] = &[
    0xa9, 0x03, 0x8d, 0x8a, 0xfd, // IODIR = $03
    0xa9, 0x00, 0x8d, 0x8b, 0xfd, // IODAT = $00
    0xa9, 0x03, 0x8d, 0x87, 0xfd, // SYSCTL1 = $03 (strobe high)
    0xa9, 0x02, 0x8d, 0x87, 0xfd, // SYSCTL1 = $02 (strobe low)
    0xad, 0xb2, 0xfc, // LDA $FCB2 (block count byte)
    0xc9, 0xff, 0xd0, 0x19, // CMP #$FF; BNE @halt ($FE34)
    0xa2, 0x00, // LDX #$00
    0xad, 0xb2, 0xfc, // @loop ($FE1D): LDA $FCB2
    0x49, 0xa5, // EOR #$A5
    0x9d, 0x00, 0x02, // STA $0200,X
    0xe8, // INX
    0xe0, 0x1d, // CPX #29
    0xd0, 0xf3, // BNE @loop (-13)
    0xad, 0xb2, 0xfc, // LDA $FCB2 (sanity marker)
    0xc9, 0x15, 0xd0, 0x03, // CMP #$15; BNE @halt ($FE34)
    0x4c, 0x00, 0x02, // JMP $0200
    0x80, 0xfe, // @halt ($FE34): BRA *
];

fn check_mailbox_bll_vs_lnx() {
    let total_len = u16::try_from(10 + MAILBOX_CODE.len()).unwrap();
    let mailbox_o = bll_image(0x0400, total_len, MAILBOX_CODE);
    let mut bll_sys =
        System::<Lynx>::lynx_power_on_bll(LynxConfig::default(), &mailbox_o, NonZeroU64::MIN)
            .unwrap();
    assert_eq!(bll_sys.lynx_registers().pc, 0x0400);
    assert_eq!(bll_sys.lynx_registers().s, 0xff);
    assert_eq!(bll_sys.lynx_registers().p & 0x0c, 0x04);
    assert_eq!(bll_sys.lynx_peek(0xfd00), 0x9e);
    assert_eq!(bll_sys.lynx_peek(0xfd01), 0x18);
    assert_eq!(bll_sys.lynx_peek(0xfd08), 0x68);
    assert_eq!(bll_sys.lynx_peek(0xfd09), 0x1f);
    assert_eq!(bll_sys.machine.sys.bus.mikey.lcd_ref().control(), 0x09);
    assert_eq!(bll_sys.machine.sys.bus.mikey.lcd_ref().pbkup(), 0x29);
    assert_eq!(bll_sys.machine.sys.bus.board.map, 0x0c);
    assert_eq!(bll_sys.lynx_peek(0xfff9), 0xfc);
    until(&mut bll_sys, 1_000);
    assert_eq!(
        &bll_sys.lynx_ram()[0x80..0x85],
        &[0x54, 0x4f, 0x50, 0x01, 0x42]
    );

    let mut encrypted = Vec::with_capacity(1 + MAILBOX_CODE.len() + 1);
    encrypted.push(0xff);
    encrypted.extend(MAILBOX_CODE.iter().map(|&b| b ^ 0xa5));
    encrypted.push(0x15);
    let mailbox_lnx = lnx_image(1024, 0, Eeprom::None, &encrypted);
    assert_eq!(
        System::<Lynx>::lynx_power_on_optional_boot(
            LynxConfig::default(),
            None,
            &mailbox_lnx,
            NonZeroU64::MIN,
        )
        .err(),
        Some(LynxError::MissingBoot)
    );
    let mut lnx_sys = System::<Lynx>::lynx_power_on(
        LynxConfig::default(),
        synthetic_boot_rom(SYNTH_MAILBOX_BOOT),
        &mailbox_lnx,
        NonZeroU64::MIN,
    )
    .unwrap();
    until(&mut lnx_sys, 6_000);
    assert_eq!(
        &lnx_sys.lynx_ram()[0x80..0x85],
        &bll_sys.lynx_ram()[0x80..0x85]
    );
    assert_eq!(
        &lnx_sys.lynx_ram()[0x80..0x85],
        &[0x54, 0x4f, 0x50, 0x01, 0x42]
    );
}

#[test]
fn lynx_bll_validation_rejects_before_mutation() {
    let mut live = boot(
        LynxModel::LynxII,
        0x401,
        &[0xa9, 0x77, 0x85, 0x80, 0x80, 0xfe],
        &vec![0; 65_536],
    );
    until(&mut live, 200);
    assert_eq!(live.lynx_ram()[0x80], 0x77);
    let snapshot_before = positional(&live);
    let ram_before = live.lynx_ram().to_vec();
    let regs_before = live.lynx_registers();

    let mut bad_magic = bll_image(0x0400, 14, &[0xea; 4]);
    bad_magic[0] = 0x00;
    let mut bad_sig = bll_image(0x0400, 14, &[0xea; 4]);
    bad_sig[9] = b'2';
    let zero_payload = bll_image(0x0400, 10, &[]);
    let total_len_ten = bll_image(0x0400, 10, &[0xea]);
    let truncated = bll_image(0x0400, 24, &[0xea; 4]);
    let wrap = bll_image(0xff00, 0x020a, &vec![0xea; 0x0200]);
    let overlap_fc00 = bll_image(0xfbfc, 15, &[0xea; 5]);

    for (bad, expected) in [
        (&bad_magic, HeaderError::Magic),
        (&bad_sig, HeaderError::Magic),
        (&zero_payload, HeaderError::Truncated),
        (&total_len_ten, HeaderError::PayloadSize),
        (&truncated, HeaderError::Truncated),
        (&wrap, HeaderError::BllAddressRange),
        (&overlap_fc00, HeaderError::BllAddressRange),
    ] {
        assert_eq!(
            live.lynx_try_load_bll(bad),
            Err(LynxError::Cartridge(ResolveError::InvalidImage(expected)))
        );
        assert_eq!(live.lynx_ram(), ram_before.as_slice());
        assert_eq!(live.lynx_registers(), regs_before);
        assert_eq!(positional(&live), snapshot_before);
    }

    check_mailbox_bll_vs_lnx();
}

#[test]
fn lynx_bll_hack_registered_and_refused_under_claims() {
    assert_eq!(HackId::LynxBllDirectLoad as u16, 29);
    let total_len = u16::try_from(10 + MAILBOX_CODE.len()).unwrap();
    let mailbox_o = bll_image(0x0400, total_len, MAILBOX_CODE);

    // Default config enables HACK-0029 and exposes it visibly.
    let bll_sys =
        System::<Lynx>::lynx_power_on_bll(LynxConfig::default(), &mailbox_o, NonZeroU64::MIN)
            .unwrap();
    assert!(bll_sys.lynx_bll_active());
    assert_eq!(bll_sys.lynx_active_hack(), Some(HackId::LynxBllDirectLoad));

    // Strict mode disables HACK-0029 and refuses BLL cleanly.
    let strict = LynxConfig {
        bll_direct_load: false,
        ..LynxConfig::default()
    };
    assert_eq!(
        System::<Lynx>::lynx_power_on_bll(strict, &mailbox_o, NonZeroU64::MIN).err(),
        Some(LynxError::DisabledHack(HackId::LynxBllDirectLoad))
    );
    let mut strict_live = System::<Lynx>::lynx_power_on(
        strict,
        synthetic_boot_rom(&[0x80, 0xfe]),
        &vec![0; 65_536],
        NonZeroU64::MIN,
    )
    .unwrap();
    assert!(!strict_live.lynx_bll_active());
    assert_eq!(strict_live.lynx_active_hack(), None);
    let before = positional(&strict_live);
    assert_eq!(
        strict_live.lynx_try_load_bll(&mailbox_o),
        Err(LynxError::DisabledHack(HackId::LynxBllDirectLoad))
    );
    assert_eq!(positional(&strict_live), before);

    // Unconditionally refused under Hardcore, Ranked, and Verify.
    for claim in [LynxClaim::Hardcore, LynxClaim::Ranked, LynxClaim::Verify] {
        assert_eq!(
            bll_sys.lynx_check_claim(claim),
            Err(LynxError::ClaimRefused {
                claim,
                hack: HackId::LynxBllDirectLoad,
            })
        );
        assert_eq!(strict_live.lynx_check_claim(claim), Ok(()));
    }
}

#[test]
fn lynx_claim_refuses_bll_direct_load() {
    let total_len = u16::try_from(10 + MAILBOX_CODE.len()).unwrap();
    let mailbox_o = bll_image(0x0400, total_len, MAILBOX_CODE);
    for claim in [LynxClaim::Hardcore, LynxClaim::Ranked, LynxClaim::Verify] {
        assert_eq!(
            check_lynx_claim(claim, true),
            Err(LynxError::ClaimRefused {
                claim,
                hack: HackId::LynxBllDirectLoad,
            })
        );
        assert_eq!(check_lynx_claim(claim, false), Ok(()));
        assert_eq!(
            System::<Lynx>::lynx_power_on_for_claim(
                LynxConfig::default(),
                None,
                &mailbox_o,
                claim,
                NonZeroU64::MIN,
            )
            .err(),
            Some(LynxError::ClaimRefused {
                claim,
                hack: HackId::LynxBllDirectLoad,
            })
        );
    }
}
