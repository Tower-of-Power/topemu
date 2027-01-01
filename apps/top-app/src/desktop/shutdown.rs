// SPDX-License-Identifier: MPL-2.0
//! The one way out of the desktop (review of reference 337). Whatever ends the event
//! loop, a Quit, a closed window, a signal SDL turns into a Quit, an error,
//! or a panic in the loop or in an egui callback, and whatever happens when
//! the game is closed, the same sequence follows:
//!
//! 1. the game is closed, which writes its save RAM;
//! 2. every shader build is settled ([`Shutdown::settle_builds`]);
//! 3. the window's presenters let go of it;
//! 4. SDL is torn down only if every build ended and released GL;
//!    otherwise the process leaves without tearing SDL down under it, and
//!    what the main thread owns for a running build is kept until then
//!    ([`Shutdown::keep_builds`]).
//!
//! The configuration is flushed by the desktop's close implementation, on every path,
//! before either way of leaving.
use std::{
    any::Any,
    io,
    panic::{AssertUnwindSafe, catch_unwind},
    time::Duration,
};

/// What leaving needs of the desktop.
pub(super) trait Shutdown {
    /// Close the game; this writes its save RAM.
    fn close(&mut self) -> io::Result<()>;
    /// Wait at most `limit` for the shader builds. Whether SDL may be torn
    /// down: every build ended and released GL.
    fn settle_builds(&mut self, limit: Duration) -> bool;
    /// The builds are not settled and the process will exit under them: keep
    /// what they still use alive until it does, even once the desktop drops.
    fn keep_builds(&mut self);
    /// Let go of the window: the `gl` presenter and SDL's canvas.
    fn release_window(&mut self);
}

/// How the desktop leaves.
#[derive(Debug)]
pub(super) enum Leave {
    /// To `main`, which tears SDL down and reports any error.
    Return(io::Result<()>),
    /// Continue the panic, which tears SDL down as it unwinds.
    Resume(Box<dyn Any + Send>),
    /// Say what `main` would have said and leave now, without tearing SDL
    /// down under a shader build.
    Exit { code: i32, messages: Vec<String> },
}

/// Say `messages` and leave with `code`, without tearing SDL down. The
/// writes are best effort: a closed or full stderr must not turn this exit
/// into a panic that unwinds through SDL's teardown (review of reference 337).
pub(super) fn leave_now(code: i32, messages: &[String]) -> ! {
    for message in messages {
        super::say(message);
    }
    crate::console::finish((code != 0).then(|| format!("TopEmu ended with code {code}")));
    std::process::exit(code)
}

/// How long Quit waits for the shader builds.
pub(super) const SETTLE: Duration = Duration::from_millis(100);

pub(super) fn combine_results(results: impl IntoIterator<Item = io::Result<()>>) -> io::Result<()> {
    let mut errors = results.into_iter().filter_map(Result::err);
    let Some(first) = errors.next() else {
        return Ok(());
    };
    let Some(second) = errors.next() else {
        return Err(first);
    };
    let mut messages = vec![first.to_string(), second.to_string()];
    messages.extend(errors.map(|error| error.to_string()));
    let details = messages.join("\n");
    Err(io::Error::new(first.kind(), details))
}

