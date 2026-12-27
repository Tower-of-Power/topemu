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
//! # Structured data tables
//!
//! [`EXCEPTION_TABLE`] holds all 23 resets and general exceptions in
//! monotonic `(level, order)` priority order; [`INTERRUPT_TABLE`] holds NMI
//! and all 25 on-chip interrupts in strict `(level, tie_rank)` order;
//! [`IRL_ENCODED_TABLE`] and [`IRL_SEPARATE_TABLE`] hold the external IRL pin
//! encodings for `ICR.IRLM = 0` and `ICR.IRLM = 1`. Together they match the
//! 68 rows of `docs/research/dc/sh4-exceptions.tsv`. Every accessor on
//! [`Exception`], [`Interrupt`], [`irl_code`] and [`irl_level`] reads from
//! these tables through compile-time checked indices.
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
use crate::Confidence;
use crate::regs::{RESET_PC, Registers, sr};

/// Offset of the general exception handler from VBR.
pub const GENERAL_OFFSET: u32 = 0x100;
/// Offset of the TLB miss handler from VBR.
pub const TLB_MISS_OFFSET: u32 = 0x400;
/// Offset of the interrupt handler from VBR.
pub const INTERRUPT_OFFSET: u32 = 0x600;

/// On-chip CCN register that receives an accepted event's cause code
/// (\[2] §5.4 table 5.2).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CauseRegister {
    /// `EXPEVT` (`0xFF00_0024`): resets and general exceptions.
    Expevt,
    /// `INTEVT` (`0xFF00_0028`): NMI and maskable interrupts.
    Intevt,
}

/// Saved-PC and architectural recovery semantics of an exception or interrupt
/// (\[1] §5.3, \[2] §5.4 table 5.2, official).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Semantics {
    /// Aborts execution and resets the processor to `0xA000_0000`; `SPC`, `SSR`
    /// and `SGR` are not written.
    Reset,
    /// Re-execution type: `SPC` saves the faulting instruction (or its delayed
    /// branch when in a delay slot) so `RTE` re-executes it.
    ReExecution,
    /// Completion type: `SPC` saves the next instruction after the completed
    /// instruction (`TRAPA`, post-instruction user break, or an interrupt
    /// boundary).
    Completion,
}

/// How `SR.BL`, `SR.IMASK` and `ICR.NMIB` govern acceptance of an event
/// (\[2] §5.5.3 p158, §§19.2–19.3 pp828–838, §20.4, official).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Maskability {
    /// Always accepted regardless of `SR.BL` and `SR.IMASK` (resets).
    Unmaskable,
    /// Not maskable: if raised while `SR.BL = 1`, the processor takes the
    /// manual-reset path instead of the general or TLB-miss handler (U-5200).
    ResetOnBl,
    /// Masked while `SR.BL = 1` (UBC match flags still latch; \[2] §20.4).
    MaskedByBl,
    /// Ignores `SR.IMASK`; held pending while `SR.BL = 1` unless `ICR.NMIB = 1`
    /// or the core is sleeping (NMI).
    BlUnlessNmib,
    /// Held pending while `SR.BL = 1` (unless sleeping) and masked unless its
    /// priority level strictly exceeds `SR.IMASK`.
    BlAndImask,
}

/// On-chip INTC priority register (`IPRA`–`IPRC`; \[2] §19.2.4).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(u8)]
pub enum IprRegister {
    Ipra = 0,
    Iprb = 1,
    Iprc = 2,
}

/// How an interrupt source's priority level (1–16) is determined
/// (\[2] §19.2.4 table 19.5).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum IrqPriority {
    /// Fixed level (16 for NMI; 1–15 for IRL).
    Fixed(u8),
    /// 4-bit field in `IPRA`, `IPRB` or `IPRC` at bit shift `0`, `4`, `8` or
    /// `12`. Resets to 0 (masked).
    Ipr { register: IprRegister, shift: u8 },
}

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

