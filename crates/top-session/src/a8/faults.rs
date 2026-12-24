// SPDX-License-Identifier: MPL-2.0
//! Opt-in guest-fault diagnostics for the Atari XEGS.
//!
//! 1. A completed write to selected OS, self-test, BASIC or game ROM
//!    drives the bus and leaves the RAM below intact. OS code can probe
//!    shadowed memory on purpose, so a fetch from the OS ROM suppresses
//!    that instruction's ROM-write warning. ROM-write checks start at the
//!    next opcode fetch when tracking begins mid-instruction.
//! 2. A write to the cartridge control aperture ($D500–$D5FF) with
//!    the slot empty has no receiver. With a cartridge fitted, its
//!    control and mapped-window writes can strobe a mapper. When
//!    neither the cartridge nor firmware claims a ROM aperture, the
//!    underlying RAM accepts the write. PORTB writes are ordinary
//!    PIA accesses and can switch the mapping for subsequent transfers.
//! 3. SALLY halts on a completed JAM opcode fetch. Instruction previews
//!    and discarded opcode reads do not trigger this rule.
//!
//! Findings belong to the observer's timeline. A discarded execution
//! pass rolls them back, and a load or power cycle clears their history.
//!
//! ## References
//!
//! - crates/top-machine-a8/src/lib.rs:35 (CCTL), :38 (PORTB), :54 (mapping priority).
//! - crates/top-a8/src/board.rs:4 (strobe and pin publication).
//! - crates/top-probe/src/mos6502.rs (shared SALLY opcode classification).

use top_core::{
    ProbeEvent,
    a8::debug::OS,
    a5200::debug_bus::{Context, IgnoredWrite},
};
use top_host_api::{A8FaultKind as Kind, A8FaultsView, A8Finding, AccessKind, DebugError, Time};
use top_probe::mos6502::{self, Flow};

use super::A8Session;
use crate::a5200::rules::Sample;

#[derive(Clone, Copy, Default)]
pub(super) struct Faults {
    found: [Option<A8Finding>; 3],
    instruction: Option<(u16, bool)>,
}

impl Faults {
    pub(super) fn probe(
        &mut self,
        event: &ProbeEvent,
        ctx: &Context<impl Fn(u16) -> u8>,
        sample: &Sample,
    ) {
        if matches!(event, ProbeEvent::HandlerEntry { .. }) || sample.retired {
            self.forget_instruction();
        }
        let (Some(address), Some(value)) = (sample.address, sample.value) else {
            return;
        };
        let kind = match (sample.access, ctx.ignored_write) {
            (Some(AccessKind::Execute), _) => {
                self.instruction = Some((address, ctx.backing.is_some_and(|b| b.space == OS)));
                if mos6502::flow(value) != Flow::Jam {
                    return;
                }
                Kind::Jam
            }
            (Some(AccessKind::Write), Some(IgnoredWrite::ReadOnly))
                if self.instruction.is_some_and(|(_, in_os)| !in_os) =>
            {
                Kind::FirmwareRomWrite
            }
            (Some(AccessKind::Write), Some(IgnoredWrite::EmptyCartridgeSlot)) => {
                Kind::EmptyCartridgeWrite
            }
            _ => return,
        };
        self.record(kind, Time::md(sample.at), address, value);
    }

    pub(super) const fn forget_instruction(&mut self) {
        self.instruction = None;
    }

    fn record(&mut self, kind: Kind, at: Time, address: u16, value: u8) {
        let slot = &mut self.found[match kind {
            Kind::FirmwareRomWrite => 0,
            Kind::EmptyCartridgeWrite => 1,
            Kind::Jam => 2,
        }];
        if let Some(found) = slot {
            found.count = found.count.saturating_add(1);
            found.last = at;
        } else {
            *slot = Some(A8Finding {
                kind,
                first: at,
                last: at,
                count: 1,
                pc: self.instruction.map(|(pc, _)| pc),
                address,
                value,
            });
        }
    }

    fn view(&self) -> A8FaultsView {
        A8FaultsView {
            found: self.found.iter().flatten().copied().collect(),
        }
    }
}

impl A8Session {
    fn faults(&self) -> Option<&Faults> {
        self.staging.inspect.as_ref()?.obs.faults.as_ref()
    }

    pub(super) fn tracks_faults(&self) -> bool {
        self.faults().is_some()
    }

    pub(super) fn set_fault_tracking(&mut self, enabled: bool) -> Result<(), DebugError> {
        self.admit_debug()?;
        if enabled != self.tracks_faults() {
            self.debugger().obs.faults = enabled.then(Faults::default);
        }
        self.detach_idle_observer();
        Ok(())
    }

    pub(super) fn fault_view(&self) -> Result<A8FaultsView, DebugError> {
        self.admit_debug()?;
        self.faults()
            .map(Faults::view)
            .ok_or(DebugError::Unavailable)
    }

    pub(super) fn clear_fault_view(&mut self) -> Result<(), DebugError> {
        self.admit_debug()?;
        let faults = self
            .staging
            .inspect
            .as_mut()
            .and_then(|inspect| inspect.obs.faults.as_mut())
            .ok_or(DebugError::Unavailable)?;
        faults.found.fill(None);
        Ok(())
    }
}
