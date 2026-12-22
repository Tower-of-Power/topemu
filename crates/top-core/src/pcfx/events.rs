// SPDX-License-Identifier: MPL-2.0
//! Beam coordinates and event publication at retained PC-FX board edges.

use top_bus::{
    Observer, Size,
    pcfx_events::{PcfxBeam, PcfxDma, PcfxEvent, PcfxEventKind},
};
use top_huc6270::BusOwner;
use top_huc6272::{DmaEffect, DmaEvent, DmaLane, KramAddress, KramBank, KramPage};
use top_time::Time;
use top_v810::{Beat, Width};

use super::{
    Pcfx, Q,
    bus::BoardBus,
    huc6261::{LINE_CLOCKS, RASTER_STEP_CLOCK},
};
use crate::{Exec, Execution, System};

impl BoardBus {
    pub(super) fn event_beam(&self, at: u64) -> PcfxBeam {
        let clock = (at - self.video.reset) / Q;
        let dot = (clock.saturating_sub(1) % u64::from(LINE_CLOCKS))
            / u64::from(self.encoder.dot_divider());
        PcfxBeam {
            field: self.video.index,
            field_start: self.video.opened,
            line: self.encoder.raster(),
            dot: u16::try_from(dot).unwrap_or_default(),
        }
    }

    pub(super) fn event_beam_before_video(&self, at: u64) -> PcfxBeam {
        if at > self.video.reset && u32::from(self.video.position(at)) == RASTER_STEP_CLOCK {
            self.event_beam(at - Q)
        } else {
            self.event_beam(at)
        }
    }

    pub(super) fn event_write(&self, beat: Beat, pc: Option<u32>) -> Option<PcfxEventKind> {
        let (chip, port) = self.event_port(beat)?;
        Some(PcfxEventKind::Write {
            chip,
            port,
            value: beat.write?
                & match beat.width {
                    Width::Byte => 0xff,
                    Width::Half => 0xffff,
                    Width::Word => u32::MAX,
                },
            size: match beat.width {
                Width::Byte => Size::Byte,
                Width::Half => Size::Word,
                Width::Word => Size::Long,
            },
            address: beat.address,
            pc,
        })
    }

    pub(super) fn vdc_dma_events(&self, mut emit: impl FnMut(PcfxEventKind)) {
        for (i, vdc) in self.vdc.iter().enumerate() {
            for transfer in vdc.bus_transfers() {
                let initiator = match (i, transfer.owner) {
                    (0, BusOwner::VramDma) => PcfxDma::VdcAVram,
                    (0, BusOwner::SatbDma) => PcfxDma::VdcASatb,
                    (_, BusOwner::VramDma) => PcfxDma::VdcBVram,
                    (_, BusOwner::SatbDma) => PcfxDma::VdcBSatb,
                    _ => continue,
                };
                emit(PcfxEventKind::Dma {
                    initiator,
                    word: u32::from(transfer.address),
                    value: transfer.word,
                    ack_lane: None,
                    populated: transfer.populated,
                });
            }
        }
    }
}

pub(super) fn word_address(address: KramAddress) -> u32 {
    address.offset()
        | (u32::from(address.bank() == KramBank::B) << 17)
        | (u32::from(address.page() == KramPage::One) << 18)
}

pub(super) fn dma<X: Exec>(
    run: &mut Execution<'_, X>,
    at: u64,
    beam: Option<PcfxBeam>,
    event: DmaEvent,
) {
    super::debug::dma(run, at, event);
    if let Some(beam) = beam
        && let Some(obs) = run.exec.observer()
    {
        emit(obs, at, beam, king_dma(event));
    }
}

pub(super) fn king_dma(event: DmaEvent) -> PcfxEventKind {
    PcfxEventKind::Dma {
        initiator: PcfxDma::KingScsi,
        word: word_address(event.address),
        value: event.data,
        ack_lane: (event.effect == DmaEffect::ScsiAck)
            .then_some(u8::from(event.lane == DmaLane::High)),
        populated: true,
    }
}

pub(super) fn emit(observer: &mut impl Observer, at: u64, beam: PcfxBeam, kind: PcfxEventKind) {
    observer.pcfx_event(PcfxEvent {
        at: Time::pcfx(at),
        beam,
        kind,
    });
}

pub(super) fn write<X: Exec>(
    run: &mut Execution<'_, X>,
    bus: &BoardBus,
    beat: Beat,
    pc: Option<u32>,
    at: u64,
) {
    if let Some(obs) = run.exec.observer().filter(|obs| obs.wants_pcfx_events())
        && let Some(kind) = bus.event_write(beat, pc)
    {
        emit(obs, at, bus.event_beam(at), kind);
    }
}

impl System<Pcfx> {
    /// Replay one KING layer against the KRAM and registers at this cut.
    pub fn pcfx_preview_king_layer(&self, layer: usize, emit: impl FnMut(top_huc6272::BgPixel)) {
        self.machine.sys.bus.king.debug_layer_preview(layer, emit);
    }

    /// Current field number, opening tick and exclusive ending tick.
    #[must_use]
    pub fn pcfx_event_field(&self) -> (u64, u64, u64) {
        let video = self.machine.sys.bus.video;
        (video.index, video.opened, video.wrap)
    }

    /// Maximum inclusive dot coordinate at the fastest encoder dot rate.
    pub const PCFX_EVENT_LAST_DOT: u16 =
        ((LINE_CLOCKS - 1) / super::huc6261::DOT_DIVIDER_7MHZ) as u16;
}
