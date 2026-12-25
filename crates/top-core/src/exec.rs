// SPDX-License-Identifier: MPL-2.0
use alloc::vec::Vec;
use core::{cmp::Ordering, num::NonZeroU32};

use top_bus::{
    Apply, Class, CycleReq, CycleStatus, Event, Flow, Observer, ProbeEvent, Reservation,
    work::{Serial, Workers},
};
use top_state::{HashCache, Scratch, Slot, StateError, Stateful, Synced, UndoRecord};
use top_time::{DomainId, DomainTimebase, Time, Timebase};

use crate::{
    MachineOwner,
    run::{StopPlan, StopWorkspace},
    x32cd::ids::{self, CD_SLOTS, LocalMaster},
};

#[cfg(test)]
pub(crate) use crate::scheduler_path::SchedulerPath;
// Families still name these through the kernel module.
pub(crate) use crate::contracts::{Resource, Storage};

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

/// Maximum number of masters representable by a resource mask.
pub const MAX_MASTERS: usize = u8::BITS as usize;

/// Maximum number of resource rows in a table.
pub const MAX_RESOURCES: usize = 24;

/// Row of the resource that every master touches under global scheduling.
pub const GLOBAL_ROW: u8 = 5;

/// Number of independent arbiters with their own counters.
pub const MAX_ARBITERS: usize = 6;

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
    pub(crate) serial_stream: bool,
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
        assert!(R > GLOBAL_ROW as usize && R <= MAX_RESOURCES);
        Self {
            touchers: &const { [master_mask(M); R] },
            influencers: [master_mask(M); MAX_MASTERS],
            global: true,
            serial_stream: false,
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
            serial_stream: false,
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

    /// Report observations in the board's serialized order, for boards that
    /// support it. This flag does not contribute to the fingerprint.
    #[must_use]
    pub const fn with_serial_stream(mut self, enabled: bool) -> Self {
        self.serial_stream = enabled;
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

    /// Mask of masters touching a resource row, or zero for an absent row.
    #[inline]
    #[must_use]
    pub const fn row(&self, resource: u8) -> u8 {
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
        if masters == 0 || masters > MAX_MASTERS || self.touchers.len() > MAX_RESOURCES {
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
        if exact && self.row(GLOBAL_ROW) != present {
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
}

/// How a master's instruction boundaries relate to commits at the same edge.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ProbeRules {
    /// A stop at an instruction cuts before a commit the same master made at
    /// that edge, such as the receipt of its own fetch. Replay then takes the
    /// commit again to reach the instruction.
    pub instruction_before_same_edge_commit: bool,
    /// Keep a committed instruction end that lies beyond the pass's horizon,
    /// even when the pass collects no matches.
    pub retain_forward_instruction_end: bool,
}

impl ProbeRules {
    /// A commit at the edge of a probe comes first.
    pub const ORDINARY: Self = Self {
        instruction_before_same_edge_commit: false,
        retain_forward_instruction_end: false,
    };
}

/// A statically assembled machine and its resource tables.
pub trait Composition: 'static {
    /// Board state governed by this composition.
    type Machine: Stateful;
    /// Development serial oracle uses the same one-step policy on every entry.
    #[doc(hidden)]
    const SINGLE_STEP: bool = false;
    /// Domain of the board's reference grid. Its tag is part of the saved
    /// format, so an existing composition keeps the one it has.
    const REFERENCE_DOMAIN: DomainId;
    /// Whether a profiled run reports the time spent saving its recovery state.
    const PROFILE_RECOVERY: bool = false;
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

    /// Whether a run of this machine can end in a device stop or a [`RunFault`].
    /// [`System::run_until`] checks this once before the run starts (never per
    /// instruction) and saves a recovery state when it returns `true` (or on an
    /// audit table).
    ///
    /// Without a recovery mark:
    /// - A [`RunFault`] returned from [`Self::run_interval`] cannot roll back
    ///   to a cut; the machine stays provisional and the run returns
    ///   [`RunOutcome::StateError`]`(`[`StateError::IncompatibleOption`]`(`[`UNDECLARED_FAULT`]`))`.
    /// - A stop raised through [`Execution::stop_device`] is kept at its own
    ///   cut and returns [`RunOutcome::DeviceStopped`]. Machines that cannot
    ///   save a recovery state during `Play` rely on this: a 32X with a Pro
    ///   cartridge accelerator returns `false` from `S32xProfile::device_can_stop`
    ///   because `state_refusal` is `Some`, while `admits` still allows `Play`
    ///   and `run_adapter` can still call `stop_device` on `Receiver::failed()`.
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

    /// Domain of a second oscillator whose masters announce boundaries on
    /// their own grid. It turns on [`JointReceipts`]. A composition has at most
    /// one: a board with more independent oscillators puts them on one grid.
    const SECOND_DOMAIN: Option<DomainId> = None;

    /// Order of two instants on the joint timebase of a composition with a
    /// [`Self::SECOND_DOMAIN`]. The comparison must be exact. Returns `None`
    /// when either instant is outside the timebase of this machine.
    fn joint_order(_machine: &Self::Machine, _a: Time, _b: Time) -> Option<Ordering> {
        None
    }

    /// Private switch of the observation bank that [`System::run_until`]
    /// installs for the Mega CD unit under the 32X. It may answer only when
    /// [`Self::SECOND_DOMAIN`] is declared. The migration step of ADR-0041
    /// that generalises live probes (step 7) folds it into the public door.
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
    /// Like [`Self::hooks`], but the hooks may borrow profiling state that
    /// the policy owns.
    fn run_hooks(&self) -> impl crate::profile::Hooks + '_ {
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
    /// Per-phase debugger output for one master in an exact, single-edge pass.
    /// The identifier is the one the policy's observer knows the master by.
    #[doc(hidden)]
    fn activity(&mut self, _master: u8) -> Option<&mut MasterActivity> {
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
    /// Who runs the render jobs of this run (ADR-0068 §3.1). A board asks for
    /// it through [`Execution::policy`] and never stores it.
    fn workers(&self) -> &dyn Workers {
        &Serial
    }
}

/// Keep the caller's observation and recovery policy while the development
/// board fixes its CPU budget. Shipping Play keeps its own monomorphization.
pub(crate) struct SingleStep<'a, X>(pub(crate) &'a mut X);

impl<'a, X: Exec> Exec for SingleStep<'a, X> {
    type Obs = X::Obs;
    const OBSERVED: bool = X::OBSERVED;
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
    fn hooks(&self) -> impl crate::profile::Hooks + use<'a, X> {
        self.0.hooks()
    }
    fn run_hooks(&self) -> impl crate::profile::Hooks + '_ {
        self.0.run_hooks()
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
    fn activity(&mut self, master: u8) -> Option<&mut MasterActivity> {
        self.0.activity(master)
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
    fn workers(&self) -> &dyn Workers {
        self.0.workers()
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

/// A policy, and who runs the render jobs of its runs (ADR-0068 §3.1).
///
/// A family with render jobs ships `WithWorkers<Play>` in place of [`Play`], so
/// that the number of shipped copies stays the same. That is UNVERIFIED until
/// the first such family (W2). A family without them keeps [`Play`].
///
/// A policy with [`Exec::OBSERVED`] and a run off the fast table use
/// [`Serial`], whatever this holds. The bytes are the same; only a debugger
/// could see the difference.
pub struct WithWorkers<'a, X> {
    /// The policy that makes every other decision.
    pub exec: X,
    pub workers: &'a dyn Workers,
}

impl<'a, X: Exec> Exec for WithWorkers<'a, X> {
    type Obs = X::Obs;
    const OBSERVED: bool = X::OBSERVED;
    const STEPPED: bool = X::STEPPED;
    const COUNTED: bool = X::COUNTED;

    fn steps(&self) -> NonZeroU32 {
        self.exec.steps()
    }
    fn table_kind(&self) -> TableKind {
        self.exec.table_kind()
    }
    fn calendar_policy_id(&self) -> Option<core::any::TypeId> {
        self.exec.calendar_policy_id()
    }
    fn wants_pc_registers(&self, master: u8, pc: u32) -> bool {
        self.exec.wants_pc_registers(master, pc)
    }
    fn hooks(&self) -> impl crate::profile::Hooks + use<'a, X> {
        self.exec.hooks()
    }
    fn run_hooks(&self) -> impl crate::profile::Hooks + '_ {
        self.exec.run_hooks()
    }
    fn md_device_hooks(&self) -> impl crate::profile::Hooks + '_ {
        self.exec.md_device_hooks()
    }
    fn md_hooks(
        &self,
        cause: impl FnOnce() -> top_bus::observe::Cause,
    ) -> impl crate::profile::Hooks + '_ {
        self.exec.md_hooks(cause)
    }
    fn activity(&mut self, master: u8) -> Option<&mut MasterActivity> {
        self.exec.activity(master)
    }
    fn counters(&mut self) -> Option<&mut Counters> {
        self.exec.counters()
    }
    fn observer(&mut self) -> Option<&mut X::Obs> {
        self.exec.observer()
    }
    fn stopping(&self) -> bool {
        self.exec.stopping()
    }
    fn resumed(&self, event: &ProbeEvent) -> bool {
        self.exec.resumed(event)
    }
    fn resume_set(&self) -> Option<&ResumeSet> {
        self.exec.resume_set()
    }
    fn workers(&self) -> &dyn Workers {
        if X::OBSERVED || self.exec.table_kind() != TableKind::Fast {
            return &Serial;
        }
        self.workers
    }
    #[cfg(test)]
    #[allow(private_interfaces)]
    fn path_hit(&self, path: SchedulerPath) {
        self.exec.path_hit(path);
    }
    #[cfg(feature = "x32-bench")]
    const STRUCTURAL: bool = X::STRUCTURAL;
    #[cfg(feature = "x32-bench")]
    fn structural(&self, record: crate::structural::Record) {
        self.exec.structural(record);
    }
    #[cfg(feature = "serial-measurement")]
    const MEASURE: bool = X::MEASURE;
    #[cfg(feature = "serial-measurement")]
    fn measurement(&mut self, value: crate::measurement::Measurement) {
        self.exec.measurement(value);
    }
    #[cfg(feature = "serial-measurement")]
    fn measurement_frame(&mut self, value: crate::measurement::FrameBoundary) {
        self.exec.measurement_frame(value);
    }
    #[cfg(feature = "serial-measurement")]
    fn cd_measurement(&mut self, at: Time, work: crate::measurement::CdWork) {
        self.exec.cd_measurement(at, work);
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
        TappedHooks(&self.obs, self.hooks)
    }
    fn md_hooks(
        &self,
        _: impl FnOnce() -> top_bus::observe::Cause,
    ) -> impl crate::profile::Hooks + '_ {
        TappedHooks(&self.obs, self.hooks)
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
    pub buses: [BusCounters; MAX_ARBITERS],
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
    profile: Option<crate::profile::InspectProfile>,
}

