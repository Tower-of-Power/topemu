// SPDX-License-Identifier: MPL-2.0
//! Cocoa's OpenGL context and its main-thread drawable. The shader worker
//! only sees the CGL context. It has no reference to a window or view.
#![allow(deprecated)] // Apple's desktop OpenGL API is deprecated as a whole.

use libloading::Library;
use objc2::{AnyThread, MainThreadMarker, rc::Retained};
use objc2_app_kit::{NSOpenGLContext, NSView, NSWindow};
use objc2_open_gl::{
    CGLChoosePixelFormat, CGLContextObj, CGLContextParameter, CGLCreateContext, CGLError,
    CGLFlushDrawable, CGLGetCurrentContext, CGLGetParameter, CGLOpenGLProfile,
    CGLPixelFormatAttribute as Attr, CGLReleaseContext, CGLReleasePixelFormat,
    CGLSetCurrentContext, CGLSetParameter,
};
use sdl3::video::Window;
use sdl3_sys::{
    properties::{SDL_GetNumberProperty, SDL_GetPointerProperty},
    video::{
        SDL_GetWindowProperties, SDL_PROP_WINDOW_COCOA_METAL_VIEW_TAG_NUMBER,
        SDL_PROP_WINDOW_COCOA_WINDOW_POINTER,
    },
};
use std::{
    ffi::{CStr, c_void},
    io,
    ptr::{self, NonNull},
};

fn check(result: CGLError, operation: &str) -> io::Result<()> {
    if result == CGLError::NoError {
        Ok(())
    } else {
        Err(io::Error::other(format!(
            "{operation} failed (CGL error {})",
            result.0
        )))
    }
}

/// A retained, drawable-free OpenGL 4.1 core context. The build hands
/// ownership of its GL resources to the presentation thread after release.
pub struct GlWindow {
    context: CGLContextObj,
    library: Library,
}

// SAFETY: CGL manages a per-thread current context. The handle is immutable
// and reference-owned. The presenter hands its GL resources over by value
// after release. Attaching AppKit objects separately requires the main thread.
unsafe impl Send for GlWindow {}
// SAFETY: shared methods only call the thread-safe CGL and loader APIs.
// CocoaDrawable never enters this object.
unsafe impl Sync for GlWindow {}

impl GlWindow {
    /// Create a context for this window's Cocoa driver without touching its canvas.
    ///
    /// # Errors
    /// The window isn't Cocoa, or no accelerated core profile is available.
    pub fn new(window: &Window) -> io::Result<Self> {
        native_window(window)?;
        Self::offscreen()
    }

    /// Create the same context without SDL, a drawable or a window.
    ///
    /// # Errors
    /// OpenGL or the accelerated pixel format is unavailable.
    pub fn offscreen() -> io::Result<Self> {
        // SAFETY: system framework, kept loaded for all procedure lookups.
        let library = unsafe { Library::new("/System/Library/Frameworks/OpenGL.framework/OpenGL") }
            .map_err(io::Error::other)?;
        let mut attributes = [
            Attr::CGLPFAOpenGLProfile,
            Attr(CGLOpenGLProfile::CGLOGLPVersion_GL4_Core.0),
            Attr::CGLPFAAccelerated,
            Attr::CGLPFADoubleBuffer,
            Attr::CGLPFAColorSize,
            Attr(24),
            Attr(0),
        ];
        let mut format: objc2_open_gl::CGLPixelFormatObj = ptr::null_mut();
        let mut count = 0;
        let mut context: CGLContextObj = ptr::null_mut();
        // SAFETY: terminated attribute list, valid out pointers. Release
        // the chosen format on both success and failure of CGLCreateContext.
        unsafe {
            check(
                CGLChoosePixelFormat(
                    NonNull::from(&mut attributes[0]),
                    (&mut format).into(),
                    (&mut count).into(),
                ),
                "choosing a pixel format",
            )?;
            if format.is_null() {
                return Err(io::Error::other("no OpenGL 4.1 core pixel format"));
            }
            let result = CGLCreateContext(format, ptr::null_mut(), (&mut context).into());
            CGLReleasePixelFormat(format);
            check(result, "creating the shader context")?;
        }
        let gl = Self { context, library };
        // SAFETY: CGL reads the interval during the call. A swap waits for nothing until the presenter asks.
        unsafe {
            check(
                CGLSetParameter(
                    gl.context,
                    CGLContextParameter::CGLCPSwapInterval,
                    (&mut 0).into(),
                ),
                "setting swap interval",
            )?;
        }
        Ok(gl)
    }

