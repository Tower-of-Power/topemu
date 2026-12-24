// SPDX-License-Identifier: MPL-2.0
//! Lights and materials: their commands and the lighting equation (§2.12).

use crate::consts::{capability, error, face, light_model_name, light_name, material_name};
use crate::limits::LIGHTS;
use crate::matrix::apply;
use crate::parameter::Values;
use crate::real::{Wide, clamp01, is_positive, is_zero, sin_cos_degrees};
use crate::set::index;
use crate::state::{Context, F, F_180, F_ZERO, Light, Lighting};

/// A vector of three coordinates, not rounded to binary32 (crate header, rule 17).
pub(crate) type Direction = [Wide; 3];

pub(crate) fn dot(a: &Direction, b: &Direction) -> Wide {
    let term = |i: usize| a[i].times(b[i]);
    term(0).plus(term(1)).plus(term(2))
}

/// The length of `v` and the unit vector in its direction. A zero vector stays zero.
pub(crate) fn unit(v: Direction) -> (Wide, Direction) {
    let length = dot(&v, &v).root();
    if length.is_zero() {
        (length, v)
    } else {
        (length, v.map(|a| a.divided_by(length)))
    }
}

/// The vector from one homogeneous point to another (§2.12.1). A `w` of zero is a point at
/// infinity: the vector then has its direction, and a length without meaning.
fn between(from: &[F; 4], to: &[F; 4]) -> Direction {
    let [from_w, to_w] = [from[3], to[3]].map(Wide::from);
    let at = |i: usize| (Wide::from(from[i]), Wide::from(to[i]));
    [0, 1, 2].map(|i| {
        let (from, to) = at(i);
        match (from_w.is_zero(), to_w.is_zero()) {
            (false, false) => to.divided_by(to_w).minus(from.divided_by(from_w)),
            (false, true) => to,
            (true, false) => from.negated(),
            (true, true) => to.minus(from),
        }
    })
}

impl Light {
    /// The attenuation of equation 2.4 at `distance`.
    fn attenuation_at(&self, distance: Wide) -> Wide {
        if is_zero(self.position[3]) {
            return Wide::ONE;
        }
        let [k0, k1, k2] = self.attenuation.map(Wide::from);
        let divisor = k0
            .plus(k1.times(distance))
            .plus(k2.times(distance).times(distance));
        Wide::ONE.divided_by(divisor)
    }

    /// The spotlight factor of equation 2.5. `to_light` is the unit vector from the vertex.
    fn spot(&self, to_light: &Direction) -> Wide {
        if self.spot_cutoff == F_180 {
            return Wide::ONE;
        }
        let (_, axis) = unit(self.spot_direction.map(Wide::from));
        let from_light = to_light.map(Wide::negated);
        let cosine = dot(&from_light, &axis).or_zero();
        let (_, limit) = sin_cos_degrees(self.spot_cutoff);
        if cosine.is_below(limit) {
            Wide::ZERO
        } else {
            cosine.power(Wide::from(self.spot_exponent))
        }
    }
}

impl Lighting {
    /// Front and back colour of a vertex, clamped. `normal` is in eye coordinates; `color` is
    /// the vertex's own, which is the result without lighting or without a normal.
    pub(crate) fn colors(
        &self,
        eye: &[F; 4],
        normal: Option<Direction>,
        color: &[F; 4],
    ) -> [[F; 4]; 2] {
        let normal = match normal {
            Some(normal) if self.enabled => normal,
            _ => return [color.map(clamp01); 2],
        };
        let front = self.shade(eye, &normal, color);
        let back = if self.two_side {
            self.shade(eye, &normal.map(Wide::negated), color)
        } else {
            front
        };
        [front, back]
    }

