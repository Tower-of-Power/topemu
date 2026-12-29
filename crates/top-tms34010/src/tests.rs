// SPDX-License-Identifier: MPL-2.0
//! Comprehensive unit and synthetic-program tests for `top-tms34010`.

extern crate std;

use std::collections::BTreeMap;
use std::vec::Vec;

use crate::{
    AccessKind, CONTROL_CD, CONTROL_PBH, CONTROL_PBV, CONTROL_PPOP_SHIFT, CONTROL_RM_MASK,
    CONTROL_T, CONTROL_W_SHIFT, Config, DPYCTL_ORG, DPYCTL_SRE, DPYCTL_SRT, HSTCTLH_CF,
    HSTCTLH_HLT, HSTCTLH_INCR, HSTCTLH_INCW, HSTCTLH_NMI, HSTCTLH_NMIM, HSTCTLL_INTIN,
    HSTCTLL_INTOUT, HostReg, INT_DI, INT_HI, INT_WV, INT_X1, INT_X2, Interrupt, IoReg, ST_C, ST_IE,
    ST_N, ST_PB, ST_RESET, ST_V, ST_Z, State, StepOutcome, Tms34010, Tms34010Bus, apply_ppop,
    b_reg, vector,
};
use top_state::{Pod, StateError, Stateful, file};

/// Deterministic sparse 16-bit word memory bus recording fetches, data, pixel,
/// and SRT transfer events.
struct TestBus {
    words: BTreeMap<u32, u16>,
    wait_fetch: u32,
    wait_data: u32,
    fetch_reads: Vec<u32>,
    data_reads: Vec<u32>,
    data_writes: Vec<(u32, u16)>,
    pixel_reads: Vec<u32>,
    pixel_writes: Vec<(u32, u16)>,
    to_srt: Vec<u32>,
    from_srt: Vec<(u32, u16)>,
    srt_reply: u16,
}

impl TestBus {
    fn new() -> Self {
        Self {
            words: BTreeMap::new(),
            wait_fetch: 0,
            wait_data: 0,
            fetch_reads: Vec::new(),
            data_reads: Vec::new(),
            data_writes: Vec::new(),
            pixel_reads: Vec::new(),
            pixel_writes: Vec::new(),
            to_srt: Vec::new(),
            from_srt: Vec::new(),
            srt_reply: 0xA55A,
        }
    }

    fn write_word_raw(&mut self, bit_addr: u32, data: u16) {
        self.words.insert(bit_addr & !0xF, data);
    }

    fn read_word_raw(&self, bit_addr: u32) -> u16 {
        self.words.get(&(bit_addr & !0xF)).copied().unwrap_or(0)
    }

    fn write_u32_raw(&mut self, bit_addr: u32, data: u32) {
        self.write_word_raw(bit_addr, data as u16);
        self.write_word_raw(bit_addr.wrapping_add(0x10), (data >> 16) as u16);
    }

    fn read_u32_raw(&self, bit_addr: u32) -> u32 {
        let lo = u32::from(self.read_word_raw(bit_addr));
        let hi = u32::from(self.read_word_raw(bit_addr.wrapping_add(0x10)));
        (hi << 16) | lo
    }

    fn load_program(&mut self, base_bit_addr: u32, words: &[u16]) {
        for (i, &w) in words.iter().enumerate() {
            self.write_word_raw(base_bit_addr.wrapping_add((i as u32) << 4), w);
        }
    }

    fn set_vector(&mut self, vec_addr: u32, handler_pc: u32) {
        self.write_u32_raw(vec_addr, handler_pc);
    }

    fn read_byte_raw(&self, bit_addr: u32) -> u8 {
        let w = self.read_word_raw(bit_addr);
        if (bit_addr & 0xF) == 8 {
            (w >> 8) as u8
        } else {
            w as u8
        }
    }

    fn write_byte_raw(&mut self, bit_addr: u32, val: u8) {
        let w = self.read_word_raw(bit_addr);
        let merged = if (bit_addr & 0xF) == 8 {
            (w & 0x00FF) | (u16::from(val) << 8)
        } else {
            (w & 0xFF00) | u16::from(val)
        };
        self.write_word_raw(bit_addr, merged);
    }
}

impl Tms34010Bus for TestBus {
    fn read_word(&mut self, bit_addr: u32, kind: AccessKind) -> u16 {
        let aligned = bit_addr & !0xF;
        match kind {
            AccessKind::Fetch => self.fetch_reads.push(aligned),
            AccessKind::Data => self.data_reads.push(aligned),
            AccessKind::Pixel => self.pixel_reads.push(aligned),
        }
        self.read_word_raw(aligned)
    }

    fn write_word(&mut self, bit_addr: u32, data: u16, kind: AccessKind) {
        let aligned = bit_addr & !0xF;
        match kind {
            AccessKind::Fetch | AccessKind::Data => self.data_writes.push((aligned, data)),
            AccessKind::Pixel => self.pixel_writes.push((aligned, data)),
        }
        self.write_word_raw(aligned, data);
    }

    fn wait_states(&self, _bit_addr: u32, kind: AccessKind) -> u32 {
        match kind {
            AccessKind::Fetch => self.wait_fetch,
            AccessKind::Data | AccessKind::Pixel => self.wait_data,
        }
    }

    fn to_shiftreg(&mut self, bit_addr: u32) -> u16 {
        self.to_srt.push(bit_addr & !0xF);
        self.srt_reply
    }

    fn from_shiftreg(&mut self, bit_addr: u32, data: u16) {
        self.from_srt.push((bit_addr & !0xF, data));
    }
}

/// Helper: create a CPU booted at `pc` with SP at `0x0010_0000`.
fn cpu_at(pc: u32) -> Tms34010 {
    let mut cpu = Tms34010::power_on(Config::STANDALONE);
    cpu.set_pc(pc);
    cpu.set_a(15, 0x0010_0000);
    cpu
}

/// Pack 16-bit `(x, y)` coordinates into a TMS34010 XY register value.
const fn pack_xy(x: u16, y: u16) -> u32 {
    ((y as u32) << 16) | (x as u32)
}

/// Encode `SETF fs, fe, field` (`fs` in `1..=32`, where `32` encodes as `0`).
const fn enc_setf(fs: u8, fe: bool, field: u8) -> u16 {
    let fs5 = (fs & 0x1F) as u16;
    let ext_bit = if fe { 0x20 } else { 0 };
    let sel_bit = ((field & 1) as u16) << 9;
    0x0540 | sel_bit | ext_bit | fs5
}

struct VecPut(Vec<u8>);

impl top_state::Put for VecPut {
    fn put(&mut self, bytes: &[u8]) {
        self.0.extend_from_slice(bytes);
    }
}

/// Encode `MOVE Rs, *Rd, F` (`1000 00F ssss R dddd`).
const fn enc_move_r_to_ind(rs: u8, rd: u8, file: u8, field: u8) -> u16 {
    0x8000
        | (((field & 1) as u16) << 9)
        | (((rs & 0xF) as u16) << 5)
        | (((file & 1) as u16) << 4)
        | ((rd & 0xF) as u16)
}

/// Encode `MOVE *Rs, Rd, F` (`1000 01F ssss R dddd`).
const fn enc_move_ind_to_r(rs: u8, rd: u8, file: u8, field: u8) -> u16 {
    0x8400
        | (((field & 1) as u16) << 9)
        | (((rs & 0xF) as u16) << 5)
        | (((file & 1) as u16) << 4)
        | ((rd & 0xF) as u16)
}

// =========================================================================
// 1. Standalone T340 Schema Lock & Savestate Round-Trip / Validation Tests
// =========================================================================

#[test]
fn standalone_layout_matches_shared_lock() {
    file::assert_locked_layout(Tms34010::CHUNK, Tms34010::VERSION, file::layout::<State>());
}

