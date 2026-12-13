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
//!
//! Ports and registers
//!
//! | Address / register | Observation |
//! |---|---|
//! | `$C00004`, VDP R19–R23 | DMA command, length and source |
//! | `$A00000–$A0FFFF` | Z80 RAM and YM2612 selects within the sound aperture |
//! | `$A11100`, `$A11200` | Z80 request/grant and reset |
//! | `$A14000`, `$A14002` | TMSS signature words |
//!
//! Stand-alone Mega Drive rules
//!
//! 1. Bus DMA advances the low 16 bits of the source word address. Crossing
//!    the last word of the page sends the next read back to its start. CRAM
//!    still receives the data (hw-measured, \[1]).
//! 2. A 68000 data cycle (or a VDP DMA source read on the same main bus) to
//!    Z80 RAM or the YM2612 requires BUSREQ, BUSACK and released Z80 RESET
//!    (official protocol, consensus RESET baseline, \[2\]).
//! 3. On export TMSS boards, the cartridge must write the two SEGA signature
//!    words before using the VDP (official software protocol, single-source
//!    die-derived region gating). Boot firmware and warm-reset behavior are
//!    outside this observation (\[3]).
//! 4. VRAM copy requires CD4 as well as CD5. The low command bits do not
//!    choose its destination (official command, hw-measured gate, \[4]).
//!
//! Known unknowns
//!
//! - U-0097 tracks sound bus misuse effects, and U-0005 tracks grant timing.
//! - U-0011 and U-0341 track TMSS lockout and soft-reset retention by revision.
//! - U-0300 tracks whether copy with CD4 clear locks up on a console.
//!
//! References
//!
//! 1. `crates/top-vdp/src/ports.rs` (§DMA), bus DMA source and CRAM behavior.
//! 2. `crates/top-core/src/md/board.rs:356–375`, `crates/top-z80/src/lib.rs:1359–1382`.
//! 3. `crates/top-core/src/md/board.rs:182–196`, `crates/top-core/src/md/board.rs` (§§1, 4).
//! 4. `crates/top-vdp/src/ports.rs` (§Copy), Sega Technical Overview 1.00 p. 45
//!    and the copy-command measurements.
use alloc::vec::Vec;
use top_bus::guest::{
    GuestAccess, GuestCause, GuestCpu, GuestDetail, GuestDiagnostic, GuestDiagnosticKind as Kind,
    GuestLatch,
};
use top_bus::{CycleKind, CycleReq};

use super::{
    MAIN,
    board::BoardState,
    chips::DMA,
    decode::{self, Target},
};

/// The adapter's RV bit: bit 0 of the byte at $A15107 (32X system spec, DREQ control).
const RV_REGISTER: u32 = 0xa1_5107;

#[derive(Default)]
pub(crate) struct GuestWatch {
    latch: GuestLatch,
    standalone: bool,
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
    pub fn enable_standalone(&mut self) {
        self.standalone = true;
    }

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
    pub fn wants(&self, kind: Kind) -> bool {
        self.latch.wants(kind)
    }

    #[inline]
    pub fn wants_md(&self, kind: Kind) -> bool {
        self.standalone && self.wants(kind)
    }

    /// Stage one offending access. Faults that RV=1 explains carry the
    /// write that set it.
    pub fn found(&mut self, kind: Kind, cpu: GuestCpu, access: GuestAccess, address: u32, at: u64) {
        let cause = match kind {
            Kind::X32RvWindowFetch | Kind::X32InterruptWhileRv => self.rv_set,
            _ => None,
        };
        self.stage(GuestDiagnostic {
            kind,
            cpu,
            access,
            address,
            at,
            cause,
            detail: GuestDetail::None,
        });
    }

    fn stage(&mut self, diagnostic: GuestDiagnostic) {
        if self.latch.fire(diagnostic.kind) {
            self.staged.push(diagnostic);
        }
    }

    #[cold]
    pub fn dma_source(&mut self, source: u32, length: u16, at: u64) {
        let words = if length == 0 {
            0x1_0000
        } else {
            u32::from(length)
        };
        let page_word = (source >> 1) & 0xffff;
        if words > 0x1_0000 - page_word {
            self.found(
                Kind::MdDmaSourceWrap,
                GuestCpu::VdpDma,
                GuestAccess::Read,
                source,
                at,
            );
        }
    }

    #[cold]
    pub fn sound_denied(&mut self, req: &CycleReq, reset: bool, at: u64) {
        if !self.wants_md(Kind::MdSoundBusDenied) || !decode::sound_data_port(req.addr) {
            return;
        }
        let Some(access) = data_access(req.kind) else {
            return;
        };
        // The 68000 and the VDP DMA share the main bus and its address map,
        // so a denied sound-aperture cycle belongs to whichever of them
        // issued it (`req.master`); any other master is not a main-bus
        // sound access and stays silent here.
        let cpu = match req.master {
            DMA => GuestCpu::VdpDma,
            MAIN => GuestCpu::M68000,
            _ => return,
        };
        self.stage(GuestDiagnostic {
            kind: Kind::MdSoundBusDenied,
            cpu,
            access,
            address: req.addr & 0xff_ffff,
            at,
            cause: None,
            detail: if reset {
                GuestDetail::SoundResetAsserted
            } else {
                GuestDetail::None
            },
        });
    }

    #[cold]
    pub fn tmss_open(&mut self, board: &BoardState<3>, pc: u32, entry: u64) {
        if !self.wants_md(Kind::MdTmssVdpLocked) || !board.cold_export_vdp_locked() {
            return;
        }
        // With firmware installed, its hand-off stub can select the cartridge
        // while it still executes in work RAM. Require a cartridge instruction
        // in that profile so we can attribute the access to the game.
        if board.config.boot_tmss && (pc & 0xff_ffff) >= 0x40_0000 {
            return;
        }
        let transaction = &board.state.transactions[usize::from(MAIN)];
        let timing = transaction.timing();
        if !transaction.granted(MAIN, transaction.req().seq)
            || timing.end.is_some()
            || timing.grant < entry
        {
            return;
        }
        let req = transaction.req();
        let address = req.addr & 0xff_ffff;
        if !decode::selects_vdp(address)
            || !matches!(
                decode::vdp_port(req, address),
                Target::VdpData | Target::VdpStatus | Target::VdpCounter | Target::VdpDebug
            )
        {
            return;
        }
        let access = match req.kind {
            CycleKind::Fetch => GuestAccess::Fetch,
            kind => {
                let Some(access) = data_access(kind) else {
                    return;
                };
                access
            }
        };
        self.found(
            Kind::MdTmssVdpLocked,
            GuestCpu::M68000,
            access,
            address,
            timing.grant,
        );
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
        if core::mem::take(&mut self.restored) {
            self.discard_from(cut);
        }
    }

    #[cold]
    fn discard_from(&mut self, cut: u64) {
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

fn data_access(kind: CycleKind) -> Option<GuestAccess> {
    match kind {
        CycleKind::Read | CycleKind::RmwRead => Some(GuestAccess::Read),
        CycleKind::Write | CycleKind::RmwWrite => Some(GuestAccess::Write),
        _ => None,
    }
}

#[cfg(test)]
#[path = "guest_tests.rs"]
mod tests;
