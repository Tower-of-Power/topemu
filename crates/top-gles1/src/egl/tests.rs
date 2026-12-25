// SPDX-License-Identifier: MPL-2.0
use alloc::vec::Vec;

use super::*;
use crate::heap::Kind;
use crate::objects::tests::objects;

const WINDOW: Option<[u32; 2]> = Some([SURFACE_WIDTH, SURFACE_HEIGHT]);
const FULL: [i32; 4] = [0, 0, 640, 480];

/// A machine with its OpenGL ES state.
#[derive(Clone, PartialEq, Debug)]
struct Machine {
    egl: State,
    gl: Context,
    objects: Objects,
}

impl Machine {
    fn new() -> Self {
        Self {
            egl: State::initial(),
            gl: Context::initial(),
            objects: objects(),
        }
    }

    fn initialized() -> Self {
        let mut machine = Self::new();
        assert_eq!(machine.egl.initialize(DISPLAY), Some(VERSION));
        machine
    }

    /// The surface and the context.
    fn create(&mut self) -> [u32; 2] {
        let made = [
            self.egl
                .create_window_surface(DISPLAY, CONFIG, WINDOW, &[], &mut self.objects),
            self.egl.create_context(DISPLAY, CONFIG, NONE, &[]),
        ];
        assert_eq!(self.egl.error, error::SUCCESS);
        assert!(!made.contains(&NONE));
        made
    }

    fn bind(&mut self, surface: u32, context: u32) -> bool {
        self.egl.make_current(
            DISPLAY,
            surface,
            surface,
            context,
            &mut self.gl,
            &mut self.objects,
        )
    }
}

/// The calls whose effect depends on what was called before.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Call {
    Initialize,
    Terminate,
    CreateSurface,
    CreateContext,
    DestroySurface,
    DestroyContext,
    Bind,
    Unbind,
    Swap,
    Interval,
    Scale,
}

const CALLS: [Call; 11] = [
    Call::Initialize,
    Call::Terminate,
    Call::CreateSurface,
    Call::CreateContext,
    Call::DestroySurface,
    Call::DestroyContext,
    Call::Bind,
    Call::Unbind,
    Call::Swap,
    Call::Interval,
    Call::Scale,
];

impl Call {
    /// Make the call, with the newest handles, and return the error.
    fn make(self, machine: &mut Machine, [surface, context]: &mut [u32; 2]) -> u32 {
        let Machine { egl, objects, .. } = machine;
        let worked = match self {
            Self::Initialize => egl.initialize(DISPLAY).is_some(),
            Self::Terminate => egl.terminate(DISPLAY, objects),
            Self::CreateSurface => {
                let made = egl.create_window_surface(DISPLAY, CONFIG, WINDOW, &[], objects);
                *surface = if made == NONE { *surface } else { made };
                made != NONE
            }
            Self::CreateContext => {
                let made = egl.create_context(DISPLAY, CONFIG, NONE, &[]);
                *context = if made == NONE { *context } else { made };
                made != NONE
            }
            Self::DestroySurface => egl.destroy_surface(DISPLAY, *surface, objects),
            Self::DestroyContext => egl.destroy_context(DISPLAY, *context, objects),
            Self::Bind => machine.bind(*surface, *context),
            Self::Unbind => machine.bind(NONE, NONE),
            Self::Swap => egl.swap_buffers(DISPLAY, *surface),
            Self::Interval => egl.swap_interval(DISPLAY, 0),
            Self::Scale => egl.scale_surface(DISPLAY, *surface, [0, 0, 320, 240], FULL, objects),
        };
        assert_eq!(worked, machine.egl.error == error::SUCCESS);
        machine.egl.error
    }
}

/// What the specification says about the state, written apart from the implementation: a
/// surface and a context, each absent, alive or destroyed while current.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Life {
    Absent,
    Alive,
    Doomed,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
struct Model {
    initialized: bool,
    current: bool,
    surface: Life,
    context: Life,
}

