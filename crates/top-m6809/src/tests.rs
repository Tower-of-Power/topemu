// SPDX-License-Identifier: MPL-2.0
//! Comprehensive unit, cycle-accuracy, Williams ADPCM synthetic firmware, and
//! `M689` savestate tests for `top-m6809`.

extern crate std;

use crate::{
    BusStatus, CC_C, CC_E, CC_F, CC_H, CC_I, CC_N, CC_V, CC_Z, M6809, M6809Bus, M6809Config,
    M6809State, VEC_FIRQ, VEC_IRQ, VEC_NMI, VEC_RESET, VEC_SWI, VEC_SWI2, VEC_SWI3, WaitState,
};
use std::format;
use std::vec;
use std::vec::Vec;
use top_state::{StateError, Stateful};

/// Flat 64 KiB RAM test bus with exact read/write/internal cycle counting.
struct TestBus {
    mem: Vec<u8>,
    reads: Vec<u16>,
    writes: Vec<(u16, u8)>,
    internal_cycles: u32,
}

impl TestBus {
    fn new() -> Self {
        Self {
            mem: vec![0; 0x10000],
            reads: Vec::new(),
            writes: Vec::new(),
            internal_cycles: 0,
        }
    }

    fn load(&mut self, addr: u16, bytes: &[u8]) {
        let start = usize::from(addr);
        self.mem[start..start + bytes.len()].copy_from_slice(bytes);
    }

    fn set_vector(&mut self, vec_addr: u16, target: u16) {
        let [hi, lo] = target.to_be_bytes();
        self.mem[usize::from(vec_addr)] = hi;
        self.mem[usize::from(vec_addr.wrapping_add(1))] = lo;
    }

    fn reset_trace(&mut self) {
        self.reads.clear();
        self.writes.clear();
        self.internal_cycles = 0;
    }

    fn total_bus_cycles(&self) -> u32 {
        let rw = u32::try_from(self.reads.len() + self.writes.len()).unwrap();
        rw + self.internal_cycles
    }
}

impl M6809Bus for TestBus {
    fn read(&mut self, addr: u16) -> u8 {
        self.reads.push(addr);
        self.mem[usize::from(addr)]
    }

    fn write(&mut self, addr: u16, val: u8) {
        self.writes.push((addr, val));
        self.mem[usize::from(addr)] = val;
    }

    fn internal_cycle(&mut self) {
        self.internal_cycles += 1;
    }
}

fn setup_cpu(code: &[u8]) -> (M6809, TestBus) {
    let mut bus = TestBus::new();
    bus.load(0x8000, code);
    bus.set_vector(VEC_RESET, 0x8000);
    let mut cpu = M6809::power_on(M6809Config::MC6809E);
    let reset_cycles = cpu.reset(&mut bus);
    assert_eq!(reset_cycles, 4);
    assert_eq!(cpu.registers().pc, 0x8000);
    assert_eq!(cpu.registers().dp, 0);
    assert_eq!(cpu.registers().cc, CC_F | CC_I);
    assert!(!cpu.nmi_armed());
    bus.reset_trace();
    (cpu, bus)
}

fn step_checked(cpu: &mut M6809, bus: &mut TestBus) -> u32 {
    bus.reset_trace();
    let cycles = cpu.step(bus);
    assert_eq!(
        cycles,
        bus.total_bus_cycles(),
        "returned cycles ({cycles}) != observed bus callbacks ({})",
        bus.total_bus_cycles()
    );
    cycles
}

// ============================================================================
// 1. Addressing Modes & Complete Indexed Postbyte Decoder
// ============================================================================

#[test]
fn addressing_modes_immediate_direct_extended() {
    // LDA #$42 (2), TFR A,DP (6), LDA $10 (4), STA $1234 (5), LDD #$CAFE (3), STD $12 (5)
    let code = [
        0x86, 0x42, // LDA #$42
        0x1F, 0x8B, // TFR A,DP -> DP = $42
        0x96, 0x10, // LDA <$10 (reads $4210)
        0xB7, 0x12, 0x34, // STA $1234
        0xCC, 0xCA, 0xFE, // LDD #$CAFE
        0xDD, 0x12, // STD <$12 (writes $4212..$4213)
    ];
    let (mut cpu, mut bus) = setup_cpu(&code);
    bus.mem[0x4210] = 0xAB;

    assert_eq!(step_checked(&mut cpu, &mut bus), 2);
    assert_eq!(cpu.registers().a, 0x42);

    assert_eq!(step_checked(&mut cpu, &mut bus), 6);
    assert_eq!(cpu.registers().dp, 0x42);

    assert_eq!(step_checked(&mut cpu, &mut bus), 4);
    assert_eq!(cpu.registers().a, 0xAB);
    assert_eq!(cpu.registers().cc & (CC_N | CC_Z | CC_V), CC_N);

    assert_eq!(step_checked(&mut cpu, &mut bus), 5);
    assert_eq!(bus.mem[0x1234], 0xAB);

    assert_eq!(step_checked(&mut cpu, &mut bus), 3);
    assert_eq!(cpu.registers().d(), 0xCAFE);

    assert_eq!(step_checked(&mut cpu, &mut bus), 5);
    assert_eq!(bus.mem[0x4212], 0xCA);
    assert_eq!(bus.mem[0x4213], 0xFE);
}

struct IndexedCase {
    name: &'static str,
    postbytes: &'static [u8],
    extra_cycles: u32,
    expected_a: u8,
    expected_x: u16,
}

const INDEXED_CASES: &[IndexedCase] = &[
    IndexedCase {
        name: "5-bit +0,X",
        postbytes: &[0x00],
        extra_cycles: 1,
        expected_a: 0x10,
        expected_x: 0x2000,
    },
    IndexedCase {
        name: "5-bit +15,X",
        postbytes: &[0x0F],
        extra_cycles: 1,
        expected_a: 0x11,
        expected_x: 0x2000,
    },
    IndexedCase {
        name: "5-bit -16,X",
        postbytes: &[0x10],
        extra_cycles: 1,
        expected_a: 0x12,
        expected_x: 0x2000,
    },
    IndexedCase {
        name: "5-bit -1,X",
        postbytes: &[0x1F],
        extra_cycles: 1,
        expected_a: 0x13,
        expected_x: 0x2000,
    },
    IndexedCase {
        name: ",X zero offset",
        postbytes: &[0x84],
        extra_cycles: 0,
        expected_a: 0x10,
        expected_x: 0x2000,
    },
    IndexedCase {
        name: "[,X] indirect",
        postbytes: &[0x94],
        extra_cycles: 3,
        expected_a: 0xAA,
        expected_x: 0x2000,
    },
    IndexedCase {
        name: ",X+ post-inc 1",
        postbytes: &[0x80],
        extra_cycles: 2,
        expected_a: 0x10,
        expected_x: 0x2001,
    },
    IndexedCase {
        name: ",X++ post-inc 2",
        postbytes: &[0x81],
        extra_cycles: 3,
        expected_a: 0x10,
        expected_x: 0x2002,
    },
    IndexedCase {
        name: "[,X++] indirect post-inc 2",
        postbytes: &[0x91],
        extra_cycles: 6,
        expected_a: 0xAA,
        expected_x: 0x2002,
    },
    IndexedCase {
        name: ",-X pre-dec 1",
        postbytes: &[0x82],
        extra_cycles: 2,
        expected_a: 0x13,
        expected_x: 0x1FFF,
    },
    IndexedCase {
        name: ",--X pre-dec 2",
        postbytes: &[0x83],
        extra_cycles: 3,
        expected_a: 0x14,
        expected_x: 0x1FFE,
    },
    IndexedCase {
        name: "[,--X] indirect pre-dec 2",
        postbytes: &[0x93],
        extra_cycles: 6,
        expected_a: 0xBB,
        expected_x: 0x1FFE,
    },
    IndexedCase {
        name: "B,X signed (-4)",
        postbytes: &[0x85],
        extra_cycles: 1,
        expected_a: 0x15,
        expected_x: 0x2000,
    },
    IndexedCase {
        name: "[B,X] indirect",
        postbytes: &[0x95],
        extra_cycles: 4,
        expected_a: 0xCC,
        expected_x: 0x2000,
    },
    IndexedCase {
        name: "A,X signed (+5)",
        postbytes: &[0x86],
        extra_cycles: 1,
        expected_a: 0x16,
        expected_x: 0x2000,
    },
    IndexedCase {
        name: "[A,X] indirect",
        postbytes: &[0x96],
        extra_cycles: 4,
        expected_a: 0xDD,
        expected_x: 0x2000,
    },
    IndexedCase {
        name: "D,X (+$05FC)",
        postbytes: &[0x8B],
        extra_cycles: 4,
        expected_a: 0x17,
        expected_x: 0x2000,
    },
    IndexedCase {
        name: "[D,X] indirect",
        postbytes: &[0x9B],
        extra_cycles: 7,
        expected_a: 0xEE,
        expected_x: 0x2000,
    },
    IndexedCase {
        name: "n8,X (-8)",
        postbytes: &[0x88, 0xF8],
        extra_cycles: 1,
        expected_a: 0x18,
        expected_x: 0x2000,
    },
    IndexedCase {
        name: "[n8,X] indirect",
        postbytes: &[0x98, 0xF8],
        extra_cycles: 4,
        expected_a: 0x77,
        expected_x: 0x2000,
    },
    IndexedCase {
        name: "n16,X (+$0123)",
        postbytes: &[0x89, 0x01, 0x23],
        extra_cycles: 4,
        expected_a: 0x19,
        expected_x: 0x2000,
    },
    IndexedCase {
        name: "[n16,X] indirect",
        postbytes: &[0x99, 0x01, 0x23],
        extra_cycles: 7,
        expected_a: 0x88,
        expected_x: 0x2000,
    },
    IndexedCase {
        name: "n8,PC (+$10 after PC=$8003 -> $8013)",
        postbytes: &[0x8C, 0x10],
        extra_cycles: 1,
        expected_a: 0x21,
        expected_x: 0x2000,
    },
    IndexedCase {
        name: "[n8,PC] indirect",
        postbytes: &[0x9C, 0x10],
        extra_cycles: 4,
        expected_a: 0x99,
        expected_x: 0x2000,
    },
    IndexedCase {
        name: "n16,PC (-$0100 after PC=$8004 -> $7F04)",
        postbytes: &[0x8D, 0xFF, 0x00],
        extra_cycles: 5,
        expected_a: 0x22,
        expected_x: 0x2000,
    },
    IndexedCase {
        name: "[n16,PC] indirect",
        postbytes: &[0x9D, 0xFF, 0x00],
        extra_cycles: 8,
        expected_a: 0x66,
        expected_x: 0x2000,
    },
    IndexedCase {
        name: "[n16] extended indirect",
        postbytes: &[0x9F, 0x30, 0x00],
        extra_cycles: 5,
        expected_a: 0x55,
        expected_x: 0x2000,
    },
];

