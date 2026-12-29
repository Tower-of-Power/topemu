// SPDX-License-Identifier: MPL-2.0
//! # AICA ARM7DI Play block executor, idle-loop collapse, and surgical invalidation (`AICA-18`)
//!
//! ## Overview
//!
//! This module implements Foundation B block execution (ADR-0095) for the
//! Yamaha AICA's embedded ARM7DI sound processor (`ARMv3`, little-endian),
//! supporting both Dreamcast (`2 MiB`, [`WaveRamGeometry::DREAMCAST`]) and
//! NAOMI / NAOMI 2 (`8 MiB`, [`WaveRamGeometry::NAOMI`]) wave RAM populations.
//!
//! In keeping with TopEmu's chip-layer isolation (`tools/arch_lint.py`,
//! `docs/research/dc/plan.md` D10), `top-aica` does not depend on `top-arm`.
//! Instead, [`AicaArmPlayEngine`] and [`AicaArmBlockExecutor`] (implementing
//! [`top_block::BlockScheduler`]) drive any attached ARM7DI core + AICA bus
//! through the zero-cost static trait [`AicaArmHost`], which family crates
//! (`top-dc`, `top-holly-board`) bind directly to `top_arm::armv3::Arm60`
//! (`top_arm::arm7di::aica`).
//!
//! ## Fast-path derivation, guard, and class (`docs/process/FAST-PATHS.md`)
//!
//! - **Replaced Exact model:** instruction-at-a-time ARM7DI stepping in
//!   `crates/top-dc/src/sound.rs:208-246`,
//!   `crates/top-holly-board/src/sound.rs:235-251`, and
//!   `crates/top-arm/src/armv3/{core,execute}.rs`.
//! - **Class:** **Proved** (ADR-0076 §2–§3, ADR-0095 §4.5). Exact and Play
//!   produce bit-identical architectural state, bus/MMIO/RAM-write events,
//!   exceptions, and savestate bytes across all verified lockstep suites.
//! - **Master off-switch:** [`AicaPlayConfig::disabled()`] disables block
//!   caching and idle-loop collapse cleanly and delegates every step to Exact.
//! - **Guards (pre-side-effect Exact fallback via [`BlockExit::FallbackToExact`]):**
//!   1. Master switch disabled (`FallbackReason::GuardFailed`).
//!   2. Deterministic test injection (`FallbackReason::ForcedByTest` or custom).
//!   3. `ARM_RESET` asserted, core not at an instruction boundary (e.g., initial
//!      reset refill), legacy 26-bit / invalid mode, or privileged CPSR control
//!      write (`FallbackReason::ModeChange`).
//!   4. Pending unmasked FIQ or IRQ line (`FallbackReason::PendingFault`).
//!   5. Instruction fetch in AICA MMIO (`>= 0x0080_0000`), open bus, or wave
//!      RAM closed to the ARM (`FallbackReason::UnmappedOrMmioFetch`).
//!   6. Pipeline prefetch disagrees with live wave RAM (ARM7DI 3-stage
//!      prefetch lag) or a store targets the active block's [`PageSpan`]
//!      (`FallbackReason::SelfModifyingCode`).
//!   7. Undefined or absent-coprocessor opcode (`FallbackReason::UnsupportedInstruction`).
//!   8. Proved idle-loop collapse fires **only** when all loop fetches and data
//!      reads lie in readable wave RAM, no unmasked FIQ/IRQ is pending,
//!      `ARM_RESET` is clear, the pipeline matches wave RAM, and every
//!      register/flag touched by the loop is already at its fixed point.
//!
//! ## `BlockKey::mode` bit layout (`asid = 0`)
//!
//! ARM7DI has no MMU, so `BlockKey::asid` is always `0`. Every architectural
//! mode bit affecting instruction decoding, legality, register banking, or bus
//! visibility is packed into `BlockKey::mode` by [`pack_arm_mode`]:
//!
//! | Bits | Meaning |
//! |---|---|
//! | `4:0` | `CPSR.M[4:0]` processor mode (`USR32`, `FIQ32`, `IRQ32`, `SVC32`, `ABT32`, `UND32`, or 26-bit) |
//! | `6` | `CPSR.F` (FIQ disable) |
//! | `7` | `CPSR.I` (IRQ disable) |
//! | `8` | `ARM_RESET` (`2C00` bit 0: processor held in reset) |
//! | `9` | Non-boundary / refill / continuation state (`!at_instruction_boundary`) |
//! | `10` | Wave RAM readable by ARM (`CommonRegs::memory_readable(Side::Arm)`) |
//! | `11` | Wave RAM writable by ARM (`CommonRegs::memory_writable(Side::Arm)`) |
//!
//! ## Quirks and invariants
//!
//! 1. **Zero savestate coupling (ADR-0095 §3.4).** [`AicaArmPlayEngine`],
//!    [`CodePageTracker`], [`BlockCache`], and [`AicaPlayStats`] are strictly
//!    transient runtime structures and never enter `top-state` layouts or
//!    `schemas/*.lock`. Call [`AicaArmPlayEngine::on_state_restore`] on state
//!    load / rewind and [`AicaArmPlayEngine::reset`] on reset.
//! 2. **Physical wave RAM aliasing.** On Dreamcast, `0x0000_0000..=0x007F_FFFF`
//!    mirrors 2 MiB wave RAM four times. [`CodePageTracker`] indexes wrapped
//!    physical wave RAM offsets (`geometry.wrap(addr)`), so writing through any
//!    mirror alias surgically invalidates the physical code page.
//! 3. **Never cache MMIO space.** Addresses `>= 0x0080_0000` (AICA registers
//!    and open bus) are never decoded into [`BlockCache`]; executing an MMIO
//!    data access exits immediately with [`BlockExit::DeviceSync`].
//! 4. **Cycle-exact budget enforcement.** Before retiring any instruction, the
//!    engine computes its exact ARM7DI bus cycle cost (Table 30 + Table 28
//!    undefined handshake + 2-bit Booth multiply) and stops cleanly if it
//!    would exceed `budget.max_cycles`.
//!
//! ## Known unknowns
//!
//! - `U-5250`: ARM7DI clock rate and bus cycle timing relative to AICA.
//! - `U-5251`: ARM7DI address mirroring and abort straps on AICA.
//! - `U-5253`: AICA write-only register read-back and ARM interrupt latch details.
//! - `U-5259`: AICA internal DMA transfer duration and bus contention.
//!
//! ## References
//!
//! - `docs/adr/0095-foundation-b-block-execution-and-lockstep.md` §§1–4, §6
//! - `docs/adr/0076-execution-profiles-and-downgrade.md` §§2–3, §7.4
//! - `docs/process/FAST-PATHS.md`
//! - `docs/research/dc/plan.md` D10, D16, `AICA-18`
//! - `crates/top-arm/src/armv3/decode.rs:1-80`
//! - `crates/top-arm/src/armv3/execute.rs:1-563`
//! - `crates/top-arm/src/armv3/core.rs:455-580,1255-1410`
//! - `crates/top-dc/src/sound.rs:208-340`
//! - ARM Ltd, *ARM7DI Data Sheet* (ARM DDI 0027D), §§4.6.3, 4.7.3, 4.14.1, Tables 28 & 30.

use alloc::vec::Vec;
use core::convert::Infallible;
use core::num::NonZeroU64;

use top_block::{
    BlockBudget, BlockCache, BlockDriver, BlockExit, BlockKey, BlockScheduler, BlockStepOutcome,
    CacheStats, CodePageTracker, EvictionPolicy, FallbackReason, IdleLoopHint, PageSpan,
    ScheduleError, ScheduledStep,
};

use crate::arm_bus::ArmTarget;
use crate::geometry::WaveRamGeometry;

const FLAG_N: u32 = 1 << 31;
const FLAG_Z: u32 = 1 << 30;
const FLAG_C: u32 = 1 << 29;
const FLAG_V: u32 = 1 << 28;
const FLAGS_MASK: u32 = FLAG_N | FLAG_Z | FLAG_C | FLAG_V;
const BIT_I: u32 = 1 << 7;
const BIT_F: u32 = 1 << 6;

/// Default code-page shift (`1 << 12` = 4 KiB pages over AICA wave RAM).
pub const DEFAULT_PAGE_SHIFT: u8 = 12;
/// Default bounded block cache capacity.
pub const DEFAULT_CACHE_CAPACITY: usize = 1024;
/// Default maximum instructions decoded into a single straight-line block.
pub const DEFAULT_MAX_BLOCK_INSTRUCTIONS: u32 = 32;

/// Configuration for [`AicaArmPlayEngine`].
///
/// Use [`AicaPlayConfig::disabled`] as the master off-switch to reproduce any
/// trace strictly on the Exact model (`docs/process/FAST-PATHS.md` rule 4).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct AicaPlayConfig {
    /// Master switch. When `false`, every step falls back cleanly to Exact.
    pub enabled: bool,
    /// Physical wave RAM population (`2 MiB` Dreamcast or `8 MiB` NAOMI).
    pub geometry: WaveRamGeometry,
    /// Power-of-two code-page granularity (`1 << page_shift` bytes, e.g. 10 = 1 KiB, 12 = 4 KiB).
    pub page_shift: u8,
    /// Maximum number of pre-decoded blocks retained in [`BlockCache`] (`0` disables caching).
    pub cache_capacity: usize,
    /// Deterministic eviction policy (`Lru` or `Fifo`).
    pub eviction_policy: EvictionPolicy,
    /// Upper bound on straight-line instructions per cached block (`>= 1`).
    pub max_block_instructions: u32,
    /// Whether proved pure idle-loop collapse is enabled.
    pub allow_idle_collapse: bool,
}

