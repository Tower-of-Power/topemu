// SPDX-License-Identifier: MPL-2.0
//! Folded SH7604 master: issue, exceptions, bus transactions and save/restore.
//!
//! The hardware contract is the crate root header in
//! `crates/top-sh7604/src/lib.rs` (programmer model, exceptions/INTC, board
//! bus and BSC, test expectations and known unknowns); instruction forms in
//! `decode`, slot timing in `pipeline`, cache in `cache`, DMA in `dma`, and
//! the divider/timer/serial peripherals in `peripherals`.
//!
//! A private drain can reuse the interrupt horizon only while the pin
//! samples used by `run_inner` still match the receiver latches. Otherwise
//! `run` observes the pins and returns to the ordinary phase loop. With
//! fast paths disabled every nonempty run observes the pins.

#[path = "block.rs"]
mod block;
#[path = "play.rs"]
mod play;
use crate::decode::Instruction as I;
use crate::pipeline::Decoded;
use crate::ubc::Sample;
use crate::{
    cache::{self, CacheControl},
    isa::{Action, IsaHypotheses, Operand, Registers},
};
pub use play::{Admission, FetchLine, PlayPort, PlayState};
use top_bus::observe::{Sh2Origin, Sh2TraceEvent, Sh2TraceKind};
use top_bus::{Access, AsyncIn, Bus, CycleKind, Finish, Limit, Master, Size, Stop};
use top_state::{MemBlock, StateError, Stateful, pod_enum, pod_struct};
use top_time::SH2_TICKS;

/// A processor-local instant in sevenths of an SH7604 clock.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct ProcessorTime {
    pub edge: u64,
}
pod_struct!(ProcessorTime { 1 => edge: u64 });

/// CPU and DMAC requests carry the same local stamp, including on retry.
pub type ProcessorRequest = top_bus::StampedCycle<ProcessorTime>;

#[derive(Clone, Copy, Debug)]
#[allow(clippy::struct_excessive_bools)] // Independent hardware hypotheses.
pub struct Config {
    /// U-0184. Floor division instead of truncation toward zero.
    pub divide_floor: bool,
    /// U-0046. Observable partial on early exit.
    pub divide_partial: [u32; 2],
    /// SPEC-QUESTION: with the multiplier clock gated, does MAC still issue
    /// its two operand reads and the associated register postincrements?
    pub stopped_mac_reads: bool,
    pub master: u8,
    /// Bulletin 32. Model peer wait on internal I/O via the board bus table.
    pub io_bus_wait: bool,
    /// U-0185. Access clocks indexed by CPU clock modulo four. Default [11; 4].
    pub frt_access_clocks: [u8; 4],
    /// SPEC-QUESTION: WDT-selected standby stabilization durations (H §14).
    pub standby_wake_clocks: [u32; 8],
    /// U-0026, U-0045, U-0027.
    pub load_source_stalls: bool,
    pub early_mac: bool,
    pub rte_id_stall: bool,
    pub isa: IsaHypotheses,
    /// U-0034.
    pub purge_resets_lru: bool,
    /// U-0033. None samples the most recent external result.
    pub purge_read: Option<u32>,
    /// U-0035. Decode reserved regions as RAM and through aliases.
    pub array_mirrors: bool,
    /// U-0180. Permit another sequential pair during a stretched slot.
    pub prefetch: bool,
    /// U-0180 alternative to P fig. 7.92: RTE fetches one word past its slot.
    pub rte_overrun: bool,
    /// Alternative to the overrun IF drawn for taken conditional branches.
    pub no_branch_overrun: bool,
    /// U-0028 negative control. Permit an interrupt inside a delayed pair.
    pub split_slot: bool,
    /// U-0181. Squash fall-through before posting an ungranted fetch on redirect.
    pub squash_redirect_fetch: bool,
    /// U-0031. Permit external interrupt acknowledge when selected by ICR.
    pub external_vectors: bool,
    /// U-0029. Vectors for the odd IRL codes in ascending level order.
    pub odd_vectors: [u8; 8],
    /// U-0044. Board allows manual reset when NMI is low at release.
    pub manual_reset: bool,
    /// Board selects vectors 8/12 on subsequent external resets, independently
    /// of NMI and on-chip register retention (crates/top-core/src/x32cd/mod.rs notes 6-7).
    pub warm_restart_vectors: bool,
    /// U-0041. WDTOVF is routed to a board input.
    pub watchdog_pin: bool,
    /// U-0042. External break request is wired.
    pub external_break: bool,
    /// U-0057. Board connects serial data and clock.
    pub serial_link: bool,
    /// U-0032. Re-sample the highest pending source when reading the vector.
    pub resample_vector: bool,
    /// U-0048. Consecutive equal IRL samples required.
    pub irl_samples: core::num::NonZeroU8,
}
impl Config {
    fn frt_clocks(&self, edge: u64) -> u16 {
        let phase = (edge / u64::from(SH2_TICKS) % 4) as usize;
        u16::from(self.frt_access_clocks[phase].clamp(3, 12))
    }

    /// Whether this fold implements the requested lockstep hypotheses.
    #[must_use]
    pub fn supports_hypotheses(&self) -> bool {
        !self.prefetch
            && !self.squash_redirect_fetch
            && !self.isa.untaken_slot
            && !self.load_source_stalls
    }
}
/// A short-lived proof about outward actions, never a local scheduling frontier.
/// The pair must clip this prefix at every independently established input/device floor.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PrivatePrefix {
    pub master: u8,
    pub at: u64,
    pub until: u64,
    pub pc: u32,
    pub word: u16,
    pub queue: Option<u32>,
    pub cache_ccr: u8,
    pub fetch_way: Option<(u32, usize)>,
    pub retiring: bool,
    pub idle: bool,
    pub inputs: Inputs,
}

/// The pins as the board samples them for one `run`.
///
/// The receiver counts qualifying edges, including pulses that have ended
/// by the time the processor samples its pins (ADR-0004 §2.3).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Inputs {
    pub reset: AsyncIn,
    /// High when idle. Count edges selected by ICR.NMIE at delivery.
    pub nmi: top_bus::Received,
    pub irl: top_bus::Received,
    /// Count assertions of the active-high external break input.
    pub external_break: top_bus::Received,
}

impl Inputs {
    /// NMI high since power on.
    pub const NMI_HIGH: top_bus::Received = top_bus::Received {
        level: 1,
        since: 0,
        edge_id: 0,
    };

    /// External break inactive since power on.
    pub const BREAK_LOW: top_bus::Received = top_bus::Received {
        level: 0,
        since: 0,
        edge_id: 0,
    };
}
// tablegen: selector
#[derive(Clone, Copy, Debug)]
enum Stage {
    ResetPc,
    ResetSp,
    Idle,
    Fetch,
    Execute,
    Operand,
    StackSr,
    StackPc,
    Vector,
    Prefetch,
    Charge,
    Sleep,
    Held,
    Iack,
    DoubleFault,
    EntryLead,
    VectorGap,
    HandlerGap,
    RefillId,
    Issue,
    OperandFetch,
    OperandLead,
    IdFetch,
    TargetLead,
    TargetFetch,
    SecondOperandFetch,
    SecondOperandEx,
    ExceptionFetch,
    InternalMaFetch,
    InternalMa,
    HandlerFetch,
    HandlerRetire,
    InterruptFetchIack,
}
// Predicates over the continuation are projected together so adding a stage
// requires an explicit row in the same exhaustive dispatch.
#[derive(Clone, Copy)]
#[allow(clippy::struct_excessive_bools)]
struct Properties {
    at_boundary: bool,
    instruction: bool,
    sleeping: bool,
    operand: bool,
    entering_exception: bool,
    prefetch: bool,
    can_skip: bool,
    budgeted: bool,
    stacking_sr: bool,
    fetched_next: Option<Stage>,
    held: bool,
    idle: bool,
    refill: bool,
    issue: bool,
    execute: bool,
    target_fetch: bool,
    target_lead: bool,
    own_if_slot: bool,
    id_fetch: bool,
    sequential_fetch: bool,
    retires_to_idle: bool,
    second_operand_fetch: bool,
}
impl Stage {
    // Every caller reads one field. Inlined, the row folds to a test on the
    // stage; out of line it built the whole row at each of 9 to 16 reads per
    // instruction (review R-SH2perf2).
    const fn is_charge(self) -> bool {
        match self {
            Stage::Charge => true,
            Stage::ResetPc
            | Stage::ResetSp
            | Stage::Idle
            | Stage::Fetch
            | Stage::Execute
            | Stage::Operand
            | Stage::StackSr
            | Stage::StackPc
            | Stage::Vector
            | Stage::Prefetch
            | Stage::Sleep
            | Stage::Held
            | Stage::Iack
            | Stage::DoubleFault
            | Stage::EntryLead
            | Stage::VectorGap
            | Stage::HandlerGap
            | Stage::RefillId
            | Stage::Issue
            | Stage::OperandFetch
            | Stage::OperandLead
            | Stage::IdFetch
            | Stage::TargetLead
            | Stage::TargetFetch
            | Stage::SecondOperandFetch
            | Stage::SecondOperandEx
            | Stage::ExceptionFetch
            | Stage::InternalMaFetch
            | Stage::InternalMa
            | Stage::HandlerFetch
            | Stage::HandlerRetire
            | Stage::InterruptFetchIack => false,
        }
    }

    const fn is_idle(self) -> bool {
        match self {
            Stage::Idle => true,
            Stage::ResetPc
            | Stage::ResetSp
            | Stage::Fetch
            | Stage::Execute
            | Stage::Operand
            | Stage::StackSr
            | Stage::StackPc
            | Stage::Vector
            | Stage::Prefetch
            | Stage::Charge
            | Stage::Sleep
            | Stage::Held
            | Stage::Iack
            | Stage::DoubleFault
            | Stage::EntryLead
            | Stage::VectorGap
            | Stage::HandlerGap
            | Stage::RefillId
            | Stage::Issue
            | Stage::OperandFetch
            | Stage::OperandLead
            | Stage::IdFetch
            | Stage::TargetLead
            | Stage::TargetFetch
            | Stage::SecondOperandFetch
            | Stage::SecondOperandEx
            | Stage::ExceptionFetch
            | Stage::InternalMaFetch
            | Stage::InternalMa
            | Stage::HandlerFetch
            | Stage::HandlerRetire
            | Stage::InterruptFetchIack => false,
        }
    }

    const fn is_issue(self) -> bool {
        match self {
            Stage::Issue => true,
            Stage::ResetPc
            | Stage::ResetSp
            | Stage::Idle
            | Stage::Fetch
            | Stage::Execute
            | Stage::Operand
            | Stage::StackSr
            | Stage::StackPc
            | Stage::Vector
            | Stage::Prefetch
            | Stage::Charge
            | Stage::Sleep
            | Stage::Held
            | Stage::Iack
            | Stage::DoubleFault
            | Stage::EntryLead
            | Stage::VectorGap
            | Stage::HandlerGap
            | Stage::RefillId
            | Stage::OperandFetch
            | Stage::OperandLead
            | Stage::IdFetch
            | Stage::TargetLead
            | Stage::TargetFetch
            | Stage::SecondOperandFetch
            | Stage::SecondOperandEx
            | Stage::ExceptionFetch
            | Stage::InternalMaFetch
            | Stage::InternalMa
            | Stage::HandlerFetch
            | Stage::HandlerRetire
            | Stage::InterruptFetchIack => false,
        }
    }

    const fn in_tas_transfer(self) -> bool {
        match self {
            Stage::Operand | Stage::Execute | Stage::SecondOperandEx => true,
            Stage::ResetPc
            | Stage::ResetSp
            | Stage::Idle
            | Stage::Fetch
            | Stage::StackSr
            | Stage::StackPc
            | Stage::Vector
            | Stage::Prefetch
            | Stage::Charge
            | Stage::Sleep
            | Stage::Held
            | Stage::Iack
            | Stage::DoubleFault
            | Stage::EntryLead
            | Stage::VectorGap
            | Stage::HandlerGap
            | Stage::RefillId
            | Stage::Issue
            | Stage::OperandFetch
            | Stage::OperandLead
            | Stage::IdFetch
            | Stage::TargetLead
            | Stage::TargetFetch
            | Stage::SecondOperandFetch
            | Stage::ExceptionFetch
            | Stage::InternalMaFetch
            | Stage::InternalMa
            | Stage::HandlerFetch
            | Stage::HandlerRetire
            | Stage::InterruptFetchIack => false,
        }
    }
    #[inline(always)]
    #[allow(clippy::too_many_lines, clippy::inline_always)] // One exhaustive row per continuation.
    fn properties(self) -> Properties {
        const NONE: Properties = Properties {
            at_boundary: false,
            instruction: false,
            sleeping: false,
            operand: false,
            entering_exception: false,
            prefetch: false,
            can_skip: false,
            budgeted: false,
            stacking_sr: false,
            fetched_next: None,
            held: false,
            idle: false,
            refill: false,
            issue: false,
            execute: false,
            target_fetch: false,
            target_lead: false,
            own_if_slot: false,
            id_fetch: false,
            sequential_fetch: false,
            retires_to_idle: false,
            second_operand_fetch: false,
        };
        match self {
            Self::ResetPc | Self::ResetSp | Self::Iack => NONE,
            Self::DoubleFault => Properties {
                at_boundary: true,
                ..NONE
            },
            Self::TargetLead => Properties {
                target_lead: true,
                budgeted: true,
                ..NONE
            },
            Self::InternalMa
            | Self::SecondOperandEx
            | Self::EntryLead
            | Self::VectorGap
            | Self::HandlerGap
            | Self::OperandLead => Properties {
                budgeted: true,
                ..NONE
            },
            Self::HandlerRetire => Properties {
                fetched_next: Some(Self::RefillId),
                instruction: true,
                budgeted: true,
                ..NONE
            },
            Self::Charge => Properties {
                retires_to_idle: true,
                instruction: true,
                budgeted: true,
                ..NONE
            },
            Self::Idle => Properties {
                at_boundary: true,
                idle: true,
                instruction: true,
                budgeted: true,
                ..NONE
            },
            Self::HandlerFetch => Properties {
                fetched_next: Some(Self::HandlerRetire),
                own_if_slot: true,
                ..NONE
            },
            Self::Fetch => Properties {
                own_if_slot: true,
                ..NONE
            },
            Self::Issue => Properties {
                issue: true,
                instruction: true,
                ..NONE
            },
            Self::RefillId => Properties {
                refill: true,
                instruction: true,
                ..NONE
            },
            Self::Execute => Properties {
                execute: true,
                instruction: true,
                ..NONE
            },
            Self::Operand => Properties {
                operand: true,
                ..NONE
            },
            Self::StackSr => Properties {
                entering_exception: true,
                stacking_sr: true,
                ..NONE
            },
            Self::StackPc | Self::Vector => Properties {
                entering_exception: true,
                ..NONE
            },
            Self::IdFetch => Properties {
                id_fetch: true,
                prefetch: true,
                own_if_slot: true,
                fetched_next: Some(Self::Execute),
                ..NONE
            },
            Self::SecondOperandFetch => Properties {
                prefetch: true,
                second_operand_fetch: true,
                fetched_next: Some(Self::SecondOperandEx),
                ..NONE
            },
            Self::OperandFetch => Properties {
                prefetch: true,
                fetched_next: Some(Self::OperandLead),
                ..NONE
            },
            Self::TargetFetch => Properties {
                target_fetch: true,
                ..NONE
            },
            Self::InternalMaFetch => Properties {
                prefetch: true,
                own_if_slot: true,
                fetched_next: Some(Self::InternalMa),
                ..NONE
            },
            Self::InterruptFetchIack => Properties {
                prefetch: true,
                fetched_next: Some(Self::Iack),
                ..NONE
            },
            Self::ExceptionFetch => Properties {
                prefetch: true,
                fetched_next: Some(Self::EntryLead),
                ..NONE
            },
            Self::Prefetch => Properties {
                sequential_fetch: true,
                prefetch: true,
                ..NONE
            },
            Self::Sleep => Properties {
                at_boundary: true,
                instruction: true,
                sleeping: true,
                can_skip: true,
                budgeted: true,
                ..NONE
            },
            Self::Held => Properties {
                at_boundary: true,
                held: true,
                can_skip: true,
                budgeted: true,
                ..NONE
            },
        }
    }
}
pod_enum!(Stage:u8{ResetPc=0,ResetSp=1,Idle=2,Fetch=3,Execute=4,Operand=5,StackSr=6,StackPc=7,Vector=8,Prefetch=9,Charge=10,Sleep=11,Held=12,Iack=13,DoubleFault=14,EntryLead=15,VectorGap=16,HandlerGap=17,RefillId=18,Issue=19,OperandFetch=20,OperandLead=21,IdFetch=22,TargetLead=23,TargetFetch=24,SecondOperandFetch=25,SecondOperandEx=26,ExceptionFetch=27,InternalMaFetch=28,InternalMa=29,HandlerFetch=30,HandlerRetire=31,InterruptFetchIack=32});
#[derive(Clone, Copy, Debug)]
#[allow(clippy::struct_excessive_bools)] // Bus record flags and cache-fill mode.
struct Memory {
    active: bool,
    grant: bool,
    open_wait: bool,
    req: ProcessorRequest,
    fill: bool,
    beat: u8,
    way: u8,
    original: u32,
    size: Size,
}
pod_struct!(Memory {
    1 => active: bool,
    2 => grant: bool,
    3 => req: ProcessorRequest,
    4 => fill: bool,
    5 => beat: u8 => 0..4,
    6 => way: u8 => 0..4,
    7 => original: u32,
    8 => size: Size,
    9 => open_wait: bool,
});

impl Memory {
    fn idle() -> Self {
        Self {
            active: false,
            grant: false,
            open_wait: false,
            req: ProcessorRequest::default(),
            fill: false,
            beat: 0,
            way: 0,
            original: 0,
            size: Size::Long,
        }
    }
}

#[derive(Clone, Copy, Debug)]
#[allow(clippy::struct_excessive_bools)] // Independent hardware latches.
pub struct Scalars {
    behaviour_rev: u16,
    class_id: u8,
    class_rev: u16,
    interlocks: crate::pipeline::Interlocks,
    stalls: u16,
    break_after: bool,
    dma_fault_seen: bool,
    asynchronous_entry: bool,
    vector_gap: bool,
    latch: Operand,
    fetch_pair: bool,
    maskable_entry: bool,
    queue_mask: u8,
    pending_mask: u8,
    discard: bool,
    pub regs: Registers,
    pub cache: CacheControl,
    pub peripherals: crate::peripherals::PeripheralState,
    id_sample: Option<u64>,
    id_level: u8,
    ma_start: u64,
    ma_level: u8,
    nmi_ready: u64,
    shared_ex: Option<u64>,
    target_pair: Option<u32>,
    pending_pair: Option<u32>,
    older_pair: Option<u32>,
    older_addr: u32,
    older_mask: u8,
    pending_addr: u32,
    pub now: u64,
    stage: Stage,
    mem: Memory,
    seq: u32,
    slot: Option<u32>,
    word: u16,
    operand: u8,
    values: [u32; 2],
    slots: u16,
    external_slots: u16,
    queue_addr: u32,
    queue: Option<u32>,
    vector: u8,
    stack_pc: u32,
    stack_sr: u32,
    reset_id: u64,
    reset_base: u32,
    last_bus: u32,
    fetch_addr: u32,
    irq_defer: bool,
    nmi_seen: u64,
    nmi_accepted: u64,
    break_accepted: u64,

    qualified: u8,
    filter: IrlFilter,
    left_power_on_reset: bool,
}
/// The chip's side of a CPU or DMA bus retry. It is derived from the
/// saved continuation, including whether the chip has accepted the grant.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PendingTransfer {
    pub req: ProcessorRequest,
    pub granted: bool,
    pub next: u64,
}

impl Scalars {
    fn trace_instruction(&self, master: u8, at: u64) -> Sh2TraceEvent {
        Sh2TraceEvent {
            master,
            at,
            pc: self.regs.pc,
            slot_target: self.slot,
            kind: Sh2TraceKind::Instruction {
                word: Some(self.word),
            },
        }
    }

    fn trace_operand(&self, master: u8, at: u64, op: Operand, value: u32) -> Sh2TraceEvent {
        Sh2TraceEvent {
            master,
            at,
            pc: self.regs.pc,
            slot_target: self.slot,
            kind: Sh2TraceKind::Operand {
                address: op.address,
                size: op.size,
                kind: op.kind,
                data: if op.kind.is_write() { op.data } else { value },
            },
        }
    }

    fn nmi_pending(&self) -> bool {
        self.nmi_seen != self.nmi_accepted
    }

    /// Check the receiver wired to this processor at a board cut.
    #[must_use]
    pub fn nmi_seen(&self) -> u64 {
        self.nmi_seen
    }

    #[must_use]
    pub fn pending_transfers(&self) -> [Option<PendingTransfer>; 2] {
        let cpu = self.mem.active.then_some(PendingTransfer {
            req: self.mem.req,
            granted: self.mem.grant,
            next: self.now,
        });
        [cpu, self.peripherals.dma.pending_transfer()]
    }

    /// The TAS read has reached its CPU continuation and the write is still owed.
    #[must_use]
    pub fn tas_between_transfers(&self) -> bool {
        matches!(Decoded::new(self.word).op, I::Tas)
            && self.operand == 1
            && self.stage.in_tas_transfer()
    }

    #[must_use]
    pub fn fill_beat(&self) -> Option<u8> {
        (self.mem.active && self.mem.fill).then_some(self.mem.beat)
    }
}

