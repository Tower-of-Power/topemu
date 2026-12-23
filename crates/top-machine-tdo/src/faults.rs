// SPDX-License-Identifier: MPL-2.0
//! Passive 3DO guest faults observed at committed ARM, CEL and DSPP edges.
//!
//! Virtual ports and status: MADAM ABORT/PRIV and PBUS descriptors, CLIO SVF,
//! DSPP EI pop / EO push, and the board's live DRAM/VRAM decoder.
//!
//! 1. Report the first unfitted RAM word found while fetching a CCB or
//!    checking its live links. Use the same physical decode as the CEL [1,2].
//! 2. A successful ARM60 word LDR or SWP rotates by 8 × A[1:0] [3].
//! 3. Report write faults in ROM apertures. A reset-overlay clearing store
//!    forwards to decoded RAM and is legal [1,2].
//! 4. Distinguish SPSC Data Abort from PRIV range, using the SPORT outcome.
//!    CLUT and slipstream clock windows remain open under U-1039 [1,4].
//! 5. Report newly latched EI underrun and EO overrun after a DSPP tick [5].
//! 6. Observe BITE and HARDU at the rejected ARM strobe, and unclaimed
//!    board transfers at decode. Slot 0 and the upper diagnostic window are
//!    legal `SlowBus` accesses. Silicon bad-decode edges remain U-1003 [1,2].
//! 7. Use the pre-write PBUS frame/request state for Errata DMA #6. A
//!    negative LEN cancels the frame. Illegal silicon results remain U-1070 [1,6].
//!
//! [1] `crates/top-madam/src/lib.rs:348`, `:583`, `:600`, `:725`.
//! [2] `crates/top-machine-tdo/src/board.rs:123`, `:214`, `:287`, `:344`.
//! [3] `crates/top-madam/src/lib.rs:744` (BWACC, U-1002).
//! [4] `crates/top-clio/src/lib.rs:427` (serial clocks).
//! [5] `crates/top-dspp/src/lib.rs:475`, `:487`.
//! [6] `crates/top-machine-tdo/src/pbus.rs:475` (active rewrite/cancellation).
//!
//! Confidence follows the settled contracts in those specs. Reports about
//! unclaimed and active PBUS accesses describe the model and flag portability risk.

use alloc::vec::Vec;

use top_bus::{
    CycleKind, CycleStatus, ProbeEvent, Size,
    guest::{
        GuestAccess, GuestCpu, GuestDetail, GuestDiagnostic, GuestDiagnosticKind as Kind,
        GuestLatch,
    },
};
use top_dspp::DsppObserver;
use top_madam::SportOutcome;

use super::{
    bus::{CpuTransfer, TdoBus, TdoTarget},
    debug::Tap,
};

/// Session-owned, once-per-kind diagnostic capture. It holds no machine state.
#[derive(Clone, Default)]
pub struct TdoFaultProbe {
    latch: GuestLatch,
    found: Vec<GuestDiagnostic>,
    delivered: usize,
    pc: Option<u32>,
}

impl TdoFaultProbe {
    /// Retained diagnostics in their observation order.
    #[must_use]
    pub fn found(&self) -> &[GuestDiagnostic] {
        &self.found
    }

    /// Take new diagnostics without losing the retained view.
    pub fn take(&mut self) -> Vec<GuestDiagnostic> {
        let start = core::mem::replace(&mut self.delivered, self.found.len());
        self.found.get(start..).unwrap_or_default().to_vec()
    }
}

impl DsppObserver for TdoFaultProbe {
    const ENABLED: bool = true;
}

impl Tap for TdoFaultProbe {
    const FAULTS: bool = true;

    fn guest_fault(&mut self, mut diagnostic: GuestDiagnostic) {
        if diagnostic.access != GuestAccess::Fetch
            && let GuestDetail::TdoArm { pc, .. } = &mut diagnostic.detail
        {
            *pc = pc.or(self.pc);
        }
        if self.latch.fire(diagnostic.kind) {
            self.found.push(diagnostic);
        }
    }

