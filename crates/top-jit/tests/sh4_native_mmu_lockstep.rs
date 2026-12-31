// SPDX-License-Identifier: MPL-2.0
//! `PERF-08`: blocks in the translated address space of Windows CE, with host
//! code from [`Sh4NativeBlocks`], in `top_block::LockstepHarness` (ADR-0095
//! §§2–5, 7).
//!
//! Validates the Exact `Sh7750` vs the block engine of `top-sh7750` bit-for-bit
//! across:
//! 1. `P0` user-mode and `P3` kernel-mode translated loops across 1 KiB, 4 KiB,
//!    64 KiB, and 1 MiB pages with full `ITLB`/`URC`/`LRUI` parity,
//! 2. `PTEH.ASID` 1 ↔ 2 switching at the same `P0` virtual PC,
//! 3. Same-ASID remapping via `LDTLB` + `ITLB` eviction (with and without epoch
//!    bump), associative UTLB write (`0xF600_0080`), direct UTLB/ITLB array
//!    writes, and `MMUCR.TI` global TLB flush,
//! 4. Shared (`PTEL.SH = 1`) pages and Single Virtual Mode (`MMUCR.SV = 1`)
//!    across ASID switches plus shared-page remap invalidation,
//! 5. Windows CE demand-paging and fault cycle (`InstructionTlbMiss`,
//!    `DataTlbMissRead`/`Write` including delay slot, `InitialPageWrite`,
//!    `DataTlbProtectionRead`/`Write`, `InstructionTlbProtection`,
//!    `InstructionAddressError`, `TRAPA` + `RTE`, and TLB multiple-hit reset),
//! 6. Cross-page delay slots (`0x...3FE` → `0x...400`) in MMU-translated space,
//! 7. A block with more host code than the arena holds, which stays with the
//!    interpreter and leaves the hot block in the cache,
//! 8. Mutant divergence checks proving `LockstepHarness` catches skipped ASID
//!    invalidation, skipped `phys_start` verification, and skipped `ITLB` sync.

#![deny(unsafe_code)]
#![allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]

use std::convert::Infallible;
use std::num::NonZeroU64;

use top_block::{
    ArchStateSnapshot, BlockBudget, BlockDriver, BlockExit, BusEvent, BusEventKind, DivergenceKind,
    ExceptionEvent, FallbackReason, LockstepError, LockstepHarness, LockstepStep, LockstepSubject,
    StateDiff, StepTrace,
};
use top_jit::mem::ExecutableArena;
use top_jit::sh4::{Sh4NativeBlocks, Sh4NativeConfig};
use top_sh7750::chip::{BURST, External, Sh7750};
use top_sh7750::cpu::Event;
use top_sh7750::exception::Exception;
use top_sh7750::peripherals::ccn::{
    EXPEVT, MMUCR, MMUCR_AT, MMUCR_SV, MMUCR_TI, MMUCR_URB_SHIFT, MMUCR_URC_SHIFT, PTEA, PTEH,
    PTEL, PTEL_D, PTEL_SH, PTEL_V, TEA, TTB,
};
use top_sh7750::play::{
    CodeMemoryPolicy, MAX_SINGLE_STEP_CYCLES, Sh4PlayConfig, Sh4PlayEngine, effective_asid,
    pack_mode, predict_exact_step_cost,
};
use top_sh7750::regs::sr;
use top_time::{DcTimebase, Time};

const CYCLE_TICKS: u64 = DcTimebase::CORE_CLOCK;
const VERSION: u32 = 0x0402_05C1;

/// Physical RAM window: `0x0C00_0000..0x0C20_0000` (2 MiB, large enough for
/// 1 KiB, 4 KiB, 64 KiB, and 1 MiB page tests).
const RAM_BASE: u32 = 0x0C00_0000;
const RAM_SIZE: usize = 0x20_0000;

/// P1 cached mirror of `RAM_BASE`.
const P1_BASE: u32 = 0x8C00_0000;
/// P2 uncached mirror of `RAM_BASE`.
const P2_BASE: u32 = 0xAC00_0000;

const SR_KERNEL: u32 = sr::MD | 0x0000_00F0;
const SR_USER: u32 = 0x0000_00F0;

const SZ_1K: u32 = 0;
const SZ_4K: u32 = 1 << 4;
const SZ_64K: u32 = 1 << 7;
const SZ_1M: u32 = SZ_4K | SZ_64K;

const PR_PRIV_RW: u32 = 1 << 5;
const PR_USER_RO: u32 = 2 << 5;
const PR_USER_RW: u32 = 3 << 5;

const ITLB_ADDR: u32 = 0xF200_0000;
const UTLB_ADDR: u32 = 0xF600_0000;
const UTLB_ASSOC: u32 = 0xF600_0080;
const UTLB_DATA: u32 = 0xF700_0000;
const ARRAY_V: u32 = 1 << 8;
const ARRAY_D: u32 = 1 << 9;

// ---------------------------------------------------------------------------
// Clean-room SH-4 instruction encoders (Renesas SH-4 Software Manual)
// ---------------------------------------------------------------------------

const fn nop() -> u16 {
    0x0009
}
const fn rts() -> u16 {
    0x000B
}
const fn rte() -> u16 {
    0x002B
}
const fn ldtlb() -> u16 {
    0x0038
}
const fn clrt() -> u16 {
    0x0008
}
const fn div0u() -> u16 {
    0x0019
}
const fn trapa(imm8: u8) -> u16 {
    0xC300 | (imm8 as u16)
}
const fn mov_imm(rn: u16, imm8: i8) -> u16 {
    0xE000 | ((rn & 0xF) << 8) | ((imm8 as u8) as u16)
}
const fn add_imm(rn: u16, imm8: i8) -> u16 {
    0x7000 | ((rn & 0xF) << 8) | ((imm8 as u8) as u16)
}
const fn add_reg(rm: u16, rn: u16) -> u16 {
    0x300C | ((rn & 0xF) << 8) | ((rm & 0xF) << 4)
}
const fn xor_reg(rm: u16, rn: u16) -> u16 {
    0x200A | ((rn & 0xF) << 8) | ((rm & 0xF) << 4)
}
const fn and_reg(rm: u16, rn: u16) -> u16 {
    0x2009 | ((rn & 0xF) << 8) | ((rm & 0xF) << 4)
}
const fn or_reg(rm: u16, rn: u16) -> u16 {
    0x200B | ((rn & 0xF) << 8) | ((rm & 0xF) << 4)
}
const fn cmp_eq(rm: u16, rn: u16) -> u16 {
    0x3000 | ((rn & 0xF) << 8) | ((rm & 0xF) << 4)
}
const fn dt(rn: u16) -> u16 {
    0x4010 | ((rn & 0xF) << 8)
}
const fn div1(rm: u16, rn: u16) -> u16 {
    0x3004 | ((rn & 0xF) << 8) | ((rm & 0xF) << 4)
}
const fn mov_l_load(rm: u16, rn: u16) -> u16 {
    0x6002 | ((rn & 0xF) << 8) | ((rm & 0xF) << 4)
}
const fn mov_l_store(rm: u16, rn: u16) -> u16 {
    0x2002 | ((rn & 0xF) << 8) | ((rm & 0xF) << 4)
}
const fn mov_l_pc(rn: u16, disp8: u8) -> u16 {
    0xD000 | ((rn & 0xF) << 8) | (disp8 as u16)
}
const fn ldc_sr(rm: u16) -> u16 {
    0x400E | ((rm & 0xF) << 8)
}
const fn ldc_ssr(rm: u16) -> u16 {
    0x403E | ((rm & 0xF) << 8)
}
const fn ldc_spc(rm: u16) -> u16 {
    0x404E | ((rm & 0xF) << 8)
}
const fn stc_spc(rn: u16) -> u16 {
    0x0042 | ((rn & 0xF) << 8)
}
const fn jsr(rn: u16) -> u16 {
    0x400B | ((rn & 0xF) << 8)
}
const fn jmp(rn: u16) -> u16 {
    0x402B | ((rn & 0xF) << 8)
}
const fn bra(disp12: i16) -> u16 {
    0xA000 | ((disp12 as u16) & 0x0FFF)
}
const fn bf(disp8: i8) -> u16 {
    0x8B00 | ((disp8 as u8) as u16)
}
const fn bt(disp8: i8) -> u16 {
    0x8900 | ((disp8 as u8) as u16)
}

/// Minimal checked SH-4 assembler for MMU lockstep payloads.
struct Asm<'a> {
    ram: &'a mut [u8],
    at: usize,
    pool_start: usize,
    pool_at: usize,
}

impl<'a> Asm<'a> {
    fn new(ram: &'a mut [u8], code_off: usize, pool_off: usize) -> Self {
        assert_eq!(pool_off & 3, 0);
        assert!(code_off < pool_off);
        Self {
            ram,
            at: code_off,
            pool_start: pool_off,
            pool_at: pool_off,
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
        self.ram[self.at..self.at + 2].copy_from_slice(&word.to_le_bytes());
        self.at += 2;
        self
    }

    fn words(&mut self, list: &[u16]) -> &mut Self {
        for &w in list {
            self.emit(w);
        }
        self
    }

    fn load_u32(&mut self, rn: u16, value: u32) -> &mut Self {
        let place = self.pool_at;
        self.ram[place..place + 4].copy_from_slice(&value.to_le_bytes());
        self.pool_at += 4;
        let base = (self.at & !3) + 4;
        assert!(place >= base, "pool precedes pc at {:#X}", self.at);
        let disp = (place - base) / 4;
        assert!(disp <= 0xFF, "literal pool out of range: {disp}");
        self.emit(mov_l_pc(rn, disp as u8))
    }

    fn store32(&mut self, addr: u32, value: u32) -> &mut Self {
        self.load_u32(0, value)
            .load_u32(1, addr)
            .emit(mov_l_store(0, 1))
    }

    fn bf_fwd(&mut self) -> usize {
        let slot = self.at;
        self.emit(bf(0));
        slot
    }

    fn bra_fwd(&mut self) -> usize {
        let slot = self.at;
        self.emit(bra(0));
        slot
    }

    fn patch_cond(&mut self, slot: usize) {
        let delta = isize::try_from(self.at).unwrap() - (isize::try_from(slot).unwrap() + 4);
        assert_eq!(delta % 2, 0);
        let disp = i8::try_from(delta / 2).expect("forward cond displacement out of range");
        let existing = u16::from_le_bytes([self.ram[slot], self.ram[slot + 1]]);
        let patched = (existing & 0xFF00) | u16::from(disp.to_le_bytes()[0]);
        self.ram[slot..slot + 2].copy_from_slice(&patched.to_le_bytes());
    }

    fn patch_bra(&mut self, slot: usize) {
        let delta = isize::try_from(self.at).unwrap() - (isize::try_from(slot).unwrap() + 4);
        assert_eq!(delta % 2, 0);
        let disp = i16::try_from(delta / 2).expect("forward bra displacement out of range");
        assert!((-2048..=2047).contains(&disp));
        let bits = u16::from_le_bytes(disp.to_le_bytes()) & 0x0FFF;
        self.ram[slot..slot + 2].copy_from_slice(&(0xA000 | bits).to_le_bytes());
    }

    fn bf_to(&mut self, target: usize) -> &mut Self {
        let delta = isize::try_from(target).unwrap() - (isize::try_from(self.at).unwrap() + 4);
        assert_eq!(delta % 2, 0);
        let disp = i8::try_from(delta / 2).expect("bf_to out of range");
        self.emit(bf(disp))
    }

    fn halt_spin(&mut self) -> &mut Self {
        self.words(&[bra(-2), nop()])
    }
}

// ---------------------------------------------------------------------------
// Test External Bus & CodeMemoryPolicy
// ---------------------------------------------------------------------------

#[derive(Clone, Debug)]
struct MmuTestBus {
    ram: Vec<u8>,
    current_cycle: u64,
    block_cycle_offset: u64,
    bus_log: Vec<BusEvent>,
}

impl MmuTestBus {
    fn new() -> Self {
        Self {
            ram: vec![0; RAM_SIZE],
            current_cycle: 0,
            block_cycle_offset: 0,
            bus_log: Vec::new(),
        }
    }

    fn is_ram_addr(addr: u32) -> bool {
        addr >= RAM_BASE && addr < RAM_BASE + RAM_SIZE as u32
    }

