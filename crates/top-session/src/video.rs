// SPDX-License-Identifier: MPL-2.0
mod channelf;
#[cfg_attr(
    not(test),
    expect(
        dead_code,
        reason = "The first machine that mixes dot periods uses it."
    )
)]
mod grid;
mod mars;
mod odyssey2;
pub(crate) mod rgb888;
pub(crate) mod stereo;
mod stic;
mod ti;
pub(crate) use channelf::CHANNELF_COLOURS;
pub(crate) use mars::MarsPicture;
pub(crate) use odyssey2::ODYSSEY2_RGBI;
pub(crate) use stic::STIC_NTSC;
pub use ti::{TI_COMPONENT, TI_COMPOSITE};

use alloc::{vec, vec::Vec};
use core::{num::NonZeroU16, ops::Range};
use top_host_api::{
    Field, FieldCut, FieldInfo, FrameLayout, FrameRef, Line, PixelCode, PixelFormat, Ratio,
    SourceId, Span,
};

/// One source's RGB table. Each gain has one block of `1 << colour_bits`
/// entries, indexed by the low colour bits. Missing entries use black.
/// A Mega Drive table can supply Mode 4 colours by covering the selector
/// bit. Mode 4 pixels use the measured MD table on older profiles.
#[derive(Clone, Copy, Debug)]
pub struct DacTable {
    pub source: SourceId,
    pub colour_bits: u8,
    pub rgb: &'static [u32],
}

/// Versioned presentation policy (ADR-0005 §3.2).
#[derive(Clone, Copy, Debug)]
pub struct DacProfile {
    pub id: &'static str,
    pub tables: &'static [DacTable],
}

/// The original all-black presentation profile (frontend plan Q46).
pub const PLACEHOLDER: DacProfile = DacProfile {
    id: "placeholder/1",
    tables: &[],
};

// crates/top-vdp/src/ports/render.rs (§Video DAC output levels): published 8-bit Mode 5
// levels under stock board load (TmEE, hw-measured).
const MODE_5_LEVELS: [u8; 15] = [
    0, 29, 52, 70, 87, 101, 116, 130, 144, 158, 172, 187, 206, 228, 255,
];
// MD Mode 4 selects four taps on the same DAC (MD VDP spec, claim 49).
const MODE_4_LEVELS: [u8; 4] = [0, 99, 162, 255];
const MD_COLOUR_BITS: u8 = 13;
const CRAM_WORDS: usize = 1 << MD_COLOUR_BITS;

const fn mode_5_component(component: usize, gain: usize) -> u8 {
    let tap = match gain {
        0 => 2 * component,
        1 => component,
        2 => component + 7,
        _ => unreachable!(),
    };
    MODE_5_LEVELS[tap]
}

const fn md_component(component: usize, gain: usize, mode4: bool) -> u8 {
    if mode4 {
        MODE_4_LEVELS[component & 3]
    } else {
        mode_5_component(component & 7, gain)
    }
}

#[allow(clippy::large_stack_arrays)] // Evaluated into static storage.
const fn md_rgb() -> [u32; 3 * CRAM_WORDS] {
    let mut rgb = [0; 3 * CRAM_WORDS];
    let mut index = 0;
    while index < rgb.len() {
        let gain = index / CRAM_WORDS;
        let mode4 = index & PixelCode::MD_MODE4 as usize != 0;
        let r = md_component(index >> 1, gain, mode4);
        let g = md_component(index >> 5, gain, mode4);
        let b = md_component(index >> 9, gain, mode4);
        rgb[index] = u32::from_be_bytes([0, r, g, b]);
        index += 1;
    }
    rgb
}

/// Stock Mega Drive Mode 4 and Mode 5 colours. Blanked pixels resolve to level zero.
pub const MEASURED: DacProfile = DacProfile {
    id: "measured/1",
    tables: &[DacTable {
        source: crate::MD_VIDEO,
        colour_bits: MD_COLOUR_BITS,
        rgb: &md_rgb(),
    }],
};

const _: () = assert!(1 << MEASURED.tables[0].colour_bits > PixelCode::MD_MODE4);

impl DacProfile {
    pub(crate) fn table(self, source: SourceId) -> Option<&'static DacTable> {
        self.tables.iter().find(|table| table.source == source)
    }
}

const fn rgb_table<const N: usize>(bits: u8) -> [u32; N] {
    let mask = (1 << bits) - 1;
    let mut table = [0; N];
    let mut code = 0usize;
    while code < N {
        let [lo, hi, ..] = code.to_le_bytes();
        let colour = u32::from_le_bytes([lo, hi, 0, 0]);
        let r = ((colour & mask) * 255) / mask;
        let g = (((colour >> bits) & mask) * 255) / mask;
        let b = (((colour >> (2 * bits)) & mask) * 255) / mask;
        table[code] = (r << 16) | (g << 8) | b;
        code += 1;
    }
    table
}

pub(crate) const SMS_RGB222: DacProfile = DacProfile {
    id: "sms-rgb222-v1",
    tables: &[DacTable {
        source: SourceId(top_core::av::SourceId::MasterSystem as u32),
        colour_bits: 6,
        rgb: &rgb_table::<64>(2),
    }],
};

pub(crate) const GG_RGB444: DacProfile = DacProfile {
    id: "gg-rgb444-v1",
    tables: &[DacTable {
        source: SourceId(top_core::av::SourceId::GameGear as u32),
        colour_bits: 12,
        rgb: &rgb_table::<4096>(4),
    }],
};

pub(crate) fn opening_cut_line<'a>(field: &Field<'a>) -> Option<(&'a Line, FieldCut)> {
    let cut = field.info.start_cut?;
    let first = field.lines.first()?;
    (first.raster == cut.raster && first.origin == field.info.start).then_some((first, cut))
}

const JAG_VIDEO: SourceId = SourceId(top_core::av::SourceId::JagTom as u32);

/// One profile table made ready for a run of dots. The choices that are the
/// same for every dot are taken here, not in the dot loop.
#[derive(Clone, Copy, Default)]
pub(crate) struct Palette<'a> {
    /// Empty for a missing or invalid table, so that every dot is black.
    rgb: &'a [u32],
    colour_mask: u16,
    bank_shift: u8,
    /// A Mega Drive table too narrow to hold the Mode 4 colours.
    lacks_mode4: bool,
}

impl<'a> Palette<'a> {
    pub(crate) fn new(table: Option<&'a DacTable>) -> Self {
        let Some(table) = table.filter(|table| table.colour_bits <= 15) else {
            return Self::default();
        };
        // Only the four gain banks are addressable. Keeping this limit even
        // for longer tables lets the blank bit select a missing bank.
        let entries = 4 << table.colour_bits;
        Self {
            rgb: &table.rgb[..table.rgb.len().min(entries)],
            colour_mask: (1 << table.colour_bits) - 1,
            bank_shift: 16 - table.colour_bits,
            lacks_mode4: table.colour_bits <= 12 && table.source == crate::MD_VIDEO,
        }
    }

    #[inline]
    pub(crate) fn colour(self, code: PixelCode) -> [u8; 4] {
        // Put bits 16..=18 (gain and blank) immediately above the colour.
        // A blank dot and a short table now share the same bounds check.
        let bank = (code.0 & ((3 << 16) | PixelCode::SOURCE_BLANK)) >> self.bank_shift;
        let index = bank | (code.0 & u32::from(self.colour_mask));
        (self.rgb.get(index as usize).copied().unwrap_or(0) & 0x00ff_ffff).to_ne_bytes()
    }
}

#[derive(Clone, Copy)]
enum Colour<'a> {
    Indexed(Palette<'a>),
    Jaguar,
}

