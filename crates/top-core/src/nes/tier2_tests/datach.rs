// SPDX-License-Identifier: MPL-2.0
//! Single-source Datach wiring tests (`NESdev` mapper 157), including the
//! host conventions and power-on choices documented in U-3903.

use alloc::{vec, vec::Vec};
use top_cart::nes::{
    container::HardwareFields,
    loader::{self, Load},
};
use top_state::{Pod, xxh64};

use super::{
    CIRAM, CpuReadResult, INSTANCE, Image, Mirroring, Nes, NesBoard, NesBoardTrait, NesConfig,
    System, assert_prg, boot, digest, prg_ram_range, round_trip_and_refuse_corruption, tamper,
    write,
};
use crate::nes::{DatachState, NesBootMedia, prelude::*};

fn rom(external: bool) -> Vec<u8> {
    Image {
        mapper: 157,
        submapper: 0,
        prg_16k: 16,
        chr_8k: 0,
        prg_memory: if external { 0x10 } else { 0 },
        chr_ram: 7,
    }
    .bytes()
}

#[test]
fn datach_decode_banks_ciram_irq_and_reset() {
    let mut image = rom(true);
    image[16 + 8] = 0; // A conflicting ROM would mask the first write.
    let mut sys = boot(&image);
    tamper(&mut sys, |m| {
        let cart = &mut m.cart;
        assert_eq!(prg_ram_range(cart), None);
        write(cart, 0x6008, 2);
        assert_prg(cart, 0x8001, 0);
        write(cart, 0x8008, 0xfd);
        assert_prg(cart, 0x8001, 26);
        assert_prg(cart, 0xc001, 30);
        write(cart, 0xfff8, 3);
        assert_prg(cart, 0x8001, 6);
        let mut ciram = CIRAM;
        for (code, mode, pages) in [
            (0, Mirroring::Vertical, [0, 1, 0, 1]),
            (1, Mirroring::Horizontal, [0, 0, 1, 1]),
            (2, Mirroring::OneScreenLow, [0, 0, 0, 0]),
            (3, Mirroring::OneScreenHigh, [1, 1, 1, 1]),
        ] {
            write(cart, 0xa999, code | 0xfc);
            assert_eq!(cart.mirroring(), mode);
            ciram[0x400] = 1;
            for (addr, page) in [0x2000, 0x2400, 0x2800, 0x2c00].into_iter().zip(pages) {
                assert_eq!(cart.peek_ppu(addr, &ciram), page);
            }
        }
        cart.write_ppu(0, 0x73, &mut ciram, 0);
        cart.write_ppu(0x1fff, 0x19, &mut ciram, 0);
        for address in 0x8000..=0x8007 {
            write(cart, address, 0xf7);
        }
        assert_eq!(cart.peek_ppu(0, &ciram), 0x73);
        assert_eq!(cart.peek_ppu(0x1fff, &ciram), 0x19);
        write(cart, 0x800b, 1);
        write(cart, 0x800c, 1);
        write(cart, 0x900a, 1);
        write(cart, 0x800c, 0); // Active count still $0101.
        for cycle in 1..=257 {
            cart.tick_m2(cycle);
            assert!(!cart.irq_asserted());
        }
        cart.tick_m2(258);
        assert!(cart.irq_asserted());
        write(cart, 0x800a, 1);
        assert!(!cart.irq_asserted());
        cart.tick_m2(259);
        assert!(!cart.irq_asserted());
        cart.tick_m2(260);
        assert!(cart.irq_asserted());
        cart.reset_m2_only();
        cart.tick_m2(261);
        assert!(!cart.irq_asserted());
        assert_eq!(cart.mirroring(), Mirroring::OneScreenHigh);
        assert_prg(cart, 0x8001, 6);
        assert_eq!(cart.peek_ppu(0x1fff, &ciram), 0x19);
    });
    round_trip_and_refuse_corruption(&mut sys, &image);
}