impl Model {
    fn end(self, life: Life) -> Life {
        match life {
            Life::Absent => Life::Absent,
            _ if self.current => Life::Doomed,
            _ => Life::Absent,
        }
    }

    /// The error of a call, and the state after it.
    fn step(self, call: Call) -> (u32, Self) {
        let mut next = self;
        if !self.initialized && ![Call::Initialize, Call::Terminate].contains(&call) {
            return (error::NOT_INITIALIZED, self);
        }
        let [no_surface, no_context] = [self.surface, self.context].map(|x| x == Life::Absent);
        let error = match call {
            Call::Initialize => {
                next.initialized = true;
                error::SUCCESS
            }
            Call::Terminate => {
                next.initialized = false;
                next.surface = self.end(self.surface);
                next.context = self.end(self.context);
                error::SUCCESS
            }
            Call::CreateSurface if !no_surface => error::BAD_ALLOC,
            Call::CreateSurface => {
                next.surface = Life::Alive;
                error::SUCCESS
            }
            Call::CreateContext if !no_context => error::BAD_ALLOC,
            Call::CreateContext => {
                next.context = Life::Alive;
                error::SUCCESS
            }
            Call::Unbind => {
                next.current = false;
                for life in [&mut next.surface, &mut next.context] {
                    if *life == Life::Doomed {
                        *life = Life::Absent;
                    }
                }
                error::SUCCESS
            }
            Call::DestroyContext | Call::Bind if no_context => error::BAD_CONTEXT,
            Call::Interval if !self.current => error::BAD_CONTEXT,
            Call::DestroyContext => {
                next.context = self.end(self.context);
                error::SUCCESS
            }
            Call::DestroySurface | Call::Bind | Call::Swap | Call::Scale if no_surface => {
                error::BAD_SURFACE
            }
            Call::DestroySurface => {
                next.surface = self.end(self.surface);
                error::SUCCESS
            }
            Call::Bind => {
                next.current = true;
                error::SUCCESS
            }
            Call::Swap if !self.current => error::BAD_SURFACE,
            Call::Scale if self.current => error::BAD_ACCESS,
            Call::Swap | Call::Scale | Call::Interval => error::SUCCESS,
        };
        (error, next)
    }
}

fn life(object: Object) -> Life {
    match object {
        Object { name: NONE, .. } => Life::Absent,
        Object { doomed: true, .. } => Life::Doomed,
        _ => Life::Alive,
    }
}

/// Every call in every state that any order of calls can reach.
#[test]
fn every_order_of_calls() {
    let start = Model {
        initialized: false,
        current: false,
        surface: Life::Absent,
        context: Life::Absent,
    };
    // The handles start as ones that were never given out.
    let mut reached = alloc::vec![(start, Machine::new(), [90, 91])];
    let mut errors = Vec::new();
    let mut next = 0;
    while let Some((model, machine, handles)) = reached.get(next).cloned() {
        next += 1;
        for call in CALLS {
            let (want, after) = model.step(call);
            let (mut machine_after, mut handles_after) = (machine.clone(), handles);
            let got = call.make(&mut machine_after, &mut handles_after);
            assert_eq!(got, want, "{call:?} in {model:?}");
            let egl = &machine_after.egl;
            let state = Model {
                initialized: egl.initialized,
                current: egl.current,
                surface: life(egl.surface.object),
                context: life(egl.context),
            };
            assert_eq!(state, after, "{call:?} in {model:?}");
            let surface = machine_after.objects.heap.table().find(Kind::Surface);
            assert_eq!(surface.is_some(), after.surface != Life::Absent);
            if got != error::SUCCESS {
                // A call that fails changes nothing but the error.
                let mut same = machine.clone();
                same.egl.error = got;
                assert_eq!(machine_after, same, "{call:?} in {model:?}");
                errors.push(got);
            }
            if reached.iter().all(|(known, ..)| *known != after) {
                reached.push((after, machine_after, handles_after));
            }
        }
    }
    // Without a binding each object is absent or alive; with one, alive or doomed. A display
    // that is not initialised has nothing, or doomed objects that are current.
    assert_eq!(reached.len(), 4 + 4 + 2);
    errors.sort_unstable();
    errors.dedup();
    let all = [
        error::NOT_INITIALIZED,
        error::BAD_ACCESS,
        error::BAD_ALLOC,
        error::BAD_CONTEXT,
        error::BAD_SURFACE,
    ];
    assert_eq!(errors, all);
}

