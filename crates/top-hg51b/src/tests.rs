// SPDX-License-Identifier: MPL-2.0
//! Unit tests for the Hitachi `HG51B169` (`Cx4`) core crate (`cx4.rs` fixtures).

use alloc::{vec, vec::Vec};

use crate::{
    Bus, BusKind, CACHE_PAGE_BYTES, Core, DATA_ROM_WORDS, PRAM_BYTES, RAM_BYTES, ReadBus,
    alu::{CONSTANTS, Flags, multiply_signed_24},
    disassemble, disassemble_bytes,
};

struct TestBus {
    rom: Vec<u8>,
    ram: [u8; RAM_BYTES],
    cache: [u8; PRAM_BYTES],
    data_rom: [u32; DATA_ROM_WORDS],
    bus_reads: Vec<u32>,
}

impl TestBus {
    fn new(rom_size: usize) -> Self {
        Self {
            rom: vec![0; rom_size],
            ram: [0; RAM_BYTES],
            cache: [0; PRAM_BYTES],
            data_rom: [0; DATA_ROM_WORDS],
            bus_reads: Vec::new(),
        }
    }

    fn put_words(&mut self, byte_offset: usize, words: &[u16]) {
        for (i, &w) in words.iter().enumerate() {
            let off = byte_offset + i * 2;
            self.rom[off..off + 2].copy_from_slice(&w.to_le_bytes());
        }
    }
}

impl ReadBus for TestBus {
    fn classify_bus(&self, addr: u32) -> BusKind {
        let [lo, hi, bank, _] = addr.to_le_bytes();
        let off = u16::from_le_bytes([lo, hi]);
        if bank & 0x40 != 0 {
            return BusKind::Unmapped;
        }
        match off {
            0x8000..=0xFFFF => BusKind::Rom,
            0x6000..=0x6BFF | 0x7000..=0x7BFF => BusKind::InternalRam,
            _ => BusKind::Unmapped,
        }
    }

    fn read_bus(&self, addr: u32) -> u8 {
        let [lo, hi, bank, _] = addr.to_le_bytes();
        let off = u16::from_le_bytes([lo, hi]);
        match self.classify_bus(addr) {
            BusKind::Rom => {
                let raw = usize::from(bank & 0x3F) * 0x8000 + usize::from(off & 0x7FFF);
                self.rom.get(raw % self.rom.len()).copied().unwrap_or(0)
            }
            BusKind::InternalRam => self.ram[usize::from(off & 0x0FFF)],
            BusKind::SaveRam | BusKind::Unmapped => 0,
        }
    }

    fn read_ram(&self, offset: usize) -> u8 {
        self.ram.get(offset).copied().unwrap_or(0)
    }

    fn read_cache(&self, offset: usize) -> u8 {
        self.cache.get(offset).copied().unwrap_or(0)
    }

    fn read_data_rom(&self, index: u16) -> u32 {
        self.data_rom
            .get(usize::from(index & 0x03FF))
            .copied()
            .unwrap_or(0)
    }
}

impl Bus for TestBus {
    fn write_bus(&mut self, addr: u32, value: u8) {
        if self.classify_bus(addr) == BusKind::InternalRam {
            let [lo, hi, ..] = addr.to_le_bytes();
            let off = usize::from(u16::from_le_bytes([lo, hi]) & 0x0FFF);
            if let Some(slot) = self.ram.get_mut(off) {
                *slot = value;
            }
        }
    }

    fn write_ram(&mut self, offset: usize, value: u8) {
        if let Some(slot) = self.ram.get_mut(offset) {
            *slot = value;
        }
    }

    fn write_cache(&mut self, offset: usize, value: u8) {
        if let Some(slot) = self.cache.get_mut(offset) {
            *slot = value;
        }
    }
}

struct RecordingBus {
    inner: TestBus,
}

impl ReadBus for RecordingBus {
    fn classify_bus(&self, addr: u32) -> BusKind {
        self.inner.classify_bus(addr)
    }
    fn read_bus(&self, addr: u32) -> u8 {
        self.inner.read_bus(addr)
    }
    fn read_ram(&self, offset: usize) -> u8 {
        self.inner.read_ram(offset)
    }
    fn read_cache(&self, offset: usize) -> u8 {
        self.inner.read_cache(offset)
    }
    fn read_data_rom(&self, index: u16) -> u32 {
        self.inner.read_data_rom(index)
    }
}

