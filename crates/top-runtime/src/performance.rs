// SPDX-License-Identifier: MPL-2.0
//! Calling-thread accounting. Suspend the parent at child entry and resume
//! it at exit. No counter, clock, TLS, or allocation is touched by plain Play.
use std::{
    cell::RefCell,
    time::{Duration, Instant},
};
pub use top_session::profile::{Callbacks, Hooks, Stage};

pub mod latency;
pub mod recording;
#[cfg(test)]
mod sampled_field_tests;

pub const STAGES: usize = Stage::ALL.len();

/// Exclusive PC Engine stages exposed through the shared performance facets.
pub const PCE_STAGES: [Stage; 6] = [
    Stage::PceBoard,
    Stage::PceCpu,
    Stage::PceVideo,
    Stage::PceSound,
    Stage::PceInput,
    Stage::PceExpansion,
];

/// PC-FX panel stages. Chip slots retain these labels when their implementations land.
pub const PCFX_STAGES: &[Stage] = &[
    Stage::PcfxCpu,
    Stage::BusDecode,
    Stage::PcfxVideo,
    Stage::PcfxKing,
    Stage::PcfxAudio,
    Stage::Psg,
    Stage::Scheduler,
    Stage::Presentation,
    Stage::Idle,
];

/// Nominal NTSC field budget for the short or long hardware field.
#[must_use]
pub const fn pcfx_field_budget(short: bool) -> Duration {
    let ticks = top_time::PcfxTimebase::LINE * if short { 262 } else { 263 };
    Duration::from_nanos(ticks * 1_000_000_000 / top_time::PcfxTimebase::RATE)
}

/// Exclusive groups shared by the 32X CD panel and the headless runner.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum X32CdGroup {
    Md,
    ShMaster,
    ShSlave,
    SubCpu,
    CdDevices,
    Coordination,
    XDevices,
    Output,
}

impl X32CdGroup {
    pub const ALL: [Self; 8] = [
        Self::Md,
        Self::ShMaster,
        Self::ShSlave,
        Self::SubCpu,
        Self::CdDevices,
        Self::Coordination,
        Self::XDevices,
        Self::Output,
    ];

    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Md => "Mega Drive",
            Self::ShMaster => Stage::ShMaster.label(),
            Self::ShSlave => Stage::ShSlave.label(),
            Self::SubCpu => "Sub CPU",
            Self::CdDevices => "CD devices",
            Self::Coordination => "Coordination",
            Self::XDevices => Stage::XDevices.label(),
            Self::Output => "Output",
        }
    }

    #[must_use]
    pub const fn stages(self) -> &'static [Stage] {
        use Stage::{
            BusDecode, CdDrive, CdStamp, Fm, M68000, MdContext, MdMaterialize, MdTail, Mix,
            Presentation, Psg, Recovery, Scheduler, ShMaster, ShSlave, Sub68000, Svp, Vdp, Video,
            XDevices, XDriver, XPair, XPrefix, XScan, Z80,
        };
        match self {
            Self::Md => &[
                M68000,
                Z80,
                Vdp,
                Fm,
                Psg,
                Svp,
                MdContext,
                MdTail,
                MdMaterialize,
            ],
            Self::ShMaster => &[ShMaster],
            Self::ShSlave => &[ShSlave],
            Self::SubCpu => &[Sub68000],
            Self::CdDevices => &[CdDrive, CdStamp],
            Self::Coordination => &[
                Scheduler, XPrefix, XScan, XDriver, XPair, Recovery, BusDecode,
            ],
            Self::XDevices => &[XDevices],
            Self::Output => &[Video, Mix, Presentation],
        }
    }

    /// A group can label one work counter. The raw stages retain their own units.
    #[must_use]
    pub const fn work_stage(self) -> Option<Stage> {
        match self {
            Self::ShMaster => Some(Stage::ShMaster),
            Self::ShSlave => Some(Stage::ShSlave),
            Self::XDevices => Some(Stage::XDevices),
            Self::SubCpu => Some(Stage::Sub68000),
            Self::CdDevices => Some(Stage::CdDrive),
            _ => None,
        }
    }

    pub fn sum<T: Copy + std::iter::Sum>(self, stages: &[T; STAGES]) -> T {
        self.stages()
            .iter()
            .map(|&stage| stages[stage as usize])
            .sum()
    }
}

#[derive(Clone, Debug)]
pub struct Measurement {
    pub wall: [Duration; STAGES],
    pub work: [u64; STAGES],
    pub instructions: Option<[u64; STAGES]>,
    /// Calibrated cost of one clock read, rounded to the nearest nanosecond
    /// for reporting. Sampled captures deduct the unrounded cost from stage
    /// totals. Zero for other captures.
    pub clock_read: Duration,
    /// Estimated clock reads inside a sampled capture. They belong to no
    /// stage: `wall` and this add up to the measured interval.
    pub unattributed: Duration,
}

impl Default for Measurement {
    fn default() -> Self {
        Self {
            wall: [Duration::ZERO; STAGES],
            work: [0; STAGES],
            instructions: None,
            clock_read: Duration::ZERO,
            unattributed: Duration::ZERO,
        }
    }
}