impl<'a> Colour<'a> {
    fn new(source: SourceId, table: Option<&'a DacTable>) -> Self {
        if source == JAG_VIDEO {
            Self::Jaguar
        } else {
            Self::Indexed(Palette::new(table))
        }
    }
}

fn jaguar_colour(code: PixelCode) -> [u8; 4] {
    top_core::jag::present::xrgb8888(top_core::av::PixelCode(code.0))
}

/// Session-owned XRGB8888 raster, allocated once at load.
pub struct Surface {
    pixels: Vec<u8>,
    row_scratch: Vec<u8>,
    seen: Vec<bool>,
    line_ticks: usize,
    native_aperture: Option<(usize, usize)>,
    capacity_rows: usize,
    order: RasterOrder,
    period: usize,
    width: usize,
    /// The aspect of the active picture, or of the whole surface when
    /// `nominal` is not known.
    aspect: Ratio,
    /// Width in ticks and rows of the nominal mode's active rectangle, also
    /// while the whole raster is shown.
    nominal: Option<(u16, u16)>,
    profile: &'static str,
    active: Option<(core::ops::Range<usize>, core::ops::Range<u16>)>,
}

const FINE: usize = 6;
const PIXEL_BYTES: usize = 4;

/// Display rows consist of the counters above the jump followed by the
/// counters starting at zero. The skipped counters take no surface space.
#[derive(Clone, Copy, PartialEq, Eq)]
struct RasterOrder {
    first: usize,
    counter_end: usize,
    bottom_rows: usize,
}

impl RasterOrder {
    fn top_rows(self) -> usize {
        self.counter_end - self.first
    }

    fn height(self) -> usize {
        self.top_rows() + self.bottom_rows
    }

    fn row(self, raster: usize) -> Option<usize> {
        if raster < self.bottom_rows {
            Some(self.top_rows() + raster)
        } else if (self.first..self.counter_end).contains(&raster) {
            Some(raster - self.first)
        } else {
            None
        }
    }
}

impl Surface {
    #[must_use]
    pub fn new(line_ticks: NonZeroU16, height: NonZeroU16, aspect: Ratio) -> Self {
        let line_ticks = usize::from(line_ticks.get());
        let height = usize::from(height.get());
        let width = cells(line_ticks, FINE).max(1);
        Self {
            pixels: vec![0; width * height * PIXEL_BYTES],
            row_scratch: vec![0; width * PIXEL_BYTES],
            seen: vec![false; height],
            line_ticks,
            native_aperture: None,
            capacity_rows: height,
            order: RasterOrder {
                first: height,
                counter_end: height,
                bottom_rows: height,
            },
            period: FINE,
            width,
            aspect,
            nominal: None,
            profile: PLACEHOLDER.id,
            active: None,
        }
    }

    pub(crate) fn set_native_aperture(&mut self, period: usize, ticks: usize) {
        self.native_aperture = Some((period, ticks));
    }

    /// Change the display order for an MD raster. The counters from
    /// `first` through 511 precede the counters from zero through `last`.
    ///
    /// # Panics
    /// The surface must have 512 allocated rows and the counter ranges must
    /// be disjoint.
    pub fn set_md_raster_order(&mut self, last: u16, first: u16) {
        assert!(self.capacity_rows == 512 && last < first && first <= 512);
        let next = RasterOrder {
            first: usize::from(first),
            counter_end: 512,
            bottom_rows: usize::from(last) + 1,
        };
        if self.order == next {
            return;
        }
        if self.pixels.is_empty() {
            self.order = next;
            return;
        }
        // The shared suffix of the high counters and prefix of the low
        // counters are contiguous in both layouts.
        let pitch = self.width * PIXEL_BYTES;
        let shared_top = self.order.top_rows().min(next.top_rows());
        let shared_bottom = self.order.bottom_rows.min(next.bottom_rows);
        let old_start = (self.order.top_rows() - shared_top) * pitch;
        let start = (next.top_rows() - shared_top) * pitch;
        let bytes = (shared_top + shared_bottom) * pitch;
        self.pixels.copy_within(old_start..old_start + bytes, start);
        self.pixels[..start].fill(0);
        self.pixels[start + bytes..next.height() * pitch].fill(0);
        self.order = next;
    }

    pub(crate) fn start_grid(&mut self, period: usize) {
        self.period = period;
        self.width = self.grid_width(period);
    }

    pub(crate) fn grid_width(&self, period: usize) -> usize {
        let ticks = self
            .native_aperture
            .filter(|&(dot, _)| period == dot)
            .map_or(self.line_ticks, |(_, ticks)| ticks);
        cells(ticks, period).max(1)
    }

    pub(crate) fn field_grid_period(&self, field: &Field<'_>) -> usize {
        field.spans.first().map_or(self.period, |first| {
            let Ok(period) = usize::try_from(first.period) else {
                return FINE;
            };
            // A stop inside the 24-tick portion of a normal H40 tail can
            // arrive before its stretched dots distinguish it from fast H40.
            if (FINE..=usize::MAX / 2).contains(&period)
                && !opening_cut_line(field).is_some_and(|(_, cut)| {
                    cut.line_ticks != (self.grid_width(period) * period) as u64
                })
                && field.spans.iter().all(|span| span.period == first.period)
            {
                period
            } else {
                FINE
            }
        })
    }

    pub(crate) fn release_pixels(&mut self) {
        self.pixels = Vec::new();
        self.row_scratch = Vec::new();
    }

    pub(crate) fn clear(&mut self) {
        self.pixels.fill(0);
    }

    /// The active rectangle of the nominal mode, shown alone if `cropped`
    /// and inside its raster if not.
    pub(crate) fn show_area(&mut self, area: (core::ops::Range<u16>, u16), cropped: bool) {
        self.set_nominal_area(&area);
        self.set_active_area(cropped.then_some(area));
    }

    pub(crate) fn set_nominal_area(&mut self, (ticks, rows): &(core::ops::Range<u16>, u16)) {
        self.nominal = Some((ticks.end - ticks.start, *rows));
    }

    pub(crate) fn set_active_area(&mut self, area: Option<(core::ops::Range<u16>, u16)>) {
        self.active = area.map(|(x, height)| (usize::from(x.start)..usize::from(x.end), 0..height));
    }

    /// Show only a rectangle, in ticks and raster rows.
    pub(crate) fn set_rectangle(&mut self, ticks: Range<usize>, rows: Range<u16>) {
        self.active = Some((ticks, rows));
    }

    pub(crate) fn set_sms_border(&mut self, active_height: u16, pal: bool) {
        let blank = top_core::sms::vertical_blank(active_height, pal);
        self.order = RasterOrder {
            first: usize::from(blank.end),
            counter_end: self.capacity_rows,
            bottom_rows: usize::from(blank.start),
        };
    }

    pub(crate) fn set_sms_aperture(&mut self, aperture: top_core::sms::VideoAperture) {
        let top_core::sms::VideoAperture {
            x,
            y,
            width,
            height,
        } = aperture;
        let period = self.native_aperture.expect("SMS source aperture").0;
        self.active = Some((
            usize::from(x) * period..usize::from(x + width) * period,
            y..y + height,
        ));
    }

    /// The aspect of the rectangle this surface shows. A pixel has the same
    /// shape in the full raster as in the active picture (ADR-0005 §3.2).
    pub(crate) fn aspect(&self) -> Ratio {
        let Some((ticks, rows)) = self.nominal.filter(|_| self.active.is_none()) else {
            return self.aspect;
        };
        raster_aspect(
            self.aspect,
            [(self.width * self.period) as u64, u64::from(ticks)],
            [
                progressive_rows(self.order.height()) as u64,
                u64::from(rows),
            ],
        )
    }

