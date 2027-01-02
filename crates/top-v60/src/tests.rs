// SPDX-License-Identifier: MPL-2.0
//! Original instruction streams. ISA expectations are single-source (crate
//! references 3–10). Strobe grouping and resumption test the board contract.

extern crate std;

use super::*;
use std::{collections::BTreeMap, vec::Vec};
use top_state::{Pod, Put, StateError, Stateful, file};

mod decimal;
mod direct;
mod search;

const SMALL: Variant = Variant::Upd70615;
const LARGE: Variant = Variant::Upd70632;

#[derive(Default, Clone, Debug, Eq, PartialEq)]
struct Board {
    memory: BTreeMap<u32, u8>,
    ports: BTreeMap<u32, u8>,
    accepted: Vec<Cycle>,
    source: u8,
    wait: bool,
}

impl Board {
    fn put(&mut self, address: u32, bytes: &[u8]) {
        for (i, &byte) in bytes.iter().enumerate() {
            self.memory.insert(address.wrapping_add(i as u32), byte);
        }
    }

    fn word(&self, address: u32) -> u32 {
        u32::from_le_bytes(core::array::from_fn(|i| {
            self.memory[&address.wrapping_add(i as u32)]
        }))
    }

    fn trace(&self, kind: Kind) -> Vec<(u32, u8, u32)> {
        self.accepted
            .iter()
            .filter(|c| c.kind == kind)
            .map(|c| (c.address, c.enables, c.data))
            .collect()
    }
}

impl Bus for Board {
    fn cycle(&mut self, request: Cycle) -> Reply {
        if self.wait {
            self.wait = false;
            return Reply::Wait;
        }
        self.accepted.push(request);
        if request.kind == Kind::Acknowledge {
            return Reply::Ready(u32::from(self.source));
        }
        let map = if matches!(request.kind, Kind::IoRead | Kind::IoWrite) {
            &mut self.ports
        } else {
            &mut self.memory
        };
        let mut data = u32::MAX;
        for lane in 0..4 {
            if request.enables & (1 << lane) != 0 {
                let address = request.address + lane;
                let shift = 8 * lane;
                if matches!(request.kind, Kind::Write | Kind::IoWrite) {
                    map.insert(address, (request.data >> shift) as u8);
                } else {
                    let byte = *map
                        .get(&address)
                        .unwrap_or_else(|| panic!("unmapped {request:?}"));
                    data = (data & !(255 << shift)) | (u32::from(byte) << shift);
                }
            }
        }
        Reply::Ready(data)
    }
}

fn program(variant: Variant, bytes: &[u8]) -> (V60, Board) {
    let mut cpu = V60::new(variant);
    cpu.state.regs.pc = 0x100;
    cpu.state.regs.r[SP] = 0x900;
    let mut board = Board::default();
    board.put(0x100, bytes);
    (cpu, board)
}

fn run(cpu: &mut V60, board: &mut Board) -> Step {
    for _ in 0..512 {
        let before = cpu.snapshot();
        let pending = cpu.pending();
        assert_eq!(cpu.snapshot(), before);
        let result = cpu.step(board);
        assert_eq!(
            V60::validate(&cpu.snapshot(), cpu.config()),
            Ok(()),
            "{:?}",
            cpu.snapshot()
        );
        if let Some(cycle) = pending {
            assert_eq!(board.accepted.last(), Some(&cycle));
        }
        if result != Step::Progress {
            return result;
        }
    }
    panic!("instruction did not finish")
}

fn retire(cpu: &mut V60, board: &mut Board) {
    assert_eq!(run(cpu, board), Step::Retired);
}

struct Bytes(Vec<u8>);
impl Put for Bytes {
    fn put(&mut self, bytes: &[u8]) {
        self.0.extend_from_slice(bytes);
    }
}

