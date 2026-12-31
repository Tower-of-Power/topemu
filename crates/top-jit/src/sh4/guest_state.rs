// SPDX-License-Identifier: MPL-2.0
//! `#[repr(C)]` SH-4 hot guest register state and `BlockKey` mode/ASID
//! tracking for `PERF-05` and `PERF-08` (ADR-0095 §§3.1, 5.4).
//!
//! Every field offset used by the SH-4 IR front-end is statically checked
//! against `core::mem::offset_of!`, and conversion to/from little-endian byte
//! slices for `crate::ir_interp::interpret_block` is 100% safe.

use core::mem::offset_of;

use top_sh7750::mmu::{Entry, Mmu};
use top_sh7750::peripherals::ccn::{MMUCR_SV, PTEH_ASID, PTEH_VPN, PTEL_SH, PTEL_V};
use top_sh7750::play::{effective_asid, is_translated_pc, mode_bits, pack_mode};
use top_sh7750::regs::Registers;

/// Dedicated [`top_block::BlockKey::asid`] namespace above the 8-bit SH-4
/// `PTEH.ASID` range (`0..=0xFF`) for ASID-independent translated `P0`/`P3`
/// blocks (`PTEL.SH == 1` shared pages and `MMUCR.SV == 1` privileged space).
///
/// Sharing one ASID tag across all address spaces lets Windows CE shared
/// kernel/DLL pages reuse a single compiled native block across `PTEH.ASID`
/// switches while keeping non-shared `PTEH.ASID == 0` and physical `P1`/`P2`
/// (`asid == 0`) blocks isolated from `MMUCR.SV` transitions (`PERF-08`).
pub const SHARED_BLOCK_ASID: u16 = 0x0100;

/// Byte offset of `Sh4JitGuestState::r` (`r[i]` sits at `OFF_R + 4 * i`).
pub const OFF_R: u32 = 0;
/// Byte offset of `Sh4JitGuestState::pc`.
pub const OFF_PC: u32 = 64;
/// Byte offset of `Sh4JitGuestState::sr` (bit 0 is architectural `SR.T`).
pub const OFF_SR: u32 = 68;
/// Byte offset of `Sh4JitGuestState::gbr`.
pub const OFF_GBR: u32 = 72;
/// Byte offset of `Sh4JitGuestState::pr`.
pub const OFF_PR: u32 = 76;
/// Byte offset of `Sh4JitGuestState::mach`.
pub const OFF_MACH: u32 = 80;
/// Byte offset of `Sh4JitGuestState::macl`.
pub const OFF_MACL: u32 = 84;
/// Byte offset of `Sh4JitGuestState::fpscr`.
pub const OFF_FPSCR: u32 = 88;
/// Byte offset of `Sh4JitGuestState::fpul`.
pub const OFF_FPUL: u32 = 92;
/// Byte offset of `Sh4JitGuestState::fr` (`fr[i]` sits at `OFF_FR + 4 * i`).
pub const OFF_FR: u32 = 96;
/// Byte offset of `Sh4JitGuestState::xf` (`xf[i]` sits at `OFF_XF + 4 * i`).
pub const OFF_XF: u32 = 160;
/// Byte offset of `Sh4JitGuestState::remaining_insns`.
pub const OFF_REMAINING_INSNS: u32 = 224;
/// Byte offset of `Sh4JitGuestState::initial_insns`.
pub const OFF_INITIAL_INSNS: u32 = 228;
/// Byte offset of `Sh4JitGuestState::initial_cycles`.
pub const OFF_INITIAL_CYCLES: u32 = 232;
/// Byte offset of `Sh4JitGuestState::helper_exit_aux`.
pub const OFF_HELPER_EXIT_AUX: u32 = 240;
/// Byte offset of the last committed step cost.
pub const OFF_CLOCKS: u32 = 248;
/// Total byte size of [`Sh4JitGuestState`].
pub const GUEST_STATE_SIZE: usize = 256;

