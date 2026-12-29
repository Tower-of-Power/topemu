// SPDX-License-Identifier: MPL-2.0
//! `PERF-05`, `PERF-06` (x86-64), and `PERF-07` (ARM64 W^X) SH-4 native
//! recompiler cross-target emission, IR-interpreter oracle parity, and
//! Exact-vs-JIT `top_block::LockstepHarness` acceptance suite (ADR-0095 §§2–5).

#![deny(unsafe_code)]
#![allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]

use std::convert::Infallible;
use std::num::NonZeroU64;

use top_block::{
    ArchStateSnapshot, BlockBudget, BlockDriver, BlockExit, BusEvent, BusEventKind, DivergenceKind,
    EvictionPolicy, ExceptionEvent, FallbackReason, LockstepError, LockstepHarness, LockstepStep,
    LockstepSubject, StateDiff, StepTrace,
};
use top_jit::backend::NativeCompiler;
use top_jit::ir_interp::{NoopHelperHost, interpret_block};
use top_jit::regalloc::X64Abi;
use top_jit::sh4::{
    Sh4JitConfig, Sh4JitEngine, Sh4JitGuestState, Sh4LowerResult, effective_sh4_asid,
    lower_sh4_words, pack_sh4_mode,
};
use top_sh7750::chip::{BURST, External, Sh7750};
use top_sh7750::cpu::Event;
use top_sh7750::peripherals::ccn::{CCR, CCR_ICI, MMUCR, MMUCR_AT, MMUCR_SQMD, MMUCR_SV, PTEH};
use top_sh7750::peripherals::dmac::{CHCR0, DAR0, DMAOR, DMATCR0, SAR0};
use top_sh7750::play::{
    CodeMemoryPolicy, MAX_SINGLE_STEP_CYCLES, mode_bits, predict_exact_step_cost,
};
use top_sh7750::regs::{fpscr, sr};
use top_time::{DcTimebase, Time};

const CYCLE_TICKS: u64 = DcTimebase::CORE_CLOCK;
const VERSION: u32 = 0x0402_05C1;

/// Physical RAM window: `0x0C00_0000..0x0C04_0000` (256 KiB).
const RAM_BASE: u32 = 0x0C00_0000;
const RAM_SIZE: usize = 0x4_0000;

/// Non-executable observable MMIO window: `0x005F_0000..0x005F_0100`.
const MMIO_BASE: u32 = 0x005F_0000;
const MMIO_SIZE: usize = 0x100;

/// P1 cached mirror of `RAM_BASE`.
const P1_BASE: u32 = 0x8C00_0000;

// ---------------------------------------------------------------------------
// Clean-room SH-4 instruction encoders (from Renesas SH-4 Software Manual)
// ---------------------------------------------------------------------------

