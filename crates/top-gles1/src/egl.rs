// SPDX-License-Identifier: MPL-2.0
//! EGL as this machine offers it: display, configuration, surface, context and post (EGL 1.1
//! specification, chapter 3; developer guide §3.1.5, §7.4.2, §8.3).
//!
//! [`State`] has one method per EGL function. Each stores the error that `eglGetError`
//! returns, and one that fails changes nothing else. The specification does not say which
//! error wins when a call has several; here it is the first of display, configuration, objects,
//! attributes and resources.
//!
//! The caller owns what is not EGL state: the OpenGL ES state, which starts again when a
//! context is created, and the [`crate::framebuffer::Framebuffer`], which is replaced when a
//! surface is created or gets another size. The memory of both is in [`Objects`]: these calls
//! take it for a surface and give it back when an object ends.
//!
//! # Numbered rules
//!
//! 1. One display and one configuration: 5:6:5 colour, 16-bit depth, 4-bit stencil. The
//!    console's depth and stencil buffers were optional; a program that asks for none gets
//!    them all the same, as the "at least" rule of the selection allows.
//! 2. One context at a time, as the developer guide says. Creating another is `BAD_ALLOC`,
//!    the specification's error for a lack of resources; the guide names none.
//! 3. The configuration offers window surfaces only. The guide lists rendering to a texture as
//!    absent, and pbuffers and pixmaps are not mentioned.
//! 4. There is one native window, the display, so there is one surface. Creating another is
//!    `BAD_ALLOC`, which §3.5.1 asks for when a window already has a surface. So is a surface,
//!    or a new size for one, that the memory of the driver has no room for.
//! 5. An object that is destroyed while it is current stays valid until the first
//!    `eglMakeCurrent` that does not bind it again.
//! 6. The swap interval is kept, from 0 to 1, and has no effect yet (U-5430).
//! 7. Posting leaves the buffers as they are; the specification leaves the colour buffer
//!    undefined.
//! 8. The scale extension applies only to a surface that is not current; on a current one it is
//!    `BAD_ACCESS`. The surface takes the size that its source rectangle reaches. Rectangles
//!    that are empty or reach beyond the display are `BAD_PARAMETER`. The guide names no
//!    error.
//! 9. No power event loses the context. `eglInitialize` and `eglTerminate` switched the
//!    graphics core on and off, which nothing here can observe.
//!
//! `eglQueryString` is not here: what the console answered is not documented.

use top_state::Pod;

use crate::framebuffer;
use crate::limits::{COLOR_BITS, DEPTH_BITS, STENCIL_BITS, SURFACE_HEIGHT, SURFACE_WIDTH};
use crate::objects::Objects;
use crate::state::Context;

/// The handle of no display, surface or context.
pub const NONE: u32 = 0;
/// The only display.
pub const DISPLAY: u32 = 1;
/// The only configuration, which is also its `CONFIG_ID`.
pub const CONFIG: u32 = 1;
/// The version `eglInitialize` reports: that of the specification followed here.
pub const VERSION: [u32; 2] = [1, 1];

/// Error codes (`eglGetError`), values of the public Khronos `egl.h`.
pub mod error {
    pub const SUCCESS: u32 = 0x3000;
    pub const NOT_INITIALIZED: u32 = 0x3001;
    pub const BAD_ACCESS: u32 = 0x3002;
    pub const BAD_ALLOC: u32 = 0x3003;
    pub const BAD_ATTRIBUTE: u32 = 0x3004;
    pub const BAD_CONFIG: u32 = 0x3005;
    pub const BAD_CONTEXT: u32 = 0x3006;
    pub const BAD_CURRENT_SURFACE: u32 = 0x3007;
    pub const BAD_DISPLAY: u32 = 0x3008;
    pub const BAD_MATCH: u32 = 0x3009;
    pub const BAD_NATIVE_PIXMAP: u32 = 0x300A;
    pub const BAD_NATIVE_WINDOW: u32 = 0x300B;
    pub const BAD_PARAMETER: u32 = 0x300C;
    pub const BAD_SURFACE: u32 = 0x300D;
    /// A power event lost the context (EGL 1.1).
    pub const CONTEXT_LOST: u32 = 0x300E;
}