/// Returns the byte offset of general-purpose register `Rn` (`0..16`).
#[must_use]
#[allow(clippy::cast_possible_truncation)]
pub const fn reg_offset(n: usize) -> u32 {
    OFF_R + (n as u32) * 4
}

/// Returns the byte offset of single-precision FPU register `FRn` (`0..16`).
#[must_use]
#[allow(clippy::cast_possible_truncation)]
pub const fn fr_offset(n: usize) -> u32 {
    OFF_FR + (n as u32) * 4
}

/// Returns the byte offset of background-bank FPU register `XFn` (`0..16`).
#[must_use]
#[allow(clippy::cast_possible_truncation)]
pub const fn xf_offset(n: usize) -> u32 {
    OFF_XF + (n as u32) * 4
}

/// Byte offset in [`Registers`] of the register at `offset` in
/// [`Sh4JitGuestState`], for host code that works on `Registers` in place.
///
/// # Panics
/// If `offset` is not the start of a register. The budget fields have no place
/// in `Registers`.
#[must_use]
#[allow(clippy::cast_possible_truncation)]
pub(crate) const fn registers_offset(offset: u32) -> u32 {
    const LAST: u32 = 15 * 4;
    const R_END: u32 = OFF_R + LAST;
    const FR_END: u32 = OFF_FR + LAST;
    const XF_END: u32 = OFF_XF + LAST;
    assert!(offset % 4 == 0, "not the start of a register");
    let (field, inside) = match offset {
        OFF_R..=R_END => (offset_of!(Registers, r), offset - OFF_R),
        OFF_FR..=FR_END => (offset_of!(Registers, fr), offset - OFF_FR),
        OFF_XF..=XF_END => (offset_of!(Registers, xf), offset - OFF_XF),
        OFF_PC => (offset_of!(Registers, pc), 0),
        OFF_SR => (offset_of!(Registers, sr), 0),
        OFF_GBR => (offset_of!(Registers, gbr), 0),
        OFF_PR => (offset_of!(Registers, pr), 0),
        OFF_MACH => (offset_of!(Registers, mach), 0),
        OFF_MACL => (offset_of!(Registers, macl), 0),
        OFF_FPSCR => (offset_of!(Registers, fpscr), 0),
        OFF_FPUL => (offset_of!(Registers, fpul), 0),
        _ => panic!("no such register"),
    };
    field as u32 + inside
}

/// `#[repr(C)]` hot SH-4 register file addressed directly by compiled native
/// blocks via `BlockContext::guest_state` (ADR-0095 §5.4).
///
/// Banked GPRs (`r[0..8]`) and banked FPU registers (`fr[0..16]`, `xf[0..16]`)
/// always mirror the active visible bank of `top_sh7750::Registers`. Any
/// instruction that mutates `SR.MD`/`SR.RB` or `FPSCR.FR` executes through
/// `Registers::set_sr`/`set_fpscr` and re-syncs this struct before ending the
/// block so bank swaps are never double-applied.
#[repr(C, align(8))]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Sh4JitGuestState {
    /// Visible general-purpose registers `R0..R15`.
    pub r: [u32; 16],
    /// Architectural program counter (updated on block exit and helper calls).
    pub pc: u32,
    /// Architectural status register (`SR.T` is bit 0).
    pub sr: u32,
    /// Global base register (`GBR`).
    pub gbr: u32,
    /// Procedure register (`PR`).
    pub pr: u32,
    /// Multiply-and-accumulate high register (`MACH`).
    pub mach: u32,
    /// Multiply-and-accumulate low register (`MACL`).
    pub macl: u32,
    /// Floating-point status and control register (`FPSCR`).
    pub fpscr: u32,
    /// Floating-point communication register (`FPUL`).
    pub fpul: u32,
    /// Active FPU register bank (`FR0..FR15`).
    pub fr: [u32; 16],
    /// Background FPU register bank (`XF0..XF15`).
    pub xf: [u32; 16],
    /// Remaining guest instruction budget within the current `BlockBudget`.
    pub remaining_insns: u32,
    /// Initial instruction budget at block entry (used by helpers to derive
    /// `retired_so_far = initial_insns - remaining_insns`).
    pub initial_insns: u32,
    /// Initial cycle budget at block entry (used by helpers to derive
    /// `cycles_so_far = initial_cycles - remaining_cycles`).
    pub initial_cycles: u64,
    /// Runtime exit payload set by slow-path helpers (`Exception` vector or
    /// `DeviceSync` address).
    pub helper_exit_aux: u64,
    /// Issue clocks of the last committed step, including any delay slot.
    pub clocks: u32,
}