impl Bus for RecordingBus {
    fn write_bus(&mut self, addr: u32, value: u8) {
        self.inner.write_bus(addr, value);
    }
    fn write_ram(&mut self, offset: usize, value: u8) {
        self.inner.write_ram(offset, value);
    }
    fn write_cache(&mut self, offset: usize, value: u8) {
        let page = offset / CACHE_PAGE_BYTES;
        let idx = offset % CACHE_PAGE_BYTES;
        let _ = page;
        self.inner.bus_reads.push(u32::try_from(idx).unwrap_or(0));
        self.inner.write_cache(offset, value);
    }
}

fn start_at(core: &mut Core, bus: &mut impl Bus, base: u32, page: u16, pc: u8) {
    let [b0, b1, b2, _] = base.to_le_bytes();
    core.write_host(bus, 0x7F49, b0);
    core.write_host(bus, 0x7F4A, b1);
    core.write_host(bus, 0x7F4B, b2);
    let [p0, p1] = page.to_le_bytes();
    core.write_host(bus, 0x7F4D, p0);
    core.write_host(bus, 0x7F4E, p1);
    core.write_host(bus, 0x7F4F, pc);
}

fn run_until_halted(core: &mut Core, bus: &mut impl Bus, max_cycles: usize) -> usize {
    for cycle in 1..=max_cycles {
        let _ = core.step_cycle(bus);
        if core.halted() && !core.cache_filling() && !core.dma_active() && !core.ext_pending() {
            return cycle;
        }
    }
    max_cycles
}

#[test]
fn reset_defaults_and_host_registers() {
    let mut core = Core::power_on();
    let mut bus = TestBus::new(0x8000);
    assert!(core.valid());
    assert!(core.halted());
    assert_eq!(core.read_host(&bus, 0x7F50), 0x33);
    assert_eq!(core.read_host(&bus, 0x7F51), 0x00);
    assert_eq!(core.read_host(&bus, 0x7F52), 0x01);
    assert_eq!(core.read_host(&bus, 0x7F53), 0x00);
    for reg in 0x7F53..=0x7F5F {
        assert_eq!(core.read_host(&bus, reg), 0x00);
    }

    // GPR low/mid/high packing across both $7F80 and $7FC0 mirrors and $6xxx mirror.
    for g in 0u8..16 {
        let base = 0x7F80 + u16::from(g) * 3;
        core.write_host(&mut bus, base, g.wrapping_add(0x10));
        core.write_host(&mut bus, base + 1, g.wrapping_add(0x20));
        core.write_host(&mut bus, base + 2, g.wrapping_add(0x30));
        let mirror = 0x6FC0 + u16::from(g) * 3;
        assert_eq!(core.read_host(&bus, mirror), g.wrapping_add(0x10));
        assert_eq!(core.read_host(&bus, mirror + 1), g.wrapping_add(0x20));
        assert_eq!(core.read_host(&bus, mirror + 2), g.wrapping_add(0x30));
    }

    // Host RAM mirrors and zero holes.
    core.write_host(&mut bus, 0x6000, 0xAA);
    core.write_host(&mut bus, 0x7BFF, 0x55);
    assert_eq!(core.read_host(&bus, 0x7000), 0xAA);
    assert_eq!(core.read_host(&bus, 0x6BFF), 0x55);
    core.write_host(&mut bus, 0x7C00, 0x99);
    assert_eq!(core.read_host(&bus, 0x7C00), 0x00);
    assert_eq!(core.read_host(&bus, 0x7FB0), 0x00);
    assert_eq!(core.read_host(&bus, 0x7FF0), 0x00);
}