/// Attribute names and values of the public Khronos `egl.h`.
pub mod attribute {
    pub const BUFFER_SIZE: u32 = 0x3020;
    pub const ALPHA_SIZE: u32 = 0x3021;
    pub const BLUE_SIZE: u32 = 0x3022;
    pub const GREEN_SIZE: u32 = 0x3023;
    pub const RED_SIZE: u32 = 0x3024;
    pub const DEPTH_SIZE: u32 = 0x3025;
    pub const STENCIL_SIZE: u32 = 0x3026;
    pub const CONFIG_CAVEAT: u32 = 0x3027;
    pub const CONFIG_ID: u32 = 0x3028;
    pub const LEVEL: u32 = 0x3029;
    pub const MAX_PBUFFER_HEIGHT: u32 = 0x302A;
    pub const MAX_PBUFFER_PIXELS: u32 = 0x302B;
    pub const MAX_PBUFFER_WIDTH: u32 = 0x302C;
    pub const NATIVE_RENDERABLE: u32 = 0x302D;
    pub const NATIVE_VISUAL_ID: u32 = 0x302E;
    pub const NATIVE_VISUAL_TYPE: u32 = 0x302F;
    pub const SAMPLES: u32 = 0x3031;
    pub const SAMPLE_BUFFERS: u32 = 0x3032;
    pub const SURFACE_TYPE: u32 = 0x3033;
    pub const TRANSPARENT_TYPE: u32 = 0x3034;
    pub const TRANSPARENT_BLUE_VALUE: u32 = 0x3035;
    pub const TRANSPARENT_GREEN_VALUE: u32 = 0x3036;
    pub const TRANSPARENT_RED_VALUE: u32 = 0x3037;
    /// Terminator of an attribute list, and the value for "no caveat" and "not transparent".
    pub const NONE: u32 = 0x3038;
    pub const BIND_TO_TEXTURE_RGB: u32 = 0x3039;
    pub const BIND_TO_TEXTURE_RGBA: u32 = 0x303A;
    pub const MIN_SWAP_INTERVAL: u32 = 0x303B;
    pub const MAX_SWAP_INTERVAL: u32 = 0x303C;
    /// Values of `CONFIG_CAVEAT`.
    pub const SLOW_CONFIG: u32 = 0x3050;
    pub const NON_CONFORMANT_CONFIG: u32 = 0x3051;
    /// Value of `TRANSPARENT_TYPE`.
    pub const TRANSPARENT_RGB: u32 = 0x3052;
    /// Attributes of a surface.
    pub const HEIGHT: u32 = 0x3056;
    pub const WIDTH: u32 = 0x3057;
    pub const LARGEST_PBUFFER: u32 = 0x3058;
    pub const TEXTURE_FORMAT: u32 = 0x3080;
    pub const TEXTURE_TARGET: u32 = 0x3081;
    pub const MIPMAP_TEXTURE: u32 = 0x3082;
    pub const MIPMAP_LEVEL: u32 = 0x3083;
    /// Bit of `SURFACE_TYPE`.
    pub const WINDOW_BIT: u32 = 4;
    /// -1: the attribute is not checked.
    pub const DONT_CARE: u32 = u32::MAX;
}

/// The surfaces that `eglGetCurrentSurface` names.
pub mod which {
    pub const DRAW: u32 = 0x3059;
    pub const READ: u32 = 0x305A;
}

/// The marking engine that `eglWaitNative` knows.
pub const CORE_NATIVE_ENGINE: u32 = 0x305B;

