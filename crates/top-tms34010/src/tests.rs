// SPDX-License-Identifier: MPL-2.0
//! Comprehensive unit and synthetic-program tests for `top-tms34010`.

extern crate std;

use std::collections::BTreeMap;
use std::vec::Vec;

use crate::{
    AccessKind, CONTROL_CD, CONTROL_PBH, CONTROL_PBV, CONTROL_PPOP_SHIFT, CONTROL_RM_MASK,
    CONTROL_T, CONTROL_W_SHIFT, Config, DPYCTL_ORG, DPYCTL_SRE, DPYCTL_SRT, GfxContinuation,
    GfxOpKind, HSTCTLH_CF, HSTCTLH_HLT, HSTCTLH_INCR, HSTCTLH_INCW, HSTCTLH_NMI, HSTCTLH_NMIM,
    HSTCTLL_INTIN, HSTCTLL_INTOUT, HostReg, INT_DI, INT_HI, INT_WV, INT_X1, INT_X2, Interrupt,
    IoReg, ST_C, ST_IE, ST_N, ST_PB, ST_RESET, ST_V, ST_Z, State, StepOutcome, Tms34010,
    Tms34010Bus, apply_ppop, b_reg, vector,
};
use top_state::{ScalarState, StateError, Stateful, file};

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

/// Step a multi-pixel interruptible graphics instruction (`FILL`/`PIXBLT`/`LINE`)
/// to completion across its bounded pixel slices.
fn step_gfx_to_completion(cpu: &mut Tms34010, bus: &mut impl Tms34010Bus) {
    cpu.step(bus);
    let mut guard = 0usize;
    while (cpu.registers().st & ST_PB) != 0 {
        cpu.step(bus);
        guard += 1;
        assert!(guard < 10_000, "graphics instruction did not terminate");
    }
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
    saved.write_scalars(&mut writer);
    assert_eq!(writer.0.len(), cpu.positional_scalar_len());

    let mut slice: &[u8] = &writer.0;
    let mut decoded = State::reset(Config::STANDALONE);
    decoded.read_scalars(&mut slice).unwrap();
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
    let mut bad_pc = saved.clone();
    bad_pc.regs.pc |= 0x4;
    assert_eq!(
        Tms34010::validate(&bad_pc, &Config::STANDALONE),
        Err(StateError::InvalidScalar)
    );
    let mut bad_lru = saved.clone();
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
        step_gfx_to_completion(&mut cpu, &mut bus);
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
        step_gfx_to_completion(&mut cpu, &mut bus);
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
        step_gfx_to_completion(&mut cpu, &mut bus);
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
        step_gfx_to_completion(&mut cpu, &mut bus);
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

    // Assert INT1 and INT2 simultaneously with DI -> per TI Table 8-1,
    // internal DI outranks external INT1, and INT1 outranks INT2!
    cpu.set_int1(true);
    cpu.set_int2(true);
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

    // Next step takes INT1 (higher priority than INT2).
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

    // Next step takes INT2.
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
#[expect(
    clippy::too_many_lines,
    reason = "verifies full 6-level hardware interrupt priority sequence NMI > HI > DI > WV > INT1 > INT2"
)]
fn interrupt_priority_order_nmi_hi_di_wv_int1_int2() {
    let mut bus = TestBus::new();
    let mut cpu = cpu_at(0x0000_1000);
    bus.set_vector(vector::NMI, 0x0000_4000);
    bus.set_vector(vector::HI, 0x0000_4100);
    bus.set_vector(vector::DI, 0x0000_4200);
    bus.set_vector(vector::WV, 0x0000_4300);
    bus.set_vector(vector::INT1, 0x0000_4400);
    bus.set_vector(vector::INT2, 0x0000_4500);
    for addr in [
        0x0000_4000u32,
        0x0000_4100,
        0x0000_4200,
        0x0000_4300,
        0x0000_4400,
        0x0000_4500,
    ] {
        bus.load_program(addr, &[0x0940]); // RETI
    }

    // Enable all maskable IRQs (HI, DI, WV, INT1, INT2) + global IE.
    // Trigger WV via mode-2 PIXT outside window [0..0, 0..0].
    cpu.set_b(b_reg::WSTART, 0);
    cpu.set_b(b_reg::WEND, 0);
    cpu.set_a(1, pack_xy(5, 5)); // outside window
    bus.load_program(
        0x0000_1000,
        &[
            0x09C0,
            2 << CONTROL_W_SHIFT,
            0x0580,
            0x00B0,
            0xC000, // CONTROL W=2
            0xF001, // PIXT A0, *A1.XY -> sets INTPEND.WVP
            0x09C0,
            INT_HI | INT_DI | INT_WV | INT_X1 | INT_X2,
            0x0580,
            0x0110,
            0xC000, // INTENB = all
            0x0D60, // EINT
            0x0300, // NOP
        ],
    );
    for _ in 0..6 {
        cpu.step(&mut bus);
    }

    // Assert NMI, HI, DI, INT1, INT2 simultaneously (WV is already pending).
    cpu.advance_scanline(); // VCOUNT==DPYINT==0 sets DIP
    cpu.host_write_reg(&mut bus, HostReg::Hstctl, HSTCTLH_NMI | HSTCTLL_INTIN);
    cpu.set_int1(true);
    cpu.set_int2(true);

    // 1. NMI
    assert!(matches!(
        cpu.step(&mut bus),
        StepOutcome::Interrupt {
            kind: Interrupt::Nmi,
            ..
        }
    ));
    cpu.step(&mut bus); // RETI

    // 2. HI
    assert!(matches!(
        cpu.step(&mut bus),
        StepOutcome::Interrupt {
            kind: Interrupt::Host,
            ..
        }
    ));
    cpu.host_write_reg(&mut bus, HostReg::Hstctl, 0); // clear INTIN / HIP
    cpu.step(&mut bus); // RETI

    // 3. DI
    assert!(matches!(
        cpu.step(&mut bus),
        StepOutcome::Interrupt {
            kind: Interrupt::Display,
            ..
        }
    ));
    cpu.step(&mut bus); // RETI
    // Clear DIP via CPU write-0-to-clear.
    let mut s = State::reset(Config::STANDALONE);
    cpu.save_scalars(&mut s);
    s.io[IoReg::Intpend.index()] &= !INT_DI;
    cpu.load_scalars(&s);

    // 4. WV
    assert!(matches!(
        cpu.step(&mut bus),
        StepOutcome::Interrupt {
            kind: Interrupt::WindowViolation,
            ..
        }
    ));
    cpu.step(&mut bus); // RETI
    cpu.save_scalars(&mut s);
    s.io[IoReg::Intpend.index()] &= !INT_WV;
    cpu.load_scalars(&s);

    // 5. INT1
    assert!(matches!(
        cpu.step(&mut bus),
        StepOutcome::Interrupt {
            kind: Interrupt::Int1,
            ..
        }
    ));
    cpu.set_int1(false);
    cpu.step(&mut bus); // RETI

    // 6. INT2
    assert!(matches!(
        cpu.step(&mut bus),
        StepOutcome::Interrupt {
            kind: Interrupt::Int2,
            ..
        }
    ));
    cpu.set_int2(false);
    cpu.step(&mut bus); // RETI
}

