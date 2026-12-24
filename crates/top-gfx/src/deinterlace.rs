// SPDX-License-Identifier: MPL-2.0
//! The one deinterlacer of every host (ADR-0063 §4). A field stays the unit
//! of emulation and evidence; this makes a picture from it after the machine
//! has run. [`Parity::Even`] holds the upper row of each pair.
use top_host_api::{EnhancementClass, FieldInfo, OptionDef, OptionValue, Parity};

use crate::{
    FrameRef, PixelFormat,
    dither::{Dither, Filter},
};

/// How an interlaced field becomes a picture.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Interlace {
    /// Each row of the field twice.
    #[default]
    Bob,
    /// The rows of the field between those of the field before it. Falls back
    /// to [`Self::Bob`] when the two do not make one frame.
    Weave,
    /// The native field, as a progressive picture of half the rows.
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

/// The option of a host whose session does not offer one, such as `md_interlace`.
/// A family names its own key, because its default may differ.
#[must_use]
pub fn option(key: &str, default: Interlace) -> OptionDef {
    const VALUES: [(Interlace, &str, &str); 3] = [
        (Interlace::Bob, "bob", "Bob"),
        (Interlace::Weave, "weave", "Weave"),
        (Interlace::Single, "single", "Single field"),
    ];
    let value = VALUES.iter().find(|(mode, ..)| *mode == default);
    OptionDef {
        key: key.into(),
        label: "Interlace presentation".into(),
        description: "Weave joins two fields into one sharper picture and shows combs on motion. Bob and Single field show each field alone.".into(),
        category: Some("video".into()),
        values: VALUES
            .into_iter()
            .map(|(_, key, label)| OptionValue {
                key: key.into(),
                label: label.into(),
            })
            .collect(),
        default: value.map_or("bob", |(_, key, _)| key).into(),
        takes_effect_on_load: false,
        enhancement: Some(EnhancementClass::FinalPresentation),
    }
}

/// The last field that a weave can use.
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

/// Fields to pictures, with the history that weaving needs. A progressive
/// picture passes through, and drops the history.
#[derive(Default)]
pub struct Deinterlacer {
    previous: Option<Previous>,
    interlaced: Vec<u8>,
}

impl Deinterlacer {
    /// Keep field history unfiltered. Sample adjacent native rows (two output
    /// rows apart after Bob/Weave) so duplication cannot confirm a pattern.
    pub fn prepare<'a>(
        &'a mut self,
        filter: &'a mut Filter,
        frame: FrameRef<'a>,
        mode: Interlace,
        mut settings: Dither,
    ) -> FrameRef<'a> {
        let native_height = frame.height;
        let frame = self.deinterlace(frame, mode);
        settings.row_step = if frame.height == native_height { 1 } else { 2 };
        filter
            .apply(frame, settings.for_cpu(frame.width, frame.height))
            .unwrap_or(frame)
    }

    /// Forget the last field, as after a state load.
    pub fn invalidate(&mut self) {
        self.previous = None;
    }

    /// The picture of a field. Its rows are tightly packed.
    pub fn deinterlace<'a>(&'a mut self, mut frame: FrameRef<'a>, mode: Interlace) -> FrameRef<'a> {
        let Some(field) = frame
            .field
            .copied()
            .filter(|info| info.parity != Parity::Progressive)
        else {
            self.invalidate();
            return frame;
        };
        if mode == Interlace::Single || frame.format != PixelFormat::Xrgb8888 {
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
}

#[cfg(test)]
mod tests {
    use super::Deinterlacer as Presenter;
    use super::*;
    use crate::{
        Ratio,
        dither::{Dither, Filter, Mode},
    };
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
    #[test]
    fn a_mode_change_never_shows_a_row_of_the_earlier_mode() {
        let mut presenter = Presenter::default();
        let progressive = |index| FieldInfo {
            parity: Parity::Progressive,
            ..field(index)
        };
        let infos = [
            progressive(0),
            progressive(1),
            field(2),
            field(3),
            progressive(4),
            field(5),
            field(6),
        ];
        // The fields whose rows are in each picture.
        let shown: [&[u8]; 7] = [&[0], &[1], &[2], &[2, 3], &[4], &[5], &[5, 6]];
        for (info, shown) in infos.iter().zip(shown) {
            let id = u8::try_from(info.index).unwrap();
            let pixels = vec![id; 48 * 3];
            let picture = presenter.deinterlace(frame(&pixels, info), Interlace::Weave);
            let rows = if info.parity == Parity::Progressive {
                3
            } else {
                6
            };
            assert_eq!(picture.height, rows);
            let mut ids: Vec<u8> = picture.pixels.to_vec();
            ids.sort_unstable();
            ids.dedup();
            assert_eq!(ids, shown, "field {id}");
            if shown.len() == 2 {
                // Even fields hold the upper row of each pair.
                let even = shown.iter().position(|id| id % 2 == 0).unwrap();
                assert_eq!(picture.pixels[0], shown[even]);
                assert_eq!(picture.pixels[48], shown[1 - even]);
            }
        }
    }
}