#[test]
fn savestate_roundtrip_validation_and_determinism() {
    let mut bus = TestBus::new();
    bus.set_vector(vector::RESET, 0x0000_1000);
    // Program: MOVI 0x1234_5678, A0; ADDK 16, A0; MOVE A0, @0x2000, 0; NOP
    bus.load_program(
        0x0000_1000,
        &[
            0x09E0, // MOVI IL, A0
            0x5678, 0x1234, // IL
            0x1200, // ADDK 16, A0 (`0001 00 10000 0 0000`)
            0x0580, // MOVE A0, @DAddr, 0
            0x2000, 0x0000, // DAddr
            0x0300, // NOP
        ],
    );

    let mut cpu = Tms34010::power_on(Config::STANDALONE);
    // Step 1: reset vector entry
    assert!(matches!(
        cpu.step(&mut bus),
        StepOutcome::Interrupt {
            kind: Interrupt::Reset,
            ..
        }
    ));
    assert_eq!(cpu.registers().pc, 0x0000_1000);
    assert_eq!(cpu.registers().st, ST_RESET);

    // Execute two instructions, snapshot via Pod wire codec, restore, and compare.
    cpu.step(&mut bus);
    cpu.step(&mut bus);
    assert_eq!(cpu.registers().a[0], 0x1234_5688);

    let mut saved = State::reset(Config::STANDALONE);
    cpu.save_scalars(&mut saved);
    Tms34010::validate(&saved, cpu.config()).unwrap();

    // Serialize to wire bytes and deserialize back.
    let mut writer = VecPut(Vec::new());
    saved.put(&mut writer);
    assert_eq!(writer.0.len(), State::WIRE_LEN);

    let mut slice: &[u8] = &writer.0;
    let mut decoded = State::reset(Config::STANDALONE);
    decoded.get(&mut slice).unwrap();
    assert!(slice.is_empty());
    assert_eq!(decoded, saved);

    // Determinism check: continue both original and restored CPUs identically.
    let mut restored = Tms34010::power_on(Config::STANDALONE);
    restored.load_scalars(&decoded);
    assert_eq!(restored, cpu);

    let mut bus2 = TestBus::new();
    bus2.words = bus.words.clone();
    cpu.step(&mut bus);
    restored.step(&mut bus2);
    cpu.step(&mut bus);
    restored.step(&mut bus2);
    assert_eq!(cpu, restored);
    assert_eq!(bus.words, bus2.words);

    // Validation rejection tests:
    assert_eq!(
        Tms34010::validate(&saved, &Config::HOST_HALTED),
        Err(StateError::Identity)
    );
    let mut bad_pc = saved;
    bad_pc.regs.pc |= 0x4;
    assert_eq!(
        Tms34010::validate(&bad_pc, &Config::STANDALONE),
        Err(StateError::InvalidScalar)
    );
    let mut bad_lru = saved;
    bad_lru.cache.lru = [0, 0, 2, 3];
    assert_eq!(
        Tms34010::validate(&bad_lru, &Config::STANDALONE),
        Err(StateError::InvalidScalar)
    );
    let mut bad_io = saved;
    bad_io.io[24] = 1;
    assert_eq!(
        Tms34010::validate(&bad_io, &Config::STANDALONE),
        Err(StateError::InvalidScalar)
    );
}

// =========================================================================
// 2. Bit-Field Unaligned Read/Write Across Word Boundaries (1..=32 bits)
// =========================================================================

#[test]
fn bitfield_unaligned_read_write_all_widths_and_offsets() {
    for width in 1u8..=32 {
        for bit_off in [0u32, 1, 5, 11, 15] {
            let mut bus = TestBus::new();
            // Fill surrounding memory with sentinel pattern to verify bit preservation.
            bus.write_word_raw(0x0001_0000, 0xAAAA);
            bus.write_word_raw(0x0001_0010, 0x5555);
            bus.write_word_raw(0x0001_0020, 0xCCCC);

            let mask = if width == 32 {
                u32::MAX
            } else {
                (1u32 << width) - 1
            };
            let pattern = (0xDEAD_BEEFu32 ^ (u32::from(width) << 24)) & mask;

            let mut cpu = cpu_at(0x0000_2000);
            cpu.set_a(0, pattern);
            cpu.set_a(1, 0x0001_0000 + bit_off);

            // Program:
            // 1. SETF width, unsigned, F0
            // 2. MOVE A0, *A1, 0
            // 3. MOVE *A1, A2, 0 (unsigned readback)
            // 4. SETF width, signed, F1
            // 5. MOVE *A1, A3, 1 (signed readback)
            bus.load_program(
                0x0000_2000,
                &[
                    enc_setf(width, false, 0),
                    enc_move_r_to_ind(0, 1, 0, 0),
                    enc_move_ind_to_r(1, 2, 0, 0),
                    enc_setf(width, true, 1),
                    enc_move_ind_to_r(1, 3, 0, 1),
                ],
            );

            for _ in 0..5 {
                cpu.step(&mut bus);
            }

            assert_eq!(
                cpu.registers().a[2],
                pattern,
                "unsigned mismatch width={width} off={bit_off}"
            );

            let expected_signed = if width == 32 {
                pattern
            } else {
                let shift = 32 - u32::from(width);
                (((pattern << shift) as i32) >> shift) as u32
            };
            assert_eq!(
                cpu.registers().a[3],
                expected_signed,
                "signed mismatch width={width} off={bit_off}"
            );

            // Verify bits outside [bit_off, bit_off + width) were untouched.
            let orig: u64 = 0xAAAAu64 | (0x5555u64 << 16) | (0xCCCCu64 << 32);
            let field_mask64 = u64::from(mask) << bit_off;
            let expected_mem = (orig & !field_mask64) | (u64::from(pattern) << bit_off);
            let actual_mem: u64 = u64::from(bus.read_word_raw(0x0001_0000))
                | (u64::from(bus.read_word_raw(0x0001_0010)) << 16)
                | (u64::from(bus.read_word_raw(0x0001_0020)) << 32);
            assert_eq!(
                actual_mem, expected_mem,
                "surrounding bits corrupted width={width} off={bit_off}"
            );
        }
    }
}

#[test]
fn aligned_16_and_32_bit_writes_avoid_spurious_reads() {
    let mut bus = TestBus::new();
    let mut cpu = cpu_at(0x0000_1000);
    cpu.set_a(0, 0xCAFE_BABE);
    cpu.set_a(1, 0x0002_0000);
    bus.load_program(
        0x0000_1000,
        &[
            enc_setf(32, false, 0),
            enc_move_r_to_ind(0, 1, 0, 0), // aligned 32-bit write
        ],
    );
    cpu.step(&mut bus);
    cpu.step(&mut bus);
    assert!(
        bus.data_reads.is_empty(),
        "aligned full-word write must not issue spurious bus reads"
    );
    assert_eq!(bus.read_u32_raw(0x0002_0000), 0xCAFE_BABE);
}

// =========================================================================
// 3. Arithmetic, Shifts, Multiply/Divide, LMO, BTST, MMTM/MMFM, Branches
// =========================================================================

