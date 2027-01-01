// SPDX-License-Identifier: MPL-2.0
//! Original short programs. Only the MCU and synthetic bus inputs are present.

use crate::Variant::{Hd6801V0P, Mc6801U4, Mc6803};
use crate::alu::{C, H, I, N, V, Z};
use crate::{Execution, Inputs, M6801, Phase, Registers, Rom, Signals, Target, Variant};

const PARTS: [Variant; 2] = [Mc6801U4, Hd6801V0P];

struct Rig {
    chip: M6801,
    rom: Rom,
    input: Inputs,
}

impl Rig {
    fn new(part: Variant, code: &[u8]) -> Self {
        let mut rom = [1; 4096];
        rom[..code.len()].copy_from_slice(code);
        for offset in (0xff0_usize..=0xffe).step_by(2) {
            rom[offset] = 0xf0;
            rom[offset + 1] = offset.to_le_bytes()[0] & 0x7f;
        }
        rom[0xfff] = 0;
        let mut rig = Self {
            chip: M6801::new(part),
            rom,
            input: Inputs::default(),
        };
        rig.trace(&[(0xfffe, None), (0xffff, None)]);
        assert_eq!(rig.chip.execution(), Execution::Fetch);
        assert_eq!(rig.regs().pc, 0xf000);
        rig
    }

    fn regs(&self) -> Registers {
        self.chip.registers()
    }

    fn peek(&self, address: u16) -> u8 {
        self.chip.peek(address, &self.rom, self.input)
    }

    fn phase(&mut self) {
        self.chip.clock(&self.rom, self.input);
    }

    fn cycle(&mut self) -> Signals {
        let intent = self.chip.signals();
        for phase in [
            Phase::Address,
            Phase::Turnaround,
            Phase::Data,
            Phase::Sample,
        ] {
            let bus = self.chip.signals();
            assert_eq!(bus.phase, phase);
            assert_eq!((bus.address, bus.write), (intent.address, intent.write));
            self.phase();
        }
        intent
    }

    fn run(&mut self, cycles: usize) {
        for _ in 0..cycles {
            self.cycle();
        }
    }

    fn trace(&mut self, expected: &[(u16, Option<u8>)]) {
        for &pair in expected {
            let bus = self.cycle();
            assert_eq!((bus.address, bus.write), pair);
        }
    }

    fn instruction(&mut self) -> usize {
        assert_eq!(self.chip.execution(), Execution::Fetch);
        for length in 1..=12 {
            self.cycle();
            if matches!(self.chip.execution(), Execution::Fetch | Execution::Waiting) {
                return length;
            }
        }
        panic!("no instruction boundary at {:?}", self.regs());
    }

    fn instructions(&mut self, count: usize) {
        for _ in 0..count {
            self.instruction();
        }
    }
}

#[test]
fn every_encoding_has_the_documented_duration_and_write_count() {
    // Independent timing oracle by opcode row, [1] Tables 8 and 13.
    // 0 is unassigned, 1 is the address-line test, A and C are ten and twelve.
    let rows = [
        b"0200332233222222",
        b"2200002202020000",
        b"3333333333333333",
        b"33443333553A4A9C",
        b"2002202222202212",
        b"2002202222202212",
        b"6006606666606636",
        b"6006606666606636",
        b"2224222022224630",
        b"3335333333335544",
        b"4446444444446655",
        b"4446444444446655",
        b"2224222022223030",
        b"3335333333334444",
        b"4446444444445555",
        b"4446444444445555",
    ];
    for part in PARTS {
        let mut valid = 0;
        for op in 0..=u8::MAX {
            let cell = rows[usize::from(op >> 4)][usize::from(op & 15)];
            let count = match cell {
                b'A' => 10,
                b'C' => 12,
                _ => cell - b'0',
            };
            let mut r = Rig::new(part, &[op, 0x80, 0x80]);
            r.cycle();
            if count == 0 {
                assert_eq!(r.chip.execution(), Execution::Unassigned(op));
                continue;
            }
            if count == 1 {
                assert_eq!(r.chip.execution(), Execution::AddressTest);
                continue;
            }
            let mut writes = 0;
            for n in 1..count {
                assert_ne!(r.chip.execution(), Execution::Fetch, "{op:02x} cycle {n}");
                writes += u8::from(r.cycle().write.is_some());
            }
            let expected = match op {
                0x3e | 0x3f => 7,
                0x3c | 0x8d | 0x9d | 0xad | 0xbd | 0x9f | 0xaf | 0xbf | 0xdd | 0xdf | 0xed
                | 0xef | 0xfd | 0xff => 2,
                0x36 | 0x37 | 0x97 | 0xa7 | 0xb7 | 0xd7 | 0xe7 | 0xf7 => 1,
                0x60..=0x7f if !matches!(op & 15, 13 | 14) => 1,
                _ => 0,
            };
            assert_eq!(writes, expected, "opcode {op:02x}");
            assert!(
                matches!(r.chip.execution(), Execution::Fetch | Execution::Waiting),
                "{op:02x}"
            );
            valid += 1;
        }
        assert_eq!(valid, 220);
    }
}

