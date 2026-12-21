// SPDX-License-Identifier: MPL-2.0
//! Unit tests for `top-upd77c25` covering all core fixtures from
//! `crates/top-core/src/snes/chips/nec_dsp.rs` §Fixture list.

use alloc::{vec, vec::Vec};
use top_state::Pod;

use crate::{
    Core, Flags, Memory, SR_DMA, SR_DRC, SR_DRS, SR_EI, SR_RQM, SR_SIC, SR_SOC, SR_USF0, SR_USF1,
    Variant, disassemble, disassemble_bytes, multiply_product, pack_program_word,
    unpack_program_word,
};

struct TestMem {
    prog: Vec<u32>,
    data_rom: Vec<u16>,
    ram: Vec<u16>,
}

impl TestMem {
    fn new(variant: Variant) -> Self {
        Self {
            prog: vec![0; variant.prog_words()],
            data_rom: vec![0; variant.data_rom_words()],
            ram: vec![0; variant.data_ram_words()],
        }
    }
}

impl Memory for TestMem {
    fn read_prog(&self, word_addr: u16) -> u32 {
        self.prog[usize::from(word_addr)]
    }

    fn read_data_rom(&self, word_addr: u16) -> u16 {
        self.data_rom[usize::from(word_addr)]
    }

    fn read_ram(&self, word_addr: u16) -> u16 {
        self.ram[usize::from(word_addr)]
    }

    fn write_ram(&mut self, word_addr: u16, value: u16) {
        self.ram[usize::from(word_addr)] = value;
    }
}

#[allow(clippy::too_many_arguments)] // Mirrors the 8 architectural OP/RT bitfields directly.
const fn enc_op_rt(
    is_rt: bool,
    p_sel: u8,
    alu: u8,
    select_b: bool,
    dpl: u8,
    dphm: u8,
    rpdcr: bool,
    src: u8,
    dst: u8,
) -> u32 {
    let class = if is_rt { 1u32 } else { 0u32 };
    let p = u32::from_le_bytes([p_sel & 3, 0, 0, 0]);
    let a = u32::from_le_bytes([alu & 0xF, 0, 0, 0]);
    let asl = if select_b { 1u32 } else { 0u32 };
    let dl = u32::from_le_bytes([dpl & 3, 0, 0, 0]);
    let dh = u32::from_le_bytes([dphm & 0xF, 0, 0, 0]);
    let rp = if rpdcr { 1u32 } else { 0u32 };
    let s = u32::from_le_bytes([src & 0xF, 0, 0, 0]);
    let d = u32::from_le_bytes([dst & 0xF, 0, 0, 0]);
    (class << 22)
        | (p << 20)
        | (a << 16)
        | (asl << 15)
        | (dl << 13)
        | (dh << 9)
        | (rp << 8)
        | (s << 4)
        | d
}

const fn enc_ld(imm: u16, dst: u8) -> u32 {
    let [lo, hi] = imm.to_le_bytes();
    let w = u32::from_le_bytes([lo, hi, 0, 0]);
    let d = u32::from_le_bytes([dst & 0xF, 0, 0, 0]);
    (3u32 << 22) | (w << 6) | d
}

const fn enc_jp(brch: u16, page: u8, na: u16) -> u32 {
    let [blo, bhi] = (brch & 0x1FF).to_le_bytes();
    let b = u32::from_le_bytes([blo, bhi, 0, 0]);
    let [nlo, nhi] = (na & 0x7FF).to_le_bytes();
    let n = u32::from_le_bytes([nlo, nhi, 0, 0]);
    let p = u32::from_le_bytes([page & 3, 0, 0, 0]);
    (2u32 << 22) | (b << 13) | (n << 2) | p
}

