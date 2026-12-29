// SPDX-License-Identifier: MPL-2.0
//! `MCH-11`: Windows CE-style SH-4 MMU acceptance suite running inside
//! `top-machine-dc`.
//!
//! Exercises the SH-4 virtual memory patterns required by Dreamcast Windows CE
//! kernels:
//!
//! 1. Enabling `MMUCR.AT`, `MMUCR.SV`, and `MMUCR.SQMD`; populating UTLB
//!    entries via `LDTLB` across all four page sizes (1 KiB, 4 KiB, 64 KiB,
//!    1 MiB); and switching `PTEH.ASID` between two user/kernel address spaces
//!    mapping the same virtual address to distinct physical RAM pages.
//! 2. Handling ITLB miss (`0x040`), DTLB load miss (`0x040`), DTLB store miss
//!    (`0x060`) inside a branch delay slot, initial page write (`0x080`), and
//!    read/write/instruction protection violations (`0x0A0` / `0x0C0`) with
//!    full `EXPEVT` / `TEA` / `PTEH` / `SPC` / `SSR` inspection, handler
//!    refill, and `RTE` resumption.
//! 3. Translated store-queue (`0xE000_0000`) bursts with `MMUCR.AT = 1`
//!    (ignoring `QACR0`/`QACR1`) feeding Holly TA / VRAM and rendering a
//!    verified `PowerVR2` framebuffer and host VGA field.
//! 4. Portable savestate save/restore while actively executing inside
//!    MMU-translated `P0` and `P3` virtual space, proving bit-identical
//!    continuation.
mod common;

use core::num::NonZeroU64;

use common::{CORE, EMPTY, NOP, RAM, SLEEP, run, word};
use top_bus::av::{Field, FieldWriter, PixelCode, SourceId, SourceLine, SourceSpan};
use top_core::{Play, RunOutcome, System};
use top_dc::ConsoleProfile;
use top_holly::core_regs as reg;
use top_holly::sb::{SB_ISTERR, SB_ISTNRM, normal};
use top_holly::vram::{self, Path};
use top_machine_dc::run::RunSinks;
use top_machine_dc::{Dc, DcExt, DiscSet, Machine, Setup};
use top_sh7750::peripherals::ccn::{
    EXPEVT, MMUCR, MMUCR_AT, MMUCR_SQMD, MMUCR_SV, PTEA, PTEH, PTEL, PTEL_D, PTEL_SH, PTEL_V,
    QACR0, QACR1, TEA,
};
use top_state::file::Directory;
use top_state::{Scratch, StateHash};
use top_time::Time;
use top_time::civil::CivilTime;

const SR_KERNEL: u32 = 0x4000_00F0; // MD=1, RB=0, BL=0, IMASK=15
const SR_USER: u32 = 0x0000_00F0; // MD=0, RB=0, BL=0, IMASK=15

const SZ_1K: u32 = 0;
const SZ_4K: u32 = 1 << 4;
const SZ_64K: u32 = 1 << 7;
const SZ_1M: u32 = SZ_4K | SZ_64K;

const PR_PRIV_RW: u32 = 1 << 5;
const PR_USER_RO: u32 = 2 << 5;
const PR_USER_RW: u32 = 3 << 5;

const UTLB_ADDR: u32 = 0xF600_0000;
const UTLB_ASSOC: u32 = 0xF600_0080;
const UTLB_DATA: u32 = 0xF700_0000;
const ARRAY_V: u32 = 1 << 8;
const ARRAY_D: u32 = 1 << 9;

const VBR_BASE: u32 = 0xA000_1000;
const KERNEL_RET_SLOT: u32 = RAM + 0x3F00;
const LOG_COUNT_SLOT: usize = 0x3FF0;
const LOG_BASE: usize = 0x4000;

const PVR_PARAMS: u32 = 0x0010_0000;
const PVR_LISTS: u32 = 0x0020_0000;
const PVR_REGIONS: u32 = 0x0030_0000;
const PVR_FRAME: u32 = 0x0040_0000;
const PVR_TSP_REPLACE: u32 = (1 << 29) | (2 << 22);
const PVR_ISP_ALWAYS: u32 = 7 << 29;
const PVR_NO_LIST: u32 = 1 << 31;

/// Minimal checked SH-4 assembler for MMU acceptance payloads.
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

    fn emit(&mut self, value: u16) -> &mut Self {
        assert!(
            self.at + 2 <= self.pool_start,
            "code overran literal pool at {:#X}",
            self.at
        );
        self.buf[self.at..self.at + 2].copy_from_slice(&value.to_le_bytes());
        self.at += 2;
        self
    }

    fn words(&mut self, list: &[u16]) -> &mut Self {
        for &item in list {
            self.emit(item);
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
        self.emit(0xD000 | (reg_n << 8) | u16::try_from(disp).unwrap())
    }

    fn mov_imm(&mut self, reg_n: u16, imm: i8) -> &mut Self {
        self.emit(0xE000 | (reg_n << 8) | u16::from(imm.to_le_bytes()[0]))
    }

    fn add_imm(&mut self, reg_n: u16, imm: i8) -> &mut Self {
        self.emit(0x7000 | (reg_n << 8) | u16::from(imm.to_le_bytes()[0]))
    }

    fn branch8(&mut self, opcode: u16, target: usize) -> &mut Self {
        let delta = isize::try_from(target).unwrap() - (isize::try_from(self.at).unwrap() + 4);
        assert_eq!(delta % 2, 0);
        let disp = i8::try_from(delta / 2).expect("branch8 displacement out of range");
        self.emit(opcode | u16::from(disp.to_le_bytes()[0]))
    }

    fn bf(&mut self, target: usize) -> &mut Self {
        self.branch8(0x8B00, target)
    }

    fn bra(&mut self, target: usize) -> &mut Self {
        let delta = isize::try_from(target).unwrap() - (isize::try_from(self.at).unwrap() + 4);
        assert_eq!(delta % 2, 0);
        let disp = i16::try_from(delta / 2).expect("bra displacement out of range");
        assert!((-2048..=2047).contains(&disp));
        let bits = u16::from_le_bytes(disp.to_le_bytes()) & 0x0FFF;
        self.emit(0xA000 | bits)
    }

    fn cond_fwd(&mut self, opcode: u16) -> usize {
        let slot = self.at;
        self.emit(opcode);
        slot
    }

    fn bt_fwd(&mut self) -> usize {
        self.cond_fwd(0x8900)
    }

    fn bf_fwd(&mut self) -> usize {
        self.cond_fwd(0x8B00)
    }

    fn bra_fwd(&mut self) -> usize {
        let slot = self.at;
        self.emit(0xA000);
        slot
    }

    fn patch_cond(&mut self, slot: usize) {
        let delta = isize::try_from(self.at).unwrap() - (isize::try_from(slot).unwrap() + 4);
        assert_eq!(delta % 2, 0);
        let disp = i8::try_from(delta / 2).expect("forward cond displacement out of range");
        let existing = u16::from_le_bytes([self.buf[slot], self.buf[slot + 1]]);
        let patched = (existing & 0xFF00) | u16::from(disp.to_le_bytes()[0]);
        self.buf[slot..slot + 2].copy_from_slice(&patched.to_le_bytes());
    }

    fn patch_bra(&mut self, slot: usize) {
        let delta = isize::try_from(self.at).unwrap() - (isize::try_from(slot).unwrap() + 4);
        assert_eq!(delta % 2, 0);
        let disp = i16::try_from(delta / 2).expect("forward bra displacement out of range");
        assert!((-2048..=2047).contains(&disp));
        let bits = u16::from_le_bytes(disp.to_le_bytes()) & 0x0FFF;
        let patched = 0xA000 | bits;
        self.buf[slot..slot + 2].copy_from_slice(&patched.to_le_bytes());
    }

    fn store32(&mut self, address: u32, value: u32) -> &mut Self {
        self.load_u32(0, value).load_u32(1, address).emit(0x2102)
    }

    fn halt(&mut self) -> &mut Self {
        let here = self.label();
        self.emit(SLEEP).bra(here).emit(NOP)
    }
}