    fn write_words_phys(&mut self, phys_addr: u32, words: &[u16]) {
        let base = (phys_addr - RAM_BASE) as usize;
        for (i, &w) in words.iter().enumerate() {
            let off = base + i * 2;
            self.ram[off..off + 2].copy_from_slice(&w.to_le_bytes());
        }
    }

    fn write_u32_phys(&mut self, phys_addr: u32, value: u32) {
        let off = (phys_addr - RAM_BASE) as usize;
        self.ram[off..off + 4].copy_from_slice(&value.to_le_bytes());
    }

    fn read_u32_phys(&self, phys_addr: u32) -> u32 {
        let off = (phys_addr - RAM_BASE) as usize;
        u32::from_le_bytes(self.ram[off..off + 4].try_into().unwrap())
    }

    fn asm(&mut self, phys_code: u32, phys_pool: u32) -> Asm<'_> {
        Asm::new(
            &mut self.ram,
            (phys_code - RAM_BASE) as usize,
            (phys_pool - RAM_BASE) as usize,
        )
    }

    fn read_raw(&self, addr: u32, len: usize) -> u64 {
        if Self::is_ram_addr(addr) {
            let off = (addr - RAM_BASE) as usize;
            let mut buf = [0_u8; 8];
            buf[..len].copy_from_slice(&self.ram[off..off + len]);
            u64::from_le_bytes(buf)
        } else {
            0
        }
    }

    fn write_raw(&mut self, addr: u32, bytes: &[u8]) {
        if Self::is_ram_addr(addr) {
            let off = (addr - RAM_BASE) as usize;
            self.ram[off..off + bytes.len()].copy_from_slice(bytes);
        }
    }

    fn log_access(&mut self, addr: u32, width: u8, value: u64, is_write: bool) {
        self.bus_log.push(BusEvent {
            cycle: self.current_cycle + self.block_cycle_offset,
            kind: if is_write {
                BusEventKind::Write
            } else {
                BusEventKind::Read
            },
            address: u64::from(addr),
            width,
            value,
        });
    }
}

impl External for MmuTestBus {
    fn read8(&mut self, address: u32) -> u8 {
        let v = self.read_raw(address, 1) as u8;
        self.log_access(address, 1, u64::from(v), false);
        v
    }

    fn read16(&mut self, address: u32) -> u16 {
        let v = self.read_raw(address, 2) as u16;
        self.log_access(address, 2, u64::from(v), false);
        v
    }

    fn fetch16(&mut self, address: u32) -> u16 {
        self.read_raw(address, 2) as u16
    }

    fn peek16(&self, address: u32) -> Option<u16> {
        if Self::is_ram_addr(address) {
            Some(self.read_raw(address, 2) as u16)
        } else {
            None
        }
    }

    fn set_block_cycle_offset(&mut self, cycles: u64) {
        self.block_cycle_offset = cycles;
    }

    fn read32(&mut self, address: u32) -> u32 {
        let v = self.read_raw(address, 4) as u32;
        self.log_access(address, 4, u64::from(v), false);
        v
    }

    fn read_burst(&mut self, address: u32) -> [u8; BURST] {
        let mut out = [0_u8; BURST];
        if Self::is_ram_addr(address) {
            let off = (address - RAM_BASE) as usize;
            out.copy_from_slice(&self.ram[off..off + BURST]);
        }
        let head = u64::from_le_bytes(out[..8].try_into().unwrap());
        self.log_access(address, BURST as u8, head, false);
        out
    }

    fn write8(&mut self, address: u32, value: u8) {
        self.write_raw(address, &[value]);
        self.log_access(address, 1, u64::from(value), true);
    }

    fn write16(&mut self, address: u32, value: u16) {
        self.write_raw(address, &value.to_le_bytes());
        self.log_access(address, 2, u64::from(value), true);
    }

    fn write32(&mut self, address: u32, value: u32) {
        self.write_raw(address, &value.to_le_bytes());
        self.log_access(address, 4, u64::from(value), true);
    }

    fn write_burst(&mut self, address: u32, data: &[u8; BURST]) {
        self.write_raw(address, data);
        let head = u64::from_le_bytes(data[..8].try_into().unwrap());
        self.log_access(address, BURST as u8, head, true);
    }
}

#[derive(Clone, Copy, Debug, Default)]
struct RamPolicy;

impl CodeMemoryPolicy for RamPolicy {
    fn is_executable(&self, phys_addr: u32) -> bool {
        MmuTestBus::is_ram_addr(phys_addr)
    }

    fn is_mmio(&self, _phys_addr: u32) -> bool {
        false
    }
}

fn install_utlb(chip: &mut Sh7750, slot: u32, vpn: u32, asid: u32, ppn: u32, flags: u32) {
    let _ = chip.on_chip.mmu.write(
        UTLB_ADDR | ((slot & 0x3F) << 8),
        (vpn & 0xFFFF_FC00) | (asid & 0xFF) | ARRAY_V | ARRAY_D,
    );
    let _ = chip.on_chip.mmu.write(
        UTLB_DATA | ((slot & 0x3F) << 8),
        (ppn & 0x1FFF_FC00) | flags,
    );
}

fn install_utlb_clean(chip: &mut Sh7750, slot: u32, vpn: u32, asid: u32, ppn: u32, flags: u32) {
    let _ = chip.on_chip.mmu.write(
        UTLB_ADDR | ((slot & 0x3F) << 8),
        (vpn & 0xFFFF_FC00) | (asid & 0xFF) | ARRAY_V,
    );
    let _ = chip.on_chip.mmu.write(
        UTLB_DATA | ((slot & 0x3F) << 8),
        (ppn & 0x1FFF_FC00) | flags,
    );
}

// ---------------------------------------------------------------------------
// Native MMU Lockstep Acceptance Suite (`x86_64` and `aarch64` W^X)
// ---------------------------------------------------------------------------

#[cfg(any(target_arch = "x86_64", target_arch = "aarch64"))]
mod native_mmu_lockstep {
    use super::*;

    const GPR_NAMES: [&str; 16] = [
        "R0", "R1", "R2", "R3", "R4", "R5", "R6", "R7", "R8", "R9", "R10", "R11", "R12", "R13",
        "R14", "R15",
    ];
    const BANK_NAMES: [&str; 8] = [
        "R0_BANK", "R1_BANK", "R2_BANK", "R3_BANK", "R4_BANK", "R5_BANK", "R6_BANK", "R7_BANK",
    ];
    const ITLB_PTEH_NAMES: [&str; 4] = ["ITLB0_PTEH", "ITLB1_PTEH", "ITLB2_PTEH", "ITLB3_PTEH"];
    const ITLB_PTEL_NAMES: [&str; 4] = ["ITLB0_PTEL", "ITLB1_PTEL", "ITLB2_PTEL", "ITLB3_PTEL"];

    fn utlb_digest(chip: &Sh7750) -> u64 {
        let mut h = 0xCBF2_9CE4_8422_2325_u64;
        for entry in chip.on_chip.mmu.unified() {
            for word in [entry.pteh, entry.ptel, entry.ptea] {
                h ^= u64::from(word);
                h = h.wrapping_mul(0x0100_0000_01B3);
            }
        }
        h
    }

    const fn is_address_or_tlb_exception(exc: Exception) -> bool {
        matches!(
            exc,
            Exception::InstructionAddressError
                | Exception::DataAddressErrorRead
                | Exception::DataAddressErrorWrite
                | Exception::InstructionTlbMiss
                | Exception::InstructionTlbProtection
                | Exception::InstructionTlbMultipleHit
                | Exception::DataTlbMissRead
                | Exception::DataTlbMissWrite
                | Exception::DataTlbProtectionRead
                | Exception::DataTlbProtectionWrite
                | Exception::DataTlbMultipleHit
                | Exception::InitialPageWrite
        )
    }

    const fn is_address_or_tlb_code(code: u32) -> bool {
        matches!(
            code,
            0x040 | 0x060 | 0x080 | 0x0A0 | 0x0C0 | 0x0E0 | 0x100 | 0x140
        )
    }

    fn snapshot_sh4_mmu(chip: &Sh7750, cycles: u64) -> ArchStateSnapshot {
        let regs = &chip.cpu.regs;
        let mmu = &chip.on_chip.mmu;
        let time = Time::dc(cycles * CYCLE_TICKS);
        let mut snap = ArchStateSnapshot::new(u64::from(regs.pc), cycles, time)
            .with_mode(pack_mode(regs, mmu))
            .with_asid(effective_asid(regs.pc, mmu))
            .with_flags(u64::from(regs.sr))
            .with_reg("clocks", u64::from(chip.cpu.clocks()));

        for (name, &val) in GPR_NAMES.iter().zip(&regs.r) {
            snap = snap.with_reg(name, u64::from(val));
        }
        for (name, &val) in BANK_NAMES.iter().zip(&regs.r_bank) {
            snap = snap.with_reg(name, u64::from(val));
        }
        for ((h_name, l_name), entry) in ITLB_PTEH_NAMES
            .iter()
            .zip(&ITLB_PTEL_NAMES)
            .zip(mmu.instruction())
        {
            snap = snap
                .with_reg(h_name, u64::from(entry.pteh))
                .with_reg(l_name, u64::from(entry.ptel));
        }

        snap.with_reg("PR", u64::from(regs.pr))
            .with_reg("GBR", u64::from(regs.gbr))
            .with_reg("VBR", u64::from(regs.vbr))
            .with_reg("MACH", u64::from(regs.mach))
            .with_reg("MACL", u64::from(regs.macl))
            .with_reg("SR", u64::from(regs.sr))
            .with_reg("SSR", u64::from(regs.ssr))
            .with_reg("SPC", u64::from(regs.spc))
            .with_reg("SGR", u64::from(regs.sgr))
            .with_reg("TEA", u64::from(chip.cpu.tea))
            .with_reg("TRA", u64::from(chip.cpu.tra))
            .with_reg("EXPEVT", u64::from(chip.cpu.expevt))
            .with_reg("INTEVT", u64::from(chip.cpu.intevt))
            .with_reg("PTEH", u64::from(mmu.pteh()))
            .with_reg("PTEL", u64::from(mmu.ptel()))
            .with_reg("PTEA", u64::from(mmu.ptea()))
            .with_reg("TTB", u64::from(mmu.ttb()))
            .with_reg("MMUCR", u64::from(mmu.mmucr()))
            .with_reg("UTLB_DIGEST", utlb_digest(chip))
    }

    #[derive(Clone, Copy, Debug)]
    enum MmuInput {
        /// Remaps `UTLB[slot]` to `new_ppn | flags` and evicts all 4 `ITLB`
        /// entries without bumping `CodePageTracker` epochs (tests `phys_start`
        /// verification on cache hit).
        RemapUtlbAndEvictItlb { slot: u32, new_ppn: u32, flags: u32 },
        /// Sets `PTEH` directly (external ASID switch).
        SetPteh(u32),
        /// Sets `PC` and `PR` for targeted direct-call harnesses.
        SetPcAndPr { pc: u32, pr: u32 },
    }

    #[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
    enum MmuMutant {
        #[default]
        None,
        /// Simulates a broken JIT that ignores `PTEH.ASID` on `P0` cache hits
        /// and re-executes the stale ASID-1 mapping when ASID 2 runs.
        SkipAsidInvalidation { stale_asid: u32, target_pc: u32 },
        /// Simulates a broken JIT that skips `cached.phys_start == phys_pc`
        /// verification after `UTLB` remap + `ITLB` eviction without epoch bump.
        SkipPhysStartCheck {
            slot: u32,
            stale_ptel: u32,
            target_pc: u32,
        },
        /// Simulates a broken JIT that forgets to update `ITLB`/`LRUI`/`URC`
        /// when executing a pure-native translated `P0`/`P3` block.
        SkipItlbSync,
    }

    #[derive(Clone, Debug)]
    struct ExactMmuSubject {
        chip: Sh7750,
        bus: MmuTestBus,
        cycles: u64,
    }

    impl ExactMmuSubject {
        fn new(chip: &Sh7750, bus: MmuTestBus) -> Self {
            Self {
                chip: *chip,
                bus,
                cycles: 0,
            }
        }
    }

    impl LockstepSubject for ExactMmuSubject {
        type Input = MmuInput;
        type Error = Infallible;

