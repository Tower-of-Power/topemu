// SPDX-License-Identifier: MPL-2.0
//! # Depth sorter and span coverage
//!
//! ## Overview and register map
//! The input here is a viewport batch of **already projected** faces.
//! No CPU-visible registers. Store the palette descriptor, six-bit light,
//! and coverage per pixel separately from the tile pens and final colour.
//!
//! ## Behaviour and quirks (single-source)
//! 1. Sort decreasing depth, stable on ties. The caller ends a batch at
//!    each viewport boundary. No per-pixel depth test.
//! 2. Interpolate X with 16 fractional bits and inclusive bounds. Clip
//!    before iterating spans, including coincident-edge wires.
//! 3. Stipple writes equal parity pixels only. Retain both HUD planes.
//!
//! ## Known unknowns
//! U-5774 and U-5780..5783 cover the input wiring, timing, edge ownership
//! and cockpit mask. This isolated ASIC input is for measured or synthetic
//! stimuli. It does not interpret display lists or transform objects.
//!
//! ## References
//! - docs/research/model1/README.md:487-526,543-555,576-585
//! - MAME 163c0f30944484b8689670514e2d4e06ffbf1f40,
//!   src/mame/sega/model1_v.cpp:95-457,535-559,1043-1058,1180-1205,1613-1625.

use crate::{HEIGHT, WIDTH, ram};
use core::cmp::Reverse;
use top_state::MemBlock;

/// Sorter input in screen pixels and monotonically increasing depth units.
/// Repeat the final vertex for triangles or both endpoints for a wire.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Face {
    pub vertices: [[i16; 2]; 4],
    pub depth: i32,
    pub descriptor: u16,
    pub light: u8,
    pub stipple: bool,
    pub above_hud: bool,
}

/// Inclusive screen bounds.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Viewport {
    pub left: i16,
    pub top: i16,
    pub right: i16,
    pub bottom: i16,
}

impl Viewport {
    pub const SCREEN: Self = Self {
        left: 0,
        top: 0,
        right: 495,
        bottom: 383,
    };
}

pub struct Raster {
    pub(crate) planes: [MemBlock; 2],
}

impl Default for Raster {
    fn default() -> Self {
        Self {
            planes: [ram(2, 7, WIDTH * HEIGHT * 3), ram(2, 8, WIDTH * HEIGHT * 3)],
        }
    }
}

impl Raster {
    pub fn clear(&mut self) {
        for plane in &mut self.planes {
            let cleared = plane.fill(0, plane.len(), 0);
            debug_assert!(cleared);
        }
    }

    /// Submit one complete post-geometry batch. The sorted order remains
    /// available to the caller for comparison with a sorter trace.
    pub fn submit(&mut self, faces: &mut [Face], clip: Viewport) {
        faces.sort_by_key(|face| Reverse(face.depth));
        for face in faces {
            let plane = &mut self.planes[usize::from(face.above_hud)];
            face.draw(plane, clip);
        }
    }

    /// Return the unshaded descriptor and light, including covered pen zero.
    #[must_use]
    pub fn pixel(&self, x: usize, y: usize, above: bool) -> Option<(u16, u8)> {
        if x >= WIDTH || y >= HEIGHT {
            return None;
        }
        let bytes = self.planes[usize::from(above)].bytes();
        let i = (y * WIDTH + x) * 3;
        (bytes[i + 2] & 0x80 != 0).then(|| {
            (
                u16::from_le_bytes([bytes[i], bytes[i + 1]]),
                bytes[i + 2] & 63,
            )
        })
    }
}

impl Face {
    fn shallow_wire(
        &self,
        plane: &mut MemBlock,
        clip: Viewport,
        ends: [[i16; 2]; 2],
        colour: [u8; 3],
    ) -> bool {
        let [[x0, y0], [x1, y1]] = ends;
        if x0.abs_diff(x1) <= y0.abs_diff(y1) {
            return false;
        }
        let start = x0.min(x1).max(clip.left).max(0);
        let end = x0.max(x1).min(clip.right).min(Viewport::SCREEN.right);
        let run = i64::from(x1) - i64::from(x0);
        let rise = (i64::from(y1) - i64::from(y0)) << 16;
        for x in start..=end {
            let y = i64::from(y0) + (((i64::from(x) - i64::from(x0)) * rise / run) >> 16);
            if y < i64::from(clip.top.max(0))
                || y > i64::from(clip.bottom.min(Viewport::SCREEN.bottom))
            {
                continue;
            }
            let col = usize::from(x.unsigned_abs());
            let row = usize::try_from(y).expect("clipped row");
            if !self.stipple || (col ^ row) & 1 == 0 {
                assert!(plane.write((row * WIDTH + col) * 3, &colour));
            }
        }
        true
    }

    fn draw(&self, plane: &mut MemBlock, clip: Viewport) {
        let [a, b, c, d] = self.vertices;
        let left = i64::from(clip.left.max(0));
        let right = i64::from(clip.right.min(Viewport::SCREEN.right));
        let top = clip.top.max(0).max(a[1].min(b[1]).min(c[1]).min(d[1]));
        let bottom = clip
            .bottom
            .min(Viewport::SCREEN.bottom)
            .min(a[1].max(b[1]).max(c[1]).max(d[1]));
        let [lo, hi] = self.descriptor.to_le_bytes();
        let colour = [lo, hi, 0x80 | self.light.min(63)];
        if (a == b && c == d && self.shallow_wire(plane, clip, [a, c], colour))
            || (a == d && b == c && self.shallow_wire(plane, clip, [a, b], colour))
        {
            return;
        }
        for scanline in top..=bottom {
            let mut first = i64::MAX;
            let mut last = i64::MIN;
            for ([x0, y0], [x1, y1]) in [(a, b), (b, c), (c, d), (d, a)] {
                if !(y0.min(y1)..=y0.max(y1)).contains(&scanline) {
                    continue;
                }
                if y0 == y1 {
                    first = first.min(i64::from(x0.min(x1)));
                    last = last.max(i64::from(x0.max(x1)));
                } else {
                    let rise = i64::from(y1) - i64::from(y0);
                    let run = (i64::from(x1) - i64::from(x0)) << 16;
                    let delta = i64::from(scanline) - i64::from(y0);
                    let crossing = i64::from(x0) + ((run * delta / rise) >> 16);
                    first = first.min(crossing);
                    last = last.max(crossing);
                }
            }
            let start = first.max(left);
            let end = last.min(right);
            if start <= end {
                let row = usize::from(scanline.unsigned_abs());
                let column = usize::try_from(start).expect("clipped column");
                let width = usize::try_from(end - start + 1).expect("clipped span");
                assert!(plane.update((row * WIDTH + column) * 3, width * 3, |span| {
                    for (n, pixel) in span.chunks_exact_mut(3).enumerate() {
                        if !self.stipple || ((column + n) ^ row) & 1 == 0 {
                            pixel.copy_from_slice(&colour);
                        }
                    }
                }));
            }
        }
    }
}