fn rom_setup(rom: Vec<u8>) -> Setup {
    Setup {
        profile: ConsoleProfile::default(),
        boot: rom.into_boxed_slice(),
        flash: None,
        discs: DiscSet::default(),
        date: CivilTime::new(1_000_000_000).unwrap(),
        power: EMPTY,
    }
}

fn state_hash(system: &mut System<Dc>) -> StateHash {
    let (mut scratch, mut cache) = system.hash_tools();
    system.state_hash(&mut scratch, &mut cache).unwrap()
}

/// Emits `ldtlb_slot(r4=urc_slot, r5=pteh, r6=ptel)` at `0x0600` (pool `0x0680`).
/// Preserves existing `MMUCR` mode flags while targeting `URC = r4`.
fn emit_ldtlb_helper(rom: &mut [u8]) {
    let mut sub = Asm::new(rom, 0x0600, 0x0680);
    sub.load_u32(1, PTEH)
        .emit(0x2152) // PTEH = r5
        .load_u32(1, PTEL)
        .emit(0x2162) // PTEL = r6
        .mov_imm(0, 0)
        .load_u32(1, PTEA)
        .emit(0x2102) // PTEA = 0
        .load_u32(1, MMUCR)
        .emit(0x6012) // r0 = MMUCR
        .load_u32(2, 0xFFFF_03FF) // clear URC (bits 15:10)
        .emit(0x2029) // r0 &= mask
        .words(&[0x6343, 0x4318, 0x4308, 0x203B]) // r0 |= (r4 << 10)
        .emit(0x2102) // MMUCR = r0
        .words(&[0x0038, 0x000B, NOP]); // ldtlb; rts; nop
}

/// Emits a call from kernel into user mode (`SR = SR_USER`) at `user_pc`.
/// Stores `return_pc` at `KERNEL_RET_SLOT` so `TRAPA` returns right after `RTE; NOP`.
fn emit_enter_user(asm: &mut Asm<'_>, user_pc: u32) {
    let ret_patch = asm.load_u32(0, 0);
    // Patch the literal pool entry we just wrote once we know the return PC.
    let literal_pos = ret_patch.pool_at - 4;
    asm.load_u32(1, KERNEL_RET_SLOT)
        .emit(0x2102)
        .load_u32(0, SR_USER)
        .emit(0x403E) // ldc r0, ssr
        .load_u32(0, user_pc)
        .emit(0x404E) // ldc r0, spc
        .words(&[0x002B, NOP]); // rte; nop
    let ret_pc = 0xA000_0000 + u32::try_from(asm.label()).unwrap();
    asm.buf[literal_pos..literal_pos + 4].copy_from_slice(&ret_pc.to_le_bytes());
}

/// Emits the exception-logging snippet using Bank 1 registers `r0..r7` only.
/// Appends 6 words `(EXPEVT, TEA, PTEH, SPC, SSR, vector_tag)` to `LOG_BASE`.
fn emit_log_fault(asm: &mut Asm<'_>, vector_tag: u32) {
    // r6 = count, r7 = LOG_BASE + count * 24 (count * 16 + count * 8).
    asm.load_u32(1, RAM + u32::try_from(LOG_COUNT_SLOT).unwrap())
        .emit(0x6612) // r6 = count
        .words(&[
            0x6763, // r7 = count
            0x4708, // r7 <<= 2 (*4)
            0x4700, // r7 <<= 1 (*8)
            0x6273, // r2 = count * 8
            0x4700, // r7 <<= 1 (*16)
            0x372C, // r7 = count * 24
        ])
        .load_u32(2, RAM + u32::try_from(LOG_BASE).unwrap())
        .emit(0x372C) // r7 = &log[count]
        .add_imm(6, 1)
        .emit(0x2162) // store count + 1
        .load_u32(2, EXPEVT)
        .words(&[0x6022, 0x2702]) // [0] = EXPEVT
        .add_imm(7, 4)
        .load_u32(2, TEA)
        .words(&[0x6022, 0x2702]) // [1] = TEA
        .add_imm(7, 4)
        .load_u32(2, PTEH)
        .words(&[0x6022, 0x2702]) // [2] = PTEH
        .add_imm(7, 4)
        .words(&[0x0042, 0x2702]) // stc spc, r0; [3] = SPC
        .add_imm(7, 4)
        .words(&[0x0032, 0x2702]) // stc ssr, r0; [4] = SSR
        .add_imm(7, 4)
        .load_u32(0, vector_tag)
        .emit(0x2702); // [5] = vector_tag
}

/// Reads a logged 6-word fault record `(expevt, tea, pteh, spc, ssr, vector)`.
fn fault_record(machine: &Machine, index: usize) -> [u32; 6] {
    let base = LOG_BASE + index * 24;
    [
        word(machine, base),
        word(machine, base + 4),
        word(machine, base + 8),
        word(machine, base + 12),
        word(machine, base + 16),
        word(machine, base + 20),
    ]
}

/// Emits a `TRAPA` return-to-kernel + log-and-skip handler for Test 1.
fn emit_test1_handlers(rom: &mut [u8]) {
    // General handler at VBR + 0x100 (0x1100): handles TRAPA (0x160) & SQMD error (0x100).
    let mut general = Asm::new(rom, 0x1100, 0x1280);
    general
        .load_u32(1, EXPEVT)
        .emit(0x6012)
        .load_u32(2, 0x160)
        .emit(0x3020); // cmp/eq r2, r0
    let not_trapa = general.bf_fwd();
    // TRAPA: return to kernel at KERNEL_RET_SLOT with SR_KERNEL.
    general
        .load_u32(0, SR_KERNEL)
        .emit(0x403E)
        .load_u32(1, KERNEL_RET_SLOT)
        .emit(0x6012)
        .emit(0x404E)
        .words(&[0x002B, NOP]);
    general.patch_cond(not_trapa);
    emit_log_fault(&mut general, 0x0100);
    general
        .words(&[0x0042]) // stc spc, r0
        .add_imm(0, 2)
        .words(&[0x404E, 0x002B, NOP]); // ldc r0, spc; rte; nop

    // TLB Miss handler at VBR + 0x400 (0x1400): logs fault and skips instruction.
    let mut miss = Asm::new(rom, 0x1400, 0x1580);
    emit_log_fault(&mut miss, 0x0400);
    miss.words(&[0x0042])
        .add_imm(0, 2)
        .words(&[0x404E, 0x002B, NOP]);
}

