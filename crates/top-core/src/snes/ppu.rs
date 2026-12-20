// SPDX-License-Identifier: MPL-2.0
//! Board-side adapter around `top-sppu`'s raster counters and PPU silicon profile.

use core::ops::{Deref, DerefMut};
use top_sppu::PpuProfile;
use top_state::{FieldDef, Get, Pod, Put, StateError};

use super::sys::Board;

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(super) struct Raster(top_sppu::Raster);

impl Deref for Raster {
    type Target = top_sppu::Raster;

    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

impl DerefMut for Raster {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.0
    }
}

impl Pod for Raster {
    const WIRE: u8 = top_sppu::Raster::WIRE;
    const WIRE_LEN: usize = top_sppu::Raster::WIRE_LEN;
    const FIELDS: &'static [FieldDef] = top_sppu::Raster::FIELDS;
    const FILE_LEN: usize = top_sppu::Raster::FILE_LEN;

    fn put_file<W: Put>(&self, w: &mut W) {
        self.0.put_file(w);
    }

    fn get_file<R: Get>(&mut self, r: &mut R) -> Result<(), StateError> {
        self.0.get_file(r)
    }

    fn put<W: Put>(&self, w: &mut W) {
        self.0.put(w);
    }

    fn get<R: Get>(&mut self, r: &mut R) -> Result<(), StateError> {
        self.0.get(r)
    }

    fn describe<W: Put>(w: &mut W) {
        top_sppu::Raster::describe(w);
    }

    fn describe_file<W: Put>(w: &mut W) {
        top_sppu::Raster::describe_file(w);
    }
}

impl Raster {
    pub(super) fn cold() -> Self {
        Self(top_sppu::Raster::cold())
    }

    pub(super) fn reset(&mut self) {
        self.0.reset();
    }

    pub(super) const fn inner(self) -> top_sppu::Raster {
        self.0
    }

    pub(super) const fn inner_mut(&mut self) -> &mut top_sppu::Raster {
        &mut self.0
    }

    pub(super) const fn valid(self, board: Board) -> bool {
        self.0.valid(board.pal())
    }

    pub(super) fn advance(&mut self, board: Board) {
        self.0.advance(board.pal());
    }

    #[cfg(test)]
    pub(super) fn write(&mut self, address: u16, value: u8) {
        if address == 0x2133 {
            self.0.setini = value;
        }
    }
}

pub(super) const fn profile(board: Board) -> PpuProfile {
    PpuProfile {
        pal: board.pal(),
        ppu1_version: 1,
        ppu2_version: board.ppu2_version(),
    }
}