// Unused RAM control bits reading high are single-source (MAME), spec note 7.
#[test]
fn power_on_and_reset_qualify_mode_before_vectoring() {
    for part in PARTS {
        let mut r = Rig::new(part, &[0x86, 0xad, 0x97, 0x80, 0x97, 0x14, 0x97, 0]);
        assert_eq!(r.regs().cc, 0xd0);
        assert_eq!(r.peek(3), 0xdf);
        assert_eq!(r.peek(8), 0);
        assert_eq!(r.peek(0x11), 0x20);
        assert_eq!(r.peek(0x14), 0x7f);
        assert_eq!(r.peek(0x80), 0);
        r.instructions(4);
        assert_eq!(r.peek(0x14), 0xbf);
        assert_eq!(r.chip.target(0x80), Target::External);
        r.phase();
        let before = r.chip.clone();
        assert!(!r.chip.reset(7));
        assert_eq!(r.chip, before);
        assert!(r.chip.reset(0xfe));
        assert_eq!(r.chip.counter(), 0);
        assert_eq!(r.chip.signals().p1.mask, 0);
        assert_eq!(r.peek(0x14), 0xff);
        assert_eq!(r.peek(0x80), 0xad);
        r.trace(&[(0xfffe, None), (0xffff, None)]);
        assert_eq!(r.regs().pc, 0xf000);
    }
}

#[test]
fn only_selected_ram_and_registers_are_internal() {
    for part in PARTS {
        let mut r = Rig::new(
            part,
            &[0x86, 0x33, 0x97, 0x40, 0x97, 0xff, 0xb7, 0xff, 0xff],
        );
        r.instructions(4);
        for addr in [4, 6, 15, 0x20, 0x3f, 0x100, 0xefff] {
            assert_eq!(r.chip.target(addr), Target::External);
        }
        for addr in [0x40, 0x7f] {
            let expected = if part == Mc6801U4 {
                Target::Ram
            } else {
                Target::External
            };
            assert_eq!(r.chip.target(addr), expected);
        }
        assert_eq!(r.peek(0x40), if part == Mc6801U4 { 0x33 } else { 0xff });
        assert_eq!(r.peek(0xff), 0x33);
        assert_eq!(r.chip.target(0x80), Target::Ram);
        assert_eq!(r.chip.target(0xf000), Target::Rom);
        assert_eq!(r.peek(0xffff), 0);
        assert_eq!(r.peek(0x17), if part == Mc6801U4 { 0x20 } else { 0xff });
    }
}

#[test]
fn address_strobe_turnaround_and_sample_are_distinct() {
    let mut r = Rig::new(
        Mc6801U4,
        &[0x86, 0x3f, 0x97, 5, 0xb7, 0x12, 0x34, 0xb6, 0x12, 0x34],
    );
    assert_eq!(r.chip.signals().external_address(0xff), 0xff00);
    r.instructions(2);
    r.run(3);
    let s = r.chip.signals();
    assert_eq!(s.target, Target::External);
    assert_eq!(s.address, 0x1234);
    assert_eq!(s.external_address(0xff), 0xd234);
    assert_eq!(s.external_address(0), 0x1234);
    assert_eq!(s.p3, Some(0x34));
    r.phase();
    assert_eq!(r.chip.signals().p3, None);
    r.phase();
    assert_eq!(r.chip.signals().p3, Some(0x3f));
    r.phase();
    assert_eq!(r.chip.signals().p3, Some(0x3f));
    r.phase();
    r.run(3);
    r.phase();
    r.phase();
    assert_eq!(r.chip.signals().p3, None);
    r.phase();
    r.input.p3 = 0x5a;
    r.phase();
    assert_eq!(r.regs().a, 0x5a);
}

