// SPDX-License-Identifier: MPL-2.0
//! The texture environment: `glTexEnv` and the texture functions (§3.7.12; crate header,
//! rule 25).

use crate::consts::{TEXTURE0, blend, error, format, tex_env, tex_env_name as name};
use crate::limits::TEXTURE_UNITS;
use crate::parameter::Values;
use crate::real::{Wide, clamp01, is_zero};
use crate::set::index;
use crate::state::{Context, F, F_ONE, TextureUnit};

/// What a unit's texture gives for a fragment.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Sample {
    /// The base internal format, one of [`crate::consts::format`].
    pub format: u32,
    /// From [`crate::sample::Sampler::sample`].
    pub color: [F; 4],
}

/// How many values the `v` form of `glTexEnv` reads for `name`.
#[must_use]
pub const fn environment_length(name: u32) -> Option<usize> {
    match name {
        name::COLOR => Some(4),
        name::MODE
        | name::COMBINE_RGB
        | name::COMBINE_ALPHA
        | name::RGB_SCALE
        | name::ALPHA_SCALE
        | name::COORD_REPLACE_OES => Some(1),
        _ => match argument(name) {
            Some(_) => Some(1),
            None => None,
        },
    }
}

/// Which list a combiner argument's name belongs to (its first name) and its place there.
const fn argument(name: u32) -> Option<(u32, usize)> {
    let (first, n) = match name {
        0x8580..=0x8582 => (name::SRC0_RGB, name - name::SRC0_RGB),
        0x8588..=0x858A => (name::SRC0_ALPHA, name - name::SRC0_ALPHA),
        0x8590..=0x8592 => (name::OPERAND0_RGB, name - name::OPERAND0_RGB),
        0x8598..=0x859A => (name::OPERAND0_ALPHA, name - name::OPERAND0_ALPHA),
        _ => return None,
    };
    Some((first, n as usize))
}

fn is_combiner(value: u32) -> bool {
    matches!(
        value,
        tex_env::REPLACE
            | tex_env::MODULATE
            | tex_env::ADD
            | tex_env::ADD_SIGNED
            | tex_env::INTERPOLATE
            | tex_env::SUBTRACT
    )
}

/// Another unit's texture is the crossbar.
fn is_source(value: u32) -> bool {
    matches!(
        value,
        tex_env::TEXTURE | tex_env::CONSTANT | tex_env::PRIMARY_COLOR | tex_env::PREVIOUS
    ) || index(value, TEXTURE0, TEXTURE_UNITS).is_some()
}

impl Context {
    /// `glTexEnv` in all its forms, for the active unit.
    pub fn texture_environment(&mut self, target: u32, name: u32, values: Values) {
        // The setter of the active unit admits only existing units.
        let unit = (self.misc.active_texture - TEXTURE0) as usize;
        if let Err(code) = self.units[unit].set_environment(target, name, values) {
            self.record_error(code);
        }
    }

    /// Take a fragment's colour through all texture units. A unit that is disabled or has no
    /// usable texture has no sample.
    #[must_use]
    pub fn texture_color(
        &self,
        primary: [F; 4],
        samples: &[Option<Sample>; TEXTURE_UNITS],
    ) -> [F; 4] {
        let mut previous = primary;
        for (n, unit) in self.units.iter().enumerate() {
            if let Some(sample) = samples[n] {
                let inputs = Inputs {
                    unit,
                    own: sample,
                    samples,
                    primary,
                    previous,
                };
                previous = inputs.result();
            }
        }
        previous
    }
}

