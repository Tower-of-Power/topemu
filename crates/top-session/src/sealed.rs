// SPDX-License-Identifier: MPL-2.0
use alloc::{boxed::Box, sync::Arc, vec::Vec};
use core::ops::Range;
use top_host_api::{
    Field, FieldInfo, FrameLayout, FrameRef, Line, PixelCode, SourceId, Span, StateError,
};

use crate::{
    DacProfile, Surface, picture_codec,
    rewind::{RawPicture, RewindPicture, SmallPicture},
    video::opening_cut_line,
};

/// MD picture at a cut. All rows needed to display it travel together,
/// including those retained from the preceding picture (ADR-0005 §3.2).
pub struct SealedField {
    pub(crate) palette: Option<Arc<top_host_api::PalettePixels>>,
    pub(crate) info: FieldInfo,
    lines: Vec<Line>,
    spans: Vec<Span>,
    codes: Vec<PixelCode>,
    period: usize,
    width: usize,
    display: MdDisplay,
}

/// A sealed field whose colour codes the rewind worker has packed.
pub(crate) struct PackedField {
    /// The field without its codes.
    shape: SealedField,
    codes: usize,
    packed: Box<[u8]>,
}

impl PackedField {
    /// `None` when packing saves no space.
    pub(crate) fn new(field: &SealedField) -> Option<Self> {
        let packed = Self {
            packed: picture_codec::pack(&picture_codec::code_pixels(&field.codes))?,
            codes: field.codes.len(),
            shape: SealedField {
                palette: field.palette.clone(),
                info: field.info,
                lines: field.lines.clone(),
                spans: field.spans.clone(),
                codes: Vec::new(),
                period: field.period,
                width: field.width,
                display: field.display.clone(),
            },
        };
        (packed.retained_bytes() < field.retained_bytes()).then_some(packed)
    }

    fn unpack(&self) -> Result<SealedField, StateError> {
        let pixels = picture_codec::unpack(&self.packed, self.codes * 4)?;
        let shape = &self.shape;
        Ok(SealedField {
            palette: shape.palette.clone(),
            info: shape.info,
            lines: shape.lines.clone(),
            spans: shape.spans.clone(),
            codes: picture_codec::pixel_codes(&pixels),
            period: shape.period,
            width: shape.width,
            display: shape.display.clone(),
        })
    }

    fn retained_bytes(&self) -> usize {
        core::mem::size_of::<Self>() - core::mem::size_of::<SealedField>()
            + self.shape.retained_bytes()
            + self.packed.len()
    }
}

/// The picture of a Mega Drive rewind cut.
pub(crate) enum SealedPicture {
    /// Shared with the presenter and the worker.
    Raw(Arc<SealedField>),
    Packed(Box<PackedField>),
}

impl SealedPicture {
    /// A damaged picture loses only itself: its machine state is intact.
    pub(crate) fn restore(&self) -> Option<Arc<SealedField>> {
        match self {
            Self::Raw(field) => Some(Arc::clone(field)),
            Self::Packed(field) => field.unpack().ok().map(Arc::new),
        }
    }
}

impl RewindPicture for SealedPicture {
    fn retained_bytes(&self) -> usize {
        match self {
            Self::Raw(field) => field.retained_bytes(),
            Self::Packed(field) => field.retained_bytes(),
        }
    }

    fn unpacked(&self) -> Option<RawPicture> {
        match self {
            Self::Raw(field) => Some(RawPicture::Sealed(Arc::clone(field))),
            Self::Packed(_) => None,
        }
    }

    fn with_packed(&self, packed: SmallPicture) -> Option<Self> {
        match (self, packed) {
            (Self::Raw(_), SmallPicture::Sealed(packed)) => Some(Self::Packed(packed)),
            _ => None,
        }
    }
}

/// Resolves sealed fields into allocations that can travel with the picture.
pub struct SealedFieldResolver(Surface);

impl Default for SealedFieldResolver {
    fn default() -> Self {
        Self(Surface::md())
    }
}