#[test]
fn direct_extended_and_unsigned_indexed_operands_visit_the_right_bytes() {
    let mut r = Rig::new(
        Hd6801V0P,
        &[
            0xce, 0xff, 0xf0, 0xcc, 0x12, 0x34, 0xed, 0x90, 0xdc, 0x80, 0x7c, 0, 0x81, 0x6d, 0x91,
        ],
    );
    r.instructions(2);
    r.trace(&[
        (0xf006, None),
        (0xf007, None),
        (0xffff, None),
        (0x80, Some(0x12)),
        (0x81, Some(0x34)),
    ]);
    r.trace(&[(0xf008, None), (0xf009, None), (0x80, None), (0x81, None)]);
    assert_eq!(r.regs().d(), 0x1234);
    r.trace(&[
        (0xf00a, None),
        (0xf00b, None),
        (0xf00c, None),
        (0x81, None),
        (0xffff, None),
        (0x81, Some(0x35)),
    ]);
    r.trace(&[
        (0xf00d, None),
        (0xf00e, None),
        (0xffff, None),
        (0x81, None),
        (0xffff, None),
        (0xffff, None),
    ]);
    assert_eq!(r.peek(0x81), 0x35);
    assert_eq!(r.regs().x, 0xfff0);
}

#[test]
fn word_access_wraps_across_the_end_of_address_space() {
    let mut r = Rig::new(
        Mc6801U4,
        &[0xcc, 0xaa, 0x55, 0xfd, 0xff, 0xff, 0xfc, 0xff, 0xff],
    );
    r.instructions(2);
    assert_eq!(r.chip.signals().p1.mask, 0x55);
    r.instruction();
    assert_eq!(r.regs().d(), 0x00ff);
}

#[test]
fn test_opcodes_walk_addresses_until_reset_and_unknowns_stop() {
    for part in PARTS {
        for op in [0x4e, 0x5e] {
            let mut r = Rig::new(part, &[op, 0x3f, 0x00]);
            r.cycle();
            r.input.nmi_low = true;
            for pc in 0xf001..=0xf020 {
                assert_eq!(r.cycle().address, pc);
                assert_eq!(r.chip.execution(), Execution::AddressTest);
            }
            assert!(r.chip.reset(6));
            assert_eq!(r.chip.execution(), Execution::Vector(0xfffe));
        }
        let mut r = Rig::new(part, &[0x00]);
        r.run(4);
        assert_eq!(r.chip.execution(), Execution::Unassigned(0));
        assert_eq!(r.regs().pc, 0xf001);
    }
}

#[test]
fn adc_and_sbc_flags_cover_every_input_pair_and_carry() {
    let mut regs = M6801::new(Mc6801U4).registers();
    for a in 0..=u8::MAX {
        for b in 0..=u8::MAX {
            for carry in 0..=1 {
                let left = i16::from(i8::from_ne_bytes([a]));
                let right = i16::from(i8::from_ne_bytes([b])) + i16::from(carry);
                for op in [0x89, 0x82] {
                    regs.cc = 0xd0 | carry;
                    regs.a = a;
                    regs.byte(op, b);
                    let signed = if op == 0x89 {
                        left + right
                    } else {
                        left - right
                    };
                    let unsigned = if op == 0x89 {
                        i16::from(a) + i16::from(b) + i16::from(carry)
                    } else {
                        i16::from(a) - i16::from(b) - i16::from(carry)
                    };
                    let result = signed.to_le_bytes()[0];
                    let mut flags = 0xd0;
                    if result >= 128 {
                        flags |= N;
                    }
                    if result == 0 {
                        flags |= Z;
                    }
                    if i8::try_from(signed).is_err() {
                        flags |= V;
                    }
                    if u8::try_from(unsigned).is_err() {
                        flags |= C;
                    }
                    if op == 0x89 && (a & 15) + (b & 15) + carry >= 16 {
                        flags |= H;
                    }
                    assert_eq!(
                        (regs.a, regs.cc),
                        (result, flags),
                        "{op:x} {a:x} {b:x} {carry}"
                    );
                }
            }
        }
    }
}

#[test]
fn decimal_adjust_preserves_all_valid_packed_additions() {
    let packed = |n: u8| (n / 10) << 4 | (n % 10);
    let mut regs = M6801::new(Hd6801V0P).registers();
    for a in 0..100 {
        for b in 0..100 {
            for carry in 0..=1 {
                regs.a = packed(a);
                regs.set(C, carry != 0);
                regs.byte(0x89, packed(b));
                regs.inherent(0x19);
                let expected = a + b + carry;
                assert_eq!(regs.a, packed(expected % 100));
                assert_eq!(regs.cc & C != 0, expected >= 100);
            }
        }
    }
}