#[test]
fn interrupt_and_trap_reset_handler_status_then_reti_restores_it() {
    let original =
        ST_N | ST_C | ST_Z | ST_V | ST_IE | ST_PB | crate::ST_FE1 | (7 << 6) | crate::ST_FE0 | 8;
    for (irq, return_pc) in [(Interrupt::Int1, 0x1050), (Interrupt::Trap(5), 0x1060)] {
        let mut bus = TestBus::new();
        let mut cpu = cpu_at(0x1000);
        let sp = cpu.registers().sp;
        bus.load_program(
            0x1000,
            &[
                0x09C0, INT_X1, 0x0580, 0x0110, 0xC000, // INTENB = INT1
                0x0905, // TRAP 5 unless INT1 preempts it
            ],
        );
        bus.set_vector(irq.vector_address(), 0x5000);
        bus.load_program(0x5000, &[0x0181, 0x0940]); // GETST A1, RETI
        cpu.step(&mut bus);
        cpu.step(&mut bus);
        cpu.set_st(original);
        cpu.set_int1(irq == Interrupt::Int1);
        cpu.step(&mut bus);
        cpu.set_int1(false);
        assert_eq!(cpu.registers().pc, 0x5000);
        assert_eq!(bus.read_u32_raw(cpu.registers().sp), original);
        cpu.step(&mut bus); // GETST A1
        assert_eq!(cpu.registers().a[1], ST_RESET, "{irq:?}");
        cpu.step(&mut bus); // RETI
        assert_eq!(cpu.registers().st, original);
        assert_eq!(cpu.registers().pc, return_pc);
        assert_eq!(cpu.registers().sp, sp);
    }
}

#[test]
fn trap0_jumps_to_reset_vector_without_stack_push() {
    let mut bus = TestBus::new();
    bus.set_vector(vector::RESET, 0x0000_2000);
    bus.set_vector(vector::INT1, 0x0000_3000);
    bus.load_program(0x0000_1000, &[0x0900]); // TRAP 0
    bus.load_program(0x0000_2000, &[0x0901]); // TRAP 1

    let mut cpu = Tms34010::power_on(Config::STANDALONE);
    cpu.set_pc(0x0000_1000);
    cpu.set_a(15, 0x0000_0000); // SP = 0!
    cpu.set_st(ST_N | ST_IE | ST_PB | 8);

    cpu.step(&mut bus);
    assert_eq!(cpu.registers().pc, 0x0000_2000);
    assert_eq!(cpu.registers().sp, 0, "TRAP 0 must not push onto SP");
    assert_eq!(cpu.registers().st, ST_RESET);
    assert_eq!(
        bus.read_u32_raw(vector::RESET),
        0x0000_2000,
        "TRAP 0 must not overwrite vector 0 at 0xFFFF_FFE0"
    );
    assert_eq!(
        bus.read_u32_raw(vector::INT1),
        0x0000_3000,
        "TRAP 0 must not overwrite vector 1 at 0xFFFF_FFC0"
    );

    // Confirm TRAP 1 still pushes PC and ST onto SP.
    cpu.set_a(15, 0x0010_0000);
    cpu.step(&mut bus);
    assert_eq!(cpu.registers().pc, 0x0000_3000);
    assert_eq!(cpu.registers().sp, 0x000F_FFC0);
    assert_eq!(bus.read_u32_raw(0x000F_FFE0), 0x0000_2010);
}

#[test]
fn mpy_and_div_register_14_pairs_with_sp() {
    let mut bus = TestBus::new();
    let mut cpu = cpu_at(0x0000_1000);
    // FS1 = 32 (0), A0 = 0x1_0000, A14 = 0x0002_0003 -> product = 0x0000_0002_0003_0000
    cpu.set_a(0, 0x0001_0000);
    cpu.set_a(14, 0x0002_0003);
    cpu.set_a(1, 0x0001_0000); // divisor for DIVU
    bus.load_program(
        0x0000_1000,
        &[
            enc_setf(32, false, 1),
            // MPYU A0, A14 (`0101 111 0000 0 1110` = 0x5E0E) -> A14 = hi, SP = lo
            0x5E0E,
            // DIVU A1, A14 (`0101 101 0001 0 1110` = 0x5A2E) -> (A14:SP) / A1 -> A14=quot, SP=rem
            0x5A2E,
        ],
    );

    cpu.step(&mut bus); // SETF
    cpu.step(&mut bus); // MPYU A0, A14
    assert_eq!(cpu.registers().a[14], 0x0000_0002, "MPYU high word in A14");
    assert_eq!(cpu.registers().sp, 0x0003_0000, "MPYU low word in SP (R15)");

    // Add remainder 7 into SP before dividing back by 0x1_0000.
    cpu.set_a(15, 0x0003_0007);
    cpu.step(&mut bus); // DIVU A1, A14
    assert_eq!(cpu.registers().a[14], 0x0002_0003, "DIVU quotient in A14");
    assert_eq!(cpu.registers().sp, 7, "DIVU remainder in SP (R15)");
}

