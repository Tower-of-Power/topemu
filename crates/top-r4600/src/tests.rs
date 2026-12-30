// SPDX-License-Identifier: MPL-2.0
//! Synthetic reset programs and bus observations, no external media.
extern crate alloc;
use crate::cp0::{
    BAD_ADDR, BD, BEV, CAUSE, COMPARE, COUNT, CU1, ENTRY_HI, EPC, ERL, ERROR_EPC, EXL, FR, INDEX,
    LO0, LO1, MASK, PRID, RANDOM, STATUS, TAG_LO, WIRED,
};
use crate::tlb::Access;
use crate::{Cpu, Pins, R4600Bus, RESET_VECTOR, Request, Reset, Step};
use alloc::{collections::BTreeMap, vec::Vec};
use top_state::{Pod, Put, StateError, Stateful, file};

const BOOT: u64 = 0x1fc0_0000;
const CACHED: u64 = 0xffff_ffff_8000_0000;
const DIRECT: u64 = 0xffff_ffff_a000_0000;

#[derive(Clone, Default)]
struct Board {
    ram: BTreeMap<u64, u8>,
    log: Vec<Request>,
    pins: Pins,
    delay: u8,
    accepts: usize,
}
impl Board {
    fn put(&mut self, addr: u64, data: &[u8]) {
        for (i, &byte) in data.iter().enumerate() {
            self.ram.insert(addr + i as u64, byte);
        }
    }
    fn program(&mut self, pa: u64, words: &[u32], be: bool) {
        for (i, &word) in words.iter().enumerate() {
            let bytes = if be {
                word.to_be_bytes()
            } else {
                word.to_le_bytes()
            };
            self.put(pa + 4 * i as u64, &bytes);
        }
    }
    fn boot(words: &[u32]) -> Self {
        let mut bus = Self::default();
        bus.program(BOOT, words, false);
        bus
    }
    fn byte(&self, addr: u64) -> u8 {
        self.ram.get(&addr).copied().unwrap_or(0)
    }
}
impl R4600Bus for Board {
    fn pins(&self) -> Pins {
        self.pins
    }
    fn accept(&mut self, _: Request) -> bool {
        self.accepts += 1;
        true
    }
    fn valid(&mut self, _: Request) -> bool {
        if self.delay == 0 {
            return true;
        }
        self.delay -= 1;
        false
    }
    fn read(&mut self, r: Request) -> u64 {
        self.log.push(r);
        let mut bytes = [0; 8];
        for i in 0..r.width {
            bytes[usize::from(i)] = self.byte(r.address + u64::from(i));
        }
        u64::from_le_bytes(bytes)
    }
    fn write(&mut self, r: Request) {
        self.log.push(r);
        for i in 0..r.width {
            if r.mask & (1 << i) != 0 {
                self.ram
                    .insert(r.address + u64::from(i), (r.data >> (8 * i)) as u8);
            }
        }
    }
}

fn run(cpu: &mut Cpu, bus: &mut Board, count: usize) {
    for _ in 0..count {
        assert_eq!(cpu.step(bus), Step::Retired);
    }
}
fn mem(op: u32, rt: u32, offset: u32) -> u32 {
    (op << 26) | (1 << 21) | (rt << 16) | offset
}
fn special(func: u32, dst: u32, shift: u32) -> u32 {
    (1 << 21) | (2 << 16) | (dst << 11) | (shift << 6) | func
}
fn fp(fmt: u32, func: u32, fd: u32) -> u32 {
    (17 << 26) | (fmt << 21) | (2 << 16) | (fd << 6) | func
}

#[test]
fn reset_and_word_overflow_preserve_zero_and_destination() {
    let mut cpu = Cpu::new();
    let mut bus = Board::boot(&[0x2400_ffff, 0x3c01_7fff, 0x3421_ffff, 0x2022_0001]);
    assert_eq!(cpu.cp0.read(PRID), 0x2020);
    assert_eq!(cpu.cp0.read(STATUS), BEV | ERL);
    cpu.regs.set(2, 7);
    run(&mut cpu, &mut bus, 3);
    assert_eq!(bus.log[0].address, BOOT);
    assert_eq!(cpu.regs.get(0), 0);
    assert_eq!(cpu.step(&mut bus), Step::Exception(12));
    assert_eq!(cpu.regs.get(2), 7);
    assert_eq!(cpu.cp0.read(EPC), RESET_VECTOR + 12);
    assert_eq!(cpu.regs.pc, RESET_VECTOR + 0x380);
}

#[test]
fn shifts_signed_product_and_unsigned_divide() {
    let mut bus = Board::boot(&[
        special(60, 3, 7),
        special(63, 4, 0),
        special(28, 0, 0),
        0x12 | (5 << 11),
        0x10 | (6 << 11),
        special(31, 0, 0),
        0x12 | (7 << 11),
        0x10 | (8 << 11),
    ]);
    let mut cpu = Cpu::new();
    cpu.regs.set(1, u64::MAX);
    cpu.regs.set(2, 3);
    run(&mut cpu, &mut bus, 5);
    assert_eq!(cpu.regs.get(3), 3 << 39);
    assert_eq!(cpu.regs.get(4), 0);
    assert_eq!(cpu.regs.get(5), u64::MAX - 2);
    assert_eq!(cpu.regs.get(6), u64::MAX);
    run(&mut cpu, &mut bus, 3);
    assert_eq!(cpu.regs.get(7), u64::MAX / 3);
    assert_eq!(cpu.regs.get(8), 0);
}

