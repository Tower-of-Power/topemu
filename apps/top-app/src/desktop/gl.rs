// SPDX-License-Identifier: MPL-2.0
//! The `gl` presenter on the desktop window, while a shader preset is
//! selected (Q88). The shell owns the window and its GL context; the
//! backend draws the game through the preset and the UI over it, and swaps.
//!
//! **A preset is built off the main thread** (review of reference 337). The context
//! is made on the main thread and goes, current nowhere, to a helper thread
//! ([`Compile`]), which makes it current without a surface and builds the
//! preset there. Meanwhile SDL's canvas keeps the window and the event loop
//! keeps running: input, Quit and a change of preset never wait for the
//! build. The finished backend comes back and the main thread adopts it.
use std::{
    ffi::{CStr, c_void},
    path::PathBuf,
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicU8, Ordering},
        mpsc::{self, Receiver, TryRecvError},
    },
    thread,
    time::{Duration, Instant},
};

use top_gfx::{FrameRef, PixelFormat, PresentFeedback, Ratio, Rect, SurfaceEvent, Vsync};
use top_gfx_gl::{BuiltIn, Detached, GlBackend, Preset, Shader, WindowContext};
use top_platform_sdl::{GlWindow, Window};
use top_runtime::Clock;
use top_ui::UiFrame;

use super::say;
use crate::{
    presenter::{DrawError, Presenter},
    shading::{CUSTOM, Watchdog},
};

pub(crate) struct SdlContext(GlWindow);

impl WindowContext for SdlContext {
    fn make_current(&self) -> Result<(), String> {
        self.0.make_current().map_err(|error| error.to_string())
    }
    fn release(&self) -> Result<(), String> {
        self.0.release().map_err(|error| error.to_string())
    }
    fn proc_address(&self, name: &CStr) -> *const c_void {
        self.0.proc_address(name)
    }
    fn swap(&self) -> Result<(), String> {
        self.0.swap().map_err(|error| error.to_string())
    }
    fn set_swap_interval(&self, interval: i32) -> Option<i32> {
        self.0.set_swap_interval(interval).ok()
    }
}

/// A preset built on a helper thread, on its way to the main thread.
pub(crate) struct Prepared {
    backend: Detached,
    shader: Shader,
    driver: String,
}

#[cfg(target_os = "linux")]
pub(crate) type Built = Prepared;
#[cfg(target_os = "macos")]
pub(crate) type Built = (Prepared, Arc<SdlContext>);

/// How a helper thread's job left GL, once it has ended.
const RUNNING: u8 = 0;
/// Every bind on the thread was released, its EGL thread state included.
const RELEASED: u8 = 1;
/// A release could not be confirmed: the thread may still hold EGL state.
const HELD: u8 = 2;

/// What a job reports through: whether its thread still holds GL.
pub(crate) struct Exit {
    held: AtomicBool,
}

/// From creation to drop, the context may be current on this thread. Drop
/// releases it, on success, on an error and while unwinding from a panic,
/// and records whether the release was confirmed (review of reference 337: a build
/// that failed or panicked after binding skipped the release). Create it
/// before the first bind and before anything that draws, so that it drops
/// after them.
pub(crate) struct Bound<'a> {
    context: Arc<dyn WindowContext>,
    exit: &'a Exit,
}

impl<'a> Bound<'a> {
    pub fn new(context: Arc<dyn WindowContext>, exit: &'a Exit) -> Self {
        Self { context, exit }
    }
}

impl Drop for Bound<'_> {
    fn drop(&mut self) {
        if let Err(error) = self.context.release() {
            // Recorded before it is said, and said without a panic: a
            // failed write to stderr must not cost the record (review of
            // reference 337: with stderr on /dev/full, `eprintln!` unwound first).
            self.exit.held.store(true, Ordering::Release);
            say(&format!("a shader build could not release OpenGL: {error}"));
        }
    }
}