/// How `eglChooseConfig` compares an attribute (table 3.3).
enum Criterion {
    AtLeast,
    Exact,
    /// Exact, and the value must be one of these.
    OneOf(&'static [u32]),
    Mask,
    Ignored,
}

/// The value of an attribute of the configuration and how it is selected by, or `None` when
/// there is no such attribute.
fn configured(name: u32) -> Option<(u32, Criterion)> {
    use Criterion::{AtLeast, Exact, Ignored, Mask, OneOf};
    use attribute as a;
    const BOOLEAN: &[u32] = &[0, 1];
    let [red, green, blue, alpha] = COLOR_BITS.map(u32::from);
    Some(match name {
        a::BUFFER_SIZE => (red + green + blue + alpha, AtLeast),
        a::RED_SIZE => (red, AtLeast),
        a::GREEN_SIZE => (green, AtLeast),
        a::BLUE_SIZE => (blue, AtLeast),
        a::ALPHA_SIZE => (alpha, AtLeast),
        a::DEPTH_SIZE => (DEPTH_BITS.into(), AtLeast),
        a::STENCIL_SIZE => (STENCIL_BITS.into(), AtLeast),
        a::SAMPLES | a::SAMPLE_BUFFERS => (0, AtLeast),
        a::CONFIG_CAVEAT => (
            a::NONE,
            OneOf(&[a::NONE, a::SLOW_CONFIG, a::NON_CONFORMANT_CONFIG]),
        ),
        a::CONFIG_ID => (CONFIG, Exact),
        a::LEVEL | a::MIN_SWAP_INTERVAL => (0, Exact),
        a::MAX_SWAP_INTERVAL => (1, Exact),
        a::SURFACE_TYPE => (a::WINDOW_BIT, Mask),
        a::TRANSPARENT_TYPE => (a::NONE, OneOf(&[a::NONE, a::TRANSPARENT_RGB])),
        a::NATIVE_RENDERABLE | a::BIND_TO_TEXTURE_RGB | a::BIND_TO_TEXTURE_RGBA => {
            (0, OneOf(BOOLEAN))
        }
        // There are no native visuals and no transparent colour.
        a::NATIVE_VISUAL_TYPE => (a::NONE, Ignored),
        a::NATIVE_VISUAL_ID
        | a::MAX_PBUFFER_WIDTH
        | a::MAX_PBUFFER_HEIGHT
        | a::MAX_PBUFFER_PIXELS
        | a::TRANSPARENT_RED_VALUE
        | a::TRANSPARENT_GREEN_VALUE
        | a::TRANSPARENT_BLUE_VALUE => (0, Ignored),
        _ => return None,
    })
}

/// Whether the configuration has this value of an attribute, as `eglChooseConfig` asks.
fn matches(name: u32, wanted: u32) -> Result<bool, u32> {
    let (value, criterion) = configured(name).ok_or(error::BAD_ATTRIBUTE)?;
    if wanted == attribute::DONT_CARE {
        // Allowed for all attributes but one.
        return if name == attribute::LEVEL {
            Err(error::BAD_ATTRIBUTE)
        } else {
            Ok(true)
        };
    }
    match criterion {
        // A size below zero is out of range.
        Criterion::AtLeast if i32::try_from(wanted).is_err() => Err(error::BAD_ATTRIBUTE),
        Criterion::AtLeast => Ok(value >= wanted),
        Criterion::OneOf(all) if !all.contains(&wanted) => Err(error::BAD_ATTRIBUTE),
        Criterion::Exact | Criterion::OneOf(_) => Ok(value == wanted),
        Criterion::Mask => Ok(value & wanted == wanted),
        Criterion::Ignored => Ok(true),
    }
}

/// The life of a surface or context.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Pod)]
pub struct Object {
    /// The handle, or [`NONE`] when there is no object.
    #[id(1)]
    pub name: u32,
    /// Destroyed, but still current.
    #[id(2)]
    pub doomed: bool,
}

impl Object {
    const NOTHING: Self = Self {
        name: NONE,
        doomed: false,
    };

    fn is(self, name: u32) -> bool {
        name != NONE && self.name == name
    }

    fn destroy(&mut self, current: bool) {
        if current && self.name != NONE {
            self.doomed = true;
        } else {
            *self = Self::NOTHING;
        }
    }

