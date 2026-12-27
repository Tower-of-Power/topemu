// SPDX-License-Identifier: MPL-2.0
//! Synthetic `QTa` cartridge plus adapter. All addresses below are bus addresses.

use alloc::{vec, vec::Vec};
use top_time::NesTimingProfile;

use super::{
    CIRAM, CpuReadResult, Image, Mirroring, NesBoard, NesBoardTrait, assert_prg, boot, digest,
    prg_ram_range, round_trip_and_refuse_corruption, tamper, write,
};
use crate::nes::prelude::*;

fn rom() -> Vec<u8> {
    Image {
        mapper: 547,
        submapper: 0,
        prg_16k: 40,
        chr_8k: 16,
        prg_memory: 0x77,
        chr_ram: 7,
    }
    .bytes()
}

#[test]
fn qta_prg_chip_select_translation_ports_and_fixed_vectors() {
    let image = rom();
    let mut sys = boot(&image);
    tamper(&mut sys, |m| {
        let cart = &mut m.cart;
        for addr in [0x8001, 0xa001, 0xc001] {
            assert_prg(cart, addr, 0);
        }
        assert_prg(cart, 0xe001, 79);
        assert_eq!(cart.prg_rom_offset(0xffff), Some(640 * 1024 - 1));
        write(cart, 0xd2ff, 0xbf);
        write(cart, 0xd312, 0x40);
        write(cart, 0xd400, 0xff);
        write(cart, 0x8200, 0);
        write(cart, 0xde00, 0);
        write(cart, 0xdfff, 0);
        assert_prg(cart, 0x8001, 15);
        assert_prg(cart, 0xa001, 16);
        assert_prg(cart, 0xc001, 79);
        assert_prg(cart, 0xe001, 79);
        write(cart, 0xdbff, 0xfe);
        write(cart, 0xdc10, 0xc3);
        write(cart, 0xdd01, 0xb5);
        let before = cart.save_state();
        for (addr, value) in [(0xdc00, 0x8e), (0xdd00, 0xda)] {
            assert_eq!(cart.prg_rom_offset(addr), None);
            assert_eq!(cart.peek_cpu(addr, 0), CpuReadResult::Driven(value));
            assert_eq!(cart.read_cpu(addr, 0, 1), CpuReadResult::Driven(value));
            assert_eq!(cart.peek_cpu(addr + 1, 0), CpuReadResult::Driven(0xff));
            assert!(cart.prg_rom_offset(addr + 1).is_some());
        }
        assert_eq!(cart.save_state(), before);
    });
    round_trip_and_refuse_corruption(&mut sys, &image);
}

#[test]
fn qta_ram_windows_alias_both_halves_but_only_cartridge_writes_dirty_saves() {
    let image = rom();
    let mut sys = boot(&image);
    tamper(&mut sys, |m| {
        let cart = &mut m.cart;
        assert_eq!(prg_ram_range(cart), None);
        for selector in [8, 9, 0, 1] {
            write(cart, 0xd0ff, 0xf6 | selector);
            write(cart, 0x6000, 0xa0 | selector);
            write(cart, 0x6fff, 0xb0 | selector);
            assert_eq!(cart.nvram_dirty(), selector < 8);
        }
        for selector in [1, 9, 0, 8] {
            write(cart, 0xd100, selector);
            assert_eq!(cart.peek_cpu(0x7000, 0).resolve(0), 0xa0 | selector);
            assert_eq!(cart.peek_cpu(0x7fff, 0).resolve(0), 0xb0 | selector);
            assert_eq!(cart.peek_cpu(0x6000, 0).resolve(0), 0xa1);
        }
        write(cart, 0xd000, 8);
        write(cart, 0x7fff, 0x17);
        assert_eq!(cart.peek_cpu(0x6fff, 0).resolve(0), 0x17);
        cart.clear_nvram_dirty();
        assert!(!cart.nvram_dirty());
    });
    let save = sys.nes_battery_ram().unwrap();
    assert_eq!(save.len(), 8192);
    assert_eq!((save[0], save[8191]), (0xa0, 0xb1));
    assert!(sys.nes_internal_battery_ram().is_none());
    round_trip_and_refuse_corruption(&mut sys, &image);
}

