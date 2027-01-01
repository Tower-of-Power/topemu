// SPDX-License-Identifier: MPL-2.0
//! Host-only wall timing of one game launch. Every launch records its slow
//! steps until the game has started, so that a launch the player had to wait
//! for can name them in the launch log ([`Trace::launched`]).
//! `TOP_LOAD_TRACE=1` also prints every step, up to the first presented frame.
//! An empty trace reads no clock and allocates nothing.
use std::{
    collections::{BTreeMap, HashSet},
    sync::{
        Arc, Mutex, OnceLock,
        atomic::{AtomicBool, AtomicU8, AtomicU64, Ordering},
    },
    time::{Duration, Instant},
};

use top_activity::{Area, Step};

/// A launch that takes longer than this, from the request to the started
/// game, reports its slow steps.
const SLOW_LAUNCH: Duration = Duration::from_secs(1);
/// A step longer than this is one of them.
const SLOW_STEP: Duration = Duration::from_millis(100);

type Clock = Box<dyn Fn() -> Instant + Send + Sync>;

#[derive(Clone, Default)]
pub(crate) struct Trace(Option<Arc<Load>>);
struct Load {
    id: u64,
    clock: Clock,
    /// Print every step (`TOP_LOAD_TRACE=1`).
    verbose: bool,
    started: Instant,
    /// When the game was asked for; later than `started` after a file dialog.
    requested: Mutex<Instant>,
    /// The game has started and `slow` was taken.
    launched: AtomicBool,
    slow: Mutex<Vec<SlowStep>>,
    // 0: active, 1: first frame shown, 2: abandoned/refused.
    ended: AtomicU8,
    seen: Mutex<HashSet<&'static str>>,
    repeated: Mutex<BTreeMap<&'static str, Repeated>>,
}

/// A step of a launch that took longer than [`SLOW_STEP`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct SlowStep {
    pub name: &'static str,
    pub took: Duration,
    /// Its start, from the launch request.
    pub at: Duration,
}

/// A launch that took longer than [`SLOW_LAUNCH`].
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct SlowLaunch {
    pub took: Duration,
    /// In the order they started. A step can contain later ones.
    pub steps: Vec<SlowStep>,
}

#[derive(Default)]
struct Repeated {
    total: Duration,
    max: Duration,
    calls: u64,
}

pub(crate) struct Span {
    load: Arc<Load>,
    name: &'static str,
    started: Instant,
    aggregate: bool,
    /// The same step in the console window.
    _shown: Step,
}

/// A step in the words of the console window. Silent for one that waits for
/// the player or for a step that is shown itself.
fn shown(name: &str) -> Step {
    if !top_activity::enabled() {
        return Step::off();
    }
    let (main, words) = match name {
        "file_dialog"
        | "launch_log_write"
        | "prepared_result_wait"
        | "first_game_presented_while_shader_builds" => return Step::off(),
        "prepare_total" => (true, "Prepare the game"),
        "disc_system" => (true, "Find out which system the disc is for"),
        "disc_open" => (true, "Open the disc"),
        "file_read_unpack" => (true, "Read and unpack the game"),
        "mmi_validation" => (true, "Check the LaserDisc image"),
        "msu_disc_import" | "mdplus_pack_import" => (true, "Open the music of the game"),
        "core_preflight" => (true, "Try to build the machine"),
        "hold_and_flush_previous" => (true, "Pause the last game and write its saves"),
        "runtime_startup" => (true, "Build the machine and start its thread"),
        "close_previous_runtime_and_stream" => (true, "Close the last game"),
        "first_frame_wait" => (true, "Wait for the first picture of the game"),
        "sha256" => (false, "Hash the game"),
        "system_resolution" => (false, "Find out which system the game is for"),
        "settings_and_save_paths" => (false, "Read the settings of the game"),
        "board_profile" => (false, "Find the board of the cartridge"),
        "sram_read" => (false, "Read the save memory"),
        "firmware_scan" => (false, "Look for the firmware"),
        "attached_search" => (false, "Look for what is attached to the game"),
        "companion_discovery" => (false, "Look for files beside the game"),
        "savestate_slots" => (false, "Read the saved states"),
        _ => (false, ""),
    };
    let other;
    let words = if words.is_empty() {
        other = name.replace('_', " ");
        other.as_str()
    } else {
        words
    };
    if main {
        Step::begin(Area::Game, format_args!("{words}"))
    } else {
        Step::begin_small(Area::Game, format_args!("{words}"))
    }
}

