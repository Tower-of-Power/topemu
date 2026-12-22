// SPDX-License-Identifier: MPL-2.0

use alloc::{boxed::Box, sync::Arc, vec};
use core::num::NonZeroU32;

use top_state::Pod;
use top_time::Time;

use super::{
    CartEdge, Cartridge, Claims, ClockSeed, Driven, FlashDeltaError, RTime8, RTime8State,
    RamCartOptions, Scheme, Slot, state::StateBytes,
};

const DIGEST: [u8; 32] = [0x33; 32];

fn edge(address: u16, ticks: u64) -> CartEdge {
    CartEdge {
        address,
        time: Time::md(ticks),
    }
}

fn write(cart: &mut Cartridge, address: u16, value: u8) {
    cart.write(edge(address, 0), value);
}

fn banked(scheme: Scheme) -> Cartridge {
    let mut image = vec![0; scheme.geometry().bytes];
    for (bank, bytes) in image.chunks_mut(scheme.geometry().bank_bytes).enumerate() {
        let [lo, hi, ..] = bank.to_le_bytes();
        bytes[..2].copy_from_slice(&[lo, hi]);
    }
    Cartridge::new(scheme, image.into()).unwrap()
}

fn byte(cart: &Cartridge, address: u16, value: u8) {
    assert_eq!(cart.peek(address), Driven::byte(value));
}

fn commands(cart: &mut Cartridge, writes: &[(u16, u8)], at: u64) {
    for &(address, value) in writes {
        cart.write(edge(address, at), value);
    }
}

#[test]
fn sic_program_protect_erase_delta_and_mid_erase_restore() {
    for scheme in [Scheme::Sic128, Scheme::Sic256, Scheme::Sic512] {
        let image: Arc<[u8]> = vec![0xff; scheme.geometry().bytes].into();
        let mut cart = Cartridge::new(scheme, image.clone()).unwrap();
        let seq = [
            (0xa555, 0xaa),
            (0xa2aa, 0x55),
            (0xa555, 0xa0),
            (0xa810, 0x5a),
        ];
        commands(&mut cart, &seq, 0);
        byte(&cart, 0xa810, 0xff);
        write(&mut cart, 0xd500, 0xa0);
        commands(&mut cart, &seq, 1);
        byte(&cart, 0xa810, 0x5a);
        let id = [(0x8555, 0xaa), (0xa2aa, 0x55), (0x8555, 0x90)];
        commands(&mut cart, &id, 1);
        byte(&cart, 0x8000, 1);
        byte(
            &cart,
            0xa001,
            match scheme {
                Scheme::Sic128 => 0x20,
                Scheme::Sic256 => 0xb0,
                _ => 0xa4,
            },
        );
        cart.write(edge(0xa000, 1), 0xf0);
        let delta = cart.encode_flash_delta(&DIGEST).unwrap();
        let mut restored = Cartridge::new(scheme, image.clone()).unwrap();
        assert_eq!(
            restored.load_flash_delta(&delta, &[0; 32]),
            Err(FlashDeltaError::IdentityMismatch)
        );
        restored.load_flash_delta(&delta, &DIGEST).unwrap();
        byte(&restored, 0xa810, 0x5a);
        assert!(image.iter().all(|&b| b == 0xff));
        let erase = [
            (0xa555, 0xaa),
            (0xa2aa, 0x55),
            (0xa555, 0x80),
            (0xa555, 0xaa),
            (0xa2aa, 0x55),
            (0xa810, 0x30),
        ];
        commands(&mut cart, &erase, 2);
        let status = cart.peek(0xa810);
        assert_eq!(cart.peek(0xa810), status);
        assert_eq!(cart.read(edge(0xa810, 2)), status);
        assert_eq!(cart.peek(0xa810).value ^ status.value, 0x44);
        let saved = cart.encode_tier2_state(&DIGEST).unwrap();
        restored
            .load_tier2_state(&saved, &DIGEST, Time::md(2))
            .unwrap();
        assert_eq!(restored.peek(0xa810), cart.peek(0xa810));
        let window = if scheme == Scheme::Sic128 { 89 } else { 143 } * 90;
        cart.write(edge(0xa810, 3), 0x30);
        cart.advance(Time::md(2 + window));
        assert_eq!(cart.flash_delta().unwrap().revision(), 1);
        cart.advance(Time::md(3 + window));
        restored.advance(Time::md(2 + window));
        byte(&cart, 0xa810, 0xff);
        byte(&restored, 0xa810, 0xff);
        assert_eq!(restored.flash_delta(), cart.flash_delta());
    }
}

