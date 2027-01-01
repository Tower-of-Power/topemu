// SPDX-License-Identifier: MPL-2.0
//! SDL desktop devices. Pump and apply UI frames on the SDL main thread.
#![cfg(any(target_os = "linux", target_os = "windows", target_os = "macos"))]
#![deny(unsafe_code)]

mod accessibility;
mod audio;
#[cfg(target_os = "macos")]
#[allow(unsafe_code)]
mod cocoa_gl;
mod controls;
#[cfg(target_os = "macos")]
pub use cocoa_gl::{CocoaDrawable, GlWindow};
mod events;
mod ime;
mod pad_router;

#[cfg(target_os = "linux")]
pub use accessibility::AtSpi;
pub use accessibility::{AccessibilityAdapter, NoAccessibility, WindowBounds};
#[cfg(target_os = "linux")]
pub type DesktopAccessibility = AtSpi;
#[cfg(not(target_os = "linux"))]
pub type DesktopAccessibility = NoAccessibility;
pub use audio::{
    CddaStream, OutputChoice, SdlAudio, SdlAudioDevice, SdlAudioOutput, SdlEditorAudio,
    active_audio_driver, audio_drivers, playback_devices, prefer_audio_driver, switch_audio_driver,
};
pub use controls::SdlInput;
pub use events::{
    PumpEvents, RenderEvent, SdlPlatform, clipboard, key_label, pad_navigation, set_clipboard,
    ui_key_for_usage,
};
pub use ime::text_input_area;
pub use sdl3::gamepad::Button as PadButton;

use std::{
    ffi::CStr,
    io,
    path::PathBuf,
    sync::atomic::{AtomicU64, Ordering},
};

static WINDOW_ATTEMPTS: AtomicU64 = AtomicU64::new(0);
static AUDIO_ATTEMPTS: AtomicU64 = AtomicU64::new(0);

/// Attach a GUI-subsystem process to its parent's console, if available.
/// Call this before writing command-line output.
#[cfg(windows)]
#[allow(unsafe_code)]
pub fn attach_parent_console() {
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn AttachConsole(process_id: u32) -> i32;
    }

    const ATTACH_PARENT_PROCESS: u32 = u32::MAX;
    // SAFETY: AttachConsole takes a process ID by value and requires no pointers.
    unsafe { AttachConsole(ATTACH_PARENT_PROCESS) };
}

/// The operating system's configured Documents folder (including Windows redirection).
#[must_use]
#[allow(unsafe_code)]
pub fn documents_folder() -> Option<PathBuf> {
    use sdl3_sys::filesystem::{SDL_FOLDER_DOCUMENTS, SDL_GetUserFolder};
    // SAFETY: SDL accepts this folder on any thread. It can return null on
    // hosts without an XDG Documents directory.
    let path = unsafe { SDL_GetUserFolder(SDL_FOLDER_DOCUMENTS) };
    if path.is_null() {
        return None;
    }
    // SAFETY: SDL owns the non-null, NUL-terminated string. Copy it immediately.
    unsafe { CStr::from_ptr(path) }
        .to_str()
        .ok()
        .map(PathBuf::from)
}

/// Local calendar time for a screenshot filename.
///
/// # Errors
/// Returns the platform error if the local clock cannot be read.
#[allow(unsafe_code)]
pub fn screenshot_timestamp() -> io::Result<String> {
    use sdl3_sys::time::{SDL_DateTime, SDL_GetCurrentTime, SDL_TimeToDateTime};
    let mut ticks = 0;
    let mut date = SDL_DateTime::default();
    // SAFETY: both calls write to live stack values of the specified SDL types.
    if !unsafe {
        SDL_GetCurrentTime(&raw mut ticks) && SDL_TimeToDateTime(ticks, &raw mut date, true)
    } {
        return Err(io::Error::other(sdl3::get_error()));
    }
    Ok(format!(
        "{:04}-{:02}-{:02} {:02}-{:02}-{:02}",
        date.year, date.month, date.day, date.hour, date.minute, date.second
    ))
}

/// The host's local calendar at one instant, read once.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct LocalClock {
    /// Seconds since the Unix epoch.
    pub unix_seconds: u64,
    pub year: i32,
    /// 1 to 12.
    pub month: u8,
    /// 1 to 31.
    pub day: u8,
    pub hour: u8,
    pub minute: u8,
    pub second: u8,
    /// 0 is Sunday.
    pub weekday: u8,
}

