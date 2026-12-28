// SPDX-License-Identifier: MPL-2.0
//! Host debugger facet for headless Pocket execution.
//!
//! The facet drives a [`System<Ngp>`] to explicit exclusive cuts and offers, for the
//! TLCS-900/H main CPU, the read views, an opt-in instruction trace, instruction and
//! data-access rules, conditional rules, the four step units, a call history, a
//! Code/Data Logger and a profiler. The 3.072 MHz sound Z80 is a second source of the same
//! facet ([`SOUND_Z80`]) with the same read views, trace, rules, conditions, steps, call
//! history, Code/Data Logger, profiler, `IN`/`OUT` rules, and register pokes and memory edits.
//! Its half is in `ngp/z80.rs`, and its edits are in `ngp/mutation.rs`.
//!
//! # The sound Z80 (F-NGP-DBG1c, F-NGP-DBG1f)
//!
//! - **Source and map.** [`SOUND_Z80`] is source 2, the Mega Drive Z80's number, so the
//!   per-CPU views read it as the same CPU family. [`SOUND_Z80_SPACE`] is its 16-bit logical
//!   map, which the Z80 sees with no translation: the 4 KiB shared RAM at `0000h..=0FFFh`
//!   and the mailbox latch at `8000h`. A peek of any other address is
//!   [`DebugError::Unavailable`], so it never strobes a device that a bus read would.
//!   The listing and the instruction bytes of a stop read those addresses as zero, as the
//!   core's bus does (U-1325).
//! - **Rules.** An instruction rule or a conditional rule names [`SOUND_Z80`] and a 16-bit
//!   PC. A data-access rule names [`SOUND_Z80_SPACE`], `Read` or `Write`, `Post` and lane 1
//!   (0 also means the one lane), with an optional byte value. It sees each memory cycle
//!   of the Z80 after its effect: shared RAM, the mailbox, and the sound-chip and
//!   interrupt-latch writes at `4000h`, `4001h`, `8000h` and `C000h`. Opcode fetches are not
//!   data accesses. A rule's source and space must agree, and no rule of one CPU fires on
//!   the other's events. The immediate and displacement bytes of an instruction are bus
//!   reads, as on the hardware, and a read rule over them fires.
//! - **Port rules.** [`SOUND_Z80_PORTS`] is the space of the Z80's `IN` and `OUT` cycles. A
//!   data-access rule on it names the port, which is the low byte of the 16-bit address
//!   the cycle drives (`OUT (n),A` puts `A` on the high byte and `(C)` forms put `B`),
//!   `Read` or `Write`, `Post`, lane 0 or 1, and an optional byte. A port cycle is matched
//!   after its effect like a memory cycle, and the stop reports the port number and the
//!   byte sent or read. The `OUT ($FF)` acknowledge of U-1319 is a port cycle like any
//!   other. A port rule never fires on a memory cycle and a memory rule never fires on a
//!   port cycle, and a port rule is an 8-bit range. What an `IN` reads is what the board
//!   answers, which is `$00` for every port (U-1325). The interrupt-acknowledge cycle is no
//!   port cycle and is not matched.
//! - **Conditions.** The shared language with the `z80.` registers of the Mega Drive
//!   (`z80.A`, `z80.AF'`, `z80.IX`, `z80.SP`, `z80.IFF1`...), read at the start of the
//!   instruction, and peeks in the space `z80`. A condition is written for one CPU and a
//!   register of the other is refused when the rule is installed.
//! - **Instruction identity.** The Z80's `Insn` site is stamped one edge after the edge at
//!   which the instruction starts, as the main CPU's is. The previous instruction retires on
//!   the start edge together with its last bus effect, so the exclusive cut at the stop
//!   holds that retirement (registers and memory) and the start of the new instruction's
//!   first cycle, and none of its own effects. The `PC` row of a stop shows the instruction
//!   address, not the fetch pointer.
//! - **Steps.** `Over` steps a `CALL` or `RST` to the instruction after it, once the stack
//!   pointer is back at its level before the call. A conditional call that is not taken is
//!   one instruction. `Out` runs until a return leaves the stack pointer above the one at
//!   the start, so a return from a deeper call does not count. An interrupt taken during
//!   an `Over` or `Out` runs inside the step, and an `Instruction` step stops at its first
//!   handler instruction. A Z80 repeat (`LDIR`, `CPIR`...) refetches every
//!   iteration, so a breakpoint on one stops once per iteration.
//! - **Call history.** The Z80 core's own call, return and interrupt boundaries, bounded to
//!   256 and rebuilt while the run is observed, like the main CPU's.
//! - **Trace.** A Z80 entry holds the instruction bytes and, when asked, the registers before
//!   the instruction. Both CPUs share one ring, ordered by the edge at which each
//!   instruction starts. A Z80 entry that falls while a main-CPU instruction is still
//!   receiving bytes is held back until that entry is complete, so no main-CPU entry loses
//!   a byte. The default trace configuration covers both CPUs.
//! - **Last writer.** A Z80 write to the shared RAM is recorded with source [`SOUND_Z80`]
//!   and the writing instruction's address, and the Z80's map names the shared RAM at its
//!   bottom.
//! - **Code/Data Logger.** The logger names the CPUs it records, the TLCS-900/H, the Z80 or
//!   both, and a new selection drops the flags and starts a new epoch. The Z80's
//!   instruction bytes come from the core as it consumes them, so the opcode, prefix and
//!   operand bytes are `CODE` and `OPERAND` exactly, and the bus cycles that fetched them
//!   are not data reads. Its data reads and writes are `DATA_READ` and `DATA_WRITE`, and a
//!   write over a byte that was code is `MODIFIED_CODE`. Its flags land in the
//!   `Shared RAM` region, [`SHARED_RAM`], next to the main CPU's at `$7000`, with the `Z80`
//!   flag. Every other address of the Z80's map is outside the logger. See `ngp_cdl`.
//! - **Profiler.** The Z80 has its own rows (`NgpProfilerView::z80`, selected with
//!   `NgpProfilerView::cpu`) built from the same retired instruction stream as its call
//!   history. An instruction costs the ticks to the start of the next one, so interrupt
//!   entry and halted time charge the instruction before them. Each iteration of a Z80
//!   repeat is one instruction. An instruction that never retired (the sound gate reset the
//!   CPU under it) is dropped, and an instruction that did not start where the previous one
//!   left the fetch pointer (a gate reset between instructions, or a poke of `PC`) keeps
//!   its own time and ends the stack context. See `ngp_profiler`.
//! - **Mutation.** A poke of `A`, `F`, `BC`, `DE`, `HL`, `AF'`, `BC'`, `DE'`, `HL'`, `IX`,
//!   `IY`, `SP`, `PC`, `I`, `R`, `IM`, `IFF1` or `IFF2` is admitted where the Z80 stands
//!   between instructions or halted, and while the sound gate lets it run. A stop on an
//!   instruction has begun that instruction, so it refuses. An edit through the Z80's map
//!   writes the shared RAM at the same offset. See `ngp/mutation.rs` and
//!   `docs/debug-mutation.md` §4.2 and §4.3.
//!
//! Presentation decisions (DBG1, answering the DBG0 review):
//!
//! - **Instruction identity.** An instruction is one decode, identified by the edge at
//!   which its first byte is consumed. After a redirect that edge is later than the
//!   redirect, because decode waits for the demand fill. A trace entry carries that edge.
//!   A stop or step on the instruction is cut one edge later. The previous instruction
//!   retires on the consumption edge, ahead of the new decode, so the cut holds its
//!   registers and none of the new instruction's work. The `PC` row of a stop on an
//!   instruction shows its address, not the advanced fetch pointer. After a data-access stop
//!   the location and `Over` use the instruction in decode, which prefetch can leave behind
//!   the accessing one. `Over` then degrades to running on, never to a wrong stop.
//! - **Block repeats.** `LDIR`-style repeats decode once and iterate inside the core
//!   without a refetch. By default they produce one trace entry, one `Insn` event and
//!   complete in one step, unlike the Mega Drive Z80, whose repeats refetch every
//!   iteration. A breakpoint on a repeat therefore stops once. The remaining count is in
//!   the registers at that stop. [`NgpDebugSession::set_iterations`] opts in to one
//!   instruction event per element instead. Each element boundary of a repeat that
//!   continues then raises an `Insn` at the repeat's own address, one edge after the
//!   completed element. A breakpoint, a conditional rule, `Into` and the trace all see
//!   it, with the count register already stepped. The final element and a repeat an
//!   interrupt cuts short are ordinary retirements, so a repeat of `n` elements raises
//!   `n - 1` extra events. The call history, the profile and the logger treat the whole
//!   repeat as one instruction, and the core's timing is unchanged. Where the boundary sits
//!   in hardware is U-1302. The event exists in
//!   observed runs only, and the flag is off in a new session.
//! - **Data accesses.** A read or write rule sees each committed data or stack beat,
//!   after its effect (`Post` phase). Instruction fetches are not data accesses, and a
//!   micro-DMA beat is observed with no instruction address. A rule's value filter
//!   compares the beat's right-justified payload, so a long access is two word beats
//!   or four byte beats according to the bus width.
//! - **Call history.** It is rebuilt from the retired instruction stream while the run is
//!   observed, so it starts afresh after unobserved execution. `CALL`, `CALR` and `SWI`
//!   open a frame, `RET`, `RETD` and `RETI` close one, and a change of flow that no
//!   control instruction explains is recorded as an interrupt entry. A conditional
//!   `CALL cc` or `RET cc` that falls through (the next instruction starts at the next
//!   address) opens or closes nothing, and does not satisfy a step out. `CALR` and `RETD`
//!   have no condition field. A taken conditional form whose target is its own next
//!   address looks the same as one that fell through, and is not recorded.
//! - **Conditional rules.** A rule on an instruction address can carry a condition, an
//!   every-N count, a once flag and a Stop or Mark action (`docs/debug-expressions.md`).
//!   A condition that reads no memory is tried inside the run against the registers at
//!   the start of the instruction, so a false one costs no stop. Every other hit stops
//!   at the cut, where the session evaluates the condition, reading memory as the CPU
//!   would see it, applies the counters and either reports the stop or resumes the run
//!   at once. A hit that resumes is invisible to the caller. An operand that is
//!   unavailable disables the rule, records a hit with the diagnostic and lets
//!   execution continue. Counters live in the session, never in the observer, so a
//!   rewound pass cannot disturb them. A hit's occurrence is the rule's match count, while
//!   the `occurrence` of a reported `DebugStop` is the core's ordinal among the stops at
//!   that edge, so the two differ once earlier hits have resumed.
//! - **Hardware viewers** (`ngp_views`, F-NGP-DBG3). [`NgpProbeExt::ngp_view`] copies the graphics
//!   chip (registers, tile maps, sprites with their chains resolved, shade LUTs, palette RAM,
//!   tiles, the window, the raster and the values the line in progress latched), the
//!   TMP95C061 peripherals (interrupt requests and levels, timers, micro-DMA channels and
//!   their triggers, serial, converter, watchdog, clock gear and calendar), the T6W28 with
//!   both DACs, and the flash chips (command state, protected and dirty blocks). It reads
//!   nothing through a bus, so it never changes the machine. Mute and solo are
//!   `NgpMixControl`, a host-side preview, never a core input.
//! - **BIOS-call log** (`ngp_bios`). Off by default. While it is on every run takes the
//!   observed path, and the log is built from the retired instruction stream, so it adds no
//!   hook to the core. Each call is decoded with the system-call table in
//!   `top-core::ngp` quirk 8, with its arguments at the call and its results at the matching
//!   return, and survives a rewound pass as the call history does.
//! - **Guest-fault detectors** (`ngp_faults`). Off by default, and withdrawn with a rewound
//!   pass. While they are on, every run takes the stoppable path.
//! - **Code/Data Logger and profiler** (`ngp_cdl`, `ngp_profiler`). Both are off by
//!   default. While either is on, every run takes the observed path. Their records are
//!   withdrawn with a rewound pass and kept when the pass is retained.

