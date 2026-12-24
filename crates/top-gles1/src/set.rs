// SPDX-License-Identifier: MPL-2.0
//! State setters that check their arguments and store them, and the error flag.
//!
//! Every setter follows §2.5 of the specification: an invalid call records its error, if no
//! error is recorded yet, and changes nothing else. Arguments arrive as the pipeline's own
//! types: enumerants as `u32`, scalars as [`F`]. The guest's fixed-point values, its
//! parameter-name forms (`glFog`, `glPointParameter`) and its pointers are converted by the
//! entry points (ticket G-03), so the errors of a wrong parameter name are theirs.
//!
//! Not here, because they do more than store: matrix mode and stacks (G-02), vertex arrays
//! and their enables (G-04), lights and materials (G-07; so [`Context::color`] does not feed
//! the material yet), texture parameters (G-17) and the texture environment (G-19).

use crate::consts::{TEXTURE0, blend, capability, face, fog, func, hint, hint_target};
use crate::consts::{error, logic_op, pixel_store, shade, stencil_op};
use crate::limits::{CLIP_PLANES, LIGHTS, STENCIL_MASK, TEXTURE_UNITS};
use crate::real;
use crate::state::{Context, F, F_ONE, F_ZERO};

/// The outcome of checking one call; the error is one of [`crate::consts::error`].
type Checked<T = ()> = Result<T, u32>;

/// `value` clamped to [0, 1]; a NaN becomes 0 (crate header, rule 8).
fn clamp01(value: F) -> F {
    if real::is_positive(value) {
        // Positive singles order as their bit patterns do.
        value.min(F_ONE)
    } else {
        F_ZERO
    }
}

/// `value` when it is greater than zero.
fn positive(value: F) -> Checked<F> {
    if real::is_positive(value) {
        Ok(value)
    } else {
        Err(error::INVALID_VALUE)
    }
}

/// `value` when it is zero or more.
fn non_negative(value: F) -> Checked<F> {
    if real::is_positive(value) || real::is_zero(value) {
        Ok(value)
    } else {
        Err(error::INVALID_VALUE)
    }
}

/// `value` when it is one of `allowed`.
fn one_of(value: u32, allowed: &[u32]) -> Checked<u32> {
    if allowed.contains(&value) {
        Ok(value)
    } else {
        Err(error::INVALID_ENUM)
    }
}

fn comparison(value: u32) -> Checked<u32> {
    if (func::NEVER..=func::ALWAYS).contains(&value) {
        Ok(value)
    } else {
        Err(error::INVALID_ENUM)
    }
}

fn stencil_operation(value: u32) -> Checked<u32> {
    one_of(
        value,
        &[
            stencil_op::KEEP,
            stencil_op::ZERO,
            stencil_op::REPLACE,
            stencil_op::INCR,
            stencil_op::DECR,
            stencil_op::INVERT,
        ],
    )
}

/// A rectangle whose sizes are `sizei`: negative ones are invalid.
fn rectangle(x: i32, y: i32, width: i32, height: i32) -> Checked<[i32; 4]> {
    if width < 0 || height < 0 {
        Err(error::INVALID_VALUE)
    } else {
        Ok([x, y, width, height])
    }
}

/// Index `value - first` when it is below `count`.
fn index(value: u32, first: u32, count: usize) -> Option<usize> {
    let n = usize::try_from(value.checked_sub(first)?).ok()?;
    (n < count).then_some(n)
}

fn texture_unit(texture: u32) -> Checked<u32> {
    index(texture, TEXTURE0, TEXTURE_UNITS)
        .map(|_| texture)
        .ok_or(error::INVALID_ENUM)
}

impl Context {
    /// Record `code` unless an error is already waiting to be read (§2.5).
    pub fn record_error(&mut self, code: u32) {
        if self.misc.error == error::NO_ERROR {
            self.misc.error = code;
        }
    }

    /// `glGetError`: the recorded error, which is cleared.
    pub fn get_error(&mut self) -> u32 {
        core::mem::replace(&mut self.misc.error, error::NO_ERROR)
    }

    /// Record the error of a failed check, or store the checked value with `store`.
    fn apply<T>(&mut self, checked: Checked<T>, store: impl FnOnce(&mut Self, T)) {
        match checked {
            Ok(value) => store(self, value),
            Err(code) => self.record_error(code),
        }
    }

