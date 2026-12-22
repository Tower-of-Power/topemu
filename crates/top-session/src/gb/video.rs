// SPDX-License-Identifier: MPL-2.0
use alloc::{vec, vec::Vec};
use core::num::NonZeroU64;
use top_core::{
    System,
    av::{self, FieldWriter, PixelCode, SourceLine, SourceSpan},
    gb::{GB_PIXEL_BLANK, Gb, GbFrameBoundary, GbVideoStart},
};
use top_host_api::{FieldInfo, FrameRef, PcmBatch, PixelFormat, Ratio, Time};

use crate::FrameDigests;

pub(crate) const WIDTH: usize = 160;
pub(crate) const HEIGHT: usize = 144;
const CELLS: usize = WIDTH * HEIGHT;
pub(super) const NATIVE_HZ: NonZeroU64 = NonZeroU64::new(16_777_216).unwrap();
pub(super) const FIELD_TICKS: u64 = 280_896;
pub(super) const PCM_RATE: Ratio = ratio(48_000, 1);

pub(super) const fn ratio(numerator: u64, denominator: u64) -> Ratio {
    Ratio {
        numerator,
        denominator: match NonZeroU64::new(denominator) {
            Some(value) => value,
            None => NonZeroU64::MIN,
        },
    }
}

/// Four native shade colours ordered from light to dark, as RGB888.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum GbPalette {
    #[default]
    Green,
    PocketGrey,
    Custom([[u8; 3]; 4]),
}

/// LCD colour treatment for RGB555. Shade output uses the selected palette.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum GbLcdCorrection {
    #[default]
    Off,
    Cgb,
    Agb,
}

/// Where the picture sits when the cartridge runs on a GBA (ADR-0025 §5).
///
/// `Native` is the Game Boy's own 160×144 panel. The other two are the GBA's
/// 240×160 panel with the same picture centred at its native size, or stretched
/// to the full width. The player switches between them with `L` or `R`.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum GbScreen {
    #[default]
    Native,
    Centred,
    Stretched,
}

/// The GBA panel used by [`GbScreen::Centred`] and [`GbScreen::Stretched`].
const PANEL: (usize, usize) = (240, 160);

/// Integer presentation controls downstream of the canonical A/V digests.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct GbPresentation {
    pub palette: GbPalette,
    pub correction: GbLcdCorrection,
    /// Previous-frame weight in Q8, from 0 to 255.
    pub blend: u8,
    /// Pixels to remove from the left, top, right and bottom. Ignored on the
    /// GBA panel, which frames the whole picture.
    pub crop: [u8; 4],
    pub screen: GbScreen,
}

impl GbPresentation {
    fn source_crop(self) -> [usize; 4] {
        match self.screen {
            GbScreen::Native => self.crop.map(usize::from),
            GbScreen::Centred | GbScreen::Stretched => [0; 4],
        }
    }

    /// Size of the shown frame.
    pub(super) fn output_size(self) -> Option<(usize, usize)> {
        match self.screen {
            GbScreen::Native => self.bounds(),
            GbScreen::Centred | GbScreen::Stretched => Some(PANEL),
        }
    }

    pub(super) fn bounds(self) -> Option<(usize, usize)> {
        let [left, top, right, bottom] = self.source_crop();
        let width = WIDTH.checked_sub(left + right)?;
        let height = HEIGHT.checked_sub(top + bottom)?;
        (width != 0 && height != 0).then_some((width, height))
    }
}

#[derive(Clone)]
pub(super) struct Capture {
    pub(super) start: GbVideoStart,
    prefix: Option<av::FieldPrefix>,
    lines: Vec<SourceLine>,
    spans: Vec<SourceSpan>,
    codes: Vec<PixelCode>,
    pub(super) pcm: Pcm,
}

impl Capture {
    pub(super) fn new(start: GbVideoStart) -> Self {
        Self {
            start,
            prefix: None,
            // A logical frame is bounded to 70,224 dots. Even if every dot
            // starts a span, all emitted codes fit here.
            lines: vec![SourceLine::default(); 70_224],
            spans: vec![SourceSpan::default(); 70_224],
            codes: vec![PixelCode(0); 70_224],
            pcm: Pcm::default(),
        }
    }

    pub(super) fn reset(&mut self, start: GbVideoStart) {
        self.start = start;
        self.prefix = None;
        self.pcm.frames.clear();
        self.pcm.discontinuous = false;
    }

