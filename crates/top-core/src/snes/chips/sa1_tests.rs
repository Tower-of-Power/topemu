// SPDX-License-Identifier: MPL-2.0

use crate::snes::WithMachine;
use alloc::{vec, vec::Vec};
use core::num::NonZeroU64;
use top_state::file::Directory;
use top_time::Time;

use crate::{
    System,
    snes::{
        Board, BusBeat, DebugObserver, DebugRequest, Machine, Snes, SnesDebugExt, SnesExt,
        SnesRunExt, SnesStateExt, StopOutcome, board::PowerOnPolicy, cart::Mapper,
    },
};
use top_snes::chips::sa1::{IRAM_LEN, Math, RESULT_MASK, Sa1Cycle, plane_offset};
use top_w65c816::CycleKind;

fn fixture(program: &[u8], bwram: usize, battery: bool) -> System<Snes> {
    let mut rom = vec![0xdb; 0x10_0000];
    rom[0x100..0x100 + program.len()].copy_from_slice(program);
    rom[0x7ffc..0x7ffe].copy_from_slice(&0x8000u16.to_le_bytes());
    System::snes_boot(
        Board::default(),
        Mapper::Sa1 { battery },
        rom.into_boxed_slice(),
        bwram,
        PowerOnPolicy::Zeroed,
        NonZeroU64::MIN,
    )
    .unwrap()
}

fn sa1(m: &mut Machine, reg: u16, value: u8) {
    m.state
        .sa1
        .as_mut()
        .unwrap()
        .write_reg(m.sa1_iram.as_mut().unwrap(), reg, value, true);
}

fn release(m: &mut Machine, pc: u16) {
    let [lo, hi] = pc.to_le_bytes();
    m.write(0x2203, lo, m.state.master, false);
    m.write(0x2204, hi, m.state.master, false);
    m.write(0x2200, 0, m.state.master, false);
}

fn write_sa1_mem(m: &mut Machine, address: u32, value: u8) {
    let state = m.state.sa1.as_ref().unwrap();
    let target = state.target(address);
    state.write_memory(
        &mut m.cart,
        m.sa1_iram.as_mut().unwrap(),
        target,
        value,
        true,
    );
}

#[derive(Debug, Default, PartialEq, Eq)]
struct Trace {
    host: Vec<BusBeat>,
    chip: Vec<(Time, Sa1Cycle)>,
    stop_pc: Option<u32>,
}

impl DebugObserver for Trace {
    fn bus(&mut self, beat: BusBeat) {
        self.host.push(beat);
    }

    fn sa1_cycle(&mut self, at: Time, cycle: Sa1Cycle) {
        self.chip.push((at, cycle));
    }

    fn sa1_execute(&self, pc: u32) -> bool {
        self.stop_pc == Some(pc)
    }
}

fn run(system: &mut System<Snes>, edge: u64, trace: &mut Trace) {
    let at = Time::snes_master(edge);
    assert_eq!(
        system.run_snes(at, DebugRequest::default(), trace),
        StopOutcome::Reached(at)
    );
}

#[test]
fn reset_and_dual_cpu_super_mmc() {
    let mut system = fixture(&[0xa9, 7, 0xdb], 0x8000, false);
    let mut trace = Trace::default();
    run(&mut system, 400, &mut trace);
    assert!(trace.chip.is_empty());
    let regs = system.with_machine(|m| {
        sa1(m, 0x222a, 0xff);
        release(m, 0x8100);
        assert_eq!(m.state.sa1.as_ref().unwrap().reg(0x222a), 0);
        m.state.sa1.as_ref().unwrap().registers()
    });
    assert_eq!((regs.k, regs.pc, regs.e), (0, 0x8100, true));
    run(&mut system, 420, &mut trace);
    assert_eq!(system.snes_sa1_registers().unwrap().a, 7);

    system.with_machine(|m| {
        m.cart.rom = vec![0; 0x80_0000].into_boxed_slice();
        for mb in 0u8..8 {
            m.cart.rom[usize::from(mb) << 20] = mb;
            m.cart.rom[(usize::from(mb) << 20) + 0x8000] = 0x80 | mb;
        }
        for (slot, lo, hi) in [
            (0u8, 0u8, 0xc0u8),
            (1, 0x20, 0xd0),
            (2, 0x80, 0xe0),
            (3, 0xa0, 0xf0),
        ] {
            for bank in 0..8 {
                for mode in [0, 0x80] {
                    m.write(0x2220 + u32::from(slot), mode | bank, 420, false);
                    for (address, value) in [
                        (u32::from(hi) << 16, bank),
                        ((u32::from(hi) << 16) | 0x8000, 0x80 | bank),
                        (
                            (u32::from(lo) << 16) | 0x8000,
                            if mode == 0 { slot } else { bank },
                        ),
                        (
                            ((u32::from(lo) + 1) << 16) | 0x8000,
                            0x80 | if mode == 0 { slot } else { bank },
                        ),
                    ] {
                        assert_eq!(m.peek(address), value);
                        assert_eq!(
                            m.state.sa1.as_ref().unwrap().peek(
                                &m.cart,
                                m.sa1_iram.as_ref().unwrap(),
                                address
                            ),
                            value
                        );
                    }
                }
            }
        }
    });
}