#[test]
fn multiply_interlocks_release_lo_before_hi() {
    let mut cpu = Cpu::new();
    cpu.regs.pc = CACHED;
    let mut bus = Board::default();
    bus.program(
        0,
        &[special(29, 0, 0), 0x12 | (3 << 11), 0x10 | (4 << 11)],
        false,
    );
    cpu.regs.set(1, u64::MAX);
    cpu.regs.set(2, u64::MAX);
    run(&mut cpu, &mut bus, 1);
    for _ in 1..12 {
        assert_eq!(cpu.clock(&mut bus), Step::Busy);
    }
    assert_eq!(cpu.clock(&mut bus), Step::Retired);
    assert_eq!(cpu.regs.get(3), 1);
    assert_eq!(cpu.clock(&mut bus), Step::Retired);
    assert_eq!(cpu.regs.get(4), u64::MAX - 1);
}

#[test]
fn annul_does_not_fetch_and_fault_in_real_slot_sets_bd() {
    let mut cpu = Cpu::new();
    let mut bus = Board::boot(&[0x5400_0001, 12, 0x5000_0002, 13, 0]);
    run(&mut cpu, &mut bus, 2);
    assert_eq!(bus.log.len(), 2);
    assert_eq!(bus.log[1].address, BOOT + 8);
    assert!(cpu.regs.delay_slot);
    assert_eq!(cpu.step(&mut bus), Step::Exception(9));
    assert_eq!(cpu.cp0.read(EPC), RESET_VECTOR + 8);
    assert_ne!(cpu.cp0.read(CAUSE) & BD, 0);
    assert_eq!(cpu.step(&mut bus), Step::Retired);
}

#[test]
fn both_endian_merge_pairs_cover_every_offset_without_device_reads() {
    for be in [false, true] {
        for (width, l, r, sl, sr) in [(4_u32, 34, 38, 42, 46), (8, 26, 27, 44, 45)] {
            for start in 0..width {
                let mut cpu = Cpu::with_mode(u16::from(be) << 8);
                let mut bus = Board::default();
                let last = start + width - 1;
                let (left, right) = if be { (start, last) } else { (last, start) };
                bus.program(
                    BOOT,
                    &[
                        mem(l, 2, left),
                        mem(r, 2, right),
                        mem(sl, 2, left + 32),
                        mem(sr, 2, right + 32),
                        15,
                    ],
                    be,
                );
                cpu.regs.set(1, DIRECT);
                cpu.regs.set(2, u64::MAX);
                let source = [0x81, 0x23, 0x45, 0x89, 0xab, 0xcd, 0xef, 0x42];
                bus.put(u64::from(start), &source);
                bus.put(31, &[0x55; 18]);
                run(&mut cpu, &mut bus, 5);
                let expected = match (be, width) {
                    (true, 4) => 0xffff_ffff_8123_4589,
                    (false, 4) => 0xffff_ffff_8945_2381,
                    (true, _) => 0x8123_4589_abcd_ef42,
                    (false, _) => 0x42ef_cdab_8945_2381,
                };
                assert_eq!(cpu.regs.get(2), expected);
                assert_eq!(bus.byte(31 + u64::from(start)), 0x55);
                assert_eq!(bus.byte(33 + u64::from(last)), 0x55);
                for i in 0..width {
                    assert_eq!(bus.byte(u64::from(start + i + 32)), source[i as usize]);
                }
                assert_eq!(
                    bus.log
                        .iter()
                        .filter(|r| !r.is_fetch() && !r.is_write())
                        .count(),
                    2
                );
                assert_eq!(bus.log.iter().filter(|r| r.is_write()).count(), 2);
            }
        }
    }
}

#[test]
fn linked_doubleword_store_and_exception_cancel() {
    let mut cpu = Cpu::new();
    let mut bus = Board::boot(&[mem(52, 2, 0), mem(60, 2, 0), mem(48, 2, 0), 12]);
    cpu.regs.set(1, DIRECT);
    run(&mut cpu, &mut bus, 1);
    cpu.regs.set(2, 0x1122_3344_5566_7788);
    run(&mut cpu, &mut bus, 1);
    assert_eq!(cpu.regs.get(2), 1);
    run(&mut cpu, &mut bus, 1);
    assert_eq!(cpu.regs.get(2), 0x5566_7788);
    assert_eq!(cpu.step(&mut bus), Step::Exception(8));
    bus.program(BOOT + 0x380, &[mem(56, 2, 0)], false);
    run(&mut cpu, &mut bus, 1);
    assert_eq!(cpu.regs.get(2), 0);
    assert_eq!(bus.log.iter().filter(|r| r.is_write()).count(), 1);
}