/// One row of the SH7750 reset and general exception priority table
/// (\[2] §5.4 table 5.2 pp152–154, official).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ExceptionEntry {
    /// Exception identity.
    pub exception: Exception,
    /// Cause register (`EXPEVT`).
    pub register: CauseRegister,
    /// 12-bit exception event code written to `EXPEVT`.
    pub code: u32,
    /// Handler target vector (`Reset`, `General`, or `TlbMiss`).
    pub vector: Vector,
    /// True when `BRCR.UBDE = 1` redirects the handler target to `DBR`
    /// instead of `VBR + 0x100` (user break before/after; \[2] §5.4 p154 note 1).
    pub dbr_redirect: bool,
    /// Priority level (1 = reset, 2 = general exception); smaller wins.
    pub level: u8,
    /// Priority sub-order within `level`; smaller wins.
    pub order: u8,
    /// Reset, re-execution, or completion semantics.
    pub semantics: Semantics,
    /// Masking and `SR.BL` interaction.
    pub maskability: Maskability,
    /// Manual table citation.
    pub source: &'static str,
    /// Evidence confidence level.
    pub confidence: Confidence,
}

const fn reset_entry(exception: Exception, code: u32, order: u8) -> ExceptionEntry {
    ExceptionEntry {
        exception,
        register: CauseRegister::Expevt,
        code,
        vector: Vector::Reset,
        dbr_redirect: false,
        level: 1,
        order,
        semantics: Semantics::Reset,
        maskability: Maskability::Unmaskable,
        source: "H 5.2 p152",
        confidence: Confidence::Official,
    }
}

const fn general_entry(
    exception: Exception,
    code: u32,
    vector: Vector,
    order: u8,
    semantics: Semantics,
    maskability: Maskability,
    dbr_redirect: bool,
) -> ExceptionEntry {
    ExceptionEntry {
        exception,
        register: CauseRegister::Expevt,
        code,
        vector,
        dbr_redirect,
        level: 2,
        order,
        semantics,
        maskability,
        source: "H 5.2 p152",
        confidence: Confidence::Official,
    }
}

/// Authoritative SH7750 reset and general exception priority table, ordered
/// monotonically by `(level, order)` (\[2] §5.4 table 5.2 pp152–154, official).
pub const EXCEPTION_TABLE: &[ExceptionEntry] = &[
    reset_entry(Exception::PowerOnReset, 0x000, 1),
    reset_entry(Exception::HudiReset, 0x000, 1),
    reset_entry(Exception::ManualReset, 0x020, 2),
    reset_entry(Exception::InstructionTlbMultipleHit, 0x140, 3),
    reset_entry(Exception::DataTlbMultipleHit, 0x140, 4),
    general_entry(
        Exception::UserBreakBefore,
        0x1E0,
        Vector::General,
        0,
        Semantics::ReExecution,
        Maskability::MaskedByBl,
        true,
    ),
    general_entry(
        Exception::InstructionAddressError,
        0x0E0,
        Vector::General,
        1,
        Semantics::ReExecution,
        Maskability::ResetOnBl,
        false,
    ),
    general_entry(
        Exception::InstructionTlbMiss,
        0x040,
        Vector::TlbMiss,
        2,
        Semantics::ReExecution,
        Maskability::ResetOnBl,
        false,
    ),
    general_entry(
        Exception::InstructionTlbProtection,
        0x0A0,
        Vector::General,
        3,
        Semantics::ReExecution,
        Maskability::ResetOnBl,
        false,
    ),
    general_entry(
        Exception::IllegalInstruction,
        0x180,
        Vector::General,
        4,
        Semantics::ReExecution,
        Maskability::ResetOnBl,
        false,
    ),
    general_entry(
        Exception::SlotIllegalInstruction,
        0x1A0,
        Vector::General,
        4,
        Semantics::ReExecution,
        Maskability::ResetOnBl,
        false,
    ),
    general_entry(
        Exception::FpuDisable,
        0x800,
        Vector::General,
        4,
        Semantics::ReExecution,
        Maskability::ResetOnBl,
        false,
    ),
    general_entry(
        Exception::SlotFpuDisable,
        0x820,
        Vector::General,
        4,
        Semantics::ReExecution,
        Maskability::ResetOnBl,
        false,
    ),
    general_entry(
        Exception::Trapa,
        0x160,
        Vector::General,
        4,
        Semantics::Completion,
        Maskability::ResetOnBl,
        false,
    ),
    general_entry(
        Exception::DataAddressErrorRead,
        0x0E0,
        Vector::General,
        5,
        Semantics::ReExecution,
        Maskability::ResetOnBl,
        false,
    ),
    general_entry(
        Exception::DataAddressErrorWrite,
        0x100,
        Vector::General,
        5,
        Semantics::ReExecution,
        Maskability::ResetOnBl,
        false,
    ),
    general_entry(
        Exception::DataTlbMissRead,
        0x040,
        Vector::TlbMiss,
        6,
        Semantics::ReExecution,
        Maskability::ResetOnBl,
        false,
    ),
    general_entry(
        Exception::DataTlbMissWrite,
        0x060,
        Vector::TlbMiss,
        6,
        Semantics::ReExecution,
        Maskability::ResetOnBl,
        false,
    ),
    general_entry(
        Exception::DataTlbProtectionRead,
        0x0A0,
        Vector::General,
        7,
        Semantics::ReExecution,
        Maskability::ResetOnBl,
        false,
    ),
    general_entry(
        Exception::DataTlbProtectionWrite,
        0x0C0,
        Vector::General,
        7,
        Semantics::ReExecution,
        Maskability::ResetOnBl,
        false,
    ),
    general_entry(
        Exception::FpuException,
        0x120,
        Vector::General,
        8,
        Semantics::ReExecution,
        Maskability::ResetOnBl,
        false,
    ),
    general_entry(
        Exception::InitialPageWrite,
        0x080,
        Vector::General,
        9,
        Semantics::ReExecution,
        Maskability::ResetOnBl,
        false,
    ),
    general_entry(
        Exception::UserBreakAfter,
        0x1E0,
        Vector::General,
        10,
        Semantics::Completion,
        Maskability::MaskedByBl,
        true,
    ),
];