    fn bounds(&self) -> (usize, usize, usize, usize) {
        self.active
            .as_ref()
            .map_or((0, 0, self.width, self.order.height()), |(ticks, rows)| {
                let left = cells(ticks.start, self.period).min(self.width - 1);
                let right = cells(ticks.end, self.period).clamp(left + 1, self.width);
                (
                    left,
                    self.order.top_rows() + usize::from(rows.start),
                    right - left,
                    usize::from(rows.end - rows.start).min(self.order.bottom_rows),
                )
            })
    }

    /// Active beam rectangle relative to this surface's presented crop.
    #[must_use]
    pub fn gun_geometry(
        &self,
        area: &(core::ops::Range<u16>, u16),
        columns: u16,
    ) -> top_host_api::GunGeometry {
        let (x, y, width, height) = self.bounds();
        let left = cells(usize::from(area.0.start), self.period);
        let right = cells(usize::from(area.0.end), self.period);
        top_host_api::GunGeometry {
            source: [width, height].map(|v| u32::try_from(v).unwrap_or_default()),
            active: [
                left.saturating_sub(x),
                self.order.top_rows().saturating_sub(y),
                right - left,
                usize::from(area.1),
            ]
            .map(|v| u32::try_from(v).unwrap_or_default()),
            beam: [columns, area.1],
        }
    }

    pub(crate) fn width(&self) -> u32 {
        u32::try_from(self.bounds().2).unwrap_or_default()
    }

    pub(crate) fn height(&self) -> u32 {
        u32::try_from(self.bounds().3).unwrap_or_default()
    }

    /// Reproject a complete or partial field. Lines are placed by raster
    /// number. Missing rows retain their previous pixels, sampled onto the
    /// new grid if the width changed.
    pub fn resolve(&mut self, field: &Field<'_>, profile: DacProfile) {
        let period = self.field_grid_period(field);
        self.resolve_grid(field, profile, period);
    }