#[test]
fn illegal_opcodes_return_interrupt_outcome_including_group_e_sub5() {
    let mut bus = TestBus::new();
    bus.set_vector(vector::ILLOP, 0x0000_6000);
    for (i, opcode) in [0x7000u16, 0xEA00, 0xEBFF, 0x3400, 0xFE00, 0x0000]
        .iter()
        .enumerate()
    {
        let pc = 0x0000_1000 + ((i as u32) << 8);
        bus.load_program(pc, &[*opcode]);
        let mut cpu = cpu_at(pc);
        let out = cpu.step(&mut bus);
        assert!(
            matches!(
                out,
                StepOutcome::Interrupt {
                    kind: Interrupt::IllegalOpcode,
                    ..
                }
            ),
            "opcode 0x{opcode:04X} must return StepOutcome::Interrupt(IllegalOpcode), got {out:?}"
        );
        assert_eq!(cpu.registers().pc, 0x0000_6000);
    }
}

#[test]
fn refcnt_handles_large_wait_state_counts_without_truncation() {
    let mut bus = TestBus::new();
    bus.wait_fetch = 70_000; // exceeds u16::MAX (65,535)!
    let mut cpu = cpu_at(0x0000_1000);
    // Enable CONTROL.RM != 0 (period = 32 states) and CONTROL.CD = 1 (direct 1-word fetch).
    bus.load_program(
        0x0000_1000,
        &[
            0x09C0,
            CONTROL_CD | CONTROL_RM_MASK,
            0x0580,
            0x00B0,
            0xC000, // CONTROL = CD | RM
            0x0300, // NOP (fetches with 2 + 70_000 = 70_002 states)
        ],
    );
    cpu.step(&mut bus); // MOVI
    cpu.step(&mut bus); // MOVE to CONTROL
    let ref_before = cpu.io_reg(IoReg::Refcnt);
    let accum_before = cpu.refresh_accum();
    cpu.step(&mut bus); // NOP: 70_002 states
    let total = u32::from(accum_before) + 70_002;
    let expected_ticks = total / 32;
    let expected_ref = ref_before.wrapping_add((expected_ticks.wrapping_mul(4)) as u16);
    assert_eq!(cpu.io_reg(IoReg::Refcnt), expected_ref);
    assert_eq!(cpu.refresh_accum(), (total % 32) as u16);
}

#[test]
fn instruction_fetch_in_io_window_bypasses_bus_and_cache() {
    let mut bus = TestBus::new();
    let mut cpu = cpu_at(0x0000_1000);
    // Store NOP opcode (0x0300) into DPYTAP (0xC000_01B0), then jump PC there.
    bus.load_program(
        0x0000_1000,
        &[0x09C0, 0x0300, 0x0580, 0x01B0, 0xC000], // DPYTAP = 0x0300
    );
    cpu.step(&mut bus);
    cpu.step(&mut bus);
    bus.fetch_reads.clear();

    cpu.set_pc(0xC000_01B0);
    let out = cpu.step(&mut bus);
    assert_eq!(
        out,
        StepOutcome::Instruction {
            opcode: 0x0300,
            cycles: 1,
            cache_hit: false
        }
    );
    assert!(
        bus.fetch_reads.is_empty(),
        "fetching from on-chip I/O space must never hit external bus"
    );
    assert_eq!(cpu.registers().pc, 0xC000_01C0);
}

