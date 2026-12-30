// SPDX-License-Identifier: MPL-2.0
//! Exclusive stage boundaries and deterministic work units. A Play run
//! instantiates the empty hooks. The host owns all clocks and counters.

mod stage;
pub use stage::Stage;

pub trait Hooks: Copy {
    type Guard;
    const OBSERVED: bool = false;
    fn wants_svp_words(self) -> bool {
        false
    }
    /// Only armed inspection can split an SVP clock into instruction probes.
    /// Play and profiling hooks erase the single-clock path.
    fn wants_svp_probes(self) -> bool {
        false
    }
    /// Compile-time gate for VDP FIFO/DMA telemetry (`vdp_fifo`). Plain
    /// Play instantiates `()` hooks, so every call site is erased.
    const VDP_DMA_FIFO: bool = false;
    /// Whether this hook type performs no profiling, observation, or work counting.
    /// Only `()` overrides this to `true`. It may skip bookkeeping for the hooks.
    /// It must not choose another loop: the panel would then measure, and make the
    /// player wait for, code that Play does not run.
    fn is_noop(self) -> bool {
        false
    }
    fn wants_vdp_fifo(self) -> bool {
        Self::VDP_DMA_FIFO
    }
    fn vdp_fifo(self, _event: top_bus::VdpFifoEvent) {}
    /// Compile-time gate for bus-contention/IRQ telemetry (`bus_irq`, M4-2).
    /// Plain Play instantiates `()` hooks, so every call site is erased.
    const BUS_IRQ_TELEMETRY: bool = false;
    fn wants_bus_irq(self) -> bool {
        Self::BUS_IRQ_TELEMETRY
    }
    fn bus_irq(self, _event: top_bus::BusIrqEvent) {}
    const VDP_RASTER: bool = false;
    fn wants_vdp_raster(self) -> bool {
        Self::VDP_RASTER
    }
    fn vdp_raster(self, _event: top_bus::av::md_raster::MdRasterEvent) {}
    /// Compile-time gate for presentation layer records (`vdp_layer`).
    const VDP_LAYERS: bool = false;
    fn vdp_layer(self, _event: top_bus::av::md_layers::MdLayerEvent<'_>) {}
    /// Attribute direct SH turns to the individual CPUs and count Sub
    /// retirements on the combined Play path.
    const SPLIT_SH: bool = false;
    /// Specialized Sega PAC window. Other hosts erase both callbacks.
    const LD: bool = false;
    fn ld_line_zero(&mut self) -> &mut Option<u64> {
        unreachable!("only a PAC sink captures the raster latch")
    }
    fn cause(self) -> top_bus::observe::Cause {
        top_bus::observe::Cause::Device
    }
    fn fact(self, _: top_bus::observe::ObservationFact) {}
    fn work(self, _: Stage, _: u64) {}
    #[must_use]
    fn scope(self, stage: Stage) -> Self::Guard;
    /// A full host calibration may charge this scope to its enclosing region.
    /// Interactive/sampled profilers preserve their ordinary component scopes.
    #[must_use]
    fn inclusive_scope(self, stage: Stage) -> Self::Guard {
        self.scope(stage)
    }
}

/// Keep deterministic work and observation, but charge nested device work to
/// an enclosing inclusive region. Plain Play erases this wrapper entirely.
#[derive(Clone, Copy)]
pub(crate) struct Inclusive<H>(pub H);
impl<H: Hooks> Hooks for Inclusive<H> {
    type Guard = H::Guard;
    const OBSERVED: bool = H::OBSERVED;
    const VDP_DMA_FIFO: bool = H::VDP_DMA_FIFO;
    fn wants_vdp_fifo(self) -> bool {
        self.0.wants_vdp_fifo()
    }
    fn vdp_fifo(self, event: top_bus::VdpFifoEvent) {
        self.0.vdp_fifo(event);
    }
    const BUS_IRQ_TELEMETRY: bool = H::BUS_IRQ_TELEMETRY;
    fn wants_bus_irq(self) -> bool {
        self.0.wants_bus_irq()
    }
    fn bus_irq(self, event: top_bus::BusIrqEvent) {
        self.0.bus_irq(event);
    }
    const VDP_RASTER: bool = H::VDP_RASTER;
    fn wants_vdp_raster(self) -> bool {
        self.0.wants_vdp_raster()
    }
    fn vdp_raster(self, event: top_bus::av::md_raster::MdRasterEvent) {
        self.0.vdp_raster(event);
    }
    const VDP_LAYERS: bool = H::VDP_LAYERS;
    fn vdp_layer(self, event: top_bus::av::md_layers::MdLayerEvent<'_>) {
        self.0.vdp_layer(event);
    }
    fn cause(self) -> top_bus::observe::Cause {
        self.0.cause()
    }
    fn fact(self, fact: top_bus::observe::ObservationFact) {
        self.0.fact(fact);
    }
    fn work(self, stage: Stage, count: u64) {
        self.0.work(stage, count);
    }
    fn scope(self, stage: Stage) -> H::Guard {
        self.0.inclusive_scope(stage)
    }
}

// Plain Play instantiates a zero-sized guard with no destructor.
impl Hooks for () {
    type Guard = ();
    fn is_noop(self) -> bool {
        true
    }
    fn scope(self, _: Stage) {}
}

#[derive(Clone, Copy)]
pub struct Callbacks {
    pub enter: fn(Stage),
    pub exit: fn(Stage),
    pub work: fn(Stage, u64),
    pub sampling: Option<SampleCallbacks>,
    /// Opt in only when calibrating inclusive scheduler regions. Ordinary
    /// full and interactive profilers retain native component buckets.
    pub inclusive_regions: bool,
}
impl Callbacks {
    #[must_use]
    pub const fn with_inclusive_regions(mut self) -> Self {
        self.inclusive_regions = true;
        self
    }
}

/// Host clock endpoints used only by the sampled profiling specialization.
#[derive(Clone, Copy)]
pub struct SampleCallbacks {
    /// End the pending previous-leaf interval, and optionally start the next.
    pub boundary: fn(Stage, bool),
    /// Flush a stage's exact segment count and deterministic work units.
    pub totals: fn(Stage, u64, u64),
}
impl Hooks for Callbacks {
    type Guard = Scope;
    fn scope(self, stage: Stage) -> Scope {
        (self.enter)(stage);
        Scope(self.exit, stage)
    }
    fn work(self, stage: Stage, count: u64) {
        (self.work)(stage, count);
    }
    fn inclusive_scope(self, stage: Stage) -> Scope {
        if self.inclusive_regions && self.sampling.is_none() {
            Scope(|_| {}, stage)
        } else {
            self.scope(stage)
        }
    }
}

pub struct Scope(fn(Stage), Stage);
impl Drop for Scope {
    fn drop(&mut self) {
        (self.0)(self.1);
    }
}

const SEEN_BITS: usize = u64::BITS as usize;
/// Words of the set of stages already entered, one bit for each stage.
const SEEN_WORDS: usize = Stage::ALL.len().div_ceil(SEEN_BITS);

/// Deterministic profiling bookkeeping, outside the machine image. There are
/// no clocks here: occasional adjacent boundaries call the host sampler.
pub struct SampleState {
    callbacks: SampleCallbacks,
    current: core::cell::Cell<Stage>,
    pending: core::cell::Cell<bool>,
    remaining: core::cell::Cell<u32>,
    sequence: core::cell::Cell<u32>,
    seen: [core::cell::Cell<u64>; SEEN_WORDS],
    segments: [core::cell::Cell<u64>; Stage::ALL.len()],
    work: [core::cell::Cell<u64>; Stage::ALL.len()],
}

impl SampleState {
    #[must_use]
    pub fn new(callbacks: SampleCallbacks) -> Self {
        Self {
            callbacks,
            current: core::cell::Cell::new(Stage::Scheduler),
            pending: core::cell::Cell::new(false),
            remaining: core::cell::Cell::new(0),
            sequence: core::cell::Cell::new(0),
            seen: core::array::from_fn(|_| core::cell::Cell::new(0)),
            segments: core::array::from_fn(|_| core::cell::Cell::new(0)),
            work: core::array::from_fn(|_| core::cell::Cell::new(0)),
        }
    }

