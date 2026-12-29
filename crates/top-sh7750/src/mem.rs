// SPDX-License-Identifier: MPL-2.0
//! Effects of the SH-4 instructions that use a data address.
//!
//! # Overview
//!
//! **Official · \[1] individual instruction descriptions, read through \[4];
//! high unless stated.** [`execute_memory`] runs one instruction whose
//! decode entry has [`crate::decode::flag::MEMORY`]. The caller has done the
//! fetch, the privilege, slot and FPU disable checks, and advances PC.
//!
//! # Behaviour and quirks
//!
//! 1. **A fault changes no register.** The base register update, the loaded
//!    value and T are written after the last access. Memory keeps the writes
//!    that completed; no instruction makes two writes that can fault apart,
//!    since a quadword is aligned to eight bytes.
//! 2. **Address errors.** A word address must be even, a longword address a
//!    multiple of four, a quadword address a multiple of eight. In user mode
//!    an address from `0x80000000` up is an error, except the store queue
//!    area `0xE0000000–0xE3FFFFFF`, which `MMUCR.SQMD` controls and
//!    [`Bus`] checks. The cache block instructions report the
//!    write code (**medium**: \[4] lists the exceptions but not the codes).
//! 3. **Same register twice.** `MOV Rm,@-Rn` with m = n stores the value from
//!    before the decrement. `MOV @Rm+,Rn` with m = n keeps the loaded value
//!    and drops the increment.
//! 4. **MAC.L and MAC.W** read @Rn first, then @Rm. With m = n they read two
//!    consecutive operands and the register advances twice.
//! 5. **MAC saturation (SR.S set).** MAC.W accumulates in MACL alone, clamps
//!    to 32 bits and leaves MACH. MAC.L clamps to 48 bits. The operation
//!    listing and the text of \[4] differ on MACH in both cases: U-5206.
//! 6. **LDC.L @Rm+,SR** increments the Rm the address came from, before the
//!    new SR swaps the register banks (**medium**: the listing writes SR
//!    first and does not discuss banks).
//! 7. **TAS.B** reads, sets T from the old byte, and writes it back with bit
//!    7 set. It also purges the cache block; with no cache model there is
//!    nothing to purge.
//! 8. **MOVCA.L** is a longword store. The other bytes of the block it may
//!    allocate are undefined, so memory keeping them is allowed.
//! 9. **PREF** has no alignment rule. A fault can come only from [`Bus`].
//! 10. **FMOV with FPSCR.SZ set** moves two longwords; the lower address
//!     holds the even register. An odd register number selects XD. With
//!     FPSCR.PR also set the manual reserves the combination (U-5202).
//!
//! # Known unknowns
//!
//! - U-5206 for MACH after a saturated accumulate.
//!
//! # References
//!
//! See the crate root header: \[1], \[2] exception chapter (address errors),
//! \[4].
#![allow(
    clippy::cast_possible_truncation,
    clippy::cast_possible_wrap,
    clippy::cast_sign_loss,
    clippy::cast_lossless
)]
use crate::bus::{Bus, CacheOp, Fault};
use crate::decode::{self, Op};
use crate::exception::Exception;
use crate::regs::{Registers, fpscr, sr};
use top_sh_int as sh;

/// First address user mode cannot reach.
const PRIVILEGED_START: u32 = 0x8000_0000;

/// True when user mode may not use `address` (quirk 2).
const fn blocked_for_user(address: u32) -> bool {
    address >= PRIVILEGED_START && address >> 26 != 0xE000_0000 >> 26
}

/// The bus with the address checks of quirk 2 in front.
struct Checked<'a, B: Bus + ?Sized> {
    bus: &'a mut B,
    user: bool,
}

