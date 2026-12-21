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
    cache_writes: Vec<u32>,
}

impl TestBus {
    fn new(rom_size: usize) -> Self {
        Self {
            rom: vec![0; rom_size],
            ram: [0; RAM_BYTES],
            cache: [0; PRAM_BYTES],
            data_rom: [0; DATA_ROM_WORDS],
            cache_writes: Vec::new(),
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
        self.inner
            .cache_writes
            .push(u32::try_from(idx).unwrap_or(0));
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
    type ShiftSuite = (&'static str, u16, [(u8, u32); 6]);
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

    // Shifts of $800001 by 0, 1, 23, 24, 25, 32 (SHR, ASR, ROR, SHL).
    let shift_suites: [ShiftSuite; 4] = [
        (
            "SHR",
            0xC400,
            [
                (0, 0x80_0001),
                (1, 0x40_0000),
                (23, 0x00_0001),
                (24, 0x80_0001),
                (25, 0x80_0001),
                (32, 0x80_0001),
            ],
        ),
        (
            "ASR",
            0xCC00,
            [
                (0, 0x80_0001),
                (1, 0xC0_0000),
                (23, 0xFF_FFFF),
                (24, 0x80_0001),
                (25, 0x80_0001),
                (32, 0x80_0001),
            ],
        ),
        (
            "ROR",
            0xD400,
            [
                (0, 0x80_0001),
                (1, 0xC0_0000),
                (23, 0x00_0003),
                (24, 0x80_0001),
                (25, 0x80_0001),
                (32, 0x80_0001),
            ],
        ),
        (
            "SHL",
            0xDC00,
            [
                (0, 0x80_0001),
                (1, 0x00_0002),
                (23, 0x80_0000),
                (24, 0x80_0001),
                (25, 0x80_0001),
                (32, 0x80_0001),
            ],
        ),
    ];
    for (name, op, cases) in shift_suites {
        for (idx, (count, want)) in cases.into_iter().enumerate() {
            let mut c = Core::power_on();
            c.r[1] = 0x80_0001;
            let mut b = TestBus::new(0x8000);
            b.put_words(0, &[0x6061, op | u16::from(count), 0xFC00]);
            start_at(&mut c, &mut b, 0x00_8000, 0, 0);
            let _ = run_until_halted(&mut c, &mut b, 3000);
            assert_eq!(c.a, want, "{name} case {idx} count={count}");
        }
    }
    assert_eq!(CONSTANTS[6], 0x80_0000);
}

#[test]
fn preshift_ld_p_selector_f800_inert_and_stack_wrap() {
    // Preshift subform 1 (<<1): $800001<<1 + 1 = $01000003 -> A=$000003, C=1, Z=0, N=0.
    let mut c1 = Core::power_on();
    c1.r[1] = 0x80_0001;
    let mut b1 = TestBus::new(0x8000);
    b1.put_words(0, &[0x6061, 0x8501, 0xFC00]);
    start_at(&mut c1, &mut b1, 0x00_8000, 0, 0);
    let _ = run_until_halted(&mut c1, &mut b1, 3000);
    assert_eq!(c1.a, 0x00_0003);
    let f1 = Flags::from_bits(c1.flags);
    assert!(f1.carry() && !f1.zero() && !f1.negative());

    // Preshift subform 2 (<<8): $010000<<8 + 0 = $01000000 -> A=$000000, C=1, Z=1, N=0.
    let mut c2 = Core::power_on();
    c2.r[2] = 0x01_0000;
    let mut b2 = TestBus::new(0x8000);
    b2.put_words(0, &[0x6062, 0x8600, 0xFC00]);
    start_at(&mut c2, &mut b2, 0x00_8000, 0, 0);
    let _ = run_until_halted(&mut c2, &mut b2, 3000);
    assert_eq!(c2.a, 0x00_0000);
    let f2 = Flags::from_bits(c2.flags);
    assert!(f2.carry() && f2.zero() && !f2.negative());

    // Preshift subform 3 (<<16): $000100<<16 - 0 = $01000000 -> A=$000000, C=1, Z=0, N=0.
    let mut c3 = Core::power_on();
    c3.r[3] = 0x00_0100;
    let mut b3 = TestBus::new(0x8000);
    b3.put_words(0, &[0x6063, 0x9700, 0xFC00]);
    start_at(&mut c3, &mut b3, 0x00_8000, 0, 0);
    let _ = run_until_halted(&mut c3, &mut b3, 3000);
    assert_eq!(c3.a, 0x00_0000);
    let f3 = Flags::from_bits(c3.flags);
    assert!(f3.carry() && !f3.zero() && !f3.negative());

    // LD P, reg uses the full 7-bit selector ($61=R1, not 4-bit $01=MULH) with 15-bit P mask.
    let mut cp = Core::power_on();
    cp.r[1] = 0x00_A55A;
    cp.mul_hi = 0;
    let mut bp = TestBus::new(0x8000);
    bp.put_words(0, &[0x6361, 0xFC00]);
    start_at(&mut cp, &mut bp, 0x00_8000, 0, 0);
    let _ = run_until_halted(&mut cp, &mut bp, 3000);
    assert_eq!(cp.p, 0x255A);

    // Reserved $F800 leaves A, P, DPR, and RAM latch unchanged.
    let mut ci = Core::power_on();
    let mut bi = TestBus::new(0x8000);
    bi.ram[0x12] = 0xAB;
    bi.put_words(
        0,
        &[
            0x6412, 0xE01C, 0x6C00, 0x7C34, 0x7D12, 0x645A, 0xF800, 0xFC00,
        ],
    );
    start_at(&mut ci, &mut bi, 0x00_8000, 0, 0);
    let _ = run_until_halted(&mut ci, &mut bi, 3000);
    assert_eq!(ci.a, 0x5A);
    assert_eq!(ci.p, 0x1234);
    assert_eq!(ci.ram_dp, 0x12);
    assert_eq!(ci.ram_latch, 0x00_00AB);

    // 9 nested near calls overwrite stack[0] ($02 -> $26) in the 8-slot Mesen2 ring stack.
    let mut page0 = vec![0u16; 256];
    page0[0x00] = 0x6400; // LD A, #$00
    page0[0x01] = 0x2810; // CALL $10 (pushes $02 to stack[0])
    page0[0x02] = 0x64EE; // unreachable sentinel if $02 is overwritten
    page0[0x03] = 0xFC00; // HALT
    for level in 0usize..7 {
        let base = 0x10 + level * 3;
        let next = u16::try_from(base + 3).unwrap_or(0);
        page0[base] = 0x2800 | next; // CALL next level
        page0[base + 1] = 0x8401; // ADD A, #$01
        page0[base + 2] = 0x3C00; // RET
    }
    page0[0x25] = 0x282C; // Level 8 CALL $2C (overwrites stack[0] with $26)
    page0[0x26] = 0x5409; // CMP A, #$09
    page0[0x27] = 0x2600; // SKIP Z=0 (first pass at A=1 skips HALT; wrapped pass at A=9 halts)
    page0[0x28] = 0xFC00; // HALT
    page0[0x29] = 0x8401; // ADD A, #$01
    page0[0x2A] = 0x3C00; // RET
    page0[0x2C] = 0x8401; // Level 9: ADD A, #$01
    page0[0x2D] = 0x3C00; // RET -> $26

    let mut cs = Core::power_on();
    let mut bs = TestBus::new(0x8000);
    bs.put_words(0, &page0);
    start_at(&mut cs, &mut bs, 0x00_8000, 0, 0);
    let _ = run_until_halted(&mut cs, &mut bs, 4000);
    assert_eq!(cs.a, 9);
    assert_eq!(cs.pc, 0x29);
    assert_eq!(cs.sp, 0);
    assert_eq!(cs.stack_pc[0], 0x26);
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
    assert_eq!(bus.inner.cache_writes.len(), 512);
    assert_eq!(bus.inner.cache_writes[0], 0);
    assert_eq!(bus.inner.cache_writes[511], 511);

    // Warm tag hit on page 0 transfers zero bytes and takes 1 cycle.
    bus.inner.cache_writes.clear();
    start_at(&mut core, &mut bus, 0x00_8000, 0, 0);
    let hit_cycles = run_until_halted(&mut core, &mut bus, 100);
    assert_eq!(hit_cycles, 1);
    assert!(bus.inner.cache_writes.is_empty());

    // Lock both pages, then force preload page 1 from start_page = 1 via $7F48.
    core.write_host(&mut bus, 0x7F4C, 0x03);
    core.write_host(&mut bus, 0x7F4D, 0x01);
    core.write_host(&mut bus, 0x7F4E, 0x00);
    core.write_host(&mut bus, 0x7F48, 0x01);
    assert!(core.cache_filling());
    let preload_cycles = run_until_halted(&mut core, &mut bus, 4000);
    assert_eq!(preload_cycles, 2048);
    assert_eq!(bus.inner.cache_writes.len(), 512);

    // Miss to page 2 with both pages locked halts immediately with 0 reads.
    bus.inner.cache_writes.clear();
    start_at(&mut core, &mut bus, 0x00_8000, 2, 0);
    assert!(core.halted());
    assert!(!core.cache_filling());
    assert!(bus.inner.cache_writes.is_empty());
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