    /// Finish a destruction that waited for the object to be no longer current.
    fn release(&mut self) {
        if self.doomed {
            *self = Self::NOTHING;
        }
    }
}

/// The window surface.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Pod)]
pub struct Surface {
    #[id(1)]
    pub object: Object,
    #[id(2)]
    pub width: u32,
    #[id(3)]
    pub height: u32,
    /// Whether scale rectangles were set.
    #[id(4)]
    pub scaled: bool,
    /// Source rectangle x, y, width, height in surface pixels.
    #[id(5)]
    pub source: [i32; 4],
    /// Destination rectangle x, y, width, height in display pixels.
    #[id(6)]
    pub destination: [i32; 4],
}

impl Surface {
    /// No surface yet; the rectangles hold the full display.
    #[must_use]
    pub const fn initial() -> Self {
        Self {
            object: Object::NOTHING,
            width: SURFACE_WIDTH,
            height: SURFACE_HEIGHT,
            scaled: false,
            source: [0, 0, SURFACE_WIDTH as i32, SURFACE_HEIGHT as i32],
            destination: [0, 0, SURFACE_WIDTH as i32, SURFACE_HEIGHT as i32],
        }
    }
}

/// EGL state of the machine.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Pod)]
pub struct State {
    /// Between `eglInitialize` and `eglTerminate`.
    #[id(1)]
    pub initialized: bool,
    #[id(2)]
    pub context: Object,
    /// The context has been current at least once.
    #[id(3)]
    pub context_used: bool,
    /// The context is current on the surface.
    #[id(4)]
    pub current: bool,
    #[id(5)]
    pub surface: Surface,
    /// The handle the next object gets. No handle is used twice, so old ones stay invalid.
    #[id(6)]
    pub next_name: u32,
    #[id(7)]
    pub swap_interval: u32,
    /// Outcome of the most recent EGL call, success included (EGL 1.1 §3.1). Unlike the
    /// error of OpenGL ES it is not sticky: the next call replaces it.
    #[id(8)]
    pub error: u32,
    /// Frames posted since the session started.
    #[id(9)]
    pub posted_frames: u64,
}

type Outcome<T> = Result<T, u32>;

/// The corner that a rectangle reaches, if it is not empty and fits the display.
fn reach(rectangle: [i32; 4]) -> Outcome<[u32; 2]> {
    let [x, y, width, height] = rectangle;
    let end = |start: i32, size: i32, limit: u32| {
        let end = start.checked_add(size).and_then(|n| u32::try_from(n).ok());
        end.filter(|&end| start >= 0 && size > 0 && end <= limit)
            .ok_or(error::BAD_PARAMETER)
    };
    Ok([
        end(x, width, SURFACE_WIDTH)?,
        end(y, height, SURFACE_HEIGHT)?,
    ])
}

/// Take memory for a surface of this size.
fn claim(objects: &mut Objects, size: [u32; 2]) -> Outcome<[u32; 2]> {
    framebuffer::claim(&mut objects.heap, Some(size))
        .map(|()| size)
        .map_err(|_| error::BAD_ALLOC)
}

impl State {
    /// State before `eglInitialize`.
    #[must_use]
    pub const fn initial() -> Self {
        Self {
            initialized: false,
            context: Object::NOTHING,
            context_used: false,
            current: false,
            surface: Surface::initial(),
            next_name: 1,
            swap_interval: 1,
            error: error::SUCCESS,
            posted_frames: 0,
        }
    }

    /// Whether calls can bring EGL to this state. The counters may not be near their end, which
    /// no run reaches.
    pub(crate) fn is_possible(&self) -> bool {
        let Self {
            context, surface, ..
        } = self;
        let names = [context.name, surface.object.name];
        let objects = [context, &surface.object].into_iter().all(|object| {
            let absent = object.name == NONE;
            let doomed = object.doomed;
            // One that ends waits only while it is current, and one that is alive has a display.
            object.name < self.next_name
                && !(absent && doomed)
                && !(doomed && !self.current)
                && (absent || doomed || self.initialized)
        });
        let bound = !self.current || (self.context_used && !names.contains(&NONE));
        let edge = |size: u32| i32::try_from(size).unwrap_or(i32::MAX);
        let shape = if surface.scaled {
            reach(surface.source) == Ok([surface.width, surface.height])
                && reach(surface.destination).is_ok()
        } else {
            surface.source == [0, 0, edge(surface.width), edge(surface.height)]
                && surface.destination == Surface::initial().destination
        };
        objects
            && bound
            && shape
            && (names[0] != names[1] || names[0] == NONE)
            && (1..1 << 31).contains(&self.next_name)
            && self.swap_interval <= 1
            && (error::SUCCESS..=error::CONTEXT_LOST).contains(&self.error)
            && self.posted_frames < 1 << 63
    }

    /// Store how a call ended and hand its result on.
    fn finish<T>(&mut self, outcome: Outcome<T>) -> Option<T> {
        self.error = outcome.as_ref().err().copied().unwrap_or(error::SUCCESS);
        outcome.ok()
    }

    /// The handle of a new object.
    fn new_object(&mut self) -> Object {
        let name = self.next_name;
        self.next_name += 1;
        Object {
            name,
            doomed: false,
        }
    }

    /// End the surface in this way, and give its memory back when it is gone.
    fn end_surface(&mut self, objects: &mut Objects, end: fn(&mut Object, bool)) {
        let had = self.surface.object.name != NONE;
        end(&mut self.surface.object, self.current);
        if had && self.surface.object.name == NONE {
            // Taking nothing cannot fail.
            let _ = framebuffer::claim(&mut objects.heap, None);
        }
    }

