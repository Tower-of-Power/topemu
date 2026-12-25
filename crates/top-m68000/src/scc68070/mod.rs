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
//! in yet.
//!
//! 1. **Short frame** (P1). Every exception but bus and address error stacks
//!    four words: SR, PC high, PC low, then format 0 with the vector number in
//!    bits 9 to 2. The format word is written last, after an interrupt's
//!    acknowledge cycle. That order is a choice ([U-4601]).
//! 2. **Long frame** (P2). A bus or address error stacks 17 words, laid out in
//!    `fault.rs`.
//! 3. **`CLR`** (P8) to memory writes and does not read first.
//! 4. **`RESET`** (P10) takes 154 clocks, with the pin edges 146 apart.
//! 5. **Addresses** (P11) have 32 bits on the bus and in the debugger. The
//!    family's bus decodes the on-chip ones and cuts the rest to 24.
//! 6. **`RTE`** (P3) reads the format word first. Format 0 pops the four words.
//!    Format `F` then reads the special status word. With `RR` set it pops the
//!    17 words and goes on at the stacked PC. Any other format raises vector 14
//!    and leaves the frame on the stack; the stacked PC is the address of `RTE`.
//!    Both details of the error are choices.
//!
//!    With `RR` clear the chip runs the refused cycle again and finishes the
//!    instruction. That is **not in yet** (P4): it raises vector 14 like an
//!    unknown format ([U-4600]). The special status word is then still on the
//!    stack at `0x10` from the new stack pointer, and
//!    `Bus::stack_boundary` reports the exception.
//! 7. **Times** (P6, P7). Every instruction and exception has the total of the
//!    manual's Tables 11 to 23, which `docs/specs/cdi/scc68070-clocks.tsv`
//!    transcribes. Multiply and divide are constant, and `DIVS` always takes
//!    its printed maximum ([U-4603]). See below for where the clocks fall.
//!
//! # Times
//!
//! The manual prints totals and no order, so the place of every internal clock
//! is a choice ([U-4601]). `tools/tablegen/src/clocks.rs` makes it, and
//! `CLOCKS` in `tables.rs` holds the result:
//!
//! - A bus cycle has 4 clocks. Waits come from the family's bus.
//! - The address clocks of an operand (3 for `-(An)` and `d16(An)`, 6 for an
//!   index) go to the idle before its access, or else into the access.
//! - The idles of the MC68000 keep 2 clocks each while the total allows it. The
//!   rest goes to the last idle, or else into the last prefetch. Clocks in a
//!   bus cycle reach the bus as `CycleReq::extra_clocks`.
//! - A shift step has 3 clocks. A register moved by `MOVEM` has 7 or 11,
//!   its bus cycles included.
//!
//! Not printed, and also choices:
//!
//! - Lines A and F take the time of an illegal instruction. A format error takes
//!   that time after its reads of the refused frame.
//! - A bus error takes the time of an address error ([U-4603]).
//! - The 43 clocks of reset end at the first fetch, so the two prefetches come
//!   on top.
//! - `NBCD` to memory adds the operand time in full. The manual marks it in a
//!   way that would leave less time than the bus cycles need ([U-4603]).
//!
//! **Longer than printed.** The manual prints one instruction fetch fewer than
//! the MC68000 makes after a change of flow. These two paths run for as long as
//! their bus cycles, and the generator refuses any other
//! (`scc68070.long.txt`):
//!
//! | Path | Printed | Taken | Table |
//! |---|---|---|---|
//! | `JMP (An)` | 7 | 8 | 20 |
//! | `RTS` | 15 | 16 | 22 |
//!
//! [U-4600]: ../../../../docs/unknowns/U-4600-cdi-scc68070-long-frame-internals.md
//! [U-4601]: ../../../../docs/unknowns/U-4601-cdi-scc68070-bus-cycle-placement.md
//! [U-4603]: ../../../../docs/unknowns/U-4603-cdi-scc68070-timing-table-gaps.md

mod actions;
mod fault;
mod state;
mod tables;

use top_bus::CycleReq;

use crate::engine::{RequestTemplate, ResetPulseAction, reset_pulse_action};
use crate::profile::{Condition, Sealed, Tables};
use crate::{Edge, Entry, ExceptionEntries, NodeEdges, Scalars, Uop};
pub use state::Scc68070Scalars;
use tables::{
    Act, Body, CLOCKS, Cond, DECODE, EDGE_LIST, ENTRIES, EXCEPTIONS, MICRO_OPS, NODE_EDGES,
};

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
    const GROUP0_FRAME_BYTES: u32 = 34;
    const EXCEPTIONS: ExceptionEntries = EXCEPTIONS;
    const UNTIMED_IDLES: bool = true;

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
    fn clocks(pc: u16, uop: Uop<Act>) -> u16 {
        let clocks = u16::from(CLOCKS[usize::from(pc)]);
        // The table has the length of an idle. The rest have it on top.
        if uop.kind.is_idle() {
            clocks
        } else {
            clocks + uop.kind.clocks()
        }
    }
    #[inline]
    fn extra_clocks(pc: u16) -> u16 {
        u16::from(CLOCKS[usize::from(pc)])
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
    fn capture_fault(state: &mut Scalars, req: CycleReq, uop: Uop<Act>, _odd: bool, data: u32) {
        fault::capture(state, req, uop, data);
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