#[test]
fn decode_and_ordering_fixture() {
    let mut mem = TestMem::new(Variant::Upd7725);
    let mut core = Core::power_on();

    // Seed A = $0002, then INC A while moving pre-ALU A to TR -> A=$0003, TR=$0002.
    mem.prog[0] = enc_ld(0x0002, 0x1);
    mem.prog[1] = enc_op_rt(false, 0, 0x9, false, 0, 0, false, 0x1, 0x3);
    // Repeat with A as destination: INC A while moving pre-ALU A ($0003) to A.
    // Move destination wins value ($0003) while ALU flags come from $0004 (Z=0, S0=0).
    mem.prog[2] = enc_ld(0x7FFF, 0x1);
    mem.prog[3] = enc_op_rt(false, 0, 0x9, false, 0, 0, false, 0x1, 0x1);
    // LD with bits 5:4 set reaches the same destination.
    mem.prog[4] = enc_ld(0xBEEF, 0xE) | (0x3 << 4);
    // CALL to 0x10; RT at 0x10 writes destination TR before returning to 0x06.
    mem.prog[5] = enc_jp(0x140, 0, 0x10);
    mem.prog[0x10] = enc_op_rt(true, 0, 0x0, false, 0, 0, false, 0x0, 0x3);
    // Discarded move from DR (src 8, dst 0) raises RQM.
    mem.prog[6] = enc_op_rt(false, 0, 0x0, false, 0, 0, false, 0x8, 0x0);
    // Paired K/L loads (dst 0xB loads K and L from data ROM[RP]; dst 0xC loads L and K from RAM[DP|0x40]).
    mem.data_rom[0x05] = 0x1234;
    mem.ram[0x42] = 0x5678;
    mem.prog[7] = enc_ld(0x0005, 0x5); // RP = 5
    mem.prog[8] = enc_ld(0x0002, 0x4); // DP = 2
    mem.prog[9] = enc_ld(0x1111, 0xB); // K = 0x1111, L = data_rom[5] = 0x1234
    mem.prog[10] = enc_ld(0x2222, 0xC); // L = 0x2222, K = ram[2 | 0x40] = 0x5678

    core.step(Variant::Upd7725, &mut mem);
    assert_eq!(core.a, 0x0002);
    core.step(Variant::Upd7725, &mut mem);
    assert_eq!(core.a, 0x0003);
    assert_eq!(core.tr, 0x0002);

    core.step(Variant::Upd7725, &mut mem);
    assert_eq!(core.a, 0x7FFF);
    core.step(Variant::Upd7725, &mut mem);
    // Pre-ALU A ($7FFF) wins value write, while flags reflect $7FFF + 1 = $8000.
    assert_eq!(core.a, 0x7FFF);
    assert!(core.flags_a.ov0());
    assert!(core.flags_a.ov1());
    assert!(core.flags_a.s0());
    assert!(core.flags_a.s1());

    core.step(Variant::Upd7725, &mut mem);
    assert_eq!(core.trb, 0xBEEF);

    core.step(Variant::Upd7725, &mut mem);
    assert_eq!(core.pc, 0x10);
    core.step(Variant::Upd7725, &mut mem);
    assert_eq!(core.tr, 0xBEEF);
    assert_eq!(core.pc, 0x06);

    assert_eq!(core.sr & SR_RQM, 0);
    core.step(Variant::Upd7725, &mut mem);
    assert_ne!(core.sr & SR_RQM, 0);

    core.step(Variant::Upd7725, &mut mem);
    core.step(Variant::Upd7725, &mut mem);
    core.step(Variant::Upd7725, &mut mem);
    assert_eq!(core.k, 0x1111);
    assert_eq!(core.l, 0x1234);
    core.step(Variant::Upd7725, &mut mem);
    assert_eq!(core.l, 0x2222);
    assert_eq!(core.k, 0x5678);
}