impl Default for AicaPlayConfig {
    fn default() -> Self {
        Self::dreamcast()
    }
}

impl AicaPlayConfig {
    /// Standard Dreamcast Play configuration (2 MiB wave RAM, 4 KiB code pages,
    /// 1024-block LRU cache, idle-loop collapse enabled).
    #[must_use]
    pub const fn dreamcast() -> Self {
        Self {
            enabled: true,
            geometry: WaveRamGeometry::DREAMCAST,
            page_shift: DEFAULT_PAGE_SHIFT,
            cache_capacity: DEFAULT_CACHE_CAPACITY,
            eviction_policy: EvictionPolicy::Lru,
            max_block_instructions: DEFAULT_MAX_BLOCK_INSTRUCTIONS,
            allow_idle_collapse: true,
        }
    }

    /// Standard NAOMI / NAOMI 2 Play configuration (8 MiB wave RAM).
    #[must_use]
    pub const fn naomi() -> Self {
        Self {
            geometry: WaveRamGeometry::NAOMI,
            ..Self::dreamcast()
        }
    }

    /// Master off-switch: disables block execution, caching, and idle-loop
    /// collapse so every step runs through Exact fallback.
    #[must_use]
    pub const fn disabled() -> Self {
        Self {
            enabled: false,
            geometry: WaveRamGeometry::DREAMCAST,
            page_shift: DEFAULT_PAGE_SHIFT,
            cache_capacity: 0,
            eviction_policy: EvictionPolicy::Lru,
            max_block_instructions: 1,
            allow_idle_collapse: false,
        }
    }

    /// Overrides physical wave RAM geometry.
    #[must_use]
    pub const fn with_geometry(mut self, geometry: WaveRamGeometry) -> Self {
        self.geometry = geometry;
        self
    }

    /// Overrides code-page shift (`2..=CodePageTracker::MAX_PAGE_SHIFT`).
    #[must_use]
    pub const fn with_page_shift(mut self, page_shift: u8) -> Self {
        self.page_shift = page_shift;
        self
    }

    /// Overrides block cache capacity (`0` disables caching while keeping Play
    /// block-timed execution and idle-loop collapse active).
    #[must_use]
    pub const fn with_cache_capacity(mut self, cache_capacity: usize) -> Self {
        self.cache_capacity = cache_capacity;
        self
    }

    /// Overrides deterministic cache eviction policy.
    #[must_use]
    pub const fn with_eviction_policy(mut self, eviction_policy: EvictionPolicy) -> Self {
        self.eviction_policy = eviction_policy;
        self
    }

    /// Overrides per-block instruction cap.
    #[must_use]
    pub const fn with_max_block_instructions(mut self, max_block_instructions: u32) -> Self {
        self.max_block_instructions = max_block_instructions;
        self
    }

    /// Enables or disables proved idle-loop collapse.
    #[must_use]
    pub const fn with_idle_collapse(mut self, allow: bool) -> Self {
        self.allow_idle_collapse = allow;
        self
    }
}

/// Runtime telemetry for [`AicaArmPlayEngine`]. Strictly transient; never serialised.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct AicaPlayStats {
    pub blocks_compiled: u64,
    pub blocks_executed: u64,
    pub instructions_retired: u64,
    pub idle_collapses: u64,
    pub idle_cycles_skipped: u64,
    pub exact_fallbacks: u64,
    pub device_syncs: u64,
    pub arm_write_invalidations: u64,
    pub host_write_invalidations: u64,
    pub reset_flushes: u64,
    pub state_restore_flushes: u64,
}

/// Packs all ARM7DI architectural mode and AICA execution-visibility bits into
/// [`BlockKey::mode`] (`asid = 0` because ARM7DI has no MMU).
#[allow(clippy::fn_params_excessive_bools)]
#[must_use]
pub const fn pack_arm_mode(
    cpsr: u32,
    arm_reset: bool,
    at_instruction_boundary: bool,
    mem_readable: bool,
    mem_writable: bool,
) -> u32 {
    (cpsr & 0xDF)
        | ((arm_reset as u32) << 8)
        | ((!at_instruction_boundary as u32) << 9)
        | ((mem_readable as u32) << 10)
        | ((mem_writable as u32) << 11)
}

/// ARM7DI (`ARMv3`) instruction family classified by opcode bits `[27:20]` and `[7:4]`.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum AicaArmOpClass {
    DpReg,
    DpImm,
    Mrs,
    MsrReg,
    MsrImm,
    Mul,
    Swp,
    Single,
    Block,
    Branch,
    Swi,
    Coprocessor,
    Undefined,
}

/// Pre-decoded ARM7DI instruction cached inside an [`AicaArmBlock`].
#[allow(clippy::struct_excessive_bools)]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct AicaArmDecodedOp {
    /// Raw 32-bit ARM7DI instruction word.
    pub word: u32,
    /// Architectural instruction address.
    pub pc: u32,
    /// Wrapped physical byte offset inside AICA wave RAM.
    pub phys_pc: u32,
    /// Instruction family.
    pub class: AicaArmOpClass,
    /// Condition nibble (`word >> 28`).
    pub cond: u8,
    /// Destination register field (`bits 15:12`, or `bits 19:16` for `MUL`).
    pub rd: u8,
    /// Base / first operand register (`bits 19:16`).
    pub rn: u8,
    /// Second operand register (`bits 3:0`).
    pub rm: u8,
    /// Shift / multiplier register (`bits 11:8`).
    pub rs: u8,
    /// Whether this instruction writes `R15` (when executed).
    pub writes_pc: bool,
    /// Whether this instruction modifies `CPSR` mode/control bits or restores
    /// `CPSR` from `SPSR` (`MSR` to CPSR control, `S=1 && Rd=15`, `LDM ^` with PC).
    pub changes_mode_or_psr_control: bool,
    /// Whether this instruction is `B` or `BL`.
    pub is_branch: bool,
    /// Whether this instruction is `BL`.
    pub is_link_branch: bool,
    /// Whether this instruction performs a data bus access.
    pub is_memory: bool,
    /// Whether this instruction writes data memory (`STR`, `STRB`, `STM`, `SWP`).
    pub is_store: bool,
    /// Whether a single/swap access is byte-wide (`B` bit set).
    pub is_byte: bool,
    /// Whether a `DpReg` uses a register-controlled shift (`+1I` when executed).
    pub reg_shift: bool,
    /// Pre-computed branch target for `B`/`BL` (`pc + 8 + signed_offset`).
    pub branch_target: u32,
    /// Whether this instruction terminates a straight-line basic block.
    pub ends_block: bool,
}

/// Pre-decoded straight-line ARM7DI basic block residing exclusively in AICA
/// wave RAM (`< 0x0080_0000`).
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct AicaArmBlock {
    /// Architectural entry PC.
    pub entry_pc: u32,
    /// Physical wave RAM entry offset.
    pub entry_phys_pc: u32,
    /// Contiguous physical code-page span covered by this block.
    pub span: PageSpan,
    /// Pre-decoded instructions in sequential fetch order.
    pub ops: Vec<AicaArmDecodedOp>,
}

/// Kind of provably pure ARM7DI idle loop detected by [`detect_aica_idle_loop`].
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum IdleLoopKind {
    /// Tight unconditional or condition-satisfied self-branch (`B .`, 3 cycles/iter).
    SelfBranch,
    /// Sound-RAM mailbox poll (`LDR[B]` + `CMP`/`TST`/`TEQ`/`CMN` + `B<cc>`, 7 cycles/iter).
    MailboxPoll {
        /// Physical wave RAM byte offset being polled.
        mailbox_phys_addr: u32,
    },
    /// Pure register-flag wait (`CMP`/`TST`/`TEQ`/`CMN` + `B<cc>`, 4 cycles/iter).
    FlagWait,
}

/// Proved idle-loop match with exact ARM7DI cycle and bus-transfer accounting.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct IdleLoopMatch {
    /// Classification of the proved idle loop.
    pub kind: IdleLoopKind,
    /// Scheduler hint passed to [`BlockDriver`].
    pub hint: IdleLoopHint,
    /// Bus transfers (`Arm60State::seq` delta) performed in one iteration.
    pub transfers_per_iter: u32,
    /// Address of the back-branch instruction closing one iteration.
    pub last_insn_pc: u32,
    /// Raw opcode of the back-branch instruction closing one iteration.
    pub last_op: u32,
    /// Target PC of the back-branch (loop entry).
    pub target_pc: u32,
}

/// Result returned by [`AicaArmHost`] for a single retired ARM7DI instruction
/// or interrupt vector entry.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct AicaArmStepResult {
    /// Exact ARM7DI bus cycles consumed by this step.
    pub cycles: u64,
    /// Whether an architectural instruction retired (`false` when held in reset
    /// or when budget did not fit).
    pub retired: bool,
    /// Vector address if an exception or interrupt was entered (`0x04..=0x1C`).
    pub exception_vector: Option<u32>,
    /// Physical wave RAM byte range `(phys_addr, byte_len)` written by the ARM
    /// directly during this instruction, if any.
    pub arm_ram_write: Option<(u32, u32)>,
    /// Physical wave RAM byte range `(phys_addr, byte_len)` written by an AICA
    /// internal DMA triggered by this instruction, if any.
    pub dma_ram_write: Option<(u32, u32)>,
    /// First AICA register MMIO address (`0x0080_0000..=0x0080_7FFF`) accessed
    /// during this instruction, triggering [`BlockExit::DeviceSync`].
    pub mmio_address: Option<u32>,
    /// `true` if PC changed non-sequentially (branch, exception, PC load/write).
    pub nonsequential_pc: bool,
}