/// Emits the three tiny user-mode snippets copied to `0x0C03_0000` (U0 `0x0030_0000`).
fn build_test1_user_page() -> Vec<u32> {
    let mut page = vec![0u8; 0x80];
    // 0x0030_0000: r8 = *(u32*)0x0040_0000; trapa #0x20
    let mut alias_fn = Asm::new(&mut page, 0x00, 0x10);
    alias_fn
        .load_u32(1, 0x0040_0000)
        .words(&[0x6812, 0xC320, NOP]);
    // 0x0030_0020: r9 = *(u32*)0x0060_0000 (SV user miss); trapa #0x20
    let mut supervisor_fn = Asm::new(&mut page, 0x20, 0x30);
    supervisor_fn
        .load_u32(1, 0x0060_0000)
        .words(&[0x6912, 0xC320, NOP]);
    // 0x0030_0040: *(u32*)0xE000_0000 = r0 (SQMD user fault); trapa #0x20
    let mut store_queue_fn = Asm::new(&mut page, 0x40, 0x50);
    store_queue_fn
        .load_u32(1, 0xE000_0000)
        .words(&[0x2102, 0xC320, NOP]);
    page.chunks_exact(4)
        .map(|chunk| u32::from_le_bytes(chunk.try_into().unwrap()))
        .collect()
}

/// Emits Phase 2 of Test 1 at `0x0800` (after `MMUCR.AT = 1`).
fn emit_test1_phase2(rom: &mut [u8]) {
    let mut run_p = Asm::new(rom, 0x0800, 0x0A00);
    // Write first & last longword of each page size under ASID=1.
    for &(vaddr, marker) in &[
        (0x0000_1000, 0x1000_0001),
        (0x0000_13FC, 0x1000_0002),
        (0x0002_0000, 0x4000_0001),
        (0x0002_0FFC, 0x4000_0002),
        (0x0010_0000, 0x6400_0001),
        (0x0010_FFFC, 0x6400_0002),
        (0xC020_0000, 0x0100_0001),
        (0xC02F_FFFC, 0x0100_0002),
    ] {
        run_p.store32(vaddr, marker);
    }
    // ASID=1 writes alias 0x0040_0000 and shared 0x0050_0000.
    run_p
        .store32(0x0040_0000, 0xAAAA_1111)
        .store32(0x0050_0000, 0x5555_0001)
        // Switch to ASID=2, write alias 0x0040_0000, read shared 0x0050_0000, update it.
        .store32(PTEH, 2)
        .store32(0x0040_0000, 0xBBBB_2222)
        .load_u32(1, 0x0050_0000)
        .emit(0x6012)
        .load_u32(1, RAM + 0x3000)
        .emit(0x2102)
        .store32(0x0050_0000, 0x5555_0002);

    // User-mode read of 0x0040_0000 under ASID=2 -> r8 -> 0xAC00_3004.
    emit_enter_user(&mut run_p, 0x0030_0000);
    run_p.load_u32(1, RAM + 0x3004).emit(0x2182);

    // Switch back to ASID=1; user-mode read of 0x0040_0000 -> r8 -> 0xAC00_3008.
    run_p.store32(PTEH, 1);
    emit_enter_user(&mut run_p, 0x0030_0000);
    run_p.load_u32(1, RAM + 0x3008).emit(0x2182);

    // Enable SV=1 & SQMD=1 under ASID=4:
    // - Privileged read of ASID-3 page (0x0060_0000) SUCCEEDS (SV ignores ASID in priv mode).
    // - User read of 0x0060_0000 MISSES (EXPEVT 0x040).
    // - User write to store queue 0xE000_0000 FAULTS (EXPEVT 0x100, SQMD).
    run_p
        .store32(PTEH, 4)
        .store32(MMUCR, MMUCR_AT | MMUCR_SV | MMUCR_SQMD)
        .load_u32(1, 0x0060_0000)
        .emit(0x6012)
        .load_u32(1, RAM + 0x300C)
        .emit(0x2102);
    emit_enter_user(&mut run_p, 0x0030_0020);
    emit_enter_user(&mut run_p, 0x0030_0040);
    run_p.store32(RAM + 0x3010, 0xC0DE_0001).halt();
}

/// Builds the ROM for Test 1 (LDTLB page sizes, ASID switching, SV, SQMD).
fn build_test1_rom() -> Vec<u8> {
    let mut rom = vec![0u8; 0x20_0000];
    emit_ldtlb_helper(&mut rom);
    emit_test1_handlers(&mut rom);
    emit_test1_phase2(&mut rom);

    let user_words = build_test1_user_page();
    for (idx, &val) in user_words.iter().enumerate() {
        let at = 0x2000 + idx * 4;
        rom[at..at + 4].copy_from_slice(&val.to_le_bytes());
    }

    let mut main = Asm::new(&mut rom, 0x0000, 0x0240);
    main.load_u32(0, VBR_BASE)
        .emit(0x402E)
        .load_u32(0, SR_KERNEL)
        .emit(0x400E);

    // Copy user-mode page into physical RAM 0x0C03_0000 (32 words).
    main.load_u32(2, 0xA000_2000)
        .load_u32(3, RAM + 0x3_0000)
        .mov_imm(4, 32);
    let cp_loop = main.label();
    main.emit(0x6026)
        .emit(0x2302)
        .add_imm(3, 4)
        .emit(0x4410)
        .bf(cp_loop);

    // Populate UTLB via LDTLB across all 4 page sizes + ASID 1/2 aliases + SH + SV + U0 code.
    main.load_u32(11, 0xA000_0600);
    let entries: &[(u32, u32, u32)] = &[
        (
            0,
            0x0000_1000 | 1,
            0x0C01_0000 | PTEL_V | PTEL_D | PR_USER_RW | SZ_1K,
        ),
        (
            1,
            0x0002_0000 | 1,
            0x0C02_0000 | PTEL_V | PTEL_D | PR_USER_RW | SZ_4K,
        ),
        (
            2,
            0x0010_0000 | 1,
            0x0C04_0000 | PTEL_V | PTEL_D | PR_USER_RW | SZ_64K,
        ),
        (
            3,
            0xC020_0000 | 1,
            0x0C20_0000 | PTEL_V | PTEL_D | PR_USER_RW | SZ_1M,
        ),
        (
            4,
            0x0040_0000 | 1,
            0x0C08_0000 | PTEL_V | PTEL_D | PR_USER_RW | SZ_4K,
        ),
        (
            5,
            0x0040_0000 | 2,
            0x0C09_0000 | PTEL_V | PTEL_D | PR_USER_RW | SZ_4K,
        ),
        (
            6,
            0x0050_0000 | 1,
            0x0C0A_0000 | PTEL_V | PTEL_D | PTEL_SH | PR_USER_RW | SZ_4K,
        ),
        (
            7,
            0x0060_0000 | 3,
            0x0C0B_0000 | PTEL_V | PTEL_D | PR_USER_RW | SZ_4K,
        ),
        (
            8,
            0x0030_0000,
            0x0C03_0000 | PTEL_V | PTEL_D | PTEL_SH | PR_USER_RW | SZ_4K,
        ),
    ];
    for &(slot, pteh, ptel) in entries {
        main.load_u32(4, slot)
            .load_u32(5, pteh)
            .load_u32(6, ptel)
            .words(&[0x4B0B, NOP]);
    }

    // Enable MMU (AT=1, SV=0), ASID=1, and jump to phase 2 at 0x0800.
    main.store32(RAM + 0xB_0000, 0x5EED_0003)
        .store32(PTEH, 1)
        .store32(MMUCR, MMUCR_AT)
        .load_u32(0, 0xA000_0800)
        .words(&[0x402B, NOP]);
    rom
}