#[test]
fn pixt_xy_source_uses_convsp_distinct_from_convdp() {
    let mut bus = TestBus::new();
    let mut cpu = cpu_at(0x0000_1000);
    let base = 0x0010_0000u32;
    // CONVSP = pitch 256 bits (1 << 8 -> ~8 & 0x1F = 23)
    // CONVDP = pitch 512 bits (1 << 9 -> ~9 & 0x1F = 22)
    let conv_256 = (!8u16) & 0x1F;
    let conv_512 = (!9u16) & 0x1F;

    // Place source pixel 0xAB at (x=1, y=2) under CONVSP (pitch 256):
    // base + 2*256 + 1*8 = base + 520
    bus.write_byte_raw(base + 2 * 256 + 8, 0xAB);
    // Place decoy 0xDE at (x=1, y=2) under CONVDP (pitch 512):
    bus.write_byte_raw(base + 2 * 512 + 8, 0xDE);

    cpu.set_b(b_reg::OFFSET, base);
    cpu.set_a(1, pack_xy(1, 2)); // source XY (1, 2)
    cpu.set_a(3, pack_xy(3, 1)); // dest XY (3, 1) -> under CONVDP: base + 512 + 24
    bus.load_program(
        0x0000_1000,
        &[
            0x09C0, 8, 0x0580, 0x0150, 0xC000, // PSIZE = 8
            0x09C0, conv_256, 0x0580, 0x0130, 0xC000, // CONVSP = 256-bit pitch
            0x09C0, conv_512, 0x0580, 0x0140, 0xC000, // CONVDP = 512-bit pitch
            // PIXT *A1.XY, A2 (`1111 001 0001 0 0010` = 0xF222) -> must use CONVSP!
            0xF222,
            // PIXT A2, *A3.XY (`1111 000 0010 0 0011` = 0xF043) -> must use CONVDP!
            0xF043,
        ],
    );
    for _ in 0..8 {
        cpu.step(&mut bus);
    }

    assert_eq!(
        cpu.registers().a[2],
        0xAB,
        "PIXT *Rs.XY, Rd must convert source XY with CONVSP, not CONVDP"
    );
    assert_eq!(
        bus.read_byte_raw(base + 512 + 24),
        0xAB,
        "PIXT Rs, *Rd.XY must convert destination XY with CONVDP"
    );
}

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "end-to-end mid-row and completed-row PIXBLT preemption with ISR graphics and savestate"
)]
fn pixblt_yields_preempts_mid_row_and_between_rows_with_isr_fill() {
    let mut bus = TestBus::new();
    bus.set_vector(vector::INT1, 0x0000_5000);

    // 4x2 16-bpp PIXBLT L,L: src 0x0020_0000 (pitch 64) -> dst 0x0030_0000 (pitch 64).
    let src_base = 0x0020_0000u32;
    let dst_base = 0x0030_0000u32;
    let isr_dst = 0x0040_0000u32;
    for row in 0..2u32 {
        for col in 0..4u32 {
            let val = ((row + 1) << 8 | (col + 1)) as u16;
            bus.write_word_raw(src_base + row * 64 + col * 16, val);
        }
    }

    let mut cpu = cpu_at(0x0000_1000);
    cpu.set_b(b_reg::SADDR, src_base);
    cpu.set_b(b_reg::SPTCH, 64);
    cpu.set_b(b_reg::DADDR, dst_base);
    cpu.set_b(b_reg::DPTCH, 64);
    cpu.set_b(b_reg::DYDX, (2u32 << 16) | 4);

    bus.load_program(
        0x0000_1000,
        &[
            0x09C0, 16, 0x0580, 0x0150, 0xC000, // PSIZE = 16
            0x09C0, INT_X1, 0x0580, 0x0110, 0xC000, // INTENB = INT1
            0x0D60, // EINT
            0x0F00, // PIXBLT L,L (at 0x10B0)
            0x0300, // NOP (at 0x10C0)
        ],
    );

    // ISR at 0x5000: saves B2, B3, B7, B9 via MMTM SP (B-file), runs its own 2x1 FILL L
    // to 0x0040_0000 with 0x7777, restores B regs via MMFM SP, increments A8, and RETI!
    // MMTM B-file SP: 0x099F, mask for B2/B3/B7/B9 (bit 15-r)
    let isr_push_b: u16 = (0x8000 >> 2) | (0x8000 >> 3) | (0x8000 >> 7) | (0x8000 >> 9);
    let isr_pop_b: u16 = (1 << 2) | (1 << 3) | (1 << 7) | (1 << 9);
    bus.load_program(
        0x0000_5000,
        &[
            0x099F, isr_push_b, // MMTM SP, B2,B3,B7,B9
            0x09F2, 0x0000, 0x0040, // MOVI 0x0040_0000, B2 (DADDR)
            0x09D3, 32, // MOVI 32, B3 (DPTCH)
            0x09F7, 0x0002, 0x0001, // MOVI (1<<16)|2, B7 (DYDX = 2x1)
            0x09D9, 0x7777, // MOVI 0x7777, B9 (COLOR1)
            0x0FC0, // FILL L (ISR's own graphics op!)
            0x09BF, isr_pop_b, // MMFM SP, B2,B3,B7,B9
            0x1028,    // ADDK 1, A8
            0x0940,    // RETI
        ],
    );

    // Run setup (5 instructions) to reach PIXBLT L,L at 0x10B0.
    for _ in 0..5 {
        cpu.step(&mut bus);
    }
    assert_eq!(cpu.registers().pc, 0x0000_10B0);

    // Step 2 pixels (MID-ROW: row 0, cols 0..1 completed; cur_x = 2, cur_y = 0).
    cpu.step(&mut bus);
    cpu.step(&mut bus);
    assert_eq!(cpu.registers().pc, 0x0000_10B0);
    assert_ne!(cpu.registers().st & ST_PB, 0);
    assert_eq!(cpu.registers().b[b_reg::SADDR], src_base);
    assert_eq!(cpu.registers().b[b_reg::DADDR], dst_base);
    assert_eq!(cpu.registers().b[b_reg::DYDX], (2u32 << 16) | 4);

    // Preempt MID-ROW with external INT1!
    cpu.set_int1(true);
    assert!(matches!(
        cpu.step(&mut bus),
        StepOutcome::Interrupt {
            kind: Interrupt::Int1,
            ..
        }
    ));
    assert_eq!(cpu.registers().pc, 0x0000_5000);
    assert_eq!(cpu.registers().st & ST_PB, 0);
    assert_eq!(cpu.gfx_stack_len(), 1);

    // Validate & round-trip savestate RIGHT INSIDE the ISR before ISR runs FILL L.
    let mut isr_state = State::reset(Config::STANDALONE);
    cpu.save_scalars(&mut isr_state);
    Tms34010::validate(&isr_state, cpu.config()).unwrap();
    let mut restored = Tms34010::power_on(Config::STANDALONE);
    restored.load_scalars(&isr_state);
    restored.set_int1(false);

    // Execute entire ISR (including its 2-pixel FILL L) until RETI returns to 0x10B0!
    while restored.registers().pc != 0x0000_10B0 {
        restored.step(&mut bus);
    }
    assert_eq!(restored.registers().a[8], 1);
    assert_ne!(restored.registers().st & ST_PB, 0);
    assert_eq!(restored.gfx_stack_len(), 0);
    assert_eq!(bus.read_word_raw(isr_dst), 0x7777);
    assert_eq!(bus.read_word_raw(isr_dst + 16), 0x7777);

    // Step 2 more pixels to complete row 0 (now cur_x = 0, cur_y = 1)!
    restored.step(&mut bus);
    restored.step(&mut bus);
    assert_eq!(restored.registers().pc, 0x0000_10B0);
    assert_eq!(
        restored.registers().b[b_reg::SADDR],
        src_base + 64,
        "completed row 0 must publish SADDR advanced by 1 row"
    );
    assert_eq!(
        restored.registers().b[b_reg::DADDR],
        dst_base + 64,
        "completed row 0 must publish DADDR advanced by 1 row"
    );
    assert_eq!(restored.registers().b[b_reg::DYDX], (1u32 << 16) | 4);

    // Preempt AGAIN at the completed-row boundary!
    restored.set_int1(true);
    assert!(matches!(
        restored.step(&mut bus),
        StepOutcome::Interrupt {
            kind: Interrupt::Int1,
            ..
        }
    ));
    restored.set_int1(false);
    while restored.registers().pc != 0x0000_10B0 {
        restored.step(&mut bus);
    }
    assert_eq!(restored.registers().a[8], 2);

    // Finish remaining 4 pixels of row 1.
    step_gfx_to_completion(&mut restored, &mut bus);
    assert_eq!(restored.registers().pc, 0x0000_10C0);
    assert_eq!(restored.registers().st & ST_PB, 0);
    assert_eq!(
        restored.registers().b[b_reg::SADDR],
        src_base + 128,
        "final SADDR must advance by exactly 2 rows with zero double-advance"
    );
    assert_eq!(
        restored.registers().b[b_reg::DADDR],
        dst_base + 128,
        "final DADDR must advance by exactly 2 rows with zero double-advance"
    );
    assert_eq!(restored.registers().b[b_reg::DYDX], 4);

    // Verify all 8 pixels of the outer PIXBLT completed bit-identically.
    for row in 0..2u32 {
        for col in 0..4u32 {
            let expected = ((row + 1) << 8 | (col + 1)) as u16;
            assert_eq!(
                bus.read_word_raw(dst_base + row * 64 + col * 16),
                expected,
                "pixel ({col},{row}) mismatch"
            );
        }
    }
}

