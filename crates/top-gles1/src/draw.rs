// SPDX-License-Identifier: MPL-2.0
//! A draw command from its vertices to the pixels: every stage in the order of figure 2.1 of
//! the specification (crate header, rules 30, 31 and 35).

use alloc::vec::Vec;

use crate::array::{Draw, Fault, Memory};
use crate::assembly::{Primitive, primitives};
use crate::client::Client;
use crate::environment::Sample;
use crate::framebuffer::{DEPTH_MAX, Framebuffer};
use crate::interpolate::{Interpolator, Values};
use crate::limits::TEXTURE_UNITS;
use crate::raster::{Bounds, COVERED};
use crate::real::Wide;
use crate::sample::{Lod, Sampler};
use crate::state::{Context, F};
use crate::texture::Textures;
use crate::transform::Processed;
use crate::window::{Window, doubled_area};
use crate::{clip, line, point, raster};

/// How many processed vertices are kept, by the low bits of their element number.
const KEPT: usize = 32;

/// What does not change from one primitive of a draw to the next.
struct Stage<'a> {
    context: &'a Context,
    /// Units that are enabled and have a usable texture.
    samplers: [Option<Sampler<'a>>; TEXTURE_UNITS],
    bounds: Bounds,
}

impl Context {
    /// Draw. `draw` comes from [`Context::draw_arrays`] or [`Context::draw_elements`], and
    /// `memory` is [`crate::buffer::WithBuffers`] over the guest's memory.
    ///
    /// # Errors
    ///
    /// [`Fault`] when an enabled array or the index list reaches outside its memory. The
    /// primitives before the one that needed the vertex are drawn.
    pub fn draw(
        &self,
        draw: &Draw,
        client: &Client,
        memory: &mut impl Memory,
        textures: &Textures,
        framebuffer: &mut Framebuffer,
    ) -> Result<(), Fault> {
        if !client.vertex.enabled {
            return Ok(());
        }
        let stage = Stage {
            context: self,
            samplers: self.units.each_ref().map(|unit| {
                let texture = unit.enabled.then(|| textures.get(unit.binding))??;
                Sampler::new(texture)
            }),
            bounds: self.bounds(framebuffer),
        };
        let transform = self.transform();
        let mut kept: [Option<(u32, Processed)>; KEPT] = [None; KEPT];
        let mut vertex = |n: u32| {
            let element = draw.element(n, client, memory)?;
            let slot = &mut kept[element as usize % KEPT];
            match *slot {
                Some((held, vertex)) if held == element => Ok(vertex),
                _ => {
                    let vertex = self.vertex(client, element, memory)?;
                    let vertex = self.process(&transform, &vertex);
                    *slot = Some((element, vertex));
                    Ok(vertex)
                }
            }
        };
        for primitive in primitives(draw.mode, draw.count) {
            match primitive {
                Primitive::Point(n) => stage.point(framebuffer, &vertex(n)?),
                Primitive::Line([a, b]) => {
                    stage.line(framebuffer, [vertex(a)?, vertex(b)?]);
                }
                Primitive::Triangle([a, b, c]) => {
                    stage.triangle(framebuffer, [vertex(a)?, vertex(b)?, vertex(c)?]);
                }
            }
        }
        Ok(())
    }

    /// What polygon offset adds to the depth of a polygon (§3.5.2), if it is enabled and the
    /// polygon has an area.
    fn depth_offset(&self, corners: &[Window]) -> Option<Wide> {
        if !self.raster.polygon_offset_fill {
            return None;
        }
        // Rounding the corners bends the polygon a little, so its largest part speaks for it.
        let triangle = (2..corners.len())
            .map(|last| [corners[0], corners[last - 1], corners[last]])
            .max_by_key(|triangle| doubled_area(triangle).abs())?;
        let area = Wide::from_wide_int(doubled_area(&triangle).abs());
        if area.is_zero() {
            return None;
        }
        let [x, y] = raster::weight_steps(&triangle).map(|step| {
            let part = |i: usize| Wide::from_wide_int(step[i]).times(Wide::from(triangle[i].z));
            part(0).plus(part(1)).plus(part(2)).divided_by(area)
        });
        let slope = x.times(x).plus(y.times(y)).root();
        let units = Wide::from(self.raster.polygon_offset_units);
        let units = units.divided_by(Wide::from_int(DEPTH_MAX.into()));
        Some(
            slope
                .times(Wide::from(self.raster.polygon_offset_factor))
                .plus(units),
        )
    }
}