/// Zero-cost static interface between [`AicaArmPlayEngine`] and an attached
/// ARM7DI core + AICA chip + sound RAM.
///
/// Family crates (`top-dc`, `top-holly-board`) implement this trait for
/// `top_arm::armv3::Arm60` + `top_aica::Chip`, while `top-aica` stays free of
/// chip-to-chip dependencies.
pub trait AicaArmHost {
    /// Architectural PC of the instruction about to execute, or `None` while
    /// held in reset or mid-transfer.
    fn pc(&self) -> Option<u32>;
    /// Current `CPSR` register.
    fn cpsr(&self) -> u32;
    /// Current visible general-purpose register `R0..=R15`.
    fn reg(&self, index: usize) -> u32;
    /// Two-stage instruction prefetch pipeline `[pipe[0], pipe[1]]`.
    fn pipe(&self) -> [u32; 2];
    /// `true` when the core is cleanly at an instruction boundary with no
    /// pending transfer, initial refill, or queued prefetch abort.
    fn at_instruction_boundary(&self) -> bool;
    /// `true` when `ARM_RESET` (`2C00` bit 0) holds the ARM7DI in reset.
    fn arm_reset(&self) -> bool;
    /// Current `IRQ` input line state.
    fn irq_line(&self) -> bool;
    /// Current `FIQ` input line state (driven by `CommonRegs::arm_interrupt()`).
    fn fiq_line(&self) -> bool;
    /// Whether the AICA allows ARM reads of wave RAM (`CommonRegs::memory_readable(Side::Arm)`).
    fn memory_readable(&self) -> bool;
    /// Whether the AICA allows ARM writes to wave RAM (`CommonRegs::memory_writable(Side::Arm)`).
    fn memory_writable(&self) -> bool;
    /// Physical wave RAM population (`2 MiB` or `8 MiB`).
    fn geometry(&self) -> WaveRamGeometry;
    /// Side-effect-free read of a little-endian 32-bit word from wave RAM at
    /// `phys_offset` (wrapped by `geometry`).
    fn peek_sound_ram_word(&self, phys_offset: u32) -> u32;
    /// Side-effect-free read of one byte from wave RAM at `phys_offset`.
    fn peek_sound_ram_byte(&self, phys_offset: u32) -> u8;

    /// Executes one pre-decoded instruction from a cached [`AicaArmBlock`].
    ///
    /// Implementations execute `op.word` on the ARM7DI core and AICA bus,
    /// returning exact cycles and any RAM/MMIO/exception side effects.
    fn step_decoded_instruction(&mut self, op: &AicaArmDecodedOp) -> AicaArmStepResult;

    /// Executes one Exact reference instruction or interrupt vector entry.
    fn step_exact_instruction(&mut self) -> AicaArmStepResult;

    /// Advances internal core/clock bookkeeping for a proved pure idle-loop
    /// collapse of `cycles` cycles and `transfers` bus transfers.
    fn advance_idle(
        &mut self,
        cycles: u64,
        transfers: u32,
        last_insn_pc: u32,
        last_op: u32,
        target_pc: u32,
    );

    /// `true` when an unmasked FIQ or IRQ is currently asserted.
    #[inline]
    fn has_unmasked_interrupt(&self) -> bool {
        let cpsr = self.cpsr();
        (self.fiq_line() && (cpsr & BIT_F) == 0) || (self.irq_line() && (cpsr & BIT_I) == 0)
    }
}

/// Evaluates an ARM7DI condition nibble (`0x0..=0xF`) against `CPSR` flags.
#[must_use]
pub const fn eval_arm_condition(cond: u8, cpsr: u32) -> bool {
    let n = (cpsr & FLAG_N) != 0;
    let z = (cpsr & FLAG_Z) != 0;
    let c = (cpsr & FLAG_C) != 0;
    let v = (cpsr & FLAG_V) != 0;
    match cond & 0xF {
        0x0 => z,
        0x1 => !z,
        0x2 => c,
        0x3 => !c,
        0x4 => n,
        0x5 => !n,
        0x6 => v,
        0x7 => !v,
        0x8 => c && !z,
        0x9 => !c || z,
        0xA => n == v,
        0xB => n != v,
        0xC => !z && n == v,
        0xD => z || n != v,
        0xE => true,
        _ => false,
    }
}

/// ARM7DI 2-bit Booth multiply internal cycles (`1..=16`, ARM DDI 0027D §4.6.3).
#[must_use]
pub const fn booth_multiply_cycles(rs: u32) -> u32 {
    let cycles = (32 - rs.leading_zeros()) / 2 + 1;
    if cycles > 16 { 16 } else { cycles }
}

/// Classifies an ARM7DI (`ARMv3`) opcode into its instruction family.
#[must_use]
pub const fn classify_arm7di_op(word: u32) -> AicaArmOpClass {
    let hi = ((word >> 20) & 0xFF) as usize;
    let lo = ((word >> 4) & 0xF) as usize;
    let psr_space = (hi & 0x19) == 0x10;
    match hi >> 5 {
        0 => match (hi, lo) {
            (0..=3, 9) => AicaArmOpClass::Mul,
            (0x10 | 0x14, 9) => AicaArmOpClass::Swp,
            (_, _) if (lo & 9) == 9 => AicaArmOpClass::Undefined,
            (0x10 | 0x14, 0) => {
                if (word & 0x0FBF_0FFF) == 0x010F_0000 && ((word >> 12) & 0xF) != 15 {
                    AicaArmOpClass::Mrs
                } else {
                    AicaArmOpClass::Undefined
                }
            }
            (0x12 | 0x16, 0) => {
                if (word & 0x0FB0_FFF0) == 0x0120_F000 && (word & 0xF) != 15 {
                    AicaArmOpClass::MsrReg
                } else {
                    AicaArmOpClass::Undefined
                }
            }
            _ if psr_space => AicaArmOpClass::Undefined,
            _ => AicaArmOpClass::DpReg,
        },
        1 => match hi {
            0x32 | 0x36 => {
                if (word & 0x0FB0_F000) == 0x0320_F000 {
                    AicaArmOpClass::MsrImm
                } else {
                    AicaArmOpClass::Undefined
                }
            }
            _ if psr_space => AicaArmOpClass::Undefined,
            _ => AicaArmOpClass::DpImm,
        },
        2 => AicaArmOpClass::Single,
        3 if (lo & 1) == 0 => AicaArmOpClass::Single,
        3 => AicaArmOpClass::Undefined,
        4 => AicaArmOpClass::Block,
        5 => AicaArmOpClass::Branch,
        _ if hi >= 0xF0 => AicaArmOpClass::Swi,
        _ => AicaArmOpClass::Coprocessor,
    }
}

