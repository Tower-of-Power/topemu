// SPDX-License-Identifier: MPL-2.0
//! Amiga CD32 session video. One run publishes both Lisa's full raster
//! for evidence and a software picture for the host (ADR-0057 §6).
//!
//! # Register map
//!
//! ```text
//! $02A/$02C VPOSW/VHPOSW   beam position, long field
//! $08E/$090 DIWSTRT/DIWSTOP guest display window
//! $100      BPLCON0        HIRES, SHRES, LACE
//! $1DC      BEAMCON0       programmable timing
//! ```
//!
//! # Behaviour and quirks
//!
//! 1. Take a fixed 4:3 window from the board standard, independent of
//!    guest writes. Use the normal display start ($81, $2C) and 320 low
//!    resolution dots by 256 PAL or 200 NTSC rasters. This is a presentation
//!    choice based on the playfield examples in \[1] (official), not a
//!    measurement of television overscan. The capture origin is Alice's
//!    slot 2. Lisa counts from slot 3, so add eight crystals to the
//!    horizontal coordinate on both short and long lines (model \[2]).
//! 2. Place the last occurrence of each raster at its numbered row.
//!    Undriven cells and missing rows are black, including the missing
//!    prefix after a cut. A span already measures time from its physical
//!    line origin. Applying the cut offset again would shift the picture.
//! 3. Only driven dots inside the window choose the grid. A black RGB
//!    sample counts, blanking does not. Mixed periods share whole cells
//!    down to one crystal. An entirely blank picture uses 320 columns.
//! 4. Pass both interlace parities through at field height. The host
//!    deinterlaces them (default bob). No previous picture, crop or colour
//!    conversion enters the machine or the canonical digest. See \[3].
//!
//! # Known unknowns
//!
//! The capture inherits Lisa's write delays (U-4902) and blanking phase
//! (U-4996). Presentation adds no timing correction.
//!
//! # References
//!
//! - \[1] Commodore-Amiga, *Amiga Hardware Reference Manual*, third
//!   edition, chapter 3, playfield hardware and the display window.
//! - \[2] `crates/top-aga/src/counter.rs:23-25`,
//!   `crates/top-aga/src/lisa/pipeline.rs:8-28`,
//!   `crates/top-machine-cd32/src/video.rs:26-45`.
//! - \[3] ADR-0005 §§3, 5 and ADR-0063 §§4–6.

use alloc::{vec, vec::Vec};
use core::{convert::Infallible, num::NonZeroU64, ops::Range};

use top_core::{
    RunOutcome, Slot, System,
    av::{Field, FieldWriter, PixelCode, SourceId, SourceLine, SourceSpan, VideoStandard},
    cd32::{Cd32, Cd32Ext, Machine, video},
};
use top_host_api::{FieldInfo, FrameRef, PixelFormat, Ratio, Time, VideoOut};
use top_time::{Cd32Standard, Cd32Timebase};

use crate::video::grid::CellGrid;

/// One cell per crystal at super-high resolution.
pub const MAX_WIDTH: u32 = 320 * 4;
/// Room for the host to weave two PAL fields.
pub const MAX_HEIGHT: u32 = 2 * PAL_ROWS;
/// Width and height on the television, in every dot mode.
pub const ASPECT: Ratio = Ratio {
    numerator: 4,
    denominator: NonZeroU64::new(3).unwrap(),
};

const PAL_ROWS: u32 = 256;
const NTSC_ROWS: u32 = 200;
const TOP: u16 = 0x2C;
const LEFT: u64 = 8 + 4 * 0x81;

/// Session-owned storage, sized once for the longest programmable
/// capture and the widest host field (ADR-0005 §5.1).
pub struct Video {
    lines: Vec<SourceLine>,
    spans: Vec<SourceSpan>,
    codes: Vec<PixelCode>,
    screen: Screen,
}

impl Default for Video {
    fn default() -> Self {
        Self {
            lines: vec![SourceLine::default(); video::FIELD_ROWS],
            spans: vec![SourceSpan::default(); video::FIELD_SPANS],
            codes: vec![PixelCode(0); video::FIELD_CODES],
            screen: Screen::default(),
        }
    }
}

