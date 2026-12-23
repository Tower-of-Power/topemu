// SPDX-License-Identifier: MPL-2.0
use alloc::vec;

use super::Cart;
use crate::lynx::{Geometry, ResolveOptions, resolve};

fn shift(cart: &mut Cart, block: u8, audin: Option<bool>) {
    for bit in (0..8).rev() {
        let data = block & (1 << bit) != 0;
        cart.pins(false, data, audin);
        cart.pins(true, data, audin);
    }
    cart.pins(false, false, audin);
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
                assert_eq!(cart.access(0, None), value);
            }
            assert_eq!(cart.counter.offset, 0);
            cart.pins(false, false, None); // U-2253 provisional input behavior.
            assert_eq!(cart.peek(0), 0x21);
            assert_eq!(cart.access(1, None), 0xff);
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
    cart.pins(false, false, Some(true));
    assert_eq!(cart.access(0, None), 0x40);
    assert_eq!(cart.access(1, None), 0x51);
    cart.pins(true, false, Some(true));
    assert_eq!(cart.peek(1), 0x50);
    cart.pins(true, false, None);
    assert_eq!(cart.peek(1), 0x30);
}

#[test]
fn lynx_short_payload_is_virtually_padded() {
    let mut cart = fixture(&[0x42, 0x43], Geometry::standard(256, 0, true));
    cart.pins(false, false, Some(true)); // Missing alternate falls back.
    assert_eq!(cart.access(0, None), 0x42);
    assert_eq!(cart.access(0, None), 0x43);
    assert_eq!(cart.access(0, None), 0xff);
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
    assert_eq!(cart.access(0, None), 0x42);
}