#[test]
fn indexed_postbytes_all_modes_and_exact_cycle_counts() {
    // Base cycles for LDA indexed (0xA6) is 4 + extra.
    for c in INDEXED_CASES {
        let mut code = vec![0xA6]; // LDA indexed
        code.extend_from_slice(c.postbytes);
        let (mut cpu, mut bus) = setup_cpu(&code);
        let mut regs = cpu.registers();
        regs.x = 0x2000;
        regs.a = 0x05; // +5 signed
        regs.b = 0xFC; // -4 signed -> D = 0x05FC
        cpu.set_registers(regs);

        // Direct target bytes
        bus.mem[0x2000] = 0x10;
        bus.mem[0x200F] = 0x11;
        bus.mem[0x1FF0] = 0x12;
        bus.mem[0x1FFF] = 0x13;
        bus.mem[0x1FFE] = 0x14;
        bus.mem[0x1FFC] = 0x15; // 2000 - 4
        bus.mem[0x2005] = 0x16; // 2000 + 5
        bus.mem[0x25FC] = 0x17; // 2000 + 05FC
        bus.mem[0x1FF8] = 0x18; // 2000 - 8
        bus.mem[0x2123] = 0x19; // 2000 + 0123
        bus.mem[0x8013] = 0x21; // 8003 + 10
        bus.mem[0x7F04] = 0x22; // 8004 - 0100

        // Indirect pointers (only set when indirect so they don't collide with direct byte checks)
        if c.postbytes[0] & 0x90 == 0x90 {
            bus.set_vector(0x2000, 0x4000);
            bus.mem[0x4000] = 0xAA;
            bus.set_vector(0x1FFE, 0x4001);
            bus.mem[0x4001] = 0xBB;
            bus.set_vector(0x1FFC, 0x4002);
            bus.mem[0x4002] = 0xCC;
            bus.set_vector(0x2005, 0x4003);
            bus.mem[0x4003] = 0xDD;
            bus.set_vector(0x25FC, 0x4004);
            bus.mem[0x4004] = 0xEE;
            bus.set_vector(0x1FF8, 0x4005);
            bus.mem[0x4005] = 0x77;
            bus.set_vector(0x2123, 0x4006);
            bus.mem[0x4006] = 0x88;
            bus.set_vector(0x8013, 0x4007);
            bus.mem[0x4007] = 0x99;
            bus.set_vector(0x7F04, 0x4008);
            bus.mem[0x4008] = 0x66;
            bus.set_vector(0x3000, 0x4009);
            bus.mem[0x4009] = 0x55;
        }

        let cycles = step_checked(&mut cpu, &mut bus);
        assert_eq!(cycles, 4 + c.extra_cycles, "cycles mismatch for {}", c.name);
        assert_eq!(cpu.registers().a, c.expected_a, "A mismatch for {}", c.name);
        assert_eq!(cpu.registers().x, c.expected_x, "X mismatch for {}", c.name);
    }
}

#[test]
fn indexed_register_selection_y_u_s() {
    // LDA ,Y (0xA4), LDA ,U (0xC4), LDA ,S (0xE4)
    let code = [0xA6, 0xA4, 0xA6, 0xC4, 0xA6, 0xE4];
    let (mut cpu, mut bus) = setup_cpu(&code);
    let mut r = cpu.registers();
    r.y = 0x1000;
    r.u = 0x2000;
    r.s = 0x3000;
    cpu.set_registers(r);
    bus.mem[0x1000] = 0x11;
    bus.mem[0x2000] = 0x22;
    bus.mem[0x3000] = 0x33;

    assert_eq!(step_checked(&mut cpu, &mut bus), 4);
    assert_eq!(cpu.registers().a, 0x11);
    assert_eq!(step_checked(&mut cpu, &mut bus), 4);
    assert_eq!(cpu.registers().a, 0x22);
    assert_eq!(step_checked(&mut cpu, &mut bus), 4);
    assert_eq!(cpu.registers().a, 0x33);
}

// ============================================================================
// 2. ALU, DAA, MUL, ABX, SEX, Shifts, Unary Ops, 16-bit Arithmetic
// ============================================================================

#[test]
fn alu_8bit_add_adc_sub_sbc_flags() {
    let code = [
        0x86, 0x7F, // LDA #$7F
        0x8B, 0x01, // ADDA #$01 -> 0x80 (H=1, N=1, V=1, C=0)
        0x8B, 0x80, // ADDA #$80 -> 0x00 (H=0, Z=1, V=1, C=1)
        0x89, 0x0F, // ADCA #$0F -> 0x10 (H=1, N=0, Z=0, V=0, C=0)
        0x80, 0x20, // SUBA #$20 -> 0xF0 (N=1, V=0, C=1)
        0x82, 0xFF, // SBCA #$FF (with C=1) -> 0xF0 - 0xFF - 1 = 0xF0 (N=1, V=0, C=1)
    ];
    let (mut cpu, mut bus) = setup_cpu(&code);

    step_checked(&mut cpu, &mut bus); // LDA #$7F
    step_checked(&mut cpu, &mut bus); // ADDA #$01
    assert_eq!(cpu.registers().a, 0x80);
    assert_eq!(
        cpu.registers().cc & (CC_H | CC_N | CC_Z | CC_V | CC_C),
        CC_H | CC_N | CC_V
    );

    step_checked(&mut cpu, &mut bus); // ADDA #$80
    assert_eq!(cpu.registers().a, 0x00);
    assert_eq!(
        cpu.registers().cc & (CC_H | CC_N | CC_Z | CC_V | CC_C),
        CC_Z | CC_V | CC_C
    );

    step_checked(&mut cpu, &mut bus); // ADCA #$0F
    assert_eq!(cpu.registers().a, 0x10);
    assert_eq!(
        cpu.registers().cc & (CC_H | CC_N | CC_Z | CC_V | CC_C),
        CC_H
    );

    step_checked(&mut cpu, &mut bus); // SUBA #$20
    assert_eq!(cpu.registers().a, 0xF0);
    assert_eq!(
        cpu.registers().cc & (CC_N | CC_Z | CC_V | CC_C),
        CC_N | CC_C
    );

    step_checked(&mut cpu, &mut bus); // SBCA #$FF (C=1)
    assert_eq!(cpu.registers().a, 0xF0);
    assert_eq!(
        cpu.registers().cc & (CC_N | CC_Z | CC_V | CC_C),
        CC_N | CC_C
    );
}