#[test]
fn a_wrong_display_is_the_first_error() {
    let mut machine = Machine::initialized();
    let [surface, context] = machine.create();
    let Machine { egl, gl, objects } = &mut machine;
    let wrong = 7;
    let mut value = 5;
    let mut results = Vec::new();
    let mut check = |egl: &mut State, failed: bool| {
        results.push(failed);
        assert_eq!(egl.get_error(), error::BAD_DISPLAY);
    };
    let failed = egl.initialize(wrong).is_none();
    check(egl, failed);
    let failed = !egl.terminate(wrong, objects);
    check(egl, failed);
    let failed = egl.get_configs(wrong).is_none();
    check(egl, failed);
    let failed = egl.choose_config(wrong, &[[0, 0]]).is_none();
    check(egl, failed);
    let failed = egl.config_attribute(wrong, 9, 0).is_none();
    check(egl, failed);
    let failed = egl.create_window_surface(wrong, 9, None, &[1], objects) == NONE;
    check(egl, failed);
    let failed = egl.create_offscreen_surface(wrong, 9) == NONE;
    check(egl, failed);
    let failed = !egl.destroy_surface(wrong, surface, objects);
    check(egl, failed);
    let failed = !egl.query_surface(wrong, surface, attribute::WIDTH, &mut value);
    check(egl, failed);
    let failed = !egl.surface_attribute(wrong, surface, attribute::MIPMAP_LEVEL);
    check(egl, failed);
    let failed = !egl.scale_surface(wrong, surface, FULL, FULL, objects);
    check(egl, failed);
    let failed = egl.create_context(wrong, 9, 9, &[1]) == NONE;
    check(egl, failed);
    let failed = !egl.destroy_context(wrong, context, objects);
    check(egl, failed);
    let failed = egl.query_context(wrong, context, 0).is_none();
    check(egl, failed);
    let failed = !egl.make_current(wrong, surface, surface, context, gl, objects);
    check(egl, failed);
    let failed = !egl.swap_buffers(wrong, surface);
    check(egl, failed);
    let failed = !egl.copy_buffers(wrong, surface);
    check(egl, failed);
    let failed = !egl.swap_interval(wrong, 1);
    check(egl, failed);
    assert!(results.iter().all(|&failed| failed));
    assert_eq!(value, 5);
}

#[test]
fn the_error_belongs_to_the_last_call() {
    let mut egl = State::initial();
    assert_eq!(egl.get_error(), error::SUCCESS);
    assert_eq!(egl.get_configs(DISPLAY), None);
    assert_eq!(egl.get_display(), DISPLAY);
    assert_eq!(egl.get_error(), error::SUCCESS);
    assert_eq!(egl.get_configs(DISPLAY), None);
    assert_eq!(egl.get_error(), error::NOT_INITIALIZED);
    assert_eq!(egl.get_error(), error::SUCCESS);
}