impl TextureUnit {
    fn set_environment(&mut self, target: u32, name: u32, values: Values) -> Result<(), u32> {
        let value = || values.enumerant().ok_or(error::INVALID_ENUM);
        let checked = |valid: &[u32]| {
            let value = value()?;
            if valid.contains(&value) {
                Ok(value)
            } else {
                Err(error::INVALID_ENUM)
            }
        };
        if (target, name) == (name::POINT_SPRITE_OES, name::COORD_REPLACE_OES) {
            let [on] = values.numbers().ok_or(error::INVALID_ENUM)?;
            self.coord_replace = !is_zero(on);
            return Ok(());
        }
        if target != name::TEXTURE_ENV {
            return Err(error::INVALID_ENUM);
        }
        match name {
            name::MODE => {
                self.env_mode = checked(&[
                    tex_env::REPLACE,
                    tex_env::MODULATE,
                    tex_env::DECAL,
                    tex_env::BLEND,
                    tex_env::ADD,
                    tex_env::COMBINE,
                ])?;
            }
            name::COLOR => {
                let color: [F; 4] = values.numbers().ok_or(error::INVALID_ENUM)?;
                self.env_color = color.map(clamp01);
            }
            name::COMBINE_RGB => {
                let value = value()?;
                if !is_combiner(value) && !matches!(value, tex_env::DOT3_RGB | tex_env::DOT3_RGBA) {
                    return Err(error::INVALID_ENUM);
                }
                self.combine_rgb = value;
            }
            name::COMBINE_ALPHA => {
                let value = value()?;
                if !is_combiner(value) {
                    return Err(error::INVALID_ENUM);
                }
                self.combine_alpha = value;
            }
            name::RGB_SCALE => self.scale_rgb = scale(values)?,
            name::ALPHA_SCALE => self.scale_alpha = scale(values)?,
            _ => {
                let (list, n) = argument(name).ok_or(error::INVALID_ENUM)?;
                let alphas = [blend::SRC_ALPHA, blend::ONE_MINUS_SRC_ALPHA];
                let value = match list {
                    name::OPERAND0_ALPHA => checked(&alphas)?,
                    name::OPERAND0_RGB => checked(&[
                        blend::SRC_COLOR,
                        blend::ONE_MINUS_SRC_COLOR,
                        alphas[0],
                        alphas[1],
                    ])?,
                    _ => {
                        let value = value()?;
                        if !is_source(value) {
                            return Err(error::INVALID_ENUM);
                        }
                        value
                    }
                };
                let list = match list {
                    name::SRC0_RGB => &mut self.source_rgb,
                    name::SRC0_ALPHA => &mut self.source_alpha,
                    name::OPERAND0_RGB => &mut self.operand_rgb,
                    _ => &mut self.operand_alpha,
                };
                list[n] = value;
            }
        }
        Ok(())
    }
}

/// A combiner's scale: 1, 2 or 4.
fn scale(values: Values) -> Result<F, u32> {
    const F_TWO: F = 0x4000_0000;
    const F_FOUR: F = 0x4080_0000;
    let [scale] = values.numbers().ok_or(error::INVALID_ENUM)?;
    if [F_ONE, F_TWO, F_FOUR].contains(&scale) {
        Ok(scale)
    } else {
        Err(error::INVALID_VALUE)
    }
}

type Color = [Wide; 4];

/// What the texture function of one unit works on.
struct Inputs<'a> {
    unit: &'a TextureUnit,
    own: Sample,
    samples: &'a [Option<Sample>; TEXTURE_UNITS],
    primary: [F; 4],
    previous: [F; 4],
}

