// SPDX-License-Identifier: MPL-2.0
//! What the host side of the program is doing, reported as it happens.
//!
//! Host crates call [`report`] or begin a [`Step`]. The app decides where the
//! lines go with [`set_sink`]; until it does, and while [`set_enabled`] is
//! off, a call costs one atomic load and formats nothing.
//!
//! A step is work that takes time: opening a device, reading a file. It is
//! written when it begins and when it ends, with the time it took. While it
//! runs, a separate thread ([`watch`]) writes what it is waiting for, so a
//! thread that is blocked still tells what blocks it.
//!
//! This crate reads the host's clock and never belongs in emulation: nothing
//! in the core may depend on it (`tools/arch_lint.py`).

use std::{
    fmt,
    sync::{
        Condvar, Mutex, MutexGuard, Once, OnceLock, PoisonError,
        atomic::{AtomicBool, AtomicU64, Ordering},
    },
    thread::{self, ThreadId},
    time::{Duration, Instant},
};

/// How much a line matters, least first.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub enum Level {
    /// One of many: a file read, a size checked.
    Debug,
    Info,
    Warn,
    Error,
}

impl Level {
    pub const ALL: [Self; 4] = [Self::Debug, Self::Info, Self::Warn, Self::Error];

    /// The name in a line and on the wire.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Debug => "debug",
            Self::Info => "info",
            Self::Warn => "warn",
            Self::Error => "error",
        }
    }

    #[must_use]
    pub fn from_name(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|level| level.name() == name)
    }
}

/// The part of the program a line is about.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Area {
    /// Opening the program, up to its first picture.
    Start,
    Files,
    Firmware,
    Library,
    Settings,
    Input,
    Audio,
    Video,
    /// Starting, switching and closing games.
    Game,
    States,
    Network,
    /// The thread that runs the emulated system.
    Runtime,
    /// Everything else the desktop says.
    App,
}

impl Area {
    pub const ALL: [Self; 13] = [
        Self::Start,
        Self::Files,
        Self::Firmware,
        Self::Library,
        Self::Settings,
        Self::Input,
        Self::Audio,
        Self::Video,
        Self::Game,
        Self::States,
        Self::Network,
        Self::Runtime,
        Self::App,
    ];

    /// The name in a line and on the wire.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Start => "start",
            Self::Files => "files",
            Self::Firmware => "firmware",
            Self::Library => "library",
            Self::Settings => "settings",
            Self::Input => "input",
            Self::Audio => "audio",
            Self::Video => "video",
            Self::Game => "game",
            Self::States => "states",
            Self::Network => "network",
            Self::Runtime => "runtime",
            Self::App => "app",
        }
    }

    #[must_use]
    pub fn from_name(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|area| area.name() == name)
    }
}