use alloc::{
    collections::{BTreeMap, VecDeque},
    string::String,
    sync::Arc,
    vec::Vec,
};
use core::num::NonZeroU32;
use top_core::{
    Apply, Event, Flow, Inspect, Observer, Play, ProbeEvent, Rewind, RuleMatch, RunOutcome, Slot,
    StopRequest, StopSite, System, TableKind, Time,
    ngp::{
        InstructionByte, InstructionIteration, Machine, Ngp, NgpDebugExt, NgpExt, NgpViewExt,
        Registers, SoundEvent, TraceObserver, disassemble,
    },
};
use top_host_api::observe::{StackBoundary, StackFlow, StackLevel};
use top_host_api::{
    AccessKind, AccessPhase, AccessSpace, AddressSpace, CallHistory, CdlConfig, CdlSummary,
    DebugCpu, DebugError, DebugStop, FreezeEntry, GuestFaultsView, LastWriter, ListingLine,
    Location, MAX_TRACE_BYTES, MemorySearchPage, MemorySearchRefinement, MemorySearchRequest,
    MemorySearchRevision, MemorySearchSummary, NgpBiosLogView, NgpHardwareView, NgpProbeExt,
    NgpProfilerView, Probe, Register, RegisterPoke, Rule, RuleAction, RuleHit, RuleHitCategory,
    RuleId, RuleSelector, RuleStatus, RuleTrigger, SourceId, StepUnit, StopDetail, StopReason,
    TraceConfig, TraceCpuMask, TraceEntry, TraceLogView, TraceRegisters, TranscriptView,
};
use top_probe::ngp::{Cpu as NameCpu, NgpSymbols};

use super::ngp_bios::{self as bios, BiosLog};
use super::ngp_cdl::{self, Cdl};
use super::ngp_condition::{self as condition, Condition};
use super::ngp_faults::Faults;
use super::ngp_profiler::{self as profile, Profiler};
use super::ngp_views;
use super::trace::TraceBuffer;

mod mutation;
mod z80;
use mutation::{Edit, WriteJournal};
pub use mutation::{FLASH0, FLASH1, SHARED_RAM, SOUND_Z80, VIDEO, WORK_RAM};
pub use z80::{SOUND_Z80_PORTS, SOUND_Z80_SPACE};

/// Source number shared with the Mega Drive 68000. Probe catalogs are per system, so the
/// numbers never meet.
pub const TLCS900H: SourceId = SourceId(1);
pub const TLCS900H_SPACE: AddressSpace = AddressSpace(0);
const CPU_NAME: &str = "TLCS-900/H";
const ADDRESS_MASK: u32 = 0xff_ffff;
const CALL_HISTORY: usize = 256;
/// Retained rule hits.
const HIT_LOG: usize = 128;
/// The logical view of the 24-bit map, then the physical regions of the logger, then the
/// Z80's logical map and its I/O ports, then the stored K2GE aperture.
const ADDRESS_SPACES: [(AddressSpace, &str); 9] = [
    (TLCS900H_SPACE, CPU_NAME),
    ngp_cdl::SPACES[0],
    ngp_cdl::SPACES[1],
    ngp_cdl::SPACES[2],
    ngp_cdl::SPACES[3],
    ngp_cdl::SPACES[4],
    (SOUND_Z80_SPACE, z80::CPU_NAME),
    (SOUND_Z80_PORTS, "Z80 I/O ports"),
    (VIDEO, "K2GE aperture"),
];

/// How one command to a cut ended.
#[derive(Debug)]
pub enum NgpRun {
    /// The target was reached with nothing armed to report.
    Reached(Time),
    /// An armed rule or step reported at an exclusive cut before the target.
    Stopped(StopReason),
    /// The core could not run to the target.
    Failed(RunOutcome<StopDetail>),
}

impl NgpRun {
    /// The cut a successful command ends at.
    #[must_use]
    pub const fn cut(&self) -> Option<Time> {
        match self {
            Self::Reached(cut) => Some(*cut),
            Self::Stopped(reason) => Some(reason.cut),
            Self::Failed(_) => None,
        }
    }
}

/// Read views, rules, steps and opt-in main-CPU tracing for a system driven to explicit cuts.
pub struct NgpDebugSession {
    system: System<Ngp>,
    recovery: Slot<Machine>,
    ceiling: Slot<Machine>,
    exec: Inspect<NgpObserver>,
    trace: Option<TraceBuffer>,
    epoch: u64,
    next_seq: u64,
    next_id: RuleId,
    observed_until: Option<Time>,
    /// The instruction a stop at an `Insn` site is about to execute.
    stop_pc: Option<(Time, u32)>,
    /// The Z80 instruction a stop at one of its `Insn` sites is about to execute.
    stop_sound_pc: Option<(Time, u16)>,
    /// Edits, freezes, search and last-writer tables. See `mutation.rs`.
    edit: Edit,
    /// Conditional rules, enabled or not, with their counters.
    conditional: BTreeMap<RuleId, Conditional>,
    hits: VecDeque<RuleHit>,
    profiler: Option<Profiler>,
    profiler_epoch: u64,
    cdl_epoch: u64,
    bios_epoch: u64,
    cart_len: usize,
    /// The program's names, for display. The machine never reads them.
    symbols: NgpSymbols,
    /// Indexed pairs from the passes of the command in progress, published after it returns.
    pcm_out: Vec<(u64, u32, Vec<[i16; 2]>)>,
}

/// An installed conditional rule and what has happened to it.
struct Conditional {
    rule: Rule,
    spec: Arc<Spec>,
    status: RuleStatus,
}

/// What a conditional rule needs to match and to act, shared with the observer.
struct Spec {
    /// Whether the rule is on the sound Z80 rather than the TLCS-900/H.
    z80: bool,
    pc: u32,
    condition: Option<Condition>,
    action: RuleAction,
    every: Option<NonZeroU32>,
    once: bool,
}

impl NgpDebugSession {
    #[must_use]
    pub fn new(system: System<Ngp>) -> Self {
        let recovery = system.slot();
        let ceiling = system.slot();
        let cart_len = system.ngp_cartridge_len();
        Self {
            system,
            recovery,
            ceiling,
            exec: Inspect::trace(NgpObserver::default(), TableKind::Fast),
            trace: None,
            epoch: 0,
            next_seq: 0,
            next_id: 1,
            observed_until: None,
            stop_pc: None,
            stop_sound_pc: None,
            edit: Edit::default(),
            conditional: BTreeMap::new(),
            hits: VecDeque::new(),
            profiler: None,
            profiler_epoch: 0,
            cdl_epoch: 0,
            bios_epoch: 0,
            cart_len,
            symbols: NgpSymbols::default(),
            pcm_out: Vec::new(),
        }
    }

    /// The names of the program, for the location, the listings, the trace and the profile.
    #[must_use]
    pub fn symbols(&self) -> &NgpSymbols {
        &self.symbols
    }

    /// Install the names of the program. They label what the debugger shows and change
    /// nothing about a run.
    pub fn set_symbols(&mut self, symbols: NgpSymbols) {
        self.symbols = symbols;
    }

    pub(crate) const fn system_ref(&self) -> &System<Ngp> {
        &self.system
    }

    pub(crate) fn system_mut(&mut self) -> &mut System<Ngp> {
        &mut self.system
    }

    /// The name at or below `pc` in the map of one CPU, and the distance.
    pub(crate) fn name_at(&self, cpu: NameCpu, pc: u32) -> Option<(String, u32)> {
        self.symbols
            .resolve(cpu, pc)
            .map(|(name, offset)| (name.into(), offset))
    }

    #[must_use]
    pub const fn cut(&self) -> Time {
        self.system.cut()
    }

    /// Observe each element of a TLCS-900/H block repeat as an instruction event. Off by
    /// default, and only observed runs ever see it.
    ///
    /// Changing it discards the retained stop history, because the same run would stop at
    /// different places.
    pub fn set_iterations(&mut self, enabled: bool) {
        if self.exec.obs.iterations != enabled {
            self.exec.obs.iterations = enabled;
            self.exec.invalidate_history();
        }
    }

    /// Whether every element of a block repeat is an instruction event.
    #[must_use]
    pub const fn iterations(&self) -> bool {
        self.exec.obs.iterations
    }

    /// A rule, a step, a trace, a logger, a profile, the BIOS-call log or last-writer
    /// tracking is on, so the next run takes the observed path.
    pub(crate) fn observing(&self) -> bool {
        self.armed_rules()
            || self.exec.obs.cdl.is_some()
            || self.trace.is_some()
            || self.profiler.is_some()
            || self.exec.obs.bios.is_some()
            || self.exec.obs.faults.is_some()
            || self.exec.obs.writes.is_some()
    }

    /// A load or a rewind moved the machine. The next observed run starts clean.
    pub(crate) fn note_timeline_changed(&mut self) {
        self.observed_until = None;
        self.stop_pc = None;
        self.stop_sound_pc = None;
        self.exec.invalidate_history();
        if let Some(profiler) = &mut self.profiler {
            profiler.gap();
        }
        if let Some(faults) = &mut self.exec.obs.faults {
            faults.restart();
        }
    }

    /// The BIOS routine each system-call slot names, read with the side-effect-free peek.
    fn bios_table(&self) -> [u32; bios::SLOTS] {
        core::array::from_fn(|slot| {
            let at = bios::TABLE + 4 * u32::try_from(slot).unwrap_or(0);
            BiosLog::target(core::array::from_fn(|i| {
                self.system.ngp_peek(at + u32::try_from(i).unwrap_or(0))
            }))
        })
    }

    /// The handler an entry of the interrupt table names, read with the same peek.
    fn vector(&self, offset: u32) -> u32 {
        BiosLog::target(core::array::from_fn(|i| {
            self.system
                .ngp_peek(0xff_ff00 + offset + u32::try_from(i).unwrap_or(0))
        }))
    }

    /// Whether a rule or a step makes the next run take the stoppable path.
    fn armed_rules(&self) -> bool {
        let obs = &self.exec.obs;
        !obs.rules.is_empty() || !obs.conds.is_empty() || obs.step.is_some()
    }

    fn capture_into<T>(
        &mut self,
        run: impl FnOnce(&mut Self, &mut dyn top_core::av::AudioSink) -> T,
    ) -> T {
        let mut taken = Vec::new();
        let value = {
            let mut collector = PcmCollector(&mut taken);
            run(self, &mut collector)
        };
        self.pcm_out.append(&mut taken);
        value
    }

    fn capture_play(&mut self, target: Time) -> RunOutcome<core::convert::Infallible> {
        self.capture_into(|session, audio| {
            session
                .system
                .run_ngp_with_audio(&mut Play, target, &mut session.recovery, audio)
        })
    }

