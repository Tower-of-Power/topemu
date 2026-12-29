// SPDX-License-Identifier: MPL-2.0
//! `MCH-04`: clean-room synthetic MIL-CD homebrew boot acceptance.
//!
//! Builds an in-memory multisession CD-ROM XA (MIL-CD) disc image — Session 1
//! audio track + Session 2 Mode 2 Form 1 data track carrying a valid `IP.BIN`
//! header, SH-4 bootstrap, ISO-9660 volume and root directory, and a
//! MIL-CD-scrambled `1ST_READ.BIN` payload — then verifies:
//!
//! 1. `top-gdrom` reports `DiscFormat::CdRomXa`, multisession TOC/session
//!    geometry, passing disc check (`0x70`/`0x71`), Mode 2 Form 1 sector
//!    reads, and gap/mode rejections accurately.
//! 2. A synthetic SH-4 boot ROM mirroring the MIL-CD Session 2 boot contract
//!    reads `IP.BIN` and `1ST_READ.BIN` via G1 DMA, descrambles `1ST_READ.BIN`
//!    to `0x8C01_0000`, jumps through the `IP.BIN` bootstrap to `1ST_READ.BIN`,
//!    renders a distinct `PowerVR2` frame, and triggers an audible AICA tone.
//! 3. Execution is deterministic across independent runs and survives a
//!    portable savestate round-trip mid-boot/mid-execution bit-for-bit.
mod common;

use core::num::NonZeroU64;
use std::sync::Arc;

use common::{CORE_REGS, EMPTY, NOP, RAM, SECOND, SLEEP, word};
use top_bus::av::{
    Field, FieldWriter, FrameSink, PcmBatch, PixelCode, SourceId, SourceLine, SourceSpan, Span,
};
use top_core::{Play, RunOutcome, System};
use top_dc::ConsoleProfile;
use top_disc::{
    CdIndex, CdLayout, CdMedia, CdRawStatus, CdSector, CdSession, CdTrack, CdTrackExtent, Density,
    DensityArea, DensityMap, DiscType, LeadIn, MediaKind, gdrom_msf, mode2,
};
use top_gdrom::{DiscFormat, GdRom, Identity, Register, Sense};
use top_holly::core_regs as reg;
use top_holly::sb::{SB_ISTERR, SB_ISTNRM, normal};
use top_holly::vram::{self, Path};
use top_machine_dc::{Dc, DcExt, DiscSet, Machine, Setup};
use top_state::file::Directory;
use top_state::{Scratch, StateHash};
use top_time::Time;
use top_time::civil::CivilTime;

const DRIVE: u32 = 0xA05F_7000;
const G1_DMA: u32 = 0xA05F_7400;
const SB_NRM: u32 = 0xA05F_6900;
const SB_IML6_NRM: u32 = 0xA05F_6930;
const SB_IML6_EXT: u32 = 0xA05F_6934;

/// Session 1: 4-second minimum audio track (pregap 0..150, audio 150..450).
const SESSION1_END: u32 = 450;
/// Session 2 starts after a standard multisession lead-out/lead-in gap.
const SESSION2_START: u32 = 11_700;
const SESSION2_FAD: u32 = 11_850;
const SESSION2_LBA: u32 = SESSION2_FAD - 150;
const DATA_SECTORS: u32 = 24;
const SESSION2_END: u32 = SESSION2_FAD + DATA_SECTORS;

const PVD_OFFSET: u32 = 16;
const TERM_OFFSET: u32 = 17;
const ROOT_DIR_OFFSET: u32 = 18;
const FIRST_READ_OFFSET: u32 = 20;
const FIRST_READ_LEN: usize = 2048;

/// Main RAM diagnostic slots filled by the boot ROM and homebrew payload.
const REC_SECTOR_NUM: usize = 0x0E00;
const REC_CHECK_BYTE: usize = 0x0E04;
const REC_SESSION_CNT: usize = 0x0E08;
const REC_SESSION2_TRK: usize = 0x0E10;
const REC_SESSION2_FAD: usize = 0x0E14;
const REC_ISO_LBA: usize = 0x0E18;
const REC_ISO_SIZE: usize = 0x0E1C;
const REC_IP_MAGIC: usize = 0x0E20;
const REC_IP_BOOT_MARK: usize = 0x0F00;
const REC_FIRST_READ_MARK: usize = 0x0F04;
const REC_RENDER_MARK: usize = 0x0F08;
const TOC_BUFFER: usize = 0x2000;

const IP_BOOTSTRAP_MARKER: u32 = 0x1B1B_0070;
const FIRST_READ_MARKER: u32 = 0x157B_0071;
const RENDER_MARKER: u32 = 0x5245_4E44;

/// PVR2 texture-memory layout for `1ST_READ.BIN`.
const PVR_PARAMS: u32 = 0x0010_0000;
const PVR_LISTS: u32 = 0x0020_0000;
const PVR_REGIONS: u32 = 0x0030_0000;
const PVR_FRAME: u32 = 0x0040_0000;
const PVR_TSP_REPLACE: u32 = (1 << 29) | (2 << 22);
const PVR_ISP_ALWAYS: u32 = 7 << 29;
const PVR_NO_LIST: u32 = 1 << 31;

/// End of boot + render + host field readout + audio (~1.55 s emulated time).
const BOOT_DONE_TICK: u64 = SECOND / 100 * 155;
/// Mid-boot cut after spin-up and during Session 2 DMA/boot activity (~1.16 s).
const MID_BOOT_TICK: u64 = SECOND / 100 * 116;

/// Minimal SH-4 assembler with checked literal pools and label branches.
struct Asm<'a> {
    buf: &'a mut [u8],
    at: usize,
    pool_start: usize,
    pool_at: usize,
}

impl<'a> Asm<'a> {
    fn new(buf: &'a mut [u8], code_start: usize, pool_start: usize) -> Self {
        assert_eq!(pool_start & 3, 0);
        assert!(code_start < pool_start);
        Self {
            buf,
            at: code_start,
            pool_start,
            pool_at: pool_start,
        }
    }

    const fn label(&self) -> usize {
        self.at
    }

    fn emit(&mut self, word: u16) -> &mut Self {
        assert!(
            self.at + 2 <= self.pool_start,
            "code overran literal pool at {:#X}",
            self.at
        );
        self.buf[self.at..self.at + 2].copy_from_slice(&word.to_le_bytes());
        self.at += 2;
        self
    }

    fn words(&mut self, list: &[u16]) -> &mut Self {
        for &word in list {
            self.emit(word);
        }
        self
    }

    fn load_u32(&mut self, reg_n: u16, value: u32) -> &mut Self {
        let place = self.pool_at;
        self.buf[place..place + 4].copy_from_slice(&value.to_le_bytes());
        self.pool_at += 4;
        let base = (self.at & !3) + 4;
        assert!(place >= base, "pool precedes pc at {:#X}", self.at);
        let disp = (place - base) / 4;
        assert!(disp <= 0xFF, "literal pool out of range: {disp}");
        let disp_u16 = u16::try_from(disp).unwrap();
        self.emit(0xD000 | (reg_n << 8) | disp_u16)
    }

    fn mov_imm(&mut self, reg_n: u16, imm: i8) -> &mut Self {
        self.emit(0xE000 | (reg_n << 8) | u16::from(imm.to_le_bytes()[0]))
    }

    fn add_imm(&mut self, reg_n: u16, imm: i8) -> &mut Self {
        self.emit(0x7000 | (reg_n << 8) | u16::from(imm.to_le_bytes()[0]))
    }

    fn branch8(&mut self, opcode: u16, target: usize) -> &mut Self {
        let pc = self.at;
        let delta = isize::try_from(target).unwrap() - (isize::try_from(pc).unwrap() + 4);
        assert_eq!(delta % 2, 0, "odd branch target {target:#X}");
        let disp = i8::try_from(delta / 2).expect("branch8 displacement out of range");
        self.emit(opcode | u16::from(disp.to_le_bytes()[0]))
    }

    fn bf(&mut self, target: usize) -> &mut Self {
        self.branch8(0x8B00, target)
    }

    fn bra(&mut self, target: usize) -> &mut Self {
        let pc = self.at;
        let delta = isize::try_from(target).unwrap() - (isize::try_from(pc).unwrap() + 4);
        assert_eq!(delta % 2, 0, "odd bra target {target:#X}");
        let disp = i16::try_from(delta / 2).expect("bra displacement out of range");
        assert!((-2048..=2047).contains(&disp));
        let bits = u16::from_le_bytes(disp.to_le_bytes()) & 0x0FFF;
        self.emit(0xA000 | bits)
    }

