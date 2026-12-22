// SPDX-License-Identifier: MPL-2.0
use alloc::vec::Vec;

/// A retained MARIA frame on the native 320-dot grid, with its DMA history.
pub struct A7800DisplayListView {
    pub width: usize,
    pub top_line: u16,
    /// Row-major RGB. Missing dots (such as before a mid-field attach) are absent.
    pub pixels: Vec<Option<[u8; 3]>>,
    pub zones: Vec<A7800DisplayZone>,
    /// Indexed by output raster line relative to `top_line`. The final entry
    /// covers the last DMA pass, whose pixels fall in vertical blanking.
    pub rows: Vec<A7800DisplayRow>,
}

impl A7800DisplayListView {
    /// Resolve a captured picture dot to its zone and last Line RAM writer.
    #[must_use]
    pub fn hit(&self, x: usize, y: usize) -> Option<(usize, Option<usize>)> {
        if x >= self.width {
            return None;
        }
        self.pixels
            .get(y.checked_mul(self.width)?.checked_add(x)?)?
            .as_ref()?;
        let row = self.rows.get(y)?;
        Some((row.zone?, row.owners.get(x / 2).copied().flatten()))
    }
}

pub struct A7800DisplayZone {
    pub dll: u16,
    pub list: u16,
    pub height: u8,
    pub dli: bool,
    pub hole_16: bool,
    pub hole_8: bool,
}

pub struct A7800DisplayRow {
    pub zone: Option<usize>,
    /// Local object indices of the last writers, one per Line RAM cell.
    pub owners: Vec<Option<usize>>,
    pub objects: Vec<A7800DisplayObject>,
}

pub struct A7800DisplayObject {
    pub header: u16,
    /// Raw graphics or character-map pointer from the header.
    pub source: u16,
    pub palette: u8,
    pub width: u8,
    pub x: u8,
    pub long: bool,
    pub write_mode: bool,
    pub indirect: bool,
    /// CTRL read mode at DMA time.
    pub read_mode: u8,
    /// Palette-index dots in object order at DMA time. Absent dots are transparent.
    pub preview: Vec<Option<u8>>,
}