        fn apply_input(&mut self, input: Self::Input) {
            match input {
                MmuInput::RemapUtlbAndEvictItlb {
                    slot,
                    new_ppn,
                    flags,
                } => {
                    let _ = self.chip.on_chip.mmu.write(
                        UTLB_DATA | ((slot & 0x3F) << 8),
                        (new_ppn & 0x1FFF_FC00) | flags,
                    );
                    for idx in 0..4_u32 {
                        let _ = self.chip.on_chip.mmu.write(ITLB_ADDR | (idx << 8), 0);
                    }
                }
                MmuInput::SetPteh(val) => {
                    let _ = self.chip.on_chip.mmu.write(PTEH, val);
                }
                MmuInput::SetPcAndPr { pc, pr } => {
                    self.chip.cpu.regs.pc = pc;
                    self.chip.cpu.regs.pr = pr;
                }
            }
        }

        fn run_to_horizon(&mut self, budget: BlockBudget) -> Result<StepTrace, Self::Error> {
            let mut remaining_cycles = budget.max_cycles;
            let mut remaining_insns = budget.max_instructions;
            let mut exceptions = Vec::new();

            while remaining_cycles > 0 && remaining_insns > 0 {
                self.bus.current_cycle = self.cycles;
                self.bus.block_cycle_offset = 0;

                if remaining_cycles < MAX_SINGLE_STEP_CYCLES || remaining_insns < 2 {
                    let (cost, insns) = predict_exact_step_cost(&self.chip, &self.bus);
                    if cost > remaining_cycles || insns > remaining_insns {
                        break;
                    }
                }

                let event = self.chip.step(&mut self.bus);
                let (used, retired) = match event {
                    Event::Executed | Event::Slept => (u64::from(self.chip.cpu.clocks()), 1_u32),
                    Event::ExecutedPair => (u64::from(self.chip.cpu.clocks()), 2_u32),
                    Event::Asleep => (1_u64, 0_u32),
                    Event::Exception(exc) | Event::Blocked(exc) => {
                        exceptions.push(ExceptionEvent {
                            cycle: self.cycles,
                            vector: exc.code(),
                            fault_address: is_address_or_tlb_exception(exc)
                                .then_some(u64::from(self.chip.cpu.tea)),
                        });
                        (u64::from(self.chip.cpu.clocks()), 1_u32)
                    }
                    Event::Unimplemented(_) => break,
                };
                self.cycles += used;
                remaining_cycles = remaining_cycles.saturating_sub(used);
                remaining_insns = remaining_insns.saturating_sub(retired);
            }

            let mut trace = StepTrace::from_snapshot(snapshot_sh4_mmu(&self.chip, self.cycles));
            trace.bus_events = core::mem::take(&mut self.bus.bus_log);
            trace.exceptions = exceptions;
            Ok(trace)
        }

        fn snapshot(&self) -> ArchStateSnapshot {
            snapshot_sh4_mmu(&self.chip, self.cycles)
        }
    }

    /// The settings of both layers. Every segment is host code here, however
    /// short, so that each case reaches it.
    #[derive(Clone, Copy, Debug)]
    struct Setup {
        play: Sh4PlayConfig,
        native: Sh4NativeConfig,
    }

    impl Setup {
        fn new() -> Self {
            Self {
                play: Sh4PlayConfig::new().with_native(true),
                native: Sh4NativeConfig {
                    min_instructions: 1,
                    ..Sh4NativeConfig::new()
                },
            }
        }

        fn engine(self) -> Sh4PlayEngine {
            let backend = Sh4NativeBlocks::new(self.native).expect("this host runs host code");
            let mut engine = Sh4PlayEngine::new(self.play);
            engine.set_native_blocks(Some(Box::new(backend)));
            engine
        }
    }

    struct NativeMmuSubject {
        chip: Sh7750,
        bus: MmuTestBus,
        engine: Sh4PlayEngine,
        driver: BlockDriver,
        cycles: u64,
        mutant: MmuMutant,
        fallback_reasons: Vec<FallbackReason>,
    }

    impl NativeMmuSubject {
        fn new(chip: &Sh7750, bus: MmuTestBus, setup: Setup) -> Self {
            Self {
                chip: *chip,
                bus,
                engine: setup.engine(),
                driver: BlockDriver::new(),
                cycles: 0,
                mutant: MmuMutant::None,
                fallback_reasons: Vec::new(),
            }
        }

        fn with_mutant(mut self, mutant: MmuMutant) -> Self {
            self.mutant = mutant;
            self
        }

        /// Guest instructions that ran as host code. A run that the backend
        /// left at once, because its budget was too small, adds none.
        fn host_instructions(&self) -> u64 {
            self.engine.native_stats().instructions
        }

        /// The exception that ended a step of `consumed` cycles. It starts with
        /// the last instruction of the step.
        fn exception_event(&self, vector: u32, consumed: u64) -> ExceptionEvent {
            ExceptionEvent {
                cycle: self
                    .cycles
                    .saturating_add(consumed)
                    .saturating_sub(u64::from(self.chip.cpu.clocks())),
                vector,
                fault_address: is_address_or_tlb_code(vector)
                    .then_some(u64::from(self.chip.cpu.tea)),
            }
        }
    }

    impl LockstepSubject for NativeMmuSubject {
        type Input = MmuInput;
        type Error = Infallible;

        fn apply_input(&mut self, input: Self::Input) {
            match input {
                MmuInput::RemapUtlbAndEvictItlb {
                    slot,
                    new_ppn,
                    flags,
                } => {
                    // Intentionally do NOT bump CodePageTracker epoch: healthy
                    // engine must still reject the stale cache hit via
                    // `cached.phys_start == phys_pc`.
                    let _ = self.chip.on_chip.mmu.write(
                        UTLB_DATA | ((slot & 0x3F) << 8),
                        (new_ppn & 0x1FFF_FC00) | flags,
                    );
                    for idx in 0..4_u32 {
                        let _ = self.chip.on_chip.mmu.write(ITLB_ADDR | (idx << 8), 0);
                    }
                }
                MmuInput::SetPteh(val) => {
                    let _ = self.chip.on_chip.mmu.write(PTEH, val);
                }
                MmuInput::SetPcAndPr { pc, pr } => {
                    self.chip.cpu.regs.pc = pc;
                    self.chip.cpu.regs.pr = pr;
                }
            }
        }

        fn run_to_horizon(&mut self, budget: BlockBudget) -> Result<StepTrace, Self::Error> {
            let mut remaining_cycles = budget.max_cycles;
            let mut remaining_insns = budget.max_instructions;
            let mut exceptions = Vec::new();
            let mut trace = StepTrace::from_snapshot(snapshot_sh4_mmu(&self.chip, self.cycles));

            while remaining_cycles > 0 && remaining_insns > 0 {
                self.bus.current_cycle = self.cycles;
                self.bus.block_cycle_offset = 0;

                let step_budget = BlockBudget::new(
                    Time::dc(self.cycles * CYCLE_TICKS),
                    NonZeroU64::new(CYCLE_TICKS).expect("nonzero"),
                    remaining_cycles,
                    remaining_insns,
                )
                .with_idle_collapse(budget.allow_idle_collapse);

                // The mutants imitate broken engines from outside, so the engine
                // itself needs no test hook.
                let mmu_saved_for_mutant = match self.mutant {
                    MmuMutant::SkipAsidInvalidation {
                        stale_asid,
                        target_pc,
                    } if self.chip.cpu.regs.pc == target_pc => {
                        let real_pteh = self.chip.on_chip.mmu.pteh();
                        let _ = self
                            .chip
                            .on_chip
                            .mmu
                            .write(PTEH, (real_pteh & !0xFF) | (stale_asid & 0xFF));
                        Some((Some(real_pteh), None, None))
                    }
                    MmuMutant::SkipPhysStartCheck {
                        slot,
                        stale_ptel,
                        target_pc,
                    } if self.chip.cpu.regs.pc == target_pc => {
                        let real_ptel = self.chip.on_chip.mmu.unified()[slot as usize].ptel;
                        let _ = self
                            .chip
                            .on_chip
                            .mmu
                            .write(UTLB_DATA | ((slot & 0x3F) << 8), stale_ptel);
                        Some((None, Some((slot, real_ptel)), None))
                    }
                    MmuMutant::SkipItlbSync => Some((None, None, Some(self.chip.on_chip.mmu))),
                    _ => None,
                };

                let scheduled = {
                    let mut exec =
                        self.engine
                            .bind_with_policy(&mut self.chip, &mut self.bus, RamPolicy);
                    self.driver
                        .step(&mut exec, step_budget)
                        .expect("the engine must uphold the BlockDriver invariants of ADR-0095")
                };

                if let Some((restore_pteh, restore_utlb, restore_mmu)) = mmu_saved_for_mutant {
                    if let Some(real_pteh) = restore_pteh {
                        let _ = self.chip.on_chip.mmu.write(PTEH, real_pteh);
                    }
                    if let Some((slot, real_ptel)) = restore_utlb {
                        let _ = self
                            .chip
                            .on_chip
                            .mmu
                            .write(UTLB_DATA | ((slot & 0x3F) << 8), real_ptel);
                    }
                    if let Some(saved_mmu) = restore_mmu {
                        if !scheduled.fell_back_to_exact {
                            self.chip.on_chip.mmu = saved_mmu;
                        }
                    }
                }

                if scheduled.fell_back_to_exact {
                    if let Some(reason) = scheduled.fallback_reason {
                        trace.record_fallback(reason);
                        self.fallback_reasons.push(reason);
                    }
                }
                if let BlockExit::IdleWait { cycles_skipped } = scheduled.outcome.exit {
                    trace.idle_cycles_skipped =
                        trace.idle_cycles_skipped.saturating_add(cycles_skipped);
                }
                if let BlockExit::Exception { vector } = scheduled.outcome.exit {
                    exceptions
                        .push(self.exception_event(vector, scheduled.outcome.cycles_consumed));
                }

                let used = scheduled.outcome.cycles_consumed;
                let retired = scheduled.outcome.instructions_retired;
                self.cycles += used;
                remaining_cycles = remaining_cycles.saturating_sub(used);
                remaining_insns = remaining_insns.saturating_sub(retired);

                if used == 0 && retired == 0 {
                    break;
                }
            }

            trace.snapshot = snapshot_sh4_mmu(&self.chip, self.cycles);
            trace.bus_events = core::mem::take(&mut self.bus.bus_log);
            trace.exceptions = exceptions;
            Ok(trace)
        }

        fn snapshot(&self) -> ArchStateSnapshot {
            snapshot_sh4_mmu(&self.chip, self.cycles)
        }

        fn set_forced_fallback(&mut self, reason: Option<FallbackReason>) {
            self.engine.set_forced_fallback(reason);
        }
    }

    fn make_chip(start_pc: u32, vbr: u32) -> Sh7750 {
        let mut chip = Sh7750::power_on(0, VERSION);
        chip.cpu.regs.set_sr(SR_KERNEL);
        chip.cpu.regs.pc = start_pc;
        chip.cpu.regs.vbr = vbr;
        chip
    }

    fn make_harness(
        chip: &Sh7750,
        bus: &MmuTestBus,
        setup: Setup,
    ) -> LockstepHarness<ExactMmuSubject, NativeMmuSubject> {
        LockstepHarness::new(
            ExactMmuSubject::new(chip, bus.clone()),
            NativeMmuSubject::new(chip, bus.clone(), setup),
            NonZeroU64::new(CYCLE_TICKS).expect("nonzero"),
        )
    }

    // -----------------------------------------------------------------------
    // 1. P0 user-mode + P3 kernel-mode loops across 1K/4K/64K/1M + ITLB parity
    // -----------------------------------------------------------------------

