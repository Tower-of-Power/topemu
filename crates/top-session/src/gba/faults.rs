// SPDX-License-Identifier: MPL-2.0
//! Bounded host diagnostics from the accepted GBA bus prefix.
//!
//! The initialization bitmap records CPU and DMA writes and reports guest
//! CPU data reads. It covers cold cartridge boots while write history is
//! complete. Debugger slices contribute committed CPU/DMA activity, and
//! debugger memory edits, freezes and state loads invalidate the bitmap.

use alloc::{vec, vec::Vec};
use top_core::gba::GbaExt;
use top_host_api::guest::{
    GbaGuestFact, GbaMemoryWatch, GuestAccess, GuestCpu, GuestDetail, GuestDiagnostic,
    GuestDiagnosticKind as Kind,
};

use super::GbaSession;

const WRAM_BYTES: usize = 0x48000;

pub(super) struct Faults {
    written: Option<Vec<u8>>,
    reported: u128,
    pending: Vec<GuestDiagnostic>,
    poll: Option<Poll>,
    /// RAM accesses that arrived one by one instead of in a batch.
    stepped: u64,
}

struct Poll {
    key: (u32, u32, u16, u16),
    prefetched_match: bool,
    previous_off: Option<(u32, u64)>,
}

impl Faults {
    fn new(cold: bool) -> Self {
        Self {
            written: cold.then(|| vec![0; WRAM_BYTES / 8]),
            reported: 0,
            pending: Vec::new(),
            poll: None,
            stepped: 0,
        }
    }

    /// Each kind is reported once, so a reported kind needs no more evidence.
    pub fn watch(&mut self) -> GbaMemoryWatch<'_> {
        GbaMemoryWatch {
            misaligned_word: !self.has(Kind::GbaMisalignedWord),
            protected_bios: !self.has(Kind::GbaProtectedBiosRead),
            written: self.written.as_deref_mut(),
        }
    }

    const fn has(&self, kind: Kind) -> bool {
        self.reported & (1 << kind as u8) != 0
    }

    pub fn invalidate_wram(&mut self) {
        self.written = None;
    }

    pub fn restored(&mut self) {
        self.invalidate_wram();
        self.pending.clear();
        self.poll = None;
    }

    pub fn observe(&mut self, fact: GbaGuestFact) {
        match fact {
            GbaGuestFact::Diagnostic(diagnostic) => self.report(diagnostic),
            GbaGuestFact::Wram { offset, diagnostic } => {
                self.stepped += 1;
                self.wram(offset, diagnostic);
            }
            GbaGuestFact::TimerPoll {
                diagnostic,
                target,
                control,
                prefetch,
            } => {
                self.poll(diagnostic, target, control, prefetch);
            }
        }
    }

    fn poll(&mut self, diagnostic: GuestDiagnostic, target: u16, control: u16, prefetch: bool) {
        let GuestDetail::Gba {
            pc: Some(pc),
            value,
            ..
        } = diagnostic.detail
        else {
            return;
        };
        let key = (pc, diagnostic.address, target, control);
        if self.poll.as_ref().is_none_or(|poll| poll.key != key) {
            self.poll = Some(Poll {
                key,
                prefetched_match: false,
                previous_off: None,
            });
        }
        let Some(poll) = &mut self.poll else { return };
        let target = u32::from(target);
        if prefetch {
            poll.prefetched_match |= value == target;
            poll.previous_off = None;
        } else if poll
            .previous_off
            .replace((value, diagnostic.at))
            .is_some_and(|(previous, at)| {
                previous < target
                    && target < value
                    && diagnostic.at.saturating_sub(at)
                        <= 64 * top_core::gba::GbaTimebase::MASTER_CYCLE
            })
            && poll.prefetched_match
        {
            self.report(diagnostic);
        }
    }

    fn wram(&mut self, offset: usize, diagnostic: GuestDiagnostic) {
        let Some(written) = &mut self.written else {
            return;
        };
        let GuestDetail::Gba { width, dma, .. } = diagnostic.detail else {
            return;
        };
        for byte in offset..offset + usize::from(width) {
            let Some(bits) = written.get_mut(byte / 8) else {
                return;
            };
            let mask = 1 << (byte & 7);
            if diagnostic.access == GuestAccess::Write {
                *bits |= mask;
            } else if diagnostic.access == GuestAccess::Read && dma.is_none() && *bits & mask == 0 {
                self.report(diagnostic);
                self.written = None;
                return;
            }
        }
    }

    fn report(&mut self, diagnostic: GuestDiagnostic) {
        if !self.has(diagnostic.kind) {
            self.reported |= 1 << diagnostic.kind as u8;
            self.pending.push(diagnostic);
        }
    }

    pub fn drain(&mut self) -> Vec<GuestDiagnostic> {
        core::mem::take(&mut self.pending)
    }
}

impl GbaSession {
    /// RAM accesses that reached the diagnostics through a bus transfer of
    /// their own. Batched accesses are not counted. `None` with diagnostics
    /// off.
    #[must_use]
    pub fn stepped_ram_accesses(&self) -> Option<u64> {
        self.faults.as_ref().map(|faults| faults.stepped)
    }

    /// Enable or disable passive GBA hardware compatibility notices.
    pub fn set_guest_diagnostics(&mut self, enabled: bool) {
        if enabled && self.faults.is_none() {
            let at = self.cut();
            let cold = at.edge() == 0
                && matches!(
                    self.system.gba_identity().content,
                    top_core::gba::GbaContent::Cartridge(_)
                );
            let mut faults = Faults::new(cold);
            if self.missing_save_marker {
                faults.report(GuestDiagnostic {
                    kind: Kind::GbaMissingSaveMarker,
                    cpu: GuestCpu::Arm7Tdmi,
                    access: GuestAccess::Read,
                    address: 0x0800_0000,
                    at: at.edge(),
                    cause: None,
                    detail: GuestDetail::None,
                });
            }
            self.faults = Some(faults);
        } else if !enabled {
            self.faults = None;
        }
    }
}