#[test]
fn daa_bcd_adjustments_and_carry_retention() {
    // 1. 0x15 + 0x27 = 0x3C -> DAA = 0x42, C=0
    // 2. 0x99 + 0x01 = 0x9A -> DAA = 0x00, Z=1, C=1
    // 3. 0x58 + 0x67 = 0xBF (H=0) -> DAA = 0x25, C=1
    // 4. 0x99 + 0x99 + C(1) = 0x33 (H=1, C=1) -> DAA = 0x99, N=1, C=1
    // 5. Carry retention: A=0x05, C=1, H=0 -> DAA = 0x65, C stays 1!
    let code = [
        0x86, 0x15, 0x8B, 0x27, 0x19, // case 1
        0x86, 0x99, 0x8B, 0x01, 0x19, // case 2
        0x86, 0x58, 0x8B, 0x67, 0x19, // case 3
        0x86, 0x99, 0x89, 0x99, 0x19, // case 4 (C=1 from case 3)
        0x86, 0x05, 0x1C, 0xDF, 0x1A, 0x01, 0x19, // case 5: clear H, set C, DAA
    ];
    let (mut cpu, mut bus) = setup_cpu(&code);

    for _ in 0..3 {
        step_checked(&mut cpu, &mut bus);
    }
    assert_eq!(cpu.registers().a, 0x42);
    assert_eq!(cpu.registers().cc & (CC_N | CC_Z | CC_C), 0);

    for _ in 0..3 {
        step_checked(&mut cpu, &mut bus);
    }
    assert_eq!(cpu.registers().a, 0x00);
    assert_eq!(cpu.registers().cc & (CC_N | CC_Z | CC_C), CC_Z | CC_C);

    for _ in 0..3 {
        step_checked(&mut cpu, &mut bus);
    }
    assert_eq!(cpu.registers().a, 0x25);
    assert_eq!(cpu.registers().cc & (CC_N | CC_Z | CC_C), CC_C);

    for _ in 0..3 {
        step_checked(&mut cpu, &mut bus);
    }
    assert_eq!(cpu.registers().a, 0x99);
    assert_eq!(cpu.registers().cc & (CC_N | CC_Z | CC_C), CC_N | CC_C);

    for _ in 0..4 {
        step_checked(&mut cpu, &mut bus);
    }
    assert_eq!(cpu.registers().a, 0x65);
    assert_ne!(cpu.registers().cc & CC_C, 0, "DAA must retain incoming C=1");
}

#[test]
fn mul_abx_sex_semantics_and_cycles() {
    let code = [
        0xCC, 0x10, 0x08, // LDD #$1008
        0x3D, // MUL -> 0x10 * 0x08 = 0x0080 (Z=0, C=1 because B bit 7 = 1)
        0xCC, 0x00, 0xFF, // LDD #$00FF
        0x3D, // MUL -> 0x0000 (Z=1, C=0)
        0xCC, 0xFF, 0xFF, // LDD #$FFFF
        0x3D, // MUL -> 0xFE01 (Z=0, C=0 because B=0x01 bit 7 = 0)
        0x8E, 0x10, 0x00, // LDX #$1000
        0xC6, 0xFF, // LDB #$FF
        0x3A, // ABX -> X = 0x10FF (unsigned B, flags unchanged!)
        0x1D, // SEX -> B=0xFF => A=0xFF, D=0xFFFF, N=1, Z=0
        0xC6, 0x00, // LDB #$00
        0x1D, // SEX -> B=0x00 => A=0x00, D=0x0000, N=0, Z=1
    ];
    let (mut cpu, mut bus) = setup_cpu(&code);

    step_checked(&mut cpu, &mut bus); // LDD #$1008
    assert_eq!(step_checked(&mut cpu, &mut bus), 11); // MUL
    assert_eq!(cpu.registers().d(), 0x0080);
    assert_eq!(cpu.registers().cc & (CC_Z | CC_C), CC_C);

    step_checked(&mut cpu, &mut bus); // LDD #$00FF
    assert_eq!(step_checked(&mut cpu, &mut bus), 11); // MUL
    assert_eq!(cpu.registers().d(), 0x0000);
    assert_eq!(cpu.registers().cc & (CC_Z | CC_C), CC_Z);

    step_checked(&mut cpu, &mut bus); // LDD #$FFFF
    assert_eq!(step_checked(&mut cpu, &mut bus), 11); // MUL
    assert_eq!(cpu.registers().d(), 0xFE01);
    assert_eq!(cpu.registers().cc & (CC_Z | CC_C), 0);

    step_checked(&mut cpu, &mut bus); // LDX #$1000
    step_checked(&mut cpu, &mut bus); // LDB #$FF (sets N=1, Z=0, V=0)
    let cc_before_abx = cpu.registers().cc;
    assert_eq!(step_checked(&mut cpu, &mut bus), 3); // ABX
    assert_eq!(cpu.registers().x, 0x10FF);
    assert_eq!(cpu.registers().cc, cc_before_abx);

    assert_eq!(step_checked(&mut cpu, &mut bus), 2); // SEX (B=0xFF)
    assert_eq!(cpu.registers().d(), 0xFFFF);
    assert_eq!(cpu.registers().cc & (CC_N | CC_Z), CC_N);

    step_checked(&mut cpu, &mut bus); // LDB #$00
    assert_eq!(step_checked(&mut cpu, &mut bus), 2); // SEX (B=0x00)
    assert_eq!(cpu.registers().d(), 0x0000);
    assert_eq!(cpu.registers().cc & (CC_N | CC_Z), CC_Z);
}

#[test]
fn unary_ops_v_preservation_and_clr_dummy_read() {
    let code = [
        0x1A, CC_V, // ORCC #V (set V=1)
        0x86, 0x81, // LDA #$81 (clears V -> 0)
        0x1A, CC_V, // ORCC #V (V=1)
        0x44, // LSRA -> 0x40, C=1, N=0, V STILL 1!
        0x47, // ASRA -> 0x20, C=0, N=0, V STILL 1!
        0x46, // RORA (C=0) -> 0x10, C=0, V STILL 1!
        0x48, // ASLA -> 0x20, old b7^b6 = 0 -> V cleared to 0!
        0x48, // ASLA -> 0x40, old b7^b6 = 0 -> V=0
        0x48, // ASLA -> 0x80, old b7^b6 = 1 -> V=1, N=1!
        0x43, // COMA -> 0x7F, V=0, C=1
        0x7F, 0x12, 0x34, // CLR $1234 (7 cycles; must read $1234 before writing 0!)
        0x7D, 0x12, 0x34, // TST $1234 (7 cycles; must NOT write!)
    ];
    let (mut cpu, mut bus) = setup_cpu(&code);
    bus.mem[0x1234] = 0x5A;

    for _ in 0..3 {
        step_checked(&mut cpu, &mut bus);
    }
    assert_ne!(cpu.registers().cc & CC_V, 0);

    step_checked(&mut cpu, &mut bus); // LSRA
    assert_eq!(cpu.registers().a, 0x40);
    assert_eq!(cpu.registers().cc & (CC_N | CC_V | CC_C), CC_V | CC_C);

    step_checked(&mut cpu, &mut bus); // ASRA
    assert_eq!(cpu.registers().a, 0x20);
    assert_eq!(cpu.registers().cc & (CC_V | CC_C), CC_V);

    step_checked(&mut cpu, &mut bus); // RORA
    assert_eq!(cpu.registers().a, 0x10);
    assert_eq!(cpu.registers().cc & CC_V, CC_V);

    step_checked(&mut cpu, &mut bus); // ASLA -> 0x20
    assert_eq!(cpu.registers().cc & CC_V, 0);
    step_checked(&mut cpu, &mut bus); // ASLA -> 0x40
    assert_eq!(cpu.registers().cc & CC_V, 0);
    step_checked(&mut cpu, &mut bus); // ASLA -> 0x80
    assert_eq!(cpu.registers().cc & (CC_N | CC_V | CC_C), CC_N | CC_V);

    step_checked(&mut cpu, &mut bus); // COMA
    assert_eq!(cpu.registers().a, 0x7F);
    assert_eq!(cpu.registers().cc & (CC_N | CC_V | CC_C), CC_C);

    // CLR $1234
    assert_eq!(step_checked(&mut cpu, &mut bus), 7);
    assert!(bus.reads.contains(&0x1234), "CLR must read target address");
    assert_eq!(bus.writes, vec![(0x1234, 0x00)]);
    assert_eq!(cpu.registers().cc & (CC_N | CC_Z | CC_V | CC_C), CC_Z);

    // TST $1234
    assert_eq!(step_checked(&mut cpu, &mut bus), 7);
    assert!(bus.writes.is_empty(), "TST must not write to memory");
    assert_eq!(cpu.registers().cc & (CC_N | CC_Z | CC_V), CC_Z);
}