#[test]
fn alu_and_flags_fixture() {
    let mut mem = TestMem::new(Variant::Upd7725);
    let mut core = Core::power_on();

    // $7FFF + 1 -> $8000 with OV0=OV1=S0=S1=1, C=Z=0.
    mem.prog[0] = enc_ld(0x7FFF, 0x1);
    mem.prog[1] = enc_op_rt(false, 0, 0x9, false, 0, 0, false, 0x0, 0x0);
    // Add $8000 next -> $0000 with OV0=1, OV1=0, C=1, Z=1, S0=0, S1=1.
    mem.prog[2] = enc_ld(0x8000, 0x3); // TR = $8000
    mem.prog[3] = enc_op_rt(false, 1, 0x5, false, 0, 0, false, 0x3, 0x0); // ADD A, TR

    for _ in 0..2 {
        core.step(Variant::Upd7725, &mut mem);
    }
    assert_eq!(core.a, 0x8000);
    assert_eq!(
        core.flags_a,
        Flags::from_parts(false, false, true, true, true, true)
    );

    for _ in 0..2 {
        core.step(Variant::Upd7725, &mut mem);
    }
    assert_eq!(core.a, 0x0000);
    assert_eq!(
        core.flags_a,
        Flags::from_parts(true, true, true, false, false, true)
    );

    // SGN (move source 7) reads $8000 - A.S1 = $7FFF when A.S1 = 1, even when OP selects B.
    mem.prog[4] = enc_op_rt(false, 1, 0x0, true, 0, 0, false, 0x7, 0x3); // MOV TR, SGN (asl=B)
    core.step(Variant::Upd7725, &mut mem);
    assert_eq!(core.tr, 0x7FFF);

    // ADC with A=$0000, right=$FFFF, B.C=1 -> $0000 with C=1, and SBB -> $0000 with borrow C=1.
    core.flags_b = Flags::from_parts(true, false, false, false, false, false);
    mem.prog[5] = enc_ld(0x0000, 0x1);
    mem.prog[6] = enc_ld(0xFFFF, 0x3);
    mem.prog[7] = enc_op_rt(false, 1, 0x7, false, 0, 0, false, 0x3, 0x0); // ADC A, TR
    mem.prog[8] = enc_op_rt(false, 1, 0x6, false, 0, 0, false, 0x3, 0x0); // SBB A, TR

    for _ in 0..3 {
        core.step(Variant::Upd7725, &mut mem);
    }
    assert_eq!(core.a, 0x0000);
    assert!(core.flags_a.c());
    assert!(core.flags_a.z());
    // B flags must remain untouched.
    assert!(core.flags_b.c());

    core.step(Variant::Upd7725, &mut mem);
    assert_eq!(core.a, 0x0000);
    assert!(core.flags_a.c());
    assert!(core.flags_a.z());
    // A.S1 is now 0 -> SGN returns $8000.
    mem.prog[9] = enc_op_rt(false, 1, 0x0, true, 0, 0, false, 0x7, 0x3);
    core.step(Variant::Upd7725, &mut mem);
    assert_eq!(core.tr, 0x8000);

    // Exercise remaining ALU ops: OR, AND, XOR, SUB, DEC, CMP, SHR1, SHL1, SHL2, SHL4, XCHG.
    let mut c = Core::power_on();
    c.a = 0x1234;
    c.tr = 0x0F0F;
    c.flags_b = Flags::from_parts(true, false, false, false, false, false);
    let ops = [
        (0x1u8, 0x1F3Fu16, false), // OR
        (0x2, 0x0F0F, false),      // AND with TR
        (0x3, 0x0000, false),      // XOR with TR
        (0xA, 0xFFFF, false),      // CMP
        (0xB, 0xFFFF, true),       // SHR1 -> C=1
        (0xC, 0xFFFF, true),       // SHL1 with B.C=1 -> C=1
        (0xD, 0xFFFF, false),      // SHL2 fill ones
        (0xE, 0xFFFF, false),      // SHL4 fill ones
        (0x8, 0xFFFE, false),      // DEC
        (0xF, 0xFEFF, false),      // XCHG
    ];
    for (idx, (alu_op, expected, exp_c)) in ops.into_iter().enumerate() {
        mem.prog[idx] = enc_op_rt(false, 1, alu_op, false, 0, 0, false, 0x3, 0x0);
        c.pc = u16::try_from(idx).expect("small test index");
        c.step(Variant::Upd7725, &mut mem);
        assert_eq!(c.a, expected);
        assert_eq!(c.flags_a.c(), exp_c);
    }
}

