// SPDX-License-Identifier: MPL-2.0
//! Matrix mode, stacks and the commands that change the current matrix (§2.10.2).
//!
//! The current matrix is the top of the stack that the matrix mode selects; for the texture
//! mode, the stack of the active texture unit. Every computing command builds a matrix `M` and
//! replaces the current matrix `C` by `C · M`.
//!
//! The palette mode of `OES_matrix_palette` is not accepted yet: the state has no palette
//! (ticket G-30).

use crate::consts::{TEXTURE0, error, matrix_mode};
use crate::limits::{
    MODELVIEW_STACK_DEPTH, PROJECTION_STACK_DEPTH, TEXTURE_STACK_DEPTH, TEXTURE_UNITS,
};
use crate::real::{Wide, add, equal, is_positive, is_zero, mul, sin_cos_degrees};
use crate::state::{Context, F, F_MINUS_ONE, F_ZERO, IDENTITY, Matrices, Matrix};

/// `a · b`, both column-major. Each element is the sum of its four products from left to
/// right, every step rounded to binary32 (crate header, rule 10).
#[must_use]
pub fn product(a: &Matrix, b: &Matrix) -> Matrix {
    core::array::from_fn(|i| {
        let (column, row) = (i / 4 * 4, i % 4);
        let term = |k: usize| mul(a[row + 4 * k], b[column + k]);
        add(add(add(term(0), term(1)), term(2)), term(3))
    })
}

/// `m · v`, with the same order and rounding as [`product`].
#[must_use]
pub fn apply(m: &Matrix, v: &[F; 4]) -> [F; 4] {
    core::array::from_fn(|row| {
        let term = |k: usize| mul(m[row + 4 * k], v[k]);
        add(add(add(term(0), term(1)), term(2)), term(3))
    })
}

/// The rotation by `angle` degrees about `axis`. An axis of zero length has no direction and
/// gives the identity (crate header, rule 11).
fn rotation(angle: F, axis: [F; 3]) -> Matrix {
    let [x, y, z] = axis.map(Wide::from);
    let length = x.times(x).plus(y.times(y)).plus(z.times(z)).root();
    if axis.iter().all(|&a| is_zero(a)) {
        return IDENTITY;
    }
    let [x, y, z] = [x, y, z].map(|a| a.divided_by(length));
    let (sin, cos) = sin_cos_degrees(angle);
    let rest = Wide::ONE.minus(cos);
    // u uᵀ + cos (I − u uᵀ) = u uᵀ (1 − cos) + cos I
    let diagonal = |a: Wide| a.times(a).times(rest).plus(cos).round();
    let above = |a: Wide, b: Wide, c: Wide| a.times(b).times(rest).plus(c.times(sin)).round();
    let below = |a: Wide, b: Wide, c: Wide| a.times(b).times(rest).minus(c.times(sin)).round();
    let mut m = IDENTITY;
    m[0] = diagonal(x);
    m[1] = above(x, y, z);
    m[2] = below(x, z, y);
    m[4] = below(x, y, z);
    m[5] = diagonal(y);
    m[6] = above(y, z, x);
    m[8] = above(x, z, y);
    m[9] = below(y, z, x);
    m[10] = diagonal(z);
    m
}

/// Sizes of a view volume, or the error of a degenerate one: `(sum, difference)` of each pair
/// of opposite planes.
fn volume(planes: [F; 6]) -> Result<[(Wide, Wide); 3], u32> {
    let [left, right, bottom, top, near, far] = planes;
    let pairs = [(left, right), (bottom, top), (near, far)];
    if pairs.iter().any(|&(a, b)| equal(a, b)) {
        return Err(error::INVALID_VALUE);
    }
    Ok(pairs.map(|(a, b)| {
        let (a, b) = (Wide::from(a), Wide::from(b));
        (b.plus(a), b.minus(a))
    }))
}

fn frustum_matrix(planes: [F; 6]) -> Result<Matrix, u32> {
    let [.., near, far] = planes;
    if !is_positive(near) || !is_positive(far) {
        return Err(error::INVALID_VALUE);
    }
    let [x, y, z] = volume(planes)?;
    let near = Wide::from(near);
    let twice_near = near.plus(near);
    let mut m = [F_ZERO; 16];
    m[0] = twice_near.over(x.1);
    m[5] = twice_near.over(y.1);
    m[8] = x.0.over(x.1);
    m[9] = y.0.over(y.1);
    m[10] = z.0.negated().over(z.1);
    m[11] = F_MINUS_ONE;
    m[14] = twice_near.times(Wide::from(far)).negated().over(z.1);
    Ok(m)
}