    #[test]
    #[allow(clippy::too_many_lines)]
    fn mmu_p0_user_and_p3_kernel_loops_across_page_sizes_with_itlb_parity() {
        let vbr = P1_BASE + 0x2000;
        let ret_slot = P1_BASE + 0x3F00;

        // Virtual code addresses across all four SH-4 page sizes:
        // - P3 kernel loop in 64 KiB page: 0xC010_0000 -> RAM + 0x04_0000
        // - P0 kernel helper in 1 KiB page: 0x0000_1000 -> RAM + 0x01_0000
        // - P0 user loop in 4 KiB page:     0x0002_0000 -> RAM + 0x02_0000
        // - P0 user sub in 1 KiB page:      0x0000_2000 -> RAM + 0x01_1000
        // - P3 kernel tail in 1 MiB page:   0xC020_0000 -> RAM + 0x10_0000 (code at +0x0F_F000!)
        // Jumping across 5 virtual pages fills all 4 ITLB slots and triggers
        // LRUI-driven ITLB eviction, verifying exact ITLB/URC/LRUI parity!
        let p3_kern_64k = 0xC010_0000_u32;
        let p0_kern_1k = 0x0000_1000_u32;
        let p0_user_4k = 0x0002_0000_u32;
        let p0_user_1k = 0x0000_2000_u32;
        let p3_kern_1m_hi = 0xC02F_F000_u32;

        let phys_kern_64k = RAM_BASE + 0x04_0000;
        let phys_kern_1k = RAM_BASE + 0x01_0000;
        let phys_user_4k = RAM_BASE + 0x02_0000;
        let phys_user_1k = RAM_BASE + 0x01_1000;
        let phys_kern_megabyte = RAM_BASE + 0x10_0000;

        let mut bus = MmuTestBus::new();

        // General exception handler at VBR + 0x100 (handles TRAPA #0x20 -> returns to kernel).
        {
            let mut h = bus.asm(RAM_BASE + 0x2100, RAM_BASE + 0x2180);
            h.load_u32(0, SR_KERNEL)
                .emit(ldc_ssr(0))
                .load_u32(1, ret_slot)
                .emit(mov_l_load(1, 0))
                .emit(ldc_spc(0))
                .words(&[rte(), nop()]);
        }

        // P0 1 KiB kernel helper: loops 4x adding #3 to R8, then RTS.
        bus.write_words_phys(
            phys_kern_1k,
            &[mov_imm(5, 4), add_imm(8, 3), dt(5), bf(-4), rts(), nop()],
        );

        // P0 1 KiB user subroutine: adds #5 to R9, XORs with R8, then RTS.
        bus.write_words_phys(phys_user_1k, &[add_imm(9, 5), xor_reg(8, 9), rts(), nop()]);

        // P0 4 KiB user loop: calls p0_user_1k 5 times, then TRAPA #0x20 back to kernel!
        {
            let mut u = bus.asm(phys_user_4k, phys_user_4k + 0x40);
            u.load_u32(6, p0_user_1k).emit(mov_imm(7, 5));
            let lp = u.label();
            u.words(&[jsr(6), add_imm(9, 1), dt(7)])
                .bf_to(lp)
                .words(&[trapa(0x20), nop()]);
        }

        // P3 1 MiB page upper offset (0xC02F_F000 -> RAM + 0x1F_F000):
        // loops 3x adding #7 to R10, then returns to caller.
        bus.write_words_phys(
            phys_kern_megabyte + 0x0F_F000,
            &[mov_imm(5, 3), add_imm(10, 7), dt(5), bf(-4), rts(), nop()],
        );

        // P3 64 KiB kernel main entry (starts with MMU ON!):
        // 1. P3 -> P0 kernel call (1 KiB page) in a 3-iteration loop
        // 2. P3 -> P3 (1 MiB page at +0xFF000) call
        // 3. Kernel -> P0 user mode (4 KiB + 1 KiB pages) via RTE; returns via TRAPA
        // 4. Re-call P0 1 KiB kernel helper (5th distinct ITLB fill => evicts oldest ITLB!)
        // 5. Halt spin in P3
        {
            let mut k = bus.asm(phys_kern_64k, phys_kern_64k + 0x80);
            k.load_u32(4, p0_kern_1k).emit(mov_imm(3, 3));
            let klp = k.label();
            k.words(&[jsr(4), add_imm(8, 1), dt(3)]).bf_to(klp);

            // Call P3 1 MiB page upper offset.
            k.load_u32(4, p3_kern_1m_hi).words(&[jsr(4), nop()]);

            // Enter user mode at p0_user_4k; save return PC in ret_slot.
            let ret_patch_pos = {
                k.load_u32(0, 0);
                k.pool_at - 4
            };
            k.load_u32(1, ret_slot)
                .emit(mov_l_store(0, 1))
                .load_u32(0, SR_USER)
                .emit(ldc_ssr(0))
                .load_u32(0, p0_user_4k)
                .emit(ldc_spc(0))
                .words(&[rte(), nop()]);

            let ret_va = p3_kern_64k + (k.label() - (phys_kern_64k - RAM_BASE) as usize) as u32;
            k.ram[ret_patch_pos..ret_patch_pos + 4].copy_from_slice(&ret_va.to_le_bytes());

            // Back in P3 kernel mode: call p0_kern_1k again (triggers ITLB eviction + cache hit!).
            k.load_u32(4, p0_kern_1k)
                .words(&[jsr(4), nop()])
                .halt_spin();
        }

        let mut chip = make_chip(p3_kern_64k, vbr);
        install_utlb(
            &mut chip,
            0,
            p3_kern_64k,
            1,
            phys_kern_64k,
            PTEL_V | PTEL_D | PR_PRIV_RW | SZ_64K,
        );
        install_utlb(
            &mut chip,
            1,
            p0_kern_1k,
            1,
            phys_kern_1k,
            PTEL_V | PTEL_D | PR_PRIV_RW | SZ_1K,
        );
        install_utlb(
            &mut chip,
            2,
            p0_user_4k,
            1,
            phys_user_4k,
            PTEL_V | PTEL_D | PR_USER_RW | SZ_4K,
        );
        install_utlb(
            &mut chip,
            3,
            p0_user_1k,
            1,
            phys_user_1k,
            PTEL_V | PTEL_D | PR_USER_RW | SZ_1K,
        );
        install_utlb(
            &mut chip,
            4,
            0xC020_0000,
            1,
            phys_kern_megabyte,
            PTEL_V | PTEL_D | PR_PRIV_RW | SZ_1M,
        );
        let _ = chip.on_chip.mmu.write(PTEH, 1);
        let _ = chip.on_chip.mmu.write(MMUCR, MMUCR_AT);

        let mut harness = make_harness(&chip, &bus, Setup::new());
        let script = [
            LockstepStep::new(15, 10),
            LockstepStep::new(40, 30),
            LockstepStep::new(80, 60),
            LockstepStep::new(120, 90),
            LockstepStep::new(150, 120),
            LockstepStep::new(120, 90),
        ];
        harness
            .run_script(&script)
            .expect("P0 user + P3 kernel across 1K/4K/64K/1M pages must match Exact bit-for-bit");

        // R8: 3 * (1 + 4*3) + (4*3) = 39 + 12 = 51; R10: 3*7 = 21.
        assert_eq!(harness.exact().chip.cpu.regs.r[8], 51);
        assert_eq!(harness.play().chip.cpu.regs.r[8], 51);
        assert_eq!(harness.exact().chip.cpu.regs.r[10], 21);
        assert_eq!(harness.play().chip.cpu.regs.r[10], 21);
        assert_eq!(
            harness.exact().chip.on_chip.mmu,
            harness.play().chip.on_chip.mmu
        );

        let native = harness.play().engine.native_stats();
        let cstats = harness.play().engine.cache_stats();
        assert!(
            native.instructions > 50,
            "expected more than 50 instructions of host code with MMU ON, got {native:?}"
        );
        assert!(
            cstats.hits > 5,
            "expected block cache hits > 5 with MMU ON, got {cstats:?}"
        );
    }

    // -----------------------------------------------------------------------
    // 2. ASID switching (PTEH.ASID 1 <-> 2) at the same P0 virtual PC
    // -----------------------------------------------------------------------

    #[test]
    fn mmu_asid_switching_same_p0_pc_no_aliasing() {
        let vbr = P1_BASE + 0x2000;
        let driver_pc = P1_BASE + 0x1000;
        let p0_fn = 0x0001_0000_u32;

        let phys_a = RAM_BASE + 0x03_0000; // ASID 1: adds #10 * 2 to R0
        let phys_b = RAM_BASE + 0x03_1000; // ASID 2: adds #20 * 2 to R0

        let mut bus = MmuTestBus::new();
        bus.write_words_phys(
            phys_a,
            &[mov_imm(3, 2), add_imm(0, 10), dt(3), bf(-4), rts(), nop()],
        );
        bus.write_words_phys(
            phys_b,
            &[mov_imm(3, 2), add_imm(0, 20), dt(3), bf(-4), rts(), nop()],
        );

        {
            let mut m = bus.asm(RAM_BASE + 0x1000, RAM_BASE + 0x1080);
            m.load_u32(4, PTEH)
                .load_u32(5, p0_fn)
                // ASID 1 (+20)
                .emit(mov_imm(1, 1))
                .emit(mov_l_store(1, 4))
                .words(&[jsr(5), nop()])
                // ASID 2 (+40)
                .emit(mov_imm(1, 2))
                .emit(mov_l_store(1, 4))
                .words(&[jsr(5), nop()])
                // ASID 1 again (+20, cache HIT!)
                .emit(mov_imm(1, 1))
                .emit(mov_l_store(1, 4))
                .words(&[jsr(5), nop()])
                // ASID 2 again (+40, cache HIT!)
                .emit(mov_imm(1, 2))
                .emit(mov_l_store(1, 4))
                .words(&[jsr(5), nop()])
                .halt_spin();
        }

        let mut chip = make_chip(driver_pc, vbr);
        let page_4k = PTEL_V | PTEL_D | PR_USER_RW | SZ_4K;
        install_utlb(&mut chip, 0, p0_fn, 1, phys_a, page_4k);
        install_utlb(&mut chip, 1, p0_fn, 2, phys_b, page_4k);
        let _ = chip.on_chip.mmu.write(PTEH, 1);
        let _ = chip.on_chip.mmu.write(MMUCR, MMUCR_AT);

        let mut harness = make_harness(&chip, &bus, Setup::new());
        harness
            .run_script(&[
                LockstepStep::new(40, 30),
                LockstepStep::new(80, 60),
                LockstepStep::new(120, 90),
            ])
            .expect("ASID 1 <-> 2 same-PC switching must match Exact bit-for-bit");

        assert_eq!(harness.exact().chip.cpu.regs.r[0], 20 + 40 + 20 + 40);
        assert_eq!(harness.play().chip.cpu.regs.r[0], 20 + 40 + 20 + 40);
        // At least the loop of the routine, six instructions, in all four calls.
        assert!(harness.play().host_instructions() >= 4 * 6);
        assert!(harness.play().engine.cache_stats().hits >= 4);
    }

    // -----------------------------------------------------------------------
    // 3. Same-ASID remap via LDTLB, associative write, direct array write, TI
    // -----------------------------------------------------------------------