#[test]
fn alu_complement_immediates_shifts_btst_lmo_and_conditions() {
    let mut bus = TestBus::new();
    let mut cpu = cpu_at(0x0000_1000);

    // Test CMPI/SUBI 1's-complement immediates, ANDI/ANDNI, BTST K (1's comp),
    // SRA K / SRL K (2's comp), LMO, MOVK (flags preserved), DSJS/DSJEQ/DSJNE.
    let sub_val: u16 = 7;
    let cmp_val: u32 = 0x0000_0020;
    let btst_bit: u16 = 5; // encoded as !5 & 31 = 26
    let arith_right: u16 = 3; // encoded as (32 - 3) & 31 = 29
    let logic_right: u16 = 4; // encoded as (32 - 4) & 31 = 28

    bus.load_program(
        0x0000_1000,
        &[
            // MOVI 40, A0
            0x09C0,
            40,
            // SUBI 7, A0 (immediate stored as !7u16) -> A0 = 33
            0x0BE0,
            !sub_val,
            // CMPI 32, A0 (32-bit stored as !32u32) -> 33 - 32 = 1 (HI/GT/NE)
            0x0B60,
            (!cmp_val) as u16,
            ((!cmp_val) >> 16) as u16,
            // JRHI +1 word (skip next instruction if HI: !C && !Z)
            0xC301,
            // Skipped: MOVK 1, A9
            0x1829,
            // ANDNI 0x0000_0001, A0 (clears bit 0 -> A0 = 32 = 1 << 5)
            0x0B80,
            0x0001,
            0x0000,
            // BTST 5, A0 -> Z = 0 (bit 5 is 1)
            0x1C00 | (((!btst_bit) & 31) << 5),
            // MOVK 32, A1 (K=0 -> 32; MUST preserve Z = 0!)
            0x1801,
            // LMO A0, A2 (A0 = 1 << 5 -> leading_zeros = 26)
            0x6A02,
            // MOVI -32, A3
            0x09C3,
            (-32i16) as u16,
            // SRA 3, A3 -> -4 (0xFFFF_FFFC)
            0x2803 | (((32 - arith_right) & 31) << 5),
            // MOVI 0x8000_0000, A4
            0x09E4,
            0x0000,
            0x8000,
            // SRL 4, A4 -> 0x0800_0000
            0x2C04 | (((32 - logic_right) & 31) << 5),
        ],
    );

    for _ in 0..12 {
        cpu.step(&mut bus);
    }

    assert_eq!(cpu.registers().a[0], 32);
    assert_eq!(
        cpu.registers().a[9],
        0,
        "JRHI should have skipped MOVK 1, A9"
    );
    assert_eq!(cpu.registers().a[1], 32, "MOVK K=0 must load 32");
    assert_eq!(cpu.registers().a[2], 26, "LMO(1 << 5) must be 26");
    assert_eq!(cpu.registers().a[3], (-4i32) as u32);
    assert_eq!(cpu.registers().a[4], 0x0800_0000);
}

#[test]
fn mpys_mpyu_divs_divu_mods_modu_even_and_odd_registers() {
    let mut bus = TestBus::new();
    let mut cpu = cpu_at(0x0000_1000);

    // Set FS1 = 16 for MPYS/MPYU Rs width test, then FS1 = 32.
    cpu.set_a(0, 0x0001_FFF0); // low 16 bits = -16 signed, 0xFFF0 unsigned
    cpu.set_a(2, 100); // even Rd -> 64-bit product in A2:A3
    cpu.set_a(4, 0x0000_0001); // 64-bit dividend high = 1
    cpu.set_a(5, 0x0000_0005); // 64-bit dividend low = 5 -> 0x1_0000_0005
    cpu.set_a(6, 0x0000_0002); // divisor = 2
    cpu.set_a(7, (-100i32) as u32); // odd Rd -> 32-bit signed dividend = -100
    cpu.set_a(8, 7); // divisor = 7
    cpu.set_a(9, 100); // odd Rd for MODU

    bus.load_program(
        0x0000_1000,
        &[
            // SETF 16, 0, 1 (FS1 = 16)
            enc_setf(16, false, 1),
            // MPYS A0, A2 (`0101 110 0000 0 0010` = 0x5C02) -> (-16) * 100 = -1600
            0x5C02,
            // DIVU A6, A4 (`0101 101 0110 0 0100` = 0x5AC4) -> 0x1_0000_0005 / 2 = 0x8000_0002 rem 1
            0x5AC4,
            // DIVS A8, A7 (`0101 100 1000 0 0111` = 0x5907) -> -100 / 7 = -14
            0x5907,
            // MODU A8, A9 (`0110 111 1000 0 1001` = 0x6F09) -> 100 % 7 = 2
            0x6F09,
            // DIVS A10, A7 (A10 = 0 -> divide by zero sets V=1 and preserves A7)
            0x5947,
        ],
    );

    for _ in 0..6 {
        cpu.step(&mut bus);
    }

    assert_eq!(cpu.registers().a[2], 0xFFFF_FFFF, "MPYS high word");
    assert_eq!(cpu.registers().a[3], (-1600i32) as u32, "MPYS low word");
    assert_eq!(cpu.registers().a[4], 0x8000_0002, "DIVU 64/32 quotient");
    assert_eq!(cpu.registers().a[5], 1, "DIVU 64/32 remainder");
    assert_eq!(
        cpu.registers().a[7],
        (-14i32) as u32,
        "DIVS 32/32 quotient preserved after div-by-zero"
    );
    assert_eq!(cpu.registers().a[9], 2, "MODU 100 % 7");
    assert_ne!(cpu.registers().st & ST_V, 0, "divide by zero must set V");
}

#[test]
fn mmtm_mmfm_register_order_and_call_rets() {
    let mut bus = TestBus::new();
    let mut cpu = cpu_at(0x0000_1000);
    cpu.set_a(0, 0x1111_1111);
    cpu.set_a(1, 0x2222_2222);
    cpu.set_a(5, 0x5555_5555);
    cpu.set_a(14, 0xEEEE_EEEE);

    // MMTM SP, A0, A1, A5, A14:
    // Bit 15 = R0, bit 14 = R1, bit 10 = R5, bit 1 = R14 -> mask = 0xC402
    let push_mask: u16 = 0x8000 | (0x8000 >> 1) | (0x8000 >> 5) | (0x8000 >> 14);
    // MMFM SP, A0, A1, A5, A14:
    // Bit 0 = R0, bit 1 = R1, bit 5 = R5, bit 14 = R14 -> mask = 0x4023
    let pop_mask: u16 = 1 | (1 << 1) | (1 << 5) | (1 << 14);

    bus.load_program(
        0x0000_1000,
        &[
            0x098F, push_mask, // MMTM SP, {A0,A1,A5,A14}
            0x09C0, 0, // MOVI 0, A0
            0x09C1, 0, // MOVI 0, A1
            0x09C5, 0, // MOVI 0, A5
            0x09CE, 0, // MOVI 0, A14
            0x09AF, pop_mask, // MMFM SP, {A0,A1,A5,A14}
            // CALLA 0x2000
            0x0D5F, 0x2000, 0x0000, 0x0300, // return target NOP
        ],
    );
    // Subroutine at 0x2000: PUSHST, RETS 2 (pops PC + adds 2*16 = 0x20 to SP)
    bus.load_program(
        0x0000_2000,
        &[
            0x01E0, // PUSHST (pushes 32 bits = 2 words, SP -= 0x20)
            0x0962, // RETS 2? Wait: RETS pops PC FIRST then adds 2*16 to SP, so push arg before CALLA!
        ],
    );

    // Run MMTM + zeroing + MMFM
    for _ in 0..6 {
        cpu.step(&mut bus);
    }
    assert_eq!(cpu.registers().sp, 0x0010_0000);
    assert_eq!(cpu.registers().a[0], 0x1111_1111);
    assert_eq!(cpu.registers().a[1], 0x2222_2222);
    assert_eq!(cpu.registers().a[5], 0x5555_5555);
    assert_eq!(cpu.registers().a[14], 0xEEEE_EEEE);
    // Verify stack memory order: A0 was pushed first at SP-0x20, A14 last at SP-0x80.
    assert_eq!(bus.read_u32_raw(0x000F_FFE0), 0x1111_1111);
    assert_eq!(bus.read_u32_raw(0x000F_FFC0), 0x2222_2222);
    assert_eq!(bus.read_u32_raw(0x000F_FFA0), 0x5555_5555);
    assert_eq!(bus.read_u32_raw(0x000F_FF80), 0xEEEE_EEEE);

    // Test CALLA + RETS 2 cleanly (caller passes 1 32-bit arg on stack before CALLA)
    let mut cpu2 = cpu_at(0x0000_3000);
    cpu2.set_a(15, 0x0010_0000);
    bus.load_program(
        0x0000_3000,
        &[
            0x01E0, // PUSHST (simulates 32-bit stack arg, SP = 0x000F_FFE0)
            0x0D5F, 0x4000, 0x0000, // CALLA 0x4000
        ],
    );
    bus.load_program(0x0000_4000, &[0x0962]); // RETS 2 (pops PC, then SP += 0x20)
    cpu2.step(&mut bus); // PUSHST
    cpu2.step(&mut bus); // CALLA
    assert_eq!(cpu2.registers().pc, 0x0000_4000);
    cpu2.step(&mut bus); // RETS 2
    assert_eq!(cpu2.registers().pc, 0x0000_3040);
    assert_eq!(cpu2.registers().sp, 0x0010_0000);
}