#[test]
fn unary_flags_cover_sign_transitions_and_carry_preservation() {
    for (op, input, result, flags) in [
        (0x40, 0x80, 0x80, N | V | C),
        (0x43, 0xff, 0, Z | C),
        (0x44, 1, 0, Z | V | C),
        (0x46, 1, 0x80, N | C),
        (0x47, 0x80, 0xc0, N | V),
        (0x48, 0xc0, 0x80, N | C),
        (0x49, 0x80, 1, V | C),
        (0x4a, 0x80, 0x7f, V | C),
        (0x4c, 0x7f, 0x80, N | V | C),
        (0x4d, 0x80, 0x80, N),
        (0x4f, 0xff, 0, Z),
    ] {
        let mut r = Rig::new(Mc6801U4, &[0x86, input, 0x0d, op]);
        r.instructions(3);
        assert_eq!(
            (r.regs().a, r.regs().cc),
            (result, 0xd0 | flags),
            "{op:02x}"
        );
    }
}

#[test]
fn double_accumulator_index_comparison_and_multiply_flags() {
    let mut r = Rig::new(
        Hd6801V0P,
        &[
            0xcc, 0x7f, 0xff, 0xc3, 0, 1, 0x83, 0, 1, 0x05, 0x04, 0xce, 0, 1, 0x8c, 0, 2, 0xcc,
            0x10, 0x18, 0x3d, 0x3a,
        ],
    );
    r.instructions(2);
    assert_eq!((r.regs().d(), r.regs().cc), (0x8000, 0xd0 | N | V));
    r.instruction();
    assert_eq!((r.regs().d(), r.regs().cc), (0x7fff, 0xd0 | V));
    r.instruction();
    assert_eq!((r.regs().d(), r.regs().cc), (0xfffe, 0xd0 | N | V));
    r.instruction();
    assert_eq!((r.regs().d(), r.regs().cc), (0x7fff, 0xd0));
    r.instructions(2);
    assert_eq!((r.regs().x, r.regs().cc), (1, 0xd0 | N | C));
    r.instructions(2);
    assert_eq!((r.regs().d(), r.regs().cc), (0x180, 0xd0 | C));
    r.instruction();
    assert_eq!(r.regs().x, 0x81);
}

#[test]
fn each_relative_condition_uses_the_right_flags_and_signed_base() {
    for flags in 0..16 {
        let carry = flags & C != 0;
        let zero = flags & Z != 0;
        let negative = flags & N != 0;
        let overflow = flags & V != 0;
        let less = negative != overflow;
        let conditions = [
            true,
            false,
            !(carry || zero),
            carry || zero,
            !carry,
            carry,
            !zero,
            zero,
            !overflow,
            overflow,
            !negative,
            negative,
            !less,
            less,
            !less && !zero,
            less || zero,
        ];
        for (op, taken) in (0x20..=0x2f).zip(conditions) {
            let mut r = Rig::new(Mc6801U4, &[0x86, flags, 6, op, 0xfb]);
            r.instructions(3);
            assert_eq!(r.regs().pc, if taken { 0xf000 } else { 0xf005 });
            assert_eq!(r.regs().cc, flags | 0xc0);
        }
    }
}

#[test]
fn calls_read_the_target_then_stack_low_byte_first_and_rts_pulls_high() {
    for (code, target, count) in [
        ([0x8d, 0x10, 1], 0xf018, 6),
        ([0x9d, 0x80, 1], 0x0080, 5),
        ([0xad, 0x10, 1], 0xf020, 6),
        ([0xbd, 0xf0, 0x30], 0xf030, 6),
    ] {
        let mut r = Rig::new(Mc6801U4, &[0x8e, 0, 0xff, 0xce, 0xf0, 0x10]);
        r.rom[6..9].copy_from_slice(&code);
        let ret = if code[0] == 0xbd { 9 } else { 8 };
        r.instructions(2);
        r.run(count - 3);
        r.trace(&[(target, None), (0xff, Some(ret)), (0xfe, Some(0xf0))]);
        assert_eq!(r.regs().pc, target);
        if target >= 0xf000 {
            r.rom[usize::from(target - 0xf000)] = 0x39;
            r.trace(&[
                (target, None),
                (target + 1, None),
                (0xfd, None),
                (0xfe, None),
                (0xff, None),
            ]);
            assert_eq!(r.regs().pc, 0xf000 + u16::from(ret));
            assert_eq!(r.regs().sp, 0xff);
        }
    }
}