const EXCEPTION_COUNT: usize = Exception::UserBreakAfter as usize + 1;

const fn build_exception_index() -> [usize; EXCEPTION_COUNT] {
    let mut index = [0_usize; EXCEPTION_COUNT];
    let mut seen = [false; EXCEPTION_COUNT];
    assert!(
        EXCEPTION_TABLE.len() == EXCEPTION_COUNT,
        "EXCEPTION_TABLE must cover every Exception variant"
    );
    let mut i = 0;
    while i < EXCEPTION_TABLE.len() {
        let entry = &EXCEPTION_TABLE[i];
        let slot = entry.exception as usize;
        assert!(!seen[slot], "duplicate Exception in EXCEPTION_TABLE");
        assert!(
            entry.code.trailing_zeros() >= 5 && entry.code <= 0xFFE,
            "EXPEVT code must be a 12-bit multiple of 0x20"
        );
        if i > 0 {
            let prev = &EXCEPTION_TABLE[i - 1];
            assert!(
                prev.level < entry.level
                    || (prev.level == entry.level && prev.order <= entry.order),
                "EXCEPTION_TABLE must be sorted monotonically by (level, order)"
            );
        }
        seen[slot] = true;
        index[slot] = i;
        i += 1;
    }
    let mut k = 0;
    while k < EXCEPTION_COUNT {
        assert!(seen[k], "Exception variant missing from EXCEPTION_TABLE");
        k += 1;
    }
    index
}

const EXCEPTION_INDEX: [usize; EXCEPTION_COUNT] = build_exception_index();