/// Pre-decodes one 32-bit ARM7DI instruction word at `(pc, phys_pc)`.
#[allow(clippy::too_many_lines)]
#[must_use]
pub const fn decode_arm7di_op(pc: u32, phys_pc: u32, word: u32) -> AicaArmDecodedOp {
    let class = classify_arm7di_op(word);
    let cond = (word >> 28) as u8;
    let rn = ((word >> 16) & 0xF) as u8;
    let rd_field = ((word >> 12) & 0xF) as u8;
    let rs = ((word >> 8) & 0xF) as u8;
    let rm = (word & 0xF) as u8;

    let rd = match class {
        AicaArmOpClass::Mul => rn,
        _ => rd_field,
    };

    let (
        writes_pc,
        changes_mode_or_psr_control,
        is_branch,
        is_link_branch,
        is_memory,
        is_store,
        is_byte,
        reg_shift,
        branch_target,
        ends_block,
    ) = match class {
        AicaArmOpClass::DpReg => {
            let opcode = (word >> 21) & 0xF;
            let is_test = opcode >= 8 && opcode <= 11;
            let set_flags = (word & (1 << 20)) != 0;
            let writes_pc = !is_test && rd_field == 15;
            let restores_psr = set_flags && rd_field == 15;
            let reg_shift = (word & 0x10) != 0;
            (
                writes_pc,
                restores_psr,
                false,
                false,
                false,
                false,
                false,
                reg_shift,
                0,
                writes_pc || restores_psr,
            )
        }
        AicaArmOpClass::DpImm => {
            let opcode = (word >> 21) & 0xF;
            let is_test = opcode >= 8 && opcode <= 11;
            let set_flags = (word & (1 << 20)) != 0;
            let writes_pc = !is_test && rd_field == 15;
            let restores_psr = set_flags && rd_field == 15;
            (
                writes_pc,
                restores_psr,
                false,
                false,
                false,
                false,
                false,
                false,
                0,
                writes_pc || restores_psr,
            )
        }
        AicaArmOpClass::Mrs => (
            false, false, false, false, false, false, false, false, 0, false,
        ),
        AicaArmOpClass::MsrReg | AicaArmOpClass::MsrImm => {
            // Bit 22 == 0 selects CPSR; bit 16 == 1 writes control bits (I/F/M).
            let writes_cpsr_ctrl = (word & (1 << 22)) == 0 && (word & (1 << 16)) != 0;
            (
                false,
                writes_cpsr_ctrl,
                false,
                false,
                false,
                false,
                false,
                false,
                0,
                writes_cpsr_ctrl,
            )
        }
        AicaArmOpClass::Mul => {
            let writes_pc = rn == 15;
            (
                writes_pc, false, false, false, false, false, false, false, 0, writes_pc,
            )
        }
        AicaArmOpClass::Swp => (
            rd_field == 15,
            false,
            false,
            false,
            true,
            true,
            (word & (1 << 22)) != 0,
            false,
            0,
            true,
        ),
        AicaArmOpClass::Single => {
            let is_load = (word & (1 << 20)) != 0;
            let is_byte = (word & (1 << 22)) != 0;
            let writeback = (word & (1 << 24)) == 0 || (word & (1 << 21)) != 0;
            let writes_pc = (is_load && rd_field == 15) || (rn == 15 && writeback);
            (
                writes_pc,
                false,
                false,
                false,
                true,
                !is_load,
                is_byte,
                false,
                0,
                writes_pc || !is_load,
            )
        }
        AicaArmOpClass::Block => {
            let is_load = (word & (1 << 20)) != 0;
            let list = word & 0xFFFF;
            let loads_pc = is_load && (list == 0 || (list & 0x8000) != 0);
            let writeback_pc = (word & (1 << 21)) != 0 && rn == 15;
            let restores_psr = loads_pc && (word & (1 << 22)) != 0;
            (
                loads_pc || writeback_pc,
                restores_psr,
                false,
                false,
                true,
                !is_load,
                false,
                false,
                0,
                true,
            )
        }
        AicaArmOpClass::Branch => {
            let link = (word & (1 << 24)) != 0;
            #[allow(clippy::cast_possible_wrap, clippy::cast_sign_loss)]
            let offset = (((word << 8) as i32) >> 6) as u32;
            let target = (pc & !3).wrapping_add(8).wrapping_add(offset);
            (
                true, false, true, link, false, false, false, false, target, true,
            )
        }
        AicaArmOpClass::Swi | AicaArmOpClass::Coprocessor | AicaArmOpClass::Undefined => (
            true, true, false, false, false, false, false, false, 0, true,
        ),
    };

    AicaArmDecodedOp {
        word,
        pc,
        phys_pc,
        class,
        cond,
        rd,
        rn,
        rm,
        rs,
        writes_pc,
        changes_mode_or_psr_control,
        is_branch,
        is_link_branch,
        is_memory,
        is_store,
        is_byte,
        reg_shift,
        branch_target,
        ends_block,
    }
}

/// Computes the exact ARM7DI bus cycle cost of `op` given the current `cpsr`
/// and `rs_val` (used only for `MUL`/`MLA` 2-bit Booth timing).
#[must_use]
pub const fn exact_instruction_cycles(op: &AicaArmDecodedOp, cpsr: u32, rs_val: u32) -> u64 {
    if !eval_arm_condition(op.cond, cpsr) {
        return 1;
    }
    match op.class {
        AicaArmOpClass::DpImm => {
            if op.writes_pc {
                3
            } else {
                1
            }
        }
        AicaArmOpClass::DpReg => 1 + (op.reg_shift as u64) + if op.writes_pc { 2 } else { 0 },
        AicaArmOpClass::Mrs | AicaArmOpClass::MsrReg | AicaArmOpClass::MsrImm => 1,
        AicaArmOpClass::Mul => {
            1 + booth_multiply_cycles(rs_val) as u64 + if op.writes_pc { 2 } else { 0 }
        }
        AicaArmOpClass::Swp => 4 + if op.writes_pc { 2 } else { 0 },
        AicaArmOpClass::Coprocessor | AicaArmOpClass::Undefined => 4,
        AicaArmOpClass::Single => {
            if op.is_store {
                if op.writes_pc { 4 } else { 2 }
            } else if op.writes_pc {
                5
            } else {
                3
            }
        }
        AicaArmOpClass::Block => {
            let list = (op.word & 0xFFFF) as u16;
            let count = if list == 0 {
                1_u64
            } else {
                list.count_ones() as u64
            };
            let base = if op.is_store { count + 1 } else { count + 2 };
            if op.writes_pc { base + 2 } else { base }
        }
        AicaArmOpClass::Branch | AicaArmOpClass::Swi => 3,
    }
}

/// Decodes a straight-line basic block starting at `start_pc` in AICA wave RAM.
///
/// Returns `None` if `start_pc` does not resolve to wave RAM (`< 0x0080_0000`).
#[must_use]
pub fn decode_sound_ram_block<H: AicaArmHost>(
    host: &H,
    start_pc: u32,
    page_shift: u8,
    max_instructions: u32,
) -> Option<AicaArmBlock> {
    let geometry = host.geometry();
    let aligned_pc = start_pc & !3;
    let ArmTarget::Memory(entry_phys_pc) = ArmTarget::of_with(aligned_pc, geometry) else {
        return None;
    };

    let limit = max_instructions.max(1) as usize;
    let first_page = u64::from(entry_phys_pc) >> page_shift;
    let mut last_page = first_page;
    let mut ops = Vec::with_capacity(limit.min(32));
    let mut cur_pc = aligned_pc;

    for _ in 0..limit {
        let ArmTarget::Memory(phys_pc) = ArmTarget::of_with(cur_pc, geometry) else {
            break;
        };
        let page = u64::from(phys_pc) >> page_shift;
        // Keep physical spans contiguous and bounded to at most two code pages.
        if page < first_page || page > first_page + 1 {
            break;
        }
        if page > last_page {
            last_page = page;
        }
        let word = host.peek_sound_ram_word(phys_pc);
        let decoded = decode_arm7di_op(cur_pc, phys_pc, word);
        let stop = decoded.ends_block;
        ops.push(decoded);
        if stop {
            break;
        }
        cur_pc = cur_pc.wrapping_add(4);
    }

    if ops.is_empty() {
        return None;
    }

    let page_count = u32::try_from(last_page - first_page + 1).unwrap_or(1);
    Some(AicaArmBlock {
        entry_pc: aligned_pc,
        entry_phys_pc,
        span: PageSpan {
            first_page,
            page_count,
        },
        ops,
    })
}

/// Pure `ARMv3` immediate-shift helper matching `crates/top-arm/src/arm.rs`.
const fn shift_imm_arm(shift_type: u32, value: u32, amount: u32, carry_in: bool) -> (u32, bool) {
    match shift_type & 3 {
        0 => {
            if amount == 0 {
                (value, carry_in)
            } else {
                (value << amount, ((value >> (32 - amount)) & 1) != 0)
            }
        }
        1 => {
            if amount == 0 {
                (0, (value >> 31) != 0)
            } else {
                (value >> amount, ((value >> (amount - 1)) & 1) != 0)
            }
        }
        2 => {
            if amount == 0 {
                let sign = (value >> 31) != 0;
                (if sign { u32::MAX } else { 0 }, sign)
            } else {
                #[allow(clippy::cast_possible_wrap, clippy::cast_sign_loss)]
                let shifted = ((value as i32) >> amount) as u32;
                (shifted, ((value >> (amount - 1)) & 1) != 0)
            }
        }
        _ => {
            if amount == 0 {
                (((carry_in as u32) << 31) | (value >> 1), (value & 1) != 0)
            } else {
                let shifted = value.rotate_right(amount);
                (shifted, (shifted >> 31) != 0)
            }
        }
    }
}

/// Pure add-with-carry returning `(result, carry_out, overflow)`.
const fn add_with_carry(lhs: u32, rhs: u32, carry_in: bool) -> (u32, bool, bool) {
    let sum = (lhs as u64) + (rhs as u64) + (carry_in as u64);
    #[allow(clippy::cast_possible_truncation)]
    let result = sum as u32;
    let carry_out = (sum >> 32) != 0;
    let overflow = ((!(lhs ^ rhs)) & (lhs ^ result) & FLAG_N) != 0;
    (result, carry_out, overflow)
}

/// Evaluates the exact `NZCV` flags produced by a pure ARM7DI test/compare
/// instruction (`TST`, `TEQ`, `CMP`, `CMN`) with `S=1`, `Rd_field=0`, and no
/// register-controlled shift. Returns `None` if `word` is not such an instruction.
fn simulate_pure_compare_flags<H: AicaArmHost>(host: &H, word: u32, cpsr: u32) -> Option<u32> {
    let class = classify_arm7di_op(word);
    if !matches!(class, AicaArmOpClass::DpImm | AicaArmOpClass::DpReg) {
        return None;
    }
    if !eval_arm_condition((word >> 28) as u8, cpsr) {
        return None;
    }
    // Must set flags (S=1), not write PC/restore PSR (Rd=0), and have no reg shift.
    if (word & (1 << 20)) == 0 || ((word >> 12) & 0xF) != 0 {
        return None;
    }
    if class == AicaArmOpClass::DpReg && (word & 0x10) != 0 {
        return None;
    }
    let opcode = (word >> 21) & 0xF;
    if !(8..=11).contains(&opcode) {
        return None;
    }
    let rn = ((word >> 16) & 0xF) as usize;
    if rn == 15 {
        return None;
    }
    let left = host.reg(rn);
    let carry_in = (cpsr & FLAG_C) != 0;
    let v_in = (cpsr & FLAG_V) != 0;

    let (right, shifter_carry) = if class == AicaArmOpClass::DpImm {
        let value = (word & 0xFF).rotate_right(((word >> 8) & 0xF) * 2);
        let sc = if (word & 0xF00) == 0 {
            carry_in
        } else {
            (value >> 31) != 0
        };
        (value, sc)
    } else {
        let rm = (word & 0xF) as usize;
        if rm == 15 {
            return None;
        }
        shift_imm_arm((word >> 5) & 3, host.reg(rm), (word >> 7) & 31, carry_in)
    };

    let (value, carry_out, overflow) = match opcode {
        8 => (left & right, shifter_carry, v_in),
        9 => (left ^ right, shifter_carry, v_in),
        10 => add_with_carry(left, !right, true),
        11 => add_with_carry(left, right, false),
        _ => return None,
    };

    let nzcv = (value & FLAG_N)
        | (u32::from(value == 0) * FLAG_Z)
        | (u32::from(carry_out) * FLAG_C)
        | (u32::from(overflow) * FLAG_V);
    Some(nzcv)
}