#[test]
fn swi_and_rti_round_trip_the_machine_frame() {
    let mut r = Rig::new(
        Mc6801U4,
        &[
            0x8e, 0, 0xff, 0xce, 0xab, 0xcd, 0xcc, 0x12, 0x34, 0x0e, 0x3f,
        ],
    );
    r.instructions(4);
    let cc = r.regs().cc;
    assert_eq!(cc & I, 0);
    r.trace(&[
        (0xf00a, None),
        (0xf00b, None),
        (0xff, Some(0x0b)),
        (0xfe, Some(0xf0)),
        (0xfd, Some(0xcd)),
        (0xfc, Some(0xab)),
        (0xfb, Some(0x12)),
        (0xfa, Some(0x34)),
        (0xf9, Some(cc)),
        (0xf8, None),
        (0xfffa, None),
        (0xfffb, None),
    ]);
    assert_eq!(r.regs().pc, 0xf07a);
    assert_ne!(r.regs().cc & I, 0);
    r.rom[0x7a..0x80].copy_from_slice(&[0x4f, 0x5f, 0xce, 0, 0, 0x3b]);
    r.instructions(4);
    assert_eq!(
        r.regs(),
        Registers {
            a: 0x12,
            b: 0x34,
            pc: 0xf00b,
            x: 0xabcd,
            sp: 0xff,
            cc
        }
    );
}

#[test]
fn held_nmi_does_not_create_an_edge_across_warm_reset() {
    for part in PARTS {
        let mut r = Rig::new(part, &[0x8e, 0, 0xff, 1, 1]);
        r.input.nmi_low = true;
        r.cycle();
        assert!(r.chip.reset(6));
        r.run(5);
        assert_eq!(r.chip.execution(), Execution::Fetch);
        r.input.nmi_low = false;
        r.cycle();
        r.input.nmi_low = true;
        r.cycle();
        assert_eq!(r.chip.execution(), Execution::Vector(0xfffc));
    }
}

#[test]
fn tap_inhibits_one_irq_decision_and_txs_arms_the_u4_nmi() {
    let mut r = Rig::new(Mc6801U4, &[0x86, 0, 0x06, 1]);
    r.input.irq1_low = true;
    r.instructions(2);
    assert_eq!(r.regs().cc, 0xc0);
    r.run(2);
    assert_eq!(r.chip.execution(), Execution::Vector(0xfff8));

    let mut r = Rig::new(Mc6801U4, &[0xce, 1, 0, 0x35]);
    r.input.nmi_low = true;
    r.instruction();
    r.run(3);
    assert_eq!(r.regs().sp, 0xff);
    assert_eq!(r.chip.execution(), Execution::Vector(0xfffc));
}

#[test]
fn hitachi_p20_capture_senses_external_low_even_when_driving_high() {
    for part in PARTS {
        let mut r = Rig::new(part, &[0x86, 1, 0x97, 3, 0x97, 1, 1]);
        r.instructions(3);
        r.input.p2 &= !1;
        assert_eq!(r.peek(3) & 1, 1);
        r.cycle();
        assert_eq!(r.peek(8) & 0x80, 0);
        r.cycle();
        assert_eq!(r.peek(8) & 0x80 != 0, part == Hd6801V0P);
    }
}

#[test]
fn only_the_u4_can_release_p21_from_compare_output() {
    for part in PARTS {
        let mut r = Rig::new(part, &[0x86, 2, 0x97, 3, 0x97, 1, 0x4f, 0x97, 0x17]);
        r.instructions(3);
        assert_eq!(r.chip.signals().p2.mask, 2);
        assert_eq!(r.peek(3) & 2, 0);
        r.instructions(2);
        assert_eq!(r.peek(3) & 2 != 0, part == Mc6801U4);
    }
}

#[test]
fn u4_holds_an_early_nmi_until_a_stack_load() {
    for part in PARTS {
        let mut r = Rig::new(part, &[1, 0x8e, 0, 0xff, 1]);
        r.input.nmi_low = true;
        r.run(2);
        if part == Mc6801U4 {
            assert_eq!(r.chip.execution(), Execution::Fetch);
            r.run(3);
        }
        assert_eq!(r.chip.execution(), Execution::Vector(0xfffc));
        let pc = r.regs().pc;
        r.trace(&[(pc, None), (pc, None)]);
        r.run(10);
        assert_eq!(r.regs().pc, 0xf07c);
        r.run(2);
        assert_eq!(r.chip.execution(), Execution::Fetch);
    }
}