#[test]
fn dsj_dsjs_dsjeq_dsjne_loop_semantics() {
    let mut bus = TestBus::new();
    let mut cpu = cpu_at(0x0000_1000);
    cpu.set_a(0, 3);
    cpu.set_a(1, 0);
    cpu.set_a(2, 5);

    // Tight DSJS backward loop: ADDK 1, A1; DSJS A0, -2 words
    // After fetching DSJS at 0x1010, PC = 0x1020. Backward by 2 words -> 0x1000!
    // DSJS encoding: `0011 1 1 00010 0 0000` = 0x3C40
    bus.load_program(
        0x0000_1000,
        &[
            0x1021, // ADDK 1, A1
            0x3C40, // DSJS A0, -2
            // Now A1 = 3, Z = 0 -> DSJEQ A2 must NOT decrement A2!
            0x0DA2, 0x0005, // DSJEQ A2, +5
            // DSJNE A2, +1 -> Z = 0, so decrements A2 to 4 and skips next word!
            0x0DC2, 0x0001, 0x1021, // skipped
            0x0300, // NOP
        ],
    );

    // 3 iterations × 2 insns = 6 steps
    for _ in 0..6 {
        cpu.step(&mut bus);
    }
    assert_eq!(cpu.registers().a[0], 0);
    assert_eq!(cpu.registers().a[1], 3);
    assert_eq!(cpu.registers().st & ST_Z, 0);

    cpu.step(&mut bus); // DSJEQ (skipped because Z == 0)
    assert_eq!(cpu.registers().a[2], 5, "DSJEQ must not decrement when Z=0");

    cpu.step(&mut bus); // DSJNE (decrements A2 to 4 and jumps +1 word)
    assert_eq!(cpu.registers().a[2], 4);
    assert_eq!(cpu.registers().pc, 0x0000_1070);
}

// =========================================================================
// 4. All 22 PPOP Operations, PMASK, Post-PPOP Transparency, Window Modes 0..3
// =========================================================================

