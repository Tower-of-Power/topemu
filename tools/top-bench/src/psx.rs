// SPDX-License-Identifier: MPL-2.0
//! Sony `PlayStation` Exact session census (Q1, `#2805`).
//!
//! # Synthetic firmware and hardware behaviour
//!
//! 1. **Boot, memory control and instruction cache.** Reset (`0xBFC0_0000`,
//!    `KSEG1`) programs the nine memory-control registers (`0x1F80_1000`–
//!    `0x1F80_1020`) and the RAM size register (`0x1F80_1060 = 0x0B88`),
//!    enables coprocessor 2 (`SR.CU2`), copies the main program from ROM
//!    (`0xBFC0_1000`) to Main RAM (`0xA001_0000`), enables the 4 KiB
//!    instruction cache (`0xFFFE_0130 = 0x0001_E988`), and jumps to cached
//!    `KSEG0` (`0x8001_0000`). No retail firmware, disc or BIOS bytes are read
//!    or bundled.
//! 2. **Graphics (`GPU` and `DMA` channel 2).** The display runs 320 × 240
//!    progressive NTSC (`GP1(06h) = 0x06C6_0260`, `GP1(07h) = 0x0704_0010`,
//!    `GP1(08h) = 0x0800_0001`, 263 lines/field) with dithering and
//!    draw-to-display enabled (`GP0(E1h) = 0xE100_0605`). Setup uploads a
//!    16-entry 4-bit `CLUT` at VRAM `(0, 480)` (combining semi-transparent
//!    red/green/blue entries with bit 15 set and opaque white/yellow/magenta
//!    entries) and a 16 × 16 4-bit texture page at VRAM `(320, 0)` via
//!    `GP0(A0h)`. Every vertical blank builds a 19-node `DMA` channel 2 linked
//!    list in Main RAM (`0x0003_0000`): a 320 × 240 VRAM fill (`GP0(02h)`),
//!    eight opaque Gouraud-shaded triangles (`GP0(30h)`), eight overlapping
//!    textured Gouraud-modulated semi-transparent triangles (`GP0(36h)`,
//!    50/50 average blend), an opaque raw 16 × 16 textured sprite (`GP0(7Dh)`),
//!    and a semi-transparent raw 16 × 16 textured sprite (`GP0(7Fh)`).
//! 3. **Geometry Transformation Engine (`GTE`).** Setup loads identity
//!    rotation/light/colour matrices, `TRZ = 256`, `H = 256`, screen center
//!    `(160, 120)`, depth-cue parameters, and `ZSF3 = 0x0555`. Every vertical
//!    blank oscillates `TRX` across `-16..+15` and transforms all 16 triangles
//!    through `RTPT`, `NCLIP`, `AVSZ3`, and `NCDT`, feeding `SXY0`–`SXY2` into
//!    the `DMA` channel 2 linked list and recording `OTZ`, `MAC0` and `RGB2`
//!    in Main RAM.
//! 4. **Sound (`SPU`).** Setup uploads a looping 16-byte PS-ADPCM square-wave
//!    block (filter 0, shift 0, flags `START | REPEAT | END`) to Sound RAM
//!    `0x1000` through the transfer queue (`0x1F80_1DA6`–`0x1F80_1DAA`),
//!    configures a small-room reverb work area (`0x38000`–`0x7FFFF`), and keys
//!    on four stereo-panned voices routed to reverb with sustained envelopes
//!    and per-field pitch modulation on voice 0.
//! 5. **Active `R3000A` loop.** Between vertical blank edges (`I_STAT`
//!    `0x1F80_1070` bit 0) the CPU executes 16-word ALU/rotate/multiply slices
//!    over a 4 KiB Main RAM buffer (`0x8002_1000`–`0x8002_1FFF`) paired with
//!    the zero-wait scratchpad (`0x9F80_0000`–`0x9F80_003F`).
//!
//! Hardware behaviour follows the repository specs (`doc (psx-spx)`,
//! `single-source (Mednafen)`, `single-source (DuckStation)` and `consensus`
//! where noted in `top-r3000`, `top-gte`, `top-psx-gpu`, `top-psx-spu`,
//! `top-psx` and `top-machine-psx`; U-4501, U-4510–U-4512, U-4520–U-4521,
//! U-4530–U-4531, U-4580, U-4587).
//!
//! # References
//!
//! - `crates/top-session/src/psx/mod.rs:124-184,264-330,442-590`.
//! - `crates/top-session/src/psx/present.rs:42-175`.
//! - `crates/top-machine-psx/src/board.rs:475-780`,
//!   `crates/top-machine-psx/src/transfer.rs:47-295`,
//!   `crates/top-machine-psx/src/beam.rs:101-335`.
//! - `crates/top-psx/src/clock.rs:64-245`, `crates/top-psx/src/map.rs:76-258`,
//!   `crates/top-psx/src/dma.rs:15-145`, `crates/top-psx/src/irq.rs:15-160`.
//! - `crates/top-r3000/src/decode.rs:1-330`, `crates/top-r3000/src/cpu.rs:13-850`,
//!   `crates/top-r3000/src/cop0.rs:1-165`.
//! - `crates/top-gte/src/lib.rs:25-175`, `crates/top-gte/src/command.rs:1-230`.
//! - `crates/top-psx-gpu/src/lib.rs:30-260`, `crates/top-psx-gpu/src/gpu.rs:380-730`,
//!   `crates/top-psx-gpu/src/setup.rs:120-320`, `crates/top-psx-gpu/src/pixel.rs:100-178`.
//! - `crates/top-psx-spu/src/lib.rs:25-180`, `crates/top-psx-spu/src/spu.rs:160-510`,
//!   `crates/top-psx-spu/src/voice.rs:120-260`, `crates/top-psx-spu/src/envelope.rs:60-175`.

use std::{collections::BTreeMap, hint::black_box, num::NonZeroU64};

use sha1::{Digest, Sha1};
use top_core::psx::{ConsoleProfile, ConsoleRegion, DiscSet, MainBoard, PsxExt};
use top_host_api::{AudioSink, CoreSession, ExecutionReport, PcmBatch};
use top_runtime::performance::{self, Stage};
use top_session::PsxSession;

use super::{Options, Report, Row, frame_with_audio, save_and_compare};

const WIDTH: u32 = 320;
const HEIGHT: u32 = 240;

const FIRMWARE_LEN: usize = 0x8_0000;
const PROGRAM_ROM_OFFSET: usize = 0x1000;
const PROGRAM_LOAD_ADDR: u32 = 0x8001_0000;
const PROGRAM_COPY_ADDR: u32 = 0xa001_0000;
const PROGRAM_MAX_WORDS: u32 = 1_024;

/// NTSC progressive timebase: 263 lines × 33,633,600 ticks at 529.2 GHz.
#[cfg(test)]
const TICKS_PER_SECOND: u64 = 529_200_000_000;
const LINE_TICKS: u64 = 33_633_600;
const FIELD_TICKS: u64 = 263 * LINE_TICKS;
/// Exact nominal progressive NTSC field duration in milliseconds (`8_845_636_800 * 1000 / 529_200_000_000`).
const FIELD_MS: f64 = 8_845_636.8 / 529_200.0;