impl<B: Bus + ?Sized> Checked<'_, B> {
    fn check(&self, address: u32, size: u32, exception: Exception) -> Result<(), Fault> {
        if address & (size - 1) != 0 || (self.user && blocked_for_user(address)) {
            return Err(Fault { exception, address });
        }
        Ok(())
    }
    fn readable(&self, address: u32, size: u32) -> Result<(), Fault> {
        self.check(address, size, Exception::DataAddressErrorRead)
    }
    fn writable(&self, address: u32, size: u32) -> Result<(), Fault> {
        self.check(address, size, Exception::DataAddressErrorWrite)
    }
    fn read8(&mut self, address: u32) -> Result<u8, Fault> {
        self.readable(address, 1)?;
        self.bus.read8(address)
    }
    fn read16(&mut self, address: u32) -> Result<u16, Fault> {
        self.readable(address, 2)?;
        self.bus.read16(address)
    }
    fn read32(&mut self, address: u32) -> Result<u32, Fault> {
        self.readable(address, 4)?;
        self.bus.read32(address)
    }
    fn read64(&mut self, address: u32) -> Result<u64, Fault> {
        self.readable(address, 8)?;
        self.bus.read64(address)
    }
    fn write8(&mut self, address: u32, value: u32) -> Result<(), Fault> {
        self.writable(address, 1)?;
        self.bus.write8(address, value as u8)
    }
    fn write16(&mut self, address: u32, value: u32) -> Result<(), Fault> {
        self.writable(address, 2)?;
        self.bus.write16(address, value as u16)
    }
    fn write32(&mut self, address: u32, value: u32) -> Result<(), Fault> {
        self.writable(address, 4)?;
        self.bus.write32(address, value)
    }
    fn write64(&mut self, address: u32, value: u64) -> Result<(), Fault> {
        self.writable(address, 8)?;
        self.bus.write64(address, value)
    }
    fn signed8(&mut self, address: u32) -> Result<u32, Fault> {
        Ok(sh::exts_b(u32::from(self.read8(address)?)))
    }
    fn signed16(&mut self, address: u32) -> Result<u32, Fault> {
        Ok(sh::exts_w(u32::from(self.read16(address)?)))
    }
}

/// Adds a MAC.L product to MACH:MACL (quirk 5).
fn accumulate_long(regs: &mut Registers, left: u32, right: u32) {
    if regs.sr & sr::S == 0 {
        (regs.mach, regs.macl) = sh::mac_l_unsat(regs.mach, regs.macl, left, right);
        return;
    }
    // Kept separate from top-sh7604: SH-4 sign-extends the low 48 bits of
    // MACH:MACL before saturating (U-5206).
    let product = i64::from(left as i32) * i64::from(right as i32);
    let old = ((u64::from(regs.mach) << 32) | u64::from(regs.macl)) as i64;
    let old = (old << 16) >> 16;
    let sum = old.saturating_add(product).clamp(-(1 << 47), (1 << 47) - 1);
    regs.mach = (sum >> 32) as u32;
    regs.macl = sum as u32;
}

/// Adds a MAC.W product to MACH:MACL, or to MACL with saturation (quirk 5).
fn accumulate_word(regs: &mut Registers, left: u32, right: u32) {
    if regs.sr & sr::S != 0 {
        // U-5206: SH-4 leaves MACH unchanged on saturated MAC.W overflow.
        let (macl, _overflow) = sh::mac_w_sat(regs.macl, left, right);
        regs.macl = macl;
        return;
    }
    (regs.mach, regs.macl) = sh::mac_w_unsat(regs.mach, regs.macl, left, right);
}

/// The FMOV pair register a four-bit field names with FPSCR.SZ set.
fn pair(regs: &Registers, field: usize) -> u64 {
    if field & 1 == 0 {
        regs.dr(field >> 1)
    } else {
        regs.xd(field >> 1)
    }
}

fn set_pair(regs: &mut Registers, field: usize, bits: u64) {
    if field & 1 == 0 {
        regs.set_dr(field >> 1, bits);
    } else {
        regs.set_xd(field >> 1, bits);
    }
}

