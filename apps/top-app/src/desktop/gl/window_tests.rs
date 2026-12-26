// SPDX-License-Identifier: MPL-2.0
use super::{Drawn, GlScreen};
use std::{num::NonZeroU64, thread, time::Duration};
use top_gfx::{FrameRef, GfxBackend, PixelFormat, Ratio, Rect};
use top_platform_sdl::{Sdl, VideoSubsystem, Window, create_canvas, create_window, init_offscreen};
use top_ui::{UiBridge, UiFrame, UiInput};

/// SDL's offscreen driver and a hidden window on it, made as the desktop
/// makes its own: a plain window, which SDL's `opengl` renderer turns
/// into an OpenGL one when it takes it.
pub(crate) fn offscreen(size: [u32; 2]) -> Result<(Sdl, VideoSubsystem, Window), String> {
    let (sdl, video) = init_offscreen().map_err(|error| error.to_string())?;
    let window = create_window(&video, "gl test", size, true).map_err(|error| error.to_string())?;
    Ok((sdl, video, window))
}

pub(crate) fn empty_ui(bridge: &mut UiBridge, size: [u32; 2]) -> UiFrame {
    bridge.run(
        UiInput {
            size,
            scale: 1.,
            time: 0.,
            focused: true,
        },
        Vec::new(),
        |_| {},
    )
}

/// The `gl` presenter on a window: the preset is built on a helper
/// thread, adopted, and draws the game through Scanlines; then the
/// window goes back to SDL and to `gl` again. A swap the window refuses
/// stops the presenter with SDL's reason (review of reference 337).
///
/// SDL starts once per process and from one thread, so the window tests
/// share one test.
#[test]
fn gl_presenter_on_an_offscreen_window() {
    crate::sdl_tests::on_sdl_thread(|| {
        const SIZE: [u32; 2] = [64, 48];
        let (_sdl, _video, window) = match offscreen(SIZE) {
            Ok(sdl) => sdl,
            Err(error) => {
                eprintln!("skipped: {error}");
                return;
            }
        };
        scanlines_on_the_window(&window, SIZE);
        the_window_goes_from_sdl_to_gl_and_back(&window, SIZE);
        a_refused_swap_stops_the_presenter(&window, SIZE);
        every_way_a_build_ends_releases_gl(&window, SIZE);
    });
}

/// The window's real context, with injected failures and a count of
/// releases, for the ways a build can end (review of reference 337).
struct Injected {
    inner: top_platform_sdl::GlWindow,
    counts: std::sync::Arc<Counts>,
    fail_bind: Option<u32>,
    panic_bind: Option<u32>,
    panic_lookup: bool,
    refuse_release: bool,
}

/// What the test keeps of an [`Injected`] context: not the context.
#[derive(Default)]
struct Counts {
    binds: std::sync::atomic::AtomicU32,
    releases: std::sync::atomic::AtomicU32,
    destroyed: std::sync::atomic::AtomicBool,
    destroyed_on_build_thread: std::sync::atomic::AtomicBool,
}

impl Drop for Injected {
    fn drop(&mut self) {
        use std::sync::atomic::Ordering;
        // Destroying the context sets EGL thread state again: it must
        // not happen on the build's thread after `Bound` released it.
        let on_build = thread::current().name() == Some("top-shader-build");
        self.counts
            .destroyed_on_build_thread
            .store(on_build, Ordering::Relaxed);
        self.counts.destroyed.store(true, Ordering::Relaxed);
    }
}

impl top_gfx_gl::WindowContext for Injected {
    fn make_current(&self) -> Result<(), String> {
        use std::sync::atomic::Ordering;
        let bind = self.counts.binds.fetch_add(1, Ordering::Relaxed);
        assert!(self.panic_bind != Some(bind), "injected panic in a bind");
        if self.fail_bind.is_some_and(|from| bind >= from) {
            return Err("injected bind failure".into());
        }
        self.inner.make_current().map_err(|error| error.to_string())
    }
    fn release(&self) -> Result<(), String> {
        use std::sync::atomic::Ordering;
        self.counts.releases.fetch_add(1, Ordering::Relaxed);
        let released = self.inner.release().map_err(|error| error.to_string());
        if self.refuse_release {
            return Err("injected release failure".into());
        }
        released
    }
    fn proc_address(&self, name: &std::ffi::CStr) -> *const std::ffi::c_void {
        assert!(!self.panic_lookup, "injected panic in a GL lookup");
        self.inner.proc_address(name)
    }
    fn swap(&self) -> Result<(), String> {
        self.inner.swap().map_err(|error| error.to_string())
    }
}

