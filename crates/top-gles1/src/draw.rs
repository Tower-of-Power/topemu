// SPDX-License-Identifier: MPL-2.0
//! A draw command from its vertices to the pixels: every stage in the order of figure 2.1 of
//! the specification (crate header, rules 30, 31 and 35).

use alloc::vec::Vec;

use crate::array::{Draw, Fault, Memory};
use crate::assembly::{Primitive, primitives};
use crate::client::Client;
use crate::consts::error;
use crate::environment::{Combiners, Sample};
use crate::fixed::{self, DEPTH_BITS, DEPTH_ONE, rounded};
use crate::fog::Veil;
use crate::framebuffer::Framebuffer;
use crate::interpolate::{Interpolator, Values};
use crate::limits::TEXTURE_UNITS;
use crate::output::Output;
use crate::raster::{Bounds, COVERED};
use crate::real::{Wide, clamp01, is_positive};
use crate::sample::{Lod, Sampler};
use crate::state::{Context, F, F_ONE, F_ZERO};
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
    combiners: Combiners<'a>,
    veil: Veil,
    output: Output<'a>,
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
        let stage = Stage::new(self, textures, framebuffer);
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

    /// `glDrawTex` in all its forms: a rectangle of the window, each unit with the crop
    /// rectangle of its texture. `position` is x, y and depth, `size` the width and height.
    pub fn draw_texture(
        &mut self,
        textures: &Textures,
        framebuffer: &mut Framebuffer,
        position: [F; 3],
        size: [F; 2],
    ) {
        if !size.iter().all(|&side| is_positive(side)) {
            return self.record_error(error::INVALID_VALUE);
        }
        let start = [position[0], position[1]].map(Wide::from);
        let size = size.map(Wide::from);
        let stage = Stage::new(self, textures, framebuffer);
        let crops = self.units.each_ref().map(|unit| {
            let crop = textures.get(unit.binding).map_or([0; 4], |t| t.params.crop);
            crop.map(|value| Wide::from_int(value.into()))
        });
        let [near, far] = self.raster.depth_range.map(Wide::from);
        let depth = Wide::from(clamp01(position[2]));
        let mut values = Values {
            depth: fixed::depth(near.plus(depth.times(far.minus(near))).round()),
            color: self.current.color.map(fixed::unit),
            tex_coord: [[0; 2]; TEXTURE_UNITS],
            // At the eye.
            fog: fixed::unit(self.fog.factor(&[F_ZERO, F_ZERO, F_ZERO, F_ONE])),
        };
        let lods: [Lod; TEXTURE_UNITS] = core::array::from_fn(|unit| {
            let [x, y] = [0, 1].map(|axis| {
                let texels = crops[unit][axis + 2].divided_by(size[axis]);
                texels.times(texels)
            });
            Lod::from_square(if x.is_below(y) { y } else { x })
        });
        // The coordinate at the centre of pixel 0 along each axis, and its step to the next one.
        let paths = core::array::from_fn(|unit| {
            let texels = stage.samplers[unit].as_ref().map_or([1; 2], Sampler::size);
            let crop = &crops[unit];
            [0, 1].map(|axis| {
                let texels = Wide::from_int(texels[axis]);
                let step = crop[axis + 2].divided_by(size[axis]);
                let half = Wide::ONE.divided_by(Wide::from_int(2));
                let first = crop[axis].plus(half.minus(start[axis]).times(step));
                [first, step].map(|value| fixed::coord(value.divided_by(texels)))
            })
        });
        // Every pixel that the rectangle touches.
        let touched = |axis: usize| {
            let (first, _) = start[axis].floor();
            let (end, _) = start[axis].plus(size[axis]).negated().floor();
            first..end.saturating_neg()
        };
        let columns = raster::clamped(touched(0), &stage.bounds.x);
        for y in raster::clamped(touched(1), &stage.bounds.y) {
            for x in columns.clone() {
                values.tex_coord = paths.map(|unit: [[i64; 2]; 2]| {
                    [(x, unit[0]), (y, unit[1])].map(|(pixel, [first, step])| {
                        first.saturating_add(step.saturating_mul(pixel.into()))
                    })
                });
                stage.finish(framebuffer, [x, y], &values, COVERED, |_, unit| lods[unit]);
            }
        }
    }

    /// What polygon offset adds to the depth of a polygon (§3.5.2), in the format of a
    /// fragment's depth. It is 0 when it is disabled or the polygon has no area.
    fn depth_offset(&self, corners: &[Window]) -> i64 {
        /// More than the whole range of the depth, and too little to overflow.
        const LIMIT: i64 = 1 << 40;
        if !self.raster.polygon_offset_fill {
            return 0;
        }
        // Rounding the corners bends the polygon a little, so its largest part speaks for it.
        let triangle = (2..corners.len())
            .map(|last| [corners[0], corners[last - 1], corners[last]])
            .max_by_key(|triangle| doubled_area(triangle).abs());
        let Some(triangle) = triangle else {
            return 0;
        };
        let area = doubled_area(&triangle).abs();
        if area == 0 {
            return 0;
        }
        let [x, y] = raster::weight_steps(&triangle).map(|step| {
            let part = |i: usize| Wide::from_int(step[i]).times(Wide::from(triangle[i].z));
            let whole = part(0).plus(part(1)).plus(part(2));
            whole.divided_by(Wide::from_int(area))
        });
        let slope = x.times(x).plus(y.times(y)).root();
        slope
            .times(Wide::from(self.raster.polygon_offset_factor))
            .times(Wide::from_int(DEPTH_ONE))
            .plus(
                Wide::from(self.raster.polygon_offset_units).times(Wide::from_int(1 << DEPTH_BITS)),
            )
            .to_int()
            .clamp(-LIMIT, LIMIT)
    }
}