/// Runs one instruction with a data address, at address `pc`. Returns
/// `Ok(false)`, with nothing changed, when `op` is not such an instruction.
///
/// # Errors
///
/// The fault of the access that did not complete; no register has changed.
#[allow(clippy::too_many_lines)]
pub fn execute_memory<B: Bus + ?Sized>(
    regs: &mut Registers,
    bus: &mut B,
    op: Op,
    word: u16,
    pc: u32,
) -> Result<bool, Fault> {
    let n = decode::n(word);
    let m = decode::m(word);
    let (rn, rm, r0) = (regs.r[n], regs.r[m], regs.r[0]);
    let gbr = regs.gbr;
    let user = !regs.privileged();
    let double = regs.fpscr & fpscr::SZ != 0;
    let mut mem = Checked { bus, user };
    match op {
        // PC-relative loads.
        Op::MovPcW => regs.r[n] = mem.signed16(decode::pc_relative_word(pc, word))?,
        Op::MovPcL => regs.r[n] = mem.read32(decode::pc_relative_long(pc, word))?,
        // Register indirect.
        Op::StoreB => mem.write8(rn, rm)?,
        Op::StoreW => mem.write16(rn, rm)?,
        Op::StoreL => mem.write32(rn, rm)?,
        Op::LoadB => regs.r[n] = mem.signed8(rm)?,
        Op::LoadW => regs.r[n] = mem.signed16(rm)?,
        Op::LoadL => regs.r[n] = mem.read32(rm)?,
        Op::PushB => {
            let address = rn.wrapping_sub(1);
            mem.write8(address, rm)?;
            regs.r[n] = address;
        }
        Op::PushW => {
            let address = rn.wrapping_sub(2);
            mem.write16(address, rm)?;
            regs.r[n] = address;
        }
        Op::PushL => push(rm, regs, &mut mem, n)?,
        // The loaded value is written last, so it wins when m = n.
        Op::PopB => {
            let value = mem.signed8(rm)?;
            regs.r[m] = rm.wrapping_add(1);
            regs.r[n] = value;
        }
        Op::PopW => {
            let value = mem.signed16(rm)?;
            regs.r[m] = rm.wrapping_add(2);
            regs.r[n] = value;
        }
        Op::PopL => {
            let value = mem.read32(rm)?;
            regs.r[m] = rm.wrapping_add(4);
            regs.r[n] = value;
        }
        // Displacement. The byte and word forms move R0 and name the base
        // register in the m field.
        Op::StoreDispB => mem.write8(rm.wrapping_add(decode::disp4(word)), r0)?,
        Op::StoreDispW => mem.write16(rm.wrapping_add(decode::disp4(word) << 1), r0)?,
        Op::StoreDispL => mem.write32(rn.wrapping_add(decode::disp4(word) << 2), rm)?,
        Op::LoadDispB => regs.r[0] = mem.signed8(rm.wrapping_add(decode::disp4(word)))?,
        Op::LoadDispW => regs.r[0] = mem.signed16(rm.wrapping_add(decode::disp4(word) << 1))?,
        Op::LoadDispL => regs.r[n] = mem.read32(rm.wrapping_add(decode::disp4(word) << 2))?,
        // Indexed by R0.
        Op::StoreIndexB => mem.write8(rn.wrapping_add(r0), rm)?,
        Op::StoreIndexW => mem.write16(rn.wrapping_add(r0), rm)?,
        Op::StoreIndexL => mem.write32(rn.wrapping_add(r0), rm)?,
        Op::LoadIndexB => regs.r[n] = mem.signed8(rm.wrapping_add(r0))?,
        Op::LoadIndexW => regs.r[n] = mem.signed16(rm.wrapping_add(r0))?,
        Op::LoadIndexL => regs.r[n] = mem.read32(rm.wrapping_add(r0))?,
        // GBR relative.
        Op::StoreGbrB => mem.write8(gbr.wrapping_add(decode::imm8(word)), r0)?,
        Op::StoreGbrW => mem.write16(gbr.wrapping_add(decode::imm8(word) << 1), r0)?,
        Op::StoreGbrL => mem.write32(gbr.wrapping_add(decode::imm8(word) << 2), r0)?,
        Op::LoadGbrB => regs.r[0] = mem.signed8(gbr.wrapping_add(decode::imm8(word)))?,
        Op::LoadGbrW => regs.r[0] = mem.signed16(gbr.wrapping_add(decode::imm8(word) << 1))?,
        Op::LoadGbrL => regs.r[0] = mem.read32(gbr.wrapping_add(decode::imm8(word) << 2))?,
        // Cache and store queue.
        Op::MovcaL => mem.write32(rn, r0)?,
        Op::Pref => mem.bus.prefetch(rn)?,
        Op::Ocbi | Op::Ocbp | Op::Ocbwb => {
            mem.writable(rn, 1)?;
            let kind = match op {
                Op::Ocbi => CacheOp::Invalidate,
                Op::Ocbp => CacheOp::Purge,
                _ => CacheOp::WriteBack,
            };
            mem.bus.cache_block(kind, rn)?;
        }
        // Read-modify-write.
        Op::AndByte | Op::OrByte | Op::XorByte => {
            let address = gbr.wrapping_add(r0);
            let old = u32::from(mem.read8(address)?);
            let mask = decode::imm8(word);
            let new = match op {
                Op::AndByte => old & mask,
                Op::OrByte => old | mask,
                _ => old ^ mask,
            };
            mem.write8(address, new)?;
        }
        Op::TstByte => {
            let value = u32::from(mem.read8(gbr.wrapping_add(r0))?);
            set_t(regs, sh::tst(value, decode::imm8(word)));
        }
        Op::TasB => {
            let value = mem.read8(rn)?;
            let (written, zero) = sh::tas_byte(value);
            mem.write8(rn, u32::from(written))?;
            set_t(regs, zero);
        }
        // Multiply and accumulate.
        Op::MacL => {
            let left = mem.read32(rn)?;
            let second = if m == n { rn.wrapping_add(4) } else { rm };
            let right = mem.read32(second)?;
            regs.r[n] = regs.r[n].wrapping_add(4);
            regs.r[m] = regs.r[m].wrapping_add(4);
            accumulate_long(regs, left, right);
        }
        Op::MacW => {
            let left = u32::from(mem.read16(rn)?);
            let second = if m == n { rn.wrapping_add(2) } else { rm };
            let right = u32::from(mem.read16(second)?);
            regs.r[n] = regs.r[n].wrapping_add(2);
            regs.r[m] = regs.r[m].wrapping_add(2);
            accumulate_word(regs, left, right);
        }
        // Control and system registers. The register field is bits 11:8.
        Op::LdcLSr => {
            let value = pop(regs, &mut mem, n)?;
            regs.set_sr(value);
        }
        Op::LdcLGbr => regs.gbr = pop(regs, &mut mem, n)?,
        Op::LdcLVbr => regs.vbr = pop(regs, &mut mem, n)?,
        Op::LdcLSsr => regs.ssr = pop(regs, &mut mem, n)?,
        Op::LdcLSpc => regs.spc = pop(regs, &mut mem, n)?,
        Op::LdcLDbr => regs.dbr = pop(regs, &mut mem, n)?,
        Op::LdcLBank => {
            let value = pop(regs, &mut mem, n)?;
            regs.r_bank[decode::bank(word)] = value;
        }
        Op::LdsLMach => regs.mach = pop(regs, &mut mem, n)?,
        Op::LdsLMacl => regs.macl = pop(regs, &mut mem, n)?,
        Op::LdsLPr => regs.pr = pop(regs, &mut mem, n)?,
        Op::LdsLFpscr => {
            let value = pop(regs, &mut mem, n)?;
            regs.set_fpscr(value);
        }
        Op::LdsLFpul => regs.fpul = pop(regs, &mut mem, n)?,
        Op::StcLSr => push(regs.sr, regs, &mut mem, n)?,
        Op::StcLGbr => push(gbr, regs, &mut mem, n)?,
        Op::StcLVbr => push(regs.vbr, regs, &mut mem, n)?,
        Op::StcLSsr => push(regs.ssr, regs, &mut mem, n)?,
        Op::StcLSpc => push(regs.spc, regs, &mut mem, n)?,
        Op::StcLSgr => push(regs.sgr, regs, &mut mem, n)?,
        Op::StcLDbr => push(regs.dbr, regs, &mut mem, n)?,
        Op::StcLBank => push(regs.r_bank[decode::bank(word)], regs, &mut mem, n)?,
        Op::StsLMach => push(regs.mach, regs, &mut mem, n)?,
        Op::StsLMacl => push(regs.macl, regs, &mut mem, n)?,
        Op::StsLPr => push(regs.pr, regs, &mut mem, n)?,
        Op::StsLFpscr => push(regs.fpscr, regs, &mut mem, n)?,
        Op::StsLFpul => push(regs.fpul, regs, &mut mem, n)?,
        // FPU transfers.
        Op::FmovLoad => load_fpu(regs, &mut mem, n, rm, double)?,
        Op::FmovLoadIndex => load_fpu(regs, &mut mem, n, rm.wrapping_add(r0), double)?,
        Op::FmovPop => {
            load_fpu(regs, &mut mem, n, rm, double)?;
            regs.r[m] = rm.wrapping_add(if double { 8 } else { 4 });
        }
        Op::FmovStore => store_fpu(regs, &mut mem, m, rn, double)?,
        Op::FmovStoreIndex => store_fpu(regs, &mut mem, m, rn.wrapping_add(r0), double)?,
        Op::FmovPush => {
            let address = rn.wrapping_sub(if double { 8 } else { 4 });
            store_fpu(regs, &mut mem, m, address, double)?;
            regs.r[n] = address;
        }
        _ => return Ok(false),
    }
    Ok(true)
}