#[test]
fn sixteen_bit_alu_and_page2_page3_compares() {
    let code = [
        0xCC, 0x10, 0x00, // LDD #$1000 (3)
        0xC3, 0x02, 0x34, // ADDD #$0234 -> 0x1234 (4)
        0x83, 0x02, 0x34, // SUBD #$0234 -> 0x1000 (4)
        0x10, 0x83, 0x10, 0x00, // CMPD #$1000 -> Z=1 (5)
        0x10, 0x8E, 0x22, 0x22, // LDY #$2222 (4)
        0x10, 0x8C, 0x22, 0x22, // CMPY #$2222 -> Z=1 (5)
        0xCE, 0x33, 0x33, // LDU #$3333 (3)
        0x11, 0x83, 0x33, 0x34, // CMPU #$3334 -> N=1, C=1 (5)
        0x10, 0xCE, 0x44, 0x44, // LDS #$4444 (4)
        0x11, 0x8C, 0x44, 0x44, // CMPS #$4444 -> Z=1 (5)
    ];
    let (mut cpu, mut bus) = setup_cpu(&code);

    assert_eq!(step_checked(&mut cpu, &mut bus), 3);
    assert_eq!(step_checked(&mut cpu, &mut bus), 4);
    assert_eq!(cpu.registers().d(), 0x1234);
    assert_eq!(step_checked(&mut cpu, &mut bus), 4);
    assert_eq!(cpu.registers().d(), 0x1000);
    assert_eq!(step_checked(&mut cpu, &mut bus), 5);
    assert_eq!(cpu.registers().cc & (CC_N | CC_Z | CC_V | CC_C), CC_Z);

    assert_eq!(step_checked(&mut cpu, &mut bus), 4);
    assert_eq!(cpu.registers().y, 0x2222);
    assert_eq!(step_checked(&mut cpu, &mut bus), 5);
    assert_eq!(cpu.registers().cc & (CC_N | CC_Z | CC_V | CC_C), CC_Z);

    assert_eq!(step_checked(&mut cpu, &mut bus), 3);
    assert_eq!(cpu.registers().u, 0x3333);
    assert_eq!(step_checked(&mut cpu, &mut bus), 5);
    assert_eq!(
        cpu.registers().cc & (CC_N | CC_Z | CC_V | CC_C),
        CC_N | CC_C
    );

    assert_eq!(step_checked(&mut cpu, &mut bus), 4);
    assert_eq!(cpu.registers().s, 0x4444);
    assert!(cpu.nmi_armed());
    assert_eq!(step_checked(&mut cpu, &mut bus), 5);
    assert_eq!(cpu.registers().cc & (CC_N | CC_Z | CC_V | CC_C), CC_Z);
}

// ============================================================================
// 3. TFR / EXG (including 8<->16 hardware quirks), PSHS/PULS/PSHU/PULU, LEA
// ============================================================================

#[test]
fn tfr_and_exg_same_size_mixed_size_and_undefined() {
    let code = [
        0xCC, 0x12, 0x34, // LDD #$1234 (A=0x12, B=0x34)
        0x8E, 0xAB, 0xCD, // LDX #$ABCD
        0x1F, 0x81, // TFR A,X (8->16: X = 0xFF12)
        0x1F, 0x19, // TFR X,B (16->8: B = 0x12)
        0x8E, 0x56, 0x78, // LDX #$5678
        0x1E, 0x81, // EXG A,X (A becomes 0x78, X becomes 0xFF12)
        0x1F, 0x72, // TFR <undef 7>,Y -> Y = 0xFFFF
        0x1F, 0x78, // TFR <undef 7>,A -> A = 0xFF
        0x1F, 0x14, // TFR X,S -> S = 0xFF12 and arms NMI
    ];
    let (mut cpu, mut bus) = setup_cpu(&code);

    step_checked(&mut cpu, &mut bus); // LDD
    step_checked(&mut cpu, &mut bus); // LDX

    assert_eq!(step_checked(&mut cpu, &mut bus), 6); // TFR A,X
    assert_eq!(cpu.registers().x, 0xFF12);

    assert_eq!(step_checked(&mut cpu, &mut bus), 6); // TFR X,B
    assert_eq!(cpu.registers().b, 0x12);

    step_checked(&mut cpu, &mut bus); // LDX #$5678
    assert_eq!(step_checked(&mut cpu, &mut bus), 8); // EXG A,X
    assert_eq!(cpu.registers().a, 0x78);
    assert_eq!(cpu.registers().x, 0xFF12);

    assert_eq!(step_checked(&mut cpu, &mut bus), 6); // TFR 7,Y
    assert_eq!(cpu.registers().y, 0xFFFF);

    assert_eq!(step_checked(&mut cpu, &mut bus), 6); // TFR 7,A
    assert_eq!(cpu.registers().a, 0xFF);

    assert!(!cpu.nmi_armed());
    assert_eq!(step_checked(&mut cpu, &mut bus), 6); // TFR X,S
    assert_eq!(cpu.registers().s, 0xFF12);
    assert!(cpu.nmi_armed());
}

#[test]
fn pshs_puls_pshu_pulu_exact_byte_order_and_cycles() {
    // Push all registers onto S (mask 0xFF = 12 bytes -> 5 + 12 = 17 cycles),
    // verify memory layout CC, A, B, DP, Xh, Xl, Yh, Yl, Uh, Ul, PCh, PCl,
    // then clear registers and PULS 0x7F (all except PC = 10 bytes -> 15 cycles).
    let code = [
        0x34, 0xFF, // PSHS CC,A,B,DP,X,Y,U,PC (17 cycles)
        0x35, 0x7F, // PULS CC,A,B,DP,X,Y,U (15 cycles)
        0x36, 0x56, // PSHU A,B,X,S (1+1+2+2 = 6 bytes -> 11 cycles)
        0x37, 0x56, // PULU A,B,X,S (6 bytes -> 11 cycles, arms NMI!)
    ];
    let (mut cpu, mut bus) = setup_cpu(&code);
    let mut r = cpu.registers();
    r.s = 0x1000;
    r.u = 0x2000;
    r.a = 0x11;
    r.b = 0x22;
    r.dp = 0x33;
    r.cc = 0x55;
    r.x = 0x4455;
    r.y = 0x6677;
    cpu.set_registers(r);

    // PSHS #$FF
    assert_eq!(step_checked(&mut cpu, &mut bus), 17);
    assert_eq!(cpu.registers().s, 0x1000 - 12);
    // Exact byte order from S upward: CC, A, B, DP, Xh, Xl, Yh, Yl, Uh, Ul, PCh, PCl
    assert_eq!(
        &bus.mem[0x0FF4..0x1000],
        &[
            0x55, // CC
            0x11, // A
            0x22, // B
            0x33, // DP
            0x44, 0x55, // X
            0x66, 0x77, // Y
            0x20, 0x00, // U
            0x80, 0x02, // PC (after 2-byte PSHS)
        ]
    );

    // Clobber registers, then PULS #$7F
    let mut clobber = cpu.registers();
    clobber.a = 0;
    clobber.b = 0;
    clobber.dp = 0;
    clobber.cc = 0;
    clobber.x = 0;
    clobber.y = 0;
    clobber.u = 0;
    cpu.set_registers(clobber);

    assert_eq!(step_checked(&mut cpu, &mut bus), 15);
    let restored = cpu.registers();
    assert_eq!(restored.cc, 0x55);
    assert_eq!(restored.a, 0x11);
    assert_eq!(restored.b, 0x22);
    assert_eq!(restored.dp, 0x33);
    assert_eq!(restored.x, 0x4455);
    assert_eq!(restored.y, 0x6677);
    assert_eq!(restored.u, 0x2000);
    assert_eq!(restored.s, 0x0FFE); // 2 bytes (PC) still on stack

    // PSHU A,B,X,S -> S=0x0FFE pushed onto U
    assert_eq!(step_checked(&mut cpu, &mut bus), 11);
    assert_eq!(cpu.registers().u, 0x2000 - 6);
    assert_eq!(
        &bus.mem[0x1FFA..0x2000],
        &[0x11, 0x22, 0x44, 0x55, 0x0F, 0xFE]
    );

    assert!(!cpu.nmi_armed());
    assert_eq!(step_checked(&mut cpu, &mut bus), 11); // PULU A,B,X,S
    assert_eq!(cpu.registers().s, 0x0FFE);
    assert!(cpu.nmi_armed(), "PULU pulling S must arm NMI");
}

#[test]
fn lea_z_flag_difference_and_leas_nmi_arming() {
    let code = [
        0x30, 0x84, // LEAX ,X (X=0 -> Z=1)
        0x30, 0x01, // LEAX 1,X (X=1 -> Z=0)
        0x31, 0xA4, // LEAY ,Y (Y=0 -> Z=1)
        0x33, 0x01, // LEAU 1,X (U=2, Z MUST STAY 1!)
        0x32, 0x02, // LEAS 2,X (S=3, Z MUST STAY 1, arms NMI!)
    ];
    let (mut cpu, mut bus) = setup_cpu(&code);

    assert_eq!(step_checked(&mut cpu, &mut bus), 4);
    assert_ne!(cpu.registers().cc & CC_Z, 0);

    assert_eq!(step_checked(&mut cpu, &mut bus), 5);
    assert_eq!(cpu.registers().x, 1);
    assert_eq!(cpu.registers().cc & CC_Z, 0);

    assert_eq!(step_checked(&mut cpu, &mut bus), 4);
    assert_ne!(cpu.registers().cc & CC_Z, 0);

    assert_eq!(step_checked(&mut cpu, &mut bus), 5);
    assert_eq!(cpu.registers().u, 2);
    assert_ne!(cpu.registers().cc & CC_Z, 0, "LEAU must not clear Z");

    assert!(!cpu.nmi_armed());
    assert_eq!(step_checked(&mut cpu, &mut bus), 5);
    assert_eq!(cpu.registers().s, 3);
    assert_ne!(cpu.registers().cc & CC_Z, 0, "LEAS must not clear Z");
    assert!(cpu.nmi_armed(), "LEAS must arm NMI");
}

// ============================================================================
// 4. Branches (Short 3-cycle, Long 5/6-cycle), BSR/LBSR/JSR/RTS
// ============================================================================