/// Run the loop and leave by the one sequence above. A panic in the loop or
/// in closing the game is caught here, while SDL's owners are still alive,
/// and continued only once SDL may be torn down.
pub(super) fn shut_down<D: Shutdown>(
    desktop: &mut D,
    run: impl FnOnce(&mut D) -> io::Result<()>,
) -> Leave {
    let looped = catch_unwind(AssertUnwindSafe(|| run(desktop)));
    let closed = catch_unwind(AssertUnwindSafe(|| desktop.close()));
    // A panic settling the builds leaves them unsettled: SDL stays.
    let settled = catch_unwind(AssertUnwindSafe(|| desktop.settle_builds(SETTLE)));
    let safe = matches!(settled, Ok(true));
    if !safe {
        desktop.keep_builds();
    }
    let settled = settled.map(|_| ());
    // A panic letting go of the window still leaves SDL to the decision.
    let released = catch_unwind(AssertUnwindSafe(|| desktop.release_window()));
    let ended = match (looped, closed, settled, released) {
        (Err(panic), ..) | (_, Err(panic), ..) | (_, _, Err(panic), _) | (.., Err(panic)) => {
            Err(panic)
        }
        (Ok(looped), Ok(closed), Ok(()), Ok(())) => Ok(combine_results([looped, closed])),
    };
    match (ended, safe) {
        (Ok(result), true) => Leave::Return(result),
        (Err(panic), true) => Leave::Resume(panic),
        (ended, false) => {
            let mut messages = Vec::new();
            let code = match ended {
                Ok(Ok(())) => 0,
                Ok(Err(error)) => {
                    messages.push(error.to_string());
                    1
                }
                // The panic hook has already printed the panic.
                Err(_) => 101,
            };
            messages.push(
                "a shader build was still running at quit, or could not release OpenGL; leaving without tearing SDL down"
                    .into(),
            );
            Leave::Exit { code, messages }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{Leave, Shutdown, shut_down};
    use std::{io, time::Duration};

    /// A desktop that records the shutdown sequence.
    // Independent switches of one injection each.
    #[allow(clippy::struct_excessive_bools)]
    #[derive(Default)]
    struct Fake {
        steps: Vec<&'static str>,
        kept: bool,
        close_fails: bool,
        close_panics: bool,
        settle_panics: bool,
        release_panics: bool,
        builds_safe: bool,
    }

    impl Shutdown for Fake {
        fn close(&mut self) -> io::Result<()> {
            self.steps.push("close");
            assert!(!self.close_panics, "injected panic closing the game");
            if self.close_fails {
                Err(io::Error::other("save.ram: No space left on device"))
            } else {
                Ok(())
            }
        }
        fn settle_builds(&mut self, limit: Duration) -> bool {
            assert_eq!(limit, super::SETTLE);
            self.steps.push("settle");
            assert!(!self.settle_panics, "injected panic settling the builds");
            self.builds_safe
        }
        fn keep_builds(&mut self) {
            assert_eq!(self.steps, ["close", "settle"]);
            self.kept = true;
        }
        fn release_window(&mut self) {
            self.steps.push("release");
            assert!(
                !self.release_panics,
                "injected panic letting go of the window"
            );
        }
    }

    const SEQUENCE: [&str; 3] = ["close", "settle", "release"];

    fn exit(leave: Leave) -> (i32, Vec<String>) {
        match leave {
            Leave::Exit { code, messages } => (code, messages),
            other => panic!("SDL would be torn down under a running build: {other:?}"),
        }
    }

    /// Quit, a closed window, and a signal SDL turns into a Quit all return
    /// from the loop with `Ok`.
    #[test]
    fn quit_closes_settles_and_returns() {
        let mut desktop = Fake {
            builds_safe: true,
            ..Fake::default()
        };
        let leave = shut_down(&mut desktop, |_| Ok(()));
        assert!(matches!(leave, Leave::Return(Ok(()))));
        assert_eq!(desktop.steps, SEQUENCE);
        assert!(!desktop.kept, "settled builds need nothing kept");
        let mut desktop = Fake::default();
        assert_eq!(exit(shut_down(&mut desktop, |_| Ok(()))).0, 0);
        assert_eq!(desktop.steps, SEQUENCE);
        assert!(desktop.kept);
    }

    /// The review's case, through the real sequence: the final save-RAM
    /// write fails while a build runs. The builds are still settled before
    /// SDL could go, the error is reported, and the exit fails.
    #[test]
    fn a_failed_final_save_still_settles_the_builds() {
        let mut desktop = Fake {
            close_fails: true,
            ..Fake::default()
        };
        let (code, messages) = exit(shut_down(&mut desktop, |_| Ok(())));
        assert_eq!(desktop.steps, SEQUENCE);
        assert_eq!(code, 1);
        assert_eq!(messages[0], "save.ram: No space left on device");
        // With every build settled, `main` gets the error as before.
        let mut desktop = Fake {
            close_fails: true,
            builds_safe: true,
            ..Fake::default()
        };
        match shut_down(&mut desktop, |_| Ok(())) {
            Leave::Return(Err(error)) => {
                assert_eq!(error.to_string(), "save.ram: No space left on device");
            }
            other => panic!("{other:?}"),
        }
    }

    /// An error from the loop: the game is still closed, so its save RAM is
    /// written, and the builds are settled.
    #[test]
    fn a_loop_error_still_closes_and_settles() {
        let mut desktop = Fake::default();
        let (code, messages) = exit(shut_down(&mut desktop, |_| {
            Err(io::Error::other("presenter surface: Lost"))
        }));
        assert_eq!(desktop.steps, SEQUENCE);
        assert_eq!(code, 1);
        assert_eq!(messages[0], "presenter surface: Lost");
    }

    #[test]
    fn reports_shutdown_error_even_after_a_loop_error() {
        let mut desktop = Fake {
            close_fails: true,
            ..Fake::default()
        };
        let (code, messages) = exit(shut_down(&mut desktop, |_| {
            Err(io::Error::other("presenter surface: Lost"))
        }));
        assert_eq!(code, 1);
        assert_eq!(
            messages[0],
            "presenter surface: Lost\nsave.ram: No space left on device"
        );
    }

    /// A panic in the loop is caught while SDL's owners are alive: the game
    /// is closed, the builds settled, and the panic continues only if SDL
    /// may be torn down.
    #[test]
    fn a_loop_panic_settles_before_sdl_goes() {
        let mut desktop = Fake::default();
        let (code, _) = exit(shut_down(&mut desktop, |_| panic!("injected loop panic")));
        assert_eq!(desktop.steps, SEQUENCE);
        assert_eq!(code, 101);
        let mut desktop = Fake {
            builds_safe: true,
            ..Fake::default()
        };
        match shut_down(&mut desktop, |_| panic!("injected loop panic")) {
            Leave::Resume(panic) => {
                assert_eq!(panic.downcast_ref::<&str>(), Some(&"injected loop panic"));
            }
            other => panic!("{other:?}"),
        }
        assert_eq!(desktop.steps, SEQUENCE);
    }

    /// A panic inside an egui callback unwinds through the bridge and the
    /// loop, and is caught the same way.
    #[test]
    fn a_panic_in_an_egui_callback_settles_before_sdl_goes() {
        use top_ui::{UiBridge, UiInput};
        let mut desktop = Fake::default();
        let mut bridge = UiBridge::default();
        let leave = shut_down(&mut desktop, |_| {
            let input = UiInput {
                size: [64, 32],
                scale: 1.,
                time: 0.,
                focused: true,
            };
            let _ = bridge.run(input, [], |_| panic!("injected egui panic"));
            Ok(())
        });
        assert_eq!(exit(leave).0, 101);
        assert_eq!(desktop.steps, SEQUENCE);
    }

    /// The desktop's exit with stderr on `/dev/full`, in a child process:
    /// it leaves with its own status. `eprintln!` here panicked and the
    /// child left with 101, through SDL's teardown (review of reference 337).
    #[cfg(target_os = "linux")]
    #[test]
    fn leaving_with_a_full_stderr_keeps_its_status() {
        let status = std::process::Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "desktop::shutdown::tests::child_leaves_now",
                "--ignored",
                "--nocapture",
            ])
            .env("TOP_SHUTDOWN_CHILD", "1")
            .stdout(std::process::Stdio::null())
            .stderr(
                std::fs::OpenOptions::new()
                    .write(true)
                    .open("/dev/full")
                    .unwrap(),
            )
            .status()
            .unwrap();
        assert_eq!(status.code(), Some(7));
    }

    #[test]
    #[ignore = "run by leaving_with_a_full_stderr_keeps_its_status"]
    fn child_leaves_now() {
        if std::env::var_os("TOP_SHUTDOWN_CHILD").is_some() {
            super::leave_now(7, &["a shader build was still running".into()]);
        }
    }

    /// A panic settling the builds leaves them unsettled, so SDL stays and
    /// the exit is the panic's; the window is still let go.
    #[test]
    fn a_panic_settling_the_builds_keeps_sdl() {
        let mut desktop = Fake {
            settle_panics: true,
            builds_safe: true,
            ..Fake::default()
        };
        assert_eq!(exit(shut_down(&mut desktop, |_| Ok(()))).0, 101);
        assert_eq!(desktop.steps, SEQUENCE);
        assert!(desktop.kept);
    }

    /// A panic letting go of the window: with the builds settled, the panic
    /// continues; otherwise the exit is the panic's, without teardown.
    #[test]
    fn a_panic_letting_go_of_the_window() {
        let mut desktop = Fake {
            release_panics: true,
            builds_safe: true,
            ..Fake::default()
        };
        assert!(matches!(
            shut_down(&mut desktop, |_| Ok(())),
            Leave::Resume(_)
        ));
        let mut desktop = Fake {
            release_panics: true,
            ..Fake::default()
        };
        assert_eq!(exit(shut_down(&mut desktop, |_| Ok(()))).0, 101);
        assert_eq!(desktop.steps, SEQUENCE);
    }

    /// A panic closing the game: the builds are still settled.
    #[test]
    fn a_panic_closing_the_game_still_settles() {
        let mut desktop = Fake {
            close_panics: true,
            ..Fake::default()
        };
        assert_eq!(exit(shut_down(&mut desktop, |_| Ok(()))).0, 101);
        assert_eq!(desktop.steps, SEQUENCE);
    }
}