/// Work on a helper thread whose result the main thread polls. Nothing
/// here waits for the thread: it is never joined. The job's very last act,
/// after it has sent its result and its [`Bound`] guards have released GL,
/// is to publish how it ended; from then on the thread holds nothing of
/// SDL's or EGL's, unless it says `HELD`, and it is detached. A thread's
/// own exit, its thread-local destructors, can run after its main function
/// returns, so a join could block past any bound (review of reference 337: a 100 ms
/// quit took 451 ms in one).
pub(crate) struct Compile<T> {
    pub preset: &'static str,
    result: Receiver<Result<T, String>>,
    state: Arc<AtomicU8>,
    /// What the main thread owns for the job until the job has ended: the
    /// window's context, so that it is destroyed here and never on the
    /// job's thread after that thread released EGL (review of reference 337).
    _owned: Option<Box<dyn std::any::Any + Send>>,
}

impl<T: Send + 'static> Compile<T> {
    #[cfg(test)]
    pub fn start(
        preset: &'static str,
        job: impl FnOnce(&Exit) -> Result<T, String> + Send + 'static,
    ) -> Self {
        Self::start_owning(preset, None, job)
    }

    /// [`Self::start`], keeping `owned` here until the job has ended.
    pub fn start_owning(
        preset: &'static str,
        owned: Option<Box<dyn std::any::Any + Send>>,
        job: impl FnOnce(&Exit) -> Result<T, String> + Send + 'static,
    ) -> Self {
        let (send, result) = mpsc::channel();
        let state = Arc::new(AtomicU8::new(RUNNING));
        let published = Arc::clone(&state);
        let worker = thread::Builder::new()
            .name("top-shader-build".into())
            .spawn(move || {
                // Dropped last: after the send, and also while unwinding.
                struct Publish(Arc<AtomicU8>, Exit);
                impl Drop for Publish {
                    fn drop(&mut self) {
                        let held = self.1.held.load(Ordering::Acquire);
                        self.0
                            .store(if held { HELD } else { RELEASED }, Ordering::Release);
                    }
                }
                let publish = Publish(
                    published,
                    Exit {
                        held: AtomicBool::new(false),
                    },
                );
                let _ = send.send(job(&publish.1));
            });
        if let Err(error) = worker {
            let (send, failed) = mpsc::channel();
            let _ = send.send(Err(format!("the shader thread could not start: {error}")));
            return Self {
                preset,
                result: failed,
                state: Arc::new(AtomicU8::new(RELEASED)),
                _owned: owned,
            };
        }
        // Dropping the handle detaches the thread.
        Self {
            preset,
            result,
            state,
            _owned: owned,
        }
    }

    /// The result, once there is one. Never waits.
    pub fn poll(&mut self) -> Option<Result<T, String>> {
        match self.result.try_recv() {
            Ok(result) => Some(result),
            Err(TryRecvError::Empty) => None,
            Err(TryRecvError::Disconnected) => Some(Err("the shader thread stopped".into())),
        }
    }

    /// Whether the job is still running.
    #[cfg(test)]
    pub fn busy(&self) -> bool {
        self.state.load(Ordering::Acquire) == RUNNING
    }

    /// How the job stands: one read, for every decision made on it.
    fn state(&self) -> u8 {
        self.state.load(Ordering::Acquire)
    }
}

/// Every build the desktop has started, until its worker ends: the one for
/// the preset in effect, and any a change of preset superseded. A worker
/// holds the window's GL context and SDL's EGL display, so the desktop must
/// not tear SDL down while one runs, nor after one ended holding GL
/// (review of reference 337).
pub(crate) struct Builds<T> {
    current: Option<Compile<T>>,
    superseded: Vec<Compile<T>>,
    /// A worker ended without confirming its release.
    held: bool,
}

impl<T> Default for Builds<T> {
    fn default() -> Self {
        Self {
            current: None,
            superseded: Vec::new(),
            held: false,
        }
    }
}