impl Video {
    /// Advance to the predicted cut. Both views borrow the same interval
    /// until the next run. A partial picture retains its completeness flag
    /// and has no canonical digest.
    ///
    /// # Errors
    /// Propagates a rejected machine state, recovery slot or target.
    pub fn run_field(
        &mut self,
        system: &mut System<Cd32>,
        index: u64,
        recovery: &mut Slot<Machine>,
    ) -> Result<(Field<'_>, VideoOut<'_>), RunOutcome<Infallible>> {
        let writer = FieldWriter::new(&mut self.lines, &mut self.spans, &mut self.codes);
        let field = system.run_cd32_field(index, writer, recovery)?;
        let picture = self.screen.show(&field);
        Ok((field, picture))
    }
}

struct Screen {
    pixels: Vec<[u8; 4]>,
    info: Option<FieldInfo>,
}

impl Default for Screen {
    fn default() -> Self {
        Self {
            pixels: vec![[0; 4]; (MAX_WIDTH * PAL_ROWS) as usize],
            info: None,
        }
    }
}

impl Screen {
    fn show(&mut self, field: &Field<'_>) -> VideoOut<'_> {
        let info = field.info;
        let (standard, height) = match info.standard {
            VideoStandard::Pal => (Cd32Standard::Pal, PAL_ROWS),
            VideoStandard::Ntsc => (Cd32Standard::Ntsc, NTSC_ROWS),
            _ => return VideoOut::None,
        };
        let crystal = Cd32Timebase::new(standard).crystal();
        let window = LEFT * crystal..(LEFT + u64::from(MAX_WIDTH)) * crystal;

        // A changed total can return the beam to the same row before the
        // predicted cut. Select rows before computing the common grid.
        let mut rows = [None; PAL_ROWS as usize];
        let rows = &mut rows[..height as usize];
        for line in field.lines {
            let y = line.raster.checked_sub(TOP).map(usize::from);
            if let Some(row) = y.and_then(|y| rows.get_mut(y)) {
                *row = Some(line);
            }
        }
        let spans = |line: &SourceLine| {
            let first = line.first_span as usize;
            field.spans[first..first + line.span_count as usize]
                .iter()
                .copied()
        };
        let visible = rows
            .iter()
            .flatten()
            .copied()
            .flat_map(spans)
            .filter(|span| driven(span, field.codes, &window));
        let grid = CellGrid::new(visible, &window, 320, MAX_WIDTH);
        let width = grid.width();
        let pixels = &mut self.pixels[..(width * height) as usize];
        pixels.fill([0; 4]);
        for (row, line) in pixels.chunks_exact_mut(width as usize).zip(rows) {
            if let Some(line) = line {
                grid.paint(spans(line), field.codes, row, xrgb);
            }
        }
        self.info = Some(FieldInfo {
            index: info.index,
            start: Time::cd32(info.start),
            end: Time::cd32(info.end),
            parity: info.parity,
            aligned: info.aligned,
            start_cut: info.start_cut,
            complete: info.complete,
            standard: info.standard,
            aperture: info.aperture,
        });
        VideoOut::Software(FrameRef {
            pixels: pixels.as_flattened(),
            width,
            height,
            pitch: width * 4,
            format: PixelFormat::Xrgb8888,
            aspect: ASPECT,
            field: self.info.as_ref(),
        })
    }
}

/// A run can contain both blank and driven codes at the same period.
/// Only the intersection with the window matters for resolution.
fn driven(span: &SourceSpan, codes: &[PixelCode], window: &Range<u64>) -> bool {
    let index = |dot: u64| {
        let offset = u16::try_from(dot).unwrap_or(u16::MAX).min(span.count);
        span.first as usize + usize::from(offset)
    };
    let left = window.start.saturating_sub(span.start) / span.period;
    let right = window.end.saturating_sub(span.start).div_ceil(span.period);
    codes[index(left)..index(right)]
        .iter()
        .any(|code| !code.is_blank(SourceId::AgaLisa))
}

fn xrgb(code: PixelCode) -> [u8; 4] {
    let [r, g, b] = code.rgb_components(SourceId::AgaLisa).unwrap_or_default();
    u32::from_be_bytes([0, r, g, b]).to_ne_bytes()
}

#[cfg(test)]
#[path = "cd32_tests.rs"]
mod tests;
