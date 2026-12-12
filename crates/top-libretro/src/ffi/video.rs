// SPDX-License-Identifier: MPL-2.0
use top_host_api::{AvInfo, FieldInfo, FrameRef, Parity, PixelFormat, Ratio};
use top_libretro_abi as abi;

use super::Environment;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Interlace {
    Bob,
    Weave,
    Single,
}

impl From<Option<&str>> for Interlace {
    fn from(value: Option<&str>) -> Self {
        match value {
            Some("weave") => Self::Weave,
            Some("single") => Self::Single,
            _ => Self::Bob,
        }
    }
}

#[allow(clippy::cast_precision_loss)] // This is the libretro timing boundary.
fn ratio(ratio: Ratio) -> f64 {
    ratio.numerator as f64 / ratio.denominator.get() as f64
}

#[allow(clippy::cast_possible_truncation)] // The ABI gives geometry one float.
pub fn av(info: AvInfo) -> abi::SystemAvInfo {
    abi::SystemAvInfo {
        geometry: abi::GameGeometry {
            base_width: info.width,
            base_height: info.height,
            max_width: info.max_width,
            max_height: info.max_height,
            aspect_ratio: ratio(info.aspect) as f32,
        },
        timing: abi::SystemTiming {
            fps: ratio(info.fps),
            sample_rate: ratio(info.sample_rate),
        },
    }
}

pub fn negotiate(environment: Environment) -> PixelFormat {
    for (format, mut raw) in [
        (PixelFormat::Xrgb8888, abi::RETRO_PIXEL_FORMAT_XRGB8888),
        (PixelFormat::Rgb565, abi::RETRO_PIXEL_FORMAT_RGB565),
    ] {
        if environment.call(abi::RETRO_ENVIRONMENT_SET_PIXEL_FORMAT, &mut raw) {
            return format;
        }
    }
    PixelFormat::Rgb1555
}

/// The frontend may suppress video or audio for this run.
pub fn enabled(environment: Environment) -> i32 {
    let mut flags = 0i32;
    if !environment.call(abi::RETRO_ENVIRONMENT_GET_AUDIO_VIDEO_ENABLE, &mut flags) {
        flags = abi::RETRO_AV_ENABLE_VIDEO | abi::RETRO_AV_ENABLE_AUDIO;
    }
    flags
}

struct Previous {
    field: FieldInfo,
    width: u32,
    height: u32,
    pitch: u32,
    pixels: Vec<u8>,
}

impl Previous {
    fn matching(&self, frame: FrameRef<'_>, field: FieldInfo) -> bool {
        field.aligned
            && field.complete
            && self.field.aligned
            && self.field.complete
            && self.field.index.wrapping_add(1) == field.index
            && self.field.parity != field.parity
            && self.field.standard == field.standard
            && self.width == frame.width
            && self.height.abs_diff(frame.height) <= 1
            && self.pitch == frame.pitch
    }
}

#[derive(Default)]
pub struct Presenter {
    previous: Option<Previous>,
    interlaced: Vec<u8>,
}

impl Presenter {
    /// Keep field history unfiltered. Sample adjacent native rows (two output
    /// rows apart after Bob/Weave) so duplication cannot confirm a pattern.
    pub fn prepare<'a>(
        &'a mut self,
        filter: &'a mut top_gfx::dither::Filter,
        frame: FrameRef<'a>,
        mode: Interlace,
        mut settings: top_gfx::dither::Dither,
    ) -> FrameRef<'a> {
        let native_height = frame.height;
        let frame = self.deinterlace(frame, mode);
        settings.row_step = if frame.height == native_height { 1 } else { 2 };
        filter
            .apply(frame, settings.for_cpu(frame.width, frame.height))
            .unwrap_or(frame)
    }

    pub fn invalidate(&mut self) {
        self.previous = None;
    }

    pub fn deinterlace<'a>(&'a mut self, mut frame: FrameRef<'a>, mode: Interlace) -> FrameRef<'a> {
        let Some(field) = frame
            .field
            .copied()
            .filter(|info| info.parity != Parity::Progressive)
        else {
            self.invalidate();
            return frame;
        };
        if mode == Interlace::Single {
            self.invalidate();
            return frame;
        }

        let old = self
            .previous
            .as_ref()
            .filter(|old| mode == Interlace::Weave && old.matching(frame, field));
        let pitch = frame.width as usize * 4;
        self.interlaced.resize(pitch * frame.height as usize * 2, 0);
        let parity = usize::from(field.parity == Parity::Odd);
        for (y, pair) in self.interlaced.chunks_exact_mut(pitch * 2).enumerate() {
            let at = y * frame.pitch as usize;
            let current = &frame.pixels[at..at + pitch];
            let past = old.and_then(|old| {
                // A longer field adds a row at the top of the aperture.
                let y = (y + old.height as usize).checked_sub(frame.height as usize)?;
                let at = y * old.pitch as usize;
                old.pixels.get(at..at + pitch)
            });
            let (top, bottom) = pair.split_at_mut(pitch);
            let (own, other) = if parity == 0 {
                (top, bottom)
            } else {
                (bottom, top)
            };
            own.copy_from_slice(current);
            other.copy_from_slice(past.unwrap_or(current));
        }
        if mode == Interlace::Weave && field.aligned && field.complete {
            let mut pixels = self.previous.take().map_or_else(Vec::new, |old| old.pixels);
            pixels.clear();
            pixels.extend_from_slice(frame.pixels);
            self.previous = Some(Previous {
                field,
                width: frame.width,
                height: frame.height,
                pitch: frame.pitch,
                pixels,
            });
        } else {
            self.invalidate();
        }
        frame.pixels = &self.interlaced;
        frame.pitch = frame.width * 4;
        frame.height *= 2;
        frame
    }

    // Keep conversion after deinterlacing, and use the incoming pitch rather
    // than treating a cropped or padded XRGB8888 frame as tightly packed.
    pub fn deliver(
        packed: &mut Vec<u16>,
        callback: abi::VideoRefresh,
        frame: FrameRef<'_>,
        format: PixelFormat,
    ) {
        let (data, pitch) = match format {
            PixelFormat::Xrgb8888 => (frame.pixels.as_ptr().cast(), frame.pitch as usize),
            PixelFormat::Rgb565 | PixelFormat::Rgb1555 => {
                let rgb565 = format == PixelFormat::Rgb565;
                packed.clear();
                for row in frame
                    .pixels
                    .chunks(frame.pitch as usize)
                    .take(frame.height as usize)
                {
                    packed.extend(row[..frame.width as usize * 4].chunks_exact(4).map(|p| {
                        let word = u32::from_ne_bytes([p[0], p[1], p[2], p[3]]);
                        let red = (word >> 19) & 31;
                        let blue = (word >> 3) & 31;
                        let pixel = if rgb565 {
                            (red << 11) | (((word >> 10) & 63) << 5) | blue
                        } else {
                            (red << 10) | (((word >> 11) & 31) << 5) | blue
                        };
                        u16::try_from(pixel).unwrap_or_default()
                    }));
                }
                (packed.as_ptr().cast(), frame.width as usize * 2)
            }
        };
        // SAFETY: data covers the advertised rows of native-endian pixels
        // and remains live through the synchronous callback.
        unsafe { callback(data, frame.width, frame.height, pitch) };
    }
}

