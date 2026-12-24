// SPDX-License-Identifier: MPL-2.0
//! # Philips SCC68070 profile
//!
//! The processor half of the SCC68070 as a second [`Profile`](crate::Profile)
//! of this crate's engine. The on-chip devices (interrupt inputs, timers,
//! serial ports, DMA and MMU) are in `top-scc68070`, and the family's bus code
//! joins the two (ADR-0054).
//!
//! `tables.rs` is generated from the MC68000 description with the overlay
//! `scc68070.json`. The profile has its own actions and conditions; an action
//! it shares runs the MC68000 body. `state.rs` holds its saved state.
//!
//! # Differences from the MC68000
//!
//! From the Philips *SCC68070 Product specification*, April 1993, by way of
//! `docs/research/cdi/scc68070.md`. The numbers P1 to P12 are the design's
//! (`docs/research/cdi/m68000-68070-profile.md` §2); those not listed are not
//! in yet, and the times are still the MC68000's (P6, P7).
//!
//! 1. **Short frame** (P1). Every exception but bus and address error stacks
//!    four words: SR, PC high, PC low, then format 0 with the vector number in
//!    bits 9 to 2. The format word is written last, after an interrupt's
//!    acknowledge cycle. That order is a choice ([U-4601]).
//! 2. **`RTE`** (P3) reads the format word first. Format 0 pops the four words.
//!    Any other raises vector 14 and leaves the frame on the stack; the stacked
//!    PC is the address of `RTE`. Both details of the error are choices. Format
//!    `F` raises it too until the long frame exists (P2).
//! 3. **`CLR`** (P8) to memory writes and does not read first.
//! 4. **`RESET`** (P10) takes 154 clocks, with the pin edges 146 apart.
//! 5. **Addresses** (P11) have 32 bits on the bus and in the debugger. The
//!    family's bus decodes the on-chip ones and cuts the rest to 24.
//! 6. **Bus and address errors** still stack the MC68000's seven words, with
//!    the prefetch position as the PC (`fault.rs`).
//!
//! [U-4601]: ../../../../docs/unknowns/U-4601-cdi-scc68070-bus-cycle-placement.md

mod actions;
mod fault;
mod state;
mod tables;

use top_bus::CycleReq;

use crate::engine::{RequestTemplate, ResetPulseAction, reset_pulse_action};
use crate::profile::{Condition, Sealed, Tables};
use crate::{Edge, Entry, ExceptionEntries, NodeEdges, Scalars, Uop};
pub use state::Scc68070Scalars;
use tables::{Act, Body, Cond, DECODE, EDGE_LIST, ENTRIES, EXCEPTIONS, MICRO_OPS, NODE_EDGES};

/// Philips SCC68070.
#[derive(Clone, Copy, Debug)]
pub struct Scc68070;

impl Sealed for Scc68070 {}

impl Condition for Cond {
    #[inline]
    fn raw(self) -> u8 {
        Self::raw(self)
    }
    #[inline]
    fn from_raw(raw: u8) -> Option<Self> {
        Self::from_raw(raw)
    }
}

static REQUESTS: [Option<RequestTemplate>; MICRO_OPS.len()] = {
    let mut list = [None; MICRO_OPS.len()];
    let mut i = 0;
    while i < list.len() {
        list[i] = RequestTemplate::new(MICRO_OPS[i]);
        i += 1;
    }
    list
};

impl Tables for Scc68070 {
    type Act = Act;
    type Cond = Cond;

    const ADDRESS_MASK: u32 = u32::MAX;
    const FRAME_BYTES: u32 = 8;
    const GROUP0_FRAME_BYTES: u32 = 14;
    const EXCEPTIONS: ExceptionEntries = EXCEPTIONS;