const fn nop() -> u16 {
    0x0009
}
const fn rts() -> u16 {
    0x000B
}
const fn sett() -> u16 {
    0x0018
}
const fn clrt() -> u16 {
    0x0008
}
const fn movt(rn: u16) -> u16 {
    0x0029 | ((rn & 0xF) << 8)
}
const fn mov_imm(rn: u16, imm8: i8) -> u16 {
    0xE000 | ((rn & 0xF) << 8) | ((imm8 as u8) as u16)
}
const fn mov_reg(rm: u16, rn: u16) -> u16 {
    0x6003 | ((rn & 0xF) << 8) | ((rm & 0xF) << 4)
}
const fn mova(disp8: u8) -> u16 {
    0xC700 | (disp8 as u16)
}
const fn swap_b(rm: u16, rn: u16) -> u16 {
    0x6008 | ((rn & 0xF) << 8) | ((rm & 0xF) << 4)
}
const fn swap_w(rm: u16, rn: u16) -> u16 {
    0x6009 | ((rn & 0xF) << 8) | ((rm & 0xF) << 4)
}
const fn xtrct(rm: u16, rn: u16) -> u16 {
    0x200D | ((rn & 0xF) << 8) | ((rm & 0xF) << 4)
}
const fn exts_b(rm: u16, rn: u16) -> u16 {
    0x600E | ((rn & 0xF) << 8) | ((rm & 0xF) << 4)
}
const fn exts_w(rm: u16, rn: u16) -> u16 {
    0x600F | ((rn & 0xF) << 8) | ((rm & 0xF) << 4)
}
const fn extu_b(rm: u16, rn: u16) -> u16 {
    0x600C | ((rn & 0xF) << 8) | ((rm & 0xF) << 4)
}
const fn extu_w(rm: u16, rn: u16) -> u16 {
    0x600D | ((rn & 0xF) << 8) | ((rm & 0xF) << 4)
}
const fn add_imm(rn: u16, imm8: i8) -> u16 {
    0x7000 | ((rn & 0xF) << 8) | ((imm8 as u8) as u16)
}
const fn add_reg(rm: u16, rn: u16) -> u16 {
    0x300C | ((rn & 0xF) << 8) | ((rm & 0xF) << 4)
}
const fn addc(rm: u16, rn: u16) -> u16 {
    0x300E | ((rn & 0xF) << 8) | ((rm & 0xF) << 4)
}
const fn addv(rm: u16, rn: u16) -> u16 {
    0x300F | ((rn & 0xF) << 8) | ((rm & 0xF) << 4)
}
const fn sub_reg(rm: u16, rn: u16) -> u16 {
    0x3008 | ((rn & 0xF) << 8) | ((rm & 0xF) << 4)
}
const fn subc(rm: u16, rn: u16) -> u16 {
    0x300A | ((rn & 0xF) << 8) | ((rm & 0xF) << 4)
}
const fn subv(rm: u16, rn: u16) -> u16 {
    0x300B | ((rn & 0xF) << 8) | ((rm & 0xF) << 4)
}
const fn neg(rm: u16, rn: u16) -> u16 {
    0x600B | ((rn & 0xF) << 8) | ((rm & 0xF) << 4)
}
const fn negc(rm: u16, rn: u16) -> u16 {
    0x600A | ((rn & 0xF) << 8) | ((rm & 0xF) << 4)
}
const fn cmp_eq(rm: u16, rn: u16) -> u16 {
    0x3000 | ((rn & 0xF) << 8) | ((rm & 0xF) << 4)
}
const fn cmp_hs(rm: u16, rn: u16) -> u16 {
    0x3002 | ((rn & 0xF) << 8) | ((rm & 0xF) << 4)
}
const fn cmp_ge(rm: u16, rn: u16) -> u16 {
    0x3003 | ((rn & 0xF) << 8) | ((rm & 0xF) << 4)
}
const fn cmp_hi(rm: u16, rn: u16) -> u16 {
    0x3006 | ((rn & 0xF) << 8) | ((rm & 0xF) << 4)
}
const fn cmp_gt(rm: u16, rn: u16) -> u16 {
    0x3007 | ((rn & 0xF) << 8) | ((rm & 0xF) << 4)
}
const fn cmp_pz(rn: u16) -> u16 {
    0x4011 | ((rn & 0xF) << 8)
}
const fn cmp_pl(rn: u16) -> u16 {
    0x4015 | ((rn & 0xF) << 8)
}
const fn cmp_str(rm: u16, rn: u16) -> u16 {
    0x200C | ((rn & 0xF) << 8) | ((rm & 0xF) << 4)
}
const fn and_reg(rm: u16, rn: u16) -> u16 {
    0x2009 | ((rn & 0xF) << 8) | ((rm & 0xF) << 4)
}
const fn or_reg(rm: u16, rn: u16) -> u16 {
    0x200B | ((rn & 0xF) << 8) | ((rm & 0xF) << 4)
}
const fn xor_reg(rm: u16, rn: u16) -> u16 {
    0x200A | ((rn & 0xF) << 8) | ((rm & 0xF) << 4)
}
const fn not_reg(rm: u16, rn: u16) -> u16 {
    0x6007 | ((rn & 0xF) << 8) | ((rm & 0xF) << 4)
}
const fn tst(rm: u16, rn: u16) -> u16 {
    0x2008 | ((rn & 0xF) << 8) | ((rm & 0xF) << 4)
}
const fn dt(rn: u16) -> u16 {
    0x4010 | ((rn & 0xF) << 8)
}
const fn div0u() -> u16 {
    0x0019
}
const fn div1(rm: u16, rn: u16) -> u16 {
    0x3004 | ((rn & 0xF) << 8) | ((rm & 0xF) << 4)
}
const fn mul_l(rm: u16, rn: u16) -> u16 {
    0x0007 | ((rn & 0xF) << 8) | ((rm & 0xF) << 4)
}
const fn dmulu_l(rm: u16, rn: u16) -> u16 {
    0x3005 | ((rn & 0xF) << 8) | ((rm & 0xF) << 4)
}
const fn dmuls_l(rm: u16, rn: u16) -> u16 {
    0x300D | ((rn & 0xF) << 8) | ((rm & 0xF) << 4)
}
const fn shll(rn: u16) -> u16 {
    0x4000 | ((rn & 0xF) << 8)
}
const fn shlr(rn: u16) -> u16 {
    0x4001 | ((rn & 0xF) << 8)
}
const fn shar(rn: u16) -> u16 {
    0x4021 | ((rn & 0xF) << 8)
}
const fn shll2(rn: u16) -> u16 {
    0x4008 | ((rn & 0xF) << 8)
}
const fn shll8(rn: u16) -> u16 {
    0x4018 | ((rn & 0xF) << 8)
}
const fn shlr2(rn: u16) -> u16 {
    0x4009 | ((rn & 0xF) << 8)
}
const fn shad(rm: u16, rn: u16) -> u16 {
    0x400C | ((rn & 0xF) << 8) | ((rm & 0xF) << 4)
}
const fn shld(rm: u16, rn: u16) -> u16 {
    0x400D | ((rn & 0xF) << 8) | ((rm & 0xF) << 4)
}
const fn rotl(rn: u16) -> u16 {
    0x4004 | ((rn & 0xF) << 8)
}
const fn rotr(rn: u16) -> u16 {
    0x4005 | ((rn & 0xF) << 8)
}
const fn rotcl(rn: u16) -> u16 {
    0x4024 | ((rn & 0xF) << 8)
}
const fn rotcr(rn: u16) -> u16 {
    0x4025 | ((rn & 0xF) << 8)
}
const fn sts_mach(rn: u16) -> u16 {
    0x000A | ((rn & 0xF) << 8)
}
const fn sts_macl(rn: u16) -> u16 {
    0x001A | ((rn & 0xF) << 8)
}
const fn sts_pr(rn: u16) -> u16 {
    0x002A | ((rn & 0xF) << 8)
}
const fn lds_pr(rm: u16) -> u16 {
    0x402A | ((rm & 0xF) << 8)
}
const fn lds_fpscr(rm: u16) -> u16 {
    0x406A | ((rm & 0xF) << 8)
}
const fn lds_fpul(rm: u16) -> u16 {
    0x405A | ((rm & 0xF) << 8)
}
const fn sts_fpul(rn: u16) -> u16 {
    0x005A | ((rn & 0xF) << 8)
}
const fn mov_l_load(rm: u16, rn: u16) -> u16 {
    0x6002 | ((rn & 0xF) << 8) | ((rm & 0xF) << 4)
}
const fn mov_l_store(rm: u16, rn: u16) -> u16 {
    0x2002 | ((rn & 0xF) << 8) | ((rm & 0xF) << 4)
}
const fn mov_w_store(rm: u16, rn: u16) -> u16 {
    0x2001 | ((rn & 0xF) << 8) | ((rm & 0xF) << 4)
}
const fn mov_l_push(rm: u16, rn: u16) -> u16 {
    0x2006 | ((rn & 0xF) << 8) | ((rm & 0xF) << 4)
}
const fn mov_l_pop(rm: u16, rn: u16) -> u16 {
    0x6006 | ((rn & 0xF) << 8) | ((rm & 0xF) << 4)
}
const fn mov_l_disp_store(rm: u16, disp4: u16, rn: u16) -> u16 {
    0x1000 | ((rn & 0xF) << 8) | ((rm & 0xF) << 4) | (disp4 & 0xF)
}
const fn mov_l_disp_load(rm: u16, disp4: u16, rn: u16) -> u16 {
    0x5000 | ((rn & 0xF) << 8) | ((rm & 0xF) << 4) | (disp4 & 0xF)
}
const fn mov_l_pc(rn: u16, disp8: u8) -> u16 {
    0xD000 | ((rn & 0xF) << 8) | (disp8 as u16)
}
const fn ocbwb(rn: u16) -> u16 {
    0x00B3 | ((rn & 0xF) << 8)
}
const fn bra(disp12: i16) -> u16 {
    0xA000 | ((disp12 as u16) & 0x0FFF)
}
const fn bsr(disp12: i16) -> u16 {
    0xB000 | ((disp12 as u16) & 0x0FFF)
}
const fn jsr(rn: u16) -> u16 {
    0x400B | ((rn & 0xF) << 8)
}
const fn bt(disp8: i8) -> u16 {
    0x8900 | ((disp8 as u8) as u16)
}
const fn bf(disp8: i8) -> u16 {
    0x8B00 | ((disp8 as u8) as u16)
}
const fn bfs(disp8: i8) -> u16 {
    0x8F00 | ((disp8 as u8) as u16)
}
const fn frchg() -> u16 {
    0xFBFD
}
const fn fschg() -> u16 {
    0xF3FD
}
const fn fldi0(rn: u16) -> u16 {
    0xF08D | ((rn & 0xF) << 8)
}
const fn fldi1(rn: u16) -> u16 {
    0xF09D | ((rn & 0xF) << 8)
}
const fn flds(rm: u16) -> u16 {
    0xF01D | ((rm & 0xF) << 8)
}
const fn fsts(rn: u16) -> u16 {
    0xF00D | ((rn & 0xF) << 8)
}
const fn fadd(rm: u16, rn: u16) -> u16 {
    0xF000 | ((rn & 0xF) << 8) | ((rm & 0xF) << 4)
}
const fn fsub(rm: u16, rn: u16) -> u16 {
    0xF001 | ((rn & 0xF) << 8) | ((rm & 0xF) << 4)
}
const fn fmul(rm: u16, rn: u16) -> u16 {
    0xF002 | ((rn & 0xF) << 8) | ((rm & 0xF) << 4)
}
const fn fdiv(rm: u16, rn: u16) -> u16 {
    0xF003 | ((rn & 0xF) << 8) | ((rm & 0xF) << 4)
}
const fn fmac(rm: u16, rn: u16) -> u16 {
    0xF00E | ((rn & 0xF) << 8) | ((rm & 0xF) << 4)
}
const fn fcmp_gt(rm: u16, rn: u16) -> u16 {
    0xF005 | ((rn & 0xF) << 8) | ((rm & 0xF) << 4)
}
const fn fmov_reg(rm: u16, rn: u16) -> u16 {
    0xF00C | ((rn & 0xF) << 8) | ((rm & 0xF) << 4)
}
const fn fmov_store(rm: u16, rn: u16) -> u16 {
    0xF00A | ((rn & 0xF) << 8) | ((rm & 0xF) << 4)
}
const fn fmov_load(rm: u16, rn: u16) -> u16 {
    0xF008 | ((rn & 0xF) << 8) | ((rm & 0xF) << 4)
}
const fn float_op(rn: u16) -> u16 {
    0xF02D | ((rn & 0xF) << 8)
}
const fn ftrc(rn: u16) -> u16 {
    0xF03D | ((rn & 0xF) << 8)
}

// ---------------------------------------------------------------------------
// Test External Bus & CodeMemoryPolicy
// ---------------------------------------------------------------------------

#[derive(Clone, Debug)]
struct Sh4TestBus {
    ram: Vec<u8>,
    mmio: [u8; MMIO_SIZE],
    current_cycle: u64,
    block_cycle_offset: u64,
    bus_log: Vec<BusEvent>,
}

impl Sh4TestBus {
    fn new() -> Self {
        Self {
            ram: vec![0; RAM_SIZE],
            mmio: [0; MMIO_SIZE],
            current_cycle: 0,
            block_cycle_offset: 0,
            bus_log: Vec::new(),
        }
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

    fn is_mmio_addr(addr: u32) -> bool {
        addr >= MMIO_BASE && addr < MMIO_BASE + MMIO_SIZE as u32
    }

    fn is_ram_addr(addr: u32) -> bool {
        addr >= RAM_BASE && addr < RAM_BASE + RAM_SIZE as u32
    }

    fn read_raw(&self, addr: u32, len: usize) -> u64 {
        if Self::is_ram_addr(addr) {
            let off = (addr - RAM_BASE) as usize;
            let mut buf = [0_u8; 8];
            buf[..len].copy_from_slice(&self.ram[off..off + len]);
            u64::from_le_bytes(buf)
        } else if Self::is_mmio_addr(addr) {
            let off = (addr - MMIO_BASE) as usize;
            let mut buf = [0_u8; 8];
            buf[..len].copy_from_slice(&self.mmio[off..off + len]);
            u64::from_le_bytes(buf)
        } else {
            0
        }
    }

    fn write_raw(&mut self, addr: u32, bytes: &[u8]) {
        if Self::is_ram_addr(addr) {
            let off = (addr - RAM_BASE) as usize;
            self.ram[off..off + bytes.len()].copy_from_slice(bytes);
        } else if Self::is_mmio_addr(addr) {
            let off = (addr - MMIO_BASE) as usize;
            self.mmio[off..off + bytes.len()].copy_from_slice(bytes);
        }
    }

    fn log_access(&mut self, addr: u32, width: u8, value: u64, is_write: bool) {
        let kind = if Self::is_mmio_addr(addr) {
            BusEventKind::DeviceIo
        } else if is_write {
            BusEventKind::Write
        } else {
            BusEventKind::Read
        };
        self.bus_log.push(BusEvent {
            cycle: self.current_cycle + self.block_cycle_offset,
            kind,
            address: u64::from(addr),
            width,
            value,
        });
    }
}

impl External for Sh4TestBus {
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
struct TestMemoryPolicy;

impl CodeMemoryPolicy for TestMemoryPolicy {
    fn is_executable(&self, phys_addr: u32) -> bool {
        Sh4TestBus::is_ram_addr(phys_addr)
    }

