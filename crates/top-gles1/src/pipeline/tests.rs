// SPDX-License-Identifier: MPL-2.0
use alloc::vec;
use alloc::vec::Vec;
use core::num::NonZeroU64;

use top_state::{Form, MachineIdentity, Put, Scratch, Slot, Synced};

use super::*;
use crate::consts::{
    TEXTURE0, buffer, capability, clear_bit, client_state, error, face, light_name, material_name,
    pixel_store, tex_env_name,
};
use crate::egl::{CONFIG, DISPLAY};
use crate::limits::{SURFACE_HEIGHT, SURFACE_WIDTH};
use crate::objects::tests::{Numbers, PATH};
use crate::parameter::Values;
use crate::state::{F, F_MINUS_ONE, F_ONE, F_ZERO};

/// So small that it is often full.
const CONFIGURATION: Config = Config { capacity: 1 << 13 };

/// Numbers inside and outside of every range: a negative zero, 200, an infinity and one that is
/// no number are among them.
const FLOATS: [F; 9] = [
    F_ZERO,
    F_ONE,
    F_MINUS_ONE,
    0x3E80_0000,
    0x4000_0000,
    0x4348_0000,
    0x8000_0000,
    0x7F80_0000,
    0x7FC0_0001,
];

fn machine() -> Synced<Pipeline> {
    let identity = MachineIdentity {
        fingerprint: [7; 16],
        behaviour_epoch: 1,
        tables: 0,
        continuations: &[],
        host_event_capacity: 0,
    };
    Synced::new(
        Pipeline::new(PATH, CONFIGURATION),
        NonZeroU64::MIN,
        &identity,
    )
    .unwrap()
}

/// A context that is current on a small surface.
fn start(gl: &mut Pipeline) {
    gl.call_egl(|egl, _, _| egl.initialize(DISPLAY)).unwrap();
    let surface = gl.call_egl(|egl, _, objects| {
        egl.create_window_surface(DISPLAY, CONFIG, Some([8, 6]), &[], objects)
    });
    let context = gl.call_egl(|egl, _, _| egl.create_context(DISPLAY, CONFIG, NONE, &[]));
    assert!(gl.call_egl(|egl, gl, objects| {
        egl.make_current(DISPLAY, surface, surface, context, gl, objects)
    }));
}

/// A machine after some commands.
fn busy() -> Synced<Pipeline> {
    let mut machine = machine();
    start(&mut machine.sys);
    let numbers = &mut Numbers(77);
    for _ in 0..400 {
        command(&mut machine.sys, numbers);
    }
    assert_ne!(machine.sys.framebuffer.pixels()[0], <_>::default());
    machine.sys.settle();
    machine
}

fn encoded(machine: &Synced<Pipeline>) -> Vec<u8> {
    let mut wire = vec![0; top_state::size_bound(machine)];
    let scratch = &mut Scratch::new(Scalars::initial());
    top_state::encode(machine, Form::Positional, &mut wire, scratch).unwrap();
    wire
}

/// The two images are equal. Only the first difference is told.
fn assert_same(left: &[u8], right: &[u8]) {
    let place = left.iter().zip(right).position(|(a, b)| a != b);
    assert_eq!((place, left.len()), (None, right.len()));
}

fn decode(machine: &mut Synced<Pipeline>, wire: &[u8]) -> Result<(), StateError> {
    let scratch = &mut Scratch::new(Scalars::initial());
    top_state::decode(machine, Form::Positional, wire, scratch)
}

/// One of the enumerants from `first` to `last`, or now and then one next to them.
fn name(numbers: &mut Numbers, first: u32, last: u32) -> u32 {
    first.saturating_sub(1) + numbers.below(last - first + 3)
}

/// A command at random, with arguments that are often wrong.
fn command(gl: &mut Pipeline, numbers: &mut Numbers) {
    let Parts {
        context,
        client,
        objects,
        framebuffer,
    } = gl.parts();
    match numbers.below(8) {
        0 => numbers.texture_command(context, objects),
        1 => numbers.buffer_command(context, client, objects),
        2 => {
            context.clear(framebuffer, clear_bit::COLOR + clear_bit::DEPTH);
            context.clear(framebuffer, clear_bit::STENCIL);
        }
        3 => geometry_command(context, numbers),
        4 => light_command(context, numbers),
        5 => fragment_command(context, numbers),
        6 => unit_command(context, numbers),
        _ => array_command(context, client, numbers),
    }
    if numbers.below(4) == 0 {
        context.get_error();
    }
}

