// SPDX-License-Identifier: MPL-2.0
use alloc::vec::Vec;
use core::{cmp::Ordering, num::NonZeroU32};

use top_bus::{
    Apply, Class, CycleReq, CycleStatus, Event, Flow, Observer, ProbeEvent, Reservation,
};
use top_state::{Cursor, HashCache, Pending, Put, Scratch, Slot, StateError, Stateful, Synced};
use top_time::{DomainId, DomainTimebase, Time, Timebase};

use crate::{
    MachineOwner,
    run::{StopPlan, StopWorkspace},
    x32cd::ids::{self, CD_SLOTS, LocalMaster},
};

/// Scheduling policy selected by an execution policy.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum TableKind {
    /// Use the board's declared dependencies.
    Fast,
    /// Use the board's exact scheduling table.
    Exact,
    /// Check the board's declared dependencies during execution.
    Audit,
}

/// Resource IDs are also the IDs used in application streams.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(u8)]
pub enum Resource {
    Main,
    Sound,
    Bridge,
    Board,
    Vdp,
    Global,
    PairBus,
    Sdram,
    Cartridge,
    CartridgeSave,
    AdapterControl,
    Comm,
    Dreq,
    AdapterLines,
    X32VdpRegisters,
    X32Cram,
    X32DrawPage,
    X32DisplayPage,
    Pwm,
    MasterSh2Private,
    SlaveSh2Private,
    CdPrgRam,
    CdWordRam,
    CdSubBus,
}

impl Resource {
    pub(crate) const COUNT: usize = Self::SlaveSh2Private as usize + 1;
}

/// Maximum number of masters representable by a resource mask.
pub const MAX_MASTERS: usize = u8::BITS as usize;

const fn master_mask(masters: usize) -> u8 {
    u8::MAX >> (MAX_MASTERS - masters)
}

/// A `&'static` reference to a [`ResourceTable`] with a single address in the
/// whole program.
///
/// Scheduler caches key on the table's address (the MD scheduling policy
/// and the 32X pair calendar policy). `&CONST` names a promoted constant,
/// which the compiler may emit once per codegen unit. With generic sharing
/// off (opt-level 2 and up), a generic `table()` then returns a different
/// address for the same table depending on its caller, and every borrow
/// looks like a policy change (#266). A block-local `static` is one item.
#[macro_export]
macro_rules! static_table {
    ($table:expr) => {{
        static STATIC_TABLE: $crate::ResourceTable = $table;
        &STATIC_TABLE
    }};
}
pub(crate) use crate::static_table;

/// Declare dense master IDs in stable identity order, with an associated
/// `COUNT`. Append new masters only after reviewing the table fingerprint
/// and savestate identity. The count is checked at compile time.
#[macro_export]
macro_rules! register_masters {
    ($vis:vis $name:ident { $($slot:ident),+ $(,)? }) => {
        #[doc = "Dense master IDs in stable identity order."]
        #[repr(u8)]
        $vis enum $name { $(#[doc = "Registered master slot."] $slot),+ }

        impl $name {
            #[doc = "Number of registered masters."]
            $vis const COUNT: usize = [$(Self::$slot),+].len();
        }

        const _: () = assert!($name::COUNT <= $crate::MAX_MASTERS);
    };
}
pub(crate) use crate::register_masters;

/// Static touch and influence sets for a composition (ADR-0002 §3).
/// Rows are indexed by stable resource and master IDs. Resources beyond the
/// supplied rows are absent from this composition.
pub struct ResourceTable {
    pub(crate) touchers: &'static [u8],
    pub(crate) influencers: [u8; MAX_MASTERS],
    pub(crate) global: bool,
    pub(crate) x32_cart_trace: bool,
    pub(crate) audit: bool,
    /// Incorporates the composition's local decode and scheduling rules.
    pub(crate) describe: fn(u64) -> u64,
}

impl ResourceTable {
    /// Build the Global Exact table for the composition's resource prefix.
    /// `describe` incorporates the local decode and scheduling rules into
    /// the fingerprint, even when the dependency rows are collapsed.
    ///
    /// # Panics
    /// The master count must fit in a mask and the table must include Global.
    #[must_use]
    pub const fn exact<const M: usize, const R: usize>(describe: fn(u64) -> u64) -> Self {
        assert!(M > 0 && M <= MAX_MASTERS);
        assert!(R > Resource::Global as usize && R <= Resource::CdSubBus as usize + 1);
        Self {
            touchers: &const { [master_mask(M); R] },
            influencers: [master_mask(M); MAX_MASTERS],
            global: true,
            x32_cart_trace: false,
            audit: false,
            describe,
        }
    }

    /// Declare a Fast table with one toucher mask per resource and one
    /// influencer mask per master slot. Validate it with [`Self::closed`]
    /// against the composition's registered master count.
    #[must_use]
    pub const fn declared(
        touchers: &'static [u8],
        influencers: [u8; MAX_MASTERS],
        describe: fn(u64) -> u64,
    ) -> Self {
        Self {
            touchers,
            influencers,
            global: false,
            x32_cart_trace: false,
            audit: false,
            describe,
        }
    }

    /// Enable dependency auditing.
    #[must_use]
    pub const fn with_audit(mut self) -> Self {
        self.audit = true;
        self
    }

    /// Enable global scheduling. Non-audit tables must satisfy the exact
    /// mask requirements checked by [`Self::closed`].
    #[must_use]
    pub const fn with_global_schedule(mut self) -> Self {
        self.global = true;
        self
    }

    /// Select the serialized cartridge observation stream for boards that
    /// support it. This flag does not contribute to the fingerprint.
    #[must_use]
    pub const fn with_serial_stream(mut self, enabled: bool) -> Self {
        self.x32_cart_trace = enabled;
        self
    }

    /// Whether the table uses global scheduling.
    #[inline]
    #[must_use]
    pub const fn is_global(&self) -> bool {
        self.global
    }

    /// Whether the table enables auditing.
    #[inline]
    #[must_use]
    pub const fn is_audit(&self) -> bool {
        self.audit
    }

    /// Incorporate the board's declared policy into an existing digest seed.
    #[inline]
    #[must_use]
    pub fn describe_policy(&self, seed: u64) -> u64 {
        (self.describe)(seed)
    }

    /// Mask of masters touching this resource, or zero for an absent row.
    #[inline]
    #[must_use]
    pub const fn touchers(&self, resource: Resource) -> u8 {
        let i = resource as usize;
        if i < self.touchers.len() {
            self.touchers[i]
        } else {
            0
        }
    }

    /// Mask of masters influencing this master, or zero for an invalid slot.
    #[inline]
    #[must_use]
    pub fn influencers(&self, master: u8) -> u8 {
        self.influencers
            .get(usize::from(master))
            .copied()
            .unwrap_or(0)
    }

    /// Stable identifier of the declared masks and execution policy.
    #[must_use]
    pub fn fingerprint(&self) -> u64 {
        let seed = top_state::xxh64(0, self.touchers);
        let seed = top_state::xxh64(seed, &self.influencers);
        (self.describe)(top_state::xxh64(
            seed,
            &[u8::from(self.global), u8::from(self.audit)],
        ))
    }

    /// Check that every toucher is installed and that a master's bound
    /// includes every other toucher of each resource it touches.
    #[must_use]
    pub const fn closed(&self, masters: usize) -> bool {
        if masters == 0
            || masters > MAX_MASTERS
            || self.touchers.len() > Resource::CdSubBus as usize + 1
        {
            return false;
        }
        let present = master_mask(masters);
        let mut master = 0;
        while master < MAX_MASTERS {
            if self.influencers[master] & !present != 0 {
                return false;
            }
            master += 1;
        }
        let exact = self.global && !self.audit;
        if exact && self.touchers(Resource::Global) != present {
            return false;
        }
        let mut resource = 0;
        while resource < self.touchers.len() {
            let touchers = self.touchers[resource];
            if touchers & !present != 0 || (exact && touchers != present) {
                return false;
            }
            let mut master = 0;
            while master < masters {
                let own = 1 << master;
                if touchers & own != 0 && touchers & !own & !self.influencers[master] != 0 {
                    return false;
                }
                master += 1;
            }
            resource += 1;
        }
        true
    }

    /// Check independent route and device declarations against the table.
    /// Include each arbiter on a route as its own requirement.
    #[must_use]
    pub const fn covers(&self, requirements: &[(Resource, u8)]) -> bool {
        let mut i = 0;
        while i < requirements.len() {
            let (resource, required) = requirements[i];
            if required & !self.touchers(resource) != 0 {
                return false;
            }
            i += 1;
        }
        true
    }
}

/// Global master IDs for the Mega Drive and cartridge 32X compositions.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(u8)]
pub enum MasterSlot {
    M68000 = 0,
    Z80 = 1,
    MdVdpDma = 2,
    MasterSh2 = 3,
    SlaveSh2 = 4,
    MasterDmac = 5,
    SlaveDmac = 6,
}

impl MasterSlot {
    #[must_use]
    pub const fn default_rank(self) -> u8 {
        self as u8
    }
}

/// Counter slots for independent arbiters. The first two match the MD buses.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(u8)]
pub enum ArbiterId {
    Main,
    Sound,
    Pair,
    Cartridge,
    GgSeatA,
    GgSeatB,
}

impl ArbiterId {
    const COUNT: usize = Self::GgSeatB as usize + 1;
}

/// A statically assembled machine and its resource tables.
pub trait Composition: 'static {
    /// Board state governed by this composition.
    type Machine: Stateful;
    /// Development serial oracle uses the same one-step policy on every entry.
    #[doc(hidden)]
    const SINGLE_STEP: bool = false;
    #[doc(hidden)]
    const REFERENCE_DOMAIN: DomainId = DomainId::Md;
    /// The returned address is the table's identity: hand out a `static`
    /// (see `static_table!`), never `&CONST`.
    fn table(kind: TableKind) -> &'static ResourceTable;
    /// Check a construction-bound profile before taking recovery, even at a zero cut.
    #[doc(hidden)]
    fn admits<X: Exec>(_machine: &Self::Machine, _exec: &X, _kind: TableKind) -> bool {
        true
    }
    /// An external live device can make machine state operations unavailable.
    #[doc(hidden)]
    fn state_refusal(_machine: &Self::Machine) -> Option<&'static str> {
        None
    }
    /// Mark device-local state for retries within this one run only.
    #[doc(hidden)]
    fn mark_private_recovery(_machine: &mut Self::Machine) -> bool {
        false
    }

    #[doc(hidden)]
    fn master_rank(_machine: &Self::Machine, master: u8) -> u8 {
        master
    }

    #[doc(hidden)]
    #[must_use]
    fn device_can_stop(_machine: &Self::Machine) -> bool {
        false
    }

    /// The grid a machine runs on. A composition with one grid per board
    /// profile (Neo Geo AES and MVS) answers from its resolved profile.
    #[doc(hidden)]
    fn reference_domain(_machine: &Self::Machine) -> DomainId {
        Self::REFERENCE_DOMAIN
    }

    /// Normalize a host target before any execution or recovery state changes.
    #[doc(hidden)]
    fn normalize_target(_machine: &Self::Machine, target: Time) -> Option<Time> {
        Some(target)
    }

    /// Local reference bounds for a domain-qualified exclusive interval.
    #[doc(hidden)]
    fn reference_bounds(machine: &Self::Machine, from: Time, target: Time) -> Option<(u64, u64)> {
        let domain = Self::reference_domain(machine);
        (from.domain == domain && target.domain == domain && from.edge <= target.edge)
            .then_some((from.edge, target.edge))
    }

    #[doc(hidden)]
    fn cd_observation_clock(_machine: &Self::Machine) -> Option<(DomainTimebase, bool)> {
        None
    }

    #[doc(hidden)]
    fn run_interval<X: Exec>(
        machine: &mut Self::Machine,
        exec: &mut Execution<'_, X>,
        from: u64,
        _target: Time,
    ) -> Result<(), (Time, RunFault)> {
        Self::run(machine, exec, from);
        Ok(())
    }

    /// Initial scalar storage for state operations on this board.
    fn scalar_seed(machine: &Self::Machine) -> <Self::Machine as Stateful>::Scalars;

    /// Execute from the supplied entry edge up to the exclusive pass bound.
    fn run<X: Exec>(machine: &mut Self::Machine, exec: &mut Execution<'_, X>, from: u64);
}

#[cfg(test)]
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum SchedulerPath {
    StartTouchers,
    InlinePeerCheck,
    InactiveInfluencers,
    RunningSource,
    GeneralSource,
    MainEntry,
    SoundEntry,
    DeviceEntry,
    SettledInterrupt,
    GeneralInterrupt,
    X32MWindow,
    X32MainWait,
    X32MainService,
    X32XWindow,
    X32PeerBound,
    X32MPost,
    X32XPost,
    X32InitiatorBlocked,
    X32CartWait,
    X32CartGrant,
    X32MEffect,
    X32XEffect,
    X32MResume,
    X32XResume,
    X32BoardAdvance,
    X32LocalGrant,
    X32CartOpen,
    X32LiveCartGrant,
    X32OwnerGrant,
    X32OwnerReceipt,
    X32OwnerWindow,
    X32LiveCartReady,
    X32LiveCartEnd,
    X32Equality,
    X32TargetCut,
    X32PlayWindow,
    X32PairBatch,
    X32PairInline,
    X32PairDma,
    X32PairWake,
    X32PairWatchdog,
    X32PairDormant,
    X32PairSerial,
    X32PairContend,
    X32PairRetain,
    X32PairGrant,
    X32PairReceipt,
    X32PairPost,
    X32PairWrite,
    X32PairRead,
    X32PairIo,
    X32PairOpen,
    X32BootRead,
    X32AdapterPeer,
    X32AdapterWindow,
    X32CommMdGrant,
    X32CommShGrant,
    X32CommMdEffect,
    X32CommShEffect,
    X32CommDisjoint,
    X32CommOverlap,
    X32ExternalInput,
    EarlyEffect,
}

pub trait Exec {
    /// A lifetime-independent calendar policy identity. Borrowed/custom
    /// policies conservatively decline retention unless they supply one.
    fn calendar_policy_id(&self) -> Option<core::any::TypeId> {
        None
    }
    fn wants_pc_registers(&self, _master: u8, _pc: u32) -> bool {
        false
    }
    fn hooks(&self) -> impl crate::profile::Hooks + use<Self> {}
    fn pce_hooks(&self) -> impl crate::profile::Hooks + '_ {
        self.hooks()
    }
    fn md_device_hooks(&self) -> impl crate::profile::Hooks + '_ {
        self.hooks()
    }
    fn md_hooks(
        &self,
        _: impl FnOnce() -> top_bus::observe::Cause,
    ) -> impl crate::profile::Hooks + '_ {
        self.hooks()
    }
    type Obs: Observer;
    const OBSERVED: bool = Self::Obs::ENABLED;
    /// Deliver each consumed TLCS-900/H instruction byte. These two items name one system on
    /// the shared trait. Replace them with a generic instruction-byte hook when a second CPU
    /// needs byte-level observation.
    const NGP_TRACE: bool = false;
    #[doc(hidden)]
    fn ngp_instruction_byte(&mut self, _: crate::ngp::InstructionByte<'_>) {}
    #[doc(hidden)]
    fn ngp_sound_event(&mut self, _: crate::ngp::SoundEvent) {}
    /// Offer each element boundary of a TLCS-900/H block repeat to `ngp_iteration`. Off, the
    /// engine never reaches the hook, so an unobserved run keeps its cost.
    const NGP_ITERATIONS: bool = false;
    /// Whether the observer currently wants the boundaries offered by `NGP_ITERATIONS`.
    #[doc(hidden)]
    fn ngp_iterations(&self) -> bool {
        false
    }
    #[doc(hidden)]
    fn ngp_iteration(&mut self, _: crate::ngp::InstructionIteration<'_>) {}
    const STEPPED: bool;
    const COUNTED: bool = false;
    #[cfg(feature = "x32-bench")]
    const STRUCTURAL: bool = false;
    #[cfg(feature = "x32-bench")]
    fn structural(&self, _: crate::structural::Record) {}
    #[cfg(feature = "serial-measurement")]
    const MEASURE: bool = false;
    #[cfg(feature = "serial-measurement")]
    fn measurement(&mut self, _: crate::measurement::Measurement) {}
    #[cfg(feature = "serial-measurement")]
    fn measurement_frame(&mut self, _: crate::measurement::FrameBoundary) {}
    #[cfg(feature = "serial-measurement")]
    fn cd_measurement(&mut self, _: Time, _: crate::measurement::CdWork) {}
    /// Optional per-phase debugger output for an exact, single-edge MD pass.
    #[doc(hidden)]
    fn md_activity(&mut self) -> Option<&mut [MasterActivity; 2]> {
        None
    }
    #[doc(hidden)]
    fn sub_activity(&mut self) -> Option<&mut MasterActivity> {
        None
    }
    fn counters(&mut self) -> Option<&mut Counters> {
        None
    }
    #[cfg(test)]
    #[allow(private_interfaces)]
    fn path_hit(&self, _: SchedulerPath) {}
    fn observer(&mut self) -> Option<&mut Self::Obs>;
    fn table_kind(&self) -> TableKind;
    fn steps(&self) -> NonZeroU32;
    fn stopping(&self) -> bool;
    fn resumed(&self, event: &ProbeEvent) -> bool;
    #[doc(hidden)]
    fn resume_set(&self) -> Option<&ResumeSet> {
        None
    }
}

/// Keep the caller's observation and recovery policy while the development
/// board fixes its CPU budget. Shipping Play keeps its own monomorphization.
pub(crate) struct SingleStep<'a, X>(pub(crate) &'a mut X);