    #[must_use]
    pub fn hooks(&self) -> SampleHooks<'_> {
        SampleHooks(self)
    }

    #[inline]
    fn boundary(&self, next: Stage) {
        let previous = self.current.replace(next);
        let count = &self.segments[previous as usize];
        count.set(count.get() + 1);
        let index = next as usize;
        let seen = &self.seen[index / SEEN_BITS];
        let bit = 1_u64 << (index % SEEN_BITS);
        let first = seen.get() & bit == 0;
        seen.set(seen.get() | bit);
        self.sample(previous, first);
    }

    #[inline]
    fn sample(&self, previous: Stage, first: bool) {
        let remaining = self.remaining.get();
        let sample = remaining == 0 || first;
        if self.pending.replace(sample) || sample {
            (self.callbacks.boundary)(previous, sample);
        }
        if remaining == 0 {
            // A changing deterministic stride avoids a repeating device or
            // instruction pattern. This never changes emulated execution.
            let sequence = self.sequence.get().wrapping_add(0x9e37_79b9);
            self.sequence.set(sequence);
            self.remaining.set(128 + (sequence >> 24));
        } else {
            self.remaining.set(remaining - 1);
        }
    }

    /// Flush the last core segment and all exact deterministic work counts.
    pub fn finish(self) {
        let stage = self.current.get();
        let count = &self.segments[stage as usize];
        count.set(count.get() + 1);
        // End a pending pair without starting a timer spanning host work.
        if self.pending.get() {
            (self.callbacks.boundary)(stage, false);
        }
        for stage in Stage::ALL {
            (self.callbacks.totals)(
                stage,
                self.segments[stage as usize].get(),
                self.work[stage as usize].get(),
            );
        }
    }
}

