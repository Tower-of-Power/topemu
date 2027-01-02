// SPDX-License-Identifier: MPL-2.0
//! End-to-end Atomiswave M0a (reset, boundaries, TA render, AICA audio, SRAM,
//! cabinet I/O, save/restore) and M1 (synthetic cartridge PIO/G1 DMA handoff
//! and failure modes) verification tests.

mod blocks;
mod cart;

use super::{Output, every_executor_draws_the_same, naomi::channel_2, run};
use crate::{
    Arcade, ArcadeExt, ArcadeMachine, BoardId, CabinetInput, CabinetSwitches as Switch, GameDef,
    LoadOp, LoadedRegions, PlayerInput as Player, REGISTRY, RomEntry, RomFlags, RomSetDef,
    Signature, assemble_regions,
    drivers::atomiswave::{self, HEIGHT, NETWORK_BOARD_OPTION, UNKNOWN_CARTRIDGE_OPTION, WIDTH},
    run::settle_atomiswave_each_part,
};
use alloc::{boxed::Box, vec, vec::Vec};
use core::num::NonZeroU64;
use top_aica::common::{ARM_RESET, MASTER};
use top_arcade::romset::atomiswave as sets;
use top_arcade_atomiswave::{
    cart::{
        G1_TICKS_PER_UNIT, REG_FILE_HI, REG_FILE_LO, REG_FILE_RECORD, REG_PIO_DATA, REG_PROG_HI,
        REG_PROG_LO, REG_RECORD,
    },
    io::{CORE_PERIOD, DOT_HALF_PERIOD, G2_IO_BASE, HOST_SAMPLE_PERIOD},
    memory::SRAM_BYTES,
};
use top_holly::{
    bus_dma::{
        GDAPRO_KEY, ProtectionRange, SB_GDAPRO, SB_GDDIR, SB_GDEN, SB_GDLEN, SB_GDLEND, SB_GDST,
        SB_GDSTAR,
    },
    core_regs as reg,
    maple::{NO_RESPONSE, RawHeader, SB_MDAPRO, SB_MDEN, SB_MDST, SB_MDSTAR, SB_MSYS},
    sb::{SB_ISTERR, SB_ISTNRM, error as sb_err, normal as sb_nrm},
};
use top_maple::{frame::Command, function::FunctionSet};
use top_state::{StateError, file::Directory};
use top_time::Time;

const P2_SRAM: u32 = 0xA020_0000;
const P2_MAPLE: u32 = 0xA05F_6C00;
const P2_CART: u32 = 0xA05F_7000;
const P2_G1: u32 = 0xA05F_7400;
const P2_CORE: u32 = 0xA05F_8000;
const P2_G2_IO: u32 = 0xA000_0000 | G2_IO_BASE;
const P2_AICA: u32 = 0xA070_0000;
const P2_WAVE: u32 = 0xA080_0000;
const P2_VRAM64: u32 = 0xA400_0000;
const P2_VRAM32: u32 = 0xA500_0000;
const P2_RAM: u32 = 0xAC00_0000;
const P2_RAM_MIRROR: u32 = 0xAD00_0000;
const P4_QACR0: u32 = 0xFF00_0038;
const P4_PDTRA: u32 = 0xFF80_0030;

/// Compact project-authored SH-4 little-endian assembler for synthetic
/// Atomiswave diagnostic boot flash and cartridge programs.
struct Sh4Asm {
    code: Vec<u16>,
    literals: Vec<(usize, u32)>,
}

impl Sh4Asm {
    fn new() -> Self {
        Self {
            code: Vec::new(),
            literals: Vec::new(),
        }
    }

    fn emit(&mut self, word: u16) {
        self.code.push(word);
    }

    /// `MOV.L @(disp, PC), Rn`
    fn mov_l_imm(&mut self, rn: u8, value: u32) {
        let idx = self.code.len();
        self.emit(0xD000 | (u16::from(rn & 0xF) << 8));
        self.literals.push((idx, value));
    }

    fn store8(&mut self, rn: u8, rm: u8) {
        self.emit(0x2000 | (u16::from(rn & 0xF) << 8) | (u16::from(rm & 0xF) << 4));
    }

    fn store16(&mut self, rn: u8, rm: u8) {
        self.emit(0x2001 | (u16::from(rn & 0xF) << 8) | (u16::from(rm & 0xF) << 4));
    }

    fn store32(&mut self, rn: u8, rm: u8) {
        self.emit(0x2002 | (u16::from(rn & 0xF) << 8) | (u16::from(rm & 0xF) << 4));
    }

    fn store32_disp(&mut self, rn: u8, disp4: u8, rm: u8) {
        self.emit(
            0x1000
                | (u16::from(rn & 0xF) << 8)
                | (u16::from(rm & 0xF) << 4)
                | u16::from(disp4 & 0xF),
        );
    }

    fn load8(&mut self, rn: u8, rm: u8) {
        self.emit(0x6000 | (u16::from(rn & 0xF) << 8) | (u16::from(rm & 0xF) << 4));
    }

    fn load16(&mut self, rn: u8, rm: u8) {
        self.emit(0x6001 | (u16::from(rn & 0xF) << 8) | (u16::from(rm & 0xF) << 4));
    }

    fn load32(&mut self, rn: u8, rm: u8) {
        self.emit(0x6002 | (u16::from(rn & 0xF) << 8) | (u16::from(rm & 0xF) << 4));
    }

    fn pref(&mut self, rn: u8) {
        self.emit(0x0083 | (u16::from(rn & 0xF) << 8));
    }

    fn jmp(&mut self, rn: u8) {
        self.emit(0x402B | (u16::from(rn & 0xF) << 8));
    }

    fn nop(&mut self) {
        self.emit(0x0009);
    }

    fn sleep(&mut self) {
        self.emit(0x001B);
    }

    fn bra_back(&mut self, words_back: u16) {
        let disp = (0u16.wrapping_sub(words_back)) & 0x0FFF;
        self.emit(0xA000 | disp);
    }

    fn sleep_loop(&mut self) {
        self.sleep();
        self.bra_back(3);
        self.nop();
    }

    fn write8(&mut self, addr: u32, value: u8) {
        self.mov_l_imm(0, addr);
        self.mov_l_imm(1, u32::from(value));
        self.store8(0, 1);
    }

    fn write16(&mut self, addr: u32, value: u16) {
        self.mov_l_imm(0, addr);
        self.mov_l_imm(1, u32::from(value));
        self.store16(0, 1);
    }

    fn write32(&mut self, addr: u32, value: u32) {
        self.mov_l_imm(0, addr);
        self.mov_l_imm(1, value);
        self.store32(0, 1);
    }

    fn sq0_burst(&mut self, words: [u32; 8]) {
        self.mov_l_imm(2, 0xE000_0000);
        for (i, word) in words.into_iter().enumerate() {
            self.mov_l_imm(1, word);
            self.store32_disp(2, u8::try_from(i).unwrap(), 1);
        }
        self.pref(2);
    }

    /// Emits a literal pool immediately so long boot programs stay within
    /// `MOV.L @(disp, PC)` range (`disp <= 255` words = 1020 bytes).
    fn flush_pool(&mut self) {
        if self.literals.is_empty() {
            return;
        }
        let bra_idx = self.code.len();
        self.emit(0xA000);
        self.nop();
        if self.code.len() % 2 != 0 {
            self.nop();
        }
        let pool_base = self.code.len() * 2;
        let mut pool: Vec<u32> = Vec::new();
        for (inst_idx, value) in core::mem::take(&mut self.literals) {
            let inst_pc = inst_idx * 2;
            let base_pc = (inst_pc & !3) + 4;
            let existing = pool.iter().position(|&v| v == value).and_then(|slot| {
                let target = pool_base + slot * 4;
                target
                    .checked_sub(base_pc)
                    .map(|d| d / 4)
                    .filter(|&d| d <= 255)
            });
            let disp = if let Some(d) = existing {
                d
            } else {
                let target = pool_base + pool.len() * 4;
                let disp = (target - base_pc) / 4;
                assert!(disp <= 255, "literal pool disp overflow: {disp}");
                pool.push(value);
                disp
            };
            self.code[inst_idx] |= u16::try_from(disp).unwrap();
        }
        for lit in pool {
            let [b0, b1, b2, b3] = lit.to_le_bytes();
            self.emit(u16::from_le_bytes([b0, b1]));
            self.emit(u16::from_le_bytes([b2, b3]));
        }
        let after = self.code.len();
        let skip_words = after - (bra_idx + 2);
        self.code[bra_idx] = 0xA000 | (u16::try_from(skip_words).unwrap() & 0x0FFF);
    }

    fn finish(mut self) -> Vec<u8> {
        self.flush_pool();
        let mut out = Vec::with_capacity(self.code.len() * 2);
        for word in self.code {
            out.extend_from_slice(&word.to_le_bytes());
        }
        out
    }
}

