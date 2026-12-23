// SPDX-License-Identifier: MPL-2.0
//! Stage-level reference model of the SH7604 CPU core (ADR-0004 §6.3).
//!
//! Written from the SH7604 hardware contract in
//! `crates/top-sh7604/src/lib.rs` and its module headers (`decode` for the
//! instruction forms, `pipeline` for slot clocks, fetch past a redirect and
//! the lockstep rulings, `cache`, `dma` and `peripherals`), the Hitachi
//! SH-1/SH-2 programming manual §7 (P) and the SH7604 hardware manual (H),
//! by an author who has not read the fold (`top-sh7604`). It steps the five
//! pipeline stages slot by slot and clocks each slot's memory port state
//! by state. It is optimised for being checkable against the manual's
//! pipeline figures, not for speed. See `README.md` for every reading the
//! model takes where the manual leaves a choice. The selectable hypothesis
//! alternatives are defined in the `pipeline` header of `top-sh7604` under
//! "Alternative readings".
//!
//! The crate depends on nothing in the workspace. It is outside the core
//! layer (std is allowed) and must never depend on the fold, nor the fold
//! on it (`tools/arch_lint.py`).

#![forbid(unsafe_code)]
#![allow(
    clippy::cast_possible_truncation,
    clippy::cast_possible_wrap,
    clippy::cast_sign_loss,
    clippy::cast_lossless,
    clippy::module_name_repetitions,
    clippy::struct_excessive_bools,
    clippy::similar_names,
    clippy::many_single_char_names,
    clippy::match_same_arms,
    clippy::option_option,
    clippy::verbose_bit_mask,
    clippy::format_push_string
)]

pub mod cache;
pub mod decode;
pub mod frt;
mod pipeline;

pub use pipeline::Sh2Ref;

/// Spec hypotheses, one field per open unknown that changes what the CPU
/// core does. Field names carry the unknown's number; variant names follow
/// the candidate behaviours listed in S-SH2's hypothesis register. The
/// default of each field is stated on the field.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Hypotheses {
    /// U-0026. Default: [`LoadUse::DestinationOnly`] (P §7.5 prose).
    pub u0026_load_use: LoadUse,
    /// U-0027. Default: [`RteSlot::AccountedBySequence`] (P fig. 7.92,
    /// RTE = 4 states).
    pub u0027_rte_slot: RteSlot,
    /// U-0028. Default: [`SlotAcceptance::Indivisible`] (H §4.6.1).
    pub u0028_slot_acceptance: SlotAcceptance,
    /// U-0033: value a read of associative-purge space returns.
    /// Default 0 (no candidate is preferred by the spec).
    pub u0033_purge_read: u32,
    /// U-0034. Default: [`PurgeLru::Preserve`].
    pub u0034_purge_lru: PurgeLru,
    /// U-0035. Default: [`Partitions100And101::Reserved`].
    pub u0035_partitions: Partitions100And101,
    /// U-0045. Default: [`MacResult::FullInterlock`].
    pub u0045_mac_result: MacResult,
    /// U-0048: consecutive equal IRL samples (one per clock) before a
    /// level is qualified. Default 2; both candidates must reject a
    /// one-clock glitch, so the minimum is 2.
    pub u0048_irl_samples: u8,
    /// U-0180. Default: [`FetchAhead::LatestPairOnly`].
    pub u0180_fetch_ahead: FetchAhead,
    /// U-0180, redirect part (lockstep class C4). Default:
    /// [`BranchOverrun::Drawn`] (S-SH2 "Fetch past a redirect").
    pub u0180_branch_overrun: BranchOverrun,
    /// U-0181. Default: [`DiscardedFetch::Completes`].
    pub u0181_discarded_fetch: DiscardedFetch,
    /// U-0182. Default: [`MacwSaturation::MachUnchanged`].
    pub u0182_macw_saturation: MacwSaturation,
    /// U-0183. Default: [`UntakenSlash::NoSlot`].
    pub u0183_untaken_slash: UntakenSlash,
}

impl Default for Hypotheses {
    fn default() -> Self {
        Self {
            u0026_load_use: LoadUse::DestinationOnly,
            u0027_rte_slot: RteSlot::AccountedBySequence,
            u0028_slot_acceptance: SlotAcceptance::Indivisible,
            u0033_purge_read: 0,
            u0034_purge_lru: PurgeLru::Preserve,
            u0035_partitions: Partitions100And101::Reserved,
            u0045_mac_result: MacResult::FullInterlock,
            u0048_irl_samples: 2,
            u0180_fetch_ahead: FetchAhead::LatestPairOnly,
            u0180_branch_overrun: BranchOverrun::Drawn,
            u0181_discarded_fetch: DiscardedFetch::Completes,
            u0182_macw_saturation: MacwSaturation::MachUnchanged,
            u0183_untaken_slash: UntakenSlash::NoSlot,
        }
    }
}