    fn capture_stoppable(&mut self, target: Time) -> RunOutcome<StopDetail> {
        self.capture_into(|session, audio| {
            session.system.run_ngp_stoppable_with_audio(
                &mut session.exec,
                target,
                &mut session.recovery,
                &mut session.ceiling,
                audio,
            )
        })
    }

    fn capture_traced(&mut self, target: Time) -> RunOutcome<Vec<top_core::RuleMatch<StopDetail>>> {
        self.capture_into(|session, audio| {
            session.system.run_ngp_traced_with_audio(
                &mut session.exec.obs,
                target,
                &mut session.recovery,
                audio,
            )
        })
    }

    /// One run to an exclusive target or to the earliest armed stop before it.
    ///
    /// A conditional rule whose condition is false, or whose action is Mark, does not end
    /// the command: the run resumes at the same target until a stop is worth reporting.
    fn run_core(&mut self, target: Time, capture: bool) -> NgpRun {
        // A conditional hit that resumes runs again at the same target. Each pass that is
        // kept records its pairs; the caller publishes them when the command returns.
        loop {
            match self.run_pass(target, capture) {
                NgpRun::Stopped(reason) if reason.stops.is_empty() => {}
                run => return run,
            }
        }
    }

    #[allow(clippy::too_many_lines)] // The fast, traced and stoppable runs share one pass.
    fn run_pass(&mut self, target: Time, capture: bool) -> NgpRun {
        let armed = self.armed_rules();
        let logging = self.exec.obs.cdl.is_some() || self.exec.obs.faults.is_some();
        self.stop_pc = None;
        self.stop_sound_pc = None;
        if !armed
            && !logging
            && self.trace.is_none()
            && self.profiler.is_none()
            && self.exec.obs.bios.is_none()
            && self.exec.obs.writes.is_none()
        {
            self.observed_until = None;
            let outcome = if capture {
                self.capture_play(target)
            } else {
                self.system.run_until(&mut Play, target, &mut self.recovery)
            };
            return match outcome {
                RunOutcome::Reached(cut) => NgpRun::Reached(cut),
                other => NgpRun::Failed(retype(other)),
            };
        }
        let cut = self.cut();
        if let Some(profiler) = &mut self.profiler
            && profiler.through().is_some_and(|through| through != cut)
        {
            profiler.gap();
            self.exec.obs.current = None;
            self.exec.obs.z80.clear();
        }
        self.exec.obs.begin_pass(self.trace.as_ref());
        if let Some(faults) = &mut self.exec.obs.faults {
            faults.begin(&self.system.ngp_mcu_view());
        }
        // The stoppable path also delivers the data accesses the logger and the detectors need.
        let outcome = if armed || logging {
            self.exec.stopping = true;
            let outcome = if capture {
                self.capture_stoppable(target)
            } else {
                self.system.run_ngp_stoppable(
                    &mut self.exec,
                    target,
                    &mut self.recovery,
                    &mut self.ceiling,
                )
            };
            self.exec.stopping = false;
            outcome
        } else {
            self.exec.stopping = false;
            retype_stopped(if capture {
                self.capture_traced(target)
            } else {
                self.system
                    .run_ngp_traced(&mut self.exec.obs, target, &mut self.recovery)
            })
        };
        let retained = matches!(
            outcome,
            RunOutcome::Reached(_)
                | RunOutcome::Stopped { .. }
                | RunOutcome::UnknownHardware { .. }
        );
        let pass = self.exec.obs.end_pass();
        if retained {
            self.observed_until = Some(self.system.cut());
            if let (Some(log), Some((buffer, carry))) = (self.trace.as_mut(), pass) {
                // The entry that was still receiving bytes is the newest main-CPU one, which
                // a Z80 entry may follow.
                if let Some(carry) = carry {
                    let last = log.entries.iter_mut().rev().find(|e| e.seq == carry.seq);
                    // Reconfiguring and clearing the log happen only between passes, so the
                    // entry the pass carried is still there. A miss would drop its bytes.
                    debug_assert!(last.is_some(), "the carried trace entry left the log");
                    if let Some(last) = last {
                        *last = carry;
                    }
                }
                log.append(buffer);
            }
            if let Some(cdl) = &mut self.exec.obs.cdl {
                cdl.commit();
            }
            if let (Some(profiler), Some(stage)) = (&mut self.profiler, &mut self.exec.obs.stage) {
                profiler.apply(stage);
                profiler.set_through(self.system.cut());
            }
        } else {
            self.observed_until = None;
            self.exec.obs.current = None;
            self.exec.obs.z80.clear();
            if let Some(cdl) = &mut self.exec.obs.cdl {
                cdl.abort();
            }
            if let Some(stage) = &mut self.exec.obs.stage {
                stage.discard();
            }
        }
        match outcome {
            RunOutcome::Reached(cut) => NgpRun::Reached(cut),
            RunOutcome::Stopped { cut, stops } => NgpRun::Stopped(self.project(cut, target, stops)),
            other => NgpRun::Failed(other),
        }
    }

    fn project(
        &mut self,
        cut: Time,
        target: Time,
        stops: Vec<StopRequest<StopDetail>>,
    ) -> StopReason {
        self.exec.resume.replace(&stops);
        let mut reported = Vec::with_capacity(stops.len());
        for stop in stops {
            if let StopSite::Probe(ProbeEvent::Insn { pc, .. }) = stop.site
                && !self.resolve_conditional(stop.rule_id, pc, cut)
            {
                continue;
            }
            let sound = matches!(
                stop.site,
                StopSite::Probe(
                    ProbeEvent::Insn {
                        master: z80::MASTER,
                        ..
                    } | ProbeEvent::After {
                        master: z80::MASTER,
                        ..
                    }
                )
            );
            if self
                .exec
                .obs
                .step
                .as_ref()
                .is_some_and(|s| s.id == stop.rule_id)
            {
                self.cancel_step();
            }
            let (source, location) = if sound {
                let pc = match stop.site {
                    StopSite::Probe(ProbeEvent::Insn { pc, .. }) => {
                        let pc = u16::try_from(pc).unwrap_or(0);
                        self.stop_sound_pc.get_or_insert((cut, pc));
                        pc
                    }
                    StopSite::Probe(ProbeEvent::After { pc: Some(pc), .. }) => {
                        u16::try_from(pc).unwrap_or(0)
                    }
                    _ => self.system.ngp_sound_instruction_address(),
                };
                (SOUND_Z80, self.sound_location(pc))
            } else {
                let pc = match stop.site {
                    StopSite::Probe(ProbeEvent::Insn { pc, .. }) => {
                        self.stop_pc.get_or_insert((cut, pc));
                        pc
                    }
                    StopSite::Probe(ProbeEvent::After { pc: Some(pc), .. }) => pc,
                    _ => self.system.ngp_instruction_address(),
                };
                (TLCS900H, self.location_at(pc))
            };
            reported.push(DebugStop {
                source,
                at: stop.at,
                occurrence: stop.occurrence,
                rule_id: stop.rule_id,
                pending: stop.pending,
                detail: stop.reason,
                location: Some(location),
                activity: None,
            });
        }
        StopReason {
            cut,
            stops: reported,
            device_errors: Vec::new(),
            step_pending: self.exec.obs.step.is_some(),
            field_target: target,
            field_finalized: false,
        }
    }

    /// Where the CPU stands: the instruction a stop is about to execute, else the one in decode.
    fn current_pc(&self) -> u32 {
        self.stop_pc
            .filter(|&(at, _)| at == self.cut())
            .map_or_else(|| self.system.ngp_instruction_address(), |(_, pc)| pc)
    }

    fn location_at(&self, pc: u32) -> Location {
        let (bytes, _, complete) = self.decode(pc);
        Location {
            pc,
            bytes,
            label: self.name_at(NameCpu::Tlcs900, pc),
            complete,
        }
    }

    fn cancel_step(&mut self) {
        if let Some(step) = self.exec.obs.step.take() {
            self.exec.invalidate_rule::<StopDetail>(step.id);
        }
    }

    fn allocate(&mut self) -> Result<RuleId, DebugError> {
        let id = self.next_id;
        self.next_id = id.checked_add(1).ok_or(DebugError::QueueFull)?;
        Ok(id)
    }

    fn decode(&self, pc: u32) -> (Vec<u8>, String, bool) {
        let bytes: [u8; MAX_TRACE_BYTES] = core::array::from_fn(|offset| {
            self.system
                .ngp_peek(pc + u32::try_from(offset).expect("bounded instruction length"))
        });
        let mut text = String::new();
        let len = disassemble(pc, &bytes, &mut text).expect("formatting into String");
        (bytes[..len.max(1)].to_vec(), text, len != 0)
    }

    fn install(&mut self, rule: Rule, old: Option<RuleId>) -> Result<RuleId, DebugError> {
        if matches!(rule.selector, RuleSelector::Conditional { .. }) {
            return self.install_conditional(rule, old);
        }
        let valid = match &rule.selector {
            RuleSelector::Instruction { pc } => {
                (rule.source == TLCS900H && *pc <= ADDRESS_MASK)
                    || (rule.source == SOUND_Z80 && *pc <= z80::MASK)
            }
            RuleSelector::Access {
                space: AccessSpace::Architectural(space),
                addresses,
                kind: AccessKind::Read | AccessKind::Write,
                lanes,
                phase: AccessPhase::Post,
                value,
                status: None,
                action: top_host_api::RuleAction::Stop,
            } => {
                (rule.source == TLCS900H
                    && *space == TLCS900H_SPACE
                    && *lanes == 0
                    && *addresses.end() <= u64::from(ADDRESS_MASK)
                    && value.is_none_or(|v| u32::try_from(v).is_ok()))
                    // The Z80's bus is one byte wide, so it has lane 1 only; 0 means "any".
                    // Its memory map holds 16-bit addresses and its port space the 8-bit
                    // port numbers of `IN` and `OUT`.
                    || (rule.source == SOUND_Z80
                        && matches!(*lanes, 0 | 1)
                        && value.is_none_or(|v| v <= 0xff)
                        && match *space {
                            SOUND_Z80_SPACE => *addresses.end() <= u64::from(z80::MASK),
                            SOUND_Z80_PORTS => *addresses.end() <= u64::from(z80::PORT_MASK),
                            _ => false,
                        })
            }
            RuleSelector::Access { .. } => false,
            _ => return Err(DebugError::Unsupported),
        };
        if !valid {
            return Err(DebugError::InvalidTarget);
        }
        if old.is_some_and(|id| !self.has_rule(id)) {
            return Err(DebugError::UnknownRule);
        }
        let id = self.allocate()?;
        if let Some(old) = old {
            self.drop_rule(old);
        }
        self.exec.obs.rules.insert(id, rule);
        Ok(id)
    }

    fn has_rule(&self, id: RuleId) -> bool {
        self.exec.obs.rules.contains_key(&id) || self.conditional.contains_key(&id)
    }

    fn drop_rule(&mut self, id: RuleId) {
        self.exec.obs.rules.remove(&id);
        self.exec.obs.conds.remove(&id);
        self.conditional.remove(&id);
        self.exec.invalidate_rule::<StopDetail>(id);
    }

