// SPDX-License-Identifier: MPL-2.0
//! Host debugger facet for the Neo Geo family.
//!
//! The family shares one 68000 main CPU and one Z80 sound CPU, so the facet is
//! written once and each board plugs in through [`NeoBoard`]. The Neo Geo CD
//! (`System<Ngcd>`) is the first board. The cartridge board (`System<NeoGeo>`)
//! implements the same trait and inherits the rules, steps,
//! read views and gate below without a second copy.
//!
//! # Catalog
//!
//! - **Sources.** [`NEO_M68K`] and [`NEO_Z80`] reuse the Mega Drive numbers, so
//!   the desktop's per-CPU views (listing, trace, CDL tags) read them as the
//!   same CPU families. Bus master 0 is the 68000 and master 1 the Z80 on every
//!   board of the family.
//! - **CPU maps.** [`NEO_M68K_SPACE`] is the 24-bit 68000 map and
//!   [`NEO_Z80_SPACE`] the 16-bit Z80 map. A peek decodes storage only. Device
//!   ports answer [`DebugError::Unavailable`] instead of a value, so a peek
//!   never strobes a latch that a bus read would.
//! - **Storage.** Each board lists its physical blocks after the two maps
//!   ([`NeoBoard::STORAGE`]): the per-board memory spaces of plan T-NEO-DBG0.
//!
//! # Rules and steps (T-NEO-DBG0, T-NEO-DBG1)
//!
//! - An instruction rule names a source and a PC. The 68000 PC is compared
//!   in 24 bits and the Z80 PC in 16 bits. A rule stops at the instruction's
//!   decode, before it executes.
//! - Conditional rules use both CPUs, devices and board latches sampled at
//!   decode or immediately after a data effect. False predicates never enter
//!   the ADR-0013 hit set, even on a shared commit and instruction edge.
//! - An access rule names a CPU's logical map ([`NEO_M68K_SPACE`] or
//!   [`NEO_Z80_SPACE`], or the same CPU's `AccessSpace::Bus`: neither CPU of
//!   this family translates its address before the bus, so the two views name
//!   the same bytes), an address range and a kind. `Read` and `Write` see each
//!   completed data cycle after its effect (`Post`). `Execute` stops at the
//!   decode of an instruction whose PC lies in the range, like an instruction
//!   rule. Lanes follow the Mega Drive: bit 1 is the upper (even) byte and bit 0
//!   the lower (odd) byte of a 68000 word, so a word cycle carries both and a
//!   byte cycle one; the Z80 has lane 1 only. A value filter compares the cycle's
//!   right-justified payload. The only status filter is `Ok` (0): the shared bus
//!   completes every watched cycle that way, and a bus-error or open-bus status
//!   is [`DebugError::Unsupported`]. `Pre` rules, `Mark` actions and the Z80's
//!   I/O port cycles are [`DebugError::Unsupported`] too.
//! - `StepUnit::Instruction` runs one instruction of the named CPU, or stops at
//!   a handler entry that comes first. The other CPU keeps running in
//!   lockstep.
//! - `StepUnit::Over` steps a taken call (68000 `BSR`, `JSR`, `TRAP`, Z80
//!   `CALL`, `RST`) to its return address at the stack it left, and any other
//!   instruction as one instruction. `StepUnit::Out` runs until a return pops
//!   above the current stack level. `StepUnit::RunTo` is a private one-shot
//!   instruction breakpoint. All three share the Mega Drive's stack journal
//!   (`top_probe::stack`), fed by the cores' stack boundaries, and the same
//!   60-field limit (`StopDetail::StepLimit`).
//! - `StepUnit::Field` runs to the end of the current field and reports
//!   `FieldEnd` from [`NEO_VIDEO`]. It needs no stoppable run: the session
//!   already stops at every field end.
//! - A stop on a field's last edge still finishes that field (picture, PCM,
//!   card confirmation) and is reported with `field_finalized`.
//! - `StepUnit::Line` has no meaning on this video and answers
//!   [`DebugError::Unsupported`].
//!
//! # Call history
//!
//! The journal is the Mega Drive's: call, return and exception boundaries per
//! CPU, bounded to 64. It is built while the run is observed (a rule, a step or
//! last-writer tracking arms the stoppable path), so after unobserved play it
//! shows nothing until the next armed run rather than a gap.
//!
//! # Last writer
//!
//! Opt-in ([`NeoDebugger::set_writer_tracking`]). While on, every completed
//! CPU write to program RAM or Z80 RAM is kept in a ring of the newest 65 536
//! byte runs, with its CPU, instruction PC, lanes, payload and effect edge in
//! the board's clock domain. Only writes before the exclusive cut count. A query
//! answers the newest covering write, or `UnknownBeforeCoverage` for the span
//! the ring still covers. An independent ring keeps the newest 8192 LSPC
//! words, including palette DMA. Debugger edits do not count as bus writes.
//! A write to the first 128 bytes is placed with the vector-overlay state at
//! the end of the run that retained it.
//!
//! # Mutation (T-NEO-DBG1)
//!
//! Edits, register pokes, undo/redo, the bounded transcript and freezes follow
//! the Mega Drive's contract (`docs/debug-mutation.md`), through the board's
//! [`NeoBoard::write_memory`] and [`NeoBoard::poke_registers`]. Freezes
//! re-apply at every retained field end and a load clears them.
//!
//! # Bus and interrupt telemetry (T-NEO-DBG2)
//!
//! Opt-in ([`NeoDebugger::set_bus_tracking`]). While on, the run takes the observed path
//! and the observer collects the board's [`NeoBusEvent`] facts, which
//! [`super::neo_bus`] pairs into per-master waits, interrupt latencies, the mailbox
//! and the watchdog. Collection is read-only: the same run ends in the same state,
//! digests and PCM with the panel on or off. The facts rewind with the observer.
//!
//! **Cartridge extension point.** `System<NeoGeo>` plugs in with [`NeoBoard::bus_profile`]
//! and [`NeoBoard::bus_time`], and by emitting the same facts from its own run loop (see
//! `top-core`'s NGCD telemetry module header for the list). No cartridge type is
//! named here.
//!
//! # Analysis tools (T-NEO-DBG7)
//!
//! Trace, code/data logger, profiler and guest-fault detectors live in
//! [`super::neo_analysis`], on the same observer and the same host views as the Mega
//! Drive's. They stage facts pass-locally, rewind with the observer and fold once per
//! retained run, and they read no state the run does not already commit. **Cartridge
//! extension points:** [`NeoBoard::CDL_SPACES`] and [`NeoBoard::cdl_target`] (the P ROM
//! and M1 ROM blocks, with the bank latch and NEO-ZMC windows applied),
//! [`NeoBoard::BANKED`] (profile rows qualified by bank), [`NeoBoard::fault_profile`] and
//! [`NeoBoard::sprite_lines`] (the detectors' board inputs).
//! # Line × dot events (T-NEO-DBG4)
//!
//! Opt-in ([`NeoDebugger::set_events_tracking`]). The viewer reads the same observer
//! channel as the bus panel: the board's [`NeoBusEvent`] facts, of which
//! [`NeoBusEvent::feeds_events`] picks the ones it shows. [`super::neo_events`] places
//! each on the beam of the board's grid. Either panel can be on alone, and the
//! observer keeps only what an enabled panel folds. Collection is read-only, as for the
//! bus panel, and the facts rewind with the observer.
//!
//! **Cartridge extension point.** `System<NeoGeo>` plugs in with [`NeoBoard::events_profile`], its
//! raster grid and name, and by emitting the same facts (`LspcWrite`, `PaletteWrite`,
//! `YmWrite`, and the interrupt and mailbox facts of the bus panel). A board that leaves
//! it at `None` answers `Unsupported` and shows no panel.
//!
//! # 68000 map and the GDB stub (T-NEO-GDB)
//!
//! [`NeoBoard::MAIN_MAP`] lists the windows of the 68000 map where a peek answers
//! storage, with what the debugger admits there ([`NeoMapAccess`]) and whether
//! the bytes depend on a board selector or a mirror ([`NeoMapRegion::banked`]).
//! The GDB stub (`top-runtime`, `docs/tools/gdb-stub.md`) serves it as
//! `qXfer:memory-map:read` and drives the session only through `Probe`: reads
//! are the side-effect-free peeks above, writes and register pokes use the
//! mutation path below, and breakpoints and watchpoints are the instruction and
//! access rules above. **Cartridge extension point:** `System<NeoGeo>` fills
//! `MAIN_MAP` with its program ROM, banked windows, work RAM and backup RAM.
//!
//! # Symbols and source (T-NEO-DBG8)
//!
//! [`NeoDebugger::symbols`] holds the author's names and source lines for both
//! CPUs, filled by the host from sidecars (`docs/debug-symbols.md`). They are
//! display data: the machine never reads them and a run is the same with none.
//!
//! - **Names.** The location, the listing rows and their branch targets, stops,
//!   trace and profile rows ([`symbol_at`]) and the byte of a storage block
//!   ([`space_symbol`], through [`NeoBoard::storage_base`]) show the nearest name at
//!   or below an address and the distance from it.
//! - **Source.** [`source_view`] shows the lines around the current instruction from
//!   the CPU's table, with the disassembly of each line when asked.
//! - **Breakpoints.** A `RuleSelector::SourceLine` rule is a breakpoint on every
//!   address that starts the line's code on the rule's CPU, bound to the next line
//!   with code when the requested one has none. [`NeoDebugger::break_at_label`] breaks
//!   at a name.
//! - **Where addresses go.** Neither CPU of the family translates its address
//!   before the bus, so a symbol address is the CPU's logical address. A banked
//!   Z80 window name is the address the CPU sees, not a bank-qualified one.
//!
//! **Cartridge extension point.** `System<NeoGeo>` gets all of this by owning a
//! [`NeoDebugger`], implementing [`NeoBoard::storage_base`] and forwarding the
//! `Probe` methods of `NgcdSession` (`crates/top-session/src/ngcd/debug.rs`) to the
//! same helpers.
//!
//! # Session gate (plan D10, ADR-0005)
//!
//! An active integrity claim closes the gate: the probe is withheld from the
//! host, every operation answers [`DebugError::Refused`], and entering a claim
//! drops every rule and step. Probes, GDB, mutation, cheats and sound-command
//! injection of later cuts go through [`NeoDebugger::admit`] as well.
//!
//! # Determinism
//!
//! While nothing is armed, the session runs the ordinary play path, so the
//! baselines and the identity witness see no debugger. An armed run uses the
//! core's stoppable run (ADR-0013 §§2–3), which retains only the prefix up to
//! the stop. Its PCM is published once, for that prefix.

pub(crate) mod video;

use crate::neogeo::{cdl, cycles::Cycles, mapping};
use crate::ngcd::capture;
use alloc::{
    boxed::Box,
    collections::{BTreeMap, VecDeque},
    string::String,
    sync::Arc,
    vec::Vec,
};
use top_core::{
    DebugRegisterId, Flow, Inspect, M68kRegisters, MasterSlot, NeoBusEvent, Observer, ProbeEvent,
    Rewind, RuleMatch, StopRequest, StopSite, TableKind, Z80Registers,
    observe::{NeoAccess, NeoPcContext, RegisterSample, StackBoundary, StackLevel},
};
use top_host_api::NeoGeoProducerPc;
use top_host_api::{
    AccessFilter, AccessKind, AccessPhase, AccessSpace, AddressSpace, AppliedWrite, CallHistory,
    DebugCpu, DebugError, DebugStop, FreezeEntry, LastWriter, ListingLine, Location,
    MAX_MEMORY_SEARCH_BYTES, MAX_MEMORY_SEARCH_PAGE, MemorySearchPage, MemorySearchRefinement,
    MemorySearchRequest, MemorySearchRevision, MemorySearchRow, MemorySearchSummary,
    MutationChange, MutationOrigin, NeoBusProfile, NeoBusView, NeoEventsProfile, NeoEventsView,
    Register, RegisterPoke, Rule, RuleAction, RuleId, RuleSelector, RuleTrigger, SourceId,
    StepUnit, StopDetail, StopReason, Time, TranscriptEntry, TranscriptView, WriterOrigin,
    Ym2610CommandLogEntry, Ym2610MixControl,
};
use top_probe::expression::{Context, Expression};
use top_probe::listing::{self, Cpu};
use top_probe::{Mux, stack::Goal, symbols::Symbols};

use super::{
    decode_location, m68k_registers,
    memory_search::{self, Candidate, Search},
    mutation::{
        EntryKind, MAX_FREEZE_BYTES, MAX_FREEZE_ENTRIES, MAX_SINGLE_TXN_BYTES, MutationLog,
        register_id, register_name,
    },
    neo_analysis::{Analysis, NeoFaultProfile, Stage, StageMark},
    neo_bus::NeoBusLog,
    neo_events::NeoEventsLog,
    source,
    ym2610::{BoardMeta, Ym2610VgmLog, provenance, samples},
    z80_registers,
};

/// The 68000 main CPU. Same number as on the Mega Drive.
pub const NEO_M68K: SourceId = super::M68K;
/// The Z80 sound CPU. Same number as on the Mega Drive.
pub const NEO_Z80: SourceId = super::Z80;
/// The 68000's 24-bit logical map.
pub const NEO_M68K_SPACE: AddressSpace = super::M68K_SPACE;
/// The Z80's 16-bit logical map.
pub const NEO_Z80_SPACE: AddressSpace = super::Z80_SPACE;