struct Meter {
    totals: Measurement,
    stack: Vec<Stage>,
    start: Instant,
    sampling: Option<Sampling>,
    disc: Duration,
    #[cfg(target_os = "linux")]
    counters: [Option<perf_event::Counter>; STAGES],
}

impl Meter {
    fn new(instructions: bool) -> Self {
        Self {
            totals: Measurement {
                instructions: (cfg!(target_os = "linux") && instructions).then_some([0; STAGES]),
                ..Measurement::default()
            },
            stack: Vec::with_capacity(8),
            start: Instant::now(),
            sampling: None,
            disc: top_content::disc_read_time(),
            #[cfg(target_os = "linux")]
            counters: std::array::from_fn(|_| None),
        }
    }

    // Only the active leaf's event runs. Read the PMU once per component
    // after disabling it: the kernel's live enabled/running timestamps can
    // straddle a context switch. Never scale a multiplexed count.
    #[cfg(target_os = "linux")]
    fn enable(&mut self, stage: Stage) -> std::io::Result<()> {
        let slot = &mut self.counters[stage as usize];
        if slot.is_none() {
            let mut builder = perf_event::Builder::new().observe_self();
            builder.pinned(true);
            *slot = Some(builder.build()?);
        }
        slot.as_mut().unwrap().enable()
    }

    fn stop_segment(&mut self) {
        if let Some(&stage) = self.stack.last() {
            #[cfg(target_os = "linux")]
            if self.totals.instructions.is_some()
                && self.counters[stage as usize]
                    .as_mut()
                    .is_some_and(|c| c.disable().is_err())
            {
                self.totals.instructions = None;
                self.counters = std::array::from_fn(|_| None);
            }
            self.totals.wall[stage as usize] += self.start.elapsed();
        }
    }

    fn start_segment(&mut self) {
        self.start = Instant::now();
        #[cfg(target_os = "linux")]
        if self.totals.instructions.is_some() && self.enable(*self.stack.last().unwrap()).is_err() {
            self.totals.instructions = None;
            self.counters = std::array::from_fn(|_| None);
        }
    }

    fn finish(mut self) -> Measurement {
        if let Some(sampling) = self.sampling.take() {
            // Disc reads have an account of their own, see `FieldParts`.
            let disc = top_content::disc_read_time().saturating_sub(self.disc);
            let core = std::mem::take(&mut self.totals.wall[Stage::Scheduler as usize])
                .saturating_sub(disc);
            self.totals.clock_read = sampling.clock_read.cost(1);
            self.totals.unattributed = sampling.reads_cost().min(core);
            let core = core.saturating_sub(self.totals.unattributed);
            for (total, sampled) in self.totals.wall.iter_mut().zip(sampling.partition(core)) {
                *total += sampled;
            }
        }
        #[cfg(target_os = "linux")]
        {
            let mut totals = self.totals;
            if let Some(mut counts) = totals.instructions {
                for (i, counter) in self.counters.into_iter().enumerate() {
                    if let Some(mut counter) = counter {
                        let Ok(v) = counter.read_count_and_time() else {
                            totals.instructions = None;
                            return totals;
                        };
                        if v.time_running == 0 || v.time_running != v.time_enabled {
                            totals.instructions = None;
                            return totals;
                        }
                        counts[i] = v.count;
                    }
                }
                totals.instructions = Some(counts);
            }
            totals
        }
        #[cfg(not(target_os = "linux"))]
        self.totals
    }

    fn enter(&mut self, stage: Stage) {
        self.stop_segment();
        self.stack.push(stage);
        self.start_segment();
    }

    fn exit(&mut self, stage: Stage) {
        self.stop_segment();
        debug_assert_eq!(self.stack.last(), Some(&stage));
        self.stack.pop();
        if !self.stack.is_empty() {
            self.start_segment();
        }
    }
}

// Host-side storage for occasional adjacent leaf boundaries. Core hooks count
// every segment and work unit directly, without invoking a callback each time.
struct Sampling {
    pending: Option<Instant>,
    clock_read: ClockReadCost,
    segments: [u64; STAGES],
    samples: [u64; STAGES],
    wall: [Duration; STAGES],
}

impl Sampling {
    /// `clock_read` is the part of every timed segment that is the timer's own.
    /// Left in, it makes a stage of many tiny segments look expensive.
    fn new(clock_read: ClockReadCost) -> Self {
        Self {
            pending: None,
            clock_read,
            segments: [0; STAGES],
            samples: [0; STAGES],
            wall: [Duration::ZERO; STAGES],
        }
    }

    fn boundary(&mut self, previous: Stage, sample_next: bool, mut now: impl FnMut() -> Instant) {
        if let Some(start) = self.pending.take() {
            self.wall[previous as usize] += now().saturating_duration_since(start);
            self.samples[previous as usize] += 1;
        }
        if sample_next {
            self.pending = Some(now());
        }
    }

    /// Each timed segment reads the clock when it starts and when it ends.
    fn reads_cost(&self) -> Duration {
        let samples: u128 = self.samples.iter().copied().map(u128::from).sum();
        self.clock_read.cost(2 * samples)
    }