    fn arm_probe(&mut self, event: ProbeEvent) {
        if Self::ENABLED {
            let ProbeEvent::Insn { pc, .. } = event else {
                return;
            };
            self.pc = Some(pc);
        }
    }
}

pub(super) fn pbus_active_write(bus: &TdoBus, transfer: CpuTransfer) -> bool {
    transfer.kind.is_write()
        && matches!(transfer.addr & !3, 0x0330_0570 | 0x0330_0574 | 0x0330_0578)
        && (transfer.addr & !3 != 0x0330_0574 || transfer.data & (1 << 31) == 0)
        && bus.madam.state().pbus_requested()
        && bus.pbus.frame_open()
}

pub(super) fn bus_fault(
    transfer: CpuTransfer,
    target: TdoTarget,
    status: CycleStatus,
    sport: Option<SportOutcome>,
    active_pbus_write: bool,
    data: u32,
) -> Option<GuestDiagnostic> {
    let write = transfer.kind.is_write();
    let mmio = matches!(
        target,
        TdoTarget::Madam | TdoTarget::Clio | TdoTarget::Sport
    );
    let kind = match (status, sport) {
        (_, Some(SportOutcome::AbortedSerialClocks)) => Kind::TdoSportSerial,
        (_, Some(SportOutcome::PrivRange)) => Kind::TdoSportRange,
        (CycleStatus::BusError, _) if write && target == TdoTarget::Rom => Kind::TdoRomWrite,
        (CycleStatus::BusError, _) if mmio && !transfer.privileged => Kind::TdoUserMmio,
        (CycleStatus::BusError, _) if mmio && write && transfer.size == Size::Byte => {
            Kind::TdoByteMmio
        }
        (CycleStatus::Ok, _) if active_pbus_write => Kind::TdoPbusRewrite,
        (CycleStatus::Ok, _)
            if target == TdoTarget::Unclaimed
                && !matches!(
                    transfer.addr,
                    0x0310_0000..=0x0313_FFFF | 0x0318_0000..=0x031F_FFFF
                ) =>
        {
            Kind::TdoBadDecode
        }
        _ => return None,
    };
    let access = match transfer.kind {
        CycleKind::Fetch => GuestAccess::Fetch,
        _ if write => GuestAccess::Write,
        _ => GuestAccess::Read,
    };
    Some(GuestDiagnostic {
        kind,
        cpu: GuestCpu::Arm60,
        access,
        address: transfer.addr,
        at: transfer.effect_tick,
        cause: None,
        detail: GuestDetail::TdoArm {
            pc: None,
            value: if write { transfer.data } else { data },
        },
    })
}

pub(super) fn cel_fault(at: u64, ccb: u32, address: u32) -> GuestDiagnostic {
    GuestDiagnostic {
        kind: Kind::TdoCelRange,
        cpu: GuestCpu::MadamCel,
        access: GuestAccess::Fetch,
        address,
        at,
        cause: None,
        detail: GuestDetail::TdoCcb { ccb },
    }
}

pub(super) fn fifo_faults(tap: &mut impl Tap, at: u64, rising: u32) {
    for (bits, kind, access, base) in [
        (
            rising & 0x1fff,
            Kind::TdoDsppUnderrun,
            GuestAccess::Read,
            0x0f0,
        ),
        (
            rising >> 16,
            Kind::TdoDsppOverrun,
            GuestAccess::Write,
            0x3f0,
        ),
    ] {
        if bits != 0 {
            tap.guest_fault(GuestDiagnostic {
                kind,
                cpu: GuestCpu::Dspp,
                access,
                address: base + bits.trailing_zeros(),
                at,
                cause: None,
                detail: GuestDetail::None,
            });
        }
    }
}