fn set_t(regs: &mut Registers, value: bool) {
    regs.sr = (regs.sr & !sr::T) | u32::from(value);
}

/// Reads the longword at @Rn+ and advances the register.
fn pop<B: Bus + ?Sized>(
    regs: &mut Registers,
    mem: &mut Checked<'_, B>,
    n: usize,
) -> Result<u32, Fault> {
    let value = mem.read32(regs.r[n])?;
    regs.r[n] = regs.r[n].wrapping_add(4);
    Ok(value)
}

/// Writes `value` at @-Rn and moves the register.
fn push<B: Bus + ?Sized>(
    value: u32,
    regs: &mut Registers,
    mem: &mut Checked<'_, B>,
    n: usize,
) -> Result<(), Fault> {
    let address = regs.r[n].wrapping_sub(4);
    mem.write32(address, value)?;
    regs.r[n] = address;
    Ok(())
}

fn load_fpu<B: Bus + ?Sized>(
    regs: &mut Registers,
    mem: &mut Checked<'_, B>,
    field: usize,
    address: u32,
    double: bool,
) -> Result<(), Fault> {
    if double {
        let bits = mem.read64(address)?;
        set_pair(regs, field, bits);
    } else {
        regs.fr[field] = mem.read32(address)?;
    }
    Ok(())
}

fn store_fpu<B: Bus + ?Sized>(
    regs: &Registers,
    mem: &mut Checked<'_, B>,
    field: usize,
    address: u32,
    double: bool,
) -> Result<(), Fault> {
    if double {
        mem.write64(address, pair(regs, field))
    } else {
        mem.write32(address, regs.fr[field])
    }
}