    #[allow(clippy::cast_precision_loss)]
    fn partition(self, elapsed: Duration) -> [Duration; STAGES] {
        let weights: [f64; STAGES] = std::array::from_fn(|i| {
            if self.samples[i] == 0 {
                0.
            } else {
                // One read lies between the timestamps. Deduct it across the
                // stage: clipping each zero-tick sample separately would leave
                // excess time on samples that crossed a tick.
                let net = self.clock_read.net_weight(self.wall[i], self.samples[i]);
                net as f64 * self.segments[i] as f64 / self.samples[i] as f64
            }
        });
        let sum: f64 = weights.iter().sum();
        std::array::from_fn(|i| {
            if sum > 0. {
                elapsed.mul_f64(weights[i] / sum)
            } else if i == Stage::Scheduler as usize {
                elapsed
            } else {
                Duration::ZERO
            }
        })
    }
}

/// Keep the batch duration as the numerator of the mean until all reads
/// have been counted. A single read can take less than one clock tick.
#[derive(Clone, Copy, Default)]
struct ClockReadCost {
    batch_ns: u128,
}

impl ClockReadCost {
    const READS: u32 = 512;

    fn cost(self, reads: u128) -> Duration {
        let scale = u128::from(Self::READS);
        let nanos = self
            .batch_ns
            .saturating_mul(reads)
            .saturating_add(scale / 2)
            / scale;
        Duration::from_nanos(u64::try_from(nanos).unwrap_or(u64::MAX))
    }

    // The common scale cancels when the weights are normalised.
    fn net_weight(self, wall: Duration, samples: u64) -> u128 {
        (wall.as_nanos() * u128::from(Self::READS))
            .saturating_sub(self.batch_ns.saturating_mul(u128::from(samples)))
    }
}

/// Take the median of batch means so an interruption can spoil one batch
/// without inflating the estimate for the whole capture.
fn clock_read_cost(mut now: impl FnMut() -> Instant) -> ClockReadCost {
    let mut costs = [0; 5];
    for cost in &mut costs {
        let start = now();
        for _ in 1..ClockReadCost::READS {
            let _ = now();
        }
        *cost = now().saturating_duration_since(start).as_nanos();
    }
    costs.sort_unstable();
    ClockReadCost {
        batch_ns: costs[costs.len() / 2],
    }
}

thread_local! {
    static METER: RefCell<Option<Meter>> = const { RefCell::new(None) };
}

const CALLBACKS: Callbacks = Callbacks {
    inclusive_regions: false,
    sampling: None,
    enter: |s| METER.with_borrow_mut(|m| m.as_mut().unwrap().enter(s)),
    exit: |s| METER.with_borrow_mut(|m| m.as_mut().unwrap().exit(s)),
    work: |s, n| METER.with_borrow_mut(|m| m.as_mut().unwrap().totals.work[s as usize] += n),
};

const SAMPLED_CALLBACKS: Callbacks = Callbacks {
    sampling: Some(top_session::profile::SampleCallbacks {
        boundary: |stage, next| {
            METER.with_borrow_mut(|m| {
                m.as_mut()
                    .unwrap()
                    .sampling
                    .as_mut()
                    .unwrap()
                    .boundary(stage, next, Instant::now);
            });
        },
        totals: |stage, segments, work| {
            METER.with_borrow_mut(|m| {
                let m = m.as_mut().unwrap();
                m.sampling.as_mut().unwrap().segments[stage as usize] += segments;
                m.totals.work[stage as usize] += work;
            });
        },
    }),
    ..CALLBACKS
};

/// Estimate exclusive stages from sparse adjacent boundary pairs, retaining
/// every deterministic work counter. The estimates partition the measured
/// interval; no PMU is opened. Use `measure` for exhaustive offline profiling.
///
/// # Panics
/// Captures on a single thread cannot overlap.
pub fn measure_sampled<T>(root: Stage, run: impl FnOnce(Callbacks) -> T) -> (T, Measurement) {
    capture(false, true, root, run)
}

/// Capture one synchronous interval on this thread. Count only user mode.
///
/// # Panics
/// Captures on a single thread cannot overlap.
/// Linux returns absent counts if the PMU is denied, lost, or multiplexed.
pub fn measure<T>(
    instructions: bool,
    root: Stage,
    run: impl FnOnce(Callbacks) -> T,
) -> (T, Measurement) {
    capture(instructions, false, root, run)
}

fn capture<T>(
    instructions: bool,
    sampled: bool,
    root: Stage,
    run: impl FnOnce(Callbacks) -> T,
) -> (T, Measurement) {
    struct Reset;
    impl Drop for Reset {
        fn drop(&mut self) {
            METER.take();
        }
    }
    METER.with_borrow_mut(|m| {
        assert!(m.is_none(), "nested capture");
        // Calibrated before the meter starts, so its cost is not in the interval.
        let sampling = sampled.then(|| Sampling::new(clock_read_cost(Instant::now)));
        let mut meter = Meter::new(instructions);
        meter.sampling = sampling;
        *m = Some(meter);
    });
    let _reset = Reset;
    let hooks = if sampled {
        SAMPLED_CALLBACKS
    } else {
        CALLBACKS
    };
    let scope = hooks.scope(root);
    let value = run(hooks);
    drop(scope);
    (value, METER.take().unwrap().finish())
}