impl Exception {
    /// Full table row for this exception in [`EXCEPTION_TABLE`].
    #[must_use]
    pub const fn info(self) -> &'static ExceptionEntry {
        &EXCEPTION_TABLE[EXCEPTION_INDEX[self as usize]]
    }

    /// The EXPEVT code.
    #[must_use]
    pub const fn code(self) -> u32 {
        self.info().code
    }

    /// Where the handler is.
    #[must_use]
    pub const fn vector(self) -> Vector {
        self.info().vector
    }

    /// Priority as `(level, order)`; a smaller pair wins.
    #[must_use]
    pub const fn priority(self) -> (u8, u8) {
        let entry = self.info();
        (entry.level, entry.order)
    }

    /// Saved-PC and recovery semantics (`Reset`, `ReExecution`, or `Completion`).
    #[must_use]
    pub const fn semantics(self) -> Semantics {
        self.info().semantics
    }

    /// Masking and `SR.BL` interaction.
    #[must_use]
    pub const fn maskability(self) -> Maskability {
        self.info().maskability
    }

    /// True for the completion type: the saved PC is the next instruction.
    #[must_use]
    pub const fn completion(self) -> bool {
        matches!(self.semantics(), Semantics::Completion)
    }

    /// True for the events that reset the processor.
    #[must_use]
    pub const fn is_reset(self) -> bool {
        matches!(self.semantics(), Semantics::Reset)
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

/// One row of the SH7750 NMI and on-chip interrupt priority table
/// (\[2] §5.4 table 5.2 pp153–154, §19.2.4 table 19.5 pp833–835).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct InterruptEntry {
    /// Interrupt source identity.
    pub interrupt: Interrupt,
    /// Cause register (`INTEVT`).
    pub register: CauseRegister,
    /// 12-bit interrupt event code written to `INTEVT`.
    pub code: u32,
    /// Handler target vector (`Vector::Interrupt`).
    pub vector: Vector,
    /// Exception priority level (3 = NMI, 4 = maskable interrupt).
    pub level: u8,
    /// Completion semantics (accepted between instructions).
    pub semantics: Semantics,
    /// Masking rule (`BlUnlessNmib` for NMI, `BlAndImask` for maskable sources).
    pub maskability: Maskability,
    /// Fixed level or IPR register field.
    pub irq_priority: IrqPriority,
    /// Relative tie-break rank when maskable sources share a priority level
    /// (smaller wins; `0` for NMI; \[2] table 19.5 order, locally numbered).
    pub tie_rank: u8,
    /// Manual citation.
    pub source: &'static str,
    /// Evidence confidence for the source and its priority register.
    pub confidence: Confidence,
    /// Evidence confidence for the local numeric `tie_rank` encoding.
    pub tie_confidence: Confidence,
}

const fn onchip_irq(
    interrupt: Interrupt,
    code: u32,
    register: IprRegister,
    shift: u8,
    tie_rank: u8,
    source: &'static str,
) -> InterruptEntry {
    InterruptEntry {
        interrupt,
        register: CauseRegister::Intevt,
        code,
        vector: Vector::Interrupt,
        level: 4,
        semantics: Semantics::Completion,
        maskability: Maskability::BlAndImask,
        irq_priority: IrqPriority::Ipr { register, shift },
        tie_rank,
        source,
        confidence: Confidence::Official,
        tie_confidence: Confidence::InferredHigh,
    }
}