impl Trace {
    pub fn start() -> Self {
        static ENABLED: OnceLock<bool> = OnceLock::new();
        Self::new(
            *ENABLED.get_or_init(|| std::env::var_os("TOP_LOAD_TRACE").is_some_and(|v| v == "1")),
            Box::new(Instant::now),
        )
    }

    #[cfg(test)]
    pub(crate) fn for_test() -> Self {
        Self::new(true, Box::new(Instant::now))
    }

    /// An ordinary launch's trace on a clock the test drives.
    #[cfg(test)]
    pub(crate) fn with_clock(clock: impl Fn() -> Instant + Send + Sync + 'static) -> Self {
        Self::new(false, Box::new(clock))
    }

    fn new(verbose: bool, clock: Clock) -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(1);
        let started = clock();
        let load = Arc::new(Load {
            id: NEXT.fetch_add(1, Ordering::Relaxed),
            clock,
            verbose,
            started,
            requested: Mutex::new(started),
            launched: AtomicBool::new(false),
            slow: Mutex::new(Vec::new()),
            ended: AtomicU8::new(0),
            seen: Mutex::new(HashSet::new()),
            repeated: Mutex::new(BTreeMap::new()),
        });
        load.write("open", load.started, load.started);
        Self(Some(load))
    }

    /// The load, while its steps are still wanted.
    fn active(&self) -> Option<&Arc<Load>> {
        self.0.as_ref().filter(|load| {
            load.ended.load(Ordering::Relaxed) == 0
                && (load.verbose || !load.launched.load(Ordering::Relaxed))
        })
    }

    /// The player's choice is made: a launch is timed from here, not from the
    /// file dialog.
    pub fn requested(&self) {
        if let Some(load) = self.active() {
            *load
                .requested
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner) = (load.clock)();
        }
    }

    /// The game has started. Returns the slow steps if the launch was slow.
    /// Only `TOP_LOAD_TRACE=1` records anything after this.
    pub fn launched(&self) -> Option<SlowLaunch> {
        let load = self.active()?;
        if load.launched.swap(true, Ordering::Relaxed) {
            return None;
        }
        let end = (load.clock)();
        let requested = *load
            .requested
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let mut steps = std::mem::take(
            &mut *load
                .slow
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner),
        );
        let took = end.saturating_duration_since(requested);
        if took <= SLOW_LAUNCH {
            return None;
        }
        // Until here `at` counts from `started`.
        let before = requested.saturating_duration_since(load.started);
        steps.retain_mut(|step| {
            step.at.checked_sub(before).is_some_and(|at| {
                step.at = at;
                true
            })
        });
        steps.sort_by_key(|step| step.at);
        Some(SlowLaunch { took, steps })
    }

    pub fn step(&self, name: &'static str) -> Option<Span> {
        self.span(name, false)
    }

    fn span(&self, name: &'static str, aggregate: bool) -> Option<Span> {
        let load = self.active()?;
        Some(Span {
            load: Arc::clone(load),
            name,
            started: (load.clock)(),
            aggregate,
            // One of many is not worth a line.
            _shown: if aggregate { Step::off() } else { shown(name) },
        })
    }

    /// Repaint scopes can run many times while the worker is preparing. Keep
    /// their first occurrence so idle UI redraws do not swamp load diagnostics.
    pub fn step_once(&self, name: &'static str) -> Option<Span> {
        let load = self.active()?;
        if !load
            .seen
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .insert(name)
        {
            return None;
        }
        self.step(name)
    }

    pub fn repeated(&self, name: &'static str) -> Option<Span> {
        self.span(name, true)
    }

    pub fn presented(&mut self, waiting_for_shader: bool) {
        if waiting_for_shader {
            if let Some(mut span) = self.step_once("first_game_presented_while_shader_builds") {
                span.started = span.load.started;
            }
        } else {
            self.finish("first_presented_frame");
        }
    }

    pub fn finish(&mut self, outcome: &'static str) {
        if let Some(load) = self.0.take()
            && load
                .ended
                .compare_exchange(
                    0,
                    if outcome == "first_presented_frame" {
                        1
                    } else {
                        2
                    },
                    Ordering::Relaxed,
                    Ordering::Relaxed,
                )
                .is_ok()
            && load.verbose
        {
            let end = (load.clock)();
            for (name, sample) in load
                .repeated
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .iter()
            {
                crate::diagnostic_log::stderr!(
                    "TOP_LOAD_TRACE load={} step={} duration_ms={:.3} max_ms={:.3} calls={} elapsed_ms={:.3}",
                    load.id,
                    name,
                    sample.total.as_secs_f64() * 1000.,
                    sample.max.as_secs_f64() * 1000.,
                    sample.calls,
                    (end - load.started).as_secs_f64() * 1000.
                );
            }
            load.write(outcome, load.started, end);
        }
    }
}