    fn install_conditional(
        &mut self,
        rule: Rule,
        old: Option<RuleId>,
    ) -> Result<RuleId, DebugError> {
        let RuleSelector::Conditional { trigger, options } = &rule.selector else {
            return Err(DebugError::Unsupported);
        };
        let (cpu, mask) = match rule.source {
            TLCS900H => (condition::Cpu::Tlcs, ADDRESS_MASK),
            SOUND_Z80 => (condition::Cpu::Z80, z80::MASK),
            _ => return Err(DebugError::InvalidTarget),
        };
        // The Pocket has no event schema, so only an instruction address can trigger.
        let RuleTrigger::Pc(pc) = *trigger else {
            return Err(DebugError::Unsupported);
        };
        if pc > mask {
            return Err(DebugError::InvalidTarget);
        }
        let condition = options
            .condition
            .as_deref()
            .map(|source| Condition::compile_for(source, cpu))
            .transpose()
            .map_err(|diagnostic| DebugError::InvalidCondition {
                offset: diagnostic.offset,
            })?;
        if old.is_some_and(|id| !self.has_rule(id)) {
            return Err(DebugError::UnknownRule);
        }
        let spec = Arc::new(Spec {
            z80: rule.source == SOUND_Z80,
            pc,
            condition,
            action: options.action,
            every: options.every,
            once: options.once,
        });
        let id = self.allocate()?;
        if let Some(old) = old {
            self.drop_rule(old);
        }
        self.exec.obs.conds.insert(id, Arc::clone(&spec));
        self.conditional.insert(
            id,
            Conditional {
                rule,
                spec,
                status: RuleStatus::default(),
            },
        );
        Ok(id)
    }

    /// Settle a hit of a conditional rule at its stop: evaluate the condition at the cut,
    /// count the match and say whether the stop is to be reported. A hit that is not
    /// reported leaves the run to resume.
    fn resolve_conditional(&mut self, id: RuleId, pc: u32, cut: Time) -> bool {
        let Some(entry) = self.conditional.get_mut(&id) else {
            return true;
        };
        let spec = Arc::clone(&entry.spec);
        let source = entry.rule.source;
        let registers = self
            .exec
            .obs
            .current
            .filter(|current| current.pc == pc)
            .map_or_else(|| *self.system.ngp_registers(), |current| current.registers);
        let sample = spec
            .z80
            .then(|| z80::register_sample(&self.exec.obs, &self.system, pc));
        let result = spec.condition.as_ref().map_or(Ok(1), |condition| {
            let system = &self.system;
            let peek = |address: u32| {
                if spec.z80 {
                    system.ngp_sound_peek(u16::try_from(address).ok()?)
                } else {
                    Some(system.ngp_peek(address))
                }
            };
            condition.evaluate(&condition::Context {
                registers: sample
                    .as_ref()
                    .map_or(condition::Regs::Tlcs(&registers), condition::Regs::Z80),
                pc,
                tick: cut.edge,
                peek: &peek,
            })
        });
        let source = u16::try_from(source.0).expect("source ids are small");
        let mut hit = |status: &mut RuleStatus, occurrence, category| {
            let hit = RuleHit {
                rule_id: id,
                source,
                at: cut,
                occurrence,
                category,
            };
            status.last = Some(hit);
            if self.hits.len() == HIT_LOG {
                self.hits.pop_front();
            }
            self.hits.push_back(hit);
        };
        let status = &mut entry.status;
        let value = match result {
            Ok(value) => value,
            Err(diagnostic) => {
                status.unavailable += 1;
                status.disabled = true;
                let matches = status.matches;
                hit(
                    status,
                    matches,
                    RuleHitCategory::Unavailable {
                        offset: diagnostic.offset,
                        reason: diagnostic.reason.text(),
                    },
                );
                self.exec.obs.conds.remove(&id);
                self.exec.invalidate_rule::<StopDetail>(id);
                return false;
            }
        };
        if value == 0 {
            return false;
        }
        status.matches += 1;
        let occurrence = status.matches;
        if spec
            .every
            .is_some_and(|every| occurrence % u64::from(every.get()) != 0)
        {
            return false;
        }
        status.actions += 1;
        let stop = spec.action == RuleAction::Stop;
        hit(
            status,
            occurrence,
            if stop {
                RuleHitCategory::Stop
            } else {
                RuleHitCategory::Mark
            },
        );
        if spec.once {
            status.disabled = true;
            self.exec.obs.conds.remove(&id);
            // A reported stop keeps its key: a step taken from it must not stop on the same
            // instruction again. A hit that resumes has nothing to wait for.
            if !stop {
                self.exec.invalidate_rule::<StopDetail>(id);
            }
        }
        stop
    }

    /// With iterations observed, whether the instruction at `pc` is a block repeat, and where
    /// it ends. Stepping over one then runs through every element. Otherwise a repeat is one
    /// event already and one instruction is the whole of it.
    fn repeat_at(&self, pc: u32) -> Option<u32> {
        if !self.exec.obs.iterations {
            return None;
        }
        let (bytes, text, complete) = self.decode(pc);
        let len = u32::try_from(bytes.len()).expect("bounded instruction length");
        (complete && Class::repeats(&text)).then_some((pc + len) & ADDRESS_MASK)
    }

    /// Whether the instruction at `pc` opens a call frame, and where it ends.
    fn call_at(&self, pc: u32) -> Option<u32> {
        let (bytes, text, complete) = self.decode(pc);
        let len = u32::try_from(bytes.len()).expect("bounded instruction length");
        (complete && Class::of(&text) == Class::Call).then_some((pc + len) & ADDRESS_MASK)
    }
}

/// Holds indexed pairs until the command that produced them has finished every pass.
struct PcmCollector<'a>(&'a mut Vec<(u64, u32, Vec<[i16; 2]>)>);

impl top_core::av::AudioSink for PcmCollector<'_> {
    fn push(&mut self, batch: top_core::av::PcmBatch<'_>) {
        self.0
            .push((batch.first, batch.rate, batch.frames.to_vec()));
    }
}

impl Probe for NgpDebugSession {
    fn ngp_ext(&self) -> Option<&dyn NgpProbeExt> {
        Some(self)
    }

    fn ngp_ext_mut(&mut self) -> Option<&mut dyn NgpProbeExt> {
        Some(self)
    }

    fn cpus(&self) -> &[DebugCpu] {
        &[
            DebugCpu {
                source: TLCS900H,
                name: CPU_NAME,
                address_digits: 6,
                space: TLCS900H_SPACE,
                ram_start: 0x4000,
            },
            DebugCpu {
                source: SOUND_Z80,
                name: z80::CPU_NAME,
                address_digits: 4,
                space: SOUND_Z80_SPACE,
                ram_start: 0,
            },
        ]
    }

    fn symbol_at(&self, master: SourceId, pc: u32, _bank: Option<u16>) -> Option<(String, u32)> {
        match master {
            TLCS900H => self.name_at(NameCpu::Tlcs900, pc),
            SOUND_Z80 => self.name_at(NameCpu::Z80, pc),
            _ => None,
        }
    }

    /// A byte of the logical view, or of a physical region of the logger, is named by the
    /// main CPU's map at its logical address, and a byte of the Z80's map by the Z80's.
    fn space_symbol(&self, space: AddressSpace, offset: u64) -> Option<(String, u32)> {
        if space == z80::SOUND_Z80_SPACE {
            return self.name_at(NameCpu::Z80, u32::try_from(offset).ok()?);
        }
        let address = if space == TLCS900H_SPACE {
            u32::try_from(offset).ok()?
        } else {
            ngp_cdl::logical(space, offset)?
        };
        self.name_at(NameCpu::Tlcs900, address)
    }