// Ids 4 and 29 held the retirement count and the last accepted interrupt up
// to v5. They must not be reused.
pod_struct!(Scalars {
    1 => regs: Registers,
    2 => cache: CacheControl,
    3 => now: u64,
    5 => stage: Stage,
    6 => mem: Memory,
    7 => seq: u32,
    8 => slot: Option<u32>,
    9 => word: u16,
    10 => operand: u8 => 0..3,
    11 => values: [u32; 2],
    12 => slots: u16,
    13 => external_slots: u16,
    14 => queue_addr: u32,
    15 => queue: Option<u32>,
    16 => vector: u8,
    17 => stack_pc: u32,
    18 => stack_sr: u32,
    19 => reset_id: u64,
    20 => reset_base: u32,
    21 => last_bus: u32,
    22 => fetch_addr: u32,
    23 => irq_defer: bool,
    // 24 and 25 were the NMI level and pending bit through v7.
    28 => qualified: u8,
    30 => peripherals: crate::peripherals::PeripheralState,
    31 => pending_pair: Option<u32>,
    32 => pending_addr: u32,
    33 => behaviour_rev: u16,
    34 => interlocks: crate::pipeline::Interlocks,
    35 => stalls: u16,
    36 => break_after: bool,
    37 => dma_fault_seen: bool,
    38 => class_id: u8,
    39 => class_rev: u16,
    40 => latch: Operand,
    41 => fetch_pair: bool,
    42 => queue_mask: u8,
    43 => pending_mask: u8,
    44 => discard: bool,
    45 => maskable_entry: bool,
    46 => asynchronous_entry: bool,
    47 => vector_gap: bool,
    48 => older_pair: Option<u32>,
    49 => older_addr: u32,
    50 => older_mask: u8,
    51 => target_pair: Option<u32>,
    52 => ma_start: u64,
    53 => shared_ex: Option<u64>,
    54 => id_sample: Option<u64>,
    55 => id_level: u8 => 0..16,
    56 => filter: IrlFilter,
    57 => ma_level: u8 => 0..16,
    58 => nmi_ready: u64,
    59 => left_power_on_reset: bool,
    60 => nmi_seen: u64,
    61 => nmi_accepted: u64,
    62 => break_accepted: u64,
});
impl Scalars {
    fn continuation(&self) -> (u8, u16, u16) {
        let stage = self.stage.properties();
        if !self.mem.active && stage.at_boundary {
            return (0, 0, 0);
        }
        let (id, rev) = if self.mem.active || !stage.instruction {
            (2, crate::revision::TRANSFER_REV)
        } else {
            (1, crate::revision::INSTRUCTION_REV)
        };
        (id, rev, crate::revision::BEHAVIOUR_REV)
    }
}
// tablegen: selector
#[derive(Clone, Copy)]
enum Entry {
    Interrupt,
    Address,
    Illegal,
    Trap,
}
#[cfg(feature = "fold-coverage")]
#[derive(Debug, Default)]
#[doc(hidden)]
pub struct FoldCoverage {
    pub kept_horizons: u64,
    pub recent_prefetches: u64,
    pub decoded_lines: u64,
    pub drained_issues: u64,
    pub elided_id_samples: u64,
    pub resumed_drains: u64,
    pub entry_drains: u64,
    pub entry_idle_cuts: u64,
    pub frt_only_boundaries: u64,
    pub uncached_fetch_inline: u64,
    pub uncached_fetch_posted: u64,
    pub uncached_fetch_granted: u64,
    pub uncached_fetch_open_wait: u64,
    pub uncached_fetch_through: u64,
    pub uncached_fetch_ce_off: u64,
    pub uncached_fetch_retired: u64,
    pub drained_loads: u64,
    pub drained_branches: u64,
    pub drained_slots: u64,
    pub drained_slot_loads: u64,
    pub drained_demands: u64,
    pub drained_targets: u64,
    pub discarded_branch_fetches: u64,
    pub purged_code_lines: u64,
    pub load_fetch_conflicts: u64,
    pub fetch_load_conflicts: u64,
    pub reused_load_ways: u64,
    pub store_idle: u64,
    pub store_resumed: u64,
    pub store_chained: u64,
    pub store_hits: u64,
    pub store_misses: u64,
    pub store_through: u64,
    pub store_code_line: u64,
    pub store_code_set: u64,
    pub store_slots: u64,
    pub store_slot_retired: u64,
    pub store_load_hazards: u64,
    pub store_posted: u64,
    pub store_granted: u64,
    pub store_open_wait: u64,
    pub store_done_cut: u64,
    pub store_retired: u64,
    pub store_if_miss: u64,
    pub store_lead_cut: u64,
    pub store_unaligned: u64,
    pub store_special: [u64; 8],
    pub blocks_built: u64,
    pub block_chains: u64,
    pub block_instructions: u64,
    pub block_budget: u64,
    pub block_target_exits: u64,
    pub block_guard_exits: u64,
    pub block_unsupported: u64,
}

/// A cipher between the fetch path and the decoder.
#[derive(Clone, Copy)]
pub struct FetchMask {
    pub key: [u32; 2],
    /// The mask of both halfwords of a longword, from the key and the address
    /// of that longword. Zero leaves the word as it arrives.
    pub word: fn([u32; 2], u32) -> u16,
}
impl FetchMask {
    /// The mask of the longword that holds `addr`.
    fn pair(self, addr: u32) -> u32 {
        u32::from((self.word)(self.key, addr & !3)) * 0x1_0001
    }
}

pub struct Sh7604 {
    // Derived calendar leaves; never serialized or hashed. All external chip
    // mutation entries invalidate before touching canonical producers. Clock
    // progression preserves absolute leaves until their inclusive expiry;
    // Gate changes invalidate; DMA checks live SCI requests and its readiness floor.
    calendar: crate::calendar::Calendar,
    #[cfg(feature = "fold-coverage")]
    fold_coverage: FoldCoverage,
    fast_paths: bool,
    /// Derived, and present only while [`Sh7604::set_blocks`] is on.
    blocks: Option<block::Blocks>,
    fetch_mask: Option<FetchMask>,
    /// First master tick at which Issue must arbitrate again for these inputs.
    irq_horizon: u64,
    horizon_frt_only: bool,
    /// Last eager instruction boundary skipped in this run.
    peripheral_boundary: u64,
    /// Derived: `decode(s.word)`, valid from `Execute` to the end of the instruction.
    instruction: Decoded,
    // These latches are snapshots, including across self-modifying writes.
    queue: Option<[Decoded; 2]>,
    pending: Option<[Decoded; 2]>,
    older: Option<[Decoded; 2]>,
    target: Option<[Decoded; 2]>,
    fetch_sets: [cache::FetchSet; 64],
    decoded_ram: alloc::boxed::Box<[[Decoded; 2]]>,
    code_lines: cache::CodeLines,
    config: Config,
    // Observations: neither feeds behaviour, so neither is saved or hashed.
    retired: u64,
    last_interrupt: Option<u64>,
    s: Scalars,
    data: MemBlock,
}
impl Sh7604 {
    /// Whether an external reset still needs capture by this continuation.
    #[must_use]
    pub fn external_reset_pending(&self, inputs: &Inputs) -> bool {
        inputs.reset.level != 0 || inputs.reset.edge_id != self.s.reset_id
    }

    /// Reissue a parked external cycle at the composition's ready edge.
    /// This consumes the updated timing and leaves the target effect pending.
    ///
    /// # Panics
    /// The request must match an open transfer with a resolved bus record.
    pub fn synchronize_external<B: Bus<ProcessorTime>>(
        &mut self,
        bus: &mut B,
        req: &ProcessorRequest,
    ) {
        self.invalidate_calendar();
        if req.master != self.config.master {
            self.s.peripherals.dma.synchronize_external(bus, req);
            return;
        }
        assert!(self.s.mem.active && self.s.mem.grant && self.s.mem.open_wait);
        assert_eq!(self.s.mem.req, *req);
        let Access::Granted(timing) = bus.cycle(req) else {
            unreachable!("external ready must reissue its own grant");
        };
        self.s.now = timing.effect.expect("ready cycle has a scheduled effect");
        self.s.mem.open_wait = false;
    }

    /// # Panics
    /// Panics if the board requests an unsupported pipeline hypothesis.
    #[must_use]
    pub fn new(config: Config, path: [u8; 4], regs: Registers) -> Self {
        assert!(
            config.supports_hypotheses(),
            "unsupported SH7604 pipeline hypothesis"
        );
        let mut cpu = Self {
            calendar: crate::calendar::Calendar::default(),
            #[cfg(feature = "fold-coverage")]
            fold_coverage: FoldCoverage::default(),
            fetch_mask: None,
            fast_paths: true,
            blocks: None,
            retired: 0,
            last_interrupt: None,
            irq_horizon: 0,
            horizon_frt_only: false,
            peripheral_boundary: 0,
            config,
            data: cache::ram(path),
            instruction: Decoded::new(0),
            queue: None,
            pending: None,
            older: None,
            target: None,
            fetch_sets: [cache::FetchSet::EMPTY; 64],
            decoded_ram: alloc::vec![Decoded::pair(0); 1024].into_boxed_slice(),
            code_lines: cache::CodeLines::ZEROED,
            s: Scalars {
                behaviour_rev: crate::revision::BEHAVIOUR_REV,
                class_id: 2,
                class_rev: crate::revision::TRANSFER_REV,
                interlocks: crate::pipeline::Interlocks::EMPTY,
                stalls: 0,
                break_after: false,
                dma_fault_seen: false,
                asynchronous_entry: false,
                vector_gap: false,
                latch: Operand {
                    kind: CycleKind::Read,
                    size: Size::Byte,
                    address: 0,
                    data: 0,
                },
                fetch_pair: false,
                maskable_entry: false,
                queue_mask: 0,
                pending_mask: 0,
                discard: false,
                regs,
                cache: CacheControl::POWER,
                peripherals: crate::peripherals::PeripheralState::POWER,
                id_sample: None,
                id_level: 0,
                ma_start: 0,
                ma_level: 0,
                nmi_ready: 0,
                shared_ex: None,
                target_pair: None,
                pending_pair: None,
                older_pair: None,
                older_addr: 0,
                older_mask: 0,
                pending_addr: 0,
                now: 0,
                stage: Stage::ResetPc,
                mem: Memory::idle(),
                seq: 0,
                slot: None,
                word: 0,
                operand: 0,
                values: [0; 2],
                slots: 0,
                external_slots: 0,
                queue_addr: 0,
                queue: None,
                vector: 0,
                stack_pc: 0,
                stack_sr: 0,
                reset_id: 0,
                reset_base: 0,
                last_bus: 0,
                fetch_addr: 0,
                irq_defer: false,
                nmi_seen: 0,
                nmi_accepted: 0,
                break_accepted: 0,

                qualified: 0,
                filter: IrlFilter::IDLE,
                left_power_on_reset: false,
            },
        };
        cpu.reset(false);
        cpu
    }

    /// Level into which a transition currently counts as NMI. The receiver
    /// checks it at the transition, before any subsequent write to ICR.
    #[must_use]
    pub fn nmi_rising(&self) -> bool {
        self.s.peripherals.nmi_rising()
    }

    // IRL is level-sensitive. Its filter reads the delivery time only on
    // a level change. NMI and break use edge counts even after release.
    // Reset captures by identity. Only Held consults its release time and
    // the NMI level for manual reset, and Held never runs a private drain.
    #[inline]
    fn pins_match(&self, inputs: &Inputs) -> bool {
        inputs.reset.edge_id == self.s.reset_id
            && inputs.nmi.edge_id == self.s.nmi_seen
            && self.s.filter.matches(&inputs.irl)
            && (!self.config.external_break
                || inputs.external_break.edge_id == self.s.break_accepted)
    }

    /// Select the optimized execution path for differential qualification.
    /// Finite decoder/configuration compatibility check, not a proof of runtime
    /// certificate guards. Independent action/cut audits qualify those guards. Runtime
    /// guards still validate phase, route, queue, cache and input lifetime.
    #[must_use]
    pub fn private_prefix_decode_classes_supported(config: &Config) -> bool {
        if !config.supports_hypotheses() || config.external_break {
            return false;
        }
        (0..=u16::MAX).all(|word| {
            let decoded = Decoded::new(word);
            !matches!(crate::decode::decode(word), I::Nop | I::AddImm)
                || (decoded.register_only && decoded.can_drain)
        })
    }

    /// Certify only a private retirement or one queued register-only issue.
    /// No LRU, decode hint, input latch or clock is changed by this query.
    /// Valid for the pair port's nominal charge(n) == n contract.
    #[must_use]
    #[allow(clippy::inline_always)] // Ordinary Play consumes only `until`; discard unused certificate fields.
    #[inline(always)]
    pub fn private_outward_prefix(&self, inputs: &Inputs) -> Option<PrivatePrefix> {
        let s = &self.s;
        if !self.fast_paths
            || s.mem.active
            || s.slot.is_some()
            || s.nmi_pending()
            || s.now >= self.irq_horizon
            || !self.pins_match(inputs)
            || s.peripherals.ubc.enabled()
        {
            return None;
        }
        let retiring = s.stage.is_charge();
        let mut fetch_way = None;
        let mut word = s.word;
        let mut queued = s.queue;
        let idle = s.stage.is_idle();
        let clocks = if retiring {
            u64::from(s.slots.saturating_sub(s.external_slots))
        } else if (idle || s.stage.is_issue()) && s.shared_ex.is_none() && s.regs.pc & 1 == 0 {
            // Project select_idle_queue independently without consuming either
            // saved pair. Pending has priority over older, then current.
            let pair_addr = s.regs.pc & !3;
            let (pair, mask, addr) =
                if idle && s.pending_pair.is_some() && s.pending_addr == pair_addr {
                    (s.pending_pair, s.pending_mask, s.pending_addr)
                } else if idle && s.older_pair.is_some() && s.older_addr == pair_addr {
                    (s.older_pair, s.older_mask, s.older_addr)
                } else {
                    (s.queue, s.queue_mask, s.queue_addr)
                };
            if addr != pair_addr || mask & (1 << ((s.regs.pc >> 1) & 1)) == 0 {
                return None;
            }
            let pair = pair?;
            let bytes = pair.to_be_bytes();
            word = if s.regs.pc & 2 == 0 {
                u16::from_be_bytes([bytes[0], bytes[1]])
            } else {
                u16::from_be_bytes([bytes[2], bytes[3]])
            };
            if !matches!(crate::decode::decode(word), I::Nop | I::AddImm) {
                return None;
            }
            let next = s.regs.pc.wrapping_add(2);
            if s.regs.pc & 2 != 0
                && !(s.pending_pair.is_some() && s.pending_addr == next)
                && !(s.older_pair.is_some() && s.older_addr == next)
            {
                return None;
            }
            queued = Some(pair);
            let ahead = s.regs.pc.wrapping_add(4);
            if s.regs.pc & 2 == 0 && !(s.pending_pair.is_some() && s.pending_addr == ahead) {
                // Tags alone do not prove a cacheable route: P1 aliases bypass it.
                if ahead >> 29 != 0 || s.cache.ccr & 1 == 0 {
                    return None;
                }
                fetch_way = Some((ahead, s.cache.lookup(ahead)?));
            }
            1
        } else {
            return None;
        };
        let until = s
            .now
            .saturating_add(clocks * u64::from(SH2_TICKS))
            .min(self.irq_horizon);
        (until > s.now).then_some(PrivatePrefix {
            master: self.config.master,
            at: s.now,
            until,
            pc: s.regs.pc,
            word,
            queue: queued,
            cache_ccr: s.cache.ccr,
            fetch_way,
            retiring,
            idle,
            inputs: *inputs,
        })
    }

    /// Connect a cipher to the instruction path. This is wiring, so it is
    /// neither saved nor hashed: the board's identity has to cover the key.
    /// The array keeps the words as they arrive, for the data reads of a
    /// cached line. Its decoded copies and the instruction latches hold the
    /// words that the decoder receives. What was decoded with the previous
    /// mask is dropped here.
    pub fn set_fetch_mask(&mut self, mask: Option<FetchMask>) {
        self.invalidate_calendar();
        self.irq_horizon = 0;
        self.fetch_mask = mask;
        self.code_lines.connect(mask.is_some());
        if let Some(blocks) = &mut self.blocks {
            blocks.forget_all();
        }
        for fetch in &mut self.fetch_sets {
            fetch.forget_touch();
        }
    }

    #[inline]
    pub(crate) fn fetch_masked(&self) -> bool {
        self.fetch_mask.is_some()
    }

    pub fn set_fast_paths(&mut self, enabled: bool) {
        if self.fast_paths != enabled {
            self.invalidate_calendar();
            self.fast_paths = enabled;
            self.irq_horizon = 0;
        }
    }
    #[cfg(feature = "fold-coverage")]
    #[doc(hidden)]
    pub fn take_fold_coverage(&mut self) -> FoldCoverage {
        core::mem::take(&mut self.fold_coverage)
    }
    pub fn frt_capture(&mut self, rising: bool, at: u64) {
        self.invalidate_calendar();
        self.irq_horizon = 0;
        self.s
            .peripherals
            .advance(at, self.s.stage.properties().sleeping);
        if !self.s.peripherals.stop_frt() {
            self.s.peripherals.frt.capture_edge(rising);
            self.s.peripherals.sync_frt_requests();
        }
    }
    pub fn frt_clock(&mut self, at: u64) {
        self.invalidate_calendar();
        self.irq_horizon = 0;
        self.s
            .peripherals
            .advance(at, self.s.stage.properties().sleeping);
        if !self.s.peripherals.stop_frt() {
            self.s.peripherals.frt.external_rising();
            self.s.peripherals.sync_frt_requests();
        }
    }
    pub fn serial_clock(&mut self, rxd: bool) {
        self.calendar.sci.invalidate();
        self.calendar.dma.invalidate();
        self.irq_horizon = 0;
        if self.config.serial_link && !self.s.peripherals.stop_sci() {
            self.s.peripherals.serial.external_clock(rxd);
        }
    }
    pub fn serial_receive_bit(&mut self, rxd: bool) {
        self.calendar.sci.invalidate();
        self.calendar.dma.invalidate();
        self.irq_horizon = 0;
        if self.config.serial_link && !self.s.peripherals.stop_sci() {
            self.s.peripherals.serial.receive_bit(rxd);
        }
    }
    #[must_use]
    pub fn watchdog_pin(&self) -> bool {
        self.config.watchdog_pin && self.s.peripherals.watchdog_output()
    }

    /// Next clock-driven transition on the configured watchdog output, in
    /// local ticks. Register writes and reset can change this deadline.
    #[must_use]
    pub fn next_watchdog_output_change(&self) -> Option<u64> {
        self.next_watchdog_output_change_with_queries(())
    }

    #[must_use]
    pub fn next_watchdog_output_change_with_queries(
        &self,
        queries: impl top_bus::diagnostic::Queries,
    ) -> Option<u64> {
        let value = (|| {
            if !self.config.watchdog_pin || self.peripheral_clocks_stopped() {
                return None;
            }
            self.s.peripherals.next_watchdog_output_change()
        })();
        queries.optional("master.next_watchdog_output_change", value)
    }

    /// Next internal-reset or output edge the board must service, including
    /// releases of the pin while the CPU is inside a watchdog reset hold.
    #[must_use]
    pub fn next_watchdog_event(&self) -> Option<u64> {
        self.next_watchdog_event_with_queries(())
    }

    #[must_use]
    pub fn next_watchdog_event_with_queries(
        &self,
        queries: impl top_bus::diagnostic::Queries,
    ) -> Option<u64> {
        let value = (|| {
            if self.peripheral_clocks_stopped() {
                return None;
            }
            self.next_watchdog_output_change_with_queries(queries)
                .into_iter()
                .chain(self.s.peripherals.next_watchdog_reset())
                .min()
        })();
        queries.optional("master.next_watchdog_event", value)
    }

    /// Settle the watchdog before starts at a board deadline. The caller
    /// settles any irrevocable bus effect first. The chip still decides the
    /// reset and revokes its own requests through the bus contract.
    pub fn service_watchdog<B: Bus<ProcessorTime>>(
        &mut self,
        bus: &mut B,
        inputs: &Inputs,
        at: u64,
    ) -> bool {
        self.invalidate_calendar();
        if self.peripheral_clocks_stopped() {
            return false;
        }
        if inputs.reset.edge_id != self.s.reset_id && inputs.reset.since <= at {
            self.s.peripherals.reset_watchdog_pin();
            return false;
        }
        self.irq_horizon = 0;
        self.s
            .peripherals
            .advance(at, self.s.stage.properties().sleeping);
        self.accept_watchdog_reset(bus, inputs, at)
    }

    /// Earliest armed DMAC start under the current DREQ and SCI inputs, in
    /// local ticks. A channel waiting for a future input has no start.
    /// An already posted or granted beat is scheduled by the bus owner.
    /// Recompute after CPU register accesses and changes to DREQ or SCI.
    #[must_use]
    pub fn next_dma_start(&self, not_before: u64) -> Option<u64> {
        self.next_dma_start_with_queries(not_before, ())
    }

    /// Includes already-issued beats, which have no new selection edge.
    #[must_use]
    #[inline]
    pub fn dma_due(&self, from: u64, until: u64) -> bool {
        let dma = &self.s.peripherals.dma;
        dma.needs_service()
            && (dma.pending_transfer().is_some()
                || self.next_dma_start(from).is_some_and(|at| at < until))
    }

    #[must_use]
    pub fn next_dma_start_with_queries(
        &self,
        not_before: u64,
        queries: impl top_bus::diagnostic::Queries,
    ) -> Option<u64> {
        let value = (|| {
            if self.peripheral_clocks_stopped() || self.s.peripherals.stop_dma() {
                return None;
            }
            let p = &self.s.peripherals;
            p.dma
                .next_start_with_queries(not_before, p.serial.dma_requests(), queries)
        })();
        queries.optional("master.next_dma_start", value)
    }

    /// Next internally clocked SCI shift edge, in local ticks, with
    /// the current registers. External SCK edges come from the board.
    #[must_use]
    pub fn next_sci_edge(&self) -> Option<u64> {
        self.next_sci_edge_with_queries(())
    }

    #[must_use]
    pub fn next_sci_edge_with_queries(
        &self,
        queries: impl top_bus::diagnostic::Queries,
    ) -> Option<u64> {
        let value = (|| {
            if self.peripheral_clocks_stopped() || self.s.peripherals.stop_sci() {
                return None;
            }
            self.s
                .peripherals
                .clock_edge(self.s.peripherals.serial.next_bit())
        })();
        queries.optional("master.next_sci_edge", value)
    }

    fn peripheral_clocks_stopped(&self) -> bool {
        let stage = self.s.stage.properties();
        stage.held || stage.sleeping && self.s.peripherals.standby()
    }

    pub fn sample_dreq(&mut self, channel: usize, pin: bool, at: u64) {
        self.calendar.dma.invalidate();
        self.irq_horizon = 0;
        self.s.peripherals.dma.sample_dreq(channel, pin, at);
    }
    pub fn run_dma<B: Bus<ProcessorTime>>(
        &mut self,
        bus: &mut B,
        master: u8,
        limit: Limit,
    ) -> Stop {
        self.run_dma_at(bus, master, limit, 0)
    }

    /// Drive the DMAC without starting a new beat before the board frontier.
    pub fn run_dma_at<B: Bus<ProcessorTime>>(
        &mut self,
        bus: &mut B,
        master: u8,
        limit: Limit,
        not_before: u64,
    ) -> Stop {
        self.invalidate_calendar();
        self.irq_horizon = 0;
        if self.s.stage.properties().held
            || self.s.peripherals.stop_dma()
            || self.s.stage.properties().sleeping && self.s.peripherals.standby()
        {
            return Stop::Dormant;
        }
        let serial = self.s.peripherals.serial.dma_requests();
        self.s.peripherals.dma.run(
            bus,
            master,
            serial,
            limit,
            &mut self.s.peripherals.ubc,
            not_before,
        )
    }
    /// Drop all derived leaves on composition/observer entry or restore.
    pub fn invalidate_calendar(&self) {
        self.calendar.invalidate();
    }

    /// Cached scheduling query; the original pure query remains the oracle.
    ///
    /// # Panics
    /// Debug and calendar-verify builds reject a mismatch before returning it.
    #[must_use]
    pub fn calendar_dma_start(
        &self,
        not_before: u64,
        queries: impl top_bus::diagnostic::Queries,
    ) -> Option<u64> {
        if !self.fast_paths || cfg!(feature = "calendar-reference") {
            return self.next_dma_start_with_queries(not_before, queries);
        }
        let floor = self.s.peripherals.dma.now.max(not_before);
        let serial = self.s.peripherals.serial.dma_requests();
        let cached = self.calendar.dma.get().filter(|c| {
            c.serial == serial && (c.answer.is_none() || floor >= c.lower && floor < c.upper)
        });
        let leaf = cached.unwrap_or_else(|| {
            let enabled = !self.peripheral_clocks_stopped() && !self.s.peripherals.stop_dma();
            let leaf = if enabled {
                self.s.peripherals.dma.calendar(not_before, serial)
            } else {
                crate::dma::Selection {
                    serial,
                    lower: floor,
                    upper: u64::MAX,
                    answer: None,
                }
            };
            self.calendar.dma.set(Some(leaf));
            leaf
        });
        let answer = leaf.at(floor);
        // Compare the entire selection, not just its timestamp, on EVERY use.
        #[cfg(any(debug_assertions, feature = "calendar-verify"))]
        {
            let expected = if self.peripheral_clocks_stopped() || self.s.peripherals.stop_dma() {
                None
            } else {
                self.s
                    .peripherals
                    .dma
                    .next_selection(not_before, self.s.peripherals.serial.dma_requests())
            };
            assert_eq!(answer, expected, "DMAC calendar selection");
            assert_eq!(answer.map(|v| v.0), self.next_dma_start(not_before));
        }
        let _ = queries.scalar("calendar.dma.hit", u64::from(cached.is_some()));
        if !self.peripheral_clocks_stopped() && !self.s.peripherals.stop_dma() {
            queries.answer(
                "dma.next_selection",
                answer.map_or([u64::MAX, 0, 0, 0], |(at, slot)| {
                    [at, u64::from(slot), 1, 0]
                }),
            );
        }
        queries.optional("master.next_dma_start", answer.map(|v| v.0))
    }

