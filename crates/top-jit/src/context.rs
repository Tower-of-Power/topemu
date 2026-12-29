// SPDX-License-Identifier: MPL-2.0
//! C-ABI block execution context, exit codes, and slow-path helper table
//! (ADR-0095 §5.4).
//!
//! Both the x86-64 (`K-04`) and ARM64 (`K-05`) emitters address [`BlockContext`]
//! fields using fixed 64-bit byte offsets that are statically verified against
//! `core::mem::offset_of!` on every 64-bit host target.

use core::ptr;

use top_block::{BlockExit, FallbackReason};

/// Number of fixed C-ABI helper slots in [`HelperTable`].
pub const HELPER_COUNT: usize = 12;

/// Canonical C-ABI entry signature for every compiled native block
/// (ADR-0095 §5.4).
///
/// The block receives a valid, exclusively borrowed `*mut BlockContext`, updates
/// guest state and cycle/exit fields in place, and returns `ctx.exit_code` as a
/// `u32` (corresponding to [`ExitKind`]).
pub type BlockEntryFn = unsafe extern "C" fn(*mut BlockContext) -> u32;

/// Canonical C-ABI slow-path helper signature called by `IrOp::CallHelper`.
///
/// Passing `ctx` as the first argument allows helpers to access `guest_state`,
/// `remaining_cycles`, `exit_aux`, and `(*ctx.helpers).user_data` without any
/// global mutable state. The remaining three `u64` parameters fit entirely in
/// integer argument registers across `SysV` AMD64, Microsoft x64, and AAPCS64.
pub type HelperFn = unsafe extern "C" fn(*mut BlockContext, u64, u64, u64) -> u64;

/// Byte offset of [`BlockContext::guest_state`] on 64-bit targets.
pub const CTX_OFF_GUEST_STATE: u32 = 0;
/// Byte offset of [`BlockContext::remaining_cycles`] on 64-bit targets.
pub const CTX_OFF_REMAINING_CYCLES: u32 = 8;
/// Byte offset of [`BlockContext::cycles_consumed`] on 64-bit targets.
pub const CTX_OFF_CYCLES_CONSUMED: u32 = 16;
/// Byte offset of [`BlockContext::instructions_retired`] on 64-bit targets.
pub const CTX_OFF_INSTRUCTIONS_RETIRED: u32 = 24;
/// Byte offset of [`BlockContext::exit_code`] on 64-bit targets.
pub const CTX_OFF_EXIT_CODE: u32 = 28;
/// Byte offset of [`BlockContext::next_pc`] on 64-bit targets.
pub const CTX_OFF_NEXT_PC: u32 = 32;
/// Byte offset of [`BlockContext::exit_aux`] on 64-bit targets.
pub const CTX_OFF_EXIT_AUX: u32 = 40;
/// Byte offset of [`BlockContext::helpers`] on 64-bit targets.
pub const CTX_OFF_HELPERS: u32 = 48;

/// Terminal block exit kind encoded in [`BlockContext::exit_code`] and returned
/// by [`BlockEntryFn`].
///
/// Matches the six terminal cases of `top_block::BlockExit` (ADR-0095 §2.3).
#[repr(u32)]
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub enum ExitKind {
    /// Cycle horizon or instruction limit reached cleanly.
    BudgetExhausted = 0,
    /// Control transfer ended the block at `BlockContext::next_pc`.
    Branch = 1,
    /// Synchronous exception or accepted interrupt; `exit_aux` holds `vector`.
    Exception = 2,
    /// Observable device/MMIO boundary; `exit_aux` holds the device address.
    DeviceSync = 3,
    /// Proved idle loop collapsed; `exit_aux` holds `cycles_skipped`.
    IdleWait = 4,
    /// Fast-path guard failed before committing unsafe side effects;
    /// `exit_aux` holds the encoded `FallbackReason`.
    FallbackToExact = 5,
}