/// The local calendar now, as the operating system reports it.
///
/// # Errors
/// Returns the platform error if the local clock cannot be read.
#[allow(unsafe_code)]
pub fn local_clock() -> io::Result<LocalClock> {
    use sdl3_sys::time::{SDL_DateTime, SDL_GetCurrentTime, SDL_TimeToDateTime};
    let mut ticks = 0;
    let mut date = SDL_DateTime::default();
    // SAFETY: both calls write to live stack values of the specified SDL types.
    if !unsafe {
        SDL_GetCurrentTime(&raw mut ticks) && SDL_TimeToDateTime(ticks, &raw mut date, true)
    } {
        return Err(io::Error::other(sdl3::get_error()));
    }
    let small = |value: i32| u8::try_from(value).unwrap_or(0);
    Ok(LocalClock {
        unix_seconds: u64::try_from(ticks / 1_000_000_000).unwrap_or(0),
        year: date.year,
        month: small(date.month),
        day: small(date.day),
        hour: small(date.hour),
        minute: small(date.minute),
        second: small(date.second),
        weekday: small(date.day_of_week),
    })
}

/// Calls to the shell's window and playback-device constructors, including failures.
#[must_use]
pub fn device_creation_attempts() -> [u64; 2] {
    [
        WINDOW_ATTEMPTS.load(Ordering::Relaxed),
        AUDIO_ATTEMPTS.load(Ordering::Relaxed),
    ]
}

/// The dummy video and audio subsystems of a headless run. It hands out no
/// subsystem handle, so the run cannot build a window or open a playback
/// device through it.
pub struct Headless {
    _audio: AudioSubsystem,
    _video: VideoSubsystem,
    _sdl: Sdl,
}

impl Headless {
    /// Windows that SDL itself reports as open, whoever created them.
    #[must_use]
    #[allow(unsafe_code)]
    pub fn open_windows(&self) -> u64 {
        let mut count = 0;
        // SAFETY: the video subsystem is alive while `self` is, the call is
        // on the thread that initialised it, and SDL allocates the returned
        // array, which is freed here and never read.
        unsafe {
            let windows = sdl3_sys::video::SDL_GetWindows(&raw mut count);
            sdl3_sys::stdinc::SDL_free(windows.cast());
        }
        u64::try_from(count).unwrap_or(u64::MAX)
    }
}

/// Initialize and verify the dummy video and audio subsystems without opening
/// a window or playback device. SDL hints override the parent environment.
///
/// # Errors
/// Returns an error if SDL cannot select both dummy drivers.
pub fn init_headless() -> io::Result<Headless> {
    use sdl3::hint::{Hint, set_with_priority};
    for hint in ["SDL_VIDEO_DRIVER", "SDL_AUDIO_DRIVER"] {
        sdl_ok(set_with_priority(hint, "dummy", &Hint::Override))?;
    }
    let sdl = init()?;
    let video = sdl.video().map_err(io::Error::other)?;
    let audio = sdl.audio().map_err(io::Error::other)?;
    if video.current_video_driver() != "dummy" || audio.current_audio_driver() != "dummy" {
        return Err(io::Error::other(
            "headless requires SDL dummy video and audio",
        ));
    }
    Ok(Headless {
        _audio: audio,
        _video: video,
        _sdl: sdl,
    })
}

/// SDL with its `offscreen` video driver: a window is an EGL pbuffer that
/// no display shows, so the `gl` presenter can be tested and measured
/// without opening a window (Q88). Audio is SDL's `dummy`.
///
/// # Errors
/// SDL has no offscreen driver, or cannot start it.
pub fn init_offscreen() -> io::Result<(Sdl, VideoSubsystem)> {
    use sdl3::hint::{Hint, set_with_priority};
    sdl_ok(set_with_priority(
        "SDL_VIDEO_DRIVER",
        "offscreen",
        &Hint::Override,
    ))?;
    sdl_ok(set_with_priority(
        "SDL_AUDIO_DRIVER",
        "dummy",
        &Hint::Override,
    ))?;
    let sdl = init()?;
    let video = sdl.video().map_err(io::Error::other)?;
    if video.current_video_driver() != "offscreen" {
        return Err(io::Error::other("SDL did not start its offscreen driver"));
    }
    Ok((sdl, video))
}