    /// The lighting equation of §2.12.1 for one side.
    fn shade(&self, eye: &[F; 4], normal: &Direction, color: &[F; 4]) -> [F; 4] {
        // With colour material on, the vertex's own colour replaces two of the material's.
        let (ambient, diffuse) = if self.color_material {
            (color, color)
        } else {
            (&self.material_ambient, &self.material_diffuse)
        };
        let product = |a: &[F; 4], b: &[F; 4], i: usize| Wide::from(a[i]).times(Wide::from(b[i]));
        let mut sum: Direction = [0, 1, 2].map(|i| {
            Wide::from(self.material_emission[i]).plus(product(ambient, &self.model_ambient, i))
        });
        for light in self.lights.iter().filter(|light| light.enabled) {
            let (distance, to_light) = unit(between(eye, &light.position));
            let strength = light.attenuation_at(distance).times(light.spot(&to_light));
            let facing = dot(normal, &to_light).or_zero();
            let shine = if facing.is_zero() {
                Wide::ZERO
            } else {
                // The viewer is at infinity on the positive z axis.
                let [x, y, z] = to_light;
                let (_, half) = unit([x, y, z.plus(Wide::ONE)]);
                dot(normal, &half)
                    .or_zero()
                    .power(Wide::from(self.material_shininess))
            };
            for (i, sum) in sum.iter_mut().enumerate() {
                let term = product(ambient, &light.ambient, i)
                    .plus(facing.times(product(diffuse, &light.diffuse, i)))
                    .plus(shine.times(product(&self.material_specular, &light.specular, i)));
                *sum = sum.plus(strength.times(term));
            }
        }
        let [r, g, b] = sum.map(Wide::round);
        [r, g, b, diffuse[3]].map(clamp01)
    }
}

/// `x` is in [0, `limit`].
fn up_to(x: F, limit: F) -> bool {
    // Positive singles order as their bit patterns do.
    is_zero(x) || (1..=limit).contains(&x)
}

/// Shininess and spot exponent: [0, 128].
fn is_exponent(x: F) -> bool {
    const F_128: F = 0x4300_0000;
    up_to(x, F_128)
}

/// Spot cutoff: [0, 90], or 180 for no spotlight.
fn is_cutoff(x: F) -> bool {
    const F_90: F = 0x42B4_0000;
    up_to(x, F_90) || x == F_180
}

fn is_attenuation(x: F) -> bool {
    is_zero(x) || is_positive(x)
}

/// Store the numbers in `slot` when there are enough of them and all are `valid`.
fn store<const N: usize>(
    values: Values,
    slot: &mut [F; N],
    valid: impl Fn(F) -> bool,
) -> Result<(), u32> {
    // The plain form of a command cannot set a parameter of several values (§2.12.2).
    let numbers = values.numbers().ok_or(error::INVALID_ENUM)?;
    if !numbers.iter().all(|&x| valid(x)) {
        return Err(error::INVALID_VALUE);
    }
    *slot = numbers;
    Ok(())
}

/// The slot of a single value.
fn one(slot: &mut F) -> &mut [F; 1] {
    core::array::from_mut(slot)
}

/// How many values the `v` form of `glLight` reads for `name` (table 2.9).
#[must_use]
pub const fn light_length(name: u32) -> Option<usize> {
    match name {
        light_name::AMBIENT..=light_name::POSITION => Some(4),
        light_name::SPOT_DIRECTION => Some(3),
        light_name::SPOT_EXPONENT..=light_name::QUADRATIC_ATTENUATION => Some(1),
        _ => None,
    }
}

/// How many values the `v` form of `glMaterial` reads for `name` (table 2.9).
#[must_use]
pub const fn material_length(name: u32) -> Option<usize> {
    match name {
        material_name::AMBIENT
        | material_name::DIFFUSE
        | material_name::SPECULAR
        | material_name::EMISSION
        | material_name::AMBIENT_AND_DIFFUSE => Some(4),
        material_name::SHININESS => Some(1),
        _ => None,
    }
}

/// How many values the `v` form of `glLightModel` reads for `name` (table 2.9).
#[must_use]
pub const fn light_model_length(name: u32) -> Option<usize> {
    match name {
        light_model_name::AMBIENT => Some(4),
        light_model_name::TWO_SIDE => Some(1),
        _ => None,
    }
}

impl Context {
    fn record_failure(&mut self, result: Result<(), u32>) {
        if let Err(code) = result {
            self.record_error(code);
        }
    }