    fn sources(&self) -> &[(SourceId, &'static str)] {
        &[(TLCS900H, CPU_NAME), (SOUND_Z80, z80::CPU_NAME)]
    }

    fn address_spaces(&self) -> &[(AddressSpace, &'static str)] {
        &ADDRESS_SPACES
    }

    /// The length of a physical region. The logical view has none.
    fn memory_len(&self, space: AddressSpace) -> Option<u64> {
        ngp_cdl::region_len(space, self.cart_len)
            .map(|len| len as u64)
            .or_else(|| Self::memory_len_impl(space))
    }

    fn editable_spaces(&self) -> Vec<AddressSpace> {
        [WORK_RAM, SHARED_RAM]
            .into_iter()
            .filter(|&space| self.memory_len(space).is_some())
            .collect()
    }

    /// A physical region is read through its window in the boot mapping.
    fn peek(&self, space: AddressSpace, address: u64, out: &mut [u8]) -> Result<(), DebugError> {
        if let Some(len) = ngp_cdl::region_len(space, self.cart_len) {
            let end = address.saturating_add(out.len() as u64);
            if end > len as u64 {
                return Err(DebugError::InvalidTarget);
            }
            let base = ngp_cdl::logical(space, address).ok_or(DebugError::InvalidTarget)?;
            for (addr, byte) in (base..).zip(out) {
                *byte = self.system.ngp_peek(addr);
            }
            return Ok(());
        }
        if space == SOUND_Z80_SPACE {
            return self.sound_peek(address, out);
        }
        if space == VIDEO {
            // The stored aperture, without the chip's read rules.
            let aperture = self.system.ngp_video().aperture;
            let start = usize::try_from(address).map_err(|_| DebugError::InvalidTarget)?;
            let bytes = start
                .checked_add(out.len())
                .and_then(|end| aperture.get(start..end))
                .ok_or(DebugError::InvalidTarget)?;
            out.copy_from_slice(bytes);
            return Ok(());
        }
        if space != TLCS900H_SPACE
            || address.saturating_add(out.len() as u64) > u64::from(ADDRESS_MASK) + 1
        {
            return Err(DebugError::InvalidTarget);
        }
        let base = u32::try_from(address).expect("bounded logical address");
        for (addr, byte) in (base..).zip(out) {
            *byte = self.system.ngp_peek(addr);
        }
        Ok(())
    }

    fn registers(&self, master: SourceId) -> Result<Vec<Register>, DebugError> {
        const BANKS: [[&str; 4]; 4] = [
            ["XWA.0", "XBC.0", "XDE.0", "XHL.0"],
            ["XWA.1", "XBC.1", "XDE.1", "XHL.1"],
            ["XWA.2", "XBC.2", "XDE.2", "XHL.2"],
            ["XWA.3", "XBC.3", "XDE.3", "XHL.3"],
        ];
        if master == SOUND_Z80 {
            return Ok(self.sound_register_rows());
        }
        if master != TLCS900H {
            return Err(DebugError::InvalidTarget);
        }
        let regs = self.system.ngp_registers();
        let reg = |name, value, bits| Register { name, value, bits };
        let mut out = alloc::vec![
            reg(
                "PC",
                u64::from(
                    self.stop_pc
                        .filter(|&(at, _)| at == self.cut())
                        .map_or(regs.pc, |(_, pc)| pc)
                        & ADDRESS_MASK,
                ),
                24,
            ),
            reg("SR", regs.sr.into(), 16),
            reg("F'", regs.f_alt.into(), 8),
            reg("RFP", regs.bank().into(), 2),
            reg("GEAR", u64::from(self.system.ngp_mcu_view().gear & 7), 3,),
        ];
        out.extend(
            BANKS
                .into_iter()
                .flatten()
                .chain(["XIX", "XIY", "XIZ", "XSP"])
                .zip(regs.banks.into_iter().flatten().chain(regs.index))
                .map(|(name, value)| reg(name, value.into(), 32)),
        );
        Ok(out)
    }

    fn location(&self, master: SourceId) -> Result<Location, DebugError> {
        if master == SOUND_Z80 {
            return Ok(self.sound_location(self.sound_pc()));
        }
        if master != TLCS900H {
            return Err(DebugError::InvalidTarget);
        }
        Ok(self.location_at(self.current_pc()))
    }

    fn listing(
        &self,
        master: SourceId,
        pc: u32,
        rows: usize,
    ) -> Result<Vec<ListingLine>, DebugError> {
        if master == SOUND_Z80 {
            return Ok(self.sound_listing(pc, rows));
        }
        if master != TLCS900H {
            return Err(DebugError::InvalidTarget);
        }
        let mut pc = pc & ADDRESS_MASK;
        Ok((0..rows)
            .map(|_| {
                let (bytes, text, _) = self.decode(pc);
                let row = ListingLine {
                    pc,
                    bytes,
                    label: self.name_at(NameCpu::Tlcs900, pc),
                    target: branch_target(&text)
                        .and_then(|target| self.name_at(NameCpu::Tlcs900, target)),
                    text,
                };
                let len = u32::try_from(row.bytes.len()).expect("bounded instruction length");
                pc = (pc + len) & ADDRESS_MASK;
                row
            })
            .collect())
    }

    fn call_history(&self, master: SourceId) -> Option<CallHistory> {
        let calls = match master {
            TLCS900H => &self.exec.obs.calls,
            SOUND_Z80 => &self.exec.obs.z80.calls,
            _ => return None,
        };
        // Unobserved execution since the last view leaves a gap, so show none.
        let mut events = Vec::new();
        if self.observed_until == Some(self.cut()) {
            events.extend(calls.iter().map(|&b| (b, 0)));
        }
        Some(CallHistory {
            events,
            approximate: false,
        })
    }

    fn trace_cpus(&self) -> TraceCpuMask {
        TraceCpuMask::TLCS900H.union(TraceCpuMask::Z80)
    }

    fn trace_config(&self) -> Option<TraceConfig> {
        self.trace.as_ref().map(TraceBuffer::config)
    }

    fn set_trace_logging(&mut self, config: Option<TraceConfig>) -> Result<(), DebugError> {
        match config {
            Some(config) if !config.is_valid_for(self.trace_cpus()) => {
                Err(DebugError::InvalidTarget)
            }
            Some(config) => {
                if let Some(log) = &mut self.trace {
                    let epoch = self.epoch.wrapping_add(1);
                    if log.reconfigure(config, epoch) {
                        self.epoch = epoch;
                    }
                } else {
                    self.trace = Some(TraceBuffer::new(config, self.epoch, self.next_seq));
                }
                Ok(())
            }
            None => {
                if let Some(log) = self.trace.take() {
                    self.next_seq = log.next_seq();
                    self.epoch = self.epoch.wrapping_add(1);
                }
                Ok(())
            }
        }
    }

    fn trace_log(&self) -> Result<TraceLogView, DebugError> {
        Ok(self.trace.as_ref().map_or_else(
            || TraceLogView {
                epoch: self.epoch,
                ..TraceLogView::default()
            },
            TraceBuffer::view,
        ))
    }

    fn clear_trace_log(&mut self) -> Result<(), DebugError> {
        let log = self.trace.as_mut().ok_or(DebugError::Unavailable)?;
        self.epoch = self.epoch.wrapping_add(1);
        log.clear(self.epoch);
        Ok(())
    }

    /// A held freeze counts because it changes the machine. A memory search does
    /// not, because it only reads.
    fn armed(&self) -> bool {
        self.armed_rules() || self.has_freezes_impl()
    }

    fn rules(&self) -> Vec<(RuleId, Rule)> {
        let mut rules: Vec<_> = self
            .exec
            .obs
            .rules
            .iter()
            .map(|(&id, rule)| (id, rule.clone()))
            .chain(
                self.conditional
                    .iter()
                    .map(|(&id, entry)| (id, entry.rule.clone())),
            )
            .collect();
        rules.sort_by_key(|&(id, _)| id);
        rules
    }

    fn rule_status(&self, id: RuleId) -> Option<RuleStatus> {
        self.conditional.get(&id).map(|entry| entry.status)
    }

    fn rule_hits(&self) -> Vec<RuleHit> {
        self.hits.iter().copied().collect()
    }

    fn set_rule(&mut self, rule: Rule) -> Result<RuleId, DebugError> {
        self.install(rule, None)
    }

    fn replace_rule(&mut self, id: RuleId, rule: Rule) -> Result<RuleId, DebugError> {
        self.install(rule, Some(id))
    }

    fn clear_rule(&mut self, id: RuleId) -> Result<(), DebugError> {
        if self.exec.obs.step.as_ref().is_some_and(|s| s.id == id) {
            self.cancel_step();
        } else if self.has_rule(id) {
            self.drop_rule(id);
        } else {
            return Err(DebugError::UnknownRule);
        }
        Ok(())
    }

    fn step(&mut self, unit: StepUnit) -> Result<RuleId, DebugError> {
        let sp = self.system.ngp_registers().index[3];
        if let StepUnit::Instruction { master }
        | StepUnit::Over { master }
        | StepUnit::Out { master }
        | StepUnit::RunTo { master, .. } = unit
            && master == SOUND_Z80
        {
            let step = self.sound_step(unit)?;
            let id = self.allocate()?;
            self.cancel_step();
            self.exec.obs.step = Some(Step { id, ..step });
            return Ok(id);
        }
        let nav = match unit {
            StepUnit::Instruction { master }
            | StepUnit::Over { master }
            | StepUnit::Out { master }
            | StepUnit::RunTo { master, .. }
                if master != TLCS900H =>
            {
                return Err(DebugError::InvalidTarget);
            }
            StepUnit::Instruction { .. } => Nav::Into,
            // A taken call runs to its return address at the original stack, and so does a
            // block repeat whose elements are events. Anything else (including a jump or a
            // return) is one instruction.
            StepUnit::Over { .. } => {
                let pc = self.current_pc();
                self.call_at(pc)
                    .or_else(|| self.repeat_at(pc))
                    .map_or(Nav::Into, |pc| Nav::Over { pc, sp })
            }
            StepUnit::Out { .. } => Nav::Out { sp },
            StepUnit::RunTo { pc, .. } if pc <= ADDRESS_MASK => Nav::RunTo { pc },
            StepUnit::RunTo { .. } => return Err(DebugError::InvalidTarget),
            StepUnit::Line
            | StepUnit::Field
            | StepUnit::Beam(_)
            | StepUnit::Source { .. }
            | StepUnit::MariaZone
            | StepUnit::MariaDli
            | StepUnit::BranchAndDelaySlot { .. } => {
                return Err(DebugError::Unsupported);
            }
        };
        let id = self.allocate()?;
        self.cancel_step();
        self.exec.obs.step = Some(Step {
            id,
            unit,
            nav,
            source: TLCS900H,
        });
        Ok(id)
    }

    fn pause(&mut self) -> Result<Time, DebugError> {
        Ok(self.cut())
    }

    fn cdl_config(&self) -> Option<CdlConfig> {
        self.exec.obs.cdl.as_ref().map(Cdl::config)
    }

    fn set_cdl_logging(&mut self, config: Option<CdlConfig>) -> Result<(), DebugError> {
        match config {
            None => {
                if let Some(cdl) = self.exec.obs.cdl.take() {
                    self.cdl_epoch = cdl.epoch().wrapping_add(1);
                }
            }
            Some(config) if !Cdl::valid(config) => return Err(DebugError::InvalidTarget),
            // A different selection of CPUs drops the flags and starts a new epoch. The
            // one in force changes nothing.
            Some(config) => {
                if let Some(cdl) = &mut self.exec.obs.cdl {
                    cdl.reconfigure(config, cdl.epoch().wrapping_add(1));
                } else {
                    self.exec.obs.cdl = Some(Cdl::new(config, self.cart_len, self.cdl_epoch));
                }
            }
        }
        Ok(())
    }

    fn cdl_read(
        &self,
        space: AddressSpace,
        offset: u64,
        len: usize,
    ) -> Result<Vec<top_host_api::CdlFlags>, DebugError> {
        self.exec
            .obs
            .cdl
            .as_ref()
            .ok_or(DebugError::Unavailable)?
            .read(space, offset, len)
    }

    fn cdl_summary(&self) -> Result<CdlSummary, DebugError> {
        Ok(self.exec.obs.cdl.as_ref().map_or_else(
            || CdlSummary {
                epoch: self.cdl_epoch,
                ..CdlSummary::default()
            },
            Cdl::summary,
        ))
    }

    fn clear_cdl(&mut self) -> Result<(), DebugError> {
        let cdl = self.exec.obs.cdl.as_mut().ok_or(DebugError::Unavailable)?;
        cdl.clear(cdl.epoch().wrapping_add(1));
        Ok(())
    }

    fn steps_fields(&self) -> bool {
        false
    }

    fn last_writer_tracking(&self) -> Option<bool> {
        Some(self.tracking_impl())
    }

    fn set_last_writer_tracking(&mut self, enabled: bool) -> Result<(), DebugError> {
        self.set_tracking_impl(enabled);
        Ok(())
    }

    fn last_writer_storage(
        &self,
        space: AddressSpace,
        address: u64,
    ) -> Option<(AddressSpace, u64)> {
        Self::writer_storage_impl(space, address)
    }

    fn last_writer(&self, storage: AddressSpace, offset: u64) -> Result<LastWriter, DebugError> {
        self.last_writer_impl(storage, offset)
    }

    fn memory_search_start(
        &mut self,
        request: MemorySearchRequest,
    ) -> Result<MemorySearchSummary, DebugError> {
        self.search_start_impl(request)
    }

    fn memory_search_refine(
        &mut self,
        refinement: MemorySearchRefinement,
    ) -> Result<MemorySearchSummary, DebugError> {
        self.search_refine_impl(refinement)
    }

    fn memory_search_page(
        &self,
        offset: usize,
        limit: usize,
    ) -> Result<MemorySearchPage, DebugError> {
        self.search_page_impl(offset, limit)
    }

    fn memory_search_clear(&mut self) -> Result<(), DebugError> {
        self.search_clear_impl();
        Ok(())
    }

    fn freeze_memory_search_result(
        &mut self,
        revision: &MemorySearchRevision,
        address: u64,
    ) -> Result<u64, DebugError> {
        self.freeze_result_impl(revision, address)
    }

    fn edit_memory(
        &mut self,
        space: AddressSpace,
        address: u64,
        bytes: &[u8],
    ) -> Result<(), DebugError> {
        self.edit_memory_impl(space, address, bytes)
    }

    fn undo_mutation(&mut self) -> Result<(), DebugError> {
        self.undo_redo_impl(true)
    }

    fn redo_mutation(&mut self) -> Result<(), DebugError> {
        self.undo_redo_impl(false)
    }

    fn mutation_transcript(&self) -> Option<TranscriptView> {
        Some(self.transcript_impl())
    }

    fn poke_registers(&mut self, pokes: &[RegisterPoke]) -> Result<(), DebugError> {
        self.poke_registers_impl(pokes)
    }

    fn add_freeze(
        &mut self,
        space: AddressSpace,
        address: u64,
        len: u64,
    ) -> Result<u64, DebugError> {
        self.add_freeze_impl(space, address, len)
    }

    fn remove_freeze(&mut self, id: u64) -> Result<(), DebugError> {
        self.remove_freeze_impl(id)
    }

    fn freezes(&self) -> Vec<FreezeEntry> {
        self.freezes_impl()
    }

    fn clear_freezes(&mut self) -> Result<(), DebugError> {
        self.clear_freezes_impl();
        Ok(())
    }

    fn write(&mut self, _: AddressSpace, _: u64, _: u8, _: u64, _: Time) -> Result<(), DebugError> {
        Err(DebugError::Unsupported)
    }
}

impl NgpProbeExt for NgpDebugSession {
    fn ngp_iterations(&self) -> Option<bool> {
        Some(self.iterations())
    }

    fn set_ngp_iterations(&mut self, enabled: bool) -> Result<(), DebugError> {
        self.set_iterations(enabled);
        Ok(())
    }

    fn ngp_profiler_enabled(&self) -> Option<bool> {
        Some(self.profiler.is_some())
    }

    fn set_ngp_profiler(&mut self, enabled: bool) -> Result<(), DebugError> {
        if enabled {
            if self.profiler.is_none() {
                self.profiler = Some(Profiler::new(self.profiler_epoch));
                self.exec.obs.stage = Some(profile::Stages::default());
                // An instruction decoded before the capture began has no start to measure.
                // It stays for the call history.
                if let Some(current) = &mut self.exec.obs.current {
                    current.profiled = false;
                }
            }
        } else if self.profiler.take().is_some() {
            self.profiler_epoch = self.profiler_epoch.wrapping_add(1);
            self.exec.obs.stage = None;
        }
        Ok(())
    }

    fn ngp_profiler_view(&self) -> Result<NgpProfilerView, DebugError> {
        self.profiler
            .as_ref()
            .map(Profiler::view)
            .ok_or(DebugError::Unavailable)
    }

    fn clear_ngp_profiler(&mut self) -> Result<(), DebugError> {
        self.profiler
            .as_mut()
            .ok_or(DebugError::Unavailable)?
            .clear();
        Ok(())
    }

    fn ngp_hardware(&self) -> bool {
        true
    }

    fn ngp_view(&self) -> Result<NgpHardwareView, DebugError> {
        ngp_views::capture(&self.system).ok_or(DebugError::Unavailable)
    }

    fn ngp_bios_log_tracking(&self) -> Option<bool> {
        Some(self.exec.obs.bios.is_some())
    }

    fn set_ngp_bios_log(&mut self, enabled: bool) -> Result<(), DebugError> {
        if enabled {
            if self.exec.obs.bios.is_none() {
                self.exec.obs.bios = Some(BiosLog::new(self.bios_epoch, self.bios_table()));
            }
        } else if self.exec.obs.bios.take().is_some() {
            self.bios_epoch = self.bios_epoch.wrapping_add(1);
        }
        Ok(())
    }

    fn ngp_bios_log_view(&self) -> Result<NgpBiosLogView, DebugError> {
        self.exec
            .obs
            .bios
            .as_ref()
            .map(BiosLog::view)
            .ok_or(DebugError::Unavailable)
    }

    fn clear_ngp_bios_log(&mut self) -> Result<(), DebugError> {
        let epoch = self.bios_epoch.wrapping_add(1);
        self.exec
            .obs
            .bios
            .as_mut()
            .ok_or(DebugError::Unavailable)?
            .clear(epoch);
        self.bios_epoch = epoch;
        Ok(())
    }

    fn ngp_faults_tracking(&self) -> Option<bool> {
        Some(self.exec.obs.faults.is_some())
    }

    fn set_ngp_faults(&mut self, enabled: bool) -> Result<(), DebugError> {
        if enabled {
            if self.exec.obs.faults.is_none() {
                self.exec.obs.faults = Some(Faults::new(self.vector(0), self.vector(0x24)));
            }
        } else {
            self.exec.obs.faults = None;
        }
        Ok(())
    }

    fn ngp_faults_view(&self) -> Result<GuestFaultsView, DebugError> {
        self.exec
            .obs
            .faults
            .as_ref()
            .map(Faults::view)
            .ok_or(DebugError::Unavailable)
    }

    fn clear_ngp_faults(&mut self) -> Result<(), DebugError> {
        self.exec
            .obs
            .faults
            .as_mut()
            .ok_or(DebugError::Unavailable)?
            .clear();
        Ok(())
    }
}

/// Change the stop reason of an outcome that cannot carry stops.
fn retype<A, B>(outcome: RunOutcome<A>) -> RunOutcome<B> {
    match outcome {
        RunOutcome::Reached(cut) => RunOutcome::Reached(cut),
        RunOutcome::Stopped { .. } => unreachable!("this run has no stop requests"),
        RunOutcome::DeviceStopped { cut, errors, .. } => RunOutcome::DeviceStopped {
            cut,
            errors,
            stops: Vec::new(),
        },
        RunOutcome::UnknownHardware { cut, evidence } => {
            RunOutcome::UnknownHardware { cut, evidence }
        }
        RunOutcome::MediaFault { cut, fault } => RunOutcome::MediaFault { cut, fault },
        RunOutcome::InvalidTarget => RunOutcome::InvalidTarget,
        RunOutcome::InvalidPolicy => RunOutcome::InvalidPolicy,
        RunOutcome::AuditError(error) => RunOutcome::AuditError(error),
        RunOutcome::StateError(error) => RunOutcome::StateError(error),
    }
}

fn retype_stopped(outcome: RunOutcome<Vec<RuleMatch<StopDetail>>>) -> RunOutcome<StopDetail> {
    retype(outcome)
}

/// The control-flow class of a retired instruction.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Class {
    Call,
    Return,
    /// A jump, branch or loop. The next instruction's address is its own business.
    Jump,
    Other,
}

impl Class {
    fn of(text: &str) -> Self {
        let name = text.split(|c: char| !c.is_ascii_alphabetic()).next();
        match name {
            Some("CALL" | "CALR" | "SWI") => Self::Call,
            Some("RET" | "RETD" | "RETI") => Self::Return,
            Some("JP" | "JR" | "JRL" | "DJNZ") => Self::Jump,
            _ => Self::Other,
        }
    }