/// Open the OS file chooser. SDL delivers its result asynchronously.
///
/// # Errors
/// Returns errors initiating the dialog.
pub fn choose_rom(
    window: &Window,
    finished: impl FnOnce(io::Result<Option<PathBuf>>) + Send + 'static,
) -> io::Result<()> {
    choose_file(
        window,
        &[sdl3::dialog::DialogFileFilter {
            name: "Games and disc playlists",
            pattern: "bin;md;gen;smd;sms;gg;gb;gbc;cgb;sgb;gba;agb;lnx;lyx;o;sfc;smc;swc;fig;nes;unf;unif;fds;qd;cue;iso;chd;m3u;mmi;ex;huexe;zip;7z;rar",
        }],
        finished,
    )
}

/// Resize the desktop window to `[width, height]` logical points unless it is
/// currently maximized or minimized.
///
/// # Errors
/// Returns an error if SDL rejects the requested dimensions.
pub fn set_window_size(window: &Window, [width, height]: [u32; 2]) -> io::Result<()> {
    if window.is_maximized() || window.is_minimized() {
        return Ok(());
    }
    window
        .clone()
        .set_size(width, height)
        .map_err(io::Error::other)
}

/// Choose a soundtrack CUE for a cartridge.
///
/// # Errors
/// Returns errors initiating the dialog.
pub fn choose_cue(
    window: &Window,
    finished: impl FnOnce(io::Result<Option<PathBuf>>) + Send + 'static,
) -> io::Result<()> {
    choose_file(
        window,
        &[sdl3::dialog::DialogFileFilter {
            name: "Companion disc",
            pattern: "cue",
        }],
        finished,
    )
}

/// Choose a physical companion disc supported by the streaming importer.
///
/// # Errors
/// Returns errors initiating the dialog.
pub fn choose_disc(
    window: &Window,
    finished: impl FnOnce(io::Result<Option<PathBuf>>) + Send + 'static,
) -> io::Result<()> {
    choose_file(
        window,
        &[sdl3::dialog::DialogFileFilter {
            name: "Companion disc",
            pattern: "cue;iso;chd",
        }],
        finished,
    )
}

/// Choose a Mega CD image or a playlist for a 32X cartridge.
///
/// # Errors
/// Returns errors initiating the dialog.
pub fn choose_disc_set(
    window: &Window,
    finished: impl FnOnce(io::Result<Option<PathBuf>>) + Send + 'static,
) -> io::Result<()> {
    choose_file(
        window,
        &[sdl3::dialog::DialogFileFilter {
            name: "Mega CD discs and playlists",
            pattern: "cue;iso;chd;m3u",
        }],
        finished,
    )
}

/// Open the OS file chooser without an extension filter.
///
/// # Errors
/// Returns errors initiating the dialog.
pub fn choose_firmware(
    window: &Window,
    finished: impl FnOnce(io::Result<Option<PathBuf>>) + Send + 'static,
) -> io::Result<()> {
    choose_file(window, &[], finished)
}

/// Choose a PNG picture with the native file picker.
/// # Errors
/// Returns an error initiating the dialog.
pub fn choose_picture(
    window: &Window,
    finished: impl FnOnce(io::Result<Option<PathBuf>>) + Send + 'static,
) -> io::Result<()> {
    choose_file(
        window,
        &[sdl3::dialog::DialogFileFilter {
            name: "PNG",
            pattern: "png",
        }],
        finished,
    )
}

/// Choose an IPS, BPS, UPS or xdelta patch, or a ZIP that holds one, with the
/// native file picker.
/// # Errors
/// Returns an error initiating the dialog.
pub fn choose_patch(
    window: &Window,
    finished: impl FnOnce(io::Result<Option<PathBuf>>) + Send + 'static,
) -> io::Result<()> {
    choose_file(
        window,
        &[sdl3::dialog::DialogFileFilter {
            name: "IPS, BPS, UPS, xdelta, ZIP",
            pattern: "ips;bps;ups;xdelta;xdelta3;vcdiff;zip",
        }],
        finished,
    )
}

/// Choose a pack: a zip, or the `pack.toml` of a folder.
/// # Errors
/// Returns an error initiating the dialog.
pub fn choose_pack(
    window: &Window,
    finished: impl FnOnce(io::Result<Option<PathBuf>>) + Send + 'static,
) -> io::Result<()> {
    choose_file(
        window,
        &[sdl3::dialog::DialogFileFilter {
            name: "pack.toml, ZIP",
            pattern: "toml;zip",
        }],
        finished,
    )
}

/// Choose a tracker project with the native file picker.
/// # Errors
/// Returns an error initiating the dialog.
pub fn choose_song(
    window: &Window,
    finished: impl FnOnce(io::Result<Option<PathBuf>>) + Send + 'static,
) -> io::Result<()> {
    choose_file(
        window,
        &[sdl3::dialog::DialogFileFilter {
            name: "TopEmu song",
            pattern: "topsong",
        }],
        finished,
    )
}