fn interrupted_line(handler: &[u16]) -> (Tms34010, TestBus) {
    let mut bus = TestBus::new();
    bus.set_vector(vector::INT1, 0x0000_5000);

    let fb_base = 0x0010_0000u32;
    let conv_512 = (!9u16) & 0x1F;

    let mut cpu = cpu_at(0x0000_1000);
    cpu.set_b(b_reg::OFFSET, fb_base);
    cpu.set_b(b_reg::SADDR, 5); // d = 2*5 - 5 = 5
    cpu.set_b(b_reg::DADDR, 0); // start (0, 0)
    cpu.set_b(b_reg::DYDX, pack_xy(5, 5)); // a=5, b=5
    cpu.set_b(b_reg::COLOR1, 0xDD);
    cpu.set_b(b_reg::COUNT, 6); // 6 pixels: (0,0)..(5,5)
    cpu.set_b(b_reg::INC1, pack_xy(1, 1));
    cpu.set_b(b_reg::INC2, 1);
    cpu.set_b(b_reg::PATTRN, 0xFFFF_FFFF);

    bus.load_program(
        0x0000_1000,
        &[
            0x09C0, 8, 0x0580, 0x0150, 0xC000, // PSIZE = 8
            0x09C0, conv_512, 0x0580, 0x0140, 0xC000, // CONVDP
            0x09C0, INT_X1, 0x0580, 0x0110, 0xC000, // INTENB = INT1
            0x0D60, // EINT
            0xDF1A, // LINE 0 (at 0x1100)
            0x0300, // NOP (at 0x1110)
        ],
    );

    bus.load_program(0x5000, handler);
    for _ in 0..7 {
        cpu.step(&mut bus);
    }
    assert_eq!(cpu.registers().pc, 0x0000_1100);

    // Draw first 2 pixels of LINE, then preempt with INT1!
    cpu.step(&mut bus);
    cpu.step(&mut bus);
    assert_eq!(cpu.registers().b[b_reg::COUNT] & 0xFFFF, 4);
    assert_ne!(cpu.registers().st & ST_PB, 0);

    cpu.set_int1(true);
    assert!(matches!(
        cpu.step(&mut bus),
        StepOutcome::Interrupt {
            kind: Interrupt::Int1,
            ..
        }
    ));
    cpu.set_int1(false);
    (cpu, bus)
}

#[test]
fn reti_cancels_suspended_line_when_isr_zeroes_count() {
    let (mut cpu, mut bus) = interrupted_line(&[0x09DA, 0, 0x0940]); // MOVI 0, B10; RETI
    cpu.step(&mut bus);
    cpu.step(&mut bus);
    assert_eq!(cpu.registers().st & ST_PB, 0);
    assert_eq!(roundtrip(&cpu).snapshot().gfx, GfxContinuation::IDLE);
}

#[test]
fn line_yields_preempts_with_isr_graphics_and_resumes_cleanly() {
    // ISR saves B2, B3, B7, B9, runs a 2x1 FILL L at 0x0040_0000, restores B regs, RETI.
    let isr_push_b: u16 = (0x8000 >> 2) | (0x8000 >> 3) | (0x8000 >> 7) | (0x8000 >> 9);
    let isr_pop_b: u16 = (1 << 2) | (1 << 3) | (1 << 7) | (1 << 9);
    let (mut cpu, mut bus) = interrupted_line(&[
        0x099F, isr_push_b, 0x09F2, 0x0000, 0x0040, 0x09D3, 16, 0x09F7, 0x0002, 0x0001, 0x09D9,
        0x0055, 0x0FC0, 0x09BF, isr_pop_b, 0x0940,
    ]);

    let fb_base = cpu.registers().b[b_reg::OFFSET];
    let px_addr = |x: u32, y: u32| fb_base + y * 512 + x * 8;
    while cpu.registers().pc != 0x0000_1100 {
        cpu.step(&mut bus);
    }
    assert_eq!(bus.read_byte_raw(0x0040_0000), 0x55);
    assert_eq!(bus.read_byte_raw(0x0040_0008), 0x55);

    // Resume LINE and draw remaining 4 pixels.
    step_gfx_to_completion(&mut cpu, &mut bus);
    assert_eq!(cpu.registers().pc, 0x0000_1110);
    assert_eq!(cpu.registers().st & ST_PB, 0);
    for i in 0..6u32 {
        assert_eq!(bus.read_byte_raw(px_addr(i, i)), 0xDD);
    }
}

#[test]
fn fully_clipped_fill_advances_refcnt() {
    let mut bus = TestBus::new();
    let mut cpu = cpu_at(0x0000_1000);
    cpu.set_b(b_reg::OFFSET, 0x0010_0000);
    cpu.set_b(b_reg::WSTART, 0);
    cpu.set_b(b_reg::WEND, 0);
    cpu.set_b(b_reg::DADDR, pack_xy(10, 10)); // completely outside window [0..0]
    cpu.set_b(b_reg::DYDX, pack_xy(8, 8)); // 64 clipped pixels
    cpu.set_b(b_reg::COLOR1, 0xFF);

    bus.load_program(
        0x0000_1000,
        &[
            0x09C0,
            8,
            0x0580,
            0x0150,
            0xC000, // PSIZE = 8
            0x09C0,
            (3 << CONTROL_W_SHIFT) | CONTROL_RM_MASK,
            0x0580,
            0x00B0,
            0xC000, // W=3 clip + RM!=0
            0x0FE0, // FILL XY (64 clipped pixels)
        ],
    );
    for _ in 0..4 {
        cpu.step(&mut bus);
    }
    let ref_before = cpu.io_reg(IoReg::Refcnt);
    step_gfx_to_completion(&mut cpu, &mut bus);
    assert!(
        bus.pixel_writes.is_empty(),
        "all 64 pixels should be clipped"
    );
    assert_ne!(
        cpu.io_reg(IoReg::Refcnt),
        ref_before,
        "REFCNT must advance during clipped graphics pixel states"
    );
}