fn restore(cpu: &V60) -> V60 {
    let mut wire = Bytes(Vec::new());
    let mut state = cpu.snapshot();
    cpu.save_scalars(&mut state);
    state.put_file(&mut wire);
    assert_eq!(wire.0.len(), State::FILE_LEN);
    let mut saved = &wire.0[..];
    let mut copy = V60::new(*cpu.config());
    let mut decoded = copy.snapshot();
    decoded.get_file(&mut saved).unwrap();
    assert!(saved.is_empty());
    V60::validate(&decoded, copy.config()).unwrap();
    copy.load_scalars(&decoded);
    assert_eq!(copy.snapshot(), state);
    copy
}

#[test]
fn reset_profiles_fetch_and_processor_id() {
    for (part, widths, address, pir) in [
        (SMALL, (16, 24), 0xff_fff0, 0x6000),
        (Variant::Upd70616, (16, 24), 0xff_fff0, 0x6000),
        (LARGE, (32, 32), 0xffff_fff0, 0x7000),
    ] {
        let mut cpu = V60::new(part);
        let mut board = Board::default();
        board.put(address, &[0x02, 0x23, 0xe9]);
        assert_eq!(part.memory_bus(), widths);
        assert_eq!(part.has_simulation_mode(), part != SMALL);
        assert_eq!(cpu.registers().psw, IS);
        assert_eq!(cpu.pending().unwrap().address, address);
        retire(&mut cpu, &mut board);
        assert_eq!(cpu.registers().r[3], pir);
        assert_eq!(cpu.registers().pc, 0xffff_fff3);
        cpu.reset();
        assert_eq!(cpu.snapshot(), V60::new(part).snapshot());
    }
}

#[test]
fn both_effective_addresses_scale_index_after_pointer_and_sign_extend_displacement() {
    // MOV.W [r2-4](r3), -8[r4] with an indexed indirect source.
    let (mut cpu, mut bus) = program(SMALL, &[0x2d, 0xc0, 0xc3, 0x82, 0xfc, 0x24, 0xf8, 0xff]);
    cpu.state.regs.r[2..5].copy_from_slice(&[0x208, 3, 0x308]);
    bus.put(0x204, &0x240_u32.to_le_bytes());
    bus.put(0x24c, &[5, 6, 7, 8]);
    retire(&mut cpu, &mut bus);
    assert_eq!(bus.word(0x300), 0x0807_0605);
    assert_eq!(cpu.registers().pc, 0x108);
    assert_eq!(bus.trace(Kind::Read).len(), 4);
}

#[test]
fn double_displacement_and_pc_deferred_destination() {
    let (mut cpu, mut bus) = program(LARGE, &[0x2d, 0xc0, 0x05, 2, 0xfc, 0xf8, 0x30]);
    cpu.state.regs.r[5] = 0x200;
    bus.put(0x202, &0x244_u32.to_le_bytes());
    bus.put(0x240, &[1, 2, 3, 4]);
    bus.put(0x130, &0x345_u32.to_le_bytes());
    retire(&mut cpu, &mut bus);
    assert_eq!(bus.word(0x345), 0x0403_0201);
}

#[test]
fn aliased_postincrement_predecrement_and_partial_register_writes() {
    let (mut cpu, mut bus) = program(
        SMALL,
        &[
            0x1b, 0xe0, 0x81, 0x81, // MOV.H [r1+],[r1+]
            0x09, 0x62, 0xa1, // MOV.B [-r1],r2
            0x2d, 0x23, 0x61, // MOV.W [r1],r3
        ],
    );
    cpu.state.regs.r[1] = 0x200;
    cpu.state.regs.r[2] = 0x1234_5678;
    bus.put(0x200, &[0x11, 0x22, 0, 0, 0x33, 0x44, 0x55]);
    retire(&mut cpu, &mut bus);
    assert_eq!(bus.word(0x200), 0x2211_2211);
    assert_eq!(cpu.registers().r[1], 0x204);
    retire(&mut cpu, &mut bus);
    assert_eq!(cpu.registers().r[2], 0x1234_5622);
    assert_eq!(cpu.registers().r[1], 0x203);
    retire(&mut cpu, &mut bus);
    assert_eq!(cpu.registers().r[3], 0x5544_3322);
}