/// Assemble a custom synthetic Atomiswave `LoadedRegions` using the real
/// `top-arcade::romset::atomiswave` region IDs and `assemble_regions`.
fn assemble_aw_regions(
    boot_code: &[u8],
    cart_prog: Option<&[u8]>,
    cart_data: Option<&[u8]>,
) -> LoadedRegions {
    let mut regions = vec![sets::ic23_region()];
    let mut entries = Vec::new();
    let mut files: Vec<(&str, &[u8])> = Vec::new();

    let boot_sig = Signature::of(boot_code);
    entries.push(RomEntry {
        name: "bios.ic23",
        region: sets::BOOT_FLASH_IC23,
        offset: 0,
        length: boot_code.len(),
        sha1: boot_sig.sha1,
        crc32: boot_sig.crc32,
        op: LoadOp::Raw,
        flags: RomFlags::NONE,
    });
    files.push(("bios.ic23", boot_code));

    if let Some(prog) = cart_prog {
        let len = prog.len().max(0x1000);
        regions.push(sets::cart_program_region(len, 0xFF));
        let sig = Signature::of(prog);
        entries.push(RomEntry {
            name: "cart.prog",
            region: sets::CART_PROGRAM,
            offset: 0,
            length: prog.len(),
            sha1: sig.sha1,
            crc32: sig.crc32,
            op: LoadOp::Raw,
            flags: RomFlags::NONE,
        });
        files.push(("cart.prog", prog));
    }

    if let Some(data) = cart_data {
        let len = data.len().max(0x2000);
        regions.push(sets::cart_data_region(len, 0x00));
        let sig = Signature::of(data);
        entries.push(RomEntry {
            name: "cart.data",
            region: sets::CART_DATA,
            offset: 0,
            length: data.len(),
            sha1: sig.sha1,
            crc32: sig.crc32,
            op: LoadOp::Raw,
            flags: RomFlags::NONE,
        });
        files.push(("cart.data", data));
    }

    let set = Box::leak(Box::new(RomSetDef {
        regions: Box::leak(regions.into_boxed_slice()),
        entries: Box::leak(entries.into_boxed_slice()),
        ..RomSetDef::empty("aw_diag_custom")
    }));
    let layout = REGISTRY.resolve(set).unwrap();
    assemble_regions(&layout, files.as_slice()).unwrap()
}

fn cabinet(system: &top_core::System<Arcade>) -> &atomiswave::Cabinet {
    let ArcadeMachine::Atomiswave(c) = system.machine() else {
        panic!("expected Atomiswave cabinet");
    };
    c
}

/// Builds a boot stub that copies `ram_code` into `0xAC00_1000` and jumps there
/// so G1 DMA never contends with IC23 boot flash fetches.
fn boot_from_ram_trampoline(prefix: Option<&mut Sh4Asm>, ram_code: &[u8]) -> Vec<u8> {
    let mut owned = Sh4Asm::new();
    let boot = prefix.unwrap_or(&mut owned);
    for (i, chunk) in ram_code.chunks(4).enumerate() {
        let mut word = [0u8; 4];
        word[..chunk.len()].copy_from_slice(chunk);
        boot.write32(
            P2_RAM + 0x1000 + u32::try_from(i * 4).unwrap(),
            u32::from_le_bytes(word),
        );
        if i % 24 == 23 {
            boot.flush_pool();
        }
    }
    boot.mov_l_imm(7, P2_RAM + 0x1000);
    boot.jmp(7);
    boot.nop();
    boot.flush_pool();
    let mut out = Vec::with_capacity(boot.code.len() * 2);
    for &word in &boot.code {
        out.extend_from_slice(&word.to_le_bytes());
    }
    out
}

/// Emits a 64x32 RGB565 blue background + orange opaque TA triangle scene.
fn emit_av_scene(asm: &mut Sh4Asm) {
    const PARAMS: u32 = 0x0010_0000;
    const LISTS: u32 = 0x0020_0000;
    const REGIONS: u32 = 0x0030_0000;
    const FRAME: u32 = 0x0040_0000;
    const TSP: u32 = (1 << 29) | (2 << 22);
    const ISP: u32 = 7 << 29;
    const NO_LIST: u32 = 1 << 31;
    const F0: u32 = 0x0000_0000;
    const F0_5: u32 = 0x3F00_0000;
    const F32: u32 = 0x4200_0000;
    const F64: u32 = 0x4280_0000;
    const F96: u32 = 0x42C0_0000;
    const F128: u32 = 0x4300_0000;

    for (offset, value) in [
        (reg::SOFTRESET, 0),
        (reg::SPG_LOAD, (0x3F << 16) | 0x0359), // 64 lines, 858 clocks/line
        (reg::TA_GLOB_TILE_CLIP, 1),
        (reg::TA_ALLOC_CTRL, 1),
        (reg::TA_ISP_BASE, PARAMS),
        (reg::TA_ISP_LIMIT, PARAMS + 0x1_0000),
        (reg::TA_OL_BASE, LISTS),
        (reg::TA_OL_LIMIT, LISTS + 0x1_0000),
        (reg::TA_NEXT_OPB_INIT, LISTS + 0x1000),
        (reg::PARAM_BASE, PARAMS),
        (reg::REGION_BASE, REGIONS),
        (reg::FPU_PARAM_CFG, 0),
        (reg::ISP_BACKGND_T, (1 << 24) | (0x1000 << 1)),
        (reg::ISP_BACKGND_D, 0),
        (reg::FB_W_CTRL, 1),
        (reg::FB_W_LINESTRIDE, 16),
        (reg::FB_W_SOF1, FRAME),
        (reg::FB_X_CLIP, 63 << 16),
        (reg::FB_Y_CLIP, 31 << 16),
        (reg::FB_R_CTRL, (1 << 2) | 1),
        (reg::FB_R_SOF1, FRAME),
        (reg::FB_R_SIZE, (1 << 20) | (31 << 10) | 31),
        (reg::VO_CONTROL, 0),
        (reg::VO_STARTY, 20),
        (reg::TA_LIST_INIT, 1 << 31),
    ] {
        asm.write32(P2_CORE + offset, value);
    }
    asm.flush_pool();

    let bg_words: [u32; 15] = [
        0,
        TSP,
        0,
        F0,
        F0,
        F0_5,
        0x0000_00FF,
        F64,
        F0,
        F0_5,
        0x0000_00FF,
        F0,
        F64,
        F0_5,
        0x0000_00FF,
    ];
    for (i, &w) in bg_words.iter().enumerate() {
        asm.write32(
            P2_VRAM32 + PARAMS + 0x1000 + u32::try_from(i * 4).unwrap(),
            w,
        );
    }
    asm.flush_pool();

    let reg_words: [u32; 10] = [
        0,
        LISTS,
        NO_LIST,
        NO_LIST,
        NO_LIST,
        (1 << 31) | (1 << 2),
        LISTS + 32,
        NO_LIST,
        NO_LIST,
        NO_LIST,
    ];
    for (i, &w) in reg_words.iter().enumerate() {
        asm.write32(P2_VRAM32 + REGIONS + u32::try_from(i * 4).unwrap(), w);
    }
    asm.flush_pool();

    asm.write32(P4_QACR0, 0x10);
    asm.sq0_burst([0x8080_0000, ISP, TSP, 0, 0, 0, 0, 0]);
    asm.sq0_burst([0xE000_0000, F32, F0, F0_5, 0, 0, 0x00FF_8000, 0]);
    asm.sq0_burst([0xE000_0000, F128, F0, F0_5, 0, 0, 0x00FF_8000, 0]);
    asm.sq0_burst([0xF000_0000, F32, F96, F0_5, 0, 0, 0x00FF_8000, 0]);
    asm.sq0_burst([0; 8]);
    asm.write32(P2_CORE + reg::STARTRENDER, 1);
    asm.flush_pool();
}

/// Installs a looping 16-bit PCM tone and ARM7DI counter in AICA wave RAM.
fn emit_aica_sound(asm: &mut Sh4Asm) {
    let arm_prog: [u32; 5] = [
        0xE59F_0008, // LDR r0, [pc, #8]
        0xE281_1001, // ADD r1, r1, #1
        0xE580_1000, // STR r1, [r0]
        0xEAFF_FFFC, // B .-8
        0x0000_1000,
    ];
    for (i, &w) in arm_prog.iter().enumerate() {
        asm.write32(P2_WAVE + u32::try_from(i * 4).unwrap(), w);
    }
    for i in 0..16u32 {
        let s: u16 = 0x1800 + u16::try_from(i * 0x80).unwrap();
        asm.write16(P2_WAVE + 0x4000 + i * 2, s);
    }
    asm.flush_pool();

    asm.write32(P2_AICA + MASTER, 0x000F);
    asm.write32(P2_AICA + 0x04, 0x4000);
    asm.write32(P2_AICA + 0x08, 0);
    asm.write32(P2_AICA + 0x0C, 16);
    asm.write32(P2_AICA + 0x10, 0x001F);
    asm.write32(P2_AICA + 0x18, 0x0000);
    asm.write32(P2_AICA + 0x24, 0x0F00);
    asm.write32(P2_AICA + 0x28, 0x0024);
    asm.write32(P2_AICA, 0xC200);
    asm.write32(P2_AICA + ARM_RESET, 0);
    asm.flush_pool();
}