fn geometry_command(context: &mut Context, numbers: &mut Numbers) {
    let mut float = || numbers.pick(&FLOATS);
    let [a, b, c, d] = [float(), float(), float(), float()];
    let size = numbers.pick(&[-1, 0, 5, 5000]);
    match numbers.below(16) {
        0 => context.viewport(-3, 2, size, 7),
        1 => context.depth_range(a, b),
        2 => context.point_size(a),
        3 => context.point_size_min(a),
        4 => context.point_size_max(a),
        5 => context.point_fade_threshold(a),
        6 => context.line_width(a),
        7 => context.cull_face(name(numbers, face::FRONT, face::FRONT_AND_BACK)),
        8 => context.front_face(name(numbers, face::CW, face::CCW)),
        9 => context.matrix_mode(name(numbers, 0x1700, 0x1702)),
        10 | 11 => context.push_matrix(),
        12 => context.pop_matrix(),
        13 => context.translate([a, b, c]),
        14 => context.color([a, b, c, d]),
        _ => context.multi_tex_coord(TEXTURE0, [a, b, c, d]),
    }
}

fn light_command(context: &mut Context, numbers: &mut Numbers) {
    let mut float = || numbers.pick(&FLOATS);
    let values = [float(), float(), float(), float()];
    let light = capability::LIGHT0 + numbers.below(9);
    match numbers.below(9) {
        0 => {
            let name = name(numbers, light_name::AMBIENT, light_name::POSITION);
            context.light(light, name, Values::Float(&values));
        }
        1 | 2 => {
            let name = name(
                numbers,
                light_name::SPOT_EXPONENT,
                light_name::QUADRATIC_ATTENUATION,
            );
            context.light(light, name, Values::Float(&values[..1]));
        }
        3 => {
            let name = numbers.pick(&[material_name::AMBIENT, material_name::DIFFUSE]);
            context.material(face::FRONT_AND_BACK, name, Values::Float(&values));
        }
        4 => {
            let name = material_name::SHININESS;
            context.material(face::FRONT_AND_BACK, name, Values::Float(&values[..1]));
        }
        5 => context.set_enabled(capability::COLOR_MATERIAL, numbers.below(2) == 0),
        6 => context.shade_model(name(numbers, 0x1D00, 0x1D01)),
        7 => {
            context.fog_mode(numbers.pick(&[0x0800, 0x0801, 0x2601, 0x2600]));
            context.fog_density(values[0]);
        }
        _ => context.fog_color(values),
    }
}

fn fragment_command(context: &mut Context, numbers: &mut Numbers) {
    let mut float = || numbers.pick(&FLOATS);
    let values = [float(), float(), float(), float()];
    let function = name(numbers, 0x0200, 0x0207);
    let number = numbers.pick(&[-1, 0, 3, 200]);
    let mut operation = || numbers.pick(&[0, 0x1E00, 0x1E01, 0x1E02, 0x1E03, 0x150A, 1]);
    let operations = [operation(), operation(), operation()];
    match numbers.below(14) {
        0 => context.scissor(1, 1, number, 4),
        1 => context.alpha_func(function, values[0]),
        2 => context.stencil_func(function, number, 0xF3),
        3 => context.stencil_op(operations[0], operations[1], operations[2]),
        4 => context.depth_func(function),
        5 => {
            let factor = |numbers: &mut Numbers| match numbers.below(4) {
                n @ (0 | 1) => n,
                _ => name(numbers, 0x0300, 0x0308),
            };
            context.blend_func(factor(numbers), factor(numbers));
        }
        6 => context.logic_op(name(numbers, 0x1500, 0x150F)),
        7 | 8 => context.clear_color(values),
        9 => context.clear_depth(values[0]),
        10 => context.clear_stencil(number),
        11 => context.sample_coverage(values[0], number > 0),
        12 => {
            let side = numbers.pick(&[pixel_store::UNPACK_ALIGNMENT, pixel_store::PACK_ALIGNMENT]);
            context.pixel_store(side, numbers.signed(9));
        }
        _ => {
            let target = numbers.pick(&[0x0C50, 0x0C51, 0x0C52, 0x0C54, 0x8192]);
            context.hint(target, name(numbers, 0x1100, 0x1102));
        }
    }
}