/// Authoritative SH7750 NMI and on-chip interrupt priority table, ordered
/// strictly by `(level, tie_rank)` (\[2] table 5.2 pp153–154, table 19.5
/// pp833–835).
pub const INTERRUPT_TABLE: &[InterruptEntry] = &[
    InterruptEntry {
        interrupt: Interrupt::Nmi,
        register: CauseRegister::Intevt,
        code: 0x1C0,
        vector: Vector::Interrupt,
        level: 3,
        semantics: Semantics::Completion,
        maskability: Maskability::BlUnlessNmib,
        irq_priority: IrqPriority::Fixed(16),
        tie_rank: 0,
        source: "H 5.2 p153, 19.5 p833",
        confidence: Confidence::Official,
        tie_confidence: Confidence::Official,
    },
    onchip_irq(
        Interrupt::Hudi,
        0x600,
        IprRegister::Iprc,
        0,
        20,
        "H 5.2 p153, 19.5 p833",
    ),
    onchip_irq(
        Interrupt::Gpio,
        0x620,
        IprRegister::Iprc,
        12,
        30,
        "H 5.2 p153, 19.5 p833",
    ),
    onchip_irq(
        Interrupt::Dmte0,
        0x640,
        IprRegister::Iprc,
        8,
        40,
        "H 5.2 p154, 19.5 p833",
    ),
    onchip_irq(
        Interrupt::Dmte1,
        0x660,
        IprRegister::Iprc,
        8,
        41,
        "H 5.2 p154, 19.5 p833",
    ),
    onchip_irq(
        Interrupt::Dmte2,
        0x680,
        IprRegister::Iprc,
        8,
        42,
        "H 5.2 p154, 19.5 p833",
    ),
    onchip_irq(
        Interrupt::Dmte3,
        0x6A0,
        IprRegister::Iprc,
        8,
        43,
        "H 5.2 p154, 19.5 p833",
    ),
    onchip_irq(
        Interrupt::Dmae,
        0x6C0,
        IprRegister::Iprc,
        8,
        44,
        "H 5.2 p154, 19.5 p833",
    ),
    onchip_irq(
        Interrupt::Tuni0,
        0x400,
        IprRegister::Ipra,
        12,
        50,
        "H 5.2 p153, 19.5 p834",
    ),
    onchip_irq(
        Interrupt::Tuni1,
        0x420,
        IprRegister::Ipra,
        8,
        60,
        "H 5.2 p153, 19.5 p834",
    ),
    onchip_irq(
        Interrupt::Tuni2,
        0x440,
        IprRegister::Ipra,
        4,
        70,
        "H 5.2 p153, 19.5 p834",
    ),
    onchip_irq(
        Interrupt::Ticpi2,
        0x460,
        IprRegister::Ipra,
        4,
        71,
        "H 5.2 p153, 19.5 p834",
    ),
    onchip_irq(
        Interrupt::RtcAti,
        0x480,
        IprRegister::Ipra,
        0,
        80,
        "H 5.2 p153, 19.5 p834",
    ),
    onchip_irq(
        Interrupt::RtcPri,
        0x4A0,
        IprRegister::Ipra,
        0,
        81,
        "H 5.2 p153, 19.5 p834",
    ),
    onchip_irq(
        Interrupt::RtcCui,
        0x4C0,
        IprRegister::Ipra,
        0,
        82,
        "H 5.2 p153, 19.5 p834",
    ),
    onchip_irq(
        Interrupt::SciEri,
        0x4E0,
        IprRegister::Iprb,
        4,
        90,
        "H 5.2 p153, 19.5 p834",
    ),
    onchip_irq(
        Interrupt::SciRxi,
        0x500,
        IprRegister::Iprb,
        4,
        91,
        "H 5.2 p153, 19.5 p834",
    ),
    onchip_irq(
        Interrupt::SciTxi,
        0x520,
        IprRegister::Iprb,
        4,
        92,
        "H 5.2 p153, 19.5 p834",
    ),
    onchip_irq(
        Interrupt::SciTei,
        0x540,
        IprRegister::Iprb,
        4,
        93,
        "H 5.2 p153, 19.5 p834",
    ),
    onchip_irq(
        Interrupt::ScifEri,
        0x700,
        IprRegister::Iprc,
        4,
        100,
        "H 5.2 p154, 19.5 p834",
    ),
    onchip_irq(
        Interrupt::ScifRxi,
        0x720,
        IprRegister::Iprc,
        4,
        101,
        "H 5.2 p154, 19.5 p834",
    ),
    onchip_irq(
        Interrupt::ScifBri,
        0x740,
        IprRegister::Iprc,
        4,
        102,
        "H 5.2 p154, 19.5 p834",
    ),
    onchip_irq(
        Interrupt::ScifTxi,
        0x760,
        IprRegister::Iprc,
        4,
        103,
        "H 5.2 p154, 19.5 p834",
    ),
    onchip_irq(
        Interrupt::WdtIti,
        0x560,
        IprRegister::Iprb,
        12,
        110,
        "H 5.2 p153, 19.5 p834",
    ),
    onchip_irq(
        Interrupt::RefRcmi,
        0x580,
        IprRegister::Iprb,
        8,
        120,
        "H 5.2 p153, 19.5 p834",
    ),
    onchip_irq(
        Interrupt::RefRovi,
        0x5A0,
        IprRegister::Iprb,
        8,
        121,
        "H 5.2 p153, 19.5 p834",
    ),
];

const INTERRUPT_COUNT: usize = Interrupt::ScifTxi as usize + 1;

