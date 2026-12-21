// SPDX-License-Identifier: MPL-2.0
//! Read-only debugger view of the `HuC6261`. Building it changes nothing.

use super::{Huc6261, Huc6261Regs, Plane};

/// One plane as the current line mixes it.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PlaneView {
    pub plane: Plane,
    pub enabled: bool,
    pub priority: u8,
    /// 0 opaque, 1..3 the coefficient pair.
    pub blend_pair: u8,
    pub palette_offset: u8,
}

/// Registers, latches and timing at the current edge. The palette is read with
/// [`Huc6261::peek_palette`].
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[allow(clippy::struct_excessive_bools)] // Independent signal levels.
pub struct Huc6261View {
    pub ar: u8,
    pub status: u16,
    pub palette_address: u16,
    pub palette_latch: u16,
    pub registers: Huc6261Regs,
    pub latched: Huc6261Regs,
    pub line_clock: u32,
    pub raster: u16,
    pub field_lines: u32,
    pub odd_field: bool,
    pub interlace: bool,
    pub seven_mhz: bool,
    pub hsync: bool,
    pub vsync: bool,
    pub vdc_dots: u16,
    /// In tie order, back to front.
    pub planes: [PlaneView; 7],
}

impl Huc6261 {
    #[must_use]
    pub fn debug_view(&self) -> Huc6261View {
        let latched = &self.s.latched;
        Huc6261View {
            ar: self.s.ar,
            status: self.status(),
            palette_address: self.s.cpa,
            palette_latch: self.s.palette_latch,
            registers: self.s.regs,
            latched: self.s.latched,
            line_clock: self.line_clock(),
            raster: self.s.raster,
            field_lines: self.field_lines(),
            odd_field: self.s.odd_field,
            interlace: self.s.interlace,
            seven_mhz: self.seven_mhz(),
            hsync: self.hsync(),
            vsync: self.vsync(),
            vdc_dots: self.s.vdc_dots,
            planes: Plane::ALL.map(|plane| PlaneView {
                plane,
                enabled: plane.enabled(latched),
                priority: plane.priority(latched),
                blend_pair: plane.blend_pair(latched),
                palette_offset: plane.palette_offset(latched),
            }),
        }
    }
}