/// Choose a movie file with the native file picker.
/// # Errors
/// Returns an error initiating the dialog.
pub fn choose_movie(
    window: &Window,
    finished: impl FnOnce(io::Result<Option<PathBuf>>) + Send + 'static,
) -> io::Result<()> {
    choose_file(
        window,
        &[sdl3::dialog::DialogFileFilter {
            name: "TopEmu movie",
            pattern: "topmovie",
        }],
        finished,
    )
}

/// Choose a shader preset file.
/// # Errors
/// Returns an error initiating the dialog.
pub fn choose_shader_preset(
    window: &Window,
    finished: impl FnOnce(io::Result<Option<PathBuf>>) + Send + 'static,
) -> io::Result<()> {
    choose_file(
        window,
        &[sdl3::dialog::DialogFileFilter {
            name: "Slang shader preset",
            pattern: "slangp",
        }],
        finished,
    )
}

/// Choose a PCM WAV for the tracker DAC.
/// # Errors
/// Returns an error initiating the dialog.
pub fn choose_wav(
    window: &Window,
    finished: impl FnOnce(io::Result<Option<PathBuf>>) + Send + 'static,
) -> io::Result<()> {
    choose_file(
        window,
        &[sdl3::dialog::DialogFileFilter {
            name: "PCM WAV",
            pattern: "wav",
        }],
        finished,
    )
}

fn choose_file(
    window: &Window,
    filters: &[sdl3::dialog::DialogFileFilter],
    finished: impl FnOnce(io::Result<Option<PathBuf>>) + Send + 'static,
) -> io::Result<()> {
    use sdl3::dialog::{DialogError, show_open_file_dialog};
    show_open_file_dialog(
        filters,
        None::<PathBuf>,
        false,
        window,
        Box::new(move |result, _| {
            finished(match result {
                Ok(paths) => Ok(paths.into_iter().next()),
                Err(DialogError::Canceled) => Ok(None),
                Err(error) => Err(io::Error::other(error.to_string())),
            });
        }),
    )
    .map_err(|error| io::Error::other(error.to_string()))
}

/// Choose a destination with SDL's asynchronous native Save As dialog.
/// # Errors
/// Returns an error initiating the dialog.
pub fn choose_export(
    window: &Window,
    name: &str,
    extension: &str,
    finished: impl FnOnce(io::Result<Option<PathBuf>>) + Send + 'static,
) -> io::Result<()> {
    use sdl3::dialog::{DialogError, DialogFileFilter, show_save_file_dialog};
    show_save_file_dialog(
        &[DialogFileFilter {
            name: "Export",
            pattern: extension,
        }],
        Some(PathBuf::from(name)),
        window,
        Box::new(move |result, _| {
            finished(match result {
                Ok(paths) => Ok(paths.into_iter().next()),
                Err(DialogError::Canceled) => Ok(None),
                Err(error) => Err(io::Error::other(error.to_string())),
            });
        }),
    )
    .map_err(|error| io::Error::other(error.to_string()))
}

/// Open the OS folder chooser for several library folders.
/// SDL delivers the result asynchronously; an empty list is a cancel, and
/// a failure to show the dialog arrives as an error.
pub fn choose_folders(
    window: &Window,
    finished: impl FnOnce(io::Result<Vec<PathBuf>>) + Send + 'static,
) {
    pick_folders(window, true, finished);
}

/// Open the OS folder chooser for a single folder.
pub fn choose_folder(
    window: &Window,
    finished: impl FnOnce(io::Result<Option<PathBuf>>) + Send + 'static,
) {
    pick_folders(window, false, move |result| {
        finished(result.map(|paths| paths.into_iter().next()));
    });
}

fn pick_folders(
    window: &Window,
    allow_many: bool,
    finished: impl FnOnce(io::Result<Vec<PathBuf>>) + Send + 'static,
) {
    use sdl3::dialog::{DialogError, show_open_folder_dialog};
    show_open_folder_dialog(
        None::<PathBuf>,
        allow_many,
        window,
        Box::new(move |result, _| {
            finished(match result {
                Ok(paths) => Ok(paths),
                Err(DialogError::Canceled) => Ok(Vec::new()),
                Err(error) => Err(io::Error::other(error.to_string())),
            });
        }),
    );
}