    /// Whether the text is one of the four block repeats, which iterate inside the core.
    fn repeats(text: &str) -> bool {
        matches!(
            text.split(' ').next(),
            Some("LDIR" | "LDDR" | "CPIR" | "CPDR")
        )
    }

    /// Whether the text is a call or return with a condition code (`CALL cc,mem`, `RET cc`).
    /// `CALR` and `RETD` have no condition field, and a plain `CALL` or `RET` has no operand
    /// that names one.
    fn conditional(text: &str) -> bool {
        let mut parts = text.splitn(2, ' ');
        let rest = parts.next().zip(parts.next());
        match rest {
            // The only `CALL` form with a second operand is `CALL cc,mem`.
            Some(("CALL", operands)) => operands.contains(','),
            Some(("RET", cc)) => !cc.trim().is_empty(),
            _ => false,
        }
    }
}

/// The instruction in decode and the one that retired before it.
#[derive(Clone, Copy)]
struct Current {
    pc: u32,
    sp: u32,
    len: u8,
    bytes: [u8; MAX_TRACE_BYTES],
    /// The edge at which decode consumed the first byte.
    at: u64,
    /// The registers before the instruction.
    registers: Registers,
    /// Whether the profiler measured it from its first byte. One decoded before the capture
    /// began has no start to measure, but still belongs to the call history.
    profiled: bool,
}

#[derive(Clone, Copy)]
struct Retired {
    returned: bool,
    sp: u32,
}

#[derive(Clone, Copy)]
enum Nav {
    Into,
    Over { pc: u32, sp: u32 },
    Out { sp: u32 },
    RunTo { pc: u32 },
}

#[derive(Clone, Copy)]
struct Step {
    id: RuleId,
    unit: StepUnit,
    nav: Nav,
    /// The CPU whose instructions the step counts.
    source: SourceId,
}

/// Command-local trace output. The log merges it once the command is retained.
struct TracePass {
    entries: TraceBuffer,
    real: usize,
    carry: Option<TraceEntry>,
}

/// What a rewind restores. The `iterations` flag is not here: it is constant within a run,
/// and changing it discards the stop history between runs.
#[derive(Clone)]
struct Snapshot {
    trace: Option<((u64, u64, u64), Option<TraceEntry>)>,
    current: Option<Current>,
    retired: Option<Retired>,
    calls: VecDeque<StackBoundary>,
    sound: z80::SoundState,
    writes: usize,
    cdl: Option<ngp_cdl::Mark>,
    /// Staged profile records, and the count and ticks of the ones dropped for want of room.
    staged: Option<[(usize, u64, u64); 2]>,
    bios: Option<BiosLog>,
    faults: Option<Faults>,
}

/// Matches rules against the instruction stream and keeps the retained call history.
#[derive(Default)]
struct NgpObserver {
    rules: BTreeMap<RuleId, Rule>,
    step: Option<Step>,
    pass: Option<TracePass>,
    current: Option<Current>,
    retired: Option<Retired>,
    calls: VecDeque<StackBoundary>,
    /// The sound Z80's half of the observation.
    z80: z80::SoundState,
    /// Write beats for last-writer tracking, present only while it is on.
    writes: Option<WriteJournal>,
    /// Enabled conditional rules, by id.
    conds: BTreeMap<RuleId, Arc<Spec>>,
    cdl: Option<Cdl>,
    stage: Option<profile::Stages>,
    /// The BIOS system-call log, present only while it is on.
    bios: Option<BiosLog>,
    /// The guest-fault detectors, present only while they are on.
    faults: Option<Faults>,
    /// Whether every element of a block repeat is an instruction event.
    iterations: bool,
}

impl NgpObserver {
    /// Feed a main-CPU data access to the Code/Data Logger.
    fn log_access(&mut self, event: &ProbeEvent) {
        if let ProbeEvent::After {
            addr, size, kind, ..
        } = *event
            && let Some(cdl) = &mut self.cdl
        {
            match kind {
                top_core::CycleKind::Read => cdl.access(addr, size as u32, false),
                top_core::CycleKind::Write => cdl.access(addr, size as u32, true),
                _ => {}
            }
        }
    }

    fn begin_pass(&mut self, log: Option<&TraceBuffer>) {
        self.pass = log.map(|log| {
            let config = log.config();
            TracePass {
                entries: TraceBuffer::pass(config, log.next_seq()),
                real: config.capacity,
                carry: log
                    .entries
                    .iter()
                    .rev()
                    .find(|e| e.source == TLCS900H)
                    .copied(),
            }
        });
    }

    fn end_pass(&mut self) -> Option<(TraceBuffer, Option<TraceEntry>)> {
        // A Z80 entry held behind a main-CPU entry that is still receiving bytes belongs to
        // this pass. It follows that entry, which the next pass completes through its carry.
        self.flush_sound_trace(true);
        let mut pass = self.pass.take()?;
        pass.entries.settle(pass.real);
        Some((pass.entries, pass.carry))
    }

