// SPDX-License-Identifier: MPL-2.0
//! Passive guest-fault detectors of the Atari XEGS (#1842).
//!
//! The user starts them, and they read SALLY probes only. Each rule keeps its
//! first occurrence and counts the rest. A load, a rewind or a power cycle
//! starts the list again.
//!
//! # Rules
//!
//! - **Write under the OS ROM.** SALLY writes at `$5000–$57FF`, `$C000–$CFFF`
//!   or `$D800–$FFFF` while PORTB maps the OS ROM or its self-test window
//!   there. The ROM ignores the write and the DRAM below does not take it
//!   either (`top_a8::mmu`). Code that runs from the OS ROM is left out,
//!   because an OS may probe memory this way on purpose. The cartridge windows
//!   and the BASIC and game ROM area at `$A000` are left out as well: some
//!   cartridges decode writes in their window (`top_cart::a8`), and a probe
//!   does not say which device a rejected write found there.
//! - **JAM.** SALLY starts one of the twelve `JAM` opcodes and halts until a
//!   reset.

use alloc::vec::Vec;

use top_core::{CycleKind, ProbeEvent, a8::debug::OS, a5200::debug_bus::Context};
use top_host_api::{A8FaultKind as Kind, A8FaultsView, A8Finding, DebugError, Time};
use top_probe::mos6502::{self, Flow};

use super::A8Session;

/// The findings so far. It lives in the observer, so a discarded cut takes its
/// findings back.
#[derive(Clone, Copy, Default)]
pub(super) struct Faults {
    found: [Option<A8Finding>; 2],
    pc: Option<u16>,
    /// The instruction runs from the OS ROM.
    in_os: bool,
}

/// Addresses that hold either DRAM or the OS ROM, and nothing else.
const fn under_os(address: u16) -> bool {
    matches!(address, 0x5000..=0x57ff | 0xc000..=0xcfff | 0xd800..=0xffff)
}

impl Faults {
    pub(super) fn probe<P: Fn(u16) -> u8>(&mut self, event: &ProbeEvent, ctx: &Context<P>) {
        match *event {
            ProbeEvent::Insn { pc, at, .. } => {
                let Ok(pc) = u16::try_from(pc) else {
                    return;
                };
                self.pc = Some(pc);
                self.in_os = ctx.backing.is_some_and(|backing| backing.space == OS);
                let opcode = (ctx.peek)(pc);
                if mos6502::flow(opcode) == Flow::Jam {
                    self.record(Kind::Jam, at, pc, opcode);
                }
            }
            // The stack writes of an interrupt sequence belong to no instruction.
            ProbeEvent::HandlerEntry { .. } => self.forget_instruction(),
            ProbeEvent::After {
                addr,
                kind: CycleKind::Write,
                data,
                at,
                ..
            } => {
                if let (Ok(address), Ok(value)) = (u16::try_from(addr), u8::try_from(data))
                    && under_os(address)
                    // Only DRAM that takes the write has a backing here.
                    && ctx.backing.is_none()
                    && !self.in_os
                {
                    self.record(Kind::OsRomWrite, at, address, value);
                }
            }
            _ => {}
        }
    }

    /// A poked register file belongs to no instruction seen so far.
    pub(super) const fn forget_instruction(&mut self) {
        self.pc = None;
        self.in_os = false;
    }

    fn record(&mut self, kind: Kind, at: u64, address: u16, value: u8) {
        let at = Time::md(at);
        let slot = &mut self.found[match kind {
            Kind::OsRomWrite => 0,
            Kind::Jam => 1,
        }];
        if let Some(found) = slot {
            found.count += 1;
            found.last = at;
        } else {
            *slot = Some(A8Finding {
                kind,
                first: at,
                last: at,
                count: 1,
                pc: self.pc,
                address,
                value,
            });
        }
    }

    fn view(&self) -> A8FaultsView {
        A8FaultsView {
            found: self.found.iter().flatten().copied().collect::<Vec<_>>(),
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
        faults.found = [None; 2];
        Ok(())
    }
}
