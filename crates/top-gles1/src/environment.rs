// SPDX-License-Identifier: MPL-2.0
//! The texture environment: `glTexEnv` and the texture functions (§3.7.12; crate header,
//! rule 25).

use crate::consts::{TEXTURE0, blend, error, format, tex_env, tex_env_name as name};
use crate::fixed::{self, ONE, UNIT_BITS, rounded};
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
    pub color: [i64; 4],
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

    /// The texture units made ready for the fragments of one draw.
    #[must_use]
    pub fn combiners(&self) -> Combiners<'_> {
        Combiners(self.units.each_ref().map(Combiner::new))
    }
}

/// The texture functions of all units.
pub struct Combiners<'a>([Combiner<'a>; TEXTURE_UNITS]);

impl Combiners<'_> {
    /// Take a fragment's colour through all texture units. A unit that is disabled or has no
    /// usable texture has no sample. Colours are in the format of [`crate::fixed`].
    #[must_use]
    pub fn color(&self, primary: [i64; 4], samples: &[Option<Sample>; TEXTURE_UNITS]) -> [i64; 4] {
        let mut previous = primary;
        for (n, combiner) in self.0.iter().enumerate() {
            if let Some(sample) = samples[n] {
                let inputs = Inputs {
                    combiner,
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

/// One texture unit, with its numbers in the format of a fragment.
struct Combiner<'a> {
    unit: &'a TextureUnit,
    constant: [i64; 4],
    scale_rgb: i64,
    scale_alpha: i64,
}

impl<'a> Combiner<'a> {
    fn new(unit: &'a TextureUnit) -> Self {
        let [scale_rgb, scale_alpha] =
            [unit.scale_rgb, unit.scale_alpha].map(|scale| Wide::from(scale).to_int());
        Self {
            unit,
            constant: unit.env_color.map(fixed::unit),
            scale_rgb,
            scale_alpha,
        }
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

type Color = [i64; 4];

/// What the texture function of one unit works on.
struct Inputs<'a> {
    combiner: &'a Combiner<'a>,
    own: Sample,
    samples: &'a [Option<Sample>; TEXTURE_UNITS],
    primary: Color,
    previous: Color,
}

impl Inputs<'_> {
    fn result(&self) -> Color {
        let products = if self.combiner.unit.env_mode == tex_env::COMBINE {
            self.combined()
        } else {
            Some(self.classic())
        };
        products.map_or(self.previous, |color| {
            color.map(|product| rounded(product, UNIT_BITS).clamp(0, ONE))
        })
    }

    /// Tables 3.15 and 3.16, each result times [`ONE`]. The source colour of table 3.14 is the
    /// sample itself: a format without alpha has 1 there, which leaves the previous alpha as
    /// it is.
    fn classic(&self) -> Color {
        let (previous, source) = (&self.previous, &self.own.color);
        let constant = &self.combiner.constant;
        let mode = self.combiner.unit.env_mode;
        let has_color = self.own.format != format::ALPHA;
        let has_alpha = !matches!(self.own.format, format::RGB | format::LUMINANCE);
        let is_rgb = matches!(self.own.format, format::RGB | format::RGBA);
        core::array::from_fn(|i| {
            let (p, s) = (previous[i], source[i]);
            let mix = |a: i64, b: i64, part: i64| a * (ONE - part) + b * part;
            if i == 3 {
                return match mode {
                    tex_env::REPLACE if has_alpha => s * ONE,
                    tex_env::DECAL | tex_env::REPLACE => p * ONE,
                    _ => p * s,
                };
            }
            match mode {
                tex_env::DECAL if is_rgb => mix(p, s, source[3]),
                tex_env::DECAL => p * ONE,
                _ if !has_color => p * ONE,
                tex_env::REPLACE => s * ONE,
                tex_env::BLEND => mix(p, constant[i], s),
                tex_env::ADD => (p + s) * ONE,
                _ => p * s,
            }
        })
    }

    /// Table 3.17, each result times [`ONE`]. `None` when an argument names a unit that has no
    /// sample.
    fn combined(&self) -> Option<Color> {
        let unit = self.combiner.unit;
        let mut color = [[0; 4]; 3];
        let mut alpha = [0; 3];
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
        let (scale_rgb, scale_alpha) = (self.combiner.scale_rgb, self.combiner.scale_alpha);
        let dot = || {
            let term = |i: usize| (color[0][i] - ONE / 2) * (color[1][i] - ONE / 2);
            4 * (term(0) + term(1) + term(2))
        };
        let is_dot = matches!(unit.combine_rgb, tex_env::DOT3_RGB | tex_env::DOT3_RGBA);
        Some(core::array::from_fn(|i| match i {
            3 if unit.combine_rgb == tex_env::DOT3_RGBA => dot() * scale_alpha,
            3 => combine(unit.combine_alpha, alpha) * scale_alpha,
            _ if is_dot => dot() * scale_rgb,
            _ => combine(unit.combine_rgb, [color[0][i], color[1][i], color[2][i]]) * scale_rgb,
        }))
    }

    /// The colour that a source name stands for (table 3.18, and the crossbar).
    fn source(&self, name: u32) -> Option<Color> {
        Some(match name {
            tex_env::TEXTURE => self.own.color,
            tex_env::CONSTANT => self.combiner.constant,
            tex_env::PRIMARY_COLOR => self.primary,
            tex_env::PREVIOUS => self.previous,
            _ => self.samples[index(name, TEXTURE0, TEXTURE_UNITS)?]?.color,
        })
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
fn operand(source: &Color, operand: u32, i: usize) -> i64 {
    match operand {
        blend::SRC_COLOR => source[i],
        blend::ONE_MINUS_SRC_COLOR => ONE - source[i],
        blend::SRC_ALPHA => source[3],
        _ => ONE - source[3],
    }
}

/// The functions that treat every component alike, times [`ONE`].
fn combine(function: u32, [a, b, c]: [i64; 3]) -> i64 {
    match function {
        tex_env::REPLACE => a * ONE,
        tex_env::ADD => (a + b) * ONE,
        tex_env::ADD_SIGNED => (a + b - ONE / 2) * ONE,
        tex_env::INTERPOLATE => a * c + b * (ONE - c),
        tex_env::SUBTRACT => (a - b) * ONE,
        _ => a * b,
    }
}

#[cfg(test)]
mod tests;
