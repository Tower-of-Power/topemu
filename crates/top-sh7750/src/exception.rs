// SPDX-License-Identifier: MPL-2.0
//! SH-4 exception model: vectors, cause codes, priorities and the register
//! effects of exception entry.
//!
//! # Overview
//!
//! **Official · \[1] exception handling chapter, \[2] exception and INTC
//! chapters; high unless stated.** There is no vector table. An accepted
//! event jumps to one of four fixed places and the handler reads a cause
//! code:
//!
//! | Class | Target | Cause register |
//! |---|---|---|
//! | Reset (power-on, manual, H-UDI, TLB multiple hit) | `0xA0000000` | EXPEVT |
//! | TLB miss (instruction or data) | VBR + `0x400` | EXPEVT |
//! | Other general exceptions | VBR + `0x100` | EXPEVT |
//! | Interrupts | VBR + `0x600` | INTEVT |
//!
//! A user break with `BRCR.UBDE` set goes to DBR instead of VBR + `0x100`
//! (\[2] §20.4; [`crate::ubc`]).
//!
//! # Register map
//!
//! EXPEVT (`FF000024`), INTEVT (`FF000028`) and TRA (`FF000020`) are in the
//! CCN block of [`crate::peripherals`]. Codes are multiples of `0x20`:
//!
//! | Code | Event | Priority (level-order) | Saved PC |
//! |---|---|---|---|
//! | 000 | power-on reset, H-UDI reset | 1-1 | — |
//! | 020 | manual reset | 1-2 | — |
//! | 140 | instruction / data TLB multiple hit | 1-3 / 1-4 | — |
//! | 1E0 | user break before instruction | 2-0 | this instruction |
//! | 0E0 | instruction address error | 2-1 | this instruction |
//! | 040 | instruction TLB miss | 2-2 | this instruction |
//! | 0A0 | instruction TLB protection violation | 2-3 | this instruction |
//! | 180 | general illegal instruction | 2-4 | this instruction |
//! | 1A0 | slot illegal instruction | 2-4 | the delayed branch |
//! | 800 | general FPU disable | 2-4 | this instruction |
//! | 820 | slot FPU disable | 2-4 | the delayed branch |
//! | 0E0 / 100 | data address error, read / write | 2-5 | this instruction |
//! | 040 / 060 | data TLB miss, read / write | 2-6 | this instruction |
//! | 0A0 / 0C0 | data TLB protection violation, read / write | 2-7 | this instruction |
//! | 120 | FPU exception | 2-8 | this instruction |
//! | 080 | initial page write | 2-9 | this instruction |
//! | 160 | unconditional trap (TRAPA) | 2-4 | next instruction |
//! | 1E0 | user break after instruction | 2-10 | next instruction |
//! | 1C0 | NMI | 3 | next instruction |
//! | 200–3C0 | IRL interrupts, encoded level 0 (priority 15) to 14 (priority 1) | 4 | next instruction |
//! | 400 420 440 460 | TMU: TUNI0, TUNI1, TUNI2, TICPI2 | 4 | next instruction |
//! | 480 4A0 4C0 | RTC: ATI, PRI, CUI | 4 | next instruction |
//! | 4E0 500 520 540 | SCI: ERI, RXI, TXI, TEI | 4 | next instruction |
//! | 560 | WDT: ITI | 4 | next instruction |
//! | 580 5A0 | REF: RCMI, ROVI | 4 | next instruction |
//! | 600 | H-UDI | 4 | next instruction |
//! | 620 | GPIO | 4 | next instruction |
//! | 640 660 680 6A0 6C0 | DMAC: DMTE0–DMTE3, DMAE | 4 | next instruction |
//! | 700 720 740 760 | SCIF: ERI, RXI, BRI, TXI | 4 | next instruction |
//!
//! For simultaneous requests the lowest level wins, then the lowest
//! order. General exceptions from different instructions follow program
//! order. The five events at 2-4 are mutually exclusive at decode
//! (official, \[2] §5.5.2 pp156–157).
//!
//! # Behaviour and quirks
//!
//! 1. **Entry.** SSR ← SR, SPC ← the saved PC of the table, SGR ← R15, the
//!    code goes to EXPEVT or INTEVT, then SR.MD, SR.RB and SR.BL are set and
//!    execution continues at the target. Nothing is written to memory.
//!    SR.IMASK and SR.FD keep their values. RTE restores SR from SSR and PC
//!    from SPC after its delay slot.
//! 2. **Resets.** SR becomes `0x700000F0`, VBR zero, PC `0xA0000000`; SSR, SPC
//!    and SGR are not written.
//! 3. **Delay slots.** A re-execution type exception raised by the slot
//!    instruction saves the address of the delayed branch, so the branch runs
//!    again after RTE. The slot variants of illegal instruction and FPU
//!    disable have their own codes.
//! 4. **TRAPA.** TRA ← imm8 × 4; code 160; saved PC is the next instruction.
//! 5. **BL = 1.** Interrupts are held pending while BL is set; NMI is held
//!    too unless `ICR.NMIB` selects otherwise. A sleeping core ignores BL
//!    for both (**Official · \[5] §6.6.1; high**). A general exception raised
//!    while BL is set does not enter its handler: the processor goes to the
//!    reset target. What EXPEVT and the other registers hold afterwards is
//!    U-5200; [`enter`] reports the case as [`Outcome::BlockedReset`] and
//!    leaves the registers untouched so the caller cannot pick a guess
//!    silently.
//! 6. **Interrupt acceptance.** A maskable request is accepted between
//!    instructions when its priority level is greater than SR.IMASK and BL is
//!    clear. IRL requests use the encoded pin value: value v (0–14) is
//!    priority 15 − v with code `0x200 + 0x20·v`; v = 15 is no request. With
//!    `ICR.IRLM` set the four pins are independent requests instead (**\[2]
//!    INTC chapter; medium**, the board crate decides which mode the console
//!    uses). On-chip sources take their level from IPRA–IPRC; [`crate::intc`]
//!    has the order among equal levels, which is not the order of the codes.
//! 7. **Interrupt points.** Interrupts are not accepted between a delayed
//!    branch and its slot (**high**). Whether any instruction defers
//!    acceptance to the following boundary, as LDC/STC do on the SH-2, is not
//!    stated in the same form for the SH-4 (**low**): treat as not deferred
//!    until a test says otherwise.
//!
//! # Known unknowns
//!
//! - U-5200 — register state after an exception with BL = 1.
//! - Acceptance latency in cycles for each interrupt source (\[2] gives
//!   response-time formulas; not transcribed).
//!
//! # References
//!
//! See `docs/research/dc/sh4-exceptions.tsv` for the individual sources
//! and tie order (official, \[2] R01UH0456EJ0702, table 5.2 pp152–154
//! and table 19.5 pp833–835).
//!
//! See the crate root header: \[1] SH-4 Software Manual, exception handling
//! chapter (exception types and priorities table, exception flow,
//! individual exception descriptions); \[2] SH7750 Series Hardware Manual,
//! exception chapter and INTC chapter (interrupt exception codes and
//! priority table, ICR, IPRA–IPRC).
use crate::regs::{RESET_PC, Registers, sr};

