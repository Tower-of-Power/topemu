// SPDX-License-Identifier: MPL-2.0
//! Synthetic fixtures for the Stage 1 Super FX contract.

extern crate std;

use super::{ALT1, ALT2, B, Bus, CY, GO, GsuScalars, IRQ, OV, RAN, RON, ReadBus, S, Z};
use std::string::String;

#[derive(Clone)]
struct Memory {
    rom: [u8; 256],
    ram: [u8; 0x8000],
    cache: [u8; 512],
    writes: std::vec::Vec<(bool, u32, u8)>,
}

impl Default for Memory {
    #[allow(clippy::large_stack_arrays)] // Test fixture keeps flat 32 KiB work RAM inline.
    fn default() -> Self {
        Self {
            rom: [0; 256],
            ram: [0; 0x8000],
            cache: [0; 512],
            writes: std::vec::Vec::new(),
        }
    }
}

impl ReadBus for Memory {
    fn program_byte(&self, address: u32) -> u8 {
        let [lo, _, bank, _] = address.to_le_bytes();
        self.rom[usize::from(lo)] ^ bank
    }

    fn ram_byte(&self, offset: u32) -> u8 {
        self.ram[usize::try_from(offset & 0x7fff).unwrap()]
    }

    fn cache_byte(&self, offset: u16) -> u8 {
        self.cache[usize::from(offset)]
    }
}

impl Bus for Memory {
    fn write_ram(&mut self, offset: u32, value: u8) {
        self.ram[usize::try_from(offset & 0x7fff).unwrap()] = value;
        self.writes.push((false, offset, value));
    }

    fn write_cache(&mut self, offset: u16, value: u8) {
        self.cache[usize::from(offset)] = value;
        self.writes.push((true, u32::from(offset), value));
    }
}

fn tick(gsu: &mut GsuScalars, mem: &mut Memory) {
    gsu.tick(mem);
    assert!(gsu.valid(), "{gsu:?}");
}

fn retire(gsu: &mut GsuScalars, mem: &mut Memory) -> u16 {
    let count = gsu.retired();
    for clocks in 1..=512 {
        tick(gsu, mem);
        if count != gsu.retired() {
            return clocks;
        }
    }
    panic!("instruction did not retire");
}

fn program(bytes: &[u8]) -> (GsuScalars, Memory) {
    let mut gsu = GsuScalars::default();
    let mut mem = Memory::default();
    for (index, reg) in (0x3100..0x3140).enumerate() {
        gsu.write_host(&mut mem, reg, bytes.get(index).copied().unwrap_or(1), true);
    }
    gsu.write_host(&mut mem, 0x301e, 0, true);
    gsu.write_host(&mut mem, 0x301f, 0, true);
    assert_eq!(retire(&mut gsu, &mut mem), 2); // Startup NOP.
    (gsu, mem)
}

#[test]
fn prefixes_branches_and_jump_operand_pipeline() {
    // WITH R1; MOVE R2; WITH R3; MOVES R2; FROM R3; TO R4; ALT1;
    // BRA +2; DIV2 in the delay slot; poison STOP; ALT3; CMP R0.
    let (mut g, mut m) = program(&[
        0x21, 0x12, 0x23, 0xb2, 0xb3, 0x14, 0x3d, 5, 2, 0x96, 0, 0x3f, 0x60,
    ]);
    g.r[1] = 0xffff;
    for _ in 0..8 {
        let _ = retire(&mut g, &mut m);
    }
    assert_eq!(g.pc(), 9);
    assert_eq!(g.r[15], 11);
    assert_eq!((g.sreg, g.dreg, g.sfr & (B | ALT1 | ALT2)), (3, 4, ALT1));
    let _ = retire(&mut g, &mut m);
    assert_eq!(g.r[4], 0);
    assert_eq!(g.sfr & (Z | CY | S | OV | B | ALT1 | ALT2), Z | CY | OV);
    assert_eq!(g.pc(), 11);
    let _ = retire(&mut g, &mut m);
    assert_eq!(g.sfr & (B | ALT1 | ALT2), ALT1 | ALT2);
    let _ = retire(&mut g, &mut m);
    let mut expected = [0; 16];
    expected[1..4].fill(0xffff);
    expected[15] = 14;
    assert_eq!(g.r, expected);
    assert_eq!(g.sfr & (Z | CY | S | OV | B | ALT1 | ALT2), Z | CY);

    for opcode in [6, 7] {
        for flags in [0, S, OV, S | OV] {
            let (mut g, mut m) = program(&[opcode, 4, 1, 0, 1, 1, 0]);
            g.sfr |= flags;
            let _ = retire(&mut g, &mut m);
            let take = (opcode == 6) == matches!(flags, 0 | 0x18);
            assert_eq!(g.pc(), 2);
            assert_eq!(g.r[15], if take { 6 } else { 3 });
        }
    }

    let mut bytes = [1; 32];
    bytes[0..4].copy_from_slice(&[0x98, 0xf5, 0xde, 0xad]);
    bytes[16..19].copy_from_slice(&[0x34, 0x12, 0]);
    let (mut g, mut m) = program(&bytes);
    g.r[8] = 16;
    let _ = retire(&mut g, &mut m);
    assert_eq!(g.pending_pc(), Some(1));
    let mut text = String::new();
    let operands = [0, 1, 2].map(|index| g.instruction_byte(&m, 1, index));
    assert_eq!(
        super::disassemble(&mut text, &operands, g.status()).unwrap(),
        Some(3)
    );
    assert_eq!(text, "IWT R5,#$1234");
    let _ = retire(&mut g, &mut m);
    assert_eq!(g.r[5], 0x1234);
    assert_eq!(g.pc(), 18);
}

