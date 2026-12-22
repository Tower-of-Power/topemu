// SPDX-License-Identifier: MPL-2.0
//! Session side of the higher-resolution Mega CD graphics operations
//! (ADR-0005 §8.2). `top-enhance` owns the rendering. This module lends it to
//! the run and paints its patches over an enlarged copy of the native surface.
//!
//! All of this is host state. It is never serialized, does not enter a digest
//! and is dropped when the timeline changes, so a loaded state shows native
//! pictures until the game draws the next operation.
use crate::{DacProfile, video::Surface};
use alloc::vec::Vec;
use core::{cell::RefCell, ops::Range};
use top_core::{
    Apply, Event, Flow, Observer, ProbeEvent, Rewind, VdpFifoEvent,
    av::md_layers::{MdLayerEvent, StampJob},
};
use top_enhance::{Compositor, Journal, Scale};
use top_host_api::{FieldInfo, FrameRef};

pub(crate) struct Hd {
    journal: Journal,
    compositor: Compositor,
    word_ram: u32,
    pixels: Vec<u8>,
    size: [usize; 2],
}

/// Records one run. A repeated pass returns to the journal length at its mark.
pub(crate) struct Tap<'a>(RefCell<&'a mut Journal>);

impl Rewind for Tap<'_> {
    type Mark = usize;
    fn mark(&mut self) -> usize {
        self.0.get_mut().len()
    }
    fn rewind(&mut self, to: &usize) {
        self.0.get_mut().truncate(*to);
    }
}

impl Observer for Tap<'_> {
    type Reason = core::convert::Infallible;
    const ENABLED: bool = true;
    const BUS_STREAMS: bool = false;
    const VDP_DMA_FIFO: bool = true;
    const VDP_LAYERS: bool = true;
    const MCD_STAMPS: bool = true;

    fn md_vdp_fifo(&self, event: VdpFifoEvent) {
        self.0.borrow_mut().fifo(event);
    }
    fn md_vdp_layer(&self, event: MdLayerEvent<'_>) {
        self.0.borrow_mut().layer(event);
    }
    fn mcd_stamp(&mut self, job: StampJob<'_>) {
        self.0.get_mut().stamp(&job);
    }
    fn event(&mut self, _: u8, _: &Event) {}
    fn apply(&mut self, _: u16, _: &Apply) {}
    fn probe(&mut self, _: &ProbeEvent, _: bool) -> Flow<Self::Reason> {
        Flow::Continue
    }
}

impl Hd {
    pub(crate) fn new(scale: Scale, word_ram: u32) -> Self {
        Self {
            journal: Journal::new(scale),
            compositor: Compositor::new(scale, word_ram),
            word_ram,
            pixels: Vec::new(),
            size: [0; 2],
        }
    }

    pub(crate) const fn scale(&self) -> Scale {
        self.compositor.scale()
    }

    /// Forget every origin after a change of timeline.
    pub(crate) fn clear(&mut self) {
        *self = Self::new(self.scale(), self.word_ram);
    }

    pub(crate) fn tap(&mut self) -> Tap<'_> {
        Tap(RefCell::new(&mut self.journal))
    }

    /// Fold the journal of a finished field.
    pub(crate) fn resolve(&mut self, picture: bool) {
        self.compositor.resolve(&mut self.journal, picture);
    }

    /// Draw the native surface enlarged, with the finer dots over it. `area`
    /// is the horizontal extent of the active picture, `columns` its dots.
    pub(crate) fn paint(
        &mut self,
        surface: &Surface,
        profile: DacProfile,
        area: &Range<u16>,
        columns: u16,
    ) {
        self.size = surface.enlarge(self.scale().factor(), &mut self.pixels);
        surface.patch(
            self.scale().factor(),
            &mut self.pixels,
            profile,
            (area, columns),
            self.compositor.patches(),
        );
    }

    pub(crate) fn frame<'a>(&'a self, surface: &Surface, info: &'a FieldInfo) -> FrameRef<'a> {
        let [width, height] = self.size.map(|v| u32::try_from(v).unwrap_or_default());
        FrameRef {
            pixels: &self.pixels,
            width,
            height,
            pitch: width * 4,
            format: top_host_api::PixelFormat::Xrgb8888,
            aspect: surface.aspect(),
            field: Some(info),
        }
    }
}