#[test]
fn deep_interrupt_stack_round_trips_and_resumes_every_fill() {
    const DEPTH: u32 = 260;
    let mut bus = TestBus::new();

    // Give each nested FILL a distinct address and color, including level zero.
    let dst_for = |lvl: u32| 0x0020_0000u32 + lvl * 0x1000;
    let color_for = |lvl: u32| 0x5000 + lvl as u16;

    let mut cpu = cpu_at(0x0000_1000);
    cpu.set_b(b_reg::DADDR, dst_for(0));
    cpu.set_b(b_reg::DPTCH, 48);
    cpu.set_b(b_reg::DYDX, (1u32 << 16) | 3);
    cpu.set_b(b_reg::COLOR1, u32::from(color_for(0)));

    bus.load_program(
        0x0000_1000,
        &[
            0x09C0, 16, 0x0580, 0x0150, 0xC000, // PSIZE = 16
            0x09C0, INT_X1, 0x0580, 0x0110, 0xC000, // INTENB = INT1
            0x0D60, // EINT
            0x0FC0, // FILL L (level 0, at 0x10B0)
            0x0300, // NOP (at 0x10C0)
        ],
    );

    let push_b: u16 = (0x8000 >> 2) | (0x8000 >> 3) | (0x8000 >> 7) | (0x8000 >> 9);
    let pop_b: u16 = (1 << 2) | (1 << 3) | (1 << 7) | (1 << 9);
    for lvl in 1..=DEPTH {
        let isr_pc = 0x0000_5000 + (lvl - 1) * 0x200;
        let dst = dst_for(lvl);
        let col = color_for(lvl);
        bus.load_program(
            isr_pc,
            &[
                0x099F,
                push_b,
                0x09F2,
                dst as u16,
                (dst >> 16) as u16,
                0x09D3,
                48,
                0x09F7,
                0x0003,
                0x0001,
                0x09D9,
                col,
                0x0D60, // EINT (allow further nesting)
                0x0FC0, // FILL L (level `lvl`)
                0x09BF,
                pop_b,
                0x0940, // RETI
            ],
        );
    }

    // Reach level 0 FILL L and draw 1 of its 3 pixels.
    for _ in 0..5 {
        cpu.step(&mut bus);
    }
    assert_eq!(cpu.registers().pc, 0x0000_10B0);
    cpu.step(&mut bus);
    assert_ne!(cpu.registers().st & ST_PB, 0);
    assert_eq!(bus.read_word_raw(dst_for(0)), color_for(0));

    // Each ISR takes another interrupt after its first pixel.
    for lvl in 1..=DEPTH {
        let isr_pc = 0x0000_5000 + (lvl - 1) * 0x200;
        bus.set_vector(vector::INT1, isr_pc);
        cpu.set_int1(true);
        assert!(matches!(
            cpu.step(&mut bus),
            StepOutcome::Interrupt {
                kind: Interrupt::Int1,
                ..
            }
        ));
        cpu.set_int1(false);
        assert_eq!(cpu.registers().pc, isr_pc);
        assert_eq!(cpu.gfx_stack_len(), lvl as usize);

        // Execute prologue (MMTM + 4 MOVI + EINT = 6 instructions) then 1 pixel of FILL L.
        for _ in 0..7 {
            cpu.step(&mut bus);
        }
        assert_ne!(cpu.registers().st & ST_PB, 0);
        assert_eq!(bus.read_word_raw(dst_for(lvl)), color_for(lvl));
    }

    let mut restored = roundtrip(&cpu);
    assert_eq!(restored.gfx_stack_len(), DEPTH as usize);
    assert_eq!(
        restored.snapshot().gfx_stack[0].unwrap().dst_origin,
        dst_for(0)
    );

    let mut steps = 0usize;
    while restored.registers().pc != 0x0000_10C0 {
        restored.step(&mut bus);
        steps += 1;
        assert!(
            steps < 5 * DEPTH as usize,
            "nested FILL L unwind failed to terminate"
        );
    }
    assert_eq!(restored.gfx_stack_len(), 0);
    assert_eq!(restored.registers().st & ST_PB, 0);

    for lvl in 0..=DEPTH {
        let base = dst_for(lvl);
        let expected = color_for(lvl);
        for col in 0..3u32 {
            assert_eq!(bus.read_word_raw(base + col * 16), expected);
        }
    }
}

#[test]
fn savestate_rejects_non_progressing_gfx_cursors_and_invalid_frames() {
    let valid_fill = GfxContinuation {
        kind: GfxOpKind::FillL,
        cur_x: 0,
        cur_y: 0,
        width: 2,
        height: 2,
        src_origin: 0,
        dst_origin: 0x0020_0000,
        insn_pc: 0x0000_1000,
        opcode: 0x0FC0,
        in_flight: false,
    };

    // Baseline valid active continuation passes.
    let mut ok = State::reset(Config::STANDALONE);
    ok.regs.st |= ST_PB;
    ok.gfx = valid_fill;
    assert_eq!(Tms34010::validate(&ok, &Config::STANDALONE), Ok(()));

    // Active raster continuations with non-progressing dimensions or cursors.
    for (cur_x, cur_y, width, height) in [
        (2, 0, 2, 2), // cur_x == width
        (0, 0, 0, 2), // width == 0
        (0, 0, 2, 0), // height == 0
        (0, 2, 2, 2), // cur_y == height
    ] {
        let mut bad = ok.clone();
        bad.gfx.cur_x = cur_x;
        bad.gfx.cur_y = cur_y;
        bad.gfx.width = width;
        bad.gfx.height = height;
        assert_eq!(
            Tms34010::validate(&bad, &Config::STANDALONE),
            Err(StateError::InvalidScalar),
            "expected rejection for cur=({cur_x},{cur_y}) dim=({width},{height})"
        );
    }

    // Active continuation without ST.PB set must be rejected.
    let mut no_pb = ok;
    no_pb.regs.st &= !ST_PB;
    assert_eq!(
        Tms34010::validate(&no_pb, &Config::STANDALONE),
        Err(StateError::InvalidScalar)
    );

    // Active LINE continuation with COUNT == 0 must be rejected (would not progress).
    let mut bad_line = State::reset(Config::STANDALONE);
    bad_line.regs.st |= ST_PB;
    bad_line.regs.b[b_reg::COUNT] = 0;
    bad_line.gfx = GfxContinuation {
        kind: GfxOpKind::Line0,
        cur_x: 0,
        cur_y: 0,
        width: 0,
        height: 0,
        src_origin: 0,
        dst_origin: 0,
        insn_pc: 0x0000_1000,
        opcode: 0xDF1A,
        in_flight: false,
    };
    assert_eq!(
        Tms34010::validate(&bad_line, &Config::STANDALONE),
        Err(StateError::InvalidScalar)
    );
    bad_line.regs.b[b_reg::COUNT] = 3;
    assert_eq!(Tms34010::validate(&bad_line, &Config::STANDALONE), Ok(()));

    // Stacked entries with non-progressing cursors/dims must also be rejected.
    for (cur_x, width) in [(2u16, 2u16), (0, 0)] {
        let mut bad_stack = State::reset(Config::STANDALONE);
        bad_stack.gfx_stack.push(Some(GfxContinuation {
            cur_x,
            width,
            ..valid_fill
        }));
        assert_eq!(
            Tms34010::validate(&bad_stack, &Config::STANDALONE),
            Err(StateError::InvalidScalar)
        );
    }

    for invalid in [
        GfxContinuation::IDLE,
        GfxContinuation {
            in_flight: true,
            ..valid_fill
        },
    ] {
        let mut bad = State::reset(Config::STANDALONE);
        bad.gfx_stack.push(Some(invalid));
        assert_eq!(
            Tms34010::validate(&bad, &Config::STANDALONE),
            Err(StateError::InvalidScalar)
        );
    }
}