/// Main RAM addresses owned by the synthetic benchmark program (physical offsets).
const STATE_BASE: u32 = 0x8002_0000;
#[cfg(test)]
const FIELD_COUNT_OFFSET: usize = 0x0002_0000;
#[cfg(test)]
const GTE_TRIANGLES_OFFSET: usize = 0x0002_0004;
#[cfg(test)]
const WORK_ACCUM_OFFSET: usize = 0x0002_0008;
#[cfg(test)]
const LAST_OTZ_OFFSET: usize = 0x0002_000c;
#[cfg(test)]
const LAST_NCLIP_OFFSET: usize = 0x0002_0010;
#[cfg(test)]
const LAST_RGB2_OFFSET: usize = 0x0002_0014;

const WORK_BUF_BASE: u32 = 0x8002_1000;
const DMA_LIST_BASE: u32 = 0x8003_0000;
const DMA_LIST_PHYS: u32 = 0x0003_0000;
const SCRATCHPAD_KSEG0: u32 = 0x9f80_0000;
const IO_KSEG1: u32 = 0xbf80_1000;
const CACHE_CONTROL_ADDR: u32 = 0xfffe_0130;
const CACHE_ENABLE_VALUE: u32 = 0x0001_e988;

/// MIPS I general-purpose register numbers.
const ZERO: u8 = 0;
const V0: u8 = 2;
const V1: u8 = 3;
const A0: u8 = 4;
const A1: u8 = 5;
const A2: u8 = 6;
const A3: u8 = 7;
const T0: u8 = 8;
const T1: u8 = 9;
const T2: u8 = 10;
const T3: u8 = 11;
const T4: u8 = 12;
const T5: u8 = 13;
const T6: u8 = 14;
const T7: u8 = 15;
const S0: u8 = 16;
const S1: u8 = 17;
const S2: u8 = 18;
const S3: u8 = 19;
const S4: u8 = 20;
const S5: u8 = 21;
const S6: u8 = 22;
const S7: u8 = 23;
const T8: u8 = 24;
const T9: u8 = 25;

/// GTE command 25-bit operands (`COP2 imm25`).
const GTE_RTPT: u32 = 0x0008_0030; // sf = 1, lm = 0
const GTE_NCLIP: u32 = 0x0000_0006;
const GTE_AVSZ3: u32 = 0x0000_002d;
const GTE_NCDT: u32 = 0x0008_0416; // sf = 1, lm = 1

/// Standard `PlayStation` memory-control and RAM-size register values.
const MEMCTL_SETUP: [(i16, u32); 10] = [
    (0x00, 0x1f00_0000), // Expansion 1 base
    (0x04, 0x1f80_2000), // Expansion 2 base
    (0x08, 0x0013_243f), // Expansion 1 delay/size
    (0x0c, 0x0000_3022), // Expansion 3 delay/size
    (0x10, 0x0013_243f), // Firmware ROM delay/size
    (0x14, 0x2009_31e1), // SPU delay/size
    (0x18, 0x0002_0843), // CD-ROM delay/size
    (0x1c, 0x0007_0777), // Expansion 2 delay/size
    (0x20, 0x0003_1125), // Common delay
    (0x60, 0x0000_0b88), // RAM size (2 MiB mirrored to 8 MiB)
];

/// Small-room SPU reverb parameters (`0x1F80_1DC0`..`0x1F80_1DFE`, 32 halfwords).
const REVERB_SETUP: [u16; 32] = [
    0x0020, 0x0018, // PASS_BACK 0, 1
    0x4000, // REFLECT
    0x3000, 0xd800, 0x2000, 0xe800, // COMB 0..3
    0x3800, // WALL
    0x3000, 0x2800, // PASS 0, 1
    0x0300, 0x0240, // SAME L, R
    0x02c0, 0x0200, // COMB_AT[0] L, R
    0x0280, 0x01c0, // COMB_AT[1] L, R
    0x01e0, 0x0160, // SAME_FROM L, R
    0x01a0, 0x0120, // OTHER L, R
    0x0180, 0x0100, // COMB_AT[2] L, R
    0x0140, 0x00c0, // COMB_AT[3] L, R
    0x00e0, 0x0080, // OTHER_FROM L, R
    0x0060, 0x0050, // PASS_AT[0] L, R
    0x0040, 0x0030, // PASS_AT[1] L, R
    0x4000, 0x4000, // INPUT L, R
];

/// Looping 16-byte PS-ADPCM bipolar square-wave block (filter 0, shift 0,
/// flags `START | REPEAT | END = 0x07`, 14 samples of `+0x4000` and 14 of
/// `-0x4000`).
const ADPCM_BLOCK: [u16; 8] = [
    0x0700, 0x4444, 0x4444, 0x4444, 0xcc44, 0xcccc, 0xcccc, 0xcccc,
];

/// Tiny MIPS I (`R3000A` + `COP0` + `COP2`) instruction emitter.
#[derive(Default)]
struct MipsAsm {
    words: Vec<u32>,
}

impl MipsAsm {
    fn pos(&self) -> usize {
        self.words.len()
    }

    fn emit(&mut self, word: u32) {
        self.words.push(word);
    }

    fn nop(&mut self) {
        self.emit(0);
    }

    fn r_type(&mut self, rs: u8, rt: u8, rd: u8, shamt: u8, funct: u8) {
        debug_assert!(rs < 32 && rt < 32 && rd < 32 && shamt < 32 && funct < 64);
        self.emit(
            (u32::from(rs) << 21)
                | (u32::from(rt) << 16)
                | (u32::from(rd) << 11)
                | (u32::from(shamt) << 6)
                | u32::from(funct),
        );
    }

    fn i_type(&mut self, opcode: u8, rs: u8, rt: u8, imm: u16) {
        debug_assert!(opcode < 64 && rs < 32 && rt < 32);
        self.emit(
            (u32::from(opcode) << 26)
                | (u32::from(rs) << 21)
                | (u32::from(rt) << 16)
                | u32::from(imm),
        );
    }

    fn i_signed(&mut self, opcode: u8, rs: u8, rt: u8, imm: i16) {
        self.i_type(opcode, rs, rt, u16::from_le_bytes(imm.to_le_bytes()));
    }

    fn sll(&mut self, rd: u8, rt: u8, shamt: u8) {
        self.r_type(0, rt, rd, shamt, 0x00);
    }

    fn srl(&mut self, rd: u8, rt: u8, shamt: u8) {
        self.r_type(0, rt, rd, shamt, 0x02);
    }

    fn jr(&mut self, rs: u8) {
        self.r_type(rs, 0, 0, 0, 0x08);
        self.nop();
    }

    fn mflo(&mut self, rd: u8) {
        self.r_type(0, 0, rd, 0, 0x12);
    }

    fn multu(&mut self, rs: u8, rt: u8) {
        self.r_type(rs, rt, 0, 0, 0x19);
    }

    fn addu(&mut self, rd: u8, rs: u8, rt: u8) {
        self.r_type(rs, rt, rd, 0, 0x21);
    }

    fn and(&mut self, rd: u8, rs: u8, rt: u8) {
        self.r_type(rs, rt, rd, 0, 0x24);
    }