/// Open a URL requested through the UI.
///
/// # Errors
/// Returns SDL's launch error.
pub fn open_url(url: &str) -> io::Result<()> {
    sdl3::url::open_url(url).map_err(io::Error::other)
}

/// Read SDL's current state, including native window-manager transitions.
#[must_use]
pub fn is_fullscreen(window: &Window) -> bool {
    window.fullscreen_state() != sdl3::video::FullscreenType::Off
}

/// A window the player can see, including transitions outside our event pump.
#[must_use]
pub fn is_visible(window: &Window) -> bool {
    use sdl3::video::WindowFlags;
    !WindowFlags::from(window.window_flags())
        .intersects(WindowFlags::MINIMIZED | WindowFlags::HIDDEN | WindowFlags::OCCLUDED)
}

/// Toggle desktop fullscreen on the shared SDL window.
///
/// # Errors
/// Returns the window system error if SDL refuses the transition.
pub fn toggle_fullscreen(window: &Window) -> std::io::Result<()> {
    window
        .clone()
        .set_fullscreen(!is_fullscreen(window))
        .map_err(std::io::Error::other)
}

pub use sdl3::{AudioSubsystem, Sdl, VideoSubsystem, render::WindowCanvas, video::Window};
use top_activity::activity;
use top_gfx::{GfxBackend, Loss, SurfaceConfig};
use top_gfx_sdl::SdlBackend;
use top_ui::UiInput;

fn sdl_error() -> io::Error {
    io::Error::other(sdl3::get_error())
}

fn sdl_ok(ok: bool) -> io::Result<()> {
    ok.then_some(()).ok_or_else(sdl_error)
}

/// Make the windows of this process appear without taking the focus. Call it
/// before [`init`], in a process that shows something beside the main program.
pub fn stay_in_background() {
    // Showing a window does not activate it.
    sdl3::hint::set("SDL_WINDOW_ACTIVATE_WHEN_SHOWN", "0");
    // macOS: SDL does not make the process a regular app or activate it.
    sdl3::hint::set("SDL_MAC_BACKGROUND_APP", "1");
}

/// Keep this process out of the Dock and the application switcher. Its
/// windows still take clicks and keys. Call it after [`init`].
#[cfg(target_os = "macos")]
#[allow(unsafe_code)]
pub fn become_accessory() {
    use objc2::{class, msg_send, runtime::AnyObject};
    // NSApplicationActivationPolicyAccessory.
    const ACCESSORY: isize = 1;
    // SAFETY: SDL runs on the main thread, where NSApplication belongs. The
    // shared application lives as long as the process, and the policy is a
    // plain integer.
    unsafe {
        let app: *mut AnyObject = msg_send![class!(NSApplication), sharedApplication];
        let _: bool = msg_send![app, setActivationPolicy: ACCESSORY];
    }
}

/// Open a window at the top left of the main display, beside the centred
/// main window rather than under it.
///
/// # Errors
/// Returns an error if SDL cannot create the window.
pub fn create_side_window(
    video: &VideoSubsystem,
    title: &str,
    size: [u32; 2],
) -> io::Result<Window> {
    use sdl3::video::WindowPos;
    let mut window = create_window(video, title, size, true)?;
    // Best effort: Wayland places windows itself.
    if let Ok(area) = video
        .get_primary_display()
        .and_then(|display| display.get_usable_bounds())
    {
        window.set_position(
            WindowPos::Positioned(area.x() + 24),
            WindowPos::Positioned(area.y() + 48),
        );
    }
    sdl_ok(window.show())?;
    Ok(window)
}

/// Initialize the SDL context on the main thread. The desktop shell can
/// obtain its video and audio subsystems from this context.
///
/// # Errors
/// Returns an error if SDL cannot initialize or another thread owns SDL.
pub fn init() -> io::Result<Sdl> {
    sdl3::init().map_err(io::Error::other)
}

/// Wake the desktop event pump after a worker posts a result.
///
/// # Errors
/// Returns an error if SDL cannot allocate a user event.
#[allow(unsafe_code)]
pub fn repaint_waker(sdl: &Sdl) -> io::Result<impl Fn() + Send + Sync + 'static> {
    let events = sdl.event().map_err(io::Error::other)?;
    // SDL is initialized on the main thread. This event carries no pointers
    // to data with a lifetime the receiving event pump would need to manage.
    let type_ = unsafe { events.register_event() }.map_err(io::Error::other)?;
    let sender = events.event_sender();
    Ok(move || {
        let _ = sender.push_event(sdl3::event::Event::User {
            timestamp: 0,
            window_id: 0,
            type_,
            code: 0,
            data1: std::ptr::null_mut(),
            data2: std::ptr::null_mut(),
        });
    })
}