#[test]
fn sa1_header_resolves_bwram_and_battery_iram() {
    for (cart_type, exponent, length) in [(0x34, 3, 0), (0x35, 3, 0x2000), (0x35, 0, 0x800)] {
        let mut rom = vec![0xdb; 0x8000];
        rom[0] = 0x78;
        rom[0x7fd5..0x7fda].copy_from_slice(&[0x23, cart_type, 5, exponent, 1]);
        rom[0x7ffc..0x7ffe].copy_from_slice(&0x8000u16.to_le_bytes());
        let (profile, _) = top_cart::snes::resolve_header_fallback(&rom).unwrap();
        assert_eq!(
            profile.mapper,
            Mapper::Sa1 {
                battery: cart_type == 0x35
            }
        );
        assert_eq!(profile.sram.bytes(), if exponent == 0 { 0 } else { 0x2000 });
        assert_eq!(profile.battery_bytes(), length);
    }
}

#[test]
fn bwram_banking_bitmap_and_shared_protection() {
    let mut system = fixture(&[], 0x8000, false);
    system.with_machine(|m| {
        m.write(0x2226, 0x80, 0, false);
        m.write(0x2224, 1, 0, false);
        m.write(0x6000, 0x42, 0, false);
        assert_eq!(m.peek(0x40_2000), 0x42);
        sa1(m, 0x2225, 1);
        assert_eq!(
            m.state
                .sa1
                .as_ref()
                .unwrap()
                .peek(&m.cart, m.sa1_iram.as_ref().unwrap(), 0x6000),
            0x42
        );
        sa1(m, 0x2225, 0x80);
        sa1(m, 0x223f, 0x80);
        for pixel in 0u8..4 {
            write_sa1_mem(m, 0x60_0000 + u32::from(pixel), pixel);
        }
        assert_eq!(m.peek(0x40_0000), 0xe4);
        sa1(m, 0x223f, 0);
        write_sa1_mem(m, 0x6000, 0xa);
        write_sa1_mem(m, 0x60_0001, 5);
        assert_eq!(m.peek(0x40_0000), 0x5a);
        m.write(0x2228, 2, 0, false);
        m.write(0x2226, 0, 0, false);
        m.write(0x40_0000, 0xff, 0, false);
        write_sa1_mem(m, 0x60_0001, 0xf);
        assert_eq!(m.peek(0x40_0000), 0x5a);
        m.write(0x40_0400, 0x77, 0, false);
        assert_eq!(m.peek(0x40_0400), 0x77);
        sa1(m, 0x2227, 0x80);
        m.write(0x40_0000, 0xff, 0, false);
        write_sa1_mem(m, 0x60_0001, 1);
        assert_eq!(m.peek(0x40_0000), 0x1f);
    });
}

