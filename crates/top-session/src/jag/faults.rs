// SPDX-License-Identifier: MPL-2.0
//! Bounded guest diagnostics owned by the retained Jaguar debugger timeline.

use alloc::vec::Vec;
use top_core::jag::debug::{CPU, DebugEvent};
use top_host_api::guest::{GuestCpu, GuestDetail, GuestDiagnostic};

const PER_RULE: usize = 4;

#[derive(Default)]
pub(super) struct Faults {
    pub found: Vec<GuestDiagnostic>,
    delivered: usize,
    cpu_pc: Option<u32>,
}

impl Faults {
    pub fn take(&mut self) -> Vec<GuestDiagnostic> {
        let start = core::mem::replace(&mut self.delivered, self.found.len());
        self.found.get(start..).unwrap_or_default().to_vec()
    }

    pub fn clear(&mut self) {
        self.found.clear();
        self.delivered = 0;
    }

    pub fn retain(&mut self, at: u64, event: DebugEvent) {
        match event {
            DebugEvent::Reset => *self = Self::default(),
            DebugEvent::AccessStart(access) if access.master == CPU => {
                self.cpu_pc = access.pc;
            }
            DebugEvent::CpuBoundary { .. } => self.cpu_pc = None,
            DebugEvent::GuestFault(mut fault) => {
                if fault.cpu == GuestCpu::M68000 {
                    fault.detail = GuestDetail::Jag { pc: self.cpu_pc };
                }
                fault.at = at;
                self.report(fault);
            }
            _ => {}
        }
    }

    fn report(&mut self, fault: GuestDiagnostic) {
        for (index, previous) in self
            .found
            .iter()
            .filter(|previous| previous.kind == fault.kind)
            .enumerate()
        {
            if index + 1 == PER_RULE
                || (previous.cpu == fault.cpu && previous.detail == fault.detail)
            {
                return;
            }
        }
        self.found.push(fault);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use top_host_api::guest::{GuestAccess, GuestDiagnosticKind};

    #[test]
    fn reports_are_retained_once_per_pc_and_bounded_per_rule() {
        let mut retained = Faults::default();
        let event = |pc| {
            DebugEvent::GuestFault(GuestDiagnostic {
                kind: GuestDiagnosticKind::JagExternalBranch,
                cpu: GuestCpu::JagGpu,
                access: GuestAccess::Fetch,
                address: pc,
                at: 0,
                cause: None,
                detail: GuestDetail::Jag { pc: Some(pc) },
            })
        };
        for i in 0..8 {
            retained.retain(1, event(i * 2));
            retained.retain(2, event(i * 2));
        }
        assert_eq!(retained.found.len(), PER_RULE);
        assert!(retained.found.iter().all(|finding| finding.at == 1));
        retained.retain(3, DebugEvent::Reset);
        assert!(retained.found.is_empty());
    }
}
