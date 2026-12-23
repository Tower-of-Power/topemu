// SPDX-License-Identifier: MPL-2.0
use super::Compile;
use std::{
    sync::mpsc,
    thread,
    time::{Duration, Instant},
};

/// A build that takes as long as the test likes: the review's injected
/// two-second compile. Nothing the main thread does waits for it.
#[test]
fn a_slow_build_never_blocks_the_main_thread() {
    let (release, wait) = mpsc::channel::<()>();
    let start = Instant::now();
    let mut compile = Compile::start("scanlines", move |_| {
        let _ = wait.recv_timeout(Duration::from_secs(2));
        Ok(7)
    });
    // Polling while it builds: an input, a frame, anything.
    for _ in 0..10 {
        assert!(compile.poll().is_none());
        assert!(compile.busy());
        thread::sleep(Duration::from_millis(5));
    }
    // Another preset is chosen: the old build is dropped at once.
    let switched = Instant::now();
    drop(compile);
    assert!(switched.elapsed() < Duration::from_millis(20));
    // Quit while a new one builds: nothing to wait for either.
    let compile = Compile::start("scale2x", |_| {
        thread::sleep(Duration::from_secs(2));
        Ok(8)
    });
    let quitting = Instant::now();
    assert!(compile.busy());
    drop(compile);
    assert!(quitting.elapsed() < Duration::from_millis(20));
    assert!(start.elapsed() < Duration::from_secs(1));
    drop(release);

    // A finished build is collected.
    let mut compile = Compile::start("scale4x", |_| Ok(9));
    let until = Instant::now() + Duration::from_secs(5);
    let result = loop {
        if let Some(result) = compile.poll() {
            break result;
        }
        assert!(Instant::now() < until);
        thread::sleep(Duration::from_millis(1));
    };
    assert_eq!(result, Ok(9));
    assert!(!compile.busy());
    // And a failed one says why.
    let mut compile: Compile<u8> = Compile::start("scale4x", |_| Err("no EGL".into()));
    let result = loop {
        if let Some(result) = compile.poll() {
            break result;
        }
        thread::sleep(Duration::from_millis(1));
    };
    assert_eq!(result, Err("no EGL".into()));
}

/// The review's case: a two-second build, switched Off, then Quit. The
/// worker stays tracked until it ends; Quit waits a bounded time and
/// says whether it may tear SDL down. Nothing waits on the switch.
#[test]
fn a_build_switched_off_stays_tracked_until_quit() {
    use super::Builds;
    struct Made(mpsc::Sender<()>);
    impl Drop for Made {
        fn drop(&mut self) {
            let _ = self.0.send(());
        }
    }
    let (release, wait) = mpsc::channel::<()>();
    let (dropped_tx, dropped) = mpsc::channel::<()>();
    let mut builds = Builds::default();
    builds.start(Compile::start("scanlines", move |_| {
        let _ = wait.recv_timeout(Duration::from_secs(10));
        Ok(Made(dropped_tx))
    }));
    assert_eq!(builds.current(), Some("scanlines"));
    // Off: the switch returns at once and the worker is still known.
    let switched = Instant::now();
    builds.supersede();
    assert!(switched.elapsed() < Duration::from_millis(20));
    assert_eq!(builds.current(), None);
    assert!(builds.busy(), "a superseded build was lost");
    builds.reap();
    assert!(builds.busy());
    // Quit: a bounded wait, which reports the worker still running.
    let quitting = Instant::now();
    assert!(!builds.finish(Duration::from_millis(50)));
    assert!(quitting.elapsed() < Duration::from_millis(200));
    assert!(builds.busy());
    // Once the worker ends, what it made is dropped on this thread.
    drop(release);
    assert!(builds.finish(Duration::from_secs(5)));
    assert!(!builds.busy());
    assert!(dropped.try_recv().is_ok());
}

