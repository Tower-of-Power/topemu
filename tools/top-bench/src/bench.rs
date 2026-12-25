// SPDX-License-Identifier: MPL-2.0
//! What several machines on one bench cost, against each of them alone
//! (ADR-0040 §2.13).
//!
//! `bench:A+B` runs A and B on a bench thread and then each on a thread of its
//! own, all through `top-runtime` with the same options. A clock that never
//! waits makes the threads run flat out. The clock is also the meter: a thread
//! asks it to wait before every field, so it reads the counters of that thread
//! when emulated time enters the window and when it leaves it.
//!
//! `--early-starts` runs the bench with early starts (ADR-0040 §2.12.1): the
//! same turns, with machines that stand at one instant handed their controls
//! together. The row is the bench thread's. It covers the whole bench only
//! while every machine runs on that thread.
use std::{
    collections::BTreeMap,
    io,
    num::NonZeroU64,
    sync::{Arc, Mutex, PoisonError, mpsc},
    thread,
    time::{Duration, Instant},
};

use sha1::{Digest as _, Sha1};
use top_core::a7800::Config;
use top_runtime::{
    Clock, Command, Event, FrameReceiver, PlaybackConfig, Runtime, RuntimeOptions,
    bench::{BenchCommand, BenchNotice, BenchOptions, BenchRuntime, InputRouter, Place},
    gb::launch_headless,
};
use top_session::A7800Session;

use super::{Options, Report, Row, gb, load, save_and_compare};

const PREFIX: &str = "bench:";
/// Of the host, for one run. Only ends the wait for a machine that stopped.
const PATIENCE: Duration = Duration::from_secs(600);

/// The machines of a `bench:A+B` workload, or `None` for another workload.
pub fn seats(workload: &str) -> Option<Vec<String>> {
    let names = workload.strip_prefix(PREFIX)?;
    Some(names.split('+').map(str::to_owned).collect())
}

/// Resources that one thread used within the window.
#[derive(Clone, Copy, Debug)]
struct Cost {
    instructions: Option<u64>,
    time: Duration,
}

/// The counters of the calling thread, since [`Self::start`].
struct Meter {
    #[cfg(target_os = "linux")]
    counter: Option<perf_event::Counter>,
    start: Duration,
}

impl Meter {
    fn start(count: bool, origin: Instant) -> Self {
        #[cfg(target_os = "linux")]
        let counter = count
            .then(|| {
                let mut builder = perf_event::Builder::new().observe_self();
                builder.pinned(true);
                let mut counter = builder.build().ok()?;
                counter.enable().ok()?;
                Some(counter)
            })
            .flatten();
        #[cfg(not(target_os = "linux"))]
        let _ = count;
        Self {
            #[cfg(target_os = "linux")]
            counter,
            start: thread_time(origin),
        }
    }

    fn stop(self, origin: Instant) -> Cost {
        #[cfg(target_os = "linux")]
        let instructions = self.counter.and_then(|mut counter| {
            counter.disable().ok()?;
            let read = counter.read_count_and_time().ok()?;
            // Never scale a count that was not running all the time.
            (read.time_running != 0 && read.time_running == read.time_enabled).then_some(read.count)
        });
        #[cfg(not(target_os = "linux"))]
        let instructions = None;
        Cost {
            instructions,
            time: thread_time(origin).saturating_sub(self.start),
        }
    }
}

/// Processor time of the calling thread. Wall time where the system does not
/// tell.
fn thread_time(origin: Instant) -> Duration {
    #[cfg(target_os = "linux")]
    if let Some(nanoseconds) = std::fs::read_to_string("/proc/thread-self/schedstat")
        .ok()
        .and_then(|text| text.split_whitespace().next()?.parse().ok())
    {
        return Duration::from_nanos(nanoseconds);
    }
    origin.elapsed()
}

enum Window {
    Before,
    Inside(Meter),
    After,
}

struct Metering {
    now: Duration,
    window: Window,
    done: mpsc::Sender<Cost>,
}

/// Host time that jumps to every deadline.
#[derive(Clone)]
struct MeterClock {
    from: Duration,
    until: Duration,
    count: bool,
    origin: Instant,
    state: Arc<Mutex<Metering>>,
}

impl MeterClock {
    fn new(from: Duration, until: Duration, count: bool) -> (Self, mpsc::Receiver<Cost>) {
        let (done, cost) = mpsc::channel();
        let state = Metering {
            now: Duration::ZERO,
            window: Window::Before,
            done,
        };
        let clock = Self {
            from,
            until,
            count,
            origin: Instant::now(),
            state: Arc::new(Mutex::new(state)),
        };
        (clock, cost)
    }
}