/// Live Play instruments one whole field per window. Other fields provide
/// uninstrumented thread totals and the actual paced frame interval.
pub const SAMPLE_PERIOD: u64 = 30;

#[derive(Clone, Copy, Debug)]
pub struct MldField {
    pub core: Duration,
    pub compositor: Duration,
}

#[derive(Clone, Debug)]
pub struct LiveFrame {
    pub interval: Option<Duration>,
    pub mld: Option<MldField>,
    pub idle: Duration,
    pub emulation: Duration,
    pub stages: Option<Measurement>,
    pub plain_instructions: Option<u64>,
    /// The account of the field before this one, up to this one's start.
    pub previous: Option<crate::diagnostics::FieldParts>,
}

#[derive(Default)]
pub(crate) struct Live {
    pub previous: Option<Instant>,
    pub idle: Duration,
    pub index: u64,
    pub closed: Option<crate::diagnostics::FieldParts>,
}

/// Keeps the stage split from slowing down what the player hears.
///
/// A sampled field should cost about what the fields around it do. If two
/// sampled fields in a row do not fit in a field period and take more than
/// twice the longest ordinary field before them, the session cannot be sampled
/// cheaply and gets no more hooks. The panel then keeps the field times and the
/// last splits. Two are needed because the host can delay any one field.
#[derive(Default)]
pub(crate) struct SampleGuard {
    /// The longest ordinary field since the last sampled one.
    ordinary: Duration,
    dear: u8,
}

impl SampleGuard {
    const DEAR: u8 = 2;

    pub fn allows(&self) -> bool {
        self.dear < Self::DEAR
    }

    /// A pause, a step or a load: the fields before it say nothing about the
    /// ones after it. A verdict stands.
    pub fn interrupt(&mut self) {
        self.ordinary = Duration::ZERO;
        if self.allows() {
            self.dear = 0;
        }
    }

    pub fn note(&mut self, sampled: bool, cost: Duration, period: Duration) {
        if !sampled {
            self.ordinary = self.ordinary.max(cost);
            return;
        }
        let ordinary = std::mem::take(&mut self.ordinary);
        // The first field after a start or an interruption has none to
        // compare with.
        if ordinary > Duration::ZERO {
            let dear = cost > period && cost > 2 * ordinary;
            self.dear = if dear { self.dear + 1 } else { 0 };
        }
    }
}

/// Timing attached to the exact mailbox picture, never a coalesced event.
#[derive(Clone, Copy, Debug)]
pub struct FieldTiming {
    pub emulation: Duration,
    pub idle: Duration,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn batches_recover_a_read_cost_when_the_single_read_median_is_zero() {
        // An 8 ns read on a 42 ns clock. A batch spans a non-integral
        // number of ticks, so the endpoints depend on the starting phase.
        let start = Instant::now();
        let mut elapsed = 0;
        let mut now = || {
            elapsed += 8;
            start + Duration::from_nanos(elapsed / 42 * 42)
        };
        let mut last = now();
        let mut single = [Duration::ZERO; 255];
        for delta in &mut single {
            let next = now();
            *delta = next - last;
            last = next;
        }
        single.sort_unstable();
        assert_eq!(single[single.len() / 2], Duration::ZERO);

        let cost = clock_read_cost(now);
        assert_eq!(cost.cost(1), Duration::from_nanos(8));
        assert!(cost.batch_ns.abs_diff(8 * u128::from(ClockReadCost::READS)) < 42);
    }

    #[test]
    fn fine_clock_calibration_rejects_an_interrupted_batch() {
        let start = Instant::now();
        let mut elapsed = 0;
        let cost = clock_read_cost(|| {
            elapsed += 13;
            if elapsed == 1300 {
                elapsed += 1_000_000;
            }
            start + Duration::from_nanos(elapsed)
        });
        assert_eq!(cost.cost(1000), Duration::from_micros(13));
    }

    #[test]
    fn coarse_clock_keeps_fractional_reads_across_short_samples() {
        // A 10.5 ns read advances a 42 ns clock only once every four reads.
        let start = Instant::now();
        let mut reads = 0_u64;
        let mut now = || {
            reads += 1;
            start + Duration::from_nanos(reads / 4 * 42)
        };
        let cost = clock_read_cost(&mut now);
        assert_eq!(cost.cost(1), Duration::from_nanos(11));
        assert_eq!(cost.cost(2), Duration::from_nanos(21));

        let mut sampler = Sampling::new(cost);
        let tiny = Stage::JagBlitter as usize;
        let cpu = Stage::M68000 as usize;
        let scheduler = Stage::Scheduler as usize;
        // Empty intervals measure either zero or a whole tick. They
        // should carry no weight once their clock reads have been removed.
        for _ in 0..150_000 {
            sampler.pending = Some(now());
            sampler.boundary(Stage::JagBlitter, false, &mut now);
            let _ = now(); // Vary the starting phase of the next pair.
        }
        sampler.segments[tiny] = 150_000;
        assert_eq!(sampler.wall[tiny], Duration::from_micros(1575));
        assert_eq!(sampler.reads_cost(), Duration::from_micros(3150));

        // A tick across three samples leaves 10.5 ns of work. The same
        // tick across one sample leaves 31.5 ns.
        for (stage, samples) in [(cpu, 3), (scheduler, 1)] {
            sampler.samples[stage] = samples;
            sampler.segments[stage] = samples;
            sampler.wall[stage] = Duration::from_nanos(42);
        }
        let wall = sampler.partition(Duration::from_micros(4));
        assert_eq!(wall[tiny], Duration::ZERO);
        assert_eq!(wall[cpu], Duration::from_micros(1));
        assert_eq!(wall[scheduler], Duration::from_micros(3));
    }