const M68K_MASK: u32 = 0xff_ffff;
const Z80_MASK: u32 = 0xffff;
/// The video timing source that reports field ends (the LSPC).
pub const NEO_VIDEO: SourceId = super::VDP;
const SOURCES: [(SourceId, &str); 3] = [(NEO_VIDEO, "LSPC"), (NEO_M68K, "68000"), (NEO_Z80, "Z80")];
/// Fields a step over, step out or run-to may run before it reports a limit.
const STEP_FIELDS: u8 = 60;
/// Byte runs the last-writer ring keeps.
const WRITER_CAPACITY: usize = 1 << 16;

/// What a host may do with one window of the 68000 map through the debugger.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum NeoMapAccess {
    /// A peek reads it and a debugger edit is admitted (program RAM).
    ReadWrite,
    /// A peek reads it and every edit answers [`DebugError::Refused`]: ROM, and
    /// the video, card, backup and upload windows that are views of a device.
    ReadOnly,
}

/// One window of a board's 68000 map as the debugger reaches it.
///
/// The table is the board's statement of where a peek answers storage. Every
/// address outside it is a device port or open bus, and a peek there answers
/// [`DebugError::Unavailable`]. Hosts read it to describe the map to a client
/// (the GDB stub's `qXfer:memory-map`) without probing the machine.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct NeoMapRegion {
    /// First 68000 address of the window.
    pub start: u32,
    /// Window length in bytes. The window ends at `start + len - 1`.
    pub len: u32,
    /// What the debugger admits there.
    pub access: NeoMapAccess,
    /// True when what a peek returns depends on a board selector at the cut
    /// (a vector overlay, a palette bank, an upload target) or the window
    /// mirrors a smaller block, so the same address names different bytes
    /// at different cuts.
    pub banked: bool,
    /// A short label for listings and tests.
    pub name: &'static str,
}

/// A CPU of the family.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum NeoCpu {
    M68k,
    Z80,
}

impl NeoCpu {
    pub(super) const fn source(self) -> SourceId {
        match self {
            Self::M68k => NEO_M68K,
            Self::Z80 => NEO_Z80,
        }
    }

    fn from_source(source: SourceId) -> Result<Self, DebugError> {
        match source {
            NEO_M68K => Ok(Self::M68k),
            NEO_Z80 => Ok(Self::Z80),
            _ => Err(DebugError::InvalidTarget),
        }
    }

    /// Bus master 0 is the 68000 and master 1 the Z80 on every family board.
    const fn from_master(master: u8) -> Option<Self> {
        match master {
            0 => Some(Self::M68k),
            1 => Some(Self::Z80),
            _ => None,
        }
    }

    pub(super) const fn master(self) -> u8 {
        match self {
            Self::M68k => 0,
            Self::Z80 => 1,
        }
    }

    const fn slot(self) -> MasterSlot {
        match self {
            Self::M68k => MasterSlot::M68000,
            Self::Z80 => MasterSlot::Z80,
        }
    }

    pub(super) const fn mask(self) -> u32 {
        match self {
            Self::M68k => M68K_MASK,
            Self::Z80 => Z80_MASK,
        }
    }

    const fn space(self) -> AddressSpace {
        match self {
            Self::M68k => NEO_M68K_SPACE,
            Self::Z80 => NEO_Z80_SPACE,
        }
    }

    /// The lanes a rule may name on this CPU.
    const fn lanes(self) -> u8 {
        match self {
            Self::M68k => 3,
            Self::Z80 => 1,
        }
    }

    pub(super) const fn listing(self) -> Cpu {
        match self {
            Self::M68k => Cpu::M68k,
            Self::Z80 => Cpu::Z80,
        }
    }
}

/// The board side of the family debugger: read views at an exclusive cut, and
/// the board's own storage and register mutation.
///
/// Running stays with the session, which owns the recovery slots and the
/// output path. A board provides storage and the two CPUs' architectural state.
pub trait NeoBoard {
    /// Every address space of this board: the two CPU maps first, then its
    /// physical storage blocks.
    const SPACES: &'static [(AddressSpace, &'static str)];
    /// Lowest address of each CPU's work RAM, for the memory view's first page.
    const RAM_START: [u32; 2];
    /// Physical byte view of the video RAM.
    const VRAM: AddressSpace;
    /// The physical blocks a freeze or a search may name (writable RAM).
    const FREEZABLE: &'static [AddressSpace];
    /// What the "Bus / IRQ" panel needs to know of this board: its name, its
    /// watchdog period and which waits it can have.
    fn bus_profile(&self) -> NeoBusProfile;
    /// What the line × dot event viewer needs to know of this board: its name and its
    /// raster grid. `None` (the default) is a board without the viewer.
    fn events_profile(&self) -> Option<NeoEventsProfile> {
        None
    }

    /// The windows of the 68000 map where a peek answers storage, in ascending
    /// address order without overlap (see [`NeoMapRegion`]). The cartridge
    /// board fills this in with its program ROM, banked windows, work RAM and
    /// backup RAM; the GDB stub reads it and names no board.
    const MAIN_MAP: &'static [NeoMapRegion];

    /// The physical blocks the code/data logger covers, in the order the host lists them
    /// (T-NEO-DBG7). The cartridge names its P ROM and M1 ROM here.
    const CDL_SPACES: &'static [AddressSpace] = &[];
    /// Whether the board qualifies a profiled address with a bank (the cartridge's P bank
    /// and NEO-ZMC windows). The Neo Geo CD has none.
    const BANKED: bool = false;
    /// What the guest-fault detectors need of the board.
    fn fault_profile(&self) -> NeoFaultProfile {
        NeoFaultProfile::NONE
    }

    /// The board's time at a grid edge, for the telemetry records.
    fn bus_time(&self) -> fn(u64) -> Time;

    /// The physical block and byte offset a CPU access at `address` reaches, for the
    /// blocks of [`Self::CDL_SPACES`] (T-NEO-DBG7). This is the cartridge extension point:
    /// the P ROM bank latch and the NEO-ZMC windows resolve here. `None` for a device port
    /// and for storage the logger does not cover.
    fn cdl_target(&self, _cpu: NeoCpu, _address: u32) -> Option<(AddressSpace, u64)> {
        None
    }

    /// How many sprites are vertically eligible on each displayed line, on the sprite
    /// list at the cut (T-NEO-DBG7). `None` where the board has no such view.
    fn sprite_lines(&self) -> Option<Vec<u16>> {
        None
    }

    /// One physical storage block, or `None` for a space that is not storage.
    fn storage(&self, space: AddressSpace) -> Option<&[u8]>;
    /// One 68000 byte without side effects, or `None` for a device port.
    fn main_byte(&self, address: u32) -> Option<u8>;
    /// One Z80 memory byte without side effects, or `None` for a device port.
    fn sound_byte(&self, address: u16) -> Option<u8>;
    fn main_registers(&self) -> M68kRegisters;
    /// The current or pending 68000 instruction at a debugger cut.
    fn main_pc(&self) -> u32;
    fn sound_registers(&self) -> Z80Registers;
    /// The instruction at the cut, or `None` while the CPU is between
    /// instructions with nothing owed.
    fn location_pc(&self, cpu: NeoCpu) -> Option<u32>;
    /// The physical block and offset a CPU write at `address` lands in, for the
    /// blocks the last-writer ring covers.
    fn writer_target(&self, cpu: NeoCpu, address: u32) -> Option<(AddressSpace, u64)>;
    /// The debugger epoch: it advances when an edit changes the machine.
    fn debug_epoch(&self) -> u64;
    /// The CPU and logical address of byte 0 of a storage block that a CPU maps
    /// linearly, for naming a byte of that block with the CPU's symbols. `None`
    /// for a block that has no linear CPU address.
    fn storage_base(space: AddressSpace) -> Option<(NeoCpu, u32)>;
    /// Write RAM atomically at a canonical cut. Returns the bytes that changed,
    /// in the submitted spaces, as transcript changes.
    ///
    /// # Errors
    /// The refusal. Nothing is applied on error.
    fn write_memory(
        &mut self,
        writes: &[(AddressSpace, u64, Vec<u8>)],
    ) -> Result<Vec<MutationChange>, DebugError>;
    /// Poke registers atomically at a canonical cut and return what changed.
    ///
    /// # Errors
    /// The refusal. Nothing is applied on error.
    fn poke_registers(
        &mut self,
        pokes: &[(DebugRegisterId, u64)],
    ) -> Result<Vec<MutationChange>, DebugError>;
}

/// The stack level a CPU runs at.
fn stack_level<B: NeoBoard>(board: &B, cpu: NeoCpu) -> StackLevel {
    match cpu {
        NeoCpu::M68k => {
            let r = board.main_registers();
            let supervisor = r.sr & 0x2000 != 0;
            StackLevel {
                sp: if supervisor { r.ssp } else { r.usp },
                supervisor,
            }
        }
        NeoCpu::Z80 => StackLevel {
            sp: u32::from(board.sound_registers().sp),
            supervisor: false,
        },
    }
}

/// What a step does when its CPU's instruction ends.
#[derive(Clone, Copy, Debug)]
enum Nav {
    /// One instruction, over or out, decided by the stack journal's goal.
    Stack,
    RunTo(u32),
}

#[derive(Clone, Copy, Debug)]
struct Step {
    id: RuleId,
    unit: StepUnit,
    /// `None` for a field step.
    cpu: Option<NeoCpu>,
    nav: Nav,
}

/// One data write the observer saw.
#[derive(Clone, Copy, Debug)]
struct WriteRecord {
    producer: Option<NeoGeoProducerPc>,
    cpu: NeoCpu,
    address: u32,
    size: u8,
    data: u32,
    at: u64,
    pc: Option<u32>,
}

#[derive(Clone)]
pub(crate) struct NeoMark {
    stack: <Mux as Rewind>::Mark,
    writes: usize,
    video: Option<Box<video::Stage>>,
    bus: usize,
    sound: Option<provenance::Mark>,
    reads: samples::Mark,
    pcs: [Option<u32>; 2],
    stage: StageMark,
    cycles: Option<<Cycles as Rewind>::Mark>,
    cart: Option<mapping::Shadow>,
    cart_cdl: Option<cdl::Checkpoint>,
    ngcd: Option<capture::Mark>,
}

struct Condition {
    cpu: NeoCpu,
    pc: Option<u32>,
    expression: Expression,
}

/// The board-independent rule set: instruction and access rules, one step, the
/// stack journal and the pass-local write log.
#[derive(Default)]
#[allow(clippy::struct_excessive_bools)] // Independent debugger control flags.
pub(crate) struct NeoObserver {
    pub(crate) cart: Option<Box<mapping::Capture>>,
    bus_pcs: Vec<Option<NeoGeoProducerPc>>,
    pub(crate) cycles: Option<Box<Cycles>>,
    pub(crate) cart_cdl: Option<Box<cdl::Log>>,
    pub(crate) ngcd: Option<capture::Capture>,
    rules: BTreeMap<RuleId, Rule>,
    conditions: BTreeMap<RuleId, Condition>,
    // Lent immediately before Insn or After and consumed there. No
    // pending sample crosses an observer mark, replay or resume.
    rule_context: Option<NeoPcContext>,
    /// The addresses of each source-line rule, sorted by the line's code.
    source_pcs: BTreeMap<RuleId, Vec<u32>>,
    step: Option<Step>,
    /// Only its stack journal and step goal are used, through the same
    /// observer the Mega Drive shares.
    mux: Mux,
    /// The instruction in decode on each CPU, for write attribution.
    pcs: [Option<u32>; 2],
    writes: Vec<WriteRecord>,
    track: bool,
    video: Option<Box<video::Stage>>,
    /// Whether the bus telemetry is on, and the facts of this pass.
    bus_on: bool,
    /// Whether the event viewer is on. Either panel keeps the pass's facts.
    events_on: bool,
    /// Whether YM2610 VGM capture is recording `NeoBusEvent::YmWrite` facts.
    vgm_on: bool,
    pub(crate) sound: Option<Box<provenance::Log>>,
    /// The YM2610 sample fetches of this pass, for the sound log and the CDL.
    reads: samples::Reads,
    bus_events: Vec<NeoBusEvent>,
    /// What the trace, the logger, the profiler and the detectors stage (T-NEO-DBG7).
    stage: Stage,
    /// The latest cycle that no device drove, for the event that follows it.
    open: Option<(u64, u32)>,
}

/// What a rule's access range and lanes see of one completed data cycle.
fn access_lanes(cpu: NeoCpu, address: u32, size: u8) -> u8 {
    match cpu {
        NeoCpu::Z80 => 1,
        NeoCpu::M68k if size >= 2 => 3,
        NeoCpu::M68k => 2 >> (address & 1),
    }
}

fn data_kind(kind: top_core::CycleKind) -> Option<AccessKind> {
    use top_core::CycleKind;
    match kind {
        CycleKind::Read | CycleKind::RmwRead => Some(AccessKind::Read),
        CycleKind::Write | CycleKind::RmwWrite => Some(AccessKind::Write),
        _ => None,
    }
}

impl NeoObserver {
    fn wants_condition(&self, master: u8, pc: u32) -> bool {
        !self.conditions.is_empty()
            && self.conditions.values().any(|condition| {
                condition.cpu.master() == master && condition.pc == Some(pc & condition.cpu.mask())
            })
    }

