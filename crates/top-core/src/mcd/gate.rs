// SPDX-License-Identifier: MPL-2.0
//! Assembly side of the gate array. The device and its hardware spec are in
//! `crates/top-mcd/src/gate.rs`; this module keeps what needs the machine:
//! host diagnostics and the `LaserActive` PAC tap on the Sub register window.
use top_bus::CycleReq;
pub use top_mcd::gate::Unknown;
pub(super) use top_mcd::gate::{Gate, Port, merge};

pub(super) fn note_control(gate: &Gate, diagnostics: &mut crate::diagnostics::Ring) {
    diagnostics.changed(
        crate::diagnostics::Signal::SubCpu,
        crate::DiagnosticEvent::SubCpu {
            reset: !gate.released,
            busreq: gate.requested,
            granted: gate.granted,
        },
    );
}

pub(super) fn note_word_ram(gate: &Gate, diagnostics: &mut crate::diagnostics::Ring) {
    diagnostics.changed(
        crate::diagnostics::Signal::WordRam,
        crate::DiagnosticEvent::WordRam {
            mode: gate.word.status(Port::Sub),
        },
    );
}

#[allow(clippy::inline_always)] // Keep the ordinary Sub register path free of a PAC call.
#[inline(always)]
pub(super) fn register_sub<const PAC: bool>(
    gate: &mut Gate,
    offset: u32,
    req: &CycleReq,
    edge: u64,
    pac: &mut Option<crate::mld::Bridge>,
) -> Result<u16, Unknown> {
    if PAC
        && offset == 2
        && req.kind.is_write()
        && gate.word.sub_bank_select() != (req.data & 1 != 0)
    {
        pac.as_mut().unwrap().word_switch = false;
    }
    gate.register(Port::Sub, offset, req, edge)
}