#[test]
fn choosing_a_configuration() {
    use attribute as a;
    let mut egl = Machine::initialized().egl;
    assert_eq!(egl.get_configs(DISPLAY), Some(1));
    let typical = [
        [a::RED_SIZE, 5],
        [a::GREEN_SIZE, 6],
        [a::BLUE_SIZE, 5],
        [a::DEPTH_SIZE, 16],
        [a::STENCIL_SIZE, 0],
        [a::SURFACE_TYPE, a::WINDOW_BIT],
    ];
    let cases: &[(&[[u32; 2]], u32)] = &[
        (&[], 1),
        (&typical, 1),
        (&[[a::BUFFER_SIZE, 16]], 1),
        (&[[a::BUFFER_SIZE, 17]], 0),
        (&[[a::ALPHA_SIZE, 1]], 0),
        (&[[a::ALPHA_SIZE, a::DONT_CARE]], 1),
        (&[[a::STENCIL_SIZE, 5]], 0),
        // A pixel buffer as well as a window.
        (&[[a::SURFACE_TYPE, 5]], 0),
        (&[[a::SAMPLES, 4]], 0),
        (&[[a::CONFIG_CAVEAT, a::NONE]], 1),
        (&[[a::CONFIG_CAVEAT, a::SLOW_CONFIG]], 0),
        (&[[a::TRANSPARENT_TYPE, a::TRANSPARENT_RGB]], 0),
        (&[[a::NATIVE_RENDERABLE, 1]], 0),
        (&[[a::LEVEL, 0]], 1),
        (&[[a::LEVEL, 1]], 0),
        // Always ignored.
        (&[[a::MAX_PBUFFER_WIDTH, 512], [a::NATIVE_VISUAL_ID, 3]], 1),
        // The identifier overrides the others.
        (&[[a::RED_SIZE, 8], [a::CONFIG_ID, CONFIG]], 1),
        (&[[a::RED_SIZE, 8], [a::CONFIG_ID, a::DONT_CARE]], 0),
        (&[[a::CONFIG_ID, 2]], 0),
    ];
    for &(wanted, count) in cases {
        assert_eq!(
            egl.choose_config(DISPLAY, wanted),
            Some(count),
            "{wanted:x?}"
        );
        assert_eq!(egl.get_error(), error::SUCCESS);
    }
    for wanted in [
        [a::NONE, 0],
        [a::WIDTH, 640],
        [a::LEVEL, a::DONT_CARE],
        [a::RED_SIZE, 0x8000_0000],
        [a::CONFIG_CAVEAT, 1],
        [a::NATIVE_RENDERABLE, 2],
    ] {
        assert_eq!(egl.choose_config(DISPLAY, &[wanted]), None, "{wanted:x?}");
        assert_eq!(egl.get_error(), error::BAD_ATTRIBUTE);
    }
}

#[test]
fn configuration_attributes() {
    let mut egl = Machine::initialized().egl;
    for (name, value) in [
        (attribute::BUFFER_SIZE, 16),
        (attribute::GREEN_SIZE, 6),
        (attribute::ALPHA_SIZE, 0),
        (attribute::DEPTH_SIZE, 16),
        (attribute::STENCIL_SIZE, 4),
        (attribute::CONFIG_ID, CONFIG),
        (attribute::CONFIG_CAVEAT, attribute::NONE),
        (attribute::SURFACE_TYPE, attribute::WINDOW_BIT),
    ] {
        assert_eq!(egl.config_attribute(DISPLAY, CONFIG, name), Some(value));
    }
    assert_eq!(egl.config_attribute(DISPLAY, CONFIG, 0x3030), None);
    assert_eq!(egl.get_error(), error::BAD_ATTRIBUTE);
    assert_eq!(egl.config_attribute(DISPLAY, 2, 0x3030), None);
    assert_eq!(egl.get_error(), error::BAD_CONFIG);
}