    fn or(&mut self, rd: u8, rs: u8, rt: u8) {
        self.r_type(rs, rt, rd, 0, 0x25);
    }

    fn xor(&mut self, rd: u8, rs: u8, rt: u8) {
        self.r_type(rs, rt, rd, 0, 0x26);
    }

    fn addiu(&mut self, rt: u8, rs: u8, imm: i16) {
        self.i_signed(0x09, rs, rt, imm);
    }

    fn sltiu(&mut self, rt: u8, rs: u8, imm: i16) {
        self.i_signed(0x0b, rs, rt, imm);
    }

    fn andi(&mut self, rt: u8, rs: u8, imm: u16) {
        self.i_type(0x0c, rs, rt, imm);
    }

    fn ori(&mut self, rt: u8, rs: u8, imm: u16) {
        self.i_type(0x0d, rs, rt, imm);
    }

    fn xori(&mut self, rt: u8, rs: u8, imm: u16) {
        self.i_type(0x0e, rs, rt, imm);
    }

    fn lui(&mut self, rt: u8, imm: u16) {
        self.i_type(0x0f, 0, rt, imm);
    }

    fn lw(&mut self, rt: u8, offset: i16, rs: u8) {
        self.i_signed(0x23, rs, rt, offset);
    }

    fn lhu(&mut self, rt: u8, offset: i16, rs: u8) {
        self.i_signed(0x25, rs, rt, offset);
    }

    fn sh(&mut self, rt: u8, offset: i16, rs: u8) {
        self.i_signed(0x29, rs, rt, offset);
    }

    fn sw(&mut self, rt: u8, offset: i16, rs: u8) {
        self.i_signed(0x2b, rs, rt, offset);
    }

    fn mtc0(&mut self, rt: u8, rd: u8) {
        debug_assert!(rt < 32 && rd < 32);
        self.emit((0x10 << 26) | (0x04 << 21) | (u32::from(rt) << 16) | (u32::from(rd) << 11));
    }

    fn mfc2(&mut self, rt: u8, rd: u8) {
        debug_assert!(rt < 32 && rd < 32);
        self.emit((0x12 << 26) | (u32::from(rt) << 16) | (u32::from(rd) << 11));
    }

    fn mtc2(&mut self, rt: u8, rd: u8) {
        debug_assert!(rt < 32 && rd < 32);
        self.emit((0x12 << 26) | (0x04 << 21) | (u32::from(rt) << 16) | (u32::from(rd) << 11));
    }

    fn ctc2(&mut self, rt: u8, rd: u8) {
        debug_assert!(rt < 32 && rd < 32);
        self.emit((0x12 << 26) | (0x06 << 21) | (u32::from(rt) << 16) | (u32::from(rd) << 11));
    }

    fn cop2(&mut self, cmd25: u32) {
        debug_assert!(cmd25 <= 0x01ff_ffff);
        self.emit(0x4a00_0000 | (cmd25 & 0x01ff_ffff));
    }

    fn li(&mut self, rt: u8, value: u32) {
        let high = u16::try_from(value >> 16).expect("upper half fits u16");
        let low = u16::try_from(value & 0xffff).expect("lower half fits u16");
        if high == 0 {
            self.ori(rt, ZERO, low);
        } else if low == 0 {
            self.lui(rt, high);
        } else {
            self.lui(rt, high);
            self.ori(rt, rt, low);
        }
    }

    fn branch_offset(branch_pos: usize, target_pos: usize) -> u16 {
        let delta = isize::try_from(target_pos).expect("target index fits isize")
            - isize::try_from(branch_pos + 1).expect("branch index fits isize");
        let off = i16::try_from(delta).expect("branch offset fits i16");
        u16::from_le_bytes(off.to_le_bytes())
    }

    fn beq_back(&mut self, rs: u8, rt: u8, target: usize) {
        let off = Self::branch_offset(self.pos(), target);
        self.i_type(0x04, rs, rt, off);
        self.nop();
    }

    fn bne_back(&mut self, rs: u8, rt: u8, target: usize) {
        let off = Self::branch_offset(self.pos(), target);
        self.i_type(0x05, rs, rt, off);
        self.nop();
    }

    fn beq_forward(&mut self, rs: u8, rt: u8) -> usize {
        let pos = self.pos();
        self.i_type(0x04, rs, rt, 0);
        self.nop();
        pos
    }

    fn bne_forward(&mut self, rs: u8, rt: u8) -> usize {
        let pos = self.pos();
        self.i_type(0x05, rs, rt, 0);
        self.nop();
        pos
    }

    fn j_forward(&mut self) -> usize {
        self.beq_forward(ZERO, ZERO)
    }

    fn j_back(&mut self, target: usize) {
        self.beq_back(ZERO, ZERO, target);
    }

    fn patch_branch(&mut self, branch_pos: usize) {
        let off = Self::branch_offset(branch_pos, self.pos());
        self.words[branch_pos] = (self.words[branch_pos] & 0xffff_0000) | u32::from(off);
    }

    fn store_io_word(&mut self, offset: i16, value: u32) {
        self.li(T0, value);
        self.sw(T0, offset, S0);
    }

    fn store_spu_half(&mut self, spu_offset: i16, value: u16) {
        self.ori(T0, ZERO, value);
        self.sh(T0, 0x0c00 + spu_offset, S0);
    }

    fn write_ctc2(&mut self, reg: u8, value: u32) {
        if value == 0 {
            self.ctc2(ZERO, reg);
        } else {
            self.li(T0, value);
            self.ctc2(T0, reg);
        }
    }
}

fn emit_boot_stub() -> Vec<u32> {
    let mut asm = MipsAsm::default();
    asm.li(S0, IO_KSEG1);
    for (offset, value) in MEMCTL_SETUP {
        asm.store_io_word(offset, value);
    }
    // Enable COP2 (GTE) in COP0 SR (bit 30) and clear BEV.
    asm.li(T0, 0x4000_0000);
    asm.mtc0(T0, 12);

    // Copy main program from ROM (0xBFC0_1000) to Main RAM (0xA001_0000).
    let rom_src = 0xbfc0_0000 + u32::try_from(PROGRAM_ROM_OFFSET).expect("offset fits u32");
    asm.li(T0, rom_src);
    asm.li(T1, PROGRAM_COPY_ADDR);
    asm.li(T2, PROGRAM_MAX_WORDS);
    let copy_loop = asm.pos();
    asm.lw(T3, 0, T0);
    asm.addiu(T0, T0, 4); // Fills LW $t3 load-delay slot.
    asm.sw(T3, 0, T1);
    asm.addiu(T1, T1, 4);
    asm.addiu(T2, T2, -1);
    asm.bne_back(T2, ZERO, copy_loop);

    // Enable the 4 KiB instruction cache and jump to cached KSEG0 Main RAM.
    asm.li(T0, CACHE_CONTROL_ADDR);
    asm.li(T1, CACHE_ENABLE_VALUE);
    asm.sw(T1, 0, T0);
    asm.li(T0, PROGRAM_LOAD_ADDR);
    asm.jr(T0);
    asm.words
}

