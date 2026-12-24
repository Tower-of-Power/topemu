// SPDX-License-Identifier: MPL-2.0
//! Processor profiles: what [`Cpu`](crate::Cpu) reads from the processor it
//! is instantiated for. See "Profiles" in the crate header.
//!
//! The accessors are constants and inlined reads of the generated statics, and
//! the few steps that differ between processors are inlined calls, so an
//! instantiation compiles to the code of an engine written for that processor.
//! `Sealed` closes the trait: no other crate can name it, and a profile needs
//! tables generated here.

use top_bus::CycleReq;

use crate::engine::{REQUESTS, RequestTemplate, ResetPulseAction, reset_pulse_action};
use crate::{
    Act, Cond, DECODE, EDGE_LIST, ENTRIES, EXCEPTIONS, Edge, Entry, ExceptionEntries, MICRO_OPS,
    NODE_EDGES, NodeEdges, Scalars, Uop,
};

/// The id a saved continuation holds for a generated condition.
pub trait Condition: Copy + 'static {
    fn raw(self) -> u8;
    fn from_raw(raw: u8) -> Option<Self>;
}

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

mod sealed {
    pub trait Sealed {}
}
pub(crate) use sealed::Sealed;
impl Sealed for Mc68000 {}

/// One processor of the family.
pub trait Profile: Tables {}
impl<P: Tables> Profile for P {}

/// The hidden half of [`Profile`]. The indexed reads take positions of the
/// profile's own tables, which only its engine and a validated savestate make.
/// They return references: a row returned by value is packed and unpacked in
/// every bus cycle, for the one field that is read.
pub trait Tables: Sealed + Sized + 'static {
    type Act: Copy + 'static;
    type Cond: Condition;

    /// Address bits a bus request and a debugger PC carry.
    const ADDRESS_MASK: u32;
    /// Bytes of the exception frame, and of the bus and address error frame.
    const FRAME_BYTES: u32;
    const GROUP0_FRAME_BYTES: u32;
    const EXCEPTIONS: ExceptionEntries;
    /// Some idles take no time.
    const UNTIMED_IDLES: bool;

    fn decode(opcode: u16) -> u16;
    fn entry(index: u16) -> &'static Entry<Self::Act>;
    fn find_entry(index: u16) -> Option<&'static Entry<Self::Act>>;
    fn uop(pc: u16) -> &'static Uop<Self::Act>;
    fn find_uop(pc: u16) -> Option<&'static Uop<Self::Act>>;
    fn node(pc: u16) -> &'static NodeEdges;
    fn edges() -> &'static [Edge<Self::Cond>];
    fn request(pc: u16) -> Option<&'static Option<RequestTemplate>>;
    /// Nominal clocks of a phase without a bus transaction, and of an access
    /// refused for its odd address. 0 only if `UNTIMED_IDLES` says so.
    fn clocks(pc: u16, uop: Uop<Self::Act>) -> u16;
    /// Clocks the micro-program adds to a bus cycle (`CycleReq::extra_clocks`).
    fn extra_clocks(pc: u16) -> u16;
    fn reset_pulse(act: Self::Act) -> Option<ResetPulseAction>;
    fn dispatch(
        state: &mut Scalars,
        act: Self::Act,
        entry: &Entry<Self::Act>,
        uop: Uop<Self::Act>,
    ) -> Self::Cond;
    /// `data` is what the bus returned with a bus error (`Cycle::data`), and 0
    /// for an odd address.
    fn capture_fault(state: &mut Scalars, req: CycleReq, uop: Uop<Self::Act>, odd: bool, data: u32);
}

/// Motorola MC68000 and MC68HC000.
#[derive(Clone, Copy, Debug)]
pub struct Mc68000;

impl Tables for Mc68000 {
    type Act = Act;
    type Cond = Cond;

    const ADDRESS_MASK: u32 = 0x00ff_ffff;
    const FRAME_BYTES: u32 = 6;
    const GROUP0_FRAME_BYTES: u32 = 14;
    const EXCEPTIONS: ExceptionEntries = EXCEPTIONS;
    const UNTIMED_IDLES: bool = false;

    #[inline]
    fn decode(opcode: u16) -> u16 {
        DECODE[usize::from(opcode)]
    }
    #[inline]
    fn entry(index: u16) -> &'static Entry {
        &ENTRIES[usize::from(index)]
    }
    #[inline]
    fn find_entry(index: u16) -> Option<&'static Entry> {
        ENTRIES.get(usize::from(index))
    }
    #[inline]
    fn uop(pc: u16) -> &'static Uop {
        &MICRO_OPS[usize::from(pc)]
    }
    #[inline]
    fn find_uop(pc: u16) -> Option<&'static Uop> {
        MICRO_OPS.get(usize::from(pc))
    }
    #[inline]
    fn node(pc: u16) -> &'static NodeEdges {
        &NODE_EDGES[usize::from(pc)]
    }
    #[inline]
    fn edges() -> &'static [Edge] {
        &EDGE_LIST
    }
    #[inline]
    fn request(pc: u16) -> Option<&'static Option<RequestTemplate>> {
        REQUESTS.get(usize::from(pc))
    }
    #[inline]
    fn clocks(_pc: u16, uop: Uop) -> u16 {
        uop.kind.clocks()
    }
    #[inline]
    fn extra_clocks(_pc: u16) -> u16 {
        0
    }
    #[inline]
    fn reset_pulse(act: Act) -> Option<ResetPulseAction> {
        reset_pulse_action(act)
    }
    #[inline]
    fn dispatch(state: &mut Scalars, act: Act, entry: &Entry, uop: Uop) -> Cond {
        state.dispatch(act, entry, uop)
    }
    #[inline]
    fn capture_fault(state: &mut Scalars, req: CycleReq, uop: Uop, odd: bool, _data: u32) {
        state.capture_fault(req, uop, odd);
    }
}

// The names every MC68000 machine uses stay the MC68000's own types.
const _: fn(crate::M68000) -> crate::Cpu<Mc68000> = |cpu| cpu;
const _: fn(Entry) -> Entry<Act> = |entry| entry;
const _: &[Entry<Act>; 1407] = &ENTRIES;
const _: () = assert!(core::mem::size_of::<Uop<<Mc68000 as Tables>::Act>>() == 4);
const _: () = assert!(core::mem::size_of::<Mc68000>() == 0);