#[test]
fn iram_write_masks_and_battery_profile() {
    let mut system = fixture(&[], 0, true);
    system.with_machine(|m| {
        for enabled in 0u8..8 {
            m.write(0x2229, 1 << enabled, 0, false);
            sa1(m, 0x222a, 1 << enabled);
            for block in 0u8..8 {
                let at = u32::from(block) * 256;
                let previous = m.peek(0x3000 + at);
                m.write(0x3000 + at, 0x80 | enabled, 0, false);
                assert_eq!(
                    m.peek(0x3000 + at),
                    if block == enabled {
                        0x80 | enabled
                    } else {
                        previous
                    }
                );
                write_sa1_mem(m, at, enabled + 1);
                assert_eq!(
                    m.peek(0x3000 + at),
                    if block == enabled {
                        enabled + 1
                    } else {
                        previous
                    }
                );
            }
        }
    });
    let bytes = system.snes_sram();
    assert_eq!(bytes.len(), IRAM_LEN);
    let mut reboot = fixture(&[], 0, true);
    reboot.snes_import_initial_sram(bytes).unwrap();
    assert_eq!(reboot.snes_sa1_iram().unwrap(), bytes);
}

fn contention_case(pc: u16, program: &[u8], busy: u32) -> usize {
    let mut system = fixture(&[], 0x8000, false);
    system.with_machine(|m| {
        let at = usize::from(pc);
        if pc >= 0x8000 {
            m.cart.rom[at - 0x8000..at - 0x8000 + program.len()].copy_from_slice(program);
        } else if pc >= 0x6000 {
            assert!(m.cart.sram.write(at - 0x6000, program));
        } else {
            assert!(m.sa1_iram.as_mut().unwrap().write(at, program));
        }
        release(m, pc);
        m.state.sa1.as_mut().unwrap().host_access(busy, false);
        let mut count = 0;
        for now in (1..512).step_by(2) {
            count += usize::from(m.tick_sa1(now).is_some_and(|cycle| cycle.retired));
        }
        count
    })
}

#[test]
fn matching_bus_class_slows_only_sa1_and_rom_refills_add_cycles() {
    for (pc, busy) in [(0x8100, 0xc0_0000), (0x0100, 0x3000), (0x6100, 0x40_0000)] {
        let prog = [0x80, 0xfe]; // BRA back to its own opcode.
        assert!(contention_case(pc, &prog, 0x7e_0000) > contention_case(pc, &prog, busy));
        let other_class = if busy == 0x3000 { 0xc0_0000 } else { 0x3000 };
        assert_eq!(
            contention_case(pc, &prog, 0x7e_0000),
            contention_case(pc, &prog, other_class)
        );
    }
    assert!(contention_case(0x8100, &[0x80, 0xfe], 0) > contention_case(0x8101, &[0x80, 0xfe], 0));

    let jmp = [0x4c, 0x00, 0x81];
    let (plain, conflict) = (
        contention_case(0x8100, &jmp, 0),
        contention_case(0x8100, &jmp, 0xc0_0000),
    );
    assert!(plain > conflict);

    // JSR and RTS both refill the ROM queue. Enable the emulation stack's
    // I-RAM block before the first call.
    let mut sys = fixture(
        &[
            0xa9, 2, 0x8d, 0x2a, 0x22, 0x20, 0x0b, 0x81, 0x4c, 5, 0x81, 0x60,
        ],
        0,
        false,
    );
    sys.with_machine(|m| release(m, 0x8100));
    let mut trace = Trace::default();
    run(&mut sys, 120, &mut trace);
    for (from, to) in [(0x8105, 0x810b), (0x810b, 0x8108)] {
        let start = trace
            .chip
            .iter()
            .position(|(_, cycle)| {
                cycle.pins.addr == from && cycle.pins.kind == CycleKind::ValidProgramFetch
            })
            .unwrap();
        let after = &trace.chip[start..];
        let retirement = after.iter().position(|(_, cycle)| cycle.retired).unwrap();
        let (next_at, next) = after[retirement + 1];
        assert_eq!(next.pins.addr, to);
        assert_eq!(next_at.edge - after[retirement].0.edge, 4);
    }

    let mut host_traces = Vec::new();
    for running in [false, true] {
        let mut sys = fixture(&[0x80, 0xfe], 0x8000, false);
        // S-CPU polls ROM.
        sys.with_machine(|m| m.cart.rom[..3].copy_from_slice(&[0x4c, 0, 0x80]));
        if running {
            sys.with_machine(|m| release(m, 0x8100));
        }
        let mut trace = Trace::default();
        run(&mut sys, 700, &mut trace);
        host_traces.push(trace.host);
    }
    assert_eq!(host_traces[0], host_traces[1]);
}