#[cfg(test)]
mod dither_tests {
    use super::*;
    use top_gfx::dither::{Dither, Filter, Mode};
    use top_host_api::{Aperture, Time, VideoStandard};

    fn field(index: u64) -> FieldInfo {
        FieldInfo {
            index,
            start: Time::md(index),
            end: Time::md(index + 1),
            parity: if index % 2 == 0 {
                Parity::Even
            } else {
                Parity::Odd
            },
            aligned: true,
            start_cut: None,
            complete: true,
            standard: VideoStandard::Ntsc,
            aperture: Aperture::FullRaster,
        }
    }
    fn frame<'a>(pixels: &'a [u8], info: &'a FieldInfo) -> FrameRef<'a> {
        FrameRef {
            pixels,
            width: 12,
            height: 3,
            pitch: 48,
            format: PixelFormat::Xrgb8888,
            aspect: Ratio {
                numerator: 4,
                denominator: std::num::NonZeroU64::new(3).unwrap(),
            },
            field: Some(info),
        }
    }
    fn pixels(single_row: bool) -> Vec<u8> {
        (0..3)
            .flat_map(|y| {
                (0..12).flat_map(move |x| {
                    (if (!single_row || y == 1) && x % 2 == 0 {
                        0x00ff_ffff_u32
                    } else {
                        0
                    })
                    .to_ne_bytes()
                })
            })
            .collect()
    }

    #[test]
    fn bob_and_weave_do_not_confirm_a_single_native_dither_row() {
        let pixels = pixels(true);
        for mode in [Interlace::Bob, Interlace::Weave] {
            let mut plain = Presenter::default();
            let mut presented = Presenter::default();
            let mut filter = Filter::default();
            for index in 0..3 {
                let info = field(index);
                let source = frame(&pixels, &info);
                let expected = plain.deinterlace(source, mode).pixels.to_vec();
                let actual = presented.prepare(
                    &mut filter,
                    source,
                    mode,
                    Dither {
                        mode: Mode::Smart,
                        ..Dither::default()
                    },
                );
                assert_eq!(actual.pixels, expected);
            }
        }
    }

    #[test]
    fn turning_dither_off_keeps_unfiltered_weave_history_and_bad_layouts_fall_back() {
        let pixels = pixels(false);
        let mut plain = Presenter::default();
        let mut presented = Presenter::default();
        let mut filter = Filter::default();
        for (index, mode) in [(0, Mode::Smart), (1, Mode::Off)] {
            let info = field(index);
            let source = frame(&pixels, &info);
            let expected = plain.deinterlace(source, Interlace::Weave).pixels.to_vec();
            let actual = presented.prepare(
                &mut filter,
                source,
                Interlace::Weave,
                Dither {
                    mode,
                    ..Dither::default()
                },
            );
            if mode == Mode::Off {
                assert_eq!(actual.pixels, expected);
            } else {
                assert_ne!(actual.pixels, expected);
            }
        }
        let info = field(2);
        let source = FrameRef {
            pixels: &pixels[..2],
            ..frame(&pixels, &info)
        };
        // Single leaves the malformed borrowed byte layout alone, so the
        // optional filter's rejection exercises the no-panic fallback.
        let actual = presented.prepare(
            &mut filter,
            source,
            Interlace::Single,
            Dither {
                mode: Mode::Smart,
                ..Dither::default()
            },
        );
        assert_eq!(actual.pixels.as_ptr(), source.pixels.as_ptr());
    }
}