    fn is_mmio(&self, phys_addr: u32) -> bool {
        Sh4TestBus::is_mmio_addr(phys_addr)
    }
}

// ---------------------------------------------------------------------------
// Cross-Target Emission & IR-Interpreter Oracle Tests (ALL Architectures)
// ---------------------------------------------------------------------------

#[test]
fn sh4_block_key_mode_and_asid_packing_covers_all_architectural_bits() {
    let mut chip = Sh7750::power_on(0, VERSION);
    chip.cpu.regs.set_sr(sr::MD | sr::RB | sr::BL | sr::FD);
    chip.cpu
        .regs
        .set_fpscr(fpscr::PR | fpscr::SZ | fpscr::FR | fpscr::DN | 0x3);
    let _ = chip
        .on_chip
        .mmu
        .write(MMUCR, MMUCR_AT | MMUCR_SV | MMUCR_SQMD);
    let _ = chip.on_chip.mmu.write(PTEH, 0x0000_007B);

    let mode = pack_sh4_mode(&chip.cpu.regs, &chip.on_chip.mmu);
    assert_ne!(mode & mode_bits::SR_MD, 0);
    assert_ne!(mode & mode_bits::SR_RB, 0);
    assert_ne!(mode & mode_bits::SR_BL, 0);
    assert_ne!(mode & mode_bits::SR_FD, 0);
    assert_ne!(mode & mode_bits::FPSCR_PR, 0);
    assert_ne!(mode & mode_bits::FPSCR_SZ, 0);
    assert_ne!(mode & mode_bits::FPSCR_FR, 0);
    assert_ne!(mode & mode_bits::FPSCR_DN, 0);
    assert_eq!(
        (mode & mode_bits::FPSCR_RM_MASK) >> mode_bits::FPSCR_RM_SHIFT,
        0x3
    );
    assert_ne!(mode & mode_bits::MMUCR_AT, 0);
    assert_ne!(mode & mode_bits::MMUCR_SV, 0);
    assert_ne!(mode & mode_bits::MMUCR_SQMD, 0);

    // P0/P3 with MMU on carry PTEH.ASID; P1/P2 carry 0.
    assert_eq!(effective_sh4_asid(0x0000_1000, &chip.on_chip.mmu), 0x7B);
    assert_eq!(effective_sh4_asid(0xC000_2000, &chip.on_chip.mmu), 0x7B);
    assert_eq!(effective_sh4_asid(0x8C00_1000, &chip.on_chip.mmu), 0);
    assert_eq!(effective_sh4_asid(0xAC00_1000, &chip.on_chip.mmu), 0);

    // MMU off => ASID is always 0.
    let _ = chip.on_chip.mmu.write(MMUCR, 0);
    assert_eq!(effective_sh4_asid(0x0000_1000, &chip.on_chip.mmu), 0);
}

#[test]
fn cross_target_deterministic_emission_for_sysv_win64_and_aarch64() {
    let base_mode = mode_bits::SR_MD;
    let sz64_mode = mode_bits::SR_MD | mode_bits::FPSCR_SZ;
    let pr64_mode = mode_bits::SR_MD | mode_bits::FPSCR_PR;

    let blocks: &[(&str, u32, &[u16])] = &[
        (
            "dt_bf_loop",
            base_mode,
            &[add_reg(1, 0), shll2(2), xor_reg(2, 0), dt(4), bf(-6)],
        ),
        (
            "bsr_delay_slot",
            base_mode,
            &[
                mov_imm(1, 7),
                mul_l(1, 2),
                sts_macl(3),
                bsr(4),
                add_imm(0, 1),
            ],
        ),
        (
            "rts_delay_slot",
            base_mode,
            &[swap_w(0, 1), xtrct(2, 1), shad(3, 1), rts(), add_reg(1, 0)],
        ),
        (
            "fschg_mode_switch",
            base_mode,
            &[fldi1(0), fmov_reg(0, 2), fschg()],
        ),
        (
            "fmov_sz64_mode",
            sz64_mode,
            &[fmov_reg(0, 2), fmov_reg(1, 3), frchg()],
        ),
        (
            "fpu_pr64_block",
            pr64_mode,
            &[fadd(2, 0), fmul(4, 0), fcmp_gt(2, 0), bt(2)],
        ),
    ];

    let compilers = [
        NativeCompiler::X86_64(X64Abi::SysV),
        NativeCompiler::X86_64(X64Abi::Win64),
        NativeCompiler::AArch64,
    ];

    for &(name, mode, words) in blocks {
        let Sh4LowerResult::Compiled(lowered) = lower_sh4_words(P1_BASE, RAM_BASE, mode, 32, words)
        else {
            panic!("block {name} must lower cleanly");
        };
        assert!(lowered.op_count > 0, "block {name} must lower >= 1 op");

        for compiler in compilers {
            let first = compiler
                .compile(&lowered.ir)
                .unwrap_or_else(|e| panic!("{name} failed on {compiler:?}: {e}"));
            let second = compiler
                .compile(&lowered.ir)
                .unwrap_or_else(|e| panic!("{name} second compile failed on {compiler:?}: {e}"));
            assert!(!first.bytes.is_empty(), "{name} emitted empty bytes");
            assert_eq!(
                first.bytes, second.bytes,
                "{name} emission on {compiler:?} must be byte-for-byte deterministic"
            );
        }
    }
}

#[test]
#[allow(clippy::too_many_lines)]
fn ir_interpreter_matches_exact_sh7750_bit_for_bit() {
    let mut chip = Sh7750::power_on(0, VERSION);
    chip.cpu.regs.set_sr(sr::MD);
    chip.cpu.regs.pc = P1_BASE;
    chip.cpu.regs.r[0] = 0x1234_5678;
    chip.cpu.regs.r[1] = 0x8000_0001;
    chip.cpu.regs.r[2] = 0x7FFF_FFFF;
    chip.cpu.regs.r[3] = 0xFFFF_FFFE; // -2
    chip.cpu.regs.r[4] = 5;
    chip.cpu.regs.r[5] = 0x00AB_CDEF;
    chip.cpu.regs.r[6] = 0x1200_5600;
    chip.cpu.regs.r[7] = 0x0000_0003;
    chip.cpu.regs.r[8] = 0xFFFF_FFE0; // -32 (SHAD/SHLD edge case)
    chip.cpu.regs.pr = P1_BASE + 0x100;

    let program: &[u16] = &[
        mov_reg(0, 9),
        swap_b(9, 9),
        swap_w(9, 10),
        xtrct(5, 10),
        exts_b(5, 11),
        exts_w(5, 12),
        extu_b(5, 13),
        extu_w(5, 14),
        sett(),
        addc(1, 2),
        addv(1, 2),
        subc(2, 1),
        subv(1, 2),
        sub_reg(7, 5),
        neg(3, 11),
        negc(3, 12),
        cmp_eq(0, 6),
        cmp_hs(1, 2),
        cmp_ge(3, 1),
        cmp_hi(2, 1),
        cmp_gt(2, 3),
        cmp_pz(3),
        cmp_pl(7),
        cmp_str(0, 6),
        movt(13),
        and_reg(5, 11),
        or_reg(7, 12),
        not_reg(11, 14),
        tst(0, 6),
        clrt(),
        shll(5),
        shlr(5),
        shar(3),
        shll8(7),
        shad(3, 1),
        shad(8, 1),
        shld(8, 5),
        rotl(5),
        rotr(5),
        rotcl(5),
        rotcr(5),
        dmulu_l(0, 7),
        dmuls_l(3, 7),
        sts_pr(14),
        lds_pr(14),
        div0u(),
        div1(7, 0),
        mova(4),
        dt(4),
        bf(-4),
    ];

    let mut bus = Sh4TestBus::new();
    bus.write_words_phys(RAM_BASE, program);

    // Lower block in two chunks (max_ops=32) and interpret both via `ir_interp`.
    let mode = pack_sh4_mode(&chip.cpu.regs, &chip.on_chip.mmu);
    let mut ir_regs = chip.cpu.regs;
    let mut total_ir_cycles = 0u64;
    let mut total_ir_insns = 0u32;
    let mut cur_pc = P1_BASE;
    for _ in 0..2 {
        let offset = ((cur_pc - P1_BASE) / 2) as usize;
        let Sh4LowerResult::Compiled(lowered) = lower_sh4_words(
            cur_pc,
            RAM_BASE + (offset as u32) * 2,
            mode,
            32,
            &program[offset..],
        ) else {
            panic!("program chunk must lower cleanly");
        };
        assert!(!lowered.has_helpers);
        let guest_init = Sh4JitGuestState::from_registers(&ir_regs, 500, 64);
        let mut guest_bytes = guest_init.to_le_bytes();
        let mut noop = NoopHelperHost;
        let outcome = interpret_block(&lowered.ir, &mut guest_bytes, 500, &mut noop, 100_000)
            .expect("IR interpreter");
        let mut decoded_guest = Sh4JitGuestState::from_le_bytes(&guest_bytes);
        decoded_guest.pc = outcome.next_pc as u32;
        decoded_guest.sync_to_registers(&mut ir_regs);
        total_ir_cycles += outcome.cycles_consumed;
        total_ir_insns += outcome.instructions_retired;
        cur_pc = ir_regs.pc;
    }

    // Step Exact `Sh7750` for the exact same number of instructions.
    let mut exact_cycles = 0u64;
    for _ in 0..total_ir_insns {
        let ev = chip.step(&mut bus);
        assert_eq!(ev, Event::Executed);
        exact_cycles += u64::from(chip.cpu.clocks());
    }

    assert_eq!(total_ir_cycles, exact_cycles);
    assert_eq!(ir_regs, chip.cpu.regs);
}

#[test]
fn ir_interpreter_matches_exact_on_bsr_rts_and_fpu_bit_ops() {
    let mut chip = Sh7750::power_on(0, VERSION);
    chip.cpu.regs.set_sr(sr::MD);
    chip.cpu.regs.set_fpscr(fpscr::SZ); // 64-bit FMOV mode
    chip.cpu.regs.pc = P1_BASE;
    chip.cpu.regs.fr[0] = 0x3FF0_0000;
    chip.cpu.regs.fr[1] = 0x1122_3344;
    chip.cpu.regs.xf[0] = 0x4000_0000;
    chip.cpu.regs.xf[1] = 0x5566_7788;

    let program: &[u16] = &[
        fldi1(4),
        flds(4),
        fsts(5),
        fmov_reg(0, 2), // DR0 -> DR1
        fmov_reg(1, 3), // XD0 -> XD1
        bsr(6),
        add_imm(0, 9), // delay slot
    ];
    let mut bus = Sh4TestBus::new();
    bus.write_words_phys(RAM_BASE, program);

    let mode = pack_sh4_mode(&chip.cpu.regs, &chip.on_chip.mmu);
    let Sh4LowerResult::Compiled(lowered) = lower_sh4_words(P1_BASE, RAM_BASE, mode, 32, program)
    else {
        panic!("program must lower cleanly");
    };

    let guest_init = Sh4JitGuestState::from_registers(&chip.cpu.regs, 200, 32);
    let mut guest_bytes = guest_init.to_le_bytes();
    let mut noop = NoopHelperHost;
    let outcome = interpret_block(&lowered.ir, &mut guest_bytes, 200, &mut noop, 100_000)
        .expect("IR interpreter");
    let mut ir_regs = chip.cpu.regs;
    let mut decoded_guest = Sh4JitGuestState::from_le_bytes(&guest_bytes);
    decoded_guest.pc = outcome.next_pc as u32;
    decoded_guest.sync_to_registers(&mut ir_regs);

    let mut exact_cycles = 0u64;
    let mut exact_insns = 0u32;
    while exact_insns < outcome.instructions_retired {
        let ev = chip.step(&mut bus);
        exact_cycles += u64::from(chip.cpu.clocks());
        exact_insns += match ev {
            Event::Executed => 1,
            Event::ExecutedPair => 2,
            other => panic!("unexpected exact event: {other:?}"),
        };
    }

    assert_eq!(outcome.cycles_consumed, exact_cycles);
    assert_eq!(decoded_guest.clocks, chip.cpu.clocks());
    assert!(u64::from(decoded_guest.clocks) < exact_cycles);
    assert_eq!(outcome.instructions_retired, exact_insns);
    assert_eq!(ir_regs, chip.cpu.regs);
}

// ---------------------------------------------------------------------------
// Native Host Execution Lockstep Acceptance Suite (`PERF-06` & `PERF-07`)
// ---------------------------------------------------------------------------

#[cfg(any(target_arch = "x86_64", target_arch = "aarch64"))]
mod native_lockstep {
    use super::*;