fn dma_setup(m: &mut Machine, path: u8, src: u32, dst: u32, count: u16) {
    sa1(m, 0x2230, 0x80 | path);
    let [lo, hi] = count.to_le_bytes();
    sa1(m, 0x2238, lo);
    sa1(m, 0x2239, hi);
    for (i, byte) in (0x2232..=0x2234).zip(src.to_le_bytes()) {
        m.write(i, byte, m.state.master, false);
    }
    let [lo, hi, bank, _] = dst.to_le_bytes();
    m.write(0x2235, lo, m.state.master, false);
    m.write(0x2236, hi, m.state.master, false);
    if path & 4 != 0 {
        m.write(0x2237, bank, m.state.master, false);
    }
}

#[test]
fn all_normal_dma_paths_bypass_protection_and_signal_completion() {
    let contents: Vec<u8> = (0..=u8::MAX).collect();
    for (path, src) in [(0, 0xc0_0200), (4, 0xc0_0200), (1, 0x200), (6, 0x200)] {
        let mut system = fixture(&[0xdb], 0x8000, false);
        system.with_machine(|m| {
            m.cart.rom[0x200..0x300].copy_from_slice(&contents);
            assert!(m.cart.sram.write(0x200, &contents));
            assert!(m.sa1_iram.as_mut().unwrap().write(0x200, &contents));
            release(m, 0x8100);
            sa1(m, 0x220a, 0x20);
            dma_setup(m, path, src, 0x400, 256);
            for master in (1..1200).step_by(2) {
                let _ = m.tick_sa1(master);
            }
            let dest = if path & 4 == 0 {
                m.sa1_iram.as_ref().unwrap().bytes()
            } else {
                m.cart.sram.bytes()
            };
            assert_eq!(dest[0x400..0x500], contents);
            let chip = m.state.sa1.as_ref().unwrap();
            assert_eq!(
                (chip.addr(0x2232), chip.addr(0x2235), chip.word(0x2238)),
                (src + 256, 0x500, 0)
            );
            assert!(chip.lines().irq);
            sa1(m, 0x220b, 0x20);
            assert!(!m.state.sa1.as_ref().unwrap().lines().irq);
            dma_setup(m, path, src, 0x600, 0);
            assert!(m.state.sa1.as_ref().unwrap().lines().irq);
            let dest = if path & 4 == 0 {
                m.sa1_iram.as_ref().unwrap().bytes()
            } else {
                m.cart.sram.bytes()
            };
            assert_eq!(dest[0x600], 0);
        });
    }
}