    /// The same for the context and all its objects.
    fn end_context(&mut self, objects: &mut Objects, end: fn(&mut Object, bool)) {
        let had = self.context.name != NONE;
        end(&mut self.context, self.current);
        if had && self.context.name == NONE {
            objects.clear();
        }
    }

    fn check_display(&self, display: u32) -> Outcome<()> {
        if display != DISPLAY {
            Err(error::BAD_DISPLAY)
        } else if self.initialized {
            Ok(())
        } else {
            Err(error::NOT_INITIALIZED)
        }
    }

    fn check_config(&self, display: u32, config: u32) -> Outcome<()> {
        self.check_display(display)?;
        if config == CONFIG {
            Ok(())
        } else {
            Err(error::BAD_CONFIG)
        }
    }

    fn check_surface(&self, display: u32, surface: u32) -> Outcome<()> {
        self.check_display(display)?;
        if self.surface.object.is(surface) {
            Ok(())
        } else {
            Err(error::BAD_SURFACE)
        }
    }

    fn check_context(&self, display: u32, context: u32) -> Outcome<()> {
        self.check_display(display)?;
        if self.context.is(context) {
            Ok(())
        } else {
            Err(error::BAD_CONTEXT)
        }
    }

    /// `eglGetError`. The call succeeds itself, so a second one returns `SUCCESS`.
    pub fn get_error(&mut self) -> u32 {
        core::mem::replace(&mut self.error, error::SUCCESS)
    }

    /// `eglGetDisplay` for the machine's display.
    pub fn get_display(&mut self) -> u32 {
        self.error = error::SUCCESS;
        DISPLAY
    }

    /// `eglInitialize`: the version, or `None` for a failure.
    pub fn initialize(&mut self, display: u32) -> Option<[u32; 2]> {
        if display != DISPLAY {
            return self.finish(Err(error::BAD_DISPLAY));
        }
        self.initialized = true;
        self.finish(Ok(VERSION))
    }

    /// `eglTerminate`. Allowed on a display that is not initialised.
    pub fn terminate(&mut self, display: u32, objects: &mut Objects) -> bool {
        if display != DISPLAY {
            return self.finish::<()>(Err(error::BAD_DISPLAY)).is_some();
        }
        self.initialized = false;
        self.end_surface(objects, Object::destroy);
        self.end_context(objects, Object::destroy);
        self.finish(Ok(())).is_some()
    }

    /// `eglGetConfigs`: how many configurations there are. They are [`CONFIG`] alone.
    pub fn get_configs(&mut self, display: u32) -> Option<u32> {
        let outcome = self.check_display(display).map(|()| 1);
        self.finish(outcome)
    }

    /// `eglChooseConfig`: how many configurations, 0 or 1, match a list of names and values
    /// (without its terminator).
    pub fn choose_config(&mut self, display: u32, wanted: &[[u32; 2]]) -> Option<u32> {
        let outcome = self.check_display(display).and_then(|()| {
            let mut all = true;
            let mut by_id = None;
            for &[name, value] in wanted {
                let matched = matches(name, value)?;
                all &= matched;
                if name == attribute::CONFIG_ID && value != attribute::DONT_CARE {
                    by_id = Some(matched);
                }
            }
            // An identifier makes the other attributes irrelevant.
            Ok(u32::from(by_id.unwrap_or(all)))
        });
        self.finish(outcome)
    }

    /// `eglGetConfigAttrib`.
    pub fn config_attribute(&mut self, display: u32, config: u32, name: u32) -> Option<u32> {
        let outcome = self.check_config(display, config).and_then(|()| {
            let (value, _) = configured(name).ok_or(error::BAD_ATTRIBUTE)?;
            Ok(value)
        });
        self.finish(outcome)
    }