    /// SCI input, register writes, sleep/reset and clock service invalidate this leaf.
    ///
    /// # Panics
    /// Debug and calendar-verify builds reject a mismatch before returning it.
    #[must_use]
    pub fn calendar_sci_edge(&self, queries: impl top_bus::diagnostic::Queries) -> Option<u64> {
        if !self.fast_paths || cfg!(feature = "calendar-reference") {
            return self.next_sci_edge_with_queries(queries);
        }
        let cached = self.calendar.sci.get().filter(|c| {
            c.0.is_none_or(|edge| {
                self.s
                    .peripherals
                    .clock
                    .saturating_mul(u64::from(SH2_TICKS))
                    < edge
            })
        });
        let value = cached
            .unwrap_or_else(|| {
                let value = crate::calendar::Deadline(self.next_sci_edge());
                self.calendar.sci.set(Some(value));
                value
            })
            .0;
        #[cfg(any(debug_assertions, feature = "calendar-verify"))]
        assert_eq!(value, self.next_sci_edge(), "SCI calendar");
        let _ = queries.scalar("calendar.sci.hit", u64::from(cached.is_some()));
        queries.optional("master.next_sci_edge", value)
    }

    /// The complete reset/output minimum, including a release during reset hold.
    ///
    /// # Panics
    /// Debug and calendar-verify builds reject a mismatch before returning it.
    #[must_use]
    pub fn calendar_watchdog_event(
        &self,
        queries: impl top_bus::diagnostic::Queries,
    ) -> Option<u64> {
        if !self.fast_paths || cfg!(feature = "calendar-reference") {
            return self.next_watchdog_event_with_queries(queries);
        }
        let cached = self.calendar.watchdog.get().filter(|c| {
            c.0.is_none_or(|edge| {
                self.s
                    .peripherals
                    .clock
                    .saturating_mul(u64::from(SH2_TICKS))
                    < edge
            })
        });
        let value = cached
            .unwrap_or_else(|| {
                let value = crate::calendar::Deadline(self.next_watchdog_event());
                self.calendar.watchdog.set(Some(value));
                value
            })
            .0;
        #[cfg(any(debug_assertions, feature = "calendar-verify"))]
        assert_eq!(value, self.next_watchdog_event(), "watchdog calendar");
        let _ = queries.scalar("calendar.watchdog.hit", u64::from(cached.is_some()));
        queries.optional("master.next_watchdog_event", value)
    }

    /// Next internal wake opportunity after a dormant return. External
    /// input transitions are scheduled separately by the board.
    #[must_use]
    pub fn dormant_deadline(&self) -> u64 {
        self.dormant_deadline_with_queries(())
    }

    #[must_use]
    pub fn dormant_deadline_with_queries(&self, queries: impl top_bus::diagnostic::Queries) -> u64 {
        let value = (|| {
            if !self.s.stage.properties().sleeping {
                return u64::MAX;
            }
            let peripheral = if self.s.peripherals.standby() {
                u64::MAX
            } else {
                self.s.peripherals.next_edge()
            };
            if self.s.nmi_pending() {
                peripheral.min(self.s.nmi_ready)
            } else {
                peripheral
            }
        })();
        queries.scalar("master.dormant_deadline", value)
    }

    /// Advance the on-chip clocks for an externally visible device edge.
    pub fn service_peripherals(&mut self, at: u64) {
        self.irq_horizon = 0;
        if !self.peripheral_clocks_stopped() {
            self.s
                .peripherals
                .advance(at, self.s.stage.properties().sleeping);
        }
    }

    #[must_use]
    pub fn last_external_data(&self) -> u32 {
        self.s.last_bus
    }

    #[must_use]
    pub fn serial_txd(&self) -> bool {
        self.s.peripherals.serial.txd()
    }

    #[must_use]
    pub fn dma_retains_bus(&self) -> bool {
        self.s.peripherals.dma.retains_bus()
    }

    #[must_use]
    pub fn state(&self) -> &Scalars {
        &self.s
    }
    /// Instructions this instance has retired. A load does not change it.
    #[must_use]
    #[inline]
    pub fn retired(&self) -> u64 {
        self.retired
    }
    /// Time of the last interrupt accepted since power-on or the last load.
    #[must_use]
    #[inline]
    pub fn last_interrupt(&self) -> Option<u64> {
        self.last_interrupt
    }
    #[must_use]
    pub fn cache_data(&self) -> &[u8] {
        self.data.bytes()
    }
    /// Cached byte visible to this CPU's fetch without an LRU update.
    #[must_use]
    pub fn debug_cached_byte(&self, address: u32) -> Option<u8> {
        if address >> 29 != 0 || self.s.cache.ccr & 1 == 0 {
            return None;
        }
        let way = self.s.cache.lookup(address)?;
        self.cache_data().get(cache::index(way, address)).copied()
    }
    fn flush_boundary(&mut self) {
        if self.peripheral_boundary != 0 {
            let frt_only = self.irq_horizon != 0 && self.horizon_frt_only;
            #[cfg(feature = "fold-coverage")]
            {
                self.fold_coverage.frt_only_boundaries += u64::from(frt_only);
                debug_assert!(!frt_only || self.s.peripherals.boundary_frt_only());
            }
            self.s
                .peripherals
                .advance_boundary(core::mem::take(&mut self.peripheral_boundary), frt_only);
        }
    }
    fn reset(&mut self, manual: bool) {
        self.invalidate_calendar();
        self.irq_horizon = 0;
        self.peripheral_boundary = 0;
        let s = &mut self.s;
        s.regs.sr = (s.regs.sr & 0x303) | 0xf0;
        s.regs.vbr = 0;
        s.reset_base = if manual { 8 } else { 0 };
        s.cache.configure(0x10);
        for (set, fetch) in self.fetch_sets.iter_mut().enumerate() {
            fetch.sync(&s.cache, set);
        }

        s.id_sample = None;
        s.shared_ex = None;
        s.target_pair = None;
        s.discard = false;
        s.pending_pair = None;
        s.older_pair = None;
        s.peripherals.reset(manual);
        s.peripherals.clock = s.now / u64::from(SH2_TICKS);
        s.mem.active = false;
        s.mem.grant = false;
        s.queue = None;
        s.slot = None;
        s.stage = Stage::ResetPc;
        s.irq_defer = false;
        s.nmi_accepted = s.nmi_seen;
        s.qualified = 0;
        s.filter = IrlFilter::IDLE;

        s.interlocks = crate::pipeline::Interlocks::EMPTY;
        s.break_after = false;
        s.dma_fault_seen = false;
        s.asynchronous_entry = false;
        s.vector_gap = false;
    }
    /// Report a change of the core's own run state at its current edge.
    fn probe_accept<B: Bus<ProcessorTime>>(&self, bus: &mut B, kind: top_bus::InputKind) {
        if B::OBSERVED {
            bus.probe(&top_bus::ProbeEvent::Accept {
                master: self.config.master,
                kind,
                at: self.s.now,
            });
        }
    }
    fn accept_watchdog_reset<B: Bus<ProcessorTime>>(
        &mut self,
        bus: &mut B,
        inputs: &Inputs,
        at: u64,
    ) -> bool {
        let Some((manual, remaining)) = self.s.peripherals.watchdog_reset() else {
            return false;
        };
        let wdt = self.s.peripherals.wdt.retain_during_self_reset();
        let free = bus.abandon(self.config.master, at);
        if B::OBSERVED {
            // The remaining reset pulse is charged to `now` below, so there is
            // no held state to leave and no wake follows. If the core slept,
            // this accept ends the sleep.
            bus.probe_reset(self.config.master, at, free);
        }
        self.s.peripherals.dma.abandon(bus, at);
        self.s.now = at;
        self.reset(manual);
        self.reset_edges(inputs);
        self.s.peripherals.wdt = wdt;
        self.s
            .filter
            .observe(inputs.irl, self.config.irl_samples.get());
        self.s.now = free.max(at.saturating_add(u64::from(remaining) * u64::from(SH2_TICKS)));
        true
    }

    fn exception(&mut self, vector: u8, pc: u32, entry: Entry) {
        self.invalidate_calendar();
        let s = &mut self.s;
        s.irq_defer = false;
        s.maskable_entry = false;
        s.stack_sr = s.regs.sr;
        s.stack_pc = pc;

        s.id_sample = None;
        s.shared_ex = None;
        s.target_pair = None;
        s.discard = false;
        s.vector = vector;
        s.pending_pair = None;
        s.older_pair = None;
        s.queue = None;
        s.slot = None;
        let (slots, gap, between) = match entry {
            Entry::Interrupt => (10, true, true),
            Entry::Address => (10, true, false),
            Entry::Illegal => (9, false, false),
            Entry::Trap => (8, false, false),
        };
        s.slots = slots;
        s.external_slots = 0;
        s.asynchronous_entry = between;
        s.vector_gap = gap;
        s.stage = Stage::EntryLead;
        s.regs.r[15] = s.regs.r[15].wrapping_sub(4);
    }
    // Mirror only the queue movements. No observer receipt enters Scalars.
    fn observe_fetch(&self, bus: &mut impl Bus<ProcessorTime>) {
        bus.sh2_origin(self.config.master, || {
            use top_bus::observe::Sh2Latch;
            let s = &self.s;
            let stage = s.stage.properties();
            let destination = if stage.target_fetch {
                Sh2Latch::Target
            } else if stage.prefetch {
                Sh2Latch::Prefetch {
                    discard: s.discard,
                    shift: s.pending_pair.is_some() && s.pending_addr != s.fetch_addr & !3,
                }
            } else {
                Sh2Latch::Current
            };
            Sh2Origin::Latch {
                address: s.fetch_addr,
                destination,
            }
        });
    }

    #[allow(clippy::too_many_lines)]
    fn access<B: Bus<ProcessorTime>>(&mut self, bus: &mut B, op: Operand) {
        if op.address >= 0xffff_fe00 {
            self.invalidate_calendar();
        }
        let addr = op.address;
        let mut space = addr >> 29;
        let size = op.size;
        let fetch = matches!(op.kind, CycleKind::Fetch);
        let pc_relative = self.s.stage.properties().operand
            && matches!(
                self.instruction.op,
                crate::decode::Instruction::LoadPcL | crate::decode::Instruction::LoadPcW
            );
        if self.config.array_mirrors {
            space = match space {
                4 => 6,
                5 => 1,
                _ => space,
            };
        }
        // Spaces 0 and 1 are plain memory: only alignment can fault there.
        if addr & (size as u32 - 1) != 0
            || space >= 2
                && (pc_relative && matches!(space, 2 | 3 | 7)
                    || fetch && space == 7
                    || (addr >= 0xffff_ff00 && matches!(size, Size::Byte))
                    || ((0xffff_fe00..0xffff_ff00).contains(&addr) && matches!(size, Size::Long))
                    || (space == 2 || space == 3) && !matches!(size, Size::Long)
                    || matches!(op.kind, CycleKind::RmwRead | CycleKind::RmwWrite)
                        && matches!(space, 2 | 3 | 6 | 7))
        {
            if self.s.stage.properties().entering_exception {
                self.s.stage = Stage::DoubleFault;
                return;
            }
            self.exception(9, self.s.regs.pc.wrapping_add(2), Entry::Address);
            return;
        }
        let writing = op.kind.is_write();
        let watch = if !writing && self.s.stage.properties().operand {
            Sample::ReadAddress
        } else {
            Sample::Transfer(op.data)
        };
        if space == 7 {
            self.flush_boundary();
            self.irq_horizon = 0;
        }
        let ctrl = &mut self.s.cache;
        if !fetch
            && self
                .s
                .peripherals
                .ubc
                .compare(addr, op.kind, size, watch, false, false)
        {
            self.exception(12, self.s.regs.pc, Entry::Address);
            return;
        }
        if !fetch {
            self.s.break_after |= self
                .s
                .peripherals
                .ubc
                .compare(addr, op.kind, size, watch, false, true);
        }
        if space == 7 && self.config.io_bus_wait {
            self.request(
                Operand {
                    kind: if writing {
                        CycleKind::IoWrite
                    } else {
                        CycleKind::IoRead
                    },
                    ..op
                },
                None,
            );
            return;
        }
        let frt = (0xffff_fe10..=0xffff_fe19).contains(&addr);
        let mut commit = true;
        if frt && writing && !self.config.io_bus_wait {
            let clocks = self.config.frt_clocks(self.s.now);
            let end = self.s.now + u64::from(bus.charge(clocks)) * u64::from(SH2_TICKS);
            commit = self.s.peripherals.finish_frt_write(end, addr);
            self.s.now = end;
        }
        let internal = match space {
            7 if !commit => Some(0),
            7 if addr != 0xffff_fe92 => self.s.peripherals.access(
                addr,
                size,
                writing,
                op.data,
                self.config.divide_floor,
                self.config.divide_partial,
            ),
            0 if ctrl.ccr & 1 != 0 && !matches!(op.kind, CycleKind::RmwRead) => {
                if let Some(way) = ctrl.lookup(addr) {
                    let index = cache::index(way, addr);
                    ctrl.touch(addr, way);
                    self.fetch_sets[cache::CacheControl::set(addr)].forget_touch();
                    if writing {
                        None
                    } else {
                        Some(cache::get(&self.data, index, size))
                    }
                } else if !writing && ctrl.ccr & if fetch { 2 } else { 4 } == 0 {
                    if let Some(way) = ctrl.allocate(addr) {
                        let set = cache::CacheControl::set(addr);
                        self.fetch_sets[set].sync(ctrl, set);
                        self.request(op, Some(way));
                        return;
                    }
                    None
                } else {
                    None
                }
            }
            2 => {
                if writing {
                    #[cfg(feature = "fold-coverage")]
                    if ctrl.lookup(addr).is_some() {
                        self.fold_coverage.purged_code_lines += 1;
                    }
                    ctrl.purge(addr, self.config.purge_resets_lru);
                    let set = cache::CacheControl::set(addr);
                    self.fetch_sets[set].sync(ctrl, set);
                }
                Some(self.config.purge_read.unwrap_or(self.s.last_bus))
            }
            3 => {
                if writing {
                    ctrl.set_address_array(addr, op.data);
                    let set = cache::CacheControl::set(addr);
                    self.fetch_sets[set].sync(ctrl, set);
                }
                Some(ctrl.address_array(addr))
            }
            6 => {
                let index = addr as usize & 4095;
                // Array access leaves the drain. A write also invalidates
                // predecode, so the set cannot retain a recent fetch hint.
                self.fetch_sets[CacheControl::set(addr)].forget_touch();
                if writing {
                    cache::put(&mut self.code_lines, &mut self.data, index, size, op.data);
                }
                Some(cache::get(&self.data, index, size))
            }
            7 if addr == 0xffff_fe92 => {
                if writing {
                    ctrl.configure(op.data.to_le_bytes()[0]);
                    for (set, fetch) in self.fetch_sets.iter_mut().enumerate() {
                        fetch.sync(ctrl, set);
                    }
                }
                Some(u32::from(ctrl.ccr))
            }
            _ => None,
        };
        if let Some(data) = internal {
            if B::OBSERVED && matches!(space, 0 | 6) {
                bus.sh2_origin(self.config.master, || {
                    let index = if space == 6 {
                        addr as usize & 4095
                    } else {
                        cache::index(self.s.cache.lookup(addr).expect("internal hit"), addr)
                    };
                    Sh2Origin::Array {
                        address: addr,
                        kind: op.kind,
                        size,
                        index,
                        at: self.s.now,
                        data: if writing { op.data } else { data },
                    }
                });
            }
            if B::OBSERVED && fetch {
                self.observe_fetch(bus);
            }
            if B::OBSERVED && B::SH2_TRACE && self.s.stage.properties().operand {
                let master = self.config.master;
                bus.sh2_trace(master, || {
                    self.s.trace_operand(master, self.s.now, op, data)
                });
            }
            // In space 0 only a cache hit has data here, and a write never does.
            if B::OBSERVED && B::CACHED_READS && space == 0 && !fetch {
                bus.cached_read(&top_bus::ProbeEvent::After {
                    master: self.config.master,
                    addr,
                    size,
                    pc: None,
                    data,
                    kind: op.kind,
                    at: self.s.now,
                });
            }
            // The register file is the top 512 bytes; everything below it is
            // decided without the table.
            let clocks = match addr {
                0..0xffff_fe00 => {
                    if space == 2 && writing {
                        2
                    } else {
                        1
                    }
                }
                0xffff_fe10..=0xffff_fe19 => {
                    if writing {
                        0
                    } else {
                        self.config.frt_clocks(self.s.now)
                    }
                }
                0xffff_fe00..=0xffff_fe0f | 0xffff_fe80..=0xffff_fe83 => 11,
                0xffff_fe60..=0xffff_fe68
                | 0xffff_fe91..=0xffff_fe92
                | 0xffff_fee0..=0xffff_fee4 => 4,
                0xffff_fe00..=0xffff_ffff => 3,
            };
            if space == 7 {
                let duration =
                    clocks + u16::from(addr == 0xffff_fe92 && writing && op.data & 16 != 0);
                self.charge(bus, duration);
            } else {
                self.charge(bus, clocks - 1);
            }
            self.complete(data);
        } else {
            self.request(op, None);
        }
    }
    fn request(&mut self, op: Operand, fill: Option<usize>) {
        let s = &mut self.s;
        s.seq = s.seq.wrapping_add(1);
        s.mem = Memory {
            active: true,
            grant: false,
            open_wait: false,
            fill: fill.is_some(),
            beat: 0,
            way: fill.unwrap_or(0).to_le_bytes()[0],
            original: op.address,
            size: op.size,
            req: ProcessorRequest {
                master: self.config.master,
                seq: s.seq,
                kind: op.kind,
                addr: if fill.is_some() {
                    cache::fill_address(op.address, 0)
                } else {
                    op.address
                },
                size: if fill.is_some() { Size::Long } else { op.size },
                data: op.data,
                request: ProcessorTime { edge: s.now },
                fc: 0,
                refresh: None,
                extra_clocks: 0,
            },
        };
    }
    /// Apply a granted on-chip register strobe independently of whether
    /// its initiating transfer still has a consumer.
    pub fn io_effect(
        &mut self,
        req: ProcessorRequest,
        mut data: u32,
        effect: u64,
        end: u64,
    ) -> u32 {
        self.invalidate_calendar();
        let s = &mut self.s;
        let commit = if req.kind.is_write() && (0xffff_fe10..=0xffff_fe19).contains(&req.addr) {
            s.peripherals.finish_frt_write(end, req.addr)
        } else {
            s.peripherals.advance(effect, false);
            true
        };
        if req.addr == 0xffff_fe92 {
            if req.kind.is_write() {
                s.cache.configure(req.data.to_le_bytes()[0]);
                for (set, fetch) in self.fetch_sets.iter_mut().enumerate() {
                    fetch.sync(&s.cache, set);
                }
            }
            data = u32::from(s.cache.ccr);
        } else if commit
            && let Some(value) = s.peripherals.access(
                req.addr,
                req.size,
                req.kind.is_write(),
                req.data,
                self.config.divide_floor,
                self.config.divide_partial,
            )
        {
            data = value;
        }
        data
    }