    fn bt_fwd(&mut self) -> usize {
        let slot = self.at;
        self.emit(0x8900);
        slot
    }

    fn patch_cond(&mut self, slot: usize) {
        let target = self.at;
        let delta = isize::try_from(target).unwrap() - (isize::try_from(slot).unwrap() + 4);
        assert_eq!(delta % 2, 0);
        let disp = i8::try_from(delta / 2).expect("forward cond displacement out of range");
        let existing = u16::from_le_bytes([self.buf[slot], self.buf[slot + 1]]);
        let patched = (existing & 0xFF00) | u16::from(disp.to_le_bytes()[0]);
        self.buf[slot..slot + 2].copy_from_slice(&patched.to_le_bytes());
    }

    fn store32(&mut self, address: u32, value: u32) -> &mut Self {
        self.load_u32(0, value).load_u32(1, address).emit(0x2102)
    }

    fn store16(&mut self, address: u32, value: u32) -> &mut Self {
        self.load_u32(0, value).load_u32(1, address).emit(0x2101)
    }

    fn store8(&mut self, address: u32, value: u32) -> &mut Self {
        self.load_u32(0, value).load_u32(1, address).emit(0x2100)
    }
}

/// Computes the 64-slice (2048-byte) Dreamcast MIL-CD permutation table.
fn mil_cd_permutation() -> [usize; 64] {
    let mut table = [0usize; 64];
    for (slot, entry) in table.iter_mut().enumerate() {
        *entry = slot;
    }
    let mut seed: u32 = u32::try_from(FIRST_READ_LEN).unwrap() & 0xFFFF;
    for idx in (1..64usize).rev() {
        seed = (seed * 2109 + 9273) & 0x7FFF;
        let pick =
            usize::try_from((((seed + 0xC000) & 0xFFFF) * u32::try_from(idx).unwrap()) >> 16)
                .unwrap();
        table.swap(idx, pick);
    }
    table
}

/// Scrambles a 2048-byte `1ST_READ.BIN` image into MIL-CD disc order.
fn scramble_mil_cd(plain: &[u8; FIRST_READ_LEN]) -> [u8; FIRST_READ_LEN] {
    let perm = mil_cd_permutation();
    let mut out = [0u8; FIRST_READ_LEN];
    for (slot, &source_slice) in perm.iter().enumerate() {
        let dst = slot * 32;
        let src = source_slice * 32;
        out[dst..dst + 32].copy_from_slice(&plain[src..src + 32]);
    }
    out
}

/// Builds one valid Mode 2 Form 1 CD-ROM XA sector with sealed EDC/ECC.
fn mode2_form1_sector(fad: u32, payload: &[u8; 2048]) -> CdSector {
    let mut raw = [0u8; 2352];
    raw[..12].copy_from_slice(&mode2::SYNC);
    raw[12..15].copy_from_slice(&gdrom_msf(fad));
    raw[15] = mode2::MODE;
    // Duplicated Form 1 data subheader: file=0, channel=0, submode=0x08 (data, Form 1), coding=0.
    raw[16..24].copy_from_slice(&[0, 0, 0x08, 0, 0, 0, 0x08, 0]);
    raw[24..2072].copy_from_slice(payload);
    mode2::seal_form1(&mut raw);
    CdSector {
        raw,
        subcode: [0; 96],
    }
}

/// Writes an ISO-9660 both-endian 32-bit field (little-endian then big-endian).
fn put_both_u32(dst: &mut [u8], value: u32) {
    dst[0..4].copy_from_slice(&value.to_le_bytes());
    dst[4..8].copy_from_slice(&value.to_be_bytes());
}

/// Writes an ISO-9660 both-endian 16-bit field.
fn put_both_u16(dst: &mut [u8], value: u16) {
    dst[0..2].copy_from_slice(&value.to_le_bytes());
    dst[2..4].copy_from_slice(&value.to_be_bytes());
}

/// Builds one ISO-9660 directory record (even length).
fn iso_dir_record(lba: u32, size: u32, flags: u8, name: &[u8]) -> Vec<u8> {
    let raw_len = 33 + name.len();
    let padded_len = raw_len + (raw_len & 1);
    let mut rec = vec![0u8; padded_len];
    rec[0] = u8::try_from(padded_len).unwrap();
    put_both_u32(&mut rec[2..10], lba);
    put_both_u32(&mut rec[10..18], size);
    rec[25] = flags;
    put_both_u16(&mut rec[28..32], 1);
    rec[32] = u8::try_from(name.len()).unwrap();
    rec[33..33 + name.len()].copy_from_slice(name);
    rec
}

/// Builds the 16-sector (32 KiB) `IP.BIN` with standard header and SH-4 bootstrap.
fn build_ip_bin() -> Vec<u8> {
    let mut ip = vec![0u8; 16 * 2048];
    let header_fields: &[(usize, &[u8])] = &[
        (0x000, b"SEGA SEGAKATANA "),
        (0x010, b"SEGA ENTERPRISES"),
        (0x020, b"0000 CD-ROM1/1  "),
        (0x030, b"JUE     "),
        (0x038, b"0799A10 "),
        (0x040, b"T-00000   "),
        (0x04A, b"V1.000"),
        (0x050, b"20000101        "),
        (0x060, b"1ST_READ.BIN    "),
        (0x070, b"TOPEMU          "),
        (0x080, b"TOPEMU MIL-CD ACCEPTANCE        "),
    ];
    for &(offset, bytes) in header_fields {
        ip[offset..offset + bytes.len()].copy_from_slice(bytes);
    }
    // Bootstrap entry at IP.BIN + 0x3800 (loaded at 0x8C00_B800):
    // records IP_BOOTSTRAP_MARKER, sets R15, and jumps to 0x8C01_0000 (1ST_READ.BIN).
    let mut boot = Asm::new(&mut ip, 0x3800, 0x3900);
    boot.store32(
        RAM + u32::try_from(REC_IP_BOOT_MARK).unwrap(),
        IP_BOOTSTRAP_MARKER,
    )
    .load_u32(15, 0x8C0F_0000)
    .load_u32(0, 0x8C01_0000)
    .words(&[0x402B, NOP]); // jmp @r0; nop
    ip
}

/// Packs two 16-bit fields of a raster timing register.
const fn pair(high: u32, low: u32) -> u32 {
    (high << 16) | low
}

/// Packs `FB_R_SIZE`: modulus, lines minus one, and 32-bit words per line minus one.
const fn fb_size(modulus: u32, lines: u32, words: u32) -> u32 {
    (modulus << 20) | (lines << 10) | words
}