    pub(super) fn with_sink<R>(
        &mut self,
        f: impl FnOnce(&mut av::AvSink<'_, FieldWriter<'_>, Pcm>) -> R,
    ) -> R {
        let mut writer = FieldWriter::new(&mut self.lines, &mut self.spans, &mut self.codes);
        if let Some(prefix) = self.prefix {
            writer.resume(prefix);
        }
        let result = f(&mut av::AvSink {
            video: &mut writer,
            audio: &mut self.pcm,
        });
        self.prefix = Some(writer.prefix());
        result
    }

    pub(super) fn seal(
        &mut self,
        system: &System<Gb>,
        boundary: GbFrameBoundary,
        picture: Option<(&mut Picture, usize)>,
        hash: bool,
    ) -> Option<FrameDigests> {
        let mut writer = FieldWriter::new(&mut self.lines, &mut self.spans, &mut self.codes);
        if let Some(prefix) = self.prefix {
            writer.resume(prefix);
        }
        let field = self.start.finish(system, writer);
        if let Some((picture, opening_x)) = picture {
            picture.read(&field, boundary.blanked, opening_x);
        }
        if !hash || self.pcm.discontinuous {
            return None;
        }
        Some(FrameDigests {
            vid2: field.digest()?,
            aud1: av::audio_digest(self.pcm.first, &self.pcm.frames)?,
        })
    }
}

#[derive(Clone, Default)]
pub(super) struct Pcm {
    first: u64,
    frames: Vec<[i16; 2]>,
    discontinuous: bool,
}

impl Pcm {
    pub(super) fn deliver(&self, out: &mut dyn top_host_api::AudioSink) {
        if !self.frames.is_empty() {
            out.push(PcmBatch {
                first: self.first,
                rate: PCM_RATE,
                frames: &self.frames,
            });
        }
    }
}

impl av::AudioSink for Pcm {
    fn push(&mut self, batch: av::PcmBatch<'_>) {
        if self.frames.is_empty() {
            self.first = batch.first;
        }
        self.discontinuous |= batch.first != self.first + self.frames.len() as u64;
        self.frames.extend_from_slice(batch.frames);
    }
}

pub(super) struct Picture {
    codes: Vec<PixelCode>,
    info: Option<FieldInfo>,
}

impl Picture {
    pub(super) fn new() -> Self {
        Self {
            codes: vec![GB_PIXEL_BLANK; CELLS],
            info: None,
        }
    }

    fn read(&mut self, field: &av::Field<'_>, blanked: bool, opening_x: usize) {
        let info = field.info;
        self.info = Some(FieldInfo {
            index: info.index,
            start: Time::gb(info.start),
            end: Time::gb(info.end),
            parity: info.parity,
            aligned: info.aligned,
            start_cut: info.start_cut,
            complete: info.complete,
            standard: info.standard,
            aperture: info.aperture,
        });
        if blanked {
            self.codes.fill(GB_PIXEL_BLANK);
            return;
        }
        let skip_prefill = opening_x == 0 && field.lines.len() == HEIGHT;
        if !skip_prefill {
            self.codes.fill(GB_PIXEL_BLANK);
        }
        let mut written = [false; HEIGHT];
        for (i, line) in field.lines.iter().enumerate() {
            let y = usize::from(line.raster);
            if y >= HEIGHT {
                continue;
            }
            // The PPU supplies pixels in FIFO output order. Fetch stalls
            // change their timestamps without adding panel pixels.
            let mut x = if i == 0 { opening_x } else { 0 };
            debug_assert!(!skip_prefill || x == 0);
            let first = line.first_span as usize;
            for span in &field.spans[first..first + line.span_count as usize] {
                let first = span.first as usize;
                let span_codes = &field.codes[first..first + usize::from(span.count)];
                if x == 0 && span_codes.len() == WIDTH {
                    self.codes[y * WIDTH..(y + 1) * WIDTH].copy_from_slice(span_codes);
                    x = WIDTH;
                } else {
                    for &code in span_codes {
                        if x < WIDTH {
                            self.codes[y * WIDTH + x] = code;
                            x += 1;
                        }
                    }
                }
            }
            if skip_prefill && x < WIDTH {
                self.codes[y * WIDTH + x..(y + 1) * WIDTH].fill(GB_PIXEL_BLANK);
            }
            written[y] = true;
        }
        if skip_prefill {
            for (y, &was_written) in written.iter().enumerate() {
                if !was_written {
                    self.codes[y * WIDTH..(y + 1) * WIDTH].fill(GB_PIXEL_BLANK);
                }
            }
        }
    }
}

#[derive(Default)]
pub(super) struct Display {
    history: Vec<[u8; 3]>,
    pixels: Vec<u8>,
    /// The GBA panel around `pixels`, when the picture is shown on one.
    panel: Vec<u8>,
    info: Option<FieldInfo>,
}