#[test]
fn maxflash_physical_unlock_and_independent_dies() {
    let mut cart = banked(Scheme::MaxFlash128);
    // Physical $5555 lives in 8 KiB bank 2; $2AAA lives in bank 1.
    commands(
        &mut cart,
        &[
            (0xd502, 0),
            (0xb555, 0xaa),
            (0xd501, 0),
            (0xaaaa, 0x55),
            (0xd502, 0),
            (0xb555, 0xa0),
            (0xd500, 0),
            (0xa000, 0xff),
        ],
        0,
    );
    assert_eq!(cart.flash_delta().unwrap().revision(), 1);
    byte(&cart, 0xa000, 0);
    commands(
        &mut cart,
        &[
            (0xd502, 0),
            (0xb555, 0xaa),
            (0xd501, 0),
            (0xaaaa, 0x55),
            (0xd502, 0),
            (0xb555, 0x80),
            (0xb555, 0xaa),
            (0xd501, 0),
            (0xaaaa, 0x55),
            (0xd502, 0),
            (0xb555, 0x10),
        ],
        1,
    );
    byte(&cart, 0xa000, 0xff);

    for (scheme, cold) in [
        (Scheme::MaxFlash1024First, 0),
        (Scheme::MaxFlash1024Last, 127),
    ] {
        let mut cart = banked(scheme);
        byte(&cart, 0xa000, cold);
        commands(
            &mut cart,
            &[
                (0xd500, 0),
                (0xa555, 0xaa),
                (0xd540, 0),
                (0xa2aa, 0x55),
                (0xa555, 0x90),
            ],
            0,
        );
        byte(&cart, 0xa000, 64);
        commands(&mut cart, &[(0xd500, 0), (0xa2aa, 0x55), (0xa555, 0x90)], 1);
        byte(&cart, 0xa000, 1);
        byte(&cart, 0xa001, 0xa4);
        write(&mut cart, 0xd540, 0);
        byte(&cart, 0xa000, 64);
    }
}

#[test]
fn megamax_turbosoft_ultracart_and_ast_strobes() {
    let mut mega = banked(Scheme::MegaMax);
    byte(&mega, 0xd506, 0xff);
    byte(&mega, 0x8000, 0);
    assert_eq!(mega.read(edge(0xd506, 0)), Driven::byte(0xff));
    byte(&mega, 0x8000, 6);
    write(&mut mega, 0xd580, 0);
    assert_eq!(mega.claims(), Claims::NONE);

    for (scheme, last) in [(Scheme::TurboSoft64, 7), (Scheme::TurboSoft128, 15)] {
        let mut turbo = banked(scheme);
        assert_eq!(turbo.read(edge(0xd5ef, 0)), Driven::byte(0xff));
        byte(&turbo, 0xa000, last);
        write(&mut turbo, 0xd510, 0);
        assert_eq!(turbo.claims(), Claims::NONE);
    }

    let mut ultra = banked(Scheme::UltraCart);
    for expected in [1, 2, 3] {
        ultra.read(edge(0xd500, 0));
        byte(&ultra, 0xa000, expected);
    }
    write(&mut ultra, 0xd500, 0);
    assert_eq!(ultra.claims(), Claims::NONE);
    assert_eq!(ultra.read(edge(0xd5ff, 0)), Driven::byte(0xff));
    byte(&ultra, 0xa000, 0);

    let image = (0..128).flat_map(|page| [page; 256]).collect::<Arc<[u8]>>();
    let mut ast = Cartridge::new(Scheme::Ast32, image).unwrap();
    byte(&ast, 0xa100, 0);
    for page in 1..=128 {
        write(&mut ast, 0xd5ff, 0xff);
        assert_eq!(ast.read(edge(0xd5ab, 0)), Driven::byte(page & 127));
        byte(&ast, 0xd5ab, page & 127);
    }
    assert_eq!(ast.claims(), Claims::NONE);
}