fn emit_gpu_setup(asm: &mut MipsAsm) {
    // GP1 display setup: reset, 320x240 progressive NTSC, DMA CPU->GP0, display on.
    for cmd in [
        0x0000_0000, // GP1(00h) reset
        0x0500_0000, // GP1(05h) display start (0, 0)
        0x06c6_0260, // GP1(06h) horizontal range 0x260..0xC60 (320 dots)
        0x0704_0010, // GP1(07h) vertical range 16..256 (240 lines)
        0x0800_0001, // GP1(08h) 320x240 NTSC 15-bit progressive
        0x0400_0002, // GP1(04h) DMA direction = CPU->GP0
        0x0300_0000, // GP1(03h) display enabled
    ] {
        asm.store_io_word(0x0814, cmd);
    }

    // GP0 drawing environment: tpage (320, 0), 4-bit CLUT, Average blend, dither, draw to display.
    for cmd in [
        0xe100_0605, // GP0(E1h) draw mode
        0xe200_0000, // GP0(E2h) texture window off
        0xe300_0000, // GP0(E3h) drawing area top-left (0, 0)
        0xe403_bd3f, // GP0(E4h) drawing area bottom-right (319, 239)
        0xe500_0000, // GP0(E5h) drawing offset (0, 0)
        0xe600_0000, // GP0(E6h) mask bit settings off
    ] {
        asm.store_io_word(0x0810, cmd);
    }

    // Upload 16-entry 4-bit CLUT at VRAM (0, 480):
    // 0: transparent, 1: semi-trans red, 2: semi-trans green, 3: semi-trans blue,
    // 4: opaque white, 5: opaque yellow, 6..15: opaque magenta.
    for word in [
        0xa000_0000,
        0x01e0_0000,
        0x0001_0010,
        0x801f_0000,
        0xfc00_83e0,
        0x03ff_7fff,
        0x7c1f_7c1f,
        0x7c1f_7c1f,
        0x7c1f_7c1f,
        0x7c1f_7c1f,
        0x7c1f_7c1f,
    ] {
        asm.store_io_word(0x0810, word);
    }

    // Upload 16x16 4-bit texture at VRAM (320, 0): 4 halfwords x 16 rows = 32 words.
    for word in [0xa000_0000, 0x0000_0140, 0x0010_0004] {
        asm.store_io_word(0x0810, word);
    }
    asm.li(T1, 0x2222_1111);
    asm.li(T2, 0x5555_3333);
    asm.li(T3, 0x3333_2222);
    asm.li(T4, 0x1111_5555);
    asm.ori(T5, ZERO, 8);
    let tex_loop = asm.pos();
    asm.sw(T1, 0x0810, S0);
    asm.sw(T2, 0x0810, S0);
    asm.sw(T3, 0x0810, S0);
    asm.sw(T4, 0x0810, S0);
    asm.addiu(T5, T5, -1);
    asm.bne_back(T5, ZERO, tex_loop);

    // Flush texture/CLUT cache and enable DMA channel 2 in DPCR.
    asm.store_io_word(0x0810, 0x0100_0000);
    asm.store_io_word(0x00f0, 0x0765_4b21);
}

fn emit_gte_setup(asm: &mut MipsAsm) {
    // Identity rotation, light and colour matrices; TRZ = H = 256; center (160, 120).
    for (reg, value) in [
        (0, 0x0000_1000), // RT11 = 1.0, RT12 = 0
        (1, 0x0000_0000), // RT13 = 0, RT21 = 0
        (2, 0x0000_1000), // RT22 = 1.0, RT23 = 0
        (3, 0x0000_0000), // RT31 = 0, RT32 = 0
        (4, 0x0000_1000), // RT33 = 1.0
        (5, 0x0000_0000), // TRX = 0
        (6, 0x0000_0000), // TRY = 0
        (7, 0x0000_0100), // TRZ = 256
        (8, 0x0000_1000), // LLM identity
        (9, 0x0000_0000),
        (10, 0x0000_1000),
        (11, 0x0000_0000),
        (12, 0x0000_1000),
        (13, 0x0000_0400), // RBK = 0.25
        (14, 0x0000_0400), // GBK = 0.25
        (15, 0x0000_0400), // BBK = 0.25
        (16, 0x0000_1000), // LCM identity
        (17, 0x0000_0000),
        (18, 0x0000_1000),
        (19, 0x0000_0000),
        (20, 0x0000_1000),
        (21, 0x0000_0200), // RFC
        (22, 0x0000_0200), // GFC
        (23, 0x0000_0200), // BFC
        (24, 0x00a0_0000), // OFX = 160 << 16
        (25, 0x0078_0000), // OFY = 120 << 16
        (26, 0x0000_0100), // H = 256
        (27, 0xffff_ff00), // DQA = -256
        (28, 0x0140_0000), // DQB
        (29, 0x0000_0555), // ZSF3 = 1/3
        (30, 0x0000_0400), // ZSF4 = 1/4
    ] {
        asm.write_ctc2(reg, value);
    }
    asm.li(T0, 0x30c0_a080);
    asm.mtc2(T0, 6); // RGBC
}

fn emit_spu_setup(asm: &mut MipsAsm) {
    // Configure memory size and upload the 16-byte ADPCM block to Sound RAM 0x1000.
    asm.store_spu_half(0x1ac, 0x0004); // MEMORY
    asm.store_spu_half(0x1a6, 0x0200); // TRANSFER = 0x1000 / 8
    for half in ADPCM_BLOCK {
        asm.store_spu_half(0x1a8, half); // DATA
    }
    asm.store_spu_half(0x1aa, 0xc010); // ENABLE | UNMUTE | transfer mode 1 (queue)

    // Wait for mode 1 to apply and the 8-halfword queue to flush to Sound RAM.
    let wait_spu = asm.pos();
    asm.lhu(T0, 0x0dae, S0); // SPU STATUS
    asm.nop();
    asm.andi(T0, T0, 0x043f);
    asm.xori(T0, T0, 0x0010);
    asm.bne_back(T0, ZERO, wait_spu);

    // Reverb work area base and 32 reverb parameters.
    asm.store_spu_half(0x1a2, 0x7000);
    for (idx, value) in REVERB_SETUP.into_iter().enumerate() {
        let off = i16::try_from(0x1c0 + idx * 2).expect("reverb offset fits i16");
        asm.store_spu_half(off, value);
    }
    asm.store_spu_half(0x180, 0x3fff); // MAIN_VOLUME L
    asm.store_spu_half(0x182, 0x3fff); // MAIN_VOLUME R
    asm.store_spu_half(0x184, 0x2000); // REVERB_VOLUME L
    asm.store_spu_half(0x186, 0x2000); // REVERB_VOLUME R

    // Four stereo-panned voices with fast linear attack and frozen sustain.
    for (voice, vol_l, vol_r, pitch) in [
        (0_i16, 0x3800_u16, 0x0c00_u16, 0x0800_u16),
        (1, 0x0c00, 0x3800, 0x0c00),
        (2, 0x2400, 0x2400, 0x1000),
        (3, 0x1800, 0x2c00, 0x1400),
    ] {
        let base = voice * 16;
        asm.store_spu_half(base, vol_l);
        asm.store_spu_half(base + 2, vol_r);
        asm.store_spu_half(base + 4, pitch);
        asm.store_spu_half(base + 6, 0x0200); // START = 0x1000 / 8
        asm.store_spu_half(base + 8, 0x00ff); // ADSR1: fast linear attack, slow decay, sustain F
        asm.store_spu_half(base + 10, 0x1fc0); // ADSR2: frozen sustain rate 0x7F
    }

    asm.store_spu_half(0x198, 0x000f); // TO_REVERB voices 0..3
    asm.store_spu_half(0x19a, 0x0000);
    asm.store_spu_half(0x1aa, 0xc080); // ENABLE | UNMUTE | REVERB writes
    asm.store_spu_half(0x188, 0x000f); // KEY_ON voices 0..3
    asm.store_spu_half(0x18a, 0x0000);
}