#[test]
fn random_slot_47_pair_global_and_high_physical_address() {
    let mut cpu = Cpu::new();
    let mut bus = Board::boot(&[0x4200_0006, 0x4200_0008, 0x4200_0001, mem(35, 2, 0)]);
    cpu.cp0.write(WIRED, 47);
    cpu.cp0.write(ENTRY_HI, 0x400a);
    cpu.cp0.write(LO0, 0x13);
    cpu.cp0.write(LO1, (0x00ab_cdef << 6) | 0x17);
    cpu.regs.set(1, 0x5000);
    bus.put(0x000a_bcde_f000, &[1, 2, 3, 4]);
    run(&mut cpu, &mut bus, 1);
    cpu.cp0.write(ENTRY_HI, 0x400b);
    run(&mut cpu, &mut bus, 1);
    assert_eq!(cpu.cp0.read(INDEX), 47);
    assert_eq!(cpu.cp0.read(RANDOM), 47);
    cpu.cp0.write(LO1, 0);
    run(&mut cpu, &mut bus, 2);
    assert_eq!(cpu.cp0.read(LO1), (0x00ab_cdef << 6) | 0x17);
    assert_eq!(cpu.regs.get(2), 0x0403_0201);
}

#[test]
fn page_sizes_and_asid_qualified_probe() {
    for k in 0..=6 {
        let mut cpu = Cpu::new();
        let page = 4096_u64 << (2 * k);
        cpu.cp0.write(INDEX, 33);
        cpu.cp0.write(MASK, (page - 1) << 1);
        cpu.cp0.write(ENTRY_HI, 7);
        cpu.cp0.write(LO0, 0x17);
        cpu.cp0.write(LO1, 0x12);
        cpu.tlb.operation(&mut cpu.cp0, 2);
        cpu.cp0.write(ENTRY_HI, 8);
        cpu.tlb.operation(&mut cpu.cp0, 8);
        assert_eq!(cpu.cp0.read(INDEX), 1 << 31);
        cpu.cp0.write(ENTRY_HI, 7);
        cpu.tlb.operation(&mut cpu.cp0, 8);
        assert_eq!(cpu.cp0.read(INDEX), 33);
        let va = 2 * page - 4;
        assert!(cpu.translate(va, Access::Load).is_err());
        assert_eq!(cpu.translate(va, Access::Load).unwrap().pa, page - 4);
    }
}

#[test]
fn miss_extended_refill_invalid_and_modified_are_distinct() {
    for (va, lo, store, code, vector) in [
        (0, None, false, 2, 0),
        (1_u64 << 35, None, true, 3, 0x80),
        (0, Some(0), false, 2, 0x180),
        (0, Some(2), true, 1, 0x180),
    ] {
        let mut cpu = Cpu::new();
        cpu.cp0.write(STATUS, 128);
        cpu.regs.set(1, va);
        if let Some(bits) = lo {
            cpu.cp0.write(LO0, bits);
            cpu.tlb.operation(&mut cpu.cp0, 2);
        }
        let mut bus = Board::boot(&[mem(if store { 43 } else { 35 }, 2, 0)]);
        assert_eq!(cpu.step(&mut bus), Step::Exception(code));
        assert_eq!(cpu.regs.pc, CACHED + vector);
        assert_eq!(cpu.cp0.read(BAD_ADDR), va);
        assert_eq!(cpu.cp0.read(EPC), RESET_VECTOR);
    }
}

#[test]
fn xkphys_preserves_bit_35_and_rejects_reserved_address_bits() {
    let mut cpu = Cpu::new();
    cpu.cp0.write(STATUS, 128);
    let high = 0x9000_0008_0000_0010;
    let map = cpu.translate(high, Access::Load).unwrap();
    assert_eq!(map.pa, 0x0008_0000_0010);
    assert_eq!(map.policy, 2);
    assert!(cpu.translate(high | (1 << 36), Access::Load).is_err());
    cpu.cp0.write(STATUS, 16);
    assert!(cpu.translate(CACHED, Access::Fetch).is_err());
}

#[test]
fn instruction_alias_stays_warm_until_hit_invalidate() {
    let mut cpu = Cpu::new();
    let mut bus = Board::default();
    cpu.regs.pc = CACHED;
    cpu.regs.set(1, CACHED);
    bus.program(0, &[0x2402_0007], false);
    run(&mut cpu, &mut bus, 1);
    assert_eq!(bus.log.len(), 4);
    bus.program(BOOT, &[mem(43, 3, 0), 15, mem(47, 16, 0)], false);
    cpu.regs.set(3, 0x2402_0009);
    cpu.regs.set(1, DIRECT);
    cpu.regs.pc = RESET_VECTOR;
    run(&mut cpu, &mut bus, 2);
    cpu.regs.pc = CACHED;
    run(&mut cpu, &mut bus, 1);
    assert_eq!(cpu.regs.get(2), 7);
    cpu.regs.pc = RESET_VECTOR + 8;
    cpu.regs.set(1, CACHED);
    run(&mut cpu, &mut bus, 1);
    cpu.regs.pc = CACHED;
    run(&mut cpu, &mut bus, 1);
    assert_eq!(cpu.regs.get(2), 9);
}