#[test]
fn irq_is_level_sensitive_and_cli_defers_one_boundary() {
    let mut r = Rig::new(Mc6801U4, &[0x8e, 0, 0xff, 0x0e, 0x3d, 1]);
    r.input.irq1_low = true;
    r.instructions(2);
    r.run(9);
    r.input.irq1_low = false;
    r.cycle();
    assert_eq!(r.chip.execution(), Execution::Fetch);
    r.input.irq1_low = true;
    r.run(2);
    assert_eq!(r.chip.execution(), Execution::Vector(0xfff8));
    r.run(12);
    assert_eq!(r.regs().pc, 0xf078);
    assert_eq!(r.regs().sp, 0xf8);
}

#[test]
fn wai_reads_the_free_location_and_wakes_without_restacking() {
    let mut r = Rig::new(Hd6801V0P, &[0x8e, 0, 0xff, 0x0e, 0x3e]);
    r.instructions(3);
    assert_eq!(r.chip.execution(), Execution::Waiting);
    r.trace(&[(0xf8, None), (0xf8, None)]);
    r.input.irq1_low = true;
    r.trace(&[(0xf8, None), (0xf8, None), (0xfff8, None), (0xfff9, None)]);
    assert_eq!(r.regs().sp, 0xf8);
    assert_eq!(r.regs().pc, 0xf078);
    r.input.irq1_low = false;
    r.rom[0x78] = 0x3b;
    r.instruction();
    assert_eq!((r.regs().pc, r.regs().sp), (0xf005, 0xff));
}

#[test]
fn resume_at_every_phase_repeats_the_same_transfer_and_result() {
    let mut r = Rig::new(
        Mc6801U4,
        &[0x8e, 0, 0xff, 0x86, 0xff, 0x97, 5, 0x7c, 0x10, 0, 0x3f],
    );
    for _ in 0..104 {
        let mut copy = r.chip.clone();
        let before = r.chip.clone();
        let _ = r.peek(8);
        let _ = r.peek(0x11);
        assert_eq!(r.chip, before);
        r.phase();
        copy.clock(&r.rom, r.input);
        assert_eq!(r.chip, copy);
    }
}

#[test]
fn port_readback_combines_drivers_and_inputs_and_keeps_mode_bits() {
    for part in PARTS {
        let mut r = Rig::new(
            part,
            &[
                0x86, 0x55, 0x97, 2, 0x97, 3, 0x86, 0x0f, 0x97, 0, 0x97, 1, 0x96, 2, 0xd6, 3,
            ],
        );
        r.input.p1 = 0xa0;
        r.input.p2 = 0x10;
        r.instructions(8);
        assert_eq!(r.regs().d(), 0xa5d5);
        assert_eq!(r.chip.signals().p1.mask, 0x0f);
        assert_eq!(r.chip.signals().p2.mask, 0x0f);
    }
}

#[test]
fn counter_preset_is_hitachi_only_and_the_alternate_read_is_passive() {
    for part in PARTS {
        let mut r = Rig::new(part, &[0x97, 9, 1, 1, 1, 1, 0x96, 8, 0xdc, 0x15, 0xdc, 9]);
        r.instruction();
        assert_eq!(r.chip.counter(), if part == Mc6801U4 { 5 } else { 0xfff8 });
        r.instructions(4);
        if part == Hd6801V0P {
            assert_eq!(r.chip.counter(), 0);
            assert_eq!(r.peek(8), 0x60);
            r.instructions(2);
            assert_eq!(r.regs().d(), 0xffff);
            assert_eq!(r.peek(8), 0x60);
            r.instruction();
            assert_eq!(r.peek(8), 0x40);
        } else {
            assert_eq!(r.peek(8), 0);
            r.instructions(2);
            assert_eq!(r.regs().d(), 18);
        }
    }
}

#[test]
fn timer_interrupt_wakes_wait_even_with_no_external_irq() {
    let mut r = Rig::new(
        Mc6801U4,
        &[
            0x8e, 0, 0xff, 0xcc, 0, 40, 0xdd, 11, 0x86, 8, 0x97, 8, 0x0e, 0x3e,
        ],
    );
    r.instructions(7);
    assert_eq!(r.chip.execution(), Execution::Waiting);
    while r.chip.counter() < 40 {
        r.cycle();
    }
    r.cycle();
    assert_eq!(r.chip.execution(), Execution::Vector(0xfff4));
    r.run(3);
    assert_eq!((r.regs().pc, r.regs().sp), (0xf074, 0xf8));
}