fn unit_command(context: &mut Context, numbers: &mut Numbers) {
    use tex_env_name as names;
    let mut float = || numbers.pick(&FLOATS);
    let values = [float(), float(), float(), float()];
    let target = names::TEXTURE_ENV;
    let argument = numbers.below(3);
    match numbers.below(9) {
        0 => context.active_texture(name(numbers, TEXTURE0, TEXTURE0 + 1)),
        1 => context.client_active_texture(name(numbers, TEXTURE0, TEXTURE0 + 1)),
        2 => context.texture_environment(target, names::COLOR, Values::Float(&values)),
        3 => {
            let scale = numbers.pick(&[names::RGB_SCALE, names::ALPHA_SCALE]);
            context.texture_environment(target, scale, Values::Float(&values[..1]));
        }
        4 => {
            let mode = numbers.pick(&[0x2100, 0x2101, 0x0BE2, 0x0104, 0x1E01, 0x8570, 7]);
            context.texture_environment(target, names::MODE, Values::Fixed(&[mode]));
        }
        5 => {
            let combiner = numbers.pick(&[0x1E01, 0x2100, 0x8574, 0x8575, 0x84E7, 0x86AE, 0x86AF]);
            let part = numbers.pick(&[names::COMBINE_RGB, names::COMBINE_ALPHA]);
            context.texture_environment(target, part, Values::Fixed(&[combiner]));
        }
        6 => {
            let source = numbers.pick(&[0x1702, 0x8576, 0x8577, 0x8578, 0x84C0, 0x84C1, 0]);
            let first = numbers.pick(&[names::SRC0_RGB, names::SRC0_ALPHA]);
            context.texture_environment(target, first + argument, Values::Fixed(&[source]));
        }
        7 => {
            let operand = 0x0300 + numbers.signed(5);
            let first = numbers.pick(&[names::OPERAND0_RGB, names::OPERAND0_ALPHA]);
            context.texture_environment(target, first + argument, Values::Fixed(&[operand]));
        }
        _ => context.set_enabled(capability::TEXTURE_2D, numbers.below(2) == 0),
    }
}

fn array_command(context: &mut Context, client: &mut Client, numbers: &mut Numbers) {
    let kind = numbers.pick(&[0x1400, 0x1401, 0x1402, 0x1406, 0x140C]);
    let [size, stride] = [numbers.signed(6), numbers.signed(20) - 1];
    let at = numbers.below(1 << 24);
    match numbers.below(6) {
        0 => context.vertex_pointer(client, size, kind, stride, at),
        1 => context.normal_pointer(client, kind, stride, at),
        2 => context.color_pointer(client, size, kind, stride, at),
        3 => context.point_size_pointer(client, kind, stride, at),
        4 => context.tex_coord_pointer(client, size, kind, stride, at),
        _ => context.set_client_state(client, client_state::TEXTURE_COORD_ARRAY, at % 2 == 0),
    }
}

/// Every state that commands make is accepted, and the same state is loaded.
#[test]
fn the_states_of_commands_are_possible() {
    for seed in 1..=6 {
        let mut original = machine();
        let numbers = &mut Numbers(seed);
        start(&mut original.sys);
        for step in 0..400 {
            command(&mut original.sys, numbers);
            let scalars = &original.sys.scalars;
            assert!(scalars.context.is_possible(), "{seed}, {step}");
            assert!(
                scalars.context.takes_client(&scalars.client),
                "{seed}, {step}"
            );
        }
        original.sys.settle();
        let wire = encoded(&original);
        let mut copy = machine();
        decode(&mut copy, &wire).unwrap();
        assert_same(&encoded(&copy), &wire);
        assert_eq!(copy.sys.framebuffer, original.sys.framebuffer);
        copy.sys.objects.assert_stored();
    }
}

#[test]
fn a_loaded_machine_continues_as_the_first() {
    let mut original = busy();
    let mut copy = machine();
    decode(&mut copy, &encoded(&original)).unwrap();
    for machine in [&mut original, &mut copy] {
        let numbers = &mut Numbers(3);
        for _ in 0..200 {
            command(&mut machine.sys, numbers);
        }
        machine.sys.settle();
    }
    assert_same(&encoded(&original), &encoded(&copy));
}

#[test]
fn a_slot_brings_the_state_back() {
    let mut machine = busy();
    let before = encoded(&machine);
    let mut slot = Slot::new(&machine, Scalars::initial());
    top_state::save(&mut machine, &mut slot).unwrap();
    let numbers = &mut Numbers(5);
    for _ in 0..100 {
        command(&mut machine.sys, numbers);
    }
    // Drawing that has not settled is lost with the rest.
    assert!(!machine.sys.settled);
    top_state::load(&mut machine, &mut slot).unwrap();
    assert_same(&encoded(&machine), &before);
    machine.sys.objects.assert_stored();
}