/// The review's probe: a worker that has sent its result but is still
/// exiting, held 450 ms in a thread-local destructor. Its job is done,
/// so neither taking the result nor Quit waits for that exit; nothing
/// joins it. A job still running holds Quit for the bound and no more.
#[test]
fn the_quit_bound_holds_while_a_worker_is_still_exiting() {
    use super::Builds;
    use std::cell::RefCell;
    struct SlowExit;
    impl Drop for SlowExit {
        fn drop(&mut self) {
            thread::sleep(Duration::from_millis(450));
        }
    }
    thread_local! {
        static CLEANUP: RefCell<Option<SlowExit>> = const { RefCell::new(None) };
    }
    let job = |_: &super::Exit| {
        CLEANUP.with(|cleanup| *cleanup.borrow_mut() = Some(SlowExit));
        Ok(1)
    };

    // The result is ready while the worker still exits.
    let mut builds = Builds::default();
    builds.start(Compile::start("scanlines", job));
    let until = Instant::now() + Duration::from_secs(5);
    let taking = loop {
        let polled = Instant::now();
        if let Some(result) = builds.poll() {
            assert_eq!(result, Ok(1));
            break polled.elapsed();
        }
        assert!(Instant::now() < until);
        thread::sleep(Duration::from_millis(1));
    };
    assert!(taking < Duration::from_millis(20), "{taking:?}");
    let quitting = Instant::now();
    assert!(builds.finish(Duration::from_millis(100)));
    let waited = quitting.elapsed();
    assert!(waited < Duration::from_millis(50), "{waited:?}");

    // A job that is still running holds Quit for the bound, no more.
    let (release, wait) = mpsc::channel::<()>();
    let mut builds = Builds::default();
    builds.start(Compile::start("scale2x", move |_| {
        let _ = wait.recv_timeout(Duration::from_secs(10));
        CLEANUP.with(|cleanup| *cleanup.borrow_mut() = Some(SlowExit));
        Ok(2)
    }));
    builds.supersede();
    for limit in [100, 30] {
        let quitting = Instant::now();
        assert!(!builds.finish(Duration::from_millis(limit)));
        let waited = quitting.elapsed();
        assert!(
            waited >= Duration::from_millis(limit) && waited < Duration::from_millis(limit + 50),
            "{waited:?} for a {limit} ms bound"
        );
    }
    drop(release);
    assert!(builds.finish(Duration::from_secs(5)));
}

/// The review's race: a worker that publishes `HELD` while the main
/// thread reaps. With two reads of its state it was sometimes neither
/// running nor held, and was forgotten (seen within 13 to 555 tries).
#[test]
fn the_reaper_never_loses_a_held_build() {
    use super::Builds;
    use std::sync::atomic::Ordering;
    for attempt in 0..3000 {
        let mut builds = Builds::<()>::default();
        builds.start(Compile::start("scanlines", |exit| {
            exit.held.store(true, Ordering::Release);
            Ok(())
        }));
        builds.supersede();
        while builds.busy() {
            builds.reap();
        }
        assert!(
            !builds.finish(Duration::ZERO),
            "attempt {attempt}: a build that kept GL was forgotten"
        );
    }
}

/// A context whose release is refused, with no GL at all.
#[cfg(target_os = "linux")]
struct Refusing;
#[cfg(target_os = "linux")]
impl top_gfx_gl::WindowContext for Refusing {
    fn make_current(&self) -> Result<(), String> {
        Ok(())
    }
    fn release(&self) -> Result<(), String> {
        Err("injected release failure".into())
    }
    fn proc_address(&self, _: &std::ffi::CStr) -> *const std::ffi::c_void {
        std::ptr::null()
    }
    fn swap(&self) -> Result<(), String> {
        Ok(())
    }
}