#[test]
fn long_branches_5_not_taken_6_taken_and_subroutines() {
    let code = [
        0x1A, CC_Z, // 8000: ORCC #Z (3)
        0x10, 0x26, 0x00, 0x10, // 8002: LBNE +$10 (not taken -> 5 cycles)
        0x10, 0x27, 0x00, 0x04, // 8006: LBEQ +$04 (taken -> 6 cycles -> PC=800E)
        0x12, 0x12, 0x12, 0x12, // 800A..800D: skipped NOPs
        0x17, 0x00, 0x05, // 800E: LBSR +$05 (9 cycles -> pushes 8011, PC=8016)
        0x16, 0x00, 0x00, // 8011: LBRA +0 (5 cycles)
        0x12, 0x12, // 8014..8015: padding
        0x39, // 8016: RTS (5 cycles -> returns to 8011)
    ];
    let (mut cpu, mut bus) = setup_cpu(&code);
    let mut r = cpu.registers();
    r.s = 0x1000;
    cpu.set_registers(r);

    assert_eq!(step_checked(&mut cpu, &mut bus), 3); // ORCC #Z
    assert_eq!(step_checked(&mut cpu, &mut bus), 5); // LBNE not taken
    assert_eq!(cpu.registers().pc, 0x8006);

    assert_eq!(step_checked(&mut cpu, &mut bus), 6); // LBEQ taken
    assert_eq!(cpu.registers().pc, 0x800E);

    assert_eq!(step_checked(&mut cpu, &mut bus), 9); // LBSR
    assert_eq!(cpu.registers().pc, 0x8016);
    assert_eq!(cpu.registers().s, 0x0FFE);

    assert_eq!(step_checked(&mut cpu, &mut bus), 5); // RTS
    assert_eq!(cpu.registers().pc, 0x8011);
    assert_eq!(cpu.registers().s, 0x1000);

    assert_eq!(step_checked(&mut cpu, &mut bus), 5); // LBRA
    assert_eq!(cpu.registers().pc, 0x8014);
}

// ============================================================================
// 5. Interrupts (NMI arming, FIRQ fast vs IRQ full, SWI/2/3, CWAI, SYNC, HALT)
// ============================================================================

#[test]
fn nmi_disarmed_until_s_loaded_and_priority_over_firq_irq() {
    let code = [
        0x12, // 8000: NOP (NMI pulsed before S loaded -> must be ignored!)
        0x10, 0xCE, 0x08, 0x00, // 8001: LDS #$0800 (arms NMI!)
        0x12, // 8005: NOP
    ];
    let (mut cpu, mut bus) = setup_cpu(&code);
    bus.set_vector(VEC_NMI, 0x9000);
    bus.set_vector(VEC_FIRQ, 0x9100);
    bus.set_vector(VEC_IRQ, 0x9200);
    bus.mem[0x9000] = 0x3B; // RTI

    // Falling edge on NMI before S is loaded: ignored!
    cpu.set_nmi(true);
    assert_eq!(step_checked(&mut cpu, &mut bus), 2); // executes NOP
    assert_eq!(cpu.registers().pc, 0x8001);

    // Load S via LDS -> arms NMI (line still high/asserted, no new edge yet)
    assert_eq!(step_checked(&mut cpu, &mut bus), 4);
    assert!(cpu.nmi_armed());
    assert_eq!(cpu.registers().pc, 0x8005);

    // Deassert and reassert NMI -> edge latched! Also assert FIRQ and IRQ unmasked.
    let mut r = cpu.registers();
    r.cc = 0x00; // unmask F and I
    cpu.set_registers(r);
    cpu.set_nmi(false);
    cpu.set_nmi(true);
    cpu.set_firq(true);
    cpu.set_irq(true);

    // NMI wins over FIRQ and IRQ (19 cycles, sets E, F, I)
    assert_eq!(step_checked(&mut cpu, &mut bus), 19);
    assert_eq!(cpu.registers().pc, 0x9000);
    assert_eq!(cpu.registers().s, 0x0800 - 12);
    assert_eq!(
        cpu.registers().cc & (CC_E | CC_F | CC_I),
        CC_E | CC_F | CC_I
    );

    // RTI restores full 12-byte frame (15 cycles)
    cpu.set_firq(false);
    cpu.set_irq(false);
    assert_eq!(step_checked(&mut cpu, &mut bus), 15);
    assert_eq!(cpu.registers().pc, 0x8005);
    assert_eq!(cpu.registers().s, 0x0800);
}

#[test]
fn firq_fast_frame_vs_irq_full_frame_and_rti() {
    let code = [
        0x10, 0xCE, 0x08, 0x00, // 8000: LDS #$0800
        0x1C, 0x00, // 8004: ANDCC #$00 (unmask F & I)
        0x12, // 8006: NOP
        0x12, // 8007: NOP
    ];
    let (mut cpu, mut bus) = setup_cpu(&code);
    bus.set_vector(VEC_FIRQ, 0xA000);
    bus.set_vector(VEC_IRQ, 0xB000);
    // FIRQ handler: clobber A, RTI
    bus.load(0xA000, &[0x86, 0xEE, 0x3B]);
    // IRQ handler: clobber A, RTI
    bus.load(0xB000, &[0x86, 0xDD, 0x3B]);

    step_checked(&mut cpu, &mut bus); // LDS
    step_checked(&mut cpu, &mut bus); // ANDCC #0
    let mut r = cpu.registers();
    r.a = 0x42;
    cpu.set_registers(r);

    // Trigger FIRQ: 10 cycles, pushes only 3 bytes (PC + CC with E=0)
    cpu.set_firq(true);
    assert_eq!(step_checked(&mut cpu, &mut bus), 10);
    assert_eq!(cpu.registers().pc, 0xA000);
    assert_eq!(cpu.registers().s, 0x0800 - 3);
    assert_eq!(cpu.registers().cc & (CC_E | CC_F | CC_I), CC_F | CC_I);
    assert_eq!(bus.mem[0x07FD] & CC_E, 0, "stacked CC must have E=0");

    cpu.set_firq(false);
    step_checked(&mut cpu, &mut bus); // LDA #$EE
    // Fast RTI: 6 cycles, does NOT restore A!
    assert_eq!(step_checked(&mut cpu, &mut bus), 6);
    assert_eq!(cpu.registers().pc, 0x8006);
    assert_eq!(cpu.registers().s, 0x0800);
    assert_eq!(cpu.registers().a, 0xEE, "FIRQ fast RTI leaves A modified");

    // Trigger IRQ: 19 cycles, pushes 12 bytes (E=1), masks I only (F stays 0!)
    cpu.set_irq(true);
    assert_eq!(step_checked(&mut cpu, &mut bus), 19);
    assert_eq!(cpu.registers().pc, 0xB000);
    assert_eq!(cpu.registers().s, 0x0800 - 12);
    assert_eq!(cpu.registers().cc & (CC_E | CC_F | CC_I), CC_E | CC_I);

    cpu.set_irq(false);
    step_checked(&mut cpu, &mut bus); // LDA #$DD
    // Full RTI: 15 cycles, restores A back to 0xEE!
    assert_eq!(step_checked(&mut cpu, &mut bus), 15);
    assert_eq!(cpu.registers().pc, 0x8006);
    assert_eq!(cpu.registers().s, 0x0800);
    assert_eq!(cpu.registers().a, 0xEE, "IRQ full RTI restores A");
}

#[test]
fn swi_swi2_swi3_vectors_and_mask_rules() {
    let code = [
        0x10, 0xCE, 0x08, 0x00, // LDS #$0800
        0x1C, 0x00, // ANDCC #$00
        0x10, 0x3F, // SWI2 (20 cycles, leaves F & I = 0)
        0x11, 0x3F, // SWI3 (20 cycles, leaves F & I = 0)
        0x3F, // SWI  (19 cycles, sets F & I = 1)
    ];
    let (mut cpu, mut bus) = setup_cpu(&code);
    bus.set_vector(VEC_SWI2, 0x9200);
    bus.set_vector(VEC_SWI3, 0x9300);
    bus.set_vector(VEC_SWI, 0x9100);
    bus.mem[0x9200] = 0x3B;
    bus.mem[0x9300] = 0x3B;
    bus.mem[0x9100] = 0x3B;

    step_checked(&mut cpu, &mut bus);
    step_checked(&mut cpu, &mut bus);

    assert_eq!(step_checked(&mut cpu, &mut bus), 20); // SWI2
    assert_eq!(cpu.registers().pc, 0x9200);
    assert_eq!(cpu.registers().cc & (CC_E | CC_F | CC_I), CC_E);
    step_checked(&mut cpu, &mut bus); // RTI

    assert_eq!(step_checked(&mut cpu, &mut bus), 20); // SWI3
    assert_eq!(cpu.registers().pc, 0x9300);
    assert_eq!(cpu.registers().cc & (CC_E | CC_F | CC_I), CC_E);
    step_checked(&mut cpu, &mut bus); // RTI

    assert_eq!(step_checked(&mut cpu, &mut bus), 19); // SWI
    assert_eq!(cpu.registers().pc, 0x9100);
    assert_eq!(
        cpu.registers().cc & (CC_E | CC_F | CC_I),
        CC_E | CC_F | CC_I
    );
}