    /// # Errors
    /// CGL refused the bind.
    pub fn make_current(&self) -> io::Result<()> {
        // SAFETY: self owns the context throughout this call.
        unsafe {
            check(
                CGLSetCurrentContext(self.context),
                "binding the shader context",
            )
        }
    }

    /// # Errors
    /// CGL refused to release this thread's binding.
    pub fn release(&self) -> io::Result<()> {
        // SAFETY: NULL unbinds this thread only.
        unsafe {
            check(
                CGLSetCurrentContext(ptr::null_mut()),
                "releasing the shader context",
            )
        }
    }

    /// A symbol from Apple's OpenGL framework, or null.
    #[must_use]
    pub fn proc_address(&self, name: &CStr) -> *const c_void {
        // SAFETY: the name is terminated and the library outlives the context's dispatch table.
        unsafe { self.library.get::<*const c_void>(name.to_bytes_with_nul()) }
            .map_or(ptr::null(), |entry| *entry)
    }

    /// # Errors
    /// The context is no longer current, or Cocoa could not show the back buffer.
    pub fn swap(&self) -> io::Result<()> {
        // SAFETY: CGL reads the calling thread's binding; self owns the handle.
        unsafe {
            if CGLGetCurrentContext() != self.context {
                return Err(io::Error::other(
                    "the window's shader context is not current",
                ));
            }
            check(CGLFlushDrawable(self.context), "swapping the shader window")
        }
    }

    /// Ask that a swap wait for the display, and return the interval in
    /// force. CGL knows zero and one, so a longer interval is granted as one.
    ///
    /// # Errors
    /// CGL refused the interval or cannot report it.
    pub fn set_swap_interval(&self, interval: i32) -> io::Result<i32> {
        let mut wanted = interval.clamp(0, 1);
        let mut granted = 0;
        // SAFETY: self owns the context. CGL reads one GLint, then writes one.
        unsafe {
            check(
                CGLSetParameter(
                    self.context,
                    CGLContextParameter::CGLCPSwapInterval,
                    (&mut wanted).into(),
                ),
                "setting swap interval",
            )?;
            check(
                CGLGetParameter(
                    self.context,
                    CGLContextParameter::CGLCPSwapInterval,
                    (&mut granted).into(),
                ),
                "reading swap interval",
            )?;
        }
        Ok(granted)
    }

    /// Attach the prepared context after retiring SDL's canvas. The content
    /// view remains SDL's input view, including on high-density displays.
    ///
    /// # Errors
    /// Not on the Cocoa main thread, no content view, or `AppKit` refused the drawable.
    pub fn attach(&self, window: &Window) -> io::Result<CocoaDrawable> {
        let view = native_window(window)?
            .contentView()
            .ok_or_else(|| io::Error::other("the Cocoa window has no content view"))?;
        // SDL keeps its Metal subview when its renderer is retired, so it
        // can reuse it on recovery. Its last frame would cover the GL view.
        // Look up SDL's public tag; leave an already-hidden view alone.
        // SAFETY: window is live on the main thread.
        let tag = unsafe {
            SDL_GetNumberProperty(
                SDL_GetWindowProperties(window.raw()),
                SDL_PROP_WINDOW_COCOA_METAL_VIEW_TAG_NUMBER,
                0,
            )
        };
        self.attach_view(&view, isize::try_from(tag).unwrap_or(0))
    }

