// SPDX-License-Identifier: MPL-2.0
//! Exclusive stage boundaries and deterministic work units. A Play run
//! instantiates the empty hooks. The host owns all clocks and counters.

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(u8)]
pub enum Stage {
    M68000,
    Z80,
    Video,
    Vdp,
    Fm,
    Psg,
    Mix,
    Svp,
    Scheduler,
    Presentation,
    Ui,
    Panel,
    Idle,
    XPrefix,
    XScan,
    MdContext,
    MdTail,
    MdMaterialize,
    XDriver,
    XPair,
    XChip,
    LspcRender,
    LspcTiming,
    Ym2610,
    CdDrive,
    NgcdDma,
    NgcdMix,
    Recovery,
    NgcdOutput,
    BusDecode,
    Sub68000,
    CdStamp,
    XDevices,
    ShMaster,
    ShSlave,
    Tlcs900,
    NgpMcu,
    K2geRender,
    T6w28,
    NgpMix,
    SnesCpu,
    SnesPpu,
    SnesSmp,
    SnesDsp,
    NesVideo,
    PceBoard,
    PceCpu,
    PceVideo,
    PceSound,
    PceInput,
    PceExpansion,
    PcfxCpu,
    PcfxVideo,
    PcfxKing,
    PcfxAudio,
    Sally,
    MariaDma,
    A7800Raster,
    A7800Audio,
    A7800Io,
}

impl Stage {
    pub const ALL: [Self; 60] = [
        Self::M68000,
        Self::Z80,
        Self::Video,
        Self::Vdp,
        Self::Fm,
        Self::Psg,
        Self::Mix,
        Self::Svp,
        Self::Scheduler,
        Self::Presentation,
        Self::Ui,
        Self::Panel,
        Self::Idle,
        Self::XPrefix,
        Self::XScan,
        Self::MdContext,
        Self::MdTail,
        Self::MdMaterialize,
        Self::XDriver,
        Self::XPair,
        Self::XChip,
        Self::LspcRender,
        Self::LspcTiming,
        Self::Ym2610,
        Self::CdDrive,
        Self::NgcdDma,
        Self::NgcdMix,
        Self::Recovery,
        Self::NgcdOutput,
        Self::BusDecode,
        Self::Sub68000,
        Self::CdStamp,
        Self::XDevices,
        Self::ShMaster,
        Self::ShSlave,
        Self::Tlcs900,
        Self::NgpMcu,
        Self::K2geRender,
        Self::T6w28,
        Self::NgpMix,
        Self::SnesCpu,
        Self::SnesPpu,
        Self::SnesSmp,
        Self::SnesDsp,
        Self::NesVideo,
        Self::PceBoard,
        Self::PceCpu,
        Self::PceVideo,
        Self::PceSound,
        Self::PceInput,
        Self::PceExpansion,
        Self::PcfxCpu,
        Self::PcfxVideo,
        Self::PcfxKing,
        Self::PcfxAudio,
        Self::Sally,
        Self::MariaDma,
        Self::A7800Raster,
        Self::A7800Audio,
        Self::A7800Io,
    ];

    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::M68000 => "68000",
            Self::Z80 => "Z80",
            Self::Video => "VDP rendering",
            Self::Vdp => "VDP timing / registers",
            Self::Fm => "YM2612",
            Self::Psg => "PSG",
            Self::Mix => "Mixer / FIR",
            Self::Svp => "SVP",
            Self::Scheduler => "Scheduler / bus",
            Self::Presentation => "Presentation",
            Self::Ui => "Frontend",
            Self::Panel => "Performance panel",
            Self::Idle => "Idle / pacing",
            Self::XPrefix => "X adapter prefix (sampled)",
            Self::XScan => "X pair scan (sampled)",
            Self::MdContext => "MD constructor (sampled)",
            Self::MdTail => "MD window tail (sampled)",
            Self::MdMaterialize => "MD materialization",
            Self::XDriver => "X driver coordination",
            Self::XPair => "X pair coordination",
            Self::XChip => "SH phase kernels",
            Self::LspcRender => "LSPC rendering",
            Self::LspcTiming => "LSPC timing / registers",
            Self::Ym2610 => "YM2610",
            Self::CdDrive => "CD drive / decoder",
            Self::NgcdDma => "DMA / upload",
            Self::NgcdMix => "Board mix to 48 kHz",
            Self::Recovery => "Recovery checkpoint",
            Self::NgcdOutput => "Field digests / RGB output",
            Self::BusDecode => "Bus decode",
            Self::Sub68000 => "Sub 68000",
            Self::CdStamp => "Stamp graphics",
            Self::XDevices => "32X devices",
            Self::ShMaster => "SH master",
            Self::ShSlave => "SH slave",
            Self::Tlcs900 => "TLCS-900/H",
            Self::NgpMcu => "MCU peripherals (timers, DMA)",
            Self::K2geRender => "K2GE rendering",
            Self::T6w28 => "T6W28 / DACs",
            Self::NgpMix => "Pocket mixer",
            Self::SnesCpu => "S-CPU (65C816)",
            Self::SnesPpu => "S-PPU",
            Self::SnesSmp => "S-SMP (SPC700)",
            Self::SnesDsp => "S-DSP",
            Self::NesVideo => "NES video (palette, crop, NTSC)",
            Self::PceBoard => "PC Engine board",
            Self::PceCpu => "HuC6280",
            Self::PceVideo => "PC Engine video",
            Self::PceSound => "PC Engine sound",
            Self::PceInput => "PC Engine input",
            Self::PceExpansion => "PC Engine expansion",
            Self::PcfxCpu => "V810",
            Self::PcfxVideo => "PC-FX video timing",
            Self::PcfxKing => "KING / drive",
            Self::PcfxAudio => "PC-FX audio",
            Self::Sally => "Sally",
            Self::MariaDma => "MARIA DMA",
            Self::A7800Raster => "Atari 7800 raster",
            Self::A7800Audio => "Atari 7800 audio",
            Self::A7800Io => "Atari 7800 board I/O",
        }
    }

    #[must_use]
    pub const fn unit(self) -> &'static str {
        match self {
            Self::M68000
            | Self::Z80
            | Self::Sub68000
            | Self::ShMaster
            | Self::ShSlave
            | Self::Tlcs900
            | Self::SnesCpu
            | Self::SnesSmp
            | Self::PcfxCpu
            | Self::Sally => "instructions",
            Self::Video | Self::SnesPpu | Self::PceVideo | Self::A7800Raster => "dots",
            Self::MariaDma => "DMA reads",
            Self::Vdp | Self::PcfxVideo | Self::PcfxKing => "device edges",
            Self::Fm => "operator slots",
            Self::Psg => "master ticks",
            Self::PceCpu => "master clocks",
            Self::PceBoard | Self::PceExpansion => "service edges",
            Self::Mix
            | Self::NgcdMix
            | Self::NgpMix
            | Self::PceSound
            | Self::PcfxAudio
            | Self::A7800Audio => "PCM frames",
            Self::LspcRender | Self::K2geRender | Self::NesVideo => "scanlines",
            Self::T6w28 => "PSG visits",
            Self::NgpMcu | Self::A7800Io => "device updates",
            Self::Svp => "DSP edges",
            Self::SnesDsp => "DSP slots",
            Self::CdDrive => "Sub CDC host reads",
            Self::XDevices => "DREQ DMA read bytes",
            Self::Scheduler => "bus requests",
            Self::PceInput => "input effects",
            _ => "",
        }
    }
}

