// SPDX-License-Identifier: MPL-2.0
//! `Odyssey²` (NTSC 8244) and `Videopac+` `G7400` (PAL 8245 + `EF9340`/`EF9341`)
//! Exact session census (PERF).
//!
//! # Cartridge, firmware stub and ports
//!
//! 1. Both workloads boot through a synthetic 1 KiB `8048` vector stub that
//!    routes reset (`$000`) to `$400` and external `INT` (`$003`) to `$404`
//!    in a 2 KiB `Board::Standard` cartridge, with `RETR` at `$007`. No retail
//!    firmware, character ROM or cartridge bytes are bundled.
//! 2. Setup selects the `8244`/`8245` via port 1 (`$B7`), unlocks display
//!    registers (`$A0`), configures the background/grid palette (`$A3`),
//!    horizontal and vertical grid segments (`$C0`–`$C8`, `$D0`–`$D8`,
//!    `$E0`–`$E9`), four sprite shapes (`$80`–`$9F`) and attributes (`$00`–`$0F`,
//!    exercising normal/double size, half-shift and even-row shift), all twelve
//!    single characters (`$10`–`$3F`), all four quads (`$40`–`$7F`), full
//!    collision mask (`$A2 = $FF`), and fast-rate 24-bit shift sound
//!    (`$A7`–`$A9`, `$AA = $AF`).
//! 3. On `Videopac+` `G7400`, setup also selects the `EF9341` mailbox via port 1
//!    (`$9F`), enables 50 Hz display plus the top service row (`R = $49`),
//!    programs a 10-slice extended-RAM glyph (`$A0`) in the 2 KiB board glyph
//!    RAM, populates all 24 regular rows and service row 31 (40 columns each)
//!    alternating internal semigraphic ROM tiles and extended-RAM tiles, and
//!    programs the `8243` colour decoders (`P4`–`P7`) so `8245` black is
//!    transparent and `EF9340` red/green pixels are bright and drive `CX`.
//! 4. The main loop polls live beam Y (`$A4`) via `MOVX` and rotates an
//!    accumulator. Each vertical-blank interrupt switches to register bank 1,
//!    reads status (`$A1`) and collisions (`$A2`), unlocks foreground, advances
//!    all four sprites' X positions (and `EF9340` origin `Y0` on `G7400`),
//!    re-enables foreground and returns with `RETR`.
//!
//! Hardware behaviour follows the repository specs (`single-source (MAME)` and
//! `consensus` where noted in the chip crates; U-4182–U-4191, U-4195, U-4198,
//! U-4204, U-4206–U-4209). Warm-up absorbs the initial partial field starting
//! at half dot 1.
//!
//! # References
//!
//! - `crates/top-session/src/odyssey2/mod.rs:68-84,117-135,201-277,447-477`.
//! - `crates/top-session/src/odyssey2/boot.rs:35-56`.
//! - `crates/top-machine-odyssey2/src/lib.rs:14-58,86-93`,
//!   `crates/top-machine-odyssey2/src/output.rs:199-223`.
//! - `crates/top-i8244/src/lib.rs:30-65,70-197`,
//!   `crates/top-odyssey2/src/ports.rs:6-26`,
//!   `crates/top-odyssey2/src/plus.rs:17-59`.
//! - `crates/top-ef934x/src/lib.rs:36-112,130-135,142-146`,
//!   `crates/top-time/src/odyssey2.rs:56-100`.

use std::{collections::BTreeMap, hint::black_box, num::NonZeroU64};

use sha1::{Digest, Sha1};
use top_core::odyssey2::{
    CHARACTER_ROM_LEN, Cartridge, CharacterRom, FIRMWARE_LEN, Firmware, HBLANK_START,
    LAST_PICTURE_LINE, Model, Odyssey2Ext, PlusModel, ef934x, video,
};
use top_host_api::{AudioSink, CoreSession, ExecutionReport, PcmBatch};
use top_runtime::performance::{self, Stage};
use top_session::odyssey2::{Odyssey2Boot, Odyssey2Session, VideopacPlusBoot};

use super::{Options, Report, Row, frame_with_audio, save_and_compare};

const WIDTH: u16 = HBLANK_START - 1;
const HEIGHT: u16 = LAST_PICTURE_LINE + 1;