fn emit_work_slice(asm: &mut MipsAsm) {
    // Active 16-word Main RAM + scratchpad ALU/rotate/multiply work slice.
    asm.addu(T0, S2, S3);
    asm.or(T1, S5, ZERO);
    asm.ori(T2, ZERO, 16);
    let inner = asm.pos();
    asm.lw(T3, 0, T0);
    asm.lw(T4, 0, T1); // Fills LW $t3 load-delay slot.
    asm.addu(T3, T3, S4); // Fills LW $t4 load-delay slot.
    asm.xor(T3, T3, T4);
    asm.sll(T5, T3, 3);
    asm.srl(T6, T3, 29);
    asm.or(T3, T5, T6);
    asm.xor(T3, T3, T2);
    asm.sw(T3, 0, T0);
    asm.sw(T3, 0, T1);
    asm.xor(S4, S4, T3);
    asm.addiu(T0, T0, 4);
    asm.addiu(T1, T1, 4);
    asm.addiu(T2, T2, -1);
    asm.bne_back(T2, ZERO, inner);

    asm.addiu(S3, S3, 64);
    asm.andi(S3, S3, 0x0fff);
    asm.multu(S4, T0);
    asm.mflo(T7);
    asm.xor(S4, S4, T7);
    asm.sw(S4, 8, S1); // WORK_ACCUM
}

/// Packs `(x_reg, y_reg)` as signed 16-bit `VXY` and writes it to GTE data `gte_vxy` with `VZ = 0`.
fn emit_load_gte_vertex(asm: &mut MipsAsm, x_reg: u8, y_reg: u8, gte_vxy: u8) {
    asm.andi(T0, x_reg, 0xffff);
    asm.sll(T1, y_reg, 16);
    asm.or(T0, T0, T1);
    asm.mtc2(T0, gte_vxy);
    asm.mtc2(ZERO, gte_vxy + 1);
}

fn emit_triangle_batch(asm: &mut MipsAsm) {
    // Nodes 1..16: 16 GTE-transformed triangles (8 Gouraud + 8 overlapping textured blended).
    asm.or(T7, ZERO, ZERO);
    let tri_loop = asm.pos();
    // col = i & 3; row = (i >> 2) & 1; tex = (i >> 3) & 1.
    asm.andi(T0, T7, 3);
    asm.sll(T0, T0, 6); // col * 64
    asm.srl(T1, T7, 2);
    asm.andi(T1, T1, 1); // row
    asm.srl(T2, T7, 3);
    asm.andi(T2, T2, 1); // tex

    // x0 = -116 + col * 64 + tex * 12 (in $t3).
    asm.sll(T3, T2, 3);
    asm.sll(T4, T2, 2);
    asm.addu(T3, T3, T4);
    asm.addu(T3, T3, T0);
    asm.addiu(T3, T3, -116);

    // y0 = -84 + row * 96 + tex * 16 (in $t4).
    asm.sll(T4, T1, 6);
    asm.sll(T5, T1, 5);
    asm.addu(T4, T4, T5);
    asm.sll(T5, T2, 4);
    asm.addu(T4, T4, T5);
    asm.addiu(T4, T4, -84);

    // V0 = (x0, y0, 0), V1 = (x0 + 48, y0 + 16, 0), V2 = (x0 + 16, y0 + 72, 0).
    emit_load_gte_vertex(asm, T3, T4, 0);
    asm.addiu(T5, T3, 48);
    asm.addiu(T6, T4, 16);
    emit_load_gte_vertex(asm, T5, T6, 2);
    asm.addiu(T5, T3, 16);
    asm.addiu(T6, T4, 72);
    emit_load_gte_vertex(asm, T5, T6, 4);

    // Perspective transform, average Z (updates OTZ & MAC0), then normal clip (updates MAC0).
    asm.cop2(GTE_RTPT);
    asm.cop2(GTE_AVSZ3);
    asm.cop2(GTE_NCLIP);
    asm.mfc2(A0, 12); // SXY0
    asm.mfc2(A1, 13); // SXY1
    asm.mfc2(A2, 14); // SXY2
    asm.mfc2(V0, 7); // OTZ
    asm.mfc2(V1, 24); // MAC0 (NCLIP)
    asm.nop();
    asm.sw(V0, 12, S1); // LAST_OTZ
    asm.sw(V1, 16, S1); // LAST_NCLIP

    // Exercise GTE lighting/colour pipeline (NCDT) on three unit normals.
    asm.ori(T0, ZERO, 0x1000);
    asm.mtc2(T0, 0);
    asm.mtc2(ZERO, 1);
    asm.lui(T1, 0x1000);
    asm.mtc2(T1, 2);
    asm.mtc2(ZERO, 3);
    asm.mtc2(ZERO, 4);
    asm.mtc2(T0, 5);
    asm.cop2(GTE_NCDT);
    asm.mfc2(V0, 22); // RGB2
    asm.nop();
    asm.sw(V0, 20, S1); // LAST_RGB2

    // Emit Gouraud triangle (i < 8) or textured Gouraud semi-transparent triangle (i >= 8).
    asm.andi(A3, T7, 8);
    let to_textured = asm.bne_forward(A3, ZERO);
    emit_gouraud_node(asm);
    let after_emit = asm.j_forward();
    asm.patch_branch(to_textured);
    emit_textured_node(asm);

    asm.patch_branch(after_emit);
    asm.lw(T0, 4, S1); // GTE_TRIANGLES_TOTAL
    asm.nop();
    asm.addiu(T0, T0, 1);
    asm.sw(T0, 4, S1);
    asm.addiu(T7, T7, 1);
    asm.sltiu(T0, T7, 16);
    asm.bne_back(T0, ZERO, tri_loop);
}

fn emit_gouraud_node(asm: &mut MipsAsm) {
    // 6-word GP0(30h) opaque Gouraud triangle (node = 28 bytes).
    asm.addiu(T0, T9, 28);
    asm.lui(T1, 0x0600);
    asm.or(T0, T0, T1);
    asm.sw(T0, 0, T8);
    asm.li(T0, 0x3000_00f8); // Red
    asm.sw(T0, 4, T8);
    asm.sw(A0, 8, T8);
    asm.li(T0, 0x0000_f800); // Green
    asm.sw(T0, 12, T8);
    asm.sw(A1, 16, T8);
    asm.li(T0, 0x00f8_0000); // Blue
    asm.sw(T0, 20, T8);
    asm.sw(A2, 24, T8);
    asm.addiu(T8, T8, 28);
    asm.addiu(T9, T9, 28);
}