#[test]
fn conversion_depths_cc1_host_dma_and_cc2_two_tile_rows() {
    for (depth, bpp) in [(0u8, 8usize), (1, 4), (2, 2)] {
        let mut system = fixture(&[], 0x8000, false);
        let (mask, packed) = system.with_machine(|m| {
            let mask = u8::MAX >> (8 - bpp);
            // Pixels alternate between 0 and the maximum value. A tile's plane
            // bytes are $55 or $AA, alternating by y and tile.
            let mut packed = vec![0; 32 * bpp];
            for y in 0..16 {
                for x in 0..16 {
                    let pixel = if (x + y + x / 8 + y / 8) & 1 == 0 {
                        0
                    } else {
                        mask
                    };
                    let bit = y * 16 * bpp + x * bpp;
                    packed[bit / 8] |= pixel << (bit & 7);
                }
            }
            assert!(m.cart.sram.write(0, &packed));
            sa1(m, 0x2230, 0xb0);
            m.write(0x2201, 0x20, 0, false);
            m.write(0x2231, 4 | depth, 0, false);
            m.write(0x2235, 0, 0, false);
            m.write(0x2236, 1, 0, false);
            assert_eq!(m.peek(0x2300) & 0x20, 0x20);
            assert!(m.state.sa1.as_ref().unwrap().host_irq());

            let count = u16::try_from(32 * bpp).unwrap();
            let [lo, hi] = count.to_le_bytes();
            let mut program = Vec::new();
            for (reg, value) in [
                (0x2181_u16, 0),
                (0x2182, 0),
                (0x2183, 0),
                (0x4300, 0),
                (0x4301, 0x80),
                (0x4302, 0),
                (0x4303, 0),
                (0x4304, 0x40),
                (0x4305, lo),
                (0x4306, hi),
                (0x420b, 1),
            ] {
                let [low, high] = reg.to_le_bytes();
                program.extend([0xa9, value, 0x8d, low, high]);
            }
            program.push(0xdb);
            m.cart.rom[..program.len()].copy_from_slice(&program);
            (mask, packed)
        });
        run(&mut system, 4000, &mut Trace::default());
        system.with_machine(|m| {
            for tile in 0..4 {
                for i in 0..8 * bpp {
                    let parity = (tile + tile / 2 + i / 2) & 1;
                    let expected = if parity == 0 { 0x55 } else { 0xaa };
                    assert_eq!(m.wram.bytes()[tile * 8 * bpp + i], expected);
                    if tile == 3 {
                        assert_eq!(m.sa1_iram.as_ref().unwrap().bytes()[0x100 + i], expected);
                    }
                }
            }
            m.write(0x2231, 0x80 | depth, 0, false);
            assert_eq!(m.read(0x40_0000), packed[0]);
            sa1(m, 0x2230, 0xa0);
            for row in 0u16..16 {
                for x in 0..8 {
                    let pixel = if (x + row) & 1 == 0 { 0 } else { mask };
                    sa1(m, 0x2240 + (row & 1) * 8 + x, pixel);
                }
            }
            for y in 0..16 {
                let expected = if y & 1 == 0 { 0x55 } else { 0xaa };
                for p in 0..bpp {
                    let index = 0x100 + y * 2 + (y / 8) * (8 * bpp - 16) + plane_offset(p);
                    assert_eq!(m.sa1_iram.as_ref().unwrap().bytes()[index], expected);
                }
            }
            for x in 0..8 {
                sa1(m, 0x2240 + x, 0);
            }
            assert_eq!(m.state.sa1.as_ref().unwrap().cc2_row, 1);
            sa1(m, 0x2230, 0x20);
            sa1(m, 0x2230, 0xa0);
            assert_eq!(m.state.sa1.as_ref().unwrap().cc2_row, 0);
        });
    }
}

fn math_inputs(m: &mut Machine, mode: u8, a: i16, b: u16) {
    sa1(m, 0x2250, mode);
    let [al, ah] = a.to_le_bytes();
    let [bl, bh] = b.to_le_bytes();
    for (reg, byte) in (0x2251..=0x2254).zip([al, ah, bl, bh]) {
        sa1(m, reg, byte);
    }
}

#[test]
fn arithmetic_latency_signed_edges_and_accumulator_overflow() {
    let mut system = fixture(&[], 0, false);
    system.with_machine(|m| {
        for (mode, a, b, result) in [
            (0, i16::MIN, 0x8000, 0x4000_0000),
            (0, -7, 3, 0xffff_ffeb),
            (1, 100, 7, 0x0002_000e),
            (1, -7, 3, 0x0002_fffd),
            (1, -6, 3, 0x0003_fffd),
            (1, 99, 0, 0),
        ] {
            math_inputs(m, mode, a, b);
            let chip = m.state.sa1.as_mut().unwrap();
            let previous = chip.result;
            for _ in 0..4 {
                chip.tick_math();
                assert_eq!(chip.result, previous);
            }
            chip.tick_math();
            assert_eq!(chip.result, result);
            assert_eq!(
                chip.word(0x2251),
                if mode == 0 {
                    u16::from_le_bytes(a.to_le_bytes())
                } else {
                    0
                }
            );
            assert_eq!(chip.word(0x2253), 0);
        }
        math_inputs(m, 2, i16::MIN, 0x8000);
        let chip = m.state.sa1.as_mut().unwrap();
        // 1024 products of $40000000 reach exactly one carry out of bit 39.
        for n in 1..=1024u64 {
            for _ in 0..5 {
                chip.tick_math();
                assert_eq!(chip.result, (n - 1) << 30);
            }
            chip.tick_math();
            assert_eq!(chip.result, (n << 30) & RESULT_MASK);
            assert_eq!(chip.overflow, n == 1024);
            chip.set(0x2254, 0x80);
            chip.math = Math {
                remaining: 6,
                mode: 2,
                a: 0x8000,
                b: 0x8000,
            };
        }
        math_inputs(m, 2, -7, 3);
        let chip = m.state.sa1.as_mut().unwrap();
        for _ in 0..6 {
            chip.tick_math();
        }
        assert_eq!(chip.result, RESULT_MASK - 20);
        assert!(chip.overflow);
        sa1(m, 0x2250, 2);
        assert_eq!(m.state.sa1.as_ref().unwrap().result, 0);
    });
}

