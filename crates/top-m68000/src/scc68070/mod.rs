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
//! ## Differences from the MC68000
//!
//! The overlay is empty, so the profile runs as an MC68000 today. The
//! differences P1 to P12 and the order they arrive in are in
//! `docs/research/cdi/m68000-68070-profile.md` §2 and §6.

mod state;
mod tables;

use top_bus::CycleReq;

use crate::engine::{RequestTemplate, ResetPulseAction, reset_pulse_action};
use crate::profile::{Condition, Sealed, Tables};
use crate::{Edge, Entry, ExceptionEntries, NodeEdges, Scalars, Uop};
pub use state::Scc68070Scalars;
use tables::{Act, Cond, DECODE, EDGE_LIST, ENTRIES, EXCEPTIONS, MICRO_OPS, NODE_EDGES};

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

/// The MC68000 action whose body runs. The generator refuses a shared action
/// with other conditions than the MC68000 declares.
#[inline]
fn shared(act: Act) -> crate::Act {
    act.shared().expect("an action of the SCC68070 has a body")
}

#[inline]
fn shared_uop(uop: Uop<Act>) -> Uop {
    Uop {
        kind: uop.kind,
        flags: uop.flags,
        act: shared(uop.act),
    }
}

impl Tables for Scc68070 {
    type Act = Act;
    type Cond = Cond;

    const ADDRESS_MASK: u32 = 0x00ff_ffff;
    const FRAME_BYTES: u32 = 6;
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
        reset_pulse_action(shared(act))
    }
    #[inline]
    fn dispatch(state: &mut Scalars, act: Act, entry: &Entry<Act>, uop: Uop<Act>) -> Cond {
        let entry = Entry {
            id: entry.id,
            continuation: entry.continuation,
            segments: entry.segments,
            execute: entry.execute,
            select: entry.select.map(shared),
            privileged: entry.privileged,
            size: entry.size,
            ea: entry.ea,
            dst: entry.dst,
        };
        let cond = state.dispatch(shared(act), &entry, shared_uop(uop));
        Cond::from_raw(cond.raw()).expect("a shared action returns a shared condition")
    }
    /// Reads the MC68000's tables by position: right while the forms are the
    /// same (see the test below).
    #[inline]
    fn capture_fault(state: &mut Scalars, req: CycleReq, uop: Uop<Act>, odd: bool) {
        state.capture_fault(req, shared_uop(uop), odd);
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

    use super::{
        DECODE, EDGE_LIST, ENTRIES, EXCEPTIONS, MICRO_OPS, NODE_EDGES, Scc68070, Scc68070Scalars,
        shared,
    };
    use crate::{Config, Cpu, M68000, Registers, Scalars};

    /// `capture_fault` and the fault-time rules read the MC68000's tables with
    /// this profile's positions. The change that breaks this test must give the
    /// profile its own.
    #[test]
    fn positions_are_the_mc68000s() {
        assert_eq!(DECODE, crate::DECODE);
        assert_eq!(EXCEPTIONS, crate::EXCEPTIONS);
        assert_eq!(ENTRIES.len(), crate::ENTRIES.len());
        for (own, base) in ENTRIES.iter().zip(&crate::ENTRIES) {
            assert_eq!(
                (own.id, own.segments, own.execute, own.size, own.ea, own.dst),
                (
                    base.id,
                    base.segments,
                    base.execute,
                    base.size,
                    base.ea,
                    base.dst
                )
            );
            assert_eq!(own.privileged, base.privileged, "{}", own.id);
            // The same form is another continuation on another processor.
            assert_ne!(own.continuation, base.continuation, "{}", own.id);
        }
        assert_eq!(MICRO_OPS.len(), crate::MICRO_OPS.len());
        for (own, base) in MICRO_OPS.iter().zip(&crate::MICRO_OPS) {
            assert_eq!(
                (own.kind.raw(), own.flags, shared(own.act).raw()),
                (base.kind.raw(), base.flags, base.act.raw())
            );
        }
        assert_eq!(
            format!("{NODE_EDGES:?}"),
            format!("{:?}", crate::NODE_EDGES)
        );
        assert_eq!(format!("{EDGE_LIST:?}"), format!("{:?}", crate::EDGE_LIST));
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