    /// The state variable behind a capability name. The texture enable is the one of the
    /// active unit.
    fn capability(&mut self, cap: u32) -> Option<&mut bool> {
        if let Some(n) = index(cap, capability::LIGHT0, LIGHTS) {
            return Some(&mut self.lighting.lights[n].enabled);
        }
        if let Some(n) = index(cap, capability::CLIP_PLANE0, CLIP_PLANES) {
            return Some(&mut self.matrices.clip_enabled[n]);
        }
        Some(match cap {
            capability::POINT_SMOOTH => &mut self.raster.point_smooth,
            capability::POINT_SPRITE_OES => &mut self.raster.point_sprite,
            capability::LINE_SMOOTH => &mut self.raster.line_smooth,
            capability::CULL_FACE => &mut self.raster.cull_enabled,
            capability::POLYGON_OFFSET_FILL => &mut self.raster.polygon_offset_fill,
            capability::LIGHTING => &mut self.lighting.enabled,
            capability::COLOR_MATERIAL => &mut self.lighting.color_material,
            capability::NORMALIZE => &mut self.lighting.normalize,
            capability::RESCALE_NORMAL => &mut self.lighting.rescale_normal,
            capability::FOG => &mut self.fog.enabled,
            capability::SCISSOR_TEST => &mut self.fragment.scissor_enabled,
            capability::ALPHA_TEST => &mut self.fragment.alpha_test,
            capability::STENCIL_TEST => &mut self.fragment.stencil_test,
            capability::DEPTH_TEST => &mut self.fragment.depth_test,
            capability::BLEND => &mut self.fragment.blend,
            capability::DITHER => &mut self.fragment.dither,
            capability::COLOR_LOGIC_OP => &mut self.fragment.logic_op_enabled,
            capability::MULTISAMPLE => &mut self.multisample.enabled,
            capability::SAMPLE_ALPHA_TO_COVERAGE => &mut self.multisample.alpha_to_coverage,
            capability::SAMPLE_ALPHA_TO_ONE => &mut self.multisample.alpha_to_one,
            capability::SAMPLE_COVERAGE => &mut self.multisample.coverage,
            capability::TEXTURE_2D => {
                let unit = index(self.misc.active_texture, TEXTURE0, TEXTURE_UNITS)?;
                &mut self.units[unit].enabled
            }
            _ => return None,
        })
    }

    /// `glEnable` (`on`) and `glDisable`. The names of vertex arrays are not capabilities.
    pub fn set_enabled(&mut self, cap: u32, on: bool) {
        match self.capability(cap) {
            Some(flag) => *flag = on,
            None => self.record_error(error::INVALID_ENUM),
        }
    }

    /// `glIsEnabled` for the capabilities of [`Context::set_enabled`]; an unknown name is
    /// an error and reads false.
    pub fn is_enabled(&mut self, cap: u32) -> bool {
        if let Some(flag) = self.capability(cap) {
            return *flag;
        }
        self.record_error(error::INVALID_ENUM);
        false
    }

    /// `glColor4`. Not clamped (§2.7).
    pub fn color(&mut self, rgba: [F; 4]) {
        self.current.color = rgba;
    }

    /// `glNormal3`.
    pub fn normal(&mut self, normal: [F; 3]) {
        self.current.normal = normal;
    }

    /// `glMultiTexCoord4`. An invalid unit is undefined behaviour in the specification
    /// (§2.7); here it is an error, as for `glActiveTexture`.
    pub fn multi_tex_coord(&mut self, texture: u32, strq: [F; 4]) {
        match index(texture, TEXTURE0, TEXTURE_UNITS) {
            Some(unit) => self.current.tex_coord[unit] = strq,
            None => self.record_error(error::INVALID_ENUM),
        }
    }

    /// `glActiveTexture`.
    pub fn active_texture(&mut self, texture: u32) {
        self.apply(texture_unit(texture), |c, t| c.misc.active_texture = t);
    }

    /// `glClientActiveTexture`.
    pub fn client_active_texture(&mut self, texture: u32) {
        self.apply(texture_unit(texture), |c, t| {
            c.misc.client_active_texture = t;
        });
    }

    /// `glViewport`. No maximum is applied (crate header, rule 7).
    pub fn viewport(&mut self, x: i32, y: i32, width: i32, height: i32) {
        self.apply(rectangle(x, y, width, height), |c, r| c.raster.viewport = r);
    }

    /// `glDepthRange`. Near may be larger than far.
    pub fn depth_range(&mut self, near: F, far: F) {
        self.raster.depth_range = [clamp01(near), clamp01(far)];
    }