impl<O: Observer> Inspect<O> {
    /// Attach host profiling to the runs made by `run`, using the same observer
    /// and scheduler specialization as an unprofiled inspection. Only a board
    /// that reports through [`Exec::run_hooks`] is measured.
    pub fn with_profiling<R>(
        &mut self,
        callbacks: Option<crate::profile::Callbacks>,
        run: impl FnOnce(&mut Self) -> R,
    ) -> R {
        let save = core::mem::replace(
            &mut self.profile,
            callbacks.map(crate::profile::InspectProfile::new),
        );
        let result = run(self);
        if let Some(profile) = core::mem::replace(&mut self.profile, save) {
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
            profile: self.profile.take(),
        };
        let result = run(&mut wrapped);
        self.resume = wrapped.resume;
        self.counters = wrapped.counters;
        self.future = wrapped.future;
        self.history = wrapped.history;
        self.profile = wrapped.profile;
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
            profile: None,
            counters: Counters {
                masters: [MasterCounters::EMPTY; MAX_MASTERS],
                buses: [BusCounters {
                    grants: 0,
                    waits: 0,
                }; MAX_ARBITERS],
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

/// Device telemetry goes to the presentation observer, and scopes and work to
/// the installed profiler. `()` hooks erase the profiler's half.
struct TappedHooks<'a, O, H>(&'a O, H);
impl<O, H: Copy> Copy for TappedHooks<'_, O, H> {}
impl<O, H: Copy> Clone for TappedHooks<'_, O, H> {
    fn clone(&self) -> Self {
        *self
    }
}
impl<O: Observer, H: crate::profile::Hooks> crate::profile::Hooks for TappedHooks<'_, O, H> {
    type Guard = H::Guard;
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
    fn fact(self, fact: top_bus::observe::ObservationFact) {
        self.0.md_fact(fact);
    }
    fn work(self, stage: crate::profile::Stage, count: u64) {
        self.1.work(stage, count);
    }
    fn scope(self, stage: crate::profile::Stage) -> Self::Guard {
        self.1.scope(stage)
    }
    fn inclusive_scope(self, stage: crate::profile::Stage) -> Self::Guard {
        self.1.inclusive_scope(stage)
    }
}