impl Inputs<'_> {
    fn result(&self) -> [F; 4] {
        if self.unit.env_mode == tex_env::COMBINE {
            let combined = self.combined();
            return combined.map_or(self.previous, |color| color.map(Wide::round).map(clamp01));
        }
        self.classic().map(Wide::round).map(clamp01)
    }

    /// Tables 3.15 and 3.16. The source colour of table 3.14 is the sample itself: a format
    /// without alpha has 1 there, which leaves the previous alpha as it is.
    fn classic(&self) -> Color {
        let previous = self.previous.map(Wide::from);
        let source = self.own.color.map(Wide::from);
        let constant = self.unit.env_color.map(Wide::from);
        let mode = self.unit.env_mode;
        let has_color = self.own.format != format::ALPHA;
        let has_alpha = !matches!(self.own.format, format::RGB | format::LUMINANCE);
        let is_rgb = matches!(self.own.format, format::RGB | format::RGBA);
        core::array::from_fn(|i| {
            let (p, s) = (previous[i], source[i]);
            let mix =
                |a: Wide, b: Wide, part: Wide| a.times(Wide::ONE.minus(part)).plus(b.times(part));
            if i == 3 {
                return match mode {
                    tex_env::DECAL => p,
                    tex_env::REPLACE if has_alpha => s,
                    tex_env::REPLACE => p,
                    _ => p.times(s),
                };
            }
            match mode {
                tex_env::DECAL if is_rgb => mix(p, s, source[3]),
                tex_env::DECAL => p,
                _ if !has_color => p,
                tex_env::REPLACE => s,
                tex_env::BLEND => mix(p, constant[i], s),
                tex_env::ADD => p.plus(s),
                _ => p.times(s),
            }
        })
    }

    /// Table 3.17. `None` when an argument names a unit that has no sample.
    fn combined(&self) -> Option<Color> {
        let unit = self.unit;
        let mut color = [[Wide::ZERO; 4]; 3];
        let mut alpha = [Wide::ZERO; 3];
        for n in 0..3 {
            if n < arguments(unit.combine_rgb) {
                let source = self.source(unit.source_rgb[n])?;
                color[n] = core::array::from_fn(|i| operand(&source, unit.operand_rgb[n], i));
            }
            if unit.combine_rgb != tex_env::DOT3_RGBA && n < arguments(unit.combine_alpha) {
                let source = self.source(unit.source_alpha[n])?;
                alpha[n] = operand(&source, unit.operand_alpha[n], 3);
            }
        }
        let [scale_rgb, scale_alpha] = [unit.scale_rgb, unit.scale_alpha].map(Wide::from);
        let half = Wide::ONE.divided_by(Wide::from_int(2));
        let dot = || {
            let term = |i: usize| color[0][i].minus(half).times(color[1][i].minus(half));
            Wide::from_int(4).times(term(0).plus(term(1)).plus(term(2)))
        };
        let is_dot = matches!(unit.combine_rgb, tex_env::DOT3_RGB | tex_env::DOT3_RGBA);
        Some(core::array::from_fn(|i| match i {
            3 if unit.combine_rgb == tex_env::DOT3_RGBA => dot().times(scale_alpha),
            3 => combine(unit.combine_alpha, alpha).times(scale_alpha),
            _ if is_dot => dot().times(scale_rgb),
            _ => {
                combine(unit.combine_rgb, [color[0][i], color[1][i], color[2][i]]).times(scale_rgb)
            }
        }))
    }

    /// The colour that a source name stands for (table 3.18, and the crossbar).
    fn source(&self, name: u32) -> Option<Color> {
        let color = match name {
            tex_env::TEXTURE => self.own.color,
            tex_env::CONSTANT => self.unit.env_color,
            tex_env::PRIMARY_COLOR => self.primary,
            tex_env::PREVIOUS => self.previous,
            _ => self.samples[index(name, TEXTURE0, TEXTURE_UNITS)?]?.color,
        };
        Some(color.map(Wide::from))
    }
}

/// How many arguments a combiner function has.
const fn arguments(function: u32) -> usize {
    match function {
        tex_env::REPLACE => 1,
        tex_env::INTERPOLATE => 3,
        _ => 2,
    }
}

/// Component `i` of a combiner argument.
fn operand(source: &Color, operand: u32, i: usize) -> Wide {
    match operand {
        blend::SRC_COLOR => source[i],
        blend::ONE_MINUS_SRC_COLOR => Wide::ONE.minus(source[i]),
        blend::SRC_ALPHA => source[3],
        _ => Wide::ONE.minus(source[3]),
    }
}

/// The functions that treat every component alike.
fn combine(function: u32, [a, b, c]: [Wide; 3]) -> Wide {
    match function {
        tex_env::REPLACE => a,
        tex_env::ADD => a.plus(b),
        tex_env::ADD_SIGNED => a.plus(b).minus(Wide::ONE.divided_by(Wide::from_int(2))),
        tex_env::INTERPOLATE => a.times(c).plus(b.times(Wide::ONE.minus(c))),
        tex_env::SUBTRACT => a.minus(b),
        _ => a.times(b),
    }
}

#[cfg(test)]
mod tests;