    fn condition_matches(&self, id: RuleId) -> bool {
        let (Some(condition), Some(sample)) = (self.conditions.get(&id), &self.rule_context) else {
            return false;
        };
        condition
            .expression
            .evaluate(&Context::NeoGeo(sample))
            .is_ok_and(|value| value != 0)
    }

    // Only explicit subscriptions can arm a run. The cartridge fetch
    // shadow survives between observed runs for call history and replay.
    fn decode_logging_enabled(&self) -> bool {
        self.cart_cdl.is_some() || self.ngcd.as_ref().is_some_and(capture::Capture::enabled)
    }

    fn rule_space_matches(space: AccessSpace, cpu: NeoCpu) -> bool {
        match space {
            AccessSpace::Architectural(space) => space == cpu.space(),
            AccessSpace::Bus(master) => master == u32::from(cpu.master()),
        }
    }

    fn data_match(
        rule: &Rule,
        cpu: NeoCpu,
        kind: AccessKind,
        cycle: NeoAccess,
    ) -> Option<AccessSpace> {
        if rule.source != cpu.source() {
            return None;
        }
        let (RuleSelector::Access {
            space,
            addresses,
            kind: wanted,
            lanes,
            value,
            ..
        }
        | RuleSelector::ConditionalAccess {
            access:
                AccessFilter {
                    space,
                    addresses,
                    kind: wanted,
                    lanes,
                    value,
                    ..
                },
            ..
        }) = &rule.selector
        else {
            return None;
        };
        let mask = if *lanes == 0 { cpu.lanes() } else { *lanes };
        (*wanted == kind
            && Self::rule_space_matches(*space, cpu)
            && value.is_none_or(|v| v == u64::from(cycle.value))
            && Self::data_hit(addresses, mask, cycle.lanes, cycle.address))
        .then_some(*space)
    }

    /// Whether a data cycle hits an access rule, by the Mega Drive's lane rule:
    /// a word cycle matches once even when both bytes are watched.
    fn data_hit(
        addresses: &core::ops::RangeInclusive<u64>,
        wanted: u8,
        lanes: u8,
        address: u32,
    ) -> bool {
        let first = u64::from(address);
        let selected = lanes & wanted;
        if lanes == 3 {
            (selected & 2 != 0 && addresses.contains(&first))
                || (selected & 1 != 0 && addresses.contains(&(first + 1)))
        } else {
            selected != 0 && addresses.contains(&first)
        }
    }
}

impl Observer for NeoObserver {
    type Reason = Vec<RuleMatch<StopDetail>>;
    const ENABLED: bool = true;
    const STACK_BOUNDARIES: bool = true;
    const NEO_BUS_TELEMETRY: bool = true;
    const RULE_EVENTS: bool = true;
    const PHYSICAL_EVIDENCE: bool = true;

    fn wants_neo_writers(&self) -> bool {
        self.track
    }

    fn wants_ngcd_dma(&self, target: top_core::NeoDmaTarget) -> bool {
        target == top_core::NeoDmaTarget::Palette
            || self.ngcd.as_ref().is_some_and(capture::Capture::enabled)
    }

    fn neo_video_line(&mut self, at: Time, line: top_core::observe::neo_video::NeoVideoLine) {
        if let Some(video) = &mut self.video {
            video.picture.render(at, line);
        }
    }

    fn neo_vram_write(&mut self, at: Time, address: u16, value: u16) {
        let producer = self.video_pc();
        let instruction_edge = self.video_start();
        if let Some(video) = &mut self.video {
            video.pass.push(&top_host_api::NeoGeoVideoWrite {
                at,
                producer,
                instruction_edge,
                index: address,
                bank: None,
                value,
                lanes: 3,
                dma_beat: None,
            });
        }
    }

    fn wants_physical_evidence(&self) -> bool {
        self.cycles.is_some() || self.wants_physical_decode()
    }

    fn physical_fetch_window(&mut self, window: top_core::observe::FetchWindow) {
        if let Some(cart) = &mut self.cart {
            cart.shadow.window(window);
        }
    }

    fn physical_cycle(&mut self, seq: u32, parts: &[top_core::observe::EvidenceRecord]) {
        if let Some(video) = &mut self.video {
            if let Some(row) = parts.first() {
                video.cd_cycle(row);
            }
            self.palette_write(parts, 0);
        }
        if let Some(capture) = &mut self.ngcd {
            capture.cycle(seq, parts);
        }
    }

    fn ngcd_dma(
        &mut self,
        parts: &[top_core::observe::EvidenceRecord],
        sources: &[Option<(top_core::observe::PhysicalSpan, u64)>],
        skipped: u64,
        source_lost: bool,
    ) {
        if let Some(capture) = &mut self.ngcd {
            capture.sample(0, parts, sources, skipped, source_lost);
        }
        if self.track {
            self.palette_write(parts, skipped);
        }
    }

    fn ngcd_program(&mut self, pc: u32, a0: u32, program: &[u8]) {
        if let Some(capture) = &mut self.ngcd {
            capture.load_entry(pc, a0, program);
        }
    }

    fn ngcd_buffer(&mut self, at: Time, sector: Option<(u16, Option<u32>)>) {
        if let Some(capture) = &mut self.ngcd {
            capture.buffer(at, sector);
        }
    }

    fn record_evidence(&mut self, row: &top_core::observe::EvidenceRecord) {
        if let Some(cart) = &mut self.cart {
            cart.fragment(row);
        }
        if self.track {
            self.palette_write(core::slice::from_ref(row), 0);
        }
        if let Some(cycles) = &mut self.cycles {
            let pc = self
                .cart
                .as_ref()
                .and_then(|cart| cart.shadow.pc(usize::from(row.part.event.producer.0)))
                .filter(|_| {
                    !matches!(
                        row.kind,
                        top_core::observe::EvidenceKind::Cycle {
                            kind: top_core::CycleKind::Fetch,
                            ..
                        }
                    )
                });
            cycles.record(row, pc);
        }
        if let Some(log) = &mut self.cart_cdl {
            log.fragment(row);
        }
    }

    fn physical_cycle_end(&mut self, seq: u32) {
        if let Some(cart) = &mut self.cart {
            cart.shadow.cycle(seq);
        }
        if let Some(log) = &mut self.cart_cdl {
            log.cycle(
                seq,
                core::array::from_fn(|i| self.cart.as_ref().and_then(|cart| cart.shadow.pc(i))),
            );
        }
    }

    fn wants_physical_decode(&self) -> bool {
        self.track || self.cart.is_some() || self.decode_logging_enabled()
    }

    fn physical_decode(&mut self, at: Time, event: top_core::observe::DecodeEvent) {
        if let Some(cd) = self.video.as_mut().and_then(|video| video.cd.as_mut()) {
            let _ = cd.decode(event);
        }
        let decoded = self
            .cart
            .as_mut()
            .and_then(|cart| cart.shadow.decode(event));
        if let Some(part) = &decoded {
            self.stage.decoded(at, part);
        }
        if let Some(log) = &mut self.cart_cdl {
            log.decode(at, event, decoded.map(|part| part.origin));
        }
        if let Some(capture) = &mut self.ngcd {
            capture.decode(at, event);
            if let Some(part) = capture.decoder().and_then(|decoder| decoder.decode(event)) {
                self.stage.decoded(at, &part);
            }
        }
    }

    fn wants_pc_registers(&self, master: u8, pc: u32) -> bool {
        self.stage.wants_registers(master)
            || self.wants_condition(master, pc)
            || (master == 0
                && capture::load_vector(pc)
                && self.ngcd.as_ref().is_some_and(capture::Capture::enabled))
    }

    fn neo_pc_registers(&mut self, sample: RegisterSample, context: impl FnOnce() -> NeoPcContext) {
        let (master, pc) = match sample {
            RegisterSample::M68k { pc, .. } => (0, pc),
            RegisterSample::Z80(regs) => (1, Some(u32::from(regs.pc))),
        };
        if self.stage.wants_registers(master) {
            self.stage.registers(sample);
        }
        // A CD load entry can request A0 independently of trace and rules.
        if pc.is_some_and(|pc| self.wants_condition(master, pc)) {
            self.rule_context = Some(context());
        }
    }

    fn neo_access_registers(&mut self, event: &ProbeEvent, context: impl FnOnce() -> NeoPcContext) {
        if self.conditions.is_empty() {
            return;
        }
        let ProbeEvent::After {
            master,
            addr,
            size,
            data,
            kind,
            ..
        } = *event
        else {
            return;
        };
        let (Some(cpu), Some(access)) = (NeoCpu::from_master(master), data_kind(kind)) else {
            return;
        };
        let cycle = NeoAccess {
            address: addr & cpu.mask(),
            width: size as u8,
            lanes: access_lanes(cpu, addr, size as u8),
            value: data,
        };
        if self.conditions.iter().any(|(id, condition)| {
            condition.pc.is_none()
                && Self::data_match(&self.rules[id], cpu, access, cycle).is_some()
        }) {
            let mut sample = context();
            sample.access = Some(cycle);
            self.rule_context = Some(sample);
        }
    }

    fn md_registers(&mut self, regs: Option<RegisterSample>) {
        if let Some(sample) = regs {
            self.stage.registers(sample);
        }
    }

    fn md_stack(&mut self, master: u8, event: StackBoundary, bank: u16) {
        // The stack callback carries no proof of the return mapping.
        if let Some(cart) = &mut self.cart {
            cart.shadow.boundary(master, event);
        }
        if let Some(log) = &mut self.cart_cdl {
            log.boundary(master, event);
        }
        if let Some(capture) = &mut self.ngcd {
            capture.boundary(master, event);
        }
        self.stage.boundary(master, event, None);
        self.mux.md_stack(master, event, bank);
    }

    fn wants_neo_bus(&self) -> bool {
        self.bus_on || self.events_on || self.vgm_on || self.wants_neo_sound()
    }

    fn wants_neo_sound(&self) -> bool {
        self.sound
            .as_deref()
            .is_some_and(provenance::Log::recording)
    }

    fn neo_bus(&mut self, event: NeoBusEvent) {
        if let Some(log) = self.sound.as_mut().filter(|log| log.recording()) {
            let shadow = self
                .cart
                .as_ref()
                .map(|cart| &cart.shadow)
                .or_else(|| self.ngcd.as_ref().and_then(capture::Capture::shadow));
            log.stage(event, shadow, self.ngcd.as_ref());
        }
        if (self.bus_on && event.feeds_bus())
            || (self.events_on && event.feeds_events())
            || (self.vgm_on && matches!(event, NeoBusEvent::YmWrite { .. }))
        {
            if let Some(cart) = &self.cart {
                self.bus_pcs.push(cart.shadow.event(event));
            }
            self.bus_events.push(event);
        }
    }

    fn wants_neo_pcm(&self) -> bool {
        self.wants_neo_sound()
            || self.cart_cdl.is_some()
            || self.ngcd.as_ref().is_some_and(capture::Capture::analyzing)
    }

    fn neo_pcm_read(&mut self, read: top_core::NeoPcmRead) {
        let order = self.sound.as_deref().map_or(0, provenance::Log::staged);
        let prefix = self.ngcd.as_ref().and_then(capture::Capture::pcm_prefix);
        self.reads.push(read, order, prefix);
    }

    fn event(&mut self, _: u8, _: &top_core::Event) {}
    fn apply(&mut self, _: u16, applied: &top_core::Apply) {
        if applied.status == top_core::CycleStatus::OpenBus {
            self.open = Some((applied.at.edge, applied.addr));
        }
    }

