// SPDX-License-Identifier: MPL-2.0
//! End-to-end NAOMI M1 verification tests:
//! - SH-4 reset from 2 MiB `IC27` boot EPROM (read-only enforcement),
//! - Upper 16 MiB of 32 MiB main RAM + mirror check,
//! - Upper 8 MiB of 16 MiB CLX2 VRAM (wide + narrow `U-5841`) + TA render -> non-blank `FrameSink`,
//! - Upper 6 MiB of 8 MiB AICA wave RAM + ARM7DI -> non-silent 48 kHz `AudioSink`,
//! - G1 cartridge PIO (fixed/advancing + side-effect-free peek) & DMA into upper 16 MiB RAM,
//! - Refusal of a set by the devices that it declares, and of protected cartridge descriptors,
//! - the motherboard with an empty connector and the factory contents of its EEPROM,
//! - the MIE runs the diagnostic program of `firmware/naomi-mie-diag`: panel pins, its EEPROM and
//!   the JVS line to the Type 1 I/O board (buttons, coins without double-coin, DIPs),
//! - 32 KiB battery SRAM and dual independent `93C46` EEPROM persistence (mainboard ×16 & MIE ×8),
//! - Bit-identical savestate file and rewind round-trip, also in the middle of a Maple reply,
//! - an M2 cartridge board with its serial memory (`cart_m2`),
//! - a media board that starts with its game in memory (`gd_rom`),
//! - the external RAM of the MIE (`mie_ram`),
//! - channel 2 DMA transfers in a row (`channel_2`).

use super::{Output, every_executor_draws_the_same, run, run_balanced_beside_exact};
use crate::{
    Arcade, ArcadeExt, ArcadeMachine, BoardId, CabinetInput, CabinetSwitches as Switch, ChdEntry,
    ChdKind, GameDef, LoadOp, LoadedRegions, PlayerInput as Player, REGISTRY, RegionId, RomEntry,
    RomFlags, RomRegion, RomSetDef, Signature, assemble_regions,
    drivers::naomi::{
        self, DIMM_CONTENTS_OPTION, HEIGHT, MIE_PROGRAM_OPTION, NaomiG1, PROTECTED_CART_OPTION,
        Saves, WIDTH,
    },
};
use alloc::{boxed::Box, vec, vec::Vec};
use core::num::NonZeroU64;
use top_aica::common::{ARM_RESET, MASTER};
use top_arcade::romset::naomi as sets;
use top_arcade_naomi::{
    cart::{
        ADDR_AUTO_ADVANCE_BIT, Cartridge, CartridgeDescriptor, CartridgeImage, G1_TICKS_PER_UNIT,
        ProtectionDevice, ProtectionMaterial, REG_DMA_ADDR_HI, REG_DMA_ADDR_LO, REG_PIO_ADDR_HI,
        REG_PIO_ADDR_LO, REG_PIO_DATA,
    },
    io::{
        DEFAULT_EEPROM_TIMING, DOT_FULL_PERIOD, DOT_HALF_PERIOD, EEPROM_BYTES, HOST_SAMPLE_PERIOD,
        JVS_BROADCAST_ADDR, JVS_CMD_READ_COINS, JVS_CMD_READ_SWITCHES, JVS_CMD_RESET,
        JVS_CMD_RESET_ARG, JVS_CMD_SET_ADDR, JVS_REPORT_OK, JVS_STATUS_OK, MIE_GPIO5_DO_BIT,
        MIE_GPIO5_SERVICE2_N_BIT, SH4_EEPROM_CLK_BIT, SH4_EEPROM_CS_BIT, SH4_EEPROM_DI_BIT,
        decode_jvs_frame, encode_jvs_frame,
    },
    memory::SRAM_BYTES,
    mie::{JVS_SENSE_ADDRESSED_BIT, JVS_SENSE_FIXED_BITS},
};
use top_holly::{
    bus_dma::{
        G1Endpoint, G1Fault, G1Readiness, GDAPRO_KEY, Move, ProtectionRange, SB_GDAPRO, SB_GDDIR,
        SB_GDEN, SB_GDLEN, SB_GDLEND, SB_GDST, SB_GDSTAR,
    },
    core_regs as reg,
    maple::{NO_RESPONSE, RawHeader, SB_MDAPRO, SB_MDEN, SB_MDST, SB_MDSTAR, SB_MSYS},
    sb::{SB_ISTERR, SB_ISTNRM, error as sb_err, normal as sb_nrm},
};
use top_holly_board::BoardEndpoints;
use top_maple::frame::Command;
use top_state::{StateError, file::Directory};
use top_time::Time;

pub(super) mod blocks;
mod cart_cipher;
mod cart_m2;
pub(super) mod channel_2;
mod free_clocks;
mod gd_rom;
mod mie_ram;

const P2_BOOT: u32 = 0xA000_0000;
const P2_SRAM: u32 = 0xA020_0000;
const P2_MAPLE: u32 = 0xA05F_6C00;
const P2_CART: u32 = 0xA05F_7000;
const P2_G1: u32 = 0xA05F_7400;
const P2_CORE: u32 = 0xA05F_8000;
const P2_AICA: u32 = 0xA070_0000;
const P2_WAVE: u32 = 0xA080_0000;
const P2_VRAM64: u32 = 0xA400_0000;
const P2_VRAM32: u32 = 0xA500_0000;
const P2_RAM_LO: u32 = 0xAC00_0000;
const P2_RAM_HI: u32 = 0xAD00_0000;
const P2_RAM_MIRROR_LO: u32 = 0xAE00_0000;
const P2_RAM_MIRROR_HI: u32 = 0xAF00_0000;
const P4_QACR0: u32 = 0xFF00_0038;
const P4_PCTRA: u32 = 0xFF80_002C;
const P4_PDTRA: u32 = 0xFF80_0030;
const P4_TSTR: u32 = 0xFFD8_0004;
const P4_TCNT0: u32 = 0xFFD8_000C;

/// Compact project-authored SH-4 little-endian assembler for synthetic
/// NAOMI diagnostic `IC27` EPROM and cartridge programs.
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

/// Assemble custom synthetic NAOMI `LoadedRegions` through `REGISTRY` and `assemble_regions`,
/// with the diagnostic MIE program.
fn assemble_naomi_regions(boot_code: &[u8], cart_rom: Option<&[u8]>) -> LoadedRegions {
    assemble_with_mie_socket(boot_code, cart_rom, Some(sets::MIE_PROGRAM_BYTES))
}

/// The same with a MIE program region of `mie_len` bytes, or without one.
fn assemble_with_mie_socket(
    boot_code: &[u8],
    cart_rom: Option<&[u8]>,
    mie_len: Option<usize>,
) -> LoadedRegions {
    let mut regions = vec![sets::boot_eprom_region()];
    let mut entries = Vec::new();
    let mut files: Vec<(&str, &[u8])> = Vec::new();

    let boot_sig = Signature::of(boot_code);
    entries.push(RomEntry {
        name: "naomi_diag.ic27",
        region: sets::BOOT_EPROM,
        offset: 0,
        length: boot_code.len(),
        sha1: boot_sig.sha1,
        crc32: boot_sig.crc32,
        op: LoadOp::Raw,
        flags: RomFlags::NONE,
    });
    files.push(("naomi_diag.ic27", boot_code));

    if let Some(len) = mie_len {
        regions.push(sets::mie_program_region(len));
        let sig = Signature::of(sets::DIAGNOSTIC_MIE_BYTES);
        entries.push(RomEntry {
            name: "naomi_diag.mie",
            region: sets::MIE_PROGRAM,
            offset: 0,
            length: sets::DIAGNOSTIC_MIE_BYTES.len(),
            sha1: sig.sha1,
            crc32: sig.crc32,
            op: LoadOp::Raw,
            flags: RomFlags::NONE,
        });
        files.push(("naomi_diag.mie", sets::DIAGNOSTIC_MIE_BYTES));
    }

    if let Some(cart) = cart_rom {
        let len = cart.len().max(0x2000);
        regions.push(sets::cart_rom_region(len, 0xFF));
        let sig = Signature::of(cart);
        entries.push(RomEntry {
            name: "naomi_diag.cart",
            region: sets::CART_ROM,
            offset: 0,
            length: cart.len(),
            sha1: sig.sha1,
            crc32: sig.crc32,
            op: LoadOp::Raw,
            flags: RomFlags::NONE,
        });
        files.push(("naomi_diag.cart", cart));
    }

    let set = Box::leak(Box::new(RomSetDef {
        regions: Box::leak(regions.into_boxed_slice()),
        entries: Box::leak(entries.into_boxed_slice()),
        ..RomSetDef::empty("naomi_diag_custom")
    }));
    let layout = REGISTRY.resolve(set).unwrap();
    assemble_regions(&layout, files.as_slice()).unwrap()
}

fn cabinet(system: &top_core::System<Arcade>) -> &naomi::Cabinet {
    let ArcadeMachine::Naomi(c) = system.machine() else {
        panic!("expected NAOMI cabinet");
    };
    c
}

/// Copies `ram_code` into main RAM at `0xAC00_1000` and jumps there so G1 DMA
/// never triggers `G1_ROM_FLASH_ACCESS_DURING_DMA` against `IC27` fetches.
fn boot_from_ram_trampoline(prefix: Option<&mut Sh4Asm>, ram_code: &[u8]) -> Vec<u8> {
    let mut owned = Sh4Asm::new();
    let boot = prefix.unwrap_or(&mut owned);
    for (i, chunk) in ram_code.chunks(4).enumerate() {
        let mut word = [0u8; 4];
        word[..chunk.len()].copy_from_slice(chunk);
        boot.write32(
            P2_RAM_LO + 0x1000 + u32::try_from(i * 4).unwrap(),
            u32::from_le_bytes(word),
        );
        if i % 24 == 23 {
            boot.flush_pool();
        }
    }
    boot.mov_l_imm(7, P2_RAM_LO + 0x1000);
    boot.jmp(7);
    boot.nop();
    boot.flush_pool();
    let mut out = Vec::with_capacity(boot.code.len() * 2);
    for &word in &boot.code {
        out.extend_from_slice(&word.to_le_bytes());
    }
    out
}