#[test]
fn bit_stream_fixed_and_auto_windows_cross_byte_boundaries() {
    let data = [0x95, 0x3e, 0xf1, 0x53, 0xac, 0x7d, 0xb9, 0x60];
    let mut system = fixture(&data, 0, false);
    system.with_machine(|m| {
        let known = u64::from_le_bytes(data);
        for auto in [0, 0x80] {
            sa1(m, 0x2259, 0);
            sa1(m, 0x225a, 0x81);
            sa1(m, 0x225b, 0);
            let mut bit = 0;
            for width in [1u8, 3, 5, 7, 0, 5] {
                sa1(m, 0x2258, auto | width);
                let step = if auto == 0 && width == 0 { 16 } else { width };
                if auto == 0 {
                    bit += step;
                }
                let chip = m.state.sa1.as_mut().unwrap();
                let iram = m.sa1_iram.as_ref().unwrap();
                let lo = chip.read_reg(&m.cart, iram, 0x230c);
                assert_eq!(chip.read_reg(&m.cart, iram, 0x230c), lo);
                let hi = chip.read_reg(&m.cart, iram, 0x230d);
                assert_eq!([lo, hi], (known >> bit).to_le_bytes()[..2]);
                if auto != 0 {
                    bit += step;
                }
                assert_eq!(chip.vbit, bit & 7);
            }
        }
    });
}

#[test]
fn mailbox_interrupt_vectors_and_cpu_delivery() {
    let mut system = fixture(&[0x18, 0xfb, 0x58, 0xcb, 0x80, 0xfd], 0, false);
    system.with_machine(|m| {
        m.cart.rom[0x120..0x126].copy_from_slice(&[0xa9, 0x9a, 0x8d, 0x09, 0x22, 0xdb]);
        sa1(m, 0x220a, 0x90);
        for (reg, value) in [
            (0x2205, 0x30),
            (0x2206, 0x81),
            (0x2207, 0x20),
            (0x2208, 0x81),
            (0x2201, 0x80),
        ] {
            m.write(reg, value, 0, false);
        }
        release(m, 0x8100);
    });
    let mut trace = Trace::default();
    run(&mut system, 100, &mut trace);
    system.with_machine(|m| {
        m.write(0x2200, 0x85, 100, false);
        let chip = m.state.sa1.as_ref().unwrap();
        assert_eq!(
            chip.peek_reg(&m.cart, m.sa1_iram.as_ref().unwrap(), 0x2301),
            0x85
        );
    });
    run(&mut system, 200, &mut trace);
    assert!(
        trace
            .chip
            .iter()
            .any(|(_, cycle)| cycle.pins.addr == 0xffee && cycle.data == 0x20)
    );
    system.with_machine(|m| {
        assert!(m.state.sa1.as_ref().unwrap().host_irq());
        assert_eq!(m.read(0x2300) & 0x8f, 0x8a);
        m.write(0x2202, 0x80, 200, false);
        assert!(!m.state.sa1.as_ref().unwrap().host_irq());
        for (reg, value) in [
            (0x220c, 0x12),
            (0x220d, 0x34),
            (0x220e, 0x56),
            (0x220f, 0x78),
            (0x2209, 0x50),
        ] {
            sa1(m, reg, value);
        }
        assert_eq!(
            [
                m.read(0xffea),
                m.read(0xffeb),
                m.read(0xffee),
                m.read(0xffef)
            ],
            [0x12, 0x34, 0x56, 0x78]
        );
        assert_eq!(m.read(0x230e), 0x78);
        sa1(m, 0x2209, 0);
        assert_eq!(m.read(0xffea), 0xdb);
        sa1(m, 0x220b, 0x80);
        m.write(0x2200, 0x16, 200, false);
        assert!(m.state.sa1.as_ref().unwrap().lines().nmi);
        sa1(m, 0x220b, 0x10);
        assert!(!m.state.sa1.as_ref().unwrap().lines().nmi);
    });

    // Reboot with a pending NMI request delivered after the native-mode WAI.
    let mut nmi = fixture(&[0x18, 0xfb, 0xcb, 0x80, 0xfd], 0, false);
    nmi.with_machine(|m| {
        m.write(0x2205, 0x30, 0, false);
        m.write(0x2206, 0x81, 0, false);
        sa1(m, 0x220a, 0x10);
        release(m, 0x8100);
    });
    run(&mut nmi, 100, &mut trace);
    nmi.with_machine(|m| m.write(0x2200, 0x19, 100, false));
    run(&mut nmi, 200, &mut trace);
    assert!(
        trace
            .chip
            .iter()
            .any(|(_, cycle)| cycle.pins.addr == 0xffea && cycle.data == 0x30)
    );
}