/// Offset of the general exception handler from VBR.
pub const GENERAL_OFFSET: u32 = 0x100;
/// Offset of the TLB miss handler from VBR.
pub const TLB_MISS_OFFSET: u32 = 0x400;
/// Offset of the interrupt handler from VBR.
pub const INTERRUPT_OFFSET: u32 = 0x600;

/// Where an accepted event continues.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Vector {
    Reset,
    General,
    TlbMiss,
    Interrupt,
}

impl Vector {
    /// Handler address for the current VBR.
    #[must_use]
    pub const fn address(self, vbr: u32) -> u32 {
        match self {
            Self::Reset => RESET_PC,
            Self::General => vbr.wrapping_add(GENERAL_OFFSET),
            Self::TlbMiss => vbr.wrapping_add(TLB_MISS_OFFSET),
            Self::Interrupt => vbr.wrapping_add(INTERRUPT_OFFSET),
        }
    }
}

/// Resets and general exceptions (cause in EXPEVT).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(u8)]
pub enum Exception {
    PowerOnReset,
    ManualReset,
    HudiReset,
    InstructionTlbMultipleHit,
    DataTlbMultipleHit,
    UserBreakBefore,
    InstructionAddressError,
    InstructionTlbMiss,
    InstructionTlbProtection,
    IllegalInstruction,
    SlotIllegalInstruction,
    FpuDisable,
    SlotFpuDisable,
    DataAddressErrorRead,
    DataAddressErrorWrite,
    DataTlbMissRead,
    DataTlbMissWrite,
    DataTlbProtectionRead,
    DataTlbProtectionWrite,
    FpuException,
    InitialPageWrite,
    Trapa,
    UserBreakAfter,
}