#[test]
fn dirty_fifo_victim_and_hit_writeback_each_send_four_beats() {
    let mut cpu = Cpu::new();
    let mut bus = Board::boot(&[
        mem(43, 2, 0),
        mem(43, 3, 8192),
        mem(35, 4, 0),
        mem(35, 5, 16384),
        mem(47, 21, 8192),
        15,
        mem(35, 6, 8192),
    ]);
    cpu.regs.set(1, CACHED);
    cpu.regs.set(2, 0x11);
    cpu.regs.set(3, 0x22);
    run(&mut cpu, &mut bus, 3);
    assert_eq!(cpu.regs.get(4), 0x11);
    assert_eq!(bus.byte(0), 0);
    run(&mut cpu, &mut bus, 1);
    assert_eq!(bus.byte(0), 0x11);
    assert_eq!(bus.byte(8192), 0);
    run(&mut cpu, &mut bus, 2);
    assert_eq!(bus.byte(8192), 0x22);
    assert_eq!(
        bus.log
            .iter()
            .filter(|r| r.is_write() && r.is_burst())
            .count(),
        8
    );
    bus.put(8192, &[0x33]);
    run(&mut cpu, &mut bus, 1);
    assert_eq!(cpu.regs.get(6), 0x33);
}

#[test]
fn cache_index_uses_va13_and_tag_fifo_bit() {
    let mut cpu = Cpu::new();
    let mut bus = Board::boot(&[
        mem(47, 9, 8192),
        mem(47, 5, 0),
        mem(47, 5, 8192),
        mem(47, 1, 8192),
        15,
    ]);
    cpu.regs.set(1, CACHED);
    cpu.cp0.write(TAG_LO, 0x1234_56c4);
    run(&mut cpu, &mut bus, 2);
    assert_eq!(cpu.cp0.read(TAG_LO), 4);
    run(&mut cpu, &mut bus, 1);
    assert_eq!(cpu.cp0.read(TAG_LO) & !1, 0x1234_56c4);
    run(&mut cpu, &mut bus, 2);
    assert!(
        bus.log
            .iter()
            .any(|r| r.is_write() && r.address == 0x0001_2345_6000)
    );
}

#[test]
fn timer_wrap_and_external_ip7_survive_independent_acknowledgement() {
    let mut cpu = Cpu::new();
    let mut bus = Board::boot(&[0, 0]);
    cpu.cp0.write(STATUS, 0);
    cpu.cp0.write(COUNT, 0xffff_ffff);
    cpu.cp0.write(COMPARE, 0);
    run(&mut cpu, &mut bus, 1);
    assert_eq!(cpu.cp0.read(COUNT), 0);
    assert_eq!(cpu.cp0.read(CAUSE) & 0xfc00, 0x8000);
    bus.pins.interrupts = 0x23;
    cpu.cp0.write(STATUS, 0x8001);
    assert_eq!(cpu.step(&mut bus), Step::Exception(0));
    assert_eq!(cpu.cp0.read(STATUS) & EXL, EXL);
    assert_eq!(cpu.cp0.read(EPC), RESET_VECTOR + 4);
    cpu.cp0.write(COMPARE, 100);
    assert_eq!(cpu.cp0.read(CAUSE) & 0xfc00, 0x8c00);
    bus.pins.interrupts = 3;
    bus.program(0x180, &[0x4200_0018], false);
    run(&mut cpu, &mut bus, 1);
    assert_eq!(cpu.regs.pc, RESET_VECTOR + 4);
    assert_eq!(cpu.cp0.read(STATUS) & EXL, 0);
    assert_eq!(cpu.cp0.read(CAUSE) & 0xfc00, 0xc00);
}

#[test]
fn standby_wakes_on_unmasked_input_and_nmi_restarts_at_branch() {
    let mut cpu = Cpu::new();
    let mut bus = Board::boot(&[0x4200_0020, 0x1000_0002, 0]);
    cpu.cp0.write(STATUS, 0x400);
    run(&mut cpu, &mut bus, 1);
    bus.pins.interrupts = 2;
    assert_eq!(cpu.clock(&mut bus), Step::Standby);
    bus.pins.interrupts = 1;
    run(&mut cpu, &mut bus, 1);
    bus.pins.reset = Some(Reset::Nmi);
    assert_eq!(cpu.clock(&mut bus), Step::Reset);
    assert_eq!(cpu.cp0.read(ERROR_EPC), RESET_VECTOR + 4);
    assert_eq!(cpu.regs.pc, RESET_VECTOR);
    assert!(!cpu.regs.delay_slot);
    bus.pins.reset = None;
    bus.program(BOOT, &[0x4200_0018], false);
    run(&mut cpu, &mut bus, 1);
    assert_eq!(cpu.regs.pc, RESET_VECTOR + 4);
}