    fn result<B: Bus<ProcessorTime>>(&mut self, bus: &mut B, mut data: u32, effect: u64, end: u64) {
        let req = self.s.mem.req;
        if matches!(req.kind, CycleKind::IoRead | CycleKind::IoWrite) {
            data = self.io_effect(req, data, effect, end);
        } else if req.addr >> 29 == 0 && req.kind.is_write() && self.s.cache.ccr & 1 != 0 {
            if let Some(way) = self.s.cache.lookup(req.addr) {
                if B::OBSERVED {
                    bus.sh2_origin(req.master, || Sh2Origin::Array {
                        address: req.addr,
                        index: cache::index(way, req.addr),
                        kind: req.kind,
                        size: req.size,
                        data: req.data,
                        at: effect,
                    });
                }
                // The store lookup in access dropped the set hint. No drain
                // or fetch runs while this write-through request is pending.
                cache::put(
                    &mut self.code_lines,
                    &mut self.data,
                    cache::index(way, req.addr),
                    req.size,
                    req.data,
                );
            }
        }
        let s = &mut self.s;
        s.now = end;
        s.last_bus = data;
        s.mem.grant = false;
        if s.mem.fill {
            let index = cache::index(usize::from(s.mem.way), s.mem.req.addr);
            if B::OBSERVED {
                // Filling a line writes the private array. The instruction
                // still links to the external fetch that supplied the word.
                bus.sh2_origin(req.master, || Sh2Origin::Array {
                    address: req.addr,
                    index,
                    kind: CycleKind::Write,
                    size: Size::Long,
                    data,
                    at: effect,
                });
            }
            cache::put(
                &mut self.code_lines,
                &mut self.data,
                index,
                Size::Long,
                data,
            );
            if s.mem.beat < 3 {
                s.mem.beat += 1;
                s.seq = s.seq.wrapping_add(1);
                s.mem.req.seq = s.seq;
                s.mem.req.request.edge = end;
                s.mem.req.addr = cache::fill_address(s.mem.original, s.mem.beat);
                return;
            }
        }
        let value = if s.mem.fill {
            cache::get(
                &self.data,
                cache::index(usize::from(s.mem.way), s.mem.original),
                s.mem.size,
            )
        } else {
            data
        };
        // Only the final receipt supplies the requested operand. Earlier
        // fill beats remain ordinary bus probes for the existing watches.
        if B::OBSERVED && B::SH2_TRACE && s.stage.properties().operand {
            bus.sh2_trace(req.master, || {
                s.trace_operand(req.master, effect, s.latch, value)
            });
        }
        s.mem.active = false;
        let immediate = !s.mem.fill && end == req.request.edge;
        let phase = s.stage.properties();
        let data_slot = immediate && phase.operand;
        let fetch_slot = immediate && (phase.own_if_slot || phase.second_operand_fetch);
        if !immediate || data_slot {
            s.external_slots = s.external_slots.saturating_add(1);
        }
        let decoded_fill = self.fast_paths && s.mem.fill && matches!(req.kind, CycleKind::Fetch);
        if B::OBSERVED && req.kind == CycleKind::Fetch {
            self.observe_fetch(bus);
        }
        if decoded_fill {
            let code = self.unmask_fetch(value);
            self.complete_fetch(code, Some(Decoded::pair(code)));
        } else {
            self.complete(value);
        }
        // A zero-wait board target completes at issue. Charge the same
        // CPU-local MA or demand IF slot as the internal hit path.
        if data_slot || fetch_slot {
            self.s.now += u64::from(SH2_TICKS);
        }
        if fetch_slot && !self.s.stage.properties().refill && !self.s.stage.properties().execute {
            self.s.external_slots += 1;
        }
    }
    fn complete(&mut self, value: u32) {
        let s = &mut self.s;
        match s.stage {
            Stage::Iack => {
                s.vector = value.to_le_bytes()[0];
                s.stage = Stage::EntryLead;
            }
            Stage::ResetPc => {
                s.regs.pc = value;
                s.stage = Stage::ResetSp;
            }
            Stage::ResetSp => {
                s.regs.r[15] = value;
                s.stage = Stage::Idle;
            }
            Stage::InternalMaFetch
            | Stage::HandlerFetch
            | Stage::InterruptFetchIack
            | Stage::ExceptionFetch
            | Stage::SecondOperandFetch
            | Stage::IdFetch
            | Stage::TargetFetch
            | Stage::Fetch
            | Stage::Prefetch
            | Stage::OperandFetch => {
                let value = self.unmask_fetch(value);
                self.complete_fetch(value, None);
            }
            Stage::Operand => {
                let op = s.latch;
                if !op.kind.is_write() && s.peripherals.ubc.data_enabled() {
                    let data = Sample::ReadData(value);
                    if s.peripherals
                        .ubc
                        .compare(op.address, op.kind, op.size, data, false, false)
                    {
                        self.exception(12, self.s.regs.pc, Entry::Address);
                        return;
                    }
                    s.break_after |= s
                        .peripherals
                        .ubc
                        .compare(op.address, op.kind, op.size, data, false, true);
                }
                s.values[usize::from(s.operand & 1)] = value;
                s.operand = s.operand.saturating_add(1);

                s.stage = Stage::Execute;
            }
            Stage::StackSr => {
                s.regs.r[15] = s.regs.r[15].wrapping_sub(4);
                s.stage = Stage::StackPc;
            }
            Stage::StackPc => {
                s.stage = if s.vector_gap {
                    Stage::VectorGap
                } else {
                    Stage::Vector
                }
            }
            Stage::Vector => {
                s.regs.pc = value;
                if value & 1 == 0 && value >> 29 != 7 {
                    s.discard = false;
                    s.fetch_addr = value;
                    s.stage = Stage::HandlerGap;
                } else {
                    s.stage = Stage::Charge;
                }
            }
            Stage::Idle
            | Stage::Execute
            | Stage::HandlerRetire
            | Stage::Charge
            | Stage::Sleep
            | Stage::Held
            | Stage::DoubleFault
            | Stage::InternalMa
            | Stage::SecondOperandEx
            | Stage::TargetLead
            | Stage::OperandLead
            | Stage::Issue
            | Stage::RefillId
            | Stage::HandlerGap
            | Stage::EntryLead
            | Stage::VectorGap => {}
        }
    }
    #[inline]
    fn unmask_fetch(&self, value: u32) -> u32 {
        let Some(mask) = self.fetch_mask else {
            return value;
        };
        let mask = mask.pair(self.s.fetch_addr);
        value
            ^ if self.s.fetch_pair {
                mask
            } else {
                mask & 0xffff
            }
    }
    fn complete_fetch(&mut self, value: u32, pair: Option<[Decoded; 2]>) {
        let s = &mut self.s;
        let half = (s.fetch_addr >> 1) & 1;
        let mask = if s.fetch_pair { 3 } else { 1 << half };
        let value = if s.fetch_pair || half == 1 {
            value
        } else {
            value << 16
        };
        if s.stage.properties().target_fetch {
            self.target = pair;
            s.target_pair = Some(value);
            s.stage = Stage::Charge;
            return;
        }
        if s.stage.properties().id_fetch {
            s.external_slots = 0;
        }
        if s.stage.properties().prefetch {
            self.latch_prefetch(value, pair, mask);
            let s = &mut self.s;
            s.stage = s
                .stage
                .properties()
                .fetched_next
                .unwrap_or(if s.slot.is_some() {
                    Stage::TargetLead
                } else {
                    Stage::Charge
                });
            return;
        }
        s.queue_mask = mask;
        self.queue = pair;
        s.queue = Some(value);
        s.queue_addr = s.fetch_addr & !3;
        s.stage = s.stage.properties().fetched_next.unwrap_or(Stage::RefillId);
    }
    #[inline]
    fn latch_prefetch(&mut self, value: u32, pair: Option<[Decoded; 2]>, mask: u8) {
        let s = &mut self.s;
        if s.pending_pair.is_some() && s.pending_addr != s.fetch_addr & !3 {
            self.older = self.pending;
            s.older_pair = s.pending_pair;
            s.older_mask = s.pending_mask;
            s.older_addr = s.pending_addr;
        }
        self.pending = pair;
        s.pending_pair = if s.discard { None } else { Some(value) };
        s.pending_mask = mask;
        s.pending_addr = s.fetch_addr & !3;
    }
    fn issue(&mut self, bus: &mut impl Bus<ProcessorTime>, refill: bool) {
        let s = &mut self.s;
        s.irq_defer = false;
        s.operand = 0;
        s.stalls = 0;
        s.external_slots = 0;
        s.slots = 9;
        self.take_word();
        // A real IF in the younger EX splits the older MA.
        if self.s.shared_ex.is_some() && self.s.regs.pc & 2 == 0 && self.ex_fetches_next_pair() {
            self.s.shared_ex = None;
            self.s.stalls = self.s.stalls.saturating_sub(1);
        }
        if self.s.shared_ex.is_some() && self.s.stalls > 0 {
            // WB has already occupied the shared MA/EX slot.
            self.s.stalls -= 1;
            self.s.shared_ex = None;
        }
        if refill {
            self.s.shared_ex = None;
        }
        self.s.external_slots = u16::from(self.s.shared_ex.is_some());
        let next = self.s.regs.pc.wrapping_add(2);
        if self.s.regs.pc & 2 != 0
            && !(self.s.pending_pair.is_some() && self.s.pending_addr == next)
            && !(self.s.older_pair.is_some() && self.s.older_addr == next)
            && self.s.slot.is_none()
        {
            self.s.discard = false;
            self.s.fetch_addr = self.s.regs.pc.wrapping_add(2);
            self.s.shared_ex = None;
            self.s.external_slots = 0;
            self.s.stage = Stage::IdFetch;
        } else if refill {
            self.charge(bus, 1);
        }
    }
    fn sample_successor_irl(&mut self, at: u64) {
        self.s.id_sample = Some(at);
        self.s.id_level = self.s.filter.sample(at);
    }
    // A real IF in the EX slot splits the preceding instruction's MA.
    fn ex_fetches_next_pair(&self) -> bool {
        match self.instruction.op {
            I::Illegal | I::Bra | I::Bsr | I::Braf | I::Bsrf | I::Rts | I::Jmp | I::Jsr => false,
            I::Rte => self.config.rte_overrun,
            I::Bt | I::Bts if self.s.regs.sr & 1 != 0 => !self.config.no_branch_overrun,
            I::Bf | I::Bfs if self.s.regs.sr & 1 == 0 => !self.config.no_branch_overrun,
            op => !stalls_next_id(op),
        }
    }
    fn take_word(&mut self) {
        let s = &mut self.s;
        if s.slot.is_some() {
            // Once the slot has been selected, the remaining sequential words
            // belong to the discarded path. Target IF has a separate latch.
            s.pending_pair = None;
            s.older_pair = None;
        }
        let pair = s.queue.unwrap_or(0).to_be_bytes();
        let offset = (s.regs.pc & 2) as usize;
        s.word = u16::from_be_bytes([pair[offset], pair[offset + 1]]);
        self.instruction = if self.fast_paths {
            self.queue
                .map_or_else(|| Decoded::new(s.word), |pair| pair[offset / 2])
        } else {
            Decoded::new(s.word)
        };
        s.stalls = u16::from(
            s.interlocks
                .load_hazard(self.instruction, self.config.load_source_stalls),
        );
        s.stage = Stage::Execute;
    }
    fn finish_multiplier_ma(&mut self, bus: &mut impl Bus<ProcessorTime>, run: u64) {
        if self.s.peripherals.stop_multiplier() || (self.config.early_mac && run == 0) {
            return;
        }
        let free = self.s.interlocks.multiplier_free;
        let extension = free.saturating_sub(self.s.now).div_ceil(7);
        self.charge(bus, u16::try_from(extension).unwrap_or(u16::MAX));
        if run != 0 {
            self.s.interlocks.multiplier_free = self.s.now.saturating_add(run * 7);
        }
    }
    fn charge(&mut self, bus: &mut impl Bus<ProcessorTime>, slots: u16) {
        if slots != 0 {
            self.s.now = self
                .s
                .now
                .saturating_add(u64::from(bus.charge(slots)) * u64::from(SH2_TICKS));
        }
    }
}
/// H table 5.8 and fig. 5.7. Qualification is part of the five-state path.
/// On a pin transition, retain the already qualified values which are still
/// propagating through the priority comparator. A short glitch leaves those
/// values intact.
#[derive(Clone, Copy, Debug)]
struct IrlFilter {
    since: u64,
    raw: u8,
    pending: [u8; 5],
    settled: u8,
}
pod_struct!(IrlFilter { 1 => since: u64, 2 => raw: u8, 3 => pending: [u8; 5], 4 => settled: u8 });
impl IrlFilter {
    const IDLE: Self = Self {
        since: 0,
        raw: 0,
        pending: [0; 5],
        settled: 0,
    };

    fn sample(self, at: u64) -> u8 {
        let elapsed = at.saturating_sub(self.since);
        // Once the comparator has settled, the drain can read the pin
        // level without indexing its five in-flight samples.
        if elapsed >= 5 * u64::from(SH2_TICKS) {
            self.raw
        } else {
            let age = (elapsed / u64::from(SH2_TICKS)).to_le_bytes()[0];
            self.pending[usize::from(age)]
        }
    }

    // A successor's ID can precede this boundary. Its latched samples
    // are checked by the caller before consulting the remaining pin history.
    fn next_above(&self, mask: u32, at: u64) -> u64 {
        let tick = u64::from(SH2_TICKS);
        for (i, &level) in self.pending.iter().enumerate() {
            let start = self.since.saturating_add(i as u64 * tick);
            if start.saturating_add(tick) > at && u32::from(level) > mask {
                // sample() saturates its age to zero before since.
                return if i == 0 { 0 } else { start };
            }
        }
        if u32::from(self.raw) > mask {
            self.since.saturating_add(5 * tick)
        } else {
            u64::MAX
        }
    }

    fn matches(&self, pin: &top_bus::Received) -> bool {
        self.raw == !pin.level & 15
    }

    fn observe(&mut self, pin: top_bus::Received, samples: u8) -> bool {
        if self.matches(&pin) {
            return false;
        }
        let raw = !pin.level & 15;
        let tick = u64::from(SH2_TICKS);
        let qualified =
            pin.since.saturating_sub(self.since) >= u64::from(samples.clamp(2, 5)) * tick;
        let old = *self;
        self.settled = if qualified { old.raw } else { old.settled };
        self.pending = core::array::from_fn(|i| {
            let at = pin.since.saturating_add(i as u64 * tick);
            if at.saturating_sub(old.since) >= 5 * tick {
                self.settled
            } else {
                old.sample(at)
            }
        });
        self.raw = raw;
        self.since = pin.since;
        true
    }
}

fn internal_ma(op: I) -> bool {
    matches!(
        op,
        I::Mul
            | I::Dmuls
            | I::Dmulu
            | I::Mulu
            | I::Muls
            | I::Clrmac
            | I::StsMach
            | I::StsMacl
            | I::LdsMach
            | I::LdsMacl
    )
}
fn stalls_next_id(op: I) -> bool {
    late_fetch(op)
        || matches!(
            op,
            I::Mul
                | I::Dmuls
                | I::Dmulu
                | I::PushSr
                | I::PushGbr
                | I::PushVbr
                | I::PopSr
                | I::PopGbr
                | I::PopVbr
        )
}
fn late_fetch(op: I) -> bool {
    matches!(
        op,
        I::Macw | I::Macl | I::AndByte | I::OrByte | I::XorByte | I::TstByte | I::Tas
    )
}

impl Master<ProcessorTime> for Sh7604 {
    type Inputs = Inputs;
    fn now(&self) -> u64 {
        self.s.now
    }
    fn skip_to(&mut self, edge: u64) {
        if self.s.stage.properties().can_skip {
            let bound = if self.s.stage.properties().sleeping && !self.s.peripherals.standby() {
                self.s.peripherals.next_edge()
            } else {
                u64::MAX
            };
            let bound = if self.s.nmi_pending() {
                bound.min(self.s.nmi_ready)
            } else {
                bound
            };
            self.s.now = self.s.now.max(edge.min(bound));
            if self.s.stage.properties().sleeping {
                self.s.peripherals.advance(self.s.now.min(edge), true);
            }
        }
    }
    fn run<B: Bus<ProcessorTime>>(
        &mut self,
        bus: &mut B,
        inputs: &Inputs,
        mut limit: Limit,
    ) -> Stop {
        if !self.fast_paths || !self.pins_match(inputs) {
            self.irq_horizon = 0;
            if limit.steps != 0 {
                self.observe_pins_at(inputs, self.s.now);
            }
        }
        #[cfg(feature = "fold-coverage")]
        if self.s.now < self.irq_horizon {
            self.fold_coverage.kept_horizons += 1;
        }
        // A live horizon means the unchanged pins were already observed.
        // On this path the bus has no request to complete and reset has
        // already been captured. A cached Issue can use the existing drains
        // without entering the general phase loop.
        if !B::OBSERVED && !B::COUNT_STEPS && self.s.now < self.irq_horizon && !self.s.mem.active {
            while limit.steps != 0 {
                if self.s.now >= limit.until.min(bus.until()) {
                    limit.steps = 0;
                    break;
                }
                let stage = self.s.stage.properties();
                if stage.idle && self.blocks.is_some() {
                    match self.run_blocks(bus, limit.until, limit.steps) {
                        Ok(left) if left != limit.steps => {
                            limit.steps = left;
                            if self.s.mem.active {
                                break;
                            }
                            continue;
                        }
                        Ok(_) => {}
                        Err(stop) => {
                            self.flush_boundary();
                            return stop;
                        }
                    }
                }
                if stage.idle && (self.s.regs.pc & 1 != 0 || !self.select_idle_queue()) {
                    break;
                }
                if stage.idle && limit.steps == 1 {
                    #[cfg(feature = "phase-measurement")]
                    bus.phase_step(self.s.now);
                    self.s.stage = Stage::Issue;
                    limit.steps = 0;
                    #[cfg(feature = "fold-coverage")]
                    {
                        self.fold_coverage.entry_idle_cuts += 1;
                    }
                    break;
                }
                if !(stage.idle || stage.issue)
                    || self.s.now >= self.irq_horizon
                    || self.s.slot.is_some()
                {
                    break;
                }
                let Some(decoded) = self.drain_at_idle() else {
                    break;
                };
                #[cfg(feature = "fold-coverage")]
                {
                    self.fold_coverage.resumed_drains += u64::from(stage.issue);
                    self.fold_coverage.entry_drains += 1;
                }
                #[cfg(feature = "phase-measurement")]
                if stage.idle {
                    bus.phase_step(self.s.now);
                }
                limit.steps = self.drain_private(
                    bus,
                    limit.until,
                    limit.steps - u32::from(stage.idle),
                    decoded,
                );
            }
        }
        let stop = if limit.steps == 0 {
            Stop::Bound
        } else {
            self.run_inner(bus, inputs, limit)
        };
        self.flush_boundary();
        stop
    }
}
impl Sh7604 {
    #[allow(clippy::too_many_lines)]
    fn execute<B: Bus<ProcessorTime>>(&mut self, bus: &mut B, at: u64, steps: &mut u32) {
        let s = &mut self.s;
        let old_pc = s.regs.pc;
        if s.operand == 2 && matches!(self.instruction.op, I::Macw | I::Macl)
            || s.operand == 1
                && matches!(
                    self.instruction.op,
                    I::PushMach | I::PushMacl | I::PopMach | I::PopMacl
                )
        {
            let run = match self.instruction.op {
                I::Macw => 2,
                I::Macl => 4,
                _ => 0,
            };
            self.finish_multiplier_ma(bus, run);
        }
        let s = &mut self.s;
        let ex_at = s.shared_ex.take().unwrap_or(at);
        // The sequential successor is in ID during this EX.
        // A stalled ID takes a later sample at its actual slot.
        if s.operand == 0 && !late_fetch(self.instruction.op) {
            s.id_sample = Some(ex_at);
            s.id_level = if ex_at < at {
                s.ma_level
            } else {
                s.filter.sample(ex_at)
            };
        }

        if s.operand == 0 && B::OBSERVED {
            bus.probe(&top_bus::ProbeEvent::Insn {
                master: self.config.master,
                pc: old_pc,
                at: ex_at,
            });
        }
        if s.operand == 0
            && s.peripherals.ubc.compare(
                old_pc,
                CycleKind::Fetch,
                Size::Word,
                Sample::Transfer(u32::from(s.word)),
                false,
                false,
            )
        {
            self.exception(12, old_pc, Entry::Address);
            return;
        }
        // The instruction probe may refer to a shared earlier pipeline slot.
        // Consume the latch only when this EX actually runs, after the UBC veto.
        if B::OBSERVED && B::SH2_TRACE && s.operand == 0 {
            let master = self.config.master;
            bus.sh2_trace(master, || s.trace_instruction(master, at));
        }
        // A private register-only EX has no operand beat, redirect, or MA.
        // Leave delay slots and either UBC comparator on their full path.
        if self.fast_paths
            && s.operand == 0
            && s.slot.is_none()
            && !s.peripherals.ubc.enabled()
            && self.instruction.register_only
        {
            s.regs.register_effect(self.instruction.op, s.word);
            s.regs.pc = old_pc.wrapping_add(2);
            s.irq_defer = false;
            s.slots = 1u16.saturating_add(s.stalls);
            let ahead = old_pc.wrapping_add(4);
            if old_pc & 2 == 0 && !(s.pending_pair.is_some() && s.pending_addr == ahead) {
                s.discard = false;
                s.fetch_addr = ahead;
                s.stage = Stage::Prefetch;
            } else {
                s.stage = Stage::Charge;
            }
            return;
        }
        let stopped = s.peripherals.stop_multiplier() && self.instruction.product;
        let saved_product = (s.regs.mach, s.regs.macl);
        let beat = if stopped && !self.config.stopped_mac_reads {
            2
        } else {
            s.operand
        };
        if matches!(self.instruction.op, I::LdcSr | I::PopSr | I::Rte) {
            self.irq_horizon = 0;
        }
        let action = s.regs.execute_decoded(
            self.instruction.op,
            s.word,
            s.slot,
            beat,
            s.values,
            self.config.isa,
        );
        if stopped {
            (s.regs.mach, s.regs.macl) = saved_product;
        }
        match action {
            Action::Access(op) => {
                s.latch = op;
                if s.operand == 0 {
                    s.stage = Stage::OperandLead;
                    if let Some(target) = s.slot.filter(|target| target & 3 == 2) {
                        s.fetch_addr = target.wrapping_add(2);
                        s.discard = false;
                        s.stage = Stage::OperandFetch;
                    } else if !late_fetch(self.instruction.op)
                        && !matches!(
                            self.instruction.op,
                            I::PushSr | I::PushGbr | I::PushVbr | I::PopSr | I::PopGbr | I::PopVbr
                        )
                        && s.slot.is_none()
                        && old_pc & 2 == 0
                        && (!matches!(self.instruction.op, crate::decode::Instruction::Rte)
                            || self.config.rte_overrun)
                    {
                        s.discard = false;
                        s.fetch_addr = old_pc.wrapping_add(4);
                        s.stage = Stage::OperandFetch;
                    }
                } else if late_fetch(self.instruction.op) {
                    s.stage = Stage::SecondOperandEx;
                    if s.slot.is_none() && old_pc & 2 == 0 && !matches!(self.instruction.op, I::Tas)
                    {
                        s.fetch_addr = old_pc.wrapping_add(4);
                        s.discard = false;
                        s.stage = Stage::SecondOperandFetch;
                    }
                } else {
                    s.stage = Stage::Operand;
                }
            }
            Action::Exception { vector, saved_pc } => {
                let trap = matches!(self.instruction.op, I::Trapa) && s.slot.is_none();
                let entry = if trap { Entry::Trap } else { Entry::Illegal };
                // U-0186: only TRAPA draws the third IF by default.
                let overrun = trap && old_pc & 2 == 0;
                let shared = s.external_slots.min(1);
                self.exception(vector, saved_pc, entry);
                self.s.external_slots = shared;
                if overrun {
                    self.s.fetch_addr = old_pc.wrapping_add(4);
                    self.s.discard = true;
                    self.s.stage = Stage::ExceptionFetch;
                }
            }
            Action::Sleep => {
                self.irq_horizon = 0;
                s.slot = None;
                s.id_sample = None;
                s.stage = Stage::Sleep;
                s.peripherals.advance(at, false);
                if s.peripherals.standby() {
                    s.peripherals.dma.abandon(bus, at);
                }
                self.calendar.invalidate();
                s.peripherals.enter_sleep();
                self.retired = self.retired.wrapping_add(1);
                let slots = 3_u16.saturating_sub(s.external_slots);
                self.charge(bus, slots);
                // Sleep's charged exit can be past a board deadline.
                // Advance the sleeping peripherals on their due edge.
                if B::OBSERVED {
                    bus.probe(&top_bus::ProbeEvent::InsnEnd {
                        master: self.config.master,
                        at: self.s.now,
                    });
                    // The dormant state follows its instruction's end
                    // (ADR-0007 §7.1), once per SLEEP.
                    self.probe_accept(bus, top_bus::InputKind::Dormant);
                } else if B::BOUNDARY_RECEIPTS && self.s.now > bus.boundary_horizon() {
                    bus.retain_boundary(self.config.master, self.s.now, None);
                }
                if B::COUNT_STEPS {
                    bus.step();
                }
                #[cfg(feature = "phase-measurement")]
                bus.phase_step(at);
                *steps -= 1;
            }
            Action::Retire { slots, slot_target } => {
                s.break_after |= s.peripherals.ubc.compare(
                    old_pc,
                    CycleKind::Fetch,
                    Size::Word,
                    Sample::Transfer(u32::from(s.word)),
                    false,
                    true,
                );
                s.irq_defer = self.instruction.system_transfer;
                let in_slot = s.slot.is_some();
                let redirect = s.slot.is_some()
                    || s.regs.pc != old_pc.wrapping_add(2)
                    || (slots > 1 && matches!(self.instruction.op, I::Bt | I::Bf));
                if redirect {
                    if B::OBSERVED {
                        bus.sh2_origin(self.config.master, || Sh2Origin::Redirect {
                            slot: in_slot,
                        });
                    }
                    self.queue = self.target;
                    s.queue = s.target_pair.take();
                    s.queue_mask = 3;
                    s.queue_addr = s.regs.pc & !3;
                    if !in_slot {
                        s.id_sample = None;
                        s.pending_pair = None;
                    }
                    s.older_pair = None;
                }
                s.slot = slot_target;
                s.slots = slots.saturating_add(s.stalls)
                    + u16::from(self.config.rte_id_stall && matches!(self.instruction.op, I::Rte));
                s.stage = Stage::Charge;
                // A final MA and a silent younger IF occupy one slot
                // (P fig. 7.8). Carry its EX edge through retirement.
                if s.operand > 0
                    && slot_target.is_none()
                    && !matches!(
                        self.instruction.op,
                        I::PushSr
                            | I::PushGbr
                            | I::PushVbr
                            | I::PopSr
                            | I::PopGbr
                            | I::PopVbr
                            | I::TstByte
                            | I::Rte
                            | I::Tas
                    )
                {
                    s.shared_ex = Some(s.ma_start);
                }
                if slot_target.is_some_and(|target| target & 1 == 0 && target >> 29 != 7)
                    && (slots > 1
                        || !matches!(
                            self.instruction.op,
                            crate::decode::Instruction::Bts | crate::decode::Instruction::Bfs
                        ))
                {
                    s.stage = Stage::TargetLead;
                } else if redirect && !in_slot {
                    // The target demand IF and ID account for the last two branch slots.
                    s.slots = s.slots.saturating_sub(2);
                }
                let ahead = if in_slot {
                    s.regs.pc.wrapping_add(2)
                } else if old_pc & 2 == 0 {
                    old_pc.wrapping_add(4)
                } else {
                    old_pc.wrapping_add(6)
                };
                let conditional = matches!(self.instruction.op, I::Bt | I::Bf | I::Bts | I::Bfs);
                let taken = conditional && slots > 1;
                let fetch = if in_slot {
                    s.regs.pc & 3 == 2
                } else if taken {
                    old_pc & 2 == 0 && !self.config.no_branch_overrun
                } else if slot_target.is_some() && !conditional {
                    matches!(self.instruction.op, I::Rte)
                        && old_pc & 2 == 0
                        && self.config.rte_overrun
                } else {
                    old_pc & 2 == 0
                };
                if fetch && !(s.pending_pair.is_some() && s.pending_addr == ahead) {
                    s.discard = redirect && !in_slot;
                    s.fetch_addr = ahead;
                    if s.operand != 0
                        && !matches!(
                            self.instruction.op,
                            I::PopSr | I::PopGbr | I::PopVbr | I::TstByte
                        )
                    {
                        s.slots = s.slots.saturating_add(1);
                    }
                    s.stage = Stage::Prefetch;
                }
                if matches!(self.instruction.op, I::TstByte) {
                    let fetch = s.stage.properties().sequential_fetch;
                    self.sample_successor_irl(at);
                    if !fetch {
                        self.charge(bus, 1);
                    }
                    self.s.stage = if fetch {
                        Stage::InternalMaFetch
                    } else {
                        Stage::InternalMa
                    };
                } else if internal_ma(self.instruction.op) {
                    let fetch = s.stage.properties().sequential_fetch;
                    let long = matches!(self.instruction.op, I::Mul | I::Dmuls | I::Dmulu);
                    let lead = u16::from(long || !fetch).saturating_sub(s.external_slots.min(1))
                        + u16::from(long)
                        + s.stalls;
                    let id = self.s.now + u64::from(lead.saturating_sub(u16::from(!fetch))) * 7;
                    self.charge(bus, lead);
                    if long {
                        self.sample_successor_irl(id);
                    }
                    self.s.stage = if fetch {
                        Stage::InternalMaFetch
                    } else {
                        Stage::InternalMa
                    };
                }
            }
        }
    }
    #[inline]
    fn cached_fetch_index(&mut self, addr: u32) -> Option<usize> {
        if addr >> 29 != 0 || self.s.cache.ccr & 1 == 0 {
            return None;
        }
        let set = cache::CacheControl::set(addr);
        if let Some(way) = self.fetch_sets[set].recent_way(addr) {
            return Some(cache::index(way, addr & !3));
        }
        self.prime_fetch(addr, set)
    }