    /// Classify an instruction whose successor starts at `next_pc` and, when it changes
    /// the call stack, describe the change.
    fn classify(cur: &Current, next_pc: u32, at: u64) -> (Class, Option<StackBoundary>) {
        let mut text = String::new();
        let decoded = disassemble(cur.pc, &cur.bytes, &mut text).unwrap_or(0);
        let fall = (cur.pc + u32::from(cur.len)) & ADDRESS_MASK;
        let class = if decoded == 0 {
            Class::Other
        } else {
            Class::of(&text)
        };
        // A conditional call or return that falls through moved no frame. Control did not
        // leave the next address, the rule the profiler already applies.
        let class = if next_pc == fall && Class::conditional(&text) {
            Class::Other
        } else {
            class
        };
        let level = StackLevel {
            sp: cur.sp,
            supervisor: false,
        };
        let (pc, flow, interrupt_frame) = match class {
            Class::Call => (
                cur.pc,
                StackFlow::Call {
                    return_pc: fall,
                    caller: level,
                },
                None,
            ),
            Class::Return => (cur.pc, StackFlow::Return { popped: level }, None),
            Class::Other if next_pc != fall => (next_pc, StackFlow::Interrupt, Some((fall, level))),
            Class::Jump | Class::Other => return (class, None),
        };
        (
            class,
            Some(StackBoundary {
                at,
                pc,
                level,
                flow,
                interrupt_frame,
            }),
        )
    }

    /// Record the instruction that just ended.
    fn retire(&mut self, next_pc: u32, at: u64) {
        let Some(cur) = self.current.take() else {
            return;
        };
        let (class, boundary) = Self::classify(&cur, next_pc, at);
        self.retired = Some(Retired {
            returned: class == Class::Return,
            sp: cur.sp,
        });
        if let Some(stage) = &mut self.stage
            && cur.profiled
        {
            let flow = match boundary.as_ref().map(|b| b.flow) {
                Some(StackFlow::Call { .. }) => profile::Flow::Call(next_pc),
                Some(StackFlow::Return { .. }) => profile::Flow::Return,
                Some(StackFlow::Interrupt) => profile::Flow::Interrupt(next_pc),
                _ => profile::Flow::Plain,
            };
            stage.tlcs.push(profile::Retired::new(
                cur.pc,
                at.saturating_sub(cur.at),
                flow,
            ));
        }
        if let Some(log) = &mut self.bios {
            let mut text = String::new();
            if disassemble(cur.pc, &cur.bytes, &mut text).unwrap_or(0) != 0 {
                log.retire(&bios::Retiring {
                    pc: cur.pc,
                    sp: cur.sp,
                    at: cur.at,
                    fall: (cur.pc + u32::from(cur.len)) & ADDRESS_MASK,
                    next_pc,
                    text: &text,
                    registers: &cur.registers,
                });
            }
        }
        if let Some(boundary) = boundary {
            if self.calls.len() == CALL_HISTORY {
                self.calls.pop_front();
            }
            self.calls.push_back(boundary);
        }
    }

    /// Whether the condition of `spec` is decidably false at the instruction at `pc`.
    /// Only a condition that reads no memory can be decided here. The session
    /// settles every other case, and every true one, at the stop.
    fn false_at(&self, spec: &Spec, pc: u32, at: u64) -> bool {
        let Some(condition) = spec.condition.as_ref().filter(|c| !c.peeks()) else {
            return false;
        };
        let Some(current) = self.current.filter(|current| current.pc == pc) else {
            return false;
        };
        let context = condition::Context {
            registers: condition::Regs::Tlcs(&current.registers),
            pc,
            tick: at,
            peek: &|_| None,
        };
        matches!(condition.evaluate(&context), Ok(0))
    }

    fn step_hits(&self, nav: Nav, pc: u32) -> bool {
        let sp = self.current.map_or(0, |c| c.sp);
        match nav {
            Nav::Into => true,
            Nav::Over {
                pc: target,
                sp: depth,
            } => pc == target && sp == depth,
            Nav::Out { sp: depth } => self.retired.is_some_and(|r| r.returned && r.sp >= depth),
            Nav::RunTo { pc: target } => pc == target,
        }
    }
}

impl Observer for NgpObserver {
    type Reason = Vec<RuleMatch<StopDetail>>;
    const ENABLED: bool = true;
    const BUS_STREAMS: bool = false;

    fn event(&mut self, _: u8, _: &Event) {}
    fn apply(&mut self, _: u16, _: &Apply) {}

    fn probe(&mut self, event: &ProbeEvent, resumed: bool) -> Flow<Self::Reason> {
        if let Some(journal) = self.writes.as_mut() {
            journal.record(event);
        }
        // The sound CPU's events belong to its own rules, steps and call history.
        if let ProbeEvent::Insn { master, .. } | ProbeEvent::After { master, .. } = *event
            && master == z80::MASTER
        {
            return self.probe_sound(event, resumed);
        }
        self.log_access(event);
        if let Some(faults) = &mut self.faults {
            faults.access(event);
        }
        if self.rules.is_empty() && self.conds.is_empty() && self.step.is_none() {
            return Flow::Continue;
        }
        let mut matches = Vec::new();
        match *event {
            ProbeEvent::Insn { pc, at, .. } => {
                for (&rule_id, rule) in &self.rules {
                    if rule.source == TLCS900H
                        && rule.selector == (RuleSelector::Instruction { pc })
                    {
                        matches.push(RuleMatch {
                            rule_id,
                            reason: StopDetail::Instruction { pc },
                        });
                    }
                }
                for (&rule_id, spec) in &self.conds {
                    if !spec.z80 && spec.pc == pc && !self.false_at(spec, pc, at) {
                        matches.push(RuleMatch {
                            rule_id,
                            reason: StopDetail::Instruction { pc },
                        });
                    }
                }
                // The stop being resumed is the instruction a step starts from.
                if !resumed
                    && let Some(step) = self.step
                    && step.source == TLCS900H
                    && self.step_hits(step.nav, pc)
                {
                    matches.push(RuleMatch {
                        rule_id: step.id,
                        reason: StopDetail::Step(step.unit),
                    });
                }
            }
            ProbeEvent::After {
                addr,
                size,
                data,
                kind,
                ..
            } => {
                let kind = match kind {
                    top_core::CycleKind::Read => AccessKind::Read,
                    top_core::CycleKind::Write => AccessKind::Write,
                    _ => return Flow::Continue,
                };
                let first = u64::from(addr);
                let last = first + (size as u64).saturating_sub(1);
                for (&rule_id, rule) in &self.rules {
                    if rule.source == TLCS900H
                        && let RuleSelector::Access {
                            addresses,
                            kind: wanted,
                            value,
                            ..
                        } = &rule.selector
                        && *wanted == kind
                        && *addresses.start() <= last
                        && first <= *addresses.end()
                        && value.is_none_or(|v| v == u64::from(data))
                    {
                        matches.push(RuleMatch {
                            rule_id,
                            reason: StopDetail::Access {
                                space: AccessSpace::Architectural(TLCS900H_SPACE),
                                address: first,
                                kind,
                                lanes: 0,
                                phase: AccessPhase::Post,
                                value: Some(u64::from(data)),
                                status: None,
                            },
                        });
                    }
                }
            }
            _ => {}
        }
        if matches.is_empty() {
            Flow::Continue
        } else {
            Flow::Stop(matches)
        }
    }
}

impl Rewind for NgpObserver {
    type Mark = Snapshot;

    /// Settles the trace pass at its real size first (see [`TraceBuffer::checkpoint`]), so
    /// a later rollback never needs an entry that was evicted.
    fn mark(&mut self) -> Snapshot {
        Snapshot {
            trace: self
                .pass
                .as_mut()
                .map(|pass| (pass.entries.checkpoint(pass.real), pass.carry)),
            current: self.current,
            retired: self.retired,
            calls: self.calls.clone(),
            sound: self.z80.clone(),
            writes: self.writes.as_ref().map_or(0, WriteJournal::mark),
            cdl: self.cdl.as_ref().map(Cdl::mark),
            staged: self.stage.as_ref().map(profile::Stages::mark),
            bios: self.bios.clone(),
            faults: self.faults,
        }
    }

    fn rewind(&mut self, mark: &Snapshot) {
        if let (Some(pass), Some((counters, carry))) = (self.pass.as_mut(), mark.trace) {
            pass.entries.rollback(counters);
            pass.carry = carry;
        }
        self.current = mark.current;
        self.retired = mark.retired;
        self.calls.clone_from(&mark.calls);
        self.z80.clone_from(&mark.sound);
        if let Some(journal) = self.writes.as_mut() {
            journal.rewind(mark.writes);
        }
        if let (Some(cdl), Some(mark)) = (self.cdl.as_mut(), mark.cdl) {
            cdl.rewind(mark);
        }
        if let (Some(stage), Some(staged)) = (self.stage.as_mut(), mark.staged) {
            stage.rewind(staged);
        }
        // The log is only switched on or off between runs, so a mark and its rewind agree.
        if let (Some(log), Some(saved)) = (self.bios.as_mut(), mark.bios.as_ref()) {
            log.clone_from(saved);
        }
        self.faults = mark.faults;
    }
}

impl TraceObserver for NgpObserver {
    fn iterations(&self) -> bool {
        self.iterations
    }

    /// One more element of the repeat in decode. It is the same instruction, so the call
    /// history, the profile and the logger see nothing new. The trace gets an entry with the
    /// registers after the completed element, and a condition reads them too.
    fn instruction_iteration(&mut self, event: InstructionIteration<'_>) {
        let Some(cur) = self.current.as_mut().filter(|cur| cur.pc == event.pc) else {
            return;
        };
        cur.registers = *event.registers;
        let (bytes, len) = (cur.bytes, cur.len);
        let Some(pass) = self.pass.as_mut() else {
            return;
        };
        let regs = event.registers;
        let registers =
            pass.entries
                .config()
                .capture_registers
                .then_some(TraceRegisters::Tlcs900h {
                    banks: regs.banks,
                    index: regs.index,
                    sr: regs.sr,
                    f_alt: regs.f_alt,
                });
        pass.entries.record(TraceEntry {
            context: None,
            snes: None,
            seq: 0,
            cut: event.at,
            source: TLCS900H,
            pc: event.pc,
            bank: None,
            bytes,
            len,
            registers,
        });
    }

    fn instruction_byte(&mut self, event: InstructionByte<'_>) {
        if let Some(cdl) = &mut self.cdl {
            cdl.instruction_byte(
                event.pc.wrapping_add(u32::from(event.offset)),
                event.offset == 0,
            );
        }
        if event.offset == 0 {
            if let Some(faults) = &mut self.faults {
                faults.arrive(event.pc, event.at.edge, self.current.map(|c| c.pc));
            }
            self.retire(event.pc, event.at.edge);
            self.current = Some(Current {
                pc: event.pc,
                sp: event.registers.index[3],
                len: 0,
                bytes: [0; MAX_TRACE_BYTES],
                at: event.at.edge,
                registers: *event.registers,
                profiled: self.stage.is_some(),
            });
        }
        if let Some(cur) = self.current.as_mut()
            && cur.pc == event.pc
            && cur.len == event.offset
            && let Some(slot) = cur.bytes.get_mut(usize::from(event.offset))
        {
            *slot = event.byte;
            cur.len += 1;
        }
        if event.offset == 0 {
            // A held-back Z80 entry is older than this instruction.
            self.flush_sound_trace(true);
        }
        let Some(pass) = self.pass.as_mut() else {
            return;
        };
        if event.offset == 0 {
            if !pass.entries.config().cpus.contains(TraceCpuMask::TLCS900H) {
                return;
            }
            let regs = event.registers;
            let registers =
                pass.entries
                    .config()
                    .capture_registers
                    .then_some(TraceRegisters::Tlcs900h {
                        banks: regs.banks,
                        index: regs.index,
                        sr: regs.sr,
                        f_alt: regs.f_alt,
                    });
            let mut bytes = [0; MAX_TRACE_BYTES];
            bytes[0] = event.byte;
            pass.entries.record(TraceEntry {
                context: None,
                snes: None,
                seq: 0,
                cut: event.at,
                source: TLCS900H,
                pc: event.pc,
                bank: None,
                bytes,
                len: 1,
                registers,
            });
        } else if let Some(entry) = pass.entries.entries.back_mut().or(pass.carry.as_mut())
            && entry.source == TLCS900H
            && entry.pc == event.pc
            && entry.len == event.offset
            && let Some(byte) = entry.bytes.get_mut(usize::from(event.offset))
        {
            *byte = event.byte;
            entry.len += 1;
        }
        self.flush_sound_trace(false);
    }