impl Clock for MeterClock {
    fn now(&self) -> Duration {
        self.state
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .now
    }

    fn wait_until(&self, deadline: Duration) {
        let mut state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        state.now = state.now.max(deadline);
        let now = state.now;
        state.window = match std::mem::replace(&mut state.window, Window::After) {
            Window::Before if now >= self.from => {
                Window::Inside(Meter::start(self.count, self.origin))
            }
            Window::Inside(meter) if now >= self.until => {
                // The receiver may have given up.
                let _ = state.done.send(meter.stop(self.origin));
                Window::After
            }
            Window::After => {
                drop(state);
                // Nobody measures any more: leave the processor to the others.
                thread::park_timeout(Duration::from_millis(1));
                return;
            }
            window => window,
        };
    }
}

/// Start one machine, on a bench if `place` is given.
fn start(
    name: &str,
    clock: MeterClock,
    place: Option<Place>,
) -> io::Result<(Runtime, FrameReceiver)> {
    let options = RuntimeOptions {
        playback: PlaybackConfig {
            rewind_enabled: Some(false),
            ..PlaybackConfig::default()
        },
        bench: place,
        ..RuntimeOptions::default()
    };
    match name {
        "gb" => Runtime::spawn_with(clock, None, options, |_| {
            launch_headless(gb::cartridge(), None, NonZeroU64::MIN).map_err(io::Error::other)
        }),
        "a7800-dma" => Runtime::spawn_with(clock, None, options, |_| {
            A7800Session::dma_fixture(Config::default(), NonZeroU64::MIN)
                .map_err(|error| io::Error::other(error.to_string()))
        }),
        _ => {
            let name = name.to_owned();
            Runtime::spawn_with(clock, None, options, move |_| {
                load(&name)
                    .map(|(session, ..)| session)
                    .map_err(io::Error::other)
            })
        }
    }
}

/// Drain the machines until the clock has its cost.
fn finish(
    players: &[(Runtime, FrameReceiver)],
    bench: Option<&BenchRuntime>,
    cost: &mpsc::Receiver<Cost>,
) -> io::Result<Cost> {
    let started = Instant::now();
    let mut events = Vec::new();
    while started.elapsed() < PATIENCE {
        match cost.recv_timeout(Duration::from_millis(5)) {
            Ok(cost) => return Ok(cost),
            Err(mpsc::RecvTimeoutError::Timeout) => {}
            Err(error) => return Err(io::Error::other(error)),
        }
        for (runtime, _) in players {
            if runtime.events().disconnected() {
                return Err(io::Error::other("a machine is gone"));
            }
            runtime.events().drain_frame(&mut events);
        }
        for event in events.drain(..) {
            if let Event::Stopped(reason) = event {
                return Err(io::Error::other(format!("a machine stopped: {reason:?}")));
            }
        }
        for notice in bench
            .into_iter()
            .flat_map(|bench| bench.notices().try_iter())
        {
            if let BenchNotice::Fault { .. } | BenchNotice::Command { result: Err(_), .. } = notice
            {
                return Err(io::Error::other(format!("the bench stopped: {notice:?}")));
            }
        }
    }
    Err(io::ErrorKind::TimedOut.into())
}

struct Run {
    from: Duration,
    until: Duration,
    count: bool,
    early_starts: bool,
}

impl Run {
    fn clock(&self) -> (MeterClock, mpsc::Receiver<Cost>) {
        MeterClock::new(self.from, self.until, self.count)
    }

    fn alone(&self, name: &str) -> io::Result<Cost> {
        let (clock, cost) = self.clock();
        let player = start(name, clock, None)?;
        player.0.send(1, Command::Resume)?;
        let cost = finish(std::slice::from_ref(&player), None, &cost)?;
        player.0.shutdown()?;
        Ok(cost)
    }

    fn together(&self, names: &[String]) -> io::Result<Cost> {
        let (clock, cost) = self.clock();
        let options = BenchOptions {
            rewind_seconds: 0,
            early_starts: self.early_starts,
            ..BenchOptions::default()
        };
        let bench = BenchRuntime::start(clock.clone(), options)?;
        let mut players = Vec::new();
        for name in names {
            let place = bench.place(name.clone(), [0; 32], [0; 32]);
            players.push(start(name, clock.clone(), place)?);
        }
        bench.power_on(Vec::new(), InputRouter::default())?;
        bench.send(1, BenchCommand::Resume)?;
        let cost = finish(&players, Some(&bench), &cost)?;
        for (runtime, _) in players {
            runtime.shutdown()?;
        }
        bench.shutdown()?;
        Ok(cost)
    }
}