#[test]
fn cp1_pairing_full_width_and_arithmetic() {
    let mut cpu = Cpu::new();
    cpu.fpu.write(1, false, false, 0x4000_0000);
    cpu.fpu.write(0, false, false, 0x3f80_0000);
    assert_eq!(cpu.fpu.read(0, true, false), 0x4000_0000_3f80_0000);
    assert_eq!(cpu.fpu.read(1, true, true), 0);
    cpu.cp0.write(STATUS, CU1 | FR);
    cpu.fpu.write(2, false, true, 0x4000_0000);
    let mut bus = Board::boot(&[
        fp(16, 0, 3),
        fp(16, 2, 4),
        fp(16, 3, 5),
        fp(16, 33, 6),
        fp(16, 60, 0),
        0x4502_0001,
        12,
        0,
    ]);
    run(&mut cpu, &mut bus, 7);
    assert_eq!(cpu.fpu.read(3, false, true), 0x4040_0000);
    assert_eq!(cpu.fpu.read(4, false, true), 0x4000_0000);
    assert_eq!(cpu.fpu.read(5, false, true), 0x3f00_0000);
    assert_eq!(cpu.fpu.read(6, true, true), 0x3ff0_0000_0000_0000);
    assert_eq!(cpu.regs.pc, RESET_VECTOR + 32);
}

#[test]
fn cp1_long_conversion_sqrt_and_rounding_directions() {
    let mut cpu = Cpu::new();
    cpu.cp0.write(STATUS, CU1 | FR);
    let mut bus = Board::boot(&[
        fp(21, 33, 1),
        fp(17, 4, 2),
        fp(17, 8, 3),
        fp(17, 9, 4),
        fp(17, 14, 5),
        fp(17, 15, 6),
    ]);
    cpu.fpu.write(0, true, true, 1 << 52);
    run(&mut cpu, &mut bus, 1);
    assert_eq!(cpu.fpu.read(1, true, true), 0x4330_0000_0000_0000);
    cpu.fpu.write(0, true, true, 0x4010_0000_0000_0000);
    run(&mut cpu, &mut bus, 1);
    assert_eq!(cpu.fpu.read(2, true, true), 0x4000_0000_0000_0000);
    cpu.fpu.write(0, true, true, 0x3ff8_0000_0000_0000);
    run(&mut cpu, &mut bus, 4);
    assert_eq!(cpu.fpu.read(3, true, true), 2);
    assert_eq!(cpu.fpu.read(4, true, true), 1);
    assert_eq!(cpu.fpu.read(5, false, true), 2);
    assert_eq!(cpu.fpu.read(6, false, true), 1);
}

#[test]
fn enabled_divide_by_zero_traps_before_destination_changes() {
    let mut cpu = Cpu::new();
    cpu.cp0.write(STATUS, CU1);
    cpu.fpu.control = 1 << 10;
    cpu.fpu.write(0, false, false, 0x3f80_0000);
    cpu.fpu.write(4, false, false, 77);
    let mut bus = Board::boot(&[fp(16, 3, 4)]);
    assert_eq!(cpu.step(&mut bus), Step::Exception(15));
    assert_ne!(cpu.fpu.control & (1 << 15), 0);
    assert_eq!(cpu.fpu.read(4, false, false), 77);
}

struct Wire(Vec<u8>);
impl Put for Wire {
    fn put(&mut self, bytes: &[u8]) {
        self.0.extend_from_slice(bytes);
    }
}

#[test]
fn accepted_fill_round_trip_does_not_repeat_accept() {
    let mut cpu = Cpu::new();
    cpu.regs.pc = CACHED;
    let mut bus = Board::default();
    bus.program(0, &[0x2402_00ff], false);
    assert_eq!(cpu.clock(&mut bus), Step::Busy);
    assert_eq!(cpu.clock(&mut bus), Step::Busy);
    bus.delay = 2;
    assert_eq!(cpu.clock(&mut bus), Step::Busy);
    assert_eq!(bus.accepts, 2);
    let mut saved = Cpu::new();
    cpu.save_scalars(&mut saved);
    let mut bytes = Wire(Vec::new());
    saved.put_file(&mut bytes);
    assert_eq!(bytes.0.len(), Cpu::FILE_LEN);
    let mut decoded = Cpu::new();
    let mut input = bytes.0.as_slice();
    decoded.get_file(&mut input).unwrap();
    assert!(input.is_empty());
    assert_eq!(Cpu::validate(&decoded, &256), Err(StateError::Identity));
    Cpu::validate(&decoded, cpu.config()).unwrap();
    let mut resumed = Cpu::new();
    resumed.load_scalars(&decoded);
    let mut other = bus.clone();
    run(&mut cpu, &mut bus, 1);
    run(&mut resumed, &mut other, 1);
    assert_eq!(other.accepts, 4);
    assert_eq!(bus.log, other.log);
    assert_eq!(cpu, resumed);
    assert_eq!(resumed.regs.get(2), 255);
    decoded.cp0.r[RANDOM] = 48;
    assert_eq!(Cpu::validate(&decoded, &0), Err(StateError::InvalidScalar));
}

#[test]
fn registered_layout() {
    assert_eq!(Cpu::CHUNK, *b"R460");
    assert_eq!(Cpu::VERSION, 1);
    file::assert_locked_layout(Cpu::CHUNK, Cpu::VERSION, file::layout::<Cpu>());
}