fn emit_av_scene_and_sound(asm: &mut Sh4Asm) {
    emit_av_scene(asm);
    emit_aica_sound(asm);
}

/// Emits SH-4 boundary probes across main RAM (with `0x0D00_0000` mirror),
/// 128 KiB battery SRAM, 8 MiB wide/narrow VRAM, and 2 MiB wave RAM.
fn emit_boundary_probes(asm: &mut Sh4Asm) {
    asm.write8(P2_RAM, 0x5A);
    asm.write8(P2_RAM + 0x00FF_FFFF, 0xA5);
    asm.mov_l_imm(0, P2_RAM);
    asm.load8(3, 0);
    asm.mov_l_imm(0, P2_RAM + 0x100);
    asm.store8(0, 3);
    asm.mov_l_imm(0, P2_RAM + 0x00FF_FFFF);
    asm.load8(3, 0);
    asm.mov_l_imm(0, P2_RAM + 0x101);
    asm.store8(0, 3);
    asm.mov_l_imm(0, P2_RAM_MIRROR);
    asm.load8(3, 0);
    asm.mov_l_imm(0, P2_RAM + 0x102);
    asm.store8(0, 3);

    asm.mov_l_imm(0, P2_SRAM);
    asm.load8(3, 0);
    asm.mov_l_imm(0, P2_RAM + 0x103);
    asm.store8(0, 3);
    asm.write8(P2_SRAM + 0x1_FFFF, 0x7E);
    asm.mov_l_imm(0, P2_SRAM + 0x1_FFFF);
    asm.load8(3, 0);
    asm.mov_l_imm(0, P2_RAM + 0x104);
    asm.store8(0, 3);
    asm.flush_pool();

    asm.write16(P2_VRAM64, 0x1234);
    asm.write16(P2_VRAM64 + 0x007F_FFFE, 0xBEEF);
    asm.write16(P2_VRAM32 + 0x0040_0000, 0x5678);
    asm.mov_l_imm(0, P2_VRAM64);
    asm.load16(3, 0);
    asm.mov_l_imm(0, P2_RAM + 0x110);
    asm.store16(0, 3);
    asm.mov_l_imm(0, P2_VRAM64 + 0x007F_FFFE);
    asm.load16(3, 0);
    asm.mov_l_imm(0, P2_RAM + 0x112);
    asm.store16(0, 3);
    asm.mov_l_imm(0, P2_VRAM64 + 4);
    asm.load16(3, 0);
    asm.mov_l_imm(0, P2_RAM + 0x114);
    asm.store16(0, 3);

    asm.write8(P2_WAVE, 0x3C);
    asm.write8(P2_WAVE + 0x001F_FFFF, 0xC3);
    asm.mov_l_imm(0, P2_WAVE);
    asm.load8(3, 0);
    asm.mov_l_imm(0, P2_RAM + 0x120);
    asm.store8(0, 3);
    asm.mov_l_imm(0, P2_WAVE + 0x001F_FFFF);
    asm.load8(3, 0);
    asm.mov_l_imm(0, P2_RAM + 0x121);
    asm.store8(0, 3);
    asm.flush_pool();
}

#[test]
fn atomiswave_m0a_reset_boundaries_ta_render_audio_and_sram_persistence() {
    let mut asm = Sh4Asm::new();
    emit_boundary_probes(&mut asm);
    emit_av_scene_and_sound(&mut asm);
    asm.sleep_loop();

    let regions = assemble_aw_regions(&asm.finish(), None, None);
    let mut initial_sram = vec![0u8; SRAM_BYTES];
    initial_sram[0] = 0x42;
    let mut system = Arcade::power_on(
        BoardId::Atomiswave,
        &regions,
        0,
        Some(&initial_sram),
        NonZeroU64::MIN,
    )
    .unwrap();
    assert_eq!(cabinet(&system).board().sh4().cpu.regs.pc, 0xA000_0000);

    let field_ticks = 64 * 858 * DOT_HALF_PERIOD;
    let out = run(&mut system, field_ticks + 100_000);

    let ram = cabinet(&system).board().main_ram().bytes();
    assert_eq!(ram[0x100], 0x5A);
    assert_eq!(ram[0x101], 0xA5);
    assert_eq!(ram[0x102], 0x5A);
    assert_eq!(ram[0x103], 0x42);
    assert_eq!(ram[0x104], 0x7E);
    assert_eq!(u16::from_le_bytes([ram[0x110], ram[0x111]]), 0x1234);
    assert_eq!(u16::from_le_bytes([ram[0x112], ram[0x113]]), 0xBEEF);
    assert_eq!(u16::from_le_bytes([ram[0x114], ram[0x115]]), 0x5678);
    assert_eq!(ram[0x120], 0x3C);
    assert_eq!(ram[0x121], 0xC3);

    assert_eq!(system.machine().nvram().len(), SRAM_BYTES);
    assert_eq!(system.machine().nvram()[0], 0x42);
    assert_eq!(system.machine().nvram()[0x1_FFFF], 0x7E);

    assert_eq!(out.frames.len(), 1);
    let (_, ref frame) = out.frames[0];
    assert_eq!(frame.len(), WIDTH * HEIGHT);
    assert_eq!(frame[0], 0xFF00_00F8);
    assert_eq!(frame[31], 0xFF00_00F8);
    assert_eq!(frame[32], 0xFFF8_8000);
    assert_eq!(frame[63], 0xFFF8_8000);
    assert_eq!(frame[31 * WIDTH + 48], 0xFFF8_8000);

    let rgb = system.machine().frame_rgb().unwrap();
    assert_eq!(&rgb[0..3], &[0x00, 0x00, 0xF8]);
    assert_eq!(&rgb[32 * 3..32 * 3 + 3], &[0xF8, 0x80, 0x00]);

    assert_eq!(
        out.samples.len(),
        usize::try_from((field_ticks + 100_000).div_ceil(HOST_SAMPLE_PERIOD)).unwrap()
    );
    assert!(out.samples.iter().any(|&(_, [l, r])| l != 0 || r != 0));
    let wave = cabinet(&system).board().wave_ram().bytes();
    let arm_count = u32::from_le_bytes([wave[0x1000], wave[0x1001], wave[0x1002], wave[0x1003]]);
    assert!(arm_count > 100);
}

#[test]
fn atomiswave_render_goes_to_the_executor_of_the_run() {
    let mut asm = Sh4Asm::new();
    emit_av_scene_and_sound(&mut asm);
    asm.sleep_loop();
    let regions = assemble_aw_regions(&asm.finish(), None, None);
    let boot =
        || Arcade::power_on(BoardId::Atomiswave, &regions, 0, None, NonZeroU64::MIN).unwrap();
    every_executor_draws_the_same(&boot, 64 * 858 * DOT_HALF_PERIOD + 100_000);
}

#[test]
fn atomiswave_interlaced_fields_fill_alternate_rows() {
    const FRAME: u32 = 0x0040_0000;
    const LINE_BYTES: u32 = 128;
    let mut asm = Sh4Asm::new();
    for (offset, value) in [
        (reg::SOFTRESET, 0),
        (reg::SPG_LOAD, (0x7F << 16) | 0x0359), // 128 lines in two fields
        (reg::SPG_CONTROL, 1 << 4),
        (reg::FB_R_CTRL, (1 << 2) | 1),
        (reg::FB_R_SOF1, FRAME),
        (reg::FB_R_SOF2, FRAME + LINE_BYTES),
        (reg::FB_R_SIZE, (33 << 20) | (1 << 10) | 31), // 2 lines in a field
        (reg::VO_CONTROL, 0),
        (reg::VO_STARTY, 0x0014_0014), // line 20 in both fields
    ] {
        asm.write32(P2_CORE + offset, value);
    }
    asm.flush_pool();
    for (line, colour) in (0..).zip([0xF800, 0x07E0, 0x001F, 0xFFFF]) {
        asm.write16(P2_VRAM32 + FRAME + line * LINE_BYTES, colour);
    }
    asm.sleep_loop();
    let regions = assemble_aw_regions(&asm.finish(), None, None);
    let mut system =
        Arcade::power_on(BoardId::Atomiswave, &regions, 0, None, NonZeroU64::MIN).unwrap();

    let out = run(&mut system, 2 * 64 * 858 * DOT_HALF_PERIOD + 100_000);

    let first_pixels = [
        0xFFF8_0000,
        0xFF00_FC00,
        0xFF00_00F8,
        0xFFF8_FCF8,
        0xFF00_0000,
    ];
    assert_eq!(out.frames.len(), 2);
    let (_, ref frame) = out.frames[1];
    for (row, expected) in first_pixels.into_iter().enumerate() {
        assert_eq!(frame[row * WIDTH], expected, "row {row}");
    }

    // A state has no picture: the loaded cabinet reads both fields again.
    let mut scratch = system.state_scratch();
    let mut state = vec![0u8; system.arcade_positional_len()];
    system.arcade_encode(&mut state, &mut scratch).unwrap();
    let mut loaded =
        Arcade::power_on(BoardId::Atomiswave, &regions, 0, None, NonZeroU64::MIN).unwrap();
    loaded.arcade_decode(&state, &mut scratch).unwrap();
    let rows = 5 * WIDTH * 3;
    assert_eq!(
        loaded.machine().frame_rgb().unwrap()[..rows],
        system.machine().frame_rgb().unwrap()[..rows]
    );
}