/// How much more `now` is than `base`, in percent.
fn percent_over(now: f64, base: f64) -> f64 {
    (now / base - 1.) * 100.
}

#[allow(clippy::cast_precision_loss)] // Host-only benchmark arithmetic.
pub fn run(names: &[String], opts: &Options, cpu: Option<usize>) -> Result<(), String> {
    let sixtieths = |fields: u32| Duration::from_secs(1) * fields / 60;
    let from = sixtieths(opts.warmup);
    let window = sixtieths(opts.fields);
    let run = Run {
        from,
        until: from + window,
        count: !opts.wall_only,
        early_starts: opts.early_starts,
    };
    let row = |cost: &Cost| Row {
        instructions_per_second: cost.instructions.and_then(|count| {
            let scaled = u128::from(count) * 1_000_000_000 / window.as_nanos();
            u64::try_from(scaled).ok()
        }),
        host_instructions: cost.instructions,
        work: u64::from(opts.fields),
        milliseconds_per_field: cost.time.as_secs_f64() * 1000. / f64::from(opts.fields),
        budget: None,
    };
    let load_of = |cost: &Cost| cost.time.as_secs_f64() / window.as_secs_f64();
    let mut stages = BTreeMap::new();
    let mut alone = Vec::new();
    for (index, name) in names.iter().enumerate() {
        let cost = run
            .alone(name)
            .map_err(|error| format!("{name} alone: {error}"))?;
        println!(
            "{name} alone: {:.4} host s per emulated s, host instructions {:?}",
            load_of(&cost),
            cost.instructions
        );
        stages.insert(format!("{} {name} alone", index + 1), row(&cost));
        alone.push(cost);
    }
    let bench = run
        .together(names)
        .map_err(|error| format!("bench: {error}"))?;
    let sum = alone.iter().map(load_of).sum::<f64>();
    let most = alone.iter().map(load_of).fold(0., f64::max);
    let schedule = if opts.early_starts {
        "bench with early starts"
    } else {
        "bench"
    };
    println!(
        "{schedule}: {:.4} host s per emulated s, host instructions {:?}",
        load_of(&bench),
        bench.instructions
    );
    let instructions = alone
        .iter()
        .map(|cost| cost.instructions)
        .sum::<Option<u64>>();
    if let (Some(base), Some(now)) = (instructions, bench.instructions) {
        println!(
            "bench over the sum of the machines: {:+.2} % instructions",
            percent_over(now as f64, base as f64)
        );
    }
    println!(
        "bench over the sum of the machines: {:+.2} % time (sum {sum:.4}, longest {most:.4})",
        percent_over(load_of(&bench), sum)
    );
    let bench_row = row(&bench);
    let report = Report {
        version: 1,
        target: format!("{}-{}", std::env::consts::ARCH, std::env::consts::OS),
        cpu,
        sha1: format!("{:x}", Sha1::digest(opts.workload.as_bytes())),
        firmware_sha1: None,
        warmup: opts.warmup,
        fields: opts.fields,
        ticks: u64::try_from(window.as_nanos()).unwrap_or(u64::MAX),
        hz: 1_000_000_000,
        width: 0,
        vdp_columns: 0,
        // The threads end wherever they are when the window closes.
        state: 0,
        plain_instructions_per_second: bench_row.instructions_per_second,
        plain_ms_per_field: bench_row.milliseconds_per_field,
        profiled_ms_per_field: None,
        stages: {
            stages.insert("bench".into(), bench_row);
            stages
        },
    };
    save_and_compare(&report, opts)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_workload_names_its_machines() {
        assert_eq!(seats("dual"), None);
        assert_eq!(seats("bench:gb+idle").unwrap(), ["gb", "idle"]);
    }

    /// Two different machines run through the whole window, together and
    /// alone. What they cost is the host's business.
    #[test]
    fn a_bench_and_its_machines_run_through_the_window() {
        let run = Run {
            from: Duration::from_millis(50),
            until: Duration::from_millis(150),
            count: false,
            early_starts: false,
        };
        let names = ["gb".to_owned(), "a7800-dma".to_owned()];
        for name in &names {
            run.alone(name).unwrap();
        }
        run.together(&names).unwrap();
        assert!(run.alone("no such machine").is_err());
    }

    /// Two machines of one rate stand together at every instant, so with
    /// early starts every turn of the second one begins beside the first.
    #[test]
    fn a_bench_with_early_starts_runs_through_the_window() {
        let run = Run {
            from: Duration::from_millis(50),
            until: Duration::from_millis(150),
            count: false,
            early_starts: true,
        };
        run.together(&["gb".to_owned(), "gb".to_owned()]).unwrap();
    }
}