    #[test]
    #[allow(clippy::too_many_lines)]
    fn mmu_same_asid_remap_ldtlb_associative_direct_and_mmucr_ti() {
        let vbr = P1_BASE + 0x2000;
        let driver_pc = P1_BASE + 0x1000;
        let p0_fn = 0x0001_0000_u32;

        let phys_a = RAM_BASE + 0x03_0000; // ASID 1 initial: +10
        let phys_b = RAM_BASE + 0x03_1000; // ASID 2: +20
        let phys_c = RAM_BASE + 0x03_2000; // ASID 1 after assoc+LDTLB: +50
        let phys_d = RAM_BASE + 0x03_3000; // ASID 1 after direct UTLB/ITLB write: +70
        let phys_e = RAM_BASE + 0x03_4000; // ASID 1 after MMUCR.TI flush + LDTLB: +90

        let mut bus = MmuTestBus::new();
        bus.write_words_phys(phys_a, &[add_imm(0, 10), rts(), nop()]);
        bus.write_words_phys(phys_b, &[add_imm(0, 20), rts(), nop()]);
        bus.write_words_phys(phys_c, &[add_imm(0, 50), rts(), nop()]);
        bus.write_words_phys(phys_d, &[add_imm(0, 70), rts(), nop()]);
        bus.write_words_phys(phys_e, &[add_imm(0, 90), rts(), nop()]);

        let page_4k = PTEL_V | PTEL_D | PR_USER_RW | SZ_4K;
        {
            let mut m = bus.asm(RAM_BASE + 0x1000, RAM_BASE + 0x1100);
            m.load_u32(4, PTEH)
                .load_u32(5, p0_fn)
                .load_u32(6, PTEL)
                // 1. Call ASID 1 (+10) & ASID 2 (+20)
                .words(&[jsr(5), nop()])
                .emit(mov_imm(1, 2))
                .emit(mov_l_store(1, 4))
                .words(&[jsr(5), nop()])
                // 2. Switch to ASID 1, associative invalidate (V=0), LDTLB -> phys_c (+50)
                .emit(mov_imm(1, 1))
                .emit(mov_l_store(1, 4))
                .load_u32(8, UTLB_ASSOC)
                .load_u32(9, p0_fn | 1) // V=0 => clears UTLB & ITLB for ASID 1
                .emit(mov_l_store(9, 8))
                .emit(mov_l_store(9, 4)) // PTEH = p0_fn | 1
                .load_u32(7, phys_c | page_4k)
                .emit(mov_l_store(7, 6)) // PTEL = phys_c | page_4k
                .emit(ldtlb())
                .words(&[jsr(5), nop()])
                // 3. Verify ASID 2 is still mapped to phys_b (+20)
                .emit(mov_imm(1, 2))
                .emit(mov_l_store(1, 4))
                .words(&[jsr(5), nop()])
                // 4. Direct UTLB + ITLB array write remapping ASID 1 -> phys_d (+70)
                .emit(mov_imm(1, 1))
                .emit(mov_l_store(1, 4))
                // Clear all 4 ITLB entries directly and update UTLB slot 0 & 2.
                .load_u32(8, ITLB_ADDR)
                .emit(mov_imm(1, 0))
                .emit(mov_l_store(1, 8))
                .load_u32(8, ITLB_ADDR | (1 << 8))
                .emit(mov_l_store(1, 8))
                .load_u32(8, ITLB_ADDR | (2 << 8))
                .emit(mov_l_store(1, 8))
                .load_u32(8, ITLB_ADDR | (3 << 8))
                .emit(mov_l_store(1, 8))
                // Associatively clear existing ASID 1 entry, then install phys_d directly in slot 10.
                .load_u32(8, UTLB_ASSOC)
                .emit(mov_l_store(9, 8))
                .load_u32(8, UTLB_ADDR | (10 << 8))
                .load_u32(7, p0_fn | 1 | ARRAY_V | ARRAY_D)
                .emit(mov_l_store(7, 8))
                .load_u32(8, UTLB_DATA | (10 << 8))
                .load_u32(7, phys_d | page_4k)
                .emit(mov_l_store(7, 8))
                .words(&[jsr(5), nop()])
                // 5. MMUCR.TI global TLB flush, then LDTLB -> phys_e (+90)
                .load_u32(8, MMUCR)
                .load_u32(7, MMUCR_AT | MMUCR_TI)
                .emit(mov_l_store(7, 8))
                .emit(mov_l_store(9, 4)) // PTEH = p0_fn | 1
                .load_u32(7, phys_e | page_4k)
                .emit(mov_l_store(7, 6))
                .emit(ldtlb())
                .words(&[jsr(5), nop()])
                .halt_spin();
        }

        let mut chip = make_chip(driver_pc, vbr);
        install_utlb(&mut chip, 0, p0_fn, 1, phys_a, page_4k);
        install_utlb(&mut chip, 1, p0_fn, 2, phys_b, page_4k);
        let _ = chip.on_chip.mmu.write(PTEH, 1);
        let _ = chip
            .on_chip
            .mmu
            .write(MMUCR, MMUCR_AT | (2 << MMUCR_URC_SHIFT));

        let mut harness = make_harness(&chip, &bus, Setup::new());
        harness
            .run_script(&[
                LockstepStep::new(30, 25),
                LockstepStep::new(40, 35),
                LockstepStep::new(60, 50),
                LockstepStep::new(80, 60),
                LockstepStep::new(80, 60),
            ])
            .expect("LDTLB + associative write + direct TLB write + MMUCR.TI must match Exact");

        let expected = 10 + 20 + 50 + 20 + 70 + 90;
        assert_eq!(harness.exact().chip.cpu.regs.r[0], expected);
        assert_eq!(harness.play().chip.cpu.regs.r[0], expected);

        let stats = harness.play().engine.stats();
        assert!(stats.asid_invalidations >= 2, "expected ASID invalidations");
        assert!(
            stats.global_invalidations >= 1,
            "expected MMUCR.TI global invalidation"
        );
        let native = harness.play().engine.native_stats();
        assert!(native.instructions > 0);
        assert!(native.clears >= 1, "expected MMUCR.TI to clear host code");
    }

    #[test]
    fn mmu_phys_start_verification_rejects_stale_cache_without_epoch_bump() {
        let vbr = P1_BASE + 0x2000;
        let p0_pc = 0x0001_0000_u32;
        let phys_a = RAM_BASE + 0x03_0000;
        let phys_b = RAM_BASE + 0x03_1000;
        let page_4k = PTEL_V | PTEL_D | PR_USER_RW | SZ_4K;

        let mut bus = MmuTestBus::new();
        bus.write_words_phys(phys_a, &[add_imm(0, 10), rts(), nop()]);
        bus.write_words_phys(phys_b, &[add_imm(0, 55), rts(), nop()]);

        let mut chip = make_chip(p0_pc, vbr);
        chip.cpu.regs.pr = p0_pc;
        install_utlb(&mut chip, 0, p0_pc, 1, phys_a, page_4k);
        let _ = chip.on_chip.mmu.write(PTEH, 1);
        let _ = chip.on_chip.mmu.write(MMUCR, MMUCR_AT);

        let mut harness = make_harness(&chip, &bus, Setup::new());
        harness
            .run_script(&[
                // Step 0: warms BlockCache at (pc=0x10000, asid=1) -> phys_a (+10)
                LockstepStep::new(10, 3),
                // Step 1: externally remaps UTLB[0] -> phys_b & evicts ITLB
                // WITHOUT bumping CodePageTracker epoch!
                LockstepStep::new(10, 3).with_input(MmuInput::RemapUtlbAndEvictItlb {
                    slot: 0,
                    new_ppn: phys_b,
                    flags: page_4k,
                }),
            ])
            .expect("phys_start verification must reject stale cached block without epoch bump");

        assert_eq!(harness.exact().chip.cpu.regs.r[0], 65);
        assert_eq!(harness.play().chip.cpu.regs.r[0], 65);
        // Both routines ran as host code, three instructions each.
        assert_eq!(harness.play().host_instructions(), 6);
    }

    // -----------------------------------------------------------------------
    // 4. Shared (SH=1) pages & Single Virtual Mode (MMUCR.SV=1)
    // -----------------------------------------------------------------------

    #[test]
    #[allow(clippy::too_many_lines)]
    fn mmu_shared_pages_and_single_virtual_mode_across_asids() {
        let vbr = P1_BASE + 0x2000;
        let driver_pc = P1_BASE + 0x1000;
        let shared_pc = 0x0005_0000_u32;
        let sv_priv_pc = 0x0006_0000_u32;
        let user_probe_pc = 0x0005_0020_u32;
        let ret_slot = P1_BASE + 0x3F00;

        let phys_shared_v1 = RAM_BASE + 0x05_0000; // SH=1 v1: +11
        let phys_shared_v2 = RAM_BASE + 0x05_1000; // SH=1 v2: +33
        let phys_priv_v1 = RAM_BASE + 0x06_0000; // ASID 3 private v1: +19
        let phys_priv_v2 = RAM_BASE + 0x06_1000; // ASID 3 private v2: +44

        let mut bus = MmuTestBus::new();
        bus.write_words_phys(phys_shared_v1, &[add_imm(10, 11), rts(), nop()]);
        // User probe at shared_pc + 0x20: tries to jump to sv_priv_pc (ASID 3, non-shared)
        // under ASID 4 + SV=1 -> MUST miss ITLB (SV does not apply to user mode)!
        {
            let mut u = bus.asm(phys_shared_v1 + 0x20, phys_shared_v1 + 0x40);
            u.load_u32(0, sv_priv_pc).words(&[jmp(0), nop()]);
        }
        bus.write_words_phys(phys_shared_v2, &[add_imm(10, 33), rts(), nop()]);
        bus.write_words_phys(phys_priv_v1, &[add_imm(10, 19), rts(), nop()]);
        bus.write_words_phys(phys_priv_v2, &[add_imm(10, 44), rts(), nop()]);

        // TLB miss handler at VBR + 0x400: counts miss in R12 and returns to kernel via ret_slot.
        {
            let mut miss = bus.asm(RAM_BASE + 0x2400, RAM_BASE + 0x2480);
            miss.emit(add_imm(12, 1))
                .load_u32(0, SR_KERNEL)
                .emit(ldc_ssr(0))
                .load_u32(1, ret_slot)
                .emit(mov_l_load(1, 0))
                .emit(ldc_spc(0))
                .words(&[rte(), nop()]);
        }

        let page_4k_sh = PTEL_V | PTEL_D | PTEL_SH | PR_USER_RW | SZ_4K;
        let page_4k_priv = PTEL_V | PTEL_D | PR_USER_RW | SZ_4K;

        {
            let mut m = bus.asm(RAM_BASE + 0x1000, RAM_BASE + 0x1140);
            m.load_u32(4, PTEH)
                .load_u32(5, shared_pc)
                .load_u32(6, PTEL)
                // 1. Call SH=1 page under ASID 1 (+11), then ASID 2 (+11)
                .emit(mov_imm(1, 1))
                .emit(mov_l_store(1, 4))
                .words(&[jsr(5), nop()])
                .emit(mov_imm(1, 2))
                .emit(mov_l_store(1, 4))
                .words(&[jsr(5), nop()])
                // 2. Enable MMUCR.SV=1 under ASID 4: kernel calls ASID-3 private page (+19),
                //    then switches to ASID 5 and calls again (+19).
                .load_u32(8, MMUCR)
                .load_u32(7, MMUCR_AT | MMUCR_SV)
                .emit(mov_l_store(7, 8))
                .emit(mov_imm(1, 4))
                .emit(mov_l_store(1, 4))
                .load_u32(9, sv_priv_pc)
                .words(&[jsr(9), nop()])
                .emit(mov_imm(1, 5))
                .emit(mov_l_store(1, 4))
                .words(&[jsr(9), nop()])
                // 3. In user mode under ASID 4 with SV=1, user_probe_pc (SH=1) runs and
                //    jumps to sv_priv_pc (ASID 3, SH=0) -> MUST fault with InstructionTlbMiss!
                .emit(mov_imm(1, 4))
                .emit(mov_l_store(1, 4));
            let ret_patch_pos = {
                m.load_u32(0, 0);
                m.pool_at - 4
            };
            m.load_u32(1, ret_slot)
                .emit(mov_l_store(0, 1))
                .load_u32(0, SR_USER)
                .emit(ldc_ssr(0))
                .load_u32(0, user_probe_pc)
                .emit(ldc_spc(0))
                .words(&[rte(), nop()]);
            let ret_va = P1_BASE + m.label() as u32;
            m.ram[ret_patch_pos..ret_patch_pos + 4].copy_from_slice(&ret_va.to_le_bytes());

            // 4. Turn SV OFF (SV=0), remap ASID-3 private page directly -> phys_sv_v2 (+44),
            //    evict ITLB, then turn SV BACK ON under ASID 5 -> must execute +44 (not stale +19)!
            m.load_u32(8, MMUCR)
                .load_u32(7, MMUCR_AT)
                .emit(mov_l_store(7, 8))
                .load_u32(8, UTLB_DATA | (1 << 8))
                .load_u32(7, phys_priv_v2 | page_4k_priv)
                .emit(mov_l_store(7, 8))
                .load_u32(8, ITLB_ADDR)
                .emit(mov_imm(1, 0))
                .emit(mov_l_store(1, 8))
                .load_u32(8, ITLB_ADDR | (1 << 8))
                .emit(mov_l_store(1, 8))
                .load_u32(8, ITLB_ADDR | (2 << 8))
                .emit(mov_l_store(1, 8))
                .load_u32(8, ITLB_ADDR | (3 << 8))
                .emit(mov_l_store(1, 8))
                .load_u32(8, MMUCR)
                .load_u32(7, MMUCR_AT | MMUCR_SV)
                .emit(mov_l_store(7, 8))
                .emit(mov_imm(1, 5))
                .emit(mov_l_store(1, 4))
                .words(&[jsr(9), nop()])
                // 5. Turn SV OFF, remap shared SH=1 page via associative invalidate + LDTLB
                //    -> phys_sh_v2 (+33), call under ASID 1 and ASID 2!
                .load_u32(8, MMUCR)
                .load_u32(7, MMUCR_AT)
                .emit(mov_l_store(7, 8))
                .load_u32(8, UTLB_ASSOC)
                .load_u32(7, shared_pc) // V=0 => clears shared entry in UTLB & ITLB
                .emit(mov_l_store(7, 8))
                .emit(mov_l_store(7, 4)) // PTEH = shared_pc | 0
                .load_u32(7, phys_shared_v2 | page_4k_sh)
                .emit(mov_l_store(7, 6))
                .emit(ldtlb())
                .emit(mov_imm(1, 1))
                .emit(mov_l_store(1, 4))
                .words(&[jsr(5), nop()])
                .emit(mov_imm(1, 2))
                .emit(mov_l_store(1, 4))
                .words(&[jsr(5), nop()])
                .halt_spin();
        }

        let mut chip = make_chip(driver_pc, vbr);
        install_utlb(&mut chip, 0, shared_pc, 0, phys_shared_v1, page_4k_sh);
        install_utlb(&mut chip, 1, sv_priv_pc, 3, phys_priv_v1, page_4k_priv);
        let _ = chip.on_chip.mmu.write(PTEH, 1);
        let _ = chip
            .on_chip
            .mmu
            .write(MMUCR, MMUCR_AT | (4 << MMUCR_URC_SHIFT));

        let mut harness = make_harness(&chip, &bus, Setup::new());
        harness
            .run_script(&[
                LockstepStep::new(40, 30),
                LockstepStep::new(60, 50),
                LockstepStep::new(80, 60),
                LockstepStep::new(100, 80),
                LockstepStep::new(100, 80),
            ])
            .expect("SH=1 shared pages & MMUCR.SV=1 must match Exact bit-for-bit");

        // R10 = 11 + 11 + 19 + 19 + 44 + 33 + 33 = 170, R12 = 1 (user SV miss).
        let expected_r10 = 11 + 11 + 19 + 19 + 44 + 33 + 33;
        assert_eq!(harness.exact().chip.cpu.regs.r[10], expected_r10);
        assert_eq!(harness.play().chip.cpu.regs.r[10], expected_r10);
        assert_eq!(harness.exact().chip.cpu.regs.r[12], 1);
        assert_eq!(harness.play().chip.cpu.regs.r[12], 1);
        // The key of a block holds the ASID for shared pages too, so each ASID
        // has a block of its own.
        assert!(harness.play().host_instructions() > 0);
        assert!(harness.play().engine.stats().global_invalidations >= 1);
    }