    const GPR_NAMES: [&str; 16] = [
        "R0", "R1", "R2", "R3", "R4", "R5", "R6", "R7", "R8", "R9", "R10", "R11", "R12", "R13",
        "R14", "R15",
    ];
    const BANK_NAMES: [&str; 8] = [
        "R0_BANK", "R1_BANK", "R2_BANK", "R3_BANK", "R4_BANK", "R5_BANK", "R6_BANK", "R7_BANK",
    ];
    const FR_NAMES: [&str; 16] = [
        "FR0", "FR1", "FR2", "FR3", "FR4", "FR5", "FR6", "FR7", "FR8", "FR9", "FR10", "FR11",
        "FR12", "FR13", "FR14", "FR15",
    ];
    const XF_NAMES: [&str; 16] = [
        "XF0", "XF1", "XF2", "XF3", "XF4", "XF5", "XF6", "XF7", "XF8", "XF9", "XF10", "XF11",
        "XF12", "XF13", "XF14", "XF15",
    ];

    fn snapshot_sh4(chip: &Sh7750, cycles: u64) -> ArchStateSnapshot {
        let regs = &chip.cpu.regs;
        let mmu = &chip.on_chip.mmu;
        let time = Time::dc(cycles * CYCLE_TICKS);
        let mut snap = ArchStateSnapshot::new(u64::from(regs.pc), cycles, time)
            .with_mode(pack_sh4_mode(regs, mmu))
            .with_asid(effective_sh4_asid(regs.pc, mmu))
            .with_flags(u64::from(regs.sr))
            .with_reg("clocks", u64::from(chip.cpu.clocks()));

        for (name, &val) in GPR_NAMES.iter().zip(&regs.r) {
            snap = snap.with_reg(name, u64::from(val));
        }
        for (name, &val) in BANK_NAMES.iter().zip(&regs.r_bank) {
            snap = snap.with_reg(name, u64::from(val));
        }
        for (name, &val) in FR_NAMES.iter().zip(&regs.fr) {
            snap = snap.with_reg(name, u64::from(val));
        }
        for (name, &val) in XF_NAMES.iter().zip(&regs.xf) {
            snap = snap.with_reg(name, u64::from(val));
        }

        snap.with_reg("PR", u64::from(regs.pr))
            .with_reg("GBR", u64::from(regs.gbr))
            .with_reg("VBR", u64::from(regs.vbr))
            .with_reg("DBR", u64::from(regs.dbr))
            .with_reg("MACH", u64::from(regs.mach))
            .with_reg("MACL", u64::from(regs.macl))
            .with_reg("SR", u64::from(regs.sr))
            .with_reg("SSR", u64::from(regs.ssr))
            .with_reg("SPC", u64::from(regs.spc))
            .with_reg("SGR", u64::from(regs.sgr))
            .with_reg("FPSCR", u64::from(regs.fpscr))
            .with_reg("FPUL", u64::from(regs.fpul))
            .with_reg("TEA", u64::from(chip.cpu.tea))
            .with_reg("TRA", u64::from(chip.cpu.tra))
            .with_reg("EXPEVT", u64::from(chip.cpu.expevt))
            .with_reg("INTEVT", u64::from(chip.cpu.intevt))
            .with_reg("ASLEEP", u64::from(chip.cpu.asleep()))
            .with_reg("PTEH", u64::from(mmu.pteh()))
            .with_reg("PTEL", u64::from(mmu.ptel()))
            .with_reg("MMUCR", u64::from(mmu.mmucr()))
    }

    #[derive(Clone, Copy, Debug)]
    enum Sh4Input {
        DmaWriteWords {
            phys_addr: u32,
            words: [u16; 2],
            count: u8,
        },
        StepOnChipDma,
        Icbi(u32),
        SimulateStateRestore,
    }

    #[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
    enum JitMutant {
        #[default]
        None,
        CorruptR0,
        OffByOneCycle,
        SkipDmaInvalidation,
        IgnoreForcedFallback,
    }

    #[derive(Clone, Debug)]
    struct ExactSh4Subject {
        chip: Sh7750,
        bus: Sh4TestBus,
        cycles: u64,
    }

    impl ExactSh4Subject {
        fn new(chip: &Sh7750, bus: Sh4TestBus) -> Self {
            Self {
                chip: *chip,
                bus,
                cycles: 0,
            }
        }
    }

    impl LockstepSubject for ExactSh4Subject {
        type Input = Sh4Input;
        type Error = Infallible;