#[test]
fn unaligned_write_wraps_at_pins_and_preserves_full_register() {
    for part in [SMALL, LARGE] {
        let (mut cpu, mut bus) = program(part, &[0x2d, 0x42, 0x81]);
        cpu.state.regs.r[1] = u32::MAX;
        cpu.state.regs.r[2] = 0x4433_2211;
        retire(&mut cpu, &mut bus);
        assert_eq!(cpu.registers().r[1], 3);
        let trace = bus.trace(Kind::Write);
        if part == SMALL {
            assert_eq!(
                trace,
                [(0xff_fffe, 2, 0x1100), (0, 3, 0x3322), (2, 1, 0x44)]
            );
        } else {
            assert_eq!(trace, [(0xffff_fffc, 8, 0x1100_0000), (0, 7, 0x0044_3322)]);
        }
        bus.put(0x103, &[0x2d, 0x23, 0x64]);
        cpu.state.regs.r[4] = u32::MAX;
        retire(&mut cpu, &mut bus);
        assert_eq!(cpu.registers().r[3], 0x4433_2211);
    }
}

#[test]
fn wait_and_snapshot_on_second_write_never_repeat_first_half() {
    let (mut cpu, mut bus) = program(Variant::Upd70616, &[0x2d, 0x42, 0x81]);
    cpu.state.regs.r[1] = 0x200;
    cpu.state.regs.r[2] = 0x89ab_cdef;
    for _ in 0..4 {
        assert_eq!(cpu.step(&mut bus), Step::Progress);
    }
    assert_eq!(bus.trace(Kind::Write), [(0x200, 3, 0xcdef)]);
    let cut = cpu.snapshot();
    bus.wait = true;
    assert_eq!(cpu.step(&mut bus), Step::Wait);
    assert_eq!(cpu.snapshot(), cut);
    let mut copy = restore(&cpu);
    let mut mirror = bus.clone();
    retire(&mut cpu, &mut bus);
    retire(&mut copy, &mut mirror);
    assert_eq!(cpu.snapshot(), copy.snapshot());
    assert_eq!(bus, mirror);
    assert_eq!(
        bus.trace(Kind::Write),
        [(0x200, 3, 0xcdef), (0x202, 3, 0x89ab)]
    );
    assert_eq!(cpu.registers().r[1], 0x204);
}

#[test]
fn narrow_io_on_v70_retries_each_beat_and_keeps_memory_separate() {
    let (mut cpu, mut bus) = program(LARGE, &[0x25, 0x02, 0x61, 0x24, 0x23, 0x61]);
    cpu.state.regs.r[1] = 0x0100_0301;
    cpu.state.regs.r[2] = 0x1234_5678;
    for _ in 0..2 {
        for _ in 0..6 {
            let pending = cpu.pending();
            bus.wait = true;
            assert_eq!(cpu.step(&mut bus), Step::Wait);
            assert_eq!(cpu.pending(), pending);
            cpu = restore(&cpu);
            if cpu.step(&mut bus) == Step::Retired {
                break;
            }
        }
    }
    assert_eq!(cpu.registers().r[3], 0x1234_5678);
    assert_eq!(bus.trace(Kind::IoRead).len(), 3);
    assert_eq!(
        bus.trace(Kind::IoWrite),
        [(0x300, 2, 0x7800), (0x302, 3, 0x3456), (0x304, 1, 0x12)]
    );
    assert!(bus.trace(Kind::Read).is_empty());
    assert!(bus.trace(Kind::Write).is_empty());
}