#[test]
fn cwai_stacks_full_frame_before_wait_and_wakes_on_firq() {
    let code = [
        0x10, 0xCE, 0x08, 0x00, // LDS #$0800
        0x86, 0x77, // LDA #$77
        0x3C, 0xAF, // CWAI #$AF (clears F & I, stacks full frame with E=1!)
    ];
    let (mut cpu, mut bus) = setup_cpu(&code);
    bus.set_vector(VEC_FIRQ, 0xA000);
    bus.load(0xA000, &[0x86, 0x99, 0x3B]); // LDA #$99; RTI

    step_checked(&mut cpu, &mut bus); // LDS
    step_checked(&mut cpu, &mut bus); // LDA #$77
    assert_eq!(step_checked(&mut cpu, &mut bus), 17); // enter CWAI
    assert_eq!(cpu.wait_state(), WaitState::Cwai);
    assert_eq!(cpu.registers().s, 0x0800 - 12);

    // Waiting consumes 1 cycle per step
    assert_eq!(step_checked(&mut cpu, &mut bus), 1);
    assert_eq!(cpu.wait_state(), WaitState::Cwai);

    // FIRQ wakes CWAI in 3 cycles (17 + 3 = 20 total) WITHOUT pushing again!
    cpu.set_firq(true);
    assert_eq!(step_checked(&mut cpu, &mut bus), 3);
    assert_eq!(cpu.wait_state(), WaitState::Running);
    assert_eq!(cpu.registers().pc, 0xA000);
    assert_eq!(cpu.registers().s, 0x0800 - 12);

    cpu.set_firq(false);
    step_checked(&mut cpu, &mut bus); // LDA #$99
    // RTI sees E=1 from CWAI frame -> 15 cycles, restores A=0x77!
    assert_eq!(step_checked(&mut cpu, &mut bus), 15);
    assert_eq!(cpu.registers().a, 0x77);
    assert_eq!(cpu.registers().s, 0x0800);
}

#[test]
fn sync_wakes_on_masked_irq_inline_and_unmasked_firq_vectors() {
    let code = [
        0x10, 0xCE, 0x08, 0x00, // LDS #$0800 (F=1, I=1)
        0x13, // 8004: SYNC (masked wake test)
        0x86, 0x33, // 8005: LDA #$33
        0x1C, 0xBF, // 8007: ANDCC #$BF (unmask F only)
        0x13, // 8009: SYNC (unmasked FIRQ wake test)
        0x12, // 800A: NOP
    ];
    let (mut cpu, mut bus) = setup_cpu(&code);
    bus.set_vector(VEC_FIRQ, 0xA000);

    step_checked(&mut cpu, &mut bus); // LDS
    assert_eq!(step_checked(&mut cpu, &mut bus), 2); // enter SYNC
    assert_eq!(cpu.wait_state(), WaitState::Sync);
    assert_eq!(cpu.bus_status(), BusStatus::SyncAck);
    assert_eq!(cpu.bus_status().pins(), (true, false));

    // Idle while no interrupt asserted
    assert_eq!(step_checked(&mut cpu, &mut bus), 1);
    assert_eq!(cpu.wait_state(), WaitState::Sync);

    // Assert MASKED IRQ: wakes SYNC and resumes at 0x8005 without vectoring!
    cpu.set_irq(true);
    assert_eq!(step_checked(&mut cpu, &mut bus), 2);
    assert_eq!(cpu.wait_state(), WaitState::Running);
    assert_eq!(cpu.registers().pc, 0x8005);
    cpu.set_irq(false);

    step_checked(&mut cpu, &mut bus); // LDA #$33
    assert_eq!(cpu.registers().a, 0x33);
    step_checked(&mut cpu, &mut bus); // ANDCC #$BF
    step_checked(&mut cpu, &mut bus); // enter SYNC

    // Assert UNMASKED FIRQ: wakes SYNC and immediately vectors to $FFF6!
    cpu.set_firq(true);
    assert_eq!(step_checked(&mut cpu, &mut bus), 10);
    assert_eq!(cpu.wait_state(), WaitState::Running);
    assert_eq!(cpu.registers().pc, 0xA000);
}

#[test]
fn halt_and_reset_pin_semantics() {
    let code = [0x86, 0x11, 0x86, 0x22];
    let (mut cpu, mut bus) = setup_cpu(&code);

    cpu.set_halt(true);
    assert_eq!(cpu.bus_status(), BusStatus::HaltAck);
    assert_eq!(cpu.bus_status().pins(), (true, true));
    assert_eq!(step_checked(&mut cpu, &mut bus), 1);
    assert_eq!(cpu.registers().pc, 0x8000);

    cpu.set_halt(false);
    step_checked(&mut cpu, &mut bus);
    assert_eq!(cpu.registers().a, 0x11);

    // Hold RESET line low, step idly, then release to fetch $FFFE:$FFFF
    cpu.set_reset(true);
    assert_eq!(step_checked(&mut cpu, &mut bus), 1);
    cpu.set_reset(false);
    assert_eq!(cpu.bus_status(), BusStatus::InterruptAck);
    assert_eq!(step_checked(&mut cpu, &mut bus), 4);
    assert_eq!(cpu.registers().pc, 0x8000);
    assert_eq!(cpu.registers().dp, 0);
    assert_eq!(cpu.registers().cc & (CC_F | CC_I), CC_F | CC_I);
}

// ============================================================================
// 6. Synthetic Williams ADPCM Sound-Board Firmware Integration Test
// ============================================================================

/// Minimal model of the Midway/Williams ADPCM sound board memory map [3]:
/// - `0x0000..=0x1FFF`: 8 KiB SRAM
/// - `0x2000`: ROM bank select (bits 2:0, 8 x 32 KiB)
/// - `0x2400..=0x2401`: YM2151 address / data
/// - `0x2800`: AD7524 8-bit DAC
/// - `0x2C00`: OKI MSM6295 command
/// - `0x3000`: Host command latch read (clears 6809 IRQ)
/// - `0x3400`: OKI sample bank select
/// - `0x3C00`: Talkback latch write
/// - `0x4000..=0xBFFF`: 32 KiB banked ROM
/// - `0xC000..=0xFFFF`: 16 KiB fixed ROM
struct WilliamsAdpcmBus {
    ram: Vec<u8>,
    banked_rom: Vec<u8>, // 8 * 32 KiB
    fixed_rom: Vec<u8>,  // 16 KiB
    rom_bank: u8,
    oki_bank: u8,
    host_latch: u8,
    irq_active: bool,
    firq_active: bool,
    ym_addr: u8,
    ym_writes: Vec<(u8, u8)>,
    oki_cmds: Vec<u8>,
    dac_samples: Vec<u8>,
    talkback: Vec<u8>,
}

impl WilliamsAdpcmBus {
    fn new() -> Self {
        Self {
            ram: vec![0; 0x2000],
            banked_rom: vec![0; 8 * 0x8000],
            fixed_rom: vec![0; 0x4000],
            rom_bank: 0,
            oki_bank: 0,
            host_latch: 0,
            irq_active: false,
            firq_active: false,
            ym_addr: 0,
            ym_writes: Vec::new(),
            oki_cmds: Vec::new(),
            dac_samples: Vec::new(),
            talkback: Vec::new(),
        }
    }

    fn load_fixed(&mut self, addr: u16, bytes: &[u8]) {
        let off = usize::from(addr - 0xC000);
        self.fixed_rom[off..off + bytes.len()].copy_from_slice(bytes);
    }

    fn set_vector(&mut self, vec_addr: u16, target: u16) {
        self.load_fixed(vec_addr, &target.to_be_bytes());
    }
}

impl M6809Bus for WilliamsAdpcmBus {
    fn read(&mut self, addr: u16) -> u8 {
        match addr {
            0x0000..=0x1FFF => self.ram[usize::from(addr)],
            0x2401 => 0x00, // YM2151 not busy
            0x2C00 => 0x01, // OKI channel 0 status
            0x3000..=0x33FF => {
                self.irq_active = false;
                self.host_latch
            }
            0x4000..=0xBFFF => {
                let bank_off = usize::from(self.rom_bank & 7) * 0x8000;
                self.banked_rom[bank_off + usize::from(addr - 0x4000)]
            }
            0xC000..=0xFFFF => self.fixed_rom[usize::from(addr - 0xC000)],
            _ => 0xFF,
        }
    }

    fn write(&mut self, addr: u16, val: u8) {
        match addr {
            0x0000..=0x1FFF => self.ram[usize::from(addr)] = val,
            0x2000..=0x23FF => self.rom_bank = val & 7,
            0x2400 => self.ym_addr = val,
            0x2401 => {
                self.ym_writes.push((self.ym_addr, val));
                if self.ym_addr == 0x14 && (val & 0x30) != 0 {
                    // YM2151 timer IRQ reset bits clear FIRQ
                    self.firq_active = false;
                }
            }
            0x2800..=0x2BFF => self.dac_samples.push(val),
            0x2C00..=0x2FFF => self.oki_cmds.push(val),
            0x3400..=0x37FF => self.oki_bank = val & 7,
            0x3C00..=0x3FFF => self.talkback.push(val),
            _ => {}
        }
    }
}