    // -----------------------------------------------------------------------
    // 5. Windows CE demand-paging, protection faults, delay-slot miss, TRAPA
    // -----------------------------------------------------------------------

    #[test]
    #[allow(clippy::too_many_lines)]
    fn mmu_wince_demand_paging_faults_and_trapa_rte_roundtrip() {
        let vbr = P1_BASE + 0x2000;
        let driver_pc = P1_BASE + 0x1000;
        let ret_slot = P1_BASE + 0x3F00;

        let p0_code = 0x0070_0000_u32;
        let p0_user = 0x0070_0080_u32;
        let p0_data_clean = 0x0071_0000_u32;
        let p0_data_slot = 0x0072_0000_u32;
        let p0_data_ro = 0x0073_0000_u32;
        let p0_data_konly = 0x0074_0000_u32;
        let p0_code_konly = 0x0075_0000_u32;

        let phys_code = RAM_BASE + 0x0C_0000;
        let phys_clean = RAM_BASE + 0x0D_0000;
        let phys_slot = RAM_BASE + 0x0E_0000;
        let phys_ro = RAM_BASE + 0x0F_0000;
        let phys_konly = RAM_BASE + 0x10_0000;
        let phys_code2 = RAM_BASE + 0x11_0000;

        let mut bus = MmuTestBus::new();

        // Seed physical memory for load-miss and read-protection checks.
        bus.write_u32_phys(phys_clean + 0x14, 0xCAFE_BABE);
        bus.write_u32_phys(phys_konly, 0xFEED_FACE);

        // General exception handler at VBR + 0x100:
        // - EXPEVT 0x160 (TRAPA): return to kernel via ret_slot
        // - EXPEVT 0x080 (InitialPageWrite): associative write setting D|V
        // - EXPEVT 0x0C0 (DataTlbProtectionWrite): upgrade UTLB[40] to PR_USER_RW
        // - EXPEVT 0x0A0 (Read/ITLB protection): upgrade UTLB[41] or UTLB[42]+assoc ITLB
        // - EXPEVT 0x0E0 (InstructionAddressError): increment R11, set SPC = p0_code_konly, RTE
        {
            let mut g = bus.asm(RAM_BASE + 0x2100, RAM_BASE + 0x2280);
            g.load_u32(1, EXPEVT)
                .emit(mov_l_load(1, 4)) // r4 = EXPEVT
                .load_u32(2, 0x160)
                .emit(cmp_eq(2, 4));
            let not_trapa = g.bf_fwd();
            g.load_u32(0, SR_KERNEL)
                .emit(ldc_ssr(0))
                .load_u32(1, ret_slot)
                .emit(mov_l_load(1, 0))
                .emit(ldc_spc(0))
                .words(&[rte(), nop()]);
            g.patch_cond(not_trapa);

            // InitialPageWrite (0x080)
            g.load_u32(2, 0x080).emit(cmp_eq(2, 4));
            let not_init_wr = g.bf_fwd();
            g.load_u32(1, PTEH)
                .emit(mov_l_load(1, 0))
                .load_u32(2, 0xFFFF_FC00)
                .emit(and_reg(2, 0))
                .load_u32(2, ARRAY_D | ARRAY_V)
                .emit(or_reg(2, 0))
                .load_u32(1, UTLB_ASSOC)
                .emit(mov_l_store(0, 1))
                .words(&[rte(), nop()]);
            g.patch_cond(not_init_wr);

            // DataTlbProtectionWrite (0x0C0): upgrade slot 40
            g.load_u32(2, 0x0C0).emit(cmp_eq(2, 4));
            let not_wr_prot = g.bf_fwd();
            g.load_u32(1, UTLB_DATA | (40 << 8))
                .emit(mov_l_load(1, 0))
                .load_u32(2, PR_USER_RW)
                .emit(or_reg(2, 0))
                .emit(mov_l_store(0, 1))
                .words(&[rte(), nop()]);
            g.patch_cond(not_wr_prot);

            // InstructionAddressError (0x0E0): count in R11, redirect SPC to p0_code_konly
            g.load_u32(2, 0x0E0).emit(cmp_eq(2, 4));
            let not_iae = g.bf_fwd();
            g.emit(add_imm(11, 1))
                .load_u32(0, p0_code_konly)
                .emit(ldc_spc(0))
                .words(&[rte(), nop()]);
            g.patch_cond(not_iae);

            // ProtectionRead / ITLB Protection (0x0A0): dispatch by TEA VPN
            g.load_u32(1, TEA)
                .emit(mov_l_load(1, 0))
                .load_u32(2, 0xFFFF_FC00)
                .emit(and_reg(2, 0))
                .load_u32(2, p0_data_konly)
                .emit(cmp_eq(2, 0));
            let is_itlb_prot = g.bf_fwd();
            g.load_u32(1, UTLB_DATA | (41 << 8))
                .emit(mov_l_load(1, 0))
                .load_u32(2, PR_USER_RW)
                .emit(or_reg(2, 0))
                .emit(mov_l_store(0, 1))
                .words(&[rte(), nop()]);

            g.patch_cond(is_itlb_prot);
            g.load_u32(1, UTLB_DATA | (42 << 8))
                .emit(mov_l_load(1, 0))
                .load_u32(2, PR_USER_RW)
                .emit(or_reg(2, 0))
                .emit(mov_l_store(0, 1))
                .store32(UTLB_ASSOC, p0_code_konly | ARRAY_D | ARRAY_V)
                .words(&[rte(), nop()]);
        }

        // TLB Miss refill handler at VBR + 0x400:
        {
            let mut miss = bus.asm(RAM_BASE + 0x2400, RAM_BASE + 0x2540);
            miss.emit(add_imm(12, 1)) // count TLB misses in R12
                .load_u32(1, PTEH)
                .emit(mov_l_load(1, 4))
                .load_u32(2, 0xFFFF_FC00)
                .emit(and_reg(2, 4));

            // 0x0070_0000 -> phys_code (V|D|USER_RW|4K)
            miss.load_u32(2, p0_code).emit(cmp_eq(2, 4));
            let not_70 = miss.bf_fwd();
            miss.store32(PTEL, phys_code | PTEL_V | PTEL_D | PR_USER_RW | SZ_4K)
                .words(&[ldtlb(), rte(), nop()]);
            miss.patch_cond(not_70);

            // 0x0071_0000 -> phys_clean (V|USER_RW|4K, D=0 so write raises InitialPageWrite!)
            miss.load_u32(2, p0_data_clean).emit(cmp_eq(2, 4));
            let not_71 = miss.bf_fwd();
            miss.store32(PTEL, phys_clean | PTEL_V | PR_USER_RW | SZ_4K)
                .words(&[ldtlb(), rte(), nop()]);
            miss.patch_cond(not_71);

            // 0x0072_0000 -> phys_slot (V|D|USER_RW|4K)
            miss.store32(PTEL, phys_slot | PTEL_V | PTEL_D | PR_USER_RW | SZ_4K)
                .words(&[ldtlb(), rte(), nop()]);
        }

        // Kernel virtual routine at 0x0070_0000 (initially unmapped -> InstructionTlbMiss!):
        {
            let mut kc = bus.asm(phys_code, phys_code + 0x40);
            // DTLB load miss at 0x0071_0014 -> R8 = 0xCAFE_BABE
            kc.load_u32(1, p0_data_clean + 0x14)
                .emit(mov_l_load(1, 8))
                // InitialPageWrite at 0x0071_0020 (clean page!)
                .store32(p0_data_clean + 0x20, 0xDEAD_BEEF)
                // DTLB store miss in the delay slot of BRA!
                .load_u32(0, 0xD00D_F00D)
                .load_u32(4, p0_data_slot + 8);
            let skip_poison = kc.bra_fwd();
            kc.emit(mov_l_store(0, 4)) // delay slot: DataTlbMissWrite!
                .emit(mov_imm(10, 99)); // poison: must be skipped!
            kc.patch_bra(skip_poison);
            // DataTlbProtectionWrite at 0x0073_0004 (read-only slot 40)
            kc.store32(p0_data_ro + 4, 0x1122_3344)
                .words(&[rts(), nop()]);
        }

        // User virtual routine at 0x0070_0080:
        {
            let mut uc = bus.asm(phys_code + 0x80, phys_code + 0xC0);
            // DataTlbProtectionRead at 0x0074_0000 (kernel-only slot 41)
            uc.load_u32(1, p0_data_konly)
                .emit(mov_l_load(1, 9))
                .load_u32(1, p0_data_slot + 0x10)
                .emit(mov_l_store(9, 1))
                // InstructionAddressError jumping from user mode into P3 (0xC000_0000);
                // handler counts it in R11 and redirects SPC to p0_code_konly (0x0075_0000),
                // which then triggers InstructionTlbProtection (slot 42)!
                .load_u32(0, 0xC000_0000)
                .words(&[jmp(0), nop()]);
        }

        // Second user virtual code page at 0x0075_0000 (initially kernel-only slot 42):
        {
            let mut u2 = bus.asm(phys_code2, phys_code2 + 0x20);
            u2.store32(p0_data_slot + 0x14, 0x7500_0007)
                .words(&[trapa(0x20), nop()]);
        }

        // Driver at P1_BASE + 0x1000:
        {
            let mut main = bus.asm(RAM_BASE + 0x1000, RAM_BASE + 0x1080);
            main.emit(mov_imm(10, 0))
                .load_u32(0, p0_code)
                .words(&[clrt(), jsr(0), nop()]);

            let ret_patch_pos = {
                main.load_u32(0, 0);
                main.pool_at - 4
            };
            main.load_u32(1, ret_slot)
                .emit(mov_l_store(0, 1))
                .load_u32(0, SR_USER)
                .emit(ldc_ssr(0))
                .load_u32(0, p0_user)
                .emit(ldc_spc(0))
                .words(&[rte(), nop()]);
            let ret_va = P1_BASE + main.label() as u32;
            main.ram[ret_patch_pos..ret_patch_pos + 4].copy_from_slice(&ret_va.to_le_bytes());

            main.store32(P2_BASE + 0x3100, 0xC0DE_0008).halt_spin();
        }

        let mut chip = make_chip(driver_pc, vbr);
        // Pre-install pinned protection slots 40, 41, 42 (>= URB = 32).
        install_utlb(
            &mut chip,
            40,
            p0_data_ro,
            7,
            phys_ro,
            PTEL_V | PTEL_D | PR_USER_RO | SZ_4K,
        );
        install_utlb(
            &mut chip,
            41,
            p0_data_konly,
            7,
            phys_konly,
            PTEL_V | PTEL_D | PR_PRIV_RW | SZ_4K,
        );
        install_utlb(
            &mut chip,
            42,
            p0_code_konly,
            7,
            phys_code2,
            PTEL_V | PTEL_D | PR_PRIV_RW | SZ_4K,
        );
        let _ = chip.on_chip.mmu.write(TTB, 0x8C00_4000);
        let _ = chip.on_chip.mmu.write(PTEA, 0x5);
        let _ = chip.on_chip.mmu.write(PTEH, 7);
        let _ = chip
            .on_chip
            .mmu
            .write(MMUCR, (32 << MMUCR_URB_SHIFT) | MMUCR_AT);

        let mut harness = make_harness(&chip, &bus, Setup::new());
        let summary = harness
            .run_script(&[
                LockstepStep::new(40, 30),
                LockstepStep::new(60, 50),
                LockstepStep::new(100, 80),
                LockstepStep::new(120, 90),
                LockstepStep::new(160, 120),
                LockstepStep::new(160, 120),
            ])
            .expect("Windows CE demand-paging & fault cycle must match Exact bit-for-bit");

        assert_eq!(
            harness.exact().bus.read_u32_phys(RAM_BASE + 0x3100),
            0xC0DE_0008
        );
        assert_eq!(
            harness.play().bus.read_u32_phys(RAM_BASE + 0x3100),
            0xC0DE_0008
        );
        assert_eq!(harness.exact().chip.cpu.regs.r[8], 0xCAFE_BABE);
        assert_eq!(harness.exact().chip.cpu.regs.r[10], 0, "poison skipped");
        assert_eq!(harness.exact().chip.cpu.regs.r[11], 1, "IAE handled");
        assert_eq!(
            harness.exact().chip.cpu.regs.r[12],
            3,
            "3 TLB misses refilled"
        );
        assert_eq!(
            harness.exact().bus.read_u32_phys(phys_clean + 0x20),
            0xDEAD_BEEF
        );
        assert_eq!(
            harness.exact().bus.read_u32_phys(phys_slot + 8),
            0xD00D_F00D
        );
        assert_eq!(harness.exact().bus.read_u32_phys(phys_ro + 4), 0x1122_3344);
        assert_eq!(
            harness.exact().bus.read_u32_phys(phys_slot + 0x10),
            0xFEED_FACE
        );
        assert_eq!(
            harness.exact().bus.read_u32_phys(phys_slot + 0x14),
            0x7500_0007
        );
        assert!(summary.total_exceptions >= 8);
        assert!(harness.play().host_instructions() > 0);
    }

