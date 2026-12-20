// SPDX-License-Identifier: MPL-2.0
use alloc::vec;

use top_cart::lynx::{Geometry, ResolveOptions, resolve};
use top_state::file::Error;

use super::{
    super::{
        Lynx, LynxModel,
        tests::{before_access, boot, check_tie, positional, until},
    },
    Cart, CartAccess, CartPins,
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
    Cart::from_resolved(&checked).unwrap()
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
    let mut cart = Cart::from_resolved(&checked).unwrap();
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
