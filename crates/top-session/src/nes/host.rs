// SPDX-License-Identifier: MPL-2.0
use alloc::vec::Vec;
use top_core::nes::prelude::*;
use top_core::{
    Rewind,
    av::{FrameSink, PcmBatch, PixelCode, Span},
    nes::{FdsDiskEvent, NesHostEvent, NesHostEventError},
};
use top_host_api::{EventError, HostEvent, HostEventKind, ResetKind, Time};

use super::{NesMovieEntry, NesSession};

/// Canonical source spans and contiguous PCM from a retained or predicted field.
#[derive(Clone, Default)]
pub struct NesOutput {
    spans: Vec<(Span, usize)>,
    pixels: Vec<PixelCode>,
    pcm: Vec<[i16; 2]>,
    first_sample: Option<u64>,
}

impl NesOutput {
    /// Source spans in raster emission order.
    pub fn video(&self) -> impl Iterator<Item = (Span, &[PixelCode])> + '_ {
        self.spans.iter().enumerate().map(|(i, &(span, start))| {
            let end = self
                .spans
                .get(i + 1)
                .map_or(self.pixels.len(), |(_, offset)| *offset);
            (span, self.pixels.get(start..end).unwrap_or(&[]))
        })
    }

    /// First sample index and samples on the canonical 48 kHz grid.
    #[must_use]
    pub fn pcm(&self) -> Option<(u64, &[[i16; 2]])> {
        self.first_sample.map(|index| (index, self.pcm.as_slice()))
    }

    pub(super) fn clear(&mut self) {
        self.spans.clear();
        self.pixels.clear();
        self.discard_pcm();
    }

    pub(super) fn discard_pcm(&mut self) {
        self.pcm.clear();
        self.first_sample = None;
    }

    pub(super) fn is_empty(&self) -> bool {
        self.pixels.is_empty() && self.pcm.is_empty()
    }
}

impl FrameSink for NesOutput {
    fn span(&mut self, span: Span, codes: &[PixelCode]) {
        if codes.is_empty() {
            return;
        }
        let contiguous = self.spans.last().is_some_and(|(previous, offset)| {
            previous.raster == span.raster
                && previous.period == span.period
                && previous.start
                    + u64::try_from(self.pixels.len() - offset).unwrap_or(0) * previous.period
                    == span.start
        });
        if !contiguous {
            self.spans.push((span, self.pixels.len()));
        }
        self.pixels.extend_from_slice(codes);
    }

    fn pcm(&mut self, batch: PcmBatch<'_>) {
        if !batch.frames.is_empty() {
            self.first_sample.get_or_insert(batch.first);
            self.pcm.extend_from_slice(batch.frames);
        }
    }
}

impl Rewind for NesOutput {
    type Mark = (usize, usize, usize, Option<u64>);

    fn mark(&mut self) -> Self::Mark {
        (
            self.spans.len(),
            self.pixels.len(),
            self.pcm.len(),
            self.first_sample,
        )
    }

    fn rewind(&mut self, &(spans, pixels, samples, first): &Self::Mark) {
        self.spans.truncate(spans);
        self.pixels.truncate(pixels);
        self.pcm.truncate(samples);
        self.first_sample = first;
    }
}

impl NesSession {
    /// Admit a standard host pad or soft reset input.
    ///
    /// # Errors
    /// Refuses invalid ports, unsupported events and unavailable queue space.
    #[allow(
        clippy::needless_pass_by_value,
        reason = "matches CoreSession::push_event signature"
    )]
    pub fn push_event(&mut self, event: HostEvent) -> Result<(), EventError> {
        let kind = match event.kind {
            HostEventKind::Pad { port, buttons } => NesHostEvent::Pad {
                port: u8::try_from(port).map_err(|_| EventError::Unsupported)?,
                buttons: pad_bits(buttons),
            },
            HostEventKind::Reset(ResetKind::Soft) => NesHostEvent::Reset,
            HostEventKind::DiscEjected(true) => NesHostEvent::Disk(FdsDiskEvent::Eject),
            HostEventKind::DiscEjected(false) => NesHostEvent::Disk(FdsDiskEvent::InsertSelected),
            HostEventKind::DiscIndex(side) => NesHostEvent::Disk(FdsDiskEvent::Select(
                u8::try_from(side).map_err(|_| EventError::Unsupported)?,
            )),
            _ => return Err(EventError::Unsupported),
        };
        self.push_port_event(event.at, kind)
    }

    /// Admit a NES input, including exposed-port attachment, keyboard contacts, and tape keys.
    ///
    /// # Errors
    /// Refuses past or foreign ticks, invalid inputs and full queues.
    pub fn push_port_event(
        &mut self,
        at: Option<Time>,
        event: NesHostEvent,
    ) -> Result<(), EventError> {
        let accepted_at = self.cut();
        let at = at.unwrap_or(accepted_at);
        self.system
            .nes_push_event(at, event)
            .map_err(|error| match error {
                NesHostEventError::Past => EventError::Past,
                NesHostEventError::Full => EventError::Full,
                NesHostEventError::Unsupported => EventError::Unsupported,
            })?;
        if let Some(movie) = &mut self.movie {
            movie.entries.push(NesMovieEntry {
                accepted_at,
                at,
                event,
            });
        }
        if let Some(debug) = &mut self.debugger {
            debug.admitted_event();
            if event == NesHostEvent::Reset {
                debug.clear_search();
            }
        }
        self.invalidate_prediction();
        Ok(())
    }
}

pub(super) fn pad_bits(buttons: u16) -> u8 {
    [8, 0, 2, 3, 4, 5, 6, 7]
        .into_iter()
        .enumerate()
        .fold(0, |mask, (out, input)| {
            mask | (u8::from(buttons & (1 << input) != 0) << out)
        })
}