    #[inline]
    fn decode(opcode: u16) -> u16 {
        DECODE[usize::from(opcode)]
    }
    #[inline]
    fn entry(index: u16) -> &'static Entry<Act> {
        &ENTRIES[usize::from(index)]
    }
    #[inline]
    fn find_entry(index: u16) -> Option<&'static Entry<Act>> {
        ENTRIES.get(usize::from(index))
    }
    #[inline]
    fn uop(pc: u16) -> &'static Uop<Act> {
        &MICRO_OPS[usize::from(pc)]
    }
    #[inline]
    fn find_uop(pc: u16) -> Option<&'static Uop<Act>> {
        MICRO_OPS.get(usize::from(pc))
    }
    #[inline]
    fn node(pc: u16) -> &'static NodeEdges {
        &NODE_EDGES[usize::from(pc)]
    }
    #[inline]
    fn edges() -> &'static [Edge<Cond>] {
        &EDGE_LIST
    }
    #[inline]
    fn request(pc: u16) -> Option<&'static Option<RequestTemplate>> {
        REQUESTS.get(usize::from(pc))
    }
    #[inline]
    fn clocks(uop: Uop<Act>) -> u16 {
        uop.kind.clocks()
    }
    #[inline]
    fn reset_pulse(act: Act) -> Option<ResetPulseAction> {
        match act.body() {
            Body::Shared(act) => reset_pulse_action(act),
            Body::Own(_) => None,
        }
    }
    #[inline]
    fn dispatch(state: &mut Scalars, act: Act, entry: &Entry<Act>, uop: Uop<Act>) -> Cond {
        let entry = Entry {
            id: entry.id,
            continuation: entry.continuation,
            segments: entry.segments,
            execute: entry.execute,
            // Only the engine reads the selector, from the profile's own entry.
            select: None,
            privileged: entry.privileged,
            size: entry.size,
            ea: entry.ea,
            dst: entry.dst,
        };
        match act.body() {
            Body::Shared(act) => {
                let uop = Uop {
                    kind: uop.kind,
                    flags: uop.flags,
                    act,
                };
                let cond = state.dispatch(act, &entry, uop);
                Cond::from_raw(cond.raw()).expect("a shared action returns a shared condition")
            }
            Body::Own(act) => state.dispatch_own(act, &entry, uop.kind),
        }
    }
    fn capture_fault(state: &mut Scalars, req: CycleReq, uop: Uop<Act>, _odd: bool) {
        fault::capture(state, req, uop);
    }
}

const _: () = assert!(core::mem::size_of::<Uop<Act>>() == 4);
const _: () = assert!(core::mem::size_of::<Scc68070>() == 0);

#[cfg(test)]
mod tests {
    extern crate std;
    use core::num::NonZeroU64;
    use std::format;

    use top_state::{Stateful, file::CpuImage};
    use top_time::{ClockDef, DomainId, Ratio};

    use super::{DECODE, ENTRIES, EXCEPTIONS, Scc68070, Scc68070Scalars};
    use crate::{Config, Cpu, M68000, Registers, Scalars};

    /// The overlay replaces cycle sequences only: every opcode keeps its form
    /// and operands, under another continuation.
    #[test]
    fn decoding_is_the_mc68000s() {
        assert_eq!(DECODE, crate::DECODE);
        assert_eq!(EXCEPTIONS, crate::EXCEPTIONS);
        assert_eq!(ENTRIES.len(), crate::ENTRIES.len());
        for (own, base) in ENTRIES.iter().zip(&crate::ENTRIES) {
            assert_eq!(
                (own.id, own.size, own.ea, own.dst),
                (base.id, base.size, base.ea, base.dst)
            );
            assert_eq!(own.privileged, base.privileged, "{}", own.id);
            assert_ne!(own.continuation, base.continuation, "{}", own.id);
        }
    }

    #[test]
    fn the_layout_is_registered() {
        let lock = include_str!("../../../../schemas/shared.lock");
        let digest = top_state::file::layout::<CpuImage<Scc68070Scalars>>();
        let row = format!("53433730 {} {digest:016x}", Cpu::<Scc68070>::VERSION);
        assert!(lock.lines().any(|line| line == row), "{row}");
    }

    #[test]
    fn saved_and_live_state_convert_both_ways() {
        let cfg = Config {
            master: 0,
            clock: ClockDef {
                domain: DomainId::Md,
                period: NonZeroU64::MIN,
                phase: 0,
                cost: Ratio::IDENTITY,
            },
        };
        let regs = Registers {
            d: [1, 2, 3, 4, 5, 6, 7, 8],
            a: [9, 10, 11, 12, 13, 14, 15],
            usp: 0x4000,
            ssp: 0x8000,
            sr: 0x2704,
            au: 0x1004,
            ird: 0x4e71,
            irc: 0x4e72,
        };
        let live = M68000::scalar_seed(regs, 6);
        let saved = Scc68070Scalars::from(live);
        assert!(Scalars::from(saved) == live);
        let cpu = Cpu::<Scc68070>::power_on(cfg, regs, 6);
        let mut out = saved;
        cpu.save_scalars(&mut out);
        assert!(out != saved);
        assert!(Cpu::<Scc68070>::validate(&out, &cfg).is_ok());
        let mut second = Cpu::<Scc68070>::from_registers(cfg, regs, 6);
        second.load_scalars(&out);
        let mut again = saved;
        second.save_scalars(&mut again);
        assert!(again == out);
    }
}
