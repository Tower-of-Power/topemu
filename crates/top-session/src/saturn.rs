// SPDX-License-Identifier: MPL-2.0
//! Saturn television window (ADR-0056 §5 and ADR-0063 §§4–5).
//!
//! The machine numbers the display area from its top border. Show the
//! first 240 rasters for NTSC or 288 for PAL, including driven black. Leave
//! the sync and porch samples in the canonical field. A television displays
//! that window at 4:3 (presentation choice) in all four horizontal modes.
//! The usual width is the number of driven dots. For mixed rows, repeat
//! dots on the common grid, sampling at cell centres if it exceeds 704.
//! Keep the field metadata for the shared deinterlacer.

use alloc::{vec, vec::Vec};
use core::num::NonZeroU64;

use top_core::av::{Field, PixelCode, SourceId, SourceLine, VideoStandard};
use top_host_api::{FieldInfo as HostField, FrameRef, PixelFormat, Ratio, Time};

/// Largest native width and largest woven picture (two PAL fields).
pub const MAX_WIDTH: u32 = 704;
pub const MAX_HEIGHT: u32 = 576;
pub const ASPECT: Ratio = Ratio {
    numerator: 4,
    denominator: NonZeroU64::new(3).unwrap(),
};

/// Storage for the current field, reusable across mode changes.
pub struct Screen {
    pixels: Vec<u8>,
    info: Option<HostField>,
}

impl Default for Screen {
    fn default() -> Self {
        Self {
            pixels: vec![0; (MAX_WIDTH * MAX_HEIGHT / 2 * 4) as usize],
            info: None,
        }
    }
}

impl Screen {
    /// Resolve a native field without scaling between fields or weaving.
    /// Returns `None` for another source, a damaged capture or a standard
    /// that the Saturn does not generate.
    pub fn show(&mut self, field: &Field<'_>) -> Option<FrameRef<'_>> {
        if field.source != SourceId::SaturnVdp2 || !field.info.complete {
            return None;
        }
        let height = match field.info.standard {
            VideoStandard::Ntsc => 240,
            VideoStandard::Pal => 288,
            _ => return None,
        };
        let visible = || {
            field
                .lines
                .iter()
                .filter(|line| u32::from(line.raster) < height)
        };
        let mut width = 0_u32;
        for line in visible() {
            let count = u32::try_from(driven(field, line)?.len()).ok()?;
            if count > MAX_WIDTH {
                return None;
            }
            let narrow = width.min(count);
            let wide = width.max(count);
            width = if narrow == 0 || wide % narrow == 0 {
                wide
            } else {
                MAX_WIDTH
            };
        }
        if width == 0 {
            return None;
        }
        let pitch = width * 4;
        let pixels = &mut self.pixels[..(pitch * height) as usize];
        pixels.fill(0);
        for line in visible() {
            let start = usize::from(line.raster) * pitch as usize;
            let row = &mut pixels[start..start + pitch as usize];
            let dots = driven(field, line)?;
            if dots.is_empty() {
                continue;
            }
            for (x, pixel) in row.chunks_exact_mut(4).enumerate() {
                let dot = (2 * x + 1) * dots.len() / (2 * width as usize);
                let [r, g, b] = dots[dot].rgb_components(field.source)?;
                pixel.copy_from_slice(&u32::from_be_bytes([0, r, g, b]).to_ne_bytes());
            }
        }
        let info = field.info;
        self.info = Some(HostField {
            index: info.index,
            start: Time::saturn(info.start),
            end: Time::saturn(info.end),
            parity: info.parity,
            aligned: info.aligned,
            start_cut: info.start_cut,
            complete: info.complete,
            standard: info.standard,
            aperture: info.aperture,
        });
        Some(FrameRef {
            pixels,
            width,
            height,
            pitch,
            format: PixelFormat::Xrgb8888,
            aspect: ASPECT,
            field: self.info.as_ref(),
        })
    }
}

/// One span per raster, including horizontal blanking at both ends.
fn driven<'a>(field: &'a Field<'_>, line: &SourceLine) -> Option<&'a [PixelCode]> {
    if line.span_count != 1 {
        return None;
    }
    let span = field.spans.get(line.first_span as usize)?;
    let start = span.first as usize;
    let codes = field
        .codes
        .get(start..start.checked_add(usize::from(span.count))?)?;
    let driven = |code: &PixelCode| !code.is_blank(field.source);
    let Some(left) = codes.iter().position(driven) else {
        return Some(&[]);
    };
    Some(&codes[left..=codes.iter().rposition(driven)?])
}

#[cfg(test)]
mod tests {
    use super::*;
    use top_core::av::{Aperture, FieldInfo, FieldWriter, FrameSink, Parity, SourceSpan, Span};