impl<T: Send + 'static> Builds<T> {
    /// The preset being built for the window, if any.
    pub fn current(&self) -> Option<&'static str> {
        self.current.as_ref().map(|compile| compile.preset)
    }

    /// SDL GPU must not claim the window while a worker still owns GL.
    pub fn retains_context(&self) -> bool {
        self.current.is_some() || !self.superseded.is_empty() || self.held
    }

    pub fn start(&mut self, compile: Compile<T>) {
        self.supersede();
        self.current = Some(compile);
    }

    /// The preset is no longer wanted. Its worker is kept until it ends.
    pub fn supersede(&mut self) {
        if let Some(compile) = self.current.take() {
            self.superseded.push(compile);
        }
    }

    /// The current build's result, once there is one. Never waits. Its
    /// worker is kept, as a superseded one, until it has ended.
    pub fn poll(&mut self) -> Option<Result<T, String>> {
        let result = self.current.as_mut()?.poll()?;
        self.supersede();
        Some(result)
    }

    /// Drop what superseded builds made, here, and forget those whose
    /// workers have ended, remembering one that ended holding GL. Never
    /// waits.
    pub fn reap(&mut self) {
        let mut held = false;
        self.superseded.retain_mut(|compile| {
            drop(compile.poll());
            // One read: a worker that publishes between two reads would
            // be neither running nor held (review of reference 337).
            let state = compile.state();
            held |= state == HELD;
            state == RUNNING
        });
        self.held |= held;
    }

    /// Whether any worker is still running.
    #[cfg(test)]
    pub fn busy(&self) -> bool {
        self.current
            .iter()
            .chain(&self.superseded)
            .any(Compile::busy)
    }

    /// Never drop the builds that are still tracked. Quit ran out of time
    /// for a worker, and the process exits under it. Until then this thread
    /// keeps its reference to the worker's context, so a build that fails
    /// meanwhile does not destroy the context on its own thread.
    pub fn keep_until_exit(&mut self) {
        std::mem::forget(std::mem::take(self));
    }

    /// Wait at most `limit` for every worker to end, dropping what each
    /// made. Whether SDL may be torn down: every worker ended and released
    /// GL.
    pub fn finish(&mut self, limit: Duration) -> bool {
        self.supersede();
        let until = Instant::now() + limit;
        loop {
            self.reap();
            if self.superseded.is_empty() {
                return !self.held;
            }
            if Instant::now() >= until {
                return false;
            }
            thread::sleep(Duration::from_millis(2));
        }
    }
}

/// Make the window's context on the main thread, and build `preset` with it
/// on a helper thread at `size`.
#[cfg(all(test, target_os = "linux"))]
pub(crate) fn compile(
    window: &Window,
    preset: &'static str,
    size: [u32; 2],
) -> Result<Compile<Built>, String> {
    compile_traced(
        window,
        preset,
        None,
        size,
        crate::load_trace::Trace::default(),
    )
}

/// Like `compile`, with a load trace; `file` is what the preset [`CUSTOM`] draws with.
pub(crate) fn compile_traced(
    window: &Window,
    preset: &'static str,
    file: Option<PathBuf>,
    size: [u32; 2],
    trace: crate::load_trace::Trace,
) -> Result<Compile<Built>, String> {
    let context_span = trace.step("gpu_context_setup");
    let source = if preset == CUSTOM {
        Preset::File(file.ok_or("no preset file is chosen")?)
    } else {
        BuiltIn::ALL
            .into_iter()
            .find(|built_in| built_in.name() == preset)
            .map(Preset::BuiltIn)
            .ok_or_else(|| format!("{preset} is not a built-in preset"))?
    };
    let context = Arc::new(SdlContext(
        GlWindow::new(window).map_err(|error| error.to_string())?,
    ));
    #[cfg(target_os = "macos")]
    let complete = {
        let context = Arc::clone(&context);
        move |prepared| (prepared, context)
    };
    #[cfg(target_os = "linux")]
    let complete = std::convert::identity;
    drop(context_span);
    Ok(start_build_traced(
        preset, context, source, size, complete, trace,
    ))
}

/// Start `build` on a helper thread. The main thread keeps a reference to
/// the context until the job has ended, so the context's last reference,
/// and with it its destruction, is never the job thread's.
#[cfg(test)]
fn start_build<T: Send + 'static>(
    preset: &'static str,
    context: Arc<dyn WindowContext>,
    built_in: BuiltIn,
    size: [u32; 2],
    complete: impl FnOnce(Prepared) -> T + Send + 'static,
) -> Compile<T> {
    start_build_traced(
        preset,
        context,
        Preset::BuiltIn(built_in),
        size,
        complete,
        crate::load_trace::Trace::default(),
    )
}