#[test]
fn qta_irq_carry_reload_acknowledge_and_console_reset() {
    let image = rom();
    let mut sys = boot(&image);
    tamper(&mut sys, |m| {
        let cart = &mut m.cart;
        write(cart, 0xd6ff, 0xfe);
        write(cart, 0xd701, 0xff);
        write(cart, 0xd901, 0xff);
        write(cart, 0xd600, 0xfd);
        cart.tick_m2(1);
        assert!(!cart.irq_asserted());
        cart.tick_m2(2);
        assert!(cart.irq_asserted());
        cart.tick_m2(3);
        cart.reset_m2_only();
        assert!(cart.irq_asserted());
        write(cart, 0xd8ff, 0);
        assert!(!cart.irq_asserted());
        cart.tick_m2(4);
        assert!(!cart.irq_asserted());
        cart.tick_m2(5);
        assert!(cart.irq_asserted());
        write(cart, 0xd900, 2);
        assert!(!cart.irq_asserted());
        for cycle in 6..=8 {
            cart.tick_m2(cycle);
        }
        assert!(cart.irq_asserted());
        write(cart, 0xd800, 0xff);
        for cycle in 9..=12 {
            cart.tick_m2(cycle);
        }
        assert!(!cart.irq_asserted());
        write(cart, 0xd900, 1);
        write(cart, 0xd800, 0);
        for cycle in 13..=15 {
            cart.tick_m2(cycle);
        }
        assert!(cart.irq_asserted());
        write(cart, 0xd900, 0);
        write(cart, 0xd700, 0xfe);
        write(cart, 0xd600, 0xff);
        write(cart, 0xd900, 6);
        for cycle in 16..=271 {
            cart.tick_m2(cycle);
            assert!(!cart.irq_asserted());
        }
        cart.tick_m2(272);
        assert!(cart.irq_asserted());
    });
    round_trip_and_refuse_corruption(&mut sys, &image);
}

fn shadow(cart: &mut NesBoard, addr: u16, select: u8, ciram: &mut [u8; 2048]) {
    write(cart, 0xda00, 1);
    cart.write_ppu(addr, select, ciram, 0);
    write(cart, 0xda00, 0);
}

#[test]
fn qta_ciram_and_shadow_share_mirroring_but_pattern_ram_has_separate_selectors() {
    let image = rom();
    let mut sys = boot(&image);
    tamper(&mut sys, |m| {
        let cart = &mut m.cart;
        let mut ciram = CIRAM;
        assert_eq!(cart.mirroring(), Mirroring::Vertical);
        cart.write_ppu(0, 0x31, &mut ciram, 0);
        cart.write_ppu(0x1000, 0x62, &mut ciram, 0);
        write(cart, 0xd5ff, 0xff);
        assert_eq!(cart.read_ppu(0, &ciram, 0), 0x62);
        cart.write_ppu(0x0fff, 0x98, &mut ciram, 0);
        assert_eq!(cart.peek_ppu(0x1fff, &ciram), 0x98);
        for (mode, second, mirror) in [(0, 0x2400, 0x2800), (2, 0x2800, 0x2400)] {
            write(cart, 0xdaff, mode);
            cart.write_ppu(0x2000, 2, &mut ciram, 0);
            cart.write_ppu(second, 3, &mut ciram, 0);
            write(cart, 0xda00, mode | 0xfd);
            cart.write_ppu(mirror, 0xbe, &mut ciram, 0);
            cart.write_ppu(0x2c00, 1, &mut ciram, 0);
            assert_eq!(cart.read_background(0x2000, &ciram, 0), 2);
            assert_eq!(cart.peek_ppu(second, &ciram), 3);
            assert_eq!(cart.read_ppu(0x23c0, &ciram, 0), 0);
            assert_eq!(cart.read_background(0x1000, &ciram, 0), 0x31);
            assert_eq!(cart.read_background(second, &ciram, 0), 3);
            assert_eq!(cart.read_background(0, &ciram, 0), 0x62);
            assert_eq!(cart.peek_ppu(mirror + 0x1000, &ciram), 2);
        }
        assert_eq!(cart.mirroring(), Mirroring::Horizontal);
        write(cart, 0xd500, 0);
        assert_eq!(cart.peek_ppu(0, &ciram), 0x31);
        assert_eq!(cart.peek_ppu(0x1000, &ciram), 0x62);
    });
    round_trip_and_refuse_corruption(&mut sys, &image);
}