    #[allow(clippy::too_many_lines)] // One match over the family's probe events.
    fn probe(&mut self, event: &ProbeEvent, resumed: bool) -> Flow<Self::Reason> {
        if let Some(capture) = &mut self.ngcd {
            capture.probe(event);
        }
        if let Some(log) = &mut self.cart_cdl {
            log.probe(event);
        }
        let mut matches = Vec::new();
        if let ProbeEvent::InsnEnd { master, .. } = *event
            && let Some(cpu) = NeoCpu::from_master(master)
        {
            self.stage.insn_end(cpu);
        }
        match *event {
            ProbeEvent::Insn { master, pc, at } => {
                let Some(cpu) = NeoCpu::from_master(master) else {
                    return Flow::Continue;
                };
                let pc = pc & cpu.mask();
                self.pcs[usize::from(master)] = Some(pc);
                // Video attribution can run alongside generation-aware tracing.
                if let Some(cd) = self.video.as_mut().and_then(|video| video.cd.as_mut()) {
                    cd.start(master, pc, at, false);
                }
                let decoder = self
                    .cart
                    .as_mut()
                    .map(|cart| &mut cart.shadow)
                    .or_else(|| self.ngcd.as_mut().and_then(capture::Capture::decoder));
                if let Some(decoder) = decoder {
                    let profile = self.stage.decoded_start(cpu, pc, at);
                    decoder.start(master, pc, at, profile);
                } else {
                    self.stage.insn(cpu, pc, at, None);
                }
                for (&rule_id, rule) in &self.rules {
                    if rule.source != cpu.source() {
                        continue;
                    }
                    match &rule.selector {
                        RuleSelector::Instruction { pc: wanted } if *wanted == pc => {
                            matches.push(RuleMatch {
                                rule_id,
                                reason: StopDetail::Instruction { pc },
                            });
                        }
                        RuleSelector::Conditional {
                            trigger: RuleTrigger::Pc(wanted),
                            ..
                        } if *wanted == pc && self.condition_matches(rule_id) => {
                            matches.push(RuleMatch {
                                rule_id,
                                reason: StopDetail::Instruction { pc },
                            });
                        }
                        RuleSelector::SourceLine { .. }
                            if self
                                .source_pcs
                                .get(&rule_id)
                                .is_some_and(|pcs| pcs.contains(&pc)) =>
                        {
                            matches.push(RuleMatch {
                                rule_id,
                                reason: StopDetail::Instruction { pc },
                            });
                        }
                        RuleSelector::Access {
                            space,
                            addresses,
                            kind: AccessKind::Execute,
                            phase,
                            ..
                        } if Self::rule_space_matches(*space, cpu)
                            && addresses.contains(&u64::from(pc)) =>
                        {
                            matches.push(RuleMatch {
                                rule_id,
                                reason: StopDetail::Access {
                                    space: *space,
                                    address: u64::from(pc),
                                    kind: AccessKind::Execute,
                                    lanes: 0,
                                    phase: *phase,
                                    value: None,
                                    status: None,
                                },
                            });
                        }
                        _ => {}
                    }
                }
                self.rule_context = None;
                if let Some(step) = self.step
                    && step.cpu == Some(cpu)
                    && let Nav::RunTo(target) = step.nav
                    && target == pc
                {
                    matches.push(RuleMatch {
                        rule_id: step.id,
                        reason: StopDetail::Step(step.unit),
                    });
                }
            }
            ProbeEvent::InsnEnd { master, at } | ProbeEvent::HandlerEntry { master, at, .. } => {
                if let Some(step) = self.step
                    && let Some(cpu) = step.cpu
                    && cpu.master() == master
                    && matches!(step.nav, Nav::Stack)
                    && self.mux.step_complete(cpu.slot(), at)
                {
                    // The core adds the accepted edge when projecting the handler receipt.
                    let reason = match *event {
                        ProbeEvent::HandlerEntry { pc, .. } => StopDetail::HandlerEntry {
                            pc,
                            accepted_at: None,
                        },
                        _ => StopDetail::Step(step.unit),
                    };
                    matches.push(RuleMatch {
                        rule_id: step.id,
                        reason,
                    });
                }
            }
            ProbeEvent::Accept { master, kind, at } => {
                if let Some(cart) = &mut self.cart {
                    cart.shadow.accept(master, kind);
                }
                if let Some(decoder) = self.ngcd.as_mut().and_then(capture::Capture::decoder) {
                    decoder.accept(master, kind);
                }
                if let Some(cd) = self.video.as_mut().and_then(|video| video.cd.as_mut()) {
                    cd.accept(master, kind);
                }
                if let (0, top_core::InputKind::Reset, Some(video)) =
                    (master, kind, &mut self.video)
                {
                    video.picture.reset_buffers();
                }
                self.stage.accept(master, kind, at);
                // An interrupt or reset entry stacks on behalf of no instruction.
                if let Some(pc) = self.pcs.get_mut(usize::from(master)) {
                    *pc = None;
                }
            }
            ProbeEvent::After {
                master,
                addr,
                size,
                pc: origin,
                kind,
                data,
                at,
            } => {
                let Some(cpu) = NeoCpu::from_master(master) else {
                    return Flow::Continue;
                };
                self.stage.access(
                    cpu,
                    addr,
                    size as u8,
                    data,
                    kind,
                    at,
                    origin.or(self.pcs[usize::from(master)]),
                );
                if cpu == NeoCpu::M68k
                    && matches!(
                        kind,
                        top_core::CycleKind::Read | top_core::CycleKind::RmwRead
                    )
                    && self.open == Some((at, addr))
                {
                    let pc = origin.or(self.pcs[usize::from(master)]);
                    self.stage.open_read(addr, at, pc);
                }
                let Some(access) = data_kind(kind) else {
                    return Flow::Continue;
                };
                let address = addr & cpu.mask();
                let bytes = size as u8;
                if self.track && access == AccessKind::Write && !resumed {
                    self.writes.push(WriteRecord {
                        producer: self
                            .cart
                            .as_ref()
                            .and_then(|cart| cart.shadow.pc(usize::from(master))),
                        cpu,
                        address,
                        size: bytes,
                        data,
                        at,
                        pc: self.pcs[usize::from(master)],
                    });
                }
                let lanes = access_lanes(cpu, address, bytes);
                let cycle = NeoAccess {
                    address,
                    width: bytes,
                    lanes,
                    value: data,
                };
                for (&rule_id, rule) in &self.rules {
                    let Some(space) = Self::data_match(rule, cpu, access, cycle) else {
                        continue;
                    };
                    if !self.conditions.contains_key(&rule_id) || self.condition_matches(rule_id) {
                        matches.push(RuleMatch {
                            rule_id,
                            reason: StopDetail::Access {
                                space,
                                address: u64::from(address),
                                kind: access,
                                lanes,
                                phase: AccessPhase::Post,
                                value: Some(u64::from(data)),
                                status: Some(0),
                            },
                        });
                    }
                }
                self.rule_context = None;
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

impl Rewind for NeoObserver {
    type Mark = NeoMark;

    fn mark(&mut self) -> NeoMark {
        NeoMark {
            stack: self.mux.mark(),
            cart: self.cart.as_ref().map(|cart| cart.shadow.clone()),
            writes: self.writes.len(),
            video: self.video.clone(),
            bus: self.bus_events.len(),
            sound: self.sound.as_deref().map(provenance::Log::mark),
            reads: self.reads.mark(),
            pcs: self.pcs,
            stage: self.stage.mark(),
            cycles: self.cycles.as_deref_mut().map(Rewind::mark),
            cart_cdl: self.cart_cdl.as_deref_mut().map(Rewind::mark),
            ngcd: self.ngcd.as_mut().and_then(capture::Capture::mark),
        }
    }

    fn rewind(&mut self, mark: &NeoMark) {
        if let (Some(capture), Some(position)) = (&mut self.ngcd, &mark.ngcd) {
            capture.rewind(position);
        }
        self.rule_context = None;
        self.mux.rewind(&mark.stack);
        self.writes.truncate(mark.writes);
        self.video.clone_from(&mark.video);
        self.bus_events.truncate(mark.bus);
        self.bus_pcs.truncate(mark.bus);
        if let (Some(log), Some(position)) = (&mut self.sound, mark.sound) {
            log.rewind(position);
        }
        self.reads.rewind(mark.reads);
        if let (Some(cart), Some(shadow)) = (&mut self.cart, &mark.cart) {
            cart.shadow.clone_from(shadow);
        }
        self.pcs = mark.pcs;
        self.stage.rewind(&mark.stage);
        if let (Some(cycles), Some(position)) = (&mut self.cycles, &mark.cycles) {
            cycles.rewind(position);
        }
        if let (Some(log), Some(position)) = (&mut self.cart_cdl, &mark.cart_cdl) {
            log.rewind(position);
        }
    }
}

/// One run of bytes a CPU wrote, in a physical block.
struct WriterRun {
    producer: Option<NeoGeoProducerPc>,
    space: AddressSpace,
    offset: u64,
    len: u8,
    write: AppliedWrite,
}

/// The newest CPU writes to the covered RAM, and the span they cover.
struct Writers {
    /// The edge coverage starts at. `None` until the next observed run anchors it.
    from: Option<Time>,
    runs: VecDeque<WriterRun>,
    video: video::Log,
}

/// Rules, step, history and mutation shared by every family board.
pub(crate) struct NeoDebugger {
    pub(crate) exec: Inspect<NeoObserver>,
    next_id: RuleId,
    /// Fields left before a navigation step reports its limit.
    remaining: u8,
    observed_until: Option<Time>,
    writers: Option<Writers>,
    mutations: MutationLog,
    freezes: Vec<FreezeEntry>,
    next_freeze: u64,
    search: Option<Box<Search>>,
    bus: Option<NeoBusLog>,
    bus_epoch: u64,
    /// Trace, code/data logger, profiler and guest-fault detectors (T-NEO-DBG7).
    pub(crate) analysis: Analysis,
    /// Author names and source lines of both CPUs (T-NEO-DBG8). Display data:
    /// the machine never reads them.
    pub(crate) symbols: Symbols,
    pub(crate) symbol_revision: u64,
    // Outlives cdl.stop so frozen readers can verify uninterrupted access.
    pub(crate) cart_access: Option<Arc<()>>,
    events: Option<NeoEventsLog>,
    events_epoch: u64,
    /// Host-only YM2610 presentation mute/solo selection (T-NEO-DBG5).
    pub(crate) ym2610_mix: Ym2610MixControl,
    /// Bounded log of recent sound commands sent through the player.
    pub(crate) sound_commands: VecDeque<Ym2610CommandLogEntry>,
    /// Opt-in YM2610 VGM capture log.
    pub(crate) vgm: Option<Ym2610VgmLog>,
}

impl Default for NeoDebugger {
    fn default() -> Self {
        Self {
            exec: Inspect::trace(NeoObserver::default(), TableKind::Fast),
            next_id: 1,
            remaining: 0,
            observed_until: None,
            writers: None,
            mutations: MutationLog::default(),
            freezes: Vec::new(),
            next_freeze: 1,
            search: None,
            bus: None,
            bus_epoch: 0,
            analysis: Analysis::default(),
            symbols: Symbols::neo_geo(),
            symbol_revision: 0,
            cart_access: None,
            events: None,
            events_epoch: 0,
            ym2610_mix: Ym2610MixControl::default(),
            sound_commands: VecDeque::new(),
            vgm: None,
        }
    }
}

impl NeoDebugger {
    pub(crate) fn reset_ngcd_capture(&mut self, cut: Time) {
        if let Some(capture) = &mut self.exec.obs.ngcd {
            capture.reset(cut);
        }
    }

    /// An ordinary edit invalidates live fetches and pins. Frozen readers
    /// still own immutable images from before the edit.
    fn clear_live_cycles(&mut self) {
        if let Some(cart) = &mut self.exec.obs.cart {
            cart.invalidate();
        }
        if let Some(video) = &mut self.exec.obs.video {
            video.invalidate();
        }
        if let Some(cycles) = &mut self.exec.obs.cycles {
            cycles.clear();
        }
        if let Some(log) = &mut self.exec.obs.cart_cdl {
            log.clear();
        }
    }

    /// A discontinuity also revokes readers of the previous capture.
    pub(crate) fn reset_cycles(&mut self) {
        self.clear_live_cycles();
        self.exec.obs.pcs = [None; 2];
        self.cart_access = self.exec.obs.cart_cdl.is_some().then(|| Arc::new(()));
    }

    /// The D10 session gate: an active integrity claim refuses the debugger.
    pub(crate) const fn admit(claimed: bool) -> Result<(), DebugError> {
        if claimed {
            Err(DebugError::Refused)
        } else {
            Ok(())
        }
    }

    /// Whether the next run must take the stoppable path. A field step does
    /// not: the session stops at the field end it runs to anyway.
    pub(crate) fn armed(&self) -> bool {
        self.exec.obs.step.is_some_and(|step| step.cpu.is_some())
            || self
                .exec
                .obs
                .rules
                .values()
                .any(|rule| !matches!(rule.selector, RuleSelector::Field { .. }))
            || self.exec.obs.track
            || self.bus.is_some()
            || self.analysis.active()
            || self.events.is_some()
            || self.exec.obs.vgm_on
            || self.exec.obs.wants_neo_sound()
            || self.exec.obs.cycles.is_some()
            || self.exec.obs.decode_logging_enabled()
    }

    /// Whether a step is still armed after a stop.
    pub(crate) const fn step_pending(&self) -> bool {
        self.exec.obs.step.is_some()
    }

    /// Whether freezes wait for a retained field end.
    pub(crate) fn has_freezes(&self) -> bool {
        !self.freezes.is_empty()
    }

    /// Settle the field a run just finished: complete a field step and report
    /// a navigation step that outlived its fields.
    pub(crate) fn field_boundary<B: NeoBoard>(
        &mut self,
        board: &B,
        at: Time,
        index: u64,
    ) -> Vec<DebugStop> {
        self.analysis.field(board, at);
        let mut stops = Vec::new();
        for (&id, rule) in &self.exec.obs.rules {
            if rule.selector == (RuleSelector::Field { index }) {
                stops.push(field_end(id, at));
            }
        }
        if let Some(Step {
            id,
            unit: StepUnit::Field,
            ..
        }) = self.exec.obs.step
        {
            stops.push(field_end(id, at));
            self.cancel_step();
        }
        if self.remaining != 0 {
            self.remaining -= 1;
            if self.remaining == 0
                && let Some(Step {
                    id,
                    unit,
                    cpu: Some(cpu),
                    ..
                }) = self.exec.obs.step
            {
                stops.push(DebugStop {
                    source: cpu.source(),
                    detail: StopDetail::StepLimit {
                        unit,
                        fields: STEP_FIELDS,
                    },
                    ..field_end(id, at)
                });
                self.cancel_step();
            }
        }
        stops.sort_unstable_by_key(|stop| stop.rule_id);
        stops
    }

    /// A load or rewind replaced the timeline: forget history and the step, and
    /// everything that was anchored to the old one. Freezes and searches name
    /// bytes of the old state, so they go too.
    pub(crate) fn loaded(&mut self) {
        self.exec.invalidate_history();
        self.cancel_step();
        self.observed_until = None;
        self.exec.obs.mux.reset_stack([None; 2]);
        self.exec.obs.writes.clear();
        if let Some(video) = &mut self.exec.obs.video {
            video.pass = video::Log::default();
            video.picture = video::Picture::default();
        }
        self.exec.obs.pcs = [None; 2];
        if let Some(writers) = &mut self.writers {
            writers.from = None;
            writers.video = video::Log::default();
            writers.runs.clear();
        }
        self.mutations.mark_historical();
        self.freezes.clear();
        self.search = None;
        self.exec.obs.bus_events.clear();
        self.exec.obs.bus_pcs.clear();
        self.exec.obs.reads.clear();
        self.exec.obs.stage.clear();
        self.analysis.discontinuity();
        self.cart_access = None;
        self.reset_cycles();
        if let Some(log) = &mut self.bus {
            self.bus_epoch = self.bus_epoch.wrapping_add(1);
            log.discontinuity(self.bus_epoch);
        }
        if let Some(log) = &mut self.events {
            self.events_epoch = self.events_epoch.wrapping_add(1);
            log.discontinuity(self.events_epoch);
        }
        self.clear_sound_log();
        self.exec.obs.vgm_on = false;
        self.vgm = None;
    }

    /// Drop every rule and step, for an integrity claim.
    pub(crate) fn reset(&mut self) {
        self.loaded();
        self.exec.obs.cycles = None;
        self.exec.obs.cart_cdl = None;
        self.exec.obs.cart = None;
        self.cart_access = None;
        if let Some(capture) = &mut self.exec.obs.ngcd {
            capture.disable();
        }
        let ids: Vec<_> = self.exec.obs.rules.keys().copied().collect();
        for id in ids {
            self.exec.obs.rules.remove(&id);
            self.exec.invalidate_rule(id);
        }
        self.exec.obs.conditions.clear();
        self.exec.obs.source_pcs.clear();
        self.exec.obs.track = false;
        self.exec.obs.video = None;
        self.writers = None;
        self.analysis.off();
        self.exec.obs.stage.cap = None;
        self.exec.obs.stage.clear();
        self.set_bus_off();
        self.set_events_off();
        self.exec.obs.vgm_on = false;
        self.vgm = None;
        self.sound_commands.clear();
    }

    pub(crate) fn record_sound_command(&mut self, at: Time, command: u8, reply_before: u8) {
        const MAX_COMMANDS: usize = 32;
        if let Some(log) = &mut self.exec.obs.sound {
            log.host(at.edge, Some(command));
        }
        if self.sound_commands.len() >= MAX_COMMANDS {
            self.sound_commands.pop_front();
        }
        self.sound_commands.push_back(Ym2610CommandLogEntry {
            at,
            command,
            reply_before,
        });
    }

    pub(crate) fn start_sound_log(
        &mut self,
        cut: Time,
        gate: bool,
        meta: BoardMeta,
        snap: &top_core::neogeo::OpnbSnapshot,
    ) -> Result<(), DebugError> {
        if let Some(capture) = &mut self.exec.obs.ngcd {
            capture.start_sound(cut)?;
        }
        self.exec.obs.sound = Some(Box::new(meta.sound_log(cut.edge, gate, snap)));
        Ok(())
    }

    pub(crate) fn stop_sound_log(&mut self, cut: Time) {
        if let Some(log) = &mut self.exec.obs.sound {
            log.stop(cut.edge);
        }
        if let Some(capture) = &mut self.exec.obs.ngcd {
            capture.stop_sound();
        }
    }

    pub(crate) fn clear_sound_log(&mut self) {
        self.exec.obs.sound = None;
        if let Some(capture) = &mut self.exec.obs.ngcd {
            capture.stop_sound();
        }
    }

    pub(crate) fn set_vgm_capture(
        &mut self,
        recording: bool,
        meta: BoardMeta,
        cut: u64,
        selected: (u8, u8),
    ) {
        if recording {
            self.vgm = Some(Ym2610VgmLog::start(meta, cut, selected));
            self.exec.obs.vgm_on = true;
        } else {
            if let Some(log) = &mut self.vgm {
                log.stop(cut);
            }
            self.exec.obs.vgm_on = false;
        }
    }

    pub(crate) fn clear_vgm_capture(&mut self) {
        self.exec.obs.vgm_on = false;
        self.vgm = None;
    }

    fn allocate(&mut self) -> Result<RuleId, DebugError> {
        let id = self.next_id;
        self.next_id = id.checked_add(1).ok_or(DebugError::QueueFull)?;
        Ok(id)
    }

    fn cancel_step(&mut self) {
        self.remaining = 0;
        if let Some(step) = self.exec.obs.step.take() {
            self.exec.obs.mux.disarm_step();
            self.exec.invalidate_rule(step.id);
        }
    }

    pub(crate) fn rules(&self) -> Vec<(RuleId, Rule)> {
        self.exec
            .obs
            .rules
            .iter()
            .map(|(&id, rule)| (id, rule.clone()))
            .collect()
    }

    /// Validate an access rule against its CPU and the contract above.
    fn validate_access(rule: &Rule, cpu: NeoCpu) -> Result<(), DebugError> {
        let (RuleSelector::Access {
            space,
            addresses,
            kind,
            lanes,
            phase,
            value,
            status,
            action,
        }
        | RuleSelector::ConditionalAccess {
            access:
                AccessFilter {
                    space,
                    addresses,
                    kind,
                    lanes,
                    phase,
                    value,
                    status,
                },
            options: top_host_api::RuleOptions { action, .. },
        }) = &rule.selector
        else {
            return Err(DebugError::Unsupported);
        };
        if !NeoObserver::rule_space_matches(*space, cpu) {
            return Err(DebugError::Unsupported);
        }
        if *phase != AccessPhase::Post
            || *action != RuleAction::Stop
            || status.is_some_and(|status| status != 0)
        {
            return Err(DebugError::Unsupported);
        }
        if addresses.is_empty() || *addresses.end() > u64::from(cpu.mask()) {
            return Err(DebugError::InvalidTarget);
        }
        if *kind == AccessKind::Execute {
            if *lanes != 0 || value.is_some() || status.is_some() {
                return Err(DebugError::InvalidTarget);
            }
            return Ok(());
        }
        let widest = match cpu {
            NeoCpu::M68k => 0xffff,
            NeoCpu::Z80 => 0xff,
        };
        if (*lanes == 0 && matches!(rule.selector, RuleSelector::Access { .. }))
            || *lanes & !cpu.lanes() != 0
            || value.is_some_and(|v| v > widest)
        {
            return Err(DebugError::InvalidTarget);
        }
        Ok(())
    }

    /// Compile before replacing the old rule or invalidating its resume key.
    pub(crate) fn install(
        &mut self,
        rule: Rule,
        old: Option<RuleId>,
        cd: bool,
    ) -> Result<RuleId, DebugError> {
        let (pc, options) = match &rule.selector {
            RuleSelector::Conditional {
                trigger: RuleTrigger::Pc(pc),
                options,
            } => (Some(*pc), options),
            RuleSelector::ConditionalAccess { access, options }
                if access.kind != AccessKind::Execute =>
            {
                (None, options)
            }
            _ => return self.install_plain(rule, old),
        };
        let cpu = NeoCpu::from_source(rule.source)?;
        if pc.is_some_and(|pc| pc > cpu.mask()) {
            return Err(DebugError::InvalidTarget);
        }
        if options.action != RuleAction::Stop || options.once || options.every.is_some() {
            return Err(DebugError::Unsupported);
        }
        if pc.is_none() {
            Self::validate_access(&rule, cpu)?;
            // Native access filters can also be installed without an expression.
            if options.condition.is_none() {
                return self.insert(rule, old);
            }
        }
        let text = options
            .condition
            .as_deref()
            .filter(|text| !text.trim().is_empty())
            .ok_or(DebugError::InvalidCondition { offset: 0 })?;
        let expression = Expression::compile_neo(text, cd, pc.is_none()).map_err(|error| {
            DebugError::InvalidCondition {
                offset: error.offset,
            }
        })?;
        let condition = Condition {
            cpu,
            pc,
            expression,
        };
        let id = self.insert(rule, old)?;
        self.exec.obs.conditions.insert(id, condition);
        Ok(id)
    }

    fn install_plain(&mut self, rule: Rule, old: Option<RuleId>) -> Result<RuleId, DebugError> {
        // A field rule belongs to the video source: it is run-to-field.
        if matches!(rule.selector, RuleSelector::Field { .. }) {
            if rule.source != NEO_VIDEO {
                return Err(DebugError::InvalidTarget);
            }
            return self.insert(rule, old);
        }
        let cpu = NeoCpu::from_source(rule.source)?;
        match &rule.selector {
            RuleSelector::Instruction { pc } => {
                if *pc > cpu.mask() {
                    return Err(DebugError::InvalidTarget);
                }
            }
            RuleSelector::Access { .. } => Self::validate_access(&rule, cpu)?,
            RuleSelector::SourceLine { .. } => return self.install_source(cpu, rule, old),
            _ => return Err(DebugError::Unsupported),
        }
        self.insert(rule, old)
    }

    /// A `file:line` rule: it stops at every address the line's code starts at
    /// on this CPU. A request for a line without code binds to the next line that
    /// has some, and the rule records which. The same addresses are one rule.
    fn install_source(
        &mut self,
        cpu: NeoCpu,
        mut rule: Rule,
        old: Option<RuleId>,
    ) -> Result<RuleId, DebugError> {
        let RuleSelector::SourceLine {
            file,
            line,
            bound_line,
        } = &mut rule.selector
        else {
            return Err(DebugError::Unsupported);
        };
        if *line == 0 {
            return Err(DebugError::InvalidTarget);
        }
        let table = self.symbols.source_lines_for(cpu.listing());
        let pcs = source::bind(table, file, *line, bound_line)?;
        let same = self.exec.obs.source_pcs.iter().find(|&(id, prior)| {
            Some(*id) != old && *prior == pcs && self.exec.obs.rules[id].source == rule.source
        });
        if let Some((&id, _)) = same {
            return if old.is_none() {
                Ok(id)
            } else {
                Err(DebugError::InvalidTarget)
            };
        }
        let id = self.insert(rule, old)?;
        self.exec.obs.source_pcs.insert(id, pcs);
        Ok(id)
    }

    /// Break at a name: its address on the CPU that owns it.
    ///
    /// # Errors
    /// An unknown or ambiguous name, or a refused rule.
    pub(crate) fn break_at_label(&mut self, name: &str) -> Result<RuleId, DebugError> {
        let (cpu, pc) = self.symbols.lookup(name).ok_or(DebugError::InvalidTarget)?;
        let source = match cpu {
            Cpu::M68k => NEO_M68K,
            Cpu::Z80 => NEO_Z80,
            Cpu::M65sc02 => return Err(DebugError::InvalidTarget),
        };
        self.install_plain(
            Rule {
                source,
                selector: RuleSelector::Instruction { pc },
            },
            None,
        )
    }

    fn insert(&mut self, rule: Rule, old: Option<RuleId>) -> Result<RuleId, DebugError> {
        if old.is_some_and(|id| !self.exec.obs.rules.contains_key(&id)) {
            return Err(DebugError::UnknownRule);
        }
        let id = self.allocate()?;
        if let Some(old) = old {
            self.exec.obs.rules.remove(&old);
            self.exec.obs.conditions.remove(&old);
            self.exec.obs.source_pcs.remove(&old);
            self.exec.invalidate_rule(old);
        }
        self.exec.obs.rules.insert(id, rule);
        Ok(id)
    }

    pub(crate) fn clear(&mut self, id: RuleId) -> Result<(), DebugError> {
        if self.exec.obs.step.is_some_and(|step| step.id == id) {
            self.cancel_step();
        } else {
            self.exec
                .obs
                .rules
                .remove(&id)
                .ok_or(DebugError::UnknownRule)?;
            self.exec.obs.conditions.remove(&id);
            self.exec.obs.source_pcs.remove(&id);
            self.exec.invalidate_rule(id);
        }
        Ok(())
    }

    /// Start observing at `cut`. Execution that was not observed leaves the
    /// stack journal and the writer coverage with a gap, so both restart here.
    pub(crate) fn observe_from<B: NeoBoard>(&mut self, board: &B, cut: Time) {
        if let Some(capture) = &mut self.exec.obs.ngcd {
            capture.sync(cut);
        }
        let gap = self.observed_until != Some(cut);
        if gap {
            self.reset_cycles();
            if let Some(video) = &mut self.exec.obs.video {
                video.picture = video::Picture::default();
            }
            if let Some(cart) = &mut self.exec.obs.cart {
                cart.shadow = mapping::Shadow::default();
            }
            self.exec.obs.mux.reset_stack(
                [NeoCpu::M68k, NeoCpu::Z80]
                    .map(|cpu| board.location_pc(cpu).map(|_| stack_level(board, cpu))),
            );
            self.observed_until = Some(cut);
            if let Some(log) = &mut self.bus {
                log.gap();
            }
            if let Some(log) = &mut self.events {
                log.gap();
            }
        }
        self.analysis
            .begin(&mut self.exec.obs.stage, board, cut, gap);
        if let Some(writers) = &mut self.writers
            && (gap || writers.from.is_none())
        {
            writers.runs.clear();
            writers.from = Some(cut);
            writers.video.begin(cut);
        }
    }

    pub(crate) fn step<B: NeoBoard>(
        &mut self,
        board: &B,
        cut: Time,
        unit: StepUnit,
    ) -> Result<RuleId, DebugError> {
        let (cpu, nav, goal) = match unit {
            StepUnit::Instruction { master } => (
                Some(NeoCpu::from_source(master)?),
                Nav::Stack,
                Goal::Instruction,
            ),
            StepUnit::Over { master } => {
                (Some(NeoCpu::from_source(master)?), Nav::Stack, Goal::Over)
            }
            StepUnit::Out { master } => {
                let cpu = NeoCpu::from_source(master)?;
                (Some(cpu), Nav::Stack, Goal::Out(stack_level(board, cpu)))
            }
            StepUnit::RunTo { master, pc } => {
                let cpu = NeoCpu::from_source(master)?;
                if pc > cpu.mask() {
                    return Err(DebugError::InvalidTarget);
                }
                (Some(cpu), Nav::RunTo(pc), Goal::Instruction)
            }
            StepUnit::Field => (None, Nav::Stack, Goal::Instruction),
            StepUnit::Line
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
        self.observe_from(board, cut);
        if let Some(cpu) = cpu {
            self.exec.obs.mux.arm_step(id, cpu.slot());
            if !matches!(goal, Goal::Instruction) {
                self.exec.obs.mux.set_goal(cpu.slot(), goal, cut.edge);
            }
            if !matches!(unit, StepUnit::Instruction { .. }) {
                self.remaining = STEP_FIELDS;
            }
        }
        self.exec.obs.step = Some(Step { id, unit, cpu, nav });
        Ok(id)
    }

    /// Turn the core's retained stops into host stops at `reason.cut`.
    pub(crate) fn project<B: NeoBoard>(
        &mut self,
        board: &B,
        hits: Vec<StopRequest<StopDetail>>,
        reason: &mut StopReason,
    ) {
        self.exec.resume.replace(&hits);
        for hit in hits {
            if self
                .exec
                .obs
                .step
                .is_some_and(|step| step.id == hit.rule_id)
            {
                self.cancel_step();
            }
            let cpu = match hit.source {
                top_core::SourceId::Master(master) => NeoCpu::from_master(master),
                _ => None,
            };
            let detail = match hit.site {
                StopSite::HandlerEntry {
                    pc, accepted_at, ..
                } => StopDetail::HandlerEntry { pc, accepted_at },
                _ => hit.reason,
            };
            let pc = match detail {
                StopDetail::Instruction { pc } | StopDetail::HandlerEntry { pc, .. } => Some(pc),
                StopDetail::Access {
                    kind: AccessKind::Execute,
                    address,
                    ..
                } => u32::try_from(address).ok(),
                _ => cpu.and_then(|cpu| board.location_pc(cpu)),
            };
            reason.stops.push(DebugStop {
                source: cpu.map_or(SourceId(u32::MAX), NeoCpu::source),
                at: hit.at,
                occurrence: hit.occurrence,
                rule_id: hit.rule_id,
                pending: hit.pending,
                detail,
                location: cpu
                    .zip(pc)
                    .map(|(cpu, pc)| location(board, &self.symbols, cpu, pc)),
                activity: None,
            });
        }
        reason.step_pending = self.exec.obs.step.is_some();
    }

    /// Record that a run ended at `cut` after observing every cycle, and keep
    /// the writes it retained. `retained` is false for a run that left no
    /// prefix to keep (an error).
    pub(crate) fn finish_run<B: NeoBoard>(&mut self, board: &B, cut: Time, retained: bool) {
        self.exec.obs.reads.settle(cut.edge, retained);
        if let Some(capture) = &mut self.exec.obs.ngcd {
            capture.finish(cut, retained);
            if retained {
                capture.qualify(&mut self.exec.obs.stage);
                capture.fetched(&mut self.exec.obs.reads);
            }
        }
        if let Some(log) = &mut self.exec.obs.cart_cdl {
            log.fetched(&self.exec.obs.reads);
        }
        if let Some(log) = self.exec.obs.sound.as_mut().filter(|log| log.recording()) {
            let capture = self.exec.obs.ngcd.as_ref();
            log.finish(cut.edge, retained, capture, &self.exec.obs.reads);
        }
        self.exec.obs.reads.clear();
        let video = self
            .exec
            .obs
            .video
            .as_mut()
            .map(|stage| core::mem::take(&mut stage.pass));
        let pending = core::mem::take(&mut self.exec.obs.writes);
        let facts = core::mem::take(&mut self.exec.obs.bus_events);
        let pcs = core::mem::take(&mut self.exec.obs.bus_pcs);
        if !retained {
            self.observed_until = None;
            self.analysis
                .finish(&mut self.exec.obs.stage, board, cut, false, &facts);
            return;
        }
        self.observed_until = Some(cut);
        if let Some(log) = &mut self.bus {
            log.fold_with_pcs(&facts, cut.edge, &pcs);
        }
        self.analysis
            .finish(&mut self.exec.obs.stage, board, cut, true, &facts);
        if let Some(log) = &mut self.events {
            log.fold_with_pcs(&facts, cut.edge, &pcs);
        }
        if let Some(log) = &mut self.vgm {
            log.fold(&facts, cut.edge);
        }
        let Some(writers) = &mut self.writers else {
            return;
        };
        if let Some(pass) = video {
            writers.video.retain(pass, cut);
        }
        let time = board.bus_time();
        for write in pending.into_iter().filter(|write| write.at < cut.edge) {
            let width = usize::from(write.size).min(4);
            let lanes = access_lanes(write.cpu, write.address, write.size);
            for index in 0..width {
                let Some(address) = write
                    .address
                    .checked_add(u32::try_from(index).unwrap_or(0))
                    .filter(|&a| a <= write.cpu.mask())
                else {
                    continue;
                };
                let Some((space, offset)) = board.writer_target(write.cpu, address) else {
                    continue;
                };
                let applied = AppliedWrite {
                    origin: write
                        .pc
                        .map_or(WriterOrigin::Unknown, |pc| WriterOrigin::Instruction { pc }),
                    source: write.cpu.source(),
                    lanes,
                    // The byte at this offset: the payload is right-justified and
                    // big-endian, as the Mega Drive ring stores it.
                    value: u64::from(
                        (write.data >> (8 * u32::try_from(width - 1 - index).unwrap_or(0))) & 0xff,
                    ),
                    at: time(write.at),
                };
                // Equal records of one cycle that land contiguously share a run.
                if index > 0
                    && let Some(last) = writers.runs.back_mut()
                    && last.space == space
                    && last.write == applied
                    && last.offset + u64::from(last.len) == offset
                {
                    last.len += 1;
                    continue;
                }
                if writers.runs.len() == WRITER_CAPACITY
                    && let Some(old) = writers.runs.pop_front()
                {
                    writers.from = Some(old.write.at);
                }
                writers.runs.push_back(WriterRun {
                    producer: write.producer,
                    space,
                    offset,
                    len: 1,
                    write: applied,
                });
            }
        }
    }

    pub(crate) fn writer_pc(&self, write: AppliedWrite) -> Option<NeoGeoProducerPc> {
        let writers = self.writers.as_ref()?;
        if let Some(pc) = writers.video.producer(write) {
            return Some(pc);
        }
        writers
            .runs
            .iter()
            .rev()
            .find(|r| r.write == write)?
            .producer
    }

    pub(crate) fn transfer(
        &self,
        source: SourceId,
        edge: u64,
        cut: Time,
    ) -> Result<Option<top_host_api::NeoGeoTransfer>, DebugError> {
        let cpu = NeoCpu::from_source(source)?;
        if !self.history_anchored(cut) || edge > cut.edge {
            return Ok(None);
        }
        Ok(self
            .exec
            .obs
            .cart
            .as_ref()
            .and_then(|cart| cart.shadow.transfer(cpu.master(), edge)))
    }

    pub(crate) fn history_anchored(&self, cut: Time) -> bool {
        self.observed_until == Some(cut)
    }

    /// The call history of a CPU at `cut`. Unobserved execution leaves none.
    pub(crate) fn call_history(&self, master: SourceId, cut: Time) -> Option<CallHistory> {
        let cpu = NeoCpu::from_source(master).ok()?;
        if !self.history_anchored(cut) {
            return Some(CallHistory::default());
        }
        let journal = self.exec.obs.mux.stack(cpu.slot());
        Some(CallHistory {
            events: journal
                .events
                .iter()
                .copied()
                .filter(|(boundary, _)| boundary.at <= cut.edge)
                .collect(),
            approximate: journal.approximate_since.is_some_and(|at| at <= cut.edge),
        })
    }

    /// Runs the ring holds for one byte, to check a resume never records twice.
    #[cfg(test)]
    pub(crate) fn writer_runs_at(&self, space: AddressSpace, offset: u64) -> usize {
        self.writers.as_ref().map_or(0, |writers| {
            writers
                .runs
                .iter()
                .filter(|run| {
                    run.space == space
                        && run.offset <= offset
                        && offset < run.offset + u64::from(run.len)
                })
                .count()
        })
    }

    pub(crate) const fn writer_tracking(&self) -> bool {
        self.writers.is_some()
    }

    pub(crate) fn set_writer_tracking(&mut self, enabled: bool) {
        if enabled == self.writers.is_some() {
            return;
        }
        self.exec.obs.track = enabled;
        self.exec.obs.video =
            enabled.then(|| Box::new(video::Stage::new(self.exec.obs.ngcd.is_some())));
        self.exec.obs.writes.clear();
        self.writers = enabled.then(|| Writers {
            from: None,
            runs: VecDeque::new(),
            video: video::Log::default(),
        });
    }

    pub(crate) fn lspc_writes(
        &self,
        query: &top_host_api::NeoGeoVideoQuery,
        cut: Time,
    ) -> Result<top_host_api::NeoGeoVideoPage, DebugError> {
        self.writers
            .as_ref()
            .ok_or(DebugError::Unavailable)?
            .video
            .page(query, cut)
    }

    pub(crate) fn last_writer<B: NeoBoard>(
        &self,
        board: &B,
        space: AddressSpace,
        offset: u64,
        cut: Time,
    ) -> Result<LastWriter, DebugError> {
        let _ = board;
        let writers = self.writers.as_ref().ok_or(DebugError::Unavailable)?;
        if space == B::VRAM || space == video::PALETTE {
            return writers.video.last::<B>(space, offset, cut);
        }
        let from = writers.from.ok_or(DebugError::Unavailable)?;
        let newest = writers.runs.iter().rev().find(|run| {
            run.space == space && run.offset <= offset && offset < run.offset + u64::from(run.len)
        });
        Ok(match newest {
            Some(run) => LastWriter::Covered {
                from,
                through: cut,
                write: run.write,
            },
            None => LastWriter::UnknownBeforeCoverage { from, through: cut },
        })
    }

    /// Resolve a byte of a memory view to the block a last-writer query keys on.
    pub(crate) fn last_writer_storage<B: NeoBoard>(
        &self,
        board: &B,
        space: AddressSpace,
        address: u64,
    ) -> Option<(AddressSpace, u64)> {
        self.writers.as_ref()?;
        let cpu = match space {
            NEO_M68K_SPACE => NeoCpu::M68k,
            NEO_Z80_SPACE => NeoCpu::Z80,
            // A physical block is queryable by its own offsets. The ring only
            // holds blocks a CPU write reaches, so any other block answers
            // "no write seen" rather than a write.
            _ => return board.storage(space).and(Some((space, address))),
        };
        board.writer_target(
            cpu,
            u32::try_from(address).ok().filter(|&a| a <= cpu.mask())?,
        )
    }

    // ----- bus and interrupt telemetry -----

    pub(crate) const fn bus_tracking(&self) -> bool {
        self.bus.is_some()
    }

    /// Turn the telemetry on or off. Turning it on starts an empty epoch; the
    /// run that follows anchors it.
    pub(crate) fn set_bus_tracking<B: NeoBoard>(&mut self, board: &B, enabled: bool, cut: Time) {
        if enabled == self.bus.is_some() {
            return;
        }
        if !enabled {
            self.set_bus_off();
            return;
        }
        self.bus_epoch = self.bus_epoch.wrapping_add(1);
        let mut log = NeoBusLog::new(board.bus_profile(), board.bus_time(), self.bus_epoch);
        if self.observed_until == Some(cut) {
            // The run that ended here was observed: continuity holds from this cut.
            log.gap();
        }
        self.bus = Some(log);
        self.exec.obs.bus_on = true;
        self.exec.obs.bus_events.clear();
        self.exec.obs.bus_pcs.clear();
    }

    fn set_bus_off(&mut self) {
        if self.bus.take().is_some() {
            self.bus_epoch = self.bus_epoch.wrapping_add(1);
        }
        self.exec.obs.bus_on = self.analysis.wants_bus();
        if !self.exec.obs.events_on && !self.exec.obs.bus_on {
            self.exec.obs.bus_events.clear();
            self.exec.obs.bus_pcs.clear();
        }
    }

    /// A trace, logger, profiler or detector was turned on or off: refresh what the
    /// observer stages and whether it collects the board's bus facts.
    pub(crate) fn analysis_changed<B: NeoBoard>(&mut self, board: &B) {
        self.analysis.refresh(board, &mut self.exec.obs.stage);
        self.exec.obs.bus_on = self.bus.is_some() || self.analysis.wants_bus();
        if !self.exec.obs.events_on && !self.exec.obs.bus_on {
            self.exec.obs.bus_events.clear();
            self.exec.obs.bus_pcs.clear();
        }
    }

    pub(crate) fn bus_view(&self, cut: Time) -> Result<NeoBusView, DebugError> {
        let log = self.bus.as_ref().ok_or(DebugError::Unavailable)?;
        let mut view = log.view();
        if self.observed_until != Some(cut) {
            // What is open belongs to a cut the session has left.
            view.snapshot = top_host_api::NeoBusSnapshot::default();
        }
        Ok(view)
    }

    pub(crate) fn clear_bus(&mut self) -> Result<(), DebugError> {
        let log = self.bus.as_mut().ok_or(DebugError::Unavailable)?;
        self.bus_epoch = self.bus_epoch.wrapping_add(1);
        log.clear(self.bus_epoch);
        Ok(())
    }

    // ----- line × dot events -----

    pub(crate) const fn events_tracking(&self) -> bool {
        self.events.is_some()
    }

    /// Turn the event capture on or off. Turning it on starts an empty epoch; the run
    /// that follows anchors it.
    ///
    /// # Errors
    /// `Unsupported` when the board has no event viewer ([`NeoBoard::events_profile`]).
    pub(crate) fn set_events_tracking<B: NeoBoard>(
        &mut self,
        board: &B,
        enabled: bool,
        cut: Time,
    ) -> Result<(), DebugError> {
        if enabled == self.events.is_some() {
            return Ok(());
        }
        if !enabled {
            self.set_events_off();
            return Ok(());
        }
        let profile = board.events_profile().ok_or(DebugError::Unsupported)?;
        self.events_epoch = self.events_epoch.wrapping_add(1);
        let mut log = NeoEventsLog::new(profile, board.bus_time(), self.events_epoch);
        if self.observed_until == Some(cut) {
            // The run that ended here was observed: continuity holds from this cut.
            log.gap();
        }
        self.events = Some(log);
        self.exec.obs.events_on = true;
        if !self.exec.obs.bus_on {
            self.exec.obs.bus_events.clear();
            self.exec.obs.bus_pcs.clear();
        }
        Ok(())
    }

    fn set_events_off(&mut self) {
        if self.events.take().is_some() {
            self.events_epoch = self.events_epoch.wrapping_add(1);
        }
        self.exec.obs.events_on = false;
        if !self.exec.obs.bus_on {
            self.exec.obs.bus_events.clear();
            self.exec.obs.bus_pcs.clear();
        }
    }

    pub(crate) fn events_view(&self) -> Result<NeoEventsView, DebugError> {
        let log = self.events.as_ref().ok_or(DebugError::Unavailable)?;
        Ok(log.view())
    }

    pub(crate) fn clear_events(&mut self) -> Result<(), DebugError> {
        let log = self.events.as_mut().ok_or(DebugError::Unavailable)?;
        self.events_epoch = self.events_epoch.wrapping_add(1);
        log.clear(self.events_epoch);
        Ok(())
    }

    // ----- mutation -----

    fn record<B: NeoBoard>(
        &mut self,
        board: &B,
        cut: Time,
        origin: MutationOrigin,
        changes: Vec<MutationChange>,
        kind: EntryKind,
    ) -> bool {
        if changes.is_empty() {
            return false;
        }
        match kind {
            EntryKind::Normal => {
                self.clear_live_cycles();
                if matches!(origin, MutationOrigin::RegisterPoke) {
                    self.exec.obs.pcs = [None; 2];
                }
            }
            EntryKind::Undo | EntryKind::Redo => self.reset_cycles(),
        }
        self.reset_ngcd_capture(cut);
        self.mutations.append(
            TranscriptEntry {
                seq: 0,
                cut,
                epoch: board.debug_epoch(),
                origin,
                changes,
            },
            kind,
        );
        self.cancel_step();
        self.exec.resume.clear();
        true
    }

    pub(crate) fn edit_memory<B: NeoBoard>(
        &mut self,
        board: &mut B,
        cut: Time,
        space: AddressSpace,
        address: u64,
        bytes: &[u8],
        origin: MutationOrigin,
    ) -> Result<(), DebugError> {
        if bytes.len() > MAX_SINGLE_TXN_BYTES {
            return Err(DebugError::InvalidTarget);
        }
        if bytes.is_empty() {
            return Ok(());
        }
        let changes = board.write_memory(&[(space, address, bytes.to_vec())])?;
        self.record(board, cut, origin, changes, EntryKind::Normal);
        Ok(())
    }

    /// A GDB-style lane write at the current cut: bit 1 is the first byte of the
    /// big-endian word, bit 0 the second.
    #[allow(clippy::too_many_arguments)] // The Probe contract's lane write, plus the board and cut.
    pub(crate) fn lane_write<B: NeoBoard>(
        &mut self,
        board: &mut B,
        cut: Time,
        space: AddressSpace,
        address: u64,
        lanes: u8,
        value: u64,
        at: Time,
    ) -> Result<(), DebugError> {
        if at.domain != cut.domain || at.edge > cut.edge {
            return Err(DebugError::InvalidTarget);
        }
        if at.edge < cut.edge {
            return Err(DebugError::Refused);
        }
        if lanes == 0 || lanes > 3 || value > 0xffff {
            return Err(DebugError::InvalidTarget);
        }
        let [low, high] = value.to_le_bytes()[..2].try_into().unwrap_or([0, 0]);
        let mut bytes = Vec::new();
        if lanes & 2 != 0 {
            bytes.push(high);
        }
        if lanes & 1 != 0 {
            bytes.push(low);
        }
        self.edit_memory(board, cut, space, address, &bytes, MutationOrigin::GdbWrite)
    }

    pub(crate) fn bytes_write<B: NeoBoard>(
        &mut self,
        board: &mut B,
        cut: Time,
        space: AddressSpace,
        address: u64,
        bytes: &[u8],
        at: Time,
    ) -> Result<(), DebugError> {
        if at.domain != cut.domain || at.edge > cut.edge {
            return Err(DebugError::InvalidTarget);
        }
        if at.edge < cut.edge {
            return Err(DebugError::Refused);
        }
        self.edit_memory(board, cut, space, address, bytes, MutationOrigin::GdbWrite)
    }

    pub(crate) fn poke<B: NeoBoard>(
        &mut self,
        board: &mut B,
        cut: Time,
        pokes: &[RegisterPoke],
    ) -> Result<(), DebugError> {
        if pokes.is_empty() {
            return Ok(());
        }
        let mut ids = Vec::with_capacity(pokes.len());
        for poke in pokes {
            ids.push((register_id(poke.master, poke.name)?, poke.value));
        }
        let changes = board.poke_registers(&ids)?;
        self.record(
            board,
            cut,
            MutationOrigin::RegisterPoke,
            changes,
            EntryKind::Normal,
        );
        Ok(())
    }

    /// Undo or redo the head entry, after an exact value-match of its after image.
    pub(crate) fn undo_redo<B: NeoBoard>(
        &mut self,
        board: &mut B,
        cut: Time,
        undo: bool,
    ) -> Result<(), DebugError> {
        let (origin, changes) = {
            let head = self
                .mutations
                .head(cut, board.debug_epoch())
                .ok_or(DebugError::Unavailable)?;
            let kind_ok = if undo {
                head.kind != EntryKind::Undo
            } else {
                head.kind == EntryKind::Undo
            };
            if !kind_ok {
                return Err(DebugError::Unavailable);
            }
            (head.entry.origin, head.entry.changes.clone())
        };
        let mut writes = Vec::new();
        let mut pokes = Vec::new();
        for change in &changes {
            match change {
                MutationChange::Memory {
                    space,
                    address,
                    before,
                    after,
                } => {
                    let mut current = alloc::vec![0; after.len()];
                    peek(board, *space, *address, &mut current)
                        .map_err(|_| DebugError::Unavailable)?;
                    if current != *after {
                        return Err(DebugError::Unavailable);
                    }
                    writes.push((*space, *address, before.clone()));
                }
                MutationChange::Register {
                    master,
                    name,
                    before,
                    after,
                } => {
                    let id = register_id(*master, name)?;
                    if register_value(board, id) != *after {
                        return Err(DebugError::Unavailable);
                    }
                    pokes.push((id, *before));
                }
            }
        }
        // A homogeneous entry applies as one batch. A mixed one cannot come
        // from the public calls.
        if !writes.is_empty() && !pokes.is_empty() {
            return Err(DebugError::Unsupported);
        }
        let mut applied = Vec::new();
        if !writes.is_empty() {
            applied = board.write_memory(&writes)?;
        }
        if !pokes.is_empty() {
            applied = board.poke_registers(&pokes)?;
        }
        let kind = if undo {
            EntryKind::Undo
        } else {
            EntryKind::Redo
        };
        if self.record(board, cut, origin, applied, kind) {
            Ok(())
        } else {
            Err(DebugError::Unavailable)
        }
    }

    pub(crate) fn transcript<B: NeoBoard>(&self, board: &B, cut: Time) -> TranscriptView {
        self.mutations.view(cut, board.debug_epoch())
    }

    // ----- freezes -----

    pub(crate) fn add_freeze<B: NeoBoard>(
        &mut self,
        board: &B,
        space: AddressSpace,
        address: u64,
        len: u64,
    ) -> Result<u64, DebugError> {
        if space == NEO_M68K_SPACE || space == NEO_Z80_SPACE {
            return Err(DebugError::Refused);
        }
        if !B::FREEZABLE.contains(&space) {
            return Err(DebugError::Unsupported);
        }
        let len = usize::try_from(len).map_err(|_| DebugError::InvalidTarget)?;
        if len == 0 {
            return Err(DebugError::InvalidTarget);
        }
        let storage = board.storage(space).ok_or(DebugError::Unsupported)?;
        let start = usize::try_from(address).map_err(|_| DebugError::InvalidTarget)?;
        let end = start
            .checked_add(len)
            .filter(|&end| end <= storage.len())
            .ok_or(DebugError::InvalidTarget)?;
        let bytes: usize = self.freezes.iter().map(|freeze| freeze.bytes.len()).sum();
        if self.freezes.len() >= MAX_FREEZE_ENTRIES || bytes + len > MAX_FREEZE_BYTES {
            return Err(DebugError::QueueFull);
        }
        let id = self.next_freeze.max(1);
        self.next_freeze = id.wrapping_add(1);
        self.freezes.push(FreezeEntry {
            id,
            space,
            address,
            bytes: storage[start..end].to_vec(),
        });
        Ok(id)
    }

    pub(crate) fn remove_freeze(&mut self, id: u64) -> Result<(), DebugError> {
        let index = self
            .freezes
            .iter()
            .position(|freeze| freeze.id == id)
            .ok_or(DebugError::InvalidTarget)?;
        self.freezes.remove(index);
        Ok(())
    }

    pub(crate) fn freezes(&self) -> Vec<FreezeEntry> {
        self.freezes.clone()
    }

    pub(crate) fn clear_freezes(&mut self) {
        self.freezes.clear();
    }

    /// Write every freeze back at a retained field end, as one transaction per
    /// freeze with its own transcript entry.
    pub(crate) fn apply_freezes<B: NeoBoard>(&mut self, board: &mut B, cut: Time) {
        let freezes = self.freezes.clone();
        for freeze in freezes {
            if let Ok(changes) = board.write_memory(&[(freeze.space, freeze.address, freeze.bytes)])
            {
                self.record(
                    board,
                    cut,
                    MutationOrigin::Freeze,
                    changes,
                    EntryKind::Normal,
                );
            }
        }
    }

    // ----- memory search -----

    fn search_bytes<B: NeoBoard>(board: &B, space: AddressSpace) -> Result<&[u8], DebugError> {
        if !B::FREEZABLE.contains(&space) {
            return Err(DebugError::InvalidTarget);
        }
        board.storage(space).ok_or(DebugError::InvalidTarget)
    }

    pub(crate) fn search_start<B: NeoBoard>(
        &mut self,
        board: &B,
        cut: Time,
        request: MemorySearchRequest,
    ) -> Result<MemorySearchSummary, DebugError> {
        use top_host_api::MemorySearchInitial;
        let width = request.format.width.bytes();
        if !(width..=MAX_MEMORY_SEARCH_BYTES).contains(&request.len) {
            return Err(DebugError::InvalidTarget);
        }
        if let MemorySearchInitial::Exact(operand) = request.initial {
            memory_search::validate_value(request.format, operand)?;
        }
        let bytes = memory_search::region(Self::search_bytes(board, request.space)?, request)?;
        let mut candidates = Vec::new();
        for (offset, window) in (0_u32..).zip(bytes.windows(width)) {
            let bits = memory_search::read_bits(request.format.endian, window);
            match request.initial {
                MemorySearchInitial::Exact(operand)
                    if memory_search::value(request.format, bits) != operand => {}
                _ => candidates.push(Candidate { offset, bits }),
            }
        }
        let search = Search {
            request,
            revision: MemorySearchRevision::fresh(),
            cut,
            candidates,
        };
        let summary = search.summary();
        self.search = Some(Box::new(search));
        Ok(summary)
    }

    pub(crate) fn search_refine<B: NeoBoard>(
        &mut self,
        board: &B,
        cut: Time,
        refinement: MemorySearchRefinement,
    ) -> Result<MemorySearchSummary, DebugError> {
        let search = self.search.as_mut().ok_or(DebugError::Unavailable)?;
        let request = search.request;
        if let MemorySearchRefinement::Value(_, operand) = refinement {
            memory_search::validate_value(request.format, operand)?;
        }
        let bytes = memory_search::region(Self::search_bytes(board, request.space)?, request)?;
        let width = request.format.width.bytes();
        search.candidates.retain_mut(|candidate| {
            let start = candidate.offset as usize;
            let bits =
                memory_search::read_bits(request.format.endian, &bytes[start..start + width]);
            let current = memory_search::value(request.format, bits);
            let previous = memory_search::value(request.format, candidate.bits);
            candidate.bits = bits;
            memory_search::matches(refinement, current, previous)
        });
        search.revision = MemorySearchRevision::fresh();
        search.cut = cut;
        Ok(search.summary())
    }

    pub(crate) fn search_page(
        &self,
        offset: usize,
        limit: usize,
    ) -> Result<MemorySearchPage, DebugError> {
        let search = self.search.as_ref().ok_or(DebugError::Unavailable)?;
        if !(1..=MAX_MEMORY_SEARCH_PAGE).contains(&limit) || offset > search.candidates.len() {
            return Err(DebugError::InvalidTarget);
        }
        let rows = search.candidates[offset..]
            .iter()
            .take(limit)
            .map(|candidate| MemorySearchRow {
                address: search.request.address + u64::from(candidate.offset),
                value: memory_search::value(search.request.format, candidate.bits),
            })
            .collect();
        Ok(MemorySearchPage {
            summary: search.summary(),
            rows,
        })
    }

    pub(crate) fn search_clear(&mut self) {
        self.search = None;
    }

    pub(crate) fn search_freeze<B: NeoBoard>(
        &mut self,
        board: &B,
        cut: Time,
        revision: &MemorySearchRevision,
        address: u64,
    ) -> Result<u64, DebugError> {
        let search = self.search.as_ref().ok_or(DebugError::Unavailable)?;
        if *revision != search.revision || search.cut != cut {
            return Err(DebugError::Unavailable);
        }
        let request = search.request;
        let offset = address
            .checked_sub(request.address)
            .and_then(|offset| u32::try_from(offset).ok())
            .ok_or(DebugError::InvalidTarget)?;
        let index = search
            .candidates
            .binary_search_by_key(&offset, |candidate| candidate.offset)
            .map_err(|_| DebugError::InvalidTarget)?;
        let bytes = memory_search::region(Self::search_bytes(board, request.space)?, request)?;
        let start = offset as usize;
        let width = request.format.width.bytes();
        let live = memory_search::read_bits(request.format.endian, &bytes[start..start + width]);
        if live != search.candidates[index].bits {
            return Err(DebugError::Unavailable);
        }
        self.add_freeze(board, request.space, address, width as u64)
    }
}

/// The current value of one register, for the undo value-match check.
fn register_value<B: NeoBoard>(board: &B, id: DebugRegisterId) -> u64 {
    use top_core::{M68kDebugRegister as M, Z80DebugRegister as Z};
    match id {
        DebugRegisterId::M68k(reg) => {
            let r = board.main_registers();
            match reg {
                M::D(i) => u64::from(r.d[usize::from(i.min(7))]),
                M::A(i) => u64::from(r.a[usize::from(i.min(6))]),
                M::Usp => u64::from(r.usp),
                M::Ssp => u64::from(r.ssp),
                M::A7 => u64::from(if r.sr & 0x2000 != 0 { r.ssp } else { r.usp }),
                M::Sr => u64::from(r.sr),
                M::Pc => u64::from(board.main_pc()),
                M::Ird => u64::from(r.ird),
                M::Irc => u64::from(r.irc),
                M::Au => u64::from(r.au),
            }
        }
        DebugRegisterId::Z80(reg) => {
            let r = board.sound_registers();
            match reg {
                Z::A => u64::from(r.a),
                Z::F => u64::from(r.f),
                Z::Bc => u64::from(r.bc),
                Z::De => u64::from(r.de),
                Z::Hl => u64::from(r.hl),
                Z::AfAlt => u64::from(r.af_alt),
                Z::BcAlt => u64::from(r.bc_alt),
                Z::DeAlt => u64::from(r.de_alt),
                Z::HlAlt => u64::from(r.hl_alt),
                Z::Ix => u64::from(r.ix),
                Z::Iy => u64::from(r.iy),
                Z::Sp => u64::from(r.sp),
                Z::Pc => u64::from(r.pc),
                Z::I => u64::from(r.i),
                Z::R => u64::from(r.r),
                Z::Im => u64::from(r.im),
                Z::Iff1 => u64::from(r.iff1),
                Z::Iff2 => u64::from(r.iff2),
                Z::Wz => u64::from(r.wz),
                Z::Q => u64::from(r.q),
                Z::Ei => u64::from(r.ei),
                Z::P => u64::from(r.p),
            }
        }
    }
}

/// The host name of a core register, for a transcript change.
pub(crate) fn change_register(id: DebugRegisterId) -> (SourceId, &'static str) {
    let master = match id {
        DebugRegisterId::M68k(_) => NEO_M68K,
        DebugRegisterId::Z80(_) => NEO_Z80,
    };
    (master, register_name(id))
}

/// The stop of a field step, reported by the board's video source.
pub(crate) fn field_end(rule_id: RuleId, at: top_host_api::Time) -> DebugStop {
    // `NEO_VIDEO` is the Mega Drive's video source number, as `field_stop` reports.
    super::field_stop(rule_id, at)
}

/// The CPU catalog of a family board.
pub(crate) const fn cpus<B: NeoBoard>() -> [DebugCpu; 2] {
    [
        DebugCpu {
            source: NEO_M68K,
            name: "68000",
            address_digits: 6,
            space: NEO_M68K_SPACE,
            ram_start: B::RAM_START[0],
        },
        DebugCpu {
            source: NEO_Z80,
            name: "Z80",
            address_digits: 4,
            space: NEO_Z80_SPACE,
            ram_start: B::RAM_START[1],
        },
    ]
}

pub(crate) const fn sources() -> &'static [(SourceId, &'static str)] {
    &SOURCES
}

fn byte<B: NeoBoard>(board: &B, cpu: NeoCpu, address: u32) -> Option<u8> {
    match cpu {
        NeoCpu::M68k => board.main_byte(address & M68K_MASK),
        NeoCpu::Z80 => board.sound_byte(u16::try_from(address & Z80_MASK).ok()?),
    }
}

fn location<B: NeoBoard>(board: &B, symbols: &Symbols, cpu: NeoCpu, pc: u32) -> Location {
    let mut location = decode_location(cpu.listing(), pc, |address| byte(board, cpu, address));
    location.label = symbols
        .resolve(cpu.listing(), location.pc)
        .map(|(label, offset)| (label.into(), offset));
    location
}

/// The name at or below a CPU address and the distance from it, for a trace or
/// profile row.
pub(crate) fn symbol_at(symbols: &Symbols, master: SourceId, pc: u32) -> Option<(String, u32)> {
    let cpu = NeoCpu::from_source(master).ok()?;
    let (name, offset) = symbols.resolve(cpu.listing(), pc & cpu.mask())?;
    Some((name.into(), offset))
}

/// The name at or below byte `offset` of a storage block, through the CPU map
/// that reaches the block linearly. A CPU's own logical map answers as itself.
pub(crate) fn space_symbol<B: NeoBoard>(
    symbols: &Symbols,
    space: AddressSpace,
    offset: u64,
) -> Option<(String, u32)> {
    let (cpu, base) = match space {
        NEO_M68K_SPACE => (NeoCpu::M68k, 0),
        NEO_Z80_SPACE => (NeoCpu::Z80, 0),
        _ => B::storage_base(space)?,
    };
    let address = u32::try_from(offset).ok()?.checked_add(base)?;
    if address > cpu.mask() {
        return None;
    }
    symbol_at(symbols, cpu.source(), address)
}

/// The source excerpt around `pc` for one CPU, with its disassembly interleaved
/// when asked. `None` where this CPU has no source lines.
pub(crate) fn source_view<B: NeoBoard>(
    board: &B,
    symbols: &Symbols,
    master: SourceId,
    pc: Option<u32>,
    interleaved: bool,
) -> Option<top_host_api::SourceView> {
    let cpu = NeoCpu::from_source(master).ok()?;
    source::excerpt(
        symbols.source_lines_for(cpu.listing()),
        pc,
        interleaved,
        |start, rows| listing_rows(board, symbols, master, start, rows),
    )
}

pub(crate) fn memory_len<B: NeoBoard>(board: &B, space: AddressSpace) -> Option<u64> {
    match space {
        NEO_M68K_SPACE => Some(u64::from(M68K_MASK) + 1),
        NEO_Z80_SPACE => Some(u64::from(Z80_MASK) + 1),
        _ => Some(board.storage(space)?.len() as u64),
    }
}

pub(crate) fn peek<B: NeoBoard>(
    board: &B,
    space: AddressSpace,
    address: u64,
    out: &mut [u8],
) -> Result<(), DebugError> {
    let cpu = match space {
        NEO_M68K_SPACE => NeoCpu::M68k,
        NEO_Z80_SPACE => NeoCpu::Z80,
        _ => {
            let bytes = board.storage(space).ok_or(DebugError::Unsupported)?;
            let start = usize::try_from(address).map_err(|_| DebugError::InvalidTarget)?;
            let end = start
                .checked_add(out.len())
                .ok_or(DebugError::InvalidTarget)?;
            out.copy_from_slice(bytes.get(start..end).ok_or(DebugError::Unavailable)?);
            return Ok(());
        }
    };
    let end = address
        .checked_add(out.len() as u64)
        .ok_or(DebugError::InvalidTarget)?;
    if end > u64::from(cpu.mask()) + 1 {
        return Err(DebugError::InvalidTarget);
    }
    for (dst, address) in out.iter_mut().zip(address..end) {
        *dst = byte(board, cpu, u32::try_from(address).unwrap()).ok_or(DebugError::Unavailable)?;
    }
    Ok(())
}

pub(crate) fn registers<B: NeoBoard>(
    board: &B,
    master: SourceId,
) -> Result<Vec<Register>, DebugError> {
    Ok(match NeoCpu::from_source(master)? {
        NeoCpu::M68k => m68k_registers(
            board.main_registers(),
            board.location_pc(NeoCpu::M68k).map(|_| board.main_pc()),
        ),
        NeoCpu::Z80 => z80_registers(board.sound_registers()),
    })
}

pub(crate) fn current_location<B: NeoBoard>(
    board: &B,
    symbols: &Symbols,
    master: SourceId,
) -> Result<Location, DebugError> {
    let cpu = NeoCpu::from_source(master)?;
    let pc = board.location_pc(cpu).ok_or(DebugError::Unavailable)?;
    Ok(location(board, symbols, cpu, pc))
}

pub(crate) fn listing_rows<B: NeoBoard>(
    board: &B,
    symbols: &Symbols,
    master: SourceId,
    mut pc: u32,
    rows: usize,
) -> Result<Vec<ListingLine>, DebugError> {
    let cpu = NeoCpu::from_source(master)?;
    if pc > cpu.mask() {
        return Err(DebugError::InvalidTarget);
    }
    let label = |pc| {
        symbols
            .resolve(cpu.listing(), pc)
            .map(|(name, offset)| (name.into(), offset))
    };
    let mut lines = Vec::new();
    for _ in 0..rows {
        let location = location(board, symbols, cpu, pc);
        // Every 68000 word and every Z80 opcode decodes. A failure means a
        // port ends the storage, or a Z80 prefix train never reaches an opcode.
        let Some(row) = listing::decode(cpu.listing(), pc, &location.bytes) else {
            break;
        };
        let (text, target) = (row.instruction, row.relative_target.and_then(label));
        let next = location
            .pc
            .wrapping_add(u32::try_from(location.bytes.len()).unwrap())
            & cpu.mask();
        lines.push(ListingLine {
            pc: location.pc,
            bytes: location.bytes,
            label: location.label,
            text,
            target,
        });
        pc = next;
    }
    Ok(lines)
}

#[cfg(test)]
pub(crate) mod test_rules {
    use super::{NEO_M68K, NEO_M68K_SPACE, NEO_Z80_SPACE, SourceId};
    use top_host_api::{
        AccessFilter, AccessKind, AccessPhase, AccessSpace, Rule, RuleOptions, RuleSelector,
        RuleTrigger,
    };

    pub(crate) fn conditional_pc(source: SourceId, pc: u32, text: &str) -> Rule {
        Rule {
            source,
            selector: RuleSelector::Conditional {
                trigger: RuleTrigger::Pc(pc),
                options: RuleOptions {
                    condition: Some(text.into()),
                    ..RuleOptions::default()
                },
            },
        }
    }

    pub(crate) fn conditional_access(
        source: SourceId,
        address: u64,
        kind: AccessKind,
        text: &str,
    ) -> Rule {
        let space = if source == NEO_M68K {
            NEO_M68K_SPACE
        } else {
            NEO_Z80_SPACE
        };
        Rule {
            source,
            selector: RuleSelector::ConditionalAccess {
                access: AccessFilter {
                    space: AccessSpace::Architectural(space),
                    addresses: address..=address,
                    kind,
                    lanes: 0,
                    phase: AccessPhase::Post,
                    value: None,
                    status: None,
                },
                options: RuleOptions {
                    condition: Some(text.into()),
                    ..RuleOptions::default()
                },
            },
        }
    }
}