#[test]
fn atomiswave_m1_cartridge_pio_g1_dma_and_sh4_handoff() {
    let mut cart_code = Sh4Asm::new();
    cart_code.write32(P2_RAM + 0x5000, 0xCAFE_BABE);
    cart_code.sleep_loop();
    let cart_stub = cart_code.finish();
    assert!(cart_stub.len() <= 0x80);

    let mut cart_prog = vec![0xAAu8; 0x1000];
    cart_prog[0..4].copy_from_slice(&[0x34, 0x12, 0x78, 0x56]);
    cart_prog[0x20..0x20 + cart_stub.len()].copy_from_slice(&cart_stub);

    let mut cart_data = vec![0u8; 0x2000];
    cart_data[8..12].copy_from_slice(&0x0000_0200u32.to_le_bytes());
    let file_pattern: Vec<u8> = (0u8..64)
        .map(|b| b.wrapping_mul(7).wrapping_add(0x13))
        .collect();
    cart_data[0x200..0x240].copy_from_slice(&file_pattern);

    let mut boot = Sh4Asm::new();
    boot.write16(P2_CART + u32::from(REG_PROG_HI), 0);
    boot.write16(P2_CART + u32::from(REG_PROG_LO), 0);
    boot.mov_l_imm(0, P2_CART + u32::from(REG_PIO_DATA));
    boot.load16(3, 0);
    boot.load16(4, 0);
    boot.mov_l_imm(5, P2_RAM + 0x200);
    boot.store16(5, 3);
    boot.mov_l_imm(5, P2_RAM + 0x202);
    boot.store16(5, 4);
    boot.write16(P2_CART + u32::from(REG_PROG_LO), 1);
    boot.mov_l_imm(0, P2_CART + u32::from(REG_PIO_DATA));
    boot.load16(3, 0);
    boot.mov_l_imm(5, P2_RAM + 0x204);
    boot.store16(5, 3);
    boot.flush_pool();

    let mut ram_loader = Sh4Asm::new();
    ram_loader.write32(
        P2_G1 + SB_GDAPRO,
        ProtectionRange::encode(GDAPRO_KEY, 0x40, 0x4F),
    );
    ram_loader.write16(P2_CART + u32::from(REG_PROG_HI), 0);
    ram_loader.write16(P2_CART + u32::from(REG_PROG_LO), 0x10);
    ram_loader.write32(P2_G1 + SB_GDSTAR, 0x0C00_4000);
    ram_loader.write32(P2_G1 + SB_GDLEN, 128);
    ram_loader.write32(P2_G1 + SB_GDDIR, 1);
    ram_loader.write32(P2_G1 + SB_GDEN, 1);
    ram_loader.write32(P2_G1 + SB_GDST, 1);
    ram_loader.load32(1, 0);
    ram_loader.emit(0x2118);
    ram_loader.emit(0x8BFC);
    ram_loader.nop();
    ram_loader.flush_pool();

    ram_loader.write16(P2_CART + u32::from(REG_FILE_RECORD), 0);
    ram_loader.write16(P2_CART + u32::from(REG_FILE_HI), 0);
    ram_loader.write16(P2_CART + u32::from(REG_FILE_LO), 0);
    ram_loader.write32(P2_G1 + SB_GDSTAR, 0x0C00_4400);
    ram_loader.write32(P2_G1 + SB_GDLEN, 64);
    ram_loader.write32(P2_G1 + SB_GDDIR, 1);
    ram_loader.write32(P2_G1 + SB_GDEN, 1);
    ram_loader.write32(P2_G1 + SB_GDST, 1);
    ram_loader.load32(1, 0);
    ram_loader.emit(0x2118);
    ram_loader.emit(0x8BFC);
    ram_loader.nop();
    ram_loader.mov_l_imm(6, P2_RAM + 0x4000);
    ram_loader.jmp(6);
    ram_loader.nop();

    let boot_bytes = boot_from_ram_trampoline(Some(&mut boot), &ram_loader.finish());
    let regions = assemble_aw_regions(&boot_bytes, Some(&cart_prog), Some(&cart_data));
    let mut system =
        Arcade::power_on(BoardId::Atomiswave, &regions, 0, None, NonZeroU64::MIN).unwrap();
    run(&mut system, 25_000_000);

    let cab = cabinet(&system);
    let ram = cab.board().main_ram().bytes();
    assert_eq!(u16::from_le_bytes([ram[0x200], ram[0x201]]), 0x1234);
    assert_eq!(u16::from_le_bytes([ram[0x202], ram[0x203]]), 0x1234);
    assert_eq!(u16::from_le_bytes([ram[0x204], ram[0x205]]), 0x5678);
    assert_eq!(&ram[0x4000..0x4000 + cart_stub.len()], &cart_stub[..]);
    assert_eq!(
        u32::from_le_bytes([ram[0x5000], ram[0x5001], ram[0x5002], ram[0x5003]]),
        0xCAFE_BABE
    );
    assert_eq!(&ram[0x4400..0x4440], &file_pattern[..]);
    assert_ne!(
        cab.board().irq().read(SB_ISTNRM).unwrap_or(0) & (1 << sb_nrm::G1_DMA_DONE),
        0
    );
    assert_eq!(cab.board().irq().read(SB_ISTERR).unwrap_or(0), 0);
}

/// Starts a slot DMA from the boot ROM and polls `SB_GDST` in the ROM, the way
/// firmware does, with the instruction cache on. `area` is where the code runs.
fn boot_rom_dma_poll(area: u32) -> Vec<u8> {
    const CCR: u32 = 0xFF00_001C;
    const ICACHE_ON: u32 = 0x0900;
    let mut asm = Sh4Asm::new();
    asm.write32(CCR, ICACHE_ON);
    asm.write32(
        P2_G1 + SB_GDAPRO,
        ProtectionRange::encode(GDAPRO_KEY, 0x40, 0x4F),
    );
    asm.write32(P2_G1 + SB_GDSTAR, 0x0C00_5000);
    asm.write32(P2_G1 + SB_GDLEN, 64);
    asm.write32(P2_G1 + SB_GDDIR, 1);
    asm.write32(P2_G1 + SB_GDEN, 1);
    asm.mov_l_imm(3, P2_G1 + SB_GDST);
    let after_jump = u32::try_from((asm.code.len() + 3) * 2).unwrap();
    asm.mov_l_imm(7, area + after_jump);
    asm.jmp(7);
    asm.nop();
    asm.write32(P2_G1 + SB_GDST, 1);
    asm.load32(1, 3);
    asm.emit(0x2118); // TST R1,R1
    asm.emit(0x8BFC); // BF to the load
    asm.write32(P2_RAM + 0x9000, 0x600D_F00D);
    asm.sleep_loop();
    asm.finish()
}

#[test]
fn atomiswave_empty_slot_dma_completes_under_a_cached_poll_loop() {
    const ROM_CLOSED: u32 = 1 << sb_err::G1_ROM_FLASH_ACCESS_DURING_DMA;
    for (area, cached) in [(0x8000_0000, true), (0xA000_0000, false)] {
        let regions = assemble_aw_regions(&boot_rom_dma_poll(area), None, None);
        let mut system =
            Arcade::power_on(BoardId::Atomiswave, &regions, 0, None, NonZeroU64::MIN).unwrap();
        run(&mut system, G1_TICKS_PER_UNIT * 8);
        let board = cabinet(&system).board();
        let ram = board.main_ram().bytes();
        let errors = board.irq().read(SB_ISTERR).unwrap();
        if cached {
            // Nothing drives the bus of an empty slot, and the DMA ends.
            assert_eq!(&ram[0x5000..0x5040], &[0xFF; 64]);
            assert_eq!(&ram[0x5040..0x5060], &[0; 32]);
            assert_ne!(
                board.irq().read(SB_ISTNRM).unwrap() & (1 << sb_nrm::G1_DMA_DONE),
                0
            );
            assert_eq!(&ram[0x9000..0x9004], &0x600D_F00Du32.to_le_bytes());
            assert_eq!(errors & ROM_CLOSED, 0);
            assert_eq!(board.sh4().cpu.expevt, 0);
        } else {
            // From P2 the loop needs the bus that the DMA holds.
            assert_ne!(errors & ROM_CLOSED, 0);
            assert_eq!(&ram[0x9000..0x9004], &[0; 4]);
            assert_eq!(board.sh4().cpu.expevt, 0x20);
        }
    }
}