#[test]
fn wince_ldtlb_page_sizes_asid_switching_and_sv_mode() {
    let mut machine = Machine::new(rom_setup(build_test1_rom())).unwrap();
    run(&mut machine, 50_000 * CORE);

    assert_eq!(word(&machine, 0x3010), 0xC0DE_0001, "program completed");
    // All four page sizes translated accurately at start and end offsets.
    assert_eq!(word(&machine, 0x1_0000), 0x1000_0001);
    assert_eq!(word(&machine, 0x1_03FC), 0x1000_0002);
    assert_eq!(word(&machine, 0x2_0000), 0x4000_0001);
    assert_eq!(word(&machine, 0x2_0FFC), 0x4000_0002);
    assert_eq!(word(&machine, 0x4_0000), 0x6400_0001);
    assert_eq!(word(&machine, 0x4_FFFC), 0x6400_0002);
    assert_eq!(word(&machine, 0x20_0000), 0x0100_0001);
    assert_eq!(word(&machine, 0x2F_FFFC), 0x0100_0002);

    // Distinct physical pages under ASID 1 vs ASID 2, and shared page (SH=1).
    assert_eq!(word(&machine, 0x8_0000), 0xAAAA_1111);
    assert_eq!(word(&machine, 0x9_0000), 0xBBBB_2222);
    assert_eq!(word(&machine, 0xA_0000), 0x5555_0002);
    assert_eq!(word(&machine, 0x3000), 0x5555_0001);
    assert_eq!(word(&machine, 0x3004), 0xBBBB_2222, "user read ASID 2");
    assert_eq!(word(&machine, 0x3008), 0xAAAA_1111, "user read ASID 1");

    // SV=1 allowed kernel access across ASIDs, but user mode faulted; SQMD blocked user SQ.
    assert_eq!(word(&machine, 0x300C), 0x5EED_0003);
    assert_eq!(word(&machine, LOG_COUNT_SLOT), 2);
    let sv_miss = fault_record(&machine, 0);
    assert_eq!(
        sv_miss,
        [
            0x040,
            0x0060_0000,
            0x0060_0004,
            0x0030_0022,
            SR_USER,
            0x0400
        ]
    );
    let sqmd_fault = fault_record(&machine, 1);
    assert_eq!(
        sqmd_fault,
        [
            0x100,
            0xE000_0000,
            0xE000_0004,
            0x0030_0042,
            SR_USER,
            0x0100
        ]
    );
}

/// Emits the General exception handler (`VBR+0x100`) for Test 2.
fn emit_test2_general_handler(rom: &mut [u8]) {
    let mut general = Asm::new(rom, 0x1100, 0x1280);
    general
        .load_u32(1, EXPEVT)
        .emit(0x6012)
        .load_u32(2, 0x160)
        .emit(0x3020);
    let not_trapa = general.bf_fwd();
    general
        .load_u32(0, SR_KERNEL)
        .emit(0x403E)
        .load_u32(1, KERNEL_RET_SLOT)
        .emit(0x6012)
        .emit(0x404E)
        .words(&[0x002B, NOP]);
    general.patch_cond(not_trapa);

    emit_log_fault(&mut general, 0x0100);
    general.load_u32(1, EXPEVT).emit(0x6412); // r4 = EXPEVT

    // InitialPageWrite (0x080): associative write VPN | ARRAY_D | ARRAY_V -> 0xF600_0080.
    general.load_u32(2, 0x080).emit(0x3420);
    let not_init_wr = general.bf_fwd();
    general
        .load_u32(1, PTEH)
        .emit(0x6012)
        .load_u32(2, 0xFFFF_FC00)
        .emit(0x2029)
        .load_u32(2, ARRAY_D | ARRAY_V)
        .emit(0x202B)
        .load_u32(1, UTLB_ASSOC)
        .emit(0x2102)
        .words(&[0x002B, NOP]);
    general.patch_cond(not_init_wr);

    // DataTlbProtectionWrite (0x0C0): upgrade slot 40 (0x28).
    general.load_u32(2, 0x0C0).emit(0x3420);
    let not_wr_prot = general.bf_fwd();
    general
        .load_u32(1, UTLB_DATA | (0x28 << 8))
        .emit(0x6012)
        .load_u32(2, PR_USER_RW)
        .emit(0x202B)
        .emit(0x2102)
        .words(&[0x002B, NOP]);
    general.patch_cond(not_wr_prot);

    // ProtectionRead / ITLB Protection (0x0A0): dispatch by TEA VPN (0x0074_0000 vs 0x0075_0000).
    general
        .load_u32(1, TEA)
        .emit(0x6012)
        .load_u32(2, 0xFFFF_FC00)
        .emit(0x2029)
        .load_u32(2, 0x0074_0000)
        .emit(0x3020);
    let is_itlb_prot = general.bf_fwd();
    general
        .load_u32(1, UTLB_DATA | (0x29 << 8))
        .emit(0x6012)
        .load_u32(2, PR_USER_RW)
        .emit(0x202B)
        .emit(0x2102)
        .words(&[0x002B, NOP]);

    general.patch_cond(is_itlb_prot);
    // Upgrade slot 42 (0x2A) and push updated entry into ITLB via associative write.
    general
        .load_u32(1, UTLB_DATA | (0x2A << 8))
        .emit(0x6012)
        .load_u32(2, PR_USER_RW)
        .emit(0x202B)
        .emit(0x2102)
        .store32(UTLB_ASSOC, 0x0075_0000 | ARRAY_D | ARRAY_V)
        .words(&[0x002B, NOP]);
}

/// Emits the TLB Miss refill handler (`VBR+0x400`) for Test 2.
fn emit_test2_miss_handler(rom: &mut [u8]) {
    let mut miss = Asm::new(rom, 0x1400, 0x1580);
    emit_log_fault(&mut miss, 0x0400);
    miss.load_u32(1, PTEH)
        .emit(0x6412)
        .load_u32(2, 0xFFFF_FC00)
        .emit(0x2429); // r4 = VPN

    // 0x0070_0000 -> 0x0C0C_0000 (code page, V|D|PR_USER_RW|4K).
    miss.load_u32(2, 0x0070_0000).emit(0x3420);
    let not_70 = miss.bf_fwd();
    miss.store32(PTEL, 0x0C0C_0000 | PTEL_V | PTEL_D | PR_USER_RW | SZ_4K)
        .words(&[0x0038, 0x002B, NOP]);
    miss.patch_cond(not_70);

    // 0x0071_0000 -> 0x0C0D_0000 (clean page: D=0 so later write raises 0x080!).
    miss.load_u32(2, 0x0071_0000).emit(0x3420);
    let not_71 = miss.bf_fwd();
    miss.store32(PTEL, 0x0C0D_0000 | PTEL_V | PR_USER_RW | SZ_4K)
        .words(&[0x0038, 0x002B, NOP]);
    miss.patch_cond(not_71);

    // 0x0072_0000 -> 0x0C0E_0000 (delay-slot store target, V|D|PR_USER_RW|4K).
    miss.store32(PTEL, 0x0C0E_0000 | PTEL_V | PTEL_D | PR_USER_RW | SZ_4K)
        .words(&[0x0038, 0x002B, NOP]);
}

