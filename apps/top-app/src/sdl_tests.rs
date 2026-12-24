// SPDX-License-Identifier: MPL-2.0
//! The one thread on which the tests use SDL.
//!
//! SDL takes the first thread that starts it as its main thread and lets no
//! other thread start its video afterwards, not even when the first has
//! closed everything (#3815). The test harness gives every test a thread of
//! its own, so a lock that keeps two tests apart is not enough: the second
//! one to start SDL stops the whole process. Here they share one thread,
//! which lives as long as the process, and run on it one after another.

use std::{
    cell::RefCell,
    panic,
    sync::{LazyLock, mpsc},
    thread,
};

/// A test, and where its thread waits for what went wrong in it, if anything.
type Job = (fn(), mpsc::Sender<Option<String>>);

thread_local! {
    /// The last panic of the SDL thread, with its place in the source.
    static PANIC: RefCell<Option<String>> = const { RefCell::new(None) };
}

static JOBS: LazyLock<mpsc::Sender<Job>> = LazyLock::new(|| {
    let (sender, jobs) = mpsc::channel::<Job>();
    let sdl = thread::Builder::new()
        .name("sdl tests".into())
        .spawn(move || {
            for (test, done) in jobs {
                // A test may catch a panic of its own. It is not the next one's.
                PANIC.set(None);
                let failure = panic::catch_unwind(test).err().map(|_| {
                    PANIC
                        .take()
                        .unwrap_or_else(|| "a panic without a message".into())
                });
                // The test's own thread waits for this.
                let _ = done.send(failure);
            }
        })
        .unwrap()
        .thread()
        .id();
    // The harness shows a test the output of its own thread only. A panic on
    // the SDL thread is kept instead, for the thread of the test to repeat.
    let before = panic::take_hook();
    panic::set_hook(Box::new(move |info| {
        if thread::current().id() == sdl {
            PANIC.set(Some(info.to_string()));
        } else {
            before(info);
        }
    }));
    sender
});

/// Run a test that starts SDL, alone, on the thread that SDL knows as its
/// main one. SDL initialization, driver hints and device counters belong to
/// the process: the test drops every SDL handle it owns before it returns.
#[track_caller]
pub(crate) fn on_sdl_thread(test: fn()) {
    let (done, outcome) = mpsc::channel();
    JOBS.send((test, done)).unwrap();
    if let Some(failure) = outcome.recv().unwrap() {
        panic!("on the SDL thread, {failure}");
    }
}

#[test]
fn every_test_runs_on_one_thread_and_a_failure_reaches_its_own() {
    static SEEN: std::sync::Mutex<Vec<thread::ThreadId>> = std::sync::Mutex::new(Vec::new());
    let note = || SEEN.lock().unwrap().push(thread::current().id());
    on_sdl_thread(note);
    let failure = thread::spawn(|| {
        on_sdl_thread(|| {
            SEEN.lock().unwrap().push(thread::current().id());
            assert_eq!(1 + 1, 3, "the sum");
        });
    })
    .join()
    .unwrap_err();
    // The thread serves the next test after a failed one.
    on_sdl_thread(note);

    let seen = SEEN.lock().unwrap();
    assert_eq!(seen.len(), 3);
    assert!(seen.iter().all(|id| *id == seen[0]));
    assert_ne!(seen[0], thread::current().id());
    let failure = failure.downcast::<String>().unwrap();
    assert!(failure.contains("the sum"), "{failure}");
    assert!(failure.contains(file!()), "{failure}");
}