/// U-0026: which operand roles of the instruction after a load split the
/// slot holding the load's MA and that instruction's EX.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LoadUse {
    /// P §7.5 prose: only when the next instruction's destination is the
    /// load's destination.
    DestinationOnly,
    /// P fig. 7.9 and table 5.8 note 5: any use (source or destination).
    AnyUse,
}

/// U-0027: RTE's delay slot.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RteSlot {
    /// The stack-read sequence already accounts for the delay (fig. 7.92).
    AccountedBySequence,
    /// RTE delays the slot's ID by one further slot.
    ExtraIdStall,
}

/// U-0028: interrupt acceptance between a delayed branch and its slot.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SlotAcceptance {
    /// H §4.6.1 (official): never between a delayed branch and its slot.
    Indivisible,
    /// Negative control only: accept at the slot's ID as at any other.
    SplitNegativeControl,
}

/// U-0034: LRU bits of a set after an associative purge hits a way.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PurgeLru {
    /// The purge leaves the LRU bits alone.
    Preserve,
    /// The purge clears the set's LRU bits.
    Reset,
}

/// U-0035: address partitions 100 and 101.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Partitions100And101 {
    /// Reserved: reads return 0, writes are dropped, no bus cycle.
    Reserved,
    /// 100 mirrors the data array, 101 mirrors cache-through.
    Mirror,
}

/// U-0045: when a MAC/MUL result becomes readable by STS/LDS/CLRMAC.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MacResult {
    /// Every multiplier-accessing MA waits for the running multiply.
    FullInterlock,
    /// Early result forwarding: only multiply-issuing MAs wait for the
    /// unit; STS, LDS and CLRMAC proceed.
    EarlyForwarding,
}

/// U-0180: how far fetch runs ahead of decode.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FetchAhead {
    /// Only the latest IF is retained: one fetched instruction may wait
    /// for ID (P fig. 7.75, third instruction's IF).
    LatestPairOnly,
    /// One further sequential IF proceeds while ID is stalled.
    OneFurther,
}

/// U-0180, redirect part: which overrun IFs a taken branch or RTE issues
/// before its target IF (S-SH2 "Fetch past a redirect", class C4). Counts
/// are words past the branch at A; a word in the longword already fetched
/// is a silent `if`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BranchOverrun {
    /// The spec's table: taken BT/BF and BT/S/BF/S fetch A+2 and A+4 (the
    /// IF of A+4 is real when A = 4n, P figs. 7.78, 7.80); BRA, BSR, BRAF,
    /// BSRF, JMP, JSR, RTS and RTE fetch only the slot's longword (figs.
    /// 7.82, 7.92).
    Drawn,
    /// As `Drawn`, but RTE also fetches A+4 (Mednafen's reading).
    RteOverrunOne,
    /// No IF in slot 3: taken BT/BF and BT/S/BF/S fetch only up to A+2
    /// (srg320's reading). BRA family and RTE as `Drawn`.
    NoBranchOverrun,
}

/// U-0181: speculative fetches past a redirect.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DiscardedFetch {
    /// Every overrun IF the figures draw is performed, bus cycles and
    /// line fills included.
    Completes,
    /// An overrun IF that is not needed (not a delay slot) and would need
    /// the external bus is not issued. Cache hits still happen.
    SquashUngranted,
}

/// U-0182: MACH after a saturating MAC.W.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MacwSaturation {
    /// MACH unchanged (operation listing: SH-1 only).
    MachUnchanged,
    /// MACH bit 0 set on overflow (P §6.31 prose).
    MachLsbSet,
}

/// U-0183: does an untaken BT/S or BF/S form a delay slot for the
/// slot-illegal and interrupt-deferral checks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UntakenSlash {
    /// Checks apply only on the taken path.
    NoSlot,
    /// The successor of an untaken BT/S or BF/S is still a slot.
    Slot,
}

/// Configuration that is not a spec hypothesis: costs the CPU itself does
/// not define.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Config {
    /// States of an on-chip I/O register access (research §7.3,
    /// single-source: 3–11 depending on the module) for CCR and the INTC.
    /// Default 4.
    pub onchip_io_cycles: u32,
    /// States of an FRT register access (same source: FRT/WDT/SCI 11).
    /// Default 11.
    pub frt_io_cycles: u32,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            onchip_io_cycles: 4,
            frt_io_cycles: 11,
        }
    }
}