/// Writes `commands` to the boot flash through P2.
fn emit_flash_commands(asm: &mut Sh4Asm, commands: &[(u32, u32)]) {
    for &(at, value) in commands {
        asm.mov_l_imm(5, 0xA000_0000 + at);
        asm.mov_l_imm(6, value);
        asm.store8(5, 6);
    }
}

const FLASH_MARK: u32 = 0x600D_F00D;

/// Code in `area`, a window of the boot flash, that programs a byte of the same
/// flash and erases a sector. It reads a constant while the flash is busy, and
/// counts its polls of the erase.
fn flash_rewrite(area: u32) -> Vec<u8> {
    const CCR: u32 = 0xFF00_001C;
    const CACHES_ON: u32 = 0x0909;
    let mut asm = Sh4Asm::new();
    asm.write32(CCR, CACHES_ON);
    asm.mov_l_imm(2, P2_RAM + 0x9000);
    let after_jump = u32::try_from((asm.code.len() + 3) * 2).unwrap();
    asm.mov_l_imm(7, area + after_jump);
    asm.jmp(7);
    asm.nop();
    emit_flash_commands(
        &mut asm,
        &[
            (0x555, 0xAA),
            (0x2AA, 0x55),
            (0x555, 0xA0),
            (0x1_0000, 0x5A),
        ],
    );
    // The flash is busy when this constant is read from it.
    asm.mov_l_imm(7, FLASH_MARK);
    asm.store32(2, 7);
    asm.mov_l_imm(3, 2_000);
    asm.emit(0x4310); // DT R3
    asm.emit(0x8BFD); // BF to the DT
    emit_flash_commands(
        &mut asm,
        &[
            (0x555, 0xAA),
            (0x2AA, 0x55),
            (0x555, 0x80),
            (0x555, 0xAA),
            (0x2AA, 0x55),
            (0x1_4000, 0x30),
        ],
    );
    // Count the polls in the second word.
    asm.emit(0xE400); // MOV #0,R4
    asm.load8(0, 5);
    asm.emit(0x7401); // ADD #1,R4
    asm.store32_disp(2, 1, 4);
    asm.bra_back(5);
    asm.nop();
    asm.finish()
}

/// The firmware erases and programs the flash that it runs from.
#[test]
fn atomiswave_code_in_the_cache_rewrites_its_own_flash() {
    for (area, cached) in [(0x8000_0000, true), (0xA000_0000, false)] {
        let regions = assemble_aw_regions(&flash_rewrite(area), None, None);
        let mut system =
            Arcade::power_on(BoardId::Atomiswave, &regions, 0, None, NonZeroU64::MIN).unwrap();
        run(&mut system, 100_000_000);
        let board = cabinet(&system).board();
        let word = |at: usize| {
            u32::from_le_bytes(board.main_ram().bytes()[at..at + 4].try_into().unwrap())
        };
        assert_eq!(word(0x9000) == FLASH_MARK, cached, "{area:08X}");
        if cached {
            let flash = cabinet(&system).endpoints().boot_memory();
            assert_eq!(flash.peek_flash_byte(0x1_0000), Some(0x5A));
            assert!(flash.is_busy(), "the erase goes on");
            assert!(word(0x9004) > 100, "{} polls", word(0x9004));
            assert_eq!(board.sh4().cpu.expevt, 0);
        }
    }
}

#[test]
fn atomiswave_channel_2_transfers_in_a_row_keep_every_unit() {
    let regions = assemble_aw_regions(&channel_2::program(), None, None);
    let mut system =
        Arcade::power_on(BoardId::Atomiswave, &regions, 0, None, NonZeroU64::MIN).unwrap();
    run(&mut system, 30 * 529_200_000);
    let ram = cabinet(&system).board().main_ram().bytes();
    let found: Vec<_> = ram[channel_2::OUTPUT as usize..]
        .chunks_exact(4)
        .map(|word| u32::from_le_bytes(word.try_into().unwrap()))
        .take(channel_2::expected().len())
        .collect();
    assert_eq!(found, channel_2::expected());
}

#[test]
fn atomiswave_m1_g1_dma_denied_and_truncated_failures() {
    let cart_prog = vec![0xAAu8; 0x1000];

    // Denied destination (SB_GDAPRO violation).
    let mut denied = Sh4Asm::new();
    denied.write32(
        P2_G1 + SB_GDAPRO,
        ProtectionRange::encode(GDAPRO_KEY, 0x40, 0x40),
    );
    denied.write32(P2_G1 + SB_GDSTAR, 0x0C20_0000);
    denied.write32(P2_G1 + SB_GDLEN, 32);
    denied.write32(P2_G1 + SB_GDDIR, 1);
    denied.write32(P2_G1 + SB_GDEN, 1);
    denied.write32(P2_G1 + SB_GDST, 1);
    denied.sleep_loop();
    let denied_regions = assemble_aw_regions(&denied.finish(), Some(&cart_prog), None);
    let mut denied_sys = Arcade::power_on(
        BoardId::Atomiswave,
        &denied_regions,
        0,
        None,
        NonZeroU64::MIN,
    )
    .unwrap();
    run(&mut denied_sys, 5_000_000);
    let d_cab = cabinet(&denied_sys);
    assert_ne!(
        d_cab.board().irq().read(SB_ISTERR).unwrap_or(0) & (1 << sb_err::G1_ILLEGAL_ADDRESS),
        0
    );
    assert_eq!(
        d_cab.board().irq().read(SB_ISTNRM).unwrap_or(0) & (1 << sb_nrm::G1_DMA_DONE),
        0
    );
    assert_eq!(
        &d_cab.board().main_ram().bytes()[0x20_0000..0x20_0020],
        &[0u8; 32]
    );

    // Truncation past end of cartridge program socket.
    let mut trunc_ram = Sh4Asm::new();
    trunc_ram.write32(
        P2_G1 + SB_GDAPRO,
        ProtectionRange::encode(GDAPRO_KEY, 0x40, 0x4F),
    );
    trunc_ram.write16(P2_CART + u32::from(REG_PROG_HI), 0);
    trunc_ram.write16(P2_CART + u32::from(REG_PROG_LO), 0x07F0);
    trunc_ram.write32(P2_G1 + SB_GDSTAR, 0x0C00_6000);
    trunc_ram.write32(P2_G1 + SB_GDLEN, 64);
    trunc_ram.write32(P2_G1 + SB_GDDIR, 1);
    trunc_ram.write32(P2_G1 + SB_GDEN, 1);
    trunc_ram.write32(P2_G1 + SB_GDST, 1);
    trunc_ram.sleep_loop();
    let trunc_boot = boot_from_ram_trampoline(None, &trunc_ram.finish());
    let trunc_regions = assemble_aw_regions(&trunc_boot, Some(&cart_prog), None);
    let mut trunc_sys = Arcade::power_on(
        BoardId::Atomiswave,
        &trunc_regions,
        0,
        None,
        NonZeroU64::MIN,
    )
    .unwrap();
    run(&mut trunc_sys, 10_000_000);
    let t_cab = cabinet(&trunc_sys);
    assert!(
        !t_cab
            .board()
            .bus_dma()
            .busy(top_holly::bus_dma::Channel::Drive)
    );
    assert_eq!(t_cab.board().bus_dma().read(SB_GDLEND), Some(32));
    assert_eq!(
        t_cab.board().irq().read(SB_ISTNRM).unwrap_or(0) & (1 << sb_nrm::G1_DMA_DONE),
        0
    );
    assert_eq!(
        &t_cab.board().main_ram().bytes()[0x6000..0x6020],
        &[0xAA; 32]
    );
    assert_eq!(
        &t_cab.board().main_ram().bytes()[0x6020..0x6040],
        &[0x00; 32]
    );
}