#[test]
fn alu_flags_multiply_and_shifts() {
    let mut core = Core::power_on();
    let mut bus = TestBus::new(0x8000);
    // Program at $00:8000:
    // 0: LD A, $51 (#$FFFFFF)
    // 1: ADD A, #$01 -> A=0, C=1, Z=1, N=0, V=0
    // 2: ST R0, A
    // 3: HALT
    bus.put_words(0, &[0x6051, 0x8401, 0xE060, 0xFC00]);
    start_at(&mut core, &mut bus, 0x00_8000, 0, 0);
    let _ = run_until_halted(&mut core, &mut bus, 3000);
    assert_eq!(core.a, 0);
    assert_eq!(core.r[0], 0);
    let f = Flags::from_bits(core.flags);
    assert!(f.carry() && f.zero() && !f.negative() && !f.overflow());

    // $7FFFFF + 1 -> A=$800000, N=1, V=1, C=0, Z=0
    bus.put_words(0x200, &[0x6057, 0x8401, 0xFC00]);
    start_at(&mut core, &mut bus, 0x00_8000, 1, 0);
    let _ = run_until_halted(&mut core, &mut bus, 3000);
    assert_eq!(core.a, 0x80_0000);
    let f = Flags::from_bits(core.flags);
    assert!(f.negative() && f.overflow() && !f.carry() && !f.zero());

    // $000000 - 1 -> A=$FFFFFF, C=0, N=1, Z=0
    bus.put_words(0x400, &[0x6400, 0x9401, 0xFC00]);
    start_at(&mut core, &mut bus, 0x00_8000, 2, 0);
    let _ = run_until_halted(&mut core, &mut bus, 3000);
    assert_eq!(core.a, 0xFF_FFFF);
    let f = Flags::from_bits(core.flags);
    assert!(!f.carry() && f.negative() && !f.zero());

    // Signed -2 * 3 -> $FFFFFFFFFFFA
    let (hi, lo) = multiply_signed_24(0xFF_FFFE, 3);
    assert_eq!(hi, 0xFF_FFFF);
    assert_eq!(lo, 0xFF_FFFA);

    // Shifts of $800001 by 0, 1, 23, 24, 25, 32 (SHR).
    let expected = [
        (0u8, 0x80_0001u32),
        (1, 0x40_0000),
        (23, 0x00_0001),
        (24, 0x80_0001),
        (25, 0x80_0001),
        (32, 0x80_0001),
    ];
    for (idx, (count, want)) in expected.into_iter().enumerate() {
        let mut c = Core::power_on();
        c.r[1] = 0x80_0001;
        let mut b = TestBus::new(0x8000);
        b.put_words(0, &[0x6061, 0xC400 | u16::from(count), 0xFC00]);
        start_at(&mut c, &mut b, 0x00_8000, 0, 0);
        let _ = run_until_halted(&mut c, &mut b, 3000);
        assert_eq!(c.a, want, "SHR case {idx} count={count}");
    }
    assert_eq!(CONSTANTS[6], 0x80_0000);
}

#[test]
fn cache_fill_timing_locks_and_forced_preload() {
    let mut core = Core::power_on();
    let mut bus = RecordingBus {
        inner: TestBus::new(0x8000),
    };
    // Page 0: HALT at index 0.
    bus.inner.put_words(0, &[0xFC00]);
    // Page 1: LD A, #$5A; HALT.
    bus.inner.put_words(0x200, &[0x645A, 0xFC00]);
    // Page 2: LD A, #$A5; HALT.
    bus.inner.put_words(0x400, &[0x64A5, 0xFC00]);

    // Cold start on page 0: 2048-cycle fill (512 byte reads) + 1 cycle HALT = 2049 cycles.
    start_at(&mut core, &mut bus, 0x00_8000, 0, 0);
    let cycles = run_until_halted(&mut core, &mut bus, 4000);
    assert_eq!(cycles, 2049);
    assert_eq!(bus.inner.bus_reads.len(), 512);
    assert_eq!(bus.inner.bus_reads[0], 0);
    assert_eq!(bus.inner.bus_reads[511], 511);

    // Warm tag hit on page 0 transfers zero bytes and takes 1 cycle.
    bus.inner.bus_reads.clear();
    start_at(&mut core, &mut bus, 0x00_8000, 0, 0);
    let hit_cycles = run_until_halted(&mut core, &mut bus, 100);
    assert_eq!(hit_cycles, 1);
    assert!(bus.inner.bus_reads.is_empty());

    // Lock both pages, then force preload page 1 from start_page = 1 via $7F48.
    core.write_host(&mut bus, 0x7F4C, 0x03);
    core.write_host(&mut bus, 0x7F4D, 0x01);
    core.write_host(&mut bus, 0x7F4E, 0x00);
    core.write_host(&mut bus, 0x7F48, 0x01);
    assert!(core.cache_filling());
    let preload_cycles = run_until_halted(&mut core, &mut bus, 4000);
    assert_eq!(preload_cycles, 2048);
    assert_eq!(bus.inner.bus_reads.len(), 512);

    // Miss to page 2 with both pages locked halts immediately with 0 reads.
    bus.inner.bus_reads.clear();
    start_at(&mut core, &mut bus, 0x00_8000, 2, 0);
    assert!(core.halted());
    assert!(!core.cache_filling());
    assert!(bus.inner.bus_reads.is_empty());
}

