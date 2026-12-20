// SPDX-License-Identifier: MPL-2.0
//! NES board adapter for the native APU and shared DMA arbiter.

use top_apu::{DmcDmaAction, NesApuRevision};

use super::{
    dma::{DmaArbiter, DmcRequestKind},
    profile::NesConsoleProfile,
};

// Retain the Core1 name used by the split-register DMA interface and fixtures.
pub use top_apu::NesApu as ApuFrameState;

pub(super) const fn revision(profile: NesConsoleProfile) -> NesApuRevision {
    match profile {
        NesConsoleProfile::Nes001
        | NesConsoleProfile::Nes101
        | NesConsoleProfile::FamicomRf
        | NesConsoleProfile::AvFamicom => NesApuRevision::Rp2a03G,
        NesConsoleProfile::PalNes => NesApuRevision::Rp2a07,
        NesConsoleProfile::Dendy => NesApuRevision::Ua6527p,
    }
}

pub(super) fn clock(apu: &mut ApuFrameState, dma: &mut DmaArbiter, is_put: bool) {
    match apu.clock(is_put) {
        Some(DmcDmaAction::Start(_)) => {
            // The APU already waited for a load's GET deadline, and decides
            // whether the buffer is empty then. Enqueue an immediate request.
            dma.request_dmc(DmcRequestKind::Reload, apu.read_address(), !is_put);
        }
        Some(DmcDmaAction::Abort) => dma.abort_dmc(),
        None => {}
    }
}