impl ExitKind {
    /// Decodes a raw `u32` return value from a compiled block.
    #[must_use]
    pub const fn from_u32(raw: u32) -> Option<Self> {
        match raw {
            0 => Some(Self::BudgetExhausted),
            1 => Some(Self::Branch),
            2 => Some(Self::Exception),
            3 => Some(Self::DeviceSync),
            4 => Some(Self::IdleWait),
            5 => Some(Self::FallbackToExact),
            _ => None,
        }
    }

    /// Returns the raw `u32` wire code for this exit kind.
    #[must_use]
    pub const fn as_u32(self) -> u32 {
        self as u32
    }
}

/// Identifies a fixed slow-path C-ABI helper slot inside [`HelperTable`].
#[repr(u8)]
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub enum HelperId {
    /// Guest bus memory read (`arg0 = addr`, `arg1 = width/flags`, `arg2 = 0`).
    BusRead = 0,
    /// Guest bus memory write (`arg0 = addr`, `arg1 = value`, `arg2 = width/flags`).
    BusWrite = 1,
    /// Device or MMIO synchronisation point (`arg0 = addr`, `arg1 = kind`, `arg2 = 0`).
    DeviceSync = 2,
    /// Deterministic software floating-point helper (`top-softfloat` / canonical FPU).
    SoftFloat = 3,
    /// Synchronous exception or interrupt delivery helper.
    Exception = 4,
    /// Guard-failure fallback notification / pre-flight check helper.
    Fallback = 5,
    /// Instruction/data cache maintenance helper (`ICBI`, `OCBWB`, `CCR.ICI`).
    CacheMaintain = 6,
    /// MMU / TLB maintenance helper (`LDTLB`, `MMUCR.TI`).
    TlbMaintain = 7,
    /// Family-specific slow-path slot 0.
    Custom0 = 8,
    /// Family-specific slow-path slot 1.
    Custom1 = 9,
    /// Family-specific slow-path slot 2.
    Custom2 = 10,
    /// Family-specific slow-path slot 3.
    Custom3 = 11,
}

impl HelperId {
    /// Returns the zero-based slot index in [`HelperTable::entries`].
    #[must_use]
    pub const fn index(self) -> usize {
        self as usize
    }

    /// Returns the byte offset of this helper's function pointer inside
    /// [`HelperTable`] on 64-bit targets.
    #[must_use]
    pub const fn table_byte_offset(self) -> u32 {
        (self as u32) * 8
    }
}

/// Safe default helper stored in unconfigured [`HelperTable`] slots so a
/// missing registration returns `0` cleanly rather than branching to null.
extern "C" fn noop_helper(_ctx: *mut BlockContext, _arg0: u64, _arg1: u64, _arg2: u64) -> u64 {
    0
}

/// Table of C-ABI slow-path helper entry points referenced from
/// [`BlockContext::helpers`].
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct HelperTable {
    /// Indexed by [`HelperId::index`].
    pub entries: [HelperFn; HELPER_COUNT],
    /// Opaque host-supplied pointer for helper implementations (never exposed
    /// to guest architectural state).
    pub user_data: *mut u8,
}

impl Default for HelperTable {
    fn default() -> Self {
        Self::new(ptr::null_mut())
    }
}

impl HelperTable {
    /// Creates a helper table with all slots initialized to a deterministic
    /// no-op function returning `0`.
    #[must_use]
    pub const fn new(user_data: *mut u8) -> Self {
        Self {
            entries: [noop_helper; HELPER_COUNT],
            user_data,
        }
    }

    /// Registers `func` in slot `id` and returns the updated table.
    #[must_use]
    pub const fn with_helper(mut self, id: HelperId, func: HelperFn) -> Self {
        self.entries[id.index()] = func;
        self
    }

    /// Replaces slot `id` with `func`.
    pub fn set_helper(&mut self, id: HelperId, func: HelperFn) {
        self.entries[id.index()] = func;
    }
}