/// Builds the register/memory setup table embedded inside `1ST_READ.BIN`.
fn first_read_writes() -> Vec<(u32, u32)> {
    const PAIR_HBLANK: u32 = pair(126, 837);
    const PAIR_VBLANK: u32 = pair(36, 516);
    const PAIR_STARTY: u32 = pair(40, 40);
    const VGA_FB_SIZE: u32 = fb_size(1, 479, 319);
    let mut list = vec![
        // Record entry into 1ST_READ.BIN.
        (
            RAM + u32::try_from(REC_FIRST_READ_MARK).unwrap(),
            FIRST_READ_MARKER,
        ),
        // Configure Store Queue 0 for Holly TA parameter FIFO (0x1000_0000).
        (0xFF00_0038, 0x10),
        (0xFF00_003C, 0x10),
        // Release Holly renderer & TA reset and initialize Tile Accelerator.
        (CORE_REGS + reg::SOFTRESET, 0),
        (CORE_REGS + reg::TA_GLOB_TILE_CLIP, 1),
        (CORE_REGS + reg::TA_ALLOC_CTRL, 1),
        (CORE_REGS + reg::TA_ISP_BASE, PVR_PARAMS),
        (CORE_REGS + reg::TA_ISP_LIMIT, PVR_PARAMS + 0x1_0000),
        (CORE_REGS + reg::TA_OL_BASE, PVR_LISTS),
        (CORE_REGS + reg::TA_OL_LIMIT, PVR_LISTS + 0x1_0000),
        (CORE_REGS + reg::TA_NEXT_OPB_INIT, PVR_LISTS + 0x1000),
        (CORE_REGS + reg::TA_LIST_INIT, 1 << 31),
        // Configure renderer & RGB565 640x480 framebuffer output.
        (CORE_REGS + reg::PARAM_BASE, PVR_PARAMS),
        (CORE_REGS + reg::REGION_BASE, PVR_REGIONS),
        (CORE_REGS + reg::FPU_PARAM_CFG, 0),
        (CORE_REGS + reg::ISP_BACKGND_T, (1 << 24) | (0x1000 << 1)),
        (CORE_REGS + reg::ISP_BACKGND_D, 0),
        (CORE_REGS + reg::FB_W_CTRL, 1),
        (CORE_REGS + reg::FB_W_LINESTRIDE, 160),
        (CORE_REGS + reg::FB_W_SOF1, PVR_FRAME),
        (CORE_REGS + reg::FB_X_CLIP, 639 << 16),
        (CORE_REGS + reg::FB_Y_CLIP, 479 << 16),
        // Configure VGA 640x480 progressive video output.
        (CORE_REGS + reg::SPG_LOAD, 0x020C_0359),
        (CORE_REGS + reg::SPG_CONTROL, 0x100),
        (CORE_REGS + reg::SPG_HBLANK, PAIR_HBLANK),
        (CORE_REGS + reg::SPG_VBLANK, PAIR_VBLANK),
        (CORE_REGS + reg::VO_STARTX, 172),
        (CORE_REGS + reg::VO_STARTY, PAIR_STARTY),
        (CORE_REGS + reg::VO_CONTROL, 0x0016_0000),
        (CORE_REGS + reg::FB_R_SIZE, VGA_FB_SIZE),
        (CORE_REGS + reg::FB_R_SOF1, PVR_FRAME),
        (CORE_REGS + reg::VO_BORDER_COL, 0x0010_2030),
        (CORE_REGS + reg::FB_R_CTRL, 0x0080_0005),
    ];
    // Blue background plane in Texture32 (0xA500_0000 + PVR_PARAMS + 0x1000).
    let bg_base = 0xA500_0000 + PVR_PARAMS + 0x1000;
    let mut bg_words = vec![0u32, PVR_TSP_REPLACE, 0];
    for (pos_x, pos_y) in [(0.0_f32, 0.0_f32), (64.0, 0.0), (0.0, 64.0)] {
        bg_words.extend([pos_x, pos_y, 0.5_f32].map(f32::to_bits));
        bg_words.push(0x0000_00FF);
    }
    for (idx, &val) in bg_words.iter().enumerate() {
        list.push((bg_base + u32::try_from(idx * 4).unwrap(), val));
    }
    // Two-tile region array (tile 0 = blue background, tile 1 = orange triangle).
    let region_base = 0xA500_0000 + PVR_REGIONS;
    let regions = [
        0u32,
        PVR_LISTS,
        PVR_NO_LIST,
        PVR_NO_LIST,
        PVR_NO_LIST,
        (1 << 31) | (1 << 2),
        PVR_LISTS + 32,
        PVR_NO_LIST,
        PVR_NO_LIST,
        PVR_NO_LIST,
    ];
    for (idx, &val) in regions.iter().enumerate() {
        list.push((region_base + u32::try_from(idx * 4).unwrap(), val));
    }
    // Looping 4-sample PCM16 square wave in AICA Sound RAM + Slot 0 config (key-on later).
    list.extend_from_slice(&[
        (0xA080_0000, 0x4000_4000),
        (0xA080_0004, 0xC000_C000),
        (0xA080_0008, 0x4000_4000),
        (0xA070_2800, 0x000F),
        (0xA070_0008, 0),
        (0xA070_000C, 4),
        (0xA070_0010, 31),
        (0xA070_0014, (0x0F << 10) | (0x1F << 5) | 0x1F),
        (0xA070_0018, 0x0E << 11),
        (0xA070_0024, 0x0F00),
        // Bypass low-pass filter so raw PCM square wave plays at full volume.
        (0xA070_0028, 0x0020),
    ]);
    list
}

/// Builds the 2048-byte unscrambled SH-4 `1ST_READ.BIN` homebrew payload.
fn build_first_read_bin() -> [u8; FIRST_READ_LEN] {
    let mut bin = [0u8; FIRST_READ_LEN];
    // 5 x 32-byte TA parameter units at offset 0x200 (0x8C01_0200).
    let corner = |control: u32, pos_x: f32, pos_y: f32| -> [u32; 8] {
        let [bx, by, bz] = [pos_x, pos_y, 0.5_f32].map(f32::to_bits);
        [control, bx, by, bz, 0, 0, 0x00FF_8000, 0]
    };
    let ta_units = [
        [0x8080_0000, PVR_ISP_ALWAYS, PVR_TSP_REPLACE, 0, 0, 0, 0, 0],
        corner(0xE000_0000, 32.0, 0.0),
        corner(0xE000_0000, 128.0, 0.0),
        corner(0xF000_0000, 32.0, 96.0),
        [0; 8],
    ];
    let mut cursor = 0x200;
    for unit in ta_units {
        for word_val in unit {
            bin[cursor..cursor + 4].copy_from_slice(&word_val.to_le_bytes());
            cursor += 4;
        }
    }
    // (addr, val) setup table at offset 0x300 (0x8C01_0300), terminated by 0.
    let writes = first_read_writes();
    let mut tbl = 0x300;
    for (address, val) in writes {
        bin[tbl..tbl + 4].copy_from_slice(&address.to_le_bytes());
        bin[tbl + 4..tbl + 8].copy_from_slice(&val.to_le_bytes());
        tbl += 8;
    }
    assert!(
        tbl + 4 <= FIRST_READ_LEN,
        "setup table overran 1ST_READ.BIN"
    );
    bin[tbl..tbl + 4].copy_from_slice(&0u32.to_le_bytes());

    // Code at 0x000..0x0FF, literal pool at 0x100..0x1FF.
    let mut code = Asm::new(&mut bin, 0x000, 0x100);
    // Apply all (addr, val) pairs from 0x8C01_0300.
    code.load_u32(2, 0x8C01_0300);
    let tbl_loop = code.label();
    code.emit(0x6126) // mov.l @r2+, r1 (addr)
        .emit(0x2118); // tst r1, r1
    let tbl_done = code.bt_fwd();
    code.emit(0x6026) // mov.l @r2+, r0 (val)
        .emit(0x2102) // mov.l r0, @r1
        .bra(tbl_loop)
        .emit(NOP);
    code.patch_cond(tbl_done);

    // Stream 5 x 32-byte TA blocks via Store Queue 0 (0xE000_0000 -> 0x1000_0000).
    code.load_u32(2, 0x8C01_0200)
        .load_u32(6, 0xE000_0000)
        .mov_imm(4, 5);
    let blk_loop = code.label();
    code.emit(0x6363) // mov r6, r3
        .mov_imm(5, 8);
    let wrd_loop = code.label();
    code.emit(0x6026) // mov.l @r2+, r0
        .emit(0x2302) // mov.l r0, @r3
        .add_imm(3, 4)
        .emit(0x4510) // dt r5
        .bf(wrd_loop)
        .emit(0x0683) // pref @r6
        .emit(0x4410) // dt r4
        .bf(blk_loop);

    // Trigger STARTRENDER, record render marker, key-on AICA slot 0, and sleep.
    code.store32(CORE_REGS + reg::STARTRENDER, 1)
        .store32(RAM + u32::try_from(REC_RENDER_MARK).unwrap(), RENDER_MARKER)
        .store32(0xA070_0000, (1 << 15) | (1 << 14) | (1 << 9))
        .store32(SB_IML6_NRM, 0)
        .store32(SB_IML6_EXT, 0);
    let halt_loop = code.label();
    code.emit(SLEEP).bra(halt_loop).emit(NOP);
    bin
}

/// Builds a valid ISO-9660 Primary Volume Descriptor for Session 2.
fn build_pvd(root_lba: u32, root_size: u32) -> [u8; 2048] {
    let mut pvd = [0u8; 2048];
    pvd[0] = 1;
    pvd[1..6].copy_from_slice(b"CD001");
    pvd[6] = 1;
    pvd[8..24].copy_from_slice(b"SEGA DREAMCAST  ");
    pvd[40..56].copy_from_slice(b"TOPEMU_MILCD    ");
    put_both_u32(&mut pvd[80..88], SESSION2_LBA + DATA_SECTORS);
    put_both_u16(&mut pvd[120..124], 1);
    put_both_u16(&mut pvd[124..128], 1);
    put_both_u16(&mut pvd[128..132], 2048);
    let root_rec = iso_dir_record(root_lba, root_size, 0x02, &[0]);
    pvd[156..156 + root_rec.len()].copy_from_slice(&root_rec);
    pvd
}