#[test]
fn atomiswave_m1_g1_dma_reverse_and_abort_failures() {
    let cart_prog = vec![0xAAu8; 0x1000];
    let mut cart_data = vec![0u8; 0x2000];
    cart_data[8..12].copy_from_slice(&0x0000_0200u32.to_le_bytes());

    // Reverse direction (GDDIR = 0) refused cleanly.
    let mut rev_ram = Sh4Asm::new();
    rev_ram.write32(
        P2_G1 + SB_GDAPRO,
        ProtectionRange::encode(GDAPRO_KEY, 0x40, 0x4F),
    );
    rev_ram.write32(P2_G1 + SB_GDSTAR, 0x0C00_7000);
    rev_ram.write32(P2_G1 + SB_GDLEN, 32);
    rev_ram.write32(P2_G1 + SB_GDDIR, 0);
    rev_ram.write32(P2_G1 + SB_GDEN, 1);
    rev_ram.write32(P2_G1 + SB_GDST, 1);
    rev_ram.sleep_loop();
    let rev_boot = boot_from_ram_trampoline(None, &rev_ram.finish());
    let rev_regions = assemble_aw_regions(&rev_boot, Some(&cart_prog), None);
    let mut rev_sys =
        Arcade::power_on(BoardId::Atomiswave, &rev_regions, 0, None, NonZeroU64::MIN).unwrap();
    run(&mut rev_sys, 5_000_000);
    let r_cab = cabinet(&rev_sys);
    assert!(
        !r_cab
            .board()
            .bus_dma()
            .busy(top_holly::bus_dma::Channel::Drive)
    );
    assert_eq!(r_cab.board().bus_dma().read(SB_GDLEND), Some(0));
    assert_eq!(
        r_cab.board().irq().read(SB_ISTNRM).unwrap_or(0) & (1 << sb_nrm::G1_DMA_DONE),
        0
    );

    // Mid-transfer abort (SB_GDEN = 0 after 1 unit commits).
    let mut abort_ram = Sh4Asm::new();
    abort_ram.write32(
        P2_G1 + SB_GDAPRO,
        ProtectionRange::encode(GDAPRO_KEY, 0x40, 0x4F),
    );
    abort_ram.write16(P2_CART + u32::from(REG_RECORD), 0);
    abort_ram.write32(P2_G1 + SB_GDSTAR, 0x0C00_8000);
    abort_ram.write32(P2_G1 + SB_GDLEN, 128);
    abort_ram.write32(P2_G1 + SB_GDDIR, 1);
    abort_ram.write32(P2_G1 + SB_GDEN, 1);
    abort_ram.write32(P2_G1 + SB_GDST, 1);
    abort_ram.mov_l_imm(0, P2_G1 + SB_GDLEND);
    abort_ram.load32(1, 0);
    abort_ram.emit(0x2118);
    abort_ram.emit(0x89FC);
    abort_ram.nop();
    abort_ram.write32(P2_G1 + SB_GDEN, 0);
    abort_ram.sleep_loop();
    let abort_boot = boot_from_ram_trampoline(None, &abort_ram.finish());
    let abort_regions = assemble_aw_regions(&abort_boot, Some(&cart_prog), Some(&cart_data));
    let mut abort_sys = Arcade::power_on(
        BoardId::Atomiswave,
        &abort_regions,
        0,
        None,
        NonZeroU64::MIN,
    )
    .unwrap();
    run(&mut abort_sys, G1_TICKS_PER_UNIT * 4);
    let a_cab = cabinet(&abort_sys);
    assert!(
        !a_cab
            .board()
            .bus_dma()
            .busy(top_holly::bus_dma::Channel::Drive)
    );
    assert_eq!(a_cab.board().bus_dma().read(SB_GDLEND), Some(32));
    assert_eq!(
        a_cab.board().irq().read(SB_ISTNRM).unwrap_or(0) & (1 << sb_nrm::G1_DMA_DONE),
        0
    );
    assert_eq!(
        u32::from_le_bytes([
            a_cab.board().main_ram().bytes()[0x8008],
            a_cab.board().main_ram().bytes()[0x8009],
            a_cab.board().main_ram().bytes()[0x800A],
            a_cab.board().main_ram().bytes()[0x800B],
        ]),
        0x0000_0200
    );
    assert_eq!(
        &a_cab.board().main_ram().bytes()[0x8020..0x8080],
        &[0u8; 96]
    );
}

fn build_cabinet_io_probe_rom(
    reply_dev0: u32,
    reply_dev1: u32,
    reply_cond0: u32,
    reply_cond1: u32,
    reply_port2: u32,
) -> Vec<u8> {
    const TABLE1: u32 = 0x0C01_0000;
    const TABLE2: u32 = 0x0C01_0400;
    let ft0_wire = FunctionSet::CONTROLLER.to_wire();
    let mut asm = Sh4Asm::new();

    let dev_req_0 = RawHeader {
        command: Command::DeviceRequest as u8,
        recipient: 0x20,
        sender: 0x00,
        payload_words: 0,
    };
    let dev_req_1 = RawHeader {
        command: Command::DeviceRequest as u8,
        recipient: 0x60,
        sender: 0x40,
        payload_words: 0,
    };
    asm.write32(0xA000_0000 | TABLE1, 0);
    asm.write32(0xA000_0000 | (TABLE1 + 4), reply_dev0);
    asm.write32(0xA000_0000 | (TABLE1 + 8), dev_req_0.to_word());
    asm.write32(0xA000_0000 | (TABLE1 + 12), (1 << 31) | (1 << 16));
    asm.write32(0xA000_0000 | (TABLE1 + 16), reply_dev1);
    asm.write32(0xA000_0000 | (TABLE1 + 20), dev_req_1.to_word());

    asm.write32(P2_MAPLE + SB_MDAPRO, 0x6155_404F);
    asm.write32(P2_MAPLE + SB_MSYS, 0x0200_0000);
    asm.write32(P2_MAPLE + SB_MDSTAR, TABLE1);
    asm.write32(P2_MAPLE + SB_MDEN, 1);
    asm.write32(P2_MAPLE + SB_MDST, 1);
    asm.load32(1, 0);
    asm.emit(0x2118);
    asm.emit(0x8BFC);
    asm.nop();
    asm.flush_pool();

    let cond_0 = RawHeader {
        command: Command::GetCondition as u8,
        recipient: 0x20,
        sender: 0x00,
        payload_words: 1,
    };
    let cond_1 = RawHeader {
        command: Command::GetCondition as u8,
        recipient: 0x60,
        sender: 0x40,
        payload_words: 1,
    };
    let cond_2 = RawHeader {
        command: Command::GetCondition as u8,
        recipient: 0xA0,
        sender: 0x80,
        payload_words: 1,
    };
    asm.write32(0xA000_0000 | TABLE2, 1);
    asm.write32(0xA000_0000 | (TABLE2 + 4), reply_cond0);
    asm.write32(0xA000_0000 | (TABLE2 + 8), cond_0.to_word());
    asm.write32(0xA000_0000 | (TABLE2 + 12), ft0_wire);
    asm.write32(0xA000_0000 | (TABLE2 + 16), (1 << 16) | 1);
    asm.write32(0xA000_0000 | (TABLE2 + 20), reply_cond1);
    asm.write32(0xA000_0000 | (TABLE2 + 24), cond_1.to_word());
    asm.write32(0xA000_0000 | (TABLE2 + 28), ft0_wire);
    asm.write32(0xA000_0000 | (TABLE2 + 32), (1 << 31) | (2 << 16) | 1);
    asm.write32(0xA000_0000 | (TABLE2 + 36), reply_port2);
    asm.write32(0xA000_0000 | (TABLE2 + 40), cond_2.to_word());
    asm.write32(0xA000_0000 | (TABLE2 + 44), ft0_wire);

    asm.write32(P2_MAPLE + SB_MDSTAR, TABLE2);
    asm.write32(P2_MAPLE + SB_MDST, 1);
    asm.load32(1, 0);
    asm.emit(0x2118);
    asm.emit(0x8BFC);
    asm.nop();
    asm.flush_pool();

    asm.mov_l_imm(0, P2_G2_IO + 0x280);
    asm.load8(3, 0);
    asm.mov_l_imm(5, P2_RAM + 0x300);
    asm.store8(5, 3);
    asm.write8(P2_G2_IO + 0x288, 0x05);
    asm.write8(P2_G2_IO + 0x288, 0x05);
    asm.mov_l_imm(0, P4_PDTRA);
    asm.load16(3, 0);
    asm.mov_l_imm(5, P2_RAM + 0x304);
    asm.store16(5, 3);
    asm.sleep_loop();
    asm.finish()
}