const IDLE_SELF_BRANCH_CYCLES: NonZeroU64 = NonZeroU64::new(3).unwrap();
const IDLE_FLAG_WAIT_CYCLES: NonZeroU64 = NonZeroU64::new(4).unwrap();
const IDLE_MAILBOX_POLL_CYCLES: NonZeroU64 = NonZeroU64::new(7).unwrap();

fn detect_mailbox_poll<H: AicaArmHost>(
    host: &H,
    pc: u32,
    cpsr: u32,
    d0: AicaArmDecodedOp,
    w0: u32,
    w1: u32,
) -> Option<IdleLoopMatch> {
    let geometry = host.geometry();
    let ArmTarget::Memory(phys2) = ArmTarget::of_with(pc.wrapping_add(8), geometry) else {
        return None;
    };
    let ArmTarget::Memory(_) = ArmTarget::of_with(pc.wrapping_add(12), geometry) else {
        return None;
    };
    let ArmTarget::Memory(_) = ArmTarget::of_with(pc.wrapping_add(16), geometry) else {
        return None;
    };

    if d0.class != AicaArmOpClass::Single
        || d0.is_store
        || !eval_arm_condition(d0.cond, cpsr)
        // Immediate offset (bit 25 == 0), pre-indexed (bit 24 == 1), no writeback (bit 21 == 0).
        || (w0 & (1 << 25)) != 0
        || (w0 & (1 << 24)) == 0
        || (w0 & (1 << 21)) != 0
        || d0.rd == 15
        || d0.rn == 15
        || d0.rd == d0.rn
    {
        return None;
    }

    let base = host.reg(usize::from(d0.rn));
    let imm12 = w0 & 0xFFF;
    let addr = if (w0 & (1 << 23)) != 0 {
        base.wrapping_add(imm12)
    } else {
        base.wrapping_sub(imm12)
    };
    // Strictly wave RAM only — NEVER collapse an MMIO or open-bus poll.
    let ArmTarget::Memory(mailbox_phys_addr) = ArmTarget::of_with(addr, geometry) else {
        return None;
    };
    let loaded = if d0.is_byte {
        u32::from(host.peek_sound_ram_byte(mailbox_phys_addr))
    } else {
        host.peek_sound_ram_word(mailbox_phys_addr & !3)
            .rotate_right(8 * (addr & 3))
    };
    // Fixed-point guard: `Rd` already holds `loaded` (after iteration 0).
    if host.reg(usize::from(d0.rd)) != loaded {
        return None;
    }
    let expected_flags = simulate_pure_compare_flags(host, w1, cpsr)?;
    if expected_flags != (cpsr & FLAGS_MASK) {
        return None;
    }
    let w2 = host.peek_sound_ram_word(phys2);
    let d2 = decode_arm7di_op(pc.wrapping_add(8), phys2, w2);
    if d2.is_branch
        && !d2.is_link_branch
        && d2.branch_target == pc
        && eval_arm_condition(d2.cond, cpsr)
    {
        return Some(IdleLoopMatch {
            kind: IdleLoopKind::MailboxPoll { mailbox_phys_addr },
            hint: IdleLoopHint {
                loop_cycles: IDLE_MAILBOX_POLL_CYCLES,
                instructions_per_iter: 3,
                next_pc: u64::from(pc),
            },
            transfers_per_iter: 6,
            last_insn_pc: pc.wrapping_add(8),
            last_op: w2,
            target_pc: pc,
        });
    }
    None
}

/// Detects a provably pure, side-effect-free ARM7DI idle loop at the host's
/// current PC (ADR-0095 §2.5, `AICA-18`).
///
/// Recognised proved patterns:
/// 1. `B .` (`3` cycles, `1` instruction, `3` transfers per iteration).
/// 2. `LDR[B] Rd, [Rn, #±imm]` (wave RAM only, no writeback) +
///    `CMP`/`TST`/`TEQ`/`CMN` + `B<cc> loop` (`7` cycles, `3` instructions,
///    `6` transfers per iteration), verified at register and flag fixed point.
/// 3. `CMP`/`TST`/`TEQ`/`CMN` + `B<cc> loop` (`4` cycles, `2` instructions,
///    `4` transfers per iteration), verified at flag fixed point.
#[must_use]
pub fn detect_aica_idle_loop<H: AicaArmHost>(host: &H) -> Option<IdleLoopMatch> {
    if host.arm_reset()
        || !host.at_instruction_boundary()
        || host.has_unmasked_interrupt()
        || !host.memory_readable()
    {
        return None;
    }
    let cpsr = host.cpsr();
    // Stay strictly in 32-bit ARM modes.
    if (cpsr & 0x10) == 0 {
        return None;
    }
    let pc = host.pc()?;
    if (pc & 3) != 0 {
        return None;
    }
    let geometry = host.geometry();
    let ArmTarget::Memory(phys0) = ArmTarget::of_with(pc, geometry) else {
        return None;
    };
    let ArmTarget::Memory(phys1) = ArmTarget::of_with(pc.wrapping_add(4), geometry) else {
        return None;
    };
    let ArmTarget::Memory(_) = ArmTarget::of_with(pc.wrapping_add(8), geometry) else {
        return None;
    };

    let w0 = host.peek_sound_ram_word(phys0);
    let w1 = host.peek_sound_ram_word(phys1);
    let pipe = host.pipe();
    // Guarantee the prefetched 3-stage pipeline is coherent with wave RAM.
    if pipe[0] != w0 || pipe[1] != w1 {
        return None;
    }

    // Pattern 1: tight self-branch `B .` (bit 24 == 0 -> not BL).
    let d0 = decode_arm7di_op(pc, phys0, w0);
    if d0.is_branch
        && !d0.is_link_branch
        && d0.branch_target == pc
        && eval_arm_condition(d0.cond, cpsr)
    {
        return Some(IdleLoopMatch {
            kind: IdleLoopKind::SelfBranch,
            hint: IdleLoopHint {
                loop_cycles: IDLE_SELF_BRANCH_CYCLES,
                instructions_per_iter: 1,
                next_pc: u64::from(pc),
            },
            transfers_per_iter: 3,
            last_insn_pc: pc,
            last_op: w0,
            target_pc: pc,
        });
    }

    // Pattern 3: 2-instruction `CMP`/`TST`/`TEQ`/`CMN` + `B<cc> pc`.
    if let ArmTarget::Memory(_) = ArmTarget::of_with(pc.wrapping_add(12), geometry) {
        if let Some(expected_flags) = simulate_pure_compare_flags(host, w0, cpsr) {
            if expected_flags == (cpsr & FLAGS_MASK) {
                let d1 = decode_arm7di_op(pc.wrapping_add(4), phys1, w1);
                if d1.is_branch
                    && !d1.is_link_branch
                    && d1.branch_target == pc
                    && eval_arm_condition(d1.cond, cpsr)
                {
                    return Some(IdleLoopMatch {
                        kind: IdleLoopKind::FlagWait,
                        hint: IdleLoopHint {
                            loop_cycles: IDLE_FLAG_WAIT_CYCLES,
                            instructions_per_iter: 2,
                            next_pc: u64::from(pc),
                        },
                        transfers_per_iter: 4,
                        last_insn_pc: pc.wrapping_add(4),
                        last_op: w1,
                        target_pc: pc,
                    });
                }
            }
        }
    }

    // Pattern 2: 3-instruction sound-RAM mailbox poll.
    detect_mailbox_poll(host, pc, cpsr, d0, w0, w1)
}