#[test]
fn qta_font_fetches_all_quadrants_rows_planes_and_page_boundaries() {
    let mut image = rom();
    let font = &mut image[16 + 640 * 1024..];
    for glyph in font.chunks_exact_mut(32) {
        for (i, byte) in glyph.iter_mut().enumerate() {
            *byte = u8::try_from(i).unwrap();
        }
    }
    font[0] = 0x34;
    font[131_071] = 0xa5;
    let mut sys = boot(&image);
    tamper(&mut sys, |m| {
        let cart = &mut m.cart;
        let mut ciram = CIRAM;
        for (select, plane) in [(0x40, 0), (0xff, 0xff)] {
            shadow(cart, 0x2000, select, &mut ciram);
            assert_eq!(cart.read_background(0x2000, &ciram, 0), 0);
            for (addr, first) in [(0x40, 0), (0x50, 1), (0x60, 16), (0x70, 17)] {
                for row in 0..8 {
                    let expected = first + 2 * u8::try_from(row).unwrap();
                    assert_eq!(cart.read_background(addr + row, &ciram, 0), expected);
                    assert_eq!(cart.read_background(0x1008 + addr + row, &ciram, 0), plane);
                }
            }
            let edge = if select == 0x40 {
                (0, 0x34)
            } else {
                (0x1ff7, 0xa5)
            };
            assert_eq!(cart.read_background(edge.0, &ciram, 0), edge.1);
        }
    });
}

#[test]
fn qta_render_pipeline_samples_once_per_tile_and_keeps_ciram_attributes() {
    let mut image = rom();
    image[16 + 640 * 1024 + 2048 + 1] = 0x57;
    let mut sys = boot(&image);
    tamper(&mut sys, |m| {
        let ppu = &mut m.ppu;
        let mut ciram = CIRAM;
        let cart = &mut m.cart;
        assert!(ppu.ciram.set(0, 1));
        assert!(ppu.ciram.set(0x3c0, 3));
        shadow(cart, 0x2000, 0xc1, &mut ciram);
        ppu.state.line = 0;
        ppu.state.dot = 1;
        ppu.state.mask = 0x18;
        ppu.state.ctrl = 0x10;
        for dot in 1..=8 {
            let _ = ppu.tick_dot_on_bus(NesTimingProfile::Ntsc, cart, dot / 3);
            if dot == 2 {
                shadow(cart, 0x2000, 0, &mut ciram);
            }
        }
        assert_eq!((ppu.state.nt_latch, ppu.state.at_latch), (1, 3));
        assert_eq!((ppu.state.bg_lo_latch, ppu.state.bg_hi_latch), (0x57, 0xff));
        for dot in 9..=16 {
            let _ = ppu.tick_dot_on_bus(NesTimingProfile::Ntsc, cart, dot / 3);
        }
        assert_eq!((ppu.state.bg_lo_latch, ppu.state.bg_hi_latch), (0, 0));
    });
}