/// Builds the virtual code pages for Test 2 (`0x0070_0000` and `0x0075_0000`),
/// returning `(page_70, page_75, delay_branch_pc)`.
fn build_test2_virt_pages() -> (Vec<u32>, Vec<u32>, u32) {
    let mut page70 = vec![0u8; 0x100];
    // Kernel virtual routine at 0x0070_0000 (pool at 0x0040):
    let mut kernel_code = Asm::new(&mut page70, 0x00, 0x40);
    // Event 2: DTLB load miss at 0x0071_0014 -> r8 = 0xCAFE_BABE.
    kernel_code
        .load_u32(1, 0x0071_0014)
        .emit(0x6812)
        // Event 3: Initial page write at 0x0071_0020 (clean page).
        .store32(0x0071_0020, 0xDEAD_BEEF)
        // Event 4: DTLB store miss in the delay slot of `bra after_poison`!
        .load_u32(0, 0xD00D_F00D)
        .load_u32(4, 0x0072_0008);
    let delay_branch_offset = kernel_code.label();
    let skip_poison = kernel_code.bra_fwd();
    kernel_code.emit(0x2402); // delay slot: mov.l r0, @r4 (faults with EXPEVT 0x060!)
    kernel_code.mov_imm(10, 99); // poison: must be skipped when bra re-executes!
    kernel_code.patch_bra(skip_poison);
    // Event 5: DTLB write protection fault at 0x0073_0004 (read-only slot 40).
    kernel_code
        .store32(0x0073_0004, 0x1122_3344)
        .words(&[0x000B, NOP]); // rts; nop

    // User virtual routine at 0x0070_0080 (pool at 0x00C0):
    let mut user_code = Asm::new(&mut page70, 0x80, 0xC0);
    // Event 6: DTLB read protection fault at 0x0074_0000 (kernel-only slot 41).
    user_code
        .load_u32(1, 0x0074_0000)
        .emit(0x6912) // r9 = *(u32*)0x0074_0000 (0xFEED_FACE)
        .load_u32(1, 0x0072_0010)
        .emit(0x2192) // save r9 to 0x0072_0010
        // Event 7: ITLB protection fault jumping to 0x0075_0000 (kernel-only slot 42).
        .load_u32(0, 0x0075_0000)
        .words(&[0x402B, NOP]); // jmp @r0; nop

    // Second user virtual code page at 0x0075_0000 (pool at 0x0020):
    let mut page75 = vec![0u8; 0x40];
    let mut target = Asm::new(&mut page75, 0x00, 0x20);
    target
        .store32(0x0072_0014, 0x7500_0007)
        .words(&[0xC320, NOP]); // trapa #0x20

    let to_words = |bytes: &[u8]| -> Vec<u32> {
        bytes
            .chunks_exact(4)
            .map(|chunk| u32::from_le_bytes(chunk.try_into().unwrap()))
            .collect()
    };
    (
        to_words(&page70),
        to_words(&page75),
        0x0070_0000 + u32::try_from(delay_branch_offset).unwrap(),
    )
}

/// Builds the ROM for Test 2, returning `(rom, delay_branch_pc)`.
fn build_test2_rom() -> (Vec<u8>, u32) {
    let mut rom = vec![0u8; 0x20_0000];
    emit_test2_general_handler(&mut rom);
    emit_test2_miss_handler(&mut rom);
    let (page70, page75, delay_branch_pc) = build_test2_virt_pages();
    for (idx, &val) in page70.iter().enumerate() {
        let at = 0x2000 + idx * 4;
        rom[at..at + 4].copy_from_slice(&val.to_le_bytes());
    }
    for (idx, &val) in page75.iter().enumerate() {
        let at = 0x2200 + idx * 4;
        rom[at..at + 4].copy_from_slice(&val.to_le_bytes());
    }

    let mut main = Asm::new(&mut rom, 0x0000, 0x0220);
    main.load_u32(0, VBR_BASE)
        .emit(0x402E)
        .load_u32(0, SR_KERNEL)
        .emit(0x400E)
        .mov_imm(10, 0);

    // Copy page70 -> 0x0C0C_0000 (64 words) and page75 -> 0x0C11_0000 (16 words).
    for (src, dst, count) in [
        (0xA000_2000, RAM + 0xC_0000, 64_i8),
        (0xA000_2200, RAM + 0x11_0000, 16_i8),
    ] {
        main.load_u32(2, src).load_u32(3, dst).mov_imm(4, count);
        let cp = main.label();
        main.emit(0x6026)
            .emit(0x2302)
            .add_imm(3, 4)
            .emit(0x4410)
            .bf(cp);
    }

    // Seed physical memory for load-miss and read-protection checks.
    main.store32(RAM + 0xD_0014, 0xCAFE_BABE)
        .store32(RAM + 0x10_0000, 0xFEED_FACE);

    // Pre-install pinned protection-test entries at UTLB slots 40, 41, 42 (>= URB=32).
    for (slot, vpn, ptel) in [
        (
            40u32,
            0x0073_0000 | ARRAY_V | ARRAY_D | 7,
            0x0C0F_0000 | PTEL_V | PTEL_D | PR_USER_RO | SZ_4K,
        ),
        (
            41u32,
            0x0074_0000 | ARRAY_V | ARRAY_D | 7,
            0x0C10_0000 | PTEL_V | PTEL_D | PR_PRIV_RW | SZ_4K,
        ),
        (
            42u32,
            0x0075_0000 | ARRAY_V | ARRAY_D | 7,
            0x0C11_0000 | PTEL_V | PTEL_D | PR_PRIV_RW | SZ_4K,
        ),
    ] {
        main.store32(UTLB_ADDR | (slot << 8), vpn)
            .store32(UTLB_DATA | (slot << 8), ptel);
    }

    // Enable MMU with URB=32 (0x20) and ASID=7, clear T left set by copy-loop DT,
    // then call 0x0070_0000 (triggers Event 1..5).
    main.store32(PTEH, 7)
        .store32(MMUCR, (0x20 << 18) | MMUCR_AT)
        .load_u32(0, 0x0070_0000)
        .words(&[0x0008, 0x400B, NOP]); // clrt; jsr @r0; nop

    // Enter user mode at 0x0070_0080 (triggers Event 6 & 7, returns via TRAPA).
    emit_enter_user(&mut main, 0x0070_0080);

    // Record final kernel markers and halt.
    main.load_u32(1, RAM + 0x3100)
        .emit(0x2182) // r8 = 0xCAFE_BABE
        .load_u32(1, RAM + 0x3104)
        .emit(0x21A2) // r10 = 0 (poison skipped)
        .store32(RAM + 0x3108, 0xC0DE_0002)
        .halt();

    (rom, delay_branch_pc)
}