const fn build_interrupt_index() -> [usize; INTERRUPT_COUNT] {
    let mut index = [0_usize; INTERRUPT_COUNT];
    let mut seen = [false; INTERRUPT_COUNT];
    assert!(
        INTERRUPT_TABLE.len() == INTERRUPT_COUNT,
        "INTERRUPT_TABLE must cover every Interrupt variant"
    );
    let mut i = 0;
    while i < INTERRUPT_TABLE.len() {
        let entry = &INTERRUPT_TABLE[i];
        let slot = entry.interrupt as usize;
        assert!(!seen[slot], "duplicate Interrupt in INTERRUPT_TABLE");
        assert!(
            entry.code.trailing_zeros() >= 5 && entry.code <= 0xFFE,
            "INTEVT code must be a 12-bit multiple of 0x20"
        );
        if i > 0 {
            let prev = &INTERRUPT_TABLE[i - 1];
            assert!(
                prev.level < entry.level
                    || (prev.level == entry.level && prev.tie_rank < entry.tie_rank),
                "INTERRUPT_TABLE must be strictly ordered by (level, tie_rank)"
            );
        }
        let mut j = 0;
        while j < i {
            assert!(
                INTERRUPT_TABLE[j].code != entry.code,
                "duplicate INTEVT code in INTERRUPT_TABLE"
            );
            j += 1;
        }
        seen[slot] = true;
        index[slot] = i;
        i += 1;
    }
    let mut k = 0;
    while k < INTERRUPT_COUNT {
        assert!(seen[k], "Interrupt variant missing from INTERRUPT_TABLE");
        k += 1;
    }
    index
}

const INTERRUPT_INDEX: [usize; INTERRUPT_COUNT] = build_interrupt_index();

impl Interrupt {
    /// Full table row for this interrupt in [`INTERRUPT_TABLE`].
    #[must_use]
    pub const fn info(self) -> &'static InterruptEntry {
        &INTERRUPT_TABLE[INTERRUPT_INDEX[self as usize]]
    }

    /// The INTEVT code.
    #[must_use]
    pub const fn code(self) -> u32 {
        self.info().code
    }

    /// Exception priority level (`3` for NMI, `4` for maskable interrupts).
    #[must_use]
    pub const fn level(self) -> u8 {
        self.info().level
    }

    /// Relative tie-break rank when equal priority levels compete (smaller wins).
    #[must_use]
    pub const fn tie_rank(self) -> u8 {
        self.info().tie_rank
    }

    /// Fixed level or IPR register field controlling this source's priority.
    #[must_use]
    pub const fn irq_priority(self) -> IrqPriority {
        self.info().irq_priority
    }

    /// Masking rule for this interrupt source.
    #[must_use]
    pub const fn maskability(self) -> Maskability {
        self.info().maskability
    }
}

/// One row of the SH7750 external IRL interrupt table (`ICR.IRLM = 0` encoded
/// levels or `ICR.IRLM = 1` independent active-low pins; \[2] §19.2.2, table
/// 19.5 pp831–833).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct IrlEntry {
    /// Pin encoding `0..=14` (`ICR.IRLM = 0`) or pin number `0..=3` (`ICR.IRLM = 1`).
    pub index: u8,
    /// Cause register (`INTEVT`).
    pub register: CauseRegister,
    /// 12-bit `INTEVT` code.
    pub code: u32,
    /// Handler target vector (`Vector::Interrupt`).
    pub vector: Vector,
    /// Exception priority level (`4`).
    pub level: u8,
    /// Completion semantics.
    pub semantics: Semantics,
    /// Masking rule (`BlAndImask`).
    pub maskability: Maskability,
    /// Fixed priority level (`1..=15` encoded; `13, 10, 7, 4` independent).
    pub irq_priority: u8,
    /// Relative tie-break rank (`1`: IRL beats all on-chip sources at equal level).
    pub tie_rank: u8,
    /// Manual citation.
    pub source: &'static str,
    /// Evidence confidence level.
    pub confidence: Confidence,
    /// Evidence confidence for the numeric `tie_rank`.
    pub tie_confidence: Confidence,
}

const fn irl_entry(index: u8, code: u32, irq_priority: u8, source: &'static str) -> IrlEntry {
    IrlEntry {
        index,
        register: CauseRegister::Intevt,
        code,
        vector: Vector::Interrupt,
        level: 4,
        semantics: Semantics::Completion,
        maskability: Maskability::BlAndImask,
        irq_priority,
        tie_rank: 1,
        source,
        confidence: Confidence::Official,
        tie_confidence: Confidence::InferredHigh,
    }
}