fn start_build_traced<T: Send + 'static>(
    preset: &'static str,
    context: Arc<dyn WindowContext>,
    source: Preset,
    size: [u32; 2],
    complete: impl FnOnce(Prepared) -> T + Send + 'static,
    trace: crate::load_trace::Trace,
) -> Compile<T> {
    let owned: Box<dyn std::any::Any + Send> = Box::new(Arc::clone(&context));
    Compile::start_owning(preset, Some(owned), move |exit| {
        let _build = trace.step("gpu_pipeline_shader_build");
        build(&context, exit, source, size).map(complete)
    })
}

/// Build the preset on this thread, with the context current here.
fn build(
    context: &Arc<dyn WindowContext>,
    exit: &Exit,
    preset: Preset,
    size: [u32; 2],
) -> Result<Prepared, String> {
    // Before the first bind, so that it releases after everything below.
    let _bound = Bound::new(Arc::clone(context), exit);
    let mut backend =
        GlBackend::on_window(Arc::clone(context)).map_err(|error| error.to_string())?;
    let driver = backend.renderer().unwrap_or("OpenGL").to_owned();
    let mut shader = Shader::new(preset);
    let pixels = vec![0; 320 * 224 * 4];
    let source = FrameRef {
        pixels: &pixels,
        width: 320,
        height: 224,
        pitch: 320 * 4,
        format: PixelFormat::Xrgb8888,
        aspect: Ratio {
            numerator: 4,
            denominator: std::num::NonZeroU64::new(3).expect("three"),
        },
        field: None,
    };
    backend
        .prepare(&mut shader, source, size.map(|n| n.max(1)))
        .map_err(|error| format!("OpenGL could not build it: {error}"))?;
    let backend = backend
        .detach()
        .map_err(|_| "the backend is not on the window".to_owned())?;
    Ok(Prepared {
        backend,
        shader,
        driver,
    })
}

/// Passes in a row without a drawable before the preset gives the window
/// back: about two seconds at 60 Hz, longer than a change of Space or of
/// display takes, short enough that a black window explains itself.
const MISSING_DRAWABLE_PASSES: u32 = 120;

pub(crate) struct GlScreen {
    pub presenter: Presenter<GlBackend>,
    #[cfg(target_os = "macos")]
    drawable: Option<top_platform_sdl::CocoaDrawable>,
    /// Passes in a row that found the window without a drawable.
    missing: u32,
    pub preset: &'static str,
    /// The driver's `GL_RENDERER`, for the status bar and messages.
    pub driver: String,
    /// The preset's file was changed: build it again.
    pub stale: bool,
    /// Whether the next picture waits for the display.
    pub vsync: Vsync,
    watchdog: Watchdog,
    failure: Option<String>,
}

/// What a draw came to.
pub(crate) enum Drawn {
    /// The UI textures were updated, but there was no drawable to swap.
    Retry,
    Shown {
        feedback: PresentFeedback,
        /// The preset failed and the picture is drawn plain (F18's rule).
        notice: Option<String>,
    },
    /// The `gl` presenter must give the window back to SDL.
    Stop(String),
}

impl GlScreen {
    /// Take the window with a preset built on a helper thread. The window's
    /// SDL canvas must already be gone.
    pub fn adopt(window: &Window, preset: &'static str, built: Built) -> Result<Self, String> {
        #[cfg(target_os = "linux")]
        let _ = window;
        #[cfg(target_os = "macos")]
        let (built, drawable) = {
            let (prepared, context) = built;
            (
                prepared,
                context
                    .0
                    .attach(window)
                    .map_err(|error| error.to_string())?,
            )
        };
        Self::from_prepared(
            preset,
            built,
            #[cfg(target_os = "macos")]
            Some(drawable),
        )
    }

    fn from_prepared(
        preset: &'static str,
        built: Prepared,
        #[cfg(target_os = "macos")] drawable: Option<top_platform_sdl::CocoaDrawable>,
    ) -> Result<Self, String> {
        let backend = built.backend.attach().map_err(|error| error.to_string())?;
        let mut presenter = Presenter::new(backend);
        let failure = built.shader.failure().map(str::to_owned);
        presenter.shader = Some(Box::new(built.shader));
        Ok(Self {
            presenter,
            preset,
            driver: built.driver,
            stale: false,
            vsync: Vsync::Off,
            #[cfg(target_os = "macos")]
            drawable,
            missing: 0,
            watchdog: Watchdog::default(),
            failure,
        })
    }