impl Exception {
    /// The EXPEVT code.
    #[must_use]
    pub const fn code(self) -> u32 {
        match self {
            Self::PowerOnReset | Self::HudiReset => 0x000,
            Self::ManualReset => 0x020,
            Self::InstructionTlbMiss | Self::DataTlbMissRead => 0x040,
            Self::DataTlbMissWrite => 0x060,
            Self::InitialPageWrite => 0x080,
            Self::InstructionTlbProtection | Self::DataTlbProtectionRead => 0x0A0,
            Self::DataTlbProtectionWrite => 0x0C0,
            Self::InstructionAddressError | Self::DataAddressErrorRead => 0x0E0,
            Self::DataAddressErrorWrite => 0x100,
            Self::FpuException => 0x120,
            Self::InstructionTlbMultipleHit | Self::DataTlbMultipleHit => 0x140,
            Self::Trapa => 0x160,
            Self::IllegalInstruction => 0x180,
            Self::SlotIllegalInstruction => 0x1A0,
            Self::UserBreakBefore | Self::UserBreakAfter => 0x1E0,
            Self::FpuDisable => 0x800,
            Self::SlotFpuDisable => 0x820,
        }
    }

    /// Where the handler is.
    #[must_use]
    pub const fn vector(self) -> Vector {
        match self {
            Self::PowerOnReset
            | Self::ManualReset
            | Self::HudiReset
            | Self::InstructionTlbMultipleHit
            | Self::DataTlbMultipleHit => Vector::Reset,
            Self::InstructionTlbMiss | Self::DataTlbMissRead | Self::DataTlbMissWrite => {
                Vector::TlbMiss
            }
            _ => Vector::General,
        }
    }

    /// Priority as (level, order); a smaller pair wins.
    #[must_use]
    pub const fn priority(self) -> (u8, u8) {
        match self {
            Self::PowerOnReset | Self::HudiReset => (1, 1),
            Self::ManualReset => (1, 2),
            Self::InstructionTlbMultipleHit => (1, 3),
            Self::DataTlbMultipleHit => (1, 4),
            Self::UserBreakBefore => (2, 0),
            Self::InstructionAddressError => (2, 1),
            Self::InstructionTlbMiss => (2, 2),
            Self::InstructionTlbProtection => (2, 3),
            Self::IllegalInstruction
            | Self::SlotIllegalInstruction
            | Self::FpuDisable
            | Self::SlotFpuDisable
            | Self::Trapa => (2, 4),
            Self::DataAddressErrorRead | Self::DataAddressErrorWrite => (2, 5),
            Self::DataTlbMissRead | Self::DataTlbMissWrite => (2, 6),
            Self::DataTlbProtectionRead | Self::DataTlbProtectionWrite => (2, 7),
            Self::FpuException => (2, 8),
            Self::InitialPageWrite => (2, 9),
            Self::UserBreakAfter => (2, 10),
        }
    }

    /// True for the completion type: the saved PC is the next instruction.
    #[must_use]
    pub const fn completion(self) -> bool {
        matches!(self, Self::Trapa | Self::UserBreakAfter)
    }

    /// True for the events that reset the processor.
    #[must_use]
    pub const fn is_reset(self) -> bool {
        matches!(self.vector(), Vector::Reset)
    }
}

/// On-chip interrupt sources and NMI (cause in INTEVT).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(u8)]
pub enum Interrupt {
    Nmi,
    Tuni0,
    Tuni1,
    Tuni2,
    Ticpi2,
    RtcAti,
    RtcPri,
    RtcCui,
    SciEri,
    SciRxi,
    SciTxi,
    SciTei,
    WdtIti,
    RefRcmi,
    RefRovi,
    Hudi,
    Gpio,
    Dmte0,
    Dmte1,
    Dmte2,
    Dmte3,
    Dmae,
    ScifEri,
    ScifRxi,
    ScifBri,
    ScifTxi,
}