    #[test]
    fn clock_overhead_is_bounded_even_for_extreme_counts() {
        let mut sampler = Sampling::new(ClockReadCost {
            batch_ns: Duration::MAX.as_nanos(),
        });
        sampler.samples.fill(u64::MAX);
        assert_eq!(sampler.reads_cost(), Duration::from_nanos(u64::MAX));
        assert_eq!(sampler.clock_read.net_weight(Duration::MAX, u64::MAX), 0);
    }

    #[test]
    fn sampled_weights_partition_the_whole_interval() {
        let mut sampler = Sampling::new(ClockReadCost::default());
        sampler.segments[Stage::M68000 as usize] = 100;
        sampler.samples[Stage::M68000 as usize] = 10;
        sampler.wall[Stage::M68000 as usize] = Duration::from_micros(20);
        sampler.segments[Stage::Scheduler as usize] = 200;
        sampler.samples[Stage::Scheduler as usize] = 20;
        sampler.wall[Stage::Scheduler as usize] = Duration::from_micros(80);
        let wall = sampler.partition(Duration::from_millis(10));
        assert_eq!(wall[Stage::M68000 as usize], Duration::from_millis(2));
        assert_eq!(wall[Stage::Scheduler as usize], Duration::from_millis(8));
        assert_eq!(wall.iter().sum::<Duration>(), Duration::from_millis(10));
    }

    #[test]
    fn only_a_session_that_is_dear_to_sample_loses_its_hooks() {
        let ms = Duration::from_millis;
        // The sampled costs of one session with ordinary fields of 8 ms, and
        // one of them that the host delayed.
        let judge = |costs: &[u64], longest| {
            let mut guard = SampleGuard::default();
            guard.note(true, ms(60), ms(17));
            for &cost in costs {
                assert!(guard.allows());
                for ordinary in [8, longest, 8] {
                    guard.note(false, ms(ordinary), ms(17));
                }
                guard.note(true, ms(cost), ms(17));
            }
            guard.allows()
        };
        assert!(!judge(&[63, 63], 12));
        assert!(judge(&[63], 12), "one delayed field");
        assert!(judge(&[63, 9, 63, 9], 12), "delays apart");
        assert!(judge(&[9, 10, 9], 12));
        assert!(judge(&[40, 40], 25), "a machine that is slow anyway");
        // Dear, but it still fits in the field.
        assert!(judge(&[16, 16], 8));

        // Single steps: every field is a sampled one after an interruption.
        let mut guard = SampleGuard::default();
        for _ in 0..4 {
            guard.note(false, ms(8), ms(17));
            guard.interrupt();
            guard.note(true, ms(63), ms(17));
        }
        assert!(guard.allows());
        // Dear on both sides of a load is not twice in a row.
        for _ in 0..2 {
            guard.note(false, ms(8), ms(17));
            guard.note(true, ms(63), ms(17));
            assert!(guard.allows());
            guard.interrupt();
        }
        for _ in 0..2 {
            guard.note(false, ms(8), ms(17));
            guard.note(true, ms(63), ms(17));
        }
        assert!(!guard.allows());
        guard.interrupt();
        guard.note(false, ms(8), ms(17));
        assert!(!guard.allows(), "the verdict stands");
    }

    #[test]
    fn sampled_host_only_interval_is_not_lost() {
        let start = Instant::now();
        let ((), data) = measure_sampled(Stage::Ui, |_| {
            std::hint::black_box(1234);
        });
        let wall: Duration = data.wall.iter().sum();
        assert!(wall > Duration::ZERO);
        assert!(wall <= start.elapsed());
        assert_eq!(wall, data.wall[Stage::Ui as usize]);
        assert_eq!(data.unattributed, Duration::ZERO);
        assert!(data.instructions.is_none());
    }

    #[test]
    fn sampled_stages_after_the_scheduler_keep_their_wall_time() {
        let render = Stage::LspcRender as usize;
        let output = Stage::NgcdOutput as usize;
        let mut sampler = Sampling::new(ClockReadCost::default());
        sampler.segments[render] = 128;
        sampler.samples[render] = 1;
        sampler.wall[render] = Duration::from_micros(20);
        let mut meter = Meter::new(false);
        meter.sampling = Some(sampler);
        meter.totals.wall[Stage::Scheduler as usize] = Duration::from_millis(3);
        meter.totals.wall[output] = Duration::from_millis(1);
        let data = meter.finish();
        assert_eq!(data.wall[render], Duration::from_millis(3));
        assert_eq!(data.wall[output], Duration::from_millis(1));
    }