struct Bytes(Vec<u8>);

impl Put for Bytes {
    fn put(&mut self, data: &[u8]) {
        self.0.extend_from_slice(data);
    }
}

/// The scalars in the form of a file, whose layout is in `schemas/shared.lock`.
#[test]
fn the_scalars_have_a_file_form() {
    let scalars = busy().sys.scalars;
    let mut wire = Bytes(Vec::new());
    scalars.put_file(&mut wire);
    let mut restored = Scalars::initial();
    let mut rest = wire.0.as_slice();
    restored.get_file(&mut rest).unwrap();
    assert!(rest.is_empty());
    assert_eq!(restored, scalars);
    assert_eq!(top_state::file::layout::<Scalars>(), 0x5a36_611f_008c_b704);
}

/// Damage of any place is refused, or gives a machine that works and saves what it was given.
#[test]
fn damaged_states_never_panic() {
    let machine = busy();
    let wire = encoded(&machine);
    let mut copy = self::machine();
    let blocks = CONFIGURATION.capacity + machine.sys.objects.blocks()[1].len();
    let scalars = wire.len() - blocks;
    let mut refused = 0;
    let numbers = &mut Numbers(9);
    for round in 0..240 {
        let mut damaged = wire.clone();
        // The scalars, the memory, and the part of the table that is in use.
        let place = match round % 3 {
            0 => numbers.below(u32::try_from(scalars).unwrap()) as usize,
            1 => scalars + numbers.below(1 << 13) as usize,
            _ => scalars + CONFIGURATION.capacity + numbers.below(1 << 10) as usize,
        };
        damaged[place] ^= 1 << numbers.below(8);
        if decode(&mut copy, &damaged).is_err() {
            refused += 1;
            continue;
        }
        assert_same(&encoded(&copy), &damaged);
        for _ in 0..4 {
            command(&mut copy.sys, numbers);
        }
        copy.sys.settle();
        copy.sys.objects.assert_stored();
    }
    assert!((60..200).contains(&refused), "{refused}");
    assert_eq!(
        decode(&mut copy, &wire[..wire.len() - 1]),
        Err(StateError::Truncated)
    );
}

#[test]
fn impossible_scalars_are_refused() {
    let changes: &[fn(&mut Scalars)] = &[
        |s| s.context.misc.active_texture = 0,
        |s| s.context.misc.client_active_texture += 9,
        |s| s.context.misc.error = 1,
        |s| s.context.misc.unpack_alignment = 3,
        |s| s.context.misc.hints[4] = 0,
        |s| s.context.matrices.mode = 0,
        |s| s.context.matrices.modelview_top = 255,
        |s| s.context.matrices.projection_top = 255,
        |s| s.context.matrices.texture_top[1] = 255,
        |s| s.context.raster.viewport[2] = -1,
        |s| s.context.raster.viewport[3] = 1 << 20,
        |s| s.context.raster.depth_range[1] = 0x4000_0000,
        |s| s.context.raster.point_size = F_ZERO,
        |s| s.context.raster.line_width = F_MINUS_ONE,
        |s| s.context.raster.cull_face = 0,
        |s| s.context.lighting.shade_model = 0,
        |s| s.context.lighting.lights[7].spot_cutoff = 0x4348_0000,
        |s| s.context.lighting.material_shininess = F_MINUS_ONE,
        |s| {
            s.context.lighting.color_material = true;
            s.context.lighting.material_ambient = [7; 4];
        },
        |s| s.context.fog.mode = 0,
        |s| s.context.fragment.stencil_ref = 16,
        |s| s.context.fragment.blend_src = 0x0300,
        |s| s.context.fragment.logic_op = 0,
        |s| s.context.fragment.clear_stencil = -1,
        |s| s.context.units[1].env_mode = 0,
        |s| s.context.units[0].operand_alpha[2] = 0,
        |s| s.context.units[1].scale_rgb = F_ZERO,
        |s| s.context.multisample.coverage_value = 0x4000_0000,
        |s| s.client.vertex.size = 1,
        |s| s.client.normal.size = 4,
        |s| s.client.color.data_type = 0,
        |s| s.client.tex_coord[1].stride = 1 << 31,
        |s| s.client.point_size.size = 0,
        |s| s.egl.next_name = 0,
        |s| s.egl.next_name = s.egl.context.name,
        |s| s.egl.context.name = s.egl.surface.object.name,
        |s| s.egl.context.name = NONE,
        |s| s.egl.context_used = false,
        |s| s.egl.initialized = false,
        |s| (s.egl.current, s.egl.surface.object.doomed) = (false, true),
        |s| s.egl.swap_interval = 2,
        |s| s.egl.error = 0,
        |s| s.egl.surface.source[2] += 1,
        |s| (s.egl.surface.scaled, s.egl.surface.destination[2]) = (true, 641),
        |s| s.egl.posted_frames = u64::MAX,
        // The memory has another surface, or no object of this name.
        |s| (s.egl.surface.width, s.egl.surface.source[2]) = (7, 7),
        |s| {
            s.egl.current = false;
            s.egl.surface.object.name = NONE;
        },
        |s| s.context.units[1].binding = 999,
        |s| s.client.element_array_buffer = 999,
        |s| s.client.tex_coord[0].buffer = 999,
    ];
    let mut original = machine();
    start(&mut original.sys);
    original.sys.settle();
    let scalars = original.sys.scalars;
    let mut target = busy();
    let before = encoded(&target);
    for (index, change) in changes.iter().enumerate() {
        original.sys.scalars = scalars;
        change(&mut original.sys.scalars);
        assert_ne!(original.sys.scalars, scalars, "change {index}");
        let wire = encoded(&original);
        let refused = Err(StateError::InvalidScalar);
        assert_eq!(decode(&mut target, &wire), refused, "change {index}");
    }
    assert_same(&encoded(&target), &before);
}

