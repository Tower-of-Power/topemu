// SPDX-License-Identifier: MPL-2.0
//! Opt-in guest observations from retained Sally and MARIA edges (ADR-0013,
//! ADR-0038). Only transitions with board evidence are reported. Physical
//! RAM coverage requires an uninterrupted capture from cold power. A lock
//! makes writes to the INPTCTRL alias window indistinguishable from TIA writes
//! in general, so only the conventional control-like subset is examined.

use alloc::{collections::BTreeSet, vec::Vec};
use core::any::Any;

use top_core::{
    Time,
    a7800::{
        A7800DebugExt, BoardEvent, GuestBoardEvent, GuestRam, GuestStrobe, MariaCutoff,
        MariaFetchKind, SallyAccessKind, SallyDirection,
    },
    cartridge::a7800::{Conflict, Conflicts},
};
use top_host_api::{
    A7800Page, A7800Probe, DebugError, GuestFaultsView,
    guest::{
        A7800Evidence as Evidence, GuestAccess as Access, GuestCpu as Cpu, GuestDetail,
        GuestDiagnostic, GuestDiagnosticKind as Kind, GuestLatch,
    },
};

use super::collect::Collector as PageCollector;

#[derive(Clone, Copy)]
struct Instruction {
    pc: u16,
    bios: bool,
}

#[derive(Clone, Copy)]
struct Pokey {
    access: GuestDiagnostic,
    crossed_boundary: bool,
}

#[derive(Clone, Copy, Default)]
struct Continuation {
    instruction: Option<Instruction>,
    dli_depth: u32,
    last_dma: Option<u16>,
    pokey: [Option<Pokey>; 2],
}

#[derive(Default)]
pub(super) struct Collector {
    enabled: bool,
    state: Continuation,
    seen: GuestLatch,
    found: Vec<GuestDiagnostic>,
    ram_armed: bool,
    written: BTreeSet<GuestRam>,
    writes: Vec<GuestRam>,
}

pub(super) struct Mark {
    state: Continuation,
    len: usize,
    writes: usize,
}

impl PageCollector for Collector {
    type Mark = Mark;

    fn active(&self) -> bool {
        self.enabled
    }

    fn set_enabled(&mut self, enabled: bool, at: Time) {
        if enabled != self.enabled {
            *self = Self {
                enabled,
                ram_armed: enabled && at.edge == 0,
                ..Self::default()
            };
        }
    }

    fn page(&self) -> Option<&dyn Any> {
        self.enabled.then_some(self as &dyn Any)
    }

    fn clear(&mut self, _: Time) {
        // The coverage and findings span fields. Clear only when the capture
        // ends or the host replaces the timeline.
    }

    fn record(&mut self, event: BoardEvent) {
        if !self.enabled {
            return;
        }
        match event {
            BoardEvent::Guest { at, event } => self.guest_event(at, event),
            BoardEvent::DmaComplete { at, pass } => {
                let address = self.state.last_dma.take();
                let kind = match pass.cutoff {
                    MariaCutoff::Header => Kind::A7800MariaListOverrun,
                    MariaCutoff::Graphics => Kind::A7800MariaObjectTruncated,
                    MariaCutoff::None => return,
                };
                if let Some(address) = address {
                    self.report(diagnostic(
                        kind,
                        Cpu::MariaDma,
                        Access::Read,
                        at,
                        address,
                        None,
                        Evidence::DmaBudget {
                            request_dot: pass.request_dot,
                            charged_dots: pass.charged_dots,
                        },
                    ));
                }
            }
            BoardEvent::MariaDot { at, sample, .. }
                if sample.beam.line == 0 && sample.beam.dot == 0 =>
            {
                self.pokey_boundary(at);
            }
            _ => {}
        }
    }

    fn mark(&self) -> Mark {
        Mark {
            state: self.state,
            len: self.found.len(),
            writes: self.writes.len(),
        }
    }

    fn rewind(&mut self, mark: &Mark) {
        self.state = mark.state;
        for fault in self.found.drain(mark.len..) {
            self.seen.release(fault.kind);
        }
        for byte in self.writes.drain(mark.writes..) {
            self.written.remove(&byte);
        }
    }
}

impl Collector {
    pub(in crate::a7800) fn restart(&mut self, from_power: bool) {
        *self = Self {
            enabled: self.enabled,
            ram_armed: self.enabled && from_power,
            ..Self::default()
        };
    }

    pub(super) fn forget_ram(&mut self) {
        self.ram_armed = false;
        self.written.clear();
        self.writes.clear();
    }