impl<'a, X: Exec> Exec for SingleStep<'a, X> {
    type Obs = X::Obs;
    const OBSERVED: bool = X::OBSERVED;
    const NGP_TRACE: bool = X::NGP_TRACE;
    const NGP_ITERATIONS: bool = X::NGP_ITERATIONS;
    const STEPPED: bool = true;
    const COUNTED: bool = X::COUNTED;

    fn steps(&self) -> NonZeroU32 {
        NonZeroU32::MIN
    }
    fn table_kind(&self) -> TableKind {
        match self.0.table_kind() {
            TableKind::Fast => TableKind::Exact,
            kind => kind,
        }
    }
    fn calendar_policy_id(&self) -> Option<core::any::TypeId> {
        self.0.calendar_policy_id()
    }
    fn wants_pc_registers(&self, master: u8, pc: u32) -> bool {
        self.0.wants_pc_registers(master, pc)
    }
    fn ngp_instruction_byte(&mut self, byte: crate::ngp::InstructionByte<'_>) {
        self.0.ngp_instruction_byte(byte);
    }
    fn ngp_sound_event(&mut self, event: crate::ngp::SoundEvent) {
        self.0.ngp_sound_event(event);
    }
    fn ngp_iterations(&self) -> bool {
        self.0.ngp_iterations()
    }
    fn ngp_iteration(&mut self, event: crate::ngp::InstructionIteration<'_>) {
        self.0.ngp_iteration(event);
    }
    fn hooks(&self) -> impl crate::profile::Hooks + use<'a, X> {
        self.0.hooks()
    }
    fn pce_hooks(&self) -> impl crate::profile::Hooks + '_ {
        self.0.pce_hooks()
    }
    fn md_device_hooks(&self) -> impl crate::profile::Hooks + '_ {
        self.0.md_device_hooks()
    }
    fn md_hooks(
        &self,
        cause: impl FnOnce() -> top_bus::observe::Cause,
    ) -> impl crate::profile::Hooks + '_ {
        self.0.md_hooks(cause)
    }
    fn md_activity(&mut self) -> Option<&mut [MasterActivity; 2]> {
        self.0.md_activity()
    }
    fn sub_activity(&mut self) -> Option<&mut MasterActivity> {
        self.0.sub_activity()
    }
    fn counters(&mut self) -> Option<&mut Counters> {
        self.0.counters()
    }
    fn observer(&mut self) -> Option<&mut X::Obs> {
        self.0.observer()
    }
    fn stopping(&self) -> bool {
        self.0.stopping()
    }
    fn resumed(&self, event: &ProbeEvent) -> bool {
        self.0.resumed(event)
    }
    fn resume_set(&self) -> Option<&ResumeSet> {
        self.0.resume_set()
    }
    #[cfg(test)]
    fn path_hit(&self, path: SchedulerPath) {
        self.0.path_hit(path);
    }
    #[cfg(feature = "x32-bench")]
    const STRUCTURAL: bool = X::STRUCTURAL;
    #[cfg(feature = "x32-bench")]
    fn structural(&self, record: crate::structural::Record) {
        self.0.structural(record);
    }
    #[cfg(feature = "serial-measurement")]
    const MEASURE: bool = X::MEASURE;
    #[cfg(feature = "serial-measurement")]
    fn measurement(&mut self, value: crate::measurement::Measurement) {
        self.0.measurement(value);
    }
    #[cfg(feature = "serial-measurement")]
    fn measurement_frame(&mut self, value: crate::measurement::FrameBoundary) {
        self.0.measurement_frame(value);
    }
    #[cfg(feature = "serial-measurement")]
    fn cd_measurement(&mut self, at: Time, work: crate::measurement::CdWork) {
        self.0.cd_measurement(at, work);
    }
}

/// Observer journals must follow the machine when a pass is discarded.
pub trait Rewind {
    /// Observer checkpoint for a potentially disposable interval.
    type Mark;
    /// Capture the current journal position.
    fn mark(&mut self) -> Self::Mark;
    /// Restore the captured journal position.
    fn rewind(&mut self, to: &Self::Mark);
}

pub struct Silent;

impl Rewind for Silent {
    type Mark = ();

    fn mark(&mut self) {}
    fn rewind(&mut self, (): &()) {}
}

impl Observer for Silent {
    type Reason = core::convert::Infallible;
    const ENABLED: bool = false;

    fn event(&mut self, _: u8, _: &Event) {}
    fn apply(&mut self, _: u16, _: &Apply) {}
    fn probe(&mut self, _: &ProbeEvent, _: bool) -> Flow<Self::Reason> {
        Flow::Continue
    }
}

/// Fast execution with no observer or instruction-step budget.
/// Unobserved execution without a stop matcher or instrumentation.
pub struct Play;

const PLAY_STEPS: NonZeroU32 = NonZeroU32::MAX;

impl Exec for Play {
    fn calendar_policy_id(&self) -> Option<core::any::TypeId> {
        Some(core::any::TypeId::of::<Self>())
    }
    type Obs = Silent;
    const STEPPED: bool = false;
    fn observer(&mut self) -> Option<&mut Silent> {
        None
    }
    fn table_kind(&self) -> TableKind {
        TableKind::Fast
    }
    fn steps(&self) -> NonZeroU32 {
        PLAY_STEPS
    }
    fn stopping(&self) -> bool {
        false
    }
    fn resumed(&self, _: &ProbeEvent) -> bool {
        false
    }
}

pub struct ProfiledPlay<H = crate::profile::Callbacks>(pub H);

impl<H: crate::profile::Hooks> Exec for ProfiledPlay<H> {
    fn calendar_policy_id(&self) -> Option<core::any::TypeId> {
        // Host profiling hooks do not change the pure device queries.
        Some(core::any::TypeId::of::<ProfiledPlay<()>>())
    }
    fn hooks(&self) -> impl crate::profile::Hooks + use<H> {
        self.0
    }
    type Obs = Silent;
    const STEPPED: bool = false;
    fn observer(&mut self) -> Option<&mut Silent> {
        None
    }
    fn table_kind(&self) -> TableKind {
        TableKind::Fast
    }
    fn steps(&self) -> NonZeroU32 {
        PLAY_STEPS
    }
    fn stopping(&self) -> bool {
        false
    }
    fn resumed(&self, _: &ProbeEvent) -> bool {
        false
    }
}

/// Fast execution that lends its MD device passes to a presentation observer
/// (ADR-0005 §7.2). The scheduler makes the same decisions as in [`Play`]:
/// the observer gets the device telemetry it subscribes to, and no bus
/// record, probe or stop. It must keep a rewindable journal, as a device stop
/// repeats the pass.
pub struct Tapped<O, H = ()> {
    pub obs: O,
    pub hooks: H,
}

impl<O: Observer, H: crate::profile::Hooks> Exec for Tapped<O, H> {
    fn hooks(&self) -> impl crate::profile::Hooks + use<O, H> {
        self.hooks
    }
    fn md_device_hooks(&self) -> impl crate::profile::Hooks + '_ {
        CaptureHooks(&self.obs, ())
    }
    fn md_hooks(
        &self,
        _: impl FnOnce() -> top_bus::observe::Cause,
    ) -> impl crate::profile::Hooks + '_ {
        CaptureHooks(&self.obs, ())
    }
    type Obs = O;
    const OBSERVED: bool = false;
    const STEPPED: bool = false;
    fn observer(&mut self) -> Option<&mut O> {
        Some(&mut self.obs)
    }
    fn table_kind(&self) -> TableKind {
        TableKind::Fast
    }
    fn steps(&self) -> NonZeroU32 {
        PLAY_STEPS
    }
    fn stopping(&self) -> bool {
        false
    }
    fn resumed(&self, _: &ProbeEvent) -> bool {
        false
    }
}

/// Deterministic instrumentation for the runs made by one `Inspect`.
/// Counters accumulate across cuts and are outside the machine image.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct Counters {
    pub masters: [MasterCounters; MAX_MASTERS],
    pub buses: [BusCounters; ArbiterId::COUNT],
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct MasterCounters {
    pub steps: u64,
    pub cycles: u64,
    pub grants: u64,
    pub refusals: u64,
    pub posts: u64,
    pub offers: u64,
    pub inline_completions: u64,
    /// Own effects resolved at or after the bound in the granting or result call.
    pub lookahead: u64,
    pub scheduler_entries: u64,
    pub internal_clocks: u64,
    pub stops: [u64; 8],
}

/// How one master invocation ended, in ADR-0002 §10 precedence order.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(u8)]
pub enum StopCause {
    Target,
    Bound,
    PostedBusy,
    PostedTie,
    EffectWait,
    OpenWait,
    Dormant,
    StepLimit,
}

impl MasterCounters {
    #[must_use]
    pub const fn stops_for(&self, cause: StopCause) -> u64 {
        self.stops[cause as usize]
    }
}

impl MasterCounters {
    const EMPTY: Self = Self {
        steps: 0,
        cycles: 0,
        grants: 0,
        refusals: 0,
        posts: 0,
        offers: 0,
        inline_completions: 0,
        lookahead: 0,
        scheduler_entries: 0,
        internal_clocks: 0,
        stops: [0; 8],
    };
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct BusCounters {
    pub grants: u64,
    pub waits: u64,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) struct DebugHistory {
    pub(crate) instance: u64,
    pub(crate) epoch: u64,
    pub(crate) cut: Time,
    pub(crate) admissions: u64,
}

/// Observed execution with optional stop matching and deterministic counters.
pub struct Inspect<O: Observer> {
    pub obs: O,
    pub table: TableKind,
    pub steps: NonZeroU32,
    /// Set when the observer can request stops. Discovery and replay use
    /// an anchor, so the machine returned is always an exclusive cut.
    pub stopping: bool,
    pub resume: ResumeSet,
    pub counters: Counters,
    pub(crate) future: Vec<Hit<O::Reason>>,
    pub(crate) history: Option<DebugHistory>,
    pce_profile: Option<crate::profile::PceInspectProfile>,
}

impl<O: Observer> Inspect<O> {
    /// Attach host profiling to a PC Engine command using the same observer
    /// and scheduler specialization as an unprofiled inspection.
    pub fn with_pce_profiling<R>(
        &mut self,
        callbacks: Option<crate::profile::Callbacks>,
        run: impl FnOnce(&mut Self) -> R,
    ) -> R {
        let save = core::mem::replace(
            &mut self.pce_profile,
            callbacks.map(crate::profile::PceInspectProfile::new),
        );
        let result = run(self);
        if let Some(profile) = core::mem::replace(&mut self.pce_profile, save) {
            profile.finish();
        }
        result
    }

    /// Lend the current rules and stop history to another static observer for
    /// one run. A capture can join the existing rules without a second matcher.
    pub fn with_observer<'a, P: Observer<Reason = O::Reason>, R>(
        &'a mut self,
        adapt: impl FnOnce(&'a mut O) -> P,
        run: impl FnOnce(&mut Inspect<P>) -> R,
    ) -> R {
        let mut wrapped = Inspect {
            obs: adapt(&mut self.obs),
            table: self.table,
            steps: self.steps,
            stopping: self.stopping,
            resume: core::mem::take(&mut self.resume),
            counters: core::mem::take(&mut self.counters),
            future: core::mem::take(&mut self.future),
            history: self.history,
            pce_profile: self.pce_profile.take(),
        };
        let result = run(&mut wrapped);
        self.resume = wrapped.resume;
        self.counters = wrapped.counters;
        self.future = wrapped.future;
        self.history = wrapped.history;
        self.pce_profile = wrapped.pce_profile;
        result
    }

    #[must_use]
    pub const fn trace(obs: O, table: TableKind) -> Self {
        Self {
            obs,
            table,
            steps: NonZeroU32::MAX,
            stopping: false,
            resume: ResumeSet::new(),
            future: Vec::new(),
            history: None,
            pce_profile: None,
            counters: Counters {
                masters: [MasterCounters::EMPTY; MAX_MASTERS],
                buses: [BusCounters {
                    grants: 0,
                    waits: 0,
                }; ArbiterId::COUNT],
            },
        }
    }
}

struct CaptureHooks<'a, O, C>(&'a O, C);
trait CaptureCause: Copy {
    fn cause(self) -> top_bus::observe::Cause;
}
impl CaptureCause for () {
    fn cause(self) -> top_bus::observe::Cause {
        top_bus::observe::Cause::Device
    }
}
impl CaptureCause for top_bus::observe::Cause {
    fn cause(self) -> Self {
        self
    }
}
impl<O, C: Copy> Copy for CaptureHooks<'_, O, C> {}
impl<O, C: Copy> Clone for CaptureHooks<'_, O, C> {
    fn clone(&self) -> Self {
        *self
    }
}
impl<O: Observer, C: CaptureCause> crate::profile::Hooks for CaptureHooks<'_, O, C> {
    type Guard = ();
    const OBSERVED: bool = O::ENABLED && O::MD_EVENTS;
    const VDP_DMA_FIFO: bool = O::ENABLED && O::VDP_DMA_FIFO;
    fn wants_vdp_fifo(self) -> bool {
        Self::VDP_DMA_FIFO && self.0.wants_vdp_fifo()
    }
    fn vdp_fifo(self, event: top_bus::VdpFifoEvent) {
        self.0.md_vdp_fifo(event);
    }
    const BUS_IRQ_TELEMETRY: bool = O::ENABLED && O::BUS_IRQ_TELEMETRY;
    fn wants_bus_irq(self) -> bool {
        Self::BUS_IRQ_TELEMETRY && self.0.wants_bus_irq()
    }
    fn bus_irq(self, event: top_bus::BusIrqEvent) {
        self.0.md_bus_irq(event);
    }
    const VDP_RASTER: bool = O::ENABLED && O::VDP_RASTER;
    fn wants_vdp_raster(self) -> bool {
        Self::VDP_RASTER && self.0.wants_vdp_raster()
    }
    fn vdp_raster(self, event: top_bus::av::md_raster::MdRasterEvent) {
        self.0.md_vdp_raster(event);
    }
    const VDP_LAYERS: bool = O::ENABLED && O::VDP_LAYERS;
    fn vdp_layer(self, event: top_bus::av::md_layers::MdLayerEvent<'_>) {
        self.0.md_vdp_layer(event);
    }
    fn scope(self, _: crate::profile::Stage) {}
    fn cause(self) -> top_bus::observe::Cause {
        self.1.cause()
    }
    fn fact(self, fact: top_bus::observe::ObservationFact) {
        self.0.md_fact(fact);
    }
}