/// Emits a 64x32 RGB565 blue background + orange opaque TA triangle scene
/// placed strictly in the UPPER 8 MiB of 16 MiB CLX2 VRAM (`0x0090_0000..=0x00CF_FFFF`).
fn emit_upper_vram_ta_scene(asm: &mut Sh4Asm) {
    const PARAMS: u32 = 0x0090_0000;
    const LISTS: u32 = 0x00A0_0000;
    const REGIONS: u32 = 0x00B0_0000;
    const FRAME: u32 = 0x00C0_0000;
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
        (reg::SPG_LOAD, (0x3F << 16) | 0x0359),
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

/// Installs an ARM7DI counter writing to UPPER 8 MiB wave RAM (`0x0060_1000`)
/// and a looping 16-bit PCM tone located in UPPER 8 MiB wave RAM (`0x0030_4000`).
fn emit_upper_wave_ram_aica_audio(asm: &mut Sh4Asm) {
    let arm_prog: [u32; 5] = [
        0xE59F_0008, // LDR r0, [pc, #8]
        0xE281_1001, // ADD r1, r1, #1
        0xE580_1000, // STR r1, [r0]
        0xEAFF_FFFC, // B .-8
        0x0060_1000, // upper 6 MiB wave RAM counter (above DC's 2 MiB!)
    ];
    for (i, &w) in arm_prog.iter().enumerate() {
        asm.write32(P2_WAVE + u32::try_from(i * 4).unwrap(), w);
    }
    // Sample table at 3 MiB + 16 KiB (`0x0030_4000`) inside 8 MiB wave RAM.
    for i in 0..16u32 {
        let s: u16 = 0x1800 + u16::try_from(i * 0x80).unwrap();
        asm.write16(P2_WAVE + 0x0030_4000 + i * 2, s);
    }
    asm.flush_pool();

    // Common reg 0x2800: 8 MiB memory bit (bit 9) + max master volume (0xF).
    asm.write32(P2_AICA + MASTER, 0x020F);
    asm.write32(P2_AICA + 0x04, 0x4000); // SA[15:0]
    asm.write32(P2_AICA + 0x08, 0);
    asm.write32(P2_AICA + 0x0C, 16);
    asm.write32(P2_AICA + 0x10, 0x001F);
    asm.write32(P2_AICA + 0x18, 0x0000);
    asm.write32(P2_AICA + 0x24, 0x0F00);
    asm.write32(P2_AICA + 0x28, 0x0024);
    // KYONEX | KYONB | LPCTL | SA[22:16] = 0x30 -> 0x0030_4000.
    asm.write32(P2_AICA, 0xC230);
    asm.write32(P2_AICA + ARM_RESET, 0);
    asm.flush_pool();
}

/// Probes 32 MiB main RAM (including upper 16 MiB + mirrors), read-only IC27
/// EPROM, 32 KiB SRAM, 16 MiB wide/narrow VRAM (`U-5841`), and 8 MiB wave RAM.
fn emit_naomi_memory_probes(asm: &mut Sh4Asm) {
    // Attempt write to read-only IC27 EPROM (must be ignored).
    asm.write8(P2_BOOT + 0x1000, 0x44);

    // 32 MiB main RAM: byte 0, 16 MiB mark (distinct from 0!), last byte of 32 MiB, and mirrors.
    asm.write8(P2_RAM_LO, 0x11);
    asm.write8(P2_RAM_HI, 0x22);
    asm.write8(P2_RAM_HI + 0x00FF_FFFF, 0x33);
    for (src, dst_off) in [
        (P2_RAM_LO, 0x100),
        (P2_RAM_HI, 0x101),
        (P2_RAM_HI + 0x00FF_FFFF, 0x102),
        (P2_RAM_MIRROR_LO, 0x103),
        (P2_RAM_MIRROR_HI, 0x104),
    ] {
        asm.mov_l_imm(0, src);
        asm.load8(3, 0);
        asm.mov_l_imm(0, P2_RAM_LO + dst_off);
        asm.store8(0, 3);
    }
    asm.flush_pool();

    // 32 KiB direct battery SRAM.
    asm.mov_l_imm(0, P2_SRAM);
    asm.load8(3, 0);
    asm.mov_l_imm(0, P2_RAM_LO + 0x105);
    asm.store8(0, 3);
    asm.write8(P2_SRAM + 0x7FFF, 0x7E);
    asm.mov_l_imm(0, P2_SRAM + 0x7FFF);
    asm.load8(3, 0);
    asm.mov_l_imm(0, P2_RAM_LO + 0x106);
    asm.store8(0, 3);

    // 16 MiB CLX2 VRAM wide + narrow page/bank mapping (U-5841).
    asm.write16(P2_VRAM64, 0x1234);
    asm.write16(P2_VRAM64 + 0x00FF_FFFE, 0xBEEF);
    asm.write16(P2_VRAM32 + 0x0040_0000, 0x5678); // page 0 bank 1 -> wide +0x0000_0004
    asm.write16(P2_VRAM32 + 0x0080_0000, 0x9ABC); // page 1 bank 0 -> wide +0x0080_0000
    asm.write16(P2_VRAM32 + 0x00C0_0000, 0xDEF0); // page 1 bank 1 -> wide +0x0080_0004
    for (src, dst_off) in [
        (P2_VRAM64, 0x110),
        (P2_VRAM64 + 0x00FF_FFFE, 0x112),
        (P2_VRAM64 + 4, 0x114),
        (P2_VRAM64 + 0x0080_0000, 0x116),
        (P2_VRAM64 + 0x0080_0004, 0x118),
    ] {
        asm.mov_l_imm(0, src);
        asm.load16(3, 0);
        asm.mov_l_imm(0, P2_RAM_LO + dst_off);
        asm.store16(0, 3);
    }
    asm.flush_pool();

    // 8 MiB AICA wave RAM: byte 0, 2 MiB mark (distinct!), last byte of 8 MiB.
    asm.write8(P2_WAVE + 0x2000, 0x3C);
    asm.write8(P2_WAVE + 0x0020_2000, 0x5E);
    asm.write8(P2_WAVE + 0x007F_FFFF, 0xC3);
    for (src, dst_off) in [
        (P2_WAVE + 0x2000, 0x120),
        (P2_WAVE + 0x0020_2000, 0x121),
        (P2_WAVE + 0x007F_FFFF, 0x122),
    ] {
        asm.mov_l_imm(0, src);
        asm.load8(3, 0);
        asm.mov_l_imm(0, P2_RAM_LO + dst_off);
        asm.store8(0, 3);
    }
    asm.flush_pool();
}

#[test]
fn naomi_render_goes_to_the_executor_of_the_run() {
    let mut asm = Sh4Asm::new();
    emit_upper_vram_ta_scene(&mut asm);
    emit_upper_wave_ram_aica_audio(&mut asm);
    asm.sleep_loop();
    let regions = assemble_naomi_regions(&asm.finish(), None);
    let boot = || Arcade::power_on(BoardId::Naomi, &regions, 1, None, NonZeroU64::MIN).unwrap();
    every_executor_draws_the_same(&boot, 64 * 858 * DOT_HALF_PERIOD + 100_000);
}

#[test]
fn naomi_m1_reset_32mib_ram_16mib_vram_ta_render_8mib_aica_audio() {
    let mut asm = Sh4Asm::new();
    emit_naomi_memory_probes(&mut asm);
    emit_upper_vram_ta_scene(&mut asm);
    emit_upper_wave_ram_aica_audio(&mut asm);
    asm.sleep_loop();

    let regions = assemble_naomi_regions(&asm.finish(), None);
    let mut initial_sram = vec![0u8; SRAM_BYTES];
    initial_sram[0] = 0x42;
    let mut system = Arcade::power_on(
        BoardId::Naomi,
        &regions,
        1,
        Some(&initial_sram),
        NonZeroU64::MIN,
    )
    .unwrap();
    assert_eq!(cabinet(&system).board().sh4().cpu.regs.pc, 0xA000_0000);

    let field_ticks = 64 * 858 * DOT_HALF_PERIOD;
    let out = run(&mut system, field_ticks + 100_000);

    let cab = cabinet(&system);
    assert_eq!(cab.boot_memory().state().ignored_boot_rom_writes, 1);
    assert_eq!(cab.boot_memory().boot_rom_bytes()[0x1000], 0xFF);

    let ram = cab.board().main_ram().bytes();
    assert_eq!(ram.len(), 32 * 1024 * 1024);
    assert_eq!(ram[0x100], 0x11);
    assert_eq!(ram[0x101], 0x22);
    assert_eq!(ram[0x102], 0x33);
    assert_eq!(ram[0x103], 0x11);
    assert_eq!(ram[0x104], 0x22);
    assert_eq!(ram[0x105], 0x42);
    assert_eq!(ram[0x106], 0x7E);

    assert_eq!(cab.board().vram().len(), 16 * 1024 * 1024);
    assert_eq!(u16::from_le_bytes([ram[0x110], ram[0x111]]), 0x1234);
    assert_eq!(u16::from_le_bytes([ram[0x112], ram[0x113]]), 0xBEEF);
    assert_eq!(u16::from_le_bytes([ram[0x114], ram[0x115]]), 0x5678);
    assert_eq!(u16::from_le_bytes([ram[0x116], ram[0x117]]), 0x9ABC);
    assert_eq!(u16::from_le_bytes([ram[0x118], ram[0x119]]), 0xDEF0);

    assert_eq!(cab.board().wave_ram().len(), 8 * 1024 * 1024);
    assert_eq!(ram[0x120], 0x3C);
    assert_eq!(ram[0x121], 0x5E);
    assert_eq!(ram[0x122], 0xC3);

    assert_eq!(system.machine().nvram().len(), SRAM_BYTES);
    assert_eq!(system.machine().nvram()[0], 0x42);
    assert_eq!(system.machine().nvram()[0x7FFF], 0x7E);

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

    let wave = cab.board().wave_ram().bytes();
    let arm_count = u32::from_le_bytes([
        wave[0x0060_1000],
        wave[0x0060_1001],
        wave[0x0060_1002],
        wave[0x0060_1003],
    ]);
    assert!(arm_count > 100);
}

fn build_g1_pio_dma_boot_rom() -> Vec<u8> {
    let mut boot = Sh4Asm::new();
    boot.write16(P2_CART + u32::from(REG_PIO_ADDR_HI), 0x0000);
    boot.write16(P2_CART + u32::from(REG_PIO_ADDR_LO), 0x0000);
    boot.mov_l_imm(0, P2_CART + u32::from(REG_PIO_DATA));
    boot.load16(3, 0);
    boot.load16(4, 0);
    boot.mov_l_imm(5, P2_RAM_LO + 0x200);
    boot.store16(5, 3);
    boot.mov_l_imm(5, P2_RAM_LO + 0x202);
    boot.store16(5, 4);
    boot.write16(
        P2_CART + u32::from(REG_PIO_ADDR_HI),
        u16::try_from(ADDR_AUTO_ADVANCE_BIT >> 16).unwrap(),
    );
    boot.write16(P2_CART + u32::from(REG_PIO_ADDR_LO), 0x0002);
    boot.mov_l_imm(0, P2_CART + u32::from(REG_PIO_DATA));
    boot.load16(3, 0);
    boot.load16(4, 0);
    boot.mov_l_imm(5, P2_RAM_LO + 0x204);
    boot.store16(5, 3);
    boot.mov_l_imm(5, P2_RAM_LO + 0x206);
    boot.store16(5, 4);
    boot.flush_pool();

    let mut ram_loader = Sh4Asm::new();
    ram_loader.write32(
        P2_G1 + SB_GDAPRO,
        ProtectionRange::encode(GDAPRO_KEY, 0x40, 0x5F),
    );
    ram_loader.write16(
        P2_CART + u32::from(REG_DMA_ADDR_HI),
        u16::try_from(ADDR_AUTO_ADVANCE_BIT >> 16).unwrap(),
    );
    ram_loader.write16(P2_CART + u32::from(REG_DMA_ADDR_LO), 0x0100);
    ram_loader.write32(P2_G1 + SB_GDSTAR, 0x0D00_4000);
    ram_loader.write32(P2_G1 + SB_GDLEN, 128);
    ram_loader.write32(P2_G1 + SB_GDDIR, 1);
    ram_loader.write32(P2_G1 + SB_GDEN, 1);
    ram_loader.write32(P2_G1 + SB_GDST, 1);
    ram_loader.load32(1, 0);
    ram_loader.emit(0x2118);
    ram_loader.emit(0x8BFC);
    ram_loader.nop();
    ram_loader.flush_pool();

    ram_loader.write16(P2_CART + u32::from(REG_DMA_ADDR_HI), 0x0000);
    ram_loader.write16(P2_CART + u32::from(REG_DMA_ADDR_LO), 0x0000);
    ram_loader.write32(P2_G1 + SB_GDSTAR, 0x0D00_4400);
    ram_loader.write32(P2_G1 + SB_GDLEN, 32);
    ram_loader.write32(P2_G1 + SB_GDDIR, 1);
    ram_loader.write32(P2_G1 + SB_GDEN, 1);
    ram_loader.write32(P2_G1 + SB_GDST, 1);
    ram_loader.load32(1, 0);
    ram_loader.emit(0x2118);
    ram_loader.emit(0x8BFC);
    ram_loader.nop();

    ram_loader.mov_l_imm(6, P2_RAM_HI + 0x4000);
    ram_loader.jmp(6);
    ram_loader.nop();

    boot_from_ram_trampoline(Some(&mut boot), &ram_loader.finish())
}

#[test]
fn naomi_m1_g1_cartridge_pio_dma_into_upper_ram_and_handoff() {
    let mut cart_code = Sh4Asm::new();
    cart_code.write32(P2_RAM_HI + 0x5000, 0xCAFE_BABE);
    cart_code.sleep_loop();
    let cart_stub = cart_code.finish();
    assert!(cart_stub.len() <= 0x80);

    let mut cart_rom = vec![0xAAu8; 0x2000];
    cart_rom[0..8].copy_from_slice(&[0x34, 0x12, 0x78, 0x56, 0xBC, 0x9A, 0xF0, 0xDE]);
    cart_rom[0x100..0x100 + cart_stub.len()].copy_from_slice(&cart_stub);

    let regions = assemble_naomi_regions(&build_g1_pio_dma_boot_rom(), Some(&cart_rom));
    let mut system = Arcade::power_on(BoardId::Naomi, &regions, 1, None, NonZeroU64::MIN).unwrap();
    run(&mut system, 25_000_000);

    let cab = cabinet(&system);
    let pio_before = cab.cartridge().state().pio_addr;
    assert_eq!(
        cab.endpoints().peek_g1_reg(u32::from(REG_PIO_DATA), 2),
        0xDEF0
    );
    assert_eq!(cab.cartridge().state().pio_addr, pio_before);

    let ram = cab.board().main_ram().bytes();
    assert_eq!(u16::from_le_bytes([ram[0x200], ram[0x201]]), 0x1234);
    assert_eq!(u16::from_le_bytes([ram[0x202], ram[0x203]]), 0x1234);
    assert_eq!(u16::from_le_bytes([ram[0x204], ram[0x205]]), 0x5678);
    assert_eq!(u16::from_le_bytes([ram[0x206], ram[0x207]]), 0x9ABC);

    let upper = 0x0100_0000usize;
    assert_eq!(
        &ram[upper + 0x4000..upper + 0x4000 + cart_stub.len()],
        &cart_stub[..]
    );
    assert_eq!(
        u32::from_le_bytes([
            ram[upper + 0x5000],
            ram[upper + 0x5001],
            ram[upper + 0x5002],
            ram[upper + 0x5003],
        ]),
        0xCAFE_BABE
    );
    for chunk in ram[upper + 0x4400..upper + 0x4420].chunks_exact(2) {
        assert_eq!(chunk, &[0x34, 0x12]);
    }
    assert_ne!(
        cab.board().irq().read(SB_ISTNRM).unwrap_or(0) & (1 << sb_nrm::G1_DMA_DONE),
        0
    );
    assert_eq!(cab.board().irq().read(SB_ISTERR).unwrap_or(0), 0);
}

#[test]
fn naomi_m1_g1_dma_denied_and_reverse_failures() {
    let cart_rom = vec![0xAAu8; 0x2000];

    let mut denied = Sh4Asm::new();
    denied.write32(
        P2_G1 + SB_GDAPRO,
        ProtectionRange::encode(GDAPRO_KEY, 0x40, 0x40),
    );
    denied.write32(P2_G1 + SB_GDSTAR, 0x0D00_0000);
    denied.write32(P2_G1 + SB_GDLEN, 32);
    denied.write32(P2_G1 + SB_GDDIR, 1);
    denied.write32(P2_G1 + SB_GDEN, 1);
    denied.write32(P2_G1 + SB_GDST, 1);
    denied.sleep_loop();
    let denied_regions = assemble_naomi_regions(&denied.finish(), Some(&cart_rom));
    let mut denied_sys =
        Arcade::power_on(BoardId::Naomi, &denied_regions, 1, None, NonZeroU64::MIN).unwrap();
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

    let mut rev_ram = Sh4Asm::new();
    rev_ram.write32(
        P2_G1 + SB_GDAPRO,
        ProtectionRange::encode(GDAPRO_KEY, 0x40, 0x5F),
    );
    rev_ram.write32(P2_G1 + SB_GDSTAR, 0x0C00_7000);
    rev_ram.write32(P2_G1 + SB_GDLEN, 32);
    rev_ram.write32(P2_G1 + SB_GDDIR, 0);
    rev_ram.write32(P2_G1 + SB_GDEN, 1);
    rev_ram.write32(P2_G1 + SB_GDST, 1);
    rev_ram.sleep_loop();
    let rev_boot = boot_from_ram_trampoline(None, &rev_ram.finish());
    let rev_regions = assemble_naomi_regions(&rev_boot, Some(&cart_rom));
    let mut rev_sys =
        Arcade::power_on(BoardId::Naomi, &rev_regions, 1, None, NonZeroU64::MIN).unwrap();
    run(&mut rev_sys, G1_TICKS_PER_UNIT * 4);
    assert_eq!(cabinet(&rev_sys).board().bus_dma().read(SB_GDLEND), Some(0));
    assert_eq!(
        cabinet(&rev_sys).board().irq().read(SB_ISTNRM).unwrap_or(0) & (1 << sb_nrm::G1_DMA_DONE),
        0
    );
}

#[test]
fn naomi_m1_refuses_protected_cartridges_and_invalid_configs() {
    let diag_regions = assemble_naomi_regions(&[0x09, 0x00], None);

    for desc in [
        CartridgeDescriptor::m1(ProtectionDevice::M1Actel, ProtectionMaterial::Missing),
        CartridgeDescriptor::m2(
            ProtectionDevice::Sega315_5881,
            ProtectionDevice::Sega315_5881,
            ProtectionMaterial::VerifiedLocal,
        ),
        CartridgeDescriptor::m4(
            ProtectionDevice::Pic16c622a,
            ProtectionMaterial::VerifiedLocal,
        ),
        CartridgeDescriptor::m4(
            ProtectionDevice::Pic16c621a,
            ProtectionMaterial::ReadoutOnly,
        ),
    ] {
        let mut img = CartridgeImage::new(desc, 0x1000, 0xFF).unwrap();
        img.place_socket(0, vec![0x55; 0x1000].into_boxed_slice())
            .unwrap();
        let g1 = NaomiG1::new(Cartridge::new(img));
        let req = Move {
            memory: 0x0C00_1000,
            device: 0,
            to_memory: true,
        };
        assert_eq!(
            g1.readiness(req),
            G1Readiness::Error(G1Fault::EndpointFault)
        );
        let mut out = [0x99u8; 32];
        assert_eq!(g1.peek_unit(req, &mut out), 0);
    }

    assert_eq!(
        Arcade::power_on(BoardId::Naomi, &diag_regions, 16, None, NonZeroU64::MIN).err(),
        Some(StateError::InvalidScalar)
    );
    assert_eq!(
        Arcade::power_on(
            BoardId::Naomi,
            &diag_regions,
            1,
            Some(&[0u8; 16]),
            NonZeroU64::MIN,
        )
        .err(),
        Some(StateError::InvalidScalar)
    );
    assert_eq!(
        Arcade::from_naomi(
            &naomi::NO_CARTRIDGE,
            &diag_regions,
            1,
            Saves {
                eeprom_main: Some(&[0u8; 64]),
                ..Default::default()
            },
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
        Arcade::power_on(BoardId::Naomi, &empty_regions, 1, None, NonZeroU64::MIN).err(),
        Some(StateError::Identity)
    );
}

/// A game whose set has these regions, entries and disks.
fn declared_game(set: RomSetDef) -> &'static GameDef {
    Box::leak(Box::new(GameDef {
        title: "Declared population",
        driver: &naomi::DRIVER,
        set: Box::leak(Box::new(set)),
    }))
}

/// A region of a device without a usable image, as a recipe declares it.
fn missing_device(id: RegionId) -> (RomRegion, RomEntry) {
    let region = RomRegion {
        id,
        length: 4,
        erased: 0,
    };
    let entry = RomEntry {
        name: "device.key",
        region: id,
        offset: 0,
        length: 4,
        sha1: [0; 20],
        crc32: 0,
        op: LoadOp::Raw,
        flags: RomFlags::NO_DUMP,
    };
    (region, entry)
}

#[test]
fn naomi_refuses_a_set_by_the_devices_that_it_declares() {
    let start = |game, regions: &LoadedRegions| {
        Arcade::from_game(game, regions, &[1], None, NonZeroU64::MIN).err()
    };
    let refused = |id| {
        let option = match id {
            sets::GD_DISK => DIMM_CONTENTS_OPTION,
            _ => PROTECTED_CART_OPTION,
        };
        Some(StateError::IncompatibleOption(option))
    };
    let plain = assemble_naomi_regions(&[0x09, 0x00], Some(&[0x55; 0x40]));
    let cartridge = [sets::cart_rom_region(0x2000, 0xFF)];

    // The name of the set takes no part: only its population does.
    for name in ["mvsc2", "naomi_diag"] {
        let game = declared_game(RomSetDef {
            regions: Box::leak(Box::new(cartridge)),
            ..RomSetDef::empty(name)
        });
        assert_eq!(start(game, &plain), None, "{name}");
    }

    for id in [
        sets::CART_KEY,
        sets::SECURITY_PIC,
        sets::DIMM_FLASH,
        sets::GD_DISK,
        sets::IO_MCU_PROGRAM,
        RegionId::Other(0x7FFF),
    ] {
        let (region, entry) = missing_device(id);
        let set = RomSetDef {
            regions: Box::leak(Box::new([cartridge[0], region])),
            entries: Box::leak(Box::new([entry])),
            ..RomSetDef::empty("naomi_diag_device")
        };
        // The set declares the device, but no file supplies it. The regions of
        // another set do not make it run.
        assert_eq!(start(declared_game(set), &plain), refused(id), "{id:?}");
        // A set that the game depends on declares it: only the regions say so.
        let layout = REGISTRY.resolve(declared_game(set).set).unwrap();
        let regions = assemble_regions(&layout, &[][..]).unwrap();
        let started = start(&naomi::DIAGNOSTIC_GAME, &regions);
        assert_eq!(started, refused(id), "{id:?}");
    }

    // A disk is not a memory region.
    let disk = RomSetDef {
        regions: Box::leak(Box::new([sets::boot_eprom_region()])),
        disks: Box::leak(Box::new([ChdEntry {
            region: sets::GD_DISK,
            name: "disk",
            sha1: [0; 20],
            kind: ChdKind::GdRom,
            flags: RomFlags::NONE,
            writable: false,
        }])),
        ..RomSetDef::empty("naomi_diag_disk")
    };
    let refused = refused(sets::GD_DISK);
    assert_eq!(start(declared_game(disk), &plain), refused);
    let layout = REGISTRY.resolve(declared_game(disk).set).unwrap();
    let regions = assemble_regions(&layout, &[][..]).unwrap();
    assert_eq!(start(&naomi::NO_CARTRIDGE, &regions), refused);
}

#[test]
fn naomi_runs_with_an_empty_cartridge_connector() {
    let mut boot = Sh4Asm::new();
    boot.write16(P2_CART + u32::from(REG_PIO_ADDR_HI), 0);
    boot.write16(P2_CART + u32::from(REG_PIO_ADDR_LO), 0);
    boot.mov_l_imm(0, P2_CART + u32::from(REG_PIO_DATA));
    boot.load16(3, 0);
    boot.mov_l_imm(5, P2_RAM_LO + 0x300);
    boot.store16(5, 3);
    emit_done(&mut boot);
    let regions = assemble_naomi_regions(&boot.finish(), None);
    let mut system =
        Arcade::from_game(&naomi::NO_CARTRIDGE, &regions, &[1], None, NonZeroU64::MIN).unwrap();
    run_until_done(&mut system);
    assert_eq!(main_ram_word(&system, 0x0C00_0300) & 0xFFFF, 0xFFFF);

    // A cartridge set that lost its images is not an empty connector.
    assert_eq!(
        Arcade::from_game(
            &naomi::DIAGNOSTIC_GAME,
            &regions,
            &[1],
            None,
            NonZeroU64::MIN,
        )
        .err(),
        Some(StateError::Identity)
    );
}

#[test]
fn naomi_refuses_a_set_without_its_mie_program() {
    let boot = |mie_len| {
        let regions = assemble_with_mie_socket(&[0x09, 0x00], None, mie_len);
        Arcade::power_on(BoardId::Naomi, &regions, 1, None, NonZeroU64::MIN).err()
    };
    assert_eq!(boot(Some(sets::MIE_PROGRAM_BYTES)), None);
    // No program, and a socket that is not the 2 KiB of the part.
    for mie_len in [None, Some(sets::MIE_PROGRAM_BYTES / 2)] {
        assert_eq!(
            boot(mie_len),
            Some(StateError::IncompatibleOption(MIE_PROGRAM_OPTION))
        );
    }
    assert!(MIE_PROGRAM_OPTION.contains("315-6146.bin"));
}

/// Commands of `firmware/naomi-mie-diag`.
const MIE_PANEL: u8 = 0xD0;
const MIE_EEPROM_READ: u8 = 0xD1;
const MIE_EEPROM_WRITE: u8 = 0xD2;
const MIE_JVS_SEND: u8 = 0xD3;
const MIE_JVS_FETCH: u8 = 0xD4;

/// Where a boot program says that it has finished, and `1 ms` of ticks.
const DONE_FLAG: u32 = 0x0C01_F000;
const MILLISECOND: u64 = 529_200_000;

/// A Maple request to the MIE: the header, then `payload` in whole words.
fn mie_request(command: u8, payload: &[u8]) -> Vec<u32> {
    let mut words = vec![
        RawHeader {
            command,
            recipient: 0x20,
            sender: 0x00,
            payload_words: u8::try_from(payload.len().div_ceil(4)).unwrap(),
        }
        .to_word(),
    ];
    for chunk in payload.chunks(4) {
        let mut b = [0u8; 4];
        b[..chunk.len()].copy_from_slice(chunk);
        words.push(u32::from_le_bytes(b));
    }
    words
}

/// Enables the Maple host with a `1.31 ms` timeout.
fn emit_maple_enable(asm: &mut Sh4Asm) {
    emit_maple_enable_with_timeout(asm, 0xFFFF);
}

/// Enables the Maple host with a timeout of `units` of `20 ns`.
fn emit_maple_enable_with_timeout(asm: &mut Sh4Asm, units: u16) {
    asm.write32(P2_MAPLE + SB_MDAPRO, 0x6155_405F);
    asm.write32(P2_MAPLE + SB_MSYS, u32::from(units) << 16);
    asm.write32(P2_MAPLE + SB_MDEN, 1);
}

/// Writes a Maple command table and points the host at it.
fn emit_maple_table(asm: &mut Sh4Asm, table_phys: u32, entries: &[(u8, u32, Vec<u32>)]) {
    let mut off = 0u32;
    for (idx, (port, reply_phys, frame_words)) in entries.iter().enumerate() {
        let is_last = idx + 1 == entries.len();
        let word_count = u32::try_from(frame_words.len() - 1).unwrap();
        let desc = (u32::from(is_last) << 31) | (u32::from(*port) << 16) | word_count;
        asm.write32(0xA000_0000 | (table_phys + off), desc);
        asm.write32(0xA000_0000 | (table_phys + off + 4), *reply_phys);
        for (w_idx, &w) in frame_words.iter().enumerate() {
            asm.write32(
                0xA000_0000 | (table_phys + off + 8 + u32::try_from(w_idx * 4).unwrap()),
                w,
            );
            if w_idx % 8 == 7 {
                asm.flush_pool();
            }
        }
        off += 8 + u32::try_from(frame_words.len() * 4).unwrap();
        asm.flush_pool();
    }
    asm.write32(P2_MAPLE + SB_MDSTAR, table_phys);
    asm.flush_pool();
}

/// Starts the Maple host and waits for the end of its table.
fn emit_maple_start(asm: &mut Sh4Asm) {
    asm.write32(P2_MAPLE + SB_MDST, 1);
    asm.load32(1, 0);
    asm.emit(0x2118); // TST r1, r1
    asm.emit(0x8BFC); // BF to the load
    asm.nop();
}

fn emit_maple_table_run(asm: &mut Sh4Asm, table_phys: u32, entries: &[(u8, u32, Vec<u32>)]) {
    emit_maple_table(asm, table_phys, entries);
    emit_maple_start(asm);
    asm.flush_pool();
}

/// Sends a JVS packet through the MIE. The MIE acknowledges the request at
/// `ack` before the I/O board answers.
fn emit_jvs_send(asm: &mut Sh4Asm, table_phys: u32, wire: &[u8], ack: u32) {
    let mut payload = vec![u8::try_from(wire.len()).unwrap()];
    payload.extend_from_slice(wire);
    let request = mie_request(MIE_JVS_SEND, &payload);
    emit_maple_table_run(asm, table_phys, &[(0, ack, request)]);
}

/// Waits until the I/O board has sent its whole answer, then asks the MIE for
/// the received JVS bytes. They reach the MIE one at a time.
fn emit_jvs_fetch(asm: &mut Sh4Asm, table_phys: u32, reply: u32) {
    // Channel 0 of the timer counts from 30,000 to zero in 2.4 ms.
    asm.write8(P4_TSTR, 0);
    asm.write32(P4_TCNT0, 30_000);
    asm.write8(P4_TSTR, 1);
    asm.mov_l_imm(0, P4_TCNT0);
    asm.load32(1, 0);
    asm.emit(0x4111); // CMP/PZ r1: the count goes from zero to TCOR, all ones
    asm.emit(0x89FC); // BT to the load
    asm.nop();
    asm.flush_pool();
    let request = mie_request(MIE_JVS_FETCH, &[]);
    emit_maple_table_run(asm, table_phys, &[(0, reply, request)]);
}

/// Says that the program has finished, and sleeps.
fn emit_done(asm: &mut Sh4Asm) {
    asm.write32(0xA000_0000 | DONE_FLAG, 1);
    asm.sleep_loop();
}

/// Runs until the boot program calls [`emit_done`], and returns the cut.
fn run_until_done(system: &mut top_core::System<Arcade>) -> u64 {
    for ms in 1..=60 {
        run(system, ms * MILLISECOND);
        if main_ram_word(system, DONE_FLAG) == 1 {
            return ms * MILLISECOND;
        }
    }
    panic!("the boot program did not finish in 60 ms");
}

fn main_ram_word(system: &top_core::System<Arcade>, phys: u32) -> u32 {
    let ram = cabinet(system).board().main_ram().bytes();
    let off = (phys & 0x01FF_FFFF) as usize;
    u32::from_le_bytes([ram[off], ram[off + 1], ram[off + 2], ram[off + 3]])
}

fn main_ram_header(system: &top_core::System<Arcade>, phys: u32) -> RawHeader {
    RawHeader::from_word(main_ram_word(system, phys))
}

/// Payload of the JVS packet that [`emit_jvs_fetch`] left at `reply`.
fn fetched_jvs_payload(system: &top_core::System<Arcade>, reply: u32) -> Vec<u8> {
    let header = main_ram_header(system, reply);
    assert_eq!(header.command, Command::DataTransfer as u8);
    assert_eq!(header.payload_words, 15);
    let ram = cabinet(system).board().main_ram().bytes();
    let count = ((reply + 4) & 0x01FF_FFFF) as usize;
    let wire = &ram[count + 1..=count + usize::from(ram[count])];
    decode_jvs_frame(wire).unwrap().payload
}

struct MieReplyAddrs {
    unknown: u32,
    panel: u32,
    port1: u32,
    ack: u32,
    address: u32,
    addressed: u32,
    switches: u32,
    coins: [u32; 2],
}

fn build_mie_jvs_probe_rom(at: &MieReplyAddrs) -> Vec<u8> {
    const TABLE: u32 = 0x0C01_0000;

    let reset = encode_jvs_frame(JVS_BROADCAST_ADDR, &[JVS_CMD_RESET, JVS_CMD_RESET_ARG]).unwrap();
    let address = encode_jvs_frame(JVS_BROADCAST_ADDR, &[JVS_CMD_SET_ADDR, 1]).unwrap();
    let switches = encode_jvs_frame(1, &[JVS_CMD_READ_SWITCHES, 2, 2]).unwrap();
    let coins = encode_jvs_frame(1, &[JVS_CMD_READ_COINS, 2]).unwrap();

    let mut asm = Sh4Asm::new();
    emit_maple_enable(&mut asm);
    // The diagnostic program has no DeviceRequest. Port 1 has no device.
    let discover = Command::DeviceRequest as u8;
    emit_maple_table_run(
        &mut asm,
        TABLE,
        &[
            (0, at.unknown, mie_request(discover, &[])),
            (0, at.panel, mie_request(MIE_PANEL, &[])),
            (1, at.port1, mie_request(discover, &[])),
        ],
    );
    // The I/O board does not answer a bus reset.
    emit_jvs_send(&mut asm, TABLE, &reset, at.ack);
    emit_jvs_send(&mut asm, TABLE, &address, at.ack);
    emit_jvs_fetch(&mut asm, TABLE, at.address);
    let panel = mie_request(MIE_PANEL, &[]);
    emit_maple_table_run(&mut asm, TABLE, &[(0, at.addressed, panel)]);
    for (wire, reply) in [
        (&switches, at.switches),
        (&coins, at.coins[0]),
        (&coins, at.coins[1]),
    ] {
        emit_jvs_send(&mut asm, TABLE, wire, at.ack);
        emit_jvs_fetch(&mut asm, TABLE, reply);
    }
    emit_done(&mut asm);
    asm.finish()
}

#[test]
fn naomi_m1_mie_jvs_inputs_coins_and_dips() {
    let at = MieReplyAddrs {
        unknown: 0x0C01_2000,
        panel: 0x0C01_2100,
        port1: 0x0C01_2200,
        ack: 0x0C01_2300,
        address: 0x0C01_2400,
        addressed: 0x0C01_2500,
        switches: 0x0C01_2600,
        coins: [0x0C01_2700, 0x0C01_2800],
    };

    let regions = assemble_naomi_regions(&build_mie_jvs_probe_rom(&at), None);
    let mut system =
        Arcade::power_on(BoardId::Naomi, &regions, 0x09, None, NonZeroU64::MIN).unwrap();

    let mut held = CabinetInput::IDLE;
    held.players[0].bits = Player::START | Player::UP | (1 << 4) | (1 << 6);
    held.players[1].bits = Player::RIGHT | (1 << 5);
    held.switches.bits = Switch::COIN1 | Switch::COIN2 | Switch::TEST | Switch::SERVICE1;
    system.arcade_set_inputs(held).unwrap();
    system.arcade_set_inputs(held).unwrap();
    assert_eq!(system.machine().inputs(), held);

    run_until_done(&mut system);

    assert_eq!(main_ram_header(&system, at.unknown).command, 0xFD);
    assert_eq!(main_ram_word(&system, at.port1), NO_RESPONSE);
    assert_eq!(
        main_ram_header(&system, at.ack).command,
        Command::DeviceReply as u8
    );

    // SW1:1 and SW1:4 are on. TEST and SERVICE are pressed, so both read low.
    // The sense line of the cable goes low when the board has an address.
    for (reply, sense) in [
        (at.panel, JVS_SENSE_FIXED_BITS),
        (at.addressed, JVS_SENSE_FIXED_BITS | JVS_SENSE_ADDRESSED_BIT),
    ] {
        let header = main_ram_header(&system, reply);
        assert_eq!(header.command, Command::DataTransfer as u8);
        assert_eq!(header.payload_words, 1);
        let [panel, cable, analog, _] = main_ram_word(&system, reply + 4).to_le_bytes();
        assert_eq!(panel & !MIE_GPIO5_DO_BIT, MIE_GPIO5_SERVICE2_N_BIT | 0x09);
        assert_eq!(cable, sense);
        assert_eq!(analog, 0x80);
    }

    assert_eq!(
        fetched_jvs_payload(&system, at.address),
        [JVS_STATUS_OK, JVS_REPORT_OK]
    );
    assert_eq!(
        fetched_jvs_payload(&system, at.switches),
        [JVS_STATUS_OK, JVS_REPORT_OK, 0x80, 0xE2, 0x80, 0x05, 0x00]
    );
    for reply in at.coins {
        assert_eq!(
            fetched_jvs_payload(&system, reply),
            [JVS_STATUS_OK, JVS_REPORT_OK, 0, 1, 0, 1]
        );
    }

    assert_eq!(cabinet(&system).jvs().unwrap().coin_counts(), [1, 1]);
    let mut released = held;
    released.switches.bits &= !Switch::COIN1;
    system.arcade_set_inputs(released).unwrap();
    system.arcade_set_inputs(held).unwrap();
    assert_eq!(cabinet(&system).jvs().unwrap().coin_counts(), [2, 1]);
}

/// Emits SH-4 `PDTRA` bit-banging to clock `width` MSB-first bits into the
/// mainboard ×16 `93C46` EEPROM (with `CS` asserted for the command).
fn emit_sh4_eeprom_bits(asm: &mut Sh4Asm, bits: u32, width: u32, deselect: bool) {
    asm.write16(P4_PDTRA, u16::from(SH4_EEPROM_CS_BIT));
    for i in (0..width).rev() {
        let di = if (bits >> i) & 1 != 0 {
            SH4_EEPROM_DI_BIT
        } else {
            0
        };
        asm.write16(P4_PDTRA, u16::from(SH4_EEPROM_CS_BIT | di));
        asm.write16(
            P4_PDTRA,
            u16::from(SH4_EEPROM_CS_BIT | SH4_EEPROM_CLK_BIT | di),
        );
        if i % 4 == 0 {
            asm.flush_pool();
        }
    }
    if deselect {
        asm.write16(P4_PDTRA, 0);
    }
}

/// Emits SH-4 `PDTRA` bit-banging to read a 16-bit word from mainboard ×16
/// `93C46` address `word_addr`, storing the result at `dest_addr` in RAM.
fn emit_sh4_eeprom_read_word(asm: &mut Sh4Asm, word_addr: u8, dest_addr: u32) {
    // ×16 READ: start 1, opcode 10, 6-bit address (9 bits), keep CS high.
    let cmd = (0b110u32 << 6) | u32::from(word_addr & 0x3F);
    emit_sh4_eeprom_bits(asm, cmd, 9, false);
    // Clear accumulator r8 (`MOV #0, r8`).
    asm.emit(0xE800);
    for bit in 0..16 {
        asm.write16(P4_PDTRA, u16::from(SH4_EEPROM_CS_BIT));
        asm.write16(P4_PDTRA, u16::from(SH4_EEPROM_CS_BIT | SH4_EEPROM_CLK_BIT));
        asm.mov_l_imm(0, P4_PDTRA);
        asm.load16(3, 0);
        // `SHLL r8` (0x4800), test bit 4 (`TST #0x10, r0` -> move r3 to r0 first).
        asm.emit(0x4800); // SHLL r8
        asm.emit(0x6033); // MOV r3, r0
        asm.emit(0xC810); // TST #0x10, r0 (T = 1 if bit 4 == 0)
        asm.emit(0x8900); // BT +0 -> PC + 4 (skip ADD #1 if bit 4 == 0)
        asm.emit(0x7801); // ADD #1, r8
        if bit % 4 == 3 {
            asm.flush_pool();
        }
    }
    asm.write16(P4_PDTRA, 0);
    asm.mov_l_imm(5, dest_addr);
    asm.store16(5, 8);
    asm.flush_pool();
}

#[test]
fn naomi_m1_sram_and_dual_93c46_eeprom_persistence() {
    const TABLE_WRITE: u32 = 0x0C01_4000;
    const TABLE_READ: u32 = 0x0C01_4400;
    const REPLY_ACK: u32 = 0x0C01_4800;
    const REPLY_WRITTEN: u32 = 0x0C01_4A00;
    const REPLY_ERASED: u32 = 0x0C01_4B00;

    // 1. Writer boot ROM: writes SRAM, mainboard ×16 EEPROM word 5 = 0xBEEF,
    //    and MIE ×8 EEPROM byte 0x2A = 0x5A.
    let mut writer = Sh4Asm::new();
    writer.write8(P2_SRAM + 0x0010, 0xA7);
    writer.write8(P2_SRAM + 0x7FFE, 0x3D);
    // Configure SH-4 PCTRA: pins 2 (SK), 3 (DI), 5 (CS) as outputs; pin 4 (DO) input.
    writer.write32(P4_PCTRA, (1 << 4) | (1 << 6) | (1 << 10));
    // ×16 EWEN: 1 00 110000 (9 bits), then WRITE word 5 = 0xBEEF (9 + 16 = 25 bits).
    emit_sh4_eeprom_bits(&mut writer, 0b1_0011_0000, 9, true);
    let write_word5 = (0b101u32 << 22) | (5u32 << 16) | 0xBEEF;
    emit_sh4_eeprom_bits(&mut writer, write_word5, 25, true);

    emit_maple_enable(&mut writer);
    emit_maple_table_run(
        &mut writer,
        TABLE_WRITE,
        &[(0, REPLY_ACK, mie_request(MIE_EEPROM_WRITE, &[0x2A, 0x5A]))],
    );
    emit_done(&mut writer);

    let writer_regions = assemble_naomi_regions(&writer.finish(), None);
    let mut sys1 =
        Arcade::power_on(BoardId::Naomi, &writer_regions, 1, None, NonZeroU64::MIN).unwrap();
    // Both parts are still programming when the program ends.
    let done = run_until_done(&mut sys1);
    run(&mut sys1, done + DEFAULT_EEPROM_TIMING.write);

    let cab1 = cabinet(&sys1);
    assert_eq!(cab1.sram()[0x0010], 0xA7);
    assert_eq!(cab1.sram()[0x7FFE], 0x3D);
    // Mainboard ×16 stores word 5 big-endian at bytes 10..12 (`0xBE, 0xEF`); MIE is untouched there.
    assert_eq!(&cab1.eeprom_main()[10..12], &[0xBE, 0xEF]);
    assert_eq!(&cab1.eeprom_mie()[10..12], &[0xFF, 0xFF]);
    // MIE ×8 stores byte 0x2A = 0x5A; mainboard is untouched there.
    assert_eq!(cab1.eeprom_mie()[0x2A], 0x5A);
    assert_eq!(cab1.eeprom_main()[0x2A], 0xFF);

    let saved_sram = cab1.sram().to_vec();
    let saved_main = cab1.eeprom_main().to_vec();
    let saved_mie = cab1.eeprom_mie().to_vec();
    assert_eq!(saved_main.len(), EEPROM_BYTES);
    assert_eq!(saved_mie.len(), EEPROM_BYTES);

    // 2. Reader boot ROM on a fresh rebooted cabinet loaded with persisted SRAM + both EEPROMs.
    let mut reader = Sh4Asm::new();
    reader.mov_l_imm(0, P2_SRAM + 0x0010);
    reader.load8(3, 0);
    reader.mov_l_imm(5, P2_RAM_LO + 0x300);
    reader.store8(5, 3);
    reader.mov_l_imm(0, P2_SRAM + 0x7FFE);
    reader.load8(3, 0);
    reader.mov_l_imm(5, P2_RAM_LO + 0x301);
    reader.store8(5, 3);
    reader.write32(P4_PCTRA, (1 << 4) | (1 << 6) | (1 << 10));
    emit_sh4_eeprom_read_word(&mut reader, 5, P2_RAM_LO + 0x302);
    emit_maple_enable(&mut reader);
    emit_maple_table_run(
        &mut reader,
        TABLE_READ,
        &[
            (0, REPLY_WRITTEN, mie_request(MIE_EEPROM_READ, &[0x2A])),
            (0, REPLY_ERASED, mie_request(MIE_EEPROM_READ, &[0x2B])),
        ],
    );
    emit_done(&mut reader);

    let reader_regions = assemble_naomi_regions(&reader.finish(), None);
    let mut sys2 = Arcade::from_naomi(
        &naomi::NO_CARTRIDGE,
        &reader_regions,
        1,
        Saves {
            sram: Some(&saved_sram),
            eeprom_main: Some(&saved_main),
            eeprom_mie: Some(&saved_mie),
            ..Saves::default()
        },
        NonZeroU64::MIN,
    )
    .unwrap();
    run_until_done(&mut sys2);

    let ram2 = cabinet(&sys2).board().main_ram().bytes();
    assert_eq!(ram2[0x300], 0xA7);
    assert_eq!(ram2[0x301], 0x3D);
    assert_eq!(u16::from_le_bytes([ram2[0x302], ram2[0x303]]), 0xBEEF);

    for (reply, value) in [(REPLY_WRITTEN, 0x5A), (REPLY_ERASED, 0xFF)] {
        let header = main_ram_header(&sys2, reply);
        assert_eq!(header.command, Command::DataTransfer as u8);
        assert_eq!(header.payload_words, 1);
        assert_eq!(main_ram_word(&sys2, reply + 4), value);
    }
}

/// Boot regions of a set with factory contents for the mainboard EEPROM.
fn assemble_with_factory_eeprom(boot_code: &[u8], factory: &[u8]) -> LoadedRegions {
    let entry = |name, region, bytes: &[u8]| {
        let sig = Signature::of(bytes);
        RomEntry {
            name,
            region,
            offset: 0,
            length: bytes.len(),
            sha1: sig.sha1,
            crc32: sig.crc32,
            op: LoadOp::Raw,
            flags: RomFlags::NONE,
        }
    };
    let set = declared_game(RomSetDef {
        regions: Box::leak(Box::new([
            sets::boot_eprom_region(),
            sets::mie_program_region(sets::MIE_PROGRAM_BYTES),
            sets::factory_eeprom_region(),
        ])),
        entries: Box::leak(Box::new([
            entry("boot", sets::BOOT_EPROM, boot_code),
            entry("mie", sets::MIE_PROGRAM, sets::DIAGNOSTIC_MIE_BYTES),
            entry("eeprom", sets::FACTORY_EEPROM, factory),
        ])),
        ..RomSetDef::empty("factory_eeprom")
    })
    .set;
    let files = [
        ("boot", boot_code),
        ("mie", sets::DIAGNOSTIC_MIE_BYTES),
        ("eeprom", factory),
    ];
    assemble_regions(&REGISTRY.resolve(set).unwrap(), &files[..]).unwrap()
}

#[test]
fn naomi_mainboard_eeprom_starts_with_its_factory_contents() {
    let mut boot = Sh4Asm::new();
    boot.write32(P4_PCTRA, (1 << 4) | (1 << 6) | (1 << 10));
    emit_sh4_eeprom_read_word(&mut boot, 5, P2_RAM_LO + 0x300);
    emit_done(&mut boot);

    let mut factory = [0u8; EEPROM_BYTES];
    factory[10..12].copy_from_slice(&[0x12, 0x34]);
    let mut written = [0u8; EEPROM_BYTES];
    written[10..12].copy_from_slice(&[0x56, 0x78]);
    let regions = assemble_with_factory_eeprom(&boot.finish(), &factory);

    for (eeprom_main, word) in [(None, 0x1234), (Some(&written[..]), 0x5678)] {
        let saves = Saves {
            eeprom_main,
            ..Default::default()
        };
        let mut system =
            Arcade::from_naomi(&naomi::NO_CARTRIDGE, &regions, 1, saves, NonZeroU64::MIN).unwrap();
        run_until_done(&mut system);
        // The part sends the high byte of a word first.
        assert_eq!(main_ram_word(&system, 0x0C00_0300) & 0xFFFF, word);
        assert_eq!(
            cabinet(&system).eeprom_main(),
            eeprom_main.unwrap_or(&factory)
        );
        // The set has no image for the part of the MIE.
        assert_eq!(cabinet(&system).eeprom_mie(), &[0xFF; EEPROM_BYTES]);
    }
}

#[test]
fn naomi_port_a_reads_only_the_eeprom_in_both_monitor_modes() {
    let mut boot = Sh4Asm::new();
    boot.write32(P4_PCTRA, (1 << 4) | (1 << 6) | (1 << 10));
    boot.write16(P4_PDTRA, 0);
    boot.mov_l_imm(0, P4_PDTRA);
    boot.load16(3, 0);
    boot.mov_l_imm(5, P2_RAM_LO + 0x300);
    boot.store16(5, 3);
    emit_done(&mut boot);
    let regions = assemble_naomi_regions(&boot.finish(), None);
    for dips in [0, 1] {
        let mut system =
            Arcade::power_on(BoardId::Naomi, &regions, dips, None, NonZeroU64::MIN).unwrap();
        run_until_done(&mut system);
        // The part is not selected, so its output is high.
        assert_eq!(main_ram_word(&system, 0x0C00_0300) & 0xFFFF, 0x0010);
    }
}

#[test]
fn naomi_m1_savestate_file_and_rewind_bit_identical() {
    let mut asm = Sh4Asm::new();
    asm.write8(P2_SRAM + 0x40, 0x99);
    emit_upper_vram_ta_scene(&mut asm);
    emit_upper_wave_ram_aica_audio(&mut asm);
    asm.sleep_loop();
    let regions = assemble_naomi_regions(&asm.finish(), None);

    let boot = |dips: u8| Arcade::power_on(BoardId::Naomi, &regions, dips, None, NonZeroU64::MIN);

    let cut1 = 37_654_321;
    let cut2 = 64 * 858 * DOT_HALF_PERIOD + 50_000;

    let mut live = boot(1).unwrap();
    let mut held = CabinetInput::IDLE;
    held.players[0].bits = Player::START | (1 << 4);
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

    let mut whole = boot(1).unwrap();
    whole.arcade_set_inputs(held).unwrap();
    let whole_out = run(&mut whole, cut2);
    let mut combined = Output::default();
    combined.frames.extend(first_half.frames);
    combined.frames.extend(second_half.frames.clone());
    combined.samples.extend(first_half.samples);
    combined.samples.extend(second_half.samples.clone());
    assert_eq!(combined, whole_out);

    // Positional rewind round-trip.
    live.arcade_decode(&rewind, &mut scratch).unwrap();
    assert_eq!(live.cut(), Time::arcade(cut1));
    assert_eq!(run(&mut live, cut2), second_half);

    // State file round-trip.
    let mut restored = boot(1).unwrap();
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

    // Mismatched DIP switches reject restore cleanly.
    let mut wrong_dips = boot(0).unwrap();
    assert!(
        wrong_dips
            .arcade_load_file(&file[..len], &mut scratch, &mut directory)
            .is_err()
    );
    assert_eq!(wrong_dips.cut(), Time::arcade(0));
    assert_eq!(wrong_dips.machine().nvram()[0x40], 0x00);
}

/// The cut is between the two parts of a Maple reply, while the answer of the
/// I/O board is still on the JVS line.
#[test]
fn naomi_savestate_in_the_middle_of_a_maple_reply() {
    const TABLE: u32 = 0x0C01_0000;
    const ACK: u32 = 0x0C01_2000;
    const REPLY: u32 = 0x0C01_2100;
    const STEP: u64 = MILLISECOND / 100;

    let address = encode_jvs_frame(JVS_BROADCAST_ADDR, &[JVS_CMD_SET_ADDR, 1]).unwrap();
    let mut asm = Sh4Asm::new();
    emit_maple_enable(&mut asm);
    emit_jvs_send(&mut asm, TABLE, &address, ACK);
    // This one is early and gets no byte. The cut is in its reply.
    let early = mie_request(MIE_JVS_FETCH, &[]);
    emit_maple_table_run(&mut asm, TABLE, &[(0, REPLY, early)]);
    emit_jvs_fetch(&mut asm, TABLE, REPLY);
    emit_done(&mut asm);
    let regions = assemble_naomi_regions(&asm.finish(), None);
    let boot = || Arcade::power_on(BoardId::Naomi, &regions, 1, None, NonZeroU64::MIN).unwrap();

    let mut live = boot();
    let cut = (1..=400)
        .map(|step| step * STEP)
        .find(|&cut| {
            run(&mut live, cut);
            let received = cabinet(&live).board().maple_continuation().received_words();
            let mie = cabinet(&live).scalars().mie.controller.hardware;
            received == 8 && mie.jvs_reply_at.is_some()
        })
        .expect("a cut between the two parts of a reply");
    let last = assert_resumes_from_cut(boot, live, cut + 5 * MILLISECOND);
    assert_eq!(main_ram_word(&last, DONE_FLAG), 1);
    assert_eq!(
        fetched_jvs_payload(&last, REPLY),
        [JVS_STATUS_OK, JVS_REPORT_OK]
    );
}

/// The timeout of the Maple host ends the wait for an answer, not an answer that
/// has started. The reply to `D4` has two parts. The first one arrives before
/// the timeout and the second one after it.
#[test]
fn naomi_maple_reply_may_last_longer_than_the_timeout() {
    const TABLE: u32 = 0x0C01_0000;
    const REPLY: u32 = 0x0C01_2000;
    const LAST_WORD: u32 = REPLY + 15 * 4;
    const STEP: u64 = MILLISECOND / 200;
    const TIMEOUT_UNITS: u16 = 13_750;
    const TIMEOUT: u64 = MILLISECOND / 1_000 * 275;

    let mut asm = Sh4Asm::new();
    asm.write32(0xA000_0000 | LAST_WORD, 0xFFFF_FFFF);
    emit_maple_enable_with_timeout(&mut asm, TIMEOUT_UNITS);
    // Nothing is on the JVS line, so the answer is a count of zero.
    let fetch = mie_request(MIE_JVS_FETCH, &[]);
    emit_maple_table_run(&mut asm, TABLE, &[(0, REPLY, fetch)]);
    emit_done(&mut asm);
    let regions = assemble_naomi_regions(&asm.finish(), None);
    let mut system = Arcade::power_on(BoardId::Naomi, &regions, 1, None, NonZeroU64::MIN).unwrap();

    let busy: Vec<u64> = (1..=400)
        .map(|step| step * STEP)
        .filter(|&at| {
            run(&mut system, at);
            cabinet(&system).board().maple().active()
        })
        .collect();
    assert!(busy.last().unwrap() - busy.first().unwrap() > TIMEOUT);
    assert_eq!(main_ram_word(&system, DONE_FLAG), 1);
    let header = main_ram_header(&system, REPLY);
    assert_eq!(header.command, Command::DataTransfer as u8);
    assert_eq!(header.payload_words, 15);
    assert_eq!(main_ram_word(&system, LAST_WORD), 0);
}

/// Saves `live` where it is and runs it to `end`. A run without a stop, a
/// rewind and a restored file must give the same run. Returns the last one.
fn assert_resumes_from_cut(
    boot: impl Fn() -> top_core::System<Arcade>,
    mut live: top_core::System<Arcade>,
    end: u64,
) -> top_core::System<Arcade> {
    let cut = live.cut();
    let mut scratch = live.state_scratch();
    let mut rewind = vec![0u8; live.arcade_positional_len()];
    live.arcade_encode(&mut rewind, &mut scratch).unwrap();
    let (size, count) = live.arcade_file_requirements(&mut scratch).unwrap();
    let save = |system: &top_core::System<Arcade>| {
        let mut file = vec![0u8; size];
        let len = system
            .arcade_save_file(&mut file, &mut system.state_scratch(), &[])
            .unwrap();
        file.truncate(len);
        file
    };
    let file = save(&live);

    let tail = run(&mut live, end);
    let last = save(&live);

    // A run without a stop is the same run.
    let mut whole = boot();
    run(&mut whole, end);
    assert_eq!(save(&whole), last);

    live.arcade_decode(&rewind, &mut scratch).unwrap();
    assert_eq!(live.cut(), cut);
    assert_eq!(run(&mut live, end), tail);
    assert_eq!(save(&live), last);

    let mut restored = boot();
    restored
        .arcade_load_file(&file, &mut scratch, &mut Directory::new(count))
        .unwrap();
    assert_eq!(restored.cut(), cut);
    assert_eq!(save(&restored), file);
    assert_eq!(run(&mut restored, end), tail);
    assert_eq!(save(&restored), last);
    restored
}

#[test]
fn naomi_m1_rejects_past_deadlines_on_restore() {
    use top_arcade_naomi::io::NATIVE_SAMPLE_PERIOD;
    use top_state::xxh64;

    let mut asm = Sh4Asm::new();
    asm.write8(P2_SRAM + 0x10, 0x77);
    asm.sleep_loop();
    let regions = assemble_naomi_regions(&asm.finish(), None);
    let mut system = Arcade::power_on(BoardId::Naomi, &regions, 1, None, NonZeroU64::MIN).unwrap();
    let cut_tick = NATIVE_SAMPLE_PERIOD + 500_000;
    run(&mut system, cut_tick);

    let cab = cabinet(&system);
    let naomi_cfg = naomi::Config {
        board: *cab.boot_memory().config(),
        cart: cab.cartridge().descriptor(),
        cart_serial: false,
        cart_key: None,
    };
    let good = cab.scalars();
    assert_eq!(
        good.validate_cut(&naomi_cfg, Time::arcade(cut_tick)),
        Ok(())
    );

    let past = cut_tick - 1;
    let mutations: [fn(&mut naomi::Scalars, u64); 6] = [
        |s, _| s.board.schedule.sample = NATIVE_SAMPLE_PERIOD,
        |s, t| s.board.schedule.channels[0] = Some(t),
        |s, t| s.board.schedule.sort = Some(t),
        |s, t| s.board.schedule.dmac = Some(t),
        |s, t| s.board.schedule.maple = Some(t),
        |s, _| s.mie.controller.z80_clock -= 1,
    ];
    for mutate in mutations {
        let mut stale = good;
        mutate(&mut stale, past);
        assert_eq!(
            stale.validate_cut(&naomi_cfg, Time::arcade(cut_tick)),
            Err(StateError::InvalidScalar)
        );
    }

    // Patch `sample` inside a real v2 state file's `ANMB` chunk to a past deadline
    // with a valid chunk checksum, and confirm `arcade_load_file` rejects it without
    // mutating live state.
    let mut scratch = system.state_scratch();
    let (size, count) = system.arcade_file_requirements(&mut scratch).unwrap();
    let mut file = vec![0u8; size];
    let len = system
        .arcade_save_file(&mut file, &mut scratch, &[])
        .unwrap();
    file.truncate(len);

    let big_endian = good.board.schedule.sample.to_be_bytes();
    let little_endian = good.board.schedule.sample.to_le_bytes();
    let mut offset = 22;
    let mut patched = false;
    while offset < file.len() {
        let header = &file[offset..offset + 23];
        let tag: [u8; 4] = header[..4].try_into().unwrap();
        let chunk_len = u32::from_be_bytes(header[19..23].try_into().unwrap()) as usize;
        let end = offset + 23 + chunk_len;
        if tag == naomi::CHUNK_BOARD {
            let body = &mut file[offset + 23..end];
            if let Some(pos) = body.windows(8).position(|w| w == big_endian) {
                body[pos..pos + 8].copy_from_slice(&NATIVE_SAMPLE_PERIOD.to_be_bytes());
                patched = true;
            } else if let Some(pos) = body.windows(8).position(|w| w == little_endian) {
                body[pos..pos + 8].copy_from_slice(&NATIVE_SAMPLE_PERIOD.to_le_bytes());
                patched = true;
            }
            let sum = xxh64(0, &file[offset..end]);
            file[end..end + 8].copy_from_slice(&sum.to_be_bytes());
            break;
        }
        offset = end + 8;
    }
    assert!(patched, "located Schedule::sample inside ANMB chunk");

    let mut fresh = Arcade::power_on(BoardId::Naomi, &regions, 1, None, NonZeroU64::MIN).unwrap();
    assert!(
        fresh
            .arcade_load_file(&file, &mut scratch, &mut Directory::new(count))
            .is_err()
    );
    assert_eq!(fresh.cut(), Time::arcade(0));
    assert_eq!(fresh.machine().nvram()[0x10], 0x00);
}

#[test]
fn naomi_m1_interlaced_15khz_and_progressive_31khz_line_mapping() {
    const FIELD1_FB: u32 = 0x0080_0000;
    const FIELD2_FB: u32 = 0x0081_0000;

    let mut asm = Sh4Asm::new();
    // Fill field 1 (even lines) with pure RGB565 blue (0x001F) and field 2 (odd lines) with red (0xF800).
    for row in 0..8u32 {
        for word_idx in 0..8u32 {
            let off = row * 32 + word_idx * 4;
            asm.write32(P2_VRAM32 + FIELD1_FB + off, 0x001F_001F);
            asm.write32(P2_VRAM32 + FIELD2_FB + off, 0xF800_F800);
        }
        asm.flush_pool();
    }
    for (offset, value) in [
        (reg::SOFTRESET, 0),
        (reg::SPG_CONTROL, 1 << 4),             // interlace = true
        (reg::SPG_LOAD, (0x3F << 16) | 0x0359), // 64 frame lines -> 32 lines per field
        (reg::FB_R_CTRL, (1 << 2) | 1),         // RGB565, enable, line_repeat = 1
        (reg::FB_R_SOF1, FIELD1_FB),
        (reg::FB_R_SOF2, FIELD2_FB),
        (reg::FB_R_SIZE, (1 << 20) | (7 << 10) | 7), // 16 px wide, 8 lines/field
        (reg::VO_CONTROL, 0),
        (reg::VO_STARTY, (4 << 16) | 4), // both fields start at line 4
    ] {
        asm.write32(P2_CORE + offset, value);
    }
    asm.sleep_loop();

    let regions = assemble_naomi_regions(&asm.finish(), None);
    let mut system = Arcade::power_on(BoardId::Naomi, &regions, 0, None, NonZeroU64::MIN).unwrap();
    // Advance across two full interlaced fields (32 + 32 = 64 field lines).
    let two_fields = 64 * 858 * DOT_HALF_PERIOD + 100_000;
    let out = run(&mut system, two_fields);
    assert_eq!(out.frames.len(), 2);

    let (_, ref frame) = out.frames[1];
    assert_eq!(frame[0], 0xFF00_00F8); // y = 0 (field 1, row 0 -> blue)
    assert_eq!(frame[WIDTH], 0xFFF8_0000); // y = 1 (field 2, row 0 -> red)
    assert_eq!(frame[2 * WIDTH], 0xFF00_00F8); // y = 2 (field 1, row 1 -> blue)
    assert_eq!(frame[3 * WIDTH], 0xFFF8_0000); // y = 3 (field 2, row 1 -> red)

    // Verify savestate restore refreshes both interlaced fields cleanly.
    let mut scratch = system.state_scratch();
    let mut pos = vec![0u8; system.arcade_positional_len()];
    system.arcade_encode(&mut pos, &mut scratch).unwrap();
    let mut restored =
        Arcade::power_on(BoardId::Naomi, &regions, 0, None, NonZeroU64::MIN).unwrap();
    restored.arcade_decode(&pos, &mut scratch).unwrap();
    let rgb = restored.machine().frame_rgb().unwrap();
    assert_eq!(&rgb[0..3], &[0x00, 0x00, 0xF8]);
    assert_eq!(&rgb[WIDTH * 3..WIDTH * 3 + 3], &[0xF8, 0x00, 0x00]);

    assert_progressive_31khz_line_double_scanout();
}

fn assert_progressive_31khz_line_double_scanout() {
    const PROG_FB: u32 = 0x0082_0000;

    let mut asm = Sh4Asm::new();
    // 240 source lines doubled to 480 output lines (stride = 32 bytes = 16 RGB565 px):
    // row 0 -> blue (0x001F), row 1 -> green (0x07E0), row 239 -> red (0xF800).
    for (row, colour) in [(0u32, 0x001F_001Fu32), (1, 0x07E0_07E0), (239, 0xF800_F800)] {
        for word_idx in 0..8u32 {
            asm.write32(P2_VRAM32 + PROG_FB + row * 32 + word_idx * 4, colour);
        }
        asm.flush_pool();
    }
    for (offset, value) in [
        (reg::SOFTRESET, 0),
        (reg::SPG_CONTROL, 0),                    // progressive
        (reg::SPG_LOAD, (0x020C << 16) | 0x0359), // vcount=524, hcount=857
        // vclk_undivided (bit 23) | RGB565 (bit 2) | line_double (bit 1) | enable (bit 0)
        (reg::FB_R_CTRL, (1 << 23) | (1 << 2) | (1 << 1) | 1),
        (reg::FB_R_SOF1, PROG_FB),
        (reg::FB_R_SIZE, (1 << 20) | (239 << 10) | 7),
        (reg::VO_CONTROL, 0),
        (reg::VO_STARTY, 20),
    ] {
        asm.write32(P2_CORE + offset, value);
    }
    asm.sleep_loop();

    let regions = assemble_naomi_regions(&asm.finish(), None);
    let mut system = Arcade::power_on(BoardId::Naomi, &regions, 1, None, NonZeroU64::MIN).unwrap();
    let one_frame = 525 * 858 * DOT_FULL_PERIOD + 2_000_000;
    let out = run(&mut system, one_frame);
    assert_eq!(out.frames.len(), 1);

    let (_, ref frame) = out.frames[0];
    assert_eq!(frame[0], 0xFF00_00F8); // y = 0 (source row 0)
    assert_eq!(frame[WIDTH], 0xFF00_00F8); // y = 1 (source row 0 doubled)
    assert_eq!(frame[2 * WIDTH], 0xFF00_FC00); // y = 2 (source row 1)
    assert_eq!(frame[3 * WIDTH], 0xFF00_FC00); // y = 3 (source row 1 doubled)
    assert_eq!(frame[478 * WIDTH], 0xFFF8_0000); // y = 478 (source row 239)
    assert_eq!(frame[479 * WIDTH], 0xFFF8_0000); // y = 479 (source row 239 doubled)

    // Savestate restore must refresh all 480 lines including line-doubled rows 240..479.
    let mut scratch = system.state_scratch();
    let mut pos = vec![0u8; system.arcade_positional_len()];
    system.arcade_encode(&mut pos, &mut scratch).unwrap();
    let mut restored =
        Arcade::power_on(BoardId::Naomi, &regions, 1, None, NonZeroU64::MIN).unwrap();
    restored.arcade_decode(&pos, &mut scratch).unwrap();
    let rgb = restored.machine().frame_rgb().unwrap();
    assert_eq!(&rgb[0..3], &[0x00, 0x00, 0xF8]);
    assert_eq!(&rgb[WIDTH * 3..WIDTH * 3 + 3], &[0x00, 0x00, 0xF8]);
    assert_eq!(&rgb[2 * WIDTH * 3..2 * WIDTH * 3 + 3], &[0x00, 0xFC, 0x00]);
    assert_eq!(&rgb[3 * WIDTH * 3..3 * WIDTH * 3 + 3], &[0x00, 0xFC, 0x00]);
    assert_eq!(
        &rgb[478 * WIDTH * 3..478 * WIDTH * 3 + 3],
        &[0xF8, 0x00, 0x00]
    );
    assert_eq!(
        &rgb[479 * WIDTH * 3..479 * WIDTH * 3 + 3],
        &[0xF8, 0x00, 0x00]
    );
}