/// Create the shell's high-density, resizable desktop window.
///
/// # Errors
/// Returns an error if SDL cannot create the window.
pub fn create_window(
    video: &VideoSubsystem,
    title: &str,
    [width, height]: [u32; 2],
    hidden: bool,
) -> io::Result<Window> {
    WINDOW_ATTEMPTS.fetch_add(1, Ordering::Relaxed);
    let mut builder = video.window(title, width, height);
    builder.resizable().high_pixel_density();
    if hidden {
        builder.hidden();
    }
    builder.build().map_err(io::Error::other)
}

/// Set a window icon from tightly packed RGBA8 pixels.
///
/// # Errors
/// Returns an error for invalid pixel dimensions or if SDL cannot set the icon.
pub fn set_window_icon(
    window: &mut Window,
    [width, height]: [u32; 2],
    pixels: &mut [u8],
) -> io::Result<()> {
    let pitch = width
        .checked_mul(4)
        .ok_or_else(|| io::Error::other("Window icon is too wide"))?;
    let byte_len = u64::from(pitch) * u64::from(height);
    if width == 0 || height == 0 || usize::try_from(byte_len) != Ok(pixels.len()) {
        return Err(io::Error::other(
            "Window icon dimensions do not match its pixels",
        ));
    }
    let surface = sdl3::surface::Surface::from_data(
        pixels,
        width,
        height,
        pitch,
        sdl3::pixels::PixelFormat::RGBA32,
    )
    .map_err(io::Error::other)?;
    if !window.set_icon(&surface) {
        return Err(io::Error::other(sdl3::get_error()));
    }
    Ok(())
}

/// An OpenGL 3.3 core context on the shell's window, for the `gl`
/// presenter (Q88). It is current on no thread when made. On the main
/// thread it is made current with the window, and swaps there; on another
/// thread it is made current without a surface, through SDL's own EGL
/// display, so that a preset compiles there while the window shows SDL's
/// canvas (review of reference 337). The window must outlive it and have no canvas
/// while the main thread draws with it.
#[cfg(not(target_os = "macos"))]
pub struct GlWindow {
    window: *mut sdl3_sys::video::SDL_Window,
    context: sdl3_sys::video::SDL_GLContext,
    egl_display: *mut std::ffi::c_void,
    egl_make_current: EglMakeCurrent,
    egl_release_thread: Option<unsafe extern "C" fn() -> u32>,
}

#[cfg(not(target_os = "macos"))]
type EglMakeCurrent = unsafe extern "C" fn(
    *mut std::ffi::c_void,
    *mut std::ffi::c_void,
    *mut std::ffi::c_void,
    *mut std::ffi::c_void,
) -> u32;

// SAFETY: the handles are plain pointers to SDL and EGL objects. Off the
// main thread only the EGL entry point and SDL's GL procedure lookup are
// used, both of which may be called from any thread; the main thread does
// everything else. A context is current on one thread at a time, which
// the owner's protocol keeps (`top-app` hands the context over by value).
#[cfg(not(target_os = "macos"))]
#[allow(unsafe_code)]
unsafe impl Send for GlWindow {}
// SAFETY: as for `Send`; no method mutates the handles.
#[cfg(not(target_os = "macos"))]
#[allow(unsafe_code)]
unsafe impl Sync for GlWindow {}

