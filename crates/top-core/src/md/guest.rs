// SPDX-License-Identifier: MPL-2.0
//! Guest diagnostics for the MD board and its 32X adapter (`top_bus::guest`).
//!
//! Derived observation only: the hooks read values the bus already computed
//! and never feed anything back. Nothing here is saved, hashed or compared.
//!
//! Execution can be discarded: a debugger probe or run-ahead runs past the
//! cut and then restores. Observations are therefore staged with their tick.
//! A restore makes the staged ones unconfirmed; the next run start, or the
//! host's `take` at the published cut, drops those at or after that cut and
//! releases their kinds so the replayed execution can report them again.
use alloc::vec::Vec;
use top_bus::guest::{
    GuestAccess, GuestCause, GuestCpu, GuestDiagnostic, GuestDiagnosticKind, GuestLatch,
};

/// The adapter's RV bit: bit 0 of the byte at $A15107 (32X system spec, DREQ control).
const RV_REGISTER: u32 = 0xa1_5107;

#[derive(Default)]
pub(crate) struct GuestWatch {
    latch: GuestLatch,
    /// RV as last seen at an MD adapter window start; unknown after a load.
    rv: Option<bool>,
    /// The write that last set RV=1, while RV stays set.
    rv_set: Option<GuestCause>,
    /// Observed but not yet confirmed as retained execution.
    staged: Vec<GuestDiagnostic>,
    /// A load replaced the machine since the staged observations were made.
    restored: bool,
}

impl GuestWatch {
    pub fn set_enabled(&mut self, enabled: bool) {
        self.latch.set_enabled(enabled);
    }

    /// Called at each MD adapter window start. An RV write crosses to the
    /// adapter and ends the window that issued it, so a change seen here
    /// belongs to the 68000 instruction that is still current.
    pub fn observe_rv(&mut self, rv: bool, at: u64, pc: impl FnOnce() -> Option<u32>) {
        if self.rv == Some(rv) {
            return;
        }
        let edge = self.rv.is_some();
        self.rv = Some(rv);
        self.rv_set = (rv && edge).then(|| GuestCause {
            pc: pc(),
            address: RV_REGISTER,
            value: 1,
            at,
        });
    }

    #[inline]
    pub fn wants(&self, kind: GuestDiagnosticKind) -> bool {
        self.latch.wants(kind)
    }

    /// Stage one offending access. Faults that RV=1 explains carry the
    /// write that set it.
    pub fn found(
        &mut self,
        kind: GuestDiagnosticKind,
        cpu: GuestCpu,
        access: GuestAccess,
        address: u32,
        at: u64,
    ) {
        if self.latch.fire(kind) {
            let cause = matches!(
                kind,
                GuestDiagnosticKind::X32RvWindowFetch | GuestDiagnosticKind::X32InterruptWhileRv
            )
            .then_some(self.rv_set)
            .flatten();
            self.staged.push(GuestDiagnostic {
                kind,
                cpu,
                access,
                address,
                at,
                cause,
            });
        }
    }

    /// The causal context refers to the machine state that was replaced,
    /// and staged observations may lie beyond the restored cut.
    pub fn restored(&mut self) {
        self.rv = None;
        self.rv_set = None;
        self.restored = true;
    }

    /// The machine is at `cut`. After a restore, observations at or after it
    /// were made by discarded execution: drop them and release their kinds.
    pub fn settle(&mut self, cut: u64) {
        if !core::mem::take(&mut self.restored) {
            return;
        }
        let latch = &mut self.latch;
        self.staged.retain(|d| {
            let kept = d.at < cut;
            if !kept {
                latch.release(d.kind);
            }
            kept
        });
    }

    /// Confirm and hand over everything observed before the published `cut`.
    pub fn take(&mut self, cut: u64) -> Vec<GuestDiagnostic> {
        self.settle(cut);
        let (retained, later) = self.staged.drain(..).partition(|d| d.at < cut);
        self.staged = later;
        retained
    }
}
