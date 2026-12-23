// SPDX-License-Identifier: MPL-2.0
use super::{DacProfile, Field, FrameRef, Palette, PixelFormat, Ratio, Surface, Vec, cells};

/// Host-only pixel buffer for an adapter view. All panes share the MD time grid.
#[derive(Clone, Default)]
pub(crate) struct MarsPicture {
    pub(crate) info: Option<top_host_api::FieldInfo>,
    composite_grid: Option<(usize, usize, usize)>,
    pixels: Vec<u8>,
    width: u32,
    height: u32,
    aspect: Option<Ratio>,
}
/// Active composite pixels only, independent of the desktop view or its clock grid.
pub(crate) struct MarsSnapshot {
    pub(crate) info: top_host_api::FieldInfo,
    width: u32,
    height: u32,
    aspect: Ratio,
    rgb: alloc::boxed::Box<[u8]>,
}
impl crate::rewind::RewindPicture for MarsSnapshot {
    fn retained_bytes(&self) -> usize {
        core::mem::size_of::<Self>() + self.rgb.len()
    }
}
/// The first cell of each dot in a span, equal to [`cells`] at every tick.
struct Edges {
    cell: usize,
    tick: usize,
    dot: usize,
    period: usize,
    /// Cells per dot when dots fill whole cells. Past cell 0 the edges are
    /// then evenly spaced, so only the first one needs a division.
    step: Option<usize>,
}
impl Edges {
    fn new(tick: usize, dot: usize, period: usize) -> Self {
        let step = (dot.is_multiple_of(period) && tick >= period).then(|| dot / period);
        Self {
            cell: cells(tick, period),
            tick,
            dot,
            period,
            step,
        }
    }

    #[inline]
    fn advance(&mut self) {
        if let Some(step) = self.step {
            self.cell = self.cell.saturating_add(step);
        } else {
            self.tick = self.tick.saturating_add(self.dot);
            self.cell = cells(self.tick, self.period);
        }
    }
}
impl MarsPicture {
    pub(crate) fn digest(&self, profile: DacProfile) -> crate::SurfaceDigest {
        use top_state::{Pod, Xxh64};
        let mut hash = Xxh64::new(0);
        self.width.put(&mut hash);
        self.height.put(&mut hash);
        for pixel in self.pixels.chunks_exact(4) {
            use top_state::Put;
            hash.put(&u32::from_ne_bytes(pixel.try_into().unwrap()).to_be_bytes());
        }
        crate::SurfaceDigest {
            profile: profile.id,
            value: hash.finish(),
        }
    }

    /// Sample the active 24-tick raster from an already resolved composite.
    /// A coarser presentation grid cannot supply all native sample points.
    pub(crate) fn copy_native(
        &mut self,
        presented: &Self,
        layout: &mut Surface,
        active: (core::ops::Range<u16>, u16),
        info: &top_host_api::FieldInfo,
    ) -> bool {
        let Some((period, left, top)) = presented.composite_grid else {
            return false;
        };
        if presented.info.as_ref() != Some(info) || 24 % period != 0 {
            return false;
        }
        let area = layout.active.take();
        let previous = layout.period;
        layout.set_active_area(Some(active));
        layout.start_grid(24);
        let (x, y, width, height) = layout.bounds();
        layout.start_grid(previous);
        layout.active = area;
        let step = 24 / period;
        let stride = presented.width as usize;
        let Some(x) = (x * step).checked_sub(left) else {
            return false;
        };
        let Some(y) = y.checked_sub(top) else {
            return false;
        };
        if x + (width - 1) * step >= stride || y + height > presented.height as usize {
            return false;
        }
        self.pixels.clear();
        for row in y..y + height {
            let start = (row * stride + x) * 4;
            if step == 1 {
                self.pixels
                    .extend_from_slice(&presented.pixels[start..start + width * 4]);
            } else {
                for col in 0..width {
                    let i = start + col * step * 4;
                    self.pixels.extend_from_slice(&presented.pixels[i..i + 4]);
                }
            }
        }
        self.width = u32::try_from(width).expect("native raster width");
        self.height = u32::try_from(height).expect("native raster height");
        // The active picture alone, whatever part `presented` shows.
        self.aspect = Some(layout.aspect);
        self.info = Some(*info);
        true
    }

    pub(crate) fn render_native(
        &mut self,
        layout: &mut Surface,
        profile: DacProfile,
        field: &Field<'_>,
        active: (core::ops::Range<u16>, u16),
        info: &top_host_api::FieldInfo,
    ) {
        let area = layout.active.take();
        let period = layout.period;
        layout.set_active_area(Some(active));
        self.render(
            layout,
            profile,
            field,
            None,
            crate::S32xView::Composite,
            info,
            true,
        );
        layout.start_grid(period);
        layout.active = area;
    }

    pub(crate) fn snapshot(&self) -> MarsSnapshot {
        MarsSnapshot {
            info: self.info.unwrap(),
            width: self.width,
            height: self.height,
            aspect: self.aspect.unwrap(),
            rgb: self
                .pixels
                .chunks_exact(4)
                .flat_map(|p| {
                    let [_, r, g, b] = u32::from_ne_bytes(p.try_into().unwrap()).to_be_bytes();
                    [r, g, b]
                })
                .collect(),
        }
    }

    pub(crate) fn restore(&mut self, snapshot: &MarsSnapshot) {
        self.composite_grid = None;
        self.info = Some(snapshot.info);
        self.width = snapshot.width;
        self.height = snapshot.height;
        self.aspect = Some(snapshot.aspect);
        self.pixels.clear();
        self.pixels.extend(
            snapshot
                .rgb
                .chunks_exact(3)
                .flat_map(|p| u32::from_be_bytes([0, p[0], p[1], p[2]]).to_ne_bytes()),
        );
    }