impl<O: Observer> Exec for Inspect<O> {
    fn pce_hooks(&self) -> impl crate::profile::Hooks + '_ {
        crate::profile::PceInspectHooks(self.pce_profile.as_ref())
    }
    fn md_device_hooks(&self) -> impl crate::profile::Hooks + '_ {
        CaptureHooks(&self.obs, ())
    }
    fn wants_pc_registers(&self, master: u8, pc: u32) -> bool {
        self.obs.wants_pc_registers(master, pc)
    }
    fn md_hooks(
        &self,
        cause: impl FnOnce() -> top_bus::observe::Cause,
    ) -> impl crate::profile::Hooks + '_ {
        CaptureHooks(
            &self.obs,
            if Self::OBSERVED && O::MD_EVENTS {
                cause()
            } else {
                top_bus::observe::Cause::Device
            },
        )
    }
    type Obs = O;
    const STEPPED: bool = true;
    const COUNTED: bool = true;
    fn counters(&mut self) -> Option<&mut Counters> {
        Some(&mut self.counters)
    }
    fn observer(&mut self) -> Option<&mut O> {
        Some(&mut self.obs)
    }
    fn table_kind(&self) -> TableKind {
        self.table
    }
    fn steps(&self) -> NonZeroU32 {
        self.steps
    }
    fn stopping(&self) -> bool {
        self.stopping
    }
    fn resumed(&self, event: &ProbeEvent) -> bool {
        self.resume
            .events
            .iter()
            .any(|key| key.site == StopSite::Probe(*event))
    }

    fn resume_set(&self) -> Option<&ResumeSet> {
        Some(&self.resume)
    }
}

/// Fast table and unlimited CPU steps, selected once at the armed entry.
/// Keep the observer, counters and resume set of the lent Inspect command.
pub(crate) struct FastInspect<'a, O: Observer>(pub(crate) &'a mut Inspect<O>);
impl<O: Observer> Exec for FastInspect<'_, O> {
    fn md_device_hooks(&self) -> impl crate::profile::Hooks + '_ {
        self.0.md_device_hooks()
    }
    type Obs = O;
    const STEPPED: bool = false;
    const COUNTED: bool = true;
    fn wants_pc_registers(&self, master: u8, pc: u32) -> bool {
        self.0.obs.wants_pc_registers(master, pc)
    }
    fn md_hooks(
        &self,
        cause: impl FnOnce() -> top_bus::observe::Cause,
    ) -> impl crate::profile::Hooks + '_ {
        self.0.md_hooks(cause)
    }
    fn counters(&mut self) -> Option<&mut Counters> {
        self.0.counters()
    }
    fn observer(&mut self) -> Option<&mut O> {
        Some(&mut self.0.obs)
    }
    fn table_kind(&self) -> TableKind {
        TableKind::Fast
    }
    fn steps(&self) -> NonZeroU32 {
        NonZeroU32::MAX
    }
    fn stopping(&self) -> bool {
        true
    }
    fn resumed(&self, event: &ProbeEvent) -> bool {
        self.0.resumed(event)
    }
    fn resume_set(&self) -> Option<&ResumeSet> {
        Some(&self.0.resume)
    }
}

#[derive(Clone, Default)]
pub struct ResumeSet {
    events: Vec<ResumeKey>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct ResumeKey {
    site: StopSite,
    at: Time,
    occurrence: u64,
    rule_id: u64,
}

impl ResumeSet {
    #[must_use]
    pub const fn new() -> Self {
        Self { events: Vec::new() }
    }

    /// Installs the current stop report, keeping waivers for pending
    /// occurrences at the same cut across zero-length stops.
    pub fn replace<R>(&mut self, stops: &[StopRequest<R>]) {
        self.replace_in(stops, None);
    }

    pub(crate) fn replace_in<R>(
        &mut self,
        stops: &[StopRequest<R>],
        timebase: Option<DomainTimebase>,
    ) {
        let mut pending = stops.iter().filter(|stop| stop.pending).peekable();
        if let Some(first) = pending.peek() {
            self.events.retain(|key| {
                key.at == first.at
                    || timebase.is_some_and(|t| {
                        t.is_live(key.at) && t.is_live(first.at) && t.cmp(key.at, first.at).is_eq()
                    })
            });
        }
        // A zero-length stop can add a rule at the same occurrence. Keys
        // installed by the earlier report still belong to that occurrence.
        for stop in pending {
            let key = ResumeKey {
                site: stop.site,
                at: stop.at,
                occurrence: stop.occurrence,
                rule_id: stop.rule_id,
            };
            if !self.events.contains(&key) {
                self.events.push(key);
            }
        }
    }

    pub fn clear(&mut self) {
        self.events.clear();
    }

    fn includes(&self, site: StopSite, at: Time, occurrence: u64) -> bool {
        self.events
            .iter()
            .any(|key| key.site == site && key.at == at && key.occurrence == occurrence)
    }

    fn rules(&self, site: StopSite, at: Time, occurrence: u64) -> Vec<u64> {
        self.events
            .iter()
            .filter(|key| key.site == site && key.at == at && key.occurrence == occurrence)
            .map(|key| key.rule_id)
            .collect()
    }

    pub(crate) fn filter<R>(
        &self,
        matches: &mut Vec<RuleMatch<R>>,
        site: StopSite,
        at: Time,
        occurrence: u64,
    ) {
        matches.retain(|rule| {
            !self.events.contains(&ResumeKey {
                site,
                at,
                occurrence,
                rule_id: rule.rule_id,
            })
        });
    }

    pub(crate) fn remove_rule(&mut self, rule_id: u64) {
        self.events.retain(|key| key.rule_id != rule_id);
    }
}

#[derive(Debug, PartialEq, Eq)]
pub struct RuleMatch<R> {
    pub rule_id: u64,
    pub reason: R,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StopSite {
    Observed {
        kind: u16,
    },
    Probe(ProbeEvent),
    BusGrant(Reservation),
    Application {
        resource: top_bus::ResourceId,
        event: Apply,
    },
    LineStart {
        raster: u16,
    },
    HandlerEntry {
        master: u8,
        pc: u32,
        accepted_at: Option<Time>,
    },
    FieldEnd,
}

/// Activity already visible at the strict successor of a CPU probe edge.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct MasterActivity {
    pub access: Option<IssuedAccess>,
    pub address_registers: Vec<RegisterChange>,
    pub exception_vector: Option<u8>,
    pub interrupt_accepted: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct IssuedAccess {
    pub address: u32,
    pub kind: top_bus::CycleKind,
    pub pending: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AddressRegister {
    Main(u8),
    UserSp,
    SupervisorSp,
    SoundSp,
    Bc,
    De,
    Hl,
    Ix,
    Iy,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RegisterChange {
    pub register: AddressRegister,
    pub before: u32,
    pub after: u32,
}

#[derive(Debug, PartialEq, Eq)]
pub struct StopRequest<R> {
    pub site: StopSite,
    pub source: top_bus::SourceId,
    pub at: Time,
    pub occurrence: u64,
    pub rule_id: u64,
    pub reason: R,
    pub pending: bool,
    pub activity: Option<MasterActivity>,
}

impl<O: Observer> Inspect<O> {
    /// Forget resume keys and deferred matches for a removed or replaced rule.
    pub fn invalidate_rule<R>(&mut self, rule_id: u64)
    where
        O: Observer<Reason = Vec<RuleMatch<R>>>,
    {
        self.resume.remove_rule(rule_id);
        for hit in &mut self.future {
            hit.reason.retain(|matched| matched.rule_id != rule_id);
        }
        self.future.retain(|hit| !hit.reason.is_empty());
    }

    /// Discard outstanding debug history after replacing rules or changing
    /// the accepted event history outside this execution policy.
    pub fn invalidate_history(&mut self) {
        self.resume = ResumeSet::new();
        self.future.clear();
        self.history = None;
    }
}

/// The first storage access exposing an incomplete resource declaration.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct AuditError {
    pub at: Time,
    pub storage: Storage,
    pub master: u8,
    pub missing: AuditDeclaration,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum AuditDeclaration {
    Toucher,
    Influencer(u8),
    Witness(Resource),
    ForeignAccess,
    OpenStorage,
    InvalidReservation,
    Drive,
    DecodeInput,
    Deadline,
    StartFrontier { pass: u64, floor: u64 },
    ChangeFloor { input: u8, pass: u64, floor: u64 },
    SemanticDeadline { pass: u64, floor: u64 },
}

/// Storage-level application streams start at 0x100 in Audit mode.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(u16)]
pub enum Storage {
    Cartridge = 0x100,
    TmssRom,
    WorkRam,
    SoundRam,
    Bank,
    BusControl,
    BoardLatches,
    VdpPort,
    Residue,
    X32Cartridge,
    X32CartridgeSave,
    X32AdapterControl,
    X32Comm,
    X32Dreq,
    X32AdapterLines,
    X32Sdram,
    X32VdpRegisters,
    X32Cram,
    X32DrawPage,
    X32DisplayPage,
    X32Pwm,
    X32Sh2Io,
    X32OpenBus,
    X32BootRom,
    CdPrgRam,
    CdRegisters,
    CdWordRam,
    CdWaveRam,
}

impl Storage {
    pub(crate) const fn resource(self) -> Resource {
        match self {
            Self::Cartridge | Self::TmssRom | Self::WorkRam | Self::Residue => Resource::Main,
            Self::SoundRam => Resource::Sound,
            Self::VdpPort => Resource::Vdp,
            Self::Bank | Self::BusControl | Self::BoardLatches => Resource::Board,
            Self::CdWaveRam => Resource::CdSubBus,
            Self::CdWordRam => Resource::CdWordRam,
            Self::CdPrgRam => Resource::CdPrgRam,
            Self::X32Cartridge => Resource::Cartridge,
            Self::X32CartridgeSave => Resource::CartridgeSave,
            Self::CdRegisters | Self::X32AdapterControl => Resource::AdapterControl,
            Self::X32Comm => Resource::Comm,
            Self::X32Dreq => Resource::Dreq,
            Self::X32AdapterLines => Resource::AdapterLines,
            Self::X32Sdram => Resource::Sdram,
            Self::X32VdpRegisters => Resource::X32VdpRegisters,
            Self::X32Cram => Resource::X32Cram,
            Self::X32DrawPage => Resource::X32DrawPage,
            Self::X32DisplayPage => Resource::X32DisplayPage,
            Self::X32Pwm => Resource::Pwm,
            Self::X32Sh2Io | Self::X32BootRom | Self::X32OpenBus => Resource::PairBus,
        }
    }
}

/// A fallible composition's reason for stopping before an exclusive edge.
#[derive(Debug, Eq, PartialEq)]
pub enum RunFault {
    UnknownHardware(&'static str),
    Media(crate::MediaFault),
}
impl RunFault {
    pub(crate) fn outcome<R>(self, cut: Time) -> RunOutcome<R> {
        match self {
            Self::UnknownHardware(evidence) => RunOutcome::UnknownHardware { cut, evidence },
            Self::Media(fault) => RunOutcome::MediaFault { cut, fault },
        }
    }
}

#[derive(Debug, PartialEq, Eq)]
pub enum RunOutcome<R> {
    Reached(Time),
    Stopped {
        cut: Time,
        stops: Vec<StopRequest<R>>,
    },
    DeviceStopped {
        cut: Time,
        errors: Vec<(top_bus::SourceId, top_bus::DeviceError)>,
        stops: Vec<StopRequest<R>>,
    },
    UnknownHardware {
        cut: Time,
        evidence: &'static str,
    },
    MediaFault {
        cut: Time,
        fault: crate::MediaFault,
    },
    InvalidTarget,
    InvalidPolicy,
    AuditError(AuditError),
    StateError(StateError),
}

/// Why the host-event queue refused an event (ADR-0003 §10). A refused
/// event changes nothing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SubmitError {
    /// The event is stamped before the cut the machine stands at.
    Past,
    /// Every place is taken. A run to a target after the earliest pending
    /// event makes room.
    Full,
    /// The time is not an instant of this machine: another domain's, or
    /// the terminal edge, which no run reaches.
    Invalid,
}

/// The stop reason returned by an execution policy's observer.
pub type Reason<X> = <<X as Exec>::Obs as Observer>::Reason;

/// A matched stop candidate with an exclusive scheduler cut.
pub struct Hit<R> {
    /// Site that produced the match.
    pub site: StopSite,
    /// Master or device that produced the match.
    pub source: top_bus::SourceId,
    /// Observed instant.
    pub at: Time,
    /// Exclusive cut requested by the match.
    pub cut: Time,
    /// Ordinal among otherwise identical sites at the observed instant.
    pub occurrence: u64,
    /// Observer's match payload.
    pub reason: R,
    /// Whether the matching occurrence can still be resumed at the cut.
    pub pending: bool,
}

/// A commit may announce a boundary beyond the command's horizon. Keep
/// both kinds per master: Z80 interrupt entry can announce them together.
pub(crate) type Boundaries = [Option<Boundary>; MAX_MASTERS * 2];

#[derive(Clone, Copy)]
pub(crate) struct Boundary {
    pub(crate) at: Time,
    master: u8,
    occurrence: u64,
    handler: Option<(u32, Option<Time>)>,
}

impl Boundary {
    pub(crate) fn new(
        master: u8,
        edge: u64,
        handler_pc: Option<u32>,
        accepted_at: Option<Time>,
    ) -> Self {
        Self::with_time(master, Time::md(edge), handler_pc, accepted_at)
    }

    pub(crate) fn with_time(
        master: u8,
        at: Time,
        handler_pc: Option<u32>,
        accepted_at: Option<Time>,
    ) -> Self {
        Self {
            master,
            at,
            occurrence: 0,
            handler: handler_pc.map(|pc| (pc, accepted_at)),
        }
    }

    pub(crate) fn handler_fact(self) -> Option<top_bus::observe::ObservationFact> {
        let (pc, accepted_at) = self.handler?;
        Some(top_bus::observe::ObservationFact::handler(
            top_bus::observe::cpu_source(self.master)?,
            self.at,
            pc,
            accepted_at,
        ))
    }

    pub(crate) fn event(self) -> ProbeEvent {
        let master = self.master;
        let at = self.at.edge;
        match self.handler {
            Some((pc, _)) => ProbeEvent::HandlerEntry { master, pc, at },
            None => ProbeEvent::InsnEnd { master, at },
        }
    }

    pub(crate) fn hit<R>(self, reason: R) -> Hit<R> {
        let site = if let Some((pc, accepted_at)) = self.handler {
            StopSite::HandlerEntry {
                master: self.master,
                pc,
                accepted_at,
            }
        } else {
            StopSite::Probe(self.event())
        };
        Hit {
            site,
            source: top_bus::SourceId::Master(self.master),
            at: self.at,
            cut: self.at,
            occurrence: self.occurrence,
            reason,
            pending: self.handler.is_some(),
        }
    }
}

/// Read-only view of a boundary announced by an earlier commit.
#[derive(Clone, Copy)]
pub struct Receipt(Boundary);

impl Receipt {
    /// Announced instant in the pass's reference domain.
    #[must_use]
    pub const fn at(self) -> Time {
        self.0.at
    }

    /// Occurrence ordinal for the boundary.
    #[must_use]
    pub const fn occurrence(self) -> u64 {
        self.0.occurrence
    }

    /// Announced probe.
    #[must_use]
    pub fn event(self) -> ProbeEvent {
        self.0.event()
    }

    /// Interrupt acceptance instant, if known for this handler entry.
    #[must_use]
    pub fn accepted_at(self) -> Option<Time> {
        self.0.handler.and_then(|(_, accepted_at)| accepted_at)
    }
}

/// Proposed receipt and interrupt context from a finished pass.
pub struct ReceiptUpdate {
    domain: DomainId,
    boundaries: Boundaries,
    irq_at: [Option<Time>; MAX_MASTERS],
}

/// Accepted boundary history for a composition with a single reference domain.
/// Keep it with the current machine history and clear it on history replacement.
#[derive(Default)]
pub struct Receipts {
    domain: Option<DomainId>,
    boundaries: Boundaries,
    irq_at: [Option<Time>; MAX_MASTERS],
}

impl Receipts {
    /// Create empty receipt history.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            domain: None,
            boundaries: [None; MAX_MASTERS * 2],
            irq_at: [None; MAX_MASTERS],
        }
    }

    /// View the retained forward announcements.
    pub fn announcements(&self) -> impl Iterator<Item = Receipt> + '_ {
        self.boundaries.iter().flatten().copied().map(Receipt)
    }