    fn report_again(&mut self) {
        self.seen = GuestLatch::default();
        self.found.clear();
    }

    fn report(&mut self, fault: GuestDiagnostic) {
        if self.seen.fire(fault.kind) {
            self.found.push(fault);
        }
    }

    fn guest_event(&mut self, at: u64, event: GuestBoardEvent) {
        match event {
            GuestBoardEvent::Cpu(strobe) => self.cpu(at, strobe),
            GuestBoardEvent::Dma {
                address,
                value,
                ram,
                mapped_storage,
                kind,
            } => {
                let dll = kind == MariaFetchKind::Dll;
                if !dll {
                    self.state.last_dma = Some(address);
                }
                if (dll || kind == MariaFetchKind::Header) && !mapped_storage {
                    self.report(diagnostic(
                        Kind::A7800MariaFetchUnmapped,
                        Cpu::MariaDma,
                        Access::Read,
                        at,
                        address,
                        None,
                        Evidence::DmaPointer { dll, value },
                    ));
                }
                self.ram_read(
                    ram,
                    diagnostic(
                        Kind::A7800UninitialisedRam,
                        Cpu::MariaDma,
                        Access::Read,
                        at,
                        address,
                        None,
                        Evidence::Ram { value },
                    ),
                );
            }
            GuestBoardEvent::InterruptEntered { nmi } if nmi || self.state.dli_depth != 0 => {
                self.state.dli_depth = self.state.dli_depth.saturating_add(1);
            }
            GuestBoardEvent::InterruptReturned => {
                self.state.dli_depth = self.state.dli_depth.saturating_sub(1);
            }
            GuestBoardEvent::Dli { prior_pending }
                if prior_pending || self.state.dli_depth != 0 =>
            {
                self.report(diagnostic(
                    Kind::A7800DliOverlap,
                    Cpu::Sally,
                    Access::Exception,
                    at,
                    0xfffa,
                    None,
                    Evidence::Dli { prior_pending },
                ));
            }
            GuestBoardEvent::Jam { pc, opcode } => self.report(diagnostic(
                Kind::A7800SallyJam,
                Cpu::Sally,
                Access::Fetch,
                at,
                pc,
                Some(pc),
                Evidence::Jam { opcode },
            )),
            _ => {}
        }
    }

    fn cpu(&mut self, at: u64, strobe: GuestStrobe) {
        let proposal = strobe.proposal;
        let address = proposal.pin_address;
        let value = strobe.value;
        match proposal.kind {
            SallyAccessKind::Opcode => {
                self.state.instruction = Some(Instruction {
                    pc: address,
                    bios: strobe.bios_opcode,
                });
            }
            SallyAccessKind::DiscardedOpcode => self.state.instruction = None,
            _ => {}
        }
        let pc = self.state.instruction.map(|instruction| instruction.pc);
        let access = match proposal.direction {
            SallyDirection::Read if proposal.kind == SallyAccessKind::Opcode => Access::Fetch,
            SallyDirection::Read => Access::Read,
            SallyDirection::Write(_) => Access::Write,
        };
        let observed =
            |kind, evidence| diagnostic(kind, Cpu::Sally, access, at, address, pc, evidence);

        if let Some(byte) = strobe.ram.filter(|_| self.ram_armed) {
            match proposal.direction {
                SallyDirection::Write(_) if self.written.insert(byte) => self.writes.push(byte),
                SallyDirection::Read
                    if !matches!(
                        proposal.kind,
                        SallyAccessKind::DummyRead | SallyAccessKind::DiscardedOpcode
                    ) =>
                {
                    self.ram_read(
                        Some(byte),
                        observed(Kind::A7800UninitialisedRam, Evidence::Ram { value }),
                    );
                }
                _ => {}
            }
        }

        if let Some((old, dma_changed)) = strobe.active_ctrl
            && ((old ^ value) & 3 != 0 || dma_changed)
        {
            self.report(observed(
                Kind::A7800ModeChangeDuringDma,
                Evidence::Ctrl {
                    old,
                    value,
                    dma_changed,
                },
            ));
        }
        if let Some(old) = strobe.locked_inptctrl {
            self.report(observed(
                Kind::A7800LockedInptctrlWrite,
                Evidence::Inptctrl { old, value },
            ));
        }
        if strobe.ntsc_fallback
            && self
                .state
                .instruction
                .is_some_and(|instruction| instruction.bios)
        {
            self.report(observed(
                Kind::A7800BiosFallback,
                Evidence::Fallback { value },
            ));
        }

        let dummy = proposal.kind == SallyAccessKind::DummyWrite;
        if let Some((old, new, indexed)) = strobe.bank
            && (dummy || indexed)
        {
            self.report(observed(
                Kind::A7800DummyBankSwitch,
                Evidence::Bank { old, new, dummy },
            ));
        }
        if let Some((chip, audc)) = strobe.pokey {
            let pending = &mut self.state.pokey[chip];
            if audc.is_none() {
                *pending = None;
            } else if pending.is_none() {
                *pending = audc.map(|audc| Pokey {
                    access: observed(Kind::A7800PokeyHeldInInit, Evidence::Pokey { chip, audc }),
                    crossed_boundary: false,
                });
            }
        }
    }