    #[test]
    fn mmu_tlb_multiple_hit_resets_cleanly_in_lockstep() {
        let p0_pc = 0x0001_0000_u32;
        let phys_a = RAM_BASE + 0x03_0000;
        let phys_b = RAM_BASE + 0x03_1000;
        let page_4k = PTEL_V | PTEL_D | PR_USER_RW | SZ_4K;

        let mut bus = MmuTestBus::new();
        bus.write_words_phys(phys_a, &[add_imm(0, 1), nop()]);
        bus.write_words_phys(phys_b, &[add_imm(0, 2), nop()]);

        let mut chip = make_chip(p0_pc, P1_BASE + 0x2000);
        // Two matching UTLB entries for the same VPN + ASID -> DataTlbMultipleHit on fetch!
        install_utlb(&mut chip, 0, p0_pc, 1, phys_a, page_4k);
        install_utlb(&mut chip, 1, p0_pc, 1, phys_b, page_4k);
        let _ = chip.on_chip.mmu.write(PTEH, 1);
        let _ = chip.on_chip.mmu.write(MMUCR, MMUCR_AT);

        let mut harness = make_harness(&chip, &bus, Setup::new());
        let summary = harness
            .run_script(&[LockstepStep::new(16, 4)])
            .expect("TLB multiple-hit manual reset must match Exact bit-for-bit");

        assert_eq!(summary.total_exceptions, 1);
        assert_eq!(harness.exact().chip.cpu.expevt, 0x140);
        assert_eq!(harness.play().chip.cpu.expevt, 0x140);
        assert_eq!(harness.exact().chip.cpu.regs.pc, 0xA000_0000);
        assert_eq!(harness.play().chip.cpu.regs.pc, 0xA000_0000);
        assert!(harness.play().engine.stats().global_invalidations >= 1);
    }

    // -----------------------------------------------------------------------
    // 6. Cross-page delay slot (0x...3FE -> 0x...400) in MMU-translated space
    // -----------------------------------------------------------------------

    #[test]
    fn mmu_cross_page_delay_slot_at_1k_boundary_falls_back_cleanly() {
        let vbr = P1_BASE + 0x2000;
        // Two non-contiguous 1 KiB pages mapped consecutively in virtual P0 space:
        // Page A: 0x0001_0000 -> phys_a (RAM + 0x03_0000)
        // Page B: 0x0001_0400 -> phys_b (RAM + 0x03_2000)
        // Page C: 0x0001_1000 -> phys_c (RAM + 0x03_4000)
        // Page D: 0x0001_1400 -> phys_d (RAM + 0x03_6000) (initially UNMAPPED -> ITLB miss on slot!)
        let va_a = 0x0001_0000_u32;
        let va_b = 0x0001_0400_u32;
        let va_c = 0x0001_1000_u32;
        let va_d = 0x0001_1400_u32;

        let phys_a = RAM_BASE + 0x03_0000;
        let phys_b = RAM_BASE + 0x03_2000;
        let phys_c = RAM_BASE + 0x03_4000;
        let phys_d = RAM_BASE + 0x03_6000;

        let mut bus = MmuTestBus::new();

        // TLB miss handler at VBR + 0x400: maps va_d -> phys_d (1 KiB) via LDTLB + RTE.
        {
            let mut miss = bus.asm(RAM_BASE + 0x2400, RAM_BASE + 0x2440);
            miss.emit(add_imm(12, 1))
                .store32(PTEL, phys_d | PTEL_V | PTEL_D | PR_USER_RW | SZ_1K)
                .words(&[ldtlb(), rte(), nop()]);
        }

        // At 0x0001_03FA (page A):
        //   0x03FA: ADD #1, R0
        //   0x03FC: ADD #2, R0
        //   0x03FE: BRA +0x0420 (disp = (0x0420 - 0x0402)/2 = 15)  <-- CROSS-PAGE DELAY SLOT!
        // At 0x0001_0400 (page B):
        //   0x0400: ADD #7, R0  <-- delay slot on page B!
        // At 0x0001_0420 (page B):
        //   JMP to 0x0001_13FE (second cross-page delay slot where page D is unmapped!)
        bus.write_words_phys(phys_a + 0x3FA, &[add_imm(0, 1), add_imm(0, 2), bra(15)]);
        bus.write_words_phys(phys_b, &[add_imm(0, 7)]);
        {
            let mut b = bus.asm(phys_b + 0x20, phys_b + 0x40);
            b.load_u32(4, va_c + 0x3FE).words(&[jmp(4), nop()]);
        }

        // At 0x0001_13FE (page C):
        //   0x13FE: BRA +0x1410 (disp = (0x1410 - 0x1402)/2 = 7)  <-- slot at 0x1400 MISSES ITLB!
        // At 0x0001_1400 (page D):
        //   0x1400: ADD #11, R0
        // At 0x0001_1410 (page D):
        //   ADD #13, R0; BRA -2; NOP
        bus.write_words_phys(phys_c + 0x3FE, &[bra(7)]);
        bus.write_words_phys(phys_d, &[add_imm(0, 11)]);
        bus.write_words_phys(phys_d + 0x10, &[add_imm(0, 13), bra(-2), nop()]);

        let mut chip = make_chip(va_a + 0x3FA, vbr);
        let page_1k = PTEL_V | PTEL_D | PR_USER_RW | SZ_1K;
        install_utlb(&mut chip, 0, va_a, 1, phys_a, page_1k);
        install_utlb(&mut chip, 1, va_b, 1, phys_b, page_1k);
        install_utlb(&mut chip, 2, va_c, 1, phys_c, page_1k);
        let _ = chip.on_chip.mmu.write(PTEH, 1);
        let _ = chip
            .on_chip
            .mmu
            .write(MMUCR, MMUCR_AT | (4 << MMUCR_URC_SHIFT));

        let mut harness = make_harness(&chip, &bus, Setup::new());
        let summary = harness
            .run_script(&[
                LockstepStep::new(20, 15),
                LockstepStep::new(40, 30),
                LockstepStep::new(60, 40),
            ])
            .expect("cross-page delay slot at 1 KiB boundary in P0 must match Exact");

        assert_eq!(harness.exact().chip.cpu.regs.r[0], 1 + 2 + 7 + 11 + 13);
        assert_eq!(harness.play().chip.cpu.regs.r[0], 1 + 2 + 7 + 11 + 13);
        assert_eq!(harness.exact().chip.cpu.regs.r[12], 1);
        assert_eq!(harness.exact().chip.on_chip.mmu.pteh() & 0xFFFF_FC00, va_d);
        assert_eq!(harness.play().chip.on_chip.mmu.pteh() & 0xFFFF_FC00, va_d);
        assert_eq!(summary.total_exceptions, 1);
        assert!(
            harness
                .play()
                .fallback_reasons
                .contains(&FallbackReason::CrossPageDelaySlot),
            "expected CrossPageDelaySlot fallback, got {:?}",
            harness.play().fallback_reasons
        );
        assert!(harness.play().host_instructions() > 0);
    }

    // -----------------------------------------------------------------------
    // 7. A block with more host code than the arena holds
    // -----------------------------------------------------------------------

    #[test]
    fn mmu_oversized_block_on_tiny_arena_preserves_hot_cached_blocks() {
        let vbr = P1_BASE + 0x2000;
        let hot_pc = 0x0001_0000_u32;
        let huge_pc = 0x0002_0000_u32;
        let phys_hot = RAM_BASE + 0x03_0000;
        let phys_huge = RAM_BASE + 0x03_1000;

        let mut bus = MmuTestBus::new();
        // Small hot block at hot_pc: ADD #3, R0; RTS; NOP
        bus.write_words_phys(phys_hot, &[add_imm(0, 3), rts(), nop()]);

        // 32 DIV1 instructions at huge_pc. Their host code does not fit a 4 KiB
        // page. It does fit the 16 KiB page of some ARM64 hosts, where only the
        // comparison counts.
        let mut huge_words = [div1(2, 1); 32];
        // Follow with a tiny return stub at huge_pc + 64 (`RTS; NOP`).
        bus.write_words_phys(phys_huge, &huge_words);
        huge_words[0] = rts();
        huge_words[1] = nop();
        bus.write_words_phys(phys_huge + 64, &huge_words[..2]);

        let mut chip = make_chip(hot_pc, vbr);
        chip.cpu.regs.r[1] = 0x1234_5678;
        chip.cpu.regs.r[2] = 0x0000_0007;
        chip.cpu.regs.pr = hot_pc;
        let page_4k = PTEL_V | PTEL_D | PR_USER_RW | SZ_4K;
        install_utlb(&mut chip, 0, hot_pc, 1, phys_hot, page_4k);
        install_utlb(&mut chip, 1, huge_pc, 1, phys_huge, page_4k);
        let _ = chip.on_chip.mmu.write(PTEH, 1);
        let _ = chip.on_chip.mmu.write(MMUCR, MMUCR_AT);

        let mut setup = Setup::new();
        setup.native.arena_bytes = 1;
        let page = ExecutableArena::new(1).expect("one page").capacity();
        let too_small = page == 4096;
        let mut harness = make_harness(&chip, &bus, setup);

        // Step 0: compile and run the hot block at hot_pc (+3).
        harness
            .step(LockstepStep::new(10, 3))
            .expect("warm hot block");
        let warm = harness.play().engine.native_stats();
        assert_eq!(harness.play().engine.cache().len(), 1);
        assert_eq!((warm.compiled, warm.refused, warm.clears), (1, 0, 0));
        assert!(warm.instructions > 0);

        // Step 1: jump to the block at huge_pc. The backend starts over, still
        // has no room, and leaves the block to the interpreter. The hot block
        // loses its host code, but stays in the cache.
        harness
            .step(LockstepStep::new(12, 4).with_input(MmuInput::SetPcAndPr {
                pc: huge_pc,
                pr: hot_pc,
            }))
            .expect("a block without host code must match Exact");
        let huge = harness.play().engine.native_stats();
        if too_small {
            assert!(huge.refused >= 1, "{huge:?}");
            assert!(huge.clears >= 1, "{huge:?}");
            assert_eq!(huge.runs, warm.runs, "{huge:?}");
        }

        // Step 2: return to hot_pc. The block is a hit and gets new host code.
        let hits_before = harness.play().engine.cache_stats().hits;
        let compiled_before = harness.play().engine.stats().blocks_compiled;
        harness
            .step(LockstepStep::new(10, 3).with_input(MmuInput::SetPcAndPr {
                pc: hot_pc,
                pr: hot_pc,
            }))
            .expect("preserved hot block must still match Exact");

        assert!(
            harness.play().engine.cache_stats().hits > hits_before,
            "the hot block must still be in the cache"
        );
        assert_eq!(
            harness.play().engine.stats().blocks_compiled,
            compiled_before,
            "the hot block must not have been decoded again"
        );
        let back = harness.play().engine.native_stats();
        assert!(back.instructions > huge.instructions, "{back:?}");
        if too_small {
            assert_eq!(back.compiled, 2, "{back:?}");
        }
        assert_eq!(harness.exact().chip.cpu.regs.r[0], 6);
        assert_eq!(harness.play().chip.cpu.regs.r[0], 6);
    }