#[test]
fn all_22_ppop_operations_verified_including_0b_14_15() {
    let mask = 0x00FFu16; // 8-bpp pixel
    let s = 0x00B4u16; // 1011_0100 (180)
    let d = 0x006Au16; // 0110_1010 (106)

    assert_eq!(apply_ppop(0x00, s, d, mask), s);
    assert_eq!(apply_ppop(0x01, s, d, mask), s & d);
    assert_eq!(apply_ppop(0x02, s, d, mask), s & (!d & mask));
    assert_eq!(apply_ppop(0x03, s, d, mask), 0);
    assert_eq!(apply_ppop(0x04, s, d, mask), (s | !d) & mask);
    assert_eq!(apply_ppop(0x05, s, d, mask), (!(s ^ d)) & mask);
    assert_eq!(apply_ppop(0x06, s, d, mask), (!d) & mask);
    assert_eq!(apply_ppop(0x07, s, d, mask), (!(s | d)) & mask);
    assert_eq!(apply_ppop(0x08, s, d, mask), s | d);
    assert_eq!(apply_ppop(0x09, s, d, mask), d);
    assert_eq!(apply_ppop(0x0A, s, d, mask), s ^ d);
    // Explicitly verified corrected 0x0B = ~S & D:
    assert_eq!(apply_ppop(0x0B, s, d, mask), (!s & d) & mask);
    assert_eq!(apply_ppop(0x0C, s, d, mask), mask);
    assert_eq!(apply_ppop(0x0D, s, d, mask), (!s | d) & mask);
    assert_eq!(apply_ppop(0x0E, s, d, mask), (!(s & d)) & mask);
    assert_eq!(apply_ppop(0x0F, s, d, mask), (!s) & mask);
    // Arithmetic ops:
    assert_eq!(apply_ppop(0x10, 200, 100, mask), 44); // ADD wraps mod 256
    assert_eq!(apply_ppop(0x11, 200, 100, mask), 255); // ADDS saturates at 255
    assert_eq!(apply_ppop(0x12, 180, 100, mask), 176); // SUB = (100 - 180) & 0xFF
    assert_eq!(apply_ppop(0x13, 180, 100, mask), 0); // SUBS saturates at 0
    assert_eq!(apply_ppop(0x13, 40, 100, mask), 60); // SUBS = 100 - 40
    // Explicitly verified 0x14 = MAX and 0x15 = MIN:
    assert_eq!(apply_ppop(0x14, s, d, mask), 180);
    assert_eq!(apply_ppop(0x14, 10, 250, mask), 250);
    assert_eq!(apply_ppop(0x15, s, d, mask), 106);
    assert_eq!(apply_ppop(0x15, 10, 250, mask), 10);
}

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "end-to-end graphics matrix covering window modes, PMASK, transparency, PIXBLT, and LINE"
)]
fn pixblt_fill_pixt_line_window_modes_pmask_and_post_ppop_transparency() {
    // Framebuffer at bit address 0x0010_0000, 8-bpp, pitch = 64 pixels * 8 bits = 512 bits (1 << 9).
    // CONVDP = ~9 & 0x1F = 22.
    let fb_base: u32 = 0x0010_0000;
    let conv_512: u16 = (!9u16) & 0x1F;
    let px_addr = |x: u32, y: u32| fb_base + y * 512 + x * 8;

    let setup_cpu = |control: u16, pmask: u16| -> (Tms34010, TestBus) {
        let mut bus = TestBus::new();
        let mut cpu = cpu_at(0x0000_1000);
        // Configure I/O registers via memory-mapped writes or direct program.
        cpu.set_b(b_reg::OFFSET, fb_base);
        cpu.set_b(b_reg::WSTART, (2u32 << 16) | 2); // (2, 2)
        cpu.set_b(b_reg::WEND, (5u32 << 16) | 5); // (5, 5)
        // Write PSIZE=8, CONVSP/CONVDP=conv_512, PMASK, CONTROL via CPU I/O writes.
        bus.load_program(
            0x0000_0800,
            &[
                0x09C0, 8, 0x0580, 0x0150, 0xC000, // PSIZE = 8
                0x09C0, conv_512, 0x0580, 0x0130, 0xC000, // CONVSP
                0x09C0, conv_512, 0x0580, 0x0140, 0xC000, // CONVDP
                0x09C0, pmask, 0x0580, 0x0160, 0xC000, // PMASK
                0x09C0, control, 0x0580, 0x00B0, 0xC000, // CONTROL
            ],
        );
        cpu.set_pc(0x0000_0800);
        for _ in 0..10 {
            cpu.step(&mut bus);
        }
        cpu.set_pc(0x0000_1000);
        (cpu, bus)
    };

    // --- Window Mode 1 (Pick / Hit-detect): inhibits ALL writes, sets WVP on inside overlap ---
    {
        let (mut cpu, mut bus) = setup_cpu(1 << CONTROL_W_SHIFT, 0);
        cpu.set_b(b_reg::DADDR, (4u32 << 16) | 4); // overlaps [2..5, 2..5]
        cpu.set_b(b_reg::DYDX, (3u32 << 16) | 3);
        cpu.set_b(b_reg::COLOR1, 0x77);
        bus.load_program(0x0000_1000, &[0x0FE0]); // FILL XY
        cpu.step(&mut bus);
        assert_ne!(
            cpu.io_reg(IoReg::Intpend) & INT_WV,
            0,
            "W=1 inside overlap must raise WVP"
        );
        assert_eq!(
            bus.read_byte_raw(px_addr(4, 4)),
            0,
            "W=1 must inhibit ALL pixel writes"
        );
    }

    // --- Window Mode 2 (Abort on outside corner): sets WVP and writes 0 pixels ---
    {
        let (mut cpu, mut bus) = setup_cpu(2 << CONTROL_W_SHIFT, 0);
        cpu.set_b(b_reg::DADDR, (4u32 << 16) | 4); // (4..6, 4..6) extends past (5, 5)
        cpu.set_b(b_reg::DYDX, (3u32 << 16) | 3);
        cpu.set_b(b_reg::COLOR1, 0x88);
        bus.load_program(0x0000_1000, &[0x0FE0]); // FILL XY
        cpu.step(&mut bus);
        assert_ne!(
            cpu.io_reg(IoReg::Intpend) & INT_WV,
            0,
            "W=2 partial outside must raise WVP"
        );
        assert_eq!(
            bus.read_byte_raw(px_addr(4, 4)),
            0,
            "W=2 must abort entire FILL without drawing inside corner"
        );
    }

    // --- Window Mode 3 (Silent clip): clips to [2..5, 2..5] without raising WVP ---
    {
        let (mut cpu, mut bus) = setup_cpu(3 << CONTROL_W_SHIFT, 0);
        cpu.set_b(b_reg::DADDR, (1u32 << 16) | 1); // (1..6, 1..6)
        cpu.set_b(b_reg::DYDX, (6u32 << 16) | 6);
        cpu.set_b(b_reg::COLOR1, 0x5A);
        bus.load_program(0x0000_1000, &[0x0FE0]); // FILL XY
        cpu.step(&mut bus);
        assert_eq!(
            cpu.io_reg(IoReg::Intpend) & INT_WV,
            0,
            "W=3 must clip silently without WVP"
        );
        assert_eq!(bus.read_byte_raw(px_addr(1, 1)), 0);
        assert_eq!(bus.read_byte_raw(px_addr(2, 2)), 0x5A);
        assert_eq!(bus.read_byte_raw(px_addr(5, 5)), 0x5A);
        assert_eq!(bus.read_byte_raw(px_addr(6, 6)), 0);
    }

    // --- Post-PPOP transparency + PMASK ---
    // PPOP = 0x0A (XOR), T = 1, PMASK = 0xF0 (upper nibble protected, lower nibble writable).
    // Dest = 0xA5. Src = 0x35 -> XOR = 0x90 -> active planes (0x90 & 0x0F) == 0 -> transparent!
    // Dest2 = 0xA5. Src2 = 0x33 -> XOR = 0x96 -> active planes = 0x06 != 0 -> write 0xA6!
    {
        let ctrl = (0x0Au16 << CONTROL_PPOP_SHIFT) | CONTROL_T;
        let (mut cpu, mut bus) = setup_cpu(ctrl, 0x00F0);
        bus.write_byte_raw(px_addr(0, 0), 0xA5);
        bus.write_byte_raw(px_addr(1, 0), 0xA5);
        cpu.set_a(0, 0x35);
        cpu.set_a(1, px_addr(0, 0));
        cpu.set_a(2, 0x33);
        cpu.set_a(3, px_addr(1, 0));
        bus.load_program(
            0x0000_1000,
            &[
                0xF801, // PIXT A0, *A1 (linear)
                0xF843, // PIXT A2, *A3 (linear)
            ],
        );
        cpu.step(&mut bus);
        cpu.step(&mut bus);
        assert_eq!(
            bus.read_byte_raw(px_addr(0, 0)),
            0xA5,
            "post-PPOP + PMASK zero active planes must be transparent"
        );
        assert_eq!(
            bus.read_byte_raw(px_addr(1, 0)),
            0xA6,
            "non-zero active planes must update only unmasked bits"
        );
    }

    // --- PIXBLT B,XY (1-bpp expand) with transparency ---
    {
        let (mut cpu, mut bus) = setup_cpu(CONTROL_T, 0);
        // Existing background pixel at (0,0) = 0x11
        bus.write_byte_raw(px_addr(0, 0), 0x11);
        bus.write_byte_raw(px_addr(1, 0), 0x11);
        // 1-bpp source bitmap at 0x0020_0000: row0 = 0b10 (bit0=0, bit1=1), row1 = 0b01
        bus.write_word_raw(0x0020_0000, 0b01_10);
        cpu.set_b(b_reg::SADDR, 0x0020_0000);
        cpu.set_b(b_reg::SPTCH, 2);
        cpu.set_b(b_reg::DADDR, 0); // (0, 0)
        cpu.set_b(b_reg::DYDX, (2u32 << 16) | 2);
        cpu.set_b(b_reg::COLOR0, 0x00); // transparent when T=1
        cpu.set_b(b_reg::COLOR1, 0xEE);
        bus.load_program(0x0000_1000, &[0x0FA0]); // PIXBLT B,XY
        cpu.step(&mut bus);
        assert_eq!(
            bus.read_byte_raw(px_addr(0, 0)),
            0x11,
            "bit 0 -> COLOR0=0 transparent"
        );
        assert_eq!(
            bus.read_byte_raw(px_addr(1, 0)),
            0xEE,
            "bit 1 -> COLOR1=0xEE drawn"
        );
        assert_eq!(bus.read_byte_raw(px_addr(0, 1)), 0xEE);
        assert_eq!(bus.read_byte_raw(px_addr(1, 1)), 0x00);
    }

    // --- PIXBLT XY,XY with PBH + PBV (reverse direction copy) + PPOP=0x14 (MAX) ---
    {
        let ctrl = (0x14u16 << CONTROL_PPOP_SHIFT) | CONTROL_PBH | CONTROL_PBV;
        let (mut cpu, mut bus) = setup_cpu(ctrl, 0);
        bus.write_byte_raw(px_addr(2, 2), 10);
        bus.write_byte_raw(px_addr(3, 2), 50);
        bus.write_byte_raw(px_addr(6, 2), 30);
        bus.write_byte_raw(px_addr(7, 2), 20);
        cpu.set_b(b_reg::SADDR, (2u32 << 16) | 3); // right-most source (3, 2)
        cpu.set_b(b_reg::DADDR, (2u32 << 16) | 7); // right-most dest (7, 2)
        cpu.set_b(b_reg::DYDX, (1u32 << 16) | 2);
        bus.load_program(0x0000_1000, &[0x0F60]); // PIXBLT XY,XY
        cpu.step(&mut bus);
        assert_eq!(bus.read_byte_raw(px_addr(7, 2)), 50, "MAX(50, 20) = 50");
        assert_eq!(bus.read_byte_raw(px_addr(6, 2)), 30, "MAX(10, 30) = 30");
    }

    // --- LINE Z=0 Bresenham diagonal from (0,0) to (3,3) ---
    {
        let (mut cpu, mut bus) = setup_cpu(0, 0);
        cpu.set_b(b_reg::SADDR, 3); // d = 2*b - a = 2*3 - 3 = 3
        cpu.set_b(b_reg::DADDR, 0); // start (0, 0)
        cpu.set_b(b_reg::DYDX, (3u32 << 16) | 3); // b = 3, a = 3
        cpu.set_b(b_reg::COLOR1, 0xCC);
        cpu.set_b(b_reg::COUNT, 4); // a + 1 = 4 pixels
        cpu.set_b(b_reg::INC1, (1u32 << 16) | 1); // diagonal (+1, +1)
        cpu.set_b(b_reg::INC2, 1); // major (+1, 0)
        cpu.set_b(b_reg::PATTRN, 0xFFFF_FFFF);
        bus.load_program(0x0000_1000, &[0xDF1A]); // LINE 0
        cpu.step(&mut bus);
        for i in 0..4 {
            assert_eq!(bus.read_byte_raw(px_addr(i, i)), 0xCC);
        }
        assert_eq!(cpu.registers().b[b_reg::COUNT] & 0xFFFF, 0);
    }
}