    /// An aligned MD interval begins at the V-counter increment, during the
    /// last active scanline. Its first line is the previous scanline's tail,
    /// stored with an origin at the cut. In the picture it follows the head
    /// of that raster from the end of the interval. Require the two fragments
    /// to fit the row exactly before folding them together.
    pub(crate) fn split_md_line<'a>(
        &self,
        field: &Field<'a>,
        period: usize,
    ) -> Option<(u64, &'a [Span])> {
        if self.native_aperture.is_none() || !field.info.aligned || !field.select.is_empty() {
            return None;
        }
        opening_cut_line(field)?;
        let [first, next, .., last] = field.lines else {
            return None;
        };
        if first.raster != last.raster
            || first.source != last.source
            || first.origin != field.info.start
            || last.spans.end as usize != field.spans.len()
        {
            return None;
        }
        let head_ticks = field.info.end.edge.checked_sub(last.origin.edge)?;
        let tail_ticks = next.origin.edge.checked_sub(first.origin.edge)?;
        let tail = field
            .spans
            .get(first.spans.start as usize..first.spans.end as usize)?;
        let head = field.spans.get(last.spans.start as usize..)?;
        let span_end = |span: &Span| {
            span.period
                .checked_mul(u64::from(span.count))
                .and_then(|n| span.start.checked_add(n))
        };
        if span_end(head.last()?)? != head_ticks
            || span_end(tail.last()?)? != tail_ticks
            || head_ticks.checked_add(tail_ticks)? != (self.grid_width(period) * period) as u64
        {
            return None;
        }
        Some((head_ticks, tail))
    }

    fn select_field_profile(&mut self, field: &Field<'_>, profile: DacProfile) -> bool {
        let jaguar = field
            .lines
            .first()
            .is_some_and(|line| line.source == JAG_VIDEO);
        let id = if jaguar {
            top_core::jag::present::PROFILE
        } else {
            profile.id
        };
        if self.profile != id {
            self.clear();
            self.profile = id;
        }
        jaguar || !profile.tables.is_empty()
    }

    pub(crate) fn resolve_grid(&mut self, field: &Field<'_>, profile: DacProfile, period: usize) {
        let width = self.grid_width(period);
        if !self.select_field_profile(field, profile) {
            self.width = width;
            self.period = period;
            return;
        }
        if width != self.width || period != self.period {
            self.change_grid(width, period);
        }
        let pitch = self.width * PIXEL_BYTES;
        let multiplexed = !field.select.is_empty();
        let split = self.split_md_line(field, period);
        let opening = split.is_none() && self.resolve_opening_cut(field, profile);
        self.seen.fill(false);
        for (index, line) in field
            .lines
            .iter()
            .enumerate()
            .skip(usize::from(split.is_some() || opening))
        {
            let Some(y) = self.order.row(usize::from(line.raster)) else {
                continue;
            };
            let row = &mut self.pixels[y * pitch..][..pitch];
            if multiplexed && !self.seen[y] {
                row.fill(0);
                self.seen[y] = true;
            }
            let colour = Colour::new(line.source, profile.table(line.source));
            let mut covered = 0;
            let Some(spans) = field
                .spans
                .get(line.spans.start as usize..line.spans.end as usize)
            else {
                if !multiplexed {
                    row.fill(0);
                }
                continue;
            };
            let (offset, tail) = split
                .filter(|_| index + 1 == field.lines.len())
                .unwrap_or((0, &[]));
            let continuation = tail.iter().map(|span| Span {
                start: offset + span.start,
                ..*span
            });
            for span in spans.iter().copied().chain(continuation) {
                let first = span.first as usize;
                let Some(codes) = field
                    .codes
                    .get(first..first.saturating_add(usize::from(span.count)))
                else {
                    continue;
                };
                let dot = usize::try_from(span.period).unwrap_or(0);
                if dot == 0 {
                    continue;
                }
                let left = usize::try_from(span.start).unwrap_or(usize::MAX);
                let right = left.saturating_add(codes.len().saturating_mul(dot));
                if multiplexed {
                    for run in field
                        .select
                        .iter()
                        .filter(|run| run.raster == line.raster && run.pass == line.source)
                    {
                        let start = run.start as usize;
                        let end = start.saturating_add(run.len as usize);
                        paint(
                            row,
                            colour,
                            codes,
                            left,
                            dot,
                            period,
                            cells(left.max(start), period).min(width)
                                ..cells(right.min(end), period).min(width),
                        );
                    }
                } else {
                    let from = cells(left, period).min(width);
                    let to = cells(right, period).min(width);
                    if covered < from {
                        row[covered * PIXEL_BYTES..from * PIXEL_BYTES].fill(0);
                    }
                    paint(row, colour, codes, left, dot, period, from..to);
                    covered = covered.max(to);
                }
            }
            if !multiplexed && covered < width {
                row[covered * PIXEL_BYTES..].fill(0);
            }
        }
    }

    fn resolve_opening_cut(&mut self, field: &Field<'_>, profile: DacProfile) -> bool {
        if self.native_aperture.is_none() || !field.select.is_empty() {
            return false;
        }
        let Some((line, cut)) = opening_cut_line(field) else {
            return false;
        };
        if let Some(y) = self.order.row(usize::from(line.raster))
            && let Some(spans) = field
                .spans
                .get(line.spans.start as usize..line.spans.end as usize)
        {
            let pitch = self.width * PIXEL_BYTES;
            let row = &mut self.pixels[y * pitch..][..pitch];
            let colour = Colour::new(line.source, profile.table(line.source));
            for span in spans {
                let first = span.first as usize;
                let end = first.saturating_add(usize::from(span.count));
                let dot = usize::try_from(span.period).unwrap_or(0);
                if let Some(codes) = field.codes.get(first..end)
                    && dot != 0
                {
                    let left = usize::try_from(cut.offset)
                        .unwrap_or(usize::MAX)
                        .saturating_add(usize::try_from(span.start).unwrap_or(usize::MAX));
                    let right = left.saturating_add(codes.len().saturating_mul(dot));
                    paint(
                        row,
                        colour,
                        codes,
                        left,
                        dot,
                        self.period,
                        cells(left, self.period).min(self.width)
                            ..cells(right, self.period).min(self.width),
                    );
                }
            }
        }
        true
    }

    fn change_grid(&mut self, width: usize, period: usize) {
        let old_pitch = self.width * PIXEL_BYTES;
        let pitch = width * PIXEL_BYTES;
        let height = self.order.height();
        for i in 0..height {
            // Moving to a wider pitch walks backwards so unread rows survive.
            let i = if pitch > old_pitch { height - i - 1 } else { i };
            self.row_scratch[..old_pitch]
                .copy_from_slice(&self.pixels[i * old_pitch..][..old_pitch]);
            let row = &mut self.pixels[i * pitch..][..pitch];
            for (x, pixel) in row.chunks_exact_mut(PIXEL_BYTES).enumerate() {
                let prev = ((x * period + period / 2) / self.period).min(self.width - 1);
                pixel.copy_from_slice(&self.row_scratch[prev * PIXEL_BYTES..][..PIXEL_BYTES]);
            }
        }
        self.width = width;
        self.period = period;
    }

    fn frame_view(&self) -> (Range<usize>, usize, usize, usize) {
        let pitch = self.width * PIXEL_BYTES;
        let (x, y, width, height) = self.bounds();
        let start = y * pitch + x * PIXEL_BYTES;
        (start..start + pitch * height, width, height, pitch)
    }

    /// Pixels per surface column at an enlargement of `scale`. The fine grid
    /// already holds four or five columns per dot.
    fn columns_per_cell(&self, scale: usize) -> usize {
        if self.period == FINE { 1 } else { scale }
    }

    /// Copy the presented view with `scale` rows per row. Returns its width
    /// and height in pixels.
    pub(crate) fn enlarge(&self, scale: usize, out: &mut Vec<u8>) -> [usize; 2] {
        let (view, width, height, pitch) = self.frame_view();
        let columns = self.columns_per_cell(scale);
        out.clear();
        for row in self.pixels[view].chunks_exact(pitch).take(height) {
            let start = out.len();
            for pixel in row[..width * PIXEL_BYTES].chunks_exact(PIXEL_BYTES) {
                for _ in 0..columns {
                    out.extend_from_slice(pixel);
                }
            }
            let end = out.len();
            for _ in 1..scale {
                out.extend_from_within(start..end);
            }
        }
        [width * columns, out.len() / (width * columns * PIXEL_BYTES)]
    }

    /// Paint `scale` by `scale` codes over each patched dot of an enlarged view.
    /// Lines with another active width than `columns` keep the native pixels,
    /// as `area` does not describe them.
    pub(crate) fn patch<'a>(
        &self,
        scale: usize,
        out: &mut [u8],
        profile: DacProfile,
        (area, columns): (&Range<u16>, u16),
        patches: impl Iterator<Item = top_enhance::Patch<'a>>,
    ) {
        let source = SourceId(top_core::av::SourceId::MegaDrive as u32);
        let palette = Palette::new(profile.table(source));
        let (left, top, width, height) = self.bounds();
        let per_cell = self.columns_per_cell(scale);
        let pitch = width * per_cell * PIXEL_BYTES;
        let start = usize::from(area.start);
        let dot = usize::from(area.end - area.start) / usize::from(columns.max(1));
        if dot == 0 {
            return;
        }
        for patch in patches.filter(|patch| patch.columns == columns) {
            let Some(y) = self
                .order
                .row(usize::from(patch.line))
                .and_then(|row| row.checked_sub(top))
                .filter(|&y| y < height)
            else {
                continue;
            };
            let from = start + usize::from(patch.x) * dot;
            for cell in cells(from, self.period)..cells(from + dot, self.period) {
                let Some(column) = cell.checked_sub(left).filter(|&c| c < width) else {
                    continue;
                };
                for part in 0..per_cell {
                    // The centre of the pixel, in halves of a cell part.
                    let centre = (2 * (cell * per_cell + part) + 1) * self.period;
                    let i = (centre.saturating_sub(2 * per_cell * from) * scale
                        / (2 * per_cell * dot))
                        .min(scale - 1);
                    for (j, codes) in patch.codes.chunks_exact(scale).enumerate() {
                        let at = (y * scale + j) * pitch + (column * per_cell + part) * PIXEL_BYTES;
                        out[at..at + PIXEL_BYTES]
                            .copy_from_slice(&palette.colour(PixelCode(codes[i].0)));
                    }
                }
            }
        }
    }

    #[must_use]
    pub fn frame<'a>(&'a self, info: &'a FieldInfo) -> FrameRef<'a> {
        let (view, width, height, pitch) = self.frame_view();
        FrameRef {
            pixels: &self.pixels[view],
            width: u32::try_from(width).unwrap_or_default(),
            height: u32::try_from(height).unwrap_or_default(),
            pitch: u32::try_from(pitch).unwrap_or_default(),
            format: PixelFormat::Xrgb8888,
            aspect: self.aspect(),
            field: Some(info),
        }
    }

    /// Return a pixel allocation from a released presenter frame for reuse.
    pub(crate) fn recycle_pixels(&mut self, pixels: Vec<u8>) {
        self.pixels = pixels;
    }

    pub(crate) fn resolve_sealed(
        &mut self,
        field: &Field<'_>,
        profile: DacProfile,
        period: usize,
        rows: (u16, u16),
        active: Option<(Range<u16>, u16)>,
    ) -> (Vec<u8>, Range<usize>, FrameLayout) {
        // Sealing supplies every displayed row, including retained rows.
        // Set the layout directly because the returned allocation may have
        // held any earlier field, and all raster bytes will be overwritten.
        self.order = RasterOrder {
            first: usize::from(rows.1),
            counter_end: 512,
            bottom_rows: usize::from(rows.0) + 1,
        };
        self.start_grid(period);
        self.set_active_area(active);
        let raster_end = self.width * PIXEL_BYTES * self.order.height();
        let (view, ..) = self.frame_view();
        let needed = raster_end.max(view.end);
        if self.pixels.len() < needed {
            self.pixels.resize(needed, 0);
        }
        // A pitched crop can include bytes beyond the last raster row.
        self.pixels[raster_end..needed].fill(0);
        self.profile = profile.id;
        if profile.tables.is_empty() {
            self.pixels[..raster_end].fill(0);
        }
        self.resolve_grid(field, profile, period);
        let layout = self.frame(&field.info).into();
        (core::mem::take(&mut self.pixels), view, layout)
    }

    /// On-demand presenter digest, separate from canonical VID2.
    #[must_use]
    pub fn digest(&self) -> SurfaceDigest {
        // Hash packed XRGB words in big-endian order on every host.
        use top_state::{Pod, Put, Xxh64};
        let pitch = self.width * PIXEL_BYTES;
        let (x, y, width, height) = self.bounds();
        let mut hash = Xxh64::new(0);
        self.width().put(&mut hash);
        self.height().put(&mut hash);
        for row in self.pixels.chunks_exact(pitch).skip(y).take(height) {
            let pixels = &row[x * PIXEL_BYTES..][..width * PIXEL_BYTES];
            if cfg!(target_endian = "big") {
                hash.put(pixels);
            } else {
                for word in pixels.chunks_exact(PIXEL_BYTES) {
                    hash.put(&[word[3], word[2], word[1], word[0]]);
                }
            }
        }
        SurfaceDigest {
            profile: self.profile,
            value: hash.finish(),
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct SurfaceDigest {
    pub profile: &'static str,
    pub value: u64,
}

// Number of cell centres strictly before the tick boundary. Doubled ticks
// preserve the half-tick centre even for an odd cell period.
/// The rows of the progressive raster for a field of `rows` rows. The long
/// or short field of an interlaced picture must not move its rectangle.
const fn progressive_rows(rows: usize) -> usize {
    match rows {
        263 => 262,
        312 => 313,
        rows => rows,
    }
}

/// The aspect of a raster whose active part has the aspect `active`, so that
/// a pixel has one shape in both (ADR-0005 §3.2). `width` and `rows` hold the
/// raster's extent and then the active one, in any one unit each.
pub(crate) const fn raster_aspect(active: Ratio, width: [u64; 2], rows: [u64; 2]) -> Ratio {
    let numerator = active.numerator * width[0] * rows[1];
    let denominator = active.denominator.get() * width[1] * rows[0];
    let (mut divisor, mut rest) = (numerator, denominator);
    while rest != 0 {
        (divisor, rest) = (rest, divisor % rest);
    }
    if divisor == 0 {
        return active;
    }
    match core::num::NonZeroU64::new(denominator / divisor) {
        Some(denominator) => Ratio {
            numerator: numerator / divisor,
            denominator,
        },
        None => active,
    }
}

pub(crate) const fn cells(ticks: usize, period: usize) -> usize {
    ticks
        .saturating_mul(2)
        .saturating_sub(period)
        .div_ceil(2 * period)
}

/// The first cell of each dot in a span, in order. Dots of a whole number of
/// cells need one division for the span instead of one for each dot.
struct DotCells {
    tick: usize,
    dot: usize,
    period: usize,
    cell: usize,
    step: Option<usize>,
}

impl DotCells {
    fn new(tick: usize, dot: usize, period: usize) -> Self {
        Self {
            tick,
            dot,
            period,
            cell: cells(tick, period),
            step: (dot % period == 0).then(|| dot / period),
        }
    }

    /// Move to the next dot and return its first cell.
    fn advance(&mut self) -> usize {
        self.tick = self.tick.saturating_add(self.dot);
        self.cell = match self.step {
            Some(step) => self.cell.saturating_add(step),
            None => cells(self.tick, self.period),
        };
        self.cell
    }
}

fn paint(
    row: &mut [u8],
    colour: Colour<'_>,
    codes: &[PixelCode],
    left: usize,
    dot: usize,
    period: usize,
    clip: core::ops::Range<usize>,
) {
    // Most spans need one table. Reduce tags without an early exit so this
    // check can vectorize; do not select a table and shift for every pixel.
    if let Colour::Indexed(palette) = colour
        && palette.lacks_mode4
        && codes.iter().fold(0, |tags, code| tags | code.0) & PixelCode::MD_MODE4 != 0
    {
        paint_legacy(row, palette, codes, left, dot, period, clip);
    } else {
        paint_table(row, colour, codes, left, dot, period, clip);
    }
}

/// A legacy MD profile can cross modes within a span. Select its fallback
/// once per contiguous mode run, leaving both pixel loops as plain lookups.
#[cold]
fn paint_legacy(
    row: &mut [u8],
    palette: Palette<'_>,
    codes: &[PixelCode],
    left: usize,
    dot: usize,
    period: usize,
    clip: core::ops::Range<usize>,
) {
    let mut offset = 0;
    for run in codes.chunk_by(|a, b| (a.0 ^ b.0) & PixelCode::MD_MODE4 == 0) {
        let run_left = left.saturating_add(offset * dot);
        let run_right = run_left.saturating_add(run.len() * dot);
        let palette = if run[0].0 & PixelCode::MD_MODE4 != 0 {
            Palette::new(MEASURED.tables.first())
        } else {
            palette
        };
        paint_table(
            row,
            Colour::Indexed(palette),
            run,
            run_left,
            dot,
            period,
            clip.start.max(cells(run_left, period))..clip.end.min(cells(run_right, period)),
        );
        offset += run.len();
    }
}

fn paint_table(
    row: &mut [u8],
    colour: Colour<'_>,
    codes: &[PixelCode],
    left: usize,
    dot: usize,
    period: usize,
    clip: core::ops::Range<usize>,
) {
    if clip.is_empty() {
        return;
    }
    let from = clip.start;
    let to = clip.end;
    let dest = &mut row[from * PIXEL_BYTES..to * PIXEL_BYTES];
    if from == cells(left, period) && dest.len() == codes.len() * (dot / period) * 4 {
        match (dot, period) {
            (a, b) if a == b => return paint_aligned::<4>(dest, colour, codes),
            (24, FINE) => return paint_aligned::<16>(dest, colour, codes),
            (30, FINE) => return paint_aligned::<20>(dest, colour, codes),
            _ => {}
        }
    }
    for (x, pixel) in (from..to).zip(dest.chunks_exact_mut(PIXEL_BYTES)) {
        let centre = x * period + period / 2;
        let code = codes[(centre - left) / dot];
        pixel.copy_from_slice(&match colour {
            Colour::Indexed(palette) => palette.colour(code),
            Colour::Jaguar => jaguar_colour(code),
        });
    }
}

/// Only invoked for spans whose dots each cover an equal number of cells.
fn paint_aligned<const BYTES: usize>(dest: &mut [u8], colour: Colour<'_>, codes: &[PixelCode]) {
    match colour {
        Colour::Indexed(palette) => {
            fill_dots::<BYTES>(dest, codes, |code| palette.colour(code));
        }
        Colour::Jaguar => fill_dots::<BYTES>(dest, codes, jaguar_colour),
    }
}

fn fill_dots<const BYTES: usize>(
    dest: &mut [u8],
    codes: &[PixelCode],
    resolve: impl Fn(PixelCode) -> [u8; 4],
) {
    for (run, &code) in dest.chunks_exact_mut(BYTES).zip(codes) {
        let pixel = resolve(code);
        for dst in run.chunks_exact_mut(PIXEL_BYTES) {
            dst.copy_from_slice(&pixel);
        }
    }
}

pub(crate) const PAIR_WIDTH: u16 = GG_LCD_WIDTH * 2;
pub(crate) const PAIR_HEIGHT: u16 = 144;
const GG_LCD_WIDTH: u16 = 160;
pub(crate) const PAIR_ASPECT: Ratio = Ratio {
    numerator: 20,
    denominator: core::num::NonZeroU64::new(9).unwrap(),
};

pub(crate) struct GgComposite {
    pixels: Vec<u8>,
    lcd_lines: Vec<top_core::av::SourceLine>,
    lcd_spans: Vec<top_core::av::SourceSpan>,
    lcd_codes: Vec<PixelCode>,
}

impl GgComposite {
    pub(crate) fn new() -> Self {
        Self {
            pixels: vec![0; usize::from(PAIR_WIDTH) * usize::from(PAIR_HEIGHT) * PIXEL_BYTES],
            lcd_lines: vec![top_core::av::SourceLine::default(); usize::from(PAIR_HEIGHT)],
            lcd_spans: vec![top_core::av::SourceSpan::default(); usize::from(PAIR_HEIGHT)],
            lcd_codes: vec![PixelCode(0); usize::from(GG_LCD_WIDTH) * usize::from(PAIR_HEIGHT)],
        }
    }

    pub(crate) fn clear(&mut self) {
        self.pixels.fill(0);
    }

    pub(crate) fn copy_picture_from(&mut self, other: &Self) {
        self.show(&other.pixels);
    }

    /// Show both screens again from the pixels of an earlier frame.
    pub(crate) fn show(&mut self, pixels: &[u8]) {
        self.pixels.copy_from_slice(pixels);
    }

    pub(crate) fn resolve(
        &mut self,
        seat: crate::GgSeat,
        field: &top_core::av::Field<'_>,
        aperture: Option<top_core::sms::VideoAperture>,
        opening: Option<(u16, u16, u64)>,
    ) -> Option<u64> {
        use top_core::{
            av::{FieldWriter, FrameSink},
            sms::DOT_PERIOD,
        };
        // Unsupported 240-line LCD timing holds the previous picture.
        let aperture = aperture?;
        let half = seat as usize * usize::from(GG_LCD_WIDTH) * PIXEL_BYTES;
        let pitch = usize::from(PAIR_WIDTH) * PIXEL_BYTES;
        let palette = Palette::new(GG_RGB444.tables.first());
        let mut lcd = FieldWriter::new(
            &mut self.lcd_lines,
            &mut self.lcd_spans,
            &mut self.lcd_codes,
        );
        let mut count = 0;
        for row in self.pixels.chunks_exact_mut(pitch) {
            row[half..][..usize::from(GG_LCD_WIDTH) * PIXEL_BYTES].fill(0);
        }
        for (index, line) in field.lines.iter().enumerate() {
            if !(aperture.y..aperture.y + aperture.height).contains(&line.raster) {
                continue;
            }
            let y = usize::from(line.raster - aperture.y);
            let row =
                &mut self.pixels[y * pitch + half..][..usize::from(GG_LCD_WIDTH) * PIXEL_BYTES];
            let offset = opening
                .filter(|_| index == 0)
                .map_or(0, |(_, x, _)| usize::from(x));
            let spans = &field.spans[line.first_span as usize..][..line.span_count as usize];
            for span in spans {
                let Ok(start) = usize::try_from(span.start) else {
                    continue;
                };
                let x = offset + start / usize::from(DOT_PERIOD);
                let codes = &field.codes[span.first as usize..][..usize::from(span.count)];
                let left = x.max(usize::from(aperture.x));
                let right = (x + codes.len()).min(usize::from(aperture.x + aperture.width));
                if left >= right {
                    continue;
                }
                let dots = &codes[left - x..right - x];
                let destination = (left - usize::from(aperture.x)) * PIXEL_BYTES;
                paint_aligned::<4>(
                    &mut row[destination..][..dots.len() * PIXEL_BYTES],
                    Colour::Indexed(palette),
                    dots,
                );
                lcd.span(
                    top_core::av::Span {
                        raster: line.raster,
                        start: line.origin
                            + span.start
                            + ((left - x) * usize::from(DOT_PERIOD)) as u64,
                        period: DOT_PERIOD.into(),
                    },
                    dots,
                );
                count += dots.len();
            }
        }
        let mut image = lcd.finish(field.info);
        image.source = field.source;
        image.info.complete &= count == usize::from(GG_LCD_WIDTH) * usize::from(PAIR_HEIGHT);
        image.digest()
    }

    pub(crate) fn frame<'a>(&'a self, info: &'a top_host_api::FieldInfo) -> FrameRef<'a> {
        FrameRef {
            pixels: &self.pixels,
            width: u32::from(PAIR_WIDTH),
            height: u32::from(PAIR_HEIGHT),
            pitch: u32::from(PAIR_WIDTH) * 4,
            format: PixelFormat::Xrgb8888,
            aspect: PAIR_ASPECT,
            field: Some(info),
        }
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use core::num::NonZeroU64;
    use top_host_api::{Aperture, FieldInfo, Line, Parity, SelectRun, Span, Time, VideoStandard};

    const SOURCE: SourceId = SourceId(0);
    const TEST: DacProfile = DacProfile {
        id: "geometry/1",
        tables: &[
            DacTable {
                source: SOURCE,
                colour_bits: 1,
                rgb: &[0x0011_2233, 0x0044_5566, 0x0077_8899, 0x00aa_bbcc],
            },
            DacTable {
                source: SourceId(1),
                colour_bits: 1,
                rgb: &[0x00aa_11bb, 0x0022_cc33],
            },
        ],
    };
    const INFO: FieldInfo = FieldInfo {
        index: 0,
        start: Time::md(0),
        end: Time::md(96),
        parity: Parity::Progressive,
        aligned: false,
        start_cut: None,
        complete: true,
        standard: VideoStandard::Ntsc,
        aperture: Aperture::FullRaster,
    };
    const ASPECT: Ratio = Ratio {
        numerator: 4,
        denominator: NonZeroU64::new(3).unwrap(),
    };

    #[test]
    fn ti_active_and_border_indices_reach_the_shared_software_frame() {
        let source = SourceId(top_core::av::SourceId::DiscreteTiVdp as u32);
        let mut surface = Surface::new(NonZeroU16::new(90).unwrap(), NonZeroU16::MIN, ASPECT);
        for (profile, tag, cyan) in [
            (TI_COMPOSITE, PixelCode::TI_COMPONENT, 0x0033_dde6),
            (TI_COMPONENT, PixelCode::TI_COMPOSITE, 0x0042_ecf5),
        ] {
            let field = Field {
                info: INFO,
                lines: &[Line {
                    source,
                    raster: 0,
                    origin: Time::md(0),
                    spans: 0..1,
                }],
                spans: &[Span {
                    start: 0,
                    period: 30,
                    count: 3,
                    first: 0,
                }],
                codes: &[
                    PixelCode(tag | 0x7),
                    PixelCode(tag | (1 << 19) | 0xf),
                    PixelCode(1 << 18),
                ],
                select: &[],
            };
            surface.resolve(&field, profile);
            assert_eq!(row(&surface, 0), [cyan, 0x00ff_ffff, 0]);
        }
    }

    #[test]
    fn dot_cells_match_a_division_for_each_dot() {
        for period in [5, FINE, 8, 24, 30] {
            for dot in [0, 4, 5, 6, 8, 20, 24, 27, 30, 48] {
                for start in 0..2 * period {
                    let mut dots = DotCells::new(start, dot, period);
                    assert_eq!(dots.cell, cells(start, period));
                    for n in 1..40 {
                        assert_eq!(
                            dots.advance(),
                            cells(start + n * dot, period),
                            "start={start} dot={dot} period={period} n={n}"
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn measured_mode_5_resolves_each_rgb_code_and_gain() {
        let palette = Palette::new(MEASURED.table(SOURCE));
        let levels = [
            [0, 52, 87, 116, 144, 172, 206, 255],
            [0, 29, 52, 70, 87, 101, 116, 130],
            [130, 144, 158, 172, 187, 206, 228, 255],
        ];
        for (gain, ramp) in (0_u32..).zip(levels) {
            for (r, red) in (0_u32..).zip(ramp) {
                for (g, green) in (0_u32..).zip(ramp) {
                    for (b, blue) in (0_u32..).zip(ramp) {
                        let code = (gain << 16) | (b << 9) | (g << 5) | (r << 1);
                        let expected = u32::from_be_bytes([0, red, green, blue]);
                        assert_eq!(palette.colour(PixelCode(code)), expected.to_ne_bytes());
                        assert_eq!(palette.colour(PixelCode(code | (1 << 18))), [0; 4]);
                    }
                }
            }
        }
    }

    #[test]
    fn measured_md_mode4_uses_four_dac_steps_on_each_channel() {
        let palette = Palette::new(MEASURED.table(SOURCE));
        let levels = [0, 99, 162, 255];
        for (r, red) in (0_u32..).zip(levels) {
            for (g, green) in (0_u32..).zip(levels) {
                for (b, blue) in (0_u32..).zip(levels) {
                    let code = PixelCode::MD_MODE4 | (b << 9) | (g << 5) | (r << 1);
                    assert_eq!(
                        palette.colour(PixelCode(code)),
                        u32::from_be_bytes([0, red, green, blue]).to_ne_bytes()
                    );
                }
            }
        }
    }

    // Freeze the pre-hoist per-pixel semantics as the output oracle.
    fn reference(table: Option<&DacTable>, code: PixelCode) -> u32 {
        if code.0 & (1 << 18) != 0 {
            return 0;
        }
        let Some(table) = table.filter(|table| table.colour_bits <= 15) else {
            return 0;
        };
        let table = if code.0 & PixelCode::MD_MODE4 != 0
            && (1 << table.colour_bits) <= PixelCode::MD_MODE4
            && table.source == crate::MD_VIDEO
        {
            &MEASURED.tables[0]
        } else {
            table
        };
        let colours = 1 << table.colour_bits;
        let index = ((code.0 >> 16) & 3) * colours + (code.0 & (colours - 1));
        table.rgb.get(index as usize).copied().unwrap_or(0) & 0x00ff_ffff
    }

    #[allow(clippy::large_stack_arrays)] // Evaluated into static storage.
    const fn helper_palette() -> [u32; 16384] {
        let mut rgb = [0; 16384];
        let mut i = 0;
        while i < rgb.len() {
            let [a, b, ..] = i.to_le_bytes();
            rgb[i] = u32::from_be_bytes([0, a, b, a ^ b]);
            i += 1;
        }
        rgb
    }

    #[test]
    fn indexed_gain_and_blanking_match_scalar_lookup_at_every_width() {
        // The same table is oversized below 12 bits, exact at 12 and short
        // above it. Use a non-MD source to test the lookup after mode selection.
        static RGB: [u32; 16384] = helper_palette();
        for colour_bits in 0..=15 {
            let table = DacTable {
                source: SourceId(1),
                colour_bits,
                rgb: &RGB,
            };
            let palette = Palette::new(Some(&table));
            for raw in 0..(1 << 19) {
                // Higher flags must contribute neither gain nor colour.
                let code = PixelCode(raw | 0xfff8_0000);
                assert_eq!(
                    palette.colour(code),
                    reference(Some(&table), code).to_ne_bytes(),
                    "bits={colour_bits} code={code:?}"
                );
            }
        }
    }

    fn assert_resolved_profile(
        profile: DacProfile,
        source: SourceId,
        codes: &[PixelCode],
        dot: usize,
        left: usize,
        grid: usize,
    ) {
        let ticks = left + codes.len() * dot;
        let mut surface = Surface::new(
            NonZeroU16::new(u16::try_from(ticks).unwrap()).unwrap(),
            NonZeroU16::MIN,
            ASPECT,
        );
        let clip = left + dot + 1..ticks - dot;
        let selection = [SelectRun {
            raster: 0,
            start: u32::try_from(clip.start).unwrap(),
            len: u32::try_from(clip.len()).unwrap(),
            pass: source,
        }];
        surface.resolve_grid(
            &Field {
                info: INFO,
                lines: &[Line {
                    source,
                    raster: 0,
                    origin: Time::md(0),
                    spans: 0..1,
                }],
                spans: &[Span {
                    start: u64::try_from(left).unwrap(),
                    period: u64::try_from(dot).unwrap(),
                    count: u16::try_from(codes.len()).unwrap(),
                    first: 0,
                }],
                codes,
                select: if left == 7 { &selection } else { &[] },
            },
            profile,
            grid,
        );
        let actual = row(&surface, 0);
        let expected: Vec<_> = (0..actual.len())
            .map(|x| {
                let centre = x * grid + grid / 2;
                if centre < left || centre >= ticks || (left == 7 && !clip.contains(&centre)) {
                    0
                } else {
                    reference(profile.table(source), codes[(centre - left) / dot])
                }
            })
            .collect();
        assert_eq!(
            actual, expected,
            "{} source={source:?} dot={dot} left={left} grid={grid}",
            profile.id
        );
    }

    #[test]
    fn resolver_matches_scalar_lookup_across_profiles_and_mode_runs() {
        const HELPER: DacProfile = DacProfile {
            id: "helper/12",
            tables: &[DacTable {
                source: SOURCE,
                colour_bits: 12,
                rgb: &helper_palette(),
            }],
        };
        let profiles = [
            MEASURED,
            PLACEHOLDER,
            HELPER,
            TEST, // Short tables, legacy MD fallback and a non-MD source.
            DacProfile {
                id: "invalid/16",
                tables: &[DacTable {
                    source: SOURCE,
                    colour_bits: 16,
                    rgb: &[0x00ff_ffff],
                }],
            },
            DacProfile {
                id: "zero/0",
                tables: &[DacTable {
                    source: SOURCE,
                    colour_bits: 0,
                    rgb: &[0x0012_3456],
                }],
            },
        ];
        let values = [
            0,
            1,
            0x222,
            0xfff,
            1 << 16,
            (1 << 16) | 0x222,
            (2 << 16) | 0xfff,
            (3 << 16) | 0x222,
            1 << 18,
            (1 << 18) | 0x222,
            (1 << 19) | 1,
        ];
        for profile in profiles {
            for source in [SOURCE, SourceId(1)] {
                for mode in [0, PixelCode::MD_MODE4, u32::MAX] {
                    let codes: Vec<_> = values
                        .iter()
                        .enumerate()
                        .map(|(i, &code)| {
                            let tag = if mode == u32::MAX {
                                if i / 3 % 2 == 0 {
                                    0
                                } else {
                                    PixelCode::MD_MODE4
                                }
                            } else {
                                mode
                            };
                            PixelCode(code | tag)
                        })
                        .collect();
                    for dot in [24, 27, 30] {
                        for left in [0, 5, 7] {
                            for grid in [dot, FINE] {
                                assert_resolved_profile(profile, source, &codes, dot, left, grid);
                            }
                        }
                    }
                }
            }
        }
    }

    fn row(surface: &Surface, raster: usize) -> Vec<u32> {
        let frame = surface.frame(&INFO);
        let pitch = frame.pitch as usize;
        frame.pixels[raster * pitch..][..pitch]
            .chunks_exact(4)
            .map(|p| u32::from_ne_bytes(p.try_into().unwrap()))
            .collect()
    }

    #[test]
    fn jaguar_field_decodes_red_bit_18_and_native_words() {
        let mut surface = Surface::new(NonZeroU16::new(24).unwrap(), NonZeroU16::MIN, ASPECT);
        let field = Field {
            info: INFO,
            lines: &[Line {
                source: JAG_VIDEO,
                raster: 0,
                origin: Time::jag(0),
                spans: 0..1,
            }],
            spans: &[Span {
                start: 0,
                period: 6,
                count: 4,
                first: 0,
            }],
            codes: &[
                PixelCode(0x1004_0000),
                PixelCode(0x1100_f0ff),
                PixelCode(0x1102_0001),
                PixelCode(0x9000_0000),
            ],
            select: &[],
        };
        surface.resolve(&field, PLACEHOLDER);
        assert_eq!(row(&surface, 0), [0x0004_0000, 0x00fe_0000, 0x0000_0400, 0]);
        assert_eq!(surface.digest().profile, top_core::jag::present::PROFILE);
    }

    #[test]
    fn md_raster_wraps_top_rows_before_active_and_retains_missing_counters() {
        let mut surface = Surface::new(
            NonZeroU16::new(30).unwrap(),
            NonZeroU16::new(512).unwrap(),
            ASPECT,
        );
        surface.set_md_raster_order(234, 485);
        let line = |raster, first| Line {
            source: SOURCE,
            raster,
            origin: Time::md(0),
            spans: first..first + 1,
        };
        let field = Field {
            info: INFO,
            // In emission order, the bottom comes first.
            lines: &[line(224, 1), line(501, 2), line(0, 0), line(224, 3)],
            spans: &[0, 1, 2, 3].map(|first| Span {
                start: 0,
                period: 30,
                count: 1,
                first,
            }),
            codes: &[
                PixelCode(0),
                PixelCode(1),
                PixelCode(1 << 16),
                PixelCode((1 << 16) | 1),
            ],
            select: &[],
        };
        surface.resolve(&field, TEST);
        assert_eq!(surface.height(), 262);
        assert_eq!(row(&surface, 16), [0x0077_8899]);
        assert_eq!(row(&surface, 27), [0x0011_2233]);
        assert_eq!(row(&surface, 251), [0x00aa_bbcc]);

        surface.set_md_raster_order(234, 484);
        surface.resolve(
            &Field {
                lines: &[],
                ..field
            },
            TEST,
        );
        assert_eq!(surface.height(), 263);
        assert_eq!(row(&surface, 0), [0]);
        assert_eq!(row(&surface, 17), [0x0077_8899]);
        assert_eq!(row(&surface, 28), [0x0011_2233]);
        assert_eq!(row(&surface, 252), [0x00aa_bbcc]);
    }

    /// Width to height of one pixel, as a reduced fraction.
    pub(crate) fn pixel_shape((aspect, width, height): (Ratio, u32, u32)) -> Ratio {
        raster_aspect(aspect, [1, u64::from(width)], [1, u64::from(height)])
    }

    #[test]
    fn a_pixel_keeps_its_shape_between_the_active_area_and_the_full_raster() {
        // The rasters are those of the VDP's vertical counter for each
        // television and height; the spans are ADR-0005 §3.2's.
        for (rows, lines, full_rows) in [
            ((0xea, 0x1e5), 224, 262),
            ((511, 512), 240, 512),
            ((0x102, 0x1ca), 224, 313),
            ((0x10a, 0x1d2), 240, 313),
        ] {
            for (ticks, grids) in [(1470..9150, [30, 6]), (1206..8886, [24, 6])] {
                for period in grids {
                    let mut surface = Surface::md();
                    surface.set_md_raster_order(rows.0, rows.1);
                    surface.start_grid(period);
                    let [active, full] = [true, false].map(|cropped| {
                        surface.show_area((ticks.clone(), lines), cropped);
                        let frame = surface.frame(&INFO);
                        (frame.aspect, frame.width, frame.height)
                    });
                    assert_eq!(active.0, ASPECT);
                    assert_eq!((active.2, full.2), (u32::from(lines), full_rows));
                    assert!(full.1 > active.1);
                    assert_eq!(
                        pixel_shape(active),
                        pixel_shape(full),
                        "{lines} of {full_rows} rows, {period}-tick grid"
                    );
                }
            }
        }
    }

    #[test]
    fn the_two_fields_of_an_interlaced_picture_share_one_rectangle() {
        for (even, odd) in [
            ((0xea, 0x1e5), (0xea, 0x1e4)),
            ((0x102, 0x1ca), (0x101, 0x1ca)),
        ] {
            let aspect = [even, odd].map(|(last, first)| {
                let mut surface = Surface::md();
                surface.set_md_raster_order(last, first);
                surface.show_area((1206..8886, 224), false);
                surface.aspect()
            });
            assert_eq!(aspect[0], aspect[1]);
        }
    }

    #[test]
    fn native_grid_retains_missing_rows_and_places_later_line() {
        let mut surface = Surface::new(
            NonZeroU16::new(60).unwrap(),
            NonZeroU16::new(3).unwrap(),
            ASPECT,
        );
        let line = |raster, spans| Line {
            source: SOURCE,
            raster,
            origin: Time::md(0),
            spans,
        };
        let field = Field {
            info: INFO,
            lines: &[line(2, 0..1), line(1, 1..2), line(2, 2..3)],
            spans: &[
                Span {
                    start: 0,
                    period: 30,
                    count: 2,
                    first: 0,
                },
                Span {
                    start: 0,
                    period: 30,
                    count: 2,
                    first: 2,
                },
                Span {
                    start: 30,
                    period: 30,
                    count: 1,
                    first: 4,
                },
            ],
            codes: &[
                PixelCode(0),
                PixelCode(1),
                PixelCode(1),
                PixelCode(0),
                PixelCode(1 << 16),
            ],
            select: &[],
        };
        surface.resolve(&field, TEST);
        assert_eq!(surface.frame(&INFO).width, 2);
        assert_eq!(surface.frame(&INFO).aspect, ASPECT);
        assert_eq!(row(&surface, 0), [0, 0]);
        assert_eq!(row(&surface, 1), [0x0044_5566, 0x0011_2233]);
        assert_eq!(row(&surface, 2), [0, 0x0077_8899]);

        let mixed = Field {
            lines: &[line(0, 0..2)],
            spans: &[
                Span {
                    start: 0,
                    period: 24,
                    count: 1,
                    first: 0,
                },
                Span {
                    start: 24,
                    period: 30,
                    count: 1,
                    first: 1,
                },
            ],
            ..field
        };
        surface.resolve(&mixed, TEST);
        assert_eq!(surface.frame(&INFO).width, 10);
        assert_eq!(
            row(&surface, 0),
            [0x0011_2233; 4]
                .into_iter()
                .chain([0x0044_5566; 5])
                .chain([0])
                .collect::<Vec<_>>()
        );
        assert_eq!(
            row(&surface, 1),
            [0x0044_5566; 5]
                .into_iter()
                .chain([0x0011_2233; 5])
                .collect::<Vec<_>>()
        );
        assert_eq!(surface.digest().profile, "geometry/1");
    }

    #[test]
    fn fine_grid_samples_the_centre_and_honours_select_runs() {
        let mut surface = Surface::new(NonZeroU16::new(30).unwrap(), NonZeroU16::MIN, ASPECT);
        let field = Field {
            info: INFO,
            lines: &[
                Line {
                    source: SOURCE,
                    raster: 0,
                    origin: Time::md(0),
                    spans: 0..1,
                },
                Line {
                    source: SourceId(1),
                    raster: 0,
                    origin: Time::md(0),
                    spans: 1..2,
                },
            ],
            spans: &[
                Span {
                    start: 4,
                    period: 8,
                    count: 3,
                    first: 0,
                },
                Span {
                    start: 0,
                    period: 30,
                    count: 1,
                    first: 3,
                },
            ],
            codes: &[PixelCode(0), PixelCode(1), PixelCode(1 << 18), PixelCode(0)],
            select: &[
                SelectRun {
                    raster: 0,
                    start: 0,
                    len: 20,
                    pass: SOURCE,
                },
                SelectRun {
                    raster: 0,
                    start: 20,
                    len: 6,
                    pass: SourceId(1),
                },
                SelectRun {
                    raster: 0,
                    start: 26,
                    len: 4,
                    pass: SOURCE,
                },
            ],
        };
        surface.resolve(&field, TEST);
        // Centres are 3, 9, 15, 21, 27 ticks.
        assert_eq!(
            row(&surface, 0),
            [0, 0x0011_2233, 0x0044_5566, 0x00aa_11bb, 0]
        );
    }
}
