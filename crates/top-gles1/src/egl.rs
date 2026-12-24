// SPDX-License-Identifier: MPL-2.0
//! EGL state as this machine offers it (EGL 1.0 / 1.1 specification; developer guide §3.1.5,
//! §7.4.2, §8.3).
//!
//! - One display, one configuration: 5:6:5 colour, 16-bit depth, 4-bit stencil.
//! - One context at a time; a second context is not supported. Which error the console
//!   returned for the attempt is not documented, so [`State`] records the rule and no error
//!   code is chosen here.
//! - `eglInitialize` powers the 3D core on and `eglTerminate` powers it off (a fact about
//!   the console; in this design it only gates whether drawing calls are valid).
//! - A window surface starts at the display size. With the vendor's scale extension it has
//!   a source rectangle (which may resize the surface) and a destination rectangle on the
//!   display; scaling happens when the surface is posted. The extension applies only to a
//!   surface that is not current.

use top_state::Pod;

use crate::limits::{SURFACE_HEIGHT, SURFACE_WIDTH};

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

/// Configuration attribute names, values of the public Khronos `egl.h`.
pub mod attribute {
    pub const BUFFER_SIZE: u32 = 0x3020;
    pub const ALPHA_SIZE: u32 = 0x3021;
    pub const BLUE_SIZE: u32 = 0x3022;
    pub const GREEN_SIZE: u32 = 0x3023;
    pub const RED_SIZE: u32 = 0x3024;
    pub const DEPTH_SIZE: u32 = 0x3025;
    pub const STENCIL_SIZE: u32 = 0x3026;
    /// Terminator of an attribute list.
    pub const NONE: u32 = 0x3038;
}

/// The window surface.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Pod)]
pub struct Surface {
    #[id(1)]
    pub exists: bool,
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
            exists: false,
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
    /// The single context exists.
    #[id(2)]
    pub context_exists: bool,
    /// The single context is current on the surface.
    #[id(3)]
    pub context_current: bool,
    #[id(4)]
    pub surface: Surface,
    /// Outcome of the most recent EGL call, success included (EGL 1.1 §3.1). Unlike the
    /// error of OpenGL ES it is not sticky: the next call replaces it.
    #[id(5)]
    pub error: u32,
    /// Frames posted since the session started.
    #[id(6)]
    pub posted_frames: u64,
}

impl State {
    /// State before `eglInitialize`.
    #[must_use]
    pub const fn initial() -> Self {
        Self {
            initialized: false,
            context_exists: false,
            context_current: false,
            surface: Surface::initial(),
            error: error::SUCCESS,
            posted_frames: 0,
        }
    }

    /// Whether another context may be created (the single-context rule).
    #[must_use]
    pub const fn may_create_context(&self) -> bool {
        self.initialized && !self.context_exists
    }
}