/// Checks whether a store instruction (`STR`/`STRB`/`STM`/`SWP`) about to
/// execute will write into a wave RAM page covered by `active_span`.
fn store_targets_active_block<H: AicaArmHost>(
    host: &H,
    op: &AicaArmDecodedOp,
    active_span: PageSpan,
    page_shift: u8,
) -> bool {
    if !op.is_store || !eval_arm_condition(op.cond, host.cpsr()) || !host.memory_writable() {
        return false;
    }
    let geometry = host.geometry();
    let word = op.word;
    let base = if op.rn == 15 {
        (op.pc & !3).wrapping_add(8)
    } else {
        host.reg(usize::from(op.rn))
    };

    match op.class {
        AicaArmOpClass::Single => {
            let offset = if (word & (1 << 25)) != 0 {
                let rm_val = if op.rm == 15 {
                    (op.pc & !3).wrapping_add(8)
                } else {
                    host.reg(usize::from(op.rm))
                };
                shift_imm_arm(
                    (word >> 5) & 3,
                    rm_val,
                    (word >> 7) & 31,
                    (host.cpsr() & FLAG_C) != 0,
                )
                .0
            } else {
                word & 0xFFF
            };
            let updated = if (word & (1 << 23)) != 0 {
                base.wrapping_add(offset)
            } else {
                base.wrapping_sub(offset)
            };
            let addr = if (word & (1 << 24)) != 0 {
                updated
            } else {
                base
            };
            if let ArmTarget::Memory(phys) = ArmTarget::of_with(addr, geometry) {
                let aligned = if op.is_byte { phys } else { phys & !3 };
                active_span.contains_page(u64::from(aligned) >> page_shift)
            } else {
                false
            }
        }
        AicaArmOpClass::Swp => {
            if let ArmTarget::Memory(phys) = ArmTarget::of_with(base, geometry) {
                let aligned = if op.is_byte { phys } else { phys & !3 };
                active_span.contains_page(u64::from(aligned) >> page_shift)
            } else {
                false
            }
        }
        AicaArmOpClass::Block => {
            let list = (word & 0xFFFF) as u16;
            let count = if list == 0 { 1 } else { list.count_ones() };
            let span_bytes = if list == 0 { 64 } else { 4 * count };
            let up = (word & (1 << 23)) != 0;
            let pre = (word & (1 << 24)) != 0;
            let first = if up {
                base
            } else {
                base.wrapping_sub(span_bytes)
            };
            let mut addr = first.wrapping_add(4 * u32::from(pre == up));
            for _ in 0..count {
                if let ArmTarget::Memory(phys) = ArmTarget::of_with(addr, geometry) {
                    if active_span.contains_page(u64::from(phys & !3) >> page_shift) {
                        return true;
                    }
                }
                addr = addr.wrapping_add(4);
            }
            false
        }
        _ => false,
    }
}

/// Transient Play block-execution engine for the AICA ARM7DI (`AICA-18`).
///
/// Owns [`CodePageTracker`], bounded [`BlockCache<AicaArmBlock>`],
/// [`BlockDriver`], and runtime telemetry. Strictly excluded from savestates;
/// call [`Self::on_state_restore`] after loading a state or rewind snapshot.
#[derive(Clone, Debug)]
pub struct AicaArmPlayEngine {
    config: AicaPlayConfig,
    tracker: CodePageTracker,
    cache: BlockCache<AicaArmBlock>,
    driver: BlockDriver,
    stats: AicaPlayStats,
    forced_fallback: Option<FallbackReason>,
    /// Entry PC of the immediately preceding concrete self-looping block,
    /// proving that internal core transfer state (`TransferContext`) has
    /// already converged for mailbox-poll idle collapse.
    primed_idle_pc: Option<u32>,
}

impl Default for AicaArmPlayEngine {
    fn default() -> Self {
        Self::new(AicaPlayConfig::default())
    }
}

impl AicaArmPlayEngine {
    /// Creates a new engine with `config`.
    ///
    /// # Panics
    /// Panics if `config.page_shift < 2` or `config.page_shift > CodePageTracker::MAX_PAGE_SHIFT`.
    #[must_use]
    pub fn new(config: AicaPlayConfig) -> Self {
        assert!(
            config.page_shift >= 2 && config.page_shift <= CodePageTracker::MAX_PAGE_SHIFT,
            "page_shift {} must be in 2..={}",
            config.page_shift,
            CodePageTracker::MAX_PAGE_SHIFT
        );
        let cap = if config.enabled {
            config.cache_capacity
        } else {
            0
        };
        Self {
            config,
            tracker: CodePageTracker::new(config.page_shift),
            cache: BlockCache::new(cap, config.eviction_policy),
            driver: BlockDriver::new(),
            stats: AicaPlayStats::default(),
            forced_fallback: None,
            primed_idle_pc: None,
        }
    }

    /// Returns the engine configuration.
    #[must_use]
    pub const fn config(&self) -> AicaPlayConfig {
        self.config
    }

    /// Returns whether Play block execution is enabled.
    #[must_use]
    pub const fn is_enabled(&self) -> bool {
        self.config.enabled
    }

    /// Returns runtime engine telemetry (transient only).
    #[must_use]
    pub const fn stats(&self) -> AicaPlayStats {
        self.stats
    }

    /// Returns underlying [`BlockCache`] telemetry.
    #[must_use]
    pub const fn cache_stats(&self) -> CacheStats {
        self.cache.stats()
    }

    /// Number of currently cached decoded blocks.
    #[must_use]
    pub fn cached_block_count(&self) -> usize {
        self.cache.len()
    }

    /// Borrows the code-page invalidation tracker.
    #[must_use]
    pub const fn tracker(&self) -> &CodePageTracker {
        &self.tracker
    }

    /// Borrows the block cache for inspection or consistency checks.
    #[must_use]
    pub const fn cache(&self) -> &BlockCache<AicaArmBlock> {
        &self.cache
    }

    /// Borrows the enforcing [`BlockDriver`].
    #[must_use]
    pub const fn driver(&self) -> &BlockDriver {
        &self.driver
    }

    /// Arms or clears deterministic forced-guard-failure fallback (ADR-0095 §4.4).
    pub fn set_forced_fallback(&mut self, reason: Option<FallbackReason>) {
        self.forced_fallback = reason;
    }

    /// Returns the currently armed forced fallback, if any.
    #[must_use]
    pub const fn forced_fallback(&self) -> Option<FallbackReason> {
        self.forced_fallback
    }

    /// Computes the canonical [`BlockKey`] for `host`'s current architectural state.
    #[must_use]
    pub fn key_for_host<H: AicaArmHost>(&self, host: &H) -> BlockKey {
        let pc = host.pc().unwrap_or(0);
        let mode = pack_arm_mode(
            host.cpsr(),
            host.arm_reset(),
            host.at_instruction_boundary(),
            host.memory_readable(),
            host.memory_writable(),
        );
        let epoch = match ArmTarget::of_with(pc, host.geometry()) {
            ArmTarget::Memory(phys) => {
                let page = self.tracker.page_index(u64::from(phys));
                self.tracker.effective_epoch(page, 0).get()
            }
            ArmTarget::Register(_) | ArmTarget::Open => self.tracker.global_epoch().get(),
        };
        BlockKey::physical(u64::from(pc), mode, epoch)
    }

    /// Surgically invalidates code pages touched by an ARM7DI write to wave RAM
    /// at `[addr, addr + len)`.
    pub fn notify_arm_ram_write(&mut self, addr: u32, len: u32) -> usize {
        let removed = self.invalidate_wrapped_ram_range(addr, len);
        if len > 0 {
            self.primed_idle_pc = None;
            self.stats.arm_write_invalidations =
                self.stats.arm_write_invalidations.saturating_add(1);
        }
        removed
    }

    /// Surgically invalidates code pages touched by a host SH-4 or DMA write to
    /// AICA wave RAM at `[addr, addr + len)`.
    pub fn notify_host_ram_write(&mut self, addr: u32, len: u32) -> usize {
        let removed = self.invalidate_wrapped_ram_range(addr, len);
        if len > 0 {
            self.primed_idle_pc = None;
            self.stats.host_write_invalidations =
                self.stats.host_write_invalidations.saturating_add(1);
        }
        removed
    }

    /// Invalidates all cached blocks on `ARM_RESET` transitions (`2C00` bit 0).
    pub fn notify_arm_reset_change(&mut self, _held_in_reset: bool) -> usize {
        self.invalidate_all()
    }

    /// Performs a full cache flush and global epoch bump.
    pub fn invalidate_all(&mut self) -> usize {
        let removed = self.cache.invalidate_all(&mut self.tracker);
        self.primed_idle_pc = None;
        self.stats.reset_flushes = self.stats.reset_flushes.saturating_add(1);
        removed
    }

    /// Clears all transient caches, epochs, and driver counters after loading
    /// a savestate or rewind checkpoint (ADR-0095 §3.4).
    pub fn on_state_restore(&mut self) {
        self.cache.clear();
        self.tracker.reset();
        self.driver = BlockDriver::new();
        self.forced_fallback = None;
        self.primed_idle_pc = None;
        self.stats.state_restore_flushes = self.stats.state_restore_flushes.saturating_add(1);
    }

    /// Resets the engine completely (power-on or hard reset).
    pub fn reset(&mut self) {
        self.cache.clear();
        self.tracker.reset();
        self.driver = BlockDriver::new();
        self.stats = AicaPlayStats::default();
        self.forced_fallback = None;
        self.primed_idle_pc = None;
    }

    /// Executes one scheduled Play block step against `host` within `budget`,
    /// enforced by [`BlockDriver`].
    ///
    /// # Errors
    /// Returns [`ScheduleError`] only if a host violates the cycle or timestamp
    /// contract (infallible for well-formed hosts).
    pub fn step<H: AicaArmHost>(
        &mut self,
        host: &mut H,
        budget: BlockBudget,
    ) -> Result<ScheduledStep, ScheduleError<Infallible>> {
        let mut driver = self.driver;
        let result = {
            let mut exec = AicaArmBlockExecutor::new(self, host);
            driver.step(&mut exec, budget)
        };
        self.driver = driver;
        result
    }