#[test]
fn reset_during_fill_discards_partial_instruction_line() {
    let mut cpu = Cpu::new();
    cpu.regs.pc = CACHED;
    let mut bus = Board::default();
    bus.program(0, &[0x2402_0001], false);
    assert_eq!(cpu.clock(&mut bus), Step::Busy);
    assert_eq!(cpu.clock(&mut bus), Step::Busy);
    assert_eq!(bus.log.len(), 1);
    cpu.reset(Reset::SoftReset);
    Cpu::validate(&cpu, cpu.config()).unwrap();
    bus.program(BOOT, &[0x4200_0018], false);
    bus.program(0, &[0x2402_0002], false);
    run(&mut cpu, &mut bus, 2);
    assert_eq!(cpu.regs.get(2), 2);
    assert_eq!(bus.log.len(), 6);
}

#[test]
fn paired_float_transfers_obey_bus_order_and_cu1() {
    for be in [true, false] {
        let mut cpu = Cpu::with_mode(u16::from(be) << 8);
        let mut bus = Board::default();
        bus.program(
            BOOT,
            &[mem(53, 0, 0), mem(57, 1, 8), mem(61, 0, 16), 15],
            be,
        );
        cpu.regs.set(1, DIRECT);
        assert_eq!(cpu.step(&mut bus), Step::Exception(11));
        assert_eq!((cpu.cp0.read(CAUSE) >> 28) & 3, 1);
        cpu.cp0.write(STATUS, CU1);
        cpu.regs.pc = RESET_VECTOR;
        let bytes = [1, 2, 3, 4, 5, 6, 7, 8];
        bus.put(0, &bytes);
        run(&mut cpu, &mut bus, 4);
        for i in 0..4 {
            assert_eq!(bus.byte(8 + i), bus.byte(if be { i } else { i + 4 }));
        }
        for i in 0..8 {
            assert_eq!(bus.byte(16 + i), bus.byte(i));
        }
    }
}

#[test]
fn data_fill_restarts_on_critical_beat_and_wraps() {
    let mut cpu = Cpu::new();
    let mut bus = Board::boot(&[mem(35, 2, 24), 15]);
    cpu.regs.set(1, CACHED);
    bus.put(24, &[42]);
    run(&mut cpu, &mut bus, 1);
    assert_eq!(cpu.regs.get(2), 42);
    assert_eq!(bus.log.len(), 2);
    Cpu::validate(&cpu, cpu.config()).unwrap();
    run(&mut cpu, &mut bus, 1);
    let addresses: Vec<_> = bus
        .log
        .iter()
        .filter(|r| r.is_burst())
        .map(|r| r.address)
        .collect();
    assert_eq!(addresses, [24, 0, 8, 16]);
}

#[test]
fn all_joint_slots_are_independently_addressable() {
    let mut cpu = Cpu::new();
    for index in 0..48 {
        cpu.cp0.write(INDEX, index);
        cpu.cp0.write(ENTRY_HI, index << 13);
        cpu.cp0.write(LO0, (index << 6) | 6);
        cpu.tlb.operation(&mut cpu.cp0, 2);
    }
    for index in 0..48 {
        cpu.cp0.write(ENTRY_HI, index << 13);
        cpu.tlb.operation(&mut cpu.cp0, 8);
        assert_eq!(cpu.cp0.read(INDEX), index);
        cpu.tlb.operation(&mut cpu.cp0, 1);
        assert_eq!(cpu.cp0.read(LO0), (index << 6) | 6);
    }
}

#[test]
fn warm_reset_preserves_writeback_after_clean_or_invalidate() {
    for reset in [Reset::Nmi, Reset::SoftReset] {
        for (operation, completed) in [(25, 0), (21, 2)] {
            let mut cpu = Cpu::new();
            let mut bus = Board::boot(&[mem(43, 2, 0), mem(43, 2, 24), mem(47, operation, 0)]);
            cpu.regs.set(1, CACHED);
            cpu.regs.set(2, 0x1122_3344);
            run(&mut cpu, &mut bus, 3);
            for _ in 0..completed {
                assert_eq!(cpu.clock(&mut bus), Step::Busy);
            }
            // Stall after acceptance. Reset must neither replay this grant
            // nor drop the remaining beats when the tag is already invalid.
            bus.delay = 1;
            assert_eq!(cpu.clock(&mut bus), Step::Busy);
            let accepted = bus.accepts;
            bus.pins.reset = Some(reset);
            assert_eq!(cpu.clock(&mut bus), Step::Reset);
            bus.pins.reset = None;
            Cpu::validate(&cpu, cpu.config()).unwrap();
            bus.program(BOOT, &[mem(47, 25, 0), 15], false);
            run(&mut cpu, &mut bus, 2);
            assert_eq!(bus.accepts, accepted + 3 - completed + 2);
            let writes: Vec<_> = bus
                .log
                .iter()
                .filter(|r| r.is_write())
                .map(|r| r.address)
                .collect();
            assert_eq!(writes, [0, 8, 16, 24]);
            for base in [0, 24] {
                for (offset, byte) in 0x1122_3344_u32.to_le_bytes().into_iter().enumerate() {
                    assert_eq!(bus.byte(base + offset as u64), byte);
                }
            }
        }
    }
}