    // Only the slow tag lookup can establish a recent touch. A tag change,
    // a data access in the set or a data-array write drops that shortcut.
    #[inline(never)]
    fn prime_fetch(&mut self, addr: u32, set: usize) -> Option<usize> {
        let way = self.fetch_sets[set].touch(&mut self.s.cache, addr)?;
        let index = cache::index(way, addr & !3);
        self.predecode(index, addr);
        Some(index)
    }

    /// Bring the decoded copy of the line at `index` up to date for a fetch
    /// at `addr`. The LRU does not take part.
    #[inline]
    fn predecode(&mut self, index: usize, addr: u32) {
        if self.code_lines.claim(index, addr) {
            #[cfg(feature = "fold-coverage")]
            {
                self.fold_coverage.decoded_lines += 1;
            }
            let start = index & !15;
            for offset in (0..16_u32).step_by(4) {
                let index = start + offset as usize;
                let mut code = cache::fetch_pair(&self.data, index);
                if let Some(mask) = self.fetch_mask {
                    code ^= mask.pair((addr & !15) | offset);
                }
                self.decoded_ram[index / 4] = Decoded::pair(code);
            }
        }
    }

    #[inline]
    fn select_idle_queue(&mut self) -> bool {
        let s = &mut self.s;
        if s.older_pair.is_some() && s.older_addr == s.regs.pc & !3 {
            self.queue = self.older;
            s.queue = s.older_pair.take();
            s.queue_mask = s.older_mask;
            s.queue_addr = s.older_addr;
        }
        if s.pending_pair.is_some() && s.pending_addr == s.regs.pc & !3 {
            s.queue_mask = s.pending_mask;
            self.queue = self.pending;
            s.queue = s.pending_pair.take();
            s.queue_addr = s.pending_addr;
        }
        s.queue.is_some()
            && s.queue_addr == s.regs.pc & !3
            && s.queue_mask & (1 << ((s.regs.pc >> 1) & 1)) != 0
    }

    #[inline]
    fn drain_at_idle(&self) -> Option<Decoded> {
        let s = &self.s;
        let pc = s.regs.pc;
        let second = pc & 2 != 0;
        let decoded = &self.queue.as_ref()?[usize::from(second)];
        if !decoded.can_drain && !crate::isa::branch(decoded.op) {
            return None;
        }
        let next = pc.wrapping_add(2);
        if second
            && !(s.pending_pair.is_some() && s.pending_addr == next)
            && !(s.older_pair.is_some() && s.older_addr == next)
        {
            // A demand IF in ID occupies its own slot.
            return None;
        }
        Some(*decoded)
    }

    // Inside the horizon the old Issue/Execute/Prefetch/Charge sequence has
    // no interrupt or UBC work. Keep both budget cuts and materialize the
    // saved latches before returning to the stage machine or the caller.
    #[inline]
    fn drain_private<B: Bus<ProcessorTime>>(
        &mut self,
        bus: &mut B,
        until: u64,
        steps: u32,
        decoded: Decoded,
    ) -> u32 {
        if decoded.register_only {
            self.drain_registers(bus, until, steps, decoded)
        } else if decoded.can_drain {
            self.drain_loads(bus, until, steps, decoded)
        } else {
            self.drain_branches(bus, until, steps, decoded)
        }
    }

    #[inline(never)]
    fn drain_registers<B: Bus<ProcessorTime>>(
        &mut self,
        bus: &mut B,
        until: u64,
        mut steps: u32,
        mut decoded: Decoded,
    ) -> u32 {
        let first_at = self.s.now;
        let entry_steps = steps;
        self.s.stage = Stage::Idle;
        let bound = until.min(self.irq_horizon);
        let s = &mut self.s;
        // Only the first issue can inherit an MA overlap or a load hazard.
        // Register-only instructions clear the load interlock and do not set it.
        let hazard = s
            .interlocks
            .load_hazard(decoded, self.config.load_source_stalls);
        let shared = s.shared_ex.take();
        let mut stalls = u16::from(hazard && shared.is_none());
        // A first-half EX that fetches ahead splits the older MA. A load-use
        // stall can also consume the shared slot, leaving no EX credit.
        let shared = shared.filter(|_| s.regs.pc & 2 != 0 && !hazard);
        let mut external_slots = u16::from(shared.is_some());
        let mut ex_at = shared.unwrap_or(first_at);
        let mut previous_sample = None;
        // No cache writes or competing LRU touches occur in this drain.
        let mut recent_line = u32::MAX;
        let at = loop {
            let s = &mut self.s;
            let at = s.now;
            let pc = s.regs.pc;
            let second = pc & 2 != 0;
            s.regs.apply_register_form(decoded.op, decoded.word);
            s.regs.pc = pc.wrapping_add(2);

            let ahead = pc.wrapping_add(4);
            if !(second || s.pending_pair.is_some() && s.pending_addr == ahead) {
                s.discard = false;
                s.fetch_addr = ahead;
                let line = ahead & !15;
                let index = if line == recent_line & !3 {
                    #[cfg(feature = "fold-coverage")]
                    {
                        self.fold_coverage.recent_prefetches += 1;
                    }
                    cache::index(recent_line as usize, ahead & !3)
                } else if let Some(index) = self.cached_fetch_index(ahead) {
                    recent_line = line | u32::from((index >> 10).to_le_bytes()[0] & 3);
                    index
                } else {
                    self.instruction = decoded;
                    self.s.stage = Stage::Prefetch;
                    break at;
                };
                let pair = self.decoded_ram[index / 4];
                self.s.fetch_pair = true;
                self.latch_prefetch(Decoded::code(&pair), Some(pair), 3);
            }
            // The private IF hit issues no bus call. Charge is still at the
            // legal edge checked before Issue, and can move the bus bound.
            self.charge(bus, 1 + stalls - external_slots);
            #[cfg(feature = "phase-measurement")]
            bus.phase_step(at);
            steps -= 1;
            if steps <= 1 || self.s.now >= bound.min(bus.until()) {
                break at;
            }
            // In the same pair selection has already run for this address.
            // A look-ahead can only add or move pairs at other addresses.
            if if second {
                !self.select_idle_queue()
            } else {
                self.s.queue_mask & 2 == 0
            } {
                break at;
            }
            let Some(pair) = self.queue.as_ref() else {
                break at;
            };
            // The new first half cannot need demand IF. The new second
            // half already has its successor from the look-ahead above.
            let next = &pair[usize::from(!second)];
            if !next.register_only {
                break at;
            }
            #[cfg(feature = "phase-measurement")]
            bus.phase_step(at);
            steps -= 1;
            previous_sample = Some(ex_at.min(at));
            ex_at = self.s.now;
            stalls = 0;
            external_slots = 0;
            decoded = *next;
        };

        self.finish_drained_id(first_at, at, ex_at, previous_sample);
        let s = &mut self.s;
        s.external_slots = external_slots;
        s.stalls = stalls;
        s.slots = 1 + stalls;
        s.irq_defer = false;
        s.operand = 0;
        s.word = decoded.word;
        let spent = u64::from(entry_steps - steps) + 1;
        let retired = spent / 2;
        if retired != 0 {
            self.retired = self
                .retired
                .wrapping_add(retired - u64::from(s.asynchronous_entry));
            s.asynchronous_entry = false;
        }
        self.peripheral_boundary = at;
        #[cfg(feature = "fold-coverage")]
        {
            // Complete instructions cost two steps. The final Issue may
            // have left a prefetch, and the first Idle may predate this run.
            let issued = spent.div_ceil(2);
            self.fold_coverage.drained_issues += issued;
            self.fold_coverage.elided_id_samples += issued.saturating_sub(2);
        }
        steps
    }

    // Inside the horizon, fold silent EX/IF/MA while keeping each budget
    // cut and materializing the same continuation when we have to yield.
    #[inline(never)]
    #[allow(clippy::too_many_lines)]
    fn drain_loads<B: Bus<ProcessorTime>>(
        &mut self,
        bus: &mut B,
        until: u64,
        mut steps: u32,
        mut decoded: Decoded,
    ) -> u32 {
        let first_at = self.s.now;
        let mut retired = 0;
        self.s.stage = Stage::Idle;
        let bound = until.min(self.irq_horizon);
        let s = &mut self.s;
        let shared = s.shared_ex.take().filter(|_| s.regs.pc & 2 != 0);
        let mut shared_ex = shared.is_some();
        let mut ex_at = shared.unwrap_or(first_at);
        let mut previous_sample = None;

        // A stale predecode must drop the recent fetch shortcut. All cache
        // writes and tag changes leave this drain. Reads inside it must drop
        // both the set hint and this local hint when they touch its set.
        let mut recent_line = u32::MAX;
        // A data way is reusable only while its LRU touch still owns the
        // set. This hint is local to the drain, where nothing writes RAM or
        // tags. It cannot survive a store, fill, purge, array or host access.
        let mut recent_data = u32::MAX;
        let mut has_ma = false;
        let (at, op) = loop {
            let at = self.s.now;
            let pc = self.s.regs.pc;
            let second = pc & 2 != 0;
            let ahead = pc.wrapping_add(4);
            let load = crate::isa::Load::decode(decoded.op).expect("decoded memory load");
            let op = load.address(&self.s.regs, decoded.word, ahead);
            load.postincrement(&mut self.s.regs, decoded.word, op.address);

            // Operand IF runs before MA, even if it replaces a pending IF
            // for the same address. First-half EX cannot share the older MA.
            if !second {
                self.s.discard = false;
                self.s.fetch_addr = ahead;
                let line = ahead & !15;
                let index = if line == recent_line & !3 {
                    #[cfg(feature = "fold-coverage")]
                    {
                        self.fold_coverage.recent_prefetches += 1;
                    }
                    cache::index(recent_line as usize, ahead & !3)
                } else if let Some(index) = self.cached_fetch_index(ahead) {
                    if CacheControl::set(ahead) == CacheControl::set(recent_data) {
                        #[cfg(feature = "fold-coverage")]
                        if recent_data != u32::MAX {
                            self.fold_coverage.fetch_load_conflicts += 1;
                        }
                        recent_data = u32::MAX;
                    }
                    recent_line = line | u32::from((index >> 10).to_le_bytes()[0] & 3);
                    index
                } else {
                    self.s.stage = Stage::OperandFetch;
                    break (at, op);
                };
                let pair = self.decoded_ram[index / 4];
                self.s.fetch_pair = true;
                self.latch_prefetch(Decoded::code(&pair), Some(pair), 3);
            }
            // Even a shared EX spends the OperandLead budget step.
            if !shared_ex {
                self.charge(bus, 1);
            }
            #[cfg(feature = "phase-measurement")]
            bus.phase_step(at);
            steps -= 1;
            let ma = self.s.now;
            if steps == 0 || ma >= until.min(bus.until()) {
                self.s.stage = Stage::Operand;
                break (at, op);
            }
            let addr = op.address;
            if addr & (op.size as u32 - 1) != 0 {
                self.s.stage = Stage::Operand;
                break (at, op);
            }
            let line = addr & !15;
            let way = if line == recent_data & !3 {
                #[cfg(feature = "fold-coverage")]
                {
                    self.fold_coverage.reused_load_ways += 1;
                }
                recent_data as usize & 3
            } else if addr >> 29 == 0
                && self.s.cache.ccr & 1 != 0
                && let Some(way) = self.s.cache.lookup(addr)
            {
                let set = CacheControl::set(addr);
                self.s.cache.touch(addr, way);
                self.fetch_sets[set].forget_touch();
                if set == CacheControl::set(recent_line) {
                    #[cfg(feature = "fold-coverage")]
                    if recent_line != u32::MAX {
                        self.fold_coverage.load_fetch_conflicts += 1;
                    }
                    recent_line = u32::MAX;
                }
                recent_data = line | u32::from(way.to_le_bytes()[0]);
                way
            } else {
                self.s.stage = Stage::Operand;
                break (at, op);
            };
            let index = cache::index(way, addr);
            let word = cache::fetch_pair(&self.data, index & !3);
            let value = match op.size {
                Size::Long => word,
                Size::Word => (word >> ((2 - (addr & 2)) * 8)) & 0xffff,
                Size::Byte => (word >> ((3 - (addr & 3)) * 8)) & 0xff,
            };
            self.s.values[0] = value;
            self.s.ma_start = ma;
            has_ma = true;
            self.charge(bus, 1);
            if self.s.now >= until.min(bus.until()) {
                self.s.stage = Stage::Execute;
                break (at, op);
            }
            load.writeback(&mut self.s.regs, decoded.word, value);
            self.s.regs.pc = pc.wrapping_add(2);
            retired += 1;

            #[cfg(feature = "phase-measurement")]
            bus.phase_step(at);
            steps -= 1;
            if steps <= 1 || self.s.now >= bound {
                break (at, op);
            }
            // In the same pair selection has already run for this address.
            // A look-ahead can only add or move pairs at other addresses.
            if if second {
                !self.select_idle_queue()
            } else {
                self.s.queue_mask & 2 == 0
            } {
                break (at, op);
            }
            let Some(pair) = self.queue.as_ref() else {
                break (at, op);
            };
            let next = pair[usize::from(!second)];
            if !next.can_drain || next.register_only {
                break (at, op);
            }
            #[cfg(feature = "phase-measurement")]
            bus.phase_step(at);
            steps -= 1;
            previous_sample = Some(ex_at.min(at));
            shared_ex = !second;
            ex_at = if shared_ex { ma } else { self.s.now };
            decoded = next;
        };

        self.finish_drained_id(first_at, at, ex_at, previous_sample);
        let s = &mut self.s;
        if has_ma {
            s.ma_level = s.filter.sample(s.ma_start);
        }
        // Only a completed load has advanced the PC and can lend its MA
        // to the next EX. Earlier cuts resume on the original opcode.
        let cut = s.stage.properties();
        let retired_last = cut.idle;
        let read_last = retired_last || cut.execute;
        s.shared_ex = retired_last.then_some(s.ma_start);
        s.external_slots = if read_last { 2 } else { u16::from(cut.operand) };
        s.stalls = 0;
        s.slots = if retired_last { 1 } else { 9 };
        s.irq_defer = false;
        s.operand = u8::from(read_last);
        s.latch = op;
        s.interlocks.record_load(decoded);
        s.word = decoded.word;
        self.instruction = decoded;
        if retired != 0 {
            self.retired = self
                .retired
                .wrapping_add(retired - u64::from(s.asynchronous_entry));
            s.asynchronous_entry = false;
        }
        self.peripheral_boundary = at;
        #[cfg(feature = "fold-coverage")]
        {
            let issued = retired + u64::from(!retired_last);
            self.fold_coverage.drained_loads += retired;
            self.fold_coverage.drained_issues += issued;
            self.fold_coverage.elided_id_samples += issued.saturating_sub(2);
        }
        steps
    }

    #[inline]
    fn store_at_issue(&self) -> Option<Decoded> {
        let s = &self.s;
        if s.cache.ccr & 1 == 0 {
            return None;
        }
        let pc = s.regs.pc;
        let second = pc & 2 != 0;
        let decoded = self.queue.as_ref()?[usize::from(second)];
        if !crate::isa::store(decoded.op)
            || second
                && s.slot.is_none()
                && !(s.pending_pair.is_some() && s.pending_addr == pc.wrapping_add(2))
                && !(s.older_pair.is_some() && s.older_addr == pc.wrapping_add(2))
        {
            return None;
        }
        Some(decoded)
    }

    // Idle (or the caller of Issue) has already spent the issue step.
    // Only aligned plain-memory stores can skip access's classification.
    // Their bus cycles still use the ordinary request and saved continuation.
    #[inline(never)]
    #[allow(clippy::too_many_lines)]
    fn drain_stores<B: Bus<ProcessorTime>>(
        &mut self,
        bus: &mut B,
        until: u64,
        mut steps: u32,
        mut decoded: Decoded,
    ) -> Result<u32, Stop> {
        loop {
            let at = self.s.now;
            self.peripheral_boundary = at;
            let s = &mut self.s;
            let pc = s.regs.pc;
            let slot = s.slot;
            #[cfg(feature = "fold-coverage")]
            if slot.is_some() {
                self.fold_coverage.store_slots += 1;
            }
            let after = slot.unwrap_or(pc.wrapping_add(2));
            let first_half = pc & 2 == 0;
            let fetch = if slot.is_some() {
                after & 3 == 2
            } else {
                first_half
            };
            let ahead = if slot.is_some() {
                after.wrapping_add(2)
            } else {
                pc.wrapping_add(4)
            };
            if slot.is_some() {
                s.pending_pair = None;
                s.older_pair = None;
            }
            let level = s.filter.sample(at);
            s.qualified = if s.id_sample.is_some() {
                s.id_level
            } else {
                level
            };
            let shared = s.shared_ex.take();
            let hazard = s
                .interlocks
                .load_hazard(decoded, self.config.load_source_stalls);
            #[cfg(feature = "fold-coverage")]
            if hazard && shared.is_some() {
                self.fold_coverage.store_load_hazards += 1;
            }
            s.stalls = u16::from(hazard && shared.is_none());
            let shared = shared.filter(|_| !first_half && !hazard);
            s.id_sample = Some(shared.unwrap_or(at));
            s.id_level = if shared.is_some_and(|edge| edge < at) {
                s.ma_level
            } else {
                level
            };
            s.external_slots = u16::from(shared.is_some());
            s.irq_defer = false;
            s.word = decoded.word;
            self.instruction = decoded;
            s.operand = 0;
            s.slots = 9;
            let op = s.regs.store_operand(decoded.op, decoded.word);
            s.latch = op;
            // Do the operand IF before MA, even when it replaces a pending
            // pair. Already fetched opcodes survive a self-modifying store.
            if fetch {
                s.discard = false;
                s.fetch_addr = ahead;
                let Some(index) = self.cached_fetch_index(ahead) else {
                    #[cfg(feature = "fold-coverage")]
                    {
                        self.fold_coverage.store_if_miss += 1;
                    }
                    self.s.stage = Stage::OperandFetch;
                    return Ok(steps);
                };
                self.s.fetch_pair = true;
                let pair = self.decoded_ram[index / 4];
                self.latch_prefetch(Decoded::code(&pair), Some(pair), 3);
            }
            self.s.stage = Stage::Operand;
            if shared.is_none() {
                self.charge(bus, 1);
                self.s.external_slots = 1;
            }
            #[cfg(feature = "phase-measurement")]
            bus.phase_step(at);
            steps -= 1;
            let ma = self.s.now;
            let addr = op.address;
            if steps == 0 || ma >= until.min(bus.until()) {
                #[cfg(feature = "fold-coverage")]
                {
                    self.fold_coverage.store_lead_cut += 1;
                }
                return Ok(steps);
            }
            if addr & (op.size as u32 - 1) != 0 {
                #[cfg(feature = "fold-coverage")]
                {
                    self.fold_coverage.store_unaligned += 1;
                }
                return Ok(steps);
            }
            if addr >> 29 >= 2 {
                #[cfg(feature = "fold-coverage")]
                {
                    self.fold_coverage.store_special[(addr >> 29) as usize] += 1;
                }
                return Ok(steps);
            }
            let s = &mut self.s;
            s.ma_start = ma;
            s.ma_level = s.filter.sample(ma);
            let way = if addr >> 29 == 0 {
                s.cache.lookup(addr)
            } else {
                None
            };
            #[cfg(feature = "fold-coverage")]
            {
                if addr >> 29 == 1 {
                    self.fold_coverage.store_through += 1;
                } else if way.is_none() {
                    self.fold_coverage.store_misses += 1;
                } else {
                    self.fold_coverage.store_hits += 1;
                    if addr & !15 == pc & !15 {
                        self.fold_coverage.store_code_line += 1;
                    } else if CacheControl::set(addr) == CacheControl::set(pc) {
                        self.fold_coverage.store_code_set += 1;
                    }
                }
            }
            if let Some(way) = way {
                // Invalidate before posting: no cached IF may reuse this
                // set's LRU hint or skip rebuilding its stale predecode.
                s.cache.touch(addr, way);
                self.fetch_sets[CacheControl::set(addr)].forget_touch();
            }
            self.request(op, None);
            let cycle = match bus.cycle(&self.s.mem.req) {
                Access::Done(cycle) => cycle,
                Access::Posted => {
                    #[cfg(feature = "fold-coverage")]
                    {
                        self.fold_coverage.store_posted += 1;
                    }
                    return Err(Stop::Blocked);
                }
                Access::Granted(t) => {
                    #[cfg(feature = "fold-coverage")]
                    {
                        self.fold_coverage.store_granted += 1;
                        self.fold_coverage.store_open_wait += u64::from(t.effect.is_none());
                    }
                    self.s.mem.grant = true;
                    self.s.mem.open_wait = t.effect.is_none();
                    self.s.now = t.effect.unwrap_or(t.grant);
                    #[cfg(feature = "phase-measurement")]
                    bus.phase_step(ma);
                    return Ok(steps - 1);
                }
            };
            if let Some(way) = way {
                // Done returns within this call, so the latched hit way
                // is still current. Deferred results use result's lookup.
                cache::put(
                    &mut self.code_lines,
                    &mut self.data,
                    cache::index(way, addr),
                    op.size,
                    op.data,
                );
            }
            let s = &mut self.s;
            s.now = if cycle.end == ma {
                ma + u64::from(SH2_TICKS)
            } else {
                cycle.end
            };
            s.last_bus = cycle.data;
            s.mem.active = false;
            s.external_slots += 1;
            s.values[0] = cycle.data;
            s.operand = 1;
            let bound = until.min(bus.until());
            #[cfg(feature = "phase-measurement")]
            bus.phase_step(at);
            steps -= 1;
            if steps == 0 || s.now >= bound {
                #[cfg(feature = "fold-coverage")]
                {
                    self.fold_coverage.store_done_cut += 1;
                }
                s.stage = Stage::Execute;
                return Ok(steps);
            }

            // The operand IF already supplied the only possible younger IF.
            // Two slots are covered (EX or the preceding MA, and this MA),
            // including the at-most-one load-use stall.
            s.regs.pc = after;
            if slot.is_some() {
                self.queue = self.target;
                s.queue = s.target_pair.take();
                s.queue_mask = 3;
                s.queue_addr = after & !3;
                s.older_pair = None;
            }
            s.slot = None;
            s.slots = 1 + s.stalls;
            s.shared_ex = Some(ma);
            s.stage = Stage::Idle;
            self.retired = self.retired.wrapping_add(u64::from(!s.asynchronous_entry));
            s.asynchronous_entry = false;
            #[cfg(feature = "fold-coverage")]
            {
                self.fold_coverage.store_retired += 1;
                self.fold_coverage.store_slot_retired += u64::from(slot.is_some());
            }
            #[cfg(feature = "phase-measurement")]
            bus.phase_step(at);
            steps -= 1;
            if steps <= 1 || s.now >= bound.min(self.irq_horizon) || after & 1 != 0 {
                return Ok(steps);
            }
            if !self.select_idle_queue() {
                return Ok(steps);
            }
            let Some(next) = self.store_at_issue() else {
                return Ok(steps);
            };
            #[cfg(feature = "phase-measurement")]
            bus.phase_step(at);
            steps -= 1;
            #[cfg(feature = "fold-coverage")]
            {
                self.fold_coverage.store_chained += 1;
            }
            decoded = next;
        }
    }