impl Interrupt {
    /// The INTEVT code.
    #[must_use]
    pub const fn code(self) -> u32 {
        match self {
            Self::Nmi => 0x1C0,
            Self::Tuni0 => 0x400,
            Self::Tuni1 => 0x420,
            Self::Tuni2 => 0x440,
            Self::Ticpi2 => 0x460,
            Self::RtcAti => 0x480,
            Self::RtcPri => 0x4A0,
            Self::RtcCui => 0x4C0,
            Self::SciEri => 0x4E0,
            Self::SciRxi => 0x500,
            Self::SciTxi => 0x520,
            Self::SciTei => 0x540,
            Self::WdtIti => 0x560,
            Self::RefRcmi => 0x580,
            Self::RefRovi => 0x5A0,
            Self::Hudi => 0x600,
            Self::Gpio => 0x620,
            Self::Dmte0 => 0x640,
            Self::Dmte1 => 0x660,
            Self::Dmte2 => 0x680,
            Self::Dmte3 => 0x6A0,
            Self::Dmae => 0x6C0,
            Self::ScifEri => 0x700,
            Self::ScifRxi => 0x720,
            Self::ScifBri => 0x740,
            Self::ScifTxi => 0x760,
        }
    }
}

/// INTEVT code of an encoded IRL request; `encoded` is the pin value 0–14.
/// The value 15 means no request and has no code.
#[must_use]
pub const fn irl_code(encoded: u32) -> Option<u32> {
    if encoded < 15 {
        Some(0x200 + 0x20 * encoded)
    } else {
        None
    }
}

/// Priority level (1–15) of an encoded IRL request, or 0 for no request.
#[must_use]
pub const fn irl_level(encoded: u32) -> u32 {
    15 - (encoded & 15)
}

/// True when a maskable request of `level` is accepted for this SR value.
#[must_use]
pub const fn accepts(sr_value: u32, level: u32) -> bool {
    sr_value & sr::BL == 0 && level > (sr_value & sr::IMASK) >> sr::IMASK_SHIFT
}

/// TRA value for a TRAPA immediate.
#[must_use]
pub const fn tra(imm8: u32) -> u32 {
    (imm8 & 0xFF) << 2
}

/// Result of [`enter`] and [`enter_interrupt`].
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Outcome {
    /// Entered: the caller writes `code` to EXPEVT (or INTEVT for an
    /// interrupt) and continues at `Registers::pc`.
    Entered { code: u32 },
    /// A general exception was raised with SR.BL set. Registers are
    /// untouched; the reset-like sequence is U-5200.
    BlockedReset { code: u32 },
}

/// Applies the register effects of a reset or general exception.
///
/// `pc` is the address of the instruction that raised it (or the next
/// instruction for the completion type); `branch_pc` is the address of the
/// delayed branch when the instruction sits in a delay slot.
pub fn enter(
    regs: &mut Registers,
    exception: Exception,
    pc: u32,
    branch_pc: Option<u32>,
) -> Outcome {
    let code = exception.code();
    if exception.is_reset() {
        regs.set_sr(sr::RESET);
        regs.vbr = 0;
        regs.pc = RESET_PC;
        return Outcome::Entered { code };
    }
    if regs.sr & sr::BL != 0 {
        return Outcome::BlockedReset { code };
    }
    let saved = match branch_pc {
        Some(branch) if !exception.completion() => branch,
        _ => pc,
    };
    save_and_block(regs, saved);
    regs.pc = exception.vector().address(regs.vbr);
    Outcome::Entered { code }
}

/// Applies the register effects of an accepted interrupt. `next_pc` is the
/// instruction that would have run next. The caller has already checked
/// acceptance; with SR.BL set this still reports [`Outcome::BlockedReset`]
/// so a wrong call is visible.
pub fn enter_interrupt(regs: &mut Registers, code: u32, next_pc: u32) -> Outcome {
    if regs.sr & sr::BL != 0 {
        return Outcome::BlockedReset { code };
    }
    accept_interrupt(regs, next_pc);
    Outcome::Entered { code }
}

/// The entry itself, whatever SR.BL says: a sleeping core accepts requests
/// with BL set, and so does `ICR.NMIB` for the NMI. The previous SSR, SPC and
/// SGR are lost then.
pub fn accept_interrupt(regs: &mut Registers, next_pc: u32) {
    save_and_block(regs, next_pc);
    regs.pc = Vector::Interrupt.address(regs.vbr);
}

fn save_and_block(regs: &mut Registers, saved_pc: u32) {
    regs.ssr = regs.sr;
    regs.spc = saved_pc;
    regs.sgr = regs.r[15];
    regs.set_sr(regs.sr | sr::MD | sr::RB | sr::BL);
}

/// RTE: restores SR from SSR and returns the PC to continue at (SPC). The
/// delay slot runs after this call and before the jump: it was fetched with
/// the old SR and executes with the restored one (\[4], RTE).
pub fn rte(regs: &mut Registers) -> u32 {
    regs.set_sr(regs.ssr);
    regs.spc
}