    /// `eglCreateWindowSurface`: the surface, or [`NONE`]. `window` is the size of the native
    /// window, or `None` when the program did not name one. `attributes` has the names of the
    /// attribute list, none of which is known.
    pub fn create_window_surface(
        &mut self,
        display: u32,
        config: u32,
        window: Option<[u32; 2]>,
        attributes: &[u32],
        objects: &mut Objects,
    ) -> u32 {
        let checked = self.check_config(display, config).and_then(|()| {
            let size = window.ok_or(error::BAD_NATIVE_WINDOW)?;
            if !attributes.is_empty() {
                Err(error::BAD_ATTRIBUTE)
            } else if self.surface.object.name != NONE {
                Err(error::BAD_ALLOC)
            } else {
                claim(objects, size)
            }
        });
        let Some([width, height]) = self.finish(checked) else {
            return NONE;
        };
        let edge = |size: u32| i32::try_from(size).unwrap_or(i32::MAX);
        self.surface = Surface {
            object: self.new_object(),
            width,
            height,
            source: [0, 0, edge(width), edge(height)],
            ..Surface::initial()
        };
        self.surface.object.name
    }

    /// `eglCreatePbufferSurface` and `eglCreatePixmapSurface`, which always fail (rule 3).
    pub fn create_offscreen_surface(&mut self, display: u32, config: u32) -> u32 {
        let checked = self.check_config(display, config);
        self.finish(checked.and(Err(error::BAD_MATCH)))
            .unwrap_or(NONE)
    }

    /// `eglDestroySurface`.
    pub fn destroy_surface(&mut self, display: u32, surface: u32, objects: &mut Objects) -> bool {
        let checked = self.check_surface(display, surface);
        if checked.is_ok() {
            self.end_surface(objects, Object::destroy);
        }
        self.finish(checked).is_some()
    }

    /// `eglQuerySurface`. The attributes of a pbuffer leave `value` as it is.
    pub fn query_surface(
        &mut self,
        display: u32,
        surface: u32,
        name: u32,
        value: &mut u32,
    ) -> bool {
        let found = match name {
            attribute::WIDTH => Ok(self.surface.width),
            attribute::HEIGHT => Ok(self.surface.height),
            attribute::CONFIG_ID => Ok(CONFIG),
            attribute::LARGEST_PBUFFER
            | attribute::TEXTURE_FORMAT
            | attribute::TEXTURE_TARGET
            | attribute::MIPMAP_TEXTURE
            | attribute::MIPMAP_LEVEL => Ok(*value),
            _ => Err(error::BAD_ATTRIBUTE),
        };
        let outcome = self.check_surface(display, surface).and(found);
        let answer = self.finish(outcome);
        *value = answer.unwrap_or(*value);
        answer.is_some()
    }

    /// `eglSurfaceAttrib`. The one attribute it knows has no effect on a window.
    pub fn surface_attribute(&mut self, display: u32, surface: u32, name: u32) -> bool {
        let found = if name == attribute::MIPMAP_LEVEL {
            Ok(())
        } else {
            Err(error::BAD_ATTRIBUTE)
        };
        let outcome = self.check_surface(display, surface).and(found);
        self.finish(outcome).is_some()
    }

    /// The scale extension: show the `source` rectangle of the surface in the `destination`
    /// rectangle of the display (rule 8).
    pub fn scale_surface(
        &mut self,
        display: u32,
        surface: u32,
        source: [i32; 4],
        destination: [i32; 4],
        objects: &mut Objects,
    ) -> bool {
        let checked = self.check_surface(display, surface).and_then(|()| {
            if self.current {
                return Err(error::BAD_ACCESS);
            }
            reach(destination)?;
            claim(objects, reach(source)?)
        });
        let size = self.finish(checked);
        if let Some([width, height]) = size {
            self.surface = Surface {
                object: self.surface.object,
                width,
                height,
                scaled: true,
                source,
                destination,
            };
        }
        size.is_some()
    }

    /// `eglCreateContext`: the context, or [`NONE`]. `attributes` is as for
    /// [`State::create_window_surface`].
    pub fn create_context(
        &mut self,
        display: u32,
        config: u32,
        share: u32,
        attributes: &[u32],
    ) -> u32 {
        let checked = self.check_config(display, config).and_then(|()| {
            if share != NONE {
                self.check_context(display, share)?;
            }
            if !attributes.is_empty() {
                Err(error::BAD_ATTRIBUTE)
            } else if self.context.name != NONE {
                Err(error::BAD_ALLOC)
            } else {
                Ok(())
            }
        });
        if self.finish(checked).is_none() {
            return NONE;
        }
        self.context = self.new_object();
        self.context_used = false;
        self.context.name
    }

    /// `eglDestroyContext`.
    pub fn destroy_context(&mut self, display: u32, context: u32, objects: &mut Objects) -> bool {
        let checked = self.check_context(display, context);
        if checked.is_ok() {
            self.end_context(objects, Object::destroy);
        }
        self.finish(checked).is_some()
    }

