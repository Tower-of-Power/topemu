// SPDX-License-Identifier: MPL-2.0
//! Argument types: the `x` (fixed-point) and `f` forms of a command share one path.
//!
//! Commands take [`F`]. An `x` form converts its arguments with [`fixed`] and calls the same
//! function. Commands that take a parameter name receive [`Values`], because an enumerant is
//! passed unscaled in the `x` form (§2.3) while numbers are scaled.

use crate::consts::{error, fog_name, point_name};
use crate::real::{from_int, mul, ratio, to_int};
use crate::state::{Context, F};

/// A `GLfixed` (s15.16) as a state scalar: `value / 65536`, rounded to nearest. Values of more
/// than 24 significant bits do not fit exactly.
#[must_use]
pub fn fixed(value: i32) -> F {
    /// 2^-16.
    const UNIT: F = 0x3780_0000;
    mul(from_int(value), UNIT)
}

/// The components of `glColor4ub` (table 2.7: `c / 255`).
#[must_use]
pub fn color_ub(rgba: [u8; 4]) -> [F; 4] {
    rgba.map(|c| ratio(i32::from(c), 255))
}

/// The value of a command with a parameter name: one for the plain form, all of them for the
/// `v` form.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Values<'a> {
    Fixed(&'a [i32]),
    Float(&'a [F]),
}

impl Values<'_> {
    /// The first `N` values as numbers.
    pub(crate) fn numbers<const N: usize>(self) -> Option<[F; N]> {
        match self {
            Self::Fixed(v) => Some(v.first_chunk::<N>()?.map(fixed)),
            Self::Float(v) => v.first_chunk::<N>().copied(),
        }
    }

    /// The first `N` values as integers. Those of the fixed-point form are taken as they are.
    pub(crate) fn integers<const N: usize>(self) -> Option<[i32; N]> {
        match self {
            Self::Fixed(v) => v.first_chunk::<N>().copied(),
            Self::Float(v) => {
                let mut integers = [0; N];
                for (slot, &value) in integers.iter_mut().zip(v.first_chunk::<N>()?) {
                    *slot = to_int(value)?;
                }
                Some(integers)
            }
        }
    }

    /// The first value as an enumerant.
    pub(crate) fn enumerant(self) -> Option<u32> {
        let value = match self {
            Self::Fixed(v) => *v.first()?,
            Self::Float(v) => to_int(*v.first()?)?,
        };
        u32::try_from(value).ok()
    }
}

/// How many values the `v` form of `glFog` reads for `name`.
#[must_use]
pub const fn fog_length(name: u32) -> Option<usize> {
    match name {
        fog_name::MODE | fog_name::DENSITY | fog_name::START | fog_name::END => Some(1),
        fog_name::COLOR => Some(4),
        _ => None,
    }
}

/// How many values the `v` form of `glPointParameter` reads for `name`.
#[must_use]
pub const fn point_length(name: u32) -> Option<usize> {
    match name {
        point_name::SIZE_MIN | point_name::SIZE_MAX | point_name::FADE_THRESHOLD_SIZE => Some(1),
        point_name::DISTANCE_ATTENUATION => Some(3),
        _ => None,
    }
}

impl Context {
    /// `glFogf`, `glFogx`, `glFogfv`, `glFogxv`. The plain forms cannot set the colour.
    pub fn fog(&mut self, name: u32, values: Values) {
        let done = match name {
            fog_name::MODE => values.enumerant().map(|mode| self.fog_mode(mode)),
            fog_name::DENSITY => values.numbers().map(|[density]| self.fog_density(density)),
            fog_name::START => values.numbers().map(|[start]| self.fog_start(start)),
            fog_name::END => values.numbers().map(|[end]| self.fog_end(end)),
            fog_name::COLOR => values.numbers().map(|rgba| self.fog_color(rgba)),
            _ => None,
        };
        if done.is_none() {
            self.record_error(error::INVALID_ENUM);
        }
    }

    /// `glPointParameterf`, `x`, `fv`, `xv`. The plain forms cannot set the attenuation.
    pub fn point_parameter(&mut self, name: u32, values: Values) {
        let done = match name {
            point_name::SIZE_MIN => values.numbers().map(|[size]| self.point_size_min(size)),
            point_name::SIZE_MAX => values.numbers().map(|[size]| self.point_size_max(size)),
            point_name::FADE_THRESHOLD_SIZE => values
                .numbers()
                .map(|[size]| self.point_fade_threshold(size)),
            point_name::DISTANCE_ATTENUATION => {
                values.numbers().map(|abc| self.point_attenuation(abc))
            }
            _ => None,
        };
        if done.is_none() {
            self.record_error(error::INVALID_ENUM);
        }
    }
}

#[cfg(test)]
mod tests;