/// What an external bus transaction is for.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum BusKind {
    /// Instruction fetch (including a line fill caused by one).
    Fetch,
    /// Data read (including a line fill caused by one, and TAS's read).
    Read,
    /// Data write.
    Write,
}

/// One external transaction the core asks the board for.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct BusRequest {
    /// Clock at which the transaction starts.
    pub start: u64,
    /// Kind.
    pub kind: BusKind,
    /// Address as the CPU drives it (partition bits included).
    pub addr: u32,
    /// 1, 2 or 4 bytes.
    pub size: u8,
    /// Write data, right-aligned.
    pub data: u32,
    /// Beat of a line fill (0..4 in issue order), or `None`.
    pub fill_beat: Option<u8>,
    /// TAS's locked read/modify/write.
    pub locked: bool,
}

/// The board's answer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BusResponse {
    /// Read data, right-aligned.
    pub data: u32,
    /// Total states of the transaction, waits included; at least 1.
    pub cycles: u32,
}

/// Everything outside the CPU core.
pub trait Env {
    /// Perform one external transaction.
    fn bus(&mut self, req: &BusRequest) -> BusResponse;
    /// Interrupt level on IRL3–0 at `clock`, decoded (0 = none, 1–15).
    fn irl(&mut self, clock: u64) -> u8;
    /// The core accepted an IRL interrupt of `level` at `clock`.
    fn acknowledge(&mut self, level: u8, clock: u64) {
        let _ = (level, clock);
    }
}

/// Architectural registers.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Regs {
    /// R0–R15.
    pub r: [u32; 16],
    /// SR, defined bits only (mask 0x3F3).
    pub sr: u32,
    /// GBR.
    pub gbr: u32,
    /// VBR.
    pub vbr: u32,
    /// MACH.
    pub mach: u32,
    /// MACL.
    pub macl: u32,
    /// PR.
    pub pr: u32,
}

/// SR bits.
pub mod sr {
    /// T.
    pub const T: u32 = 1;
    /// S.
    pub const S: u32 = 1 << 1;
    /// Interrupt mask I, bits 7:4.
    pub const I: u32 = 0xF0;
    /// Q.
    pub const Q: u32 = 1 << 8;
    /// M.
    pub const M: u32 = 1 << 9;
    /// Readable/writable bits.
    pub const MASK: u32 = 0x3F3;
}

/// What a retirement record is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RetireKind {
    /// An instruction that executed.
    Instruction,
    /// An exception sequence replaced the instruction at `pc` in ID.
    Exception {
        /// Vector number.
        vector: u8,
    },
}

/// One instruction (or exception sequence) leaving the pipeline, in
/// program order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Retire {
    /// Running count, from 0.
    pub index: u64,
    /// Address of the instruction (for an exception: the address the
    /// sequence replaced, which is not necessarily the stacked PC).
    pub pc: u32,
    /// Opcode word.
    pub word: u16,
    /// Kind.
    pub kind: RetireKind,
    /// Clock at which its (first) EX stage began: the instruction
    /// boundary of P §7.3.
    pub ex_clock: u64,
    /// Clock at which its last stage ended.
    pub end_clock: u64,
    /// Registers after it, in program order.
    pub regs: Regs,
}

/// One accepted interrupt.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Acceptance {
    /// Clock of the ID stage in which the interrupt replaced an
    /// instruction: the slot start, or the start of the latter half of a
    /// split slot (P §7.4.1).
    pub clock: u64,
    /// Accepted level.
    pub level: u8,
    /// Vector number.
    pub vector: u8,
    /// Stacked PC.
    pub saved_pc: u32,
    /// Index of the retirement record the sequence will produce.
    pub retire_index: u64,
}

/// The core entered or left sleep mode.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RunStateChange {
    /// First clock in the new state.
    pub clock: u64,
    /// The new state.
    pub asleep: bool,
}

/// Initial state handed to [`Sh2Ref::new`].
#[derive(Clone, Debug)]
pub struct Init {
    /// Registers.
    pub regs: Regs,
    /// First instruction address.
    pub pc: u32,
    /// Initial cache image (including CCR).
    pub cache: cache::Cache,
    /// Clocks from power-on to this core's clock 0: the FRT prescaler
    /// counts from power-on, so this sets its phase.
    pub frt_phase: u64,
}