    fn ram_read(&mut self, ram: Option<GuestRam>, fault: GuestDiagnostic) {
        if self.ram_armed
            && self.seen.wants(fault.kind)
            && ram.is_some_and(|byte| !self.written.contains(&byte))
        {
            self.report(fault);
        }
    }

    fn pokey_boundary(&mut self, at: u64) {
        for chip in 0..self.state.pokey.len() {
            if let Some(pending) = &mut self.state.pokey[chip] {
                if pending.crossed_boundary {
                    let fault = GuestDiagnostic {
                        at,
                        ..pending.access
                    };
                    self.report(fault);
                } else {
                    pending.crossed_boundary = true;
                }
            }
        }
    }
}

fn diagnostic(
    kind: Kind,
    cpu: Cpu,
    access: Access,
    at: u64,
    address: u16,
    pc: Option<u16>,
    evidence: Evidence,
) -> GuestDiagnostic {
    GuestDiagnostic {
        kind,
        cpu,
        access,
        address: u32::from(address),
        at,
        cause: None,
        detail: GuestDetail::A7800 { pc, evidence },
    }
}

fn header_diagnostic(conflicts: Conflicts) -> Option<GuestDiagnostic> {
    let fields = [
        Conflict::Mapper,
        Conflict::Window,
        Conflict::Pokey,
        Conflict::Irq,
        Conflict::Expansion,
        Conflict::Port1,
        Conflict::Port2,
        Conflict::Region,
    ];
    let mask = fields
        .into_iter()
        .enumerate()
        .fold(0, |mask, (bit, field)| {
            mask | (u8::from(conflicts.contains(field)) << bit)
        });
    (mask != 0).then(|| {
        diagnostic(
            Kind::A7800HeaderCatalogueConflict,
            Cpu::Sally,
            Access::Read,
            0,
            0,
            None,
            Evidence::Header { conflicts: mask },
        )
    })
}

fn faults_view(probe: &dyn A7800Probe, conflicts: Conflicts) -> GuestFaultsView {
    let collector = probe
        .page(A7800Page::Guest)
        .and_then(|page| page.downcast_ref::<Collector>());
    let mut found = collector.map_or_else(Vec::new, |collector| collector.found.clone());
    if let Some(header) = header_diagnostic(conflicts) {
        found.insert(0, header);
    }
    GuestFaultsView {
        found,
        ram_armed: collector.is_some_and(|capture| capture.ram_armed),
    }
}

impl super::A7800Session {
    /// Static evidence from the resolver, independent of the captured interval.
    ///
    /// # Errors
    /// Refuses debug access under an integrity claim.
    pub fn a7800_debug_loader_conflicts(&self) -> Result<Conflicts, DebugError> {
        self.admit_debug()?;
        Ok(self.cartridge_conflicts)
    }

    /// Sally JAM and the current controller and switch levels.
    ///
    /// # Errors
    /// Refuses debug access under an integrity claim.
    pub fn a7800_debug_pins(&self) -> Result<(bool, top_core::a7800::InputPins), DebugError> {
        self.admit_debug()?;
        Ok((self.system.a7800_jammed(), self.system.a7800_input_pins()))
    }

    /// Collect passive guest findings at the current retained cut.
    ///
    /// # Errors
    /// Refuses debug access under an integrity claim.
    pub fn a7800_guest_faults(&self) -> Result<GuestFaultsView, DebugError> {
        self.admit_debug()?;
        Ok(faults_view(self, self.cartridge_conflicts))
    }

    /// Permit dynamic observations to report again without invalidating RAM coverage.
    ///
    /// # Errors
    /// Refuses debug access under an integrity claim.
    pub fn clear_a7800_guest_faults(&mut self) -> Result<(), DebugError> {
        self.admit_debug()?;
        if let Some(debugger) = &mut self.debugger {
            debugger.observer.collectors.guest.report_again();
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests;