#[test]
fn williams_adpcm_synthetic_sound_loop() {
    let mut bus = WilliamsAdpcmBus::new();

    // Put a lookup table in ROM bank 3 at 0x4000: [oki_bank=2, oki_cmd=0x85, ym_note=0x3A]
    bus.banked_rom[3 * 0x8000] = 0x02;
    bus.banked_rom[3 * 0x8000 + 1] = 0x85;
    bus.banked_rom[3 * 0x8000 + 2] = 0x3A;

    // Main loop at $C000:
    //   LDS #$1FFF        ; 10 CE 1F FF
    //   LDA #$14          ; 86 14 (YM2151 timer control)
    //   STA $2400         ; B7 24 00
    //   LDA #$05          ; 86 05 (enable timer A)
    //   STA $2401         ; B7 24 01
    //   ANDCC #$AF        ; 1C AF (unmask F & I)
    // loop ($C010):
    //   SYNC              ; 13
    //   BRA loop          ; 20 FD
    let main_prog = [
        0x10, 0xCE, 0x1F, 0xFF, // C000: LDS #$1FFF
        0x86, 0x14, // C004: LDA #$14
        0xB7, 0x24, 0x00, // C006: STA $2400
        0x86, 0x05, // C009: LDA #$05
        0xB7, 0x24, 0x01, // C00B: STA $2401
        0x1C, 0xAF, // C00E: ANDCC #$AF
        0x13, // C010: SYNC
        0x20, 0xFD, // C011: BRA $C010
    ];
    bus.load_fixed(0xC000, &main_prog);

    // Host command IRQ handler at $C100:
    //   LDA $3000         ; B6 30 00 (read host command & ack IRQ)
    //   STA $2000         ; B7 20 00 (select sound ROM bank = command)
    //   LDX #$4000        ; 8E 40 00
    //   LDA ,X+           ; A6 80    (OKI bank from banked ROM)
    //   STA $3400         ; B7 34 00
    //   LDA ,X+           ; A6 80    (OKI phrase cmd)
    //   STA $2C00         ; B7 2C 00
    //   LDB #$28          ; C6 28    (YM2151 KC reg)
    //   STB $2400         ; F7 24 00
    //   LDA ,X+           ; A6 80    (YM2151 note)
    //   STA $2401         ; B7 24 01
    //   STA $3C00         ; B7 3C 00 (talkback echo)
    //   RTI               ; 3B
    let irq_handler = [
        0xB6, 0x30, 0x00, // LDA $3000
        0xB7, 0x20, 0x00, // STA $2000
        0x8E, 0x40, 0x00, // LDX #$4000
        0xA6, 0x80, // LDA ,X+
        0xB7, 0x34, 0x00, // STA $3400
        0xA6, 0x80, // LDA ,X+
        0xB7, 0x2C, 0x00, // STA $2C00
        0xC6, 0x28, // LDB #$28
        0xF7, 0x24, 0x00, // STB $2400
        0xA6, 0x80, // LDA ,X+
        0xB7, 0x24, 0x01, // STA $2401
        0xB7, 0x3C, 0x00, // STA $3C00
        0x3B, // RTI
    ];
    bus.load_fixed(0xC100, &irq_handler);

    // YM2151 FIRQ handler at $C200 (fast frame, saves A via PSHS/PULS):
    //   PSHS A            ; 34 02
    //   LDA #$80          ; 86 80
    //   STA $2800         ; B7 28 00 (write AD7524 DAC)
    //   LDA #$14          ; 86 14
    //   STA $2400         ; B7 24 00
    //   LDA #$35          ; 86 35 (clear YM2151 IRQ flag)
    //   STA $2401         ; B7 24 01
    //   PULS A            ; 35 02
    //   RTI               ; 3B
    let firq_handler = [
        0x34, 0x02, // PSHS A
        0x86, 0x80, // LDA #$80
        0xB7, 0x28, 0x00, // STA $2800
        0x86, 0x14, // LDA #$14
        0xB7, 0x24, 0x00, // STA $2400
        0x86, 0x35, // LDA #$35
        0xB7, 0x24, 0x01, // STA $2401
        0x35, 0x02, // PULS A
        0x3B, // RTI
    ];
    bus.load_fixed(0xC200, &firq_handler);

    bus.set_vector(VEC_RESET, 0xC000);
    bus.set_vector(VEC_IRQ, 0xC100);
    bus.set_vector(VEC_FIRQ, 0xC200);

    let mut cpu = M6809::power_on(M6809Config::MC6809E);
    cpu.reset(&mut bus);

    // Boot up to SYNC
    for _ in 0..7 {
        cpu.step(&mut bus);
    }
    assert_eq!(cpu.wait_state(), WaitState::Sync);
    assert_eq!(bus.ym_writes, vec![(0x14, 0x05)]);

    // Host sends sound command 0x03 via IRQ
    bus.host_latch = 0x03;
    bus.irq_active = true;
    cpu.set_irq(true);

    for _ in 0..20 {
        cpu.set_irq(bus.irq_active);
        cpu.set_firq(bus.firq_active);
        cpu.step(&mut bus);
        if cpu.wait_state() == WaitState::Sync {
            break;
        }
    }
    assert_eq!(cpu.wait_state(), WaitState::Sync);
    assert!(!bus.irq_active);
    assert_eq!(bus.rom_bank, 3);
    assert_eq!(bus.oki_bank, 2);
    assert_eq!(bus.oki_cmds, vec![0x85]);
    assert_eq!(bus.talkback, vec![0x3A]);
    assert_eq!(bus.ym_writes, vec![(0x14, 0x05), (0x28, 0x3A)]);

    // YM2151 asserts FIRQ -> writes DAC and clears YM2151 IRQ
    bus.firq_active = true;
    cpu.set_firq(true);
    for _ in 0..20 {
        cpu.set_irq(bus.irq_active);
        cpu.set_firq(bus.firq_active);
        cpu.step(&mut bus);
        if cpu.wait_state() == WaitState::Sync {
            break;
        }
    }
    assert_eq!(cpu.wait_state(), WaitState::Sync);
    assert!(!bus.firq_active);
    assert_eq!(bus.dac_samples, vec![0x80]);
    assert_eq!(
        bus.ym_writes,
        vec![(0x14, 0x05), (0x28, 0x3A), (0x14, 0x35)]
    );
    assert_eq!(cpu.registers().s, 0x1FFF, "stack balanced after IRQ + FIRQ");
}

// ============================================================================
// 7. M689 Savestate Round-Trip, Determinism & Schema Lock
// ============================================================================

struct VecPut<'a>(&'a mut Vec<u8>);

impl top_state::Put for VecPut<'_> {
    fn put(&mut self, bytes: &[u8]) {
        self.0.extend_from_slice(bytes);
    }
}

#[test]
fn m689_savestate_roundtrip_and_cut_determinism() {
    let code = [
        0x10, 0xCE, 0x04, 0x00, // LDS #$0400
        0xCC, 0x01, 0x23, // LDD #$0123
        0x8E, 0x02, 0x00, // LDX #$0200
        0xC3, 0x00, 0x11, // ADDD #$0011
        0xED, 0x81, // STD ,X++
        0x8C, 0x02, 0x08, // CMPX #$0208
        0x26, 0xF6, // BNE -10 (loop 4 times)
        0x13, // SYNC
    ];
    let (mut cpu_a, mut bus_a) = setup_cpu(&code);
    let (mut cpu_b, mut bus_b) = setup_cpu(&code);

    // Run halfway through the loop
    for _ in 0..9 {
        step_checked(&mut cpu_a, &mut bus_a);
        step_checked(&mut cpu_b, &mut bus_b);
    }

    // Save scalars from cpu_a, serialize through top-state Pod wire format, restore into fresh cpu_c
    let mut saved = M6809State::POWER_ON;
    cpu_a.save_scalars(&mut saved);
    M6809::validate(&saved, cpu_a.config()).expect("valid state");

    let mut wire = Vec::new();
    top_state::Pod::put(&saved, &mut VecPut(&mut wire));
    assert_eq!(wire.len(), <M6809State as top_state::Pod>::WIRE_LEN);

    let mut restored_scalars = M6809State::POWER_ON;
    let mut slice: &[u8] = &wire;
    top_state::Pod::get(&mut restored_scalars, &mut slice).expect("decode scalars");
    assert!(slice.is_empty());
    M6809::validate(&restored_scalars, &M6809Config::MC6809E).expect("validate restored");

    let mut cpu_c = M6809::power_on(M6809Config::MC6809E);
    cpu_c.load_scalars(&restored_scalars);
    assert_eq!(cpu_c, cpu_a);

    // Continue both uninterrupted cpu_b and restored cpu_c to SYNC
    let mut bus_c = TestBus::new();
    bus_c.mem.copy_from_slice(&bus_a.mem);

    for _ in 0..20 {
        let cb = step_checked(&mut cpu_b, &mut bus_b);
        let cc = step_checked(&mut cpu_c, &mut bus_c);
        assert_eq!(cb, cc);
        assert_eq!(cpu_b, cpu_c);
    }
    assert_eq!(cpu_c.wait_state(), WaitState::Sync);
    assert_eq!(bus_b.mem[0x0200..0x0208], bus_c.mem[0x0200..0x0208]);
}