#[test]
fn timer_targets_and_atomic_counter_latch() {
    for (mode, h, v, dots) in [
        (1, 7, 0, 7),
        (2, 0, 1, 341),
        (3, 7, 1, 348),
        (0x83, 7, 1, 519),
    ] {
        let mut system = fixture(&[], 0, false);
        system.with_machine(|m| {
            for (reg, value) in [
                (0x2210, mode),
                (0x2211, 0),
                (0x2212, h),
                (0x2214, v),
                (0x220a, 0x40),
            ] {
                sa1(m, reg, value);
            }
            let chip = m.state.sa1.as_mut().unwrap();
            for _ in 1..dots {
                chip.tick_timer(false);
                assert!(!chip.lines().irq);
            }
            chip.tick_timer(false);
            assert!(chip.lines().irq);
            let iram = m.sa1_iram.as_ref().unwrap();
            assert_eq!(chip.read_reg(&m.cart, iram, 0x2302), h);
            chip.tick_timer(false);
            assert_eq!(chip.read_reg(&m.cart, iram, 0x2304), v);
            assert_eq!(chip.latched_h, u16::from(h));
            sa1(m, 0x220b, 0x40);
            assert!(!m.state.sa1.as_ref().unwrap().lines().irq);
        });
    }
}

fn positional(system: &System<Snes>) -> Vec<u8> {
    let mut data = vec![0; system.snes_positional_len()];
    system
        .save_snes_positional(&mut data, &mut system.state_scratch())
        .unwrap();
    data
}

fn cut_fixture(case: u8) -> (System<Snes>, u64) {
    // Loop on a real SA-1 bus read, so the trace includes live register
    // values and retirement edges after each cut.
    let mut system = fixture(&[0xad, 0x01, 0x23, 0x80, 0xfb], 0x8000, false);
    let edge = system.with_machine(|m| {
        release(m, 0x8100);
        match case {
            0 => {
                dma_setup(m, 4, 0xc0_0200, 0x400, 64);
                19
            }
            1 => {
                math_inputs(m, 0, -7, 3);
                5
            }
            2 => {
                assert!(m.cart.sram.write(0, &[0x55; 128]));
                sa1(m, 0x2230, 0xb0);
                m.write(0x2231, 6, 0, false);
                m.write(0x2236, 1, 0, false);
                // S-CPU runs two long reads of adjacent tile starts.
                m.cart.rom[..9].copy_from_slice(&[0xaf, 0, 0, 0x40, 0xaf, 16, 0, 0x40, 0xdb]);
                214
            }
            _ => {
                sa1(m, 0x2210, 1);
                sa1(m, 0x2212, 7);
                17
            }
        }
    });
    (system, edge)
}

fn compare_chip_edges(a: &mut System<Snes>, b: &mut System<Snes>, start: u64, end: u64) {
    for edge in start..=end {
        let mut left = Trace::default();
        let mut right = Trace::default();
        run(a, edge, &mut left);
        run(b, edge, &mut right);
        assert_eq!(left, right, "bus effects at cut {edge}");
        assert_eq!(a.snes_sa1_iram(), b.snes_sa1_iram(), "I-RAM at cut {edge}");
        assert_eq!(a.snes_sram(), b.snes_sram(), "BW-RAM at cut {edge}");
        let a = a.machine().state.sa1.as_ref().unwrap();
        let b = b.machine().state.sa1.as_ref().unwrap();
        assert_eq!(a.regs, b.regs, "MMIO latches at cut {edge}");
        assert_eq!(a.result, b.result, "math result at cut {edge}");
        assert_eq!(
            (a.flags, a.host_flags),
            (b.flags, b.host_flags),
            "IRQ flags at cut {edge}"
        );
    }
}