impl Load {
    fn write(&self, name: &str, start: Instant, end: Instant) {
        if !self.verbose {
            return;
        }
        crate::diagnostic_log::stderr!(
            "TOP_LOAD_TRACE load={} step={} duration_ms={:.3} elapsed_ms={:.3}",
            self.id,
            name,
            (end - start).as_secs_f64() * 1000.,
            (end - self.started).as_secs_f64() * 1000.
        );
    }
}

impl Drop for Span {
    fn drop(&mut self) {
        let launched = self.load.launched.load(Ordering::Relaxed);
        if self.load.ended.load(Ordering::Relaxed) != 2 && (self.load.verbose || !launched) {
            let end = (self.load.clock)();
            let took = end.saturating_duration_since(self.started);
            if !launched && took > SLOW_STEP {
                self.load
                    .slow
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .push(SlowStep {
                        name: self.name,
                        took,
                        at: self.started.saturating_duration_since(self.load.started),
                    });
            }
            if self.aggregate {
                let mut samples = self
                    .load
                    .repeated
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                let sample = samples.entry(self.name).or_default();
                sample.total += took;
                sample.max = sample.max.max(took);
                sample.calls += 1;
            } else {
                self.load.write(self.name, self.started, end);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn an_empty_trace_never_creates_a_load_or_span() {
        let mut trace = Trace::default();
        assert!(trace.0.is_none());
        assert!(trace.step("disabled").is_none());
        assert!(trace.repeated("disabled").is_none());
        trace.finish("closed");
    }
    #[test]
    fn completion_is_shared_and_stops_future_frame_instrumentation() {
        let mut trace = Trace::for_test();
        let worker = trace.clone();
        assert!(worker.step("worker").is_some());
        trace.finish("first_presented_frame");
        assert!(worker.step("later_frame").is_none());
        assert!(trace.0.is_none());
    }

    /// A trace whose clock moves only when the test says so.
    fn manual() -> (Trace, impl Fn(u64)) {
        let now = Arc::new(AtomicU64::new(0));
        let start = Instant::now();
        let read = Arc::clone(&now);
        let trace =
            Trace::with_clock(move || start + Duration::from_millis(read.load(Ordering::Relaxed)));
        (trace, move |ms| {
            now.fetch_add(ms, Ordering::Relaxed);
        })
    }

    #[test]
    fn a_launch_over_a_second_names_its_steps_over_a_tenth() {
        let (trace, pass) = manual();
        let dialog = trace.step("file_dialog");
        pass(30_000);
        drop(dialog);
        trace.requested();
        let quick = trace.step("quick");
        pass(100);
        drop(quick);
        let outer = trace.step("outer");
        pass(50);
        let inner = trace.step("inner");
        pass(850);
        drop(inner);
        drop(outer);
        pass(1);
        let ms = Duration::from_millis;
        assert_eq!(
            trace.launched(),
            Some(SlowLaunch {
                took: ms(1001),
                steps: vec![
                    SlowStep {
                        name: "outer",
                        took: ms(900),
                        at: ms(100),
                    },
                    SlowStep {
                        name: "inner",
                        took: ms(850),
                        at: ms(150),
                    },
                ],
            })
        );
        assert!(trace.step("after_the_start").is_none());
        assert!(trace.launched().is_none(), "reported once");
    }

    #[test]
    fn a_launch_within_a_second_reports_nothing() {
        let (trace, pass) = manual();
        let step = trace.step("most_of_it");
        pass(1000);
        drop(step);
        assert!(trace.launched().is_none());
    }
}