#[test]
fn creation_with_wrong_arguments() {
    let mut machine = Machine::initialized();
    let egl = &mut machine.egl;
    let cases: [(u32, _, &[u32], u32); 3] = [
        (0, WINDOW, &[], error::BAD_CONFIG),
        (CONFIG, None, &[], error::BAD_NATIVE_WINDOW),
        (CONFIG, WINDOW, &[attribute::WIDTH], error::BAD_ATTRIBUTE),
    ];
    for (config, window, attributes, want) in cases {
        let made =
            egl.create_window_surface(DISPLAY, config, window, attributes, &mut machine.objects);
        assert_eq!((made, egl.get_error()), (NONE, want));
    }
    let cases: [(u32, u32, &[u32], u32); 3] = [
        (0, NONE, &[], error::BAD_CONFIG),
        (CONFIG, 5, &[], error::BAD_CONTEXT),
        (CONFIG, NONE, &[attribute::WIDTH], error::BAD_ATTRIBUTE),
    ];
    for (config, share, attributes, want) in cases {
        let made = egl.create_context(DISPLAY, config, share, attributes);
        assert_eq!((made, egl.get_error()), (NONE, want));
    }
    for (config, want) in [(0, error::BAD_CONFIG), (CONFIG, error::BAD_MATCH)] {
        assert_eq!(egl.create_offscreen_surface(DISPLAY, config), NONE);
        assert_eq!(egl.get_error(), want);
    }
    // A second context, shared or not.
    let [_, context] = machine.create();
    let egl = &mut machine.egl;
    for share in [NONE, context] {
        assert_eq!(egl.create_context(DISPLAY, CONFIG, share, &[]), NONE);
        assert_eq!(egl.get_error(), error::BAD_ALLOC);
    }
}

#[test]
fn old_handles_stay_invalid() {
    let mut machine = Machine::initialized();
    let old = machine.create();
    assert!(machine.egl.terminate(DISPLAY, &mut machine.objects));
    assert!(machine.egl.initialize(DISPLAY).is_some());
    let new = machine.create();
    assert!(old.iter().all(|name| !new.contains(name)));
    assert!(
        !machine
            .egl
            .destroy_surface(DISPLAY, old[0], &mut machine.objects)
    );
    assert_eq!(machine.egl.get_error(), error::BAD_SURFACE);
    assert!(
        !machine
            .egl
            .destroy_context(DISPLAY, old[1], &mut machine.objects)
    );
    assert_eq!(machine.egl.get_error(), error::BAD_CONTEXT);
    // One kind of handle is not the other.
    assert!(!machine.bind(new[1], new[0]));
    assert_eq!(machine.egl.get_error(), error::BAD_CONTEXT);
}

#[test]
fn binding_needs_all_or_nothing() {
    let mut machine = Machine::initialized();
    let [surface, context] = machine.create();
    let Machine { egl, gl, objects } = &mut machine;
    for [draw, read, ctx] in [
        [surface, surface, NONE],
        [NONE, NONE, context],
        [surface, NONE, context],
        [NONE, surface, context],
    ] {
        assert!(!egl.make_current(DISPLAY, draw, read, ctx, gl, objects));
        assert_eq!(egl.get_error(), error::BAD_MATCH);
    }
    assert!(!egl.make_current(DISPLAY, surface, 99, context, gl, objects));
    assert_eq!(egl.get_error(), error::BAD_SURFACE);
}

#[test]
fn what_is_current() {
    let mut machine = Machine::initialized();
    let [surface, context] = machine.create();
    let ask = |egl: &mut State| {
        let all = [
            egl.get_current_display(),
            egl.get_current_surface(which::DRAW),
            egl.get_current_surface(which::READ),
            egl.get_current_context(),
        ];
        assert_eq!(egl.get_error(), error::SUCCESS);
        all
    };
    assert_eq!(ask(&mut machine.egl), [NONE; 4]);
    assert!(machine.bind(surface, context));
    let bound = [DISPLAY, surface, surface, context];
    assert_eq!(ask(&mut machine.egl), bound);
    // Destroyed objects stay until they are released.
    assert!(
        machine
            .egl
            .destroy_context(DISPLAY, context, &mut machine.objects)
    );
    assert!(
        machine
            .egl
            .destroy_surface(DISPLAY, surface, &mut machine.objects)
    );
    assert_eq!(ask(&mut machine.egl), bound);
    assert!(machine.egl.swap_buffers(DISPLAY, surface));
    assert!(machine.bind(NONE, NONE));
    assert_eq!(ask(&mut machine.egl), [NONE; 4]);
    assert_eq!(machine.egl.get_current_surface(0), NONE);
    assert_eq!(machine.egl.get_error(), error::BAD_PARAMETER);
}