#[test]
fn qta_both_state_formats_resume_shadow_latch_and_partially_elapsed_irq() {
    let image = rom();
    let mut sys = boot(&image);
    tamper(&mut sys, |m| {
        let cart = &mut m.cart;
        let mut ciram = CIRAM;
        write(cart, 0xd000, 9);
        write(cart, 0x6000, 0x93);
        write(cart, 0x7000, 0x29);
        cart.write_ppu(0, 0x55, &mut ciram, 0);
        shadow(cart, 0x2000, 0xc3, &mut ciram);
        let _ = cart.read_background(0x2000, &ciram, 0);
        shadow(cart, 0x2000, 0, &mut ciram);
        shadow(cart, 0x2400, 0x45, &mut ciram);
        write(cart, 0xd600, 0xfe);
        write(cart, 0xd700, 0xff);
        write(cart, 0xd900, 3);
        cart.tick_m2(1);
    });
    let expected = digest(&mut sys);
    let mut tools = sys.nes_file_tools().unwrap();
    let mut file = vec![0; tools.size_bound()];
    let len = sys.nes_save_file(&mut file, &mut tools).unwrap();
    let mut positional = vec![0; sys.nes_positional_len()];
    let mut scratch = sys.state_scratch();
    sys.nes_encode(&mut positional, &mut scratch).unwrap();
    for portable in [true, false] {
        let mut restored = boot(&image);
        if portable {
            restored.nes_load_file(&file[..len], &mut tools).unwrap();
        } else {
            restored.nes_decode(&positional, &mut scratch).unwrap();
        }
        assert_eq!(digest(&mut restored), expected);
        tamper(&mut restored, |m| {
            let cart = &mut m.cart;
            assert_eq!(cart.peek_cpu(0x6000, 0).resolve(0), 0x93);
            assert_eq!(cart.peek_cpu(0x7000, 0).resolve(0), 0x29);
            assert_eq!(cart.read_background(0, &CIRAM, 0), 6);
            assert_eq!(cart.read_background(8, &CIRAM, 0), 0xff);
            let _ = cart.read_background(0x2000, &CIRAM, 0);
            assert_eq!(cart.read_background(0, &CIRAM, 0), 0x55);
            let _ = cart.read_background(0x2400, &CIRAM, 0);
            assert_eq!(cart.read_background(0, &CIRAM, 0), 10);
            assert!(!cart.irq_asserted());
            cart.tick_m2(2);
            assert!(cart.irq_asserted());
        });
    }
}

#[test]
fn qta_debug_hook_records_font_planes_without_changing_machine_state() {
    use crate::nes::{
        NesDebugEvent, NesFrameWorkspace,
        state_tests::{AvJournal, Journal},
    };
    use crate::{Inspect, Play, RunOutcome, TableKind, Time};

    let image = rom();
    let mut plain = boot(&image);
    let mut hooked = boot(&image);
    for sys in [&mut plain, &mut hooked] {
        tamper(sys, |m| {
            let mut ciram = CIRAM;
            shadow(&mut m.cart, 0x2000, 0xc3, &mut ciram);
            m.ppu.state.mask = 0x18;
        });
    }
    // Stop after the first tile. Font page 3 starts at 1 KiB block 6.
    let cut = Time::nes(73);
    assert_eq!(
        plain.nes_run_until_video(&mut Play, cut, &mut ()),
        RunOutcome::Reached(cut)
    );
    let mut exec = Inspect::trace(Journal::default(), TableKind::Exact);
    exec.stopping = true;
    let mut workspace = NesFrameWorkspace {
        recovery: &mut hooked.slot(),
        equality: &mut hooked.slot(),
    };
    let run = hooked.run_debug_frame(
        &mut exec,
        cut,
        &mut workspace,
        (None, None),
        &mut AvJournal::default(),
        Some(|inspect, _, event, _| {
            if let NesDebugEvent::Ppu {
                address,
                value,
                write: false,
                render: true,
            } = event
            {
                inspect.obs.ppu_reads.push((address, value));
            }
            false
        }),
    );
    assert_eq!(run.outcome, RunOutcome::Reached(cut));
    assert_eq!(
        exec.obs.ppu_reads,
        [(0x2000, 0), (0x23c0, 0), (0, 6), (8, 0xff)]
    );
    assert_eq!(hooked.machine().ppu.state.bg_lo_latch, 6);
    assert_eq!(hooked.machine().ppu.state.bg_hi_latch, 0xff);
    assert_eq!(digest(&mut hooked), digest(&mut plain));
}
