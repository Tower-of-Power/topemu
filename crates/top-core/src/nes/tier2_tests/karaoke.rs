// SPDX-License-Identifier: MPL-2.0
//! Synthetic Karaoke Studio base and song cassette (mapper 188).

use alloc::{vec, vec::Vec};

use super::{
    CIRAM, CpuReadResult, Image, Mirroring, NesBoardTrait, assert_prg, boot, digest, prg_ram_range,
    round_trip_and_refuse_corruption, tamper, write,
};
use crate::nes::{NesPrgBacking, prelude::*};
use crate::{Play, RunOutcome, Time};

fn image(banks: u8) -> Vec<u8> {
    Image {
        mapper: 188,
        submapper: 0,
        prg_16k: banks,
        chr_8k: 0,
        prg_memory: 0,
        chr_ram: 7,
    }
    .bytes()
}

#[test]
fn karaoke_switches_both_chips_but_never_the_vectors() {
    let rom = image(16);
    let mut sys = boot(&rom);
    tamper(&mut sys, |m| {
        let cart = &mut m.cart;
        assert_prg(cart, 0x8001, 0);
        assert_eq!(cart.mirroring(), Mirroring::Horizontal);
        for bank in 0..16 {
            for (select, base) in [(0, 16), (0x10, 0)] {
                write(cart, 0xffff, select | bank);
                let page = base + 2 * (bank & 7);
                assert_prg(cart, 0x8001, page);
                assert_prg(cart, 0xa001, page + 1);
                assert_prg(cart, 0xc001, 14);
                assert_prg(cart, 0xe001, 15);
                assert_eq!(cart.prg_rom_offset(0xffff), Some(0x1ffff));
            }
        }
        // The currently selected ROM byte, not the incoming bank, wins low bits.
        write(cart, 0x8000, 0x03);
        assert_prg(cart, 0x8001, 22);
        write(cart, 0x8001, 0xff);
        assert_prg(cart, 0x8001, 12);
        assert_eq!(cart.mirroring(), Mirroring::Vertical);
        write(cart, 0xc001, 0xff);
        assert_prg(cart, 0x8001, 28);
    });
    round_trip_and_refuse_corruption(&mut sys, &rom);
}

#[test]
fn karaoke_empty_slot_floats_and_allows_uncontended_writes() {
    let rom = image(8);
    let mut sys = boot(&rom);
    tamper(&mut sys, |m| {
        let cart = &mut m.cart;
        for select in [0, 1, 7, 0x6f] {
            write(cart, 0xc000, select);
            for addr in [0x8000, 0x8001, 0xa000, 0xbfff] {
                assert_eq!(cart.prg_rom_offset(addr), None);
                assert_eq!(cart.peek_cpu(addr, 0), CpuReadResult::OpenBus);
                assert_eq!(cart.read_cpu(addr, 0xa6, 0).resolve(0xa6), 0xa6);
            }
            assert_prg(cart, 0xc001, 14);
            write(cart, 0x8001, 0x15);
            assert_prg(cart, 0x8001, 10);
        }
        write(cart, 0xbfff, 0x42);
    });
    let windows = sys.nes_debug_view().board_snapshot().prg_windows;
    assert_eq!(windows[0].backing, NesPrgBacking::KaraokeMicrophone);
    assert_eq!(windows[1].backing, NesPrgBacking::OpenBus);
    assert_eq!(windows[2].backing, NesPrgBacking::OpenBus);
    assert_eq!(windows.map(|w| w.fixed), [true, false, false, true, true]);
    round_trip_and_refuse_corruption(&mut sys, &rom);
}

#[test]
fn karaoke_idle_microphone_drives_only_three_bits_and_ignores_writes() {
    let mut sys = boot(&image(8));
    tamper(&mut sys, |m| {
        let cart = &mut m.cart;
        assert_eq!(prg_ram_range(cart), None);
        assert_eq!(cart.peek_cpu(0x5fff, 0), CpuReadResult::OpenBus);
        let before = cart.save_state();
        for addr in [0x6000, 0x6fff, 0x7000, 0x7fff] {
            write(cart, addr, 0);
            assert_eq!(
                cart.peek_cpu(addr, 0xff),
                CpuReadResult::Partial { value: 3, mask: 7 }
            );
            for bus in 0..=u8::MAX {
                assert_eq!(cart.read_cpu(addr, bus, 0).resolve(bus), (bus & 0xf8) | 3);
            }
        }
        assert_eq!(cart.save_state(), before);
        assert!(!cart.irq_asserted());
        assert!(!cart.nvram_dirty());
    });
}