/// The viewport and the scissor take the size of the surface, but only the first time.
#[test]
fn first_binding_sets_the_viewport() {
    let mut machine = Machine::initialized();
    let [surface, context] = machine.create();
    let source = [0, 0, 400, 240];
    assert!(
        machine
            .egl
            .scale_surface(DISPLAY, surface, source, FULL, &mut machine.objects)
    );
    assert!(machine.bind(surface, context));
    assert_eq!(machine.gl.raster.viewport, source);
    assert_eq!(machine.gl.fragment.scissor, source);
    machine.gl.viewport(1, 2, 3, 4);
    assert!(machine.bind(NONE, NONE));
    assert!(machine.bind(surface, context));
    assert_eq!(machine.gl.raster.viewport, [1, 2, 3, 4]);
    // A new context starts again.
    assert!(
        machine
            .egl
            .destroy_context(DISPLAY, context, &mut machine.objects)
    );
    assert!(machine.bind(NONE, NONE));
    let context = machine.egl.create_context(DISPLAY, CONFIG, NONE, &[]);
    assert!(machine.bind(surface, context));
    assert_eq!(machine.gl.raster.viewport, source);
}

#[test]
fn surface_and_context_attributes() {
    let mut machine = Machine::initialized();
    let [surface, context] = machine.create();
    let egl = &mut machine.egl;
    for (name, want) in [
        (attribute::WIDTH, 640),
        (attribute::HEIGHT, 480),
        (attribute::CONFIG_ID, CONFIG),
        (attribute::LARGEST_PBUFFER, 1234),
        (attribute::MIPMAP_LEVEL, 1234),
    ] {
        let mut value = 1234;
        assert!(egl.query_surface(DISPLAY, surface, name, &mut value));
        assert_eq!(value, want);
    }
    let mut value = 1234;
    assert!(!egl.query_surface(DISPLAY, surface, attribute::RED_SIZE, &mut value));
    assert_eq!((value, egl.get_error()), (1234, error::BAD_ATTRIBUTE));
    assert!(!egl.query_surface(DISPLAY, context, attribute::WIDTH, &mut value));
    assert_eq!((value, egl.get_error()), (1234, error::BAD_SURFACE));

    assert!(egl.surface_attribute(DISPLAY, surface, attribute::MIPMAP_LEVEL));
    assert!(!egl.surface_attribute(DISPLAY, surface, attribute::WIDTH));
    assert_eq!(egl.get_error(), error::BAD_ATTRIBUTE);

    let id = attribute::CONFIG_ID;
    assert_eq!(egl.query_context(DISPLAY, context, id), Some(CONFIG));
    assert_eq!(egl.query_context(DISPLAY, context, attribute::WIDTH), None);
    assert_eq!(egl.get_error(), error::BAD_ATTRIBUTE);
    assert_eq!(egl.query_context(DISPLAY, surface, id), None);
    assert_eq!(egl.get_error(), error::BAD_CONTEXT);
}

#[test]
fn scale_rectangles() {
    let mut machine = Machine::initialized();
    let [surface, _] = machine.create();
    let Machine { egl, objects, .. } = &mut machine;
    let destination = [80, 60, 480, 360];
    assert!(egl.scale_surface(DISPLAY, surface, [8, 16, 320, 240], destination, objects));
    let scaled = egl.surface;
    assert_eq!((scaled.width, scaled.height), (328, 256));
    assert_eq!(scaled.source, [8, 16, 320, 240]);
    assert_eq!(scaled.destination, destination);
    assert!(scaled.scaled);
    for wrong in [
        [0, 0, 0, 480],
        [0, 0, 640, -1],
        [-1, 0, 640, 480],
        [1, 0, 640, 480],
        [0, 1, 640, 480],
        [i32::MAX, 0, i32::MAX, 480],
    ] {
        assert!(!egl.scale_surface(DISPLAY, surface, wrong, FULL, objects));
        assert_eq!(egl.get_error(), error::BAD_PARAMETER);
        assert!(!egl.scale_surface(DISPLAY, surface, FULL, wrong, objects));
        assert_eq!(egl.get_error(), error::BAD_PARAMETER);
    }
    assert_eq!(egl.surface, scaled);
    // A new surface has no scale.
    assert!(egl.destroy_surface(DISPLAY, surface, objects));
    egl.create_window_surface(DISPLAY, CONFIG, WINDOW, &[], objects);
    assert!(!egl.surface.scaled);
    assert_eq!(egl.surface.source, FULL);
}

