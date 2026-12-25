// SPDX-License-Identifier: MPL-2.0
//! Which states of a context a saved state may hold: those that commands can make.
//!
//! The rules for a value are in the command that stores it, so they are not written again here. A
//! value that a command stores is one that the same command stores unchanged a second time.
//! [`Context::is_possible`] gives each command the value it is for, and refuses the state when an
//! error is recorded or anything changes. What no command restricts needs no call.

use crate::client::{Array, Client};
use crate::consts::{
    capability, error, face, hint_target, light_name, material_name, pixel_store, tex_env_name,
};
use crate::parameter::Values;
use crate::state::{Context, F, Light, TextureUnit};

impl Context {
    /// Whether commands can bring a context to this state, bindings aside.
    pub(crate) fn is_possible(&self) -> bool {
        let codes = error::INVALID_ENUM..=error::OUT_OF_MEMORY;
        if self.misc.error != error::NO_ERROR && !codes.contains(&self.misc.error) {
            return false;
        }
        let mut wanted = *self;
        wanted.misc.error = error::NO_ERROR;
        let mut replayed = wanted;
        // These come first: other commands take a unit or a matrix from them.
        replayed.active_texture(self.misc.active_texture);
        replayed.client_active_texture(self.misc.client_active_texture);
        if replayed.misc.error != error::NO_ERROR || !self.matrices.are_possible() {
            return false;
        }
        replayed.repeat_geometry();
        replayed.repeat_lighting();
        replayed.repeat_fragment();
        for (unit, name) in self.units.iter().zip(crate::consts::TEXTURE0..) {
            replayed.active_texture(name);
            replayed.repeat_unit(unit);
        }
        replayed.misc.active_texture = self.misc.active_texture;
        replayed == wanted
    }

    fn repeat_geometry(&mut self) {
        let raster = self.raster;
        let [x, y, width, height] = raster.viewport;
        self.viewport(x, y, width, height);
        let [near, far] = raster.depth_range;
        self.depth_range(near, far);
        self.point_size(raster.point_size);
        self.point_size_min(raster.point_size_min);
        self.point_size_max(raster.point_size_max);
        self.point_fade_threshold(raster.point_fade_threshold);
        self.line_width(raster.line_width);
        self.cull_face(raster.cull_face);
        self.front_face(raster.front_face);
        self.matrix_mode(self.matrices.mode);
    }

    fn repeat_lighting(&mut self) {
        let lighting = self.lighting;
        self.shade_model(lighting.shade_model);
        let shininess = [lighting.material_shininess];
        let side = face::FRONT_AND_BACK;
        self.material(side, material_name::SHININESS, Values::Float(&shininess));
        for (light, name) in lighting.lights.iter().zip(capability::LIGHT0..) {
            for (parameter, value) in restricted(light) {
                self.light(name, parameter, Values::Float(&[value]));
            }
        }
        // The colour of the material, when it follows the current one.
        self.color(self.current.color);
        let fog = self.fog;
        self.fog_mode(fog.mode);
        self.fog_density(fog.density);
        self.fog_color(fog.color);
    }

    fn repeat_fragment(&mut self) {
        let fragment = self.fragment;
        let [x, y, width, height] = fragment.scissor;
        self.scissor(x, y, width, height);
        self.alpha_func(fragment.alpha_func, fragment.alpha_ref);
        self.stencil_func(
            fragment.stencil_func,
            fragment.stencil_ref,
            fragment.stencil_value_mask,
        );
        let [fail, depth_fail, depth_pass] = fragment.stencil_ops;
        self.stencil_op(fail, depth_fail, depth_pass);
        self.depth_func(fragment.depth_func);
        self.blend_func(fragment.blend_src, fragment.blend_dst);
        self.logic_op(fragment.logic_op);
        self.clear_color(fragment.clear_color);
        self.clear_depth(fragment.clear_depth);
        self.clear_stencil(fragment.clear_stencil);
        let samples = self.multisample;
        self.sample_coverage(samples.coverage_value, samples.coverage_invert);
        let misc = self.misc;
        self.pixel_store(pixel_store::UNPACK_ALIGNMENT, misc.unpack_alignment.into());
        self.pixel_store(pixel_store::PACK_ALIGNMENT, misc.pack_alignment.into());
        for (target, value) in [
            hint_target::PERSPECTIVE_CORRECTION_HINT,
            hint_target::POINT_SMOOTH_HINT,
            hint_target::LINE_SMOOTH_HINT,
            hint_target::FOG_HINT,
            hint_target::GENERATE_MIPMAP_HINT,
        ]
        .into_iter()
        .zip(misc.hints)
        {
            self.hint(target, value);
        }
    }