impl SealedFieldResolver {
    /// Move out the resolved raster. The range selects its pitched view.
    #[must_use]
    pub fn resolve(&mut self, field: &SealedField) -> (Vec<u8>, Range<usize>, FrameLayout) {
        field.display.set_nominal_area(&mut self.0);
        let (pixels, view, mut layout) = self.0.resolve_sealed(
            &field.raster(),
            field.display.profile,
            field.period,
            field.display.rows,
            field.display.active.clone(),
        );
        layout.field = Some(field.info);
        (pixels, view, layout)
    }

    /// Keep a single spare allocation from a released picture.
    pub fn recycle(&mut self, pixels: Vec<u8>) {
        self.0.recycle_pixels(pixels);
    }
}

#[derive(Clone)]
pub(crate) struct MdDisplay {
    pub rows: (u16, u16),
    pub active: Option<(Range<u16>, u16)>,
    pub profile: DacProfile,
    /// The active rectangle of the nominal mode, shown alone or not, and its
    /// width in dots.
    pub aim: Option<((Range<u16>, u16), u16)>,
}

impl MdDisplay {
    fn set_nominal_area(&self, surface: &mut Surface) {
        if let Some((area, _)) = &self.aim {
            surface.set_nominal_area(area);
        }
    }
}

impl SealedField {
    #[must_use]
    pub fn palette_pixels(&self) -> Option<Arc<top_host_api::PalettePixels>> {
        self.palette.clone()
    }
    pub(crate) fn retained_bytes(&self) -> usize {
        core::mem::size_of::<Self>()
            + self.lines.capacity() * core::mem::size_of::<Line>()
            + self.spans.capacity() * core::mem::size_of::<Span>()
            + self.codes.capacity() * core::mem::size_of::<PixelCode>()
    }

    /// Resolve into a surface and borrow the finished picture.
    pub fn resolve<'a>(&'a self, surface: &'a mut Surface) -> FrameRef<'a> {
        let (last, first) = self.display.rows;
        surface.set_md_raster_order(last, first);
        surface.resolve_grid(&self.raster(), self.display.profile, self.period);
        self.display.set_nominal_area(surface);
        surface.set_active_area(self.display.active.clone());
        surface.frame(&self.info)
    }