#[test]
fn multiply_and_pointers_fixture() {
    assert_eq!(multiply_product(0xFFFE, 0x0003), (0xFFFF, 0xFFF4));
    assert_eq!(multiply_product(0x8000, 0x8000), (0x8000, 0x0000));

    let mut mem = TestMem::new(Variant::Upd96050);
    let mut core = Core::power_on();

    // Load K = -2, then in one OP add previous M (0) to A while moving L = 3,
    // then on the following OP add new M ($FFFF) and N ($FFF4).
    mem.prog[0] = enc_ld(0xFFFE, 0xA); // K = -2
    mem.prog[1] = enc_ld(0x0003, 0x3); // TR = 3
    mem.prog[2] = enc_op_rt(false, 2, 0x5, false, 0, 0, false, 0x3, 0xD); // ADD A, M; MOV L, TR
    mem.prog[3] = enc_op_rt(false, 2, 0x5, false, 0, 0, false, 0x0, 0x0); // ADD A, M
    mem.prog[4] = enc_op_rt(false, 3, 0x5, true, 0, 0, false, 0x0, 0x0); // ADD B, N

    for _ in 0..3 {
        core.step(Variant::Upd96050, &mut mem);
    }
    assert_eq!(core.a, 0x0000);
    assert_eq!(core.m, 0xFFFF);
    assert_eq!(core.n, 0xFFF4);

    core.step(Variant::Upd96050, &mut mem);
    assert_eq!(core.a, 0xFFFF);
    core.step(Variant::Upd96050, &mut mem);
    assert_eq!(core.b, 0xFFF4);

    // RP decrement from zero wraps on data ROM access to last word ($7FF on uPD96050).
    mem.data_rom[0] = 0xAA00;
    mem.data_rom[0x7FF] = 0xBBFF;
    core.rp = 0;
    mem.prog[5] = enc_op_rt(false, 0, 0x0, false, 0, 0, true, 0x6, 0x3); // MOV TR, ROM; RP--
    mem.prog[6] = enc_op_rt(false, 0, 0x0, false, 0, 0, false, 0x6, 0xE); // MOV TRB, ROM
    core.step(Variant::Upd96050, &mut mem);
    assert_eq!(core.tr, 0xAA00);
    assert_eq!(core.rp, 0xFFFF);
    core.step(Variant::Upd96050, &mut mem);
    assert_eq!(core.trb, 0xBBFF);

    // DP $AF -> $A0 on nibble increment, then $F0 on XOR mask 5.
    core.dp = 0x00AF;
    mem.prog[7] = enc_op_rt(false, 0, 0x0, false, 1, 0, false, 0x0, 0x0); // DP++
    mem.prog[8] = enc_op_rt(false, 0, 0x0, false, 0, 5, false, 0x0, 0x0); // DP ^= $50
    core.step(Variant::Upd96050, &mut mem);
    assert_eq!(core.dp, 0x00A0);
    core.step(Variant::Upd96050, &mut mem);
    assert_eq!(core.dp, 0x00F0);

    // On uPD96050 compare keep vs increment starting at $3AF -> $3AF vs $0A0.
    core.dp = 0x03AF;
    mem.prog[9] = enc_op_rt(false, 0, 0x0, false, 0, 0, false, 0x0, 0x0); // keep
    mem.prog[10] = enc_op_rt(false, 0, 0x0, false, 1, 0, false, 0x0, 0x0); // increment
    core.step(Variant::Upd96050, &mut mem);
    assert_eq!(core.dp, 0x03AF);
    core.step(Variant::Upd96050, &mut mem);
    assert_eq!(core.dp, 0x00A0);

    // Destination DP / RP overrides pointer updates.
    core.dp = 0x0010;
    core.rp = 0x0020;
    mem.prog[11] = enc_op_rt(false, 0, 0x0, false, 1, 0xF, false, 0x1, 0x4); // MOV DP, A
    mem.prog[12] = enc_op_rt(false, 0, 0x0, false, 0, 0, true, 0x2, 0x5); // MOV RP, B
    core.step(Variant::Upd96050, &mut mem);
    assert_eq!(core.dp, core.a);
    core.step(Variant::Upd96050, &mut mem);
    assert_eq!(core.rp, core.b);
}

#[test]
fn control_flow_and_stack_wrap_fixture() {
    // uPD7725 depth-4 circular return stack overwrite check.
    let mut mem = TestMem::new(Variant::Upd7725);
    let mut core = Core::power_on();
    for i in 0..5u16 {
        let base = i * 4;
        mem.prog[usize::from(base)] = enc_jp(0x140, 0, base + 4);
    }
    // At word 20, execute 5 RTs.
    for i in 0..5usize {
        mem.prog[20 + i] = enc_op_rt(true, 0, 0, false, 0, 0, false, 0, 0);
    }
    for _ in 0..5 {
        core.step(Variant::Upd7725, &mut mem);
    }
    assert_eq!(core.pc, 20);
    // Stack entries: [17 (overwrote 1), 5, 9, 13], sp = 1.
    assert_eq!(core.stack[0..4], [17, 5, 9, 13]);
    assert_eq!(core.sp, 1);

    // Pop: expects 17, then manually return to 21..23 to observe 13, 9, 5.
    core.step(Variant::Upd7725, &mut mem);
    assert_eq!(core.pc, 17);
    core.pc = 21;
    core.step(Variant::Upd7725, &mut mem);
    assert_eq!(core.pc, 13);
    core.pc = 22;
    core.step(Variant::Upd7725, &mut mem);
    assert_eq!(core.pc, 9);
    core.pc = 23;
    core.step(Variant::Upd7725, &mut mem);
    assert_eq!(core.pc, 5);

    // uPD96050 depth-8 stack wrap and conditional branch at $1FFF taking bit 13 from advanced PC ($2000).
    let mut mem96 = TestMem::new(Variant::Upd96050);
    let mut core96 = Core::power_on();
    for i in 0..9u16 {
        let base = i * 4;
        mem96.prog[usize::from(base)] = enc_jp(0x140, 0, base + 4);
    }
    for _ in 0..9 {
        core96.step(Variant::Upd96050, &mut mem96);
    }
    assert_eq!(core96.stack, [33, 5, 9, 13, 17, 21, 25, 29]);
    assert_eq!(core96.sp, 1);

    // Conditional JNRQM at $1FFF with RQM=0 jumps into high half ($2000 | target).
    core96.pc = 0x1FFF;
    core96.sr = 0;
    mem96.prog[0x1FFF] = enc_jp(0x0BC, 1, 0x0042);
    core96.step(Variant::Upd96050, &mut mem96);
    assert_eq!(core96.pc, 0x2000 | (1 << 11) | 0x0042);

    // Fetch wrap at end of ROM for both geometries.
    core.pc = 0x07FF;
    mem.prog[0x07FF] = 0;
    core.step(Variant::Upd7725, &mut mem);
    assert_eq!(core.pc, 0x0000);

    core96.pc = 0x3FFF;
    mem96.prog[0x3FFF] = 0;
    core96.step(Variant::Upd96050, &mut mem96);
    assert_eq!(core96.pc, 0x0000);

    // Serial branch tests use SIC/SOC in Mesen2 baseline.
    core96.pc = 0x0010;
    core96.sr = SR_SIC | SR_SOC;
    mem96.prog[0x0010] = enc_jp(0x0B6, 0, 0x0050); // JSIAK
    mem96.prog[0x0050] = enc_jp(0x0BA, 0, 0x0060); // JSOAK
    core96.step(Variant::Upd96050, &mut mem96);
    assert_eq!(core96.pc, 0x0050);
    core96.step(Variant::Upd96050, &mut mem96);
    assert_eq!(core96.pc, 0x0060);
}