/// Builds the Session 2 ISO-9660 Root Directory containing `1ST_READ.BIN;1`.
fn build_root_dir(root_lba: u32, first_read_lba: u32) -> [u8; 2048] {
    let mut dir = [0u8; 2048];
    let mut offset = 0usize;
    for rec in [
        iso_dir_record(root_lba, 2048, 0x02, &[0]),
        iso_dir_record(root_lba, 2048, 0x02, &[1]),
        iso_dir_record(
            first_read_lba,
            u32::try_from(FIRST_READ_LEN).unwrap(),
            0x00,
            b"1ST_READ.BIN;1",
        ),
    ] {
        dir[offset..offset + rec.len()].copy_from_slice(&rec);
        offset += rec.len();
    }
    dir
}

fn track_extent(start: u32, index_one: u32, end: u32) -> CdTrackExtent {
    CdTrackExtent {
        start,
        stored_start: index_one,
        index_one,
        program_end: end,
        raw_program_end: end,
        end,
        indices: vec![
            CdIndex {
                number: 0,
                absolute: start,
            },
            CdIndex {
                number: 1,
                absolute: index_one,
            },
        ]
        .into_boxed_slice(),
        stored_pregap: CdRawStatus::Synthesized,
        virtual_pregap: CdRawStatus::Synthesized,
    }
}

/// Builds the multisession CD-ROM XA layout with a gap between sessions.
fn build_mil_cd_layout() -> (Arc<CdLayout>, Box<[CdTrack]>) {
    let density = DensityMap::new(
        vec![
            DensityArea {
                start: 0,
                end: SESSION1_END,
                density: Density::Single,
            },
            DensityArea {
                start: SESSION2_START,
                end: SESSION2_END,
                density: Density::Single,
            },
        ]
        .into_boxed_slice(),
    )
    .expect("density map");
    let layout = CdLayout::with_density(
        vec![
            CdSession {
                first_track: 1,
                last_track: 1,
                start: 0,
                lead_out: SESSION1_END,
            },
            CdSession {
                first_track: 2,
                last_track: 2,
                start: SESSION2_START,
                lead_out: SESSION2_END,
            },
        ]
        .into_boxed_slice(),
        vec![
            track_extent(0, 150, SESSION1_END),
            track_extent(SESSION2_START, SESSION2_FAD, SESSION2_END),
        ]
        .into_boxed_slice(),
        density,
    )
    .expect("MIL-CD layout");
    let tracks = vec![
        CdTrack {
            start: 0,
            index_one: 150,
            data: false,
        },
        CdTrack {
            start: SESSION2_START,
            index_one: SESSION2_FAD,
            data: true,
        },
    ]
    .into_boxed_slice();
    (Arc::new(layout), tracks)
}

/// Builds the complete clean-room synthetic multisession MIL-CD `CdMedia`.
fn build_mil_cd(plain_first_read: &[u8; FIRST_READ_LEN]) -> CdMedia {
    let ip_bin = build_ip_bin();
    let root_lba = SESSION2_LBA + ROOT_DIR_OFFSET;
    let first_read_lba = SESSION2_LBA + FIRST_READ_OFFSET;
    let pvd = build_pvd(root_lba, 2048);
    let mut term = [0u8; 2048];
    term[0] = 0xFF;
    term[1..7].copy_from_slice(b"CD001\x01");
    let root_dir = build_root_dir(root_lba, first_read_lba);
    let scrambled = scramble_mil_cd(plain_first_read);

    // Session 1: 450 frames (0..150 pregap, 150..450 audio track 1).
    let mut sectors = Vec::with_capacity(
        usize::try_from(SESSION1_END + (SESSION2_END - SESSION2_START)).unwrap(),
    );
    for _ in 0..SESSION1_END {
        sectors.push(CdSector {
            raw: [0; 2352],
            subcode: [0; 96],
        });
    }
    // Session 2 pregap (11_700..11_850) + Mode 2 Form 1 data sectors (11_850..11_874).
    let zero_payload = [0u8; 2048];
    for fad in SESSION2_START..SESSION2_FAD {
        sectors.push(mode2_form1_sector(fad, &zero_payload));
    }
    for rel in 0..DATA_SECTORS {
        let fad = SESSION2_FAD + rel;
        let payload: &[u8; 2048] = match rel {
            0..16 => {
                let start = usize::try_from(rel).unwrap() * 2048;
                ip_bin[start..start + 2048].try_into().unwrap()
            }
            PVD_OFFSET => &pvd,
            TERM_OFFSET => &term,
            ROOT_DIR_OFFSET => &root_dir,
            FIRST_READ_OFFSET => &scrambled,
            _ => &zero_payload,
        };
        sectors.push(mode2_form1_sector(fad, payload));
    }

    let (layout, tracks) = build_mil_cd_layout();
    CdMedia::with_layout(tracks, layout)
        .expect("MIL-CD media")
        .with_sectors(sectors.into_boxed_slice())
        .expect("MIL-CD sectors")
        .with_lead_in(LeadIn {
            disc_type: Some(DiscType::Xa),
            wobble: None,
        })
}

/// Emits the RAM-resident IRQ handler (copied to `0xAC00_0600`, `VBR + 0x600`).
fn emit_irq_handler(rom: &mut [u8]) {
    let mut irq = Asm::new(rom, 0x1000, 0x1100);
    // Stop TMU0, clear TCR0.UNF, clear SB_ISTNRM G1_DMA_DONE, mask SB_IML6EXT.
    irq.store8(0xFFD8_0004, 0)
        .store16(0xFFD8_0010, 0x20)
        .store32(SB_NRM, 1 << normal::G1_DMA_DONE)
        .store32(SB_IML6_EXT, 0)
        .words(&[0x002B, NOP]); // rte; nop
}

/// Emits the RAM-resident `dma_read_sectors(r4=fad, r5=count, r6=phys_dst)`
/// template at `0x1200` (copied to `0xAC00_0800`, pool at `0xAC00_0A00`).
fn emit_dma_helper(rom: &mut [u8]) {
    let mut dma = Asm::new(rom, 0x1200, 0x1400);
    // Features = 1 (DMA), Command = 0xA0 (Packet).
    dma.store8(DRIVE + 0x84, 1)
        .store8(DRIVE + 0x9C, 0xA0)
        .load_u32(2, DRIVE + 0x18);
    let wait_req = dma.label();
    dma.words(&[0x6020, 0xC988, 0x8808]).bf(wait_req);

    // Write 6 halfwords of Read(0x30, Mode 2 Form 1 DATA = 0x28, r4=FAD, r5=sectors).
    dma.load_u32(2, DRIVE + 0x80)
        .load_u32(0, 0x2830)
        .emit(0x2201); // word 0: [0x30, 0x28]
    // word 1: [f2, f1] = ((r4 >> 16) & 0xFF) | ((r4 & 0xFF00))
    dma.words(&[
        0x6043, // mov r4, r0
        0x4029, // shlr16 r0 (f2)
        0x600C, // extu.b r0, r0
        0x6343, // mov r4, r3
        0x4319, // shlr8 r3 (f1 in low byte)
        0x633C, // extu.b r3, r3
        0x4318, // shll8 r3 (f1 << 8)
        0x203B, // or r3, r0
        0x2201, // mov.w r0, @r2 (word 1)
        0x6043, // mov r4, r0
        0x600C, // extu.b r0, r0 (f0)
        0x2201, // mov.w r0, @r2 (word 2)
    ])
    .mov_imm(0, 0)
    .words(&[0x2201, 0x2201]) // words 3 & 4 = 0
    .emit(0x2251); // mov.w r5, @r2 (word 5 = [sectors, 0])

    // Program G1 DMA into Main RAM and sleep until SB_GDST clears.
    dma.store32(SB_NRM, 1 << normal::G1_DMA_DONE)
        .store32(SB_IML6_NRM, 1 << normal::G1_DMA_DONE)
        .store32(SB_IML6_EXT, 0)
        .store32(G1_DMA + 0xB8, 0x8843_007F) // SB_GDAPRO
        .load_u32(1, G1_DMA + 0x04)
        .emit(0x2162) // SB_GDSTAR = r6
        .words(&[0x6053, 0x4018, 0x4008, 0x4000]) // r0 = r5 << 11 (sectors * 2048)
        .load_u32(1, G1_DMA + 0x08)
        .emit(0x2102) // SB_GDLEN = r0
        .store32(G1_DMA + 0x0C, 1) // SB_GDDIR = drive -> RAM
        .store32(G1_DMA + 0x14, 1) // SB_GDEN = 1
        .store32(G1_DMA + 0x18, 1) // SB_GDST = 1
        .load_u32(2, G1_DMA + 0x18);
    let wait_dma = dma.label();
    dma.words(&[0x6022, 0x2008]); // mov.l @r2, r0; tst r0, r0
    let dma_done = dma.bt_fwd();
    dma.emit(SLEEP).bra(wait_dma).emit(NOP);
    dma.patch_cond(dma_done);

    // Wait for GD-ROM final status interrupt and acknowledge StatusCommand.
    dma.store32(SB_IML6_NRM, 0)
        .store32(SB_IML6_EXT, 1)
        .emit(SLEEP)
        .load_u32(2, DRIVE + 0x9C)
        .words(&[0x6020, 0x000B, NOP]); // mov.b @r2, r0; rts; nop
}