    #[inline]
    fn target_lead(&mut self, bus: &mut impl Bus<ProcessorTime>) {
        let s = &mut self.s;
        s.id_sample = None;
        // P figs. 7.80, 7.82, 7.92: target IF shares the last branch slot.
        let lead = s.slots.saturating_sub(1).saturating_sub(s.external_slots);
        self.charge(bus, lead);
        self.s.slots = 1;
        self.s.external_slots = 0;
        self.s.fetch_addr = self.s.slot.unwrap_or(self.s.regs.pc);
        self.s.stage = Stage::TargetFetch;
    }

    // Idle has already spent its step. TargetLead and Charge can each
    // exhaust the budget, even when both IFs hit in the cache.
    #[inline(never)]
    #[allow(clippy::too_many_lines)]
    fn drain_branches<B: Bus<ProcessorTime>>(
        &mut self,
        bus: &mut B,
        until: u64,
        mut steps: u32,
        mut decoded: Decoded,
    ) -> u32 {
        loop {
            let at = self.s.now;
            self.peripheral_boundary = at;
            let s = &mut self.s;
            let pc = s.regs.pc;
            let in_slot = s.slot.is_some();
            let first_half = pc & 2 == 0;
            let (after, slot, slots) = if let Some(target) = s.slot {
                s.pending_pair = None;
                s.older_pair = None;
                (target, None, 1)
            } else {
                s.regs
                    .branch_flow(decoded.op, decoded.word, self.config.isa.untaken_slot)
            };
            let conditional = matches!(decoded.op, I::Bt | I::Bf | I::Bts | I::Bfs);
            let taken = conditional && slots > 1;
            let overrun = taken && !self.config.no_branch_overrun;
            let sequential = !taken && (conditional || slot.is_none()) || overrun;

            let level = s.filter.sample(at);
            s.qualified = if s.id_sample.is_some() {
                s.id_level
            } else {
                level
            };
            let hazard = s
                .interlocks
                .load_hazard(decoded, self.config.load_source_stalls);
            let shared = s.shared_ex.take();
            // The EX split test is based on the instruction, even when
            // the slot substitutes a target-path fetch for that IF.
            s.stalls = u16::from(hazard && shared.is_none());
            let shared = shared.filter(|_| !(first_half && (in_slot || sequential)));
            let shared = shared.filter(|_| !hazard);
            s.external_slots = u16::from(shared.is_some());
            s.id_sample = Some(shared.unwrap_or(at));
            s.id_level = if shared.is_some_and(|edge| edge < at) {
                s.ma_level
            } else {
                level
            };
            self.instruction = decoded;
            s.word = decoded.word;
            s.operand = 0;
            s.irq_defer = false;
            if in_slot {
                if decoded.register_only {
                    s.regs.register_effect(decoded.op, decoded.word);
                } else if !self.drain_slot_load(bus, until, &mut steps, decoded, after) {
                    return steps;
                }
            }
            let s = &mut self.s;
            s.regs.pc = after;

            let redirect = in_slot || after != pc.wrapping_add(2) || taken && slot.is_none();
            if redirect {
                self.queue = self.target;
                s.queue = s.target_pair.take();
                s.queue_mask = 3;
                s.queue_addr = after & !3;
                if !in_slot {
                    s.id_sample = None;
                    s.pending_pair = None;
                }
                s.older_pair = None;
            }
            s.slot = slot;
            s.slots = slots + s.stalls;
            s.stage = Stage::Charge;
            if slot.is_some_and(|target| target & 1 == 0 && target >> 29 != 7) && slots > 1 {
                s.stage = Stage::TargetLead;
            } else if redirect && !in_slot {
                s.slots = s.slots.saturating_sub(2);
            }
            let ahead = if in_slot {
                after.wrapping_add(2)
            } else {
                pc.wrapping_add(4)
            };
            let fetch = if in_slot {
                after & 3 == 2
            } else {
                first_half && sequential
            };
            if fetch && !(s.pending_pair.is_some() && s.pending_addr == ahead) {
                s.discard = redirect && !in_slot;
                s.fetch_addr = ahead;
                s.stage = Stage::Prefetch;
                if !self.drain_branch_fetch(ahead) {
                    return steps;
                }
                #[cfg(feature = "fold-coverage")]
                if self.s.discard {
                    self.fold_coverage.discarded_branch_fetches += 1;
                }
            }
            if self.s.stage.properties().target_lead {
                self.target_lead(bus);
                #[cfg(feature = "phase-measurement")]
                bus.phase_step(at);
                steps -= 1;
                if steps == 0 || self.s.now >= until.min(bus.until()) {
                    return steps;
                }
                let Some(index) = self.cached_fetch_index(self.s.fetch_addr) else {
                    return steps;
                };
                self.s.fetch_pair = true;
                let pair = self.decoded_ram[index / 4];
                self.s.target_pair = Some(Decoded::code(&pair));
                self.target = Some(pair);
                #[cfg(feature = "fold-coverage")]
                {
                    self.fold_coverage.drained_targets += 1;
                }
            }
            // Only Charge remains. Unlike handler retirement, this always
            // lands on Idle.
            self.charge(bus, self.s.slots.saturating_sub(self.s.external_slots));
            self.s.stage = Stage::Idle;
            self.retired = self
                .retired
                .wrapping_add(u64::from(!self.s.asynchronous_entry));
            self.s.asynchronous_entry = false;
            #[cfg(feature = "fold-coverage")]
            if in_slot {
                self.fold_coverage.drained_slots += 1;
            } else {
                self.fold_coverage.drained_branches += 1;
            }
            #[cfg(feature = "phase-measurement")]
            bus.phase_step(at);
            steps -= 1;
            let bound = until.min(bus.until());
            if steps == 0 || self.s.now >= bound {
                return steps;
            }
            if redirect && !in_slot {
                // A non-delayed redirect has no slot to hold the target IF.
                // Spend its demand-IF Idle step here, then let RefillId
                // sample interrupts at the normal edge.
                #[cfg(feature = "phase-measurement")]
                bus.phase_step(at);
                steps -= 1;
                self.s.external_slots = 0;
                self.s.fetch_addr = after;
                self.s.stage = Stage::Fetch;
                if steps != 0 && self.drain_branch_fetch(after) {
                    self.charge(bus, 1);
                    #[cfg(feature = "fold-coverage")]
                    {
                        self.fold_coverage.drained_demands += 1;
                    }
                }
                return steps;
            }
            if steps <= 1 || self.s.now >= self.irq_horizon || after & 1 != 0 {
                return steps;
            }
            // A first-half branch already owns its slot in the same pair.
            // A retiring slot installs the target pair itself. Only a
            // sequential move across pairs needs another queue selection.
            if if in_slot || first_half {
                self.s.queue.is_none() || self.s.queue_mask & (1 << ((after >> 1) & 1)) == 0
            } else {
                !self.select_idle_queue()
            } {
                return steps;
            }
            let Some(pair) = self.queue.as_ref() else {
                return steps;
            };
            let next = pair[((after >> 1) & 1) as usize];
            if slot.is_some() {
                if !next.can_drain {
                    return steps;
                }
            } else if !crate::isa::branch(next.op)
                || after & 2 != 0
                    && !(self.s.pending_pair.is_some()
                        && self.s.pending_addr == after.wrapping_add(2))
                    && !(self.s.older_pair.is_some() && self.s.older_addr == after.wrapping_add(2))
            {
                return steps;
            }
            #[cfg(feature = "phase-measurement")]
            bus.phase_step(at);
            steps -= 1;
            decoded = next;
        }
    }

    fn drain_slot_load(
        &mut self,
        bus: &mut impl Bus<ProcessorTime>,
        until: u64,
        steps: &mut u32,
        decoded: Decoded,
        target: u32,
    ) -> bool {
        let s = &mut self.s;
        let load = crate::isa::Load::decode(decoded.op).expect("decoded slot load");
        let ahead = target.wrapping_add(2);
        let op = load.address(&s.regs, decoded.word, ahead);
        load.postincrement(&mut s.regs, decoded.word, op.address);
        s.slots = 9;
        s.latch = op;
        s.stage = Stage::OperandLead;
        if target & 3 == 2 {
            s.discard = false;
            s.fetch_addr = ahead;
            s.stage = Stage::OperandFetch;
            if !self.drain_branch_fetch(ahead) {
                return false;
            }
        }
        let lead_slots = 1u16.saturating_sub(self.s.external_slots);
        #[cfg(feature = "phase-measurement")]
        bus.phase_step(self.s.now);
        self.charge(bus, lead_slots);
        self.s.external_slots += lead_slots;
        self.s.stage = Stage::Operand;
        *steps -= 1;

        let at = self.s.now;
        let addr = op.address;
        if *steps == 0
            || at >= until.min(bus.until())
            || addr >> 29 != 0
            || addr & (op.size as u32 - 1) != 0
            || self.s.cache.ccr & 1 == 0
        {
            return false;
        }
        let Some(way) = self.s.cache.lookup(addr) else {
            return false;
        };
        let s = &mut self.s;
        s.cache.touch(addr, way);
        self.fetch_sets[CacheControl::set(addr)].forget_touch();
        let value = cache::get(&self.data, cache::index(way, addr), op.size);
        s.values[0] = value;
        s.ma_start = at;
        s.ma_level = s.filter.sample(at);
        s.operand = 1;
        s.external_slots += 1;
        s.stage = Stage::Execute;
        self.charge(bus, 1);
        if self.s.now >= until.min(bus.until()) {
            return false;
        }

        load.writeback(&mut self.s.regs, decoded.word, value);
        self.s.shared_ex = Some(at);
        #[cfg(feature = "fold-coverage")]
        {
            self.fold_coverage.drained_slot_loads += 1;
        }
        true
    }

    #[inline]
    fn drain_branch_fetch(&mut self, addr: u32) -> bool {
        let Some(index) = self.cached_fetch_index(addr) else {
            return false;
        };
        let pair = self.decoded_ram[index / 4];
        self.s.fetch_pair = true;
        self.complete_fetch(Decoded::code(&pair), Some(pair));
        true
    }

    fn finish_drained_id(
        &mut self,
        first_at: u64,
        at: u64,
        ex_at: u64,
        previous_sample: Option<u64>,
    ) {
        // The filter is unchanged throughout the drain. Only the last two
        // ID samples can survive it. An EX edge before entry belongs to the
        // already sampled MA slot, which only the first instruction can share.
        let s = &mut self.s;
        let sample = |edge| {
            if edge < first_at {
                s.ma_level
            } else {
                s.filter.sample(edge)
            }
        };
        s.qualified = previous_sample.map_or_else(
            || {
                s.id_sample
                    .map_or_else(|| s.filter.sample(first_at), |_| s.id_level)
            },
            sample,
        );
        s.id_sample = Some(ex_at);
        s.id_level = sample(ex_at.min(at));
    }

    #[inline]
    fn sample_fetch_irl(&mut self, at: u64) {
        if self.s.stage.properties().second_operand_fetch {
            // Fig. 7.26: after splitting MA/IF, ID is in the IF half.
            self.sample_successor_irl(at);
        }
        if self.s.stage.properties().sequential_fetch
            && matches!(
                self.instruction.op,
                I::Tas | I::PushSr | I::PushGbr | I::PushVbr
            )
        {
            self.sample_successor_irl(at);
        }
    }

    #[inline]
    fn can_issue_uncached_fetch(&self) -> bool {
        let space = self.s.fetch_addr >> 29;
        self.fast_paths && (space == 1 || space == 0 && self.s.cache.ccr & 1 == 0)
    }

    // Only spaces 0 (CE clear) and 1 can reach this path. Both issue an
    // aligned longword IF, with no tag lookup, fill or on-chip side effect.
    #[inline]
    fn issue_uncached_fetch(&mut self, at: u64) {
        #[cfg(feature = "fold-coverage")]
        {
            if self.s.fetch_addr >> 29 == 1 {
                self.fold_coverage.uncached_fetch_through += 1;
            } else {
                self.fold_coverage.uncached_fetch_ce_off += 1;
            }
        }
        self.s.fetch_pair = true;
        self.sample_fetch_irl(at);
        self.request(
            Operand {
                kind: CycleKind::Fetch,
                size: Size::Long,
                address: self.s.fetch_addr & !3,
                data: 0,
            },
            None,
        );
    }

    // Complete the same bus turn the stage loop would run next. Keep its
    // request and continuation intact for Posted and Granted delivery.
    #[inline]
    fn cycle_uncached_fetch<B: Bus<ProcessorTime>>(&mut self, bus: &mut B) -> Result<(), Stop> {
        match bus.cycle(&self.s.mem.req) {
            Access::Done(c) => {
                self.result(bus, c.data, c.effect, c.end);
                #[cfg(feature = "fold-coverage")]
                {
                    self.fold_coverage.uncached_fetch_inline += 1;
                }
            }
            Access::Posted => {
                #[cfg(feature = "fold-coverage")]
                {
                    self.fold_coverage.uncached_fetch_posted += 1;
                }
                return Err(Stop::Blocked);
            }
            Access::Granted(t) => {
                self.s.mem.grant = true;
                self.s.mem.open_wait = t.effect.is_none();
                self.s.now = t.effect.unwrap_or(t.grant);
                #[cfg(feature = "fold-coverage")]
                {
                    self.fold_coverage.uncached_fetch_granted += 1;
                    self.fold_coverage.uncached_fetch_open_wait += u64::from(t.effect.is_none());
                }
            }
        }
        Ok(())
    }

    #[allow(clippy::too_many_lines)]
    fn fetch<B: Bus<ProcessorTime>>(&mut self, bus: &mut B, at: u64) {
        let addr = self.s.fetch_addr;
        let space = addr >> 29;
        let pair = matches!(space, 0 | 1 | 6) || (space == 4 && self.config.array_mirrors);
        self.s.fetch_pair = pair;
        let demand =
            self.s.stage.properties().own_if_slot || self.s.stage.properties().second_operand_fetch;
        self.sample_fetch_irl(at);
        if let Some(index) = self
            .fast_paths
            .then(|| self.cached_fetch_index(addr))
            .flatten()
        {
            if B::OBSERVED {
                // The array holds the word as it arrived, mask or no mask.
                let value = cache::fetch_pair(&self.data, index);
                bus.sh2_origin(self.config.master, || Sh2Origin::Array {
                    address: addr & !3,
                    index,
                    kind: CycleKind::Fetch,
                    size: Size::Long,
                    data: value,
                    at,
                });
                self.observe_fetch(bus);
            }
            let decoded = self.decoded_ram[index / 4];
            self.complete_fetch(Decoded::code(&decoded), Some(decoded));
        } else {
            self.access(
                bus,
                Operand {
                    kind: CycleKind::Fetch,
                    size: if pair { Size::Long } else { Size::Word },
                    address: if pair { addr & !3 } else { addr },
                    data: 0,
                },
            );
        }
        if demand && !self.s.mem.active {
            self.charge(bus, 1);
            if !self.s.stage.properties().refill && !self.s.stage.properties().execute {
                self.s.external_slots += 1;
            }
        }
    }
    fn retire<B: Bus<ProcessorTime>>(&mut self, bus: &mut B) {
        let n = self.s.slots.saturating_sub(self.s.external_slots);
        self.charge(bus, n);
        self.s.stage = self
            .s
            .stage
            .properties()
            .fetched_next
            .unwrap_or(Stage::Idle);
        if !self.s.asynchronous_entry {
            self.retired = self.retired.wrapping_add(1);
        }
        if B::OBSERVED && !self.s.asynchronous_entry {
            bus.probe(&top_bus::ProbeEvent::InsnEnd {
                master: self.config.master,
                at: self.s.now,
            });
        } else if B::BOUNDARY_RECEIPTS
            && !self.s.asynchronous_entry
            && self.s.now > bus.boundary_horizon()
        {
            bus.retain_boundary(self.config.master, self.s.now, None);
        }
        self.s.asynchronous_entry = false;
    }
    /// Apply a synchronous change to the issuing CPU's own interrupt level.
    /// Cooperative Play checks the new board level after a mask or clear
    /// write. Retaining the external comparator's five in-flight samples
    /// would let a short RTE take the just-cleared interrupt again.
    pub fn settle_play_irl(&mut self, pin: top_bus::Received) {
        let level = !pin.level & 15;
        self.s.filter = IrlFilter {
            since: pin.since,
            raw: level,
            pending: [level; 5],
            settled: level,
        };
        self.irq_horizon = 0;
    }

    /// Deliver external pins at the receiving edge, including while a
    /// posted transfer holds the CPU's execution frontier behind that edge.
    #[inline]
    pub fn observe_pins_at(&mut self, inputs: &Inputs, at: u64) {
        // The board can deliver several transitions between runs. Even if
        // IRL returns to the old level, its comparator history has changed.
        if self
            .s
            .filter
            .observe(inputs.irl, self.config.irl_samples.get())
        {
            self.irq_horizon = 0;
        }
        if inputs.nmi.edge_id != self.s.nmi_seen {
            self.irq_horizon = 0;
            self.calendar.dma.invalidate();
            if !self.s.nmi_pending() {
                self.s.nmi_ready = at.saturating_add(2 * u64::from(SH2_TICKS));
            }
            self.s.nmi_seen = inputs.nmi.edge_id;
            self.s.peripherals.dma.nmi();
        }
    }

    fn reset_edges(&mut self, inputs: &Inputs) {
        self.s.nmi_seen = inputs.nmi.edge_id;
        self.s.nmi_accepted = inputs.nmi.edge_id;
        if self.config.external_break {
            self.s.break_accepted = inputs.external_break.edge_id;
        }
    }