#[test]
fn arithmetic_width_carry_borrow_overflow_and_compare_without_write() {
    let (mut cpu, mut bus) = program(
        SMALL,
        &[
            0x80, 0x21, 0xe1, 0xa8, 0x21, 0xe1, 0xb8, 0x21, 0xef, 0x90, 0x21, 0xe0,
        ],
    );
    cpu.state.regs.r[1] = 0xff7f;
    retire(&mut cpu, &mut bus);
    assert_eq!(cpu.registers().r[1], 0xff80);
    assert_eq!(cpu.registers().psw, IS | S | OV);
    retire(&mut cpu, &mut bus);
    assert_eq!(cpu.registers().psw, IS | OV);
    cpu.state.regs.r[1] = 0xffff;
    retire(&mut cpu, &mut bus);
    assert_eq!(cpu.registers().r[1], 0xffff);
    assert_eq!(cpu.registers().psw, IS | S);
    cpu.state.regs.psw |= CY;
    retire(&mut cpu, &mut bus);
    assert_eq!(cpu.registers().r[1], 0xff00);
    assert_eq!(cpu.registers().psw, IS | CY | Z);
}

#[test]
fn signed_shifts_and_word_bit_operations() {
    let (mut cpu, mut bus) = program(
        LARGE,
        &[
            0xbd, 0x24, 0xf4, 0xff, 0x97, 0x24, 0xe1, 0xb7, 0x24, 0xe1, 0x87, 0x24, 0xe1,
        ],
    );
    cpu.state.regs.r[4] = 0x8000_0001;
    retire(&mut cpu, &mut bus);
    assert_eq!(cpu.registers().r[4], 0xc000_0000);
    assert_eq!(cpu.registers().psw, IS | S | CY);
    retire(&mut cpu, &mut bus);
    assert_eq!(cpu.registers().r[4], 0xc000_0002);
    assert_eq!(cpu.registers().psw, IS | S | Z);
    retire(&mut cpu, &mut bus);
    assert_eq!(cpu.registers().psw, IS | S | CY);
    retire(&mut cpu, &mut bus);
    assert_eq!(cpu.registers().psw, IS | S | Z);
}

#[test]
fn field_index_counts_bits_and_insertion_preserves_neighbours() {
    let (mut cpu, mut bus) = program(
        SMALL,
        &[
            0x5d, 0x69, 0xc3, 0x61, 5, 0x62, // EXTBFZ
            0x5d, 0x38, 0xe5, 0xc3, 0x61, 5, // INSBFR
        ],
    );
    cpu.state.regs.r[1] = 0x200;
    cpu.state.regs.r[3] = 10;
    bus.put(0x201, &[0xdf, 0x01, 0x02, 0x03]);
    retire(&mut cpu, &mut bus);
    assert_eq!(cpu.registers().r[2], 23);
    retire(&mut cpu, &mut bus);
    assert_eq!(bus.word(0x201), 0x0302_0197);
}

#[test]
fn wide_product_division_and_doubleword_round_trip() {
    let (mut cpu, mut bus) = program(
        SMALL,
        &[
            0x96, 0x22, 0xe3, 0x3f, 0x02, 0x61, 0x3f, 0x24, 0x61, 0xb6, 0x24, 0xe4,
        ],
    );
    cpu.state.regs.r[1] = 0x201;
    cpu.state.regs.r[2] = u32::MAX;
    retire(&mut cpu, &mut bus);
    assert_eq!(&cpu.registers().r[2..4], &[0xffff_fffd, 2]);
    retire(&mut cpu, &mut bus);
    retire(&mut cpu, &mut bus);
    assert_eq!(&cpu.registers().r[4..6], &[0xffff_fffd, 2]);
    retire(&mut cpu, &mut bus);
    assert_eq!(&cpu.registers().r[4..6], &[0xbfff_ffff, 1]);
    // The quotient sets S even though the remainder is positive.
    assert_eq!(cpu.registers().psw, IS | S);
}

#[test]
fn zero_divisors_stop_without_changing_flags_or_writing_back() {
    for opcode in [
        0x50, 0x51, 0x52, 0x53, 0x54, 0x55, 0xa1, 0xa3, 0xa5, 0xa6, 0xb1, 0xb3, 0xb5, 0xb6,
    ] {
        let (mut cpu, mut bus) = program(SMALL, &[opcode, 0x80, 0xe0, 0x61]);
        cpu.state.regs.r[1] = 0x200;
        cpu.state.regs.psw |= CY | OV;
        bus.put(0x200, &[7, 6, 5, 4, 3, 2, 1, 0]);
        let before = *cpu.registers();
        let stopped = Step::Unsupported {
            opcode,
            format: 0x80,
        };
        assert_eq!(run(&mut cpu, &mut bus), stopped);
        assert_eq!(*cpu.registers(), before);
        assert!(bus.trace(Kind::Write).is_empty());
        assert!(bus.trace(Kind::Acknowledge).is_empty());
        assert!(restore(&cpu).pending().is_none());
    }
}