#[test]
fn a_table_that_does_not_fit_is_refused() {
    let mut original = busy();
    let mut target = machine();
    let before = encoded(&target);
    // The surface is a valid one, but not that of EGL.
    let claimed = crate::framebuffer::claim(&mut original.sys.objects.heap, Some([6, 8]));
    assert!(claimed.is_ok());
    let wire = encoded(&original);
    assert_eq!(decode(&mut target, &wire), Err(StateError::InvalidScalar));
    let mut damaged = encoded(&busy());
    let table = damaged.len() - original.sys.objects.blocks()[1].len();
    damaged[table] = 255;
    assert!(decode(&mut target, &damaged).is_err());
    assert_same(&encoded(&target), &before);
    assert!(target.sys.is_table(target.sys.objects.blocks()[1].id()));
    assert!(!target.sys.is_table(target.sys.objects.blocks()[0].id()));
}

/// The state of OpenGL ES ends with the context, and its buffers with the surface.
#[test]
fn egl_starts_the_state_again() {
    let mut machine = busy();
    let gl = &mut machine.sys;
    let mut commands = gl.objects.edit_buffers();
    let Scalars {
        context, client, ..
    } = &mut gl.scalars;
    commands.bind(context, client, buffer::ARRAY_BUFFER, 3);
    context.get_error();
    let [context, surface] = [gl.egl().context.name, gl.egl().surface.object.name];
    // Both wait while they are current.
    gl.call_egl(|egl, _, objects| egl.destroy_context(DISPLAY, context, objects));
    gl.call_egl(|egl, _, objects| egl.destroy_surface(DISPLAY, surface, objects));
    assert_eq!(gl.client().array_buffer, 3);
    assert_eq!(gl.framebuffer().size(), [8, 6]);
    gl.call_egl(|egl, gl, objects| egl.make_current(DISPLAY, NONE, NONE, NONE, gl, objects));
    assert_eq!(*gl.context(), Context::initial());
    assert_eq!(*gl.client(), Client::initial());
    assert_eq!(gl.framebuffer().size(), [0, 0]);
    gl.settle();
    let wire = encoded(&machine);
    decode(&mut machine, &wire).unwrap();
    assert_same(&encoded(&machine), &wire);

    let gl = &mut machine.sys;
    let size = [SURFACE_WIDTH / 80, SURFACE_HEIGHT / 80];
    let surface = gl.call_egl(|egl, _, objects| {
        egl.create_window_surface(DISPLAY, CONFIG, Some(size), &[], objects)
    });
    assert_eq!(gl.framebuffer().size(), size);
    let [source, destination] = [[1, 1, 3, 2], [0, 0, 640, 480]];
    assert!(gl.call_egl(|egl, _, objects| {
        egl.scale_surface(DISPLAY, surface, source, destination, objects)
    }));
    assert_eq!(gl.framebuffer().size(), [4, 3]);
    assert_eq!(gl.context().misc.error, error::NO_ERROR);
    gl.settle();
    let wire = encoded(&machine);
    decode(&mut machine, &wire).unwrap();
    assert_same(&encoded(&machine), &wire);
}