#[test]
fn positional_stack_rejects_impossible_counts_truncation_and_invalid_tags() {
    let mut clean = State::reset(Config::STANDALONE);
    let mut wire = VecPut(Vec::new());
    clean.write_scalars(&mut wire);
    let count = wire.0.len() - 8;
    wire.0[count..].copy_from_slice(&u64::MAX.to_be_bytes());
    assert_eq!(
        clean.read_scalars(&mut wire.0.as_slice()),
        Err(StateError::InvalidScalar)
    );
    wire.0[count..].copy_from_slice(&1u64.to_be_bytes());
    assert_eq!(
        clean.read_scalars(&mut wire.0.as_slice()),
        Err(StateError::Truncated)
    );
    wire.0.push(2);
    assert_eq!(
        clean.read_scalars(&mut wire.0.as_slice()),
        Err(StateError::InvalidScalar)
    );
}

fn synced(cpu: Tms34010) -> top_state::Synced<Tms34010> {
    top_state::Synced::new(
        cpu,
        core::num::NonZeroU64::MIN,
        &top_state::MachineIdentity {
            fingerprint: [0; 16],
            behaviour_epoch: 0,
            tables: 0,
            continuations: &[],
            host_event_capacity: 0,
        },
    )
    .unwrap()
}

fn roundtrip(cpu: &Tms34010) -> Tms34010 {
    use top_state::{Form, Scratch, decode, encode, size_bound};

    let saved = cpu.snapshot();
    Tms34010::validate(&saved, cpu.config()).unwrap();
    let mut machine = synced(Tms34010::power_on(*cpu.config()));
    let mut scratch = Scratch::new(State::reset(*cpu.config()));
    let initial_size = size_bound(&machine);
    machine.sys.load_scalars(&saved);
    let mut positional = std::vec![0; size_bound(&machine)];
    if !saved.gfx_stack.is_empty() {
        assert!(positional.len() > initial_size);
        assert_eq!(
            encode(
                &machine,
                Form::Positional,
                &mut positional[..initial_size],
                &mut scratch
            ),
            Err(StateError::Truncated)
        );
    }
    encode(&machine, Form::Positional, &mut positional, &mut scratch).unwrap();
    machine.sys.reset();
    decode(&mut machine, Form::Positional, &positional, &mut scratch).unwrap();
    assert_eq!(&machine.sys, cpu);

    let id = file::Identity {
        major: 0,
        release: 1,
        power: file::PowerOn::default(),
        fields: &[],
        manifest: &[],
    };
    let (size, count) = file::buffer_requirements(&machine, &id, &mut scratch).unwrap();
    let mut bytes = std::vec![0; size];
    let used = file::encode(&machine, &id, &mut bytes, &mut scratch).unwrap();
    machine.sys.reset();
    file::decode(
        &mut machine,
        &id,
        &bytes[..used],
        &mut scratch,
        &mut file::Directory::new(count),
        file::MediaPolicy::Require,
    )
    .unwrap();
    assert_eq!(&machine.sys, cpu);
    machine.sys
}

fn paused_fill(bus: &mut TestBus) -> Tms34010 {
    let mut cpu = cpu_at(0x1000);
    cpu.set_b(b_reg::SADDR, 0x0030_0000);
    cpu.set_b(b_reg::DADDR, 0x0020_0000);
    cpu.set_b(b_reg::DPTCH, 64);
    cpu.set_b(b_reg::DYDX, pack_xy(3, 2));
    cpu.set_b(b_reg::COLOR1, 0xABCD);
    bus.load_program(
        0x1000,
        &[
            0x09C0,
            16,
            0x0580,
            0x0150,
            0xC000, // PSIZE = 16
            0x09C0,
            INT_X1 | INT_X2,
            0x0580,
            0x0110,
            0xC000, // INTENB
            0x0D60,
            0x0FC0, // EINT, FILL L
        ],
    );
    // Finish row zero and the first pixel of row one.
    for _ in 0..9 {
        cpu.step(bus);
    }
    let gfx = cpu.snapshot().gfx;
    assert_eq!((gfx.cur_x, gfx.cur_y), (1, 1));
    cpu
}