#[test]
fn nonzero_signed_division_and_remainder_keep_the_dividend_sign_for_remainder() {
    let (mut cpu, mut bus) = program(SMALL, &[0xa3, 0x21, 0xe3, 0x52, 0x22, 0xe3]);
    cpu.state.regs.r[1..3].fill(0x1234_fff9);
    retire(&mut cpu, &mut bus);
    assert_eq!(cpu.registers().r[1], 0x1234_fffe);
    assert_eq!(cpu.registers().psw, IS | S);
    retire(&mut cpu, &mut bus);
    assert_eq!(cpu.registers().r[2], 0x1234_ffff);
    assert_eq!(cpu.registers().psw, IS | S);
}

#[test]
fn psw2_is_readable_and_writable_at_privileged_register_fifteen() {
    let (mut cpu, mut bus) = program(
        LARGE,
        &[
            0x02, 0x22, 0xef, // STPR 15,r2
            0x12, 0x01, 0xef, // LDPR r1,15
            0x02, 0x23, 0xef, // STPR 15,r3
        ],
    );
    cpu.state.regs.r[1] = 0xf001;
    retire(&mut cpu, &mut bus);
    assert_eq!(cpu.registers().r[2], 0xf002);
    retire(&mut cpu, &mut bus);
    retire(&mut cpu, &mut bus);
    assert_eq!(cpu.registers().r[3], 0xf001);
}

#[test]
fn negative_float_conversion_respects_integer_rounding_control() {
    for (mode, expected) in [(0, -3_i32), (1, -3), (2, -2), (3, -2)] {
        let (mut cpu, mut bus) = program(LARGE, &[0x5f, 0x61, 0x61, 0x62]);
        cpu.state.regs.pr[8] |= mode;
        cpu.state.regs.r[1] = 0xc020_0000; // -2.5
        retire(&mut cpu, &mut bus);
        assert_eq!(cpu.registers().r[2], expected as u32);
        assert_eq!(cpu.registers().psw, IS | S);
    }
}

#[test]
fn unsupported_extended_forms_stop_before_operand_access() {
    for (opcode, format) in [(0x58, 1), (0x58, 28), (0x5a, 23), (0x5c, 16)] {
        let (mut cpu, mut bus) = program(LARGE, &[opcode, format]);
        assert_eq!(
            run(&mut cpu, &mut bus),
            Step::Unsupported { opcode, format }
        );
        assert_eq!(bus.accepted.len(), 2);
        assert_eq!(cpu.registers().pc, 0x100);
    }
}

#[test]
fn float_add_multiply_compare_and_integer_rounding_use_guest_bits() {
    let (mut cpu, mut bus) = program(
        LARGE,
        &[
            0x5c, 0x78, 0x61, 0x62, // 1.5 + 1
            0x5f, 0x61, 0x62, 0x63, // 2.5 rounds to 3
            0x5f, 0x60, 0x63, 0x64, // 3 to float
            0x5c, 0x7a, 0x64, 0x62, // 2.5 * 3
            0x5c, 0x60, 0x62, 0x64, // 3 < 7.5
        ],
    );
    cpu.state.regs.r[1] = 0x3f80_0000;
    cpu.state.regs.r[2] = 0x3fc0_0000;
    retire(&mut cpu, &mut bus);
    assert_eq!(cpu.registers().r[2], 0x4020_0000);
    retire(&mut cpu, &mut bus);
    assert_eq!(cpu.registers().r[3], 3);
    retire(&mut cpu, &mut bus);
    assert_eq!(cpu.registers().r[4], 0x4040_0000);
    retire(&mut cpu, &mut bus);
    assert_eq!(cpu.registers().r[2], 0x40f0_0000);
    retire(&mut cpu, &mut bus);
    assert_eq!(cpu.registers().psw, IS | S);
}