    fn raster(&self) -> Field<'_> {
        Field {
            info: FieldInfo {
                // Refill has already placed the opening dots within their row.
                start_cut: None,
                ..self.info
            },
            lines: &self.lines,
            spans: &self.spans,
            codes: &self.codes,
            select: &[],
        }
    }

    /// Pointer mapping retained with this picture, including its crop and grid.
    #[must_use]
    pub fn gun_geometry(&self) -> Option<top_host_api::GunGeometry> {
        let ((ticks, height), width) = self.display.aim.as_ref()?;
        let left = crate::video::cells(usize::from(ticks.start), self.period);
        let right = crate::video::cells(usize::from(ticks.end), self.period);
        let top = 512 - usize::from(self.display.rows.1);
        let cropped = self.display.active.is_some();
        let source = if cropped {
            [right - left, usize::from(*height)]
        } else {
            [self.width, top + usize::from(self.display.rows.0) + 1]
        };
        Some(top_host_api::GunGeometry {
            source: source.map(|v| u32::try_from(v).unwrap_or_default()),
            active: [
                if cropped { 0 } else { left },
                if cropped { 0 } else { top },
                right - left,
                usize::from(*height),
            ]
            .map(|v| u32::try_from(v).unwrap_or_default()),
            beam: [*width, *height],
        })
    }

    fn refill(&mut self, field: &Field<'_>, previous: Option<&Self>, layout: &Surface) {
        self.info = field.info;
        self.period = layout.field_grid_period(field);
        self.width = layout.grid_width(self.period);
        let split = layout.split_md_line(field, self.period);
        let opening = if split.is_none() {
            opening_cut_line(field)
        } else {
            None
        };
        let first = usize::from(split.is_some() || opening.is_some());
        self.lines.clear();
        self.lines.extend_from_slice(&field.lines[first..]);
        self.spans.clear();
        self.spans.extend_from_slice(field.spans);
        if let Some((offset, tail)) = split
            && let Some(last) = self.lines.last_mut()
        {
            // The final captured line already ends at the end of the span
            // arena. Put the wrapped portion after it so the complete row
            // can also be retained by a subsequent partial packet.
            self.spans.extend(tail.iter().map(|span| Span {
                start: offset + span.start,
                ..*span
            }));
            last.spans.end = u32::try_from(self.spans.len()).unwrap();
        }
        self.codes.clear();
        self.codes.extend_from_slice(field.codes);

        let mut present = [false; 512];
        for line in &self.lines {
            present[usize::from(line.raster)] = true;
        }
        let (last, first) = self.display.rows;
        for raster in (0..=last).chain(first..512) {
            if present[usize::from(raster)] {
                continue;
            }
            let start = u32::try_from(self.spans.len()).unwrap();
            let retained = previous
                .filter(|old| old.display.profile.id == self.display.profile.id)
                .filter(|old| raster <= old.display.rows.0 || raster >= old.display.rows.1)
                .and_then(|old| {
                    let line = old.lines.iter().rev().find(|line| line.raster == raster)?;
                    Some((old, line))
                });
            if let Some((line, cut)) = opening.filter(|(line, _)| line.raster == raster) {
                let spans = &field.spans[line.spans.start as usize..line.spans.end as usize];
                self.compose_cut_row(
                    retained,
                    spans,
                    field.codes,
                    usize::try_from(cut.offset).unwrap_or(usize::MAX),
                );
            } else if let Some((old, line)) = retained {
                self.retain_row(old, line);
            }
            self.lines.push(Line {
                raster,
                source: SourceId(0),
                origin: field.info.start,
                spans: start..u32::try_from(self.spans.len()).unwrap(),
            });
        }
    }

    fn compose_cut_row(
        &mut self,
        retained: Option<(&Self, &Line)>,
        opening: &[Span],
        codes: &[PixelCode],
        offset: usize,
    ) {
        // Flatten the single joined row to the output grid, so sampled
        // history and fresh dots travel in one span even after a grid change.
        self.spans.push(Span {
            start: 0,
            period: u64::try_from(self.period).unwrap(),
            count: u16::try_from(self.width).unwrap(),
            first: u32::try_from(self.codes.len()).unwrap(),
        });
        for x in 0..self.width {
            let centre = x * self.period + self.period / 2;
            let code = centre
                .checked_sub(offset)
                .and_then(|tick| sample_row(opening, codes, tick))
                .or_else(|| {
                    let (old, line) = retained?;
                    Some(old.retained_code(line, centre))
                })
                .unwrap_or(BLANK);
            self.codes.push(code);
        }
    }

    fn retained_code(&self, line: &Line, centre: usize) -> PixelCode {
        let cell = (centre / self.period).min(self.width - 1);
        let tick = cell * self.period + self.period / 2;
        let spans = &self.spans[line.spans.start as usize..line.spans.end as usize];
        sample_row(spans, &self.codes, tick).unwrap_or(BLANK)
    }

    fn retain_row(&mut self, old: &Self, line: &Line) {
        let spans = &old.spans[line.spans.start as usize..line.spans.end as usize];
        if old.period == self.period {
            for span in spans {
                let first = span.first as usize;
                self.spans.push(Span {
                    first: u32::try_from(self.codes.len()).unwrap(),
                    ..*span
                });
                self.codes
                    .extend_from_slice(&old.codes[first..first + usize::from(span.count)]);
            }
        } else {
            // Mirror Surface::change_grid at cell centres, retaining codes
            // instead of doing a DAC lookup on the producer thread.
            let width = self.width;
            self.spans.push(Span {
                start: 0,
                period: u64::try_from(self.period).unwrap(),
                count: u16::try_from(width).unwrap(),
                first: u32::try_from(self.codes.len()).unwrap(),
            });
            for x in 0..width {
                let centre = x * self.period + self.period / 2;
                self.codes.push(old.retained_code(line, centre));
            }
        }
    }
}

const BLANK: PixelCode = PixelCode(1 << 18);

fn sample_row(spans: &[Span], codes: &[PixelCode], tick: usize) -> Option<PixelCode> {
    spans.iter().rev().find_map(|span| {
        let offset = tick
            .checked_sub(usize::try_from(span.start).ok()?)?
            .checked_div(usize::try_from(span.period).ok()?)?;
        (offset < usize::from(span.count)).then(|| codes[span.first as usize + offset])
    })
}

