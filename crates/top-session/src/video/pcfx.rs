// SPDX-License-Identifier: MPL-2.0
//! Canonical PC-FX projection. Only the RGB surface is woven; VID2 hashes the
//! original YUV field in raster order.

use alloc::{vec, vec::Vec};

use core::num::NonZeroU64;
use top_core::{
    av::{Field, Parity, SourceId, pcfx::PcfxSample},
    pcfx::huc6261::Yuv,
};
use top_host_api::{FieldInfo, FrameRef, PixelFormat, Ratio, Time};

use super::{PIXEL_BYTES, paint};

const WIDTH: usize = 1024;
const ROWS: usize = 240;
const CLOCK: u64 = top_core::pcfx::PCFX_CLOCK_TICKS;
const PITCH: usize = WIDTH * PIXEL_BYTES;
const ASPECT_WOVEN: NonZeroU64 = NonZeroU64::new(8).unwrap();
const ASPECT_PROGRESSIVE: NonZeroU64 = NonZeroU64::new(16).unwrap();

/// Retained native PC-FX picture, fed with fields from the PC-FX frame runner.
pub struct PcfxSurface {
    pixels: Vec<u8>,
    woven: bool,
    field: Option<FieldInfo>,
}

impl Default for PcfxSurface {
    fn default() -> Self {
        Self {
            pixels: vec![0; PITCH * 2 * ROWS],
            woven: false,
            field: None,
        }
    }
}

impl PcfxSurface {
    /// Update the rows carried in this field. The other parity stays visible.
    pub fn resolve(&mut self, field: &Field<'_>) -> FrameRef<'_> {
        let parity = match field.info.parity {
            Parity::Progressive => None,
            Parity::Even => Some(0),
            Parity::Odd => Some(1),
        };
        if self.woven != parity.is_some() {
            self.pixels.fill(0);
            self.woven = parity.is_some();
        }
        let period = usize::try_from(CLOCK).unwrap_or(1);
        let lines = if field.source == SourceId::PcfxMixer {
            field.lines
        } else {
            &[]
        };
        for line in lines {
            let Some(y) = usize::from(line.raster)
                .checked_sub(22)
                .filter(|&y| y < ROWS)
            else {
                continue;
            };
            let y = parity.map_or(y, |field| 2 * y + field);
            let row = &mut self.pixels[y * PITCH..][..PITCH];
            row.fill(0);
            let Some(spans) = field.spans.get(
                line.first_span as usize..line.first_span.saturating_add(line.span_count) as usize,
            ) else {
                continue;
            };
            for span in spans {
                let (Ok(left), Ok(dot)) =
                    (usize::try_from(span.start), usize::try_from(span.period))
                else {
                    continue;
                };
                if dot != period && dot != 4 * period {
                    continue;
                }
                let first = span.first as usize;
                let Some(codes) = field
                    .codes
                    .get(first..first.saturating_add(usize::from(span.count)))
                else {
                    continue;
                };
                let end = left.saturating_add(dot * codes.len());
                paint(
                    row,
                    super::Colour::Pcfx,
                    codes,
                    left,
                    dot,
                    period,
                    super::cells(left, period).min(WIDTH)..super::cells(end, period).min(WIDTH),
                );
            }
        }
        let height = if self.woven { 480 } else { 240 };
        self.field = Some(FieldInfo {
            index: field.info.index,
            start: Time::pcfx(field.info.start),
            end: Time::pcfx(field.info.end),
            parity: field.info.parity,
            aligned: field.info.aligned,
            start_cut: field.info.start_cut,
            complete: field.info.complete,
            standard: field.info.standard,
            aperture: field.info.aperture,
        });
        FrameRef {
            pixels: &self.pixels[..PITCH * height],
            width: 1024,
            height: if self.woven { 480 } else { 240 },
            pitch: 4096,
            format: PixelFormat::Xrgb8888,
            aspect: Ratio {
                numerator: 5,
                denominator: if self.woven {
                    ASPECT_WOVEN
                } else {
                    ASPECT_PROGRESSIVE
                },
            },
            field: self.field.as_ref(),
        }
    }
}

pub(super) fn rgb(code: top_host_api::PixelCode) -> [u8; 4] {
    let Some(PcfxSample::Yuv([y, u, v])) = PcfxSample::decode(top_core::av::PixelCode(code.0))
    else {
        return [0; 4];
    };
    let [red, green, blue] = Yuv::new(y, u, v).to_rgb();
    u32::from_be_bytes([0, red, green, blue]).to_ne_bytes()
}

#[cfg(test)]
mod tests {
    use super::*;
    use top_core::av::{Aperture, SourceLine, SourceSpan, VideoStandard};

    #[test]
    fn holds_slow_samples_and_weaves_odd_and_even_rows() {
        let progressive = Field {
            info: top_core::av::FieldInfo {
                index: 0,
                complete: true,
                aperture: Aperture::FullRaster,
                standard: VideoStandard::Ntsc,
                start: 0,
                end: 100,
                parity: Parity::Progressive,
                aligned: true,
                start_cut: None,
            },
            source: SourceId::PcfxMixer,
            lines: &[SourceLine {
                raster: 22,
                origin: 0,
                first_span: 0,
                span_count: 1,
            }],
            spans: &[SourceSpan {
                start: 0,
                period: 4 * CLOCK,
                count: 2,
                first: 0,
            }],
            codes: &[
                PcfxSample::Yuv([20, 128, 128]).encode(),
                PcfxSample::Yuv([40, 128, 128]).encode(),
            ],
            select: &[],
        };
        let mut surface = PcfxSurface::default();
        let frame = surface.resolve(&progressive);
        assert_eq!(
            (frame.width, frame.height, frame.aspect.denominator.get()),
            (1024, 240, 16)
        );
        assert_eq!(frame.pixels[..16], 0x0014_1414_u32.to_ne_bytes().repeat(4));
        assert_eq!(frame.pixels[16..20], 0x0028_2828_u32.to_ne_bytes());

        let mut even = progressive;
        even.info.parity = Parity::Even;
        surface.resolve(&even);
        let mut odd = even;
        odd.info.parity = Parity::Odd;
        odd.spans = &[SourceSpan {
            start: 0,
            period: CLOCK,
            count: 2,
            first: 0,
        }];
        let odd_codes = [
            PcfxSample::Yuv([60, 128, 128]).encode(),
            PcfxSample::Blank.encode(),
        ];
        odd.codes = &odd_codes;
        let frame = surface.resolve(&odd);
        assert_eq!(
            (frame.width, frame.height, frame.aspect.denominator.get()),
            (1024, 480, 8)
        );
        assert_eq!(frame.pixels[..4], 0x0014_1414_u32.to_ne_bytes());
        assert_eq!(
            frame.pixels[PITCH..PITCH + 4],
            0x003c_3c3c_u32.to_ne_bytes()
        );
        assert_eq!(frame.pixels[PITCH + 4..PITCH + 8], [0; 4]);
    }
}