/// Shared `#[repr(C)]` execution context passed to every compiled native block
/// via [`BlockEntryFn`] (ADR-0095 §5.4).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct BlockContext {
    /// Base pointer to the guest architectural state structure addressed by
    /// `LoadGuest32/64` and `StoreGuest32/64` byte offsets.
    pub guest_state: *mut u8,
    /// Remaining guest cycles in the current [`top_block::BlockBudget`].
    /// Loaded into the pinned cycle register on block entry, flushed before
    /// every `CallHelper`, reloaded after `CallHelper`, and stored back on exit.
    pub remaining_cycles: u64,
    /// Total guest cycles consumed by this block invocation.
    pub cycles_consumed: u64,
    /// Total guest instructions retired by this block invocation.
    pub instructions_retired: u32,
    /// Raw [`ExitKind`] discriminant written by the block before returning.
    pub exit_code: u32,
    /// Architectural program counter at which execution should resume.
    pub next_pc: u64,
    /// Exit-kind-specific payload (exception vector, device sync address, idle
    /// cycles skipped, or encoded [`FallbackReason`]).
    pub exit_aux: u64,
    /// Pointer to the slow-path [`HelperTable`] for `CallHelper`.
    pub helpers: *const HelperTable,
}

impl BlockContext {
    /// Constructs a fresh context ready to enter a compiled block.
    #[must_use]
    pub const fn new(
        guest_state: *mut u8,
        remaining_cycles: u64,
        start_pc: u64,
        helpers: *const HelperTable,
    ) -> Self {
        Self {
            guest_state,
            remaining_cycles,
            cycles_consumed: 0,
            instructions_retired: 0,
            exit_code: 0,
            next_pc: start_pc,
            exit_aux: 0,
            helpers,
        }
    }

    /// Decodes `exit_code`, `next_pc`, and `exit_aux` into the Foundation B
    /// [`BlockExit`] contract from `top-block`.
    #[must_use]
    pub const fn decode_exit(&self) -> Option<BlockExit> {
        let Some(kind) = ExitKind::from_u32(self.exit_code) else {
            return None;
        };
        let exit = match kind {
            ExitKind::BudgetExhausted => BlockExit::BudgetExhausted,
            ExitKind::Branch => BlockExit::Branch {
                target: self.next_pc,
            },
            ExitKind::Exception => BlockExit::Exception {
                #[expect(
                    clippy::cast_possible_truncation,
                    reason = "exception vector is stored in low 32 bits of exit_aux"
                )]
                vector: self.exit_aux as u32,
            },
            ExitKind::DeviceSync => BlockExit::DeviceSync {
                address: self.exit_aux,
            },
            ExitKind::IdleWait => BlockExit::IdleWait {
                cycles_skipped: self.exit_aux,
            },
            ExitKind::FallbackToExact => {
                BlockExit::FallbackToExact(decode_fallback_reason(self.exit_aux))
            }
        };
        Some(exit)
    }
}

/// Encodes a [`FallbackReason`] into a deterministic `u64` for `exit_aux`.
#[must_use]
pub const fn encode_fallback_reason(reason: FallbackReason) -> u64 {
    match reason {
        FallbackReason::GuardFailed => 0,
        FallbackReason::UnmappedOrMmioFetch => 1,
        FallbackReason::SelfModifyingCode => 2,
        FallbackReason::ModeChange => 3,
        FallbackReason::CrossPageDelaySlot => 4,
        FallbackReason::BreakpointOrWatchpoint => 5,
        FallbackReason::PendingFault => 6,
        FallbackReason::UnsupportedInstruction => 7,
        FallbackReason::ForcedByTest => 8,
        FallbackReason::Custom(code) => 0x10000 | (code as u64),
    }
}

/// Decodes an `exit_aux` value written by a `FallbackToExact` exit back into a
/// [`FallbackReason`]. Unknown tags conservatively decode to
/// [`FallbackReason::GuardFailed`].
#[must_use]
pub const fn decode_fallback_reason(raw: u64) -> FallbackReason {
    match raw {
        1 => FallbackReason::UnmappedOrMmioFetch,
        2 => FallbackReason::SelfModifyingCode,
        3 => FallbackReason::ModeChange,
        4 => FallbackReason::CrossPageDelaySlot,
        5 => FallbackReason::BreakpointOrWatchpoint,
        6 => FallbackReason::PendingFault,
        7 => FallbackReason::UnsupportedInstruction,
        8 => FallbackReason::ForcedByTest,
        v if (v & !0xFFFF_u64) == 0x0001_0000 => FallbackReason::Custom((v & 0xFFFF) as u16),
        _ => FallbackReason::GuardFailed,
    }
}