        fn apply_input(&mut self, input: Self::Input) {
            self.bus.current_cycle = self.cycles;
            match input {
                Sh4Input::DmaWriteWords {
                    phys_addr,
                    words,
                    count,
                } => {
                    let slice = &words[..usize::from(count)];
                    self.bus.write_words_phys(phys_addr, slice);
                    for (i, &w) in slice.iter().enumerate() {
                        self.bus.bus_log.push(BusEvent {
                            cycle: self.cycles,
                            kind: BusEventKind::DmaWrite,
                            address: u64::from(phys_addr + (i as u32) * 2),
                            width: 2,
                            value: u64::from(w),
                        });
                    }
                }
                Sh4Input::StepOnChipDma => {
                    let _ = self.chip.dma_unit(&mut self.bus);
                }
                Sh4Input::Icbi(phys_addr) => {
                    self.bus.bus_log.push(BusEvent {
                        cycle: self.cycles,
                        kind: BusEventKind::CacheInvalidate,
                        address: u64::from(phys_addr),
                        width: 32,
                        value: 0,
                    });
                }
                Sh4Input::SimulateStateRestore => {}
            }
        }

        fn run_to_horizon(&mut self, budget: BlockBudget) -> Result<StepTrace, Self::Error> {
            let mut remaining_cycles = budget.max_cycles;
            let mut remaining_insns = budget.max_instructions;
            let mut exceptions = Vec::new();

            while remaining_cycles > 0 && remaining_insns > 0 {
                self.bus.current_cycle = self.cycles;
                self.bus.block_cycle_offset = 0;

                if self.chip.cpu.asleep() {
                    self.cycles += 1;
                    remaining_cycles -= 1;
                    continue;
                }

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
                            fault_address: None,
                        });
                        (u64::from(self.chip.cpu.clocks()), 1_u32)
                    }
                    Event::Unimplemented(_) => break,
                };
                self.cycles += used;
                remaining_cycles = remaining_cycles.saturating_sub(used);
                remaining_insns = remaining_insns.saturating_sub(retired);
            }