#[test]
fn register_length_string_fill_search_and_restore_after_every_strobe() {
    let (mut cpu, mut bus) = program(
        SMALL,
        &[
            0x58, 0x0a, 0x61, 0x83, 0x62, 5, // MOVCFU.B
            0x58, 0x18, 0x62, 5, 0xe7, // SCHCU.B
        ],
    );
    cpu.state.regs.r[1..4].copy_from_slice(&[0x201, 0x301, 3]);
    cpu.state.regs.r[26] = 7;
    bus.put(0x201, &[1, 2, 3]);
    let mut baseline = restore(&cpu);
    let mut other = bus.clone();
    retire(&mut baseline, &mut other);
    for _ in 0..14 {
        let result = cpu.step(&mut bus);
        cpu = restore(&cpu);
        if result == Step::Retired {
            break;
        }
    }
    assert_eq!(cpu.snapshot(), baseline.snapshot());
    assert_eq!(bus, other);
    assert_eq!(bus.word(0x301), 0x0703_0201);
    assert_eq!(bus.memory[&0x305], 7);
    assert_eq!(&cpu.registers().r[27..29], &[0x306, 0x204]);
    retire(&mut cpu, &mut bus);
    assert_eq!(&cpu.registers().r[27..29], &[3, 0x304]);
    assert_eq!(cpu.registers().psw & Z, 0);
}

#[test]
fn descending_halfword_move_handles_overlapping_ranges() {
    let (mut cpu, mut bus) = program(LARGE, &[0x5a, 9, 0x61, 3, 0x62, 3]);
    cpu.state.regs.r[1..3].copy_from_slice(&[0x201, 0x203]);
    bus.put(0x201, &[1, 2, 3, 4, 5, 6]);
    retire(&mut cpu, &mut bus);
    assert_eq!(bus.word(0x203), 0x0403_0201);
    assert_eq!(bus.word(0x205), 0x0605_0403);
}

#[test]
fn branch_loop_and_subroutine_links_are_relative_to_opcode_pc() {
    let (mut cpu, mut bus) = program(
        SMALL,
        &[
            0x65, 4, 0, 0, 0x48, 8, 0, 0xc6, 0xa1, 0xfd, 0xff, 0xcd, 0xca,
        ],
    );
    cpu.state.regs.r[1] = 2;
    for pc in [0x104, 0x10c, 0x107, 0x104, 0x10c, 0x107, 0x10b] {
        retire(&mut cpu, &mut bus);
        assert_eq!(cpu.registers().pc, pc);
    }
    assert_eq!(cpu.registers().r[1], 0);
    assert_eq!(cpu.registers().r[SP], 0x900);
}

#[test]
fn test_and_branch_does_not_decrement_on_either_path() {
    for (value, target) in [(0, 0xfe), (1, 0x104)] {
        let (mut cpu, mut bus) = program(SMALL, &[0xc7, 0xa1, 0xfe, 0xff]);
        cpu.state.regs.r[1] = value;
        retire(&mut cpu, &mut bus);
        assert_eq!(cpu.registers().pc, target);
        assert_eq!(cpu.registers().r[1], value);
    }
}

#[test]
fn setf_handles_all_conditions_for_signed_and_unsigned_order() {
    // Test against comparisons of the original bytes, independent of the PSW decoder.
    for (left, right) in [(0_u8, 0_u8), (0, 1), (128, 1), (127, 255), (1, 0)] {
        let signed_left = left as i8;
        let signed_right = right as i8;
        let (delta, overflow) = signed_left.overflowing_sub(signed_right);
        let positive = [
            overflow,
            left < right,
            left == right,
            left <= right,
            delta < 0,
            true,
            signed_left < signed_right,
            signed_left <= signed_right,
        ];
        for code in 0..16_u8 {
            let (mut cpu, mut bus) = program(LARGE, &[0xb8, 0x61, 0x62, 0x47, 0x23, 0xe0 | code]);
            cpu.state.regs.r[1] = u32::from(left);
            cpu.state.regs.r[2] = u32::from(right);
            retire(&mut cpu, &mut bus);
            let flags = cpu.registers().psw;
            retire(&mut cpu, &mut bus);
            let expected = positive[usize::from(code >> 1)] ^ (code & 1 != 0);
            assert_eq!(cpu.registers().r[3], u32::from(expected));
            assert_eq!(cpu.registers().psw, flags);
        }
    }
}