#[test]
fn karaoke_ciram_switch_and_chr_ram_survive_reset_and_restore() {
    let rom = image(16);
    let mut sys = boot(&rom);
    tamper(&mut sys, |m| {
        let cart = &mut m.cart;
        let mut ciram = CIRAM;
        cart.write_ppu(0, 0x12, &mut ciram, 0);
        cart.write_ppu(0x1fff, 0x34, &mut ciram, 0);
        cart.write_ppu(0x2000, 0x56, &mut ciram, 0);
        cart.write_ppu(0x2c00, 0x78, &mut ciram, 0);
        write(cart, 0x8000, 0x37);
        assert_eq!(cart.peek_ppu(0x2400, &ciram), 0x56);
        assert_eq!(cart.peek_ppu(0x2800, &ciram), 0x78);
        write(cart, 0xc000, 0xc5);
        cart.reset_m2_only();
        assert_prg(cart, 0x8001, 26);
        assert_eq!(cart.mirroring(), Mirroring::Vertical);
        assert_eq!(cart.peek_ppu(0x2400, &ciram), 0x78);
        assert_eq!(cart.peek_ppu(0x2800, &ciram), 0x56);
        assert_eq!(cart.peek_ppu(0, &ciram), 0x12);
        assert_eq!(cart.peek_ppu(0x1fff, &ciram), 0x34);
    });
    round_trip_and_refuse_corruption(&mut sys, &rom);
}

#[test]
fn karaoke_cpu_boots_from_base_and_resumes_with_the_same_cassette() {
    for (banks, expected) in [(8, 0x80), (16, 22)] {
        let mut rom = image(banks);
        let fixed = 16 + 7 * 0x4000;
        let code = [
            0xa9, 0x43, 0x8d, 0x00, 0x80, // Select cassette bank 3.
            0xad, 0x01, 0x80, 0x85, 0x00, // Read $8001 or float the operand high byte.
            0xad, 0xff, 0x7f, 0x85, 0x01, // Sample the microphone over $7F.
            0x4c, 0x05, 0xc0, // Repeat the reads without rewriting the latch.
        ];
        rom[fixed..fixed + code.len()].copy_from_slice(&code);
        rom[fixed + 0x3ffc..fixed + 0x3ffe].copy_from_slice(&[0x00, 0xc0]);
        let mut sys = boot(&rom);
        let identity = sys.nes_state_identity();
        let cut = Time::nes(2400);
        assert_eq!(
            sys.nes_run_until_video(&mut Play, cut, &mut ()),
            RunOutcome::Reached(cut)
        );
        assert_eq!(sys.peek_cpu(0), expected);
        assert_eq!(sys.peek_cpu(1), 0x7b);
        assert_eq!(sys.nes_state_identity(), identity);
        let mut tools = sys.nes_file_tools().unwrap();
        let mut file = vec![0; tools.size_bound()];
        let len = sys.nes_save_file(&mut file, &mut tools).unwrap();
        let mut restored = boot(&rom);
        restored.nes_load_file(&file[..len], &mut tools).unwrap();
        assert_eq!(restored.peek_cpu(0x8001), sys.peek_cpu(0x8001));
        for machine in [&mut sys, &mut restored] {
            let end = Time::nes(4800);
            assert_eq!(
                machine.nes_run_until_video(&mut Play, end, &mut ()),
                RunOutcome::Reached(end)
            );
            assert_eq!(machine.peek_cpu(0), expected);
        }
        assert_eq!(digest(&mut sys), digest(&mut restored));
        if banks == 16 {
            rom[16 + 128 * 1024] ^= 1;
            let mut other = boot(&rom);
            assert_ne!(other.nes_state_identity().0, identity.0);
            assert!(other.nes_load_file(&file[..len], &mut tools).is_err());
            assert_eq!(other.cut(), Time::nes(0));
        }
    }
}