    fn sound_event(&mut self, event: SoundEvent) {
        self.sound_observation(event);
    }
}

/// The absolute target a TLCS-900/H jump, branch or call shows as its last operand. The
/// disassembler prints a relative target as the address it reaches, so the text is enough.
/// An operand that is a register or a memory reference has no static target.
fn branch_target(text: &str) -> Option<u32> {
    let (mnemonic, operands) = text.split_once(' ')?;
    if !matches!(mnemonic, "JP" | "JR" | "JRL" | "CALL" | "CALR" | "DJNZ") {
        return None;
    }
    let digits = operands.rsplit(',').next()?.strip_suffix('h')?;
    if digits.is_empty() || digits.len() > 6 || !digits.bytes().all(|byte| byte.is_ascii_hexdigit())
    {
        return None;
    }
    u32::from_str_radix(digits, 16).ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::vec;
    use core::num::NonZeroU64;
    use top_core::{
        Exec,
        ngp::{BIOS_LEN, Model},
    };

    const START: u32 = 0xff_0000;
    const AFTER_CALL: u32 = 0xff_0009;
    const LOOP: u32 = 0xff_000e;
    const END: Time = Time::ngp(4096);
    const MAIN: &[u8] = &[
        0x47, 0x00, 0x60, 0x00, 0x00, // LD XSP,6000h
        0x1d, 0x20, 0x00, 0xff, // CALL ff0020h
        0xf1, 0x10, 0x40, 0x00, 0xaa, // LD (4010h),#AAh
        0x68, 0xfe, // JR T,$
    ];
    const SUB: &[u8] = &[
        0xf1, 0x00, 0x40, 0x00, 0x55, // LD (4000h),#55h
        0x0e, // RET
    ];

    fn session() -> NgpDebugSession {
        let mut bios = vec![0; BIOS_LEN];
        bios[..MAIN.len()].copy_from_slice(MAIN);
        bios[0x20..0x20 + SUB.len()].copy_from_slice(SUB);
        bios[0xff00..0xff04].copy_from_slice(&START.to_le_bytes());
        let mut cart = vec![0; 0x8_0000];
        cart[..28].copy_from_slice(b" LICENSED BY SNK CORPORATION");
        cart[28..32].copy_from_slice(&0x20_0040u32.to_le_bytes());
        cart[35] = 16;
        cart[36..48].copy_from_slice(b"TOPEMU DEBUG");
        NgpDebugSession::new(
            System::ngp_testboot(Model::Ngpc, bios.into(), cart.into(), NonZeroU64::MIN).unwrap(),
        )
    }

    fn conditional(pc: u32, condition: &str, action: RuleAction, once: bool) -> Rule {
        Rule {
            source: TLCS900H,
            selector: RuleSelector::Conditional {
                trigger: RuleTrigger::Pc(pc),
                options: top_host_api::RuleOptions {
                    condition: Some(String::from(condition)),
                    action,
                    every: None,
                    once,
                },
            },
        }
    }

    /// Whether a resume key for the main CPU's instruction event at `pc` is still held.
    fn holds_key(session: &NgpDebugSession, pc: u32) -> bool {
        (0..=END.edge + 8).any(|at| {
            session
                .exec
                .resumed(&ProbeEvent::Insn { master: 0, pc, at })
        })
    }

    #[test]
    fn an_unavailable_conditional_rule_leaves_no_resume_key() {
        let mut session = session();
        let id = session
            .set_rule(conditional(
                AFTER_CALL,
                "1 / tlcs.XWA0",
                RuleAction::Stop,
                false,
            ))
            .unwrap();
        let run = session.run_until(END);
        assert!(matches!(run, NgpRun::Reached(_)), "{run:?}");
        assert!(session.rule_status(id).unwrap().disabled);
        assert!(!holds_key(&session, AFTER_CALL));
    }

    #[test]
    fn a_spent_once_mark_leaves_no_resume_key() {
        let mut session = session();
        let id = session
            .set_rule(conditional(
                LOOP,
                "tlcs.XSP == $6000",
                RuleAction::Mark,
                true,
            ))
            .unwrap();
        let run = session.run_until(END);
        assert!(matches!(run, NgpRun::Reached(_)), "{run:?}");
        assert!(session.rule_status(id).unwrap().disabled);
        assert!(!holds_key(&session, LOOP));
    }

    #[test]
    fn control_flow_classes_follow_the_disassembler_mnemonics() {
        for (text, class) in [
            ("CALL FF0020h", Class::Call),
            ("CALR FF0100h", Class::Call),
            ("SWI 1", Class::Call),
            ("RET", Class::Return),
            ("RETD 4", Class::Return),
            ("RETI", Class::Return),
            ("JP T,FF0000h", Class::Jump),
            ("JR NZ,FF0010h", Class::Jump),
            ("JRL FF0000h", Class::Jump),
            ("DJNZ BC,FF0000h", Class::Jump),
            ("LD XWA,12345678h", Class::Other),
            ("RETIX", Class::Other),
        ] {
            assert_eq!(Class::of(text), class, "{text}");
        }
    }

    #[test]
    fn conditional_calls_and_returns_and_repeats_are_told_by_their_text() {
        for (text, conditional) in [
            ("CALL C,FF0020h", true),
            ("CALL T,FF0020h", true),
            ("RET NZ", true),
            ("RET T", true),
            ("CALL FF0020h", false),
            ("CALL 2221h", false),
            ("CALL (XWA)", false),
            ("CALR FF0100h", false),
            ("RET", false),
            ("RETD 4", false),
            ("RETI", false),
            ("JP T,FF0000h", false),
        ] {
            assert_eq!(Class::conditional(text), conditional, "{text}");
        }
        for (text, repeats) in [
            ("LDIR (XDE+),(XHL+)", true),
            ("LDDR (XDE-),(XHL-)", true),
            ("CPIR A,(XHL+)", true),
            ("CPDR A,(XHL-)", true),
            ("LDI (XDE+),(XHL+)", false),
            ("CPI A,(XHL+)", false),
            ("LD XWA,12345678h", false),
        ] {
            assert_eq!(Class::repeats(text), repeats, "{text}");
        }
    }

    fn named() -> NgpDebugSession {
        let mut session = session();
        let mut symbols = NgpSymbols::default();
        symbols
            .add_map(
                "game.map",
                "tlcs900 FF0000 boot\ntlcs900 FF0020 sub\nz80 0000 driver\nz80 0010 tick\n",
            )
            .unwrap();
        session.set_symbols(symbols);
        session
    }

    fn name(text: &str, distance: u32) -> (String, u32) {
        (String::from(text), distance)
    }

    #[test]
    fn without_a_map_nothing_is_named() {
        let session = session();
        assert_eq!(session.location_at(START).label, None);
        assert!(
            session
                .listing(TLCS900H, START, 4)
                .unwrap()
                .iter()
                .all(|row| row.label.is_none() && row.target.is_none())
        );
        assert_eq!(session.symbol_at(TLCS900H, START, None), None);
    }

    #[test]
    fn the_location_and_the_listing_name_the_main_cpu() {
        let session = named();
        assert_eq!(session.location_at(START).label, Some(name("boot", 0)));
        let rows = session.listing(TLCS900H, START, 4).unwrap();
        assert_eq!(rows[0].label, Some(name("boot", 0)));
        assert_eq!(rows[1].label, Some(name("boot", 5)));
        assert_eq!(rows[1].target, Some(name("sub", 0)));
        assert_eq!(rows[3].label, Some(name("boot", 14)));
        assert_eq!(rows[3].target, Some(name("boot", 14)));
        // A load names no target.
        assert_eq!(rows[2].target, None);
    }

    #[test]
    fn the_sound_cpu_is_named_from_its_own_map() {
        let session = named();
        assert_eq!(session.sound_location(0x0012).label, Some(name("tick", 2)));
        let before = session.listing(SOUND_Z80, 0x000f, 1).unwrap();
        assert_eq!(before[0].label, Some(name("driver", 15)));
        let at = session.listing(SOUND_Z80, 0x0010, 1).unwrap();
        assert_eq!(at[0].label, Some(name("tick", 0)));
        // The same address on the main CPU is another map's business.
        assert_eq!(session.symbol_at(TLCS900H, 0x0012, None), None);
        // `JR $+10h` at 0000h reaches 0010h. The Z80 listing decoder reports relative
        // targets only, so an absolute `JP` has none (as on the Mega Drive's Z80).
        assert_eq!(
            NgpDebugSession::sound_branch_target(0, &[0x18, 0x0e]),
            Some(0x10)
        );
        assert_eq!(
            NgpDebugSession::sound_branch_target(0, &[0xc3, 0x10, 0x00]),
            None
        );
        assert_eq!(session.name_at(NameCpu::Z80, 0x10), Some(name("tick", 0)));
    }

    #[test]
    fn trace_and_profile_rows_are_named_by_their_cpu() {
        let session = named();
        assert_eq!(
            session.symbol_at(TLCS900H, 0xff_0021, None),
            Some(name("sub", 1))
        );
        assert_eq!(
            session.symbol_at(SOUND_Z80, 0x11, None),
            Some(name("tick", 1))
        );
        assert_eq!(session.symbol_at(SourceId(9), 0x11, None), None);
    }

    #[test]
    fn logger_rows_are_named_through_their_logical_address() {
        let session = named();
        assert_eq!(
            session.space_symbol(TLCS900H_SPACE, 0xff_0021),
            Some(name("sub", 1))
        );
        assert_eq!(
            session.space_symbol(ngp_cdl::BIOS, 0x20),
            Some(name("sub", 0))
        );
        assert_eq!(
            session.space_symbol(z80::SOUND_Z80_SPACE, 0x14),
            Some(name("tick", 4))
        );
        // The cartridge starts below every name.
        assert_eq!(session.space_symbol(FLASH0, 0), None);
    }

    #[test]
    fn a_branch_target_is_the_last_hexadecimal_operand_of_a_branch() {
        for (text, target) in [
            ("CALL FF0020h", Some(0xff_0020)),
            ("CALR FF0100h", Some(0xff_0100)),
            ("JP T,FF0000h", Some(0xff_0000)),
            ("JR NZ,FF0010h", Some(0xff_0010)),
            ("JRL FF0000h", Some(0xff_0000)),
            ("DJNZ BC,FF0000h", Some(0xff_0000)),
            ("CALL 2221h", Some(0x2221)),
            ("CALL (XWA)", None),
            ("JP T,XWA", None),
            ("JP T,XIX+8", None),
            ("RET", None),
            ("LD XWA,12345678h", None),
            ("LD A,10h", None),
        ] {
            assert_eq!(branch_target(text), target, "{text}");
        }
    }
}