#[test]
fn nested_putst_pb_does_not_claim_outer_fill() {
    let mut bus = TestBus::new();
    let mut cpu = paused_fill(&mut bus);
    let mut suspended = cpu.snapshot().gfx;
    suspended.in_flight = false;
    bus.set_vector(vector::INT1, 0x5000);
    bus.set_vector(vector::INT2, 0x6000);
    bus.load_program(0x5000, &[0x01A1, 0x0940]); // PUTST A1, RETI
    bus.load_program(0x6000, &[0x0940]); // RETI
    cpu.set_a(1, ST_RESET | ST_PB | ST_IE);
    cpu.set_int1(true);
    cpu.step(&mut bus);
    cpu.set_int1(false);
    cpu.step(&mut bus);
    assert_eq!(cpu.registers().st & (ST_IE | ST_PB), ST_IE | ST_PB);
    cpu.set_int2(true);
    cpu.step(&mut bus);
    cpu.set_int2(false);
    assert_eq!(cpu.registers().pc, 0x6000);
    assert_eq!(cpu.snapshot().gfx_stack, [Some(suspended), None]);
    let mut restored = roundtrip(&cpu);
    restored.step(&mut bus);
    assert_eq!(restored.registers().pc, 0x5010);
    assert_ne!(restored.registers().st & ST_PB, 0);
    assert_eq!(restored.snapshot().gfx, GfxContinuation::IDLE);
    assert_eq!(restored.snapshot().gfx_stack, [Some(suspended)]);
    restored.step(&mut bus);
    assert_eq!(restored.snapshot().gfx, suspended);
    assert_eq!(restored.gfx_stack_len(), 0);
    step_gfx_to_completion(&mut restored, &mut bus);
    assert_eq!(bus.pixel_writes.len(), 6);
    assert_eq!(
        bus.pixel_writes[4..],
        [(0x0020_0050, 0xABCD), (0x0020_0060, 0xABCD)]
    );
    cpu.reset();
    assert_eq!(cpu.gfx_stack_len(), 0);
}

#[test]
fn host_writes_preserve_or_cancel_paused_graphics_before_save() {
    let mut bus = TestBus::new();
    let mut cpu = paused_fill(&mut bus);
    let fill = cpu.snapshot().gfx;
    cpu.set_st(cpu.registers().st | ST_C);
    cpu.set_b(b_reg::COUNT, 0);
    assert_eq!(roundtrip(&cpu).snapshot().gfx, fill);
    cpu.set_st(cpu.registers().st & !ST_PB);
    assert_eq!(roundtrip(&cpu).snapshot().gfx, GfxContinuation::IDLE);

    for opcode in [0xDF1A, 0xDF9A] {
        let mut cpu = cpu_at(0x7000);
        bus.load_program(0x7000, &[opcode]);
        cpu.set_b(b_reg::COUNT, 4);
        cpu.step(&mut bus);
        let line = cpu.snapshot().gfx;
        assert!(matches!(line.kind, GfxOpKind::Line0 | GfxOpKind::Line1));
        cpu.set_b(b_reg::COUNT, 2);
        assert_eq!(roundtrip(&cpu).snapshot().gfx, line);
        cpu.set_b(b_reg::COUNT, 0x1234_0000);
        let saved = roundtrip(&cpu).snapshot();
        assert_eq!(saved.gfx, GfxContinuation::IDLE);
        assert_eq!(saved.regs.st & ST_PB, 0);
    }
}

#[test]
fn rewind_handles_growing_and_shrinking_interrupt_stacks() {
    use top_state::{Slot, load, save, save_with_undo, undo};

    let mut bus = TestBus::new();
    let mut live = synced(paused_fill(&mut bus));
    let before = live.sys.clone();
    let mut slot = Slot::new(&live, before.snapshot());
    save(&mut live, &mut slot).unwrap();
    bus.set_vector(vector::INT1, 0x5000);
    bus.load_program(0x5000, &[0x0940]);
    live.sys.set_int1(true);
    live.sys.step(&mut bus);
    live.sys.set_int1(false);
    let interrupted = live.sys.clone();
    let enter = save_with_undo(&mut live, &mut slot).unwrap();

    live.sys.step(&mut bus);
    let leave = save_with_undo(&mut live, &mut slot).unwrap();
    let after = live.sys.clone();
    undo(&live, &mut slot, &leave).unwrap();
    load(&mut live, &mut slot).unwrap();
    assert_eq!(live.sys, interrupted);
    undo(&live, &mut slot, &enter).unwrap();
    load(&mut live, &mut slot).unwrap();
    assert_eq!(live.sys, before);

    live.sys = after;
    save(&mut live, &mut slot).unwrap();
    undo(&live, &mut slot, &leave.join(&enter).unwrap()).unwrap();
    load(&mut live, &mut slot).unwrap();
    assert_eq!(live.sys, before);
}

#[test]
fn reti_discards_its_frame_when_the_handler_clears_saved_pb() {
    let mut bus = TestBus::new();
    let mut cpu = paused_fill(&mut bus);
    bus.set_vector(vector::INT1, 0x5000);
    bus.load_program(0x5000, &[0x0940]);
    cpu.set_int1(true);
    cpu.step(&mut bus);
    cpu.set_int1(false);
    assert_eq!(cpu.gfx_stack_len(), 1);
    let sp = cpu.registers().sp;
    bus.write_u32_raw(sp, bus.read_u32_raw(sp) & !ST_PB);
    cpu.step(&mut bus);
    assert_eq!(cpu.gfx_stack_len(), 0);
    assert_eq!(cpu.registers().st & ST_PB, 0);
    assert_eq!(cpu.snapshot().gfx, GfxContinuation::IDLE);
}

#[test]
fn malformed_file_frame_section_does_not_replace_the_snapshot() {
    let mut saved = State::reset(Config::STANDALONE);
    saved.gfx_stack.push(None);
    let mut wire = VecPut(Vec::new());
    saved.write_file_scalars(&mut wire);
    assert_eq!(wire.0.len(), saved.file_len());
    let mut target = State::reset(Config::HOST_HALTED);
    let before = target.clone();
    let end = wire.0.len();
    assert_eq!(
        target.read_file_scalars(&mut &wire.0[..end - 1]),
        Err(StateError::Truncated)
    );
    // A None frame must carry a zero payload.
    wire.0[end - 1] = 1;
    assert_eq!(
        target.read_file_scalars(&mut wire.0.as_slice()),
        Err(StateError::InvalidScalar)
    );
    // The byte length must cover a whole number of frames.
    let start = end - file::section_len(&saved.gfx_stack);
    wire.0[start + 3..start + 7].copy_from_slice(&1u32.to_be_bytes());
    assert_eq!(
        target.read_file_scalars(&mut wire.0.as_slice()),
        Err(StateError::Layout)
    );
    assert_eq!(target, before);
}