/// Exact nominal field durations in milliseconds (`field * rate_den * 1000 / rate_num`).
const FIELD_MS_NTSC: f64 = 358_995.0 * 44.0 / 945_000.0;
const FIELD_MS_G7400: f64 = 142_728.0 / 7_093.6;

/// Port 1 value selecting only the `8244`/`8245` VDC with normal luminance.
const P1_VIDEO: u8 = 0xb7;
/// Port 1 value selecting only the `EF9341` mailbox on `Videopac+` `G7400`.
const P1_EF9341: u8 = 0x9f;

/// `8244`/`8245` control byte with grid, dot grid and live beam following (foreground unlocked).
const CTRL_UNLOCKED: u8 =
    video::control::DOT_GRID | video::control::GRID | video::control::BEAM_FOLLOW;
/// `8244`/`8245` control byte with foreground, grid, dot grid and live beam following.
const CTRL_ACTIVE: u8 = CTRL_UNLOCKED | video::control::FOREGROUND;

/// Starting address of setup code inside the `Board::Standard` cartridge (`$400`–`$7FF`).
const SETUP_ADDR: u16 = 0x480;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Workload {
    Odyssey2,
    VideopacPlus,
}

impl Workload {
    pub(super) fn parse(name: &str) -> Option<Self> {
        match name {
            "odyssey2" => Some(Self::Odyssey2),
            "videopac-plus" => Some(Self::VideopacPlus),
            _ => None,
        }
    }

    const fn is_plus(self) -> bool {
        matches!(self, Self::VideopacPlus)
    }

    const fn field_ms(self) -> f64 {
        match self {
            Self::Odyssey2 => FIELD_MS_NTSC,
            Self::VideopacPlus => FIELD_MS_G7400,
        }
    }
}

/// Tiny `8048` emitter for the synthetic cartridge (`$400`–`$7FF`, MB0).
struct Asm {
    base: u16,
    bytes: Vec<u8>,
}

impl Asm {
    fn new(base: u16) -> Self {
        Self {
            base,
            bytes: Vec::new(),
        }
    }

    fn pc(&self) -> u16 {
        self.base + u16::try_from(self.bytes.len()).expect("synthetic cartridge fits in 1 KiB")
    }

    fn pad_to(&mut self, addr: u16) {
        let now = self.pc();
        assert!(addr >= now, "code at {now:#06x} overran {addr:#06x}");
        self.bytes
            .resize(self.bytes.len() + usize::from(addr - now), 0x00);
    }

    /// Ensures a loop of at most `max_len` bytes stays inside one 256-byte `8048` page.
    fn align_for_loop(&mut self, max_len: u16) {
        if (self.pc() & 0xff) + max_len >= 0x100 {
            let next_page = (self.pc() & !0xff) + 0x100;
            self.pad_to(next_page);
        }
    }

    fn mov_a_imm(&mut self, value: u8) {
        self.bytes.extend([0x23, value]);
    }

    fn mov_r_imm(&mut self, reg: u8, value: u8) {
        assert!(reg < 8);
        self.bytes.extend([0xb8 | reg, value]);
    }

    fn mov_a_r(&mut self, reg: u8) {
        assert!(reg < 8);
        self.bytes.push(0xf8 | reg);
    }

    fn mov_r_a(&mut self, reg: u8) {
        assert!(reg < 8);
        self.bytes.push(0xa8 | reg);
    }

    fn inc_r(&mut self, reg: u8) {
        assert!(reg < 8);
        self.bytes.push(0x18 | reg);
    }

    fn add_a_imm(&mut self, value: u8) {
        self.bytes.extend([0x03, value]);
    }

    fn anl_a_imm(&mut self, value: u8) {
        self.bytes.extend([0x53, value]);
    }

    fn xrl_a_imm(&mut self, value: u8) {
        self.bytes.extend([0xd3, value]);
    }

    fn xrl_a_r(&mut self, reg: u8) {
        assert!(reg < 8);
        self.bytes.push(0xd8 | reg);
    }

    fn rr_a(&mut self) {
        self.bytes.push(0x77);
    }

    fn outl_p1_a(&mut self) {
        self.bytes.push(0x39);
    }

    fn movd_p_a(&mut self, port: u8) {
        assert!((4..=7).contains(&port));
        self.bytes.push(0x38 + port);
    }