    /// Accept an update from the pass whose machine prefix was retained.
    /// The cut must be in the update's reference domain. Returns whether the
    /// update was accepted. Boundaries at or before the cut have been consumed.
    pub fn accept(&mut self, update: &ReceiptUpdate, cut: Time) -> bool {
        if update.domain != cut.domain {
            return false;
        }
        if self.domain != Some(cut.domain) {
            self.boundaries = [None; MAX_MASTERS * 2];
        }
        retain_boundaries(&mut self.boundaries, &update.boundaries, cut.edge);
        self.domain = Some(cut.domain);
        self.irq_at = update.irq_at;
        true
    }

    /// Match announcements through the inclusive target against current rules.
    /// Any observer or counter changes made while matching are rolled back.
    pub fn match_through<O, R>(
        &self,
        policy: &mut Inspect<O>,
        target: Time,
    ) -> Vec<Hit<Vec<RuleMatch<R>>>>
    where
        O: Observer<Reason = Vec<RuleMatch<R>>> + Rewind,
    {
        if self.domain != Some(target.domain)
            || !O::ENABLED
            || !self
                .announcements()
                .any(|receipt| receipt.at().edge <= target.edge)
        {
            return Vec::new();
        }
        let entry = RunMark::take(policy);
        match_announced(policy, &self.boundaries, target.edge, &entry)
    }
}

/// A device fault that ends execution at an exclusive edge.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DeviceStop {
    /// Reference time the retained prefix must not reach past.
    pub at: Time,
    /// Device or master that reported the fault.
    pub source: top_bus::SourceId,
    /// Reported reason.
    pub error: top_bus::DeviceError,
}

/// Observations produced by a finished execution pass.
pub struct PassReport<R> {
    /// Exclusive stop bound at completion.
    pub stop_at: u64,
    /// Furthest recorded execution edge.
    pub through: Option<u64>,
    /// Whether the checked frontier was at the target.
    pub frontier_at_target: bool,
    /// Stop candidates gathered during the pass.
    pub hits: Vec<Hit<R>>,
    /// First audit failure, if any.
    pub audit_error: Option<AuditError>,
    /// Device fault, if any.
    pub device_stop: Option<DeviceStop>,
    /// Proposed receipt update to accept with the retained machine prefix.
    pub receipts: ReceiptUpdate,
}

/// Resumed exact matching, installed only by `with_exact_matches`. The
/// `Rewind` bound cannot live on every `Exec` observer, so the triple
/// (match privately, rewind, publish resumed) is carried as a cold
/// function pointer while the hot path calls `Observer::probe` directly.
type ExactProbe<O, R> = fn(&mut O, &ProbeEvent) -> Flow<R>;

#[cold]
#[inline(never)]
fn exact_resumed_probe<O>(obs: &mut O, event: &ProbeEvent) -> Flow<O::Reason>
where
    O: Observer + Rewind,
{
    // Some observers skip matching on a resumed notification. Match
    // against all current rules privately, then publish the resumed
    // probe once and let the collector remove the waived rule IDs.
    let mark = obs.mark();
    let matched = obs.probe(event, false);
    obs.rewind(&mark);
    obs.probe(event, true);
    matched
}

#[cold]
#[inline(never)]
fn run_exact_probe<O: Observer>(
    probe: ExactProbe<O, O::Reason>,
    obs: &mut O,
    event: &ProbeEvent,
) -> Flow<O::Reason> {
    probe(obs, event)
}

/// An observer without a stop matcher never enters the armed collector.
type Filter<R> = fn(&mut R, StopSite, Time, u64, &ResumeSet) -> bool;

/// Run-local scheduling bounds, observation and stop collection for a board
/// implementing [Composition]. Built-in policies use compile-time guards
/// to elide disabled instrumentation.
pub struct Execution<'a, X: Exec> {
    pub(crate) domain: DomainId,
    pub(crate) exec: &'a mut X,
    pub(crate) target: u64,
    pub(crate) table: &'static ResourceTable,
    pub(crate) pass: Pass,
    pub(crate) stop_at: u64,
    pub(crate) requests: Vec<Hit<Reason<X>>>,
    pub(crate) boundaries: Boundaries,
    pub(crate) audit_error: Option<AuditError>,
    pub(crate) device_stop: Option<DeviceStop>,
    pub(crate) frontier_at_target: bool,
    pub(crate) through: Option<u64>,
    pub(crate) last_commit: [u64; MAX_MASTERS],
    filter: Option<Filter<Reason<X>>>,
    exact_probe: Option<ExactProbe<X::Obs, Reason<X>>>,
    // Each kind's ordinal is local to the master and exact edge. Different
    // kinds already have distinct event identities.
    ordinals: [[(u64, u64); 7]; MAX_MASTERS],
    pub(crate) from: u64,
    // Run-local MD diagnostic samples. Only the bus/IRQ observer reads them.
    pub(crate) md_irq_sources: u8,
    pub(crate) md_wants_bus_irq: bool,
    pub(crate) irq_at: [Option<Time>; MAX_MASTERS],
    cd: Option<alloc::boxed::Box<CdObservations>>,
}

/// Selects how an interval announces boundaries and handles stops.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pass {
    /// Ordinary execution.
    Run,
    /// Collect hits and lower the scheduler target to the first cut.
    Armed,
    /// Discover hits and retain forward boundary announcements.
    Scan,
    /// Check additional hits at the retained cut.
    Ties,
    /// Retain forward announcements without lowering the scheduler target.
    Retain,
    /// Old stop policy for internal tests.
    #[cfg(test)]
    #[doc(hidden)]
    Legacy,
}

impl<'a, X: Exec> Execution<'a, X> {
    pub(crate) fn new(exec: &'a mut X, target: u64, table: &'static ResourceTable) -> Self {
        Self::new_reference(exec, Time::md(target), table)
    }

    /// Start an ordinary pass in the target's reference domain.
    #[inline]
    #[must_use]
    pub fn new_reference(exec: &'a mut X, target: Time, table: &'static ResourceTable) -> Self {
        Self {
            domain: target.domain,
            exec,
            target: target.edge,
            table,
            pass: Pass::Run,
            stop_at: target.edge,
            requests: Vec::new(),
            boundaries: [None; MAX_MASTERS * 2],
            audit_error: None,
            device_stop: None,
            frontier_at_target: false,
            through: None,
            filter: None,
            exact_probe: None,
            last_commit: [u64::MAX; MAX_MASTERS],
            ordinals: [[(u64::MAX, 0); 7]; MAX_MASTERS],
            from: 0,
            md_irq_sources: 0,
            md_wants_bus_irq: false,
            irq_at: [None; MAX_MASTERS],
            cd: None,
        }
    }

    pub(crate) fn install_cd(&mut self, timebase: DomainTimebase, reverse: bool) {
        self.cd = Some(alloc::boxed::Box::new(CdObservations::new(
            timebase,
            self.exec.table_kind(),
            reverse,
        )));
    }

    pub(crate) fn ensure_cd(&mut self, timebase: DomainTimebase, reverse: bool) {
        if self.cd.is_none() {
            self.install_cd(timebase, reverse);
        }
    }

    pub(crate) fn seed_cd(&mut self, history: &CdHistory, from: Option<Time>) {
        let cd = self.cd.as_mut().expect("combined observation bank");
        cd.history = *history;
        cd.from = from;
    }

    fn seed_cd_for<C: Composition>(&mut self, machine: &C::Machine, history: &CdHistory) {
        if X::STEPPED
            && let Some((timebase, reverse)) = C::cd_observation_clock(machine)
        {
            self.install_cd(timebase, reverse);
            self.seed_cd(history, None);
        }
    }

    pub(crate) const fn cd_events(&mut self) -> CdEvents<'_, 'a, X> {
        CdEvents(self)
    }

    pub(crate) fn combined_boundary_horizon(&self) -> Option<u64> {
        if X::STEPPED && self.cd.is_some() {
            Some(self.stop_at.saturating_sub(1))
        } else {
            None
        }
    }

    pub(crate) fn retain_sh_boundary(&mut self, master: u8, at: u64) {
        if self.pass == Pass::Run && self.combined_boundary_horizon().is_some_and(|h| at > h) {
            self.boundaries[usize::from(master) * 2] = Some(Boundary::new(master, at, None, None));
        }
    }

    pub(crate) fn cd_wants_pc_registers(&self, slot: u8, pc: u32) -> bool {
        X::OBSERVED
            && self.cd.is_some()
            && self
                .exec
                .wants_pc_registers(LocalMaster::Mc(slot).combined().id(), pc)
    }

    pub(crate) fn cd_boundary_horizon(&self, at: u64) -> u64 {
        if X::STEPPED && self.cd.is_some() {
            at
        } else {
            u64::MAX
        }
    }

    /// Qualify a local edge with the pass's reference domain.
    #[inline]
    #[must_use]
    pub const fn time(&self, edge: u64) -> Time {
        Time {
            domain: self.domain,
            edge,
        }
    }

    /// Current exclusive scheduler target, including any active window.
    #[inline]
    #[must_use]
    pub const fn target(&self) -> u64 {
        self.target
    }

    /// Current exclusive stop bound.
    #[inline]
    #[must_use]
    pub const fn stop_at(&self) -> u64 {
        self.stop_at
    }

    /// Current observation pass.
    #[inline]
    #[must_use]
    pub const fn pass(&self) -> Pass {
        self.pass
    }

    /// Resource table selected for this pass.
    #[inline]
    #[must_use]
    pub const fn table(&self) -> &'static ResourceTable {
        self.table
    }

    /// Borrow the policy for board-specific observation.
    #[inline]
    #[must_use]
    pub fn policy(&self) -> &X {
        self.exec
    }

    /// Mutably borrow the policy for board-specific observation.
    #[inline]
    pub fn policy_mut(&mut self) -> &mut X {
        self.exec
    }

    /// Configure stop collection for an interval using the current rule set.
    /// Call before running any board work. Accepted receipts from the same
    /// reference domain supply the interrupt acceptance context.
    #[must_use]
    pub fn with_rule_matches<R>(mut self, from: u64, pass: Pass, receipts: &Receipts) -> Self
    where
        X::Obs: Observer<Reason = Vec<RuleMatch<R>>> + Rewind,
    {
        self.from = from;
        self.pass = pass;
        if receipts.domain == Some(self.domain) {
            self.irq_at = receipts.irq_at;
        }
        self.with_exact_matches();
        self
    }

    /// Finish the interval and return the collected report and receipt update.
    #[must_use]
    pub fn finish(self) -> PassReport<Reason<X>> {
        PassReport {
            stop_at: self.stop_at,
            through: self.through,
            frontier_at_target: self.frontier_at_target,
            hits: self.requests,
            audit_error: self.audit_error,
            device_stop: self.device_stop,
            receipts: ReceiptUpdate {
                domain: self.domain,
                boundaries: self.boundaries,
                irq_at: self.irq_at,
            },
        }
    }

    #[cfg(test)]
    pub(crate) fn for_test(exec: &'a mut X, target: u64, table: &'static ResourceTable) -> Self {
        Self::new(exec, target, table)
    }

    pub(crate) fn with_matches<R>(&mut self)
    where
        X::Obs: Observer<Reason = Vec<RuleMatch<R>>>,
    {
        self.filter = Some(|matches, site, at, occurrence, resume| {
            resume.filter(matches, site, at, occurrence);
            !matches.is_empty()
        });
    }

    pub(crate) fn with_exact_matches<R>(&mut self)
    where
        X::Obs: Observer<Reason = Vec<RuleMatch<R>>> + Rewind,
    {
        self.with_matches();
        self.exact_probe = Some(exact_resumed_probe);
    }
}

#[cfg(feature = "x32-bench")]
pub(crate) struct QueryHook<'a, 'b, X: Exec> {
    exec: &'a Execution<'b, X>,
    instance: u8,
}
#[cfg(feature = "x32-bench")]
impl<X: Exec> Copy for QueryHook<'_, '_, X> {}
#[cfg(feature = "x32-bench")]
impl<X: Exec> Clone for QueryHook<'_, '_, X> {
    fn clone(&self) -> Self {
        *self
    }
}
#[cfg(feature = "x32-bench")]
impl<X: Exec> top_bus::diagnostic::Queries for QueryHook<'_, '_, X> {
    fn answer(self, name: &'static str, answer: [u64; 4]) {
        #[cfg(feature = "x32-bench")]
        if X::STRUCTURAL {
            self.exec
                .structural(crate::structural::Record::InstanceQuery(
                    name,
                    self.instance,
                    answer,
                ));
        }
        let _ = (self.exec, self.instance, name, answer);
    }
}