impl Sh4JitGuestState {
    /// Copies the hot SH-4 registers from `regs` and initializes the per-block
    /// budget metadata for one block invocation.
    #[must_use]
    pub const fn from_registers(regs: &Registers, max_cycles: u64, max_instructions: u32) -> Self {
        Self {
            r: regs.r,
            pc: regs.pc,
            sr: regs.sr,
            gbr: regs.gbr,
            pr: regs.pr,
            mach: regs.mach,
            macl: regs.macl,
            fpscr: regs.fpscr,
            fpul: regs.fpul,
            fr: regs.fr,
            xf: regs.xf,
            remaining_insns: max_instructions,
            initial_insns: max_instructions,
            initial_cycles: max_cycles,
            helper_exit_aux: 0,
            clocks: 0,
        }
    }

    /// Refreshes all architectural register fields from `regs` while keeping
    /// the current block budget fields untouched (used after a helper mutates
    /// `Registers` directly, including `SR`/`FPSCR` bank swaps).
    pub const fn refresh_from_registers(&mut self, regs: &Registers) {
        self.r = regs.r;
        self.pc = regs.pc;
        self.sr = regs.sr;
        self.gbr = regs.gbr;
        self.pr = regs.pr;
        self.mach = regs.mach;
        self.macl = regs.macl;
        self.fpscr = regs.fpscr;
        self.fpul = regs.fpul;
        self.fr = regs.fr;
        self.xf = regs.xf;
    }

    /// Writes the hot register fields back into `regs`.
    ///
    /// Because `r`, `fr`, and `xf` already represent the active visible banks
    /// corresponding to `self.sr` and `self.fpscr`, this writes directly without
    /// re-triggering bank swaps.
    pub const fn sync_to_registers(&self, regs: &mut Registers) {
        regs.r = self.r;
        regs.pc = self.pc;
        regs.sr = self.sr;
        regs.gbr = self.gbr;
        regs.pr = self.pr;
        regs.mach = self.mach;
        regs.macl = self.macl;
        regs.fpscr = self.fpscr;
        regs.fpul = self.fpul;
        regs.fr = self.fr;
        regs.xf = self.xf;
    }