    fn movx_a_at_r(&mut self, reg: u8) {
        assert!(reg < 2);
        self.bytes.push(0x80 | reg);
    }

    fn movx_at_r_a(&mut self, reg: u8) {
        assert!(reg < 2);
        self.bytes.push(0x90 | reg);
    }

    fn sel_rb0(&mut self) {
        self.bytes.push(0xc5);
    }

    fn sel_rb1(&mut self) {
        self.bytes.push(0xd5);
    }

    fn en_i(&mut self) {
        self.bytes.push(0x05);
    }

    fn retr(&mut self) {
        self.bytes.push(0x93);
    }

    fn jmp(&mut self, addr: u16) {
        assert!(addr < 0x800);
        let opcode = (u8::try_from((addr >> 8) & 7).expect("3-bit page") << 5) | 0x04;
        self.bytes.extend([opcode, addr.to_le_bytes()[0]]);
    }

    fn djnz(&mut self, reg: u8, target: u16) {
        assert!(reg < 8);
        let operand_addr = self.pc() + 1;
        assert_eq!(
            operand_addr >> 8,
            target >> 8,
            "DJNZ at {operand_addr:#06x} cannot cross page to {target:#06x}"
        );
        self.bytes.extend([0xe8 | reg, target.to_le_bytes()[0]]);
    }

    fn movx_write(&mut self, address: u8, value: u8) {
        self.mov_r_imm(0, address);
        self.mov_a_imm(value);
        self.movx_at_r_a(0);
    }

    fn ef_cmd(&mut self, param: u8, command: u8) {
        self.movx_write(2, param);
        self.movx_write(3, command);
    }

    fn emit_fill(&mut self, start: u8, count: u8, value: u8) {
        self.mov_r_imm(0, start);
        self.mov_r_imm(2, count);
        self.mov_a_imm(value);
        self.align_for_loop(8);
        let loop_pc = self.pc();
        self.movx_at_r_a(0);
        self.inc_r(0);
        self.djnz(2, loop_pc);
    }
}

fn firmware_stub() -> Box<Firmware> {
    let mut rom = Box::new([0; FIRMWARE_LEN]);
    rom[0x00..0x02].copy_from_slice(&[0x84, 0x00]); // JMP $400 (reset)
    rom[0x03..0x05].copy_from_slice(&[0x84, 0x04]); // JMP $404 (VBlank IRQ)
    rom[0x07] = 0x93; // RETR (unused timer IRQ)
    rom
}

fn vdc_characters() -> CharacterRom {
    // Four project-authored 8x7 geometric patterns repeated across the 64 slots
    // (bit 7 is leftmost on the 8244/8245; slot 0 stays blank).
    const PATTERNS: [[u8; 8]; 4] = [
        [0x7e, 0x81, 0xa5, 0x81, 0x99, 0x81, 0x7e, 0x00],
        [0xcc, 0x66, 0x33, 0x99, 0xcc, 0x66, 0x33, 0x00],
        [0x18, 0x3c, 0x7e, 0xff, 0x7e, 0x3c, 0x18, 0x00],
        [0xff, 0x42, 0x24, 0x18, 0x24, 0x42, 0xff, 0x00],
    ];
    let mut rom = [0; CHARACTER_ROM_LEN];
    for glyph in 1..64 {
        let pattern = PATTERNS[(glyph - 1) % PATTERNS.len()];
        rom[glyph * 8..glyph * 8 + 8].copy_from_slice(&pattern);
    }
    CharacterRom(rom)
}

fn ef_characters() -> Box<ef934x::CharacterRom> {
    // Project-authored 8x10 tile pattern for alphanumeric code 1 and
    // semigraphic code $81 (bit 0 is leftmost on the EF9341).
    const TILE: [u8; ef934x::CHAR_HEIGHT] =
        [0x3c, 0x66, 0xc3, 0x99, 0xbd, 0xbd, 0x99, 0xc3, 0x66, 0x3c];
    let mut rom = Box::new(ef934x::CharacterRom::EMPTY);
    for code in [1_usize, 0x81] {
        let base = code * ef934x::CHAR_HEIGHT;
        rom.0[base..base + ef934x::CHAR_HEIGHT].copy_from_slice(&TILE);
    }
    rom
}