impl<X: Exec> Execution<'_, X> {
    #[cfg(feature = "x32-bench")]
    pub(crate) fn query_hook(&self, instance: u8) -> QueryHook<'_, '_, X> {
        QueryHook {
            exec: self,
            instance,
        }
    }
    #[cfg(test)]
    pub(crate) fn path_hit(&self, path: SchedulerPath) {
        self.exec.path_hit(path);
    }

    pub(crate) fn md_window(&mut self, from: u64, limit: u64, run: impl FnOnce(&mut Self, u64)) {
        let target = self.target;
        self.target = limit.min(target);
        run(self, from);
        #[cfg(test)]
        if self.pass == Pass::Legacy && self.device_stop.is_none() {
            self.target = target.min(self.stop_at.saturating_add(1));
            return;
        }
        self.target = if let Some(stop) = self.device_stop {
            stop.at.edge
        } else {
            target
        };
    }

    /// Lower the stop bound, leaving the scheduler target unchanged.
    #[inline]
    pub fn limit_stop(&mut self, edge: u64) {
        self.stop_at = self.stop_at.min(edge);
    }

    /// Run with a temporarily reduced scheduler target. On return, restore
    /// the enclosing target while preserving stricter recorded fault bounds.
    ///
    /// # Panics
    /// Propagates a panic from `run`. The enclosing target is restored only
    /// on normal return.
    #[inline]
    pub fn with_window<T>(&mut self, limit: u64, run: impl FnOnce(&mut Self) -> T) -> T {
        let target = self.target;
        self.target = limit.min(target);
        let result = run(self);
        self.target = self
            .device_stop
            .map_or(target, |stop| stop.at.edge.min(target));
        result
    }

    /// Record the furthest edge executed, independently of pass kind.
    #[inline]
    pub fn note_executed(&mut self, edge: u64) {
        self.through = self.through.max(Some(edge));
    }

    /// Record the latest edge at which a master committed an effect.
    ///
    /// # Panics
    /// Panics if `master` is outside [`MAX_MASTERS`].
    #[inline]
    pub fn note_commit(&mut self, master: u8, edge: u64) {
        self.last_commit[usize::from(master)] = edge;
    }

    /// Record speculative execution through this edge in an observed armed pass.
    #[inline]
    pub fn verify_cut(&mut self, edge: u64) {
        if X::OBSERVED && self.pass == Pass::Armed {
            self.through = self.through.max(Some(edge));
        }
    }

    /// Record whether an observed discovery or retention pass reached its target.
    #[inline]
    pub fn check_frontier(&mut self, edge: u64) {
        if X::OBSERVED && matches!(self.pass, Pass::Armed | Pass::Scan | Pass::Retain) {
            self.frontier_at_target = edge == self.target;
        }
    }

    /// Whether the pass checks for equal-cut hits.
    #[inline]
    #[must_use]
    pub fn checking_ties(&self) -> bool {
        X::OBSERVED && matches!(self.pass, Pass::Ties | Pass::Scan)
    }

    pub(crate) fn serial_cart_stream(&self) -> bool {
        X::OBSERVED && self.table.x32_cart_trace
    }

    /// Record a device fault from `source` and lower the stop bound to its edge.
    #[inline]
    pub fn stop_device(&mut self, at: u64, source: top_bus::SourceId, error: top_bus::DeviceError) {
        self.stop_at = self.stop_at.min(at);
        self.device_stop = Some(DeviceStop {
            at: self.time(at),
            source,
            error,
        });
    }

    #[cfg(feature = "x32-bench")]
    pub(crate) fn structural(&self, record: crate::structural::Record) {
        if X::STRUCTURAL && self.pass == Pass::Run {
            self.exec.structural(record);
        }
    }

    /// Use the collapsed table for an inspected pass or a serial oracle.
    #[inline]
    #[must_use]
    pub fn exact(&self) -> bool {
        X::STEPPED && self.table.global
    }

    /// Whether the policy can request stops.
    #[inline]
    #[must_use]
    pub fn stopping(&self) -> bool {
        X::OBSERVED && self.exec.stopping()
    }

    /// Maximum CPU steps per invocation for this policy.
    #[inline]
    #[must_use]
    pub fn steps(&self) -> u32 {
        if X::STEPPED {
            self.exec.steps().get()
        } else {
            u32::MAX
        }
    }

    #[cfg(feature = "serial-measurement")]
    pub(crate) fn measure(&mut self, edge: u64, mark: crate::measurement::Mark) {
        // Only ordinary runs publish: a debugger pass can be discarded.
        if X::MEASURE && self.pass == Pass::Run {
            self.exec
                .measurement(crate::measurement::Measurement { edge, mark });
        }
    }

    /// Update the instrumentation counters if enabled by the policy.
    #[inline]
    pub fn count(&mut self, update: impl FnOnce(&mut Counters)) {
        if X::COUNTED
            && let Some(counters) = self.exec.counters()
        {
            update(counters);
        }
    }

    /// Whether this stepped pass audits resource declarations.
    #[inline]
    #[must_use]
    pub fn audit(&self) -> bool {
        X::STEPPED && self.table.audit
    }

    /// Record the first missing dependency declaration during an audit.
    #[inline]
    pub fn audit_access(
        &mut self,
        storage: Storage,
        master: u8,
        edge: u64,
        missing: AuditDeclaration,
    ) {
        if self.audit() && self.audit_error.is_none() {
            self.audit_error = Some(AuditError {
                at: self.time(edge),
                storage,
                master,
                missing,
            });
        }
    }

    pub(crate) fn storage(
        &mut self,
        storage: Storage,
        req: &CycleReq,
        class: Class,
        edge: u64,
        peers: u8,
        (sampled, status): (u32, CycleStatus),
    ) {
        let at = self.time(edge);
        if self.audit_error.is_none() {
            let missing = if self.table.touchers(storage.resource()) & (1 << req.master) == 0 {
                Some(AuditDeclaration::Toucher)
            } else {
                let missing = peers & !(self.table.influencers(req.master) | (1 << req.master));
                (missing != 0).then(|| {
                    AuditDeclaration::Influencer(missing.trailing_zeros().to_le_bytes()[0])
                })
            };
            self.audit_error = missing.map(|missing| AuditError {
                at,
                storage,
                master: req.master,
                missing,
            });
        }
        self.apply(
            storage as u16,
            &Apply {
                source: top_bus::SourceId::Master(req.master),
                class,
                at,
                order: req.master,
                addr: req.addr,
                written: req.data,
                sampled,
                status,
            },
        );
    }

    /// Deliver a master event to the enabled observer.
    #[inline]
    pub fn event(&mut self, master: u8, event: &Event) {
        if X::OBSERVED
            && let Some(obs) = self.exec.observer()
        {
            obs.event(master, event);
        }
    }

    pub(crate) fn tdo_system(
        &mut self,
        stamp: top_bus::tdo_observe::TdoRasterStamp,
        event: top_bus::tdo_observe::TdoSystemEvent,
    ) {
        if !(X::OBSERVED && X::Obs::TDO_SYSTEM) {
            return;
        }
        if let Some(obs) = self.exec.observer() {
            obs.tdo_system(stamp, event);
        }
    }

    /// Whether the observer consumes Neo Geo bus and interrupt telemetry. A call site
    /// reads and builds a fact only when this is true, so an observer that does not
    /// subscribe costs nothing and can never see a difference.
    pub(crate) fn wants_neo_bus(&mut self) -> bool {
        X::OBSERVED
            && X::Obs::NEO_BUS_TELEMETRY
            && self.exec.observer().is_some_and(|obs| obs.wants_neo_bus())
    }

    pub(crate) fn neo_bus(&mut self, event: top_bus::NeoBusEvent) {
        if X::OBSERVED
            && X::Obs::NEO_BUS_TELEMETRY
            && let Some(obs) = self.exec.observer()
        {
            obs.neo_bus(event);
        }
    }

    /// Deliver a resource application to the enabled observer.
    #[inline]
    pub fn apply(&mut self, resource: u16, event: &Apply) {
        if X::OBSERVED
            && let Some(obs) = self.exec.observer()
        {
            obs.apply(resource, event);
        }
    }

    pub(crate) fn pcfx_application(&mut self, resource: u16, event: &Apply) {
        self.apply(resource, event);
        if !X::OBSERVED || self.filter.is_none() {
            return;
        }
        let Some(observer) = self.exec.observer() else {
            return;
        };
        let Flow::Stop(reason) = observer.pcfx_application(resource, event) else {
            return;
        };
        self.collect_hit(
            Hit {
                site: StopSite::Application {
                    resource,
                    event: *event,
                },
                source: event.source,
                at: event.at,
                cut: self.time(event.at.edge + 1),
                occurrence: 0,
                reason,
                pending: false,
            },
            false,
        );
    }

    /// Deliver a resource reservation to the enabled observer.
    #[inline]
    pub fn reserve(&mut self, resource: u16, reservation: &Reservation) {
        if X::OBSERVED
            && let Some(obs) = self.exec.observer()
        {
            obs.reserve(resource, reservation);
        }
    }

    /// Deliver an execution probe and collect any stop matches.
    ///
    /// # Panics
    /// Panics during match collection if the probe master is outside [`MAX_MASTERS`].
    #[inline]
    pub fn probe(&mut self, event: &ProbeEvent) {
        self.probe_committed(event, None);
    }

    /// Deliver a probe announced by an earlier commit. The commit edge can
    /// move the requested cut and make the boundary eligible for retention.
    ///
    /// # Panics
    /// Panics during match collection if the probe master is outside [`MAX_MASTERS`].
    #[allow(clippy::inline_always)] // Specialize the miss path at each CPU probe site.
    #[inline(always)]
    pub fn probe_committed(&mut self, event: &ProbeEvent, commit: Option<u64>) {
        if X::OBSERVED {
            self.probe_using::<false>(event, commit, |obs, resumed, exact, _| {
                if resumed && let Some(probe) = exact {
                    run_exact_probe(probe, obs, event)
                } else {
                    obs.probe(event, resumed)
                }
            });
        }
    }

    /// Deliver a board-specific probe using the kernel's occurrence, resume
    /// and cut bookkeeping. The callback receives the resume flag and waived
    /// rule IDs, and is responsible for matching any still-active rules.
    ///
    /// # Panics
    /// Panics during match collection if the probe master is outside [`MAX_MASTERS`].
    #[inline]
    pub fn probe_contextual(
        &mut self,
        event: &ProbeEvent,
        commit: Option<u64>,
        probe: impl FnOnce(&mut X::Obs, bool, &[u64]) -> Flow<Reason<X>>,
    ) {
        self.probe_using::<true>(event, commit, |obs, resumed, _, waived| {
            probe(obs, resumed, waived)
        });
    }

    /// Submit a board-generated hit to a pass with rule matching enabled.
    /// Ignores invalid masters, foreign domains and cuts before the observation.
    /// Only hits at their own cut can remain pending and receive resume waivers.
    pub fn insert_hit<R>(&mut self, mut hit: Hit<Vec<RuleMatch<R>>>)
    where
        X::Obs: Observer<Reason = Vec<RuleMatch<R>>>,
    {
        if self.filter.is_none()
            || hit.reason.is_empty()
            || hit.at.domain != self.domain
            || hit.cut.domain != self.domain
            || hit.cut.edge < hit.at.edge
            || matches!(hit.source, top_bus::SourceId::Master(id) if usize::from(id) >= MAX_MASTERS)
        {
            return;
        }
        hit.pending &= hit.cut == hit.at;
        let resumed = hit.pending
            && self
                .exec
                .resume_set()
                .is_some_and(|set| set.includes(hit.site, hit.at, hit.occurrence));
        self.collect_hit(hit, resumed);
    }

    pub(crate) fn a5200_timing(
        &mut self,
        position: top_bus::a5200::Position,
        odd: bool,
        edge: u64,
        reset: bool,
    ) {
        if X::OBSERVED && self.filter.is_some() {
            let at = self.time(edge);
            let clock = u16::from(position.cycle) * 2 + u16::from(odd);
            if let Some(obs) = self.exec.observer()
                && let Flow::Stop(reason) = obs.a5200_timing(position, clock, at)
            {
                let site = if clock == 0 {
                    StopSite::LineStart {
                        raster: position.scanline,
                    }
                } else {
                    StopSite::Observed { kind: clock }
                };
                self.collect_hit(
                    Hit {
                        site,
                        at,
                        source: top_bus::SourceId::Device(0),
                        cut: Time {
                            edge: edge + u64::from(reset),
                            ..at
                        },
                        occurrence: 0,
                        pending: !reset,
                        reason,
                    },
                    false,
                );
            }
        }
    }

    pub(crate) fn a5200_probe<P: Fn(u16) -> u8>(
        &mut self,
        event: &ProbeEvent,
        context: &top_bus::a5200::Context<P>,
    ) {
        self.probe_using::<true>(event, None, |obs, resumed, _, waived| {
            obs.a5200_probe(event, context, resumed, waived)
        });
    }

    #[allow(clippy::inline_always)] // Preserve the compile-time unobserved path.
    #[inline(always)]
    fn probe_using<const CONTEXTUAL: bool>(
        &mut self,
        event: &ProbeEvent,
        commit: Option<u64>,
        probe: impl FnOnce(
            &mut X::Obs,
            bool,
            Option<ExactProbe<X::Obs, Reason<X>>>,
            &[u64],
        ) -> Flow<Reason<X>>,
    ) {
        if X::OBSERVED {
            let collecting = self.filter.is_some();
            #[cfg(test)]
            let collecting = collecting || self.pass == Pass::Legacy;
            if !collecting {
                if commit.is_some()
                    && let ProbeEvent::InsnEnd { master, at } = *event
                    && matches!(master, 3 | 4)
                {
                    self.retain_sh_boundary(master, at);
                }
                let resumed = self.exec.resumed(event);
                if let Some(obs) = self.exec.observer() {
                    probe(obs, resumed, None, &[]);
                }
                return;
            }

            let (master, at, occurrence, pending, accepted_at) = self.probe_identity(event);
            let site = || probe_site(*event, master, accepted_at);
            // Only phases from the retained prefix may announce a future
            // boundary. A later boundary of this kind proves that the
            // previous one has become eligible.
            if commit.is_some_and(|edge| edge < at.edge)
                && matches!(self.pass, Pass::Armed | Pass::Scan | Pass::Retain)
            {
                let handler = match *event {
                    ProbeEvent::HandlerEntry { pc, .. } => Some((pc, accepted_at)),
                    _ => None,
                };
                let kind = usize::from(handler.is_some());
                self.boundaries[usize::from(master) * 2 + kind] = Some(Boundary {
                    at,
                    master,
                    occurrence,
                    handler,
                });
            }
            // An SH-2 fetch receipt and EX can share an edge. A PC breakpoint
            // requests the exclusive cut before both, even when replay must
            // take the receipt again to reach this instruction.
            let sh_instruction = matches!(event, ProbeEvent::Insn { .. })
                && (master == MasterSlot::MasterSh2 as u8 || master == MasterSlot::SlaveSh2 as u8);
            let shared = !sh_instruction && self.last_commit[usize::from(master)] == at.edge;
            let pending = pending && !shared;
            let resume = pending.then(|| self.exec.resume_set()).flatten();
            let resumed = resume.is_some_and(|set| set.includes(site(), at, occurrence));
            let exact = self.exact_probe;
            let waived_ids = if CONTEXTUAL && resumed {
                self.exec
                    .resume_set()
                    .map(|set| set.rules(site(), at, occurrence))
            } else {
                None
            };
            let Some(obs) = self.exec.observer() else {
                return;
            };
            let flow = probe(obs, resumed, exact, waived_ids.as_deref().unwrap_or(&[]));
            let Flow::Stop(reason) = flow else {
                return;
            };
            let post = shared
                || matches!(
                    event,
                    ProbeEvent::After { .. }
                        | ProbeEvent::AfterWithStatus { .. }
                        | ProbeEvent::Accept { .. }
                );
            let cut = at
                .edge
                .saturating_add(u64::from(post))
                .max(commit.map_or(0, |edge| edge.saturating_add(1)));
            self.collect_hit(
                Hit {
                    site: site(),
                    source: top_bus::SourceId::Master(master),
                    at,
                    cut: self.time(cut),
                    occurrence,
                    reason,
                    pending: pending && cut == at.edge,
                },
                resumed,
            );
        }
    }

    fn collect_hit(&mut self, mut hit: Hit<Reason<X>>, resumed: bool) {
        let before_entry = self
            .cd
            .as_ref()
            .and_then(|cd| cd.from.map(|from| (cd.timebase, from)))
            .map_or_else(
                || hit.cut.edge < self.from,
                |(timebase, from)| timebase.cmp(hit.cut, from).is_lt(),
            );
        if before_entry
            || (resumed
                && self
                    .filter
                    .zip(self.exec.resume_set())
                    .is_some_and(|(filter, set)| {
                        !filter(&mut hit.reason, hit.site, hit.at, hit.occurrence, set)
                    }))
        {
            return;
        }
        if self.cd.is_none() && self.pass == Pass::Armed && hit.cut.edge <= self.stop_at {
            self.stop_at = hit.cut.edge;
            self.target = hit.cut.edge;
            if hit.pending && !matches!(hit.site, StopSite::HandlerEntry { .. }) {
                // Both CPUs can write continuation scalars before they observe the lowered bound.
                self.verify_cut(hit.cut.edge);
            }
        }
        #[cfg(test)]
        if self.pass == Pass::Legacy && hit.cut.edge <= self.stop_at {
            self.stop_at = hit.cut.edge;
            self.target = self.target.min(hit.cut.edge.saturating_add(1));
        }
        self.requests.push(hit);
    }

    #[allow(clippy::inline_always)] // Each call site has a statically known probe kind.
    #[inline(always)]
    fn probe_identity(&mut self, event: &ProbeEvent) -> (u8, Time, u64, bool, Option<Time>) {
        let (master, edge, kind, pending) = probe_fields(*event);
        let at = self.time(edge);
        let i = usize::from(master);
        let accepted_at = acceptance(*event, at, &mut self.irq_at[i]);
        let ordinal = next_ordinal(&mut self.ordinals[i][kind], edge);
        (master, at, ordinal, pending, accepted_at)
    }
}