#[derive(Clone, Copy)]
pub struct SampleHooks<'a>(&'a SampleState);

impl<'a> Hooks for SampleHooks<'a> {
    type Guard = SampleScope<'a>;

    #[inline]
    fn scope(self, stage: Stage) -> Self::Guard {
        let parent = self.0.current.get();
        self.0.boundary(stage);
        SampleScope {
            state: self.0,
            parent,
        }
    }

    #[inline]
    fn work(self, stage: Stage, count: u64) {
        let work = &self.0.work[stage as usize];
        work.set(work.get() + count);
    }
}

pub struct SampleScope<'a> {
    state: &'a SampleState,
    parent: Stage,
}

impl Drop for SampleScope<'_> {
    #[inline]
    fn drop(&mut self) {
        self.state.boundary(self.parent);
    }
}

/// For schedules whose component scopes are all direct children of Scheduler.
/// Count both boundaries on entry. Between timed pairs there is just a visit
/// count and a countdown. In particular no pending flag changes on those edges.
pub(crate) struct FlatSamples(SampleState);

impl FlatSamples {
    pub(crate) fn new(callbacks: SampleCallbacks) -> Self {
        Self(SampleState::new(callbacks))
    }

    /// A zero countdown means either start a leaf or close the preceding
    /// scheduler gap. Keep it zero until that gap ends, so the common path
    /// need not read the pending flag. First visits always get a sample,
    /// including when two new components appear back to back.
    #[cold]
    fn boundary(&self, stage: Stage, first: bool) -> Option<TimedLeaf> {
        let sampler = &self.0;
        let time_leaf = first || !sampler.pending.get();
        sampler.pending.set(time_leaf);
        let boundary = sampler.callbacks.boundary;
        if time_leaf {
            sampler.remaining.set(0);
            boundary(Stage::Scheduler, true);
            Some(TimedLeaf { boundary, stage })
        } else {
            // Closing a gap must not construct a guard. Its destructor would
            // restart the timer and charge the whole countdown to Scheduler.
            // Vary the distance to avoid locking onto a guest loop. A Jaguar
            // field can have hundreds of thousands of component visits.
            let sequence = sampler.sequence.get().wrapping_add(0x9e37_79b9);
            sampler.sequence.set(sequence);
            sampler.remaining.set(512 + (sequence >> 22));
            boundary(Stage::Scheduler, false);
            None
        }
    }