impl Display {
    pub(super) fn invalidate(&mut self) {
        self.history.clear();
        self.info = None;
    }

    pub(super) fn compose(&mut self, picture: &Picture, settings: GbPresentation, remember: bool) {
        let [left, top, _, _] = settings.source_crop();
        let Some((width, height)) = settings.bounds() else {
            return;
        };
        let blend = remember && self.history.len() == CELLS;
        let palette = match settings.palette {
            GbPalette::Green => [[155, 188, 15], [139, 172, 15], [48, 98, 48], [15, 56, 15]],
            GbPalette::PocketGrey => [[224, 224, 224], [168, 168, 168], [88, 88, 88], [32, 32, 32]],
            GbPalette::Custom(palette) => palette,
        };
        let packed_palette: [[u8; 4]; 4] = palette.map(pack_xrgb);
        let packed_blank = pack_xrgb([255, 255, 255]);
        let dmg_tag = top_core::gb::dmg_shade_pixel(0).0;
        self.pixels.resize(width * height * 4, 0);
        if blend {
            let mut out = self.pixels.chunks_exact_mut(4);
            for y in top..top + height {
                let row = y * WIDTH;
                for x in left..left + width {
                    let index = row + x;
                    let current =
                        colour_with_palette(picture.codes[index], palette, settings.correction);
                    let rgb = mix(current, self.history[index], settings.blend);
                    if let Some(dst) = out.next() {
                        dst.copy_from_slice(&pack_xrgb(rgb));
                    }
                }
            }
        } else if left == 0 && top == 0 && width == WIDTH && height == HEIGHT {
            for (dst, &code) in self.pixels.chunks_exact_mut(4).zip(&picture.codes) {
                let px = if (code.0 & !3) == dmg_tag {
                    packed_palette[(code.0 & 3) as usize]
                } else if code == GB_PIXEL_BLANK {
                    packed_blank
                } else {
                    pack_xrgb(colour_with_palette(code, palette, settings.correction))
                };
                dst.copy_from_slice(&px);
            }
        } else {
            let mut out = self.pixels.chunks_exact_mut(4);
            for y in top..top + height {
                let row = y * WIDTH;
                for &code in &picture.codes[row + left..row + left + width] {
                    if let Some(dst) = out.next() {
                        let px = if (code.0 & !3) == dmg_tag {
                            packed_palette[(code.0 & 3) as usize]
                        } else if code == GB_PIXEL_BLANK {
                            packed_blank
                        } else {
                            pack_xrgb(colour_with_palette(code, palette, settings.correction))
                        };
                        dst.copy_from_slice(&px);
                    }
                }
            }
        }
        self.history.clear();
        if remember && settings.blend != 0 {
            self.history.extend(
                picture
                    .codes
                    .iter()
                    .map(|&code| colour_with_palette(code, palette, settings.correction)),
            );
        }
        self.info = picture.info;
        self.frame_panel(settings.screen);
    }

    /// Place the composed 160×144 picture on the black GBA panel. Stretching
    /// repeats every other column (nearest neighbour, 160 to 240). The
    /// hardware's own column pattern is not measured (U-2643).
    fn frame_panel(&mut self, screen: GbScreen) {
        let width = match screen {
            GbScreen::Native => return,
            GbScreen::Centred => WIDTH,
            GbScreen::Stretched => PANEL.0,
        };
        let (panel_width, panel_height) = PANEL;
        let (left, top) = ((panel_width - width) / 2, (panel_height - HEIGHT) / 2);
        self.panel.clear();
        self.panel.resize(panel_width * panel_height * 4, 0);
        for (y, source) in self.pixels.chunks_exact(WIDTH * 4).enumerate() {
            let start = ((top + y) * panel_width + left) * 4;
            let row = &mut self.panel[start..start + width * 4];
            for (x, pixel) in row.chunks_exact_mut(4).enumerate() {
                let from = x * WIDTH / width * 4;
                pixel.copy_from_slice(&source[from..from + 4]);
            }
        }
    }

    #[cfg(test)]
    fn pixels_panel(&self, at: usize) -> [u8; 4] {
        core::array::from_fn(|i| self.panel[at + i])
    }

    pub(super) fn frame(&self, settings: GbPresentation) -> Option<FrameRef<'_>> {
        let info = self.info.as_ref()?;
        let (width, height) = settings.output_size()?;
        let pixels = match settings.screen {
            GbScreen::Native => &self.pixels,
            GbScreen::Centred | GbScreen::Stretched => &self.panel,
        };
        Some(FrameRef {
            pixels,
            width: u32::try_from(width).ok()?,
            height: u32::try_from(height).ok()?,
            pitch: u32::try_from(width * 4).ok()?,
            format: PixelFormat::Xrgb8888,
            aspect: ratio(width as u64, height as u64),
            field: Some(info),
        })
    }
}