impl<'a> Stage<'a> {
    fn new(context: &'a Context, textures: &'a Textures, framebuffer: &Framebuffer) -> Self {
        Self {
            context,
            samplers: context.units.each_ref().map(|unit| {
                let texture = unit.enabled.then(|| textures.get(unit.binding))??;
                Sampler::new(texture)
            }),
            combiners: context.combiners(),
            veil: context.fog.veil(),
            output: context.output(),
            bounds: context.bounds(framebuffer),
        }
    }

    /// Which units need texture coordinates.
    fn units(&self) -> [bool; TEXTURE_UNITS] {
        self.samplers.each_ref().map(Option::is_some)
    }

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
        let color = self.combiners.color(values.color, &samples);
        let mut color = self.veil.blend(color, values.fog);
        color[3] = rounded(color[3] * i64::from(coverage), COVERED.ilog2());
        self.output.write(framebuffer, at, values.depth, color);
    }

    fn point(&self, framebuffer: &mut Framebuffer, vertex: &Processed) {
        if !clip::point(vertex) {
            return;
        }
        let state = &self.context.raster;
        let center = self.context.window(&vertex.clip);
        let width = self.context.point_width(vertex);
        let mut values = Values {
            depth: fixed::depth(center.z),
            color: vertex.front.map(fixed::unit),
            tex_coord: vertex.tex_coord.map(|[s, t, _, q]| {
                let q = Wide::from(q);
                [s, t].map(|value| fixed::coord(Wide::from(value).divided_by(q)))
            }),
            fog: fixed::unit(vertex.fog),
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
        let interpolator = Interpolator::new([a, b, b], depth, true, &steps, self.units());
        let mut emit = |fragment: raster::Fragment, coverage: u32| {
            let raster::Fragment { x, y, weights } = fragment;
            let values = interpolator.at(weights);
            self.finish(framebuffer, [x, y], &values, coverage, |sampler, unit| {
                let slopes = interpolator.slopes(weights, values.tex_coord[unit], unit);
                slopes.map_or(Lod::ZERO, |slopes| sampler.line_lod(&slopes))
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
                let windows = names.map(|i| windows[i]);
                Interpolator::new(
                    names.map(|i| &corners[i]),
                    windows.map(|window| window.z),
                    front,
                    &raster::weight_steps(&windows),
                    self.units(),
                )
            })
            .collect();
        raster::polygon(&windows, &self.bounds, |[_, _, last], fragment| {
            let interpolator = &parts[last - 2];
            let raster::Fragment { x, y, weights } = fragment;
            let mut values = interpolator.at(weights);
            values.depth = (values.depth + offset).clamp(0, DEPTH_ONE);
            self.finish(framebuffer, [x, y], &values, COVERED, |sampler, unit| {
                let slopes = interpolator.slopes(weights, values.tex_coord[unit], unit);
                slopes.map_or(Lod::ZERO, |slopes| sampler.lod(&slopes))
            });
        });
    }
}

#[cfg(test)]
mod tests;