/// Emits `pio_packet(r4=packet_ptr, r5=dst_buf)` at `0x0400` (pool `0x0600`).
fn emit_pio_helper(rom: &mut [u8]) {
    let mut pio = Asm::new(rom, 0x0400, 0x0600);
    pio.store8(DRIVE + 0x84, 0) // Features = PIO
        .store8(DRIVE + 0x90, 0) // ByteCountLow = 0 (unlimited)
        .store8(DRIVE + 0x94, 0) // ByteCountHigh = 0
        .store8(DRIVE + 0x9C, 0xA0) // ATA Packet
        .load_u32(2, DRIVE + 0x18);
    let wait_req = pio.label();
    pio.words(&[0x6020, 0xC988, 0x8808]).bf(wait_req);

    // Write 6 packet words.
    pio.load_u32(2, DRIVE + 0x80).mov_imm(3, 6);
    let send_loop = pio.label();
    pio.words(&[0x6045, 0x2201, 0x4310]).bf(send_loop);

    // Sleep for drive IRQ, read StatusCommand, drain DRQ block if present.
    let phase_loop = pio.label();
    pio.store32(SB_IML6_EXT, 1)
        .emit(SLEEP)
        .load_u32(2, DRIVE + 0x9C)
        .words(&[0x6020, 0xC808]); // mov.b @r2, r0; tst #8, r0
    let done = pio.bt_fwd();

    // r6 = ByteCount / 2.
    pio.load_u32(2, DRIVE + 0x90)
        .words(&[0x6620, 0x666C]) // mov.b @r2, r6; extu.b r6, r6
        .load_u32(2, DRIVE + 0x94)
        .words(&[0x6720, 0x677C, 0x4718, 0x267B, 0x4601]) // hi<<8 | lo, >>1
        .load_u32(2, DRIVE + 0x80);
    let read_loop = pio.label();
    pio.words(&[0x6021, 0x2501]) // mov.w @r2, r0; mov.w r0, @r5
        .add_imm(5, 2)
        .emit(0x4610) // dt r6
        .bf(read_loop)
        .bra(phase_loop)
        .emit(NOP);

    pio.patch_cond(done);
    pio.words(&[0x000B, NOP]); // rts; nop
}

/// Emits the SH-4 MIL-CD 32-byte-slice descrambler at `0x0800` (pool `0x0A00`).
/// Unscrambles `0xAC02_0000` (2048 bytes) into `0xAC01_0000`.
fn emit_descrambler(rom: &mut [u8]) {
    let mut dsc = Asm::new(rom, 0x0800, 0x0A00);
    // Init idx[0..64] at 0xAC00_4000.
    dsc.load_u32(1, RAM + 0x4000).mov_imm(0, 0).mov_imm(2, 64);
    let init_loop = dsc.label();
    dsc.emit(0x2102) // mov.l r0, @r1
        .add_imm(1, 4)
        .add_imm(0, 1)
        .emit(0x4210) // dt r2
        .bf(init_loop);

    // Fisher-Yates shuffle for i = 63 down to 1.
    dsc.load_u32(1, RAM + 0x4000)
        .load_u32(4, 0x0800) // seed = 2048
        .load_u32(5, 2109)
        .load_u32(6, 9273)
        .load_u32(7, 0x7FFF)
        .load_u32(8, 0xC000)
        .mov_imm(9, 63);
    let shuf_loop = dsc.label();
    dsc.words(&[
        0x245E, // mulu.w r5, r4
        0x041A, // sts macl, r4
        0x346C, // add r6, r4
        0x2479, // and r7, r4
        0x6043, // mov r4, r0
        0x308C, // add r8, r0
        0x600D, // extu.w r0, r0
        0x209E, // mulu.w r9, r0
        0x001A, // sts macl, r0
        0x4029, // shlr16 r0 (x)
        0x4008, // shll2 r0 (x * 4)
        0x6293, // mov r9, r2
        0x4208, // shll2 r2 (i * 4)
        0x321C, // add r1, r2 (&idx[i])
        0x031E, // mov.l @(r0, r1), r3 (idx[x])
        0x6A22, // mov.l @r2, r10 (idx[i])
        0x01A6, // mov.l r10, @(r0, r1)
        0x2232, // mov.l r3, @r2
        0x4910, // dt r9
    ])
    .bf(shuf_loop);

    // Copy 64 x 32-byte slices from 0xAC02_0000 to 0xAC01_0000 + idx[k]*32.
    dsc.load_u32(1, RAM + 0x4000)
        .load_u32(2, RAM + 0x2_0000)
        .load_u32(3, RAM + 0x1_0000)
        .mov_imm(4, 64);
    let slice_loop = dsc.label();
    dsc.words(&[
        0x6516, // mov.l @r1+, r5 (slice_idx)
        0x4508, // shll2 r5
        0x4508, // shll2 r5
        0x4500, // shll r5 (* 32)
        0x353C, // add r3, r5 (dst)
    ])
    .mov_imm(6, 8);
    let copy_loop = dsc.label();
    dsc.emit(0x6026) // mov.l @r2+, r0
        .emit(0x2502) // mov.l r0, @r5
        .add_imm(5, 4)
        .emit(0x4610) // dt r6
        .bf(copy_loop)
        .emit(0x4410) // dt r4
        .bf(slice_loop)
        .words(&[0x000B, NOP]); // rts; nop
}

/// Emits helper `read_le32_unaligned(r2=ptr) -> r0` at `0x0C00` (clobbers r1).
fn emit_unaligned_u32(rom: &mut [u8]) {
    let mut sub = Asm::new(rom, 0x0C00, 0x0C40);
    sub.words(&[
        0x6025, // mov.w @r2+, r0 (low half)
        0x600D, // extu.w r0, r0
        0x6121, // mov.w @r2, r1 (high half)
        0x611D, // extu.w r1, r1
        0x4128, // shll16 r1
        0x201B, // or r1, r0
        0x000B, // rts
        NOP,
    ]);
}