fn emit_isr(asm: &mut Asm, plus: bool) {
    asm.sel_rb1();
    asm.mov_r_a(7); // Preserve main loop accumulator.
    asm.mov_r_imm(0, 0xa1);
    asm.movx_a_at_r(0); // Read status to release VBlank IRQ.
    asm.mov_r_imm(0, 0xa2);
    asm.movx_a_at_r(0); // Read and clear collision accumulator.
    asm.mov_r_a(6);
    asm.inc_r(1); // Count vertical-blank interrupts in RB1 R1.
    asm.movx_write(0xa0, CTRL_UNLOCKED);

    for (reg, addr, step) in [(2, 0x01, 1), (3, 0x05, 2), (4, 0x09, 1), (5, 0x0d, 2)] {
        for _ in 0..step {
            asm.inc_r(reg);
        }
        asm.mov_a_r(reg);
        asm.anl_a_imm(0x7f);
        asm.add_a_imm(16);
        asm.mov_r_imm(0, addr);
        asm.movx_at_r_a(0);
    }

    asm.movx_write(0xa0, CTRL_ACTIVE);
    if plus {
        asm.mov_a_imm(P1_EF9341);
        asm.outl_p1_a();
        asm.mov_r_imm(0, 2);
        asm.mov_a_r(1);
        asm.anl_a_imm(0x0f);
        asm.movx_at_r_a(0);
        asm.movx_write(3, ef934x::cmd::LOAD_Y0);
        asm.mov_a_imm(P1_VIDEO);
        asm.outl_p1_a();
    }
    asm.mov_a_r(7);
    asm.retr();
}

fn emit_vdc_setup(asm: &mut Asm, plus: bool) {
    asm.mov_a_imm(P1_VIDEO);
    asm.outl_p1_a();
    asm.movx_write(0xa0, video::control::BEAM_FOLLOW);
    // Bright green grid; dark blue background on Odyssey2, transparent black on G7400.
    let colour = if plus { 0x42 } else { 0x4a };
    asm.movx_write(0xa3, colour);

    // Horizontal, ninth-line and vertical grid segments.
    asm.emit_fill(0xc0, 9, 0x55);
    asm.emit_fill(0xd0, 9, 0x01);
    asm.emit_fill(0xe0, 10, 0xaa);

    // All four 8x8 sprite shapes ($80-$9F), alternating $FF and $A5 rows.
    asm.mov_r_imm(0, 0x80);
    asm.mov_r_imm(2, 32);
    asm.mov_a_imm(0xff);
    asm.align_for_loop(10);
    let shape_loop = asm.pc();
    asm.movx_at_r_a(0);
    asm.xrl_a_imm(0x5a);
    asm.inc_r(0);
    asm.djnz(2, shape_loop);

    // Four sprites covering normal/double size, half-shift and even-row shift.
    for (base, y, x, attr) in [
        (0x00, 48, 24, 0x08),   // Sprite 0: bright red, normal.
        (0x04, 80, 56, 0x19),   // Sprite 1: bright yellow, half-shift.
        (0x08, 112, 88, 0x2e),  // Sprite 2: bright violet, double + even-shift.
        (0x0c, 144, 120, 0x3c), // Sprite 3: bright white, double.
    ] {
        asm.movx_write(base, y);
        asm.movx_write(base + 1, x);
        asm.movx_write(base + 2, attr);
    }

    // Twelve single characters in two rows of six (bright cyan, pointer 0).
    for (base, y) in [(0x10, 32), (0x28, 64)] {
        asm.mov_r_imm(0, base);
        asm.mov_r_imm(2, 6);
        asm.mov_r_imm(3, 20);
        asm.align_for_loop(24);
        let char_loop = asm.pc();
        asm.mov_a_imm(y);
        asm.movx_at_r_a(0);
        asm.inc_r(0);
        asm.mov_a_r(3);
        asm.movx_at_r_a(0);
        asm.add_a_imm(20);
        asm.mov_r_a(3);
        asm.inc_r(0);
        asm.mov_a_imm(0x00);
        asm.movx_at_r_a(0);
        asm.inc_r(0);
        asm.mov_a_imm(0x0c);
        asm.movx_at_r_a(0);
        asm.inc_r(0);
        asm.djnz(2, char_loop);
    }

    // Four quads (16 character spans total, bright blue, pointer 0).
    asm.mov_r_imm(0, 0x40);
    asm.mov_r_imm(4, 4);
    asm.mov_r_imm(3, 96);
    asm.align_for_loop(32);
    let quad_outer = asm.pc();
    asm.mov_r_imm(2, 4);
    let quad_inner = asm.pc();
    asm.mov_a_r(3);
    asm.movx_at_r_a(0);
    asm.inc_r(0);
    asm.mov_a_imm(24);
    asm.movx_at_r_a(0);
    asm.inc_r(0);
    asm.mov_a_imm(0x00);
    asm.movx_at_r_a(0);
    asm.inc_r(0);
    asm.mov_a_imm(0x08);
    asm.movx_at_r_a(0);
    asm.inc_r(0);
    asm.djnz(2, quad_inner);
    asm.mov_a_r(3);
    asm.add_a_imm(32);
    asm.mov_r_a(3);
    asm.djnz(4, quad_outer);

    // Enable all collision classes and fast-rate 24-bit square-wave sound.
    asm.movx_write(0xa2, 0xff);
    asm.movx_write(0xa7, 0xaa);
    asm.movx_write(0xa8, 0x55);
    asm.movx_write(0xa9, 0xaa);
    asm.movx_write(
        0xaa,
        video::sound::ENABLE | video::sound::FAST | video::sound::VOLUME_MASK,
    );
    asm.movx_write(0xa0, CTRL_ACTIVE);
}