    #[inline(never)]
    #[allow(clippy::too_many_lines)]
    fn run_inner<B: Bus<ProcessorTime>>(
        &mut self,
        bus: &mut B,
        inputs: &Inputs,
        limit: Limit,
    ) -> Stop {
        let mut steps = limit.steps;
        loop {
            if steps == 0 {
                return Stop::Bound;
            }
            let bound = limit.until.min(bus.until());
            let at = self.s.now;

            let capture = inputs.reset.edge_id != self.s.reset_id;
            let take_receipt = capture
                && self.s.mem.active
                && !self.s.mem.grant
                && bus.granted(self.config.master, self.s.mem.req.seq);
            if capture && self.s.mem.grant && self.s.mem.open_wait {
                match bus.cycle(&self.s.mem.req) {
                    Access::Granted(t) => {
                        if let Some(effect) = t.effect {
                            self.s.mem.open_wait = false;
                            self.s.now = effect;
                            continue;
                        }
                    }
                    Access::Done(c) => {
                        self.result(bus, c.data, c.effect, c.end);
                        continue;
                    }
                    Access::Posted => return Stop::Blocked,
                }
            }
            if capture
                && !take_receipt
                && let edge = if self.s.peripherals.watchdog_holding() {
                    inputs
                        .reset
                        .since
                        .max(self.s.peripherals.clock.saturating_mul(7))
                } else {
                    at.max(inputs.reset.since)
                }
                && edge < bound
            {
                // Internal registers are targets too. If their irrevocable
                // strobe is due, commit it without completing the instruction.
                let req = self.s.mem.req;
                if self.s.mem.active
                    && self.s.mem.grant
                    && matches!(req.kind, CycleKind::IoRead | CycleKind::IoWrite)
                    && let Finish::Done(cycle) = bus.finish(self.config.master, req.seq)
                {
                    self.s.last_bus = self.io_effect(req, cycle.data, cycle.effect, cycle.end);
                }
                self.s.reset_id = inputs.reset.edge_id;
                self.reset_edges(inputs);
                // H reset captures are always accepted (ADR-0007 §6).
                let free = bus.abandon(self.config.master, edge);
                self.s.now = free;
                if B::OBSERVED {
                    bus.probe_reset(self.config.master, edge, free);
                }
                self.s.peripherals.dma.abandon(bus, edge);
                self.s.peripherals.reset_watchdog_pin();
                self.s.mem.active = false;
                self.s.mem.grant = false;
                self.invalidate_calendar();
                self.s.stage = Stage::Held;
            } else if self.s.mem.active {
                let req = &self.s.mem.req;
                if self.s.mem.grant {
                    match bus.finish(self.config.master, req.seq) {
                        Finish::Done(c) => self.result(bus, c.data, c.effect, c.end),
                        Finish::Pending => {
                            return if at >= bound {
                                Stop::Bound
                            } else {
                                Stop::Blocked
                            };
                        }
                    }
                } else {
                    if at >= bound && !take_receipt {
                        return Stop::Bound;
                    }
                    match bus.fill_cycle(req, self.s.fill_beat()) {
                        Access::Done(c) => self.result(bus, c.data, c.effect, c.end),
                        Access::Posted => return Stop::Blocked,
                        Access::Granted(t) => {
                            self.s.mem.grant = true;
                            self.s.mem.open_wait = t.effect.is_none();
                            self.s.now = t.effect.unwrap_or(t.grant);
                        }
                    }
                }
            } else {
                if at >= bound {
                    return Stop::Bound;
                }
                let spends_phase = self.s.stage.properties().budgeted;
                let memory = |kind, size, address, data| Operand {
                    kind,
                    size,
                    address,
                    data,
                };
                match self.s.stage {
                    // SPEC-QUESTION: recurrent failure while stacking an address error.
                    Stage::DoubleFault => return Stop::Dormant,
                    Stage::EntryLead => {
                        if B::OBSERVED {
                            bus.sh2_origin(self.config.master, || Sh2Origin::Flush);
                        }
                        // P figs. 7.93 and 7.95–97. Synchronous instruction
                        // exceptions reach here at EX; pin interrupts enter at ID.
                        // H table 5.8 puts IRL priority comparison before acceptance.
                        let lead = if self.s.asynchronous_entry || self.s.vector_gap {
                            3
                        } else {
                            2
                        };
                        self.charge(bus, lead - self.s.external_slots.min(2));
                        self.s.stage = Stage::StackSr;
                    }
                    Stage::TargetLead => self.target_lead(bus),
                    Stage::HandlerGap => {
                        self.charge(bus, 1);
                        // Final EX overlaps handler IF. One handler ID follows it.
                        self.s.slots = 0;
                        self.s.external_slots = 0;
                        self.s.stage = Stage::HandlerFetch;
                    }
                    Stage::VectorGap => {
                        self.charge(bus, 1);
                        self.s.slots = self.s.slots.saturating_sub(1);
                        self.s.stage = Stage::Vector;
                    }

                    Stage::Held => {
                        if inputs.reset.level != 0 {
                            return Stop::Dormant;
                        }
                        let release = at.max(inputs.reset.released.unwrap_or(at));
                        if release >= bound {
                            return Stop::Bound;
                        }
                        self.s.now = release;
                        self.probe_accept(bus, top_bus::InputKind::Wake);
                        self.reset(inputs.nmi.level == 0 && self.config.manual_reset);
                        self.reset_edges(inputs);
                        if self.config.warm_restart_vectors && self.s.left_power_on_reset {
                            self.s.reset_base = 8;
                        }
                        self.s.left_power_on_reset = true;
                        self.s
                            .filter
                            .observe(inputs.irl, self.config.irl_samples.get());
                    }
                    Stage::Iack => self.request(
                        memory(CycleKind::Iack, Size::Byte, (self.s.regs.sr >> 4) & 15, 0),
                        None,
                    ),
                    Stage::ResetPc => {
                        if B::OBSERVED {
                            bus.sh2_origin(self.config.master, || Sh2Origin::Flush);
                        }
                        self.s.left_power_on_reset = true;
                        self.access(
                            bus,
                            memory(CycleKind::Read, Size::Long, self.s.reset_base, 0),
                        );
                    }
                    Stage::ResetSp => self.access(
                        bus,
                        memory(CycleKind::Read, Size::Long, self.s.reset_base + 4, 0),
                    ),
                    Stage::StackSr | Stage::StackPc => {
                        let val = if self.s.stage.properties().stacking_sr {
                            self.s.stack_sr
                        } else {
                            self.s.stack_pc
                        };
                        self.access(
                            bus,
                            memory(CycleKind::Write, Size::Long, self.s.regs.r[15], val),
                        );
                        if !self.s.mem.active {
                            self.charge(bus, 1);
                        }
                    }
                    Stage::Vector => {
                        if self.config.resample_vector && self.s.maskable_entry {
                            self.s.peripherals.advance(at, false);
                            let level = (!inputs.irl.level) & 15;
                            let (priority, vector) = self.s.peripherals.irq(level);
                            if priority != 0 {
                                self.s.vector = if priority == level && level % 2 == 1 {
                                    self.config.odd_vectors[usize::from(level / 2)]
                                } else {
                                    vector
                                };
                            }
                        }
                        self.access(
                            bus,
                            memory(
                                CycleKind::Read,
                                Size::Long,
                                self.s.regs.vbr.wrapping_add(u32::from(self.s.vector) * 4),
                                0,
                            ),
                        );
                        if !self.s.mem.active {
                            self.charge(bus, 1);
                        }
                    }
                    Stage::Idle => {
                        if B::OBSERVED {
                            bus.sh2_origin(self.config.master, || {
                                let s = &self.s;
                                Sh2Origin::Select {
                                    older: s.older_pair.is_some() && s.older_addr == s.regs.pc & !3,
                                    pending: s.pending_pair.is_some()
                                        && s.pending_addr == s.regs.pc & !3,
                                }
                            });
                        }
                        if !B::OBSERVED
                            && !B::COUNT_STEPS
                            && self.blocks.is_some()
                            && at < self.irq_horizon
                            && inputs.reset.edge_id == self.s.reset_id
                        {
                            match self.run_blocks(bus, limit.until, steps) {
                                Ok(left) if left != steps => {
                                    steps = left;
                                    continue;
                                }
                                Ok(_) => {}
                                Err(stop) => return stop,
                            }
                        }
                        let hit = self.select_idle_queue();
                        let s = &mut self.s;
                        if s.regs.pc & 1 != 0 {
                            let pc = s.regs.pc;
                            self.exception(9, pc, Entry::Address);
                        } else if hit {
                            // Idle and Charge are the two budgeted cuts. Between
                            // them, an unobserved, on-time issue needs no bus call.
                            if at < self.irq_horizon && steps > 1 && !B::OBSERVED && !B::COUNT_STEPS
                            {
                                // Only an eligible drain form needs the reset
                                // check. Keep `capture` out of this stage's live values.
                                if self.queue.is_some() {
                                    if s.slot.is_none()
                                        && let Some(decoded) = self.drain_at_idle()
                                        && inputs.reset.edge_id == self.s.reset_id
                                    {
                                        #[cfg(feature = "phase-measurement")]
                                        bus.phase_step(at);
                                        steps = self.drain_private(
                                            bus,
                                            limit.until,
                                            steps - 1,
                                            decoded,
                                        );
                                        continue;
                                    }
                                    if let Some(decoded) = self.store_at_issue()
                                        && inputs.reset.edge_id == self.s.reset_id
                                    {
                                        #[cfg(feature = "fold-coverage")]
                                        {
                                            self.fold_coverage.store_idle += 1;
                                        }
                                        #[cfg(feature = "phase-measurement")]
                                        bus.phase_step(at);
                                        match self.drain_stores(
                                            bus,
                                            limit.until,
                                            steps - 1,
                                            decoded,
                                        ) {
                                            Ok(left) => steps = left,
                                            Err(stop) => return stop,
                                        }
                                        continue;
                                    }
                                }
                                let s = &mut self.s;
                                s.stage = Stage::Issue;
                                #[cfg(feature = "phase-measurement")]
                                bus.phase_step(at);
                                steps -= 1;
                                s.qualified = if s.id_sample.take().is_some() {
                                    s.id_level
                                } else {
                                    s.filter.sample(at)
                                };
                                self.peripheral_boundary = at;
                                self.issue(bus, false);
                                if self.s.stage.properties().execute {
                                    self.execute(bus, at, &mut steps);
                                    let mut inline_if = false;
                                    if self.s.stage.properties().sequential_fetch {
                                        if self.s.now == at
                                            && self.can_issue_uncached_fetch()
                                            && inputs.reset.edge_id == self.s.reset_id
                                        {
                                            self.issue_uncached_fetch(at);
                                            if at < bus.until() {
                                                if let Err(stop) = self.cycle_uncached_fetch(bus) {
                                                    return stop;
                                                }
                                                #[cfg(feature = "phase-measurement")]
                                                bus.phase_step(at);
                                                steps -= 1;
                                                inline_if = true;
                                            }
                                        } else {
                                            self.fetch(bus, at);
                                        }
                                    }
                                    if !self.s.mem.active
                                        && steps != 0
                                        && self.s.stage.properties().retires_to_idle
                                        && if inline_if {
                                            self.s.now < limit.until.min(bus.until())
                                        } else {
                                            self.s.now == at && at < bus.until()
                                        }
                                    {
                                        #[cfg(feature = "fold-coverage")]
                                        {
                                            self.fold_coverage.uncached_fetch_retired +=
                                                u64::from(inline_if);
                                        }
                                        self.retire(bus);
                                        #[cfg(feature = "phase-measurement")]
                                        bus.phase_step(at);
                                        steps -= 1;
                                    }
                                }
                                continue;
                            }
                            s.stage = Stage::Issue;
                        } else {
                            s.external_slots = 0;
                            s.fetch_addr = s.regs.pc;
                            s.stage = Stage::Fetch;
                        }
                    }
                    Stage::RefillId | Stage::Issue | Stage::Sleep => {
                        // A cut just after Idle has already spent that step,
                        // but none of Issue has run. The same private EX/IF
                        // sequence can finish here on an unchanged horizon.
                        if !B::OBSERVED
                            && !B::COUNT_STEPS
                            && self.queue.is_some()
                            && at < self.irq_horizon
                            && self.s.stage.properties().issue
                            && self.s.slot.is_none()
                            && let Some(decoded) = self.drain_at_idle()
                            && inputs.reset.edge_id == self.s.reset_id
                        {
                            #[cfg(feature = "fold-coverage")]
                            {
                                self.fold_coverage.resumed_drains += 1;
                            }
                            steps = self.drain_private(bus, limit.until, steps, decoded);
                            continue;
                        }
                        if !B::OBSERVED
                            && !B::COUNT_STEPS
                            && self.queue.is_some()
                            && at < self.irq_horizon
                            && self.s.stage.properties().issue
                            && let Some(decoded) = self.store_at_issue()
                            && inputs.reset.edge_id == self.s.reset_id
                        {
                            #[cfg(feature = "fold-coverage")]
                            {
                                self.fold_coverage.store_resumed += 1;
                            }
                            match self.drain_stores(bus, limit.until, steps, decoded) {
                                Ok(left) => steps = left,
                                Err(stop) => return stop,
                            }
                            continue;
                        }
                        let refill = self.s.stage.properties().refill;
                        let s = &mut self.s;
                        let sample = s.id_sample.take().filter(|_| s.stage.properties().issue);
                        let id_edge = sample.unwrap_or(at);
                        s.qualified = if sample.is_some() {
                            s.id_level
                        } else {
                            s.filter.sample(at)
                        };
                        if at < self.irq_horizon {
                            self.peripheral_boundary = at;
                            self.issue(bus, refill);
                            continue;
                        }
                        s.peripherals.advance(at, s.stage.properties().sleeping);
                        if s.peripherals.watchdog_reset().is_some() {
                            self.accept_watchdog_reset(bus, inputs, at);
                            continue;
                        }
                        let pin_break = self.config.external_break
                            && inputs.external_break.edge_id != s.break_accepted;
                        s.break_after |= pin_break;
                        s.break_after |= s.peripherals.dma.take_break(at);
                        let nmi = s.nmi_pending() && id_edge >= s.nmi_ready;
                        if s.peripherals.dma.address_error()
                            && s.slot.is_none()
                            && !s.dma_fault_seen
                        {
                            s.dma_fault_seen = true;
                            if B::OBSERVED && self.s.stage.properties().sleeping {
                                self.probe_accept(bus, top_bus::InputKind::Wake);
                            }
                            self.exception(10, self.s.regs.pc, Entry::Interrupt);
                            continue;
                        }
                        if !s.peripherals.dma.address_error() {
                            s.dma_fault_seen = false;
                        }
                        let mask = (s.regs.sr >> 4) & 15;
                        let (mut level, mut vector) = s
                            .peripherals
                            .irq_at(s.qualified, id_edge / u64::from(SH2_TICKS));
                        if level == s.qualified && level % 2 == 1 {
                            vector = self.config.odd_vectors[usize::from(level / 2)];
                        }
                        if s.break_after {
                            level = 15;
                            vector = 12;
                        }
                        if (!s.stage.properties().sleeping || !s.peripherals.standby() || nmi)
                            && (s.slot.is_none() || self.config.split_slot)
                            && !s.irq_defer
                            && (nmi || s.break_after || u32::from(level) > mask)
                        {
                            let maskable = !nmi && !s.break_after;
                            let external = !nmi
                                && !s.break_after
                                && level == s.qualified
                                && self.config.external_vectors
                                && s.peripherals.external_vectors();
                            let (v, priority) = if nmi { (11, 15) } else { (vector, level) };
                            // NMI leaves a simultaneous pin break unaccepted.
                            // Its edge is still pending at the next boundary.
                            if nmi {
                                s.nmi_accepted = s.nmi_seen;
                            } else if pin_break {
                                s.break_accepted = inputs.external_break.edge_id;
                            }
                            s.break_after = false;
                            let accepted = if maskable || nmi { id_edge } else { at };
                            if B::OBSERVED {
                                bus.probe(&top_bus::ProbeEvent::Accept {
                                    master: self.config.master,
                                    kind: top_bus::InputKind::Interrupt,
                                    at: accepted,
                                });
                            }
                            if s.stage.properties().sleeping && s.peripherals.standby() {
                                let clocks =
                                    self.config.standby_wake_clocks[s.peripherals.wdt_selector()];
                                s.now = s.now.saturating_add(u64::from(clocks) * 7);
                            }
                            self.last_interrupt = Some(accepted);
                            if B::OBSERVED && s.stage.properties().sleeping {
                                // After the oscillator settles, for standby.
                                bus.probe(&top_bus::ProbeEvent::Accept {
                                    master: self.config.master,
                                    kind: top_bus::InputKind::Wake,
                                    at: s.now,
                                });
                            }
                            let credit =
                                u16::from(sample.is_some()) + u16::from(s.shared_ex.is_some());
                            self.exception(v, self.s.regs.pc, Entry::Interrupt);
                            self.s.external_slots = credit;
                            self.s.maskable_entry = maskable && !external;
                            if refill && self.s.regs.pc & 2 != 0 {
                                self.s.fetch_addr = self.s.regs.pc.wrapping_add(2);
                                self.s.discard = true;
                                self.s.stage = if external {
                                    Stage::InterruptFetchIack
                                } else {
                                    Stage::ExceptionFetch
                                };
                            } else if external {
                                self.s.stage = Stage::Iack;
                            }
                            self.s.regs.sr = (self.s.regs.sr & !0xf0) | (u32::from(priority) << 4);
                        } else if s.stage.properties().sleeping {
                            let peripheral = if s.peripherals.standby() {
                                u64::MAX
                            } else {
                                s.peripherals.next_edge()
                            };
                            let next = if s.nmi_pending() {
                                peripheral.min(s.nmi_ready)
                            } else {
                                peripheral
                            };
                            if next < bound && next > at {
                                s.now = next;
                                s.peripherals.advance(next, true);
                            } else {
                                return Stop::Dormant;
                            }
                        } else {
                            // Keep sources with a pending, actionable request on the
                            // eager path (including an ID sampled before FRT ready).
                            // Mask writes and every on-chip access invalidate this proof.
                            if self.fast_paths
                                && !s.nmi_pending()
                                && !s.break_after
                                && !s.peripherals.ubc.enabled()
                                && !s.peripherals.dma.address_error()
                                && !pin_break
                                && u32::from(s.peripherals.irq_at(0, u64::MAX).0) <= mask
                                && u32::from(s.id_level.max(s.ma_level)) <= mask
                            {
                                self.irq_horizon = s
                                    .peripherals
                                    .next_edge()
                                    .min(s.peripherals.dma.next_break())
                                    .min(s.filter.next_above(mask, at));
                                self.horizon_frt_only = s.peripherals.boundary_frt_only();
                            }
                            self.issue(bus, refill);
                        }
                    }
                    Stage::InternalMaFetch
                    | Stage::HandlerFetch
                    | Stage::InterruptFetchIack
                    | Stage::ExceptionFetch
                    | Stage::SecondOperandFetch
                    | Stage::IdFetch
                    | Stage::TargetFetch
                    | Stage::Fetch
                    | Stage::Prefetch
                    | Stage::OperandFetch => {
                        if !B::OBSERVED
                            && !B::COUNT_STEPS
                            && !capture
                            && self.can_issue_uncached_fetch()
                        {
                            self.issue_uncached_fetch(at);
                            if let Err(stop) = self.cycle_uncached_fetch(bus) {
                                return stop;
                            }
                            #[cfg(feature = "phase-measurement")]
                            bus.phase_step(at);
                            steps -= 1;
                            continue;
                        }
                        self.fetch(bus, at);
                    }
                    Stage::InternalMa => {
                        let run = match self.instruction.op {
                            I::Mul | I::Dmuls | I::Dmulu => 4,
                            I::Mulu | I::Muls => 2,
                            _ => 0,
                        };
                        self.s.ma_level = self.s.filter.sample(at);
                        self.s.shared_ex = Some(at);
                        self.charge(bus, 1);
                        if !matches!(self.instruction.op, I::TstByte) {
                            self.finish_multiplier_ma(bus, run);
                        }
                        self.s.slots = 0;
                        self.s.stage = Stage::Charge;
                    }
                    Stage::SecondOperandEx => {
                        let alu = !matches!(self.instruction.op, I::Macw | I::Macl);
                        let fetched = self.s.slot.is_none()
                            && self.s.regs.pc & 2 == 0
                            && !matches!(self.instruction.op, I::Tas);
                        if alu && !fetched {
                            self.sample_successor_irl(at);
                            self.charge(bus, 1);
                            self.s.external_slots += 1;
                        }
                        self.s.stage = Stage::Operand;
                    }
                    Stage::OperandLead => {
                        // MA follows EX. A real IF in EX can occupy that slot.
                        let lead = 1u16.saturating_sub(self.s.external_slots);
                        self.charge(bus, lead);
                        self.s.external_slots = self.s.external_slots.saturating_add(lead);
                        self.s.stage = Stage::Operand;
                    }
                    Stage::Operand => {
                        let op = self.s.latch;
                        if op.address >= 0xffff_fe00 {
                            self.s.peripherals.advance(at, false);
                        }
                        let wait = self.s.peripherals.stalled(op.address);
                        if wait != 0 {
                            self.charge(bus, u16::from(wait));
                            if B::COUNT_STEPS {
                                bus.step();
                            }
                            #[cfg(feature = "phase-measurement")]
                            bus.phase_step(at);
                            steps -= 1;
                            continue;
                        }
                        if self.s.operand == 0
                            && self.s.regs.pc & 2 != 0
                            && matches!(self.instruction.op, I::Macw | I::Macl)
                        {
                            self.sample_successor_irl(at);
                        }
                        if self.s.regs.pc & 2 != 0
                            && (matches!(self.instruction.op, I::Tas) && self.s.operand == 1
                                || matches!(
                                    self.instruction.op,
                                    I::PushSr | I::PushGbr | I::PushVbr
                                ))
                        {
                            self.sample_successor_irl(at);
                        }
                        self.s.ma_level = self.s.filter.sample(at);
                        self.s.ma_start = at;
                        self.access(bus, op);
                        if !self.s.mem.active && self.s.stage.properties().execute {
                            if op.address >> 29 != 7 {
                                self.charge(bus, 1);
                            }
                            self.s.external_slots = self.s.external_slots.saturating_add(1);
                        }
                    }
                    Stage::Execute => {
                        self.execute(bus, at, &mut steps);
                    }
                    Stage::Charge | Stage::HandlerRetire => {
                        self.retire(bus);
                    }
                }
                if self.s.mem.active || !spends_phase {
                    continue;
                }
            }
            if B::COUNT_STEPS {
                bus.step();
            }
            #[cfg(feature = "phase-measurement")]
            bus.phase_step(at);
            steps -= 1;
        }
    }
}
impl Stateful for Sh7604 {
    type Scalars = Scalars;
    type Config = Config;
    const CHUNK: [u8; 4] = *b"SH2 ";
    const VERSION: u16 = 8;
    fn config(&self) -> &Config {
        &self.config
    }
    fn save_scalars(&self, out: &mut Scalars) {
        *out = self.s;
        (out.class_id, out.class_rev, out.behaviour_rev) = out.continuation();
    }
    fn load_scalars(&mut self, src: &Scalars) {
        self.invalidate_calendar();
        self.irq_horizon = 0;
        self.last_interrupt = None;
        self.s = *src;
        for (set, fetch) in self.fetch_sets.iter_mut().enumerate() {
            fetch.sync(&src.cache, set);
        }
        self.instruction = Decoded::new(src.word);
        self.queue = src.queue.map(Decoded::pair);
        self.pending = src.pending_pair.map(Decoded::pair);
        self.older = src.older_pair.map(Decoded::pair);
        self.target = src.target_pair.map(Decoded::pair);
    }
    fn validate(s: &Scalars, config: &Config) -> Result<(), StateError> {
        if !config.supports_hypotheses()
            || (s.class_id, s.class_rev, s.behaviour_rev) != s.continuation()
            || s.regs.sr & !0x3f3 != 0
            || s.nmi_accepted > s.nmi_seen
            || !config.external_break && s.break_accepted != 0
            || s.operand > 2
            // An IRL code. It indexes `odd_vectors` at the next sample.
            || s.qualified > 15
            || !s.peripherals.dma.valid()
            || s.mem.beat > 3
            || s.mem.way > 3
            || s.cache.ccr & 0x30 != 0
            || s.cache.lru.iter().any(|v| *v > 63)
            || s.cache.tags.iter().flatten().any(|t| t & !0x1fff_fc04 != 0)
            || s.mem.active && (s.mem.req.master != config.master || s.mem.req.seq != s.seq)
            || s.mem.grant && !s.mem.active
        {
            return Err(StateError::InvalidScalar);
        }
        Ok(())
    }
    fn blocks<F: FnMut(&MemBlock)>(&self, mut f: F) {
        f(&self.data);
    }
    fn blocks_mut<F: FnMut(&mut MemBlock)>(&mut self, mut f: F) {
        // Host writes to this cache (including state restore) happen outside
        // the drain and drop predecode and recent-way hints together.
        f(&mut self.data);
        self.code_lines.forget_all();
        for fetch in &mut self.fetch_sets {
            fetch.forget_touch();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::IrlFilter;
    use top_bus::Received;

    fn pulse(duration: u64, qualification: u8) -> IrlFilter {
        let mut filter = IrlFilter::IDLE;
        filter.observe(
            Received {
                since: 70,
                level: 5,
                edge_id: 1,
            },
            qualification,
        );
        filter.observe(
            Received {
                since: 70 + duration * 7,
                level: 15,
                edge_id: 2,
            },
            qualification,
        );
        filter
    }

    #[test]
    fn irl_filter_and_priority_comparison_share_five_states() {
        assert_eq!(pulse(1, 2).sample(105), 0);
        assert_eq!(pulse(2, 3).sample(105), 0);
        let filter = pulse(2, 2);
        assert_eq!(filter.sample(98), 0);
        assert_eq!(filter.sample(105), 10);
        assert_eq!(filter.sample(112), 10);
        assert_eq!(filter.sample(119), 0);
    }
}
#[cfg(test)]
#[path = "deadline_tests.rs"]
mod deadline_tests;

#[cfg(test)]
mod drain_latches {
    use super::*;
    use crate::isa::IsaHypotheses;
    use top_bus::Finish;

    pub(super) const CONFIG: Config = Config {
        master: 1,
        stopped_mac_reads: true,
        io_bus_wait: false,
        frt_access_clocks: [11; 4],
        standby_wake_clocks: [0; 8],
        isa: IsaHypotheses {
            reverse_mac_bus: false,
            macw_overflow_flag: false,
            untaken_slot: false,
        },
        load_source_stalls: false,
        early_mac: false,
        rte_id_stall: false,
        purge_resets_lru: false,
        purge_read: None,
        array_mirrors: false,
        prefetch: false,
        rte_overrun: false,
        no_branch_overrun: false,
        split_slot: false,
        squash_redirect_fetch: false,
        external_vectors: false,
        resample_vector: false,
        manual_reset: true,
        warm_restart_vectors: false,
        watchdog_pin: false,
        serial_link: true,
        external_break: false,
        odd_vectors: [64, 65, 66, 67, 68, 69, 70, 71],
        irl_samples: core::num::NonZeroU8::MIN,
        divide_floor: false,
        divide_partial: [0; 2],
    };
    pub(super) const REGS: Registers = Registers {
        r: [0; 16],
        pc: 0,
        sr: 0,
        pr: 0,
        gbr: 0,
        vbr: 0,
        mach: 0,
        macl: 0,
    };

    #[test]
    fn only_a_live_sh2_continuation_carries_revisions() {
        use top_state::{Pod, Put};

        #[derive(Default)]
        struct Wire(alloc::vec::Vec<u8>);
        impl Put for Wire {
            fn put(&mut self, bytes: &[u8]) {
                self.0.extend_from_slice(bytes);
            }
        }

        let mut cpu = Sh7604::new(CONFIG, [0; 4], REGS);
        for (stage, class) in [
            (Stage::Idle, 0),
            (Stage::Sleep, 0),
            (Stage::Held, 0),
            (Stage::DoubleFault, 0),
            (Stage::ResetPc, 2),
            (Stage::Execute, 1),
        ] {
            cpu.s.stage = stage;
            let mut image = cpu.s;
            cpu.save_scalars(&mut image);
            assert_eq!(image.class_id, class);
            if class == 0 {
                assert_eq!((image.class_rev, image.behaviour_rev), (0, 0));
            }
            let mut wire = Wire::default();
            image.put(&mut wire);
            let mut loaded = cpu.s;
            loaded.get(&mut wire.0.as_slice()).unwrap();
            Sh7604::validate(&loaded, &CONFIG).unwrap();
            cpu.load_scalars(&loaded);
            loaded.class_rev ^= 1;
            assert_eq!(
                Sh7604::validate(&loaded, &CONFIG),
                Err(StateError::InvalidScalar)
            );
            loaded.class_rev ^= 1;
            loaded.behaviour_rev ^= 1;
            assert_eq!(
                Sh7604::validate(&loaded, &CONFIG),
                Err(StateError::InvalidScalar)
            );
            // A CPU transfer still in flight keeps its key at any stage.
            let mut transfer = cpu.s;
            transfer.mem.active = true;
            assert_eq!(
                transfer.continuation(),
                (
                    2,
                    crate::revision::TRANSFER_REV,
                    crate::revision::BEHAVIOUR_REV
                )
            );
        }
    }

    struct PrivateBus;
    impl Bus<ProcessorTime> for PrivateBus {
        fn until(&self) -> u64 {
            u64::MAX
        }
        fn charge(&mut self, n: u16) -> u32 {
            u32::from(n)
        }
        fn cycle(&mut self, _: &ProcessorRequest) -> Access {
            panic!("no bus cycle")
        }
        fn finish(&mut self, _: u8, _: u32) -> Finish {
            panic!("no deferred cycle")
        }
        fn granted(&self, _: u8, _: u32) -> bool {
            false
        }
        fn abandon(&mut self, _: u8, at: u64) -> u64 {
            at
        }
        fn dismiss(&mut self, _: u8, _: u64) {}
    }
    const NOPS: u32 = 0x0009_0009;
    const PENDING: u32 = 0x7101_0009;
    const OLDER: u32 = 0x7201_0009;

    fn at(pc: u32, pending_addr: u32) -> Sh7604 {
        let mut cpu = Sh7604::new(CONFIG, [0; 4], REGS);
        cpu.s.stage = Stage::Idle;
        cpu.s.regs.pc = pc;
        cpu.s.queue = Some(NOPS);
        cpu.s.queue_addr = 0x80;
        cpu.s.queue_mask = 3;
        cpu.queue = Some(Decoded::pair(NOPS));
        cpu.s.pending_pair = Some(PENDING);
        cpu.s.pending_addr = pending_addr;
        cpu.s.pending_mask = 3;
        cpu.pending = Some(Decoded::pair(PENDING));
        cpu.s.older_pair = Some(OLDER);
        cpu.s.older_addr = 0x84;
        cpu.s.older_mask = 3;
        cpu.older = Some(Decoded::pair(OLDER));
        cpu.irq_horizon = u64::MAX;
        cpu
    }

    fn install_line(cpu: &mut Sh7604, addr: u32, pair: u32) -> usize {
        cpu.s.cache.configure(1);
        let way = cpu.s.cache.allocate(addr).unwrap();
        let set = cache::CacheControl::set(addr);
        cpu.fetch_sets[set].sync(&cpu.s.cache, set);
        let index = cache::index(way, addr);
        cache::put(&mut cpu.code_lines, &mut cpu.data, index, Size::Long, pair);
        way
    }

    const ENTRY_PINS: Inputs = Inputs {
        reset: top_bus::AsyncIn {
            level: 0,
            edge_id: 0,
            since: 0,
            released: None,
        },
        nmi: Inputs::NMI_HIGH,
        irl: top_bus::Received {
            level: 15,
            edge_id: 0,
            since: 0,
        },
        external_break: Inputs::BREAK_LOW,
    };

    #[derive(Default)]
    struct OutwardAudit {
        trace: alloc::vec::Vec<Sh2TraceEvent>,
        first: Option<u64>,
        first_write: Option<u64>,
        interrupt_accept: Option<u64>,
    }
    impl Bus<ProcessorTime> for OutwardAudit {
        const SH2_TRACE: bool = true;
        fn sh2_trace(&mut self, _: u8, build: impl FnOnce() -> Sh2TraceEvent) {
            self.trace.push(build());
        }
        const OBSERVED: bool = true;
        fn until(&self) -> u64 {
            u64::MAX
        }
        fn charge(&mut self, n: u16) -> u32 {
            u32::from(n)
        }
        fn cycle(&mut self, req: &ProcessorRequest) -> Access {
            self.first.get_or_insert(req.request.edge);
            if req.kind.is_write() {
                self.first_write.get_or_insert(req.request.edge);
            }
            Access::Posted
        }
        fn finish(&mut self, _: u8, _: u32) -> Finish {
            Finish::Pending
        }
        fn granted(&self, _: u8, _: u32) -> bool {
            false
        }
        fn abandon(&mut self, _: u8, at: u64) -> u64 {
            self.first.get_or_insert(at);
            at
        }
        fn dismiss(&mut self, _: u8, _: u64) {}
        fn probe(&mut self, event: &top_bus::ProbeEvent) {
            if let top_bus::ProbeEvent::Accept {
                kind: top_bus::InputKind::Interrupt,
                at,
                ..
            } = *event
            {
                self.interrupt_accept.get_or_insert(at);
            }
        }
    }

    #[test]
    fn serial_trace_records_one_requested_byte_per_fill_or_hit() {
        let mut cpu = at(0x82, 0x88);
        cpu.s.cache.configure(1);
        cpu.s.slot = Some(0x90);
        let mut bus = OutwardAudit::default();
        let op = Operand {
            kind: CycleKind::Read,
            size: Size::Byte,
            address: 0x0600_0105,
            data: 0,
        };
        cpu.s.latch = op;
        for hit in [false, true] {
            cpu.s.stage = Stage::Operand;
            cpu.s.operand = 0;
            cpu.access(&mut bus, op);
            assert_eq!(cpu.s.mem.active, !hit);
            if !hit {
                for beat in 0..4 {
                    assert!(bus.trace.is_empty());
                    assert_eq!(cpu.s.fill_beat(), Some(beat));
                    let value = if cpu.s.mem.req.addr == 0x0600_0104 {
                        0x125a_3456
                    } else {
                        0
                    };
                    let at = 7 * u64::from(beat);
                    cpu.result(&mut bus, value, at, at + 7);
                }
            }
            assert_eq!(cpu.s.values[0], 0x5a);
        }
        assert_eq!(bus.trace.len(), 2);
        for (event, at) in bus.trace.iter().zip([21, 28]) {
            assert_eq!(
                *event,
                Sh2TraceEvent {
                    master: CONFIG.master,
                    at,
                    pc: 0x82,
                    slot_target: Some(0x90),
                    kind: Sh2TraceKind::Operand {
                        address: op.address,
                        size: Size::Byte,
                        kind: CycleKind::Read,
                        data: 0x5a
                    },
                }
            );
        }
    }

    #[test]
    fn discarded_prefetch_never_becomes_an_execution() {
        let mut cpu = at(0x80, 0x88);
        let mut bus = OutwardAudit::default();
        cpu.s.stage = Stage::Prefetch;
        cpu.s.discard = true;
        cpu.s.fetch_pair = true;
        cpu.s.fetch_addr = 0x84;
        cpu.request(
            Operand {
                kind: CycleKind::Fetch,
                size: Size::Long,
                address: 0x84,
                data: 0,
            },
            None,
        );
        cpu.result(&mut bus, 0xe011_0009, 7, 14);
        assert!(cpu.s.pending_pair.is_none());
        assert!(bus.trace.is_empty());
        cpu.issue(&mut bus, false);
        cpu.execute(&mut bus, 14, &mut 1);
        assert_eq!(bus.trace.len(), 1);
        assert_eq!(
            bus.trace[0].kind,
            Sh2TraceKind::Instruction { word: Some(9) }
        );
    }

    fn certified_issue(alias: bool) -> Sh7604 {
        let pc = if alias { 0x2000_0080 } else { 0x80 };
        let mut cpu = at(pc, pc + 8);
        cpu.s.queue_addr = pc & !3;
        cpu.s.stage = Stage::Issue;
        install_line(&mut cpu, 0x84, NOPS);
        cpu
    }

    #[test]
    fn private_outward_floor_is_audited_against_actual_actions_at_every_prefix_cut() {
        for retiring in [false, true] {
            let mut initial = certified_issue(false);
            if retiring {
                initial.s.stage = Stage::Charge;
                initial.s.slots = 3;
            }
            let prefix = initial
                .private_outward_prefix(&ENTRY_PINS)
                .expect("admitted private class");
            for cut in 0..=prefix.until + 14 {
                let mut cpu = certified_issue(false);
                if retiring {
                    cpu.s.stage = Stage::Charge;
                    cpu.s.slots = 3;
                }
                // Independent generic phase path, not the classifier or private drain.
                cpu.set_fast_paths(false);
                let mut bus = OutwardAudit::default();
                cpu.run(
                    &mut bus,
                    &ENTRY_PINS,
                    Limit {
                        until: cut,
                        steps: 100,
                    },
                );
                if let Some(first) = bus.first {
                    assert!(
                        first >= prefix.until,
                        "first outward {first} before {prefix:?} at cut {cut}"
                    );
                }
                if cut > prefix.until {
                    assert!(cpu.now() >= prefix.until || bus.first.is_some());
                }
            }
        }
    }

    #[test]
    fn every_admitted_issue_encoding_is_audited_at_every_prefix_cut() {
        let mut admitted = 0;
        for word in 0..=u16::MAX {
            if !matches!(crate::decode::decode(word), I::Nop | I::AddImm) {
                continue;
            }
            for (second, idle) in [(false, false), (true, false), (false, true), (true, true)] {
                let fixture = || {
                    let mut cpu = certified_issue(false);
                    if idle {
                        cpu.s.stage = Stage::Idle;
                    }
                    let pair = if second {
                        (NOPS & 0xffff_0000) | u32::from(word)
                    } else {
                        (u32::from(word) << 16) | (NOPS & 0xffff)
                    };
                    cpu.s.queue = Some(pair);
                    cpu.queue = Some(Decoded::pair(pair));
                    if second {
                        cpu.s.regs.pc += 2;
                        cpu.s.pending_addr = 0x84;
                    }
                    cpu.s.regs.r = core::array::from_fn(|i| {
                        u32::try_from(i).unwrap().wrapping_mul(0x8765_4321)
                    });
                    cpu
                };
                let prefix = fixture()
                    .private_outward_prefix(&ENTRY_PINS)
                    .expect("validated encoding");
                assert_eq!(prefix.word, word);
                for cut in 0..=prefix.until {
                    let mut reference = fixture();
                    reference.set_fast_paths(false);
                    let mut actual = OutwardAudit::default();
                    reference.run(
                        &mut actual,
                        &ENTRY_PINS,
                        Limit {
                            until: cut,
                            steps: 100,
                        },
                    );
                    assert!(
                        actual.first.is_none_or(|first| first >= prefix.until),
                        "word {word:04x}, cut {cut}, first {:?}",
                        actual.first
                    );
                }
                admitted += 1;
            }
        }
        assert_eq!(admitted, 16388);
    }

    #[test]
    fn irq_horizon_prefix_cuts_are_audited_against_actual_interrupt_pushes() {
        let pins = Inputs {
            irl: top_bus::Received {
                level: 0,
                edge_id: 1,
                since: 0,
            },
            ..ENTRY_PINS
        };
        let fixture = |cut| {
            let mut cpu = certified_issue(false);
            cpu.s.stage = Stage::Idle;
            cpu.s.now = cut;
            cpu.s.regs.sr = 0;
            cpu.s.regs.r[15] = 0x0600_1000;
            cpu.s.filter.observe(pins.irl, 2);
            cpu.s.id_level = cpu.s.filter.sample(cut);
            cpu.s.ma_level = cpu.s.id_level;
            cpu.irq_horizon = cpu.s.filter.next_above(0, 0);
            cpu
        };
        let horizon = fixture(0).irq_horizon;
        assert_eq!(horizon, 35);
        let mut pushes = 0;
        for cut in 0..=horizon + 14 {
            let mut reference = fixture(cut);
            let promise = reference.private_outward_prefix(&pins);
            reference.set_fast_paths(false);
            let mut actual = OutwardAudit::default();
            reference.run(
                &mut actual,
                &pins,
                Limit {
                    until: cut + 70,
                    steps: 100,
                },
            );
            if cut >= horizon {
                let first = actual
                    .first_write
                    .expect("actionable IRL performs an outward interrupt push");
                let accepted = actual
                    .interrupt_accept
                    .expect("independent interrupt entry");
                assert_eq!(accepted, cut);
                pushes += 1;
                if let Some(prefix) = promise {
                    assert!(
                        accepted >= prefix.until,
                        "cut {cut}: IRQ acceptance {accepted} precedes private promise {}",
                        prefix.until
                    );
                    assert!(
                        first >= prefix.until,
                        "cut {cut}: IRQ push {first} precedes private promise {}",
                        prefix.until
                    );
                }
            } else if let Some(prefix) = promise {
                assert!(
                    actual
                        .first_write
                        .is_some_and(|first| first >= prefix.until)
                );
                assert!(actual.first.is_none_or(|first| first >= prefix.until));
            }
        }
        assert_eq!(pushes, 15);
        // A retirement longer than the IRQ lifetime must publish the clipped
        // promise too, even though interrupt entry waits for its next ID phase.
        let mut retiring = fixture(0);
        retiring.s.stage = Stage::Charge;
        retiring.s.slots = 8;
        assert_eq!(
            retiring.private_outward_prefix(&pins).unwrap().until,
            horizon
        );
    }

    #[test]
    fn aliased_route_mutant_cannot_certify_a_cached_private_issue() {
        let mut cpu = certified_issue(true);
        let promise = cpu.private_outward_prefix(&ENTRY_PINS);
        cpu.set_fast_paths(false);
        let mut bus = OutwardAudit::default();
        cpu.run(
            &mut bus,
            &ENTRY_PINS,
            Limit {
                until: 35,
                steps: 100,
            },
        );
        let first = bus.first.expect("P1 alias actually posts its prefetch");
        assert_eq!(first, 0);
        if let Some(prefix) = promise {
            assert!(
                prefix.until <= first,
                "aliased route promised {} before actual {first}",
                prefix.until
            );
        }
        assert!(promise.is_none());
    }

    #[test]
    fn a_delivered_irl_pulse_expires_the_private_prefix_even_after_release() {
        let mut cpu = certified_issue(false);
        assert!(cpu.private_outward_prefix(&ENTRY_PINS).is_some());
        let mut pins = ENTRY_PINS;
        pins.irl.level = 0;
        pins.irl.edge_id = 1;
        cpu.observe_pins_at(&pins, 0);
        pins.irl.level = 15;
        pins.irl.since = 21;
        pins.irl.edge_id = 2;
        cpu.observe_pins_at(&pins, 21);
        cpu.s.now = 21;
        assert_eq!(cpu.s.filter.raw, 0);
        assert_eq!(cpu.s.filter.sample(35), 15);
        assert!(cpu.private_outward_prefix(&pins).is_none());
    }

    #[test]
    fn zero_steps_do_not_sample_pins_and_a_positive_cut_does() {
        let mut cpu = at(0x80, 0x88);
        let pins = Inputs {
            nmi: top_bus::Received {
                edge_id: 1,
                ..Inputs::NMI_HIGH
            },
            ..ENTRY_PINS
        };
        let mut limit = Limit {
            until: cpu.now(),
            steps: 0,
        };
        assert_eq!(cpu.run(&mut PrivateBus, &pins, limit), Stop::Bound);
        assert_eq!(cpu.s.nmi_seen, 0);
        limit.steps = 1;
        assert_eq!(cpu.run(&mut PrivateBus, &pins, limit), Stop::Bound);
        assert_eq!(cpu.s.nmi_seen, 1);
    }

    #[test]
    fn warm_entry_still_faults_an_odd_pc_with_a_matching_queue() {
        let mut cpu = at(0x81, 0x88);
        let limit = Limit {
            until: u64::MAX,
            steps: 1,
        };
        assert_eq!(cpu.run(&mut PrivateBus, &ENTRY_PINS, limit), Stop::Bound);
        assert!(matches!(cpu.s.stage, Stage::EntryLead));
        assert_eq!(cpu.s.vector, 9);
    }

    #[test]
    fn store_issue_requires_ce_and_a_latched_successor() {
        // The fetch rules latch the successor pair before Idle reaches a
        // second-half instruction outside a slot (a redirect refills
        // through RefillId instead). Pin the guard anyway: without that
        // pair, Issue must take the stage machine's own IdFetch.
        const STORE: u32 = 0x0009_2122; // 0x82: MOV.L R2,@R1
        let mut cpu = at(0x82, 0x88);
        cpu.s.cache.configure(1);
        cpu.s.queue = Some(STORE);
        cpu.queue = Some(Decoded::pair(STORE));
        cpu.s.older_addr = 0x8c;
        assert!(cpu.store_at_issue().is_none());
        cpu.s.slot = Some(0x90);
        assert!(cpu.store_at_issue().is_some());
        cpu.s.slot = None;
        cpu.s.older_addr = 0x84;
        assert!(cpu.store_at_issue().is_some());
        cpu.s.older_addr = 0x8c;
        cpu.s.pending_addr = 0x84;
        assert!(cpu.store_at_issue().is_some());
        // With CE clear a still-latched pair cannot use the cache path.
        cpu.s.cache.configure(0);
        assert!(cpu.store_at_issue().is_none());
    }

    #[test]
    fn slot_store_lead_cut_drops_both_sequential_pairs() {
        let mut cpu = at(0x82, 0x88);
        cpu.s.slot = Some(0x90);
        install_line(&mut cpu, 0x90, NOPS);
        assert_eq!(
            cpu.drain_stores(&mut PrivateBus, u64::MAX, 1, Decoded::new(0x2122)),
            Ok(0)
        );
        assert!(matches!(cpu.s.stage, Stage::Operand));
        assert_eq!(cpu.s.pending_pair, None);
        assert_eq!(cpu.s.older_pair, None);
    }

    #[test]
    fn slot_load_cut_drops_both_sequential_pairs() {
        const BRA: u16 = 0xa006; // 0x80 -> 0x90
        const LOAD: u16 = 0x6022;
        let mut cpu = at(0x80, 0x88);
        let code = u32::from(BRA) << 16 | u32::from(LOAD);
        cpu.s.queue = Some(code);
        cpu.queue = Some(Decoded::pair(code));
        install_line(&mut cpu, 0x90, NOPS);

        // Spend TargetLead and branch Charge, then the slot's Idle and
        // OperandLead. Its MA has not run, so redirect retirement cannot
        // clear a sequential latch that Issue forgot.
        assert_eq!(
            cpu.drain_branches(&mut PrivateBus, u64::MAX, 4, Decoded::new(BRA)),
            0
        );
        assert!(cpu.s.stage.properties().operand);
        assert_eq!(cpu.s.regs.pc, 0x82);
        assert_eq!(cpu.s.slot, Some(0x90));
        assert_eq!(cpu.s.pending_pair, None);
        assert_eq!(cpu.s.older_pair, None);
    }

    #[test]
    fn load_and_fetch_drop_each_others_same_set_hints() {
        const LOAD: u16 = 0x6022;
        const CODE: u32 = 0x80;
        const DATA: u32 = CODE + 1024;
        const VALUE: u32 = 0xdead_beef;
        // A seven-step budget stops after the third IF (code is MRU).
        // One more step finishes its MA (data is MRU).
        for steps in [7, 8] {
            let mut cpu = at(CODE, 0x90);
            let code = u32::from(LOAD) << 16 | u32::from(LOAD);
            cpu.s.queue = Some(code);
            cpu.queue = Some(Decoded::pair(code));
            cpu.s.regs.r[2] = DATA;
            let code_way = install_line(&mut cpu, CODE + 4, u32::from(LOAD) << 16 | 9);
            let data_way = install_line(&mut cpu, DATA, VALUE);
            assert_ne!(code_way, data_way);
            let mut expected = cpu.s.cache;
            expected.touch(CODE, code_way);
            expected.touch(DATA, data_way);
            expected.touch(CODE, code_way);
            if steps == 8 {
                expected.touch(DATA, data_way);
            }
            assert_eq!(
                cpu.drain_loads(&mut PrivateBus, u64::MAX, steps, Decoded::new(LOAD)),
                0
            );
            assert_eq!(cpu.s.regs.r[0], VALUE);
            assert_eq!(cpu.s.cache.lru, expected.lru, "budget {steps}");
            #[cfg(feature = "fold-coverage")]
            {
                let hits = cpu.take_fold_coverage();
                assert!(hits.load_fetch_conflicts > 0);
                assert!(hits.fetch_load_conflicts > 0);
                assert!(hits.reused_load_ways > 0);
            }
        }
    }

    #[test]
    fn cache_mutation_edges_drop_the_recent_fetch_hint() {
        const CODE: u32 = 0x80;
        let set = CacheControl::set(CODE);
        for (kind, addr, size, data) in [
            (CycleKind::Write, CODE, Size::Long, PENDING),
            (CycleKind::Write, 0x4000_0080, Size::Long, 0),
            (CycleKind::Write, 0x6000_0080, Size::Long, 0),
            (CycleKind::Write, 0xffff_fe92, Size::Byte, 0x11),
            (CycleKind::Read, 0xc000_0c80, Size::Long, 0),
            (CycleKind::Write, 0xc000_0c80, Size::Long, PENDING),
        ] {
            let mut cpu = at(CODE, 0x90);
            let way = install_line(&mut cpu, CODE, NOPS);
            assert!(cpu.cached_fetch_index(CODE).is_some());
            assert_eq!(cpu.fetch_sets[set].recent_way(CODE), Some(way));
            cpu.access(
                &mut PrivateBus,
                Operand {
                    kind,
                    address: addr,
                    size,
                    data,
                },
            );
            assert_eq!(
                cpu.fetch_sets[set].recent_way(CODE),
                None,
                "{kind:?} {addr:08x}"
            );
        }
    }

    #[test]
    fn host_cache_write_refreshes_predecode_on_the_next_fetch() {
        const CODE: u32 = 0x80;
        let mut cpu = at(CODE, 0x90);
        install_line(&mut cpu, CODE, NOPS);
        let index = cpu.cached_fetch_index(CODE).unwrap();
        assert_eq!(cpu.decoded_ram[index / 4][0].word, 9);
        cpu.blocks_mut(|ram| assert!(ram.write(index, &PENDING.to_be_bytes())));
        assert_eq!(cpu.cached_fetch_index(CODE), Some(index));
        assert_eq!(cpu.decoded_ram[index / 4][0].word, 0x7101);
    }

    #[test]
    fn displaced_pair_materializes_in_older() {
        let mut cpu = at(0x80, 0x90);
        install_line(&mut cpu, 0x84, NOPS);
        assert_eq!(
            cpu.drain_private(&mut PrivateBus, u64::MAX, 1, Decoded::new(9)),
            0
        );
        assert_eq!(cpu.s.older_pair, Some(PENDING));
        assert_eq!(cpu.s.older_addr, 0x90);
        assert_eq!(cpu.s.pending_pair, Some(NOPS));
        assert_eq!(cpu.s.pending_addr, 0x84);
    }

    #[test]
    fn pending_wins_and_both_latches_are_consumed() {
        let mut cpu = at(0x82, 0x84);
        cpu.drain_private(&mut PrivateBus, u64::MAX, 3, Decoded::new(9));
        assert_eq!(cpu.s.queue, Some(PENDING));
        assert_eq!(cpu.s.pending_pair, None);
        assert_eq!(cpu.s.older_pair, None);
        assert_eq!(cpu.s.regs.r[1], 1);
    }
}