#[test]
fn datach_scanner_drives_d3_independently_of_shared_sda() {
    let image = rom(false);
    let mut sys = boot(&image);
    assert!(!sys.nes_datach_scan(&[], 3));
    assert!(!sys.nes_datach_scan(&[true; 129], 3));
    assert!(!sys.nes_datach_scan(&[true], 0));
    let idle = digest(&mut sys);
    assert!(sys.nes_datach_scan(&[true, false, true], 3));
    assert_ne!(digest(&mut sys), idle);
    assert!(!sys.nes_datach_scan(&[false], 1));
    tamper(&mut sys, |m| {
        let cart = &mut m.cart;
        write(cart, 0x8002, 0);
        cart.observe_ppu_addr(0x1800, 0);
        let NesBoard::Tier2(board) = &*cart else {
            panic!("expected tier-2 board");
        };
        let snapshot = board.debug_snapshot();
        assert_eq!(snapshot.select, 2);
        assert_eq!(snapshot.chr_regs[..4], [1, 1, 0, 1]);
        assert_eq!(cart.peek_cpu(0x5fff, 0), CpuReadResult::OpenBus);
        assert_eq!(cart.peek_cpu(0x6000, 0).resolve(0x81), 0x99);
        write(cart, 0x800d, 0);
        assert_eq!(cart.peek_cpu(0x7fff, 0).resolve(0xff), 0xef);
        write(cart, 0x800d, 0x80);
        cart.tick_m2(1);
        cart.reset_m2_only();
    });
    round_trip_and_refuse_corruption(&mut sys, &image);
    tamper(&mut sys, |m| {
        for (cycle, pins) in (2..=9).zip([24, 16, 16, 16, 24, 24, 24, 16]) {
            m.cart.tick_m2(cycle);
            assert_eq!(
                m.cart.read_cpu(0x6789, 0, cycle),
                CpuReadResult::Partial {
                    value: pins,
                    mask: 0x18
                }
            );
        }
    });
    assert!(sys.nes_datach_scan(&[true; 128], 1));
    tamper(&mut sys, |m| {
        for cycle in 0..128 {
            assert_eq!(m.cart.peek_cpu(0x6000, 0).resolve(0), 0x18);
            m.cart.tick_m2(cycle);
        }
        assert_eq!(m.cart.peek_cpu(0x6000, 0).resolve(0), 0x10);
    });
    let mut other = image;
    other[6] = 0x20;
    other[7] = 8;
    assert!(!boot(&other).nes_datach_scan(&[true], 1));
}

// The adapter uses D5. Clock the cartridge through the PPU mux, switching
// between a low register at $8000 and a high register at $8003.
#[derive(Clone, Copy)]
enum Port {
    Adapter,
    Cartridge,
}

impl Port {
    fn clock(self, cart: &mut NesBoard, high: bool, data: bool) {
        let pins = if data { 0x40 } else { 0 };
        match self {
            Self::Adapter => write(cart, 0x800d, pins | if high { 0x20 } else { 0 }),
            Self::Cartridge => {
                if !high {
                    cart.observe_ppu_addr(0x1000, 0);
                }
                write(cart, 0xfffd, pins);
                if high {
                    cart.observe_ppu_addr(0x2c00, 0);
                }
            }
        }
    }

    fn start(self, cart: &mut NesBoard) {
        self.clock(cart, false, true);
        self.clock(cart, true, true);
        self.clock(cart, true, false);
    }

    fn stop(self, cart: &mut NesBoard) {
        self.clock(cart, false, false);
        self.clock(cart, true, false);
        self.clock(cart, true, true);
        self.clock(cart, false, true);
    }

    fn send(self, cart: &mut NesBoard, byte: u8) {
        for shift in (0..8).rev() {
            let bit = byte & (1 << shift) != 0;
            self.clock(cart, false, bit);
            self.clock(cart, true, bit);
        }
        self.clock(cart, false, true);
        self.clock(cart, true, true);
        assert_eq!(cart.peek_cpu(0x6000, 0).resolve(0xff) & 0x10, 0);
        self.clock(cart, false, true);
    }

    fn receive(self, cart: &mut NesBoard) -> u8 {
        let mut result = 0;
        for _ in 0..8 {
            self.clock(cart, true, true);
            result = (result << 1) | ((cart.peek_cpu(0x7000, 0).resolve(0) >> 4) & 1);
            self.clock(cart, false, true);
        }
        self.clock(cart, true, true); // Host NACK.
        self.stop(cart);
        result
    }
}