    #[test]
    fn clock_reads_leave_the_stages_and_keep_the_total() {
        let clock_read = Duration::from_nanos(50);
        let tiny = Stage::JagBlitter as usize;
        let scheduler = Stage::Scheduler as usize;
        let mut sampler = Sampling::new(ClockReadCost {
            batch_ns: clock_read.as_nanos() * u128::from(ClockReadCost::READS),
        });
        // A segment shorter than a clock read counts as zero, not as negative.
        sampler.pending = Some(Instant::now() + Duration::from_secs(1));
        sampler.boundary(Stage::JagBlitter, false, Instant::now);
        assert_eq!(sampler.samples[tiny], 1);
        assert_eq!(sampler.wall[tiny], Duration::ZERO);
        sampler.segments[tiny] = 1000;
        sampler.segments[scheduler] = 1000;
        sampler.samples[scheduler] = 9;
        sampler.wall[scheduler] = Duration::from_micros(9);

        let mut meter = Meter::new(false);
        meter.sampling = Some(sampler);
        meter.totals.wall[scheduler] = Duration::from_millis(3);
        let data = meter.finish();
        assert_eq!(data.clock_read, clock_read);
        assert_eq!(data.unattributed, 20 * clock_read);
        assert_eq!(data.wall[tiny], Duration::ZERO);
        let wall: Duration = data.wall.iter().sum();
        assert_eq!(wall + data.unattributed, Duration::from_millis(3));
    }

    #[test]
    fn capture_resets_after_unwinding() {
        let result = std::panic::catch_unwind(|| {
            measure_sampled(Stage::Presentation, |_| panic!("test"));
        });
        assert!(result.is_err());
        let ((), data) = measure_sampled(Stage::Presentation, |hooks| {
            hooks.work(Stage::M68000, 42);
        });
        assert_eq!(data.work[Stage::M68000 as usize], 42);
    }
}

#[cfg(test)]
mod play_tests {
    use super::*;
    use crate::RuntimeSession;
    use std::num::NonZeroU64;
    use top_host_api::{
        AudioSink, CoreSession, Effect, EffectSink, ExecutionPhase, FrameOutputs, PcmBatch,
        RunControl, RunOutcome, StateError, StateSink, VideoOut,
    };

    struct Saved(Vec<u8>);
    impl StateSink for Saved {
        fn write(&mut self, bytes: &[u8]) -> Result<(), StateError> {
            self.0.extend_from_slice(bytes);
            Ok(())
        }
    }

    struct Discard;
    impl AudioSink for Discard {
        fn push(&mut self, _: PcmBatch<'_>) {}
    }
    impl EffectSink for Discard {
        fn stage(&mut self, _: Effect) {}
    }

    fn program(words: &[u16]) -> Vec<u8> {
        let mut bytes = vec![0; 0x200];
        bytes[..8].copy_from_slice(&[0, 0xff, 0xff, 0xf0, 0, 0, 2, 0]);
        bytes.extend(words.iter().flat_map(|word| word.to_be_bytes()));
        bytes
    }

    fn check_sampled_fields<S: RuntimeSession>(make_session: impl Fn() -> S, expected: &[Stage]) {
        let run =
            |session: &mut dyn RuntimeSession, journal: &mut top_session::EffectJournal, field| {
                assert_eq!(
                    session.run_field(
                        journal,
                        field,
                        RunControl {
                            video: true,
                            audio: true,
                            audio_never_needed: false,
                            phase: ExecutionPhase::Retained,
                        },
                        &mut FrameOutputs {
                            video: VideoOut::None,
                            audio: &mut Discard,
                            effects: &mut Discard,
                        },
                    ),
                    RunOutcome::FrameDone,
                );
                session.frame_digests()
            };

        let mut plain = make_session();
        let mut sampled = make_session();
        let mut plain_journal = top_session::EffectJournal::default();
        let mut sample_journal = top_session::EffectJournal::default();
        let mut wall = [Duration::ZERO; STAGES];
        let mut main_instructions = 0;
        let mut complete_fields = 0;
        for field in 0..3 {
            let plain_digests = run(&mut plain, &mut plain_journal, field);
            let (sampled_digests, data) = measure_sampled(Stage::Presentation, |hooks| {
                sampled.set_profiling(Some(hooks));
                let digests = run(&mut sampled, &mut sample_journal, field);
                sampled.set_profiling(None);
                digests
            });
            assert_eq!(sampled_digests, plain_digests);
            complete_fields += u32::from(plain_digests.is_some());
            main_instructions += data.work[Stage::M68000 as usize];
            for (sum, elapsed) in wall.iter_mut().zip(data.wall) {
                *sum += elapsed;
            }
        }
        let total: Duration = wall.iter().sum();
        assert!(wall[Stage::Presentation as usize] < total.mul_f64(0.9));
        assert!(main_instructions > 0);
        assert!(complete_fields > 0);
        for &stage in expected {
            assert!(wall[stage as usize] > Duration::ZERO, "{}", stage.label());
        }
    }