#[test]
fn atomiswave_cabinet_inputs_maple_ft0_g2_coins_and_dips() {
    const REPLY_DEV0: u32 = 0x0C01_1000;
    const REPLY_DEV1: u32 = 0x0C01_1100;
    const REPLY_COND0: u32 = 0x0C01_1200;
    const REPLY_COND1: u32 = 0x0C01_1300;
    const REPLY_PORT2: u32 = 0x0C01_1400;

    let ft0_wire = FunctionSet::CONTROLLER.to_wire();
    let rom = build_cabinet_io_probe_rom(
        REPLY_DEV0,
        REPLY_DEV1,
        REPLY_COND0,
        REPLY_COND1,
        REPLY_PORT2,
    );
    let regions = assemble_aw_regions(&rom, None, None);

    let mut system =
        Arcade::power_on(BoardId::Atomiswave, &regions, 0, None, NonZeroU64::MIN).unwrap();
    let mut held = CabinetInput::IDLE;
    held.players[0].bits = (1 << 4) | (1 << 6) | (1 << 8) | (1 << 9) | Player::START;
    held.players[1].bits = Player::UP | (1 << 5);
    held.switches.bits = Switch::COIN1 | Switch::COIN2 | Switch::SERVICE1 | Switch::TEST;
    system.arcade_set_inputs(held).unwrap();
    assert_eq!(system.machine().inputs(), held);

    run(&mut system, 30_000_000);

    let cab = cabinet(&system);
    let ram = cab.board().main_ram().bytes();
    let read_u32 = |phys: u32| {
        let off = (phys & 0x00FF_FFFF) as usize;
        u32::from_le_bytes([ram[off], ram[off + 1], ram[off + 2], ram[off + 3]])
    };

    assert_eq!(
        RawHeader::from_word(read_u32(REPLY_DEV0)).command,
        Command::DeviceStatus as u8
    );
    assert_eq!(
        RawHeader::from_word(read_u32(REPLY_COND0)).command,
        Command::DataTransfer as u8
    );
    assert_eq!(read_u32(REPLY_COND0 + 4), ft0_wire);
    let p0_word = read_u32(REPLY_COND0 + 8);
    let p0_mask = u16::try_from(p0_word & 0xFFFF).unwrap();
    let expected_p0: u16 = !((1 << 0) | (1 << 2) | (1 << 3) | (1 << 9) | (1 << 13) | (1 << 14));
    assert_eq!(p0_mask, expected_p0);
    assert_ne!(p0_mask & (1 << 8), 0, "Push 6 must stay released");

    assert_eq!(
        RawHeader::from_word(read_u32(REPLY_COND1)).command,
        Command::DataTransfer as u8
    );
    let p1_mask = u16::try_from(read_u32(REPLY_COND1 + 8) & 0xFFFF).unwrap();
    assert_eq!(p1_mask, !((1u16 << 1) | (1u16 << 4)));
    assert_eq!(read_u32(REPLY_PORT2), NO_RESPONSE);

    assert_eq!(ram[0x300], 0xFC);
    assert_eq!(cab.cabinet_io().coin_edges(), [1, 1, 0, 0]);
    assert_eq!(cab.cabinet_io().meter_edges(), [1, 0]);
    assert_eq!(cab.cabinet_io().lockouts(), 1);

    let pdtra_15k = u16::from_le_bytes([ram[0x304], ram[0x305]]);
    assert_eq!(pdtra_15k & 0x0300, 0x0200);

    let mut vga =
        Arcade::power_on(BoardId::Atomiswave, &regions, 1, None, NonZeroU64::MIN).unwrap();
    assert_ne!(vga.arcade_fingerprint(), system.arcade_fingerprint());
    run(&mut vga, 30_000_000);
    let vga_ram = cabinet(&vga).board().main_ram().bytes();
    let pdtra_31k = u16::from_le_bytes([vga_ram[0x304], vga_ram[0x305]]);
    assert_eq!(pdtra_31k & 0x0300, 0x0000);
}

#[test]
fn atomiswave_savestate_file_and_rewind_bit_identical_continuation() {
    let mut asm = Sh4Asm::new();
    asm.write8(P2_SRAM + 0x40, 0x99);
    emit_av_scene_and_sound(&mut asm);
    asm.sleep_loop();
    let regions = assemble_aw_regions(&asm.finish(), None, None);

    let boot =
        |dips: u8| Arcade::power_on(BoardId::Atomiswave, &regions, dips, None, NonZeroU64::MIN);

    let cut1 = 37_654_321;
    let cut2 = 64 * 858 * DOT_HALF_PERIOD + 50_000;

    let mut live = boot(0).unwrap();
    let mut held = CabinetInput::IDLE;
    held.players[0].bits = Player::START | (1 << 6);
    held.switches.bits = Switch::COIN1;
    live.arcade_set_inputs(held).unwrap();

    let first_half = run(&mut live, cut1);
    let mut scratch = live.state_scratch();
    let mut rewind = vec![0u8; live.arcade_positional_len()];
    live.arcade_encode(&mut rewind, &mut scratch).unwrap();
    let (size, count) = live.arcade_file_requirements(&mut scratch).unwrap();
    let mut file = vec![0u8; size];
    let len = live.arcade_save_file(&mut file, &mut scratch, &[]).unwrap();

    let second_half = run(&mut live, cut2);
    let mut final_ref = vec![0u8; size];
    let final_ref_len = live
        .arcade_save_file(&mut final_ref, &mut scratch, &[])
        .unwrap();

    let mut whole = boot(0).unwrap();
    whole.arcade_set_inputs(held).unwrap();
    let whole_out = run(&mut whole, cut2);
    let mut combined = Output::default();
    combined.frames.extend(first_half.frames);
    combined.frames.extend(second_half.frames.clone());
    combined.samples.extend(first_half.samples);
    combined.samples.extend(second_half.samples.clone());
    assert_eq!(combined, whole_out);

    live.arcade_decode(&rewind, &mut scratch).unwrap();
    assert_eq!(live.cut(), Time::arcade(cut1));
    assert_eq!(run(&mut live, cut2), second_half);

    let mut restored = boot(0).unwrap();
    let mut directory = Directory::new(count);
    restored
        .arcade_load_file(&file[..len], &mut scratch, &mut directory)
        .unwrap();
    assert_eq!(restored.cut(), Time::arcade(cut1));
    assert_eq!(restored.machine().inputs(), held);
    assert_eq!(restored.machine().nvram()[0x40], 0x99);
    assert_eq!(run(&mut restored, cut2), second_half);
    let mut final_restored = vec![0u8; size];
    let final_restored_len = restored
        .arcade_save_file(&mut final_restored, &mut scratch, &[])
        .unwrap();
    assert_eq!(
        final_ref[..final_ref_len],
        final_restored[..final_restored_len]
    );

    let mut wrong_dips = boot(1).unwrap();
    assert!(
        wrong_dips
            .arcade_load_file(&file[..len], &mut scratch, &mut directory)
            .is_err()
    );
    assert_eq!(wrong_dips.cut(), Time::arcade(0));
    assert_eq!(wrong_dips.machine().nvram()[0x40], 0x00);
}

#[test]
fn atomiswave_refuses_sets_it_cannot_run_and_invalid_configs() {
    static UNKNOWN_SET: RomSetDef = RomSetDef {
        regions: &[sets::ic23_region(), sets::cartridge_region(0x1000, 0xFF)],
        ..RomSetDef::empty("not_in_the_catalogue")
    };
    static UNKNOWN_GAME: GameDef = GameDef {
        title: "Cartridge without a key",
        driver: &atomiswave::DRIVER,
        set: &UNKNOWN_SET,
    };
    let nop: &[u8] = &[0x09, 0x00];
    let regions = assemble_aw_regions(nop, None, None);
    let with_program = assemble_aw_regions(nop, Some(nop), None);
    let with_data = assemble_aw_regions(nop, None, Some(nop));

    for cartridge in atomiswave::CARTRIDGES {
        assert_eq!(
            atomiswave::needs_network_board(&cartridge.game),
            cartridge.game.set.set_name == "xtrmhnt2"
        );
    }
    assert!(!atomiswave::needs_network_board(&atomiswave::NO_CARTRIDGE));
    assert!(!atomiswave::needs_network_board(
        &atomiswave::DIAGNOSTIC_GAME
    ));

    // A cartridge set without its images is not an empty slot, and an image
    // under the set of the empty slot is refused too.
    let unknown = StateError::IncompatibleOption(UNKNOWN_CARTRIDGE_OPTION);
    let network = StateError::IncompatibleOption(NETWORK_BOARD_OPTION);
    for (game, loaded, error) in [
        (&UNKNOWN_GAME, &with_program, unknown),
        (&UNKNOWN_GAME, &regions, unknown),
        (&sets::DOLPHIN.game, &with_program, StateError::Identity),
        (&sets::DOLPHIN.game, &regions, StateError::Identity),
        (&sets::XTRMHNT2.game, &regions, network),
        (&atomiswave::NO_CARTRIDGE, &with_program, unknown),
        (&atomiswave::NO_CARTRIDGE, &with_data, unknown),
    ] {
        assert_eq!(
            Arcade::from_game(game, loaded, &[0], None, NonZeroU64::MIN).err(),
            Some(error),
            "{}",
            game.set.set_name
        );
    }
    assert!(
        Arcade::from_game(
            &atomiswave::NO_CARTRIDGE,
            &regions,
            &[0],
            None,
            NonZeroU64::MIN
        )
        .is_ok()
    );
    assert_eq!(
        Arcade::power_on(BoardId::Atomiswave, &regions, 4, None, NonZeroU64::MIN).err(),
        Some(StateError::InvalidScalar)
    );
    assert_eq!(
        Arcade::power_on(
            BoardId::Atomiswave,
            &regions,
            0,
            Some(&vec![0u8; SRAM_BYTES - 1]),
            NonZeroU64::MIN,
        )
        .err(),
        Some(StateError::InvalidScalar)
    );

    let empty_layout = REGISTRY
        .resolve(REGISTRY.game("test_board").unwrap().set)
        .unwrap();
    let empty_regions = assemble_regions(&empty_layout, &[][..]).unwrap();
    assert_eq!(
        Arcade::power_on(
            BoardId::Atomiswave,
            &empty_regions,
            0,
            None,
            NonZeroU64::MIN
        )
        .err(),
        Some(StateError::Identity)
    );
}