#[derive(Default)]
pub(crate) struct DeferredVideo {
    #[cfg(feature = "packet-allocation-count")]
    pub allocations: usize,
    pub enabled: bool,
    pub published: bool,
    pub latest: Option<Arc<SealedField>>,
    pub spare: Option<Arc<SealedField>>,
}

impl DeferredVideo {
    pub fn seal(&mut self, field: &Field<'_>, display: MdDisplay, layout: &mut Surface) {
        let packet = self.build(field, display, layout);
        self.published = true;
        layout.set_md_raster_order(packet.display.rows.0, packet.display.rows.1);
        layout.start_grid(packet.period);
        packet.display.set_nominal_area(layout);
        layout.set_active_area(packet.display.active.clone());
        self.spare = self
            .latest
            .replace(packet)
            .filter(|p| Arc::strong_count(p) == 1 && Arc::weak_count(p) == 0);
    }

    pub(crate) fn build(
        &mut self,
        field: &Field<'_>,
        display: MdDisplay,
        layout: &Surface,
    ) -> Arc<SealedField> {
        let mut packet = self.spare.take().unwrap_or_else(|| {
            #[cfg(feature = "packet-allocation-count")]
            {
                self.allocations += 1;
            }
            Arc::new(SealedField {
                palette: None,
                info: field.info,
                lines: Vec::new(),
                spans: Vec::new(),
                codes: Vec::new(),
                period: 30,
                width: 0,
                display: display.clone(),
            })
        });
        let buffer = Arc::get_mut(&mut packet).expect("exclusive recycled field");
        buffer.palette = None;
        buffer.display = display;
        buffer.refill(field, self.latest.as_deref(), layout);
        packet
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::DacTable;
    use top_host_api::{Aperture, FieldCut, Parity, Time, VideoStandard};

    #[test]
    fn pointer_geometry_matches_each_sealed_crop_grid_and_field_height() {
        for (rows, height) in [((234, 485), 224), ((235, 484), 224), ((256, 456), 240)] {
            for (period, width) in [(30u16, 256), (24, 320)] {
                let mut layout = Surface::md();
                let field = Field {
                    info: FieldInfo {
                        index: 0,
                        start: Time::md(0),
                        end: Time::md(100),
                        parity: Parity::Progressive,
                        aligned: false,
                        start_cut: None,
                        complete: true,
                        standard: VideoStandard::Ntsc,
                        aperture: Aperture::FullRaster,
                    },
                    lines: &[],
                    spans: &[Span {
                        start: 0,
                        period: u64::from(period),
                        count: 1,
                        first: 0,
                    }],
                    codes: &[PixelCode(0)],
                    select: &[],
                };
                let area = (48 * period..(48 + width) * period, height);
                for cropped in [false, true] {
                    let mut video = DeferredVideo::default();
                    video.seal(
                        &field,
                        MdDisplay {
                            rows,
                            active: cropped.then(|| area.clone()),
                            aim: Some((area.clone(), width)),
                            profile: crate::MEASURED,
                        },
                        &mut layout,
                    );
                    let packet = video.latest.as_ref().unwrap();
                    let g = packet.gun_geometry().unwrap();
                    let mut resolved = Surface::md();
                    let frame = packet.resolve(&mut resolved);
                    assert_eq!(g.source, [frame.width, frame.height]);
                    assert_eq!(g.beam, [width, height]);
                    if cropped {
                        assert_eq!(g.active, [0, 0, u32::from(width), u32::from(height)]);
                    } else {
                        assert_eq!(
                            g.active,
                            [
                                48,
                                512 - u32::from(rows.1),
                                u32::from(width),
                                u32::from(height)
                            ]
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn aligned_md_field_joins_the_last_rows_head_and_tail() {
        let display = MdDisplay {
            aim: None,
            rows: (234, 485),
            active: None,
            profile: DacProfile {
                id: "split-line-test",
                tables: &[DacTable {
                    source: SourceId(0),
                    colour_bits: 1,
                    rgb: &[0x0011_2233, 0x0044_5566],
                }],
            },
        };
        let start = 10_000;
        let line_dots = 342u16;
        let head_dots = 23 + 0x10a;
        let tail_dots = line_dots - head_dots;
        let ticks = |dots| u64::from(dots) * 30;
        let end = start + 262 * ticks(line_dots);
        let line = |raster, edge, first| Line {
            source: SourceId(0),
            raster,
            origin: Time::md(edge),
            spans: first..first + 1,
        };
        let span = |count, first| Span {
            start: 0,
            period: 30,
            count,
            first: u32::from(first),
        };
        let mut codes = [PixelCode(0); 2 * 342];
        codes[..usize::from(tail_dots)].fill(PixelCode(1));
        let field = Field {
            info: FieldInfo {
                index: 1,
                start: Time::md(start),
                end: Time::md(end),
                parity: Parity::Progressive,
                aligned: true,
                start_cut: Some(FieldCut {
                    raster: 223,
                    offset: u64::from(head_dots) * 30,
                    line_ticks: u64::from(line_dots) * 30,
                }),
                complete: true,
                standard: VideoStandard::Ntsc,
                aperture: Aperture::FullRaster,
            },
            lines: &[
                line(223, start, 0),
                line(224, start + ticks(tail_dots), 1),
                line(223, end - ticks(head_dots), 2),
            ],
            spans: &[
                span(tail_dots, 0),
                span(line_dots, tail_dots),
                span(head_dots, tail_dots + line_dots),
            ],
            codes: &codes,
            select: &[],
        };
        let check = |frame: FrameRef<'_>| {
            let pitch = frame.pitch as usize;
            let row = &frame.pixels[(27 + 223) * pitch..][..pitch];
            let (head, tail) = row.split_at(usize::from(head_dots) * 4);
            assert!(
                head.chunks_exact(4)
                    .all(|p| p == 0x0011_2233_u32.to_ne_bytes())
            );
            assert!(
                tail.chunks_exact(4)
                    .all(|p| p == 0x0044_5566_u32.to_ne_bytes())
            );
        };
        let mut direct = Surface::md();
        direct.set_md_raster_order(234, 485);
        direct.resolve(&field, display.profile);
        check(direct.frame(&field.info));

        let mut history = DeferredVideo::default();
        let mut layout = Surface::md();
        layout.release_pixels();
        history.seal(&field, display, &mut layout);
        check(history.latest.as_ref().unwrap().resolve(&mut Surface::md()));
    }

    #[test]
    fn retained_rows_follow_each_grid_change_and_repeated_raster() {
        let display = MdDisplay {
            aim: None,
            rows: (1, 512),
            active: None,
            profile: DacProfile {
                id: "grid-test",
                tables: &[DacTable {
                    source: SourceId(0),
                    colour_bits: 1,
                    rgb: &[0x0011_2233, 0x0044_5566],
                }],
            },
        };
        let mut layout = Surface::md();
        layout.release_pixels();
        let mut resolver = SealedFieldResolver::default();
        let mut history = DeferredVideo::default();
        let mut direct = Surface::md();
        direct.set_md_raster_order(1, 512);
        for (index, period) in [30, 24, 6, 30].into_iter().enumerate() {
            let line = Line {
                source: SourceId(0),
                raster: u16::from(index != 0),
                origin: Time::md(0),
                spans: 0..1,
            };
            let field = Field {
                info: FieldInfo {
                    index: index as u64,
                    start: Time::md(0),
                    end: Time::md(120),
                    parity: Parity::Progressive,
                    aligned: false,
                    start_cut: None,
                    complete: false,
                    standard: VideoStandard::Ntsc,
                    aperture: Aperture::FullRaster,
                },
                lines: &[
                    Line {
                        spans: 1..1,
                        ..line.clone()
                    },
                    line,
                ],
                spans: &[Span {
                    first: 0,
                    count: 4,
                    period,
                    start: 5,
                }],
                codes: &[PixelCode(0), PixelCode(1), PixelCode(0), PixelCode(1)],
                select: &[],
            };
            direct.resolve(&field, display.profile);
            history.seal(&field, display.clone(), &mut layout);
            let packet = history.latest.as_ref().unwrap();
            let mut fresh = Surface::md();
            let expected = direct.frame(&field.info);
            assert_eq!(packet.resolve(&mut fresh), expected);
            let (storage, view, layout) = resolver.resolve(packet);
            assert_eq!(layout.view(&storage[view]), expected);
            resolver.recycle(storage);
        }
    }
}