    thread_local! {
        /// Stage boundaries and work units of the sampled fields.
        static SNES: std::cell::RefCell<([u64; STAGES], [u64; STAGES])> =
            const { std::cell::RefCell::new(([0; STAGES], [0; STAGES])) };
    }

    /// A cartridge that scrolls on every line by HDMA, so that the S-PPU has to
    /// catch up at least once per line.
    fn snes_session() -> top_session::SnesSession {
        let mut rom = vec![0; 0x8000];
        let mut code = vec![0x78, 0xd8, 0xe2, 0x30]; // SEI / CLD / SEP #$30
        for (register, value) in [
            (0x2105_u16, 1),
            (0x212c, 1),
            (0x4310, 0),    // One byte per line ...
            (0x4311, 0x0d), // ... to BG1HOFS ...
            (0x4312, 0),    // ... from $9000.
            (0x4313, 0x90),
            (0x4314, 0),
            (0x420c, 2),
            (0x2100, 0x0f),
        ] {
            let [low, high] = register.to_le_bytes();
            code.extend([0xa9, value, 0x8d, low, high]); // LDA # / STA
        }
        code.extend([0xee, 0x01, 0x01, 0x80, 0xfb]); // INC $0101 / BRA -5
        rom[..code.len()].copy_from_slice(&code);
        for (line, entry) in (0_u8..224).zip(rom[0x1000..].chunks_exact_mut(2)) {
            entry.copy_from_slice(&[1, line]);
        }
        rom[0x7ffc..0x7ffe].copy_from_slice(&0x8000_u16.to_le_bytes());
        top_session::SnesSession::boot(top_session::SnesBoot {
            board: top_core::snes::Board::default(),
            mapper: top_core::snes::cart::Mapper::LoRom {
                lower_rom: true,
                full_sram: false,
            },
            rom: rom.into(),
            sram_len: 0,
            battery_backed: false,
            initial_sram: None,
            power: top_core::snes::board::PowerOnPolicy::Zeroed,
            instance: NonZeroU64::MIN,
            ipl: top_core::snes::IplRequest::OpenIpl,
            mode: top_core::snes::BootMode::Play,
            peripherals: [top_session::SnesPeripheral::Pad; 2],
            machine_altering_options: Vec::new(),
        })
        .unwrap()
    }

    /// The panel must not slow the game down that it measures. A field costs
    /// what an ordinary one does plus its stage boundaries, a few nanoseconds
    /// each. The reference loop has one pair per master clock for the S-PPU
    /// alone, which is more than 700 000 in a field.
    #[test]
    fn a_sampled_snes_field_runs_the_play_loop_with_few_boundaries() {
        const FIELDS: u64 = 4;
        let sampling = top_session::profile::SampleCallbacks {
            boundary: |_, _| {},
            totals: |stage, segments, work| {
                SNES.with_borrow_mut(|(all_segments, all_work)| {
                    all_segments[stage as usize] += segments;
                    all_work[stage as usize] += work;
                });
            },
        };
        let hooks = Callbacks {
            enter: |_| {},
            exit: |_| {},
            work: |_, _| {},
            sampling: Some(sampling),
            inclusive_regions: false,
        };
        let run = |session: &mut top_session::SnesSession, journal: &mut _, field| {
            let mut pcm = crate::audio::PcmQueue::default();
            let outcome = RuntimeSession::run_field(
                session,
                journal,
                field,
                RunControl {
                    video: true,
                    audio: true,
                    audio_never_needed: false,
                    phase: ExecutionPhase::Retained,
                },
                &mut FrameOutputs {
                    video: VideoOut::None,
                    audio: &mut pcm,
                    effects: &mut Discard,
                },
            );
            assert_eq!(outcome, RunOutcome::FrameDone);
            let mut state = Saved(Vec::new());
            session
                .save_state(top_host_api::StateContext::SameBinary, &mut state)
                .unwrap();
            (session.frame_digests(), state.0)
        };
        let (mut plain, mut sampled) = (snes_session(), snes_session());
        let mut plain_journal = top_session::EffectJournal::default();
        let mut sampled_journal = top_session::EffectJournal::default();
        for field in 0..FIELDS {
            let expected = run(&mut plain, &mut plain_journal, field);
            sampled.set_profiling(Some(hooks));
            let measured = run(&mut sampled, &mut sampled_journal, field);
            sampled.set_profiling(None);
            assert!(expected.0.is_some());
            assert_eq!(measured.0, expected.0, "field {field}");
            assert!(measured.1 == expected.1, "state of field {field}");
        }
        SNES.with_borrow(|(segments, work)| {
            for stage in [
                Stage::SnesCpu,
                Stage::SnesPpu,
                Stage::SnesSmp,
                Stage::SnesDsp,
            ] {
                assert!(work[stage as usize] > 0, "{}", stage.label());
                assert!(segments[stage as usize] > 0, "{}", stage.label());
            }
            let ppu = segments[Stage::SnesPpu as usize] / FIELDS;
            assert!((100..2_000).contains(&ppu), "{ppu} S-PPU segments");
            let all = segments.iter().sum::<u64>() / FIELDS;
            assert!(all < 100_000, "{all} stage boundaries");
        });
    }