#[cfg(not(target_os = "macos"))]
impl GlWindow {
    /// Create the context, and leave it current nowhere. Call on the main
    /// thread, while SDL's canvas may still own the window.
    ///
    /// # Errors
    /// The window or video driver has no OpenGL, the driver has no 3.3 core
    /// context, or SDL's OpenGL is not EGL (as on X11 with GLX).
    #[allow(unsafe_code)]
    pub fn new(window: &Window) -> io::Result<Self> {
        use sdl3_sys::video::{
            SDL_EGL_GetCurrentDisplay, SDL_EGL_GetProcAddress, SDL_GL_CreateContext,
            SDL_GL_DestroyContext, SDL_GL_MakeCurrent, SDL_GL_SetSwapInterval,
        };
        let attributes = window.subsystem().gl_attr();
        attributes.set_context_profile(sdl3::video::GLProfile::Core);
        attributes.set_context_version(3, 3);
        let raw = window.raw();
        // SAFETY: the window is live and this is the main thread. A new
        // context is current on this thread until released below.
        unsafe {
            let context = SDL_GL_CreateContext(raw);
            if context.is_null() {
                return Err(sdl_error());
            }
            // A swap waits for nothing until the presenter asks for it.
            let _ = SDL_GL_SetSwapInterval(0);
            let egl_display = SDL_EGL_GetCurrentDisplay();
            let egl_make_current = SDL_EGL_GetProcAddress(c"eglMakeCurrent".as_ptr());
            let egl_release_thread = SDL_EGL_GetProcAddress(c"eglReleaseThread".as_ptr());
            let _ = SDL_GL_MakeCurrent(raw, std::ptr::null_mut());
            let Some(egl_make_current) = egl_make_current.filter(|_| !egl_display.is_null()) else {
                let _ = SDL_GL_DestroyContext(context);
                return Err(io::Error::other(
                    "the video driver's OpenGL is not EGL, so a shader cannot compile off the main thread",
                ));
            };
            Ok(Self {
                window: raw,
                context,
                egl_display: egl_display.cast(),
                egl_make_current: std::mem::transmute::<unsafe extern "C" fn(), EglMakeCurrent>(
                    egl_make_current,
                ),
                egl_release_thread: egl_release_thread.map(|entry| {
                    std::mem::transmute::<unsafe extern "C" fn(), unsafe extern "C" fn() -> u32>(
                        entry,
                    )
                }),
            })
        }
    }

    /// Make the context current on this thread: with the window on the
    /// main thread, without a surface elsewhere.
    ///
    /// # Errors
    /// SDL or EGL refused.
    #[allow(unsafe_code)]
    pub fn make_current(&self) -> io::Result<()> {
        // SAFETY: the handles are live (see the type), and the context is
        // current on no other thread by the owner's protocol.
        unsafe {
            if sdl3_sys::init::SDL_IsMainThread() {
                sdl_ok(sdl3_sys::video::SDL_GL_MakeCurrent(
                    self.window,
                    self.context,
                ))
            } else if (self.egl_make_current)(
                self.egl_display,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                self.context.cast(),
            ) == 0
            {
                Err(io::Error::other(
                    "eglMakeCurrent refused the shader context",
                ))
            } else {
                Ok(())
            }
        }
    }

    /// Leave the context current on no thread. Off the main thread this also
    /// releases the thread's EGL state, so that nothing the thread does as
    /// it exits reaches EGL (review of reference 337).
    ///
    /// # Errors
    /// SDL or EGL refused, or EGL has no `eglReleaseThread`: the thread may
    /// still hold EGL state, and the caller must not let SDL tear EGL down.
    #[allow(unsafe_code)]
    pub fn release(&self) -> io::Result<()> {
        // SAFETY: as for `make_current`; releasing is always allowed.
        unsafe {
            if sdl3_sys::init::SDL_IsMainThread() {
                return sdl_ok(sdl3_sys::video::SDL_GL_MakeCurrent(
                    self.window,
                    std::ptr::null_mut(),
                ));
            }
            if (self.egl_make_current)(
                self.egl_display,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                std::ptr::null_mut(),
            ) == 0
            {
                return Err(io::Error::other(
                    "eglMakeCurrent did not release the shader context",
                ));
            }
            match self.egl_release_thread {
                Some(release_thread) if release_thread() != 0 => Ok(()),
                Some(_) => Err(io::Error::other("eglReleaseThread failed")),
                None => Err(io::Error::other("EGL has no eglReleaseThread")),
            }
        }
    }

    /// A GL entry point, or null.
    #[must_use]
    #[allow(unsafe_code)]
    pub fn proc_address(&self, name: &CStr) -> *const std::ffi::c_void {
        // SAFETY: a lookup by a valid C string; any thread may call it.
        unsafe { sdl3_sys::video::SDL_GL_GetProcAddress(name.as_ptr()) }
            .map_or(std::ptr::null(), |entry| entry as *const std::ffi::c_void)
    }

    /// Show the window's default framebuffer. On the main thread only.
    ///
    /// # Errors
    /// SDL could not swap, for example because the context is not current
    /// with the window.
    #[allow(unsafe_code)]
    pub fn swap(&self) -> io::Result<()> {
        // SAFETY: the window is live; SDL checks the current context.
        sdl_ok(unsafe { sdl3_sys::video::SDL_GL_SwapWindow(self.window) })
    }