fn emit_ef934x_setup(asm: &mut Asm) {
    asm.mov_a_imm(P1_EF9341);
    asm.outl_p1_a();
    // 50 Hz display + top service row (all 250 scanlines active).
    asm.ef_cmd(
        ef934x::r::MODE_50HZ | ef934x::r::SERVICE_ROW | ef934x::r::DISPLAY_ENABLE,
        ef934x::cmd::LOAD_R,
    );
    // Program extended glyph $A0 in bank 1 (attr.b7 = 1) with alternating 8x10 slices.
    asm.ef_cmd(0, ef934x::cmd::BEGIN_ROW);
    asm.ef_cmd(ef934x::m::WRITE, ef934x::cmd::LOAD_M);
    asm.movx_write(0, 0xc2);
    asm.movx_write(1, 0xa0);
    asm.ef_cmd(ef934x::m::WRITE_SLICE, ef934x::cmd::LOAD_M);
    asm.mov_r_imm(0, 0);
    asm.mov_r_imm(1, 1);
    asm.mov_r_imm(2, 10);
    asm.mov_a_imm(0x55);
    asm.align_for_loop(10);
    let slice_loop = asm.pc();
    asm.movx_at_r_a(0);
    asm.movx_at_r_a(1);
    asm.xrl_a_imm(0xff);
    asm.djnz(2, slice_loop);

    // Fill all 24 regular rows x 40 columns alternating ROM tile $81 and RAM tile $A0.
    // Rows alternate $C2 (green on blue) and $B1 (red on khaki).
    asm.ef_cmd(0, ef934x::cmd::BEGIN_ROW);
    asm.ef_cmd(ef934x::m::WRITE_INC, ef934x::cmd::LOAD_M);
    asm.mov_r_imm(0, 0);
    asm.mov_r_imm(1, 1);
    asm.mov_r_imm(3, 0xa1);
    asm.mov_r_imm(4, 24);
    asm.mov_r_imm(5, 0xc2);
    asm.align_for_loop(24);
    let row_outer = asm.pc();
    asm.mov_a_r(5);
    asm.movx_at_r_a(0);
    asm.xrl_a_imm(0x73);
    asm.mov_r_a(5);
    asm.mov_r_imm(2, 20);
    asm.mov_a_imm(0x01);
    let row_inner = asm.pc();
    asm.movx_at_r_a(1);
    asm.xrl_a_r(3);
    asm.movx_at_r_a(1);
    asm.xrl_a_r(3);
    asm.djnz(2, row_inner);
    asm.djnz(4, row_outer);

    // Fill service row 31 (40 columns) with the same alternating tiles.
    asm.ef_cmd(31, ef934x::cmd::BEGIN_ROW);
    asm.mov_r_imm(0, 0);
    asm.mov_r_imm(1, 1);
    asm.mov_a_imm(0xc2);
    asm.movx_at_r_a(0);
    asm.mov_r_imm(2, 20);
    asm.mov_a_imm(0x01);
    asm.align_for_loop(10);
    let service_loop = asm.pc();
    asm.movx_at_r_a(1);
    asm.xrl_a_r(3);
    asm.movx_at_r_a(1);
    asm.xrl_a_r(3);
    asm.djnz(2, service_loop);

    // 8243 colour decoders: P5 makes EF hues 1 (red) and 2 (green) bright + CX;
    // P7 makes 8245 hue 0 (black) transparent so the EF9340 page shows behind it.
    asm.mov_a_imm(0x0f);
    asm.movd_p_a(4);
    asm.mov_a_imm(0x09);
    asm.movd_p_a(5);
    asm.mov_a_imm(0x0f);
    asm.movd_p_a(6);
    asm.mov_a_imm(0x0e);
    asm.movd_p_a(7);

    asm.mov_a_imm(P1_VIDEO);
    asm.outl_p1_a();
}