#[test]
fn dma_timing_fault_and_recovery() {
    let mut core = Core::power_on();
    let mut bus = TestBus::new(0x8000);
    bus.rom[0x10..0x14].copy_from_slice(&[0xDE, 0xAD, 0xBE, 0xEF]);

    // 4 bytes from ROM $00:8010 to internal RAM $00:7020 at ROM wait 3 -> 20 cycles.
    core.write_host(&mut bus, 0x7F40, 0x10);
    core.write_host(&mut bus, 0x7F41, 0x80);
    core.write_host(&mut bus, 0x7F42, 0x00);
    core.write_host(&mut bus, 0x7F43, 0x04);
    core.write_host(&mut bus, 0x7F44, 0x00);
    core.write_host(&mut bus, 0x7F45, 0x20);
    core.write_host(&mut bus, 0x7F46, 0x70);
    core.write_host(&mut bus, 0x7F47, 0x00);
    assert_eq!(core.status() & 0xC0, 0xC0);

    for _ in 0..10 {
        let _ = core.step_cycle(&mut bus);
    }
    assert_eq!(&bus.ram[0x20..0x24], &[0xDE, 0xAD, 0x00, 0x00]);
    assert!(core.dma_active());

    for _ in 0..10 {
        let _ = core.step_cycle(&mut bus);
    }
    assert!(!core.dma_active());
    assert_eq!(&bus.ram[0x20..0x24], &[0xDE, 0xAD, 0xBE, 0xEF]);

    // ROM destination faults and locks until $7F53.
    core.write_host(&mut bus, 0x7F40, 0x20);
    core.write_host(&mut bus, 0x7F41, 0x70);
    core.write_host(&mut bus, 0x7F42, 0x00);
    core.write_host(&mut bus, 0x7F43, 0x01);
    core.write_host(&mut bus, 0x7F45, 0x00);
    core.write_host(&mut bus, 0x7F46, 0x80);
    core.write_host(&mut bus, 0x7F47, 0x00);
    let _ = core.step_cycle(&mut bus);
    assert!(core.fault_lock());
    assert!(!core.dma_active());

    // Recover with $7F53 and run a valid 1-byte DMA.
    core.write_host(&mut bus, 0x7F53, 0x00);
    assert!(!core.fault_lock());
    core.write_host(&mut bus, 0x7F40, 0x10);
    core.write_host(&mut bus, 0x7F41, 0x80);
    core.write_host(&mut bus, 0x7F43, 0x01);
    core.write_host(&mut bus, 0x7F45, 0x30);
    core.write_host(&mut bus, 0x7F46, 0x70);
    core.write_host(&mut bus, 0x7F47, 0x00);
    let cycles = run_until_halted(&mut core, &mut bus, 100);
    assert_eq!(cycles, 5);
    assert_eq!(bus.ram[0x30], 0xDE);
}

#[test]
fn disassembler_covers_core_instructions() {
    assert_eq!(disassemble(0x0000), "NOP");
    assert_eq!(disassemble(0x0842), "JMP $42");
    assert_eq!(disassemble(0x0942), "JMP P:$42");
    assert_eq!(disassemble(0x1C00), "WAIT");
    assert_eq!(disassemble(0x2601), "SKIP Z=1");
    assert_eq!(disassemble(0x3C00), "RET");
    assert_eq!(disassemble(0x4000), "INC MAR");
    assert_eq!(disassemble(0x647F), "LD A, #$7F");
    assert_eq!(disassemble(0x8401), "ADD A, #$01");
    assert_eq!(disassemble(0xFC00), "HALT");
    assert_eq!(
        disassemble_bytes(&[0x00, 0xFC]),
        Some(alloc::string::String::from("HALT"))
    );
    assert_eq!(disassemble_bytes(&[0x00]), None);
}