#[inline]
fn probe_fields(event: ProbeEvent) -> (u8, u64, usize, bool) {
    match event {
        ProbeEvent::InsnEnd { master, at } => (master, at, 0, false),
        ProbeEvent::Accept { master, at, .. } => (master, at, 1, false),
        ProbeEvent::Insn { master, at, .. } => (master, at, 2, true),
        ProbeEvent::Before { master, at, .. } => (master, at, 3, true),
        ProbeEvent::AddressError { attempted, .. } => {
            (attempted.master, attempted.request.edge, 4, true)
        }
        ProbeEvent::After { master, at, .. } | ProbeEvent::AfterWithStatus { master, at, .. } => {
            (master, at, 5, false)
        }
        ProbeEvent::HandlerEntry { master, at, .. } => (master, at, 6, true),
    }
}

#[inline]
fn acceptance(event: ProbeEvent, at: Time, irq: &mut Option<Time>) -> Option<Time> {
    match event {
        ProbeEvent::Accept { kind, .. } => {
            match kind {
                top_bus::InputKind::Interrupt => *irq = Some(at),
                top_bus::InputKind::Reset => *irq = None,
                _ => {}
            }
            None
        }
        ProbeEvent::HandlerEntry { .. } => irq.take(),
        _ => None,
    }
}

#[inline]
fn next_ordinal(cursor: &mut (u64, u64), edge: u64) -> u64 {
    if cursor.0 != edge {
        *cursor = (edge, 0);
    }
    let ordinal = cursor.1;
    cursor.1 += 1;
    ordinal
}

fn probe_site(event: ProbeEvent, master: u8, accepted_at: Option<Time>) -> StopSite {
    match event {
        ProbeEvent::HandlerEntry { pc, .. } => StopSite::HandlerEntry {
            master,
            pc,
            accepted_at,
        },
        _ => StopSite::Probe(event),
    }
}

/// The combined pass lends this bank alongside the existing MX execution.
/// It is observer scratch and is never part of a standalone or combined save.
pub(crate) struct CdObservations {
    timebase: DomainTimebase,
    table: &'static ResourceTable,
    reverse: bool,
    masters: [CdMasterHistory; CD_SLOTS],
    history: CdHistory,
    from: Option<Time>,
}

struct CdMasterHistory {
    counters: MasterCounters,
    last_commit: Option<u64>,
    ordinals: [(u64, u64); 7],
}

#[derive(Clone, Copy)]
pub(crate) struct CdHistory {
    pub(crate) boundaries: [[Option<Boundary>; 2]; CD_SLOTS],
    irq_at: [Option<Time>; CD_SLOTS],
}

impl CdHistory {
    const EMPTY: Self = Self {
        boundaries: [[None; 2]; CD_SLOTS],
        irq_at: [None; CD_SLOTS],
    };
}

impl CdObservations {
    pub(crate) const fn new(timebase: DomainTimebase, kind: TableKind, reverse: bool) -> Self {
        Self {
            timebase,
            table: ids::tables(kind).1,
            reverse,
            history: CdHistory::EMPTY,
            from: None,
            masters: [const {
                CdMasterHistory {
                    counters: MasterCounters::EMPTY,
                    last_commit: None,
                    ordinals: [(u64::MAX, 0); 7],
                }
            }; CD_SLOTS],
        }
    }
}

/// The CD observation boundary. Requests and transactions stay in the MC
/// namespace until an observer, counter bank or stop collector consumes them.
pub(crate) struct CdEvents<'b, 'a, X: Exec>(&'b mut Execution<'a, X>);

impl<X: Exec> CdEvents<'_, '_, X> {
    pub(crate) fn observed(&self) -> bool {
        X::OBSERVED || (X::STEPPED && self.0.cd.as_ref().is_some_and(|cd| cd.table.audit))
    }

    pub(crate) fn event(&mut self, slot: u8, event: &Event) {
        let master = if self.0.cd.is_some() {
            LocalMaster::Mc(slot).combined().id()
        } else {
            slot
        };
        self.0.event(master, event);
    }

    pub(crate) fn grant(&mut self, resource: Resource, grant: Reservation) {
        // Standalone CD reports the grant in its existing Cycle event.
        if X::OBSERVED && self.0.cd.is_some() {
            self.0.reserve(resource as u16, &ids::cd_reservation(grant));
        }
    }

    pub(crate) fn count(&mut self, slot: u8, update: impl FnOnce(&mut MasterCounters)) {
        if X::COUNTED {
            let local = LocalMaster::Mc(slot);
            if let Some((cd, index)) = self.0.cd.as_mut().zip(local.cd_index()) {
                update(&mut cd.masters[index].counters);
            } else {
                self.0.count(|c| update(&mut c.masters[usize::from(slot)]));
            }
        }
    }

    pub(crate) fn device_beat(&mut self, slot: u8) {
        if X::COUNTED && self.0.cd.is_some() {
            self.count(slot, |c| c.cycles += 1);
        }
    }

    pub(crate) fn combined(&self) -> bool {
        self.0.cd.is_some()
    }

    /// Combined Word RAM changes are byte applications in physical RAM order.
    /// The standalone stream retains the legacy bus address and transfer width.
    pub(crate) fn word_write(
        &mut self,
        effect: &Apply,
        bytes: impl IntoIterator<Item = (usize, u8)>,
    ) {
        for (addr, value) in bytes {
            self.apply(
                Storage::CdWordRam,
                &Apply {
                    addr: u32::try_from(addr).unwrap(),
                    written: u32::from(value),
                    ..*effect
                },
            );
        }
    }

    pub(crate) fn apply(&mut self, storage: Storage, effect: &Apply) {
        let mut effect = *effect;
        if let Some(cd) = self.0.cd.as_mut() {
            if let top_bus::SourceId::Master(slot) = effect.source {
                let local = LocalMaster::Mc(slot);
                if X::STEPPED
                    && cd.table.audit
                    && cd.table.touchers(storage.resource()) & (1 << slot) == 0
                    && self.0.audit_error.is_none()
                {
                    self.0.audit_error = Some(AuditError {
                        at: effect.at,
                        storage,
                        master: local.combined().id(),
                        missing: AuditDeclaration::Toucher,
                    });
                }
            }
            effect = ids::cd_application(effect, cd.reverse);
        }
        self.0.apply(storage as u16, &effect);
    }

    pub(crate) fn pc_registers(&mut self, registers: top_bus::observe::RegisterSample) {
        if X::OBSERVED
            && let Some(obs) = self.0.exec.observer()
        {
            obs.md_registers(Some(registers));
        }
    }

    pub(crate) fn committed(&mut self, slot: u8, edge: u64) {
        if X::OBSERVED
            && let Some((cd, index)) = self.0.cd.as_mut().zip(LocalMaster::Mc(slot).cd_index())
        {
            cd.masters[index].last_commit = Some(edge);
        }
    }

    pub(crate) fn interrupt_at(&mut self, slot: u8, edge: Option<u64>) {
        if (X::OBSERVED || X::STEPPED)
            && let Some((cd, index)) = self.0.cd.as_mut().zip(LocalMaster::Mc(slot).cd_index())
        {
            cd.history.irq_at[index] = edge.map(|edge| Time {
                domain: DomainId::Cd,
                edge,
            });
        }
    }

    pub(crate) fn probe(&mut self, event: &ProbeEvent, commit: Option<u64>) {
        let Some(cd) = self.0.cd.as_mut() else {
            // Standalone CD keeps its existing trace and local source IDs.
            if X::OBSERVED {
                self.0.probe(event);
            }
            return;
        };
        let (slot, edge, kind, pending) = probe_fields(*event);
        let local = LocalMaster::Mc(slot);
        let Some(index) = local.cd_index() else {
            self.0.probe_committed(event, commit);
            return;
        };
        let master = local.combined();
        let event = ids::cd_probe(*event, master);
        let at = Time {
            domain: master.domain(),
            edge,
        };
        let history = &mut cd.masters[index];
        let accepted_at = acceptance(event, at, &mut cd.history.irq_at[index]);
        let occurrence = next_ordinal(&mut history.ordinals[kind], edge);
        if commit.is_some_and(|c| c < edge) && self.0.pass != Pass::Ties {
            let handler = match event {
                ProbeEvent::HandlerEntry { pc, .. } => Some((pc, accepted_at)),
                _ => None,
            };
            if matches!(
                event,
                ProbeEvent::InsnEnd { .. } | ProbeEvent::HandlerEntry { .. }
            ) {
                cd.history.boundaries[index][usize::from(handler.is_some())] = Some(Boundary {
                    at,
                    master: master.id(),
                    occurrence,
                    handler,
                });
            }
        }
        if !X::OBSERVED {
            return;
        }
        if self.0.filter.is_none() {
            let resumed = self.0.exec.resumed(&event);
            if let Some(obs) = self.0.exec.observer() {
                obs.probe(&event, resumed);
            }
            return;
        }
        let site = probe_site(event, master.id(), accepted_at);
        let shared = history.last_commit == Some(edge);
        let post = shared
            || matches!(
                event,
                ProbeEvent::After { .. }
                    | ProbeEvent::AfterWithStatus { .. }
                    | ProbeEvent::Accept { .. }
            );
        let cut = if post || commit.is_some_and(|c| c >= edge) {
            let through = Time {
                edge: edge.max(commit.unwrap_or(edge)),
                ..at
            };
            Time::md(cd.timebase.align_after(&crate::mcd::MD, through))
        } else {
            at
        };
        let pending = pending && !post && cut == at;
        let resumed = pending
            && self
                .0
                .exec
                .resume_set()
                .is_some_and(|set| set.includes(site, at, occurrence));
        let Some(obs) = self.0.exec.observer() else {
            return;
        };
        let flow = if resumed && let Some(probe) = self.0.exact_probe {
            run_exact_probe(probe, obs, &event)
        } else {
            obs.probe(&event, resumed)
        };
        let Flow::Stop(reason) = flow else {
            return;
        };
        self.0.collect_hit(
            Hit {
                site,
                source: master.source(),
                at,
                cut,
                occurrence,
                reason,
                pending,
            },
            resumed,
        );
    }
}

/// Receipts belong to the accepted prefix, independent of observer attachment.
#[derive(Clone, Copy)]
pub(crate) struct BoundaryHistory {
    pub(crate) epoch: u64,
    pub(crate) cd: CdHistory,
    pub(crate) boundaries: Boundaries,
    pub(crate) irq_at: [Option<Time>; MAX_MASTERS],
}

fn retain_boundaries(retained: &mut Boundaries, announced: &Boundaries, cut: u64) {
    for (old, new) in retained.iter_mut().zip(announced) {
        *old = new.or(*old).filter(|b| b.at.edge > cut);
    }
}

impl BoundaryHistory {
    const fn new(epoch: u64) -> Self {
        Self {
            epoch,
            cd: CdHistory::EMPTY,
            boundaries: [None; MAX_MASTERS * 2],
            irq_at: [None; MAX_MASTERS],
        }
    }

    pub(crate) fn retain(
        &mut self,
        announced: &Boundaries,
        irq_at: [Option<Time>; MAX_MASTERS],
        cut: Time,
    ) {
        retain_boundaries(&mut self.boundaries, announced, cut.edge);
        self.irq_at = irq_at;
    }

    pub(crate) fn retain_exact<X: Exec>(&mut self, run: &Execution<'_, X>, cut: Time) {
        let Some(cd) = &run.cd else {
            self.retain(&run.boundaries, run.irq_at, run.time(run.target));
            return;
        };
        let keep = |b: &Boundary| match cd.timebase.cmp(b.at, cut) {
            Ordering::Greater => true,
            Ordering::Equal => b.handler.is_some(),
            Ordering::Less => false,
        };
        for (old, new) in self.boundaries.iter_mut().zip(&run.boundaries) {
            *old = new.or(*old).filter(keep);
        }
        self.cd = cd.history;
        for b in self.cd.boundaries.iter_mut().flatten() {
            *b = b.filter(keep);
        }
        self.irq_at = run.irq_at;
    }
}

pub struct System<C: Composition> {
    pub(crate) receipts: BoundaryHistory,
    pub(crate) machine: Synced<C::Machine>,
    pub(crate) debug_epoch: u64,
    pub(crate) debug_admissions: u64,
}

impl<C: Composition> crate::DiagnosticMachine for System<C>
where
    C::Machine: crate::DiagnosticMachine,
{
    fn set_diagnostics(&mut self, enabled: bool) {
        self.machine.sys.set_diagnostics(enabled);
    }

    fn suspend_diagnostics(&mut self, suspended: bool) {
        self.machine.sys.suspend_diagnostics(suspended);
    }

    fn drain_diagnostics(&mut self, sink: &mut dyn FnMut(crate::DiagnosticEvent)) -> u64 {
        self.machine.sys.drain_diagnostics(sink)
    }

    fn diagnostic_drive(&self) -> Option<crate::DriveStatus> {
        self.machine.sys.diagnostic_drive()
    }
}

impl<C: Composition> System<C> {
    pub(crate) const fn new(machine: Synced<C::Machine>) -> Self {
        Self::from_synced(machine)
    }

    /// Attach the kernel to a machine whose state identity has been bound.
    #[inline]
    #[must_use]
    pub const fn from_synced(machine: Synced<C::Machine>) -> Self {
        Self {
            machine,
            debug_epoch: 0,
            debug_admissions: 0,
            receipts: BoundaryHistory::new(0),
        }
    }

    #[must_use]
    pub const fn cut(&self) -> Time {
        self.machine.cut()
    }

    /// Compatibility epoch of this machine’s saved state.
    #[must_use]
    pub const fn behaviour_epoch(&self) -> u32 {
        self.machine.behaviour_epoch()
    }

    pub(crate) fn validate_receipts(&mut self) {
        if self.receipts.epoch != self.debug_epoch {
            self.receipts = BoundaryHistory::new(self.debug_epoch);
        }
    }

    /// Advance to an exclusive target with the session's recovery workspace.
    ///
    /// # Panics
    /// A composition reporting a strict stop must support recovery and replay
    /// its committed prefix without a second, earlier stop.
    pub fn run_until<X: Exec>(
        &mut self,
        exec: &mut X,
        target: Time,
        recovery: &mut Slot<C::Machine>,
    ) -> RunOutcome<<X::Obs as Observer>::Reason>
    where
        X::Obs: Rewind,
    {
        if C::SINGLE_STEP {
            self.run_until_policy(&mut SingleStep(exec), target, recovery)
        } else {
            self.run_until_policy(exec, target, recovery)
        }
    }