    /// Borrows an [`AicaArmBlockExecutor`] implementing [`BlockScheduler`] for
    /// callers driving their own [`BlockDriver`].
    pub fn executor<'a, H: AicaArmHost>(
        &'a mut self,
        host: &'a mut H,
    ) -> AicaArmBlockExecutor<'a, H> {
        AicaArmBlockExecutor::new(self, host)
    }

    fn invalidate_wrapped_ram_range(&mut self, addr: u32, len: u32) -> usize {
        if len == 0 {
            return 0;
        }
        let ram_bytes = self.config.geometry.bytes();
        if len >= ram_bytes {
            return self.cache.invalidate_all(&mut self.tracker);
        }
        let start = self.config.geometry.wrap(addr);
        let tail = ram_bytes - start;
        if len <= tail {
            self.cache
                .invalidate_write(&mut self.tracker, u64::from(start), u64::from(len))
        } else {
            let first =
                self.cache
                    .invalidate_write(&mut self.tracker, u64::from(start), u64::from(tail));
            let second = self
                .cache
                .invalidate_write(&mut self.tracker, 0, u64::from(len - tail));
            first + second
        }
    }
}

/// [`BlockScheduler`] adapter binding an [`AicaArmPlayEngine`] to an
/// [`AicaArmHost`].
pub struct AicaArmBlockExecutor<'a, H: AicaArmHost> {
    engine: &'a mut AicaArmPlayEngine,
    host: &'a mut H,
}

impl<'a, H: AicaArmHost> AicaArmBlockExecutor<'a, H> {
    /// Creates an executor borrowing `engine` and `host`.
    pub fn new(engine: &'a mut AicaArmPlayEngine, host: &'a mut H) -> Self {
        Self { engine, host }
    }

    /// Exact operand value for `Rs` in `MUL`/`MLA` (when `Rs == R15`, ARM7DI
    /// reads `PC + 12`, matching `crates/top-arm/src/armv3/execute.rs:276-289`).
    fn rs_operand_value(&self, pc: u32, rs: u8) -> u32 {
        if rs == 15 {
            (pc & !3).wrapping_add(12)
        } else {
            self.host.reg(usize::from(rs))
        }
    }

    /// Exact cycle cost of the next Exact step (instruction, pending interrupt,
    /// or post-reset initial pipeline refill + first instruction).
    fn next_exact_step_cycles(&self) -> Option<u64> {
        if self.host.arm_reset() {
            return None;
        }
        if !self.host.at_instruction_boundary() {
            // Immediately after ARM_RESET release: 2-cycle initial refill + first instruction.
            let pc = self.host.pc()?;
            let word = match ArmTarget::of_with(pc, self.host.geometry()) {
                ArmTarget::Memory(phys) if self.host.memory_readable() => {
                    self.host.peek_sound_ram_word(phys)
                }
                _ => 0,
            };
            let decoded = decode_arm7di_op(pc, pc, word);
            let rs_val = self.rs_operand_value(pc, decoded.rs);
            return Some(2 + exact_instruction_cycles(&decoded, self.host.cpsr(), rs_val));
        }
        if self.host.has_unmasked_interrupt() {
            // ARM7DI FIQ/IRQ vector entry: 2S + 1N = 3 cycles.
            return Some(3);
        }
        let pc = self.host.pc()?;
        let word = self.host.pipe()[0];
        let decoded = decode_arm7di_op(pc, pc, word);
        let rs_val = self.rs_operand_value(pc, decoded.rs);
        Some(exact_instruction_cycles(&decoded, self.host.cpsr(), rs_val))
    }
}