// Statically verify exact byte offsets on every 64-bit host target so emitter
// constants can never silently drift from `#[repr(C)] BlockContext` or
// `HelperTable`.
#[cfg(target_pointer_width = "64")]
const _: () = {
    assert!(core::mem::offset_of!(BlockContext, guest_state) == CTX_OFF_GUEST_STATE as usize);
    assert!(
        core::mem::offset_of!(BlockContext, remaining_cycles) == CTX_OFF_REMAINING_CYCLES as usize
    );
    assert!(
        core::mem::offset_of!(BlockContext, cycles_consumed) == CTX_OFF_CYCLES_CONSUMED as usize
    );
    assert!(
        core::mem::offset_of!(BlockContext, instructions_retired)
            == CTX_OFF_INSTRUCTIONS_RETIRED as usize
    );
    assert!(core::mem::offset_of!(BlockContext, exit_code) == CTX_OFF_EXIT_CODE as usize);
    assert!(core::mem::offset_of!(BlockContext, next_pc) == CTX_OFF_NEXT_PC as usize);
    assert!(core::mem::offset_of!(BlockContext, exit_aux) == CTX_OFF_EXIT_AUX as usize);
    assert!(core::mem::offset_of!(BlockContext, helpers) == CTX_OFF_HELPERS as usize);
    assert!(core::mem::size_of::<BlockContext>() == 56);
    assert!(core::mem::offset_of!(HelperTable, entries) == 0);
    assert!(core::mem::size_of::<HelperFn>() == 8);
};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exit_kind_round_trips() {
        let all = [
            ExitKind::BudgetExhausted,
            ExitKind::Branch,
            ExitKind::Exception,
            ExitKind::DeviceSync,
            ExitKind::IdleWait,
            ExitKind::FallbackToExact,
        ];
        for kind in all {
            assert_eq!(ExitKind::from_u32(kind.as_u32()), Some(kind));
        }
        assert_eq!(ExitKind::from_u32(99), None);
    }

    #[test]
    fn fallback_reason_encoding_round_trips() {
        let reasons = [
            FallbackReason::GuardFailed,
            FallbackReason::UnmappedOrMmioFetch,
            FallbackReason::SelfModifyingCode,
            FallbackReason::ModeChange,
            FallbackReason::CrossPageDelaySlot,
            FallbackReason::BreakpointOrWatchpoint,
            FallbackReason::PendingFault,
            FallbackReason::UnsupportedInstruction,
            FallbackReason::ForcedByTest,
            FallbackReason::Custom(0),
            FallbackReason::Custom(0xCAFE),
        ];
        for reason in reasons {
            assert_eq!(
                decode_fallback_reason(encode_fallback_reason(reason)),
                reason
            );
        }
        // High bits above bit 31 must not alias Custom(u16).
        assert_eq!(
            decode_fallback_reason(0x0001_0001_0000),
            FallbackReason::GuardFailed
        );
        assert_eq!(
            decode_fallback_reason(0xFFFF_0001_1234),
            FallbackReason::GuardFailed
        );
    }

    #[test]
    fn decode_exit_maps_all_variants() {
        let helpers = HelperTable::default();
        let mut ctx = BlockContext::new(ptr::null_mut(), 100, 0x8C01_0000, &raw const helpers);

        ctx.exit_code = ExitKind::Branch.as_u32();
        ctx.next_pc = 0x8C01_0040;
        assert_eq!(
            ctx.decode_exit(),
            Some(BlockExit::Branch {
                target: 0x8C01_0040
            })
        );

        ctx.exit_code = ExitKind::FallbackToExact.as_u32();
        ctx.exit_aux = encode_fallback_reason(FallbackReason::ForcedByTest);
        assert_eq!(
            ctx.decode_exit(),
            Some(BlockExit::FallbackToExact(FallbackReason::ForcedByTest))
        );
    }
}