/// Where the lines go. It must not block and must not report.
pub type Sink = fn(Level, Area, fmt::Arguments<'_>);

static SINK: OnceLock<Sink> = OnceLock::new();
static ENABLED: AtomicBool = AtomicBool::new(false);
static OPEN: Mutex<Vec<Open>> = Mutex::new(Vec::new());
static OPENED: Condvar = Condvar::new();
static NEXT_ID: AtomicU64 = AtomicU64::new(0);

/// Send the lines to `sink`. The first call wins.
pub fn set_sink(sink: Sink) {
    let _ = SINK.set(sink);
}

/// Start or stop reporting.
pub fn set_enabled(enabled: bool) {
    ENABLED.store(enabled, Ordering::Relaxed);
}

/// Whether a line would be written. Check it before costly work that only
/// makes a line.
#[must_use]
pub fn enabled() -> bool {
    ENABLED.load(Ordering::Relaxed)
}

/// Write one line.
pub fn report(level: Level, area: Area, message: fmt::Arguments<'_>) {
    if !enabled() {
        return;
    }
    if let Some(sink) = SINK.get() {
        sink(level, area, message);
    }
}

/// Write one line: `activity!(Info, Audio, "Opened {driver}")`.
#[macro_export]
macro_rules! activity {
    ($level:ident, $area:ident, $($message:tt)+) => {
        $crate::report(
            $crate::Level::$level,
            $crate::Area::$area,
            ::core::format_args!($($message)+),
        )
    };
}

/// Begin a [`Step`] and write that it began:
/// `let _step = step!(Audio, "Open the audio device");`
#[macro_export]
macro_rules! step {
    ($area:ident, $($name:tt)+) => {
        $crate::Step::begin($crate::Area::$area, ::core::format_args!($($name)+))
    };
}

/// Begin a [`Step`] that is one of many, such as a file of a folder. Only
/// its end is written, at [`Level::Debug`].
#[macro_export]
macro_rules! small_step {
    ($area:ident, $($name:tt)+) => {
        $crate::Step::begin_small($crate::Area::$area, ::core::format_args!($($name)+))
    };
}

/// A step that is running.
struct Open {
    id: u64,
    thread: ThreadId,
    area: Area,
    name: String,
    started: Instant,
    /// When this step last became the innermost of its thread.
    resumed: Instant,
    /// How many times [`watch`] has written about it since then.
    told: u64,
    /// When [`progress`] last wrote about it, or when it began.
    progressed: Instant,
}

fn open_steps() -> MutexGuard<'static, Vec<Open>> {
    OPEN.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Work in progress. Dropping it writes the time it took.
#[must_use = "a step ends when it is dropped"]
pub struct Step(Option<Running>);

struct Running {
    id: u64,
    area: Area,
    small: bool,
}

impl Step {
    /// A step that reports nothing.
    pub const fn off() -> Self {
        Self(None)
    }

    /// See [`step!`].
    pub fn begin(area: Area, name: fmt::Arguments<'_>) -> Self {
        Self::open(area, name, false)
    }

    /// See [`small_step!`].
    pub fn begin_small(area: Area, name: fmt::Arguments<'_>) -> Self {
        Self::open(area, name, true)
    }

    fn open(area: Area, name: fmt::Arguments<'_>, small: bool) -> Self {
        if !enabled() {
            return Self::off();
        }
        let id = NEXT_ID.fetch_add(1, Ordering::Relaxed);
        let name = name.to_string();
        if !small {
            report(Level::Info, area, format_args!("{name} ..."));
        }
        let now = Instant::now();
        open_steps().push(Open {
            id,
            thread: thread::current().id(),
            area,
            name,
            started: now,
            resumed: now,
            told: 0,
            progressed: now,
        });
        OPENED.notify_one();
        Self(Some(Running { id, area, small }))
    }

    /// End this step and begin the next one of the same area.
    pub fn next(&mut self, name: &str) {
        if let Some(running) = self.0.take() {
            let area = running.area;
            running.end();
            *self = Self::begin(area, format_args!("{name}"));
        }
    }
}

impl Drop for Step {
    fn drop(&mut self) {
        if let Some(running) = self.0.take() {
            running.end();
        }
    }
}

impl Running {
    fn end(self) {
        let now = Instant::now();
        let ended = {
            let mut open = open_steps();
            let Some(at) = open.iter().position(|step| step.id == self.id) else {
                return;
            };
            let ended = open.remove(at);
            // The step around it waits for something else from here on.
            if let Some(outer) = open
                .iter_mut()
                .rev()
                .find(|step| step.thread == ended.thread)
            {
                outer.resumed = now;
                outer.told = 0;
            }
            ended
        };
        let took = Took(now - ended.started);
        let name = ended.name;
        if thread::panicking() {
            report(
                Level::Error,
                self.area,
                format_args!("{name}: stopped by a panic after {took}"),
            );
        } else {
            let level = if self.small {
                Level::Debug
            } else {
                Level::Info
            };
            report(level, self.area, format_args!("{name}: {took}"));
        }
    }
}

/// How often a step that knows its progress is written about.
const PROGRESS: Duration = Duration::from_secs(1);

/// Say how much of the innermost step of this thread is done. It is written
/// once a second at most, in place of "Still waiting".
pub fn progress(done: u64, total: u64) {
    if !enabled() {
        return;
    }
    let due = advance(&mut open_steps(), thread::current().id(), Instant::now());
    if let Some(step) = due {
        let percent = done.min(total).saturating_mul(100) / total.max(1);
        report(
            Level::Info,
            step.area,
            format_args!(
                "{}: {percent} % after {:.0} s",
                step.name,
                step.time.as_secs_f64()
            ),
        );
    }
}

/// The innermost step of `thread`, if it is time for a line about it.
fn advance(open: &mut [Open], thread: ThreadId, now: Instant) -> Option<Waiting> {
    let step = open.iter_mut().rev().find(|step| step.thread == thread)?;
    if now.saturating_duration_since(step.progressed) < PROGRESS {
        return None;
    }
    step.progressed = now;
    step.resumed = now;
    step.told = 0;
    Some(Waiting {
        area: step.area,
        name: step.name.clone(),
        time: now.saturating_duration_since(step.started),
    })
}

/// A duration as a line shows it.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Took(pub Duration);

impl fmt::Display for Took {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let ms = self.0.as_secs_f64() * 1000.0;
        if ms < 1000.0 {
            write!(f, "{ms:.1} ms")
        } else {
            write!(f, "{:.2} s", ms / 1000.0)
        }
    }
}

/// The address of a request without what may be private in it: the query,
/// the fragment and the login before the host.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Address<'a>(pub &'a str);

impl fmt::Display for Address<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let url = self.0.split(['?', '#']).next().unwrap_or_default();
        let Some((scheme, rest)) = url.split_once("://") else {
            return f.write_str(url.rsplit('@').next().unwrap_or_default());
        };
        let (host, path) = rest.split_at(rest.find('/').unwrap_or(rest.len()));
        let host = host.rsplit('@').next().unwrap_or_default();
        write!(f, "{scheme}://{host}{path}")
    }
}