    /// The environment of the active unit.
    fn repeat_unit(&mut self, unit: &TextureUnit) {
        use tex_env_name as name;
        let lists = [
            (name::SRC0_RGB, unit.source_rgb),
            (name::SRC0_ALPHA, unit.source_alpha),
            (name::OPERAND0_RGB, unit.operand_rgb),
            (name::OPERAND0_ALPHA, unit.operand_alpha),
        ];
        let arguments = lists
            .into_iter()
            .flat_map(|(first, values)| (first..).zip(values));
        let single = [
            (name::MODE, unit.env_mode),
            (name::COMBINE_RGB, unit.combine_rgb),
            (name::COMBINE_ALPHA, unit.combine_alpha),
        ];
        for (parameter, value) in arguments.chain(single) {
            // No name is above the signed numbers; -1 is none.
            let value = [i32::try_from(value).unwrap_or(-1)];
            self.texture_environment(name::TEXTURE_ENV, parameter, Values::Fixed(&value));
        }
        for (parameter, values) in [
            (name::COLOR, &unit.env_color[..]),
            (name::RGB_SCALE, &[unit.scale_rgb]),
            (name::ALPHA_SCALE, &[unit.scale_alpha]),
        ] {
            self.texture_environment(name::TEXTURE_ENV, parameter, Values::Float(values));
        }
    }

    /// Whether commands of this context can bring the client state to `client`. The names of
    /// buffers are not checked.
    pub(crate) fn takes_client(&self, client: &Client) -> bool {
        let mut context = *self;
        context.misc.error = error::NO_ERROR;
        let mut replayed = *client;
        // Give each array the buffer that was bound when it was set.
        let mut set = |array: &Array, command: Pointer| {
            replayed.array_buffer = array.buffer;
            // -1 is refused.
            let stride = i32::try_from(array.stride).unwrap_or(-1);
            command(&mut context, &mut replayed, array, stride);
        };
        set(&client.vertex, |context, client, array, stride| {
            let (size, kind) = (array.size.into(), array.data_type);
            context.vertex_pointer(client, size, kind, stride, array.pointer);
        });
        set(&client.normal, |context, client, array, stride| {
            context.normal_pointer(client, array.data_type, stride, array.pointer);
        });
        set(&client.color, |context, client, array, stride| {
            let (size, kind) = (array.size.into(), array.data_type);
            context.color_pointer(client, size, kind, stride, array.pointer);
        });
        set(&client.point_size, |context, client, array, stride| {
            context.point_size_pointer(client, array.data_type, stride, array.pointer);
        });
        for (array, unit) in client.tex_coord.iter().zip(crate::consts::TEXTURE0..) {
            context.client_active_texture(unit);
            replayed.array_buffer = array.buffer;
            let stride = i32::try_from(array.stride).unwrap_or(-1);
            let (size, kind) = (array.size.into(), array.data_type);
            context.tex_coord_pointer(&mut replayed, size, kind, stride, array.pointer);
        }
        replayed.array_buffer = client.array_buffer;
        context.misc.error == error::NO_ERROR && replayed == *client
    }
}

/// A command that sets one array: context, client, the array as it shall be, and its stride.
type Pointer = fn(&mut Context, &mut Client, &Array, i32);

/// The parameters of a light that do not take every number.
fn restricted(light: &Light) -> [(u32, F); 5] {
    let [constant, linear, quadratic] = light.attenuation;
    [
        (light_name::SPOT_EXPONENT, light.spot_exponent),
        (light_name::SPOT_CUTOFF, light.spot_cutoff),
        (light_name::CONSTANT_ATTENUATION, constant),
        (light_name::LINEAR_ATTENUATION, linear),
        (light_name::QUADRATIC_ATTENUATION, quadratic),
    ]
}

impl crate::state::Matrices {
    fn are_possible(&self) -> bool {
        let below = |top: u8, depth: usize| usize::from(top) < depth;
        below(self.modelview_top, self.modelview.len())
            && below(self.projection_top, self.projection.len())
            && self
                .texture_top
                .iter()
                .zip(&self.texture)
                .all(|(top, stack)| below(*top, stack.len()))
    }
}
