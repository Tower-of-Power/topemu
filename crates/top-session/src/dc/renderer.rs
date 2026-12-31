// SPDX-License-Identifier: MPL-2.0
//! The renderer that the host brings to Balanced (ADR-0096).
//!
//! The session owns the renderer and lends it to the block runs. A frame that
//! it declines is drawn in software, and the next one goes to it again. When it
//! says that it is lost, the session drops it and draws in software until the
//! next launch. Neither changes a byte of the machine, so nothing here is in a
//! saved state.

use alloc::{boxed::Box, string::String};
use core::cell::{Cell, RefCell};

use top_core::dc::{Declined, Drawn, FrameRenderer, graphics::Snapshot};

/// What draws the frames of a session that asked for a renderer of the host.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum DrawnBy {
    /// The device with this name.
    Device(String),
    /// The software renderer, for this reason.
    Software(String),
}

/// What the renderer of the host did since it was set.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct RendererCounts {
    /// Frames that it drew.
    pub frames: u64,
    /// Frames that it declined, which the software drew.
    pub declined: u64,
    /// Tiles of the frames that it drew.
    pub tiles: u64,
    /// How many of them it left to the software.
    pub software_tiles: u64,
}

pub(super) struct HostRenderer {
    /// Or why there is none.
    device: RefCell<Result<Box<dyn FrameRenderer>, String>>,
    counts: Cell<RendererCounts>,
    /// Nobody has taken the present [`DrawnBy`] yet.
    news: Cell<bool>,
}

impl HostRenderer {
    pub fn new(device: Result<Box<dyn FrameRenderer>, String>) -> Self {
        Self {
            device: RefCell::new(device),
            counts: Cell::default(),
            news: Cell::new(true),
        }
    }

    pub fn drawn_by(&self) -> DrawnBy {
        match &*self.device.borrow() {
            Ok(device) => DrawnBy::Device(device.name()),
            Err(reason) => DrawnBy::Software(reason.clone()),
        }
    }

    pub fn counts(&self) -> RendererCounts {
        self.counts.get()
    }

    pub fn take_news(&self) -> Option<DrawnBy> {
        self.news.take().then(|| self.drawn_by())
    }
}

impl FrameRenderer for HostRenderer {
    fn name(&self) -> String {
        match self.drawn_by() {
            DrawnBy::Device(text) | DrawnBy::Software(text) => text,
        }
    }

    fn render(
        &self,
        snapshot: &Snapshot<'_>,
        store: &mut dyn FnMut(usize, &[u8]),
    ) -> Result<Drawn, Declined> {
        let result = match &*self.device.borrow() {
            Ok(device) => device.render(snapshot, store),
            Err(_) => Err(Declined::Frame),
        };
        let mut counts = self.counts.get();
        match &result {
            Ok(drawn) => {
                counts.frames += 1;
                counts.tiles += drawn.tiles as u64;
                counts.software_tiles += drawn.software_tiles as u64;
            }
            Err(declined) => {
                counts.declined += 1;
                if let Declined::Lost(reason) = declined {
                    *self.device.borrow_mut() = Err(reason.clone());
                    self.news.set(true);
                }
            }
        }
        self.counts.set(counts);
        result
    }
}