#[test]
fn datach_two_clocks_program_and_read_independent_eeproms() {
    let image = rom(true);
    let mut sys = boot(&image);
    tamper(&mut sys, |m| {
        let cart = &mut m.cart;
        write(cart, 0x8000, 0);
        write(cart, 0x8003, 8);
        write(cart, 0x8007, 0); // PA12 is grounded at the ASIC.
        Port::Adapter.start(cart);
        Port::Adapter.send(cart, 0xa0);
        Port::Adapter.send(cart, 0xff);
        Port::Adapter.send(cart, 0x96);
        Port::Adapter.stop(cart);
        Port::Cartridge.start(cart);
        Port::Cartridge.send(cart, 0xfe); // Seven-bit address $7f, write.
        Port::Cartridge.send(cart, 0x35);
        Port::Cartridge.stop(cart);
        assert!(!cart.nvram_dirty());
        cart.reset_m2_only();
    });
    round_trip_and_refuse_corruption(&mut sys, &image);

    // Resume both programming deadlines in a fresh machine.
    let mut positional = vec![0; sys.nes_positional_len()];
    let mut scratch = sys.state_scratch();
    sys.nes_encode(&mut positional, &mut scratch).unwrap();
    let mut restored = boot(&image);
    restored.nes_decode(&positional, &mut scratch).unwrap();
    tamper(&mut restored, |m| {
        let cart = &mut m.cart;
        cart.tick_m2(8_949);
        assert!(!cart.nvram_dirty());
        cart.tick_m2(8_950);
        assert!(cart.nvram_dirty());
        assert_eq!(cart.internal_battery_ram().unwrap()[255], 0x96);
        assert_eq!(cart.prg_ram_block().unwrap().get(127), Some(0x35));
        cart.clear_nvram_dirty();
        assert!(!cart.nvram_dirty());

        Port::Adapter.start(cart);
        Port::Adapter.send(cart, 0xa0);
        Port::Adapter.send(cart, 0xff);
        Port::Adapter.start(cart);
        Port::Adapter.send(cart, 0xa1);
        assert_eq!(Port::Adapter.receive(cart), 0x96);
        Port::Cartridge.start(cart);
        Port::Cartridge.send(cart, 0xff);
        assert_eq!(Port::Cartridge.receive(cart), 0x35);
    });
    round_trip_and_refuse_corruption(&mut restored, &image);
}

#[test]
fn datach_shared_save_boot_identity_and_immutable_baseline() {
    let image = rom(true);
    let Load::Cartridge(cart) = loader::load(&image, &HardwareFields::default()).unwrap() else {
        panic!("expected Datach board");
    };
    let with_save = |bytes: &[u8]| {
        System::<Nes>::nes_power_on_resolved(
            NesConfig::ntsc(),
            &cart,
            NesBootMedia {
                battery_ram: Some(bytes),
                patch_digests: &[],
                tape: None,
            },
            INSTANCE,
        )
    };
    let mut bytes = [0x55; 384];
    bytes[..128].fill(0xc3);
    assert!(with_save(&bytes[..383]).is_err());
    let saved = with_save(&bytes).unwrap();
    assert_eq!(saved.nes_battery_ram().unwrap(), &bytes[..128]);
    assert_eq!(saved.nes_internal_battery_ram().unwrap(), &bytes[128..]);
    assert!(!saved.machine().cart.nvram_dirty());
    let mut changed = bytes;
    changed[383] ^= 1;
    let other = with_save(&changed).unwrap();
    assert_ne!(other.nes_state_identity(), saved.nes_state_identity());
    assert_ne!(
        boot(&rom(false)).nes_state_identity(),
        boot(&image).nes_state_identity()
    );
}