fn emit_textured_node(asm: &mut MipsAsm) {
    // 9-word GP0(36h) textured Gouraud semi-transparent triangle (node = 40 bytes).
    asm.addiu(T0, T9, 40);
    asm.lui(T1, 0x0900);
    asm.or(T0, T0, T1);
    asm.sw(T0, 0, T8);
    asm.li(T0, 0x3680_8080);
    asm.sw(T0, 4, T8);
    asm.sw(A0, 8, T8);
    asm.lui(T0, 0x7800); // CLUT (0, 480), u=0, v=0
    asm.sw(T0, 12, T8);
    asm.li(T0, 0x0080_a0c0);
    asm.sw(T0, 16, T8);
    asm.sw(A1, 20, T8);
    asm.li(T0, 0x0005_000f); // tpage X=5 Y=0 4-bit Average, u=15, v=0
    asm.sw(T0, 24, T8);
    asm.li(T0, 0x00c0_80a0);
    asm.sw(T0, 28, T8);
    asm.sw(A2, 32, T8);
    asm.ori(T0, ZERO, 0x0f08); // u=8, v=15
    asm.sw(T0, 36, T8);
    asm.addiu(T8, T8, 40);
    asm.addiu(T9, T9, 40);
}

fn emit_vblank_frame(asm: &mut MipsAsm) {
    // Acknowledge VBlank in I_STAT and increment field counter.
    asm.sw(ZERO, 0x0070, S0);
    asm.addiu(S7, S7, 1);
    asm.sw(S7, 0, S1); // FIELD_COUNT

    // Oscillate GTE TRX across -16..+15 so triangles move every field.
    asm.andi(T0, S7, 0x1f);
    asm.addiu(T0, T0, -16);
    asm.ctc2(T0, 5); // TRX

    // Cursor into DMA2 linked list (KSEG0 in $t8, physical in $t9).
    asm.or(T8, S6, ZERO);
    asm.li(T9, DMA_LIST_PHYS);

    // Node 0: 320x240 VRAM fill (GP0(02h), dark navy 0x0010_2038).
    asm.addiu(T0, T9, 16);
    asm.lui(T1, 0x0300);
    asm.or(T0, T0, T1);
    asm.sw(T0, 0, T8);
    asm.li(T0, 0x0238_2010);
    asm.sw(T0, 4, T8);
    asm.sw(ZERO, 8, T8);
    asm.li(T0, 0x00f0_0140);
    asm.sw(T0, 12, T8);
    asm.addiu(T8, T8, 16);
    asm.addiu(T9, T9, 16);

    emit_triangle_batch(asm);

    // Node 17: opaque raw 16x16 textured sprite GP0(7Dh) at (8, 8).
    asm.addiu(T0, T9, 16);
    asm.lui(T1, 0x0300);
    asm.or(T0, T0, T1);
    asm.sw(T0, 0, T8);
    asm.lui(T0, 0x7d00);
    asm.sw(T0, 4, T8);
    asm.li(T0, 0x0008_0008);
    asm.sw(T0, 8, T8);
    asm.lui(T0, 0x7800);
    asm.sw(T0, 12, T8);
    asm.addiu(T8, T8, 16);

    // Node 18 (end of list): semi-transparent raw 16x16 textured sprite GP0(7Fh) at (32, 8).
    asm.li(T0, 0x03ff_ffff);
    asm.sw(T0, 0, T8);
    asm.lui(T0, 0x7f00);
    asm.sw(T0, 4, T8);
    asm.li(T0, 0x0008_0020);
    asm.sw(T0, 8, T8);
    asm.lui(T0, 0x7800);
    asm.sw(T0, 12, T8);

    // Launch DMA channel 2 linked list and wait for DMA + GPU completion.
    asm.store_io_word(0x00a0, DMA_LIST_PHYS); // D2_MADR
    asm.sw(ZERO, 0x00a4, S0); // D2_BCR
    asm.store_io_word(0x00a8, 0x0100_0401); // D2_CHCR: RAM->GPU, linked-list, start

    let wait_dma = asm.pos();
    asm.lw(T0, 0x00a8, S0);
    asm.lui(T1, 0x0100); // Fills LW $t0 load-delay slot.
    asm.and(T0, T0, T1);
    asm.bne_back(T0, ZERO, wait_dma);

    let wait_gpu = asm.pos();
    asm.lw(T0, 0x0814, S0);
    asm.lui(T1, 0x0400); // Fills LW $t0 load-delay slot.
    asm.and(T0, T0, T1);
    asm.beq_back(T0, ZERO, wait_gpu);

    // Modulate SPU voice 0 pitch each field: 0x0800 | ((field_count & 7) << 6).
    asm.andi(T0, S7, 0x0007);
    asm.sll(T0, T0, 6);
    asm.ori(T0, T0, 0x0800);
    asm.sh(T0, 0x0c04, S0);
}

fn emit_main_program() -> Vec<u32> {
    let mut asm = MipsAsm::default();
    asm.li(S0, IO_KSEG1);
    asm.li(S1, STATE_BASE);
    asm.li(S2, WORK_BUF_BASE);
    asm.or(S3, ZERO, ZERO);
    asm.li(S4, 0x2468_ace1);
    asm.li(S5, SCRATCHPAD_KSEG0);
    asm.li(S6, DMA_LIST_BASE);
    asm.or(S7, ZERO, ZERO);

    for off in [0_i16, 4, 8, 12, 16, 20] {
        asm.sw(ZERO, off, S1);
    }

    // Seed the 4 KiB Main RAM work buffer and 64-byte scratchpad slice.
    asm.or(T0, S2, ZERO);
    asm.ori(T1, ZERO, 1_024);
    asm.li(T2, 0x1357_9bdf);
    let seed_ram = asm.pos();
    asm.sw(T2, 0, T0);
    asm.addiu(T0, T0, 4);
    asm.addiu(T1, T1, -1);
    asm.bne_back(T1, ZERO, seed_ram);

    asm.or(T0, S5, ZERO);
    asm.ori(T1, ZERO, 16);
    asm.li(T2, 0x5a5a_a5a5);
    let seed_spad = asm.pos();
    asm.sw(T2, 0, T0);
    asm.addiu(T0, T0, 4);
    asm.addiu(T1, T1, -1);
    asm.bne_back(T1, ZERO, seed_spad);

    emit_gpu_setup(&mut asm);
    emit_gte_setup(&mut asm);
    emit_spu_setup(&mut asm);

    // Clear any latched I_STAT bits before entering the main loop.
    asm.sw(ZERO, 0x0070, S0);

    let main_loop = asm.pos();
    asm.lw(T0, 0x0070, S0); // I_STAT
    asm.nop();
    asm.andi(T0, T0, 0x0001); // Bit 0 = VBlank
    let to_vblank = asm.bne_forward(T0, ZERO);

    emit_work_slice(&mut asm);
    asm.j_back(main_loop);

    asm.patch_branch(to_vblank);
    emit_vblank_frame(&mut asm);
    asm.j_back(main_loop);

    asm.words
}