impl<H: AicaArmHost> BlockScheduler for AicaArmBlockExecutor<'_, H> {
    type Error = Infallible;

    fn current_key(&self) -> BlockKey {
        self.engine.key_for_host(self.host)
    }

    fn detect_idle_loop(&self, _key: BlockKey, budget: BlockBudget) -> Option<IdleLoopHint> {
        if !self.engine.config.enabled
            || !self.engine.config.allow_idle_collapse
            || !budget.allow_idle_collapse
        {
            return None;
        }
        let matched = detect_aica_idle_loop(self.host)?;
        // A mailbox-poll loop performs a memory load (`LDR`/`LDRB`), which
        // updates internal `TransferContext.{addr, base, value}` even when the
        // architectural destination register and CPSR flags already match.
        // Require one concrete full iteration of the loop first so raw core
        // savestate fields are provably at their exact fixed point.
        if matches!(matched.kind, IdleLoopKind::MailboxPoll { .. })
            && self.engine.primed_idle_pc != Some(matched.target_pc)
        {
            return None;
        }
        let skipped = matched
            .hint
            .collapse_cycles_within(budget.max_cycles, budget.max_instructions);
        if skipped == 0 {
            return None;
        }
        Some(matched.hint)
    }

    fn advance_idle(
        &mut self,
        hint: IdleLoopHint,
        cycles_skipped: u64,
        budget: BlockBudget,
    ) -> Result<BlockStepOutcome, Self::Error> {
        let key = self.current_key();
        let Some(matched) = detect_aica_idle_loop(self.host) else {
            return Ok(BlockStepOutcome::fallback(
                key,
                budget,
                FallbackReason::GuardFailed,
            ));
        };
        if matched.hint != hint {
            return Ok(BlockStepOutcome::fallback(
                key,
                budget,
                FallbackReason::GuardFailed,
            ));
        }

        let clamped_cycles = matched.hint.collapse_cycles_within(
            cycles_skipped.min(budget.max_cycles),
            budget.max_instructions,
        );
        if clamped_cycles == 0 {
            return Ok(BlockStepOutcome::fallback(
                key,
                budget,
                FallbackReason::GuardFailed,
            ));
        }

        let iters = clamped_cycles / matched.hint.loop_cycles.get();
        let retired = u32::try_from(iters * u64::from(matched.hint.instructions_per_iter))
            .unwrap_or(u32::MAX);
        #[allow(clippy::cast_possible_truncation)]
        let transfers = (iters.wrapping_mul(u64::from(matched.transfers_per_iter))) as u32;

        self.host.advance_idle(
            clamped_cycles,
            transfers,
            matched.last_insn_pc,
            matched.last_op,
            matched.target_pc,
        );

        self.engine.stats.idle_collapses = self.engine.stats.idle_collapses.saturating_add(1);
        self.engine.stats.idle_cycles_skipped = self
            .engine
            .stats
            .idle_cycles_skipped
            .saturating_add(clamped_cycles);
        self.engine.stats.instructions_retired = self
            .engine
            .stats
            .instructions_retired
            .saturating_add(u64::from(retired));

        let end_time = budget.end_time(clamped_cycles).unwrap_or(budget.start);
        Ok(BlockStepOutcome {
            key,
            next_pc: matched.hint.next_pc,
            cycles_consumed: clamped_cycles,
            instructions_retired: retired,
            end_time,
            exit: BlockExit::IdleWait {
                cycles_skipped: clamped_cycles,
            },
            committed_side_effects: false,
        })
    }

    fn forced_fallback_reason(&self, _key: BlockKey, _step_index: u64) -> Option<FallbackReason> {
        self.engine.forced_fallback
    }

    #[allow(clippy::too_many_lines)]
    fn execute_block(
        &mut self,
        key: BlockKey,
        budget: BlockBudget,
    ) -> Result<BlockStepOutcome, Self::Error> {
        // Master off-switch: delegate cleanly to Exact without side effects.
        if !self.engine.config.enabled {
            return Ok(BlockStepOutcome::fallback(
                key,
                budget,
                FallbackReason::GuardFailed,
            ));
        }

        // Pre-side-effect guards: reset, non-boundary, 26-bit mode, pending IRQ/FIQ.
        if self.host.arm_reset()
            || !self.host.at_instruction_boundary()
            || (self.host.cpsr() & 0x10) == 0
        {
            return Ok(BlockStepOutcome::fallback(
                key,
                budget,
                FallbackReason::ModeChange,
            ));
        }
        if self.host.has_unmasked_interrupt() {
            return Ok(BlockStepOutcome::fallback(
                key,
                budget,
                FallbackReason::PendingFault,
            ));
        }

        let Some(entry_pc) = self.host.pc() else {
            return Ok(BlockStepOutcome::fallback(
                key,
                budget,
                FallbackReason::ModeChange,
            ));
        };
        if !self.host.memory_readable() {
            return Ok(BlockStepOutcome::fallback(
                key,
                budget,
                FallbackReason::UnmappedOrMmioFetch,
            ));
        }
        let ArmTarget::Memory(entry_phys_pc) =
            ArmTarget::of_with(entry_pc & !3, self.host.geometry())
        else {
            // Never cache MMIO (`>= 0x0080_0000`) or open bus!
            return Ok(BlockStepOutcome::fallback(
                key,
                budget,
                FallbackReason::UnmappedOrMmioFetch,
            ));
        };

        // Guard ARM7DI 3-stage pipeline prefetch lag against live wave RAM:
        // if an earlier store modified `entry_pc` while it was already in the
        // pipeline, fall back to Exact cleanly before touching any state.
        let live_word0 = self.host.peek_sound_ram_word(entry_phys_pc);
        if self.host.pipe()[0] != live_word0 {
            return Ok(BlockStepOutcome::fallback(
                key,
                budget,
                FallbackReason::SelfModifyingCode,
            ));
        }

        // Look up or compile & cache straight-line sound-RAM block.
        let block = if let Some(cached) = self.engine.cache.get(&key) {
            cached.clone()
        } else {
            let Some(compiled) = decode_sound_ram_block(
                self.host,
                entry_pc,
                self.engine.config.page_shift,
                self.engine.config.max_block_instructions,
            ) else {
                return Ok(BlockStepOutcome::fallback(
                    key,
                    budget,
                    FallbackReason::UnmappedOrMmioFetch,
                ));
            };
            self.engine.stats.blocks_compiled = self.engine.stats.blocks_compiled.saturating_add(1);
            let _ = self
                .engine
                .cache
                .insert(key, compiled.span, compiled.clone());
            compiled
        };

        let mut consumed = 0_u64;
        let mut retired = 0_u32;
        let mut committed = false;
        let mut exit = BlockExit::BudgetExhausted;
        let page_shift = self.engine.config.page_shift;
        let arm_writes_before = self.engine.stats.arm_write_invalidations;
        let host_writes_before = self.engine.stats.host_write_invalidations;

        for op in &block.ops {
            if self.host.has_unmasked_interrupt() {
                if retired == 0 {
                    return Ok(BlockStepOutcome::fallback(
                        key,
                        budget,
                        FallbackReason::PendingFault,
                    ));
                }
                break;
            }

            // Guard ARM7DI 3-stage pipeline prefetch lag against live wave RAM
            // for every instruction in the block.
            if self.host.pipe()[0] != self.host.peek_sound_ram_word(op.phys_pc) {
                if retired == 0 {
                    return Ok(BlockStepOutcome::fallback(
                        key,
                        budget,
                        FallbackReason::SelfModifyingCode,
                    ));
                }
                break;
            }

            let cpsr = self.host.cpsr();
            let will_execute = eval_arm_condition(op.cond, cpsr);

            if will_execute {
                if matches!(
                    op.class,
                    AicaArmOpClass::Undefined | AicaArmOpClass::Coprocessor
                ) {
                    if retired == 0 {
                        return Ok(BlockStepOutcome::fallback(
                            key,
                            budget,
                            FallbackReason::UnsupportedInstruction,
                        ));
                    }
                    break;
                }
                if op.changes_mode_or_psr_control {
                    if retired == 0 {
                        return Ok(BlockStepOutcome::fallback(
                            key,
                            budget,
                            FallbackReason::ModeChange,
                        ));
                    }
                    break;
                }
                if store_targets_active_block(self.host, op, block.span, page_shift) {
                    if retired == 0 {
                        return Ok(BlockStepOutcome::fallback(
                            key,
                            budget,
                            FallbackReason::SelfModifyingCode,
                        ));
                    }
                    break;
                }
            }

            let rs_val = self.rs_operand_value(op.pc, op.rs);
            let cost = exact_instruction_cycles(op, cpsr, rs_val);
            if consumed.saturating_add(cost) > budget.max_cycles
                || retired >= budget.max_instructions
            {
                break;
            }

            let step = self.host.step_decoded_instruction(op);
            consumed = consumed.saturating_add(step.cycles);
            if step.retired {
                retired = retired.saturating_add(1);
                committed = true;
            } else if step.exception_vector.is_some() || step.cycles > 0 {
                committed = true;
            }

            if let Some((phys_addr, byte_len)) = step.arm_ram_write {
                let _ = self.engine.notify_arm_ram_write(phys_addr, byte_len);
            }
            if let Some((phys_addr, byte_len)) = step.dma_ram_write {
                let _ = self.engine.notify_host_ram_write(phys_addr, byte_len);
            }

            if let Some(vector) = step.exception_vector {
                exit = BlockExit::Exception { vector };
                break;
            }
            if let Some(mmio_addr) = step.mmio_address {
                self.engine.stats.device_syncs = self.engine.stats.device_syncs.saturating_add(1);
                exit = BlockExit::DeviceSync {
                    address: u64::from(mmio_addr),
                };
                break;
            }
            if step.nonsequential_pc || (will_execute && (op.is_branch || op.writes_pc)) {
                exit = BlockExit::Branch {
                    target: u64::from(self.host.pc().unwrap_or(0)),
                };
                break;
            }
            if will_execute && op.is_store {
                break;
            }
        }

        // Track whether this concrete block completed a clean self-loop back
        // to its own entry PC (proving internal load TransferContext parity).
        if committed {
            self.engine.primed_idle_pc = match exit {
                BlockExit::Branch { target }
                    if target == u64::from(block.entry_pc)
                        && self.engine.stats.arm_write_invalidations == arm_writes_before
                        && self.engine.stats.host_write_invalidations == host_writes_before =>
                {
                    Some(block.entry_pc)
                }
                _ => None,
            };
        }

        if retired > 0 {
            self.engine.stats.blocks_executed = self.engine.stats.blocks_executed.saturating_add(1);
            self.engine.stats.instructions_retired = self
                .engine
                .stats
                .instructions_retired
                .saturating_add(u64::from(retired));
        }

        let end_time = budget.end_time(consumed).unwrap_or(budget.start);
        Ok(BlockStepOutcome {
            key,
            next_pc: u64::from(self.host.pc().unwrap_or(0)),
            cycles_consumed: consumed,
            instructions_retired: retired,
            end_time,
            exit,
            committed_side_effects: committed,
        })
    }

    fn step_exact_fallback(
        &mut self,
        _reason: FallbackReason,
        budget: BlockBudget,
    ) -> Result<BlockStepOutcome, Self::Error> {
        let key = self.current_key();
        self.engine.stats.exact_fallbacks = self.engine.stats.exact_fallbacks.saturating_add(1);

        let Some(next_cost) = self.next_exact_step_cycles() else {
            return Ok(BlockStepOutcome {
                key,
                next_pc: u64::from(self.host.pc().unwrap_or(0)),
                cycles_consumed: 0,
                instructions_retired: 0,
                end_time: budget.start,
                exit: BlockExit::BudgetExhausted,
                committed_side_effects: false,
            });
        };

        if next_cost > budget.max_cycles || budget.max_instructions == 0 {
            return Ok(BlockStepOutcome {
                key,
                next_pc: u64::from(self.host.pc().unwrap_or(0)),
                cycles_consumed: 0,
                instructions_retired: 0,
                end_time: budget.start,
                exit: BlockExit::BudgetExhausted,
                committed_side_effects: false,
            });
        }

        let step = self.host.step_exact_instruction();
        self.engine.primed_idle_pc = None;
        if let Some((phys_addr, byte_len)) = step.arm_ram_write {
            let _ = self.engine.notify_arm_ram_write(phys_addr, byte_len);
        }
        if let Some((phys_addr, byte_len)) = step.dma_ram_write {
            let _ = self.engine.notify_host_ram_write(phys_addr, byte_len);
        }

        let retired = u32::from(step.retired);
        if retired > 0 {
            self.engine.stats.instructions_retired = self
                .engine
                .stats
                .instructions_retired
                .saturating_add(u64::from(retired));
        }

        let exit = if let Some(vector) = step.exception_vector {
            BlockExit::Exception { vector }
        } else if let Some(mmio_addr) = step.mmio_address {
            self.engine.stats.device_syncs = self.engine.stats.device_syncs.saturating_add(1);
            BlockExit::DeviceSync {
                address: u64::from(mmio_addr),
            }
        } else if step.nonsequential_pc {
            BlockExit::Branch {
                target: u64::from(self.host.pc().unwrap_or(0)),
            }
        } else {
            BlockExit::BudgetExhausted
        };

        let end_time = budget.end_time(step.cycles).unwrap_or(budget.start);
        Ok(BlockStepOutcome {
            key,
            next_pc: u64::from(self.host.pc().unwrap_or(0)),
            cycles_consumed: step.cycles,
            instructions_retired: retired,
            end_time,
            exit,
            committed_side_effects: step.retired
                || step.exception_vector.is_some()
                || step.cycles > 0,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::{AicaArmOpClass, decode_arm7di_op, exact_instruction_cycles};

    #[test]
    fn mul_and_swp_writing_pc_charge_pipeline_refill_surcharge() {
        const CPSR_SVC: u32 = 0x13;

        // MUL r1, r2, r3 vs MUL pc, r2, r3 (Rd is bits 19:16 on ARMv3 MUL).
        let mul_r1 = decode_arm7di_op(0x100, 0x100, 0xE001_0392);
        let mul_pc = decode_arm7di_op(0x100, 0x100, 0xE00F_0392);
        assert_eq!(mul_r1.class, AicaArmOpClass::Mul);
        assert!(!mul_r1.writes_pc);
        assert_eq!(mul_pc.class, AicaArmOpClass::Mul);
        assert!(mul_pc.writes_pc);
        assert_eq!(exact_instruction_cycles(&mul_r1, CPSR_SVC, 0), 2);
        assert_eq!(exact_instruction_cycles(&mul_pc, CPSR_SVC, 0), 4);
        assert_eq!(exact_instruction_cycles(&mul_r1, CPSR_SVC, 0x100), 6);
        assert_eq!(exact_instruction_cycles(&mul_pc, CPSR_SVC, 0x100), 8);

        // SWP r1, r2, [r0] vs SWP pc, r2, [r0] (Rd is bits 15:12 on SWP).
        let swp_r1 = decode_arm7di_op(0x100, 0x100, 0xE100_1092);
        let swp_pc = decode_arm7di_op(0x100, 0x100, 0xE100_F092);
        assert_eq!(swp_r1.class, AicaArmOpClass::Swp);
        assert!(!swp_r1.writes_pc);
        assert_eq!(swp_pc.class, AicaArmOpClass::Swp);
        assert!(swp_pc.writes_pc);
        assert_eq!(exact_instruction_cycles(&swp_r1, CPSR_SVC, 0), 4);
        assert_eq!(exact_instruction_cycles(&swp_pc, CPSR_SVC, 0), 6);
    }
}