/// Every way a build on a helper thread can end leaves GL released on
/// that thread, and says so, or says it could not. Each case below
/// that fails or panics before `detach` releases nothing without the
/// `Bound` guard, so its release count would be zero.
fn every_way_a_build_ends_releases_gl(window: &Window, size: [u32; 2]) {
    use super::{Builds, start_build};
    use std::convert::identity;
    use std::sync::{Arc, atomic::Ordering};
    use top_gfx_gl::{BuiltIn::Scanlines, WindowContext};
    // Independent switches of one injection each.
    #[allow(clippy::struct_excessive_bools)]
    struct Case {
        name: &'static str,
        fail_bind: Option<u32>,
        panic_bind: Option<u32>,
        panic_lookup: bool,
        refuse_release: bool,
        built: bool,
        released: bool,
    }
    let base = Case {
        name: "",
        fail_bind: None,
        panic_bind: None,
        panic_lookup: false,
        refuse_release: false,
        built: false,
        released: true,
    };
    let cases = [
        Case {
            name: "succeeds",
            built: true,
            ..base
        },
        Case {
            name: "fails to bind",
            fail_bind: Some(0),
            ..base
        },
        Case {
            name: "fails after binding",
            fail_bind: Some(1),
            ..base
        },
        Case {
            name: "panics in a GL lookup after binding",
            panic_lookup: true,
            ..base
        },
        Case {
            name: "panics while it compiles",
            panic_bind: Some(1),
            ..base
        },
        Case {
            name: "cannot confirm its release",
            refuse_release: true,
            built: true,
            released: false,
            ..base
        },
    ];
    drop(create_canvas(window, None).unwrap());
    for case in cases {
        let counts = Arc::new(Counts::default());
        // As the desktop does: the build and its main-thread owner hold
        // the only references to the context.
        let context: Arc<dyn WindowContext> = Arc::new(Injected {
            inner: top_platform_sdl::GlWindow::new(window).unwrap(),
            counts: Arc::clone(&counts),
            fail_bind: case.fail_bind,
            panic_bind: case.panic_bind,
            panic_lookup: case.panic_lookup,
            refuse_release: case.refuse_release,
        });
        let mut builds = Builds::default();
        builds.start(start_build("scanlines", context, Scanlines, size, identity));
        let result = loop {
            if let Some(result) = builds.poll() {
                break result;
            }
            thread::sleep(Duration::from_millis(1));
        };
        assert_eq!(
            result.is_ok(),
            case.built,
            "{}: {:?}",
            case.name,
            result.err()
        );
        // Settled: what it built is dropped here, on the main thread.
        drop(result);
        let safe = builds.finish(Duration::from_secs(20));
        assert_eq!(safe, case.released, "{}", case.name);
        assert!(
            counts.releases.load(Ordering::Relaxed) >= 1,
            "{}: GL was never released on the build's thread",
            case.name
        );
        assert!(counts.destroyed.load(Ordering::Relaxed), "{}", case.name);
        assert!(
            !counts.destroyed_on_build_thread.load(Ordering::Relaxed),
            "{}: the context was destroyed on the build's thread",
            case.name
        );
    }
}

fn picture(pixels: &[u8]) -> FrameRef<'_> {
    FrameRef {
        pixels,
        width: 16,
        height: 12,
        pitch: 64,
        format: PixelFormat::Xrgb8888,
        aspect: Ratio {
            numerator: 4,
            denominator: NonZeroU64::new(3).unwrap(),
        },
        field: None,
    }
}

/// Take the window as the desktop does: SDL's canvas first, released
/// before the preset's context is adopted.
fn take(window: &Window, preset: &'static str, size: [u32; 2]) -> GlScreen {
    let canvas = create_canvas(window, None).unwrap();
    drop(canvas);
    GlScreen::start(window, preset, size).unwrap()
}

fn scanlines_on_the_window(window: &Window, size: [u32; 2]) {
    let mut screen = take(window, "scanlines", size);
    assert!(screen.presenter.backend.caps().present);
    assert_eq!(screen.build_failure(), None);
    let pixels: Vec<u8> = (0..16 * 12)
        .flat_map(|_| 0x00c8_c8c8u32.to_ne_bytes())
        .collect();
    let mut bridge = UiBridge::default();
    let rect = Rect {
        x: 0,
        y: 0,
        width: size[0],
        height: size[1],
    };
    // Lose the drawable on the first frame (including the font atlas)
    // and again after a successful swap. Keep the same preset throughout.
    for empty in [true, false, true, false, false] {
        if empty {
            screen.presenter.backend.set_drawable_size([0, 0]);
        }
        let frame = empty_ui(&mut bridge, size);
        match screen.draw(
            size,
            Some(rect),
            frame,
            None,
            Some(picture(&pixels)),
            Duration::from_micros(16_683),
        ) {
            Drawn::Retry => assert!(empty),
            Drawn::Shown { notice, .. } => {
                assert!(!empty);
                assert_eq!(notice, None);
            }
            Drawn::Stop(message) => panic!("{message}"),
        }
        assert_eq!(screen.missing, u32::from(empty));
    }
    let ppm = screen.presenter.screenshot().unwrap();
    let rgb = &ppm[ppm.len() - (size[0] * size[1] * 3) as usize..];
    let rows: Vec<u32> = rgb
        .chunks(size[0] as usize * 3)
        .map(|row| row.iter().map(|&byte| u32::from(byte)).sum())
        .collect();
    assert!(rows.iter().any(|&row| row > 0), "{rows:?}");
    assert_ne!(
        rows.iter().min(),
        rows.iter().max(),
        "no scanlines: {rows:?}"
    );
    eprintln!("gl presenter on {}", screen.driver);

    screen.missing = super::MISSING_DRAWABLE_PASSES - 2;
    for last in [false, true] {
        screen.presenter.backend.set_drawable_size([0, 0]);
        let frame = empty_ui(&mut bridge, size);
        match screen.draw(size, None, frame, None, None, Duration::ZERO) {
            Drawn::Retry => assert!(!last),
            Drawn::Stop(reason) => {
                assert!(last && reason.contains("window surface is unavailable"));
            }
            Drawn::Shown { .. } => panic!("an empty drawable counted as shown"),
        }
    }
}