/// `Bound` records a refused release with stderr on `/dev/full`, in a
/// child process. It said it first with `eprintln!`, which panicked
/// there and lost the record (review of reference 337).
#[cfg(target_os = "linux")]
#[test]
fn a_refused_release_is_recorded_with_a_full_stderr() {
    let status = std::process::Command::new(std::env::current_exe().unwrap())
        .args([
            "--exact",
            "desktop::gl::tests::child_records_a_refused_release",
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
    assert!(status.success(), "{status}");
}

#[cfg(target_os = "linux")]
#[test]
#[ignore = "run by a_refused_release_is_recorded_with_a_full_stderr"]
fn child_records_a_refused_release() {
    use std::sync::{Arc, atomic::Ordering};
    if std::env::var_os("TOP_SHUTDOWN_CHILD").is_none() {
        return;
    }
    let exit = super::Exit {
        held: std::sync::atomic::AtomicBool::new(false),
    };
    drop(super::Bound::new(Arc::new(Refusing), &exit));
    assert!(exit.held.load(Ordering::Acquire));
}

/// A context whose first bind waits for the test and then fails. It reports
/// the thread that destroys it.
struct Stuck {
    binding: mpsc::Sender<()>,
    release: std::sync::Mutex<mpsc::Receiver<()>>,
    destroyed: mpsc::Sender<Option<String>>,
}
impl top_gfx_gl::WindowContext for Stuck {
    fn make_current(&self) -> Result<(), String> {
        let _ = self.binding.send(());
        let _ = self
            .release
            .lock()
            .unwrap()
            .recv_timeout(Duration::from_secs(20));
        Err("injected bind failure".into())
    }
    fn release(&self) -> Result<(), String> {
        Ok(())
    }
    fn proc_address(&self, _: &std::ffi::CStr) -> *const std::ffi::c_void {
        std::ptr::null()
    }
    fn swap(&self) -> Result<(), String> {
        Ok(())
    }
}
impl Drop for Stuck {
    fn drop(&mut self) {
        let thread = thread::current().name().map(str::to_owned);
        let _ = self.destroyed.send(thread);
    }
}

/// The desktop's builds alone, through the real way out.
struct OnlyBuilds(super::Builds<super::Prepared>);
impl crate::desktop::shutdown::Shutdown for OnlyBuilds {
    fn close(&mut self) -> std::io::Result<()> {
        Ok(())
    }
    fn settle_builds(&mut self, limit: Duration) -> bool {
        self.0.finish(limit)
    }
    fn keep_builds(&mut self) {
        self.0.keep_until_exit();
    }
    fn release_window(&mut self) {}
}

/// Issue 207: Quit runs out of time for a build, the desktop is dropped, and
/// the build then fails before the process has exited. The context must not
/// be destroyed on the build's thread, which has already released GL.
#[test]
fn a_build_that_outlives_quit_does_not_destroy_the_context() {
    use crate::desktop::shutdown::{Leave, shut_down};
    use std::sync::{Arc, atomic::Ordering};
    let (binding_tx, binding) = mpsc::channel();
    let (release, wait) = mpsc::channel();
    let (destroyed_tx, destroyed) = mpsc::channel();
    let context = Arc::new(Stuck {
        binding: binding_tx,
        release: std::sync::Mutex::new(wait),
        destroyed: destroyed_tx,
    });
    let compile = super::start_build(
        "scanlines",
        context,
        top_gfx_gl::BuiltIn::ALL[0],
        [64, 32],
        std::convert::identity,
    );
    let state = Arc::clone(&compile.state);
    let mut desktop = OnlyBuilds(super::Builds::default());
    desktop.0.start(compile);
    binding
        .recv_timeout(Duration::from_secs(20))
        .expect("the build binds the context");

    let quitting = Instant::now();
    let leave = shut_down(&mut desktop, |_| Ok(()));
    assert!(
        quitting.elapsed() < Duration::from_secs(5),
        "Quit is bounded"
    );
    assert!(matches!(leave, Leave::Exit { code: 0, .. }), "{leave:?}");
    drop(desktop);

    release.send(()).unwrap();
    let until = Instant::now() + Duration::from_secs(20);
    while state.load(Ordering::Acquire) == super::RUNNING {
        assert!(Instant::now() < until, "the build ends");
        thread::sleep(Duration::from_millis(1));
    }
    // The build has dropped every reference of its own by now.
    assert_eq!(destroyed.try_recv(), Err(mpsc::TryRecvError::Empty));
}