    pub(crate) fn finish(self) {
        // Each component leaves a scheduler gap. SampleState::finish counts
        // the additional gap and closes any stopwatch left on the scheduler.
        let visits = self.0.segments.iter().map(core::cell::Cell::get).sum();
        self.0.segments[Stage::Scheduler as usize].set(visits);
        self.0.finish();
    }
}

pub(crate) struct TimedLeaf {
    boundary: fn(Stage, bool),
    stage: Stage,
}

impl Drop for TimedLeaf {
    #[inline]
    fn drop(&mut self) {
        // Time the immediately following bus/scheduler gap as well.
        (self.boundary)(self.stage, true);
    }
}

impl Hooks for &FlatSamples {
    type Guard = Option<TimedLeaf>;

    #[inline]
    fn scope(self, stage: Stage) -> Self::Guard {
        debug_assert_ne!(stage, Stage::Scheduler);
        let count = &self.0.segments[stage as usize];
        let visits = count.get();
        count.set(visits + 1);
        let remaining = self.0.remaining.get();
        if visits == 0 || remaining == 0 {
            return self.boundary(stage, visits == 0);
        }
        self.0.remaining.set(remaining - 1);
        None
    }

    #[inline]
    fn work(self, stage: Stage, count: u64) {
        self.0.hooks().work(stage, count);
    }
}

/// Calibration only under a profiling specialization. Plain Play erases the
/// empty guard and its deterministic predicate. Use the same edge subsample
/// in reference/head replays; bracket overhead is retained, never credited.
#[must_use]
pub(crate) fn calendar_sample<H: Hooks>(hooks: H, stage: Stage, at: u64) -> Option<H::Guard> {
    hooks.work(stage, 1);
    let mixed = at.wrapping_mul(0x9e37_79b9_7f4a_7c15);
    ((mixed ^ (mixed >> 32)).trailing_zeros() >= 7).then(|| hooks.scope(stage))
}

pub(crate) enum InspectProfile {
    Full(Callbacks),
    Sampled(alloc::boxed::Box<SampleState>),
}

impl InspectProfile {
    pub(crate) fn new(callbacks: Callbacks) -> Self {
        match callbacks.sampling {
            Some(sampling) => Self::Sampled(alloc::boxed::Box::new(SampleState::new(sampling))),
            None => Self::Full(callbacks),
        }
    }

    pub(crate) fn finish(self) {
        if let Self::Sampled(sampled) = self {
            sampled.finish();
        }
    }
}

#[derive(Clone, Copy)]
pub(crate) struct InspectHooks<'a>(pub(crate) Option<&'a InspectProfile>);