/// A cut settles every clock, and the part after it does so again. A run with
/// many cuts must therefore give the same machine as one that leaves the clocks
/// behind between two events. In four windows the cuts come at every core clock,
/// so that every part there settles.
#[test]
fn atomiswave_clocks_left_behind_change_nothing() {
    const P2_LOG: u32 = P2_RAM + 0x0010_0000;
    let mut asm = Sh4Asm::new();
    emit_av_scene_and_sound(&mut asm);
    // A timer that runs, and a log of it and of the raster in main RAM.
    asm.write8(0xFFD8_0004, 1);
    asm.mov_l_imm(1, P2_CORE + reg::SPG_STATUS);
    asm.mov_l_imm(2, P2_LOG);
    asm.mov_l_imm(3, 0xFFD8_000C);
    asm.load32(0, 1);
    asm.store32(2, 0);
    asm.emit(0x7204); // add #4, r2
    asm.load32(0, 3);
    asm.store32(2, 0);
    asm.emit(0x7204); // add #4, r2
    asm.bra_back(8);
    asm.nop();
    let boot = boot_from_ram_trampoline(None, &asm.finish());
    let regions = assemble_aw_regions(&boot, None, None);
    // A field of the scene, and the copy of the program to main RAM before it.
    let end = 70 * 858 * DOT_HALF_PERIOD;
    let every = |cut: u64| {
        let fine = (cut / CORE_PERIOD) % 223_000 < 1_000;
        if fine { CORE_PERIOD } else { 997 * CORE_PERIOD }
    };
    let finish = |slice: &dyn Fn(u64) -> u64| {
        let mut system =
            Arcade::power_on(BoardId::Atomiswave, &regions, 0, None, NonZeroU64::MIN).unwrap();
        let mut output = Output::default();
        let mut cut = 0;
        while cut < end {
            cut = end.min(cut + slice(cut));
            let part = run(&mut system, cut);
            output.frames.extend(part.frames);
            output.samples.extend(part.samples);
        }
        let mut scratch = system.state_scratch();
        let (size, _) = system.arcade_file_requirements(&mut scratch).unwrap();
        let mut file = vec![0u8; size];
        let len = system
            .arcade_save_file(&mut file, &mut scratch, &[])
            .unwrap();
        file.truncate(len);
        (output, file, system)
    };
    let (whole_output, whole_file, whole) = finish(&|_| end);
    let (output, file, _) = finish(&every);
    assert_eq!(output, whole_output);
    let differ = file.iter().zip(&whole_file).position(|(a, b)| a != b);
    assert_eq!((differ, file.len()), (None, whole_file.len()));

    assert!(!whole_output.frames.is_empty());
    let log = &cabinet(&whole).board().main_ram().bytes()[0x0010_0000..];
    let word = |at: usize| &log[at..at + 4];
    assert_ne!(word(0x100), word(0x8000), "the raster moved on");
    assert_ne!(word(0x104), word(0x8004), "the timer moved on");
}

/// Waits in a loop for the blanking bit of `SPG_STATUS` to be set and then to
/// be clear, and logs the last value and the number of reads. `r1` has the
/// address of the register, `r2` the place in the log and `r3` the bit.
fn emit_blank_wait(asm: &mut Sh4Asm) {
    for branch in [0x89FB, 0x8BFB] {
        asm.load32(0, 1);
        asm.emit(0x7401); // add #1, r4
        asm.emit(0x2038); // tst r3, r0
        asm.emit(branch); // bt or bf to the load
    }
    for register in [0, 4] {
        asm.store32(2, register);
        asm.emit(0x7204); // add #4, r2
    }
}

/// The program runs from the boot flash. It polls the raster there, gives the
/// flash a program command, goes on fetching while the flash answers with its
/// status, and polls the raster again. The machine that leaves its clocks behind
/// must be the same at every cut as the one that settles them before each part.
#[test]
fn atomiswave_polls_and_flash_fetches_leave_the_clocks_behind_unseen() {
    const LOG: u32 = 0x0010_0000;
    const PROGRAMMED: u32 = 0x0001_0000;
    // A busy flash reads as `mov.b r0, @(0, r12)`: bit 7 inverted in both
    // bytes, and the toggle bit in the first.
    const STORE_TO: u32 = P2_RAM + 0x0020_0000;
    const SLED: usize = 2_000;
    // A little less than the time of a program operation, and never a whole
    // number of clocks. The run is 35 lines.
    const SLICE: u64 = 3_370_001;

    let mut asm = Sh4Asm::new();
    // The vertical blank is the lines 8 to 11, so that waits cross the end of
    // a line too.
    asm.write32(P2_CORE + reg::SPG_VBLANK, 0x000C_0008);
    asm.mov_l_imm(1, P2_CORE + reg::SPG_STATUS);
    asm.mov_l_imm(2, P2_RAM + LOG);
    asm.mov_l_imm(3, 0x800);
    asm.mov_l_imm(12, STORE_TO);
    for _ in 0..3 {
        emit_blank_wait(&mut asm);
    }
    // The command goes one byte at a time, with a fetch from the flash and a
    // raster poll between two of them.
    for (at, value) in [(0x555, 0xAA), (0x2AA, 0x55), (0x555, 0xA0)] {
        asm.mov_l_imm(5, 0xA000_0000 + at);
        asm.mov_l_imm(6, value);
        asm.store8(5, 6);
        emit_blank_wait(&mut asm);
    }
    asm.mov_l_imm(5, 0xA000_0000 + PROGRAMMED);
    asm.mov_l_imm(6, 0x5A);
    asm.flush_pool();
    asm.store8(5, 6);
    for _ in 0..SLED {
        asm.nop();
    }
    asm.load8(0, 5);
    asm.store32(2, 0);
    asm.emit(0x7204); // add #4, r2
    let again = asm.code.len();
    emit_blank_wait(&mut asm);
    let back = asm.code.len() + 2 - again;
    asm.bra_back(u16::try_from(back).unwrap());
    asm.nop();
    let regions = assemble_aw_regions(&asm.finish(), None, None);

    let power_on =
        || Arcade::power_on(BoardId::Atomiswave, &regions, 0, None, NonZeroU64::MIN).unwrap();
    let file = |system: &mut top_core::System<Arcade>| {
        let mut scratch = system.state_scratch();
        let (size, _) = system.arcade_file_requirements(&mut scratch).unwrap();
        let mut file = vec![0u8; size];
        let len = system
            .arcade_save_file(&mut file, &mut scratch, &[])
            .unwrap();
        file.truncate(len);
        file
    };
    let mut free = power_on();
    let mut settled = power_on();
    settle_atomiswave_each_part(&mut settled).unwrap();
    let mut busy_cuts = 0;
    for cut in 1..=350 {
        let until = cut * SLICE;
        assert_eq!(run(&mut free, until), run(&mut settled, until), "{cut}");
        let [a, b] = [&free, &settled].map(|system| cabinet(system).board());
        assert!(a.save_state() == b.save_state(), "the board at cut {cut}");
        let [a, b] = [a, b].map(|board| &board.main_ram().bytes()[LOG as usize..][..0x0011_0000]);
        assert!(a == b, "main RAM at cut {cut}");
        busy_cuts += usize::from(cabinet(&free).endpoints().boot_memory().is_busy());
        if cut % 70 == 0 {
            assert!(file(&mut free) == file(&mut settled), "the file at {cut}");
        }
    }
    assert_ne!(busy_cuts, 0, "a cut with the program operation in progress");

    let memory = cabinet(&free).endpoints().boot_memory();
    assert_eq!(memory.peek_flash_byte(PROGRAMMED), Some(0x5A));
    let ram = cabinet(&free).board().main_ram().bytes();
    let word = |at: u32| {
        let at = at as usize;
        u32::from_le_bytes(ram[at..at + 4].try_into().unwrap())
    };
    // Code ran from the busy flash, and the byte was there afterwards.
    assert_ne!(ram[0x0020_0000], 0);
    assert_eq!(word(LOG + 6 * 8), 0x5A);
    // The polls went on after the command, over different lines.
    let after = LOG + 6 * 8 + 4;
    assert_ne!(word(after) & 0x3FF, word(after + 8) & 0x3FF);
    assert!(word(after + 12) > word(after + 4));
}