#[test]
fn call_prepare_dispose_and_ret_restore_frame_and_argument_pointer() {
    let (mut cpu, mut bus) = program(SMALL, &[0x49, 0x80, 0x61, 0x62]);
    cpu.state.regs.r[1..3].copy_from_slice(&[0x200, 0x300]);
    cpu.state.regs.r[AP] = 0x456;
    cpu.state.regs.r[FP] = 0x567;
    bus.put(0x200, &[0xde, 0xe8, 0xcc, 0xe2, 0xe4]);
    retire(&mut cpu, &mut bus);
    assert_eq!(bus.word(0x8fc), 0x456);
    assert_eq!(bus.word(0x8f8), 0x104);
    assert_eq!(cpu.registers().r[AP], 0x300);
    retire(&mut cpu, &mut bus);
    assert_eq!(cpu.registers().r[FP], 0x8f4);
    assert_eq!(cpu.registers().r[SP], 0x8ec);
    retire(&mut cpu, &mut bus);
    retire(&mut cpu, &mut bus);
    assert_eq!(cpu.registers().pc, 0x104);
    assert_eq!(&cpu.registers().r[AP..], &[0x456, 0x567, 0x904]);
}

#[test]
fn stack_mask_orders_registers_and_only_restores_low_psw() {
    let (mut cpu, mut bus) = program(SMALL, &[0xed, 0x64, 0xe5, 0x64]);
    cpu.state.regs.r[4] = 0x8000_0003;
    cpu.state.regs.r[..2].copy_from_slice(&[5, 6]);
    cpu.state.regs.psw |= S;
    retire(&mut cpu, &mut bus);
    assert_eq!(bus.word(0x8f4), 5);
    assert_eq!(bus.word(0x8f8), 6);
    cpu.state.regs.r[..2].fill(0);
    cpu.state.regs.psw = IS | IE;
    retire(&mut cpu, &mut bus);
    assert_eq!(&cpu.registers().r[..2], &[5, 6]);
    assert_eq!(cpu.registers().psw, IS | IE | S);
    assert_eq!(bus.trace(Kind::Read).last(), Some(&(0x8fc, 3, 0)));
    assert_eq!(cpu.registers().r[SP], 0x900);
}

#[test]
fn masked_interrupt_acknowledge_wait_banked_stack_and_retiu() {
    let (mut cpu, mut bus) = program(SMALL, &[0x13, 0x80, 0xf4, 0, 0, 4, 0, 0xf4, 0, 0, 4, 0]);
    cpu.state.regs.psw = 0x0200_0001;
    cpu.state.regs.pr[0] = 0x800;
    cpu.state.regs.pr[5] = 0x1abc;
    bus.source = 0x12;
    bus.put(0x1148, &0x300_u32.to_le_bytes());
    bus.put(0x300, &[0xea, 0xe0]);
    cpu.set_int(true);
    retire(&mut cpu, &mut bus);
    assert_eq!(cpu.registers().psw, 0x0204_0001);
    bus.wait = true;
    assert_eq!(cpu.step(&mut bus), Step::Wait);
    cpu.set_int(false);
    cpu = restore(&cpu);
    assert_eq!(cpu.pending().unwrap().kind, Kind::Acknowledge);
    assert_eq!(run(&mut cpu, &mut bus), Step::Exception { vector: 0x52 });
    assert_eq!(bus.trace(Kind::Acknowledge).len(), 1);
    assert_eq!(cpu.registers().pc, 0x300);
    assert_eq!(cpu.registers().psw, 0x9000_0001);
    assert_eq!(bus.word(0x7fc), 0x0204_0001);
    assert_eq!(bus.word(0x7f8), 0x10c);
    assert_eq!(cpu.registers().pr[3], 0x900);
    retire(&mut cpu, &mut bus);
    assert_eq!(cpu.registers().pc, 0x10c);
    assert_eq!(cpu.registers().psw, 0x0204_0001);
    assert_eq!(cpu.registers().r[SP], 0x900);
    assert_eq!(cpu.registers().pr[0], 0x800);
}