    /// Encodes this guest state into a canonical little-endian byte array for
    /// 100% safe [`crate::ir_interp::interpret_block`] oracle verification.
    #[must_use]
    pub fn to_le_bytes(&self) -> [u8; GUEST_STATE_SIZE] {
        fn write_u32(out: &mut [u8; GUEST_STATE_SIZE], off: u32, v: u32) {
            let start = off as usize;
            out[start..start + 4].copy_from_slice(&v.to_le_bytes());
        }
        fn write_u64(out: &mut [u8; GUEST_STATE_SIZE], off: u32, v: u64) {
            let start = off as usize;
            out[start..start + 8].copy_from_slice(&v.to_le_bytes());
        }
        let mut out = [0u8; GUEST_STATE_SIZE];
        for (i, &v) in self.r.iter().enumerate() {
            write_u32(&mut out, reg_offset(i), v);
        }
        write_u32(&mut out, OFF_PC, self.pc);
        write_u32(&mut out, OFF_SR, self.sr);
        write_u32(&mut out, OFF_GBR, self.gbr);
        write_u32(&mut out, OFF_PR, self.pr);
        write_u32(&mut out, OFF_MACH, self.mach);
        write_u32(&mut out, OFF_MACL, self.macl);
        write_u32(&mut out, OFF_FPSCR, self.fpscr);
        write_u32(&mut out, OFF_FPUL, self.fpul);
        for (i, &v) in self.fr.iter().enumerate() {
            write_u32(&mut out, fr_offset(i), v);
        }
        for (i, &v) in self.xf.iter().enumerate() {
            write_u32(&mut out, xf_offset(i), v);
        }
        write_u32(&mut out, OFF_REMAINING_INSNS, self.remaining_insns);
        write_u32(&mut out, OFF_INITIAL_INSNS, self.initial_insns);
        write_u64(&mut out, OFF_INITIAL_CYCLES, self.initial_cycles);
        write_u64(&mut out, OFF_HELPER_EXIT_AUX, self.helper_exit_aux);
        write_u32(&mut out, OFF_CLOCKS, self.clocks);
        out
    }

    /// Decodes a canonical little-endian byte buffer back into
    /// [`Sh4JitGuestState`] (100% safe).
    #[must_use]
    pub fn from_le_bytes(bytes: &[u8; GUEST_STATE_SIZE]) -> Self {
        let read_u32 = |off: u32| -> u32 {
            let s = off as usize;
            u32::from_le_bytes([bytes[s], bytes[s + 1], bytes[s + 2], bytes[s + 3]])
        };
        let read_u64 = |off: u32| -> u64 {
            let s = off as usize;
            u64::from_le_bytes([
                bytes[s],
                bytes[s + 1],
                bytes[s + 2],
                bytes[s + 3],
                bytes[s + 4],
                bytes[s + 5],
                bytes[s + 6],
                bytes[s + 7],
            ])
        };
        let mut r = [0u32; 16];
        for (i, slot) in r.iter_mut().enumerate() {
            *slot = read_u32(reg_offset(i));
        }
        let mut fr = [0u32; 16];
        for (i, slot) in fr.iter_mut().enumerate() {
            *slot = read_u32(fr_offset(i));
        }
        let mut xf = [0u32; 16];
        for (i, slot) in xf.iter_mut().enumerate() {
            *slot = read_u32(xf_offset(i));
        }
        Self {
            r,
            pc: read_u32(OFF_PC),
            sr: read_u32(OFF_SR),
            gbr: read_u32(OFF_GBR),
            pr: read_u32(OFF_PR),
            mach: read_u32(OFF_MACH),
            macl: read_u32(OFF_MACL),
            fpscr: read_u32(OFF_FPSCR),
            fpul: read_u32(OFF_FPUL),
            fr,
            xf,
            remaining_insns: read_u32(OFF_REMAINING_INSNS),
            initial_insns: read_u32(OFF_INITIAL_INSNS),
            initial_cycles: read_u64(OFF_INITIAL_CYCLES),
            helper_exit_aux: read_u64(OFF_HELPER_EXIT_AUX),
            clocks: read_u32(OFF_CLOCKS),
        }
    }
}

/// Packs all SH-4 execution, FPU, privilege, and MMU mode bits (`SR.MD`,
/// `SR.RB`, `SR.BL`, `SR.FD`, `FPSCR.PR`, `FPSCR.SZ`, `FPSCR.FR`, `FPSCR.DN`,
/// `FPSCR.RM`, `MMUCR.AT`, `MMUCR.SV`, `MMUCR.SQMD`) into a canonical
/// [`top_block::BlockKey::mode`] value (ADR-0095 §3.1).
#[must_use]
pub const fn pack_sh4_mode(regs: &Registers, mmu: &Mmu) -> u32 {
    pack_mode(regs, mmu)
}