#[test]
fn nmi_during_dirty_victim_eviction_keeps_buffered_data() {
    let mut cpu = Cpu::new();
    let mut bus = Board::boot(&[mem(43, 2, 0), mem(43, 2, 8192), mem(35, 3, 16384)]);
    cpu.regs.set(1, CACHED);
    cpu.regs.set(2, 0x1122_3344);
    run(&mut cpu, &mut bus, 2);
    // Fetch the third access and let its miss queue the first victim.
    assert_eq!(cpu.clock(&mut bus), Step::Busy);
    assert_eq!(cpu.clock(&mut bus), Step::Busy);
    assert!(cpu.port.req.is_burst() && cpu.port.req.is_write());
    cpu.reset(Reset::Nmi);
    bus.program(BOOT, &[15, mem(35, 3, 0)], false);
    cpu.regs.set(1, DIRECT);
    run(&mut cpu, &mut bus, 2);
    assert_eq!(cpu.regs.get(3), 0x1122_3344);
}

#[test]
fn floating_moves_preserve_cause_and_sticky_flags() {
    for fmt in [16, 17] {
        let mut cpu = Cpu::new();
        cpu.cp0.write(STATUS, CU1);
        let control = (0x3f << 12) | (0x15 << 2);
        cpu.fpu.control = control;
        cpu.fpu.write(0, true, false, 0x8000_0000_8000_0000);
        let mut bus = Board::boot(&[fp(fmt, 6, 4), 0x4443_f800, fp(fmt, 5, 6)]);
        run(&mut cpu, &mut bus, 2);
        assert_eq!(cpu.regs.get(3), u64::from(control));
        assert_eq!(
            cpu.fpu.read(4, fmt == 17, false),
            cpu.fpu.read(0, fmt == 17, false)
        );
        run(&mut cpu, &mut bus, 1);
        assert_eq!(cpu.fpu.control, 0x15 << 2);
    }
}

#[test]
fn paired_divide_blocks_move_from_upper_half() {
    let mut cpu = Cpu::new();
    cpu.regs.pc = CACHED;
    cpu.cp0.write(STATUS, CU1);
    cpu.fpu.write(0, true, false, 0x4010_0000_0000_0000);
    cpu.fpu.write(2, true, false, 0x4000_0000_0000_0000);
    let mut bus = Board::default();
    bus.program(0, &[fp(17, 3, 0), 0x4403_0800], false);
    run(&mut cpu, &mut bus, 1);
    for _ in 1..61 {
        assert_eq!(cpu.clock(&mut bus), Step::Busy);
    }
    assert_eq!(cpu.clock(&mut bus), Step::Retired);
    assert_eq!(cpu.regs.get(3), 0x4000_0000);
}

#[test]
fn paired_load_and_doubleword_read_interlock_in_both_directions() {
    for (load, reader) in [(mem(53, 0, 0), 0x4403_0800), (mem(49, 1, 4), 0x4423_0000)] {
        let mut cpu = Cpu::new();
        cpu.regs.pc = CACHED;
        cpu.cp0.write(STATUS, CU1);
        cpu.regs.set(1, DIRECT + 256);
        let mut bus = Board::default();
        bus.program(0, &[load, reader], false);
        bus.put(260, &[0, 0, 0, 64]);
        run(&mut cpu, &mut bus, 1);
        assert_eq!(cpu.clock(&mut bus), Step::Busy);
        assert_eq!(cpu.clock(&mut bus), Step::Retired);
        assert_eq!(
            cpu.regs.get(3),
            if load >> 26 == 53 {
                0x4000_0000
            } else {
                0x4000_0000_0000_0000
            }
        );
    }
}

// One user page for data, the odd page for the instruction stream.
// RE changes data lanes only. The instruction stream uses the board strap.
fn user_program(be: bool, policy: u64, words: &[u32]) -> (Cpu, Board) {
    let mut cpu = Cpu::with_mode(u16::from(be) << 8);
    cpu.regs.pc = 0x5000;
    cpu.regs.set(1, 0x4000);
    cpu.cp0.write(ENTRY_HI, 0x4000);
    cpu.cp0.write(LO0, (policy << 3) | 6);
    cpu.cp0.write(LO1, 0x56);
    cpu.tlb.operation(&mut cpu.cp0, 2);
    cpu.cp0.write(STATUS, (1 << 25) | 0x30);
    let mut bus = Board::default();
    bus.program(0x1000, words, be);
    bus.put(0, &[1, 2, 3, 4, 5, 6, 7, 8]);
    (cpu, bus)
}

