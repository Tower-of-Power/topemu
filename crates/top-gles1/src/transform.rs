// SPDX-License-Identifier: MPL-2.0
//! The vertex stage: from array values to clip coordinates, colours, texture coordinates and
//! fog factor (§2.10, §2.12, figure 2.2).

use crate::array::Vertex;
use crate::light::{Direction, dot, unit};
use crate::limits::TEXTURE_UNITS;
use crate::matrix::apply;
use crate::real::Wide;
use crate::state::{Context, F, Matrix};

/// The matrices of one draw.
pub struct Transform {
    modelview: Matrix,
    projection: Matrix,
    texture: [Matrix; TEXTURE_UNITS],
    /// Only lighting reads normals.
    normal: Option<NormalMatrix>,
}

/// A vertex after the vertex stage.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Processed {
    /// Eye coordinates.
    pub eye: [F; 4],
    /// Clip coordinates.
    pub clip: [F; 4],
    /// Colour of the front face, clamped to [0, 1]. Points and lines use it too.
    pub front: [F; 4],
    /// Colour of the back face. It differs from the front only in two-sided lighting.
    pub back: [F; 4],
    pub tex_coord: [[F; 4]; TEXTURE_UNITS],
    /// Fog factor: 1 is no fog.
    pub fog: F,
    /// Size of a point, before its distance attenuation.
    pub point_size: F,
}

/// What takes a normal to eye coordinates (§2.10.3; crate header, rule 16).
struct NormalMatrix {
    rows: [Direction; 3],
    normalize: bool,
}

fn cross(a: &Direction, b: &Direction) -> Direction {
    let term = |i: usize, j: usize| a[i].times(b[j]).minus(a[j].times(b[i]));
    [term(1, 2), term(2, 0), term(0, 1)]
}

impl NormalMatrix {
    fn new(modelview: &Matrix, rescale: bool, normalize: bool) -> Self {
        let row = |i: usize| [modelview[i], modelview[i + 4], modelview[i + 8]].map(Wide::from);
        let m = [row(0), row(1), row(2)];
        // The inverse is the transposed cofactors over the determinant. A normal is a row
        // vector on its left, so the cofactors apply to it untransposed.
        let mut rows = [
            cross(&m[1], &m[2]),
            cross(&m[2], &m[0]),
            cross(&m[0], &m[1]),
        ];
        let determinant = dot(&m[0], &rows[0]);
        if !determinant.is_zero() {
            rows = rows.map(|row| row.map(|a| a.divided_by(determinant)));
        }
        if rescale {
            // The third row of the inverse is the third column here.
            let (length, _) = unit([rows[0][2], rows[1][2], rows[2][2]]);
            if !length.is_zero() {
                rows = rows.map(|row| row.map(|a| a.divided_by(length)));
            }
        }
        Self { rows, normalize }
    }

    fn apply(&self, normal: &[F; 3]) -> Direction {
        let normal = normal.map(Wide::from);
        let eye = [0, 1, 2].map(|i| dot(&self.rows[i], &normal));
        if self.normalize { unit(eye).1 } else { eye }
    }
}

impl Context {
    /// The matrices as they are now. A draw needs them once.
    #[must_use]
    pub fn transform(&self) -> Transform {
        let modelview = *self.matrices.current_modelview();
        let lighting = &self.lighting;
        Transform {
            modelview,
            projection: *self.matrices.current_projection(),
            texture: self.matrices.current_texture(),
            normal: lighting.enabled.then(|| {
                NormalMatrix::new(&modelview, lighting.rescale_normal, lighting.normalize)
            }),
        }
    }

    /// Take one vertex through the vertex stage.
    #[must_use]
    pub fn process(&self, transform: &Transform, vertex: &Vertex) -> Processed {
        let eye = apply(&transform.modelview, &vertex.position);
        let normal = transform.normal.as_ref();
        let [front, back] = self.lighting.colors(
            &eye,
            normal.map(|matrix| matrix.apply(&vertex.normal)),
            &vertex.color,
        );
        Processed {
            eye,
            clip: apply(&transform.projection, &eye),
            front,
            back,
            tex_coord: core::array::from_fn(|unit| {
                apply(&transform.texture[unit], &vertex.tex_coord[unit])
            }),
            fog: self.fog.factor(&eye),
            point_size: vertex.point_size,
        }
    }
}

#[cfg(test)]
mod tests;