#[test]
fn software_trap_and_retis_skip_code_word() {
    let (mut cpu, mut bus) = program(LARGE, &[0xf8, 0xf4, 0xa3]);
    bus.put(0xcc, &0x200_u32.to_le_bytes());
    bus.put(0x200, &[0xfa, 0xe4]);
    assert_eq!(run(&mut cpu, &mut bus), Step::Exception { vector: 51 });
    assert_eq!(bus.word(0x8fc), 0x3300_0004);
    assert_eq!(bus.word(0x8f8), IS);
    assert_eq!(bus.word(0x8f4), 0x103);
    retire(&mut cpu, &mut bus);
    assert_eq!(cpu.registers().pc, 0x103);
    assert_eq!(cpu.registers().r[SP], 0x900);
}

#[test]
fn nmi_wakes_halt_only_on_edges_and_precedes_int() {
    let (mut cpu, mut bus) = program(LARGE, &[0, 0xcd]);
    cpu.state.regs.psw |= IE;
    bus.put(8, &0x200_u32.to_le_bytes());
    bus.put(0x200, &[0xea, 0xe0]);
    retire(&mut cpu, &mut bus);
    assert_eq!(run(&mut cpu, &mut bus), Step::Halted);
    cpu.set_nmi(true);
    cpu.set_int(true);
    assert_eq!(run(&mut cpu, &mut bus), Step::Exception { vector: 2 });
    assert!(bus.trace(Kind::Acknowledge).is_empty());
    cpu.set_int(false);
    cpu.set_nmi(true);
    retire(&mut cpu, &mut bus);
    retire(&mut cpu, &mut bus);
    assert_eq!(cpu.registers().pc, 0x102);
    cpu.set_nmi(false);
    cpu.set_nmi(true);
    assert_eq!(run(&mut cpu, &mut bus), Step::Exception { vector: 2 });
}

#[test]
fn unsupported_instruction_stops_and_reset_discards_pending_strobe() {
    let (mut cpu, mut bus) = program(SMALL, &[0x06]);
    assert_eq!(
        run(&mut cpu, &mut bus),
        Step::Unsupported {
            opcode: 6,
            format: 0
        }
    );
    assert!(cpu.pending().is_none());
    assert_eq!(cpu.registers().pc, 0x100);
    cpu.reset();
    bus.wait = true;
    assert_eq!(cpu.step(&mut bus), Step::Wait);
    cpu.reset();
    assert_eq!(cpu.snapshot(), V60::new(SMALL).snapshot());
}

#[test]
fn invalid_transfer_and_wrong_package_rejected_before_restore() {
    let (mut cpu, mut bus) = program(SMALL, &[0x2d, 0x21, 0x62]);
    bus.wait = true;
    assert_eq!(cpu.step(&mut bus), Step::Wait);
    let mut state = cpu.snapshot();
    assert_eq!(
        V60::validate(&state, &Variant::Upd70616),
        Err(StateError::Identity)
    );
    state.flight.bus.done = state.flight.bus.bytes;
    assert_eq!(
        V60::validate(&state, &SMALL),
        Err(StateError::InvalidScalar)
    );
    state = cpu.snapshot();
    state.flight.phase = Phase::PopMask;
    assert_eq!(
        V60::validate(&state, &SMALL),
        Err(StateError::InvalidScalar)
    );
}

#[test]
fn standalone_layout_matches_shared_lock() {
    file::assert_locked_layout(V60::CHUNK, V60::VERSION, file::layout::<State>());
}