#[test]
fn simultaneous_irq1_precedes_serial_and_nmi_precedes_both() {
    for (irq, nmi, vector) in [
        (false, false, 0xfff0),
        (true, false, 0xfff8),
        (true, true, 0xfffc),
    ] {
        let mut r = Rig::new(Mc6801U4, &[0x8e, 0, 0xff, 0x86, 4, 0x97, 0x11, 0x0e, 1]);
        r.instructions(4);
        r.input.irq1_low = irq;
        r.input.nmi_low = nmi;
        r.run(2);
        assert_eq!(r.chip.execution(), Execution::Vector(vector));
    }
}

#[test]
fn port_one_self_capture_is_only_present_on_the_u4() {
    for part in PARTS {
        let mut r = Rig::new(part, &[0x86, 1, 0x97, 0, 1, 0x96, 0x19, 0xdc, 0x1e]);
        r.instructions(2);
        r.cycle();
        if part == Mc6801U4 {
            assert_eq!(r.peek(0x19), 3);
            r.cycle();
            assert_eq!(r.peek(0x19), 0x83);
            r.instructions(2);
            assert_eq!(r.regs().d(), 9);
            assert_eq!(r.peek(0x19), 3);
        } else {
            r.cycle();
            r.instructions(2);
            assert_eq!(r.regs().d(), 0xffff);
            assert_eq!(r.peek(8), 0);
        }
    }
}

#[test]
fn serial_pin_ownership_respects_the_part_on_release() {
    for part in PARTS {
        let mut r = Rig::new(
            part,
            &[
                0x86, 8, 0x97, 1, 0x97, 0x10, 0x86, 10, 0x97, 0x11, 0x4f, 0x97, 0x11, 0x97, 0x10,
            ],
        );
        r.instructions(5);
        assert_eq!(r.chip.signals().p2.mask, 0x14);
        r.instructions(3);
        assert_eq!(
            r.chip.signals().p2.mask,
            if part == Mc6801U4 { 0x14 } else { 8 }
        );
    }
}

#[test]
fn a_late_nmi_redirects_irq_entry_without_another_stack_frame() {
    let mut r = Rig::new(Mc6801U4, &[0x8e, 0, 0xff, 0x0e, 1]);
    r.instructions(2);
    r.input.irq1_low = true;
    r.run(2);
    assert_eq!(r.chip.execution(), Execution::Vector(0xfff8));
    r.run(6);
    r.input.nmi_low = true;
    r.run(4);
    r.trace(&[(0xfffc, None), (0xfffd, None)]);
    assert_eq!(r.regs().pc, 0xf07c);
    assert_eq!(r.regs().sp, 0xf8);
}

#[test]
fn push_pull_and_stack_transfers_use_the_next_free_byte() {
    let mut r = Rig::new(
        Hd6801V0P,
        &[
            0x8e, 0, 0xff, 0xce, 0x12, 0x34, 0xcc, 0x56, 0x78, 0x36, 0x37, 0x3c, 0x30, 0x4f, 0x5f,
            0x38, 0x33, 0x32, 0x34, 0x31, 0x35,
        ],
    );
    r.instructions(7);
    assert_eq!((r.regs().sp, r.regs().x), (0xfb, 0xfc));
    assert_eq!(
        [r.peek(0xff), r.peek(0xfe), r.peek(0xfd), r.peek(0xfc)],
        [0x56, 0x78, 0x34, 0x12]
    );
    r.instructions(5);
    assert_eq!(
        (r.regs().d(), r.regs().x, r.regs().sp),
        (0x5678, 0x1234, 0xff)
    );
    r.instruction();
    assert_eq!(r.regs().sp, 0xfe);
    r.instruction();
    assert_eq!(r.regs().sp, 0xff);
    r.instruction();
    assert_eq!(r.regs().sp, 0x1233);
}