    // -----------------------------------------------------------------------
    // 8. Mutant divergence checks (ASID invalidation, phys_start, ITLB sync)
    // -----------------------------------------------------------------------

    #[test]
    #[allow(clippy::too_many_lines)]
    fn mmu_lockstep_catches_injected_mmu_mutants() {
        let vbr = P1_BASE + 0x2000;
        let p0_pc = 0x0001_0000_u32;
        let phys_a = RAM_BASE + 0x03_0000;
        let phys_b = RAM_BASE + 0x03_1000;
        let page_4k = PTEL_V | PTEL_D | PR_USER_RW | SZ_4K;

        let mut bus = MmuTestBus::new();
        bus.write_words_phys(phys_a, &[add_imm(0, 10), rts(), nop()]);
        bus.write_words_phys(phys_b, &[add_imm(0, 55), rts(), nop()]);

        // Mutant 1: Skipped ASID invalidation / stale ASID-1 alias when ASID 2 runs.
        {
            let mut chip = make_chip(p0_pc, vbr);
            chip.cpu.regs.pr = p0_pc;
            install_utlb(&mut chip, 0, p0_pc, 1, phys_a, page_4k);
            install_utlb(&mut chip, 1, p0_pc, 2, phys_b, page_4k);
            let _ = chip.on_chip.mmu.write(PTEH, 1);
            let _ = chip.on_chip.mmu.write(MMUCR, MMUCR_AT);

            let mut h = LockstepHarness::new(
                ExactMmuSubject::new(&chip, bus.clone()),
                NativeMmuSubject::new(&chip, bus.clone(), Setup::new()).with_mutant(
                    MmuMutant::SkipAsidInvalidation {
                        stale_asid: 1,
                        target_pc: p0_pc,
                    },
                ),
                NonZeroU64::new(CYCLE_TICKS).expect("nonzero"),
            );
            h.step(LockstepStep::new(10, 3))
                .expect("ASID 1 initial step matches");
            let LockstepError::Divergence(report) = h
                .step(LockstepStep::new(10, 3).with_input(MmuInput::SetPteh(2)))
                .unwrap_err();
            assert!(
                matches!(
                    report.kind,
                    DivergenceKind::RegisterMismatch(StateDiff {
                        field: "ITLB2_PTEH" | "R0",
                        ..
                    })
                ),
                "expected ITLB/R0 divergence on skipped ASID isolation, got {:?}",
                report.kind
            );
            assert_ne!(
                h.exact().chip.cpu.regs.r[0],
                h.play().chip.cpu.regs.r[0],
                "stale ASID-1 block must have diverged R0 (+10 instead of +55)"
            );
            assert_eq!(h.play().host_instructions(), 6);
        }

        // Mutant 2: Skipped `phys_start` verification after UTLB remap + ITLB eviction.
        {
            let mut chip = make_chip(p0_pc, vbr);
            chip.cpu.regs.pr = p0_pc;
            install_utlb(&mut chip, 0, p0_pc, 1, phys_a, page_4k);
            let _ = chip.on_chip.mmu.write(PTEH, 1);
            let _ = chip.on_chip.mmu.write(MMUCR, MMUCR_AT);

            let mut h = LockstepHarness::new(
                ExactMmuSubject::new(&chip, bus.clone()),
                NativeMmuSubject::new(&chip, bus.clone(), Setup::new()).with_mutant(
                    MmuMutant::SkipPhysStartCheck {
                        slot: 0,
                        stale_ptel: phys_a | page_4k,
                        target_pc: p0_pc,
                    },
                ),
                NonZeroU64::new(CYCLE_TICKS).expect("nonzero"),
            );
            h.step(LockstepStep::new(10, 3))
                .expect("initial phys_a step matches");
            let LockstepError::Divergence(report) = h
                .step(
                    LockstepStep::new(10, 3).with_input(MmuInput::RemapUtlbAndEvictItlb {
                        slot: 0,
                        new_ppn: phys_b,
                        flags: page_4k,
                    }),
                )
                .unwrap_err();
            assert!(
                matches!(
                    report.kind,
                    DivergenceKind::RegisterMismatch(StateDiff {
                        field: "ITLB2_PTEL" | "R0",
                        ..
                    })
                ),
                "expected ITLB/R0 divergence on skipped phys_start check, got {:?}",
                report.kind
            );
            assert_ne!(
                h.exact().chip.cpu.regs.r[0],
                h.play().chip.cpu.regs.r[0],
                "stale phys_a block must have diverged R0 (+10 instead of +55)"
            );
            assert_eq!(h.play().host_instructions(), 6);
        }

        // Mutant 3: Skipped ITLB / LRUI / URC sync on pure-native translated block.
        {
            let mut chip = make_chip(p0_pc, vbr);
            chip.cpu.regs.pr = p0_pc;
            install_utlb(&mut chip, 0, p0_pc, 1, phys_a, page_4k);
            let _ = chip.on_chip.mmu.write(PTEH, 1);
            let _ = chip.on_chip.mmu.write(MMUCR, MMUCR_AT);

            let mut h = LockstepHarness::new(
                ExactMmuSubject::new(&chip, bus.clone()),
                NativeMmuSubject::new(&chip, bus.clone(), Setup::new())
                    .with_mutant(MmuMutant::SkipItlbSync),
                NonZeroU64::new(CYCLE_TICKS).expect("nonzero"),
            );
            let LockstepError::Divergence(report) = h.step(LockstepStep::new(10, 3)).unwrap_err();
            assert!(
                matches!(
                    report.kind,
                    DivergenceKind::RegisterMismatch(StateDiff {
                        field: "ITLB3_PTEH" | "ITLB3_PTEL" | "MMUCR",
                        ..
                    })
                ),
                "expected ITLB/MMUCR divergence on skipped ITLB sync, got {:?}",
                report.kind
            );
            assert_eq!(h.play().host_instructions(), 3);
        }
    }

    #[test]
    fn mmu_p3_kernel_handler_cold_itlb_ldtlb_and_ldc_sr() {
        // Windows CE places kernel code and exception handlers in P3 virtual
        // space. Here we execute `LDTLB` directly from a cold P3 page so the
        // instruction fetch increments `URC` (from 5 -> 6) BEFORE `LDTLB`
        // overwrites `UTLB[6]` (which holds an active SH=1 shared block!), and
        // also exercise `LDC Rm, SR` mode transitions in P3!
        let p3_driver = 0xC001_0000_u32;
        let p3_ldtlb_fn = 0xC002_0000_u32;
        let p0_shared = 0x0005_0000_u32;
        let p0_new = 0x0006_0000_u32;

        let phys_driver = RAM_BASE + 0x07_0000;
        let phys_ldtlb = RAM_BASE + 0x07_1000;
        let phys_shared = RAM_BASE + 0x07_2000;
        let phys_new = RAM_BASE + 0x07_3000;

        let page_4k_sh = PTEL_V | PTEL_D | PTEL_SH | PR_USER_RW | SZ_4K;
        let page_4k_priv = PTEL_V | PTEL_D | PR_PRIV_RW | SZ_4K;

        let mut bus = MmuTestBus::new();
        // Shared page at p0_shared: ADD #17, R10; RTS; NOP
        bus.write_words_phys(phys_shared, &[add_imm(10, 17), rts(), nop()]);
        // Replacement page at p0_new: ADD #29, R10; RTS; NOP
        bus.write_words_phys(phys_new, &[add_imm(10, 29), rts(), nop()]);
        // Cold P3 routine containing LDTLB + LDC SR + RTS:
        // Executing LDTLB from cold P3 bumps URC 5 -> 6 before LDTLB overwrites
        // UTLB[6] (the SH=1 page!), requiring invalidate_all!
        {
            let mut f = bus.asm(phys_ldtlb, phys_ldtlb + 0x20);
            f.emit(ldtlb())
                .load_u32(0, SR_KERNEL | sr::BL)
                .emit(ldc_sr(0))
                .load_u32(0, SR_KERNEL)
                .emit(ldc_sr(0))
                .words(&[rts(), nop()]);
        }

        // P3 driver:
        // 1. Warm p0_shared (UTLB[6], SH=1) under ASID 1 (+17).
        // 2. Load R4 = p3_ldtlb_fn BEFORE setting MMUCR URC = 5 (so the literal
        //    pool data load in P3 does not advance URC after the MMUCR write!).
        // 3. Call cold P3 p3_ldtlb_fn (fetch bumps URC 5->6, LDTLB overwrites UTLB[6]!).
        // 4. Switch PTEH = 2, call p0_new (+29), halt.
        {
            let mut d = bus.asm(phys_driver, phys_driver + 0x60);
            d.load_u32(4, p0_shared)
                .words(&[jsr(4), nop()])
                .store32(PTEH, p0_new | 2)
                .store32(PTEL, phys_new | page_4k_priv)
                .load_u32(4, p3_ldtlb_fn)
                .store32(MMUCR, MMUCR_AT | (5 << MMUCR_URC_SHIFT))
                .words(&[jsr(4), nop()])
                .store32(PTEH, 2)
                .load_u32(4, p0_new)
                .words(&[jsr(4), nop()])
                .halt_spin();
        }

        let mut chip = make_chip(p3_driver, P1_BASE + 0x2000);
        install_utlb(&mut chip, 0, p3_driver, 0, phys_driver, page_4k_sh);
        install_utlb(&mut chip, 1, p3_ldtlb_fn, 0, phys_ldtlb, page_4k_sh);
        // UTLB[5] = unrelated private ASID 1; UTLB[6] = shared SH=1 page at p0_shared!
        install_utlb(
            &mut chip,
            5,
            0x0008_0000,
            1,
            RAM_BASE + 0x07_4000,
            page_4k_priv,
        );
        install_utlb(&mut chip, 6, p0_shared, 0, phys_shared, page_4k_sh);
        let _ = chip.on_chip.mmu.write(PTEH, 1);
        let _ = chip.on_chip.mmu.write(MMUCR, MMUCR_AT);

        let mut harness = make_harness(&chip, &bus, Setup::new());
        harness
            .run_script(&[
                LockstepStep::new(30, 20),
                LockstepStep::new(40, 30),
                LockstepStep::new(40, 30),
            ])
            .expect("P3 cold-ITLB LDTLB + LDC SR must match Exact bit-for-bit");

        assert_eq!(harness.exact().chip.cpu.regs.r[10], 17 + 29);
        assert_eq!(harness.play().chip.cpu.regs.r[10], 17 + 29);
        assert!(
            harness.play().engine.stats().global_invalidations >= 1,
            "cold-ITLB URC bump into SH=1 slot 6 must trigger global invalidation"
        );
        assert!(harness.play().host_instructions() > 0);
    }

    // Silence unused-helper warnings if any encoder isn't used in a future cfg.
    #[test]
    fn encoder_sanity_smoke() {
        assert_eq!(div0u(), 0x0019);
        assert_eq!(bt(0), 0x8900);
        assert_eq!(add_reg(1, 2), 0x321C);
        assert_eq!(stc_spc(0), 0x0042);
        let mut chip = make_chip(P1_BASE, P1_BASE + 0x2000);
        install_utlb_clean(&mut chip, 0, 0x0001_0000, 1, RAM_BASE + 0x3_0000, PTEL_V);
        assert_eq!(chip.on_chip.mmu.unified()[0].ptel & PTEL_D, 0);
    }
}