    /// Show a stored picture without padding between its rows.
    pub(crate) fn restore_frame(&mut self, info: &top_host_api::FieldInfo, frame: &FrameRef<'_>) {
        self.composite_grid = None;
        self.info = Some(*info);
        self.width = frame.width;
        self.height = frame.height;
        self.aspect = Some(frame.aspect);
        self.pixels.clear();
        self.pixels.extend_from_slice(frame.pixels);
    }

    pub(crate) fn frame<'a>(&'a self, info: &'a top_host_api::FieldInfo) -> FrameRef<'a> {
        FrameRef {
            pixels: &self.pixels,
            width: self.width,
            height: self.height,
            pitch: self.width * 4,
            format: PixelFormat::Xrgb8888,
            aspect: self.aspect.expect("rendered field"),
            field: Some(info),
        }
    }
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn render<'a>(
        &'a mut self,
        surface: &mut Surface,
        profile: DacProfile,
        composite: &Field<'_>,
        layers: Option<&Field<'_>>,
        view: crate::S32xView,
        info: &'a top_host_api::FieldInfo,
        native: bool,
    ) -> FrameRef<'a> {
        use crate::S32xView;
        // H32 MD dots and MARS dots have different periods. Choose a grid
        // that preserves every source dot when the layer tap is present.
        let period = if native {
            24
        } else {
            surface.field_grid_period(layers.unwrap_or(composite))
        };
        surface.start_grid(period);
        let (x, y, width, height) = surface.bounds();
        self.composite_grid = (view == S32xView::Composite).then_some((period, x, y));
        let panes = view.panes();
        let stride = width * panes;
        self.pixels.resize(stride * height * 4, 0);
        self.pixels.fill(0);
        let layered = view != S32xView::Composite;
        let palette = Palette::new(profile.table(crate::MD_VIDEO));
        let sources = if layered { layers } else { None };
        for (field, is_composite) in sources
            .map(|layer| (layer, false))
            .into_iter()
            .chain((!layered || panes == 3).then_some((composite, true)))
        {
            for line in field.lines {
                let mars = line.source.0 == top_core::av::SourceId::MarsVdp as u32;
                if (view == S32xView::MegaDrive && mars) || (view == S32xView::Mars && !mars) {
                    continue;
                }
                let Some(row) = surface
                    .order
                    .row(usize::from(line.raster))
                    .and_then(|row| row.checked_sub(y))
                    .filter(|&row| row < height)
                else {
                    continue;
                };
                let pane = if is_composite && panes == 3 {
                    2
                } else {
                    usize::from(panes >= 2 && mars)
                };
                let start = (row * stride + pane * width) * 4;
                let row_pixels = &mut self.pixels[start..start + width * 4];
                let offset = field
                    .info
                    .start_cut
                    .filter(|cut| cut.raster == line.raster && line.origin == field.info.start)
                    .map_or(0, |cut| usize::try_from(cut.offset).unwrap_or(usize::MAX));
                for span in &field.spans[line.spans.start as usize..line.spans.end as usize] {
                    let dot = usize::try_from(span.period).unwrap_or(0);
                    let tick =
                        offset.saturating_add(usize::try_from(span.start).unwrap_or(usize::MAX));
                    let clip = |cell: usize| cell.saturating_sub(x).min(width);
                    // A dot starts where the one before it ends.
                    let mut edges = Edges::new(tick, dot, period);
                    let mut right = clip(edges.cell);
                    for &code in &field.codes
                        [span.first as usize..span.first as usize + usize::from(span.count)]
                    {
                        let left = right;
                        edges.advance();
                        right = clip(edges.cell);
                        let rgb = if u32::from(code.source_tag())
                            == top_core::av::SourceId::MarsVdp as u32
                        {
                            // Through/priority select the mux winner; neither
                            // removes the colour from the unoccluded source.
                            if !is_composite && code.0 & top_core::av::PixelCode::SOURCE_BLANK != 0
                            {
                                if (left / 8 + row / 8) % 2 == 0 {
                                    0x0040_4040_u32
                                } else {
                                    0x0070_7070
                                }
                            } else if code.0 & (1 << 18) != 0 {
                                0
                            } else {
                                let channel = |shift: u32| ((code.0 >> shift) & 31) * 255 / 31;
                                channel(0) << 16 | channel(5) << 8 | channel(10)
                            }
                            .to_ne_bytes()
                        } else {
                            palette.colour(code)
                        };
                        for pixel in row_pixels[left * 4..right * 4].chunks_exact_mut(4) {
                            pixel.copy_from_slice(&rgb);
                        }
                    }
                }
            }
        }
        let mut aspect = surface.aspect();
        aspect.numerator *= panes as u64;
        self.info = Some(*info);
        self.width = u32::try_from(stride).expect("one raster with at most three panes");
        self.height = u32::try_from(height).expect("one raster");
        self.aspect = Some(aspect);
        self.frame(info)
    }
}

#[cfg(test)]
mod tests {
    use super::{Edges, cells};

    #[test]
    fn stepped_edges_equal_a_division_at_every_dot() {
        for period in [1, 2, 3, 4, 6, 8, 12, 24, 27, 30] {
            for dot in 0..=60 {
                for start in 0..=120 {
                    let mut edges = Edges::new(start, dot, period);
                    for i in 0..20 {
                        assert_eq!(
                            edges.cell,
                            cells(start + i * dot, period),
                            "period {period} dot {dot} start {start} edge {i}"
                        );
                        edges.advance();
                    }
                }
            }
        }
    }
}