/// Emits the Session 2 DMA loading, ISO-9660 lookup, descramble, and jump tail.
fn emit_boot_session2_load(main: &mut Asm<'_>) {
    // 6. Read IP.BIN (16 sectors from session2_fad -> 0x0C00_8000) via G1 DMA.
    main.emit(0x6483) // mov r8, r4
        .mov_imm(5, 16)
        .load_u32(6, 0x0C00_8000)
        .words(&[0x4C0B, NOP]); // jsr @r12; nop

    // 7. Read ISO-9660 PVD (session2_fad + 16 -> 0x0C00_7000) via G1 DMA.
    main.emit(0x6483) // mov r8, r4
        .add_imm(4, 16)
        .mov_imm(5, 1)
        .load_u32(6, 0x0C00_7000)
        .words(&[0x4C0B, NOP]);

    // 8. Parse root directory LBA at PVD + 0x9E, add 150 -> root_fad, DMA to 0x0C00_7800.
    main.load_u32(2, RAM + 0x709E)
        .words(&[0x4D0B, NOP]) // jsr @r13 (r0 = root_lba)
        .load_u32(1, 150)
        .words(&[0x301C, 0x6403]) // add r1, r0; mov r0, r4
        .mov_imm(5, 1)
        .load_u32(6, 0x0C00_7800)
        .words(&[0x4C0B, NOP]);

    // 9. Walk ISO-9660 root directory past '.' and '..' to 1ST_READ.BIN;1.
    main.load_u32(9, RAM + 0x7800)
        .words(&[
            0x6090, 0x600C, 0x390C, // skip '.'
            0x6090, 0x600C, 0x390C, // skip '..'
            0x6293, // mov r9, r2
        ])
        .add_imm(2, 2)
        .words(&[0x4D0B, NOP]) // r0 = boot_lba
        .emit(0x6A03) // r10 = boot_lba
        .load_u32(1, RAM + u32::try_from(REC_ISO_LBA).unwrap())
        .emit(0x21A2)
        .emit(0x6293)
        .add_imm(2, 10)
        .words(&[0x4D0B, NOP]) // r0 = boot_size
        .load_u32(1, RAM + u32::try_from(REC_ISO_SIZE).unwrap())
        .emit(0x2102);

    // Read scrambled 1ST_READ.BIN (1 sector from boot_lba + 150 -> 0x0C02_0000).
    main.load_u32(1, 150)
        .words(&[0x64A3, 0x341C]) // r4 = boot_lba + 150
        .mov_imm(5, 1)
        .load_u32(6, 0x0C02_0000)
        .words(&[0x4C0B, NOP]);

    // 10. Record IP.BIN magic word ("SEGA"), descramble 1ST_READ.BIN -> 0xAC01_0000,
    //     and jump to IP.BIN bootstrap at 0x8C00_B800.
    main.load_u32(1, RAM + 0x8000)
        .emit(0x6012) // mov.l @r1, r0
        .load_u32(1, RAM + u32::try_from(REC_IP_MAGIC).unwrap())
        .emit(0x2102)
        .load_u32(14, 0xA000_0800) // descramble
        .words(&[0x4E0B, NOP])
        .load_u32(0, 0x8C00_B800)
        .words(&[0x402B, NOP]); // jmp @r0; nop
}

/// Emits the MIL-CD discovery packets and Session 2 FAD extraction.
fn emit_boot_discovery(main: &mut Asm<'_>) {
    // 5. Run MIL-CD discovery packets: TestUnit x2, CheckStart, CheckResult,
    //    RequestSession(0), RequestSession(2), GetToc(0).
    main.load_u32(11, 0xA000_0400) // pio_packet
        .load_u32(12, RAM + 0x0800) // dma_read_sectors
        .load_u32(13, 0xA000_0C00); // read_le32_unaligned
    for (pkt, dst) in [
        (0xA000_1600, RAM + 0x1000),
        (0xA000_1600, RAM + 0x1000),
        (0xA000_1610, RAM + 0x1000),
        (0xA000_1620, RAM + 0x1000),
        (0xA000_1630, RAM + 0x1800),
        (0xA000_1640, RAM + 0x1810),
        (0xA000_1650, RAM + u32::try_from(TOC_BUFFER).unwrap()),
    ] {
        main.load_u32(4, pkt).load_u32(5, dst).words(&[0x4B0B, NOP]); // jsr @r11; nop
    }

    // Extract disc-check byte reply[reply[1] - 1] from 0xAC00_1000.
    main.load_u32(1, RAM + 0x1000)
        .words(&[0x8411, 0x600C]) // mov.b @(1, r1), r0; extu.b r0, r0
        .add_imm(0, -1)
        .words(&[0x001C, 0x600C]) // mov.b @(r0, r1), r0; extu.b r0, r0
        .load_u32(1, RAM + u32::try_from(REC_CHECK_BYTE).unwrap())
        .emit(0x2102);

    // Record session count (0xAC00_1802) and session-2 first track (0xAC00_1812).
    main.load_u32(1, RAM + 0x1800)
        .words(&[0x8412, 0x600C]) // mov.b @(2, r1), r0; extu.b r0, r0
        .load_u32(2, RAM + u32::try_from(REC_SESSION_CNT).unwrap())
        .emit(0x2202)
        .load_u32(1, RAM + 0x1810)
        .words(&[0x8412, 0x600C]) // session 2 first track
        .load_u32(2, RAM + u32::try_from(REC_SESSION2_TRK).unwrap())
        .emit(0x2202);

    // Extract 24-bit big-endian session-2 start FAD into r8 and record it.
    main.words(&[
        0x8413, 0x600C, 0x4028, // b[3] << 16
        0x6803, // r8 = b[3] << 16
        0x8414, 0x600C, 0x4018, // b[4] << 8
        0x280B, // r8 |= b[4] << 8
        0x8415, 0x600C, // b[5]
        0x280B, // r8 |= b[5]
    ])
    .load_u32(2, RAM + u32::try_from(REC_SESSION2_FAD).unwrap())
    .emit(0x2282);
}

/// Builds the 2 MiB synthetic MIL-CD boot ROM.
fn build_boot_rom() -> Box<[u8]> {
    let mut rom = vec![0u8; 0x20_0000];
    emit_pio_helper(&mut rom);
    emit_descrambler(&mut rom);
    emit_unaligned_u32(&mut rom);
    emit_irq_handler(&mut rom);
    emit_dma_helper(&mut rom);

    // Static 12-byte packet templates at 0x1600.
    let packets: &[(usize, [u8; 12])] = &[
        (0x1600, [0; 12]),
        (0x1610, [0x70, 0x1F, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]),
        (0x1620, [0x71, 0x1F, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]),
        (0x1630, [0x15, 0, 0, 0, 6, 0, 0, 0, 0, 0, 0, 0]),
        (0x1640, [0x15, 0, 2, 0, 6, 0, 0, 0, 0, 0, 0, 0]),
        (0x1650, [0x14, 0, 0, 0x01, 0x98, 0, 0, 0, 0, 0, 0, 0]),
    ];
    for &(offset, bytes) in packets {
        rom[offset..offset + 12].copy_from_slice(&bytes);
    }

    // Main boot entry at 0x0000 (pool at 0x0220).
    let mut main = Asm::new(&mut rom, 0x0000, 0x0220);
    // 1. Copy RAM-resident IRQ handler + G1 DMA helper (0x1000..0x1600 -> 0xAC00_0600).
    main.load_u32(2, 0xA000_1000)
        .load_u32(3, RAM + 0x0600)
        .load_u32(4, 0x600 / 4);
    let copy_ram = main.label();
    main.emit(0x6026) // mov.l @r2+, r0
        .emit(0x2302) // mov.l r0, @r3
        .add_imm(3, 4)
        .emit(0x4410) // dt r4
        .bf(copy_ram);

    // 2. VBR = 0xAC00_0000, SR = MD | BL (RB=0, IMASK=0: SLEEP wakes on IRQ).
    main.load_u32(0, RAM)
        .emit(0x402E) // ldc r0, vbr
        .load_u32(0, 0x5000_0000)
        .emit(0x400E); // ldc r0, sr

    // 3. Wait ~1.06 s for GD-ROM cold spin-up using TMU0 + SLEEP.
    main.store32(0xFFD8_000C, 13_200_000)
        .store32(0xFFD8_0008, 13_200_000)
        .store16(0xFFD8_0010, 0x20)
        .store16(0xFFD0_0004, 0xF000)
        .store8(0xFFD8_0004, 1)
        .emit(SLEEP);

    // 4. Record SectorNumber (0x21 = CD-ROM XA / Pause).
    main.load_u32(1, DRIVE + 0x8C)
        .words(&[0x6010, 0x600C]) // mov.b @r1, r0; extu.b r0, r0
        .load_u32(1, RAM + u32::try_from(REC_SECTOR_NUM).unwrap())
        .emit(0x2102);

    emit_boot_discovery(&mut main);
    emit_boot_session2_load(&mut main);
    rom.into_boxed_slice()
}

fn mil_cd_setup(boot: Box<[u8]>, disc: CdMedia) -> Setup {
    Setup {
        profile: ConsoleProfile::default(),
        boot,
        flash: None,
        discs: DiscSet::new(vec![disc].into()).unwrap(),
        date: CivilTime::new(1_000_000_000).unwrap(),
        power: EMPTY,
    }
}

fn state_hash(system: &mut System<Dc>) -> StateHash {
    let (mut scratch, mut cache) = system.hash_tools();
    system.state_hash(&mut scratch, &mut cache).unwrap()
}