#[test]
fn wince_tlb_miss_initial_write_protection_and_delay_slot_faults() {
    let (rom, delay_branch_pc) = build_test2_rom();
    let mut machine = Machine::new(rom_setup(rom)).unwrap();
    run(&mut machine, 60_000 * CORE);

    assert_eq!(word(&machine, 0x3108), 0xC0DE_0002, "all 7 faults resumed");
    assert_eq!(word(&machine, 0x3100), 0xCAFE_BABE, "DTLB load resumed");
    assert_eq!(word(&machine, 0x3104), 0, "delay-slot branch re-executed");
    assert_eq!(word(&machine, 0xD_0020), 0xDEAD_BEEF, "initial write done");
    assert_eq!(word(&machine, 0xE_0008), 0xD00D_F00D, "delay-slot store");
    assert_eq!(word(&machine, 0xF_0004), 0x1122_3344, "write prot resumed");
    assert_eq!(word(&machine, 0xE_0010), 0xFEED_FACE, "read prot resumed");
    assert_eq!(word(&machine, 0xE_0014), 0x7500_0007, "ITLB prot resumed");

    // Inspect all 7 logged (EXPEVT, TEA, PTEH, SPC, SSR, vector) records.
    assert_eq!(word(&machine, LOG_COUNT_SLOT), 7);
    // 0: ITLB miss (0x040) at 0x0070_0000.
    let itlb_miss = fault_record(&machine, 0);
    assert_eq!(
        itlb_miss,
        [
            0x040,
            0x0070_0000,
            0x0070_0007,
            0x0070_0000,
            SR_KERNEL,
            0x0400
        ]
    );
    // 1: DTLB load miss (0x040) at 0x0071_0014.
    let dtlb_load = fault_record(&machine, 1);
    assert_eq!(
        (
            dtlb_load[0],
            dtlb_load[1],
            dtlb_load[2],
            dtlb_load[4],
            dtlb_load[5]
        ),
        (0x040, 0x0071_0014, 0x0071_0007, SR_KERNEL, 0x0400)
    );
    // 2: Initial page write (0x080) at 0x0071_0020 -> General vector 0x100.
    let init_wr = fault_record(&machine, 2);
    assert_eq!(
        (init_wr[0], init_wr[1], init_wr[2], init_wr[4], init_wr[5]),
        (0x080, 0x0071_0020, 0x0071_0007, SR_KERNEL, 0x0100)
    );
    // 3: DTLB store miss (0x060) in delay slot -> SPC MUST equal delay_branch_pc!
    let delay_store = fault_record(&machine, 3);
    assert_eq!(
        delay_store,
        [
            0x060,
            0x0072_0008,
            0x0072_0007,
            delay_branch_pc,
            SR_KERNEL,
            0x0400
        ]
    );
    // 4: DTLB write protection violation (0x0C0) at 0x0073_0004.
    let write_prot = fault_record(&machine, 4);
    assert_eq!(
        (
            write_prot[0],
            write_prot[1],
            write_prot[2],
            write_prot[4],
            write_prot[5]
        ),
        (0x0C0, 0x0073_0004, 0x0073_0007, SR_KERNEL, 0x0100)
    );
    // 5: User-mode DTLB read protection violation (0x0A0) at 0x0074_0000.
    let read_prot = fault_record(&machine, 5);
    assert_eq!(
        (
            read_prot[0],
            read_prot[1],
            read_prot[2],
            read_prot[4],
            read_prot[5]
        ),
        (0x0A0, 0x0074_0000, 0x0074_0007, SR_USER, 0x0100)
    );
    // 6: User-mode ITLB protection violation (0x0A0) at 0x0075_0000.
    let itlb_prot = fault_record(&machine, 6);
    assert_eq!(
        itlb_prot,
        [
            0x0A0,
            0x0075_0000,
            0x0075_0007,
            0x0075_0000,
            SR_USER,
            0x0100
        ]
    );
}

/// Writes an array of `u32` words into `rom` at `offset`.
fn put_words(rom: &mut [u8], offset: usize, list: &[u32]) {
    for (idx, &val) in list.iter().enumerate() {
        let at = offset + idx * 4;
        rom[at..at + 4].copy_from_slice(&val.to_le_bytes());
    }
}

const HOLLY_P3: u32 = 0xC000_0000;

/// Packs two 16-bit fields of a raster timing register.
const fn pair(high: u32, low: u32) -> u32 {
    (high << 16) | low
}

/// Packs `FB_R_SIZE`: modulus, lines minus one, and 32-bit words per line minus one.
const fn fb_size(modulus: u32, lines: u32, words: u32) -> u32 {
    (modulus << 20) | (lines << 10) | words
}