#[test]
fn posting_and_waiting() {
    let mut machine = Machine::initialized();
    let [surface, context] = machine.create();
    assert!(!machine.egl.copy_buffers(DISPLAY, surface));
    assert_eq!(machine.egl.get_error(), error::BAD_SURFACE);
    assert!(machine.bind(surface, context));
    let egl = &mut machine.egl;
    assert!(egl.swap_buffers(DISPLAY, surface));
    assert!(egl.swap_buffers(DISPLAY, surface));
    assert!(!egl.swap_buffers(DISPLAY, context));
    assert_eq!(egl.posted_frames, 2);
    assert!(!egl.copy_buffers(DISPLAY, surface));
    assert_eq!(egl.get_error(), error::BAD_NATIVE_PIXMAP);
    for (interval, want) in [(0, 0), (1, 1), (-5, 0), (9, 1)] {
        assert!(egl.swap_interval(DISPLAY, interval));
        assert_eq!(egl.swap_interval, want);
    }
    assert!(egl.wait_gl());
    assert!(egl.wait_native(CORE_NATIVE_ENGINE));
    assert!(!egl.wait_native(0));
    assert_eq!(egl.get_error(), error::BAD_PARAMETER);
}

#[test]
fn a_surface_takes_memory() {
    use crate::buffer::Buffers;
    use crate::client::Client;
    use crate::consts::{buffer, error as gl_error};
    let mut machine = Machine::initialized();
    let [surface, context] = machine.create();
    let mut client = Client::initial();
    // Everything that the smallest surface leaves.
    let small = [0, 0, 16, 16];
    let whole = i32::try_from(crate::objects::tests::CAPACITY).unwrap();
    let Machine { egl, gl, objects } = &mut machine;
    assert!(egl.scale_surface(DISPLAY, surface, small, FULL, objects));
    let target = buffer::ARRAY_BUFFER;
    objects.edit_buffers().bind(gl, &mut client, target, 1);
    let mut fill = |objects: &mut Objects, size: i32| {
        let mut commands = objects.edit_buffers();
        commands.data(gl, &mut client, target, size, None, buffer::STATIC_DRAW);
        gl.get_error()
    };
    assert_eq!(fill(objects, whole - 5 * 256 + 1), gl_error::OUT_OF_MEMORY);
    assert_eq!(fill(objects, whole - 5 * 256), 0);
    // There is no room for more, and the surface stays as it is.
    let before = egl.surface;
    assert!(!egl.scale_surface(DISPLAY, surface, [0, 0, 17, 16], FULL, objects));
    assert_eq!(egl.get_error(), error::BAD_ALLOC);
    assert_eq!(egl.surface, before);
    assert!(egl.destroy_surface(DISPLAY, surface, objects));
    let window = WINDOW;
    let made = egl.create_window_surface(DISPLAY, CONFIG, window, &[], objects);
    assert_eq!((made, egl.get_error()), (NONE, error::BAD_ALLOC));
    // The objects end with their context.
    assert!(egl.destroy_context(DISPLAY, context, objects));
    assert_eq!(*objects.buffers(), Buffers::default());
    let made = egl.create_window_surface(DISPLAY, CONFIG, window, &[], objects);
    assert_ne!(made, NONE);
}