fn synthetic_firmware() -> Box<[u8]> {
    let boot = emit_boot_stub();
    let main = emit_main_program();
    assert!(
        boot.len() * 4 <= PROGRAM_ROM_OFFSET,
        "PSX boot stub ({} bytes) overran program offset",
        boot.len() * 4
    );
    assert!(
        main.len() <= PROGRAM_MAX_WORDS as usize,
        "PSX benchmark program ({} words) exceeded {PROGRAM_MAX_WORDS}-word copy window",
        main.len()
    );

    let mut rom = vec![0_u8; FIRMWARE_LEN];
    for (slot, word) in rom.chunks_exact_mut(4).zip(boot) {
        slot.copy_from_slice(&word.to_le_bytes());
    }
    for (slot, word) in rom[PROGRAM_ROM_OFFSET..].chunks_exact_mut(4).zip(main) {
        slot.copy_from_slice(&word.to_le_bytes());
    }
    rom.into_boxed_slice()
}

fn boot(firmware: Box<[u8]>) -> Result<PsxSession, String> {
    let profile = ConsoleProfile::new(MainBoard::Pu18, ConsoleRegion::NorthAmerica);
    PsxSession::boot(
        profile,
        firmware,
        DiscSet::default(),
        [None; 2],
        NonZeroU64::MIN,
    )
    .map_err(|error| format!("PlayStation benchmark launch: {error:?}"))
}

#[derive(Default)]
struct Audio {
    next: u64,
    invalid: bool,
}

impl AudioSink for Audio {
    fn push(&mut self, pcm: PcmBatch<'_>) {
        self.invalid |= pcm.first != self.next
            || pcm.rate.numerator != 48_000
            || pcm.rate.denominator != NonZeroU64::MIN;
        self.next += black_box(pcm.frames).len() as u64;
    }
}

fn fields(
    session: &mut PsxSession,
    audio: &mut Audio,
    count: u32,
    require_full: bool,
) -> Result<u32, String> {
    let mut width = 0;
    for _ in 0..count {
        let picture = frame_with_audio(session, audio)?;
        if picture.pixels.len() != (picture.width as usize) * (picture.height as usize) * 4 {
            return Err("incomplete PlayStation picture buffer".into());
        }
        if require_full && (picture.width, picture.height) != (WIDTH, HEIGHT) {
            return Err(format!(
                "unexpected PlayStation picture dimensions: {}x{}",
                picture.width, picture.height
            ));
        }
        width = picture.width;
        if audio.invalid || audio.next != session.system().psx_audio_position() {
            return Err("incomplete PlayStation audio".into());
        }
        if require_full && session.digests().is_none() {
            return Err("incomplete PlayStation field digests".into());
        }
    }
    Ok(width)
}

pub(super) fn run(opts: &Options, cpu: Option<usize>) -> Result<(), String> {
    let firmware = synthetic_firmware();
    let sha1 = format!("{:x}", Sha1::digest(&firmware));
    let mut session = boot(firmware)?;
    if session.execution() != Some(ExecutionReport::EXACT) {
        return Err("PlayStation benchmark requires Exact".into());
    }
    let grid = session.system().machine().board().timebase();
    let mut audio = Audio::default();
    fields(&mut session, &mut audio, opts.warmup, false)?;
    let start = session.cut().edge;
    let root = Stage::Presentation;
    let (width, sample) = performance::measure(!opts.wall_only, root, |_| {
        fields(&mut session, &mut audio, opts.fields, true)
    });
    let width = width?;
    let ticks = session.cut().edge - start;
    let expected = u64::from(opts.fields) * FIELD_TICKS;
    if ticks.abs_diff(expected) >= grid.line() {
        return Err("unexpected PlayStation field duration".into());
    }
    let hz = session.ticks_per_second();
    let host_instructions = sample.instructions.map(|counts| counts[root as usize]);
    let instructions_per_second = host_instructions.and_then(|count| {
        u64::try_from(u128::from(count) * u128::from(hz) / u128::from(ticks)).ok()
    });
    let milliseconds_per_field =
        sample.wall[root as usize].as_secs_f64() * 1000.0 / f64::from(opts.fields);
    let name = format!("Exact ({})", opts.workload);
    println!(
        "{name}  {} host instr/emu s · {milliseconds_per_field:.3} ms/field · {:.2}x real time",
        instructions_per_second.map_or_else(|| "unavailable".into(), |n| n.to_string()),
        FIELD_MS / milliseconds_per_field
    );
    let row = Row {
        instructions_per_second,
        host_instructions,
        work: ticks,
        milliseconds_per_field,
        budget: None,
    };
    let report = Report {
        version: 1,
        target: format!("{}-{}", std::env::consts::ARCH, std::env::consts::OS),
        cpu,
        sha1: sha1.clone(),
        firmware_sha1: Some(sha1),
        warmup: opts.warmup,
        fields: opts.fields,
        ticks,
        hz,
        width,
        vdp_columns: 0,
        state: session.state_hash().map_err(|error| format!("{error:?}"))?,
        plain_instructions_per_second: instructions_per_second,
        plain_ms_per_field: milliseconds_per_field,
        profiled_ms_per_field: None,
        stages: BTreeMap::from([(name, row)]),
    };
    save_and_compare(&report, opts)
}

#[cfg(test)]
mod tests {
    use super::*;
    use top_host_api::PixelFormat;

    #[derive(Default)]
    struct Samples(Vec<[i16; 2]>);

    impl AudioSink for Samples {
        fn push(&mut self, pcm: PcmBatch<'_>) {
            self.0.extend_from_slice(pcm.frames);
        }
    }

    fn pixels(frame: &top_host_api::FrameRef<'_>) -> Vec<u32> {
        frame
            .pixels
            .chunks_exact(4)
            .map(|p| u32::from_ne_bytes(p.try_into().unwrap()) & 0x00ff_ffff)
            .collect()
    }

    fn read_u32(ram: &[u8], offset: usize) -> u32 {
        u32::from_le_bytes(ram[offset..offset + 4].try_into().unwrap())
    }