fn cartridge_rom(workload: Workload) -> Vec<u8> {
    let plus = workload.is_plus();
    let mut asm = Asm::new(0x400);
    asm.jmp(SETUP_ADDR);
    asm.pad_to(0x404);
    emit_isr(&mut asm, plus);
    asm.pad_to(SETUP_ADDR);

    emit_vdc_setup(&mut asm, plus);
    if plus {
        emit_ef934x_setup(&mut asm);
    }

    // Initialize RB1 state owned by the VBlank ISR.
    asm.sel_rb1();
    asm.mov_r_imm(1, 0);
    asm.mov_r_imm(2, 24);
    asm.mov_r_imm(3, 56);
    asm.mov_r_imm(4, 88);
    asm.mov_r_imm(5, 120);
    asm.mov_r_imm(6, 0);
    asm.sel_rb0();

    // Main loop: continuously poll live beam Y ($A4) via MOVX.
    asm.mov_r_imm(0, 0xa4);
    asm.mov_r_imm(1, 0);
    asm.en_i();
    let main_loop = asm.pc();
    asm.movx_a_at_r(0);
    asm.xrl_a_r(1);
    asm.rr_a();
    asm.mov_r_a(1);
    asm.jmp(main_loop);

    assert!(
        asm.pc() <= 0x800,
        "cartridge program exceeded 1 KiB MB0 window"
    );
    let mut rom = vec![0; 0x800];
    rom[..asm.bytes.len()].copy_from_slice(&asm.bytes);
    rom
}

fn boot(
    workload: Workload,
    rom: Vec<u8>,
    firmware: Box<Firmware>,
) -> Result<Odyssey2Session, String> {
    let cart = Cartridge::from_dump(rom)
        .map_err(|error| format!("Odyssey2 benchmark cartridge: {error:?}"))?;
    let characters = vdc_characters();
    let session = match workload {
        Workload::Odyssey2 => Odyssey2Session::boot(
            Odyssey2Boot {
                model: Model::Odyssey2,
                firmware,
                characters,
                voice: None,
                cartridge: Some(cart),
            },
            NonZeroU64::MIN,
        ),
        Workload::VideopacPlus => Odyssey2Session::boot_plus(
            VideopacPlusBoot {
                model: PlusModel::VideopacG7400,
                firmware,
                characters,
                ef_characters: ef_characters(),
                port: Some(cart.with_pin_b(true)).into(),
            },
            NonZeroU64::MIN,
        ),
    };
    session.map_err(|error| format!("Odyssey2 benchmark launch: {error:?}"))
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
    session: &mut Odyssey2Session,
    audio: &mut Audio,
    count: u32,
    require_complete: bool,
) -> Result<u32, String> {
    let mut width = 0;
    for _ in 0..count {
        let picture = frame_with_audio(session, audio)?;
        if (picture.width, picture.height) != (u32::from(WIDTH), u32::from(HEIGHT))
            || picture.pixels.len() != usize::from(WIDTH) * usize::from(HEIGHT) * 4
        {
            return Err("incomplete Odyssey2 picture".into());
        }
        width = picture.width;
        if audio.invalid || audio.next != session.system().odyssey2_audio_position() {
            return Err("incomplete Odyssey2 audio".into());
        }
        if require_complete && session.digests().is_none() {
            return Err("incomplete Odyssey2 field digests".into());
        }
    }
    Ok(width)
}