fn run_to(system: &mut System<Dc>, tick: u64, sink: &mut impl FrameSink) {
    let mut recovery = system.slot();
    let target = Time::dc(tick);
    let outcome = system.run_dc_with_output(&mut Play, target, &mut recovery, sink);
    assert_eq!(outcome, RunOutcome::Reached(target));
}

fn next_field(system: &mut System<Dc>, check: impl FnOnce(&Field<'_>)) {
    let mut lines = vec![SourceLine::default(); 1_100];
    let mut spans = vec![SourceSpan::default(); 10_000];
    let mut codes = vec![PixelCode(0); 900_000];
    let mut writer = FieldWriter::new(&mut lines, &mut spans, &mut codes);
    let mut recovery = system.slot();
    let before = system.dc_fields_completed();
    while system.dc_fields_completed() == before {
        let target = system.dc_field_candidate().unwrap();
        let outcome = system.run_dc_with_output(&mut Play, target, &mut recovery, &mut writer);
        assert_eq!(outcome, RunOutcome::Reached(target));
    }
    check(&system.dc_finish_field(writer).unwrap());
}

fn line_pixels<'a>(field: &'a Field<'_>, line: usize) -> &'a [PixelCode] {
    let entry = &field.lines[line];
    let first_span = entry.first_span as usize;
    let span = &field.spans[first_span + 1];
    let start = span.first as usize;
    &field.codes[start..start + usize::from(span.count)]
}

fn fb_pixel_565(machine: &Machine, col: u32, row: u32) -> u16 {
    let offset = PVR_FRAME + row * 1280 + col * 2;
    u16::from_le_bytes(vram::read::<2>(
        machine.texture_memory(),
        Path::Narrow,
        offset,
    ))
}

#[derive(Default)]
struct AudioSink {
    frames: Vec<[i16; 2]>,
}

impl FrameSink for AudioSink {
    fn span(&mut self, _: Span, _: &[PixelCode]) {}

    fn pcm(&mut self, batch: PcmBatch<'_>) {
        self.frames.extend_from_slice(batch.frames);
    }
}

/// Minimal `top-gdrom` packet driver for direct MIL-CD drive verification.
struct DriveRig {
    drive: GdRom,
    media: CdMedia,
}

impl DriveRig {
    fn ready(media: CdMedia) -> Self {
        let mut drive = GdRom::new(Identity::RETAIL, Some(&media));
        drive.elapse(Some(&media)).unwrap();
        drive.settle(Some(&media));
        let mut rig = Self { drive, media };
        assert_eq!(rig.packet(&[0]).1, Sense::LID_CLOSED.key);
        assert_eq!(rig.packet(&[0]).1, 0);
        rig
    }

    fn packet(&mut self, start: &[u8]) -> (Vec<u8>, u8) {
        let mut pkt = [0u8; 12];
        pkt[..start.len()].copy_from_slice(start);
        self.drive.write(Register::ErrorFeatures, 0);
        self.drive.write(Register::ByteCountLow, 0);
        self.drive.write(Register::ByteCountHigh, 0);
        self.drive.write(Register::StatusCommand, 0xA0);
        self.drive.elapse(Some(&self.media)).unwrap();
        for pair in pkt.chunks_exact(2) {
            self.drive
                .write(Register::Data, u16::from_le_bytes([pair[0], pair[1]]));
        }
        let mut out = Vec::new();
        loop {
            while self.drive.wait().is_some() {
                self.drive.elapse(Some(&self.media)).unwrap();
            }
            let status = self.drive.read(Register::StatusCommand);
            if status & 0x08 == 0 {
                let err = self.drive.read(Register::ErrorFeatures);
                return (out, u8::try_from(err >> 4).unwrap());
            }
            let count = self.drive.read(Register::ByteCountLow)
                | (self.drive.read(Register::ByteCountHigh) << 8);
            for step in 0..count.div_ceil(2) {
                let bytes = self.drive.read(Register::Data).to_le_bytes();
                out.extend_from_slice(&bytes[..usize::from((count - step * 2).min(2))]);
            }
        }
    }

    fn sense(&mut self) -> Sense {
        let (block, key) = self.packet(&[0x13, 0, 0, 0, 10]);
        assert_eq!((key, block.len()), (0, 10));
        Sense {
            key: block[2],
            code: block[8],
            qualifier: block[9],
        }
    }
}

#[test]
fn mil_cd_gdrom_reports_xa_multisession_toc_sessions_and_mode2_reads() {
    let plain = build_first_read_bin();
    let media = build_mil_cd(&plain);
    assert_eq!(media.media_kind(), MediaKind::Cd);
    // Session 2 Mode 2 Form 1 sectors carry valid EDC/ECC.
    let ip_sector = media.sector(SESSION2_FAD).unwrap();
    assert_eq!(
        mode2::format(&ip_sector.raw),
        mode2::SectorFormat::Mode2Form1
    );
    assert_eq!(
        mode2::check_edc(&ip_sector.raw, mode2::Form::One),
        mode2::EdcCheck::Match
    );
    assert!(
        media.sector(SESSION1_END + 10).is_none(),
        "gap is unrecorded"
    );

    let mut rig = DriveRig::ready(media);
    // Format 2 = CD-ROM XA (MIL-CD), Status 1 = Pause.
    assert_eq!(rig.drive.disc_format(), DiscFormat::CdRomXa);
    assert_eq!(rig.drive.read(Register::SectorNumber), 0x21);

    // Disc check (0x70 / 0x71) accepts MIL-CD (CD-ROM XA).
    assert_eq!(rig.packet(&[0x70, 0x1F]).1, 0);
    let (check, key) = rig.packet(&[0x71, 0x1F]);
    assert_eq!((key, check.len()), (0, 1012));
    assert_eq!(check[usize::from(check[1]) - 1], 0x1F);
    assert_eq!(rig.drive.read(Register::SectorNumber), 0x21);

    // Multisession RequestSession (0x15): 2 sessions, Session 1 @ 150, Session 2 @ 11_850.
    let [_, lo2, lo1, lo0] = SESSION2_END.to_be_bytes();
    let [_, s2_hi, s2_mid, s2_lo] = SESSION2_FAD.to_be_bytes();
    assert_eq!(
        rig.packet(&[0x15, 0, 0, 0, 6]),
        (vec![1, 0, 2, lo2, lo1, lo0], 0)
    );
    assert_eq!(
        rig.packet(&[0x15, 0, 1, 0, 6]),
        (vec![1, 0, 1, 0, 0, 150], 0)
    );
    assert_eq!(
        rig.packet(&[0x15, 0, 2, 0, 6]),
        (vec![1, 0, 2, s2_hi, s2_mid, s2_lo], 0)
    );
    assert_eq!(
        rig.packet(&[0x15, 0, 3, 0, 6]).1,
        Sense::INVALID_PARAMETER.key
    );
    assert_eq!(rig.sense(), Sense::INVALID_PARAMETER);

    // Single-density TOC reports tracks 1 (audio) and 2 (data); high-density is refused.
    let (toc, toc_key) = rig.packet(&[0x14, 0, 0, 0x01, 0x98]);
    assert_eq!((toc_key, toc.len()), (0, 408));
    assert_eq!(toc[0..8], [0x01, 0, 0, 150, 0x41, s2_hi, s2_mid, s2_lo]);
    assert_eq!(
        toc[396..408],
        [0x01, 1, 0, 0, 0x41, 2, 0, 0, 0x41, lo2, lo1, lo0]
    );
    assert_eq!(
        rig.packet(&[0x14, 1, 0, 0x01, 0x98]).1,
        Sense::WRONG_MEDIA.key
    );
    assert_eq!(rig.sense(), Sense::WRONG_MEDIA);

    // Mode 2 Form 1 read returns IP.BIN; Mode 1 expected type & gap reads are refused.
    let [_, f2, f1, f0] = SESSION2_FAD.to_be_bytes();
    let (ip_head, read_key) = rig.packet(&[0x30, 0x28, f2, f1, f0, 0, 0, 0, 0, 0, 1]);
    assert_eq!((read_key, ip_head.len()), (0, 2048));
    assert_eq!(&ip_head[..16], b"SEGA SEGAKATANA ");
    assert_eq!(&ip_head[0x60..0x70], b"1ST_READ.BIN    ");
    assert_eq!(
        rig.packet(&[0x30, 0x24, f2, f1, f0, 0, 0, 0, 0, 0, 1]).1,
        Sense::WRONG_MODE.key
    );
    assert_eq!(rig.sense(), Sense::WRONG_MODE);

    let [_, g2, g1, g0] = (SESSION1_END + 100).to_be_bytes();
    assert_eq!(
        rig.packet(&[0x30, 0x28, g2, g1, g0, 0, 0, 0, 0, 0, 1]).1,
        Sense::NOT_LOCATED.key
    );
    assert_eq!(rig.sense(), Sense::NOT_LOCATED);
}

#[test]
fn mil_cd_homebrew_boots_renders_frame_and_plays_audio() {
    let plain = build_first_read_bin();
    let scrambled = scramble_mil_cd(&plain);
    assert_ne!(scrambled, plain, "MIL-CD payload must be scrambled on disc");
    let boot = build_boot_rom();
    let disc = build_mil_cd(&plain);

    let mut system = Dc::power_on(mil_cd_setup(boot, disc), NonZeroU64::MIN).unwrap();
    let mut audio = AudioSink::default();
    run_to(&mut system, BOOT_DONE_TICK, &mut audio);

    let machine = system.machine();
    // Boot ROM discovery & ISO-9660 checks.
    assert_eq!(word(machine, REC_SECTOR_NUM), 0x21);
    assert_eq!(word(machine, REC_CHECK_BYTE), 0x1F);
    assert_eq!(word(machine, REC_SESSION_CNT), 2);
    assert_eq!(word(machine, REC_SESSION2_TRK), 2);
    assert_eq!(word(machine, REC_SESSION2_FAD), SESSION2_FAD);
    assert_eq!(word(machine, REC_ISO_LBA), SESSION2_LBA + FIRST_READ_OFFSET);
    assert_eq!(
        word(machine, REC_ISO_SIZE),
        u32::try_from(FIRST_READ_LEN).unwrap()
    );
    assert_eq!(word(machine, REC_IP_MAGIC), u32::from_le_bytes(*b"SEGA"));
    // Guest-observed TOC entry for Track 2 matches Session 2 start FAD.
    let [_, s2_hi, s2_mid, s2_lo] = SESSION2_FAD.to_be_bytes();
    assert_eq!(
        &machine.main_memory()[TOC_BUFFER + 4..TOC_BUFFER + 8],
        &[0x41, s2_hi, s2_mid, s2_lo]
    );
    // Descrambler produced exact plaintext 1ST_READ.BIN at 0x0C01_0000.
    assert_eq!(
        &machine.main_memory()[0x2_0000..0x2_0000 + FIRST_READ_LEN],
        &scrambled
    );
    assert_eq!(
        &machine.main_memory()[0x1_0000..0x1_0000 + FIRST_READ_LEN],
        &plain
    );
    // IP.BIN bootstrap and 1ST_READ.BIN both executed cleanly with no Holly errors.
    assert_eq!(word(machine, REC_IP_BOOT_MARK), IP_BOOTSTRAP_MARKER);
    assert_eq!(word(machine, REC_FIRST_READ_MARK), FIRST_READ_MARKER);
    assert_eq!(word(machine, REC_RENDER_MARK), RENDER_MARKER);
    assert_eq!(machine.board().irq.read(SB_ISTERR), Some(0));
    let nrm = machine.board().irq.read(SB_ISTNRM).unwrap();
    assert_ne!(nrm & (1 << normal::OPAQUE_DONE), 0, "TA opaque list done");
    assert_ne!(
        nrm & (1 << normal::RENDER_DONE_VIDEO),
        0,
        "PVR2 render finished"
    );

    // Non-blank PowerVR2 framebuffer in Texture RAM (RGB565: blue=0x001F, orange=0xFC00).
    for row in [0u32, 15, 31] {
        assert_eq!(fb_pixel_565(machine, 0, row), 0x001F, "blue left row {row}");
        assert_eq!(
            fb_pixel_565(machine, 31, row),
            0x001F,
            "blue edge row {row}"
        );
        assert_eq!(
            fb_pixel_565(machine, 32, row),
            0xFC00,
            "orange tile row {row}"
        );
        assert_eq!(
            fb_pixel_565(machine, 63, row),
            0xFC00,
            "orange edge row {row}"
        );
    }

    // Finish the partial in-progress field at BOOT_DONE_TICK, then verify the next
    // full VGA field readout carries the exact non-blank rendered pixels.
    let blue = PixelCode::rgb888(SourceId::DcHolly, Some([0, 0, 0xF8]));
    let orange = PixelCode::rgb888(SourceId::DcHolly, Some([0xF8, 0x80, 0]));
    next_field(&mut system, |_| {});
    next_field(&mut system, |field| {
        assert!(field.info.complete);
        assert!(field.digest().is_some());
        for row in [0usize, 31] {
            let active = line_pixels(field, 40 + row);
            assert_eq!(active[46], blue, "field blue at row {row}");
            assert_eq!(active[46 + 31], blue, "field blue edge at row {row}");
            assert_eq!(active[46 + 32], orange, "field orange at row {row}");
            assert_eq!(active[46 + 63], orange, "field orange edge at row {row}");
        }
    });

    // Non-silent stereo AICA tone reached the host audio sink.
    assert!(
        audio
            .frames
            .iter()
            .any(|&[left, right]| left != 0 && left == right),
        "expected audible AICA stereo tone after MIL-CD boot"
    );
}

#[test]
fn mil_cd_boot_is_deterministic_and_survives_mid_execution_savestate() {
    let plain = build_first_read_bin();
    let boot = build_boot_rom();
    let disc = build_mil_cd(&plain);

    let mut first = Dc::power_on(
        mil_cd_setup(boot.clone(), disc.clone()),
        NonZeroU64::new(1).unwrap(),
    )
    .unwrap();
    let mut second = Dc::power_on(
        mil_cd_setup(boot.clone(), disc.clone()),
        NonZeroU64::new(2).unwrap(),
    )
    .unwrap();
    let mut first_audio = AudioSink::default();
    let mut second_audio = AudioSink::default();
    run_to(&mut first, BOOT_DONE_TICK, &mut first_audio);
    run_to(&mut second, BOOT_DONE_TICK, &mut second_audio);

    let expected_hash = state_hash(&mut first);
    assert_eq!(state_hash(&mut second), expected_hash);
    assert_eq!(first_audio.frames, second_audio.frames);
    assert_eq!(
        first.machine().texture_memory(),
        second.machine().texture_memory()
    );

    // Mid-execution savestate round-trip: save during Session 2 boot/DMA before
    // 1ST_READ.BIN finishes, load into a fresh console, and verify bit-identical end state.
    let mut mid_src = Dc::power_on(
        mil_cd_setup(boot.clone(), disc.clone()),
        NonZeroU64::new(3).unwrap(),
    )
    .unwrap();
    let mut prefix_audio = AudioSink::default();
    run_to(&mut mid_src, MID_BOOT_TICK, &mut prefix_audio);
    assert_eq!(
        word(mid_src.machine(), REC_SESSION2_FAD),
        SESSION2_FAD,
        "mid-boot cut must be past Session 2 discovery"
    );
    assert_eq!(
        word(mid_src.machine(), REC_RENDER_MARK),
        0,
        "mid-boot cut must precede 1ST_READ.BIN render"
    );

    let mut scratch = Scratch::new(mid_src.machine().scalars());
    let (file_size, dir_entries) = mid_src.dc_file_requirements(&mut scratch).unwrap();
    let mut saved = vec![0u8; file_size];
    let saved_len = mid_src.dc_save_file(&mut saved, &mut scratch).unwrap();

    let mut restored = Dc::power_on(mil_cd_setup(boot, disc), NonZeroU64::new(4).unwrap()).unwrap();
    let mut directory = Directory::new(dir_entries);
    restored
        .dc_load_file(&saved[..saved_len], &mut scratch, &mut directory)
        .unwrap();
    assert_eq!(state_hash(&mut restored), state_hash(&mut mid_src));

    let mut resumed_audio = AudioSink::default();
    run_to(&mut restored, BOOT_DONE_TICK, &mut resumed_audio);
    assert_eq!(state_hash(&mut restored), expected_hash);
    assert_eq!(word(restored.machine(), REC_RENDER_MARK), RENDER_MARKER);
    assert_eq!(fb_pixel_565(restored.machine(), 32, 0), 0xFC00);
    let mut combined_audio = prefix_audio.frames;
    combined_audio.extend_from_slice(&resumed_audio.frames);
    assert_eq!(combined_audio, first_audio.frames);
}