#[inline]
fn pack_xrgb([r, g, b]: [u8; 3]) -> [u8; 4] {
    ((u32::from(r) << 16) | (u32::from(g) << 8) | u32::from(b)).to_ne_bytes()
}

fn mix(current: [u8; 3], previous: [u8; 3], weight: u8) -> [u8; 3] {
    let w = u16::from(weight);
    core::array::from_fn(|i| {
        ((u16::from(current[i]) * (256 - w) + u16::from(previous[i]) * w + 128) >> 8).to_le_bytes()
            [0]
    })
}

#[inline]
fn colour_with_palette(
    code: PixelCode,
    palette: [[u8; 3]; 4],
    correction: GbLcdCorrection,
) -> [u8; 3] {
    if code == GB_PIXEL_BLANK {
        return [255; 3];
    }
    if code.0 & (1 << 16) == 0 {
        return palette[(code.0 & 3) as usize];
    }
    let [r, g, b] = [code.0 & 31, (code.0 >> 5) & 31, (code.0 >> 10) & 31];
    // Integer presentation matrices. The coefficients for each channel
    // sum to 32 and preserve black and white.
    let rgb = match correction {
        GbLcdCorrection::Off => [32 * r, 32 * g, 32 * b],
        GbLcdCorrection::Cgb => [
            26 * r + 4 * g + 2 * b,
            24 * g + 8 * b,
            6 * r + 4 * g + 22 * b,
        ],
        GbLcdCorrection::Agb => [
            28 * r + 3 * g + b,
            2 * r + 27 * g + 3 * b,
            4 * r + 3 * g + 25 * b,
        ],
    };
    rgb.map(|channel| ((channel * 255 + 496) / 992).to_le_bytes()[0])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn integer_blending_rounds_and_invalidation_drops_the_previous_frame() {
        assert_eq!(mix([0, 0, 255], [255, 0, 0], 128), [128, 0, 128]);
        let mut display = Display::default();
        let mut picture = Picture::new();
        let settings = GbPresentation {
            palette: GbPalette::Custom([[0; 3]; 4]),
            blend: 128,
            ..GbPresentation::default()
        };
        display.compose(&picture, settings, true);
        picture.codes.fill(top_core::gb::dmg_shade_pixel(0));
        display.compose(&picture, settings, true);
        assert_eq!(&display.pixels[..4], &0x0080_8080_u32.to_ne_bytes());
        display.invalidate();
        display.compose(&picture, settings, true);
        assert_eq!(&display.pixels[..4], &[0; 4]);
    }

    #[test]
    fn gba_panel_centres_or_stretches_the_whole_picture() {
        let mut picture = Picture::new();
        // Column 0 is white (blank), column 1 is the darkest custom shade.
        for y in 0..HEIGHT {
            picture.codes[y * WIDTH + 1] = top_core::gb::dmg_shade_pixel(3);
        }
        let mut settings = GbPresentation {
            palette: GbPalette::Custom([[9; 3], [9; 3], [9; 3], [7; 3]]),
            screen: GbScreen::Centred,
            crop: [8; 4],
            ..GbPresentation::default()
        };
        assert_eq!(settings.output_size(), Some((240, 160)));
        let at = |display: &Display, x: usize, y: usize| {
            let i = (y * 240 + x) * 4;
            u32::from_ne_bytes(display.pixels_panel(i))
        };
        let mut display = Display::default();
        display.compose(&picture, settings, false);
        // 40 columns and 8 rows of black border around 160×144.
        assert_eq!(at(&display, 39, 8), 0);
        assert_eq!(at(&display, 40, 7), 0);
        assert_eq!(at(&display, 40, 8), 0x00ff_ffff);
        assert_eq!(at(&display, 41, 8), 0x0007_0707);
        assert_eq!(at(&display, 200, 151), 0);
        settings.screen = GbScreen::Stretched;
        display.compose(&picture, settings, false);
        // Output columns 0 and 1 read source column 0, column 2 reads 1.
        assert_eq!(at(&display, 1, 8), 0x00ff_ffff);
        assert_eq!(at(&display, 2, 8), 0x0007_0707);
        assert_eq!(at(&display, 239, 151), 0x00ff_ffff);
        assert_eq!(at(&display, 0, 152), 0);
    }
}
