// SPDX-License-Identifier: MPL-2.0
//! Passive guest faults at the Jaguar scheduler's retained edges.
//!
//! The predicates cite JRISC notes 7, 8, 10 and 12, blitter note 3,
//! Object Processor notes 1, 5 and 7, and Microwire notes 3 and 4.
//! See U-2809 for cases that require more evidence.
//!
//! # References
//!
//! - `crates/top-jrisc/src/lib.rs:438`, `:480`, `:586`, `:632`.
//! - `crates/top-tom/src/blitter.rs:140`.
//! - `crates/top-tom/src/op.rs:43`, `:106`, `:133`.
//! - `crates/top-cart/src/microwire.rs:62`.

use top_bus::{
    CycleKind,
    guest::{GuestAccess, GuestCpu, GuestDetail, GuestDiagnostic, GuestDiagnosticKind as Kind},
};
use top_jrisc::{DebugFlowFault, DebugTick, Variant};
use top_tom::op::Stage;

use super::{
    board::risc_local,
    debug::{Capture, DebugEvent},
};

pub(super) fn diagnostic(
    kind: Kind,
    cpu: GuestCpu,
    access: GuestAccess,
    address: u32,
    pc: Option<u32>,
) -> GuestDiagnostic {
    GuestDiagnostic {
        kind,
        cpu,
        access,
        address,
        // The session stamps the retained scheduler edge.
        at: 0,
        cause: None,
        detail: GuestDetail::Jag { pc },
    }
}

pub(super) fn risc(debug: &mut impl Capture, variant: Variant, trace: DebugTick) {
    let cpu = match variant {
        Variant::Gpu => GuestCpu::JagGpu,
        Variant::Dsp => GuestCpu::JagDsp,
    };
    let faults = trace.faults;
    if let Some((pc, _)) = trace.start {
        // JRISC note 7 (redirect and MOVEI prefetch) and note 10 (WAW).
        let flow_kind = faults.flow.map(|flow| match flow {
            DebugFlowFault::ExternalBranch => Kind::JagExternalBranch,
            DebugFlowFault::SlotBranch => Kind::JagSlotBranch,
            DebugFlowFault::SlotMove => Kind::JagSlotMove,
            DebugFlowFault::StepMovei => Kind::JagStepMovei,
        });
        for kind in flow_kind
            .into_iter()
            .chain(faults.load_overwrite.then_some(Kind::JagLoadOverwrite))
        {
            debug.push(DebugEvent::GuestFault(diagnostic(
                kind,
                cpu,
                GuestAccess::Fetch,
                pc,
                Some(pc),
            )));
        }
        // JRISC note 8. Local byte and word accesses address the
        // containing row. External word and all long/phrase operands have
        // documented alignment requirements.
        if let Some((logical, _, kind, width)) = trace.operand
            && !(width == top_jrisc::Width::Word && risc_local(variant, logical))
            && logical & (u32::from(width as u8) - 1) != 0
        {
            let access = if kind == top_jrisc::Kind::Write {
                GuestAccess::Write
            } else {
                GuestAccess::Read
            };
            debug.push(DebugEvent::GuestFault(diagnostic(
                Kind::JagOperandAlignment,
                cpu,
                access,
                logical,
                Some(pc),
            )));
        }
    }
    // JRISC note 10. The observer saw the unchecked late data read.
    if let Some((pc, address)) = faults.indexed_store {
        debug.push(DebugEvent::GuestFault(diagnostic(
            Kind::JagIndexedStore,
            cpu,
            GuestAccess::Write,
            address,
            Some(pc),
        )));
    }
}

pub(super) fn object(
    debug: &mut impl Capture,
    stage: Stage,
    address: u32,
    phrase: u64,
    vc: u16,
    ended: bool,
) {
    let object_type = phrase & 7;
    let header = stage == Stage::Header;
    // OP note 1. Inactive bitmaps follow LINK without fetching extensions.
    let active_bitmap = header
        && object_type <= 1
        && u64::from(vc & 0x7ff) >= (phrase >> 3) & 0x7ff
        && (phrase >> 14) & 0x3ff != 0;
    let alignment = 16 << object_type;
    if active_bitmap && u64::from(address) & (alignment - 1) != 0 {
        debug.push(DebugEvent::GuestFault(diagnostic(
            Kind::JagObjectAlignment,
            GuestCpu::JagOp,
            GuestAccess::Fetch,
            address,
            None,
        )));
    }
    // OP notes 5 and 7. A deadline or GPU suspension does not establish
    // a missing STOP. Only observe an internal pass end on a completed beat.
    if ended && !(header && object_type == 4) {
        debug.push(DebugEvent::GuestFault(diagnostic(
            Kind::JagObjectNoStop,
            GuestCpu::JagOp,
            GuestAccess::Fetch,
            address,
            None,
        )));
    }
}

// JRISC note 12. DRAM alone does not imply a fault. DMAEN is a documented
// external-store restriction independent of the unresolved grant hazard.
pub(super) fn dsp_dram_store(kind: CycleKind, width: u8, dma_enabled: bool) -> bool {
    dma_enabled && width == 4 && kind.is_write()
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::vec::Vec;
    use top_jrisc::Width;

    #[derive(Default)]
    struct CaptureFaults(Vec<Kind>);

    impl Capture for CaptureFaults {
        const ENABLED: bool = true;

        fn push(&mut self, event: DebugEvent) {
            if let DebugEvent::GuestFault(fault) = event {
                self.0.push(fault.kind);
            }
        }
    }

    #[test]
    fn alignment_uses_logical_address_and_allows_local_subwords() {
        let mut capture = CaptureFaults::default();
        let mut trace = DebugTick::default();
        let pc = Variant::Gpu.sram_base();
        trace.start = Some((pc, 0));
        trace.operand = Some((pc + 1, pc, top_jrisc::Kind::Read, Width::Word));
        risc(&mut capture, Variant::Gpu, trace);
        assert!(capture.0.is_empty());
        trace.operand = Some((0x101, 0x100, top_jrisc::Kind::Read, Width::Long));
        risc(&mut capture, Variant::Gpu, trace);
        assert_eq!(capture.0, [Kind::JagOperandAlignment]);
    }

    #[test]
    fn op_warns_only_for_active_misalignment_or_internal_exit_without_stop() {
        let mut capture = CaptureFaults::default();
        object(&mut capture, Stage::Header, 0x108, 0, 0, false);
        object(&mut capture, Stage::Header, 0x108, 4, 0, true);
        object(&mut capture, Stage::Header, 0x108, 2, 0, false);
        assert!(capture.0.is_empty());

        object(&mut capture, Stage::Header, 0x108, 1 << 14, 0, false);
        object(&mut capture, Stage::Header, 0x100, 3, 0, true);
        assert_eq!(capture.0, [Kind::JagObjectAlignment, Kind::JagObjectNoStop]);
    }

    #[test]
    fn long_dram_store_requires_dsp_dmaen() {
        assert!(dsp_dram_store(CycleKind::Write, 4, true));
        assert!(!dsp_dram_store(CycleKind::Write, 4, false));
        assert!(!dsp_dram_store(CycleKind::Read, 4, true));
    }
}