impl<'a> Hooks for InspectHooks<'a> {
    type Guard = (Option<Scope>, Option<SampleScope<'a>>);

    fn scope(self, stage: Stage) -> Self::Guard {
        match self.0 {
            Some(InspectProfile::Full(hooks)) => (Some(hooks.scope(stage)), None),
            Some(InspectProfile::Sampled(sampler)) => (None, Some(sampler.hooks().scope(stage))),
            None => (None, None),
        }
    }

    fn work(self, stage: Stage, count: u64) {
        match self.0 {
            Some(InspectProfile::Full(hooks)) => hooks.work(stage, count),
            Some(InspectProfile::Sampled(sampler)) => sampler.hooks().work(stage, count),
            None => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::sync::atomic::{AtomicUsize, Ordering};
    static ENTER: AtomicUsize = AtomicUsize::new(0);
    static EXIT: AtomicUsize = AtomicUsize::new(0);
    static WORK: AtomicUsize = AtomicUsize::new(0);
    fn enter(_: Stage) {
        ENTER.fetch_add(1, Ordering::Relaxed);
    }
    fn exit(_: Stage) {
        EXIT.fetch_add(1, Ordering::Relaxed);
    }
    fn work(_: Stage, n: u64) {
        WORK.fetch_add(usize::try_from(n).unwrap(), Ordering::Relaxed);
    }

    #[test]
    fn flat_samples_time_rare_leaves_and_close_each_gap_at_the_next_entry() {
        use core::sync::atomic::{AtomicBool, Ordering::Relaxed};

        static PENDING: AtomicBool = AtomicBool::new(false);
        static CALLS: AtomicUsize = AtomicUsize::new(0);
        static LEAVES: AtomicUsize = AtomicUsize::new(0);
        let samples = FlatSamples::new(SampleCallbacks {
            boundary: |previous, next| {
                CALLS.fetch_add(1, Relaxed);
                if previous != Stage::Scheduler {
                    assert!(PENDING.load(Relaxed) && next);
                    LEAVES.fetch_add(1, Relaxed);
                }
                PENDING.store(next, Relaxed);
            },
            totals: |stage, segments, work| match stage {
                Stage::Scheduler => assert_eq!((segments, work), (65_540, 0)),
                Stage::JagGpu => assert_eq!((segments, work), (65_536, 65_536)),
                Stage::JagDsp | Stage::JagObjects | Stage::JagBlitter => {
                    assert_eq!((segments, work), (1, 0));
                }
                _ => assert_eq!((segments, work), (0, 0)),
            },
        });
        for visit in 0..65_536 {
            if visit == 3 {
                // Two first visits interrupt the countdown. The next GPU
                // entry closes their last gap and resumes sparse sampling.
                assert!(samples.0.remaining.get() > 0);
                for stage in [Stage::JagDsp, Stage::JagObjects] {
                    assert!(samples.scope(stage).is_some());
                }
                assert!(PENDING.load(Relaxed));
            }
            let guard = samples.scope(Stage::JagGpu);
            samples.work(Stage::JagGpu, 1);
            let timed = guard.is_some();
            drop(guard);
            assert_eq!(PENDING.load(Relaxed), timed);
            if visit == 1 || visit == 2 {
                // Open leaf, switch to its gap, close it. No leaf exit on
                // the untimed visit, and no callbacks during the countdown.
                assert_eq!(CALLS.load(Relaxed), 3);
                assert_eq!(LEAVES.load(Relaxed), 1);
            }
            if visit == 3 {
                assert!(!timed && samples.0.remaining.get() >= 512);
            }
        }
        // A final first visit leaves a gap for finish to close.
        assert!(samples.scope(Stage::JagBlitter).is_some());
        assert!(PENDING.load(Relaxed));
        samples.finish();
        assert!(!PENDING.load(Relaxed));
        assert!(LEAVES.load(Relaxed) > 40);
        assert!(CALLS.load(Relaxed) < 400);
    }

    #[test]
    fn inclusive_calibration_preserves_ordinary_and_sampled_component_scopes() {
        for (inclusive_regions, sampling, scopes) in [
            (false, None, 1),
            (true, None, 0),
            (
                true,
                Some(SampleCallbacks {
                    boundary: |_, _| {},
                    totals: |_, _, _| {},
                }),
                1,
            ),
        ] {
            ENTER.store(0, Ordering::Relaxed);
            EXIT.store(0, Ordering::Relaxed);
            WORK.store(0, Ordering::Relaxed);
            let hooks = Inclusive(Callbacks {
                enter,
                exit,
                work,
                sampling,
                inclusive_regions,
            });
            let scope = hooks.scope(Stage::Fm);
            hooks.work(Stage::Fm, 7);
            drop(scope);
            assert_eq!(ENTER.load(Ordering::Relaxed), scopes);
            assert_eq!(EXIT.load(Ordering::Relaxed), scopes);
            assert_eq!(WORK.load(Ordering::Relaxed), 7);
        }
    }
}