#[test]
fn irregular_cuts_restore_ordered_effects_and_match_play() {
    use crate::{Play, RunOutcome};
    for case in 0..4 {
        let (mut original, mut edge) = cut_fixture(case);
        let (mut straight, _) = cut_fixture(case);
        let (mut play, _) = cut_fixture(case);
        let end = Time::snes_master(473);
        let mut full = Trace::default();
        run(&mut straight, end.edge, &mut full);
        if case == 2 {
            edge = full
                .host
                .iter()
                .find(|beat| beat.address == 0x40_0000 && !beat.write)
                .unwrap()
                .at
                .edge
                + 1;
        }
        let mut prefix = Trace::default();
        run(&mut original, edge, &mut prefix);
        let chip = original.machine().state.sa1.as_ref().unwrap();
        match case {
            0 => assert!((1..64).contains(&chip.word(0x2238))),
            1 => assert_eq!(chip.math.remaining, 3),
            2 => {
                assert!(chip.cc1);
                assert!(!prefix.host.iter().any(|beat| beat.address == 0x40_0010));
            }
            _ => {
                assert_eq!(chip.h, 4);
                assert_eq!(chip.flags & 0x40, 0);
            }
        }
        let mut scratch = original.state_scratch();
        let (size, entries) = original.snes_file_requirements(&mut scratch).unwrap();
        let mut image = vec![0; size];
        let len = original.save_snes_file(&mut image, &mut scratch).unwrap();
        let pos = positional(&original);
        let mut suffix = Trace::default();
        run(&mut original, end.edge, &mut suffix);
        prefix.chip.extend_from_slice(&suffix.chip);
        prefix.host.extend_from_slice(&suffix.host);
        assert_eq!(full, prefix);
        assert_eq!(positional(&straight), positional(&original));

        let (mut restored, _) = cut_fixture(case);
        restored
            .load_snes_file(&image[..len], &mut scratch, &mut Directory::new(entries))
            .unwrap();
        let mut restored_trace = Trace::default();
        run(&mut restored, end.edge, &mut restored_trace);
        assert_eq!(restored_trace, suffix);
        restored.load_snes_positional(&pos, &mut scratch).unwrap();
        let mut restored_trace = Trace::default();
        run(&mut restored, end.edge, &mut restored_trace);
        assert_eq!(restored_trace, suffix);
        assert_eq!(positional(&restored), positional(&original));
        let (mut stepped, _) = cut_fixture(case);
        run(&mut stepped, edge, &mut Trace::default());
        restored.load_snes_positional(&pos, &mut scratch).unwrap();
        compare_chip_edges(&mut stepped, &mut restored, edge, end.edge);
        assert_eq!(positional(&restored), positional(&original));

        let mut slot = play.slot();
        assert!(
            matches!(play.run_until(&mut Play, end, &mut slot), RunOutcome::Reached(at) if at == end)
        );
        assert_eq!(positional(&play), positional(&original));
    }
}

#[test]
fn sa1_pc_breakpoint_stops_before_fetch_and_resumes_once() {
    let mut system = fixture(&[0x80, 0xfe], 0, false);
    system.with_machine(|m| release(m, 0x8100));
    let mut trace = Trace {
        stop_pc: Some(0x8100),
        ..Trace::default()
    };
    let end = Time::snes_master(400);
    let StopOutcome::Stopped(first) = system.run_snes(end, DebugRequest::default(), &mut trace)
    else {
        panic!("SA-1 opcode fetch did not stop");
    };
    assert_eq!(first.reasons.sa1_pc, Some(0x8100));
    assert!(trace.chip.is_empty());
    let request = DebugRequest {
        resume: first.resume,
        ..DebugRequest::default()
    };
    let StopOutcome::Stopped(second) = system.run_snes(end, request, &mut trace) else {
        panic!("second SA-1 opcode fetch did not stop");
    };
    assert_eq!(trace.chip[0].0, first.cut);
    assert_eq!(second.reasons.sa1_pc, Some(0x8100));
    assert!(second.cut.edge > first.cut.edge);
}