impl<O: Observer> Exec for Inspect<O> {
    fn run_hooks(&self) -> impl crate::profile::Hooks + '_ {
        crate::profile::InspectHooks(self.profile.as_ref())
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
    pub storage: StorageId,
    pub master: u8,
    pub missing: AuditDeclaration,
}

/// A storage declared by a board: its application stream and the resource row
/// that guards it.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct StorageId {
    pub stream: u16,
    pub resource: u8,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum AuditDeclaration {
    Toucher,
    Influencer(u8),
    /// Resource row whose witness is missing.
    Witness(u8),
    ForeignAccess,
    OpenStorage,
    InvalidReservation,
    Drive,
    DecodeInput,
    Deadline,
    StartFrontier {
        pass: u64,
        floor: u64,
    },
    ChangeFloor {
        input: u8,
        pass: u64,
        floor: u64,
    },
    SemanticDeadline {
        pass: u64,
        floor: u64,
    },
}

/// Reason inside [`StateError::IncompatibleOption`] when a run ended with a
/// [`RunFault`] and the composition does not declare
/// [`Composition::device_can_stop`]. The machine stays inside the unfinished
/// run: it refuses to run or save until a state is restored. The observer and
/// the counters keep what the unfinished run recorded.
pub const UNDECLARED_FAULT: &str = "Composition::device_can_stop is not declared";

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

    /// Whether a joint history keeps this boundary at a cut. `order` compares
    /// its instant with the cut. At the cut a handler entry stays, because the
    /// handler has not run, and an instruction end is consumed.
    const fn stays(&self, order: Ordering) -> bool {
        match order {
            Ordering::Greater => true,
            Ordering::Equal => self.handler.is_some(),
            Ordering::Less => false,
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
///
/// [`Self::hit`] and [`Self::handler_fact`] serve loops that match the
/// announcements themselves.
#[derive(Clone, Copy)]
pub struct Receipt(Boundary);

impl Receipt {
    /// Announced instant, in the domain of the clock that announced it.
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

    /// Stop candidate for an observer that matched this announcement. Its cut
    /// is the announced instant.
    #[must_use]
    pub fn hit<R>(self, reason: R) -> Hit<R> {
        self.0.hit(reason)
    }

    /// Observation fact of an announced handler entry. Returns `None` for an
    /// instruction end and for a master without a CPU source.
    #[must_use]
    pub fn handler_fact(self) -> Option<top_bus::observe::ObservationFact> {
        self.0.handler_fact()
    }
}

/// Proposed receipt and interrupt context from a finished pass.
pub struct ReceiptUpdate {
    domain: DomainId,
    boundaries: Boundaries,
    irq_at: [Option<Time>; MAX_MASTERS],
}

impl ReceiptUpdate {
    /// When this master last accepted an interrupt, as the pass left it. The
    /// instant can come from an earlier pass whose receipts this pass started
    /// from. Returns `None` when a matched handler entry or a reset has consumed
    /// it, and for a master outside [`MAX_MASTERS`].
    #[must_use]
    pub fn interrupt_acceptance(&self, master: u8) -> Option<Time> {
        self.irq_at.get(usize::from(master)).copied().flatten()
    }
}

/// Accepted boundary history for a composition with a single reference domain.
/// Keep it with the current machine history and clear it on history replacement.
/// The [`run`](crate::run) module explains when to keep one and when to use the
/// history of the system.
#[derive(Clone, Default)]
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

    /// Whether an instruction end of this master is still announced. Returns
    /// `false` for a master outside [`MAX_MASTERS`].
    #[must_use]
    pub fn instruction_end_announced(&self, master: u8) -> bool {
        self.boundaries
            .get(usize::from(master) * 2)
            .is_some_and(Option::is_some)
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

/// Local slots available to the masters of a second reference domain.
pub const MAX_SECOND_MASTERS: usize = 3;

const _: () = assert!(CD_SLOTS <= MAX_SECOND_MASTERS);

/// Accepted boundary history of a composition with a
/// [`Composition::SECOND_DOMAIN`]: the receipts of the reference domain and
/// those of the second one, retained at one cut.
///
/// Take it with [`System::joint_receipts`], lend it to each pass with
/// [`Execution::with_joint_matches`], update it with [`Self::accept`] and
/// publish it with
/// [`MachineAccess::accept_joint_receipts`](crate::MachineAccess::accept_joint_receipts).
#[derive(Clone)]
pub struct JointReceipts {
    reference: Receipts,
    second: SecondHistory,
    epoch: u64,
    cut: Time,
}

impl JointReceipts {
    /// Receipts of the reference domain alone.
    #[must_use]
    pub const fn reference(&self) -> &Receipts {
        &self.reference
    }

    /// View the retained announcements of both domains.
    ///
    /// They are not in time order: those of the reference domain come first,
    /// whatever their instants. A caller that needs the earliest one compares
    /// them with [`Composition::joint_order`].
    pub fn announcements(&self) -> impl Iterator<Item = Receipt> + '_ {
        self.reference.announcements().chain(
            self.second
                .boundaries
                .iter()
                .flatten()
                .flatten()
                .copied()
                .map(Receipt),
        )
    }

    /// Whether an instruction end of this slot of the second domain is still
    /// announced. Returns `false` for a slot outside [`MAX_SECOND_MASTERS`].
    #[must_use]
    pub fn second_instruction_end_announced(&self, slot: u8) -> bool {
        self.second
            .boundaries
            .get(usize::from(slot))
            .is_some_and(|[end, _]| end.is_some())
    }

    /// Accept the updates of the pass that started from these receipts and
    /// whose machine prefix, up to the exclusive `cut`, was retained. The cut
    /// can be in either domain.
    ///
    /// An announcement after the cut stays. At the cut a handler entry stays,
    /// because the handler has not run, and an instruction end is consumed.
    ///
    /// Returns `false` and changes nothing when the composition has no second
    /// domain, when an update is from another domain, or when
    /// [`Composition::joint_order`] does not know the cut or an announcement.
    #[must_use]
    pub fn accept<C: Composition>(
        &mut self,
        machine: &C::Machine,
        reference: &ReceiptUpdate,
        second: &SecondReceiptUpdate,
        cut: Time,
    ) -> bool {
        if C::SECOND_DOMAIN.is_none()
            || second.domain != C::SECOND_DOMAIN
            || reference.domain != C::reference_domain(machine)
            || self.reference.domain != Some(reference.domain)
            || C::joint_order(machine, cut, cut).is_none()
        {
            return false;
        }
        // `None` refuses the update. Both histories are complete before either
        // is stored.
        let retain = |slot: &mut Option<Boundary>| {
            if let Some(boundary) = *slot
                && !boundary.stays(C::joint_order(machine, boundary.at, cut)?)
            {
                *slot = None;
            }
            Some(())
        };
        let mut boundaries = self.reference.boundaries;
        for (old, new) in boundaries.iter_mut().zip(&reference.boundaries) {
            *old = new.or(*old);
        }
        let mut history = second.history;
        if boundaries
            .iter_mut()
            .chain(history.boundaries.iter_mut().flatten())
            .try_for_each(retain)
            .is_none()
        {
            return false;
        }
        self.reference.boundaries = boundaries;
        self.reference.irq_at = reference.irq_at;
        self.second = history;
        self.cut = cut;
        true
    }
}

/// Proposed receipts of the second reference domain from a finished pass. They
/// include those the pass started from.
pub struct SecondReceiptUpdate {
    domain: Option<DomainId>,
    history: SecondHistory,
}

/// Observations of a finished pass on two reference domains.
pub struct JointReport<R> {
    /// Report of the pass, with the receipt update of the reference domain.
    pub pass: PassReport<R>,
    /// Receipt update of the second domain.
    pub second: SecondReceiptUpdate,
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
}

impl<'a, X: Exec> Execution<'a, X> {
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

    fn seed_cd(&mut self, history: &SecondHistory) {
        self.cd.as_mut().expect("combined observation bank").history = *history;
    }

    /// Drop hits whose cut is before the domain-qualified entry of the pass.
    pub(crate) fn bound_cd(&mut self, from: Time) {
        self.cd.as_mut().expect("combined observation bank").from = Some(from);
    }

    fn seed_cd_for<C: Composition>(&mut self, machine: &C::Machine, history: &SecondHistory) {
        if X::STEPPED
            && let Some((timebase, reverse)) = C::cd_observation_clock(machine)
        {
            self.install_cd(timebase, reverse);
            self.seed_cd(history);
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

    pub(crate) fn retain_forward_boundary(&mut self, master: u8, at: u64) {
        if self.pass == Pass::Run && self.combined_boundary_horizon().is_some_and(|h| at > h) {
            self.boundaries[usize::from(master) * 2] =
                Some(Boundary::with_time(master, self.time(at), None, None));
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
        self = self.with_observer_matches(from, pass, receipts);
        self.with_exact_matches();
        self
    }

    /// Configure stop collection for a loop with its own tie pass.
    ///
    /// [`Self::with_rule_matches`] matches a resumed probe against every rule
    /// in private, rewinds the observer and then publishes it as resumed. This
    /// form skips that private match: the observer sees a resumed probe once,
    /// with `resumed = true`, and decides which rules still match. Rules the
    /// resume set waives for the site are removed in both forms.
    ///
    /// Use [`Self::with_rule_matches`] when observers ignore resumed probes and
    /// a rule added at the cut must still match. Use this form when the loop
    /// finds the other rules of the cut in its own tie pass.
    #[must_use]
    pub fn with_observer_matches<R>(mut self, from: u64, pass: Pass, receipts: &Receipts) -> Self
    where
        X::Obs: Observer<Reason = Vec<RuleMatch<R>>>,
    {
        self.from = from;
        self.pass = pass;
        if receipts.domain == Some(self.domain) {
            self.irq_at = receipts.irq_at;
        }
        self.with_matches();
        self
    }

    /// Configure stop collection as [`Self::with_rule_matches`] does, for a
    /// composition with a [`Composition::SECOND_DOMAIN`]. The pass then also
    /// carries the announcements of the second domain; end it with
    /// [`Self::finish_joint`].
    ///
    /// `from` is the entry edge in the reference domain. [`Pass::Armed`] does
    /// not lower the scheduler target here, because an edge of one domain cannot
    /// bound the other. The loop scans, picks its cut with
    /// [`Composition::joint_order`] and replays up to it.
    ///
    /// The observer is not offered the live probes of the second domain. The
    /// composition matches those itself.
    #[must_use]
    pub fn with_joint_matches<C: Composition, R>(
        mut self,
        from: u64,
        pass: Pass,
        receipts: &JointReceipts,
    ) -> Self
    where
        X::Obs: Observer<Reason = Vec<RuleMatch<R>>> + Rewind,
    {
        self = self.with_rule_matches(from, pass, &receipts.reference);
        if let Some(domain) = C::SECOND_DOMAIN {
            if self.cd.is_none() {
                // Only the Mega CD unit's probes and entry cut read the
                // timebase, and that unit installs the bank with its own.
                self.install_cd(DomainTimebase::new(top_time::Epoch::NTSC_CD), false);
            }
            self.seed_cd(&receipts.second);
            if let Some(bank) = &mut self.cd {
                bank.domain = domain;
            }
        }
        self
    }

    /// Finish a pass set up by [`Self::with_joint_matches`] and return its
    /// report with the receipt updates of both domains.
    #[must_use]
    pub fn finish_joint(mut self) -> JointReport<Reason<X>> {
        let second = self.cd.take().map_or(
            SecondReceiptUpdate {
                domain: None,
                history: SecondHistory::EMPTY,
            },
            |bank| SecondReceiptUpdate {
                domain: Some(bank.domain),
                history: bank.history,
            },
        );
        JointReport {
            pass: self.finish(),
            second,
        }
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
        Self::new_reference(exec, Time::md(target), table)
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

impl<X: Exec> Execution<'_, X> {
    #[cfg(test)]
    pub(crate) fn path_hit(&self, path: SchedulerPath) {
        self.exec.path_hit(path);
    }

    /// Run from `from` with a temporarily reduced scheduler target. Unlike
    /// [`Self::with_window`], a recorded fault becomes the enclosing target even
    /// when it lies beyond it, so masters that ran ahead stop at the fault.
    #[inline]
    pub fn fault_window(&mut self, from: u64, limit: u64, run: impl FnOnce(&mut Self, u64)) {
        let target = self.target;
        self.target = limit.min(target);
        run(self, from);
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

    pub(crate) fn serial_stream(&self) -> bool {
        X::OBSERVED && self.table.serial_stream
    }

    /// Device fault recorded so far in this pass, if any.
    #[inline]
    #[must_use]
    pub const fn device_stop(&self) -> Option<DeviceStop> {
        self.device_stop
    }

    /// Retain an instruction end, or a handler entry when `handler_pc` is set,
    /// that a commit announced beyond this pass. It is not probed now. It
    /// reaches the pass's [`ReceiptUpdate`] with the master's current interrupt
    /// acceptance instant and replaces the master's previous announcement of
    /// the same kind.
    ///
    /// `at` is an edge of the execution's reference domain. A board with
    /// another clock converts it first.
    ///
    /// # Panics
    /// Panics if `master` is outside [`MAX_MASTERS`].
    #[inline]
    pub fn announce_boundary(&mut self, master: u8, at: u64, handler_pc: Option<u32>) {
        debug_assert!(usize::from(master) < MAX_MASTERS);
        let slot = usize::from(master);
        self.boundaries[slot * 2 + usize::from(handler_pc.is_some())] = Some(Boundary::with_time(
            master,
            self.time(at),
            handler_pc,
            self.irq_at[slot],
        ));
    }

    /// Record when a master accepted the interrupt it is entering, or clear it.
    /// Later handler entries of that master report the instant, also in later
    /// passes that start from this pass's receipts.
    ///
    /// `accepted` is an edge of the execution's reference domain.
    ///
    /// # Panics
    /// Panics if `master` is outside [`MAX_MASTERS`].
    #[inline]
    pub fn set_interrupt_acceptance(&mut self, master: u8, accepted: Option<u64>) {
        debug_assert!(usize::from(master) < MAX_MASTERS);
        self.irq_at[usize::from(master)] = accepted.map(|edge| self.time(edge));
    }

    /// Drop what a master announced in this pass, with its interrupt acceptance
    /// instant. Use it when a reset cancels the instruction. Announcements
    /// accepted from earlier passes stay in the receipt history.
    ///
    /// # Panics
    /// Panics if `master` is outside [`MAX_MASTERS`].
    #[inline]
    pub fn forget_announcements(&mut self, master: u8) {
        debug_assert!(usize::from(master) < MAX_MASTERS);
        let slot = usize::from(master);
        self.boundaries[slot * 2..slot * 2 + 2].fill(None);
        self.irq_at[slot] = None;
    }

    /// Announce a boundary of a master that runs on the second domain, like
    /// [`Self::announce_boundary`]. `slot` is its local slot in the history,
    /// `master` the ID that observers see and `at` an edge of the second domain.
    ///
    /// Returns `false` and records nothing for a slot outside
    /// [`MAX_SECOND_MASTERS`], or when [`Self::with_joint_matches`] did not
    /// set up a second domain.
    #[must_use]
    pub fn announce_second_boundary(
        &mut self,
        slot: u8,
        master: u8,
        at: u64,
        handler_pc: Option<u32>,
    ) -> bool {
        let slot = usize::from(slot);
        let Some(bank) = self.cd.as_mut().filter(|_| slot < MAX_SECOND_MASTERS) else {
            return false;
        };
        bank.history.boundaries[slot][usize::from(handler_pc.is_some())] =
            Some(Boundary::with_time(
                master,
                Time {
                    domain: bank.domain,
                    edge: at,
                },
                handler_pc,
                bank.history.irq_at[slot],
            ));
        true
    }

    /// Record when a master of the second domain accepted the interrupt it is
    /// entering, or clear it, like [`Self::set_interrupt_acceptance`].
    /// `accepted` is an edge of the second domain.
    ///
    /// Returns `false` and records nothing in the cases of
    /// [`Self::announce_second_boundary`].
    #[must_use]
    pub fn set_second_interrupt_acceptance(&mut self, slot: u8, accepted: Option<u64>) -> bool {
        let slot = usize::from(slot);
        let Some(bank) = self.cd.as_mut().filter(|_| slot < MAX_SECOND_MASTERS) else {
            return false;
        };
        bank.history.irq_at[slot] = accepted.map(|edge| Time {
            domain: bank.domain,
            edge,
        });
        true
    }

    /// Record a device fault from `source` and lower the stop bound to its edge.
    ///
    /// In [`System::run_until`], a run with a recovery mark replays the prefix
    /// before `at` and rolls back if an earlier stop or fault appears. A run
    /// without a recovery mark commits `at` and returns
    /// [`RunOutcome::DeviceStopped`] directly; this keeps live `Play` stops
    /// working on machines that cannot save a recovery state (such as a 32X
    /// with a Pro cartridge accelerator, where `state_refusal` is `Some` and
    /// `device_can_stop` returns `false`, yet `run_adapter` may still call
    /// `stop_device` on `Receiver::failed()`).
    #[inline]
    pub fn stop_device(&mut self, at: u64, source: top_bus::SourceId, error: top_bus::DeviceError) {
        self.stop_at = self.stop_at.min(at);
        self.device_stop = Some(DeviceStop {
            at: self.time(at),
            source,
            error,
        });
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
        storage: impl Into<StorageId>,
        master: u8,
        edge: u64,
        missing: AuditDeclaration,
    ) {
        if self.audit() && self.audit_error.is_none() {
            self.audit_error = Some(AuditError {
                at: self.time(edge),
                storage: storage.into(),
                master,
                missing,
            });
        }
    }

    pub(crate) fn storage(
        &mut self,
        storage: impl Into<StorageId>,
        req: &CycleReq,
        class: Class,
        edge: u64,
        peers: u8,
        (sampled, status): (u32, CycleStatus),
    ) {
        let storage = storage.into();
        let at = self.time(edge);
        if self.audit_error.is_none() {
            let missing = if self.table.row(storage.resource) & (1 << req.master) == 0 {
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
            storage.stream,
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

    /// Lend the presentation observer to `f` (ADR-0044). Unlike
    /// [`Self::observe`] this also reaches the observer of [`Tapped`], whose
    /// `OBSERVED` is false. The caller guards the call with the subscription
    /// constant it serves (`X::Obs::DRAW_LIST`), so that it folds away under
    /// [`Play`].
    #[inline]
    pub fn present<T>(&mut self, f: impl FnOnce(&mut X::Obs) -> T) -> Option<T> {
        self.exec.observer().map(f)
    }

    /// Lend the enabled observer to `f`, for a board-specific notification.
    /// Returns `None` without calling `f` when the policy has no observer.
    #[inline]
    pub fn observe<T>(&mut self, f: impl FnOnce(&mut X::Obs) -> T) -> Option<T> {
        if X::OBSERVED {
            self.exec.observer().map(f)
        } else {
            None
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
        self.probe_with_rules(event, commit, ProbeRules::ORDINARY);
    }

    /// Deliver a probe for a master with its own boundary rules. Pass constant
    /// rules: master numbers are local to a board, so the kernel cannot infer
    /// them from the event.
    ///
    /// # Panics
    /// Panics during match collection if the probe master is outside [`MAX_MASTERS`].
    #[allow(clippy::inline_always)] // Fold the constant rules at each CPU probe site.
    #[inline(always)]
    pub fn probe_with_rules(&mut self, event: &ProbeEvent, commit: Option<u64>, rules: ProbeRules) {
        if X::OBSERVED {
            self.probe_using::<false>(event, commit, rules, |obs, resumed, exact, _| {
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
        self.probe_using::<true>(
            event,
            commit,
            ProbeRules::ORDINARY,
            |obs, resumed, _, waived| probe(obs, resumed, waived),
        );
    }

    /// Submit a board-generated hit to a pass with rule matching enabled.
    /// Ignores invalid masters, foreign domains and cuts before the observation.
    /// Only hits at their own cut can remain pending and receive resume waivers.
    pub fn insert_hit<R>(&mut self, mut hit: Hit<Vec<RuleMatch<R>>>)
    where
        X::Obs: Observer<Reason = Vec<RuleMatch<R>>>,
    {
        if hit.reason.is_empty() || !self.accepts_hit(&hit) {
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

    /// Whether this pass collects stop matches. A board can skip a matching
    /// callback that has no other effect when it does not.
    #[inline]
    #[must_use]
    pub fn matching(&self) -> bool {
        X::OBSERVED && self.filter.is_some()
    }

    /// Submit a hit the observer has already matched. It lowers the cut like
    /// any other hit, and the resume set never waives it. Ignores invalid
    /// masters, foreign domains and cuts before the observation.
    pub fn submit_hit(&mut self, hit: Hit<Reason<X>>) {
        if self.accepts_hit(&hit) {
            self.collect_hit(hit, false);
        }
    }

    fn accepts_hit(&self, hit: &Hit<Reason<X>>) -> bool {
        self.filter.is_some()
            && hit.at.domain == self.domain
            && hit.cut.domain == self.domain
            && hit.cut.edge >= hit.at.edge
            && !matches!(hit.source, top_bus::SourceId::Master(id) if usize::from(id) >= MAX_MASTERS)
    }

    #[allow(clippy::inline_always)] // Preserve the compile-time unobserved path.
    #[inline(always)]
    fn probe_using<const CONTEXTUAL: bool>(
        &mut self,
        event: &ProbeEvent,
        commit: Option<u64>,
        rules: ProbeRules,
        probe: impl FnOnce(
            &mut X::Obs,
            bool,
            Option<ExactProbe<X::Obs, Reason<X>>>,
            &[u64],
        ) -> Flow<Reason<X>>,
    ) {
        if X::OBSERVED {
            if self.filter.is_none() {
                if rules.retain_forward_instruction_end
                    && commit.is_some()
                    && let ProbeEvent::InsnEnd { master, at } = *event
                {
                    self.retain_forward_boundary(master, at);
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
            let before_commit = rules.instruction_before_same_edge_commit
                && matches!(event, ProbeEvent::Insn { .. });
            let shared = !before_commit && self.last_commit[usize::from(master)] == at.edge;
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
    domain: DomainId,
    timebase: DomainTimebase,
    table: &'static ResourceTable,
    reverse: bool,
    masters: [CdMasterHistory; MAX_SECOND_MASTERS],
    history: SecondHistory,
    from: Option<Time>,
}

struct CdMasterHistory {
    counters: MasterCounters,
    last_commit: Option<u64>,
    ordinals: [(u64, u64); 7],
}

/// Announcements and interrupt context of the masters of a second domain.
#[derive(Clone, Copy)]
pub(crate) struct SecondHistory {
    pub(crate) boundaries: [[Option<Boundary>; 2]; MAX_SECOND_MASTERS],
    irq_at: [Option<Time>; MAX_SECOND_MASTERS],
}

impl SecondHistory {
    const EMPTY: Self = Self {
        boundaries: [[None; 2]; MAX_SECOND_MASTERS],
        irq_at: [None; MAX_SECOND_MASTERS],
    };
}

impl CdObservations {
    pub(crate) const fn new(timebase: DomainTimebase, kind: TableKind, reverse: bool) -> Self {
        Self {
            domain: DomainId::Cd,
            timebase,
            table: ids::tables(kind).1,
            reverse,
            history: SecondHistory::EMPTY,
            from: None,
            masters: [const {
                CdMasterHistory {
                    counters: MasterCounters::EMPTY,
                    last_commit: None,
                    ordinals: [(u64::MAX, 0); 7],
                }
            }; MAX_SECOND_MASTERS],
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
                        storage: storage.into(),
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
                self.0
                    .probe_with_rules(event, None, crate::mcd::SUB_PROBE_RULES);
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
    pub(crate) cd: SecondHistory,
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
            cd: SecondHistory::EMPTY,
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

    /// Accept the announcements of a run without an observation bank. Such a
    /// run announces nothing in the second domain, but it consumes what an
    /// earlier stoppable run left there. `reference_cut` is the cut on the
    /// reference grid.
    #[inline]
    fn retain_plain<C: Composition, X: Exec>(
        &mut self,
        machine: &C::Machine,
        run: &Execution<'_, X>,
        reference_cut: Time,
        cut: Time,
    ) {
        if C::SECOND_DOMAIN.is_some() {
            self.retain_joint(run, |b| {
                // The timebase of a machine is fixed, so an instant outside it
                // is owed to nobody.
                C::joint_order(machine, b.at, cut).is_some_and(|order| b.stays(order))
            });
        } else {
            self.retain(&run.boundaries, run.irq_at, reference_cut);
        }
    }

    fn retain_exact<C: Composition, X: Exec>(
        &mut self,
        machine: &C::Machine,
        run: &Execution<'_, X>,
        cut: Time,
    ) {
        if let Some(cd) = &run.cd {
            self.cd = cd.history;
            self.retain_joint(run, |b| b.stays(cd.timebase.cmp(b.at, cut)));
        } else {
            self.retain_plain::<C, X>(machine, run, run.time(run.target), cut);
        }
    }

    /// Merge the reference announcements of a run, then filter both histories.
    fn retain_joint<X: Exec>(&mut self, run: &Execution<'_, X>, keep: impl Fn(&Boundary) -> bool) {
        for (old, new) in self.boundaries.iter_mut().zip(&run.boundaries) {
            *old = new.or(*old).filter(&keep);
        }
        for b in self.cd.boundaries.iter_mut().flatten() {
            *b = b.filter(&keep);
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

    /// Copy of the receipts accepted at the published cut, in the reference
    /// domain. Empty when they belong to an older debug epoch.
    ///
    /// [`System::run_until`] keeps its announcements here. A composition that
    /// uses it starts each stoppable run from this copy and publishes the
    /// result with
    /// [`MachineAccess::accept_receipts`](crate::MachineAccess::accept_receipts).
    /// A composition that never calls `run_until` may hold its own [`Receipts`]
    /// instead. Never use both for the same machine. A composition with a
    /// [`Composition::SECOND_DOMAIN`] uses [`Self::joint_receipts`].
    #[must_use]
    pub fn receipts(&self) -> Receipts {
        let mut receipts = Receipts::new();
        receipts.domain = Some(C::reference_domain(&self.machine.sys));
        if self.receipts.epoch == self.debug_epoch {
            receipts.boundaries = self.receipts.boundaries;
            receipts.irq_at = self.receipts.irq_at;
        }
        receipts
    }

    /// Copy of the receipts accepted at the published cut in both reference
    /// domains. Empty when they belong to an older debug epoch. Without a
    /// [`Composition::SECOND_DOMAIN`] the second history is always empty.
    ///
    /// Publish the result of a stoppable run with
    /// [`MachineAccess::accept_joint_receipts`](crate::MachineAccess::accept_joint_receipts).
    #[must_use]
    pub fn joint_receipts(&self) -> JointReceipts {
        JointReceipts {
            reference: self.receipts(),
            second: if self.receipts.epoch == self.debug_epoch {
                self.receipts.cd
            } else {
                SecondHistory::EMPTY
            },
            epoch: self.debug_epoch,
            cut: self.cut(),
        }
    }

    pub(crate) fn accept_joint_receipts(&mut self, receipts: &JointReceipts) -> bool {
        if self.machine.canonical().is_err()
            || C::SECOND_DOMAIN.is_none()
            || receipts.epoch != self.debug_epoch
            || C::joint_order(&self.machine.sys, receipts.cut, self.cut()) != Some(Ordering::Equal)
        {
            return false;
        }
        self.receipts = BoundaryHistory {
            epoch: receipts.epoch,
            cd: receipts.second,
            boundaries: receipts.reference.boundaries,
            irq_at: receipts.reference.irq_at,
        };
        true
    }

    pub(crate) fn accept_receipts(&mut self, update: &ReceiptUpdate) -> bool {
        let cut = self.cut();
        if self.machine.canonical().is_err()
            || update.domain != cut.domain
            || C::SECOND_DOMAIN.is_some()
        {
            return false;
        }
        self.validate_receipts();
        self.receipts.retain(&update.boundaries, update.irq_at, cut);
        true
    }

    pub(crate) fn validate_receipts(&mut self) {
        if self.receipts.epoch != self.debug_epoch {
            self.receipts = BoundaryHistory::new(self.debug_epoch);
        }
    }

    /// Advance to an exclusive target with the session's recovery workspace.
    ///
    /// If [`Composition::run_interval`] returns a [`RunFault`] without a
    /// recovery mark (when [`Composition::device_can_stop`] returned `false`
    /// and the table is not an audit table), the machine stays provisional and
    /// this returns
    /// [`RunOutcome::StateError`]`(`[`StateError::IncompatibleOption`]`(`[`UNDECLARED_FAULT`]`))`.
    /// A stop raised through [`Execution::stop_device`] replays to its prefix
    /// when a recovery mark exists, or commits the stop's own cut and returns
    /// [`RunOutcome::DeviceStopped`] when no mark exists (for machines that
    /// cannot save a recovery state during `Play`).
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
        let Some((reference_from, reference_target)) =
            C::reference_bounds(&self.machine.sys, from, target)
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
        debug_assert!(
            C::SECOND_DOMAIN.is_some() || C::cd_observation_clock(&self.machine.sys).is_none()
        );
        self.validate_receipts();
        let mut run = Execution::new_reference(
            exec,
            Time {
                domain: C::reference_domain(&self.machine.sys),
                edge: reference_target,
            },
            table,
        );
        run.irq_at = self.receipts.irq_at;
        run.seed_cd_for::<C>(&self.machine.sys, &self.receipts.cd);
        self.machine.begin_provisional();
        if let Err((cut, fault)) =
            C::run_interval(&mut self.machine.sys, &mut run, reference_from, target)
        {
            let Some(mark) = &mark else {
                return RunOutcome::StateError(StateError::IncompatibleOption(UNDECLARED_FAULT));
            };
            return match self.retain_fault_prefix(
                &mut run,
                recovery,
                mark,
                (from, reference_from),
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
                (from, reference_from),
                stop,
            );
        }
        if X::STEPPED && run.cd.is_some() {
            self.receipts
                .retain_exact::<C, X>(&self.machine.sys, &run, target);
        } else {
            self.receipts.retain_plain::<C, X>(
                &self.machine.sys,
                &run,
                run.time(reference_target),
                target,
            );
        }
        self.machine.set_cut(target);
        RunOutcome::Reached(target)
    }

    /// Finalise a run that called [`Execution::stop_device`].
    ///
    /// With a recovery mark, replay rolls back to `recovery` and shrinks `cut`
    /// until the prefix completes without an earlier stop or fault. Without a
    /// mark, keep the stop at its own cut and return
    /// [`RunOutcome::DeviceStopped`] rather than [`UNDECLARED_FAULT`]: a
    /// machine that cannot save a recovery state in `Play` still needs this
    /// path. Specifically, on a 32X with a Pro cartridge accelerator
    /// (`orfx` / `cartfx-hur` / `live-m92`), `S32xProfile::state_refusal`
    /// returns `Some`, `device_can_stop` returns `false`, and `admits` still
    /// permits `Play` (`!X::STEPPED && kind == TableKind::Fast`); `run_serial`
    /// enters `run_adapter` (`GRID == true`), which calls `exec.stop_device`
    /// (`driver.rs:1375`, `1407`, `3447`) if `Receiver::push` overflows its
    /// queue (`CAPACITY = 64`).
    fn retain_device_stop<X: Exec>(
        &mut self,
        run: &mut Execution<'_, X>,
        recovery: &mut Slot<C::Machine>,
        mark: Option<&RunMark<<X::Obs as Rewind>::Mark>>,
        (from, reference_from): (Time, u64),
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
                    C::run_interval(&mut self.machine.sys, &mut retained, reference_from, cut)
                {
                    return match self.retain_fault_prefix(
                        run,
                        recovery,
                        mark,
                        (from, reference_from),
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
                self.receipts
                    .retain_exact::<C, X>(&self.machine.sys, &retained, cut);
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
        let _scope = C::PROFILE_RECOVERY.then(|| exec.hooks().scope(Stage::Recovery));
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
        (from, reference_from): (Time, u64),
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
            match C::run_interval(&mut self.machine.sys, &mut retained, reference_from, stop.0) {
                Ok(()) if retained.device_stop.is_none() => {
                    self.receipts
                        .retain_exact::<C, X>(&self.machine.sys, &retained, stop.0);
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

    /// # Errors
    /// Propagates errors from the snapshot codec.
    pub fn save(&mut self, slot: &mut Slot<C::Machine>) -> Result<(), StateError> {
        self.check_state_support()?;
        top_state::save(&mut self.machine, slot)
    }

    /// [`Self::save`] into a slot that holds an older cut, with the way back to
    /// that cut (ADR-0071 §3).
    ///
    /// # Errors
    /// Refuses a provisional cut and an empty or incompatible slot.
    pub fn save_with_undo(
        &mut self,
        slot: &mut Slot<C::Machine>,
    ) -> Result<UndoRecord, StateError> {
        self.check_state_support()?;
        top_state::save_with_undo(&mut self.machine, slot)
    }

    /// Take a slot back by one record. The machine changes at the next
    /// [`Self::load`].
    ///
    /// # Errors
    /// Refuses a record that does not fit the slot, which is then unchanged.
    pub fn undo(&self, slot: &mut Slot<C::Machine>, record: &UndoRecord) -> Result<(), StateError> {
        top_state::undo(&self.machine, slot, record)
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
    use crate::md::MdPass;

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

    /// Lists the declarations only: `cd_observation_clock` needs a machine, so
    /// each run of a debug build checks it against the declaration instead.
    #[test]
    fn only_the_mega_cd_unit_declares_a_second_domain() {
        macro_rules! second_domains {
            ($($composition:ty),* $(,)?) => {
                [$((stringify!($composition), <$composition as Composition>::SECOND_DOMAIN)),*]
            };
        }
        for (name, domain) in second_domains![crate::MdCd, crate::S32xCd] {
            assert_eq!(domain, Some(DomainId::Cd), "{name}");
        }
        for (name, domain) in second_domains![
            crate::Md,
            crate::S32x,
            crate::x32::S32xProfile<true>,
            crate::x32::S32xProfile<false, false>,
            crate::x32::S32xProfile<true, false>,
            crate::x32::S32xPeer,
            crate::x32::S32xPeer<true>,
            crate::a2600::A2600,
            crate::a5200::A5200,
            crate::a7800::A7800,
            crate::gb::Gb,
            crate::gb::pair::GbPair,
            crate::gb::dmg07::GbQuad,
            crate::gba::Gba,
            crate::gba::link::GbaLink,
            crate::jag::Jag,
            crate::lynx::Lynx,
            crate::lynx::link::LynxLink,
            crate::neogeo::NeoGeo,
            crate::nes::Nes,
            crate::ngcd::Ngcd,
            crate::ngp::Ngp,
            crate::pce::Pce,
            crate::pcfx::Pcfx,
            crate::sms::GgPair,
            crate::sms::Sms,
            crate::snes::Snes,
        ] {
            assert_eq!(domain, None, "{name}");
        }
        #[cfg(feature = "md-bench")]
        for (name, domain) in second_domains![
            crate::md::benchmark::MdCpuOnly,
            crate::md::benchmark::MdWithDormantMaster,
        ] {
            assert_eq!(domain, None, "{name}");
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
        exec.probe_with_rules(&sh, None, crate::x32::SH2_PROBE_RULES);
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
                storage: Storage::CdWordRam.into(),
                master: 7,
                missing: AuditDeclaration::Toucher,
            })
        );
    }
}