#[test]
fn m689_validation_rejects_inconsistent_scalars() {
    let mut bad_nmi = M6809State::POWER_ON;
    bad_nmi.nmi_armed = false;
    bad_nmi.nmi_pending = true;
    assert_eq!(
        M6809::validate(&bad_nmi, &M6809Config::MC6809E),
        Err(StateError::InvalidScalar)
    );

    let mut bad_reset = M6809State::POWER_ON;
    bad_reset.reset_line = true;
    bad_reset.wait_state = WaitState::Sync;
    assert_eq!(
        M6809::validate(&bad_reset, &M6809Config::MC6809E),
        Err(StateError::InvalidScalar)
    );
}

#[test]
fn standalone_state_layout_is_registered() {
    let lock = include_str!("../../../schemas/shared.lock");
    let digest = top_state::file::layout::<M6809State>();
    let row = format!("4d363839 {} {digest:016x}", M6809::VERSION);
    assert!(
        lock.lines().any(|entry| entry == row),
        "missing row in schemas/shared.lock: {row}"
    );
}

#[test]
fn all_16_branch_conditions_short_and_long() {
    // Test every short (0x20..=0x2F) and long (0x10 0x20..=0x2F) condition across all 16 NZVC states.
    for nzvc in 0u8..16 {
        let n = (nzvc & CC_N) != 0;
        let z = (nzvc & CC_Z) != 0;
        let v = (nzvc & CC_V) != 0;
        let c = (nzvc & CC_C) != 0;
        let expected = [
            true,           // 0 BRA
            false,          // 1 BRN
            !(c || z),      // 2 BHI
            c || z,         // 3 BLS
            !c,             // 4 BCC/BHS
            c,              // 5 BCS/BLO
            !z,             // 6 BNE
            z,              // 7 BEQ
            !v,             // 8 BVC
            v,              // 9 BVS
            !n,             // A BPL
            n,              // B BMI
            n == v,         // C BGE
            n != v,         // D BLT
            !z && (n == v), // E BGT
            z || (n != v),  // F BLE
        ];
        for (cond, &want_taken) in expected.iter().enumerate() {
            let cond_u8 = u8::try_from(cond).unwrap();
            // Short branch: +$10
            let (mut cpu, mut bus) = setup_cpu(&[0x20 | cond_u8, 0x10]);
            let mut regs = cpu.registers();
            regs.cc = nzvc;
            cpu.set_registers(regs);
            assert_eq!(step_checked(&mut cpu, &mut bus), 3);
            let want_pc = if want_taken { 0x8012 } else { 0x8002 };
            assert_eq!(
                cpu.registers().pc,
                want_pc,
                "short cond {cond_u8:X} nzvc={nzvc:X}"
            );

            // Long branch: +$0123
            let (mut cpu, mut bus) = setup_cpu(&[0x10, 0x20 | cond_u8, 0x01, 0x23]);
            let mut regs = cpu.registers();
            regs.cc = nzvc;
            cpu.set_registers(regs);
            let want_cycles = if want_taken { 6 } else { 5 };
            assert_eq!(step_checked(&mut cpu, &mut bus), want_cycles);
            let want_pc = if want_taken { 0x8127 } else { 0x8004 };
            assert_eq!(
                cpu.registers().pc,
                want_pc,
                "long cond {cond_u8:X} nzvc={nzvc:X}"
            );
        }
    }
}

#[test]
fn b_accumulator_alu_jmp_jsr_bsr_and_direct_indexed_rmw() {
    let code = [
        0xC6, 0x20, // 8000: LDB #$20 (2)
        0xCB, 0x15, // 8002: ADDB #$15 -> 0x35 (2)
        0xC0, 0x05, // 8004: SUBB #$05 -> 0x30 (2)
        0xC1, 0x30, // 8006: CMPB #$30 -> Z=1 (2)
        0xC4, 0x0F, // 8008: ANDB #$0F -> 0x00 (2)
        0xCA, 0xA5, // 800A: ORB #$A5 -> 0xA5 (2)
        0xC8, 0xFF, // 800C: EORB #$FF -> 0x5A (2)
        0xC5, 0x50, // 800E: BITB #$50 -> Z=0, B unchanged (2)
        0xD7, 0x40, // 8010: STB <$40 (4)
        0x0C, 0x40, // 8012: INC <$40 -> 0x5B (6)
        0x0A, 0x40, // 8014: DEC <$40 -> 0x5A (6)
        0x00, 0x40, // 8016: NEG <$40 -> 0xA6 (6)
        0x8D, 0x06, // 8018: BSR +6 -> 8020 (7)
        0xBD, 0x80, 0x21, // 801A: JSR $8021 (8)
        0x7E, 0x80, 0x30, // 801D: JMP $8030 (4)
        0x39, // 8020: RTS (5)
        0x39, // 8021: RTS (5)
    ];
    let (mut cpu, mut bus) = setup_cpu(&code);
    let mut r = cpu.registers();
    r.s = 0x1000;
    cpu.set_registers(r);

    for _ in 0..8 {
        assert_eq!(step_checked(&mut cpu, &mut bus), 2);
    }
    assert_eq!(cpu.registers().b, 0x5A);
    assert_eq!(step_checked(&mut cpu, &mut bus), 4); // STB <$40
    assert_eq!(bus.mem[0x0040], 0x5A);
    assert_eq!(step_checked(&mut cpu, &mut bus), 6); // INC <$40
    assert_eq!(bus.mem[0x0040], 0x5B);
    assert_eq!(step_checked(&mut cpu, &mut bus), 6); // DEC <$40
    assert_eq!(bus.mem[0x0040], 0x5A);
    assert_eq!(step_checked(&mut cpu, &mut bus), 6); // NEG <$40
    assert_eq!(bus.mem[0x0040], 0xA6);

    assert_eq!(step_checked(&mut cpu, &mut bus), 7); // BSR
    assert_eq!(cpu.registers().pc, 0x8020);
    assert_eq!(step_checked(&mut cpu, &mut bus), 5); // RTS
    assert_eq!(cpu.registers().pc, 0x801A);

    assert_eq!(step_checked(&mut cpu, &mut bus), 8); // JSR ext
    assert_eq!(cpu.registers().pc, 0x8021);
    assert_eq!(step_checked(&mut cpu, &mut bus), 5); // RTS
    assert_eq!(cpu.registers().pc, 0x801D);

    assert_eq!(step_checked(&mut cpu, &mut bus), 4); // JMP ext
    assert_eq!(cpu.registers().pc, 0x8030);
}

#[test]
fn inc_dec_neg_rol_edge_flags_and_prefix_chaining() {
    let code = [
        0x1C, 0xFE, // ANDCC #$FE (C=0)
        0x86, 0x7F, // LDA #$7F
        0x4C, // INCA -> 0x80, N=1, V=1, C still 0
        0x4A, // DECA -> 0x7F, N=0, V=1, C still 0
        0x86, 0x80, // LDA #$80
        0x40, // NEGA -> 0x80, N=1, V=1, C=1
        0x49, // ROLA (0x80 with C=1) -> 0x01, N=0, V=1, C=1
        0x10, 0x10, 0x8E, 0xBE, 0xEF, // repeated 0x10 prefix -> LDY #$BEEF (5 cycles)
    ];
    let (mut cpu, mut bus) = setup_cpu(&code);

    step_checked(&mut cpu, &mut bus); // ANDCC
    step_checked(&mut cpu, &mut bus); // LDA #$7F
    step_checked(&mut cpu, &mut bus); // INCA
    assert_eq!(cpu.registers().a, 0x80);
    assert_eq!(
        cpu.registers().cc & (CC_N | CC_Z | CC_V | CC_C),
        CC_N | CC_V
    );

    step_checked(&mut cpu, &mut bus); // DECA
    assert_eq!(cpu.registers().a, 0x7F);
    assert_eq!(cpu.registers().cc & (CC_N | CC_Z | CC_V | CC_C), CC_V);

    step_checked(&mut cpu, &mut bus); // LDA #$80
    step_checked(&mut cpu, &mut bus); // NEGA
    assert_eq!(cpu.registers().a, 0x80);
    assert_eq!(
        cpu.registers().cc & (CC_N | CC_Z | CC_V | CC_C),
        CC_N | CC_V | CC_C
    );

    step_checked(&mut cpu, &mut bus); // ROLA
    assert_eq!(cpu.registers().a, 0x01);
    assert_eq!(
        cpu.registers().cc & (CC_N | CC_Z | CC_V | CC_C),
        CC_V | CC_C
    );

    // Repeated 0x10 prefix: 2 prefix fetches + 1 op + 2 imm16 = 5 cycles
    assert_eq!(step_checked(&mut cpu, &mut bus), 5);
    assert_eq!(cpu.registers().y, 0xBEEF);
}