#[test]
fn user_reverse_endian_mirrors_subword_lanes_on_both_bus_orders() {
    for be in [false, true] {
        for policy in [1, 2] {
            let words = [
                mem(36, 2, 0),
                mem(37, 3, 0),
                mem(35, 4, 0),
                mem(55, 5, 0),
                mem(40, 2, 8),
                mem(41, 3, 16),
                mem(43, 4, 24),
                mem(63, 5, 32),
                15,
            ];
            let (mut cpu, mut bus) = user_program(be, policy, &words);
            run(&mut cpu, &mut bus, words.len());
            assert_eq!(cpu.regs.get(2), 8);
            assert_eq!(cpu.regs.get(3), if be { 0x0708 } else { 0x0807 });
            assert_eq!(cpu.regs.get(4), if be { 0x0506_0708 } else { 0x0807_0605 });
            assert_eq!(
                cpu.regs.get(5),
                if be {
                    0x0102_0304_0506_0708
                } else {
                    0x0807_0605_0403_0201
                }
            );
            let stores: Vec<_> = bus
                .log
                .iter()
                .filter(|r| r.is_write())
                .map(|r| (r.address, r.mask))
                .collect();
            assert_eq!(stores, [(15, 1), (22, 3), (28, 15), (32, 255)]);
            assert_eq!(bus.byte(15), 8);
            assert_eq!(bus.byte(22), 7);
            assert_eq!(bus.byte(28), 5);
            assert_eq!(bus.byte(32), 1);
        }
    }
}

#[test]
fn user_reverse_endian_merge_enables_match_individual_byte_lanes() {
    for be in [false, true] {
        for policy in [1, 2] {
            let (left, right) = if be { (4, 1) } else { (1, 4) };
            let words = [
                mem(34, 2, left),
                mem(38, 2, right),
                mem(42, 2, left + 8),
                mem(46, 2, right + 8),
                15,
            ];
            let (mut cpu, mut bus) = user_program(be, policy, &words);
            bus.put(8, &[0xaa; 8]);
            run(&mut cpu, &mut bus, words.len());
            assert_eq!(cpu.regs.get(2), if be { 0x0405_0607 } else { 0x0706_0504 });
            let mut stores: Vec<_> = bus
                .log
                .iter()
                .filter(|r| r.is_write())
                .map(|r| (r.address, r.mask))
                .collect();
            stores.sort_unstable();
            assert_eq!(stores, [(8, 8), (12, 7)]);
            let bytes: Vec<_> = (8..16).map(|p| bus.byte(p)).collect();
            assert_eq!(bytes, [0xaa, 0xaa, 0xaa, 4, 5, 6, 7, 0xaa]);
        }
    }
}

#[test]
fn warm_reset_after_untaken_bnel_skips_annulled_syscall() {
    for reset in [Reset::Nmi, Reset::SoftReset] {
        let mut cpu = Cpu::new();
        let mut bus = Board::boot(&[0x5400_0001, 12, 0x2402_002a]);
        run(&mut cpu, &mut bus, 1);
        assert!(cpu.regs.nullify_next);
        bus.pins.reset = Some(reset);
        assert_eq!(cpu.clock(&mut bus), Step::Reset);
        assert_eq!(cpu.cp0.read(ERROR_EPC), RESET_VECTOR + 8);
        bus.pins.reset = None;
        bus.program(BOOT, &[0x4200_0018], false);
        run(&mut cpu, &mut bus, 2);
        assert_eq!(cpu.regs.get(2), 42);
        assert!(bus.log.iter().all(|r| r.address != BOOT + 4));
    }
}

#[test]
fn abs_and_neg_trap_before_writeback_on_legacy_signalling_nan() {
    for (fmt, bits) in [(16, 0x7fc0_0001), (17, 0x7ff8_0000_0000_0001)] {
        for func in [5, 7] {
            let mut cpu = Cpu::new();
            cpu.cp0.write(STATUS, CU1 | FR);
            cpu.fpu.control = 1 << 11; // Enable invalid operation.
            cpu.fpu.write(0, fmt == 17, true, bits);
            let sentinel = 0x1234_5678_9abc_def0;
            cpu.fpu.write(4, true, true, sentinel);
            let mut bus = Board::boot(&[fp(fmt, func, 4)]);
            assert_eq!(cpu.step(&mut bus), Step::Exception(15));
            assert_eq!(cpu.cp0.read(EPC), RESET_VECTOR);
            assert_eq!(cpu.fpu.control, (1 << 11) | (1 << 16));
            assert_eq!(cpu.fpu.read(4, true, true), sentinel);
        }
    }
}

#[test]
fn compare_and_float_consumers_retire_at_the_published_latency() {
    // Keep both instructions in one warm line so fetch waits cannot
    // obscure the first cycle when BC1T or a register move can issue.
    for (producer, consumer, latency) in [
        (fp(16, 50, 0), 0x4501_0001, 3),
        (fp(17, 50, 0), 0x4501_0001, 3),
        (fp(20, 32, 4), 0x4403_2000, 6),
        (fp(20, 33, 4), 0x4423_2000, 6),
        (fp(21, 32, 4), 0x4403_2000, 6),
        (fp(21, 33, 4), 0x4423_2000, 6),
        (fp(16, 33, 4), 0x4423_2000, 4), // CVT.D.S retains normal latency.
    ] {
        let mut cpu = Cpu::new();
        cpu.regs.pc = CACHED;
        cpu.cp0.write(STATUS, CU1 | FR);
        let mut bus = Board::default();
        bus.program(0, &[producer, consumer], false);
        run(&mut cpu, &mut bus, 1);
        for _ in 1..latency {
            assert_eq!(cpu.clock(&mut bus), Step::Busy);
        }
        assert_eq!(cpu.clock(&mut bus), Step::Retired);
    }
}
