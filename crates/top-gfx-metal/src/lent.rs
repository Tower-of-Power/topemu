// SPDX-License-Identifier: MPL-2.0
//! The renderer as a machine takes it: [`FrameRenderer`].

use std::cell::RefCell;

use objc2::rc::autoreleasepool;
use top_pvr2::renderer::{Declined, Drawn, FrameRenderer, RunJobs};
use top_pvr2::scene::Snapshot;

use crate::{MetalRenderer, Refusal};

/// A run lends its renderer and its render jobs at the same time, so the
/// renderer is behind a shared reference. It stays on the thread that opened it.
struct Lent(RefCell<MetalRenderer>);

/// Opens the default Metal device of the system for a machine that runs on this
/// thread. It takes the time to compile the kernels.
///
/// # Errors
///
/// The reason of [`MetalRenderer::new`], for the user.
pub fn open() -> Result<Box<dyn FrameRenderer>, String> {
    // The threads of a host need not have a pool.
    autoreleasepool(|_| MetalRenderer::new())
        .map(|renderer| Box::new(Lent(RefCell::new(renderer))) as Box<dyn FrameRenderer>)
        .map_err(|error| error.to_string())
}

impl FrameRenderer for Lent {
    fn name(&self) -> String {
        autoreleasepool(|_| self.0.borrow().device_name())
    }

    fn render(
        &self,
        snapshot: &Snapshot<'_>,
        store: &mut dyn FnMut(usize, &[u8]),
    ) -> Result<Drawn, Declined> {
        let mut renderer = self.0.borrow_mut();
        match autoreleasepool(|_| renderer.render_with(snapshot, store)) {
            Ok(report) => Ok(Drawn {
                tiles: report.tiles,
                software_tiles: report.software_tiles,
            }),
            Err(refusal) => Err(declined(refusal)),
        }
    }

    fn render_parts(
        &self,
        snapshot: &Snapshot<'_>,
        scale: u32,
        memories: &mut [Vec<u8>],
        run: &RunJobs<'_>,
    ) -> Result<(), Declined> {
        let mut renderer = self.0.borrow_mut();
        autoreleasepool(|_| renderer.render_parts(snapshot, scale, memories, run))
            .map(drop)
            .map_err(declined)
    }
}

fn declined(refusal: Refusal) -> Declined {
    match refusal {
        Refusal::Device(error) => Declined::Lost(error.to_string()),
        Refusal::Memory
        | Refusal::BackgroundDepth
        | Refusal::TooManyPrimitives
        | Refusal::TooManyRegions
        | Refusal::Scale => Declined::Frame,
    }
}