#[test]
fn byte_operations_agree_across_accumulators_and_addressing_modes() {
    // Start with 35, operand 13, carry set. BIT and CMP preserve the destination.
    for (kind, result, flags) in [
        (0, 0x22, 0),
        (1, 0x35, 0),
        (2, 0x21, 0),
        (4, 0x11, C),
        (5, 0x35, C),
        (6, 0x13, C),
        (8, 0x26, C),
        (9, 0x49, 0),
        (10, 0x37, C),
        (11, 0x48, 0),
    ] {
        for bank in [0x80, 0xc0] {
            for (mode, first, second) in [
                (0, 0x13, 0),
                (0x10, 0x80, 0),
                (0x20, 0x10, 0),
                (0x30, 0, 0x80),
            ] {
                let op = bank | mode | kind;
                let mut r = Rig::new(
                    Mc6801U4,
                    &[
                        0x86, 0x13, 0x97, 0x80, 0xce, 0, 0x70, 0xcc, 0x35, 0x35, 0x0d, op, first,
                        second,
                    ],
                );
                r.instructions(6);
                let actual = if bank == 0x80 { r.regs().a } else { r.regs().b };
                assert_eq!((actual, r.regs().cc), (result, 0xd0 | flags), "{op:02x}");
            }
        }
    }
}

/// Feed a part without mask ROM from a program at F000.
fn external(chip: &M6801, rom: &Rom, input: Inputs) -> Inputs {
    let (address, _, target) = chip.bus();
    let p3 = if target == Target::External && address >= 0xf000 {
        rom[usize::from(address & 0xfff)]
    } else {
        0xff
    };
    Inputs { p3, ..input }
}

#[test]
fn the_6803_has_an_external_program_and_reads_mode_two() {
    let chip = M6801::new(Mc6803);
    for address in [4, 5, 6, 7, 15, 0x20, 0x7f, 0x100, 0xf000, 0xffff] {
        assert_eq!(chip.target(address), Target::External, "{address:04x}");
    }
    assert_eq!(chip.target(0x80), Target::Ram);
    assert_eq!(chip.target(0), Target::Registers);
    let signals = chip.signals();
    assert_eq!((signals.p4.mask, signals.p4.value), (0xff, 0xff));
    assert_eq!(signals.address, 0xfffe);
    let input = Inputs {
        p2: 0,
        ..Inputs::default()
    };
    assert_eq!(chip.peek(3, &[0; 4096], input), 0x40);
    let mut chip = chip;
    assert!(!chip.reset(6));
    assert!(chip.reset(2));
    assert!(M6801::from_snapshot(Mc6803, &chip.snapshot()).is_ok());
    assert!(M6801::from_snapshot(Hd6801V0P, &chip.snapshot()).is_err());
}

#[test]
fn a_whole_cycle_equals_four_clocks() {
    // Ports, timer, serial, RAM and both interrupts, in a loop.
    let code = [
        0x8e, 0, 0xff, 0x86, 0x1f, 0x97, 1, 0x97, 0, 0x86, 0x0a, 0x97, 0x11, 0x86, 0x08, 0x97,
        0x08, 0x0e, 0x97, 2, 0x97, 3, 0x97, 0x13, 0x97, 0x80, 0xdc, 9, 0xc3, 0, 60, 0xdd, 0x0b,
        0xd6, 8, 0xd6, 2, 0x4c, 0x20, 0xea,
    ];
    for part in [Mc6801U4, Hd6801V0P, Mc6803] {
        let mut rom = [0x3b; 4096];
        rom[..code.len()].copy_from_slice(&code);
        for vector in rom[0xff0..].chunks_exact_mut(2) {
            vector.copy_from_slice(&[0xf0, 0x80]);
        }
        // Clear the compare flag and return.
        rom[0x80..0x85].copy_from_slice(&[0x96, 8, 0xdd, 0x0b, 0x3b]);
        rom[0xffe..].copy_from_slice(&[0xf0, 0]);
        let mut fine = M6801::new(part);
        let mut whole = fine.clone();
        for n in 0_u32..20_000 {
            let input = Inputs {
                p1: 0xa5,
                p2: if n % 37 < 11 { 0x1f } else { 0x08 },
                irq1_low: n % 911 < 5,
                // High at first. Only the MC6801U4 waits for a stack pointer; the
                // others would stack at 0 and lose the return address.
                nmi_low: n % 223 >= 123,
                ..Inputs::default()
            };
            let input = external(&fine, &rom, input);
            for _ in 0..4 {
                fine.clock(&rom, input);
            }
            whole.cycle(&rom, input);
            assert_eq!(fine, whole, "{part:?} cycle {n}");
            // The reset vector takes the first two cycles.
            let pc = whole.registers().pc;
            assert!(
                n < 2 || pc >= 0xf000,
                "{part:?} clock {}: pc {pc:04x}, {:02x?}",
                n * 4,
                whole.execution()
            );
        }
        assert_eq!(whole.signals().p1.mask, 0x1f);
    }
}
