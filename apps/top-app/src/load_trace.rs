// SPDX-License-Identifier: MPL-2.0
//! Host-only, opt-in wall timing. Disabled traces read no clock, allocate
//! nothing, format nothing and write nothing (only an Option check per span).
use std::{
    collections::{BTreeMap, HashSet},
    sync::{
        Arc, Mutex, OnceLock,
        atomic::{AtomicU8, AtomicU64, Ordering},
    },
    time::{Duration, Instant},
};

#[derive(Clone, Default)]
pub(crate) struct Trace(Option<Arc<Load>>);
struct Load {
    id: u64,
    started: Instant,
    // 0: active, 1: first frame shown, 2: abandoned/refused.
    ended: AtomicU8,
    seen: Mutex<HashSet<&'static str>>,
    repeated: Mutex<BTreeMap<&'static str, Repeated>>,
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
}

impl Trace {
    pub fn start() -> Self {
        static ENABLED: OnceLock<bool> = OnceLock::new();
        Self::enabled(
            *ENABLED.get_or_init(|| std::env::var_os("TOP_LOAD_TRACE").is_some_and(|v| v == "1")),
        )
    }

    #[cfg(test)]
    pub(crate) fn for_test() -> Self {
        Self::enabled(true)
    }

    fn enabled(enabled: bool) -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(1);
        if !enabled {
            return Self::default();
        }
        let load = Arc::new(Load {
            id: NEXT.fetch_add(1, Ordering::Relaxed),
            started: Instant::now(),
            ended: AtomicU8::new(0),
            seen: Mutex::new(HashSet::new()),
            repeated: Mutex::new(BTreeMap::new()),
        });
        load.write("open", load.started, load.started);
        Self(Some(load))
    }

    pub fn step(&self, name: &'static str) -> Option<Span> {
        let load = self
            .0
            .as_ref()
            .filter(|load| load.ended.load(Ordering::Relaxed) == 0)?;
        Some(Span {
            load: Arc::clone(load),
            name,
            started: Instant::now(),
            aggregate: false,
        })
    }

    /// Repaint scopes can run many times while the worker is preparing. Keep
    /// their first occurrence so idle UI redraws do not swamp load diagnostics.
    pub fn step_once(&self, name: &'static str) -> Option<Span> {
        let load = self
            .0
            .as_ref()
            .filter(|load| load.ended.load(Ordering::Relaxed) == 0)?;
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
        let mut span = self.step(name)?;
        span.aggregate = true;
        Some(span)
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
        {
            let end = Instant::now();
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
        if self.load.ended.load(Ordering::Relaxed) != 2 {
            let end = Instant::now();
            if self.aggregate {
                let elapsed = end - self.started;
                let mut samples = self
                    .load
                    .repeated
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                let sample = samples.entry(self.name).or_default();
                sample.total += elapsed;
                sample.max = sample.max.max(elapsed);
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
    fn disabled_trace_never_creates_a_load_or_span() {
        let mut trace = Trace::enabled(false);
        assert!(trace.0.is_none());
        assert!(trace.step("disabled").is_none());
        assert!(trace.repeated("disabled").is_none());
        trace.finish("closed");
    }
    #[test]
    fn completion_is_shared_and_stops_future_frame_instrumentation() {
        let mut trace = Trace::enabled(true);
        let worker = trace.clone();
        assert!(worker.step("worker").is_some());
        trace.finish("first_presented_frame");
        assert!(worker.step("later_frame").is_none());
        assert!(trace.0.is_none());
    }
}