#[test]
fn alu_flags_and_multiplier_clock_matrix() {
    for (op, prefix, lhs, rhs, flags, val, expected) in [
        (0x51, 0, 0x7fff, 1, 0, 0x8000, S | OV),
        (0x51, ALT1, 0xffff, 0, CY, 0, Z | CY),
        (0x61, 0, 0x8000, 1, 0, 0x7fff, CY | OV),
        (0x61, ALT1, 0, 0, 0, 0xffff, S),
        (0x61, ALT1 | ALT2, 0, 1, CY, 0, S),
        (0x9e, 0, 0x0080, 0, 0, 0x0080, S),
        (0xc0, 0, 0x8000, 0, 0, 0x0080, S),
    ] {
        let (mut g, mut m) = program(&[op]);
        g.sfr |= prefix | flags;
        g.r[0] = lhs;
        g.r[1] = rhs;
        let _ = retire(&mut g, &mut m);
        assert_eq!((g.r[0], g.sfr & (Z | CY | S | OV)), (val, expected));
    }
    for (val, expected) in [
        (0, 0),
        (0x1000, Z),
        (0x2000, Z | CY),
        (0x4000, Z | CY | OV),
        (0x8000, Z | CY | S | OV),
    ] {
        let (mut g, mut m) = program(&[0x70]);
        g.r[7] = val;
        let _ = retire(&mut g, &mut m);
        assert_eq!((g.r[0], g.sfr & (Z | CY | S | OV)), (val, expected));
    }
    // MULT timing follows the Stage 1 Mesen2 contract (U-3026).
    for clock in [0, 1] {
        for fast in [false, true] {
            for (op, prefix, expected) in [
                (0x82, 0, 0xfffc),
                (0x82, ALT1, 0x01fc),
                (0x82, ALT2, 0xfffc),
                (0x82, ALT1 | ALT2, 0x01fc),
                (0x9f, 0, 0xffff),
                (0x9f, ALT1, 0xffff),
            ] {
                let (mut g, mut m) = program(&[op]);
                g.clsr = clock;
                g.cfgr = if fast { 32 } else { 0 };
                g.sfr |= prefix;
                g.r[0] = 0xfffe;
                g.r[2] = 2;
                g.r[6] = 0x4001;
                g.r[4] = 0x44;
                let extra: u8 = if op == 0x9f {
                    (if fast { 3 } else { 7 }) * (2 - clock)
                } else if fast {
                    1
                } else {
                    2
                };
                assert_eq!(retire(&mut g, &mut m), u16::from(2 - clock + extra));
                if op == 0x9f {
                    assert_eq!(g.r[4], if prefix == ALT1 { 0x7ffe } else { 0x44 });
                    assert!(!g.flag(CY));
                }
                assert_eq!(g.r[0], expected);
            }
        }
    }
    let (mut g, mut m) = program(&[0x9f]);
    g.r[0] = 0x4000;
    g.r[6] = 2;
    let _ = retire(&mut g, &mut m);
    assert_eq!(g.sfr & (Z | CY | S), Z | CY);
}