impl Stage<'_> {
    /// Take a fragment through the texture units, the fog and the fragment operations.
    /// `coverage` is in parts of [`COVERED`].
    fn finish(
        &self,
        framebuffer: &mut Framebuffer,
        at: [i32; 2],
        values: &Values,
        coverage: u32,
        lod: impl Fn(&Sampler, usize) -> Lod,
    ) {
        let samples = core::array::from_fn(|unit| {
            let sampler = self.samplers[unit].as_ref()?;
            Some(Sample {
                format: sampler.base_format(),
                color: sampler.sample(values.tex_coord[unit], lod(sampler, unit)),
            })
        });
        let color = self.context.texture_color(values.color, &samples);
        let mut color = self.context.fog.blend(color, values.fog);
        if coverage < COVERED {
            let covered = Wide::from(color[3]).times(Wide::from_int(coverage.into()));
            color[3] = covered.over(Wide::from_int(COVERED.into()));
        }
        self.context.write(framebuffer, at, values.depth, color);
    }

    fn point(&self, framebuffer: &mut Framebuffer, vertex: &Processed) {
        if !clip::point(vertex) {
            return;
        }
        let state = &self.context.raster;
        let center = self.context.window(&vertex.clip);
        let width = self.context.point_width(vertex);
        let mut values = Values {
            depth: center.z,
            color: vertex.front,
            tex_coord: vertex.tex_coord.map(|[s, t, _, q]| {
                let q = Wide::from(q);
                [s, t].map(|value| Wide::from(value).over(q))
            }),
            fog: vertex.fog,
        };
        let mut emit = |x: i32, y: i32, coverage: u32| {
            if state.point_sprite {
                for (coord, unit) in values.tex_coord.iter_mut().zip(&self.context.units) {
                    if unit.coord_replace {
                        *coord = point::sprite_coord(&center, width, x, y);
                    }
                }
            }
            self.finish(framebuffer, [x, y], &values, coverage, |_, _| Lod::ZERO);
        };
        if state.point_smooth && !state.point_sprite {
            point::disc(&center, width, &self.bounds, emit);
        } else {
            point::square(&center, width, &self.bounds, |x, y| emit(x, y, COVERED));
        }
    }

    fn line(&self, framebuffer: &mut Framebuffer, mut ends: [Processed; 2]) {
        self.context.flatten(&mut ends);
        let Some(ends) = clip::line(ends) else {
            return;
        };
        let windows = ends.each_ref().map(|end| self.context.window(&end.clip));
        let steps = line::weight_steps(&windows);
        let [a, b] = &ends;
        let depth = [windows[0].z, windows[1].z, windows[1].z];
        let interpolator = Interpolator::new([a, b, b], depth, true);
        let mut emit = |fragment: raster::Fragment, coverage: u32| {
            let raster::Fragment { x, y, weights } = fragment;
            let values = interpolator.at(weights);
            self.finish(framebuffer, [x, y], &values, coverage, |sampler, unit| {
                sampler.line_lod(&interpolator, weights, &steps, unit)
            });
        };
        let state = &self.context.raster;
        if state.line_smooth {
            line::smooth(&windows, state.smooth_line_width(), &self.bounds, emit);
        } else {
            let width = state.plain_line_width();
            line::plain(&windows, width, &self.bounds, |f| emit(f, COVERED));
        }
    }

    fn triangle(&self, framebuffer: &mut Framebuffer, mut corners: [Processed; 3]) {
        self.context.flatten(&mut corners);
        let corners = clip::triangle(corners);
        let windows: Vec<Window> = corners
            .iter()
            .map(|corner| self.context.window(&corner.clip))
            .collect();
        let front = self.context.shows_front(&windows);
        if corners.is_empty() || self.context.is_culled(front) {
            return;
        }
        let offset = self.context.depth_offset(&windows);
        // One for each triangle of the polygon, which is known by its last corner.
        let parts: Vec<_> = (2..corners.len())
            .map(|last| {
                let names = [0, last - 1, last];
                let depth: [F; 3] = names.map(|i| windows[i].z);
                (
                    Interpolator::new(names.map(|i| &corners[i]), depth, front),
                    raster::weight_steps(&names.map(|i| windows[i])),
                )
            })
            .collect();
        raster::polygon(&windows, &self.bounds, |[_, _, last], fragment| {
            let (interpolator, steps) = &parts[last - 2];
            let raster::Fragment { x, y, weights } = fragment;
            let mut values = interpolator.at(weights);
            if let Some(offset) = offset {
                values.depth = Wide::from(values.depth).plus(offset).round();
            }
            self.finish(framebuffer, [x, y], &values, COVERED, |sampler, unit| {
                sampler.lod(interpolator, weights, steps, unit)
            });
        });
    }
}

#[cfg(test)]
mod tests;