    #[test]
    fn sampled_cooperative_32x_play_attributes_component_time() {
        let mut cartridge = Vec::new();
        // Install a RAM routine that enables the adapter and releases both SH-2s.
        for (i, word) in [0x33fc, 1, 0xa1, 0x5100, 0x33fc, 3, 0xa1, 0x5100, 0x60fe]
            .into_iter()
            .enumerate()
        {
            cartridge.extend([0x33fc, word, 0xff, u16::try_from(i * 2).unwrap()]);
        }
        cartridge.extend([0x4ef9, 0xff, 0]);
        let mut master = Box::new([0; 2048]);
        let mut slave = Box::new([0; 1024]);
        // Reset vectors followed by a looping SH-2 BRA and its NOP delay slot.
        let sh = [0, 0, 0, 8, 6, 3, 0xf0, 0, 0xaf, 0xfe, 0, 9];
        master[..sh.len()].copy_from_slice(&sh);
        slave[..sh.len()].copy_from_slice(&sh);
        let session = || {
            top_session::MdSettings::default()
                .load_s32x(
                    &program(&cartridge),
                    top_session::Format::Raw,
                    Box::default(),
                    top_core::S32xFirmware {
                        overlay: Box::new([0; 256]),
                        master: master.clone(),
                        slave: slave.clone(),
                    },
                    NonZeroU64::MIN,
                    None,
                )
                .unwrap()
        };
        check_sampled_fields(
            session,
            &[
                Stage::M68000,
                Stage::Video,
                Stage::Vdp,
                Stage::Mix,
                Stage::XDriver,
                Stage::XPair,
                Stage::XChip,
                Stage::XDevices,
                Stage::MdTail,
            ],
        );
    }

    #[test]
    fn sampled_line_slice_mega_cd_play_attributes_component_time() {
        use top_core::{
            Board, CdBios, CdBiosStatus, CdModel, CdRegion, Mode2Config, System, WordRamProfile,
        };
        let mut main = vec![
            // Request the Sub bus, then wait for the reset / bus handshake.
            0x13fc, 2, 0xa1, 0x2001, 0x0839, 1, 0xa1, 0x2001, 0x67f6,
            // Install the Sub reset vectors in program RAM.
            0x23fc, 7, 0xfff0, 2, 0, 0x23fc, 0, 0x80, 2, 4,
        ];
        for (i, word) in [
            0x33fc, 4, 0xff, 0x8036, // Enable CDD communication.
            0x33fc, 0x0400, 0xff, 0x805e, // Stamp image base.
            0x33fc, 8, 0xff, 0x8062, // Eight dots, one line.
            0x33fc, 1, 0xff, 0x8064, 0x33fc, 0x0c00, 0xff, 0x8066, // Start the stamp job.
            0x60fe,
        ]
        .into_iter()
        .enumerate()
        {
            main.extend([0x33fc, word, 2, 0x80 + u16::try_from(i * 2).unwrap()]);
        }
        // Give Sub Word RAM, release reset and bus request, then loop on Main.
        main.extend([0x13fc, 2, 0xa1, 0x2003, 0x13fc, 1, 0xa1, 0x2001, 0x60fe]);
        let mut bytes = program(&main);
        bytes.resize(top_core::CD_BIOS_LEN, 0);
        bytes[0x70..0x72].copy_from_slice(&[0xff, 0xff]);
        let session = || {
            top_session::NativeSession::new_no_disc(
                System::power_on_mode2(
                    Mode2Config {
                        board: Board::EARLY_NTSC,
                        options: top_core::MdOptions::default(),
                        bios: CdBios::new(
                            bytes.clone().into_boxed_slice(),
                            CdRegion::Usa,
                            CdModel::Model1,
                            CdBiosStatus::Candidate,
                        )
                        .unwrap(),
                        phase: 0,
                        drive_phase: 0,
                        strict: false,
                        word: WordRamProfile::default(),
                    },
                    Box::default(),
                    NonZeroU64::MIN,
                )
                .unwrap(),
            )
            .unwrap()
        };
        check_sampled_fields(
            session,
            &[
                Stage::M68000,
                Stage::Sub68000,
                Stage::Video,
                Stage::Mix,
                Stage::CdDrive,
                Stage::CdStamp,
            ],
        );
    }
}

/// Measurement only: gives the SH-2 counts the instruction counter.
pub fn count_sh2() {
    thread_local! {
        static COUNTER: std::cell::RefCell<perf_event::Counter> = {
            let mut counter = perf_event::Builder::new().observe_self().build().unwrap();
            counter.enable().unwrap();
            std::cell::RefCell::new(counter)
        };
    }
    let _ = top_core::sh2_counts::CLOCK
        .set(|| COUNTER.with(|counter| counter.borrow_mut().read().unwrap()));
}