    /// While colour material is on, the current colour is the ambient and diffuse material
    /// (§2.12.3), and it stays so after.
    pub(crate) fn track_color(&mut self) {
        if self.lighting.color_material {
            self.lighting.material_ambient = self.current.color;
            self.lighting.material_diffuse = self.current.color;
        }
    }

    /// `glLightf`, `glLightx`, `glLightfv`, `glLightxv`. Position and spot direction go through
    /// the model-view matrix of this moment.
    pub fn light(&mut self, light: u32, name: u32, values: Values) {
        let Some(n) = index(light, capability::LIGHT0, LIGHTS) else {
            return self.record_error(error::INVALID_ENUM);
        };
        let modelview = self.matrices.current_modelview();
        let light = &mut self.lighting.lights[n];
        let [k0, k1, k2] = &mut light.attenuation;
        let result = match name {
            light_name::AMBIENT => store(values, &mut light.ambient, |_| true),
            light_name::DIFFUSE => store(values, &mut light.diffuse, |_| true),
            light_name::SPECULAR => store(values, &mut light.specular, |_| true),
            light_name::POSITION => {
                let mut position = [F_ZERO; 4];
                store(values, &mut position, |_| true).map(|()| {
                    light.position = apply(modelview, &position);
                })
            }
            light_name::SPOT_DIRECTION => {
                let mut direction = [F_ZERO; 3];
                store(values, &mut direction, |_| true).map(|()| {
                    let [x, y, z] = direction;
                    let [x, y, z, _] = apply(modelview, &[x, y, z, F_ZERO]);
                    light.spot_direction = [x, y, z];
                })
            }
            light_name::SPOT_EXPONENT => store(values, one(&mut light.spot_exponent), is_exponent),
            light_name::SPOT_CUTOFF => store(values, one(&mut light.spot_cutoff), is_cutoff),
            light_name::CONSTANT_ATTENUATION => store(values, one(k0), is_attenuation),
            light_name::LINEAR_ATTENUATION => store(values, one(k1), is_attenuation),
            light_name::QUADRATIC_ATTENUATION => store(values, one(k2), is_attenuation),
            _ => Err(error::INVALID_ENUM),
        };
        self.record_failure(result);
    }

    /// `glMaterialf`, `glMaterialx`, `glMaterialfv`, `glMaterialxv`. While colour material is
    /// on, the ambient and diffuse colours follow the current colour instead.
    pub fn material(&mut self, side: u32, name: u32, values: Values) {
        if side != face::FRONT_AND_BACK {
            return self.record_error(error::INVALID_ENUM);
        }
        let m = &mut self.lighting;
        let result = match name {
            material_name::AMBIENT => store(values, &mut m.material_ambient, |_| true),
            material_name::DIFFUSE => store(values, &mut m.material_diffuse, |_| true),
            material_name::AMBIENT_AND_DIFFUSE => store(values, &mut m.material_ambient, |_| true)
                .map(|()| {
                    m.material_diffuse = m.material_ambient;
                }),
            material_name::SPECULAR => store(values, &mut m.material_specular, |_| true),
            material_name::EMISSION => store(values, &mut m.material_emission, |_| true),
            material_name::SHININESS => store(values, one(&mut m.material_shininess), is_exponent),
            _ => Err(error::INVALID_ENUM),
        };
        self.record_failure(result);
        self.track_color();
    }

    /// `glLightModelf`, `glLightModelx`, `glLightModelfv`, `glLightModelxv`.
    pub fn light_model(&mut self, name: u32, values: Values) {
        let result = match name {
            light_model_name::AMBIENT => store(values, &mut self.lighting.model_ambient, |_| true),
            light_model_name::TWO_SIDE => {
                let mut on = [F_ZERO];
                store(values, &mut on, |_| true).map(|()| {
                    self.lighting.two_side = !is_zero(on[0]);
                })
            }
            _ => Err(error::INVALID_ENUM),
        };
        self.record_failure(result);
    }
}

#[cfg(test)]
mod tests;