    fn run_until_policy<X: Exec>(
        &mut self,
        exec: &mut X,
        target: Time,
        recovery: &mut Slot<C::Machine>,
    ) -> RunOutcome<<X::Obs as Observer>::Reason>
    where
        X::Obs: Rewind,
    {
        let from = self.cut();
        let Some(target) = C::normalize_target(&self.machine.sys, target) else {
            return RunOutcome::InvalidTarget;
        };
        let Some((md_from, md_target)) = C::reference_bounds(&self.machine.sys, from, target)
        else {
            return RunOutcome::InvalidTarget;
        };
        let kind = if X::STEPPED {
            exec.table_kind()
        } else {
            TableKind::Fast
        };
        if exec.stopping() || !C::admits(&self.machine.sys, exec, kind) {
            return RunOutcome::InvalidPolicy;
        }
        if let Err(error) = self
            .machine
            .canonical()
            .and_then(|()| recovery.check(&self.machine))
        {
            return RunOutcome::StateError(error);
        }
        if target == from {
            return RunOutcome::Reached(target);
        }

        let table = C::table(kind);
        let recover = C::device_can_stop(&self.machine.sys) || (X::STEPPED && table.audit);
        if recover && let Err(error) = self.save_recovery(exec, recovery) {
            return RunOutcome::StateError(error);
        }
        let mark = recover.then(|| RunMark::take(exec));
        self.validate_receipts();
        let mut run = Execution::new_reference(
            exec,
            Time {
                domain: C::reference_domain(&self.machine.sys),
                edge: md_target,
            },
            table,
        );
        run.irq_at = self.receipts.irq_at;
        run.seed_cd_for::<C>(&self.machine.sys, &self.receipts.cd);
        self.machine.begin_provisional();
        if let Err((cut, fault)) = C::run_interval(&mut self.machine.sys, &mut run, md_from, target)
        {
            let mark = mark
                .as_ref()
                .expect("a fallible composition saves recovery");
            return match self.retain_fault_prefix(
                &mut run,
                recovery,
                mark,
                (from, md_from),
                (cut, fault),
            ) {
                Ok((cut, fault)) => fault.outcome(cut),
                Err(error) => RunOutcome::StateError(error),
            };
        }
        if let Some(error) = run.audit_error {
            if let Some(mark) = &mark {
                mark.restore(run.exec);
                if let Err(error) = top_state::load(&mut self.machine, recovery) {
                    return RunOutcome::StateError(error);
                }
            }
            return RunOutcome::AuditError(error);
        }
        if let Some(stop) = run.device_stop {
            return self.retain_device_stop(
                &mut run,
                recovery,
                mark.as_ref(),
                (from, md_from),
                stop,
            );
        }
        if X::STEPPED && run.cd.is_some() {
            self.receipts.retain_exact(&run, target);
        } else {
            self.receipts
                .retain(&run.boundaries, run.irq_at, run.time(md_target));
        }
        self.machine.set_cut(target);
        RunOutcome::Reached(target)
    }

    fn retain_device_stop<X: Exec>(
        &mut self,
        run: &mut Execution<'_, X>,
        recovery: &mut Slot<C::Machine>,
        mark: Option<&RunMark<<X::Obs as Rewind>::Mark>>,
        (from, md_from): (Time, u64),
        mut stop: DeviceStop,
    ) -> RunOutcome<<X::Obs as Observer>::Reason>
    where
        X::Obs: Rewind,
    {
        let mut cut = stop.at;
        if let Some(mark) = mark {
            loop {
                mark.restore(run.exec);
                if let Err(error) = top_state::load(&mut self.machine, recovery) {
                    return RunOutcome::StateError(error);
                }
                self.machine.begin_provisional();
                let mut retained = Execution::new_reference(run.exec, cut, run.table);
                retained.irq_at = self.receipts.irq_at;
                retained.seed_cd_for::<C>(&self.machine.sys, &self.receipts.cd);
                if let Err(fault) =
                    C::run_interval(&mut self.machine.sys, &mut retained, md_from, cut)
                {
                    return match self.retain_fault_prefix(
                        run,
                        recovery,
                        mark,
                        (from, md_from),
                        fault,
                    ) {
                        Ok((cut, fault)) => fault.outcome(cut),
                        Err(error) => RunOutcome::StateError(error),
                    };
                }
                if let Some(error) = retained.audit_error {
                    mark.restore(retained.exec);
                    return match top_state::load(&mut self.machine, recovery) {
                        Ok(()) => RunOutcome::AuditError(error),
                        Err(error) => RunOutcome::StateError(error),
                    };
                }
                if let Some(earlier) = retained.device_stop
                    && earlier.at.edge < cut.edge
                {
                    cut = earlier.at;
                    stop = earlier;
                    continue;
                }
                self.receipts.retain_exact(&retained, cut);
                break;
            }
        }
        self.machine.set_cut(cut);
        RunOutcome::DeviceStopped {
            cut,
            errors: alloc::vec![(stop.source, stop.error)],
            stops: Vec::new(),
        }
    }

    fn save_recovery(
        &mut self,
        exec: &impl Exec,
        recovery: &mut Slot<C::Machine>,
    ) -> Result<(), StateError> {
        use crate::profile::{Hooks, Stage};
        let _scope = matches!(
            C::reference_domain(&self.machine.sys),
            DomainId::Ngcd | DomainId::NgMvs | DomainId::NgAes
        )
        .then(|| exec.hooks().scope(Stage::Recovery));
        if C::mark_private_recovery(&mut self.machine.sys) {
            top_state::save(&mut self.machine, recovery)
        } else {
            self.save(recovery)
        }
    }

    pub(crate) fn retain_fault_prefix<X: Exec>(
        &mut self,
        run: &mut Execution<'_, X>,
        recovery: &mut Slot<C::Machine>,
        mark: &RunMark<<X::Obs as Rewind>::Mark>,
        (from, md_from): (Time, u64),
        mut stop: (Time, RunFault),
    ) -> Result<(Time, RunFault), StateError>
    where
        X::Obs: Rewind,
    {
        loop {
            mark.restore(run.exec);
            top_state::load(&mut self.machine, recovery)?;
            let Some((_, end)) = C::reference_bounds(&self.machine.sys, from, stop.0) else {
                self.machine.set_cut(from);
                return Ok((from, stop.1));
            };
            let end_time = run.time(end);
            let mut retained = Execution::new_reference(run.exec, end_time, run.table);
            retained.irq_at = self.receipts.irq_at;
            retained.seed_cd_for::<C>(&self.machine.sys, &self.receipts.cd);
            self.machine.begin_provisional();
            match C::run_interval(&mut self.machine.sys, &mut retained, md_from, stop.0) {
                Ok(()) if retained.device_stop.is_none() => {
                    self.receipts.retain_exact(&retained, stop.0);
                    self.machine.set_cut(stop.0);
                    return Ok(stop);
                }
                Ok(()) => {
                    mark.restore(run.exec);
                    top_state::load(&mut self.machine, recovery)?;
                    self.machine.set_cut(from);
                    return Ok((from, stop.1));
                }
                Err(earlier) => {
                    // A host device can disappear after earlier successful reads,
                    // and a mid-line Play replay can diverge from the uncut slice
                    // and hit an earlier fault. Shrink to the strictly earlier
                    // cut; if replay cannot make forward progress without
                    // re-triggering at or after `stop.0`, leave the machine at
                    // the recovered start (`from`) rather than panicking.
                    let strictly_earlier =
                        C::reference_bounds(&self.machine.sys, earlier.0, stop.0).is_some()
                            && C::reference_bounds(&self.machine.sys, stop.0, earlier.0).is_none();
                    if strictly_earlier {
                        stop = earlier;
                        continue;
                    }
                    mark.restore(run.exec);
                    top_state::load(&mut self.machine, recovery)?;
                    self.machine.set_cut(from);
                    return Ok((from, earlier.1));
                }
            }
        }
    }

    // The serial fixture still exercises the pre-ADR 0013 crossing path.
    #[cfg(test)]
    pub(crate) fn legacy_stop<X: Exec>(
        &mut self,
        exec: &mut X,
        target: Time,
        recovery: &mut Slot<C::Machine>,
    ) -> Time
    where
        X::Obs: Rewind,
    {
        let from = self.cut();
        self.save(recovery).unwrap();
        let table = C::table(exec.table_kind());
        let mark = RunMark::take(exec);
        let mut run = Execution::new(exec, target.edge, table);
        run.pass = Pass::Legacy;
        C::run(&mut self.machine.sys, &mut run, from.edge);
        let cut = Time::md(run.stop_at);
        self.load(recovery).unwrap();
        mark.restore(run.exec);
        let mut retained = Execution::new(run.exec, cut.edge, table);
        C::run(&mut self.machine.sys, &mut retained, from.edge);
        self.machine.set_cut(cut);
        cut
    }

    /// # Errors
    /// Propagates errors from the snapshot codec.
    pub fn save(&mut self, slot: &mut Slot<C::Machine>) -> Result<(), StateError> {
        self.check_state_support()?;
        top_state::save(&mut self.machine, slot)
    }

    /// # Errors
    /// Rejects snapshots with a different identity or invalid state.
    pub fn load(&mut self, slot: &mut Slot<C::Machine>) -> Result<(), StateError> {
        self.check_state_support()?;
        top_state::load(&mut self.machine, slot)?;
        self.debug_epoch = self.debug_epoch.wrapping_add(1);
        Ok(())
    }

    /// # Errors
    /// Rejects an incompatible hash scratch layout.
    pub fn state_hash(
        &mut self,
        scratch: &mut Scratch<C::Machine>,
        cache: &mut HashCache,
    ) -> Result<top_state::StateHash, StateError> {
        self.check_state_support()?;
        top_state::hash(&mut self.machine, cache, scratch)
    }

    #[must_use]
    pub fn slot(&self) -> Slot<C::Machine> {
        Slot::new(&self.machine, C::scalar_seed(&self.machine.sys))
    }

    #[must_use]
    pub fn hash_tools(&self) -> (Scratch<C::Machine>, HashCache) {
        let mut scratch = self.state_scratch();
        let cache = HashCache::new(&self.machine, &mut scratch);
        (scratch, cache)
    }

    /// Encode a Positional keyframe and return the mark for subsequent deltas.
    ///
    /// # Errors
    /// Refuses a short output or a provisional cut.
    pub fn positional_checkpoint(
        &mut self,
        out: &mut [u8],
        scratch: &mut Scratch<C::Machine>,
    ) -> Result<Pending, StateError> {
        self.check_state_support()?;
        top_state::positional_checkpoint(&mut self.machine, out, scratch)
    }

    /// Offer the F2 dirty pages and scalars as replacement ranges in a
    /// Positional image. The mark is acknowledged just like a typed delta.
    ///
    /// # Errors
    /// Refuses a provisional cut.
    pub fn positional_delta(
        &mut self,
        cursor: &Cursor,
        out: &mut impl Put,
        scratch: &mut Scratch<C::Machine>,
    ) -> Result<Pending, StateError> {
        self.check_state_support()?;
        top_state::positional_delta(&mut self.machine, cursor, out, scratch)
    }

    pub(crate) fn check_state_support(&self) -> Result<(), StateError> {
        C::state_refusal(&self.machine.sys)
            .map_or(Ok(()), |reason| Err(StateError::IncompatibleOption(reason)))
    }

    /// Reusable scalar workspace for this configuration's state operations.
    #[must_use]
    pub fn state_scratch(&self) -> Scratch<C::Machine> {
        Scratch::new(C::scalar_seed(&self.machine.sys))
    }
}

/// Run an owner-supplied plan with an armed pass, exclusive-prefix replay
/// when speculative work crosses the cut, and a disposable equal-cut probe.
/// Targets must already be on the machine's reference grid. Both slots are
/// checked and entry recovery is saved even for a zero-length interval.
/// Fault outcomes report the fault location after restoring entry state.
/// A recovery error takes precedence over an execution or equality error.
///
/// # Panics
/// A [Stateful] implementation must keep its instance and block layouts fixed.
#[must_use]
pub fn run_stoppable<C, O, R, P>(
    system: &mut System<C>,
    _key: &C::Key,
    inspect: &mut Inspect<O>,
    target: Time,
    mut workspace: StopWorkspace<'_, C::Machine>,
    plan: &mut P,
) -> RunOutcome<R>
where
    C: MachineOwner,
    O: Observer<Reason = Vec<RuleMatch<R>>> + Rewind,
    P: StopPlan<C, O, R>,
{
    let from = system.cut();
    if C::reference_bounds(system.machine(), from, target) != Some((from.edge, target.edge)) {
        return RunOutcome::InvalidTarget;
    }
    if !inspect.stopping() || !C::admits(system.machine(), inspect, inspect.table_kind()) {
        return RunOutcome::InvalidPolicy;
    }
    if let Err(error) = workspace
        .equality
        .check(system.state())
        .and_then(|()| system.save(workspace.recovery))
    {
        return RunOutcome::StateError(error);
    }
    if from == target {
        return RunOutcome::Reached(from);
    }

    let table = C::table(inspect.table_kind());
    inspect.prepare_history(system.history_stamp(), |a, b| a == b);
    let entry = RunMark::take(inspect);
    let output = plan.mark_output();
    let result = (|| {
        let mut report = stop_pass(
            system,
            inspect,
            (from, target, table),
            Pass::Armed,
            &workspace,
            plan,
        )?;
        let cut = Time {
            edge: report.stop_at,
            ..target
        };
        let mut ties = Vec::new();
        take_ties(&mut report.hits, cut.edge, &mut ties);

        if report.through.is_some_and(|at| at >= cut.edge) {
            entry.restore(inspect);
            plan.rewind_output(&output);
            if let Err(error) = top_state::load(&mut system.machine, workspace.recovery) {
                // Entry recovery has already failed and the journals are rewound.
                return Ok(RunOutcome::StateError(error));
            }
            report = stop_pass(
                system,
                inspect,
                (from, cut, table),
                Pass::Retain,
                &workspace,
                plan,
            )?;
            // Endpoint hits from discarded state must be rediscovered.
            ties.retain(|hit| hit.at.edge < cut.edge);
        }

        system.machine.set_cut(cut);
        if let Some(target) = plan.equality_target(system.machine(), cut) {
            system
                .save(workspace.equality)
                .map_err(RunOutcome::StateError)?;
            let mark = RunMark::take(inspect);
            let mut instant = stop_pass(
                system,
                inspect,
                (cut, target, table),
                Pass::Ties,
                &workspace,
                plan,
            )?;
            take_ties(&mut instant.hits, cut.edge, &mut ties);
            mark.restore(inspect);
            top_state::load(&mut system.machine, workspace.equality)
                .map_err(RunOutcome::StateError)?;
        }

        let mut stops = flatten(ties, |_| None);
        plan.finish_stops(system.machine(), from, cut, &mut stops);
        if let Some(receipts) = workspace.receipts.as_deref_mut() {
            receipts.accept(&report.receipts, cut);
        }
        inspect.accept_history(system.history_stamp(), cut != from);
        plan.publish(&mut system.machine.sys, cut);
        Ok(if stops.is_empty() {
            RunOutcome::Reached(cut)
        } else {
            RunOutcome::Stopped { cut, stops }
        })
    })();

    result.unwrap_or_else(|failure| {
        entry.restore(inspect);
        plan.rewind_output(&output);
        match top_state::load(&mut system.machine, workspace.recovery) {
            Ok(()) => failure,
            Err(error) => RunOutcome::StateError(error),
        }
    })
}

type StopPassResult<R> = Result<PassReport<Vec<RuleMatch<R>>>, RunOutcome<R>>;