#[test]
fn datach_file_resumes_scan_and_partial_serial_byte_and_rejects_bad_length() {
    let image = rom(false);
    let mut source = boot(&image);
    assert!(source.nes_datach_scan(&[true, false], 2));
    tamper(&mut source, |m| {
        Port::Adapter.start(&mut m.cart);
        for bit in [true, false, true, false] {
            Port::Adapter.clock(&mut m.cart, false, bit);
            Port::Adapter.clock(&mut m.cart, true, bit);
        }
        m.cart.tick_m2(1);
    });
    let mut tools = source.nes_file_tools().unwrap();
    let mut file = vec![0; tools.size_bound()];
    let len = source.nes_save_file(&mut file, &mut tools).unwrap();
    file.truncate(len);
    let mut restored = boot(&image);
    restored.nes_load_file(&file, &mut tools).unwrap();
    assert_eq!(digest(&mut restored), digest(&mut source));
    tamper(&mut restored, |m| {
        let cart = &mut m.cart;
        assert_eq!(cart.peek_cpu(0x6000, 0).resolve(0), 8);
        cart.tick_m2(2);
        for _ in 0..4 {
            Port::Adapter.clock(cart, false, false);
            Port::Adapter.clock(cart, true, false);
        }
        Port::Adapter.clock(cart, false, true);
        Port::Adapter.clock(cart, true, true);
        assert_eq!(cart.peek_cpu(0x6000, 0).resolve(0), 0);
        Port::Adapter.clock(cart, false, true);
        Port::Adapter.send(cart, 7);
        Port::Adapter.send(cart, 0x47);
        Port::Adapter.stop(cart);
        cart.tick_m2(10_000);
        assert!(cart.nvram_dirty());
        assert_eq!(cart.internal_battery_ram().unwrap()[7], 0x47);
        assert!(cart.prg_ram_block().is_none());
    });

    let before = digest(&mut restored);
    let frame = file
        .windows(9)
        .position(|w| w == b"NDAT\x08\0\0\0\x01")
        .unwrap();
    let end = frame + 23 + DatachState::FILE_LEN;
    file[end - 1] = 129;
    let checksum = xxh64(0, &file[frame..end]);
    file[end..end + 8].copy_from_slice(&checksum.to_be_bytes());
    assert!(restored.nes_load_file(&file, &mut tools).is_err());
    assert_eq!(digest(&mut restored), before);
}

#[test]
fn datach_direct_clock_and_rejection_of_inconsistent_shared_pins() {
    let image = rom(true);
    let mut sys = boot(&image);
    let mut tools = sys.nes_file_tools().unwrap();
    let mut idle = vec![0; tools.size_bound()];
    let len = sys.nes_save_file(&mut idle, &mut tools).unwrap();
    tamper(&mut sys, |m| {
        let cart = &mut m.cart;
        // Hold the PPU address steady and drive external SCL by CPU writes.
        cart.observe_ppu_addr(0, 0);
        write(cart, 0x800d, 0x40);
        write(cart, 0x800d, 0); // External START, internal SCL low.
        for _ in 0..8 {
            write(cart, 0xfff0, 0);
            write(cart, 0xfff0, 8);
        }
        write(cart, 0x8000, 0);
        write(cart, 0x800d, 0x80);
        write(cart, 0x8000, 8);
        assert_eq!(cart.peek_cpu(0x6000, 0).resolve(0), 0); // ACK.
        write(cart, 0x8000, 0);
        assert_eq!(cart.peek_cpu(0x6000, 0).resolve(0), 0x10);
        write(cart, 0x800d, 0);
    });

    // Each chunk is valid on its own. The idle adapter says that the
    // host released SDA, while the cartridge records the last low write.
    let mut active = vec![0; tools.size_bound()];
    let size = sys.nes_save_file(&mut active, &mut tools).unwrap();
    let frame = |bytes: &[u8]| {
        let start = bytes
            .windows(9)
            .position(|w| w == b"NDAT\x08\0\0\0\x01")
            .unwrap();
        start..start + 23 + DatachState::FILE_LEN + 8
    };
    let target = frame(&active[..size]);
    active[target].copy_from_slice(&idle[frame(&idle[..len])]);
    let before = digest(&mut sys);
    assert_eq!(
        sys.nes_load_file(&active[..size], &mut tools),
        Err(top_state::file::Error::Scalar(
            top_state::StateError::InvalidScalar
        ))
    );
    assert_eq!(digest(&mut sys), before);
}