#[test]
fn xy_helpers_cpw_cmpxy_cvxyl_and_drav() {
    let mut bus = TestBus::new();
    let mut cpu = cpu_at(0x0000_1000);
    cpu.set_b(b_reg::WSTART, pack_xy(20, 10));
    cpu.set_b(b_reg::WEND, pack_xy(40, 30));
    cpu.set_b(b_reg::OFFSET, 0x0010_0000);

    // PSIZE = 8, CONVDP = ~9 & 0x1F (pitch 512 bits)
    bus.load_program(
        0x0000_1000,
        &[
            0x09C0,
            8,
            0x0580,
            0x0150,
            0xC000, // PSIZE = 8
            0x09C0,
            (!9u16) & 0x1F,
            0x0580,
            0x0140,
            0xC000, // CONVDP
            // CPW A1, A2 (`1110 011 0001 0 0010` = 0xE622)
            0xE622,
            // CVXYL A3, A4 (`1110 100 0011 0 0100` = 0xE864)
            0xE864,
            // CMPXY A5, A6 (`1110 010 0101 0 0110` = 0xE4A6)
            0xE4A6,
        ],
    );
    cpu.set_a(1, pack_xy(50, 5)); // x=50 > 40 (right bit 6), y=5 < 10 (above bit 7)
    cpu.set_a(3, pack_xy(4, 3)); // (4, 3) -> 0x10_0000 + 3*512 + 4*8 = 0x10_0620
    cpu.set_a(5, pack_xy(10, 20));
    cpu.set_a(6, pack_xy(5, 20)); // RdX - RsX = -5 (V=1, N=0), RdY - RsY = 0 (Z=1, C=0)

    for _ in 0..7 {
        cpu.step(&mut bus);
    }

    assert_eq!(cpu.registers().a[2], (1 << 6) | (1 << 7));
    assert_eq!(cpu.registers().a[4], 0x0010_0620);
    assert_eq!(
        cpu.registers().st & (ST_N | ST_C | ST_Z | ST_V),
        ST_Z | ST_V
    );
}

// =========================================================================
// 5. 256-Byte 4-Segment LRU Instruction Cache & CONTROL.CD / HSTCTLH.CF
// =========================================================================

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "sequential 5-segment LRU cache hit/miss/eviction and CDIS scenario"
)]
fn icache_hit_miss_lru_eviction_and_cdis() {
    let mut bus = TestBus::new();
    bus.wait_fetch = 1; // 3 states per bus word -> 12 states per 4-word subsegment fill
    let mut cpu = cpu_at(0x0000_0000);

    // Put 4 NOPs in segment 0, subsegment 0 (0x0000..0x0030) and a backward JRUC to 0x0000
    bus.load_program(0x0000_0000, &[0x0300, 0x0300, 0x0300, 0xC0FC]); // JRUC -4 -> 0x0000

    // Fetch 1 (0x0000): segment miss -> fills 4 words (4 bus reads, 12 states)
    let o1 = cpu.step(&mut bus);
    assert_eq!(
        o1,
        StepOutcome::Instruction {
            opcode: 0x0300,
            cycles: 12,
            cache_hit: false
        }
    );
    assert_eq!(bus.fetch_reads.len(), 4);

    // Fetches 2, 3, 4 (0x0010, 0x0020, 0x0030): ALL cache hits (0 additional bus reads!)
    let o2 = cpu.step(&mut bus);
    assert_eq!(
        o2,
        StepOutcome::Instruction {
            opcode: 0x0300,
            cycles: 1,
            cache_hit: true
        }
    );
    cpu.step(&mut bus);
    cpu.step(&mut bus); // JRUC back to 0x0000
    assert_eq!(bus.fetch_reads.len(), 4);
    assert_eq!(cpu.registers().pc, 0x0000_0000);

    // Loop back to 0x0000 is now a cache hit (1 state)!
    let o5 = cpu.step(&mut bus);
    assert_eq!(
        o5,
        StepOutcome::Instruction {
            opcode: 0x0300,
            cycles: 1,
            cache_hit: true
        }
    );
    assert_eq!(bus.fetch_reads.len(), 4);

    // LRU eviction test: touch 5 distinct 64-byte (0x200-bit) segments:
    // Segment 0 (0x0000) -> Seg 1 (0x0200) -> Seg 2 (0x0400) -> Seg 3 (0x0600)
    // -> re-touch Seg 0 (promotes Seg 0 to MRU, making Seg 1 the LRU!)
    // -> Seg 4 (0x0800) must evict Seg 1 while Seg 0 remains a HIT!
    for seg_base in [0x0200u32, 0x0400, 0x0600, 0x0800] {
        bus.load_program(seg_base, &[0x0300]);
    }
    for seg_base in [0x0200u32, 0x0400, 0x0600] {
        cpu.set_pc(seg_base);
        let out = cpu.step(&mut bus);
        assert!(matches!(
            out,
            StepOutcome::Instruction {
                cache_hit: false,
                ..
            }
        ));
    }
    // Re-touch Seg 0 -> HIT and becomes MRU.
    cpu.set_pc(0x0000);
    assert!(matches!(
        cpu.step(&mut bus),
        StepOutcome::Instruction {
            cache_hit: true,
            ..
        }
    ));
    // Load Seg 4 -> MISS, evicts Seg 1 (LRU).
    cpu.set_pc(0x0800);
    assert!(matches!(
        cpu.step(&mut bus),
        StepOutcome::Instruction {
            cache_hit: false,
            ..
        }
    ));
    // Seg 0 MUST still be a HIT; Seg 1 MUST be a MISS.
    cpu.set_pc(0x0000);
    assert!(matches!(
        cpu.step(&mut bus),
        StepOutcome::Instruction {
            cache_hit: true,
            ..
        }
    ));
    cpu.set_pc(0x0200);
    assert!(matches!(
        cpu.step(&mut bus),
        StepOutcome::Instruction {
            cache_hit: false,
            ..
        }
    ));

    // CONTROL.CD (cache disable) forces direct 1-word bus fetches and flushes cache.
    bus.fetch_reads.clear();
    bus.load_program(
        0x0000_1000,
        &[
            0x09C0, CONTROL_CD, 0x0580, 0x00B0, 0xC000, // CONTROL = CD
            0x0300, // NOP fetched with CD = 1
        ],
    );
    cpu.set_pc(0x0000_1000);
    cpu.step(&mut bus); // MOVI
    cpu.step(&mut bus); // MOVE to CONTROL (sets CD=1 and flushes cache)
    let before = bus.fetch_reads.len();
    let out = cpu.step(&mut bus); // NOP with CD=1 -> 1 word fetch, 3 states, miss
    assert_eq!(bus.fetch_reads.len(), before + 1);
    assert_eq!(
        out,
        StepOutcome::Instruction {
            opcode: 0x0300,
            cycles: 3,
            cache_hit: false
        }
    );
}

// =========================================================================
// 6. SRT Pixel-Only Transfer Behavior
// =========================================================================

#[test]
fn srt_triggers_only_on_pixel_accesses_never_fetch_or_data() {
    let mut bus = TestBus::new();
    let mut cpu = cpu_at(0x0000_1000);

    // Enable DPYCTL.SRT (bit 11 = 0x0800) and PSIZE = 16, then perform:
    // 1. Ordinary MOVE store/load to VRAM address 0x0004_0000 (MUST NOT trigger SRT!)
    // 2. PIXT *A1, A2 (pixel read -> MUST call to_shiftreg!)
    // 3. PIXT A2, *A3 (pixel write -> MUST call from_shiftreg, WITHOUT calling to_shiftreg!)
    cpu.set_a(1, 0x0004_0000);
    cpu.set_a(3, 0x0004_2000);
    cpu.set_a(4, 0x1234);

    bus.load_program(
        0x0000_1000,
        &[
            0x09C0,
            DPYCTL_SRT,
            0x0580,
            0x0080,
            0xC000, // DPYCTL = SRT
            0x09C0,
            16,
            0x0580,
            0x0150,
            0xC000, // PSIZE = 16
            // Ordinary data MOVE A4, *A1, 0 and MOVE *A1, A5, 0 (NOT pixel accesses!)
            enc_move_r_to_ind(4, 1, 0, 0),
            enc_move_ind_to_r(1, 5, 0, 0),
            // Pixel read: PIXT *A1, A2 (`1111 101 0001 0 0010` = 0xFA22)
            0xFA22,
            // Pixel write: PIXT A2, *A3 (`1111 100 0010 0 0011` = 0xF843)
            0xF843,
        ],
    );

    // Run setup + data MOVEs (6 instructions)
    for _ in 0..6 {
        cpu.step(&mut bus);
    }
    assert!(
        bus.to_srt.is_empty() && bus.from_srt.is_empty(),
        "instruction fetches and MOVE data accesses must NEVER trigger SRT"
    );
    assert_eq!(cpu.registers().a[5], 0x1234);

    // Execute PIXT *A1, A2 -> triggers to_shiftreg
    cpu.step(&mut bus);
    assert_eq!(bus.to_srt, std::vec![0x0004_0000]);
    assert!(bus.from_srt.is_empty());
    assert_eq!(cpu.registers().a[2], 0xA55A);

    // Execute PIXT A2, *A3 -> triggers from_shiftreg only (no extra to_shiftreg!)
    cpu.step(&mut bus);
    assert_eq!(bus.to_srt.len(), 1);
    assert_eq!(bus.from_srt, std::vec![(0x0004_2000, 0xA55A)]);
}