/// Emits the P3 Holly register table, background plane, region array, and TA
/// parameter blocks for Test 3 into `rom`.
fn emit_test3_tables(rom: &mut [u8]) {
    const PAIR_HBLANK: u32 = pair(126, 837);
    const PAIR_VBLANK: u32 = pair(36, 516);
    const PAIR_STARTY: u32 = pair(40, 40);
    const VGA_FB_SIZE: u32 = fb_size(1, 479, 319);

    let reg_writes: &[(u32, u32)] = &[
        (HOLLY_P3 + reg::SOFTRESET, 0),
        (HOLLY_P3 + reg::TA_GLOB_TILE_CLIP, 1),
        (HOLLY_P3 + reg::TA_ALLOC_CTRL, 1),
        (HOLLY_P3 + reg::TA_ISP_BASE, PVR_PARAMS),
        (HOLLY_P3 + reg::TA_ISP_LIMIT, PVR_PARAMS + 0x1_0000),
        (HOLLY_P3 + reg::TA_OL_BASE, PVR_LISTS),
        (HOLLY_P3 + reg::TA_OL_LIMIT, PVR_LISTS + 0x1_0000),
        (HOLLY_P3 + reg::TA_NEXT_OPB_INIT, PVR_LISTS + 0x1000),
        (HOLLY_P3 + reg::TA_LIST_INIT, 1 << 31),
        (HOLLY_P3 + reg::PARAM_BASE, PVR_PARAMS),
        (HOLLY_P3 + reg::REGION_BASE, PVR_REGIONS),
        (HOLLY_P3 + reg::FPU_PARAM_CFG, 0),
        (HOLLY_P3 + reg::ISP_BACKGND_T, (1 << 24) | (0x1000 << 1)),
        (HOLLY_P3 + reg::ISP_BACKGND_D, 0),
        (HOLLY_P3 + reg::FB_W_CTRL, 1),
        (HOLLY_P3 + reg::FB_W_LINESTRIDE, 160),
        (HOLLY_P3 + reg::FB_W_SOF1, PVR_FRAME),
        (HOLLY_P3 + reg::FB_X_CLIP, 639 << 16),
        (HOLLY_P3 + reg::FB_Y_CLIP, 479 << 16),
        (HOLLY_P3 + reg::SPG_LOAD, 0x020C_0359),
        (HOLLY_P3 + reg::SPG_CONTROL, 0x100),
        (HOLLY_P3 + reg::SPG_HBLANK, PAIR_HBLANK),
        (HOLLY_P3 + reg::SPG_VBLANK, PAIR_VBLANK),
        (HOLLY_P3 + reg::VO_STARTX, 172),
        (HOLLY_P3 + reg::VO_STARTY, PAIR_STARTY),
        (HOLLY_P3 + reg::VO_CONTROL, 0x0016_0000),
        (HOLLY_P3 + reg::FB_R_SIZE, VGA_FB_SIZE),
        (HOLLY_P3 + reg::FB_R_SOF1, PVR_FRAME),
        (HOLLY_P3 + reg::VO_BORDER_COL, 0x0022_1100),
        (HOLLY_P3 + reg::FB_R_CTRL, 0x0080_0005),
    ];
    let mut flat = Vec::with_capacity(reg_writes.len() * 2 + 1);
    for &(addr, val) in reg_writes {
        flat.push(addr);
        flat.push(val);
    }
    flat.push(0);
    put_words(rom, 0x2000, &flat);

    // 2 x 32-byte background plane bursts at 0x2400 -> SQ to 0xE100_1000 (VRAM 0x0510_1000).
    let mut bg = vec![0u32, PVR_TSP_REPLACE, 0];
    for (pos_x, pos_y) in [(0.0_f32, 0.0_f32), (64.0, 0.0), (0.0, 64.0)] {
        bg.extend([pos_x, pos_y, 0.5_f32].map(f32::to_bits));
        bg.push(0x0000_00FF);
    }
    bg.resize(16, 0);
    put_words(rom, 0x2400, &bg);

    // 2 x 32-byte region array bursts at 0x2500 -> SQ to 0xE130_0000 (VRAM 0x0530_0000).
    let mut regions = vec![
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
    regions.resize(16, 0);
    put_words(rom, 0x2500, &regions);

    // 5 x 32-byte TA parameter bursts at 0x2600 -> SQ to 0xE000_0000/0xE000_0020 (TA 0x1000_0000).
    let corner = |control: u32, pos_x: f32, pos_y: f32| -> [u32; 8] {
        let [bx, by, bz] = [pos_x, pos_y, 0.5_f32].map(f32::to_bits);
        [control, bx, by, bz, 0, 0, 0x00FF_8000, 0]
    };
    let ta_blocks = [
        [0x8080_0000, PVR_ISP_ALWAYS, PVR_TSP_REPLACE, 0, 0, 0, 0, 0],
        corner(0xE000_0000, 32.0, 0.0),
        corner(0xE000_0000, 128.0, 0.0),
        corner(0xF000_0000, 32.0, 96.0),
        [0; 8],
    ];
    for (idx, block) in ta_blocks.iter().enumerate() {
        put_words(rom, 0x2600 + idx * 32, block);
    }
}

/// Builds the ROM for Test 3: translated store queues (`MMUCR.AT = 1`, `QACR = 0`)
/// feeding Holly TA & VRAM + P3-translated Holly CORE registers.
fn build_test3_rom() -> Vec<u8> {
    let mut rom = vec![0u8; 0x20_0000];
    emit_ldtlb_helper(&mut rom);
    emit_test3_tables(&mut rom);

    // Helper: sq_bursts(r4=src, r5=sq_dst, r6=blocks) at 0x0800 (pool 0x0880).
    // Uses SQ0 and SQ1 alternately by advancing sq_dst by 32 per burst.
    let mut sq = Asm::new(&mut rom, 0x0800, 0x0880);
    let blk = sq.label();
    sq.emit(0x6353) // mov r5, r3 (write cursor)
        .mov_imm(7, 8);
    let wrd = sq.label();
    sq.emit(0x6046) // mov.l @r4+, r0
        .emit(0x2302) // mov.l r0, @r3
        .add_imm(3, 4)
        .emit(0x4710) // dt r7
        .bf(wrd)
        .emit(0x0583) // pref @r5
        .add_imm(5, 32)
        .emit(0x4610) // dt r6
        .bf(blk)
        .words(&[0x000B, NOP]);

    // Main at 0x0000 (pool 0x0200):
    let mut main = Asm::new(&mut rom, 0x0000, 0x0200);
    main.load_u32(0, SR_KERNEL).emit(0x400E);
    // Deliberately point QACR0/QACR1 at 0 (Boot ROM) to prove AT=1 uses UTLB instead.
    main.store32(QACR0, 0)
        .store32(QACR1, 0)
        .load_u32(11, 0xA000_0600);
    for &(slot, pteh, ptel) in &[
        (
            0u32,
            0xE000_0000 | 9,
            0x1000_0000 | PTEL_V | PTEL_D | PR_USER_RW | SZ_64K,
        ),
        (
            1,
            0xE100_0000 | 9,
            0x0510_0000 | PTEL_V | PTEL_D | PR_USER_RW | SZ_64K,
        ),
        (
            2,
            0xE130_0000 | 9,
            0x0530_0000 | PTEL_V | PTEL_D | PR_USER_RW | SZ_64K,
        ),
        (
            3,
            HOLLY_P3 | 9,
            0x005F_8000 | PTEL_V | PTEL_D | PR_PRIV_RW | SZ_4K,
        ),
    ] {
        main.load_u32(4, slot)
            .load_u32(5, pteh)
            .load_u32(6, ptel)
            .words(&[0x4B0B, NOP]);
    }
    main.store32(PTEH, 9).store32(MMUCR, MMUCR_AT);

    // Program Holly registers through P3-translated addresses.
    main.load_u32(2, 0xA000_2000);
    let reg_loop = main.label();
    main.emit(0x6126).emit(0x2118);
    let reg_done = main.bt_fwd();
    main.emit(0x6026).emit(0x2102).bra(reg_loop).emit(NOP);
    main.patch_cond(reg_done);

    // Stream background, region array, and TA parameters through translated Store Queues!
    main.load_u32(12, 0xA000_0800);
    for &(src, dst, count) in &[
        (0xA000_2400, 0xE100_1000, 2_i8),
        (0xA000_2500, 0xE130_0000, 2_i8),
        (0xA000_2600, 0xE000_0000, 5_i8),
    ] {
        main.load_u32(4, src)
            .load_u32(5, dst)
            .mov_imm(6, count)
            .words(&[0x4C0B, NOP]);
    }
    // Start render via P3-translated STARTRENDER and halt.
    main.store32(HOLLY_P3 + reg::STARTRENDER, 1)
        .store32(RAM + 0x3200, 0xC0DE_0003)
        .halt();
    rom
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

fn fb_pixel_565(machine: &Machine, col: u32, row: u32) -> u16 {
    let offset = PVR_FRAME + row * 1280 + col * 2;
    u16::from_le_bytes(vram::read::<2>(
        machine.texture_memory(),
        Path::Narrow,
        offset,
    ))
}

#[test]
fn wince_translated_store_queue_bursts_feed_holly_ta_and_render_framebuffer() {
    let mut system = Dc::power_on(rom_setup(build_test3_rom()), NonZeroU64::MIN).unwrap();
    // Run past setup, render (~20 us), and the first partial field, then inspect a full field.
    let mut recovery = system.slot();
    let settle = Time::dc(200_000 * CORE);
    assert_eq!(
        system.run_dc_with_output(&mut Play, settle, &mut recovery, &mut ()),
        RunOutcome::Reached(settle)
    );

    let machine = system.machine();
    assert_eq!(word(machine, 0x3200), 0xC0DE_0003);
    assert!(machine.processor().on_chip.mmu.on());
    assert_eq!(machine.board().irq.read(SB_ISTERR), Some(0));
    let nrm = machine.board().irq.read(SB_ISTNRM).unwrap();
    assert_ne!(
        nrm & (1 << normal::OPAQUE_DONE),
        0,
        "TA list via translated SQ"
    );
    assert_ne!(nrm & (1 << normal::RENDER_DONE_VIDEO), 0, "render complete");

    for row in [0u32, 31] {
        assert_eq!(fb_pixel_565(machine, 0, row), 0x001F, "blue row {row}");
        assert_eq!(fb_pixel_565(machine, 32, row), 0xFC00, "orange row {row}");
    }

    // Skip the setup field, then verify the complete VGA field readout.
    next_field(&mut system, |_| {});
    let blue = PixelCode::rgb888(SourceId::DcHolly, Some([0, 0, 0xF8]));
    let orange = PixelCode::rgb888(SourceId::DcHolly, Some([0xF8, 0x80, 0]));
    next_field(&mut system, |field| {
        assert!(field.info.complete);
        assert!(field.digest().is_some());
        let entry = &field.lines[40];
        let span = &field.spans[entry.first_span as usize + 1];
        let start = span.first as usize;
        let pixels = &field.codes[start..start + usize::from(span.count)];
        assert_eq!(pixels[46], blue);
        assert_eq!(pixels[46 + 31], blue);
        assert_eq!(pixels[46 + 32], orange);
        assert_eq!(pixels[46 + 63], orange);
    });
}

/// Builds the ROM for Test 4: continuous execution bouncing between translated
/// `P0` (`0x0010_0000`) and `P3` (`0xC010_0000`) code/data pages + translated SQs.
fn build_test4_rom() -> Vec<u8> {
    let mut rom = vec![0u8; 0x20_0000];
    emit_ldtlb_helper(&mut rom);

    // P0 loop (copied to phys 0x0C01_0000, executed at 0x0010_0000):
    // Runs 600 iterations: calls P3 helper (0xC010_0000), updates P0 data (0x0011_0000),
    // and flushes a 32-byte translated store-queue burst (0xE000_0000 -> 0x0C05_0000).
    let mut p0_buf = vec![0u8; 0x80];
    let mut p0 = Asm::new(&mut p0_buf, 0x00, 0x40);
    p0.load_u32(8, 600)
        .load_u32(9, 0x0011_0000) // P0 data
        .load_u32(10, 0xE000_0000) // translated SQ
        .load_u32(12, 0xC010_0000); // P3 subroutine
    let loop_top = p0.label();
    p0.words(&[
        0x4C0B, NOP,    // jsr @r12 (P3 helper); nop
        0x6092, // r0 = *p0_data
        0x308C, // r0 += r8
        0x2902, // *p0_data = r0
        0x2A02, // sq[0] = r0
        0x0A83, // pref @r10 -> phys 0x0C05_0000
        0x4810, // dt r8
    ])
    .bf(loop_top)
    .store32(0xC011_0004, 0xC0DE_0004)
    .halt();
    rom[0x2000..0x2080].copy_from_slice(&p0_buf);

    // P3 subroutine (copied to phys 0x0C03_0000, executed at 0xC010_0000):
    // Accumulates `(r8 ^ 0x5A)` into P3 data at `0xC011_0000` and returns to P0.
    let mut p3_buf = vec![0u8; 0x40];
    let mut p3 = Asm::new(&mut p3_buf, 0x00, 0x20);
    p3.load_u32(1, 0xC011_0000).words(&[
        0x6012, // r0 = *p3_data
        0x6283, // r2 = r8
        0x302C, // r0 += r2
        0xCA5A, // xor #0x5A, r0
        0x2102, // *p3_data = r0
        0x000B, NOP, // rts; nop
    ]);
    rom[0x2100..0x2140].copy_from_slice(&p3_buf);

    let mut main = Asm::new(&mut rom, 0x0000, 0x0200);
    main.load_u32(0, SR_KERNEL).emit(0x400E).store32(QACR0, 0);
    for (src, dst, count) in [
        (0xA000_2000, RAM + 0x1_0000, 32_i8),
        (0xA000_2100, RAM + 0x3_0000, 16_i8),
    ] {
        main.load_u32(2, src).load_u32(3, dst).mov_imm(4, count);
        let cp = main.label();
        main.emit(0x6026)
            .emit(0x2302)
            .add_imm(3, 4)
            .emit(0x4410)
            .bf(cp);
    }

    main.load_u32(11, 0xA000_0600);
    for &(slot, pteh, ptel) in &[
        (
            0u32,
            0x0010_0000 | 5,
            0x0C01_0000 | PTEL_V | PTEL_D | PR_USER_RW | SZ_4K,
        ),
        (
            1,
            0x0011_0000 | 5,
            0x0C02_0000 | PTEL_V | PTEL_D | PR_USER_RW | SZ_4K,
        ),
        (
            2,
            0xC010_0000 | 5,
            0x0C03_0000 | PTEL_V | PTEL_D | PR_PRIV_RW | SZ_4K,
        ),
        (
            3,
            0xC011_0000 | 5,
            0x0C04_0000 | PTEL_V | PTEL_D | PR_PRIV_RW | SZ_4K,
        ),
        (
            4,
            0xE000_0000 | 5,
            0x0C05_0000 | PTEL_V | PTEL_D | PR_PRIV_RW | SZ_4K,
        ),
    ] {
        main.load_u32(4, slot)
            .load_u32(5, pteh)
            .load_u32(6, ptel)
            .words(&[0x4B0B, NOP]);
    }
    main.store32(PTEH, 5)
        .store32(MMUCR, MMUCR_AT)
        .load_u32(0, 0x0010_0000)
        .words(&[0x402B, NOP]); // jmp @r0 (enter translated P0); nop
    rom
}

#[test]
fn wince_savestate_roundtrip_while_executing_in_translated_p0_and_p3_space() {
    let rom = build_test4_rom();
    let end = Time::dc(40_000 * CORE);

    let mut reference = Dc::power_on(rom_setup(rom.clone()), NonZeroU64::new(1).unwrap()).unwrap();
    let mut ref_slot = reference.slot();
    assert_eq!(
        reference.run_dc_with_output(&mut Play, end, &mut ref_slot, &mut ()),
        RunOutcome::Reached(end)
    );
    let expected_sum: u32 = (1..=600).sum();
    assert_eq!(word(reference.machine(), 0x4_0004), 0xC0DE_0004);
    assert_eq!(word(reference.machine(), 0x2_0000), expected_sum);
    assert_eq!(word(reference.machine(), 0x5_0000), expected_sum);
    let expected_p3_acc = word(reference.machine(), 0x4_0000);
    assert_ne!(expected_p3_acc, 0);
    let expected_hash = state_hash(&mut reference);

    // Save/restore mid-execution at two distinct virtual spaces:
    // 1. Actively executing inside translated P0 (0x0010_0000..0x0010_1000).
    // 2. Actively executing inside translated P3 (0xC010_0000..0xC010_1000).
    for (idx, region) in [
        (0u64, 0x0010_0000u32..0x0010_1000),
        (1, 0xC010_0000..0xC010_1000),
    ] {
        let mut live =
            Dc::power_on(rom_setup(rom.clone()), NonZeroU64::new(10 + idx).unwrap()).unwrap();
        let mut recovery = live.slot();
        // Run partway first so the loop has progressed ~150+ iterations before cutting.
        let warmup = Time::dc(6_000 * CORE);
        assert_eq!(
            live.run_dc_with_output(&mut Play, warmup, &mut recovery, &mut ()),
            RunOutcome::Reached(warmup)
        );
        let sinks = RunSinks {
            frame: &mut (),
            aux: None::<&mut ()>,
            traffic: None,
        };
        let outcome = live.run_dc_debug(&mut Play, end, &mut recovery, sinks, &mut |machine| {
            machine.processor().on_chip.mmu.on()
                && region.contains(&machine.processor().cpu.regs.pc)
        });
        assert!(matches!(outcome, RunOutcome::Reached(cut) if cut.edge < end.edge));
        let cut_pc = live.machine().processor().cpu.regs.pc;
        assert!(
            region.contains(&cut_pc),
            "pc {cut_pc:#010X} not in {region:#X?}"
        );
        assert!(live.machine().processor().on_chip.mmu.on());
        assert_eq!(word(live.machine(), 0x4_0004), 0, "still mid-loop");

        let mut scratch = Scratch::new(live.machine().scalars());
        let (size, entries) = live.dc_file_requirements(&mut scratch).unwrap();
        let mut file = vec![0u8; size];
        let len = live.dc_save_file(&mut file, &mut scratch).unwrap();

        let mut restored =
            Dc::power_on(rom_setup(rom.clone()), NonZeroU64::new(20 + idx).unwrap()).unwrap();
        let mut directory = Directory::new(entries);
        restored
            .dc_load_file(&file[..len], &mut scratch, &mut directory)
            .unwrap();
        assert_eq!(restored.machine().processor().cpu.regs.pc, cut_pc);
        assert_eq!(
            restored.machine().processor().on_chip.mmu,
            live.machine().processor().on_chip.mmu
        );
        assert_eq!(state_hash(&mut restored), state_hash(&mut live));

        let mut restored_slot = restored.slot();
        assert_eq!(
            restored.run_dc_with_output(&mut Play, end, &mut restored_slot, &mut ()),
            RunOutcome::Reached(end)
        );
        assert_eq!(state_hash(&mut restored), expected_hash);
        assert_eq!(word(restored.machine(), 0x2_0000), expected_sum);
        assert_eq!(word(restored.machine(), 0x4_0000), expected_p3_acc);
        assert_eq!(word(restored.machine(), 0x5_0000), expected_sum);
    }
}