#[test]
fn dr_sr_handshake_and_pod_roundtrip() {
    let mut mem = TestMem::new(Variant::Upd7725);
    let mut core = Core::power_on();

    // Publish DR=$1234 in 16-bit mode: SR=$80 -> read $34 -> SR=$90 -> read $12 -> SR=$00.
    mem.prog[0] = enc_ld(0x1234, 0x6); // LD DR, #$1234 (raises RQM)
    core.step(Variant::Upd7725, &mut mem);
    assert_eq!(core.read_sr(), 0x80);
    assert_eq!(core.peek_dr(), 0x34);
    assert_eq!(core.read_dr(), 0x34);
    assert_eq!(core.read_sr(), 0x90);
    assert_eq!(core.read_dr(), 0x12);
    assert_eq!(core.read_sr(), 0x00);

    // Reverse direction mid-word: read low byte then write high byte, preserving low lane.
    core.dr = 0x1234;
    core.sr = SR_RQM;
    assert_eq!(core.read_dr(), 0x34);
    assert_ne!(core.sr & SR_DRS, 0);
    core.write_dr(0xAB);
    assert_eq!(core.dr, 0xAB34);
    assert_eq!(core.sr & (SR_DRS | SR_RQM), 0);

    // 8-bit mode (DRC=1): single read clears RQM; SR write from host ignored; DSP SR write preserves RQM/DRS/reserved.
    core.sr = SR_RQM | SR_DRC;
    core.dr = 0x5678;
    core.write_sr(0xFF);
    assert_eq!(core.read_sr(), 0x84);
    assert_eq!(core.read_dr(), 0x78);
    assert_eq!(core.read_sr(), 0x04);

    // DSP write to SR preserves bits 15, 12, and 6:2.
    core.sr = SR_RQM | SR_DRS;
    mem.prog[1] = enc_ld(0xFFFF, 0x7);
    core.step(Variant::Upd7725, &mut mem);
    assert_eq!(
        core.sr,
        SR_RQM | SR_DRS | SR_USF1 | SR_USF0 | SR_DMA | SR_DRC | SR_SOC | SR_SIC | SR_EI | 0x0003
    );

    // Disassembly and canonical 3-byte packing roundtrip.
    let word = enc_ld(0x1234, 0x6);
    let packed = pack_program_word(word);
    assert_eq!(unpack_program_word(packed), word);
    assert_eq!(disassemble(Variant::Upd7725, 0, word), "LD DR, #$1234");
    assert_eq!(
        disassemble_bytes(Variant::Upd7725, 0, &packed).as_deref(),
        Some("LD DR, #$1234")
    );

    // POD validation rejects invalid PC/SP/flags/reserved SR bits.
    assert!(core.valid(Variant::Upd7725));
    let mut bad = core;
    bad.pc = 0x0800;
    assert!(!bad.valid(Variant::Upd7725));
    assert!(bad.valid(Variant::Upd96050));
    bad = core;
    bad.sp = 4;
    assert!(!bad.valid(Variant::Upd7725));
    assert!(bad.valid(Variant::Upd96050));
    bad = core;
    bad.sr |= 0x0004;
    assert!(!bad.valid(Variant::Upd7725));
    const { assert!(Core::WIRE_LEN > 0) };
}