#[test]
fn corina_rom_ram_and_mirrored_eeprom() {
    for scheme in [Scheme::Corina1024, Scheme::Corina512] {
        let large = scheme == Scheme::Corina1024;
        let mut image = vec![0x44; scheme.geometry().bytes];
        if large {
            image[0x80000] = 0x77;
        }
        let base: Arc<[u8]> = image.into();
        let mut cart = Cartridge::new(scheme, base.clone()).unwrap();
        byte(&cart, 0x8000, 0x44);
        write(&mut cart, 0xd500, 0x20);
        byte(&cart, 0x8000, if large { 0x77 } else { 0 });
        write(&mut cart, 0x8000, 0x66);
        byte(&cart, 0x8000, if large { 0x77 } else { 0x66 });
        write(&mut cart, 0xd500, 0x40);
        write(&mut cart, 0xa001, 0x12);
        byte(&cart, 0x8001, 0x12);
        assert_eq!(base[base.len() - 0x1fff], 0x44);
        write(&mut cart, 0xd500, 0x60);
        assert_eq!(cart.claims(), Claims::NONE);
        cart.reset();
        byte(&cart, 0x8000, 0x44);
        write(&mut cart, 0xd500, 0x40);
        byte(&cart, 0xa001, 0x12);
    }
}

#[test]
fn ram_cart_profiles_preserve_battery_data_and_enforce_switches() {
    for scheme in [
        Scheme::RamCart64,
        Scheme::RamCart128,
        Scheme::RamCart256,
        Scheme::RamCart1024,
        Scheme::RamCart2048,
        Scheme::RamCart4096,
        Scheme::RamCart8192,
        Scheme::RamCart16384,
        Scheme::RamCart32768,
    ] {
        let mut cart = banked(scheme);
        assert_eq!(cart.claims(), Claims::new(false, true));
        write(&mut cart, 0xa000, 0xdc);
        byte(&cart, 0xa000, 0);
        assert!(cart.set_ram_cart_options(RamCartOptions {
            write_protected: false,
            readback: true,
            module: 1,
            ..RamCartOptions::default()
        }));
        let control = if scheme == Scheme::RamCart256 {
            0x0f
        } else {
            0x0b
        };
        write(&mut cart, 0xd500, control);
        if matches!(
            scheme,
            Scheme::RamCart8192 | Scheme::RamCart16384 | Scheme::RamCart32768
        ) {
            write(&mut cart, 0xd501, 1);
            byte(&cart, 0xd501, 1);
            byte(&cart, 0x8000, 65);
        } else {
            let expected = match scheme {
                Scheme::RamCart64 | Scheme::RamCart128 => 1,
                _ => 9,
            };
            byte(&cart, 0x8000, expected);
        }
        write(&mut cart, 0xa000, 0x5d);
        let saved = cart.encode_tier2_state(&DIGEST).unwrap();
        cart.reset();
        cart.load_tier2_state(&saved, &DIGEST, Time::md(5)).unwrap();
        byte(&cart, 0xa000, 0x5d);
        cart.reset();
        assert_eq!(cart.claims(), Claims::NONE);
        write(&mut cart, 0xd500, control);
        if matches!(
            scheme,
            Scheme::RamCart8192 | Scheme::RamCart16384 | Scheme::RamCart32768
        ) {
            write(&mut cart, 0xd501, 1);
        }
        byte(&cart, 0xa000, 0x5d);
    }
    let mut cart = banked(Scheme::RamCart128);
    write(&mut cart, 0xd5ff, 0x0c);
    write(&mut cart, 0xd500, 0x10);
    byte(&cart, 0xa000, 0);
    write(&mut cart, 0xd500, 1);
    assert_eq!(cart.claims(), Claims::new(false, true));
}