fn stop_pass<C, O, R, P>(
    system: &mut System<C>,
    inspect: &mut Inspect<O>,
    (from, target, table): (Time, Time, &'static ResourceTable),
    pass: Pass,
    workspace: &StopWorkspace<'_, C::Machine>,
    plan: &mut P,
) -> StopPassResult<R>
where
    C: Composition,
    O: Observer<Reason = Vec<RuleMatch<R>>> + Rewind,
    P: StopPlan<C, O, R>,
{
    let run = Execution::new_reference(inspect, target, table);
    let mut run = if let Some(receipts) = workspace.receipts.as_deref() {
        run.with_rule_matches(from.edge, pass, receipts)
    } else {
        let mut run = run;
        run.from = from.edge;
        run.pass = pass;
        run.with_matches();
        run
    };
    system.machine.begin_provisional();
    plan.execute(&mut system.machine.sys, &mut run, from, target)
        .map_err(|(at, fault)| fault.outcome(at))?;
    let report = run.finish();
    if let Some(error) = report.audit_error {
        return Err(RunOutcome::AuditError(error));
    }
    if let Some(stop) = report.device_stop {
        return Err(RunOutcome::DeviceStopped {
            cut: stop.at,
            errors: alloc::vec![(stop.source, stop.error)],
            stops: Vec::new(),
        });
    }
    Ok(report)
}

/// Checkpoint for an execution policy's observer and counters.
pub struct RunMark<M> {
    observer: Option<M>,
    counters: Option<Counters>,
}

impl<M> RunMark<M> {
    /// Capture the current observer and counter positions.
    #[must_use]
    pub fn take<X: Exec>(exec: &mut X) -> Self
    where
        X::Obs: Rewind<Mark = M>,
    {
        Self {
            observer: exec.observer().map(Rewind::mark),
            counters: exec.counters().map(|counters| counters.clone()),
        }
    }

    /// Restore the observer and counters to the captured positions.
    pub fn restore<X: Exec>(&self, exec: &mut X)
    where
        X::Obs: Rewind<Mark = M>,
    {
        if let (Some(saved), Some(observer)) = (&self.observer, exec.observer()) {
            observer.rewind(saved);
        }
        if let (Some(saved), Some(counters)) = (&self.counters, exec.counters()) {
            counters.clone_from(saved);
        }
    }
}

pub(crate) fn match_announced<O, R>(
    exec: &mut Inspect<O>,
    boundaries: &Boundaries,
    target: u64,
    entry: &RunMark<O::Mark>,
) -> Vec<Hit<Vec<RuleMatch<R>>>>
where
    O: Observer<Reason = Vec<RuleMatch<R>>> + Rewind,
{
    // The commit already published this probe in an earlier command.
    // Match it against the current rules without publishing it again.
    let mut announced = Vec::new();
    if O::ENABLED {
        let mut evaluated = false;
        for b in boundaries.iter().flatten().filter(|b| b.at.edge <= target) {
            evaluated = true;
            if let Flow::Stop(reason) = exec.obs.probe(&b.event(), false)
                && !reason.is_empty()
            {
                announced.push(b.hit(reason));
            }
        }
        if evaluated {
            entry.restore(exec);
        }
    }
    announced
}

/// Move hits at the given cut into `ties` and discard earlier hits.
/// The order of the remaining hits is unspecified.
pub fn take_ties<R>(hits: &mut Vec<Hit<R>>, cut: u64, ties: &mut Vec<Hit<R>>) {
    take_ties_by(hits, ties, |at| at.edge.cmp(&cut));
}

/// Move hits that compare equal into `ties` and discard earlier hits.
/// The order of the remaining hits is unspecified.
pub fn take_ties_by<R>(
    hits: &mut Vec<Hit<R>>,
    ties: &mut Vec<Hit<R>>,
    compare: impl Fn(Time) -> Ordering,
) {
    let mut i = 0;
    while i < hits.len() {
        let order = compare(hits[i].cut);
        if order.is_le() {
            let hit = hits.swap_remove(i);
            if order.is_eq() {
                ties.push(hit);
            }
        } else {
            i += 1;
        }
    }
}

/// Expand each hit into one stop request per matched rule, sampling
/// activity once per hit.
#[must_use]
pub fn flatten<R>(
    hits: Vec<Hit<Vec<RuleMatch<R>>>>,
    activity: impl Fn(&Hit<Vec<RuleMatch<R>>>) -> Option<crate::MasterActivity>,
) -> Vec<StopRequest<R>> {
    hits.into_iter()
        .flat_map(|hit| {
            let activity = activity(&hit);
            hit.reason.into_iter().map(move |matching| StopRequest {
                site: hit.site,
                source: hit.source,
                at: hit.at,
                occurrence: hit.occurrence,
                rule_id: matching.rule_id,
                reason: matching.reason,
                pending: hit.pending,
                activity: activity.clone(),
            })
        })
        .collect()
}

/// Ordering rank for stop sites at the same instant.
#[must_use]
pub fn site_order(site: StopSite) -> u8 {
    match site {
        StopSite::Observed { .. }
        | StopSite::Probe(ProbeEvent::After { .. } | ProbeEvent::AfterWithStatus { .. })
        | StopSite::Application { .. } => 0,
        StopSite::Probe(ProbeEvent::InsnEnd { .. }) => 1,
        StopSite::Probe(ProbeEvent::Accept { .. }) => 2,
        StopSite::HandlerEntry { .. } => 3,
        StopSite::Probe(ProbeEvent::Insn { .. }) => 4,
        StopSite::Probe(_) | StopSite::BusGrant(_) => 5,
        StopSite::LineStart { .. } => 6,
        StopSite::FieldEnd => 7,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Default)]
    struct CdTrace {
        events: Vec<(u8, Event)>,
        grants: Vec<Reservation>,
        applications: Vec<(u16, Apply)>,
    }

    impl Observer for CdTrace {
        type Reason = ProbeEvent;
        const ENABLED: bool = true;

        fn event(&mut self, master: u8, event: &Event) {
            self.events.push((master, *event));
        }

        fn apply(&mut self, storage: u16, effect: &Apply) {
            self.applications.push((storage, *effect));
        }

        fn reserve(&mut self, _: u16, grant: &Reservation) {
            self.grants.push(*grant);
        }

        fn probe(&mut self, event: &ProbeEvent, _: bool) -> Flow<Self::Reason> {
            Flow::Stop(*event)
        }
    }

    fn cd(edge: u64) -> Time {
        Time {
            domain: DomainId::Cd,
            edge,
        }
    }

    #[test]
    fn simultaneous_local_slot_three_uses_separate_history() {
        let kind = TableKind::Exact;
        let mut inspect = Inspect::trace(CdTrace::default(), kind);
        let mut exec = Execution::new(&mut inspect, 700, ids::tables(kind).0);
        exec.install_cd(DomainTimebase::new(top_time::Epoch::NTSC_CD), true);
        exec.pass = Pass::Scan;
        exec.filter = Some(|_, _, _, _, _| true);

        // These are the same instant even though the two edge numbers differ.
        let sh = ProbeEvent::Insn {
            master: 3,
            at: 567,
            pc: 0x200,
        };
        let sub = ProbeEvent::Insn {
            master: 3,
            at: 176,
            pc: 0x100,
        };
        exec.last_commit[3] = 567;
        exec.count(|c| c.masters[3].steps += 1);
        exec.probe(&sh);
        let mut events = exec.cd_events();
        events.count(3, |c| c.steps += 2);
        events.probe(&sub, None);
        events.probe(&sub, None);

        let hits = &exec.requests;
        assert_eq!(hits.len(), 3);
        assert_eq!(hits[0].cut, Time::md(567));
        assert_eq!(hits[1].cut, cd(176));
        assert_eq!(hits[2].cut, cd(176));
        assert!(hits.iter().all(|hit| hit.pending));
        assert_eq!(
            (hits[0].source, hits[0].at, hits[0].occurrence),
            (top_bus::SourceId::Master(3), Time::md(567), 0)
        );
        assert_eq!(
            (hits[1].source, hits[1].at, hits[1].occurrence),
            (top_bus::SourceId::Master(7), cd(176), 0)
        );
        assert_eq!(hits[2].occurrence, 1);
        assert_eq!(exec.exec.counters.masters[3].steps, 1);
        assert_eq!(exec.cd.as_ref().unwrap().masters[0].counters.steps, 2);

        let mut events = exec.cd_events();
        events.probe(
            &ProbeEvent::Accept {
                master: 3,
                at: 180,
                kind: top_bus::InputKind::Interrupt,
            },
            None,
        );
        events.probe(&ProbeEvent::InsnEnd { master: 3, at: 184 }, Some(180));
        events.probe(
            &ProbeEvent::HandlerEntry {
                master: 3,
                at: 184,
                pc: 0x400,
            },
            Some(180),
        );
        let [Some(end), Some(handler)] = exec.cd.as_ref().unwrap().history.boundaries[0] else {
            panic!("both boundary kinds must survive");
        };
        assert_eq!((end.master, end.at, end.handler), (7, cd(184), None));
        assert_eq!(
            (handler.master, handler.at, handler.handler),
            (7, cd(184), Some((0x400, Some(cd(180)))))
        );
        assert_eq!(exec.cd.as_ref().unwrap().history.irq_at[0], None);
        assert_eq!(exec.irq_at[3], None);
        assert!(exec.boundaries[6..8].iter().all(Option::is_none));
    }

    #[test]
    fn cd_observer_translates_grants_effects_and_attempted_requests() {
        const MISSING: ResourceTable = ResourceTable {
            touchers: &[0; Resource::CdSubBus as usize + 1],
            ..*ids::tables(TableKind::Audit).1
        };
        let kind = TableKind::Audit;
        let mut inspect = Inspect::trace(CdTrace::default(), kind);
        let mut exec = Execution::new(&mut inspect, 100, ids::tables(kind).0);
        exec.install_cd(DomainTimebase::new(top_time::Epoch::NTSC_CD), true);
        // Trace observers may return Stop for every probe. Only a
        // collector with a filter should retain those requests.
        exec.cd_events()
            .probe(&ProbeEvent::InsnEnd { master: 3, at: 0 }, None);
        assert!(exec.requests.is_empty());
        exec.filter = Some(|_, _, _, _, _| true);
        let attempted = CycleReq {
            master: 3,
            addr: 0x80001,
            request: cd(4),
            ..CycleReq::default()
        };
        let effect = Apply {
            source: top_bus::SourceId::Master(3),
            class: Class::Change,
            at: cd(4),
            order: 252,
            addr: 0x80000,
            written: 0xabcd,
            sampled: 0,
            status: CycleStatus::Ok,
        };
        let grant = Reservation {
            master: 3,
            seq: 10,
            grant: cd(0),
            end: Some(cd(4)),
        };
        let event = Event::Input {
            kind: top_bus::InputKind::Wake,
            at: 4,
        };
        let mut events = exec.cd_events();
        events.event(3, &event);
        events.grant(Resource::CdSubBus, grant);
        events.apply(Storage::CdWordRam, &effect);
        events.committed(3, 4);
        events.probe(
            &ProbeEvent::AddressError {
                attempted,
                clocks: 4,
            },
            None,
        );

        assert_eq!(exec.exec.obs.events, [(7, event)]);
        assert_eq!(exec.exec.obs.grants, [Reservation { master: 7, ..grant }]);
        assert_eq!(
            exec.exec.obs.applications,
            [(
                Storage::CdWordRam as u16,
                Apply {
                    source: top_bus::SourceId::Master(7),
                    order: 248,
                    ..effect
                }
            )]
        );
        assert_eq!(
            exec.requests[0].site,
            StopSite::Probe(ProbeEvent::AddressError {
                attempted: CycleReq {
                    master: 7,
                    ..attempted
                },
                clocks: 4,
            })
        );
        assert_eq!(exec.requests[0].at, cd(4));
        assert_eq!(exec.requests[0].cut, Time::md(13));
        assert!(!exec.requests[0].pending); // The earlier application committed at this edge.
        assert_eq!(exec.last_commit[3], u64::MAX);
        assert_eq!(exec.audit_error, None);

        // Removing the local bit reports an audit fault under the combined ID.
        exec.cd.as_mut().unwrap().table = &MISSING;
        exec.cd_events().apply(Storage::CdWordRam, &effect);
        assert_eq!(
            exec.audit_error,
            Some(AuditError {
                at: cd(4),
                storage: Storage::CdWordRam,
                master: 7,
                missing: AuditDeclaration::Toucher,
            })
        );
    }

    #[test]
    fn md_table_fingerprints_are_stable() {
        for (kind, expected) in [
            (TableKind::Fast, 0x0d9f_3183_c3f4_ab3f),
            (TableKind::Exact, 0x7eb0_aa0c_b9b6_23fa),
            (TableKind::Audit, 0xb3b3_52d1_33fb_4256),
        ] {
            assert_eq!(crate::Md::table(kind).fingerprint(), expected);
        }
    }

    #[test]
    fn x32_master_ids_and_audit_streams_use_the_declared_resources() {
        assert_eq!(
            [
                MasterSlot::MasterSh2,
                MasterSlot::SlaveSh2,
                MasterSlot::MasterDmac,
                MasterSlot::SlaveDmac,
            ]
            .map(MasterSlot::default_rank),
            [3, 4, 5, 6]
        );
        assert_eq!(Storage::Residue as u16, 0x108);
        assert_eq!(Storage::Cartridge.resource(), Resource::Main);
        for (i, (storage, resource)) in [
            (Storage::X32Cartridge, Resource::Cartridge),
            (Storage::X32CartridgeSave, Resource::CartridgeSave),
            (Storage::X32AdapterControl, Resource::AdapterControl),
            (Storage::X32Comm, Resource::Comm),
            (Storage::X32Dreq, Resource::Dreq),
            (Storage::X32AdapterLines, Resource::AdapterLines),
            (Storage::X32Sdram, Resource::Sdram),
            (Storage::X32VdpRegisters, Resource::X32VdpRegisters),
            (Storage::X32Cram, Resource::X32Cram),
            (Storage::X32DrawPage, Resource::X32DrawPage),
            (Storage::X32DisplayPage, Resource::X32DisplayPage),
            (Storage::X32Pwm, Resource::Pwm),
        ]
        .into_iter()
        .enumerate()
        {
            assert_eq!(usize::from(storage as u16), 0x109 + i);
            assert_eq!(storage.resource(), resource);
        }
    }

    #[test]
    fn tables_cover_seven_masters_and_two_arbiter_levels() {
        const EXACT: ResourceTable = ResourceTable::exact::<7, { Resource::COUNT }>(|seed| seed);
        const PAIR: u8 = (1 << MasterSlot::MasterSh2 as u8)
            | (1 << MasterSlot::SlaveSh2 as u8)
            | (1 << MasterSlot::MasterDmac as u8)
            | (1 << MasterSlot::SlaveDmac as u8);
        const CART: u8 = PAIR | 0b0000_0111;
        const REQUIREMENTS: [(Resource, u8); 4] = [
            (Resource::Main, 0b0000_0111),
            (Resource::PairBus, PAIR),
            (Resource::Cartridge, CART),
            (Resource::Dreq, PAIR | 1),
        ];
        const DECLARED: [u8; Resource::COUNT] = {
            let mut rows = [0; Resource::COUNT];
            let mut i = 0;
            while i < REQUIREMENTS.len() {
                let (resource, required) = REQUIREMENTS[i];
                rows[resource as usize] = required;
                i += 1;
            }
            rows
        };
        const FAST: ResourceTable = ResourceTable {
            touchers: &DECLARED,
            influencers: [CART; MAX_MASTERS],
            global: false,
            ..EXACT
        };
        const fn omit(resource: Resource, master: u8) -> [u8; Resource::COUNT] {
            let mut rows = DECLARED;
            rows[resource as usize] &= !(1 << master);
            rows
        }

        assert!(EXACT.closed(7) && EXACT.covers(&REQUIREMENTS));
        assert!(FAST.closed(7) && FAST.covers(&REQUIREMENTS));

        for touchers in [
            &const { omit(Resource::PairBus, MasterSlot::MasterSh2 as u8) },
            &const { omit(Resource::Cartridge, MasterSlot::MasterSh2 as u8) },
            &const { omit(Resource::Dreq, MasterSlot::MasterDmac as u8) },
        ] {
            let missing = ResourceTable { touchers, ..FAST };
            assert!(missing.closed(7));
            assert!(!missing.covers(&REQUIREMENTS));
        }
        let mut missing_influencer = FAST;
        missing_influencer.influencers[3] &= !(1 << 5);
        assert!(!missing_influencer.closed(7));
        // Master 7 is not installed, and no touch set names it.
        let mut absent_influencer = FAST;
        absent_influencer.influencers[0] |= 1 << 7;
        assert!(!absent_influencer.closed(7));
        assert!(!FAST.closed(6));
        assert!(!FAST.closed(9));

        let mut counters = Counters::default();
        for (i, counter) in counters.masters.iter_mut().take(7).enumerate() {
            counter.steps = i as u64 + 1;
        }
        counters.buses[ArbiterId::Pair as usize].grants = 1;
        counters.buses[ArbiterId::Cartridge as usize].waits = 1;
        assert_eq!(counters.masters.map(|m| m.steps), [1, 2, 3, 4, 5, 6, 7, 0]);
        assert_eq!(counters.buses.map(|b| b.grants), [0, 0, 1, 0, 0, 0]);
        assert_eq!(counters.buses.map(|b| b.waits), [0, 0, 0, 1, 0, 0]);
    }
}