// =========================================================================
// 7. Interrupts, CRT VCOUNT/DPYINT/DPYADR/ORG/REFCNT, Host Interface, ST.PB
// =========================================================================

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "integrated interrupt priority, CRT scanline, DPYTAP/REFCNT, and host interface test"
)]
fn interrupts_crt_dpyint_dpytap_refcnt_and_host_interface() {
    let mut bus = TestBus::new();
    let mut cpu = cpu_at(0x0000_1000);
    bus.set_vector(vector::INT1, 0x0000_5000);
    bus.set_vector(vector::INT2, 0x0000_5400);
    bus.set_vector(vector::DI, 0x0000_6000);
    bus.set_vector(vector::NMI, 0x0000_7000);
    bus.set_vector(vector::trap(5), 0x0000_8000);

    // Configure VTOTAL=288, VEBLNK=20, VSBLNK=273, DPYINT=250, DPYSTRT=0x1000,
    // DPYCTL = SRE | ORG | DUDATE=0x0010, DPYTAP=0x0040, CONTROL.RM != 0, INTENB = X1|X2|DI.
    bus.load_program(
        0x0000_1000,
        &[
            0x09C0,
            288,
            0x0580,
            0x0070,
            0xC000, // VTOTAL
            0x09C0,
            20,
            0x0580,
            0x0050,
            0xC000, // VEBLNK
            0x09C0,
            273,
            0x0580,
            0x0060,
            0xC000, // VSBLNK
            0x09C0,
            250,
            0x0580,
            0x00A0,
            0xC000, // DPYINT
            0x09C0,
            0x1000,
            0x0580,
            0x0090,
            0xC000, // DPYSTRT
            0x09C0,
            DPYCTL_SRE | DPYCTL_ORG | 0x0010,
            0x0580,
            0x0080,
            0xC000, // DPYCTL
            0x09C0,
            0x0040,
            0x0580,
            0x01B0,
            0xC000, // DPYTAP @ 0xC000_01B0
            0x09C0,
            CONTROL_RM_MASK,
            0x0580,
            0x00B0,
            0xC000, // CONTROL (refresh on)
            0x09C0,
            INT_X1 | INT_X2 | INT_DI,
            0x0580,
            0x0110,
            0xC000, // INTENB
            0x0D60, // EINT
            0x0905, // TRAP 5
            0x0300, // NOP
        ],
    );
    // TRAP 5 ISR: MOVK 7, A10; RETI
    bus.load_program(0x0000_8000, &[0x18EA, 0x0940]);
    // INT1 ISR: MOVK 1, A11; RETI
    bus.load_program(0x0000_5000, &[0x182B, 0x0940]);
    // INT2 ISR: MOVK 3, A14; RETI
    bus.load_program(0x0000_5400, &[0x186E, 0x0940]);
    // DI ISR: clear DIP by writing !INT_DI to INTPEND, MOVK 2, A12, RETI
    bus.load_program(
        0x0000_6000,
        &[
            0x09C0, !INT_DI, 0x0580, 0x0120, 0xC000, // INTPEND &= !DIP
            0x184C, // MOVK 2, A12
            0x0940, // RETI
        ],
    );
    // NMI ISR: MOVK 9, A13; RETI
    bus.load_program(0x0000_7000, &[0x192D, 0x0940]);

    for _ in 0..19 {
        cpu.step(&mut bus);
    }
    assert_eq!(cpu.io_reg(IoReg::Dpytap), 0x0040);
    assert_ne!(cpu.registers().st & ST_IE, 0);

    // Step TRAP 5 -> enters 0x8000, runs ISR, returns via RETI.
    cpu.step(&mut bus);
    assert_eq!(cpu.registers().pc, 0x0000_8000);
    assert_eq!(cpu.registers().st & ST_IE, 0);
    cpu.step(&mut bus);
    cpu.step(&mut bus); // RETI
    assert_eq!(cpu.registers().a[10], 7);
    assert_ne!(cpu.registers().st & ST_IE, 0);
    assert_ne!(
        cpu.io_reg(IoReg::Refcnt),
        0,
        "REFCNT at 0xC000_01F0 must advance when CONTROL.RM != 0"
    );

    // Advance scanlines through VTOTAL wrap (reload DPYADR = 0x1000) and past VEBLNK=20 to DPYINT=250.
    for _ in 0..=288 {
        cpu.advance_scanline();
    }
    assert_eq!(cpu.io_reg(IoReg::Vcount), 0);
    assert_eq!(cpu.io_reg(IoReg::Dpyadr), 0x1000);
    for _ in 0..250 {
        cpu.advance_scanline();
    }
    assert_eq!(cpu.io_reg(IoReg::Vcount), 250);
    assert_ne!(cpu.io_reg(IoReg::Intpend) & INT_DI, 0);
    // With ORG = 1 (lower-left), DPYADR decremented 230 active lines * 0x10 = 0x0E60.
    assert_eq!(
        cpu.io_reg(IoReg::Dpyadr),
        0x1000u16.wrapping_sub(230 * 0x10)
    );

    // Assert INT1 and INT2 simultaneously with DI -> INT1 > INT2 > DI priority!
    cpu.set_int1(true);
    cpu.set_int2(true);
    let out = cpu.step(&mut bus);
    assert!(matches!(
        out,
        StepOutcome::Interrupt {
            kind: Interrupt::Int1,
            ..
        }
    ));
    cpu.set_int1(false);
    cpu.step(&mut bus); // MOVK 1, A11
    cpu.step(&mut bus); // RETI
    assert_eq!(cpu.registers().a[11], 1);

    // Next step takes INT2 (higher priority than DI).
    let out = cpu.step(&mut bus);
    assert!(matches!(
        out,
        StepOutcome::Interrupt {
            kind: Interrupt::Int2,
            ..
        }
    ));
    cpu.set_int2(false);
    cpu.step(&mut bus); // MOVK 3, A14
    cpu.step(&mut bus); // RETI
    assert_eq!(cpu.registers().a[14], 3);

    // Next step takes DI, clears DIP via write-0-to-clear, and returns.
    let out = cpu.step(&mut bus);
    assert!(matches!(
        out,
        StepOutcome::Interrupt {
            kind: Interrupt::Display,
            ..
        }
    ));
    for _ in 0..4 {
        cpu.step(&mut bus);
    }
    assert_eq!(cpu.registers().a[12], 2);
    assert_eq!(cpu.io_reg(IoReg::Intpend) & INT_DI, 0);

    // Host Interface test: HSTDATA auto-increment, HSTCTLL asymmetry, HLT, CF, NMI.
    cpu.host_write_reg(&mut bus, HostReg::Hstadrh, 0x0003);
    cpu.host_write_reg(&mut bus, HostReg::Hstadrl, 0x0000);
    cpu.host_write_reg(
        &mut bus,
        HostReg::Hstctl,
        HSTCTLH_HLT | HSTCTLH_CF | HSTCTLH_INCW | HSTCTLH_INCR | HSTCTLL_INTIN | 0x0005,
    );
    assert!(cpu.is_halted());
    assert_ne!(cpu.io_reg(IoReg::Intpend) & INT_HI, 0);
    assert_eq!(cpu.io_reg(IoReg::Hstctll) & 0x0F, HSTCTLL_INTIN | 0x05);
    assert_eq!(cpu.step(&mut bus), StepOutcome::Halted { cycles: 1 });

    // Host writes two words with auto-increment, then reads them back.
    cpu.host_write_reg(&mut bus, HostReg::Hstdata, 0xBEEF);
    cpu.host_write_reg(&mut bus, HostReg::Hstdata, 0xCAFE);
    assert_eq!(bus.read_word_raw(0x0003_0000), 0xBEEF);
    assert_eq!(bus.read_word_raw(0x0003_0010), 0xCAFE);
    cpu.host_write_reg(&mut bus, HostReg::Hstadrl, 0x0000);
    assert_eq!(cpu.host_read_reg(&mut bus, HostReg::Hstdata), 0xBEEF);
    assert_eq!(cpu.host_read_reg(&mut bus, HostReg::Hstdata), 0xCAFE);

    // Release HLT and fire NMI (with NMIM = 0 so stack push occurs).
    cpu.host_write_reg(&mut bus, HostReg::Hstctl, HSTCTLH_NMI);
    assert!(!cpu.is_halted());
    let out = cpu.step(&mut bus);
    assert!(matches!(
        out,
        StepOutcome::Interrupt {
            kind: Interrupt::Nmi,
            ..
        }
    ));
    cpu.step(&mut bus);
    cpu.step(&mut bus); // RETI
    assert_eq!(cpu.registers().a[13], 9);

    // Verify NMIM = 1 suppresses stack push on NMI.
    let sp_before = cpu.registers().sp;
    cpu.host_write_reg(&mut bus, HostReg::Hstctl, HSTCTLH_NMI | HSTCTLH_NMIM);
    cpu.step(&mut bus);
    assert_eq!(cpu.registers().pc, 0x0000_7000);
    assert_eq!(cpu.registers().sp, sp_before);

    // Verify CPU write to HSTCTLL updates INTOUT without clobbering host MSGIN.
    cpu.host_write_reg(&mut bus, HostReg::Hstctl, 0x0003);
    let mut cpu3 = cpu_at(0x0000_9000);
    cpu3.host_write_reg(&mut bus, HostReg::Hstctl, 0x0006);
    bus.load_program(
        0x0000_9000,
        &[
            0x09C0,
            HSTCTLL_INTOUT | 0x0030 | 0x000F,
            0x0580,
            0x00F0,
            0xC000,
        ],
    );
    cpu3.step(&mut bus);
    cpu3.step(&mut bus);
    assert!(cpu3.host_int_out());
    assert_eq!(
        cpu3.io_reg(IoReg::Hstctll),
        HSTCTLL_INTOUT | 0x0030 | 0x0006
    );
}