fn the_window_goes_from_sdl_to_gl_and_back(window: &Window, size: [u32; 2]) {
    use crate::presenter::Presenter;
    use top_gfx::{Loss, SurfaceConfig, Vsync};
    use top_gfx_sdl::SdlBackend;
    use top_platform_sdl::{RenderEvent, recover_renderer};
    let mut bridge = UiBridge::default();
    let mut sdl = Presenter::new(SdlBackend::default());
    sdl.backend
        .attach_window(create_canvas(window, None).unwrap());
    sdl.backend
        .configure_surface(&SurfaceConfig { size })
        .unwrap();
    let frame = empty_ui(&mut bridge, size);
    sdl.draw(size, None, frame, Vsync::Off, None, None).unwrap();

    sdl.backend.retire_surface();
    let mut screen = GlScreen::start(window, "scale2x", size).unwrap();
    bridge.reset_device(&mut screen.presenter.painter);
    let frame = empty_ui(&mut bridge, size);
    let field = Duration::from_micros(16_683);
    assert!(matches!(
        screen.draw(size, None, frame, None, None, field),
        Drawn::Shown { .. }
    ));

    drop(screen);
    sdl.backend.invalidate(Loss::Device);
    recover_renderer(window, &mut sdl.backend, RenderEvent::DeviceLost, None).unwrap();
    bridge.reset_device(&mut sdl.painter);
    let frame = empty_ui(&mut bridge, size);
    sdl.draw(size, None, frame, Vsync::Off, None, None).unwrap();
    sdl.backend.retire_surface();
}

/// The review's case: the context released just before a swap. SDL
/// refuses the swap, and the presenter stops with that reason instead
/// of counting the frame as shown.
fn a_refused_swap_stops_the_presenter(window: &Window, size: [u32; 2]) {
    use std::sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    };
    use top_gfx_gl::{BuiltIn, Preset, WindowContext};
    struct Releasing(top_platform_sdl::GlWindow, AtomicBool);
    impl WindowContext for Releasing {
        fn make_current(&self) -> Result<(), String> {
            self.0.make_current().map_err(|error| error.to_string())
        }
        fn release(&self) -> Result<(), String> {
            self.0.release().map_err(|error| error.to_string())
        }
        fn proc_address(&self, name: &std::ffi::CStr) -> *const std::ffi::c_void {
            self.0.proc_address(name)
        }
        fn swap(&self) -> Result<(), String> {
            if self.1.load(Ordering::Relaxed) {
                let _ = self.0.release();
            }
            self.0.swap().map_err(|error| error.to_string())
        }
    }
    drop(create_canvas(window, None).unwrap());
    let releasing = Arc::new(Releasing(
        top_platform_sdl::GlWindow::new(window).unwrap(),
        AtomicBool::new(false),
    ));
    let context: Arc<dyn WindowContext> = releasing.clone();
    let exit = super::Exit {
        held: AtomicBool::new(false),
    };
    let built = super::build(&context, &exit, Preset::BuiltIn(BuiltIn::Scanlines), size).unwrap();
    let mut screen = GlScreen::adopt(window, "scanlines", built).unwrap();
    let mut bridge = UiBridge::default();
    let field = Duration::from_micros(16_683);
    let frame = empty_ui(&mut bridge, size);
    assert!(matches!(
        screen.draw(size, None, frame, None, None, field),
        Drawn::Shown { .. }
    ));
    releasing.1.store(true, Ordering::Relaxed);
    let frame = empty_ui(&mut bridge, size);
    match screen.draw(size, None, frame, None, None, field) {
        Drawn::Stop(message) => {
            assert!(message.contains("did not show"), "{message}");
            assert!(message.contains("not been made current"), "{message}");
        }
        Drawn::Retry => panic!("a refused swap counted as an empty drawable"),
        Drawn::Shown { .. } => panic!("a refused swap counted as shown"),
    }
}
