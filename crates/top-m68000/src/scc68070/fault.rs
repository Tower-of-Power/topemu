// SPDX-License-Identifier: MPL-2.0
//! What an SCC68070 bus or address error stacks.
//!
//! The frame is still the MC68000's seven words; the long frame comes later
//! (P2 of the design). The stacked PC is the prefetch position. The MC68000's
//! corrections by instruction and access (`../group0.rs`) were measured on that
//! processor and its pipeline, and nothing says that they hold here.

use top_bus::CycleReq;

use super::Scc68070;
use super::tables::Act;
use crate::profile::Tables;
use crate::{Scalars, Uop, UopFlags};

pub(super) fn capture(state: &mut Scalars, req: CycleReq, uop: Uop<Act>) {
    let s = state;
    let target = uop.flags.contains(UopFlags::ADDR_T);
    s.frame_pc = if s.exception && target {
        u32::from(s.vector) * 4
    } else if target {
        s.target
    } else if uop.flags.contains(UopFlags::ADDR_AU) {
        s.au
    } else {
        s.au.wrapping_sub(2)
    };
    // A fault while an interrupt, or an exception that no instruction asked
    // for, was being entered.
    let not_instruction = s.exception
        && (s.entry == Scc68070::EXCEPTIONS.interrupt || !matches!(s.vector, 5..=7 | 32..=47));
    s.fault_ir = s.ird;
    s.fault_ssw = s.fault_ir & 0xffe0
        | u16::from(!req.kind.is_write()) << 4
        | u16::from(not_instruction) << 3
        | u16::from(req.fc);
}