/// Returns the [`top_block::BlockKey::asid`] for `pc` under `mmu`: `PTEH.ASID`
/// for MMU-translated `P0`/`P3` addresses (`MMUCR.AT == 1`), and `0` for
/// physical `P1`/`P2` addresses or when the MMU is disabled (ADR-0095 §3.1).
#[must_use]
pub const fn effective_sh4_asid(pc: u32, mmu: &Mmu) -> u16 {
    effective_asid(pc, mmu)
}

/// Returns `true` if `entry` matches `(address, asid, any_space)` under the
/// SH7750 TLB match rules (`crates/top-sh7750/src/mmu.rs` quirk 1).
#[must_use]
const fn tlb_entry_matches(entry: &Entry, address: u32, asid: u32, any_space: bool) -> bool {
    entry.ptel & PTEL_V != 0
        && (entry.pteh ^ address) & PTEH_VPN & !entry.offset_mask() == 0
        && (any_space || entry.ptel & PTEL_SH != 0 || entry.pteh & PTEH_ASID == asid)
}

/// Returns `true` when a translated `P0`/`P3` fetch at `pc` resolves via an
/// ASID-independent TLB mapping: either Single Virtual Mode (`MMUCR.SV == 1`)
/// in privileged mode (`SR.MD == 1`), or a matching ITLB/UTLB entry with
/// `PTEL.SH == 1`.
#[must_use]
pub fn translated_pc_is_shared(pc: u32, regs: &Registers, mmu: &Mmu) -> bool {
    if !is_translated_pc(pc, mmu) {
        return false;
    }
    let user = !regs.privileged();
    if (mmu.mmucr() & MMUCR_SV != 0) && !user {
        return true;
    }
    let asid = mmu.asid();
    let mut itlb_match: Option<bool> = None;
    for entry in mmu.instruction() {
        if tlb_entry_matches(entry, pc, asid, false) {
            if itlb_match.is_some() {
                return false;
            }
            itlb_match = Some(entry.ptel & PTEL_SH != 0);
        }
    }
    if let Some(shared) = itlb_match {
        return shared;
    }
    let mut utlb_match: Option<bool> = None;
    for entry in mmu.unified() {
        if tlb_entry_matches(entry, pc, asid, false) {
            if utlb_match.is_some() {
                return false;
            }
            utlb_match = Some(entry.ptel & PTEL_SH != 0);
        }
    }
    utlb_match.unwrap_or(false)
}

/// Returns the cache [`top_block::BlockKey::asid`] for `pc` under `(regs, mmu)`:
/// - `0` for physical `P1`/`P2` addresses or when `MMUCR.AT == 0`,
/// - [`SHARED_BLOCK_ASID`] (`0x0100`) for ASID-independent translated `P0`/`P3`
///   blocks (`MMUCR.SV == 1` in privileged mode, or a `PTEL.SH == 1` TLB entry),
/// - `PTEH.ASID` (`0..=0xFF`) for private translated `P0`/`P3` pages (`PERF-08`).
#[must_use]
#[allow(clippy::cast_possible_truncation)]
pub fn effective_block_asid(pc: u32, regs: &Registers, mmu: &Mmu) -> u16 {
    if !is_translated_pc(pc, mmu) {
        return 0;
    }
    if translated_pc_is_shared(pc, regs, mmu) {
        SHARED_BLOCK_ASID
    } else {
        (mmu.asid() & PTEH_ASID) as u16
    }
}

/// Returns `true` if `mode` has `FPSCR.PR` (double-precision) set.
#[must_use]
pub const fn mode_is_double(mode: u32) -> bool {
    mode & mode_bits::FPSCR_PR != 0
}

/// Returns `true` if `mode` has `FPSCR.SZ` (64-bit `FMOV` transfer) set.
#[must_use]
pub const fn mode_is_sz64(mode: u32) -> bool {
    mode & mode_bits::FPSCR_SZ != 0
}

/// Returns `true` if `mode` has `SR.MD` (privileged mode) set.
#[must_use]
pub const fn mode_is_privileged(mode: u32) -> bool {
    mode & mode_bits::SR_MD != 0
}