/// External IRL interrupts in encoded mode (`ICR.IRLM = 0`), pin values `0..=14`
/// in strictly decreasing priority order `15..=1` (\[2] §5.4 table 5.2 p153,
/// §19.2.4 table 19.5 p833, official). Pin value `15` is idle (no request).
pub const IRL_ENCODED_TABLE: &[IrlEntry; 15] = &[
    irl_entry(0, 0x200, 15, "H 5.2 p153, 19.5 p833"),
    irl_entry(1, 0x220, 14, "H 5.2 p153, 19.5 p833"),
    irl_entry(2, 0x240, 13, "H 5.2 p153, 19.5 p833"),
    irl_entry(3, 0x260, 12, "H 5.2 p153, 19.5 p833"),
    irl_entry(4, 0x280, 11, "H 5.2 p153, 19.5 p833"),
    irl_entry(5, 0x2A0, 10, "H 5.2 p153, 19.5 p833"),
    irl_entry(6, 0x2C0, 9, "H 5.2 p153, 19.5 p833"),
    irl_entry(7, 0x2E0, 8, "H 5.2 p153, 19.5 p833"),
    irl_entry(8, 0x300, 7, "H 5.2 p153, 19.5 p833"),
    irl_entry(9, 0x320, 6, "H 5.2 p153, 19.5 p833"),
    irl_entry(10, 0x340, 5, "H 5.2 p153, 19.5 p833"),
    irl_entry(11, 0x360, 4, "H 5.2 p153, 19.5 p833"),
    irl_entry(12, 0x380, 3, "H 5.2 p153, 19.5 p833"),
    irl_entry(13, 0x3A0, 2, "H 5.2 p153, 19.5 p833"),
    irl_entry(14, 0x3C0, 1, "H 5.2 p153, 19.5 p833"),
];

/// External IRL interrupts in independent active-low pin mode (`ICR.IRLM = 1`),
/// pins `IRL0..=IRL3` in strictly decreasing priority order `13, 10, 7, 4`
/// (\[2] §5.4 table 5.2 p153, §19.2.2 table 19.4 p831, table 19.5 p833,
/// official).
pub const IRL_SEPARATE_TABLE: &[IrlEntry; 4] = &[
    irl_entry(0, 0x240, 13, "H 5.2 p153, 19.4 p831, 19.5 p833"),
    irl_entry(1, 0x2A0, 10, "H 5.2 p153, 19.4 p831, 19.5 p833"),
    irl_entry(2, 0x300, 7, "H 5.2 p153, 19.4 p831, 19.5 p833"),
    irl_entry(3, 0x360, 4, "H 5.2 p153, 19.4 p831, 19.5 p833"),
];

const _: () = {
    let mut i = 0;
    while i < IRL_ENCODED_TABLE.len() {
        let e = &IRL_ENCODED_TABLE[i];
        assert!(e.index as usize == i);
        assert!(e.code == 0x200 + 0x20 * e.index as u32);
        assert!(e.irq_priority as usize == 15 - i);
        i += 1;
    }
    let mut j = 0;
    while j < IRL_SEPARATE_TABLE.len() {
        let e = &IRL_SEPARATE_TABLE[j];
        assert!(e.index as usize == j);
        if j > 0 {
            assert!(IRL_SEPARATE_TABLE[j - 1].irq_priority > e.irq_priority);
        }
        j += 1;
    }
};

/// INTEVT code of an encoded IRL request; `encoded` is the pin value 0–14.
/// The value 15 means no request and has no code.
#[must_use]
pub const fn irl_code(encoded: u32) -> Option<u32> {
    if encoded < 15 {
        Some(IRL_ENCODED_TABLE[encoded as usize].code)
    } else {
        None
    }
}

/// Priority level (1–15) of an encoded IRL request, or 0 for no request.
#[must_use]
pub const fn irl_level(encoded: u32) -> u32 {
    let masked = (encoded & 0xF) as usize;
    if masked < 15 {
        IRL_ENCODED_TABLE[masked].irq_priority as u32
    } else {
        0
    }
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