            let mut trace = StepTrace::from_snapshot(snapshot_sh4(&self.chip, self.cycles));
            trace.bus_events = core::mem::take(&mut self.bus.bus_log);
            trace.exceptions = exceptions;
            Ok(trace)
        }

        fn snapshot(&self) -> ArchStateSnapshot {
            snapshot_sh4(&self.chip, self.cycles)
        }
    }

    struct JitSh4Subject {
        chip: Sh7750,
        bus: Sh4TestBus,
        engine: Sh4JitEngine,
        driver: BlockDriver,
        cycles: u64,
        mutant: JitMutant,
        device_sync_stops: u64,
    }

    impl JitSh4Subject {
        fn new(chip: &Sh7750, bus: Sh4TestBus, config: Sh4JitConfig) -> Self {
            Self {
                chip: *chip,
                bus,
                engine: Sh4JitEngine::new(config),
                driver: BlockDriver::new(),
                cycles: 0,
                mutant: JitMutant::None,
                device_sync_stops: 0,
            }
        }

        fn with_mutant(mut self, mutant: JitMutant) -> Self {
            self.mutant = mutant;
            self
        }
    }

    impl LockstepSubject for JitSh4Subject {
        type Input = Sh4Input;
        type Error = Infallible;

        fn apply_input(&mut self, input: Self::Input) {
            self.bus.current_cycle = self.cycles;
            match input {
                Sh4Input::DmaWriteWords {
                    phys_addr,
                    words,
                    count,
                } => {
                    let slice = &words[..usize::from(count)];
                    self.bus.write_words_phys(phys_addr, slice);
                    if self.mutant != JitMutant::SkipDmaInvalidation {
                        let _ = self
                            .engine
                            .notify_dma_write(phys_addr, (slice.len() as u32) * 2);
                    }
                    for (i, &w) in slice.iter().enumerate() {
                        self.bus.bus_log.push(BusEvent {
                            cycle: self.cycles,
                            kind: BusEventKind::DmaWrite,
                            address: u64::from(phys_addr + (i as u32) * 2),
                            width: 2,
                            value: u64::from(w),
                        });
                    }
                }
                Sh4Input::StepOnChipDma => {
                    let _ = self.engine.dma_unit(&mut self.chip, &mut self.bus);
                }
                Sh4Input::Icbi(phys_addr) => {
                    let _ = self.engine.invalidate_icbi(phys_addr);
                    self.bus.bus_log.push(BusEvent {
                        cycle: self.cycles,
                        kind: BusEventKind::CacheInvalidate,
                        address: u64::from(phys_addr),
                        width: 32,
                        value: 0,
                    });
                }
                Sh4Input::SimulateStateRestore => {
                    self.engine.on_state_restore();
                }
            }
        }

        fn run_to_horizon(&mut self, budget: BlockBudget) -> Result<StepTrace, Self::Error> {
            let mut remaining_cycles = budget.max_cycles;
            let mut remaining_insns = budget.max_instructions;
            let mut exceptions = Vec::new();
            let mut trace = StepTrace::from_snapshot(snapshot_sh4(&self.chip, self.cycles));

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

                let scheduled = {
                    let mut exec = self.engine.bind_with_policy(
                        &mut self.chip,
                        &mut self.bus,
                        TestMemoryPolicy,
                    );
                    self.driver
                        .step(&mut exec, step_budget)
                        .expect("Sh4JitExecutor must uphold ADR-0095 BlockDriver invariants")
                };

                if scheduled.fell_back_to_exact {
                    if let Some(reason) = scheduled.fallback_reason {
                        trace.record_fallback(reason);
                    }
                }
                match scheduled.outcome.exit {
                    BlockExit::Exception { vector } => {
                        exceptions.push(ExceptionEvent {
                            cycle: self.cycles,
                            vector,
                            fault_address: None,
                        });
                    }
                    BlockExit::DeviceSync { .. } => {
                        self.device_sync_stops = self.device_sync_stops.saturating_add(1);
                    }
                    _ => {}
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

            if self.mutant == JitMutant::CorruptR0 {
                self.chip.cpu.regs.r[0] ^= 0x1;
            }
            if self.mutant == JitMutant::OffByOneCycle {
                self.cycles += 1;
            }

            trace.snapshot = snapshot_sh4(&self.chip, self.cycles);
            trace.bus_events = core::mem::take(&mut self.bus.bus_log);
            trace.exceptions = exceptions;
            Ok(trace)
        }

        fn snapshot(&self) -> ArchStateSnapshot {
            snapshot_sh4(&self.chip, self.cycles)
        }

        fn set_forced_fallback(&mut self, reason: Option<FallbackReason>) {
            if self.mutant == JitMutant::IgnoreForcedFallback {
                self.engine.set_forced_fallback(None);
            } else {
                self.engine.set_forced_fallback(reason);
            }
        }
    }

    fn make_chip(start_pc: u32) -> Sh7750 {
        let mut chip = Sh7750::power_on(0, VERSION);
        chip.cpu.regs.set_sr(sr::MD);
        chip.cpu.regs.pc = start_pc;
        chip
    }

    fn make_harness(
        chip: &Sh7750,
        bus: &Sh4TestBus,
        config: Sh4JitConfig,
    ) -> LockstepHarness<ExactSh4Subject, JitSh4Subject> {
        LockstepHarness::new(
            ExactSh4Subject::new(chip, bus.clone()),
            JitSh4Subject::new(chip, bus.clone(), config),
            NonZeroU64::new(CYCLE_TICKS).expect("nonzero"),
        )
    }

    #[cfg(target_arch = "x86_64")]
    #[allow(unsafe_code)]
    fn read_host_fp_control() -> u64 {
        let mut mxcsr = 0u32;
        // SAFETY: `stmxcsr` reads host MXCSR into a local u32.
        unsafe {
            core::arch::asm!("stmxcsr [{}]", in(reg) &raw mut mxcsr, options(nostack, preserves_flags));
        }
        u64::from(mxcsr)
    }

    #[cfg(target_arch = "aarch64")]
    #[allow(unsafe_code)]
    fn read_host_fp_control() -> u64 {
        let fpcr: u64;
        // SAFETY: `mrs x, fpcr` is an EL0 read of FPCR.
        unsafe {
            core::arch::asm!("mrs {}, fpcr", out(reg) fpcr, options(nomem, nostack, preserves_flags));
        }
        fpcr
    }

    // -----------------------------------------------------------------------
    // 1. Tight SH-4 integer/ALU/shift/branch/delay-slot/BSR/RTS/DT loops
    // -----------------------------------------------------------------------

    #[test]
    fn native_lockstep_integer_alu_branch_bsr_rts_dt_loops() {
        let mut chip = make_chip(P1_BASE);
        chip.cpu.regs.r[0] = 0x1357_9BDF;
        chip.cpu.regs.r[1] = 0x0000_0007;
        chip.cpu.regs.r[2] = 0x1122_3344;
        chip.cpu.regs.r[3] = 0xFFFF_FFFD; // -3
        chip.cpu.regs.r[4] = 12; // loop count
        chip.cpu.regs.r[5] = 0; // accumulator

        // Main loop at P1_BASE + 0x00:
        //   0x00: BSR sub (+0x20 => disp = (0x20 - 0x04)/2 = 14)
        //   0x02: ADD #1, R5        (delay slot)
        //   0x04: DT R4
        //   0x06: BF -5             (target = 0x06 + 4 - 10 = 0x00)
        //   0x08: BRA -2            (spin at end)
        //   0x0A: NOP
        let main_code = [bsr(14), add_imm(5, 1), dt(4), bf(-5), bra(-2), nop()];

        // Subroutine at P1_BASE + 0x20:
        // exercises ALU, ADDC, SUBC, MUL.L, DMULU.L, shifts, rotates, SWAP, XTRCT, RTS+slot.
        let sub_code = [
            add_reg(1, 0),
            mul_l(1, 2),
            sts_macl(6),
            xor_reg(6, 5),
            shll2(6),
            shlr2(6),
            shad(3, 2),
            shld(1, 6),
            rotl(0),
            rotcr(2),
            swap_b(0, 7),
            xtrct(7, 5),
            dmulu_l(7, 1),
            sts_mach(8),
            add_reg(8, 5),
            rts(),
            add_imm(1, 3), // RTS delay slot
        ];

        let mut bus = Sh4TestBus::new();
        bus.write_words_phys(RAM_BASE, &main_code);
        bus.write_words_phys(RAM_BASE + 0x20, &sub_code);

        let mut harness = make_harness(&chip, &bus, Sh4JitConfig::new());
        // Mix wide and tight uneven horizons (testing both CheckBudget and remaining_insns).
        let script = [
            LockstepStep::new(3, 2),
            LockstepStep::new(5, 3),
            LockstepStep::new(17, 11),
            LockstepStep::new(40, 25),
            LockstepStep::new(120, 80),
            LockstepStep::new(200, 128),
            LockstepStep::new(200, 128),
        ];
        harness
            .run_script(&script)
            .expect("native SH-4 integer/BSR/RTS/DT lockstep must pass with 0 divergences");

        let stats = harness.play().engine.stats();
        let cstats = harness.play().engine.cache_stats();
        assert!(
            stats.native_blocks_executed > 10,
            "expected native blocks executed > 10, got {stats:?}"
        );
        assert!(
            cstats.hits > 5,
            "expected block cache hits > 5 across loop iterations, got {cstats:?}"
        );
        assert_eq!(harness.exact().chip.cpu.regs.r[4], 0);
        assert_eq!(harness.play().chip.cpu.regs.r[4], 0);
    }

    // -----------------------------------------------------------------------
    // 2. FPSCR.PR / FPSCR.SZ / FPSCR.FR mode switches & host MXCSR/FPCR check
    // -----------------------------------------------------------------------

    #[test]
    fn native_lockstep_fpscr_mode_switches_and_fp_control_preservation() {
        let mut chip = make_chip(P1_BASE);
        chip.cpu.regs.set_fpscr(fpscr::DN); // PR=0, SZ=0, FR=0, RM=0
        // R10 holds FPSCR value with PR=1 (double precision) | DN
        chip.cpu.regs.r[10] = fpscr::PR | fpscr::DN;
        // R11 holds FPSCR value with PR=0, SZ=1, FR=1 | DN
        chip.cpu.regs.r[11] = fpscr::SZ | fpscr::FR | fpscr::DN;
        // R12 points to scratch RAM for FMOV store/load
        chip.cpu.regs.r[12] = P1_BASE + 0x200;
        // Initialize FP registers for single & double tests.
        chip.cpu.regs.fr[0] = 0x3FC0_0000; // 1.5f
        chip.cpu.regs.fr[1] = 0x4020_0000; // 2.5f
        chip.cpu.regs.fr[2] = 0x4040_0000; // 3.0f
        chip.cpu.regs.set_dr(2, 0x3FF8_0000_0000_0000); // DR4 = 1.5d
        chip.cpu.regs.set_dr(3, 0x4004_0000_0000_0000); // DR6 = 2.5d
        chip.cpu.regs.r[1] = 42;
        chip.cpu.regs.r[4] = 2; // loop twice to hit both PR=0 and PR=1 at shared helper pc!

        // Loop at P1_BASE + 0x00:
        //   0x00: LDS R1, FPUL
        //   0x02: FLOAT FPUL, FR3    (PR=0 -> single)
        //   0x04: FADD FR1, FR0      (PR=0 -> single)
        //   0x06: FMAC FR0, FR2, FR3
        //   0x08: FMOV FR0, @R12     (SZ=0 -> 32-bit store)
        //   0x0A: FSCHG              (SZ -> 1; terminates block!)
        //   0x0C: FMOV DR0, @R12     (SZ=1 -> 64-bit store)
        //   0x0E: FMOV @R12, DR2     (SZ=1 -> 64-bit load)
        //   0x10: FRCHG              (FR -> 1; swaps FR/XF; terminates block!)
        //   0x12: FLDI1 FR0
        //   0x14: FRCHG              (FR -> 0; swaps back; terminates block!)
        //   0x16: LDS R10, FPSCR     (PR -> 1, SZ -> 0; terminates block!)
        //   0x18: FADD DR6, DR4      (PR=1 -> double!)
        //   0x1A: FMUL DR6, DR4      (PR=1 -> double!)
        //   0x1C: FCMP/GT DR6, DR4
        //   0x1E: FTRC DR4, FPUL
        //   0x20: STS FPUL, R2
        //   0x22: LDS R11, FPSCR     (PR -> 0, SZ -> 1, FR -> 1; terminates block!)
        //   0x24: FSCHG              (SZ -> 0)
        //   0x26: FRCHG              (FR -> 0)
        //   0x28: DT R4
        //   0x2A: BF/S -23           (target = 0x2A + 4 - 46 = 0x00)
        //   0x2C: ADD #1, R1
        //   0x2E: BRA -2
        //   0x30: NOP
        let code = [
            lds_fpul(1),
            float_op(3),
            fadd(1, 0),
            fsub(1, 3),
            fdiv(2, 0),
            fmac(2, 3),
            fmov_store(0, 12),
            fschg(),
            fmov_store(0, 12),
            fmov_load(12, 2),
            frchg(),
            fldi0(1),
            fldi1(0),
            frchg(),
            lds_fpscr(10),
            fadd(6, 4),
            fmul(6, 4),
            fcmp_gt(6, 4),
            ftrc(4),
            sts_fpul(2),
            lds_fpscr(11),
            fschg(),
            frchg(),
            dt(4),
            bfs(-26),
            add_imm(1, 1),
            bra(-2),
            nop(),
        ];

        let mut bus = Sh4TestBus::new();
        bus.write_words_phys(RAM_BASE, &code);

        let fp_ctrl_before = read_host_fp_control();
        let mut harness = make_harness(&chip, &bus, Sh4JitConfig::new());
        let script = [
            LockstepStep::new(60, 40),
            LockstepStep::new(80, 50),
            LockstepStep::new(120, 80),
            LockstepStep::new(120, 80),
        ];
        harness
            .run_script(&script)
            .expect("FPSCR.PR/SZ/FR mode-switch lockstep must match Exact bit-for-bit");
        let fp_ctrl_after = read_host_fp_control();

        assert_eq!(
            fp_ctrl_before, fp_ctrl_after,
            "native SH-4 JIT must never alter host MXCSR/FPCR"
        );
        let stats = harness.play().engine.stats();
        assert!(stats.native_blocks_executed > 0);
        assert!(stats.blocks_compiled >= 5);
        assert!(stats.helper_calls > 0);
    }

    #[test]
    fn native_lockstep_same_pc_recompiles_distinct_blocks_per_fpscr_mode() {
        // Call the SAME subroutine at +0x40 first with PR=0 (single FADD) and
        // then with PR=1 (double FADD), proving BlockKey::mode separates them!
        let mut chip = make_chip(P1_BASE);
        chip.cpu.regs.set_fpscr(fpscr::DN); // PR=0
        chip.cpu.regs.r[10] = fpscr::PR | fpscr::DN; // PR=1
        chip.cpu.regs.fr[0] = 0x3F80_0000; // 1.0f
        chip.cpu.regs.fr[2] = 0x4000_0000; // 2.0f

        // 0x00: BSR +0x40 (disp = (0x40 - 0x04)/2 = 30)
        // 0x02: NOP
        // 0x04: LDS R10, FPSCR  (switch PR=0 -> PR=1)
        // 0x06: BSR +0x40 (disp = (0x40 - 0x0A)/2 = 27)
        // 0x08: NOP
        // 0x0A: BRA -2
        // 0x0C: NOP
        let caller = [
            bsr(30),
            nop(),
            lds_fpscr(10),
            bsr(27),
            nop(),
            bra(-2),
            nop(),
        ];
        // 0x40: FADD FR2, FR0 / FADD DR2, DR0 depending on FPSCR.PR!
        // 0x42: RTS
        // 0x44: NOP
        let sub_fn = [fadd(2, 0), rts(), nop()];

        let mut bus = Sh4TestBus::new();
        bus.write_words_phys(RAM_BASE, &caller);
        bus.write_words_phys(RAM_BASE + 0x40, &sub_fn);

        let mut harness = make_harness(&chip, &bus, Sh4JitConfig::new());
        harness
            .run_script(&[LockstepStep::new(60, 40), LockstepStep::new(40, 20)])
            .expect("same-PC different FPSCR.PR mode lockstep must match Exact");

        // Callee at P1_BASE + 0x40 must be compiled TWICE (once for PR=0, once for PR=1).
        assert!(harness.play().engine.cache().len() >= 4);
    }

    // -----------------------------------------------------------------------
    // 3. Self-modifying code, external DMA, on-chip DMAC, OCBWB, arena reset
    // -----------------------------------------------------------------------

    #[test]
    fn native_lockstep_self_modifying_code_dma_and_arena_reset() {
        let mut chip = make_chip(P1_BASE);
        // R1 points to instruction at P1_BASE + 0x10 (initially `ADD #1, R0`).
        // R2 holds replacement encoding `ADD #5, R0`.
        // R3 points to CCR (`0xFF00_001C`), R4 holds `CCR_ICI`.
        chip.cpu.regs.r[0] = 10;
        chip.cpu.regs.r[1] = P1_BASE + 0x10;
        chip.cpu.regs.r[2] = u32::from(add_imm(0, 5));
        chip.cpu.regs.r[3] = CCR;
        chip.cpu.regs.r[4] = CCR_ICI;

        // 0x00: BSR +0x14 (disp = (0x14 - 0x04)/2 = 8) -> runs ADD #1, R0
        // 0x02: NOP
        // 0x04: MOV.W R2, @R1 (overwrite +0x14 with ADD #5, R0!)
        // 0x06: OCBWB @R1
        // 0x08: BSR +0x14 (disp = (0x14 - 0x0C)/2 = 4) -> must run ADD #5, R0!
        // 0x0A: NOP
        // 0x0C: MOV.L R4, @R3 (CCR.ICI global flush!)
        // 0x0E: BRA +0x1C (disp = (0x1C - 0x12)/2 = 5)
        // 0x10: NOP           (BRA delay slot)
        // 0x12: NOP
        // 0x14: ADD #1, R0    <-- self-modified to ADD #5, R0, then DMA-modified to ADD #9, R0!
        // 0x16: RTS
        // 0x18: NOP
        // 0x1A: NOP
        // 0x1C: BSR +0x14 (disp = (0x14 - 0x20)/2 = -6)
        // 0x1E: NOP
        // 0x20: BRA -2
        // 0x22: NOP
        chip.cpu.regs.r[1] = P1_BASE + 0x14;
        let code = [
            bsr(8),
            nop(),
            mov_w_store(2, 1),
            ocbwb(1),
            bsr(4),
            nop(),
            mov_l_store(4, 3),
            bra(5),
            nop(),
            nop(),
            add_imm(0, 1),
            rts(),
            nop(),
            nop(),
            bsr(-6),
            nop(),
            bra(-2),
            nop(),
        ];

        let mut bus = Sh4TestBus::new();
        bus.write_words_phys(RAM_BASE, &code);

        // Use a tiny 4 KiB arena to also exercise deterministic arena reset!
        let cfg = Sh4JitConfig::new()
            .with_arena_bytes(4096)
            .with_eviction_policy(EvictionPolicy::Fifo);
        let mut harness = make_harness(&chip, &bus, cfg);

        let script = [
            // Run first BSR (6), MOV.W+OCBWB (2), second BSR (6), CCR.ICI (1), BRA+NOP (2) = 17 cyc -> PC=0x1C!
            LockstepStep::new(17, 20),
            // External DMA overwrites 0x14 with `ADD #9, R0` before BSR at 0x1C runs!
            LockstepStep::new(30, 20).with_input(Sh4Input::DmaWriteWords {
                phys_addr: RAM_BASE + 0x14,
                words: [add_imm(0, 9), rts()],
                count: 2,
            }),
            // Explicit ICBI notification + execute again.
            LockstepStep::new(20, 10).with_input(Sh4Input::Icbi(RAM_BASE + 0x14)),
        ];
        harness
            .run_script(&script)
            .expect("SMC + OCBWB + CCR.ICI + DMA lockstep must match Exact bit-for-bit");

        assert_eq!(harness.exact().chip.cpu.regs.r[0], 10 + 1 + 5 + 9);
        assert_eq!(harness.play().chip.cpu.regs.r[0], 10 + 1 + 5 + 9);

        let stats = harness.play().engine.stats();
        assert!(stats.write_invalidations >= 2);
        assert!(stats.cache_flush_invalidations >= 2);
        assert!(stats.global_invalidations >= 1);
        assert!(stats.arena_resets >= 1);
    }

    #[test]
    fn native_lockstep_on_chip_dmac_overwrites_code_page() {
        let mut chip = make_chip(P1_BASE);
        chip.cpu.regs.r[0] = 0;

        // Place replacement code (`ADD #7, R0; RTS`) at RAM_BASE + 0x100.
        let mut bus = Sh4TestBus::new();
        bus.write_words_phys(RAM_BASE + 0x100, &[add_imm(0, 7), rts()]);

        // Code at RAM_BASE:
        // 0x00: BSR +0x20 (disp = 14)
        // 0x02: NOP
        // 0x04: BRA -4 (loop back to 0x00: 0x04 + 4 - 8 = 0x00)
        // 0x06: NOP
        bus.write_words_phys(RAM_BASE, &[bsr(14), nop(), bra(-4), nop()]);
        bus.write_words_phys(RAM_BASE + 0x20, &[add_imm(0, 1), rts(), nop()]);

        // Program on-chip DMAC channel 0 to copy 4 bytes from RAM+0x100 to RAM+0x20.
        let _ = chip.on_chip.dmac.write(SAR0, RAM_BASE + 0x100);
        let _ = chip.on_chip.dmac.write(DAR0, RAM_BASE + 0x20);
        let _ = chip.on_chip.dmac.write(DMATCR0, 1);
        // Auto-request (RS = 0x4), 32-bit unit (TS = 0x3 => 4 bytes), DE = 1.
        let _ = chip.on_chip.dmac.write(CHCR0, (0x4 << 8) | (0x3 << 4) | 1);
        let _ = chip.on_chip.dmac.write(DMAOR, 1); // DME = 1

        let mut harness = make_harness(&chip, &bus, Sh4JitConfig::new());
        let script = [
            // Run cached callee with `ADD #1, R0`.
            LockstepStep::new(16, 10),
            // Fire on-chip DMAC unit overwriting `RAM_BASE + 0x20`, then run again!
            LockstepStep::new(24, 16).with_input(Sh4Input::StepOnChipDma),
        ];
        harness
            .run_script(&script)
            .expect("on-chip DMAC code-page overwrite lockstep must match Exact");
        assert!(harness.exact().chip.cpu.regs.r[0] >= 8);
    }

    // -----------------------------------------------------------------------
    // 4. Memory ops, MMIO DeviceSync, misaligned fault, cross-page delay slot
    // -----------------------------------------------------------------------

    #[test]
    fn native_lockstep_memory_mmio_devicesync_exceptions_and_cross_page_slot() {
        let mut chip = make_chip(P1_BASE);
        chip.cpu.regs.r[15] = P1_BASE + 0x300; // stack
        chip.cpu.regs.r[1] = 0xCAFE_BABE;
        chip.cpu.regs.r[2] = P1_BASE + 0x280; // scratch RAM
        chip.cpu.regs.r[3] = 0xA000_0000 | MMIO_BASE; // P2 uncached MMIO
        chip.cpu.regs.r[4] = 0xDEAD_BEEF;
        chip.cpu.regs.r[5] = P1_BASE + 0x281; // misaligned for MOV.L!
        chip.cpu.regs.vbr = P1_BASE + 0x400; // exception vector base (handler at VBR + 0x100)

        let code = [
            mov_l_push(1, 15),
            mov_l_disp_store(1, 2, 2),
            mov_l_disp_load(2, 2, 6),
            mov_l_pop(15, 7),
            mov_l_pc(8, 5),    // loads literal at aligned PC+4+20
            mov_l_store(4, 3), // MMIO write -> DeviceSync!
            mov_l_load(3, 9),  // MMIO read -> DeviceSync!
            mov_l_load(5, 10), // misaligned load -> DataAddressErrorRead exception!
            nop(),
            nop(),
            nop(),
            nop(),
        ];

        // Exception handler at VBR + 0x100 = P1_BASE + 0x500:
        // Jump to page boundary (P1_BASE + 0x3FE) to test cross-page delay slot!
        let handler = [
            mov_l_pc(0, 1), // loads P1_BASE + 0x3FE
            jsr(0),
            add_imm(11, 1),
            nop(),
        ];

        let mut bus = Sh4TestBus::new();
        bus.write_words_phys(RAM_BASE, &code);
        bus.write_u32_phys(RAM_BASE + 0x20, 0x1122_3344);
        bus.write_words_phys(RAM_BASE + 0x500, &handler);
        bus.write_u32_phys(RAM_BASE + 0x508, P1_BASE + 0x3FE);

        // Cross-page delayed branch straddling 1 KiB boundary:
        // 0x3FE (page 0): BRA +2
        // 0x400 (page 1): ADD #4, R11 (delay slot on next 1 KiB page!)
        // 0x406: BRA -2; NOP
        bus.write_words_phys(RAM_BASE + 0x3FE, &[bra(2), add_imm(11, 4)]);
        bus.write_words_phys(RAM_BASE + 0x406, &[bra(-2), nop()]);

        let mut harness = make_harness(&chip, &bus, Sh4JitConfig::new());
        let script = [
            LockstepStep::new(20, 15),
            LockstepStep::new(30, 20),
            LockstepStep::new(40, 25),
            LockstepStep::new(30, 20),
        ];
        let summary = harness.run_script(&script).expect(
            "memory + MMIO DeviceSync + exception + cross-page delay slot must match Exact",
        );

        assert!(summary.total_exceptions >= 1);
        assert!(harness.play().device_sync_stops >= 2);
        assert_eq!(harness.exact().chip.cpu.regs.r[11], 5);
        assert_eq!(harness.play().chip.cpu.regs.r[11], 5);
        assert_eq!(harness.play().chip.cpu.regs.r[9], 0xDEAD_BEEF);
    }

    #[test]
    fn native_lockstep_delay_slot_memory_op_and_slot_fault() {
        let mut chip = make_chip(P1_BASE);
        chip.cpu.regs.r[1] = 0x55AA_1234;
        chip.cpu.regs.r[2] = P1_BASE + 0x200; // aligned RAM
        chip.cpu.regs.r[3] = P1_BASE + 0x201; // misaligned RAM
        chip.cpu.regs.vbr = P1_BASE + 0x400;

        // 0x00: BSR +0x20 (disp = 14)
        // 0x02: MOV.L R1, @R2  (memory op in delay slot -> helper_delayed_pair!)
        // 0x04: BRA +0x10
        // 0x06: MOV.L @R3, R4  (faulting memory op in delay slot!)
        // 0x20: MOV.L @R2, R5
        // 0x22: RTS
        // 0x24: NOP
        let mut bus = Sh4TestBus::new();
        bus.write_words_phys(
            RAM_BASE,
            &[bsr(14), mov_l_store(1, 2), bra(6), mov_l_load(3, 4)],
        );
        bus.write_words_phys(RAM_BASE + 0x20, &[mov_l_load(2, 5), rts(), nop()]);
        bus.write_words_phys(RAM_BASE + 0x500, &[add_imm(6, 1), bra(-2), nop()]);

        let mut harness = make_harness(&chip, &bus, Sh4JitConfig::new());
        let summary = harness
            .run_script(&[LockstepStep::new(40, 30), LockstepStep::new(30, 20)])
            .expect("delay-slot memory op and slot fault must match Exact bit-for-bit");

        assert!(summary.total_exceptions >= 1);
        // Exception entry sets SR.RB = 1, swapping R0..R7 into r_bank!
        assert_eq!(harness.exact().chip.cpu.regs.r_bank[5], 0x55AA_1234);
        assert_eq!(harness.play().chip.cpu.regs.r_bank[5], 0x55AA_1234);
        // SPC must hold the address of the faulting delayed branch (`P1_BASE + 0x04`).
        assert_eq!(harness.exact().chip.cpu.regs.spc, P1_BASE + 0x04);
        assert_eq!(harness.play().chip.cpu.regs.spc, P1_BASE + 0x04);
    }

    // -----------------------------------------------------------------------
    // 5. Off-switch, on_state_restore(), and ForcedByTest fallback
    // -----------------------------------------------------------------------

    #[test]
    fn native_lockstep_off_switch_state_restore_and_forced_fallback() {
        let mut chip = make_chip(P1_BASE);
        chip.cpu.regs.r[0] = 1;
        chip.cpu.regs.r[4] = 8;

        let code = [add_imm(0, 3), dt(4), bf(-4), bra(-2), nop()];
        let mut bus = Sh4TestBus::new();
        bus.write_words_phys(RAM_BASE, &code);

        // (a) Master off-switch: Sh4JitConfig::disabled() executes 0 native blocks.
        let mut disabled_harness = make_harness(&chip, &bus, Sh4JitConfig::disabled());
        disabled_harness
            .run_script(&[LockstepStep::new(40, 30), LockstepStep::new(40, 30)])
            .expect("disabled JIT must match Exact bit-for-bit");
        assert!(!disabled_harness.play().engine.is_native_active());
        assert_eq!(
            disabled_harness
                .play()
                .engine
                .stats()
                .native_blocks_executed,
            0
        );
        assert!(disabled_harness.play().engine.stats().exact_fallbacks > 0);

        // (b) Enabled JIT with on_state_restore() + FallbackReason::ForcedByTest.
        let mut harness = make_harness(&chip, &bus, Sh4JitConfig::new());
        let script = [
            LockstepStep::new(15, 10),
            LockstepStep::new(12, 8).with_forced_fallback(FallbackReason::ForcedByTest),
            LockstepStep::new(20, 15).with_input(Sh4Input::SimulateStateRestore),
            LockstepStep::new(40, 30),
        ];
        let summary = harness
            .run_script(&script)
            .expect("forced fallback and state restore must match Exact bit-for-bit");

        assert!(summary.play_fallbacks >= 1);
        let stats = harness.play().engine.stats();
        assert!(stats.native_blocks_executed > 0);
        assert!(stats.arena_resets >= 1);
        assert!(
            harness
                .play()
                .engine
                .arena()
                .expect("arena allocated")
                .generation()
                >= 2
        );
    }

    // -----------------------------------------------------------------------
    // 6. Mutant divergence checks proving LockstepHarness catches JIT bugs
    // -----------------------------------------------------------------------

    #[test]
    fn native_lockstep_catches_injected_jit_mutants() {
        let mut chip = make_chip(P1_BASE);
        chip.cpu.regs.r[0] = 5;
        chip.cpu.regs.r[4] = 4;

        let code = [add_imm(0, 1), dt(4), bf(-4), bra(-2), nop()];
        let mut bus = Sh4TestBus::new();
        bus.write_words_phys(RAM_BASE, &code);

        // Mutant 1: Corrupt R0.
        let mut h1 = LockstepHarness::new(
            ExactSh4Subject::new(&chip, bus.clone()),
            JitSh4Subject::new(&chip, bus.clone(), Sh4JitConfig::new())
                .with_mutant(JitMutant::CorruptR0),
            NonZeroU64::new(CYCLE_TICKS).expect("nonzero"),
        );
        let LockstepError::Divergence(r1) = h1.step(LockstepStep::new(20, 15)).unwrap_err();
        assert!(matches!(
            r1.kind,
            DivergenceKind::RegisterMismatch(StateDiff { field: "R0", .. })
        ));

        // Mutant 2: Off-by-one cycle count.
        let mut h2 = LockstepHarness::new(
            ExactSh4Subject::new(&chip, bus.clone()),
            JitSh4Subject::new(&chip, bus.clone(), Sh4JitConfig::new())
                .with_mutant(JitMutant::OffByOneCycle),
            NonZeroU64::new(CYCLE_TICKS).expect("nonzero"),
        );
        let LockstepError::Divergence(r2) = h2.step(LockstepStep::new(20, 15)).unwrap_err();
        assert!(matches!(r2.kind, DivergenceKind::CycleMismatch { .. }));

        // Mutant 3: Skip DMA code-page invalidation -> executes stale JIT block!
        let mut h3 = LockstepHarness::new(
            ExactSh4Subject::new(&chip, bus.clone()),
            JitSh4Subject::new(&chip, bus.clone(), Sh4JitConfig::new())
                .with_mutant(JitMutant::SkipDmaInvalidation),
            NonZeroU64::new(CYCLE_TICKS).expect("nonzero"),
        );
        h3.step(LockstepStep::new(6, 4))
            .expect("initial step compiles block at P1_BASE");
        let LockstepError::Divergence(r3) = h3
            .step(
                LockstepStep::new(20, 15).with_input(Sh4Input::DmaWriteWords {
                    phys_addr: RAM_BASE,
                    words: [add_imm(0, 10), dt(4)],
                    count: 2,
                }),
            )
            .unwrap_err();
        assert!(matches!(
            r3.kind,
            DivergenceKind::RegisterMismatch(StateDiff { field: "R0", .. })
        ));

        // Mutant 4: Ignore forced fallback.
        let mut h4 = LockstepHarness::new(
            ExactSh4Subject::new(&chip, bus.clone()),
            JitSh4Subject::new(&chip, bus.clone(), Sh4JitConfig::new())
                .with_mutant(JitMutant::IgnoreForcedFallback),
            NonZeroU64::new(CYCLE_TICKS).expect("nonzero"),
        );
        let LockstepError::Divergence(r4) = h4
            .step(LockstepStep::new(10, 6).with_forced_fallback(FallbackReason::ForcedByTest))
            .unwrap_err();
        assert_eq!(
            r4.kind,
            DivergenceKind::ForcedFallbackNotTaken {
                requested: FallbackReason::ForcedByTest,
            }
        );
    }
}