#[test]
fn buffer_ownership_odd_ram_words_and_rom_bank_order() {
    let bytes = [
        0xf0, 1, 0x34, // IWT R0,#$3401
        0xfe, 0xa0, 0, // IWT R14,#$00A0
        0x3f, 0xdf, // ROMB waits for the old bank.
        0x15, 0xef, // TO R5; GETB
        0x3d, 0x16, 0xef, // GETBH to R6
        0x3e, 0x17, 0xef, // GETBL to R7
        0x3f, 0x18, 0xef, // GETBS to R8
        0xdf, // GETC
        0xf1, 0x11, 0, // IWT R1,#$0011
        0xf0, 0x34, 0x12, 0x31, 0x12, 0x41, // STW (R1); TO R2; LDW (R1)
        0x3e, 0xf6, 0x11, 0, // SM ($0011),R6
        0x3d, 0xf3, 0x11, 0, // LM R3,($0011)
        0xb2, 0x90, 0, // FROM R2; SBK; STOP
    ];
    let (mut g, mut m) = program(&bytes);
    g.scmr = RON | RAN;
    m.rom[0xa0] = 0xab;
    for _ in 0..300 {
        tick(&mut g, &mut m);
    }
    assert_eq!(g.rombr, 1);
    assert_eq!(g.r[5..=8], [0xab, 0xab01, 0x34ab, 0xffab]);
    assert_eq!(g.color, 0xab);
    assert_eq!((g.r[2], g.r[3]), (0x1234, 0xab01));
    assert_eq!(m.ram[0x10..=0x11], [0x12, 0x34]);
    assert!(!g.running());
}

#[test]
fn cache_timing_invalidation_and_host_protocol() {
    let mut g = GsuScalars::default();
    let mut m = Memory::default();
    g.write_host(&mut m, 0x3000, 0x5a, true);
    assert_eq!(g.peek_host(&m, 0x3000, 4), 0);
    g.write_host(&mut m, 0x3003, 0xa5, true);
    assert_eq!(g.r[1], 0xa55a);
    for reg in 0x3100..0x310f {
        g.write_host(&mut m, reg, u8::from(reg != 0x3102), true);
    }
    assert_eq!(g.valid_lines, 0);
    g.write_host(&mut m, 0x310f, 1, true);
    g.write_host(&mut m, 0x301f, 0, true);
    assert!(g.running()); // The shared low latch still contains $5A.
    g.write_host(&mut m, 0x3030, 0, true);
    assert_eq!(g.valid_lines, 0);
    g.write_host(&mut m, 0x310f, 1, true);
    g.write_host(&mut m, 0x301e, 0, true);
    g.write_host(&mut m, 0x301f, 0, true);
    let _ = retire(&mut g, &mut m);
    g.pipeline = 2;
    let _ = retire(&mut g, &mut m);
    assert_eq!(g.valid_lines, 1);
    let _ = retire(&mut g, &mut m);
    let _ = retire(&mut g, &mut m);
    assert_eq!(g.r[15], 4);
    assert_eq!(g.sfr & (IRQ | GO), IRQ);
    assert_eq!(g.valid_lines, 1);
    g.ack_irq();
    assert!(!g.irq());

    for clock in [0, 1] {
        let mut g = GsuScalars {
            clsr: clock,
            sfr: GO,
            ..GsuScalars::default()
        };
        for _ in 0..17 {
            tick(&mut g, &mut m);
        }
        assert_eq!(g.retired(), 0);
        g.write_host(&mut m, 0x303a, RON, true);
        assert_eq!(retire(&mut g, &mut m), if clock == 0 { 98 } else { 81 });
    }

    let (mut g, mut m) = program(&[0x3d, 0x98, 1]);
    g.r[8] = 0x41;
    g.r[0] = 0x1234;
    let _ = retire(&mut g, &mut m);
    let _ = retire(&mut g, &mut m);
    assert_eq!((g.pbr, g.cbr, g.valid_lines, g.pc()), (0x41, 0x1230, 0, 2));
    g.write_host(&mut m, 0x3030, 0, true);
    assert_eq!((g.cbr, g.valid_lines), (0, 0));

    let mut bytes = [1; 32];
    bytes[15] = 2;
    let (mut g, mut m) = program(&bytes);
    for _ in 0..16 {
        let _ = retire(&mut g, &mut m);
    }
    assert_eq!((g.cbr, g.valid_lines), (16, 0));
}