    /// `eglQueryContext`: the only attribute is `CONFIG_ID`.
    pub fn query_context(&mut self, display: u32, context: u32, name: u32) -> Option<u32> {
        let found = if name == attribute::CONFIG_ID {
            Ok(CONFIG)
        } else {
            Err(error::BAD_ATTRIBUTE)
        };
        let outcome = self.check_context(display, context).and(found);
        self.finish(outcome)
    }

    /// `eglMakeCurrent`. The first time a context is current, its viewport and scissor take
    /// the size of the surface.
    pub fn make_current(
        &mut self,
        display: u32,
        draw: u32,
        read: u32,
        context: u32,
        gl: &mut Context,
        objects: &mut Objects,
    ) -> bool {
        let checked = self.check_display(display).and_then(|()| {
            if [draw, read, context] == [NONE; 3] {
                return Ok(false);
            }
            if [draw, read, context].contains(&NONE) {
                return Err(error::BAD_MATCH);
            }
            self.check_context(display, context)?;
            self.check_surface(display, draw)?;
            self.check_surface(display, read)?;
            Ok(true)
        });
        let Some(bind) = self.finish(checked) else {
            return false;
        };
        self.current = bind;
        if !bind {
            self.end_context(objects, |context, _| context.release());
            self.end_surface(objects, |surface, _| surface.release());
        } else if !self.context_used {
            self.context_used = true;
            let edge = |size: u32| i32::try_from(size).unwrap_or(i32::MAX);
            let window = [0, 0, edge(self.surface.width), edge(self.surface.height)];
            gl.viewport(0, 0, window[2], window[3]);
            gl.fragment.scissor = window;
        }
        true
    }

    /// `eglGetCurrentContext`.
    pub fn get_current_context(&mut self) -> u32 {
        self.error = error::SUCCESS;
        if self.current {
            self.context.name
        } else {
            NONE
        }
    }

    /// `eglGetCurrentDisplay`.
    pub fn get_current_display(&mut self) -> u32 {
        self.error = error::SUCCESS;
        if self.current { DISPLAY } else { NONE }
    }

    /// `eglGetCurrentSurface`.
    pub fn get_current_surface(&mut self, which: u32) -> u32 {
        let outcome = if [which::DRAW, which::READ].contains(&which) {
            Ok(if self.current {
                self.surface.object.name
            } else {
                NONE
            })
        } else {
            Err(error::BAD_PARAMETER)
        };
        self.finish(outcome).unwrap_or(NONE)
    }

    /// `eglWaitGL`. Drawing is complete when each command returns, so there is no wait.
    pub fn wait_gl(&mut self) -> bool {
        self.error = error::SUCCESS;
        true
    }

    /// `eglWaitNative`, which has nothing to wait for either.
    pub fn wait_native(&mut self, engine: u32) -> bool {
        let outcome = if engine == CORE_NATIVE_ENGINE {
            Ok(())
        } else {
            Err(error::BAD_PARAMETER)
        };
        self.finish(outcome).is_some()
    }

    fn check_post(&self, display: u32, surface: u32) -> Outcome<()> {
        self.check_surface(display, surface)?;
        if self.current {
            Ok(())
        } else {
            Err(error::BAD_SURFACE)
        }
    }

    /// `eglSwapBuffers`: true when the machine shall show the surface.
    pub fn swap_buffers(&mut self, display: u32, surface: u32) -> bool {
        let checked = self.check_post(display, surface);
        if checked.is_ok() {
            self.posted_frames += 1;
        }
        self.finish(checked).is_some()
    }

    /// `eglCopyBuffers`, which always fails: there are no native pixmaps.
    pub fn copy_buffers(&mut self, display: u32, surface: u32) -> bool {
        let checked = self.check_post(display, surface);
        self.finish::<()>(checked.and(Err(error::BAD_NATIVE_PIXMAP)))
            .is_some()
    }

    /// `eglSwapInterval` (rule 6).
    pub fn swap_interval(&mut self, display: u32, interval: i32) -> bool {
        let found = if self.current {
            Ok(())
        } else {
            Err(error::BAD_CONTEXT)
        };
        let outcome = self.check_display(display).and(found);
        if outcome.is_ok() {
            self.swap_interval = u32::from(interval > 0);
        }
        self.finish(outcome).is_some()
    }
}

#[cfg(test)]
mod tests;