// SampleState keeps a bit for each stage.
const _: () = assert!(Stage::ALL.len() <= u64::BITS as usize);

pub trait Hooks: Copy {
    type Guard;
    const OBSERVED: bool = false;
    /// Compile-time gate for VDP FIFO/DMA telemetry (`vdp_fifo`). Plain
    /// Play instantiates `()` hooks, so every call site is erased.
    const VDP_DMA_FIFO: bool = false;
    /// Whether this hook type performs no profiling, observation, or work counting.
    /// Only `()` overrides this to `true`, allowing Play fast paths without altering
    /// instrumented or calibrated runs.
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

/// Deterministic profiling bookkeeping, outside the machine image. There are
/// no clocks here: occasional adjacent boundaries call the host sampler.
pub struct SampleState {
    callbacks: SampleCallbacks,
    current: core::cell::Cell<Stage>,
    pending: core::cell::Cell<bool>,
    remaining: core::cell::Cell<u32>,
    sequence: core::cell::Cell<u32>,
    seen: core::cell::Cell<u64>,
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
            seen: core::cell::Cell::new(0),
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
        let bit = 1_u64 << next as u8;
        let first = self.seen.get() & bit == 0;
        self.seen.set(self.seen.get() | bit);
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

/// Calibration only under a profiling specialization. Plain Play erases the
/// empty guard and its deterministic predicate. Use the same edge subsample
/// in reference/head replays; bracket overhead is retained, never credited.
#[must_use]
pub(crate) fn calendar_sample<H: Hooks>(hooks: H, stage: Stage, at: u64) -> Option<H::Guard> {
    hooks.work(stage, 1);
    let mixed = at.wrapping_mul(0x9e37_79b9_7f4a_7c15);
    ((mixed ^ (mixed >> 32)).trailing_zeros() >= 7).then(|| hooks.scope(stage))
}

pub(crate) enum PceInspectProfile {
    Full(Callbacks),
    Sampled(alloc::boxed::Box<SampleState>),
}

impl PceInspectProfile {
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
pub(crate) struct PceInspectHooks<'a>(pub(crate) Option<&'a PceInspectProfile>);

impl<'a> Hooks for PceInspectHooks<'a> {
    type Guard = (Option<Scope>, Option<SampleScope<'a>>);

    fn scope(self, stage: Stage) -> Self::Guard {
        match self.0 {
            Some(PceInspectProfile::Full(hooks)) => (Some(hooks.scope(stage)), None),
            Some(PceInspectProfile::Sampled(sampler)) => (None, Some(sampler.hooks().scope(stage))),
            None => (None, None),
        }
    }

    fn work(self, stage: Stage, count: u64) {
        match self.0 {
            Some(PceInspectProfile::Full(hooks)) => hooks.work(stage, count),
            Some(PceInspectProfile::Sampled(sampler)) => sampler.hooks().work(stage, count),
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