fn ortho_matrix(planes: [F; 6]) -> Result<Matrix, u32> {
    let [x, y, z] = volume(planes)?;
    let two = Wide::ONE.plus(Wide::ONE);
    let mut m = IDENTITY;
    m[0] = two.over(x.1);
    m[5] = two.over(y.1);
    m[10] = two.negated().over(z.1);
    m[12] = x.0.negated().over(x.1);
    m[13] = y.0.negated().over(y.1);
    m[14] = z.0.negated().over(z.1);
    Ok(m)
}

impl Matrices {
    /// The top of the model-view stack, whatever the matrix mode is.
    #[must_use]
    pub fn current_modelview(&self) -> &Matrix {
        &self.modelview[usize::from(self.modelview_top)]
    }

    /// The top of the projection stack.
    #[must_use]
    pub fn current_projection(&self) -> &Matrix {
        &self.projection[usize::from(self.projection_top)]
    }

    /// The top of each unit's texture stack.
    #[must_use]
    pub fn current_texture(&self) -> [Matrix; TEXTURE_UNITS] {
        core::array::from_fn(|unit| self.texture[unit][usize::from(self.texture_top[unit])])
    }
}

impl Context {
    /// The stack that the matrix mode selects, and the index of its top.
    fn stack(&mut self) -> (&mut [Matrix], &mut u8) {
        let m = &mut self.matrices;
        match m.mode {
            matrix_mode::PROJECTION => (&mut m.projection, &mut m.projection_top),
            matrix_mode::TEXTURE => {
                // The setter of the active unit admits only existing units.
                let unit = (self.misc.active_texture - TEXTURE0) as usize;
                (&mut m.texture[unit], &mut m.texture_top[unit])
            }
            _ => (&mut m.modelview, &mut m.modelview_top),
        }
    }

    fn current_matrix(&mut self) -> &mut Matrix {
        let (stack, top) = self.stack();
        &mut stack[usize::from(*top)]
    }

    /// `glMatrixMode`.
    pub fn matrix_mode(&mut self, mode: u32) {
        match mode {
            matrix_mode::MODELVIEW | matrix_mode::PROJECTION | matrix_mode::TEXTURE => {
                self.matrices.mode = mode;
            }
            _ => self.record_error(error::INVALID_ENUM),
        }
    }

    /// `glPushMatrix`.
    pub fn push_matrix(&mut self) {
        let (stack, top) = self.stack();
        let from = usize::from(*top);
        if from + 1 < stack.len() {
            stack[from + 1] = stack[from];
            *top += 1;
        } else {
            self.record_error(error::STACK_OVERFLOW);
        }
    }

    /// `glPopMatrix`. The popped entry keeps its value in the state; nothing can read it.
    pub fn pop_matrix(&mut self) {
        let (_, top) = self.stack();
        if *top > 0 {
            *top -= 1;
        } else {
            self.record_error(error::STACK_UNDERFLOW);
        }
    }

    /// `glLoadMatrix`.
    pub fn load_matrix(&mut self, matrix: &Matrix) {
        *self.current_matrix() = *matrix;
    }

    /// `glLoadIdentity`.
    pub fn load_identity(&mut self) {
        self.load_matrix(&IDENTITY);
    }

    /// `glMultMatrix`.
    pub fn mult_matrix(&mut self, matrix: &Matrix) {
        let current = self.current_matrix();
        *current = product(current, matrix);
    }

    /// `glTranslate`.
    pub fn translate(&mut self, offset: [F; 3]) {
        let mut m = IDENTITY;
        m[12..15].copy_from_slice(&offset);
        self.mult_matrix(&m);
    }

    /// `glScale`.
    pub fn scale(&mut self, [x, y, z]: [F; 3]) {
        let mut m = IDENTITY;
        (m[0], m[5], m[10]) = (x, y, z);
        self.mult_matrix(&m);
    }

    /// `glRotate`: `angle` in degrees.
    pub fn rotate(&mut self, angle: F, axis: [F; 3]) {
        self.mult_matrix(&rotation(angle, axis));
    }

    /// `glFrustum`: left, right, bottom, top, near, far.
    pub fn frustum(&mut self, planes: [F; 6]) {
        self.mult_checked(frustum_matrix(planes));
    }

    /// `glOrtho`: left, right, bottom, top, near, far.
    pub fn ortho(&mut self, planes: [F; 6]) {
        self.mult_checked(ortho_matrix(planes));
    }

    fn mult_checked(&mut self, matrix: Result<Matrix, u32>) {
        match matrix {
            Ok(matrix) => self.mult_matrix(&matrix),
            Err(code) => self.record_error(code),
        }
    }
}

const _: () = {
    // The tops are octets, and an initial top is a valid index.
    assert!(MODELVIEW_STACK_DEPTH <= 256 && MODELVIEW_STACK_DEPTH > 0);
    assert!(PROJECTION_STACK_DEPTH <= 256 && PROJECTION_STACK_DEPTH > 0);
    assert!(TEXTURE_STACK_DEPTH <= 256 && TEXTURE_STACK_DEPTH > 0);
};

#[cfg(test)]
mod tests;