/// The loop of the main window, which comes round many times a second. While
/// this lives, [`watch`] writes when the loop stops coming round.
#[must_use = "the loop is watched until this is dropped"]
#[derive(Default)]
pub struct Heart(());

struct Beat {
    thread: ThreadId,
    at: Instant,
    /// How many times [`watch`] has written about it since then.
    told: u64,
}

static BEAT: Mutex<Option<Beat>> = Mutex::new(None);
static BEATING: AtomicBool = AtomicBool::new(false);

fn last_beat() -> MutexGuard<'static, Option<Beat>> {
    BEAT.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Heart {
    /// The loop came round.
    pub fn beat(&self) {
        if !enabled() {
            // Or the time without a console would count as silence.
            if BEATING.load(Ordering::Relaxed) {
                stop_watching();
            }
            return;
        }
        let now = Instant::now();
        let before = last_beat().replace(Beat {
            thread: thread::current().id(),
            at: now,
            told: 0,
        });
        if let Some(before) = before {
            if before.told > 0 {
                report(
                    Level::Warn,
                    Area::App,
                    format_args!(
                        "The main window answers again after {}",
                        Took(now - before.at)
                    ),
                );
            }
        } else {
            BEATING.store(true, Ordering::Relaxed);
            // The watcher checks the flag with this lock and then waits.
            drop(open_steps());
            OPENED.notify_one();
        }
    }
}

impl Drop for Heart {
    fn drop(&mut self) {
        stop_watching();
    }
}

fn stop_watching() {
    BEATING.store(false, Ordering::Relaxed);
    *last_beat() = None;
}

/// How long the loop has not come round, if it is time for a line about it.
/// A step that is open on its thread already tells what it waits for.
fn silent(beat: Option<&mut Beat>, open: &[Open], now: Instant) -> Option<Duration> {
    let beat = beat?;
    if open.iter().any(|step| step.thread == beat.thread) {
        return None;
    }
    let waited = now.saturating_duration_since(beat.at);
    if waited < due_after(beat.told) {
        return None;
    }
    while waited >= due_after(beat.told) {
        beat.told += 1;
    }
    Some(waited)
}

/// How often the steps in progress are checked.
const CHECK: Duration = Duration::from_millis(250);

/// How long a step has to run to be written about again.
const fn due_after(told: u64) -> Duration {
    Duration::from_secs(match told {
        0 => 2,
        1 => 5,
        2 => 10,
        3 => 20,
        more => 30 * (more - 2),
    })
}

struct Waiting {
    area: Area,
    name: String,
    time: Duration,
}

/// The innermost step of each thread that has run long enough at `now` for
/// another line.
fn waiting(open: &mut [Open], now: Instant) -> Vec<Waiting> {
    let mut lines = Vec::new();
    for at in 0..open.len() {
        let thread = open[at].thread;
        if open[at + 1..].iter().any(|later| later.thread == thread) {
            continue;
        }
        let step = &mut open[at];
        let waited = now.saturating_duration_since(step.resumed);
        if waited < due_after(step.told) {
            continue;
        }
        // One line, however late the check is.
        while waited >= due_after(step.told) {
            step.told += 1;
        }
        lines.push(Waiting {
            area: step.area,
            name: step.name.clone(),
            time: now.saturating_duration_since(step.started),
        });
    }
    lines
}

/// Start the thread that writes about the steps that take long and about a
/// [`Heart`] that stopped. It sleeps while there is neither. Later calls do
/// nothing.
pub fn watch() {
    static WATCH: Once = Once::new();
    WATCH.call_once(|| {
        // Without the thread, steps are still written at begin and end.
        let _ = thread::Builder::new()
            .name("top-activity".into())
            .spawn(watch_steps);
    });
}

fn watch_steps() {
    loop {
        let (lines, silent) = {
            let mut open = OPENED
                .wait_while(open_steps(), |open| {
                    open.is_empty() && !(BEATING.load(Ordering::Relaxed) && enabled())
                })
                .unwrap_or_else(PoisonError::into_inner);
            let now = Instant::now();
            (
                waiting(&mut open, now),
                silent(last_beat().as_mut(), &open, now),
            )
        };
        for line in lines {
            report(
                Level::Warn,
                line.area,
                format_args!(
                    "Still waiting, {:.0} s: {}",
                    line.time.as_secs_f64(),
                    line.name
                ),
            );
        }
        if let Some(time) = silent {
            report(
                Level::Warn,
                Area::App,
                format_args!(
                    "The main window has not answered for {:.0} s",
                    time.as_secs_f64()
                ),
            );
        }
        thread::sleep(CHECK);
    }
}

#[cfg(test)]
mod tests;