    /// Attach to a Cocoa content view. A nonzero SDL Metal view tag names
    /// the subview to hide while this drawable owns presentation.
    ///
    /// # Errors
    /// This must run on the main thread and Cocoa must accept the prepared context.
    pub fn attach_view(&self, view: &NSView, metal_tag: isize) -> io::Result<CocoaDrawable> {
        let mtm = main_thread()?;
        // SAFETY: this live CGL context has been released by the worker.
        // AppKit retains it for the wrapper's lifetime.
        let cocoa = unsafe {
            NSOpenGLContext::initWithCGLContextObj(NSOpenGLContext::alloc(), self.context)
        }
        .ok_or_else(|| io::Error::other("Cocoa refused the shader context"))?;
        cocoa.setView(Some(view), mtm);
        cocoa.update(mtm);
        if cocoa.view(mtm).as_deref() != Some(view) || cocoa.CGLContextObj() != self.context {
            return Err(io::Error::other("Cocoa refused the shader drawable"));
        }
        let metal = (metal_tag != 0)
            .then(|| view.viewWithTag(metal_tag))
            .flatten()
            .filter(|metal| !metal.isHidden());
        if let Some(metal) = &metal {
            metal.setHidden(true);
        }
        Ok(CocoaDrawable { cocoa, mtm, metal })
    }
}

impl Drop for GlWindow {
    fn drop(&mut self) {
        // SAFETY: last owner. A superseded build might have made the context
        // current while destroying its shader resources on this thread.
        unsafe {
            if CGLGetCurrentContext() == self.context {
                let _ = CGLSetCurrentContext(ptr::null_mut());
            }
            CGLReleaseContext(self.context);
        }
    }
}

fn main_thread() -> io::Result<MainThreadMarker> {
    MainThreadMarker::new()
        .ok_or_else(|| io::Error::other("the Cocoa drawable needs the main thread"))
}

fn native_window(window: &Window) -> io::Result<&NSWindow> {
    main_thread()?;
    // SAFETY: this SDL property is the NSWindow on Cocoa and null on other
    // drivers. The borrow cannot outlive SDL's owning Window.
    unsafe {
        let properties = SDL_GetWindowProperties(window.raw());
        SDL_GetPointerProperty(
            properties,
            SDL_PROP_WINDOW_COCOA_WINDOW_POINTER,
            ptr::null_mut(),
        )
        .cast::<NSWindow>()
        .as_ref()
        .ok_or_else(|| io::Error::other("the window is not a Cocoa window"))
    }
}

/// Created, updated and dropped on the UI thread, separate from the
/// worker's transferable CGL handle.
pub struct CocoaDrawable {
    cocoa: Retained<NSOpenGLContext>,
    mtm: MainThreadMarker,
    metal: Option<Retained<NSView>>,
}
impl CocoaDrawable {
    /// Apply changes in window size, screen or backing scale before the blit.
    ///
    /// # Errors
    /// Cocoa lost the drawable. CGL can report a successful flush even
    /// when framebuffer zero is absent and nothing could be presented.
    pub fn update(&self) -> io::Result<()> {
        self.cocoa.update(self.mtm);
        let mut attached = 0;
        // SAFETY: the retained Cocoa context owns this CGL handle. CGL
        // writes one GLint for this parameter.
        unsafe {
            check(
                CGLGetParameter(
                    self.cocoa.CGLContextObj(),
                    CGLContextParameter::CGLCPHasDrawable,
                    (&mut attached).into(),
                ),
                "checking the shader drawable",
            )?;
        }
        if attached == 0 {
            return Err(io::Error::other("the window has no OpenGL drawable"));
        }
        Ok(())
    }
}
impl Drop for CocoaDrawable {
    fn drop(&mut self) {
        self.cocoa.clearDrawable();
        if let Some(metal) = &self.metal {
            metal.setHidden(false);
        }
    }
}
