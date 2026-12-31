// SPDX-License-Identifier: MPL-2.0
//! The renderer that the host brings to Balanced (ADR-0096).
//!
//! The session owns the renderer and lends it to the block runs. A frame that
//! it declines is drawn in software, and the next one goes to it again. When it
//! says that it is lost, the session drops it and draws in software until the
//! next launch. Neither changes a byte of the machine, so nothing here is in a
//! saved state.
//!
//! With a scale the renderer also draws the parts of each pixel for the screen
//! ([`super::detail`]). They go away with the renderer.

use alloc::{boxed::Box, string::String};
use core::cell::{Cell, Ref, RefCell};

use top_core::{
    dc::{Declined, Drawn, FrameRenderer, ShownLine, graphics::Snapshot},
    work::Workers,
};

use super::detail::Detail;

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
    /// Absent at the native resolution.
    detail: Option<RefCell<Detail>>,
    counts: Cell<RendererCounts>,
    /// Nobody has taken the present [`DrawnBy`] yet.
    news: Cell<bool>,
}

impl HostRenderer {
    pub fn new(device: Result<Box<dyn FrameRenderer>, String>) -> Self {
        Self {
            device: RefCell::new(device),
            detail: None,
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

    /// Shows `scale` by `scale` parts of each pixel. `workers` helps with that.
    pub fn set_scale(&mut self, scale: u32, workers: &'static dyn Workers) {
        self.detail = (scale > 1).then(|| RefCell::new(Detail::new(scale, workers)));
    }

    /// What the screen shows in the place of a native pixel, while there is a
    /// device.
    pub fn detail(&self) -> Option<Ref<'_, Detail>> {
        let detail = self.detail.as_ref()?;
        self.device.borrow().is_ok().then(|| detail.borrow())
    }

    pub fn scale(&self) -> u32 {
        self.detail().map_or(1, |detail| detail.scale())
    }

    /// See [`Detail::begin_field`].
    pub fn begin_field(&self, seen: bool) {
        if let Some(detail) = &self.detail {
            detail.borrow_mut().begin_field(seen);
        }
    }

    /// See [`Detail::forget`].
    pub fn forget(&self) {
        if let Some(detail) = &self.detail {
            detail.borrow_mut().forget();
        }
    }

    /// See [`Detail::free`].
    pub fn free(&self) {
        if let Some(detail) = &self.detail {
            detail.borrow_mut().free();
        }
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
        let (result, mut lost) = match (&*self.device.borrow(), &self.detail) {
            (Ok(device), Some(detail)) => detail.borrow_mut().render(&**device, snapshot, store),
            (Ok(device), None) => (device.render(snapshot, store), None),
            (Err(_), _) => (Err(Declined::Frame), None),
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
                    lost = Some(reason.clone());
                }
            }
        }
        self.counts.set(counts);
        if let Some(reason) = lost {
            *self.device.borrow_mut() = Err(reason);
            self.news.set(true);
            self.free();
        }
        result
    }

    fn shown(&self, lines: &[ShownLine]) {
        if let Some(detail) = &self.detail {
            detail.borrow_mut().shown(lines);
        }
    }
}