    #[test]
    #[allow(clippy::cast_precision_loss)]
    fn psx_exercises_r3000a_gte_gpu_blending_and_spu_stereo() {
        let mut session = boot(synthetic_firmware()).unwrap();
        assert_eq!(session.execution(), Some(ExecutionReport::EXACT));
        let fps = session.av_info().fps;
        assert_eq!(fps.numerator, TICKS_PER_SECOND);
        assert_eq!(fps.denominator.get(), FIELD_TICKS);
        let expected_ms = FIELD_TICKS as f64 * 1000.0 / TICKS_PER_SECOND as f64;
        assert!((FIELD_MS - expected_ms).abs() < 1e-12);

        // Two warm-up fields guarantee boot, setup, the first VBlank GTE+DMA2
        // frame, and SPU voice key-on / attack have completed.
        fields(&mut session, &mut Audio::default(), 2, false).unwrap();

        let mut digests = Vec::new();
        let mut prev_field_count =
            read_u32(session.system().machine().board().ram(), FIELD_COUNT_OFFSET);
        let mut prev_gte_tris = read_u32(
            session.system().machine().board().ram(),
            GTE_TRIANGLES_OFFSET,
        );
        let mut prev_work_accum =
            read_u32(session.system().machine().board().ram(), WORK_ACCUM_OFFSET);

        for _ in 0..2 {
            let mut sound = Samples::default();
            let frame = frame_with_audio(&mut session, &mut sound).unwrap();
            assert_eq!(frame.format, PixelFormat::Xrgb8888);
            assert_eq!(
                (frame.width, frame.height, frame.pitch),
                (WIDTH, HEIGHT, WIDTH * 4)
            );
            let rgb = pixels(&frame);
            assert_eq!(rgb.len(), (WIDTH * HEIGHT) as usize);
            let at = |x: usize, y: usize| rgb[y * WIDTH as usize + x];

            // Background VRAM fill (dark navy 0x0010_2038).
            assert_eq!(at(0, 0), 0x0010_2038);

            // Opaque raw 16x16 textured sprite GP0(7Dh) at (8, 8):
            // CLUT entries 1 (red), 2 (green), 3 (blue), 5 (yellow).
            assert_eq!(at(8, 8), 0x00f8_0000);
            assert_eq!(at(12, 8), 0x0000_f800);
            assert_eq!(at(16, 8), 0x0000_00f8);
            assert_eq!(at(20, 8), 0x00f8_f800);

            // Semi-transparent raw 16x16 textured sprite GP0(7Fh) at (32, 8):
            // CLUT[1] (bit 15 set) blends 50/50 with navy fill -> 0x0080_1018;
            // CLUT[5] (bit 15 clear) stays opaque yellow -> 0x00f8_f800.
            assert_eq!(at(32, 8), 0x0080_1018);
            assert_eq!(at(44, 8), 0x00f8_f800);

            // GTE-projected Gouraud + textured semi-transparent triangles cover a
            // wide variety of shaded and blended colours in the active region.
            let mut distinct = std::collections::HashSet::new();
            for y in 40..210 {
                for x in 32..304 {
                    distinct.insert(at(x, y));
                }
            }
            assert!(
                distinct.len() > 100,
                "expected rich Gouraud/blended palette, got {} colours",
                distinct.len()
            );

            // 48 kHz stereo PCM from 4 ADPCM voices + reverb (~802 frames/field).
            assert!((798..=808).contains(&sound.0.len()), "{}", sound.0.len());
            assert!(sound.0.iter().any(|&pair| pair[0] != 0 || pair[1] != 0));
            assert!(sound.0.iter().any(|&pair| pair[0] != pair[1]));

            // R3000A running from cached KSEG0 Main RAM with COP2 enabled.
            let machine = session.system().machine();
            let cpu = machine.cpu();
            let program_end = PROGRAM_LOAD_ADDR + PROGRAM_MAX_WORDS * 4;
            assert!(
                (PROGRAM_LOAD_ADDR..program_end).contains(&cpu.pc()),
                "unexpected PC {:#010x}",
                cpu.pc()
            );
            assert_eq!(cpu.cache_control(), CACHE_ENABLE_VALUE);
            assert!(cpu.cached_word(PROGRAM_LOAD_ADDR).is_some());
            assert_ne!(cpu.cop0(12).unwrap() & 0x4000_0000, 0);

            // Active CPU loop, scratchpad, and GTE outputs advanced every field.
            let ram = machine.board().ram();
            let field_count = read_u32(ram, FIELD_COUNT_OFFSET);
            let gte_tris = read_u32(ram, GTE_TRIANGLES_OFFSET);
            let work_accum = read_u32(ram, WORK_ACCUM_OFFSET);
            let last_otz = read_u32(ram, LAST_OTZ_OFFSET);
            let last_nclip = read_u32(ram, LAST_NCLIP_OFFSET);
            let last_rgb2 = read_u32(ram, LAST_RGB2_OFFSET);
            assert_eq!(field_count, prev_field_count + 1);
            assert_eq!(gte_tris, prev_gte_tris + 16);
            assert_ne!(work_accum, prev_work_accum);
            assert_eq!(last_otz, 255);
            assert_eq!(last_nclip, 3_200);
            assert_ne!(last_rgb2 & 0x00ff_ffff, 0);
            assert_ne!(read_u32(machine.board().scratchpad(), 0), 0x5a5a_a5a5);
            prev_field_count = field_count;
            prev_gte_tris = gte_tris;
            prev_work_accum = work_accum;

            assert!(!machine.board().gpu().display().off);
            assert!(machine.board().gpu_dma().madr() >= DMA_LIST_PHYS);

            digests.push(session.digests().unwrap());
        }

        // Per-field TRX animation and voice-0 pitch modulation vary both digests.
        assert_ne!(digests[0].vid2, digests[1].vid2);
        assert_ne!(digests[0].aud1, digests[1].aud1);
    }

    #[test]
    fn psx_census_repeats_the_measured_cut_and_verifies_compare() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("report.json");
        let opts = Options {
            workload: "psx".into(),
            warmup: 2,
            fields: 2,
            json: Some(path.clone()),
            baseline: None,
            threshold: 0.0,
            wall_only: true,
            exhaustive: false,
            snes_export: None,
            snes_hold: false,
            early_starts: false,
            family: None,
            firmware: None,
        };
        let measure = || -> Report {
            run(&opts, None).unwrap();
            serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap()
        };
        let mut first = measure();
        let mut repeat = measure();
        let fw = synthetic_firmware();
        let expected_sha1 = format!("{:x}", Sha1::digest(&fw));
        assert_eq!(first.sha1, expected_sha1);
        assert_eq!(first.firmware_sha1.as_deref(), Some(expected_sha1.as_str()));
        assert_eq!((first.warmup, first.fields, first.width), (2, 2, WIDTH));
        assert_eq!(first.hz, TICKS_PER_SECOND);
        assert!(first.ticks.abs_diff(2 * FIELD_TICKS) < LINE_TICKS);

        let mut reference = boot(fw).unwrap();
        for _ in 0..4 {
            crate::frame(&mut reference).unwrap();
        }
        let expected_digests = reference.digests().unwrap();
        assert_eq!(first.state, reference.state_hash().unwrap());

        let mut parity = boot(synthetic_firmware()).unwrap();
        for _ in 0..4 {
            crate::frame(&mut parity).unwrap();
        }
        assert_eq!(parity.digests(), Some(expected_digests));
        assert_eq!(parity.state_hash().unwrap(), first.state);

        assert!(
            crate::compare(&first, &repeat, 0.0)
                .unwrap_err()
                .contains("lacks retired instructions")
        );

        // Exercise the counted comparison path on hosts without a PMU.
        for report in [&mut first, &mut repeat] {
            assert_eq!(report.stages.len(), 1);
            let row = report.stages.get_mut("Exact (psx)").unwrap();
            assert_eq!(row.work, report.ticks);
            assert_eq!(row.host_instructions, None);
            assert_eq!(row.instructions_per_second, None);
            assert_eq!(report.plain_instructions_per_second, None);
            row.instructions_per_second = Some(1000);
            report.plain_instructions_per_second = Some(1000);
        }
        crate::compare(&first, &repeat, 0.0).unwrap();
        repeat.state ^= 1;
        assert!(crate::compare(&first, &repeat, 0.0).is_err());
    }
}
