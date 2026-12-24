// SPDX-License-Identifier: MPL-2.0
fn main() {
    // SDL rendering belongs to the main thread, including software surfaces.
    #[cfg(any(target_os = "linux", target_os = "windows", target_os = "macos"))]
    desktop::run();
}

#[cfg(any(target_os = "linux", target_os = "windows", target_os = "macos"))]
#[path = "support/scenes.rs"]
mod scenes;

#[cfg(any(target_os = "linux", target_os = "windows", target_os = "macos"))]
mod desktop {
    pub(super) fn run() {
        name_the_dummy_drivers();
        super::scenes::run(None);
        nothing_reached_a_display();
        println!(
            "SDL surface conformance passed: 12 source scenes, channel levels, 2 fractional scales, \
             mesh wrap modes and coverage, films, texture lifetime, surface lifecycle, two painter pages, painter device loss"
        );
    }

    use sdl3_sys::{
        init::{SDL_InitFlags, SDL_WasInit},
        video::SDL_GetCurrentVideoDriver,
    };
    /// Test doctrine T1. The surface renderer needs no video subsystem, so
    /// nothing here should ever ask for a driver. If something did, it
    /// would get the one that has no display and no audio device, whatever
    /// `SDL_VIDEODRIVER` and `SDL_AUDIODRIVER` say in the environment.
    fn name_the_dummy_drivers() {
        for hint in ["SDL_VIDEO_DRIVER", "SDL_AUDIO_DRIVER"] {
            assert!(sdl3::hint::set_with_priority(
                hint,
                "dummy",
                &sdl3::hint::Hint::Override
            ));
            assert_eq!(sdl3::hint::get(hint).as_deref(), Some("dummy"));
        }
        // The static library built from the pinned source, not an installed SDL.
        let linked = sdl3::version::version();
        assert_eq!((linked.major, linked.minor, linked.patch), (3, 4, 22));
    }
    fn nothing_reached_a_display() {
        // SAFETY: both calls read SDL's global state and take no pointer.
        let (live, driver) = unsafe {
            (
                SDL_WasInit(SDL_InitFlags::default()),
                SDL_GetCurrentVideoDriver(),
            )
        };
        assert_eq!(
            live,
            SDL_InitFlags::default(),
            "an SDL subsystem was initialised"
        );
        assert!(driver.is_null(), "a video driver was started");
    }
}