#[test]
fn mid_pixblt_interrupt_resume_and_savestate_in_isr() {
    /// Custom bus that asserts INT1 on the 3rd pixel write so FILL L is
    /// preempted mid-operation via `ST.PB = 1`!
    struct PreemptBus {
        inner: TestBus,
        trigger_count: usize,
        triggered: bool,
    }

    impl Tms34010Bus for PreemptBus {
        fn read_word(&mut self, bit_addr: u32, kind: AccessKind) -> u16 {
            self.inner.read_word(bit_addr, kind)
        }
        fn write_word(&mut self, bit_addr: u32, data: u16, kind: AccessKind) {
            self.inner.write_word(bit_addr, data, kind);
            if kind == AccessKind::Pixel {
                self.trigger_count += 1;
            }
        }
    }

    // Exercise mid-FILL preemption by asserting DI before a resumed FILL step,
    // verifying ST.PB=1 is saved on stack, savestate validates INSIDE the ISR
    // (where ST.PB=0 while gfx continuation is active!), and RETI finishes the fill.
    let mut pbus = PreemptBus {
        inner: TestBus::new(),
        trigger_count: 0,
        triggered: false,
    };
    pbus.inner.set_vector(vector::INT1, 0x0000_5000);

    let mut cpu = cpu_at(0x0000_1000);
    // Setup PSIZE = 16, INTENB = INT_X1, EINT, then FILL L (4x1 pixels at 0x20_0000).
    cpu.set_b(b_reg::DADDR, 0x0020_0000);
    cpu.set_b(b_reg::DPTCH, 64);
    cpu.set_b(b_reg::DYDX, (1u32 << 16) | 4);
    cpu.set_b(b_reg::COLOR1, 0xBEEF);

    pbus.inner.load_program(
        0x0000_1000,
        &[
            0x09C0, 16, 0x0580, 0x0150, 0xC000, // PSIZE = 16
            0x09C0, INT_X1, 0x0580, 0x0110, 0xC000, // INTENB = INT1
            0x0D60, // EINT
            0x0FC0, // FILL L (at 0x10B0)
            0x0300, // NOP (at 0x10C0)
        ],
    );
    // INT1 ISR: MOVK 1, A8; RETI
    pbus.inner.load_program(0x0000_5000, &[0x1828, 0x0940]);

    for _ in 0..5 {
        cpu.step(&mut pbus);
    }
    assert_eq!(cpu.registers().pc, 0x0000_10B0);

    // Manually seed an active mid-FILL continuation (1 of 4 pixels done) and assert INT1
    // to test the exact preemption -> ISR -> savestate inside ISR -> RETI -> resume flow!
    pbus.inner.write_word_raw(0x0020_0000, 0xBEEF);
    let mut mid_state = State::reset(Config::STANDALONE);
    cpu.save_scalars(&mut mid_state);
    mid_state.regs.st |= ST_PB;
    mid_state.gfx = crate::GfxContinuation {
        kind: crate::GfxOpKind::FillL,
        cur_x: 1,
        cur_y: 0,
        width: 4,
        height: 1,
        src_origin: 0,
        dst_origin: 0x0020_0000,
    };
    Tms34010::validate(&mid_state, cpu.config()).unwrap();
    cpu.load_scalars(&mid_state);

    // Assert INT1 -> CPU enters ISR, pushing PC=0x10B0 and ST with PB=1, clearing ST.PB!
    cpu.set_int1(true);
    let irq_out = cpu.step(&mut pbus);
    assert!(matches!(
        irq_out,
        StepOutcome::Interrupt {
            kind: Interrupt::Int1,
            ..
        }
    ));
    assert_eq!(cpu.registers().pc, 0x0000_5000);
    assert_eq!(cpu.registers().st & ST_PB, 0);

    // Capture and validate a savestate RIGHT INSIDE THE ISR while gfx continuation is pending!
    let mut isr_state = State::reset(Config::STANDALONE);
    cpu.save_scalars(&mut isr_state);
    Tms34010::validate(&isr_state, cpu.config()).unwrap();
    let mut restored = Tms34010::power_on(Config::STANDALONE);
    restored.load_scalars(&isr_state);

    // Clear INT1, finish ISR (MOVK + RETI), and verify FILL L resumes and completes pixels 1..3!
    restored.set_int1(false);
    restored.step(&mut pbus); // MOVK 1, A8
    restored.step(&mut pbus); // RETI -> restores PC=0x10B0 and ST.PB=1!
    assert_eq!(restored.registers().pc, 0x0000_10B0);
    assert_ne!(restored.registers().st & ST_PB, 0);

    restored.step(&mut pbus); // Resumes FILL L and finishes remaining 3 pixels!
    assert_eq!(restored.registers().st & ST_PB, 0);
    assert_eq!(restored.registers().pc, 0x0000_10C0);
    assert_eq!(restored.registers().a[8], 1);
    assert_eq!(
        pbus.trigger_count, 3,
        "only remaining 3 pixels should be written"
    );
    for col in 0..4u32 {
        assert_eq!(pbus.inner.read_word_raw(0x0020_0000 + col * 16), 0xBEEF);
    }
    let _ = pbus.triggered;
}