    /// `glShadeModel`.
    pub fn shade_model(&mut self, mode: u32) {
        self.apply(one_of(mode, &[shade::FLAT, shade::SMOOTH]), |c, m| {
            c.lighting.shade_model = m;
        });
    }

    /// `glFrontFace`.
    pub fn front_face(&mut self, direction: u32) {
        self.apply(one_of(direction, &[face::CW, face::CCW]), |c, d| {
            c.raster.front_face = d;
        });
    }

    /// `glCullFace`.
    pub fn cull_face(&mut self, mode: u32) {
        let allowed = [face::FRONT, face::BACK, face::FRONT_AND_BACK];
        self.apply(one_of(mode, &allowed), |c, m| c.raster.cull_face = m);
    }

    /// `glPointSize`.
    pub fn point_size(&mut self, size: F) {
        self.apply(positive(size), |c, s| c.raster.point_size = s);
    }

    /// `glPointParameter` with `GL_POINT_SIZE_MIN`.
    pub fn point_size_min(&mut self, size: F) {
        self.apply(non_negative(size), |c, s| c.raster.point_size_min = s);
    }

    /// `glPointParameter` with `GL_POINT_SIZE_MAX`.
    pub fn point_size_max(&mut self, size: F) {
        self.apply(non_negative(size), |c, s| c.raster.point_size_max = s);
    }

    /// `glPointParameter` with `GL_POINT_FADE_THRESHOLD_SIZE`.
    pub fn point_fade_threshold(&mut self, size: F) {
        self.apply(non_negative(size), |c, s| c.raster.point_fade_threshold = s);
    }

    /// `glPointParameter` with `GL_POINT_DISTANCE_ATTENUATION`.
    pub fn point_attenuation(&mut self, abc: [F; 3]) {
        self.raster.point_attenuation = abc;
    }

    /// `glLineWidth`.
    pub fn line_width(&mut self, width: F) {
        self.apply(positive(width), |c, w| c.raster.line_width = w);
    }

    /// `glPolygonOffset`.
    pub fn polygon_offset(&mut self, factor: F, units: F) {
        self.raster.polygon_offset_factor = factor;
        self.raster.polygon_offset_units = units;
    }

    /// `glFog` with `GL_FOG_MODE`.
    pub fn fog_mode(&mut self, mode: u32) {
        self.apply(one_of(mode, &[fog::EXP, fog::EXP2, fog::LINEAR]), |c, m| {
            c.fog.mode = m;
        });
    }

    /// `glFog` with `GL_FOG_DENSITY`.
    pub fn fog_density(&mut self, density: F) {
        self.apply(non_negative(density), |c, d| c.fog.density = d);
    }

    /// `glFog` with `GL_FOG_START`.
    pub fn fog_start(&mut self, start: F) {
        self.fog.start = start;
    }

    /// `glFog` with `GL_FOG_END`.
    pub fn fog_end(&mut self, end: F) {
        self.fog.end = end;
    }

    /// `glFog` with `GL_FOG_COLOR`: clamped when specified (§3.8).
    pub fn fog_color(&mut self, rgba: [F; 4]) {
        self.fog.color = rgba.map(clamp01);
    }

    /// `glScissor`.
    pub fn scissor(&mut self, left: i32, bottom: i32, width: i32, height: i32) {
        self.apply(rectangle(left, bottom, width, height), |c, r| {
            c.fragment.scissor = r;
        });
    }

    /// `glSampleCoverage`.
    pub fn sample_coverage(&mut self, value: F, invert: bool) {
        self.multisample.coverage_value = clamp01(value);
        self.multisample.coverage_invert = invert;
    }

    /// `glAlphaFunc`.
    pub fn alpha_func(&mut self, function: u32, reference: F) {
        self.apply(comparison(function), |c, f| {
            c.fragment.alpha_func = f;
            c.fragment.alpha_ref = clamp01(reference);
        });
    }

    /// `glStencilFunc`: the reference is clamped to the depth of the stencil buffer, the
    /// mask is kept whole (§4.1.5).
    pub fn stencil_func(&mut self, function: u32, reference: i32, mask: u32) {
        self.apply(comparison(function), |c, f| {
            c.fragment.stencil_func = f;
            c.fragment.stencil_ref = reference.clamp(0, STENCIL_MASK as i32);
            c.fragment.stencil_value_mask = mask;
        });
    }