pub(super) fn run(workload: Workload, opts: &Options, cpu: Option<usize>) -> Result<(), String> {
    let rom = cartridge_rom(workload);
    let firmware = firmware_stub();
    let sha1 = format!("{:x}", Sha1::digest(&rom));
    let firmware_sha1 = Some(format!("{:x}", Sha1::digest(firmware.as_slice())));
    let mut session = boot(workload, rom, firmware)?;
    if session.execution() != Some(ExecutionReport::EXACT) {
        return Err("Odyssey2 benchmark requires Exact".into());
    }
    let grid = session.system().machine().timebase();
    let (rate_num, rate_den) = grid.rate();
    let mut audio = Audio::default();
    fields(&mut session, &mut audio, opts.warmup, false)?;
    let start = session.cut().edge;
    let root = Stage::Presentation;
    let (width, sample) = performance::measure(!opts.wall_only, root, |_| {
        fields(&mut session, &mut audio, opts.fields, true)
    });
    let width = width?;
    let ticks = session.cut().edge - start;
    let expected = u64::from(opts.fields) * grid.field();
    if ticks.abs_diff(expected) >= grid.machine_cycle() {
        return Err("unexpected Odyssey2 field duration".into());
    }
    let hz = session.ticks_per_second().get();
    let host_instructions = sample.instructions.map(|counts| counts[root as usize]);
    let instructions_per_second = host_instructions.and_then(|count| {
        u64::try_from(
            u128::from(count) * u128::from(rate_num) / (u128::from(ticks) * u128::from(rate_den)),
        )
        .ok()
    });
    let milliseconds_per_field =
        sample.wall[root as usize].as_secs_f64() * 1000.0 / f64::from(opts.fields);
    let name = format!("Exact ({})", opts.workload);
    println!(
        "{name}  {} host instr/emu s · {milliseconds_per_field:.3} ms/field · {:.2}x real time",
        instructions_per_second.map_or_else(|| "unavailable".into(), |n| n.to_string()),
        workload.field_ms() / milliseconds_per_field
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
        sha1,
        firmware_sha1,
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

    #[test]
    #[allow(clippy::cast_precision_loss)]
    fn odyssey2_and_videopac_plus_render_objects_ef934x_and_sound() {
        for (workload, pcm_range) in [
            (Workload::Odyssey2, 798..=808),
            (Workload::VideopacPlus, 960..=972),
        ] {
            let mut session = boot(workload, cartridge_rom(workload), firmware_stub()).unwrap();
            assert_eq!(session.execution(), Some(ExecutionReport::EXACT));
            let grid = session.system().machine().timebase();
            let (rate_num, rate_den) = grid.rate();
            let expected_ms = grid.field() as f64 * rate_den as f64 * 1000.0 / rate_num as f64;
            assert!((workload.field_ms() - expected_ms).abs() < 1e-9);
            fields(&mut session, &mut Audio::default(), 1, false).unwrap();

            let mut digests = Vec::new();
            for field_num in 1_u8..=2 {
                let mut sound = Samples::default();
                let frame = frame_with_audio(&mut session, &mut sound).unwrap();
                assert_eq!(frame.format, PixelFormat::Xrgb8888);
                assert_eq!((frame.width, frame.height, frame.pitch), (365, 243, 1460));
                let rgb = pixels(&frame);
                assert_eq!(rgb.len(), 365 * 243);

                // Active VDC objects: bright green grid, cyan single characters,
                // bright blue quads, and bright red/yellow/violet/white sprites.
                for colour in [
                    0x001a_37be, // dark blue (8244 bg or EF9340 even-row bg)
                    0x0056_c469, // bright green (grid / EF9340 even-row fg)
                    0x0077_e6eb, // bright cyan (single characters)
                    0x005c_80f6, // bright blue (quads only)
                    0x00c6_b86a, // bright yellow (sprite 1 only)
                    0x00c7_5151, // bright red (sprite 0 / EF9340 odd-row fg)
                    0x00dc_84e8, // bright violet (sprite 2)
                    0x00ff_ffff, // bright white (sprite 3)
                ] {
                    assert!(rgb.contains(&colour), "{workload:?} missing {colour:#08x}");
                }
                if workload.is_plus() {
                    // Service row 31 (line 6, vpos 1, slice 1) composites ROM tile
                    // $81 (0x66) beside extended-RAM tile $A0 (0xAA) behind transparent
                    // 8245 black.
                    let (bg, fg) = (0x001a_37be, 0x0056_c469);
                    let row31 = &rgb[6 * 365 + 15..6 * 365 + 31];
                    assert_eq!(
                        row31,
                        &[
                            bg, fg, fg, bg, bg, fg, fg, bg, // col 0: ROM tile $81 slice 1
                            bg, fg, bg, fg, bg, fg, bg, fg, // col 1: RAM tile $A0 slice 1
                        ]
                    );
                    // Regular row 0 (line 16, vpos 11, slice 1) scrolls with Y0:
                    // field 1 shows odd row 1 (khaki), field 2 shows even row 2 (blue).
                    let expected_scroll = if field_num == 1 { 0x0077_670b } else { bg };
                    assert_eq!(rgb[16 * 365 + 15], expected_scroll);
                    let plus = session.system().machine().plus_board().unwrap();
                    assert!(plus.is_valid());
                }

                // Active fast-rate 24-bit square wave at volume 15 (15 * 1024 = 15,360).
                assert!(pcm_range.contains(&sound.0.len()), "{:?}", sound.0.len());
                assert!(sound.0.iter().all(|pair| pair[0] == pair[1]));
                assert!(sound.0.contains(&[15_360, 15_360]));
                assert!(sound.0.contains(&[0, 0]));

                // VBlank ISR ran once per field (RB1 R1 at internal RAM 25).
                let ram = &session.system().machine().cpu().registers().ram;
                assert_eq!(ram[25], field_num);
                if field_num == 2 {
                    // RB1 R6 (RAM 30) holds field 1's collision register read.
                    let collision = ram[30];
                    assert_ne!(collision & video::collision::SPRITE0, 0);
                    assert_ne!(collision & video::collision::VERTICAL_GRID, 0);
                    if workload.is_plus() {
                        assert_ne!(collision & video::collision::EXTERNAL, 0);
                    }
                }

                digests.push(session.digests().unwrap());
            }

            // Per-field sprite motion (and EF9340 Y0 scroll) changes the picture.
            assert_ne!(digests[0].vid2, digests[1].vid2);
        }
    }

    #[test]
    fn odyssey2_census_repeats_the_measured_cut_and_separates_baselines() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("report.json");
        let mut previous = None;
        for (name, expected_hz) in [
            ("odyssey2", 21_477_273_u64),
            ("videopac-plus", 209_651_348_000_u64),
        ] {
            let opts = Options {
                workload: name.into(),
                warmup: 1,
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
            let workload = Workload::parse(name).unwrap();
            let measure = || -> Report {
                run(workload, &opts, None).unwrap();
                serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap()
            };
            let mut first = measure();
            let mut repeat = measure();
            let rom = cartridge_rom(workload);
            let fw = firmware_stub();
            assert_eq!(first.sha1, format!("{:x}", Sha1::digest(&rom)));
            assert_eq!(
                first.firmware_sha1,
                Some(format!("{:x}", Sha1::digest(fw.as_slice())))
            );
            assert_eq!((first.warmup, first.fields, first.width), (1, 2, 365));
            assert_eq!(first.hz, expected_hz);

            let mut reference = boot(workload, rom, fw).unwrap();
            let grid = reference.system().machine().timebase();
            assert!(first.ticks.abs_diff(2 * grid.field()) < grid.machine_cycle());
            for _ in 0..3 {
                crate::frame(&mut reference).unwrap();
            }
            let expected_digests = reference.digests().unwrap();
            assert_eq!(first.state, reference.state_hash().unwrap());

            let mut parity = boot(workload, cartridge_rom(workload), firmware_stub()).unwrap();
            for _ in 0..3 {
                crate::frame(&mut parity).unwrap();
            }
            assert_eq!(parity.digests(), Some(expected_digests));
            assert_eq!(parity.state_hash().unwrap(), first.state);

            assert!(
                crate::compare(&first, &repeat, 0.0)
                    .unwrap_err()
                    .contains("lacks retired instructions")
            );

            // Exercise the counted comparison on hosts without a PMU.
            for report in [&mut first, &mut repeat] {
                assert_eq!(report.stages.len(), 1);
                let row = report.stages.get_mut(&format!("Exact ({name})")).unwrap();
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
            if let Some(other) = &previous {
                assert!(crate::compare(other, &first, 0.0).is_err());
            }
            previous = Some(first);
        }
    }
}