    /// Build the preset on this thread and take the window: for tests and
    /// the measurement, where waiting is the point.
    #[cfg(all(test, target_os = "linux"))]
    pub fn start(window: &Window, preset: &'static str, size: [u32; 2]) -> Result<Self, String> {
        let mut compile = compile(window, preset, size)?;
        loop {
            if let Some(built) = compile.poll() {
                return Self::adopt(window, preset, built?);
            }
            thread::sleep(Duration::from_millis(1));
        }
    }

    /// The failure the preset reported while it was built, if any.
    pub fn build_failure(&self) -> Option<&str> {
        self.failure.as_deref()
    }

    /// Draw `source`, the game's picture, through the preset and the UI over
    /// it. `field` is the content's field period, which the watchdog uses.
    pub fn draw(
        &mut self,
        size: [u32; 2],
        rect: Option<Rect>,
        frame: UiFrame,
        clock: Option<&dyn Clock>,
        source: Option<FrameRef<'_>>,
        field: Duration,
    ) -> Drawn {
        let game = source.is_some() && rect.is_some();
        #[cfg(target_os = "macos")]
        if let Some(drawable) = &self.drawable {
            let _drawable = self.presenter.load_trace.step("window_drawable_update");
            let pixels = match drawable.update() {
                Ok(pixels) => pixels,
                Err(error) if self.missing + 1 >= MISSING_DRAWABLE_PASSES => {
                    return Drawn::Stop(format!(
                        "The {} shader stopped: {error}. The picture is drawn plain.",
                        self.preset
                    ));
                }
                Err(_) => [0, 0],
            };
            self.presenter.backend.set_drawable_size(pixels);
        }
        let feedback = match self
            .presenter
            .draw(size, rect, frame, self.vsync, clock, source)
        {
            Ok(feedback) => {
                self.missing = 0;
                feedback
            }
            Err(DrawError::Surface(SurfaceEvent::Occluded)) => {
                self.missing += 1;
                if self.missing < MISSING_DRAWABLE_PASSES {
                    return Drawn::Retry;
                }
                return Drawn::Stop(format!(
                    "The {} shader stopped: the window surface is unavailable. The picture is drawn plain.",
                    self.preset
                ));
            }
            Err(error) => {
                let swap = self.presenter.backend.take_swap_error();
                return Drawn::Stop(match (swap, error) {
                    (Some(swap), _) => format!(
                        "The window did not show the {} shader's frame: {swap}. The picture is drawn plain.",
                        self.preset
                    ),
                    (None, error @ (DrawError::Surface(_) | DrawError::Graphics(_))) => format!(
                        "The {} shader stopped: OpenGL {}. The picture is drawn plain.",
                        self.preset,
                        std::io::Error::from(error)
                    ),
                });
            }
        };
        if game
            && let Some(gpu) = self.presenter.backend.frame_gpu_time()
            && let Some((late, seen)) = self.watchdog.record(gpu, field)
        {
            return Drawn::Stop(format!(
                "The {} shader cannot keep up on this GPU ({}): a frame took longer than its share of the field in {late} of the last {seen} fields.",
                self.preset, self.driver
            ));
        }
        let failure = self
            .presenter
            .shader
            .as_mut()
            .and_then(|chain| chain.as_any_mut().downcast_mut::<Shader>())
            .and_then(|shader| shader.failure().map(str::to_owned));
        let notice = failure
            .as_ref()
            .filter(|failure| self.failure.as_ref() != Some(*failure))
            .map(|failure| {
                format!(
                    "The {} shader failed, so the picture is drawn plain: {failure}",
                    self.preset
                )
            });
        self.failure = failure;
        Drawn::Shown { feedback, notice }
    }
}

#[cfg(test)]
pub(crate) mod tests;

#[cfg(all(test, target_os = "linux"))]
pub(crate) mod window_tests;

#[cfg(test)]
mod corpus;