    /// `glStencilOp`: stencil fail, depth fail, depth pass.
    pub fn stencil_op(&mut self, fail: u32, depth_fail: u32, depth_pass: u32) {
        let checked = stencil_operation(fail).and_then(|fail| {
            Ok([
                fail,
                stencil_operation(depth_fail)?,
                stencil_operation(depth_pass)?,
            ])
        });
        self.apply(checked, |c, ops| c.fragment.stencil_ops = ops);
    }

    /// `glStencilMask`.
    pub fn stencil_mask(&mut self, mask: u32) {
        self.fragment.stencil_write_mask = mask;
    }

    /// `glDepthFunc`.
    pub fn depth_func(&mut self, function: u32) {
        self.apply(comparison(function), |c, f| c.fragment.depth_func = f);
    }

    /// `glDepthMask`.
    pub fn depth_mask(&mut self, write: bool) {
        self.fragment.depth_mask = write;
    }

    /// `glBlendFunc`. Three factors are for the source only and two for the destination
    /// only (§4.1.7), unlike the later desktop versions.
    pub fn blend_func(&mut self, source: u32, destination: u32) {
        const BOTH: [u32; 6] = [
            blend::ZERO,
            blend::ONE,
            blend::SRC_ALPHA,
            blend::ONE_MINUS_SRC_ALPHA,
            blend::DST_ALPHA,
            blend::ONE_MINUS_DST_ALPHA,
        ];
        let source_only = [
            blend::DST_COLOR,
            blend::ONE_MINUS_DST_COLOR,
            blend::SRC_ALPHA_SATURATE,
        ];
        let destination_only = [blend::SRC_COLOR, blend::ONE_MINUS_SRC_COLOR];
        if (BOTH.contains(&source) || source_only.contains(&source))
            && (BOTH.contains(&destination) || destination_only.contains(&destination))
        {
            self.fragment.blend_src = source;
            self.fragment.blend_dst = destination;
        } else {
            self.record_error(error::INVALID_ENUM);
        }
    }

    /// `glLogicOp`.
    pub fn logic_op(&mut self, op: u32) {
        if (logic_op::CLEAR..=logic_op::SET).contains(&op) {
            self.fragment.logic_op = op;
        } else {
            self.record_error(error::INVALID_ENUM);
        }
    }

    /// `glColorMask`: write red, green, blue, alpha.
    pub fn color_mask(&mut self, write: [bool; 4]) {
        self.fragment.color_mask = write;
    }

    /// `glClearColor`.
    pub fn clear_color(&mut self, rgba: [F; 4]) {
        self.fragment.clear_color = rgba.map(clamp01);
    }

    /// `glClearDepth`.
    pub fn clear_depth(&mut self, depth: F) {
        self.fragment.clear_depth = clamp01(depth);
    }

    /// `glClearStencil`: masked to the depth of the stencil buffer (§4.2.3).
    pub fn clear_stencil(&mut self, value: i32) {
        self.fragment.clear_stencil = value & STENCIL_MASK as i32;
    }

    /// `glPixelStorei`.
    pub fn pixel_store(&mut self, parameter: u32, value: i32) {
        let alignment = match value {
            1 => Ok(1),
            2 => Ok(2),
            4 => Ok(4),
            8 => Ok(8),
            _ => Err(error::INVALID_VALUE),
        };
        match parameter {
            pixel_store::UNPACK_ALIGNMENT => {
                self.apply(alignment, |c, a| c.misc.unpack_alignment = a);
            }
            pixel_store::PACK_ALIGNMENT => {
                self.apply(alignment, |c, a| c.misc.pack_alignment = a);
            }
            _ => self.record_error(error::INVALID_ENUM),
        }
    }

    /// `glHint`.
    pub fn hint(&mut self, target: u32, value: u32) {
        let slot = match target {
            hint_target::PERSPECTIVE_CORRECTION_HINT => 0,
            hint_target::POINT_SMOOTH_HINT => 1,
            hint_target::LINE_SMOOTH_HINT => 2,
            hint_target::FOG_HINT => 3,
            hint_target::GENERATE_MIPMAP_HINT => 4,
            _ => return self.record_error(error::INVALID_ENUM),
        };
        let allowed = [hint::DONT_CARE, hint::FASTEST, hint::NICEST];
        self.apply(one_of(value, &allowed), |c, v| c.misc.hints[slot] = v);
    }
}

#[cfg(test)]
mod tests;