#[test]
fn pixel_writeback_geometry_and_readback() {
    for (mode, bpp) in [(0, 2_u32), (1, 4), (2, 4), (3, 8)] {
        for (height, modifier, tiles) in [(0, 0, 67_u32), (4, 0, 83), (32, 0, 99), (0, 16, 52)] {
            let mut bytes = std::vec![0x4c; 8];
            bytes.extend([0, 1, 0x3d, 0x4c, 0, 1]);
            let (mut g, mut m) = program(&bytes);
            g.scmr = RAN | mode | height;
            g.por = modifier | 1;
            g.color = 0xa5;
            g.r[1] = 32;
            g.r[2] = 25;
            for _ in 0..9 {
                let _ = retire(&mut g, &mut m);
            }
            assert!(m.ram.iter().all(|byte| *byte == 0));
            assert_eq!(g.secondary.valid, 255);
            g.r[1] = 32;
            g.r[15] = 10;
            g.sfr |= GO;
            for _ in 0..4 {
                let _ = retire(&mut g, &mut m);
            }
            let row = tiles * (bpp * 8) + 2;
            for plane in 0..bpp {
                let offset = ((plane >> 1) << 4) + (plane & 1);
                assert_eq!(
                    m.ram_byte(row + offset),
                    if 0xa5 & (1 << plane) != 0 { 255 } else { 0 }
                );
            }
            assert_eq!(g.r[0], 0xa5 & ((1 << bpp) - 1));
            assert_eq!(g.sfr & (Z | S), 0);
        }
    }

    // Mesen2 tests transparency against raw COLR before applying dithering.
    let (mut g, mut m) = program(&[0x4c, 0x4c, 0x3d, 0x4c]);
    g.color = 0xf4;
    g.por = 2;
    g.scmr = RAN;
    let _ = retire(&mut g, &mut m);
    assert_eq!((g.r[1], g.primary.valid), (1, 0));
    g.color = 0x31;
    let _ = retire(&mut g, &mut m);
    g.r[1] = 1;
    let _ = retire(&mut g, &mut m);
    let _ = retire(&mut g, &mut m);
    assert_eq!(g.r[0], 3);
    assert_eq!(m.ram[..2], [0x40, 0x40]);
    g.por = 12;
    g.load_color(0x71);
    assert_eq!(g.color, 0x37);
    g.por = 8;
    g.load_color(0x92);
    assert_eq!(g.color, 0x32);
}

#[test]
fn every_opcode_disassembles_in_every_prefix_mode() {
    let mut out = String::new();
    for opcode in 0..=u8::MAX {
        for status in [0, ALT1, ALT2, ALT1 | ALT2, B] {
            out.clear();
            assert!(
                super::disassemble(&mut out, &[opcode, 0, 0], status)
                    .unwrap()
                    .is_some()
            );
            assert!(!out.is_empty());
        }
    }
}

#[test]
fn irregular_pod_cuts_preserve_ordered_bus_effects() {
    use top_state::{Pod, Put};

    #[derive(Default)]
    struct Capture(std::vec::Vec<u8>);
    impl Put for Capture {
        fn put(&mut self, data: &[u8]) {
            self.0.extend_from_slice(data);
        }
    }

    fn clock(
        g: &mut GsuScalars,
        m: &mut Memory,
        begin: u16,
        end: u16,
    ) -> std::vec::Vec<(u16, bool, u32, u8)> {
        let mut effects = std::vec::Vec::new();
        for edge in begin..end {
            match edge {
                43 => g.write_host(m, 0x303a, 0, true),
                71 | 237 => g.write_host(m, 0x303a, RON | RAN, true),
                205 => g.write_host(m, 0x303a, RON, true),
                _ => {}
            }
            tick(g, m);
            effects.extend(
                m.writes
                    .drain(..)
                    .map(|(cache, addr, byte)| (edge, cache, addr, byte)),
            );
        }
        effects
    }

    let mut m = Memory::default();
    let code = [
        0xfe, 0xe0, 0, 0xa0, 3, 0x4e, 0x4c, 0x4c, 0x3d, 0x4c, 0xa1, 0x11, 0x31, 0x90, 0x01, 0x01,
        0xef, 0, 1,
    ];
    m.rom[..code.len()].copy_from_slice(&code);
    let g = GsuScalars {
        sfr: GO,
        scmr: RON | RAN,
        ..GsuScalars::default()
    };
    let mut expected = g;
    let mut expected_mem = m.clone();
    let effects = clock(&mut expected, &mut expected_mem, 0, 600);
    assert!(!expected.running() && expected.irq());
    assert!(effects.iter().any(|&(_, cache, _, _)| cache));
    assert!(effects.iter().any(|&(_, cache, _, _)| !cache));
    for cut in [1, 27, 44, 75, 135, 178, 206, 244, 281, 391] {
        let mut prefix = g;
        let mut restored_mem = m.clone();
        let mut actual = clock(&mut prefix, &mut restored_mem, 0, cut);
        let mut blob = Capture::default();
        prefix.put(&mut blob);
        let mut restored = GsuScalars::default();
        let mut bytes = blob.0.as_slice();
        restored.get(&mut bytes).unwrap();
        assert!(bytes.is_empty() && restored.valid());
        actual.extend(clock(&mut restored, &mut restored_mem, cut, 600));
        assert_eq!(actual, effects);
        assert_eq!(restored, expected);
        assert_eq!(restored_mem.ram, expected_mem.ram);
        assert_eq!(restored_mem.cache, expected_mem.cache);
    }
}
