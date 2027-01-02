// SPDX-License-Identifier: MPL-2.0
//! The video chip of a board: a PS6406B with one screen (`video`) or a
//! PS6807 with two (`paired`).

use crate::{BoardKind, Raster, VideoChip, paired::Paired, picture::VideoCounters, video::Video};
use top_state::MemBlock;

pub(crate) enum Display {
    Single(Video),
    Paired(Paired),
}

macro_rules! chip {
    ($display:expr, $chip:ident => $result:expr) => {
        match $display {
            Display::Single($chip) => $result,
            Display::Paired($chip) => $result,
        }
    };
}

impl Display {
    pub(crate) fn new(board: BoardKind, raster: Raster) -> Self {
        let height = usize::from(raster.visible_lines());
        match board.video() {
            VideoChip::Ps6406B => Self::Single(Video::new(height)),
            VideoChip::Ps6807 => Self::Paired(Paired::new(height)),
        }
    }

    pub(crate) fn banks(&self) -> &[u8] {
        chip!(self, chip => chip.banks())
    }

    pub(crate) fn captured(&self) -> &[u8] {
        chip!(self, chip => chip.captured())
    }

    pub(crate) fn frame(&self) -> &[u8] {
        chip!(self, chip => chip.frame())
    }

    pub(crate) const fn counters(&self) -> VideoCounters {
        chip!(self, chip => chip.counters())
    }

    /// `None` when nothing answers at that offset.
    pub(crate) fn read(&self, offset: u32, width: u8) -> Option<u32> {
        chip!(self, chip => chip.read(offset, width))
    }

    pub(crate) fn write(&mut self, offset: u32, width: u8, value: u32) -> bool {
        chip!(self, chip => chip.write(offset, width, value))
    }

    /// Whether a write would change dots that are still to come.
    pub(crate) fn shows(&self, offset: u32, width: u8, value: u32) -> bool {
        chip!(self, chip => chip.shows(offset, width, value))
    }

    pub(crate) fn window(&self, graphics: &[u8], offset: u32, width: u8) -> u32 {
        chip!(self, chip => chip.window(graphics, offset, width))
    }

    /// Draw the first `passed` dots of the field before a change.
    pub(crate) fn flush(&mut self, graphics: &[u8], passed: usize) {
        chip!(self, chip => chip.flush(graphics, passed));
    }

    /// Bring the frame to where its first `passed` dots are from the current
    /// field. The others are from the field before.
    pub(crate) fn draw(&mut self, graphics: &[u8], passed: usize) {
        chip!(self, chip => chip.draw(graphics, passed));
    }

    /// The memories came from a saved state.
    pub(crate) fn resume(&mut self, passed: usize) {
        chip!(self, chip => chip.resume(passed));
    }

    /// Entry to vertical blank.
    pub(crate) fn capture(&mut self, graphics: &[u8]) {
        chip!(self, chip => chip.capture(graphics));
    }

    pub(crate) fn blocks(&self, f: impl FnMut(&MemBlock)) {
        chip!(self, chip => chip.blocks().for_each(f));
    }

    pub(crate) fn blocks_mut(&mut self, f: impl FnMut(&mut MemBlock)) {
        chip!(self, chip => chip.blocks_mut().for_each(f));
    }
}
