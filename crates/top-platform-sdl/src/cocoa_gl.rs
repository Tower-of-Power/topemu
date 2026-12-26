// SPDX-License-Identifier: MPL-2.0
//! Cocoa's OpenGL context and its main-thread drawable. The shader worker
//! only sees the CGL context. It has no reference to a window or view.
#![allow(deprecated)] // Apple's desktop OpenGL API is deprecated as a whole.

use libloading::Library;
use objc2::{AnyThread, MainThreadMarker, Message, rc::Retained};
use objc2_app_kit::{NSOpenGLContext, NSView, NSWindow};
use objc2_open_gl::{
    CGLChoosePixelFormat, CGLContextObj, CGLContextParameter, CGLCreateContext, CGLError,
    CGLGetCurrentContext, CGLGetParameter, CGLOpenGLProfile, CGLPixelFormatAttribute as Attr,
    CGLReleaseContext, CGLReleasePixelFormat, CGLSetCurrentContext, CGLSetParameter,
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
    sync::{
        Arc,
        atomic::{AtomicPtr, Ordering},
    },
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
    /// Cocoa's wrapper of the context while a [`CocoaDrawable`] has it on a
    /// view, null otherwise. Not owned here: the drawable sets it and
    /// clears it, on the main thread, and only [`Self::swap`] reads it.
    cocoa: Arc<AtomicPtr<NSOpenGLContext>>,
}

// SAFETY: CGL manages a per-thread current context. The handle is immutable
// and reference-owned. The presenter hands its GL resources over by value
// after release. Attaching AppKit objects separately requires the main thread.
unsafe impl Send for GlWindow {}
// SAFETY: shared methods only call the thread-safe CGL and loader APIs.
// The one AppKit object reachable from here is the wrapper `swap` flushes,
// and a swap with a drawable runs on the main thread, which owns it.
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
        let gl = Self {
            context,
            library,
            cocoa: Arc::new(AtomicPtr::new(ptr::null_mut())),
        };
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

    /// Show the back buffer through the Cocoa wrapper that owns the drawable.
    /// Offscreen rendering has no window to flush.
    ///
    /// # Errors
    /// The context is no longer current or an attached view is being
    /// presented from outside the main thread.
    pub fn swap(&self) -> io::Result<()> {
        // SAFETY: CGL reads the calling thread's binding; self owns the
        // handle. The wrapper is alive while its pointer is here: its
        // drawable clears the pointer before it releases the wrapper, on
        // the main thread, which is the thread that swaps with a drawable.
        unsafe {
            if CGLGetCurrentContext() != self.context {
                return Err(io::Error::other(
                    "the window's shader context is not current",
                ));
            }
            if let Some(cocoa) = NonNull::new(self.cocoa.load(Ordering::Acquire)) {
                main_thread()?;
                cocoa.as_ref().flushBuffer();
            }
            Ok(())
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
        self.cocoa
            .store(Retained::as_ptr(&cocoa).cast_mut(), Ordering::Release);
        Ok(CocoaDrawable {
            cocoa,
            view: view.retain(),
            mtm,
            metal,
            flush: Arc::clone(&self.cocoa),
        })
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
    /// Keep the attachment point even if AppKit clears the context's view.
    view: Retained<NSView>,
    mtm: MainThreadMarker,
    metal: Option<Retained<NSView>>,
    /// Where the context's [`GlWindow`] finds `cocoa` to flush it.
    flush: Arc<AtomicPtr<NSOpenGLContext>>,
}
impl CocoaDrawable {
    /// Apply changes in window size, screen or backing scale and return
    /// the drawable's pixel dimensions for this frame's blit.
    /// A context that lost its drawable is given its view once more first:
    /// Cocoa can drop the drawable across a change of the window, and the
    /// view is still there (issue 234).
    ///
    /// # Errors
    /// Cocoa has no drawable for the view now. CGL can report a successful
    /// flush even when framebuffer zero is absent and nothing could be
    /// presented. The caller may ask again on a later pass.
    pub fn update(&self) -> io::Result<[i32; 2]> {
        self.cocoa.update(self.mtm);
        if !self.has_drawable()? {
            self.cocoa.setView(Some(&self.view), self.mtm);
            self.cocoa.update(self.mtm);
            if !self.has_drawable()? {
                return Err(io::Error::other("the window has no OpenGL drawable"));
            }
        }
        // NSOpenGLView.h, NSOpenGLSurfaceResolution: a high-resolution
        // surface uses the view's backing pixels. Otherwise it has one
        // pixel per point. SDL's cached viewport can lag a Space change.
        let bounds = self.view.bounds();
        let size = if self.view.wantsBestResolutionOpenGLSurface() {
            self.view.convertRectToBacking(bounds)
        } else {
            bounds
        }
        .size;
        Ok([size.width, size.height].map(|n| n.round() as i32))
    }

    fn has_drawable(&self) -> io::Result<bool> {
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
        Ok(attached != 0)
    }
}
impl Drop for CocoaDrawable {
    fn drop(&mut self) {
        // Before the wrapper is released, and only if it is still this one.
        let own = Retained::as_ptr(&self.cocoa).cast_mut();
        let _ =
            self.flush
                .compare_exchange(own, ptr::null_mut(), Ordering::AcqRel, Ordering::Acquire);
        self.cocoa.clearDrawable();
        if let Some(metal) = &self.metal {
            metal.setHidden(false);
        }
    }
}