    const SOURCE: SourceId = SourceId::SaturnVdp2;
    const BLANK: PixelCode = PixelCode::rgb888(SOURCE, None);
    const BLACK: PixelCode = PixelCode::rgb888(SOURCE, Some([0; 3]));
    const RED: PixelCode = PixelCode::rgb888(SOURCE, Some([248, 0, 0]));

    #[test]
    fn blank_rows_do_not_change_the_grid_of_mixed_widths() {
        let mut screen = Screen::default();
        for (second, width) in [(640, 640), (352, 704)] {
            let mut lines = [SourceLine::default(); 3];
            let mut spans = [SourceSpan::default(); 3];
            let mut codes = [BLANK; 1024];
            let mut writer = FieldWriter::new(&mut lines, &mut spans, &mut codes);
            let mut dots = [BLACK; 640];
            dots[0] = RED;
            for (raster, row) in [(0, &dots[..320]), (1, &[BLANK][..]), (2, &dots[..second])] {
                let start = u64::from(raster) * 4000;
                let span = Span {
                    raster,
                    start,
                    period: if row.len() == 640 { 2 } else { 4 },
                };
                writer.raster_span(start, span, row);
            }
            let mut field = writer.finish(FieldInfo {
                index: 1,
                complete: true,
                aperture: Aperture::FullRaster,
                standard: VideoStandard::Ntsc,
                start: 0,
                end: 12_000,
                parity: Parity::Progressive,
                aligned: true,
                start_cut: None,
            });
            field.source = SOURCE;
            let frame = screen.show(&field).unwrap();
            assert_eq!(frame.width, width);
            let red = 0x00F8_0000_u32.to_ne_bytes();
            assert_eq!(&frame.pixels[..4], &red);
            assert_eq!(&frame.pixels[4..8], &red);
            assert_eq!(&frame.pixels[8..12], &[0; 4]);
            let pitch = frame.pitch as usize;
            assert!(frame.pixels[pitch..2 * pitch].iter().all(|&b| b == 0));
        }
    }

    #[test]
    fn native_widths_keep_the_television_window_and_field_parity() {
        let mut screen = Screen::default();
        for (width, standard, parity, height) in [
            (320, VideoStandard::Ntsc, Parity::Progressive, 240),
            (352, VideoStandard::Pal, Parity::Progressive, 288),
            (640, VideoStandard::Ntsc, Parity::Even, 240),
            (704, VideoStandard::Pal, Parity::Odd, 288),
        ] {
            let mut lines = [SourceLine::default(); 2];
            let mut spans = [SourceSpan::default(); 2];
            let mut codes = [BLANK; 2 * 910];
            let mut writer = FieldWriter::new(&mut lines, &mut spans, &mut codes);
            let mut dots = [BLACK; 910];
            let count = width as usize;
            dots[0] = BLANK;
            dots[1] = RED;
            dots[count + 1] = BLANK;
            // Last visible row, then the first outside the window.
            for (raster, start) in [(height - 1, 0), (height, 4000)] {
                let span = Span {
                    raster,
                    start,
                    period: 4,
                };
                writer.raster_span(start, span, &dots[..count + 2]);
            }
            let mut field = writer.finish(FieldInfo {
                index: 3,
                complete: true,
                aperture: Aperture::FullRaster,
                standard,
                start: 0,
                end: 8000,
                parity,
                aligned: true,
                start_cut: None,
            });
            field.source = SOURCE;
            let frame = screen.show(&field).unwrap();
            assert_eq!(frame.width, width);
            assert_eq!(frame.height, u32::from(height));
            assert_eq!(frame.aspect, ASPECT);
            assert_eq!(frame.field.unwrap().parity, parity);
            assert_eq!(frame.field.unwrap().end, Time::saturn(8000));
            let last = frame.pixels.len() - frame.pitch as usize;
            assert_eq!(
                &frame.pixels[last..last + 4],
                &0x00F8_0000_u32.to_ne_bytes()
            );
            assert!(frame.pixels[..last].iter().all(|&byte| byte == 0));
            field.info.complete = false;
            assert!(screen.show(&field).is_none());
        }
    }
}