/// Returns `true` if `mode` has `SR.FD` (FPU disable) set.
#[must_use]
pub const fn mode_is_fpu_disabled(mode: u32) -> bool {
    mode & mode_bits::SR_FD != 0
}

// Statically verify every `#[repr(C)] Sh4JitGuestState` field offset so IR
// lowering constants can never drift from the struct layout.
const _: () = {
    assert!(core::mem::offset_of!(Sh4JitGuestState, r) == OFF_R as usize);
    assert!(core::mem::offset_of!(Sh4JitGuestState, pc) == OFF_PC as usize);
    assert!(core::mem::offset_of!(Sh4JitGuestState, sr) == OFF_SR as usize);
    assert!(core::mem::offset_of!(Sh4JitGuestState, gbr) == OFF_GBR as usize);
    assert!(core::mem::offset_of!(Sh4JitGuestState, pr) == OFF_PR as usize);
    assert!(core::mem::offset_of!(Sh4JitGuestState, mach) == OFF_MACH as usize);
    assert!(core::mem::offset_of!(Sh4JitGuestState, macl) == OFF_MACL as usize);
    assert!(core::mem::offset_of!(Sh4JitGuestState, fpscr) == OFF_FPSCR as usize);
    assert!(core::mem::offset_of!(Sh4JitGuestState, fpul) == OFF_FPUL as usize);
    assert!(core::mem::offset_of!(Sh4JitGuestState, fr) == OFF_FR as usize);
    assert!(core::mem::offset_of!(Sh4JitGuestState, xf) == OFF_XF as usize);
    assert!(
        core::mem::offset_of!(Sh4JitGuestState, remaining_insns) == OFF_REMAINING_INSNS as usize
    );
    assert!(core::mem::offset_of!(Sh4JitGuestState, initial_insns) == OFF_INITIAL_INSNS as usize);
    assert!(core::mem::offset_of!(Sh4JitGuestState, initial_cycles) == OFF_INITIAL_CYCLES as usize);
    assert!(
        core::mem::offset_of!(Sh4JitGuestState, helper_exit_aux) == OFF_HELPER_EXIT_AUX as usize
    );
    assert!(core::mem::offset_of!(Sh4JitGuestState, clocks) == OFF_CLOCKS as usize);
    assert!(core::mem::size_of::<Sh4JitGuestState>() == GUEST_STATE_SIZE);
};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn guest_state_le_bytes_round_trip() {
        let mut regs = Registers::power_on();
        for i in 0..16u32 {
            let idx = i as usize;
            regs.r[idx] = 0x1000_0000 + i * 0x1111;
            regs.fr[idx] = 0x3F80_0000 + i;
            regs.xf[idx] = 0x4000_0000 + i;
        }
        regs.pc = 0x8C01_0040;
        regs.gbr = 0x8C02_0000;
        regs.pr = 0x8C01_0080;
        regs.mach = 0xDEAD_BEEF;
        regs.macl = 0xCAFE_BABE;
        regs.fpul = 0x1234_5678;

        let mut state = Sh4JitGuestState::from_registers(&regs, 250, 32);
        state.clocks = 5;
        state.helper_exit_aux = 0x005F_0020;

        let bytes = state.to_le_bytes();
        let decoded = Sh4JitGuestState::from_le_bytes(&bytes);
        assert_eq!(state, decoded);

        let mut round_tripped = Registers::power_on();
        decoded.sync_to_registers(&mut round_tripped);
        assert_eq!(round_tripped.r, regs.r);
        assert_eq!(round_tripped.pc, regs.pc);
        assert_eq!(round_tripped.sr, regs.sr);
        assert_eq!(round_tripped.gbr, regs.gbr);
        assert_eq!(round_tripped.pr, regs.pr);
        assert_eq!(round_tripped.mach, regs.mach);
        assert_eq!(round_tripped.macl, regs.macl);
        assert_eq!(round_tripped.fpscr, regs.fpscr);
        assert_eq!(round_tripped.fpul, regs.fpul);
        assert_eq!(round_tripped.fr, regs.fr);
        assert_eq!(round_tripped.xf, regs.xf);
    }

    #[test]
    fn effective_block_asid_handles_private_shared_and_sv_modes() {
        use top_sh7750::peripherals::ccn::{MMUCR, MMUCR_AT, PTEH, PTEL_D};
        use top_sh7750::regs::sr;

        let mut regs = Registers::power_on();
        let mut mmu = Mmu::new();
        regs.set_sr(sr::MD);

        let page_4k = PTEL_V | PTEL_D | (1 << 4) | (3 << 5);
        // UTLB[0]: private P0 page at 0x0010_0000 for ASID 3.
        let _ = mmu.write(0xF600_0000, 0x0010_0000 | 3 | (1 << 8));
        let _ = mmu.write(0xF700_0000, 0x0C01_0000 | page_4k);
        // UTLB[1]: shared (SH=1) P0 page at 0x0020_0000 (ASID field ignored).
        let _ = mmu.write(0xF600_0100, 0x0020_0000 | (1 << 8));
        let _ = mmu.write(0xF700_0100, 0x0C02_0000 | page_4k | PTEL_SH);
        // UTLB[2]: private P3 page at 0xC010_0000 for ASID 3.
        let _ = mmu.write(0xF600_0200, 0xC010_0000 | 3 | (1 << 8));
        let _ = mmu.write(0xF700_0200, 0x0C03_0000 | page_4k);
        let _ = mmu.write(PTEH, 3);

        // MMU off => always 0.
        assert_eq!(effective_block_asid(0x0010_0000, &regs, &mmu), 0);
        assert_eq!(effective_block_asid(0x0020_0000, &regs, &mmu), 0);

        // MMU on, SV = 0: private pages use PTEH.ASID, shared pages use SHARED_BLOCK_ASID,
        // P1/P2 use 0.
        let _ = mmu.write(MMUCR, MMUCR_AT);
        assert_eq!(effective_block_asid(0x8C00_0000, &regs, &mmu), 0);
        assert_eq!(effective_block_asid(0xAC00_0000, &regs, &mmu), 0);
        assert_eq!(effective_block_asid(0x0010_0000, &regs, &mmu), 3);
        assert_eq!(effective_block_asid(0xC010_0000, &regs, &mmu), 3);
        assert_eq!(
            effective_block_asid(0x0020_0000, &regs, &mmu),
            SHARED_BLOCK_ASID
        );

        // Switch PTEH.ASID = 7: shared page STILL resolves to SHARED_BLOCK_ASID.
        let _ = mmu.write(PTEH, 7);
        assert_eq!(
            effective_block_asid(0x0020_0000, &regs, &mmu),
            SHARED_BLOCK_ASID
        );

        // MMU on, SV = 1, kernel mode (SR.MD = 1): all translated pages use SHARED_BLOCK_ASID.
        let _ = mmu.write(MMUCR, MMUCR_AT | MMUCR_SV);
        assert_eq!(
            effective_block_asid(0x0010_0000, &regs, &mmu),
            SHARED_BLOCK_ASID
        );
        assert_eq!(
            effective_block_asid(0xC010_0000, &regs, &mmu),
            SHARED_BLOCK_ASID
        );

        // MMU on, SV = 1, user mode (SR.MD = 0): SV does NOT apply to user mode!
        // Private page uses PTEH.ASID (7); shared SH=1 page still uses SHARED_BLOCK_ASID.
        regs.set_sr(0);
        assert_eq!(effective_block_asid(0x0010_0000, &regs, &mmu), 7);
        assert_eq!(
            effective_block_asid(0x0020_0000, &regs, &mmu),
            SHARED_BLOCK_ASID
        );
    }
}