#[test]
fn the_cart_flexi_modes_compatibility_and_lock() {
    for scheme in [Scheme::TheCart32, Scheme::TheCart64, Scheme::TheCart128] {
        let mut cart = banked(scheme);
        assert_eq!(cart.claims(), Claims::new(false, true));
        byte(&cart, 0xd5a8, 0x82);
        write(&mut cart, 0xd5a0, 7);
        write(&mut cart, 0xd5a3, 5);
        write(&mut cart, 0xd5a6, 0x20);
        byte(&cart, 0x8000, 5);
        byte(&cart, 0xa000, 7);
        write(&mut cart, 0xd5a7, 0x0c);
        write(&mut cart, 0x8000, 0x9a);
        byte(&cart, 0x8000, 0x9a);
        write(&mut cart, 0xd5a7, 8);
        write(&mut cart, 0x8000, 0);
        byte(&cart, 0x8000, 0x9a);
        write(&mut cart, 0xd5a7, 0);
        write(&mut cart, 0xd5a6, 0x21);
        byte(&cart, 0x8000, 6);
        byte(&cart, 0xa000, 7);
        write(&mut cart, 0xd5a1, 2);
        write(&mut cart, 0xd5a6, 0x0d);
        byte(&cart, 0xd503, 0xff);
        byte(&cart, 0xa000, 7);
        cart.read(edge(0xd503, 0));
        byte(&cart, 0xa000, 3);
        byte(&cart, 0xa001, 2);
        write(&mut cart, 0xd5af, 0);
        write(&mut cart, 0xd5a6, 0);
        assert_eq!(cart.claims(), Claims::new(false, true));
        cart.reset();
        byte(&cart, 0xd5a6, 1);
    }
}

#[test]
fn rtime_clock_seed_peeks_phase_and_calendar_rollover() {
    let seed = ClockSeed {
        seconds_since_2000: 59,
        ticks_per_second: NonZeroU32::new(100).unwrap(),
        start: Time::md(1000),
    };
    let mut clock = RTime8::new(seed, Slot::Mounted(banked(Scheme::Standard8)));
    assert_eq!(clock.claims(), Claims::new(false, true));
    assert_eq!(clock.read(edge(0xa000, 1000)), Driven::byte(0));
    clock.write(edge(0xd5b8, 1000), 0xa0);
    let mut bytes = StateBytes::default();
    clock.state().put_file(&mut bytes);
    let mut state = RTime8State::default();
    state.get_file(&mut bytes.0.as_slice()).unwrap();
    let mut replay = RTime8::new(seed, Slot::Empty);
    replay.restore(state).unwrap();
    for clock in [&mut clock, &mut replay] {
        for _ in 0..3 {
            assert_eq!(clock.peek(0xd5bf), Driven { value: 5, mask: 15 });
        }
        assert_eq!(clock.read(edge(0xd5bd, 1099)).value, 5);
        assert_eq!(clock.read(edge(0xd5bf, 1100)).value, 0);
        assert_eq!(clock.read(edge(0xd5b8, 1100)).value, 0);
        clock.write(edge(0xd5b8, 1100), 8);
        clock.write(edge(0xd5b8, 1110), 0xc);
        clock.write(edge(0xd5b8, 1120), 0xf);
        clock.write(edge(0xd5b8, 1120), 8);
        assert_eq!(clock.read(edge(0xd5b8, 1120)).value, 0xc);
        assert_eq!(clock.read(edge(0xd5b8, 1120)).value, 0xf);
    }
    assert_eq!(replay.state(), clock.state());

    let seed = ClockSeed {
        seconds_since_2000: 59 * 86_400,
        ..seed
    };
    let mut slot = Slot::Clock(Box::new(RTime8::new(seed, Slot::Empty)));
    slot.write(edge(0xd5b8, 1000), 4);
    assert_eq!(slot.read(edge(0xd5b8, 1000)).value, 2);
    assert_eq!(slot.read(edge(0xd5b8, 1000)).value, 9);
}

#[test]
fn tier2_and_rtime_layouts_are_registered() {
    top_state::file::assert_locked_layout(
        Cartridge::TIER2_CHUNK,
        Cartridge::TIER2_VERSION,
        Cartridge::tier2_layout(),
    );
    top_state::file::assert_locked_layout(
        RTime8::CHUNK,
        RTime8::VERSION,
        top_state::file::layout::<RTime8State>(),
    );
}