    /// Ask that a swap wait for `interval` display refreshes, and return
    /// the interval SDL then reports. A video driver can grant less. On the
    /// main thread only, with the context current.
    ///
    /// # Errors
    /// SDL refused the interval or cannot report it.
    #[allow(unsafe_code)]
    pub fn set_swap_interval(&self, interval: i32) -> io::Result<i32> {
        let mut granted = 0;
        // SAFETY: SDL checks the current context, and writes one integer.
        unsafe {
            sdl_ok(sdl3_sys::video::SDL_GL_SetSwapInterval(interval))?;
            sdl_ok(sdl3_sys::video::SDL_GL_GetSwapInterval(&raw mut granted))?;
        }
        Ok(granted)
    }
}

#[cfg(not(target_os = "macos"))]
impl Drop for GlWindow {
    #[allow(unsafe_code)]
    fn drop(&mut self) {
        // SAFETY: the context is live and, by the owner's protocol, current
        // at most on this thread; SDL releases it first if so.
        unsafe {
            let _ = sdl3_sys::video::SDL_GL_DestroyContext(self.context);
        }
    }
}

/// Create a canvas while the shell retains ownership of its window.
///
/// # Errors
/// Returns an error if SDL cannot create the requested renderer.
#[allow(unsafe_code)]
pub fn create_canvas(window: &Window, renderer: Option<&CStr>) -> io::Result<WindowCanvas> {
    // SAFETY: this is another ref-counted handle to the same live window on
    // the SDL main thread. The canvas retains it for its entire lifetime.
    let handle = unsafe { Window::from_ref(window.context()) };
    let canvas = sdl3::render::create_renderer(handle, renderer).map_err(io::Error::other)?;
    match configure_vsync(&canvas) {
        Ok(0) => {}
        Ok(interval) => {
            eprintln!("topemu: renderer started with vsync interval {interval}");
            activity!(
                Info,
                Video,
                "Renderer started with vsync interval {interval}"
            );
        }
        Err(error) => {
            eprintln!("topemu: renderer vsync unavailable: {error}");
            activity!(Warn, Video, "Renderer vsync unavailable: {error}");
        }
    }
    Ok(canvas)
}

/// Select and read back the canvas's vsync mode. The timer-paced runtime
/// uses the renderer's unthrottled mode.
#[allow(unsafe_code)]
fn configure_vsync(canvas: &WindowCanvas) -> io::Result<i32> {
    use sdl3_sys::render::{SDL_GetRenderVSync, SDL_RENDERER_VSYNC_DISABLED, SDL_SetRenderVSync};
    let mut actual = 0;
    // SAFETY: the live canvas and both calls belong to the SDL main thread.
    unsafe {
        let _ = SDL_SetRenderVSync(canvas.raw(), SDL_RENDERER_VSYNC_DISABLED);
        sdl_ok(SDL_GetRenderVSync(canvas.raw(), &raw mut actual))?;
    }
    Ok(actual)
}

/// Fixed refresh rate reported for the display containing this window.
#[must_use]
pub fn display_refresh(window: &Window) -> Option<top_gfx::Ratio> {
    let mode = window.get_display().ok()?.get_mode().ok()?;
    Some(top_gfx::Ratio {
        numerator: u64::try_from(mode.refresh_rate_numerator).ok()?,
        denominator: u64::try_from(mode.refresh_rate_denominator)
            .ok()?
            .try_into()
            .ok()?,
    })
}

#[must_use]
pub fn ui_input(window: &Window, time: f64) -> UiInput {
    let (width, height) = window.size_in_pixels();
    UiInput {
        size: [width, height],
        scale: window.display_scale(),
        time,
        focused: window.has_input_focus(),
    }
}

/// Recover this window's SDL surface between frames. The backend retains
/// its CPU copies of textures and uploads them again as needed.
///
/// # Errors
/// Returns errors creating a canvas or configuring its surface. After a
/// failed replacement, call again with `DeviceLost` to retry.
pub fn recover_renderer(
    window: &Window,
    backend: &mut SdlBackend,
    event: RenderEvent,
    renderer: Option<&CStr>,
) -> io::Result<()> {
    match event {
        RenderEvent::TargetsReset | RenderEvent::DeviceReset => backend.invalidate(Loss::Surface),
        RenderEvent::DeviceLost => {
            backend.retire_surface();
            backend.attach_window(create_canvas(window, renderer)?);
        }
    }
    let (width, height) = window.size_in_pixels();
    backend
        .configure_surface(&SurfaceConfig {
            size: [width, height],
        })
        .map_err(io::Error::other)
}
