// SPDX-License-Identifier: MPL-2.0
//! Debugger command and stop data projected at the session boundary (ADR-0013 §6).

use alloc::{string::String, vec::Vec};
use core::ops::RangeInclusive;

use crate::{Field, FieldInfo, SourceId, Time};

mod family;
pub use family::*;
use family::{family_accessors, with_families};
mod workspace;
pub use workspace::WorkspaceCommand;
mod a2600;
mod a2600_events;
mod a2600_render;
mod a5200;
mod a7800_cpu;
mod a7800_display_list;
mod a7800_dma;
mod a7800_graphics;
mod a7800_memory;
mod audio;
mod gb_apu;
mod gb_events;
mod gb_mapper;
mod gb_ppu;
mod gba;
mod gtia;
mod huc6270;
mod jag_blit;
mod jag_bus;
mod jag_devices;
mod jag_load;
mod jag_video;
mod lspc;
mod lynx_audio;
mod lynx_buffers;
mod lynx_events;
mod lynx_mikey;
mod lynx_scb;
mod memory_search;
mod neo_bus;
mod neo_events;
mod neo_faults;
mod neo_system;
mod ngp;
mod pce;
mod pce_audio_cd;
mod pce_events;
mod pce_faults;
mod pce_timing;
mod pce_video;
mod pcfx;
mod pcfx_audio_cd;
mod pcfx_aurora;
mod pokey;
mod profiler;
mod snes_events;
mod snes_hw;
mod snes_ppu;
mod tdo_audio;
mod tdo_portfolio;
mod tdo_system;
mod tdo_video;
mod ym2610;
pub use a2600::*;
pub use a2600_events::*;
pub use a2600_render::*;
pub use a5200::*;
pub use a7800_cpu::*;
pub use a7800_display_list::*;
pub use a7800_dma::*;
pub use a7800_graphics::*;
pub use a7800_memory::*;
pub use audio::*;
pub use gb_apu::*;
pub use gb_events::*;
pub use gb_mapper::*;
pub use gb_ppu::*;
pub use gba::*;
pub use gtia::*;
pub use huc6270::*;
pub use jag_blit::*;
pub use jag_bus::*;
pub use jag_devices::*;
pub use jag_load::*;
pub use jag_video::*;
pub use lspc::*;
pub use lynx_audio::*;
pub use lynx_buffers::*;
pub use lynx_events::*;
pub use lynx_mikey::*;
pub use lynx_scb::*;
pub use memory_search::*;
pub use neo_bus::*;
pub use neo_events::*;
pub use neo_faults::*;
pub use neo_system::*;
pub use ngp::*;
pub use pce::*;
pub use pce_audio_cd::*;
pub use pce_events::*;
pub use pce_faults::*;
pub use pce_timing::*;
pub use pce_video::*;
pub use pcfx::*;
pub use pcfx_audio_cd::*;
pub use pcfx_aurora::*;
pub use pokey::*;
pub use profiler::*;
pub use snes_events::*;
pub use snes_hw::*;
pub use snes_ppu::*;
pub use tdo_audio::*;
pub use tdo_portfolio::*;
pub use tdo_system::*;
pub use tdo_video::*;
pub use ym2610::*;
mod a7800_audio;
pub use a7800_audio::*;

pub type RuleId = u64;

#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash)]
pub struct AddressSpace(pub u32);

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Rule {
    pub source: SourceId,
    pub selector: RuleSelector,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum RuleSelector {
    Conditional {
        trigger: RuleTrigger,
        options: RuleOptions,
    },
    Instruction {
        pc: u32,
    },
    /// A source breakpoint group. The session resolves the recorded path and
    /// fills `bound_line` when it installs the rule on all PCs for that line.
    SourceLine {
        file: String,
        line: u32,
        bound_line: Option<u32>,
    },
    /// On stand-alone MD, use the CPU's logical address space for RAM and
    /// memory-mapped ports. Port rules match the exact issued address. Install
    /// a rule at each mirror you want to observe. Read and write rules use
    /// `Post` and report the sampled value or write payload with the bus status.
    /// Port rules may filter by the numeric [`top_bus::CycleStatus`].
    ///
    /// An MD Execute rule also uses `Post`, but observes the instruction
    /// start at its PC. Set lanes to zero and omit value and status filters.
    /// The snapshot's `pending` flag describes whether the start is still due
    /// at the stop cut.
    /// MD rejects `Pre` rules as unsupported.
    Access {
        space: AccessSpace,
        addresses: RangeInclusive<u64>,
        kind: AccessKind,
        lanes: u8,
        phase: AccessPhase,
        value: Option<u64>,
        status: Option<u32>,
        action: RuleAction,
    },
    /// A native bus rule with an optional expression and hit policy.
    ConditionalAccess {
        access: AccessFilter,
        options: RuleOptions,
    },
    /// GBA logical ARM access, with an optional exact transfer width.
    GbaWatch(GbaWatch),
    Field {
        index: u64,
    },
}

/// Event sources use observation-schema IDs. `ANY_EVENT_SOURCE` matches both CPUs
/// and device emitters. Plain PC rules retain the original CPU source IDs.
pub const ANY_EVENT_SOURCE: SourceId = SourceId(u32::MAX);

pub use top_bus::observe::{RuleAction, RuleHit, RuleHitCategory, RuleStatus, RuleTrigger};

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct RuleOptions {
    pub condition: Option<String>,
    pub action: RuleAction,
    /// Act on every Nth true match. None acts on every match.
    pub every: Option<core::num::NonZeroU32>,
    pub once: bool,
}

/// Native access filter. Zero lanes matches any beat. A nonzero mask
/// matches a beat driving any of the selected byte lanes.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct AccessFilter {
    pub space: AccessSpace,
    pub addresses: RangeInclusive<u64>,
    pub kind: AccessKind,
    pub lanes: u8,
    pub phase: AccessPhase,
    pub value: Option<u64>,
    pub status: Option<u32>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum AccessSpace {
    Architectural(AddressSpace),
    Bus(u32),
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum AccessKind {
    Read,
    Write,
    Execute,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum AccessPhase {
    Pre,
    Post,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum StepUnit {
    Instruction {
        master: SourceId,
    },
    /// Jaguar RISC. Retire a branch and the instruction in its sequential slot.
    BranchAndDelaySlot {
        master: SourceId,
    },
    /// A taken call runs to its return PC and original stack.
    Over {
        master: SourceId,
    },
    /// Stop at the current call level’s return.
    Out {
        master: SourceId,
    },
    /// A private one-shot instruction breakpoint.
    RunTo {
        master: SourceId,
        pc: u32,
    },
    Line,
    Field,
    /// A raster machine. Run to a beam event or position.
    Beam(BeamTarget),
    /// Atari 2600. Run to the first instruction whose source line is not the line of
    /// the instruction about to run, entering a call that has lines of its own. It needs
    /// sidecars that give source lines; without them it is one instruction.
    Source {
        master: SourceId,
    },
    /// Atari 7800. Stop at the next MARIA zone entry.
    MariaZone,
    /// Atari 7800. Stop at the next delivered display list interrupt.
    MariaDli,
}

/// Retained guest findings from an opt-in debugger capture.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct GuestFaultsView {
    pub found: Vec<crate::guest::GuestDiagnostic>,
    /// Whether the collector can identify unwritten bytes of physical RAM.
    pub ram_armed: bool,
}

/// Retained Game Boy guest faults from the current debugger capture.
pub type GbFaultsView = GuestFaultsView;

/// Where a [`StepUnit::Beam`] run ends.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum BeamTarget {
    /// The release of the next horizontal-sync wait: the start of the next line
    /// after a CPU wrote the strobe.
    Wsync,
    /// The first colour clock of this position in the current or the next field.
    /// `line` counts lines from the start of the field, `clock` colour clocks
    /// from the start of the line.
    Position { line: u16, clock: u16 },
}

/// The raster position at a cut of a machine that scans a picture.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct BeamPosition {
    /// Completed fields since power on.
    pub frame: u64,
    /// Lines since the start of the field.
    pub line: u16,
    /// Colour clocks since the start of the line.
    pub clock: u16,
    /// The CPU is held until the end of the line.
    pub held: bool,
}

impl StepUnit {
    /// Navigation commands share the pause and field-limit policy. A source step
    /// is one where the machine has source lines (Atari 2600): it runs through
    /// code that may take many fields, as a step over does.
    #[must_use]
    pub const fn navigation_cpu(self) -> Option<SourceId> {
        match self {
            Self::Over { master }
            | Self::Out { master }
            | Self::RunTo { master, .. }
            | Self::Source { master } => Some(master),
            _ => None,
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct StopReason {
    pub cut: Time,
    pub stops: Vec<DebugStop>,
    pub device_errors: Vec<DeviceFault>,
    pub step_pending: bool,
    pub field_target: Time,
    pub field_finalized: bool,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct DebugStop {
    pub source: SourceId,
    /// The event edge (the effect for post-access rules), distinct from the stop cut.
    pub at: Time,
    pub occurrence: u64,
    /// `KDebug_Halt` is built in and reports the reserved ID zero.
    pub rule_id: RuleId,
    pub pending: bool,
    pub detail: StopDetail,
    pub location: Option<Location>,
    pub activity: Option<CpuActivity>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Location {
    pub pc: u32,
    pub bytes: Vec<u8>,
    /// False when the storage view ends before a complete instruction.
    pub complete: bool,
    pub label: Option<(String, u32)>,
}
/// One row of a listing: an instruction, or bytes that decode as none.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ListingLine {
    pub pc: u32,
    pub bytes: Vec<u8>,
    pub label: Option<(String, u32)>,
    /// Mnemonic and operands. A relative operand shows its target address.
    pub text: String,
    /// The label at or below a relative operand's target, and the offset.
    pub target: Option<(String, u32)>,
}
/// A read-only source excerpt around the current instruction.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum SourceView {
    Unavailable(String),
    Excerpt {
        file: String,
        current_line: u32,
        lines: Vec<SourceRow>,
        diagnostic: Option<String>,
    },
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SourceRow {
    pub line: u32,
    pub text: String,
    pub can_break: bool,
    pub listing: Vec<ListingLine>,
    pub listing_truncated: bool,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct CpuActivity {
    pub access: Option<CpuAccess>,
    pub address_registers: Vec<RegisterChange>,
    pub exception_vector: Option<u8>,
    pub interrupt_accepted: bool,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct CpuAccess {
    pub address: u32,
    pub kind: top_bus::CycleKind,
    pub pending: bool,
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct RegisterChange {
    pub name: &'static str,
    pub before: u32,
    pub after: u32,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum StopDetail {
    KDebugHalt,
    Event {
        kind: u16,
        claim: &'static str,
    },
    Instruction {
        pc: u32,
    },
    Access {
        space: AccessSpace,
        address: u64,
        kind: AccessKind,
        lanes: u8,
        phase: AccessPhase,
        value: Option<u64>,
        status: Option<u32>,
    },
    Line {
        raster: u16,
    },
    HandlerEntry {
        pc: u32,
        accepted_at: Option<Time>,
    },
    FieldEnd,
    Step(StepUnit),
    StepLimit {
        unit: StepUnit,
        fields: u8,
    },
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ConsoleLine {
    pub at: Time,
    pub text: alloc::sync::Arc<str>,
}

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct ConsoleView {
    pub enabled: bool,
    pub lines: alloc::sync::Arc<[ConsoleLine]>,
    pub dropped: u64,
}

/// Opt-in Game Boy homebrew debug console settings (`ld b,b` source
/// breakpoints and `ld d,d` debug messages).
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct GbConsoleConfig {
    /// Stop execution on SM83 `ld b,b` (`$40`) source breakpoints.
    pub ld_bb_break: bool,
    /// Capture and decode `ld d,d` (`$52`) homebrew debug messages.
    pub ld_dd_messages: bool,
}

impl GbConsoleConfig {
    /// Both `ld b,b` breakpoints and `ld d,d` debug messages disabled.
    pub const OFF: Self = Self {
        ld_bb_break: false,
        ld_dd_messages: false,
    };

    /// Both `ld b,b` breakpoints and `ld d,d` debug messages enabled.
    pub const ALL: Self = Self {
        ld_bb_break: true,
        ld_dd_messages: true,
    };

    /// True when either homebrew debug hook is enabled.
    #[must_use]
    pub const fn any(self) -> bool {
        self.ld_bb_break || self.ld_dd_messages
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct DeviceFault {
    pub source: SourceId,
    pub code: u32,
    pub diagnostics: Vec<Diagnostic>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Diagnostic {
    /// A host media failure, outside guest state.
    Media {
        frame: u32,
        container: alloc::string::String,
        path: alloc::string::String,
        reason: alloc::string::String,
    },
    /// Evidence ledger entry for an unresolved hardware operation.
    Evidence(&'static str),
    Address(u64),
    Value(u64),
    Time(Time),
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Register {
    pub name: &'static str,
    pub value: u64,
    pub bits: u8,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum WriterOrigin {
    /// The write was applied while recording, but its instruction started earlier.
    Unknown,
    /// Storage was changed by an admitted host debugger edit.
    DebugMutation,
    /// A DSP echo write to sound RAM.
    Echo,
    Instruction {
        pc: u32,
    },
    Dma {
        beat: u64,
    },
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct AppliedWrite {
    pub origin: WriterOrigin,
    pub source: SourceId,
    pub lanes: u8,
    pub value: u64,
    pub at: Time,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum LastWriter {
    Covered {
        from: Time,
        through: Time,
        write: AppliedWrite,
    },
    UnknownBeforeCoverage {
        from: Time,
        through: Time,
    },
}

/// Who admitted a debug mutation transaction (A0-mut, docs/debug-mutation.md §5).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum MutationOrigin {
    UserEdit,
    RegisterPoke,
    PaletteEdit,
    Freeze,
    GdbWrite,
    FutureLua,
}

/// One changed component of a mutation transaction (A0-mut §5.1).
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum MutationChange {
    /// A changed physical or resolved-logical byte range, in the
    /// submitted space. `before`/`after` are the stored (post-masking)
    /// images; their lengths are equal.
    Memory {
        space: AddressSpace,
        address: u64,
        before: Vec<u8>,
        after: Vec<u8>,
    },
    /// One changed register (post-masking projected values). 68000
    /// stack-pointer changes are recorded against the `USP`/`SSP`
    /// slots; with `SR` they determine the active `A7` exactly.
    Register {
        master: SourceId,
        name: &'static str,
        before: u64,
        after: u64,
    },
}

/// One submitted register poke (A0-mut §4). `name` is a register name as
/// reported by [`Probe::registers`] (plus the internal names the session
/// refuses), e.g. `"D0"`, `"SR"`, `"PC"`, `"BC"`, `"IFF1"`.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct RegisterPoke {
    pub master: SourceId,
    pub name: &'static str,
    pub value: u64,
}

/// One registered general freeze (A0-mut §6): a physical byte range and
/// the masked image captured at admission. Palette locks are session
/// state too but keep their own [`Probe::vdp_palette_locks`] view.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct FreezeEntry {
    pub id: u64,
    pub space: AddressSpace,
    pub address: u64,
    pub bytes: Vec<u8>,
}

/// One atomic admitted mutation transaction in the bounded transcript.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct TranscriptEntry {
    pub seq: u64,
    pub cut: Time,
    pub epoch: u64,
    pub origin: MutationOrigin,
    pub changes: Vec<MutationChange>,
}

/// A retained transcript with its eviction counters and head state.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct TranscriptView {
    pub entries: Vec<TranscriptEntry>,
    pub lost_entries: u64,
    pub lost_bytes: u64,
    pub can_undo: bool,
    pub can_redo: bool,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DebugError {
    InvalidCondition {
        offset: usize,
    },
    Unsupported,
    UnknownRule,
    Unavailable,
    Refused,
    /// A refusal that names why: the storage would not accept the write.
    RefusedBecause(&'static str),
    IntegrityRequiresColdBoot,
    IntegrityOption(&'static str),
    InvalidTarget,
    QueueFull,
}

/// A workspace CPU context and its logical memory view.
/// The source selects the architecture's registers, disassembly and
/// instruction rules through the probe, even when CPUs share a decoder.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct DebugCpu {
    pub source: SourceId,
    pub name: &'static str,
    pub address_digits: usize,
    pub space: AddressSpace,
    pub ram_start: u32,
}

impl DebugCpu {
    /// Highest logical address representable by `self.address_digits` hex digits.
    #[must_use]
    pub const fn address_mask(self) -> u64 {
        let bits = if self.address_digits >= 16 {
            64
        } else {
            self.address_digits * 4
        };
        if bits == 64 {
            u64::MAX
        } else {
            (1u64 << bits) - 1
        }
    }
}

/// Operations are admitted between runs. Refused mutations leave the cut
/// and rules untouched.
///
/// Nothing here advances emulated time. `CoreSession::run_frame` is the
/// only call that does, so the picture, the sound and the effects of a
/// debug run leave through the same `FrameOutputs` as any other run. To
/// continue is to call `run_frame` again. To step is to arm a step and
/// call `run_frame`. A stop arrives as `RunOutcome::Stopped`.
/// Borrowed physical VDP storage at the current cut. VRAM and cached SAT words
/// use low-byte-first lanes; CRAM/VSRAM use big-endian words. No ports are read.
#[derive(Clone, Copy)]
pub struct VdpDebug<'a> {
    pub vram: &'a [u8],
    pub cram: &'a [u8],
    pub vsram: &'a [u8],
    pub registers: [u8; 24],
    pub sat_cache: &'a [[u8; 4]; 80],
    pub raster: [u16; 2],
    pub sprite_line: u16,
    pub sprite_selected: &'a [u8],
    pub sprite_masked: bool,
    /// Sticky core status: bit 6 overflow, bit 5 collision.
    pub sprite_flags: u8,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SmsVdpRevision {
    Sms1,
    Sms2,
    GameGear,
}

/// Native CRAM packs RGB222 in one byte or RGB444 in two little-endian bytes.
#[derive(Clone, Copy)]
pub struct SmsVdpDebug<'a> {
    pub revision: SmsVdpRevision,
    pub vram: &'a [u8],
    pub cram: &'a [u8],
    pub registers: [u8; 11],
    pub raster: [u16; 2],
    pub height: u16,
    pub status: u8,
    pub irq: bool,
    pub address: u16,
    pub read_buffer: u8,
    pub second_command_byte: bool,
    pub h_latch: u8,
    pub colour_latch: u8,
    pub sprite_line: Option<u16>,
    pub sprite_selected: [Option<u8>; 8],
}

/// Exact Mode 5 palette attribution for one presented, completed field.
/// Zero means no palette winner (blanking or a bus-driven CRAM dot).
#[derive(Clone, Debug)]
pub struct PalettePixels {
    pub width: u32,
    pub height: u32,
    pub field: FieldInfo,
    /// Packed dots: index in bits 0–5, gain in 6–7, backdrop in 8, valid in 9.
    pub dots: Vec<u16>,
}
impl PalettePixels {
    #[must_use]
    pub fn at(&self, x: u32, y: u32) -> Option<PalettePixel> {
        if x >= self.width || y >= self.height {
            return None;
        }
        PalettePixel::decode(*self.dots.get((y * self.width + x) as usize)?)
    }
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PalettePixel {
    pub index: u8,
    pub gain: u8,
    pub backdrop: bool,
}
impl PalettePixel {
    #[must_use]
    pub fn decode(dot: u16) -> Option<Self> {
        (dot & 512 != 0).then_some(Self {
            index: (dot & 63) as u8,
            gain: ((dot >> 6) & 3) as u8,
            backdrop: dot & 256 != 0,
        })
    }
}

/// Recent observed transfers, oldest first. History starts afresh after
/// unobserved execution or a timeline change and is never part of a save.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct CallHistory {
    pub events: Vec<(crate::observe::StackBoundary, u16)>,
    pub approximate: bool,
}

/// Default bounded capacity of the opt-in instruction trace ring buffer.
pub const DEFAULT_TRACE_CAPACITY: usize = 4_096;
/// Strict hard ceiling on the opt-in instruction trace ring buffer capacity.
pub const MAX_TRACE_CAPACITY: usize = 65_536;
/// Storage capacity for raw instruction bytes. Each producer applies its ISA limit.
pub const MAX_TRACE_BYTES: usize = 10;

/// Bitmask of CPUs recorded by the bounded instruction trace logger.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash)]
pub struct TraceCpuMask(u8);

impl TraceCpuMask {
    pub const NONE: Self = Self(0);
    pub const M68K: Self = Self(1 << 0);
    pub const Z80: Self = Self(1 << 1);
    pub const TLCS900H: Self = Self(1 << 2);
    /// The Atari 2600's 6507.
    pub const M6507: Self = Self(1 << 3);
    /// The two CPU families traced on stand-alone Mega Drive.
    pub const BOTH: Self = Self(Self::M68K.0 | Self::Z80.0);

    #[must_use]
    pub const fn from_bits(bits: u8) -> Self {
        Self(bits)
    }

    #[must_use]
    pub const fn bits(self) -> u8 {
        self.0
    }

    #[must_use]
    pub const fn is_empty(self) -> bool {
        self.0 == 0
    }

    #[must_use]
    pub const fn contains(self, other: Self) -> bool {
        (self.0 & other.0) == other.0
    }

    #[must_use]
    pub const fn union(self, other: Self) -> Self {
        Self(self.0 | other.0)
    }

    /// True when at least one CPU is selected and the probe supports every selected CPU.
    #[must_use]
    pub const fn is_valid_for(self, supported: Self) -> bool {
        !self.is_empty() && supported.contains(self)
    }
}

impl Default for TraceCpuMask {
    fn default() -> Self {
        Self::BOTH
    }
}

impl core::ops::BitOr for TraceCpuMask {
    type Output = Self;

    fn bitor(self, rhs: Self) -> Self::Output {
        Self(self.0 | rhs.0)
    }
}

impl core::ops::BitAnd for TraceCpuMask {
    type Output = Self;

    fn bitand(self, rhs: Self) -> Self::Output {
        Self(self.0 & rhs.0)
    }
}

/// Configuration for the opt-in bounded instruction trace logger.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct TraceConfig {
    /// Maximum number of retained entries (`1..=MAX_TRACE_CAPACITY`).
    pub capacity: usize,
    /// Which CPU families to trace, selected from [`Probe::trace_cpus`].
    pub cpus: TraceCpuMask,
    /// Capture compact architectural registers at each instruction start.
    pub capture_registers: bool,
}

impl TraceConfig {
    /// Default capacity and register policy for the selected CPU families.
    #[must_use]
    pub const fn for_cpus(cpus: TraceCpuMask) -> Self {
        Self {
            capacity: DEFAULT_TRACE_CAPACITY,
            cpus,
            capture_registers: false,
        }
    }

    #[must_use]
    pub const fn is_valid_for(self, supported: TraceCpuMask) -> bool {
        self.capacity != 0
            && self.capacity <= MAX_TRACE_CAPACITY
            && self.cpus.is_valid_for(supported)
    }
}

impl Default for TraceConfig {
    /// Default for stand-alone Mega Drive. Use [`Probe::default_trace_config`] with a probe.
    fn default() -> Self {
        Self::for_cpus(TraceCpuMask::BOTH)
    }
}

/// Compact architectural register snapshot captured at instruction start
/// only when [`TraceConfig::capture_registers`] is enabled.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum TraceRegisters {
    M68k {
        d: [u32; 8],
        a: [u32; 8],
        sr: u16,
    },
    Z80 {
        af: u16,
        bc: u16,
        de: u16,
        hl: u16,
        ix: u16,
        iy: u16,
        sp: u16,
        i: u8,
        r: u8,
        iff1: bool,
        iff2: bool,
        im: u8,
    },
    Tlcs900h {
        /// Four banks ordered by register-file pointer, each containing XWA, XBC, XDE, XHL.
        banks: [[u32; 4]; 4],
        /// Unbanked XIX, XIY, XIZ and XSP.
        index: [u32; 4],
        /// Status register, including the register-file pointer in bits 9:8.
        sr: u16,
        f_alt: u8,
    },
    W65c816 {
        a: u16,
        x: u16,
        y: u16,
        s: u16,
        d: u16,
        dbr: u8,
        p: u8,
    },
    Spc700 {
        a: u8,
        x: u8,
        y: u8,
        sp: u8,
        psw: u8,
    },
    GbaArm {
        args: [u32; 4],
        sp: u32,
        cpsr: u32,
    },
    V810 {
        gpr: [u32; 32],
        psw: u32,
    },
    /// `HuC6280` registers and MPR image at the start of the instruction.
    Huc6280 {
        a: u8,
        x: u8,
        y: u8,
        s: u8,
        p: u8,
        mpr: [u8; 8],
    },
    /// The 6502 family's registers as an instruction starts. `PC` is the entry's own.
    Mos6502 {
        a: u8,
        x: u8,
        y: u8,
        s: u8,
        p: u8,
    },
}

/// SNES instruction timing in the entry cut's clock domain (S-CPU master
/// clocks or SPC700 resonator clocks), from opcode fetch through retirement.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct SnesTraceDetail {
    pub ticks: Option<u64>,
    /// Live E/M/X pins at S-CPU fetch. SPC700 has fixed operand widths.
    pub emx: Option<[bool; 3]>,
}

/// One retained instruction recorded by the bounded trace logger.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct TraceEntry {
    /// Monotonic entry sequence number.
    pub seq: u64,
    /// Instruction-start edge in the machine's reference domain: the edge at which decode
    /// begins for the Mega Drive CPUs and consumes the first byte for the TLCS-900/H. After
    /// a redirect that is later than the redirect, because decode waits for the demand fill.
    /// A TLCS-900/H block repeat is one entry for the whole repeat, unless the session
    /// observes each iteration, which adds one entry per further element.
    pub cut: Time,
    /// Executing CPU source in the probe's source catalog.
    pub source: SourceId,
    /// Architectural PC in the logical address space of the source.
    pub pc: u32,
    /// The memory bank the instruction was fetched from, on boards that report one
    /// (such as the Atari 2600 and Game Boy / Game Boy Color). Bank-qualified names
    /// need it, since one `PC` can address multiple banks.
    pub bank: Option<u16>,
    /// Side-effect-free captured instruction bytes (`bytes[..usize::from(len)]`).
    pub bytes: [u8; MAX_TRACE_BYTES],
    /// Valid byte count in `bytes`.
    pub len: u8,
    /// Optional architectural register snapshot (`Some` only when `capture_registers` is true).
    pub registers: Option<TraceRegisters>,
    pub snes: Option<SnesTraceDetail>,
}

impl TraceEntry {
    /// Returns the captured raw instruction bytes slice.
    #[must_use]
    pub fn instruction_bytes(&self) -> &[u8] {
        let end = usize::from(self.len).min(MAX_TRACE_BYTES);
        &self.bytes[..end]
    }
}

/// Owned snapshot of the bounded instruction trace log.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct TraceLogView {
    /// Active configuration, or `None` when trace logging is disabled.
    pub config: Option<TraceConfig>,
    /// Retained entries in chronological order (oldest first).
    pub entries: Vec<TraceEntry>,
    /// Total retained instructions recorded since the last clear or discontinuity.
    pub total_recorded: u64,
    /// Oldest entries evicted by the ring bound since the last clear or discontinuity.
    pub dropped: u64,
    /// Monotonic discontinuity epoch incremented on clear, reconfiguration, load, undo-load, or rewind.
    pub epoch: u64,
}

/// Strict hard ceiling on the ROM Code/Data Logger table in bytes (8 MiB).
pub const MAX_CDL_ROM_BYTES: usize = 8 * 1024 * 1024;
/// Strict hard ceiling on the cartridge SRAM Code/Data Logger table in bytes (256 KiB).
pub const MAX_CDL_SRAM_BYTES: usize = 256 * 1024;

/// Per-byte classification flags recorded by the bounded Code/Data Logger (CDL).
///
/// Uniform byte-level instruction convention across the 68000, the Z80 and the TLCS-900/H:
/// - Byte `0` of every executed instruction sets [`Self::CODE`] along with the
///   executing CPU bit ([`Self::M68K`] or [`Self::Z80`]).
/// - Subsequent bytes `1..len` of every executed instruction set [`Self::OPERAND`]
///   along with the executing CPU bit.
/// - Instruction opcode and operand fetches never set [`Self::DATA_READ`].
/// - Non-fetch CPU data reads set [`Self::DATA_READ`] and CPU data writes set
///   [`Self::DATA_WRITE`].
/// - Writing to a writable physical backing byte (`WORK_RAM`, `SOUND_RAM`, or `SRAM`)
///   that already has [`Self::CODE`] or [`Self::OPERAND`] set also sets
///   [`Self::MODIFIED_CODE`].
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Hash)]
pub struct CdlFlags(u8);

impl CdlFlags {
    pub const NONE: Self = Self(0);
    /// First byte (byte 0) of an executed instruction.
    pub const CODE: Self = Self(1 << 0);
    /// Subsequent byte (`1..len`) of an executed instruction.
    pub const OPERAND: Self = Self(1 << 1);
    /// Non-fetch CPU data read.
    pub const DATA_READ: Self = Self(1 << 2);
    /// CPU data write.
    pub const DATA_WRITE: Self = Self(1 << 3);
    /// Executed or accessed by the 68000.
    pub const M68K: Self = Self(1 << 4);
    /// Executed or accessed by the Z80.
    pub const Z80: Self = Self(1 << 5);
    /// Writable-backing byte written after already having `CODE` or `OPERAND` set.
    pub const MODIFIED_CODE: Self = Self(1 << 6);
    /// Executed or accessed by the Pocket's TLCS-900/H.
    pub const TLCS900H: Self = Self(1 << 7);

    #[must_use]
    pub const fn from_bits(bits: u8) -> Self {
        Self(bits)
    }

    #[must_use]
    pub const fn bits(self) -> u8 {
        self.0
    }

    #[must_use]
    pub const fn is_empty(self) -> bool {
        self.0 == 0
    }

    #[must_use]
    pub const fn contains(self, other: Self) -> bool {
        (self.0 & other.0) == other.0
    }

    #[must_use]
    pub const fn intersects(self, other: Self) -> bool {
        (self.0 & other.0) != 0
    }

    #[must_use]
    pub const fn union(self, other: Self) -> Self {
        Self(self.0 | other.0)
    }
}

impl core::ops::BitOr for CdlFlags {
    type Output = Self;

    fn bitor(self, rhs: Self) -> Self::Output {
        Self(self.0 | rhs.0)
    }
}

impl core::ops::BitOrAssign for CdlFlags {
    fn bitor_assign(&mut self, rhs: Self) {
        self.0 |= rhs.0;
    }
}

impl core::ops::BitAnd for CdlFlags {
    type Output = Self;

    fn bitand(self, rhs: Self) -> Self::Output {
        Self(self.0 & rhs.0)
    }
}

impl core::ops::BitAndAssign for CdlFlags {
    fn bitand_assign(&mut self, rhs: Self) {
        self.0 &= rhs.0;
    }
}

/// Configuration for the opt-in bounded Code/Data Logger.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct CdlConfig {
    /// Which CPUs to log (`M68K`, `Z80`, or `BOTH`).
    pub cpus: TraceCpuMask,
}

impl Default for CdlConfig {
    fn default() -> Self {
        Self {
            cpus: TraceCpuMask::BOTH,
        }
    }
}

/// Aggregated byte classification counts for one physical CDL storage space.
///
/// Because a single byte can carry multiple flags (for example both `CODE` and
/// `DATA_READ`, or `CODE` and `MODIFIED_CODE`), the per-flag counts are
/// independent and may overlap. `unclassified_bytes` counts bytes with
/// [`CdlFlags::NONE`].
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct CdlSpaceSummary {
    pub space: AddressSpace,
    pub total_bytes: u64,
    pub code_bytes: u64,
    pub operand_bytes: u64,
    pub data_read_bytes: u64,
    pub data_write_bytes: u64,
    pub modified_code_bytes: u64,
    pub unclassified_bytes: u64,
}

/// Owned summary snapshot of the bounded Code/Data Logger.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct CdlSummary {
    /// Active configuration, or `None` when CDL is disabled.
    pub config: Option<CdlConfig>,
    /// Monotonic discontinuity epoch incremented on clear, reconfiguration, load, undo-load, rewind, or disable.
    pub epoch: u64,
    /// Total retained CPU byte-writes to writable bytes that already had `CODE` or `OPERAND` set.
    pub ram_code_writes: u64,
    /// Per-space byte summaries (empty when CDL is disabled).
    pub spaces: Vec<CdlSpaceSummary>,
}

/// Which kind of VDP DMA transfer a [`DmaTransferRecord`] describes (M4-1).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DmaKind {
    /// 68000-bus source words pushed through the FIFO.
    Bus,
    /// VRAM fill generated beats after the trigger data-port word.
    Fill,
    /// Internal VRAM-to-VRAM byte copy.
    Copy,
}

/// Physical VDP space a DMA transfer or FIFO commit targets (M4-1).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DmaDestSpace {
    Vram,
    Cram,
    Vsram,
}

/// One completed or active VDP DMA transfer (M4-1). `beats_done` counts
/// transferred beats (bus words pushed, fill/copy beats committed);
/// `completed` is false while the transfer is the live snapshot's active
/// DMA or was aborted by a discontinuity.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct DmaTransferRecord {
    /// Monotonic transfer sequence number starting at `0` per epoch for finalized
    /// (completed or aborted) transfers, or `u64::MAX` for an in-flight
    /// active transfer appended to [`DmaFifoView::transfers`].
    pub seq: u64,
    pub kind: DmaKind,
    /// Programmed 68000 source byte address (bus DMA); for fill/copy the
    /// programmed low source bits are reported as-is.
    pub source: u32,
    pub dest_space: Option<DmaDestSpace>,
    /// Programmed destination (command address register at start).
    pub dest_address: u32,
    /// Programmed length in beats (65,536 when the register held zero).
    pub length_beats: u32,
    /// Beats completed when the record was finalized.
    pub beats_done: u64,
    /// True when the transfer ran to length zero without discontinuity.
    pub completed: bool,
    /// 68000 bus-hold ticks charged to this transfer (bus kind only).
    pub bus_hold_ticks: u64,
    /// Start edge in the machine's reference domain.
    pub started_at: Time,
    /// Completion/abort edge, when known.
    pub ended_at: Option<Time>,
}

/// One FIFO-full CPU stall (M4-1).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct FifoWaitRecord {
    /// Waiting CPU (`M68K` or `Z80` source IDs).
    pub source: SourceId,
    /// Wait duration in master ticks.
    pub wait_ticks: u64,
    /// Edge at which the write was readied.
    pub at: Time,
}

/// Live FIFO/DMA snapshot (M4-1): occupancy `0..=4` plus the active DMA
/// phase, if any.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct FifoSnapshot {
    pub occupancy: u8,
    /// Active DMA kind while a transfer is running.
    pub active_kind: Option<DmaKind>,
    /// Beats remaining in the active transfer, when known.
    pub active_remaining: Option<u32>,
    /// Current programmed source address of the active transfer.
    pub active_source: Option<u32>,
    /// Current destination address of the active transfer.
    pub active_dest: Option<u32>,
}

/// Owned snapshot of the opt-in DMA/FIFO telemetry log (M4-1).
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct DmaFifoView {
    /// Whether telemetry recording is enabled on this probe.
    pub enabled: bool,
    /// Live FIFO/DMA snapshot.
    pub snapshot: FifoSnapshot,
    /// Finalized (completed or aborted) transfers, oldest first with
    /// monotonic `seq` starting at `0`, followed when a DMA is currently
    /// active by its in-flight snapshot using sentinel `seq == u64::MAX`
    /// (`completed == false`, `ended_at == None`), bounded.
    pub transfers: Vec<DmaTransferRecord>,
    /// Recorded FIFO-full waits, oldest first, bounded.
    pub waits: Vec<FifoWaitRecord>,
    /// Transfers evicted by the ring bound since the last clear.
    pub dropped_transfers: u64,
    /// Waits evicted by the ring bound since the last clear.
    pub dropped_waits: u64,
    /// Monotonic discontinuity epoch (clear, load, reset, rewind, integrity).
    pub epoch: u64,
}

/// Hard bound retained for completed DMA transfer records (M4-1).
pub const MAX_DMA_FIFO_TRANSFERS: usize = 256;
/// Hard bound retained for FIFO-full wait records (M4-1).
pub const MAX_DMA_FIFO_WAITS: usize = 256;

/// Why a master waited for a bus (M4-2). Mirrors the core classification;
/// the breakdown is coherent: every attributed wait tick lands in exactly
/// one category per master, except bank-stolen clocks, which are totaled
/// separately in [`BusContentionTotals::bank_stolen_ticks`].
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum WaitCategory {
    /// Blocked while VDP bus DMA held the main bus.
    DmaHold,
    /// Z80 `$8000-$FFFF` bank-window contention.
    Z80Bank,
    /// `$A11100` BUSREQ held the Z80, or a 68000 bridge behind it.
    BusReq,
    /// A data-port write stalled on a full VDP FIFO.
    VdpFifo,
    /// DRAM/external refresh penalty added to a cycle.
    Refresh,
    /// Remaining arbitration delay not attributed above.
    #[default]
    Arbitration,
}

/// Per-master cumulative wait ticks and counts by category (M4-2).
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct MasterWaitBreakdown {
    pub dma_hold_ticks: u64,
    pub dma_hold_count: u64,
    pub z80_bank_ticks: u64,
    pub z80_bank_count: u64,
    pub busreq_ticks: u64,
    pub busreq_count: u64,
    pub vdp_fifo_ticks: u64,
    pub vdp_fifo_count: u64,
    pub refresh_ticks: u64,
    pub refresh_count: u64,
    pub arbitration_ticks: u64,
    pub arbitration_count: u64,
}

impl MasterWaitBreakdown {
    /// Add one attributed wait.
    pub fn add(&mut self, category: WaitCategory, ticks: u64) {
        let (total, count) = match category {
            WaitCategory::DmaHold => (&mut self.dma_hold_ticks, &mut self.dma_hold_count),
            WaitCategory::Z80Bank => (&mut self.z80_bank_ticks, &mut self.z80_bank_count),
            WaitCategory::BusReq => (&mut self.busreq_ticks, &mut self.busreq_count),
            WaitCategory::VdpFifo => (&mut self.vdp_fifo_ticks, &mut self.vdp_fifo_count),
            WaitCategory::Refresh => (&mut self.refresh_ticks, &mut self.refresh_count),
            WaitCategory::Arbitration => (&mut self.arbitration_ticks, &mut self.arbitration_count),
        };
        *total = total.saturating_add(ticks);
        *count = count.saturating_add(1);
    }

    /// Ticks attributed to `category`.
    #[must_use]
    pub const fn ticks_for(self, category: WaitCategory) -> u64 {
        match category {
            WaitCategory::DmaHold => self.dma_hold_ticks,
            WaitCategory::Z80Bank => self.z80_bank_ticks,
            WaitCategory::BusReq => self.busreq_ticks,
            WaitCategory::VdpFifo => self.vdp_fifo_ticks,
            WaitCategory::Refresh => self.refresh_ticks,
            WaitCategory::Arbitration => self.arbitration_ticks,
        }
    }
}

/// Cumulative bus-contention and IRQ totals since the last clear or
/// discontinuity (M4-2). `dma_hold_ticks` is the total duration the VDP
/// bus DMA held the main bus; the per-master `DmaHold` breakdown counts
/// only the ticks a specific master was blocked behind that hold.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct BusContentionTotals {
    pub m68k: MasterWaitBreakdown,
    pub z80: MasterWaitBreakdown,
    /// Completed VDP bus-DMA holds on the main bus.
    pub dma_hold_count: u64,
    /// Total master ticks the DMA held the main bus (completed holds).
    pub dma_hold_ticks: u64,
    /// Completed BUSREQ assertions (Z80 halted intervals).
    pub busreq_hold_count: u64,
    /// Total master ticks the Z80 spent halted under completed BUSREQ holds.
    pub busreq_hold_ticks: u64,
    /// Scheduler bank-stolen drains for Z80 bank-window accesses.
    pub bank_stolen_count: u64,
    /// Total Z80 bank-stolen clocks converted to master ticks.
    pub bank_stolen_ticks: u64,
    /// Interrupt assertions observed (including still-pending ones).
    pub irqs_asserted: u64,
    /// Interrupt assertions sampled while masked (SR mask / `!IFF1 || EI delay`).
    pub irqs_masked: u64,
    /// Interrupts acknowledged by their CPU.
    pub irqs_acknowledged: u64,
    /// Interrupts whose line deasserted before acknowledgement.
    pub irqs_missed: u64,
}

/// One attributed bus wait (M4-2), oldest first in [`BusIrqView::waits`].
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct BusWaitEvent {
    /// Waiting master (`M68K` or `Z80` source IDs; other masters are not
    /// attributed here).
    pub source: SourceId,
    pub category: WaitCategory,
    /// Wait duration in master ticks.
    pub wait_ticks: u64,
    /// Request edge in the machine reference domain.
    pub request_edge: u64,
    /// Grant (ready) edge in the machine reference domain.
    pub grant_edge: u64,
    /// Edge at which the wait was attributed.
    pub at: Time,
}

/// Which interrupt source a record describes (M4-2).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum IrqSource {
    /// 68000 level 6 (VINT).
    M68kVint,
    /// 68000 level 4 (HINT).
    M68kHint,
    /// 68000 level 2 (EXT).
    M68kExt,
    /// Z80 INT from the VDP.
    Z80Int,
}

impl IrqSource {
    /// The asserted IPL level (6/4/2 for the 68000, 1 for the Z80).
    #[must_use]
    pub const fn level(self) -> u8 {
        match self {
            Self::M68kVint => 6,
            Self::M68kHint => 4,
            Self::M68kExt => 2,
            Self::Z80Int => 1,
        }
    }
}

/// One finalized interrupt observation (M4-2). `masked` is the mask sampled
/// at assertion (68000: `level <= SR` interrupt priority mask; Z80:
/// `!IFF1 || EI delay`), so a record acknowledged after the mask was lowered still
/// reports `masked == true` with a latency that includes the masked delay.
/// `acknowledged == false` means the line deasserted first (missed), or the
/// record is a still-pending snapshot (see [`PendingIrq`]).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct IrqLatencyRecord {
    /// Monotonic record sequence starting at `0`.
    pub seq: u64,
    pub source: IrqSource,
    pub level: u8,
    /// Assertion edge. For an acknowledgement observed without a sampled
    /// assertion (the line predates tracking), this equals `ended_at` and
    /// `latency_ticks` is `None`.
    pub asserted_at: Time,
    /// Acknowledgement or deassertion edge, when finalized.
    pub ended_at: Option<Time>,
    /// `ended_at - asserted_at` in master ticks, when finalized.
    pub latency_ticks: Option<u64>,
    pub acknowledged: bool,
    pub masked: bool,
}

/// A still-asserted interrupt in the live snapshot (M4-2).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PendingIrq {
    pub source: IrqSource,
    pub level: u8,
    pub asserted_at: Time,
    pub masked: bool,
}

/// Live bus/IRQ snapshot (M4-2). `dma_hold_since`/`busreq_since` are the
/// start edges of the currently open hold intervals, if any; their
/// durations are only totaled when the interval completes.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct BusIrqSnapshot {
    pub dma_held: bool,
    pub dma_hold_since: Option<Time>,
    pub busreq_asserted: bool,
    pub busreq_since: Option<Time>,
    /// Still-asserted interrupts, oldest assertion first.
    pub pending_irqs: Vec<PendingIrq>,
}

/// Owned snapshot of the opt-in bus-contention/IRQ telemetry log (M4-2).
///
/// Line transitions are sampled around device changes and at the end of
/// a run. Pending intervals that started before tracking or span an
/// unobserved gap cannot be reconstructed.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct BusIrqView {
    /// Whether telemetry recording is enabled on this probe.
    pub enabled: bool,
    /// Cumulative totals since the last clear/discontinuity.
    pub totals: BusContentionTotals,
    /// Live hold/pending snapshot.
    pub snapshot: BusIrqSnapshot,
    /// Recorded attributed waits, oldest first, bounded.
    pub waits: Vec<BusWaitEvent>,
    /// Finalized interrupt records, oldest first, bounded.
    pub irqs: Vec<IrqLatencyRecord>,
    /// Waits evicted by the ring bound since the last clear.
    pub dropped_waits: u64,
    /// Interrupt records evicted by the ring bound since the last clear.
    pub dropped_irqs: u64,
    /// Monotonic discontinuity epoch (clear, load, reset, rewind, integrity).
    pub epoch: u64,
}

/// Hard bound retained for attributed bus-wait records (M4-2).
pub const MAX_BUS_WAIT_EVENTS: usize = 256;
/// Hard bound retained for finalized IRQ latency records (M4-2).
pub const MAX_IRQ_RECORDS: usize = 256;

pub use top_bus::av::md_raster::{
    MdRasterBeam, MdRasterEvent, MdRasterEventKind, SpriteScanDecision, SpriteScanEnd,
    SpriteTileResult,
};

/// Hard record limit per finalized or partial field.
pub const MAX_VDP_RASTER_FIELD_EVENTS: usize = 32_768;

/// Owned observations from a retained interval of an MD field.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct VdpRasterField {
    /// Set when the session finalizes the field.
    pub field_index: Option<u64>,
    pub start: Time,
    /// Exclusive retained cut for this interval.
    pub end: Time,
    /// The retained interval spans the entire finalized field. Consult
    /// `lost` and unsupported-mode events for holes within that interval.
    pub complete: bool,
    /// Absolute tick order, stable in observation order at ties. A sprite's
    /// target line can cross a field boundary or differ from the beam line.
    pub records: Vec<MdRasterEvent>,
    /// Events lost to the field record limit.
    pub lost: u64,
    pub first_lost_tick: Option<u64>,
}

/// Owned stand-alone MD snapshot. Coordinates are emulated counters and
/// reference ticks. They carry no pixel projection or hardware measurement.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct VdpRasterView {
    /// Changes on clear, load, rewind or disable/re-enable.
    pub epoch: u64,
    /// Current machine cut. Can differ from the last observed cut after a
    /// speculative or otherwise unrecorded advance.
    pub cut: Time,
    pub observed_until: Option<Time>,
    /// Up to two finalized intervals, oldest first, and one open interval.
    pub fields: Vec<VdpRasterField>,
    /// Finalized intervals evicted by the history limit.
    pub evicted_fields: u64,
    /// Forward gaps in capture. Each gap drops the previously open interval
    /// because its continuation was unobserved.
    pub gaps: u64,
}

/// Instruction-history navigation for a single master.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ReverseAction {
    /// Restore the preceding instruction boundary.
    Step,
    /// Find the preceding stop under the current rules.
    Continue,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum ReverseStop {
    /// The restored cut, with no pending step. A plain step has no rule hits.
    Stopped(StopReason),
    /// No earlier match or boundary. The machine is at the oldest retained cut.
    HistoryStart,
}

pub use top_bus::a7800::{A7800Device, A7800Page, A7800Probe, MemoryRegion as A7800MemoryRegion};

impl From<A7800Device> for SourceId {
    fn from(device: A7800Device) -> Self {
        Self(u32::from(device as u8))
    }
}

pub trait Probe {
    // Per-family accessors. New family methods go in `debug/family/<fam>.rs`, not here.
    with_families!(family_accessors);

    /// Passive audio snapshot at the current cut.
    ///
    /// # Errors
    /// Refuses unsupported or inaccessible sessions.
    fn a7800_audio(&self) -> Result<A7800AudioView, DebugError> {
        Err(DebugError::Unsupported)
    }

    /// # Errors
    /// Refuses unsupported or inaccessible sessions.
    fn set_a7800_audio_panel(&mut self, _enabled: bool) -> Result<(), DebugError> {
        Err(DebugError::Unsupported)
    }

    /// # Errors
    /// Refuses unsupported or inaccessible sessions.
    fn set_a7800_audio_mix(&mut self, _mix: A7800AudioMix) -> Result<(), DebugError> {
        Err(DebugError::Unsupported)
    }

    /// Whether the session admits the Game Boy Advance debugger panels.
    fn gba_panels_supported(&self) -> bool {
        false
    }

    /// Frozen PPU storage and latches for the requested image.
    ///
    /// # Errors
    /// Requires an admitted GBA debug session.
    fn gba_graphics_view(
        &self,
        _request: GbaGraphicsRequest,
    ) -> Result<GbaGraphicsView, DebugError> {
        Err(DebugError::Unsupported)
    }

    /// Frozen GBA I/O and engine state.
    ///
    /// # Errors
    /// Requires an admitted GBA debug session.
    fn gba_io_panel(&self) -> Result<GbaIoPanel, DebugError> {
        Err(DebugError::Unsupported)
    }

    /// Current source, waveform and FIFO state.
    ///
    /// # Errors
    /// Requires an admitted GBA debug session.
    fn gba_audio_view(&self) -> Result<GbaAudioView, DebugError> {
        Err(DebugError::Unsupported)
    }

    /// Whether GBA raster capture is active.
    fn gba_events_enabled(&self) -> bool {
        false
    }

    /// Retained fields of accepted GBA raster activity.
    ///
    /// # Errors
    /// Requires active capture in an admitted GBA debug session.
    fn gba_events_view(&self) -> Result<GbaEventsView, DebugError> {
        Err(DebugError::Unsupported)
    }

    /// Start or stop GBA raster capture. Stopping clears its history.
    ///
    /// # Errors
    /// Requires an admitted GBA debug session.
    fn set_gba_events(&mut self, _enabled: bool) -> Result<(), DebugError> {
        Err(DebugError::Unsupported)
    }

    /// Discard the retained GBA raster events.
    ///
    /// # Errors
    /// Requires an admitted GBA debug session.
    fn clear_gba_events(&mut self) -> Result<(), DebugError> {
        Err(DebugError::Unsupported)
    }

    /// Queue a raw GBA palette halfword at the current cut.
    ///
    /// # Errors
    /// Requires mutation admission and an index below 512.
    fn gba_edit_palette(&mut self, _index: u16, _value: u16) -> Result<(), DebugError> {
        Err(DebugError::Unsupported)
    }

    /// Queue a raw halfword access to physical GBA video storage.
    ///
    /// # Errors
    /// Requires mutation admission and an aligned, in-range offset.
    fn gba_edit_video(
        &mut self,
        _region: GbaVideoRegion,
        _offset: u32,
        _value: u16,
    ) -> Result<(), DebugError> {
        Err(DebugError::Unsupported)
    }

    /// Select host playback sources. Solo takes priority over mute.
    ///
    /// # Errors
    /// Requires an admitted GBA debug session.
    fn set_gba_audio_mix(&mut self, _muted: u8, _solo: u8) -> Result<(), DebugError> {
        Err(DebugError::Unsupported)
    }

    /// Game Boy Advance BIOS logging support and current capture state.
    fn gba_swi_tracking(&self) -> Option<bool> {
        None
    }

    /// # Errors
    /// The current session must admit GBA debug observation.
    fn set_gba_swi_tracking(&mut self, _enabled: bool) -> Result<(), DebugError> {
        Err(DebugError::Unsupported)
    }

    /// # Errors
    /// The current session must admit GBA debug observation.
    fn clear_gba_swi_log(&mut self) -> Result<(), DebugError> {
        Err(DebugError::Unsupported)
    }

    /// # Errors
    /// Capture must be enabled in an admitted GBA session.
    fn gba_swi_log(&self) -> Result<GbaSwiLog, DebugError> {
        Err(DebugError::Unsupported)
    }

    /// GBA stops at IRQ and synchronous exception entry, respectively.
    fn gba_exception_stops(&self) -> Option<(bool, bool)> {
        None
    }

    /// # Errors
    /// The current session must admit GBA debug observation.
    fn set_gba_exception_stops(&mut self, _irq: bool, _exception: bool) -> Result<(), DebugError> {
        Err(DebugError::Unsupported)
    }

    /// Whether Atari 5200 video observations are enabled, if supported.
    fn a5200_video_tracking(&self) -> Option<bool> {
        None
    }

    /// # Errors
    /// Returns `Unsupported` for other systems or an admission error if debugging is refused.
    fn set_a5200_video_tracking(&mut self, _enabled: bool) -> Result<(), DebugError> {
        Err(DebugError::Unsupported)
    }

    /// # Errors
    /// Returns `Unsupported` for other systems or an admission error if debugging is refused.
    fn a5200_display_list(&self) -> Result<A5200DisplayListView, DebugError> {
        Err(DebugError::Unsupported)
    }

    /// # Errors
    /// Returns `Unsupported` for other systems or an admission error if debugging is refused.
    fn a5200_dma(&self) -> Result<A5200DmaView, DebugError> {
        Err(DebugError::Unsupported)
    }

    /// Optional passive Atari 7800 device inspection at the current cut.
    fn a7800(&self) -> Option<&dyn A7800Probe> {
        None
    }

    /// Open the Atari 7800 workspace explicitly and end its active claim.
    ///
    /// # Errors
    /// Refuses unsupported sessions and unavailable debugger cuts.
    fn open_a7800_debugger(&mut self) -> Result<(), DebugError> {
        Err(DebugError::Unsupported)
    }

    /// Atari 7800 graphics viewers at the current cut. Unsupported on other
    /// sessions.
    ///
    /// # Errors
    /// Refuses unsupported sessions and unavailable debugger cuts.
    fn a7800_graphics(
        &self,
        _request: &A7800GraphicsRequest,
    ) -> Result<A7800GraphicsView, DebugError> {
        Err(DebugError::Unsupported)
    }

    /// Enable or disable a single Atari 7800 page's retained capture.
    ///
    /// # Errors
    /// Refuses unsupported sessions and capture under an integrity claim.
    fn set_a7800_capture(&mut self, _page: A7800Page, _enabled: bool) -> Result<(), DebugError> {
        Err(DebugError::Unsupported)
    }

    /// The journaled edit space for an installed physical Atari 7800 region.
    fn a7800_memory_edit_space(&self, _region: A7800MemoryRegion) -> Option<AddressSpace> {
        None
    }

    /// Last covered writer to a physical Atari 7800 byte.
    fn a7800_physical_writer(&self, _address: A7800MemoryAddress) -> Option<LastWriter> {
        None
    }

    fn a7800_memory_trace(&self) -> Option<A7800MemoryEvidence<A7800MemoryTransfer>> {
        None
    }

    fn a7800_memory_cdl(&self) -> Option<(A7800Cdl, usize)> {
        None
    }

    /// DASM source generated from the active Atari 7800 Memory capture.
    ///
    /// # Errors
    /// Returns `Unsupported` for other systems or `Unavailable` without a memory capture.
    fn a7800_disassembly_export(&self) -> Result<A7800DisassemblyExport, DebugError> {
        Err(DebugError::Unsupported)
    }

    fn a7800_memory_profile(
        &self,
    ) -> Option<A7800MemoryEvidence<(A7800ProfilePc, A7800ProfileRow)>> {
        None
    }

    /// Recent SALLY opcode addresses with their physical cartridge offsets.
    fn a7800_opcode_fetches(&self) -> Vec<(u16, Option<usize>)> {
        Vec::new()
    }

    /// Retained SALLY instructions and bus activity, if subscribed.
    fn a7800_cpu_bus(&self) -> Option<A7800CpuBusView> {
        None
    }

    /// The retained MARIA frame and display lists, when the page is subscribed.
    fn a7800_display_list(&self) -> Option<A7800DisplayListView> {
        None
    }

    /// Passive observations from the Atari 7800 guest capture and resolver.
    ///
    /// # Errors
    /// Refuses unsupported sessions and unavailable debugger cuts.
    fn a7800_guest_faults(&self) -> Result<GuestFaultsView, DebugError> {
        Err(DebugError::Unsupported)
    }

    /// Re-arm the Atari 7800 report latch.
    ///
    /// # Errors
    /// Refuses unsupported sessions and unavailable debugger cuts.
    fn clear_a7800_guest_faults(&mut self) -> Result<(), DebugError> {
        Err(DebugError::Unsupported)
    }

    /// Stable for a debugger connection, even when history is exhausted.
    /// Field rewind alone cannot provide instruction history (#605).
    fn supports_reverse(&self, _master: SourceId, _action: ReverseAction) -> bool {
        false
    }

    /// Synchronously navigate retained history at a stopped cut. Implementors
    /// must bound the work, restore matching debugger receipts and output
    /// prefix, preserve current rule IDs and discard stale history on divergence.
    /// Continue without a match restores the oldest cut. Stepping back there
    /// leaves it unchanged. Both return [`ReverseStop::HistoryStart`].
    ///
    /// # Errors
    /// Leave state unchanged on error. Return [`DebugError::Unsupported`] for an
    /// unadvertised action, [`DebugError::Refused`] if running or integrity forbids
    /// navigation, and [`DebugError::Unavailable`] for a provisional cut.
    fn reverse(
        &mut self,
        _master: SourceId,
        _action: ReverseAction,
    ) -> Result<ReverseStop, DebugError> {
        Err(DebugError::Unsupported)
    }

    /// Available on CPUs supporting `Over`, `Out` and `RunTo`. The accompanying
    /// bank is meaningful only on the Z80.
    fn call_history(&self, _master: SourceId) -> Option<CallHistory> {
        None
    }

    /// Whether this CPU supports `Over`, `Out` and `RunTo`.
    fn supports_navigation(&self, master: SourceId) -> bool {
        self.call_history(master).is_some()
    }

    /// The beam at the current cut, on a machine that has a raster to run to.
    fn beam(&self) -> Option<BeamPosition> {
        None
    }

    /// Side-effect-free capture of the last completed displayed field.
    fn palette_pixels(&self) -> Option<&PalettePixels> {
        None
    }
    /// Session palette locks, separate from emulated state and savestates.
    fn vdp_palette_locks(&self) -> [Option<u16>; 64] {
        [None; 64]
    }

    /// Direct storage inspection, without FIFO, latch, DMA or status effects.
    fn vdp(&self) -> Option<VdpDebug<'_>> {
        None
    }

    /// Native Master System / Game Gear VDP storage at the current cut.
    fn sms_vdp(&self) -> Option<SmsVdpDebug<'_>> {
        None
    }

    /// Inspect live OPN2 and PSG state together without advancing time, reading
    /// device ports, arming an observer or sampling the audio sink.
    ///
    /// # Errors
    /// `Unsupported` outside stand-alone native MD (including Power Base
    /// Converter mode and expansion sessions). `Refused` when debugger
    /// access is disallowed by integrity mode. `Unavailable` at a provisional cut.
    fn md_audio_view(&self) -> Result<MdAudioDebug, DebugError> {
        Err(DebugError::Unsupported)
    }

    /// Inspect the Atari 2600's TIA, audio channels and RIOT at the current
    /// cut, without advancing time, reading through the bus or clearing a
    /// flag.
    ///
    /// # Errors
    /// `Unsupported` outside an Atari 2600 session. `Refused` when debugger
    /// access is disallowed by integrity mode.
    fn a2600_view(&self) -> Result<A2600Debug, DebugError> {
        Err(DebugError::Unsupported)
    }

    /// Whether the probe supports PCE diagnostics and is collecting findings.
    fn pce_faults_tracking(&self) -> Option<bool> {
        None
    }

    /// # Errors
    /// Returns an error when the session does not provide PCE diagnostics.
    fn set_pce_faults(&mut self, _enabled: bool) -> Result<(), DebugError> {
        Err(DebugError::Unsupported)
    }

    /// # Errors
    /// Returns an error when the detectors are unavailable or disabled.
    fn pce_faults_view(&self) -> Result<PceFaultsView, DebugError> {
        Err(DebugError::Unsupported)
    }

    /// # Errors
    /// Returns an error when the detectors are unavailable or disabled.
    fn clear_pce_faults(&mut self) -> Result<(), DebugError> {
        Err(DebugError::Unsupported)
    }

    /// Whether this session provides PC Engine bus and IRQ timing.
    /// The armed state of the PC Engine event viewer, if the probe has one.
    fn pce_events_tracking(&self) -> Option<bool> {
        None
    }

    /// Start or stop the passive PC Engine event capture.
    ///
    /// # Errors
    /// The probe has no PC Engine event viewer.
    fn set_pce_events(&mut self, _: bool) -> Result<(), DebugError> {
        Err(DebugError::Unsupported)
    }

    /// Drop the retained PC Engine events and start a new history.
    ///
    /// # Errors
    /// The probe has no PC Engine event viewer.
    fn clear_pce_events(&mut self) -> Result<(), DebugError> {
        Err(DebugError::Unsupported)
    }

    /// The retained PC Engine events.
    ///
    /// # Errors
    /// The capture is off, or the probe has no PC Engine event viewer.
    fn pce_events_view(&self) -> Result<PceEventsView, DebugError> {
        Err(DebugError::Unsupported)
    }

    fn pce_timing_supported(&self) -> bool {
        false
    }

    /// PC Engine timing log and its recording state, when supported.
    fn pce_timing(&self) -> Option<PceTimingView> {
        None
    }

    /// # Errors
    /// Returns an error when the session does not provide PCE timing.
    fn set_pce_timing(&mut self, _enabled: bool) -> Result<(), DebugError> {
        Err(DebugError::Unsupported)
    }

    /// # Errors
    /// Returns an error when the session does not provide PCE timing.
    fn clear_pce_timing(&mut self) -> Result<(), DebugError> {
        Err(DebugError::Unsupported)
    }

    /// Whether passive `SoundBox` and KING views are available.
    fn pcfx_audio_cd_supported(&self) -> bool {
        false
    }

    /// Inspect the `SoundBox` at the current cut.
    ///
    /// # Errors
    /// Unsupported on other families. Refused in integrity mode.
    fn pcfx_audio_view(&self) -> Result<PcfxAudioView, DebugError> {
        Err(DebugError::Unsupported)
    }

    /// Inspect the KING CD interface and target at the current cut.
    ///
    /// # Errors
    /// Unsupported on other families. Refused in integrity mode.
    fn pcfx_cd_view(&self) -> Result<PcfxCdView, DebugError> {
        Err(DebugError::Unsupported)
    }

    /// Set which PSG voices are muted in PC-FX host playback.
    ///
    /// # Errors
    /// Unsupported on other families. Refused in integrity mode.
    fn set_pcfx_psg_mute(&mut self, _muted: [bool; 6]) -> Result<(), DebugError> {
        Err(DebugError::Unsupported)
    }

    /// Enable PC-FX audio/CD counters while a monitor panel is visible.
    /// Disabling the monitor also clears its PSG mutes.
    ///
    /// # Errors
    /// Unsupported on other families. Refused in integrity mode.
    fn set_pcfx_audio_cd_tracking(&mut self, _enabled: bool) -> Result<(), DebugError> {
        Err(DebugError::Unsupported)
    }

    /// PC Engine PSG hardware is available.
    fn pce_audio_supported(&self) -> bool {
        false
    }

    /// The session has a PC Engine CD interface.
    fn pce_cd_supported(&self) -> bool {
        false
    }

    /// Inspect live PSG and optional ADPCM state.
    ///
    /// # Errors
    /// Unsupported on other families.
    fn pce_audio_view(&self) -> Result<PceAudioView, DebugError> {
        Err(DebugError::Unsupported)
    }

    /// Inspect the installed PC Engine CD interface and optional Arcade Card.
    ///
    /// # Errors
    /// Unsupported without the CD interface.
    fn pce_cd_debug(&self) -> Result<PceCdView, DebugError> {
        Err(DebugError::Unsupported)
    }

    /// Set which PSG channels are muted in host playback.
    ///
    /// # Errors
    /// Unsupported on other families.
    fn set_pce_psg_mute(&mut self, _muted: [bool; 6]) -> Result<(), DebugError> {
        Err(DebugError::Unsupported)
    }

    /// Toggle bounded PC Engine CD phase and sector history.
    ///
    /// # Errors
    /// Unsupported without the CD interface.
    fn set_pce_cd_trace(&mut self, _enabled: bool) -> Result<(), DebugError> {
        Err(DebugError::Unsupported)
    }

    /// Whether this probe offers the GTIA inspector and debug render.
    fn gtia_supported(&self) -> bool {
        false
    }

    /// Read GTIA registers and collision latches.
    ///
    /// # Errors
    /// Returns `Unsupported` without a GTIA and `Refused` under integrity.
    fn gtia_view(&self) -> Result<GtiaView, DebugError> {
        Err(DebugError::Unsupported)
    }

    /// The debug render options, where the probe has a render.
    fn gtia_render(&self) -> Option<GtiaRenderOptions> {
        None
    }

    /// Turn the debug render on or off and choose its layers.
    ///
    /// # Errors
    /// Returns `Unsupported` without a GTIA and `Refused` under integrity.
    fn set_gtia_render(&mut self, _options: GtiaRenderOptions) -> Result<(), DebugError> {
        Err(DebugError::Unsupported)
    }

    /// The debug frame.
    ///
    /// # Errors
    /// Returns `Unavailable` while the render is off or no clock was seen.
    fn gtia_render_frame(&self) -> Result<GtiaRenderFrame, DebugError> {
        Err(DebugError::Unsupported)
    }

    /// Whether this probe offers the POKEY inspector.
    fn pokey_supported(&self) -> bool {
        false
    }

    /// Read POKEY registers, timers, ports and the presentation mix.
    ///
    /// # Errors
    /// Returns `Unsupported` without a POKEY and `Refused` under integrity.
    fn pokey_view(&self) -> Result<PokeyView, DebugError> {
        Err(DebugError::Unsupported)
    }

    /// Choose the channels heard in host playback.
    ///
    /// # Errors
    /// Returns `Unsupported` without a POKEY and `Refused` under integrity.
    fn set_pokey_mix(&mut self, _mix: PokeyMix) -> Result<(), DebugError> {
        Err(DebugError::Unsupported)
    }

    /// Whether this probe supports the Lynx audio monitor.
    fn lynx_audio_supported(&self) -> bool {
        false
    }

    /// Read the Lynx audio snapshot and optional scope.
    ///
    /// # Errors
    /// Refuses restricted sessions or unsupported families.
    fn lynx_audio_view(&self) -> Result<LynxAudioView, DebugError> {
        Err(DebugError::Unsupported)
    }

    /// Enable or disable Lynx audio capture and monitoring.
    ///
    /// # Errors
    /// Refuses restricted sessions or unsupported families.
    fn set_lynx_audio_panel(&mut self, _enabled: bool) -> Result<(), DebugError> {
        Err(DebugError::Unsupported)
    }

    /// Change which channels are heard in Lynx host playback.
    ///
    /// # Errors
    /// Refuses when monitoring is unavailable.
    fn set_lynx_audio_mix(&mut self, _mix: LynxAudioMix) -> Result<(), DebugError> {
        Err(DebugError::Unsupported)
    }

    /// Whether this probe offers the Game Boy APU viewer.
    fn gb_apu_supported(&self) -> bool {
        false
    }

    /// Read live channel latches and retained oscilloscope samples.
    ///
    /// # Errors
    /// Returns `Unsupported` without a Game Boy APU and `Refused` under integrity.
    fn gb_apu_view(&self) -> Result<GbApuView, DebugError> {
        Err(DebugError::Unsupported)
    }

    /// Set the mute/solo mix for host audio.
    ///
    /// # Errors
    /// Returns `Unsupported` without a Game Boy APU and `Refused` under integrity.
    fn set_gb_apu_mix(&mut self, _mix: GbApuMix) -> Result<(), DebugError> {
        Err(DebugError::Unsupported)
    }

    /// Enable or disable retained per-channel oscilloscope sampling.
    ///
    /// # Errors
    /// Returns `Unsupported` without a Game Boy APU and `Refused` under integrity.
    fn set_gb_apu_scope(&mut self, _enabled: bool) -> Result<(), DebugError> {
        Err(DebugError::Unsupported)
    }

    /// Length of a physical debugger memory view in bytes, when supported.
    fn memory_len(&self, _space: AddressSpace) -> Option<u64> {
        None
    }

    /// The physical views the editor, the freezes and the search accept, in the order the
    /// desktop lists them. The default returns every non-CPU space in [`Self::address_spaces`]
    /// that reports a non-zero [`Self::memory_len`]. Systems with read-only physical spaces
    /// (such as ROM) override this to list only writable spaces.
    fn editable_spaces(&self) -> Vec<AddressSpace> {
        self.address_spaces()
            .iter()
            .map(|&(id, _)| id)
            .filter(|&id| {
                !self.cpus().iter().any(|cpu| cpu.space == id)
                    && self.memory_len(id).is_some_and(|len| len != 0)
            })
            .collect()
    }

    /// Sample a writable physical range on native stand-alone MD. A
    /// successful start replaces the previous search and enables refinement.
    ///
    /// # Errors
    /// `Unsupported` on other probes, `Refused` in integrity mode,
    /// `Unavailable` for absent SRAM, or `InvalidTarget` for an invalid
    /// space, range, or exact value. Errors preserve the previous search.
    fn memory_search_start(
        &mut self,
        _request: MemorySearchRequest,
    ) -> Result<MemorySearchSummary, DebugError> {
        Err(DebugError::Unsupported)
    }

    /// Filter the retained candidates at the current cut. Relative conditions
    /// compare against the most recent successful sample. Every successful
    /// refinement takes a new sample and issues a new revision.
    ///
    /// # Errors
    /// `Unsupported` on other probes, `Refused` in integrity mode,
    /// `Unavailable` without an active search, or `InvalidTarget` for an
    /// unrepresentable comparison value. Errors preserve the previous sample.
    fn memory_search_refine(
        &mut self,
        _refinement: MemorySearchRefinement,
    ) -> Result<MemorySearchSummary, DebugError> {
        Err(DebugError::Unsupported)
    }

    /// Read up to `limit` rows from the latest sample in ascending physical
    /// address order. `offset` is a zero-based result index. An offset equal
    /// to the result count returns an empty page.
    ///
    /// # Errors
    /// `Unsupported` on other probes, `Refused` in integrity mode,
    /// `Unavailable` without an active search, or `InvalidTarget` for an
    /// out-of-range index or a limit outside `1..=MAX_MEMORY_SEARCH_PAGE`.
    fn memory_search_page(
        &self,
        _offset: usize,
        _limit: usize,
    ) -> Result<MemorySearchPage, DebugError> {
        Err(DebugError::Unsupported)
    }

    /// Release search results and their comparison baseline. Load, rewind,
    /// host reset admission, detach and integrity-on also clear the search.
    ///
    /// # Errors
    /// `Unsupported` on other probes or `Refused` in integrity mode.
    fn memory_search_clear(&mut self) -> Result<(), DebugError> {
        Err(DebugError::Unsupported)
    }

    /// Register a general freeze for the result at this physical address.
    /// The revision, cut and bytes must still agree with the latest sample.
    /// Uses the search format's width and the normal freeze admission rules.
    ///
    /// # Errors
    /// `Unsupported` on other probes, `Refused` in integrity mode,
    /// `Unavailable` for a missing or stale sample, `InvalidTarget` for
    /// an address absent from the sample, or `QueueFull` at the freeze limit.
    fn freeze_memory_search_result(
        &mut self,
        _revision: &MemorySearchRevision,
        _address: u64,
    ) -> Result<u64, DebugError> {
        Err(DebugError::Unsupported)
    }

    /// Resolve debugger address text at this cut in a logical CPU space.
    ///
    /// # Errors
    /// The space, expression or operands may be unsupported, invalid or unavailable.
    fn evaluate_address(&self, _space: AddressSpace, _text: &str) -> Result<u64, DebugError> {
        Err(DebugError::Unsupported)
    }

    /// Evaluate a debugger expression against an immutable cut.
    ///
    /// # Errors
    /// The expression or its operands may be unsupported, invalid or unavailable.
    fn evaluate_expression(&self, _master: SourceId, _text: &str) -> Result<i64, DebugError> {
        Err(DebugError::Unsupported)
    }

    /// Evaluate an `eval <expression>` console command in the selected CPU context.
    ///
    /// # Errors
    /// Unknown commands are invalid. Expression errors are forwarded.
    fn evaluate_console(&self, master: SourceId, command: &str) -> Result<i64, DebugError> {
        let (verb, text) = command
            .trim()
            .split_once(char::is_whitespace)
            .ok_or(DebugError::InvalidTarget)?;
        if verb != "eval" {
            return Err(DebugError::InvalidTarget);
        }
        self.evaluate_expression(master, text)
    }

    /// The distinct I/O address space of a CPU with port instructions.
    fn io_space(&self, _master: SourceId) -> Option<AddressSpace> {
        None
    }

    /// Highest port address accepted by the CPU's I/O rules.
    fn io_address_mask(&self, _master: SourceId) -> u64 {
        0xff
    }

    /// Interrupt-entry selectors offered by this CPU.
    fn interrupt_breaks(&self, _master: SourceId) -> &'static [(&'static str, RuleTrigger)] {
        &[]
    }

    /// Whether the probe accepts native access expressions and hit policies.
    fn supports_conditional_access(&self, _master: SourceId) -> bool {
        false
    }

    /// MD watchpoint editor support: the logical RAM range and lane mask.
    /// The same logical CPU space accepts memory-mapped port and Execute rules.
    fn ram_write_watch(&self, _master: SourceId) -> Option<(RangeInclusive<u64>, u8)> {
        None
    }

    fn cpus(&self) -> &[DebugCpu] {
        &[]
    }
    /// # Errors
    /// Unavailable until an instruction address is known.
    fn location(&self, _master: SourceId) -> Result<Location, DebugError> {
        Err(DebugError::Unsupported)
    }
    /// Decode consecutive rows from a side-effect-free snapshot. An
    /// encoding that is no instruction is a data row, so a listing goes on
    /// through data. It ends early only where the storage cannot be read.
    /// # Errors
    /// Returned when the source or its storage is unavailable.
    fn listing(
        &self,
        _master: SourceId,
        _pc: u32,
        _rows: usize,
    ) -> Result<Vec<ListingLine>, DebugError> {
        Err(DebugError::Unsupported)
    }
    /// Disassemble captured raw instruction bytes for `master` at `pc`, when this
    /// probe owns a decoder outside the built-in 68000/Z80/6507 decoders.
    fn disassemble(&self, _master: SourceId, _pc: u32, _bytes: &[u8]) -> Option<String> {
        None
    }

    /// Decode recorded bytes using any instruction-local trace metadata.
    fn disassemble_trace(&self, entry: &TraceEntry) -> Option<String> {
        self.disassemble(entry.source, entry.pc, entry.instruction_bytes())
    }
    /// The name at or below `pc` and the distance from it, for a row of a trace or a
    /// profile. `bank` is the cartridge ROM bank the row was fetched from, when the
    /// board reports one. Nothing where this system has no names.
    fn symbol_at(&self, _master: SourceId, _pc: u32, _bank: Option<u16>) -> Option<(String, u32)> {
        None
    }
    /// The name at or below byte `offset` of a storage space, for a row of the
    /// code/data logger. Nothing where this system has no names for it.
    fn space_symbol(&self, _space: AddressSpace, _offset: u64) -> Option<(String, u32)> {
        None
    }
    /// Look up the current source excerpt, optionally with its disassembly.
    /// None means this CPU has no source information to show.
    fn source_view(
        &self,
        _master: SourceId,
        _pc: Option<u32>,
        _interleaved: bool,
    ) -> Option<SourceView> {
        None
    }
    /// A rule or a step is armed, so the next run takes the armed entry
    /// (ADR-0013, cost when armed). The `DBG` chip shows this answer.
    fn armed(&self) -> bool {
        false
    }
    /// Whether [`Self::break_at_label`] takes a name of this CPU, for a probe
    /// whose breakpoint field also takes bare addresses.
    fn supports_labels(&self, _master: SourceId) -> bool {
        false
    }
    /// # Errors
    /// Unknown or ambiguous label, or a refused rule.
    fn break_at_label(&mut self, _name: &str) -> Result<RuleId, DebugError> {
        Err(DebugError::Unsupported)
    }
    fn rule_status(&self, _id: RuleId) -> Option<RuleStatus> {
        None
    }
    /// Most recent 128 retained rule actions and diagnostics.
    fn rule_hits(&self) -> Vec<RuleHit> {
        Vec::new()
    }
    fn rules(&self) -> Vec<(RuleId, Rule)> {
        Vec::new()
    }

    fn sources(&self) -> &[(SourceId, &'static str)] {
        &[]
    }
    /// Memory views offered to the workspace. A board can declare CPU-local
    /// physical storage (such as SRAM) alongside shared storage and logical
    /// views. Give each distinct physical storage its own ID for byte
    /// offsets in searches, edits, freezes, code/data logs and last-writer
    /// queries. A CPU source identifies the actor independently of storage.
    fn address_spaces(&self) -> &[(AddressSpace, &'static str)] {
        &[]
    }

    fn field(&self) -> Option<Field<'_>> {
        None
    }

    fn field_info(&self) -> Option<crate::FieldInfo> {
        self.field().map(|field| field.info)
    }

    /// Whether this probe provides the passive PC-FX video pages.
    fn pcfx_video_supported(&self) -> bool {
        false
    }

    /// Capture the requested PC-FX video page at the current cut.
    ///
    /// # Errors
    /// Returns an admission error if the view is unavailable.
    fn pcfx_video_view(&self, _: PcfxVideoRequest) -> Result<PcfxVideoView, DebugError> {
        Err(DebugError::Unsupported)
    }

    /// Whether a PC-FXGA graphics accelerator can be inspected.
    fn pcfx_aurora_supported(&self) -> bool {
        false
    }

    /// Capture one PC-FXGA graphics accelerator page at the current cut.
    ///
    /// # Errors
    /// Returns an admission error if the requested page is unavailable.
    fn pcfx_aurora_view(&self, _: PcfxAuroraRequest) -> Result<PcfxAuroraView, DebugError> {
        Err(DebugError::Unsupported)
    }

    /// The armed state, if the PC-FX event collector is available.
    fn pcfx_events_tracking(&self) -> Option<bool> {
        None
    }

    /// Start or stop the passive event collector.
    ///
    /// # Errors
    /// Returns an admission error if capture is unavailable.
    fn set_pcfx_events(&mut self, _: bool) -> Result<(), DebugError> {
        Err(DebugError::Unsupported)
    }

    /// Drop the retained events and start a fresh history.
    ///
    /// # Errors
    /// Returns an admission error if capture is unavailable.
    fn clear_pcfx_events(&mut self) -> Result<(), DebugError> {
        Err(DebugError::Unsupported)
    }

    /// Read the retained fields at the current cut.
    ///
    /// # Errors
    /// Returns an admission error if capture is unavailable.
    fn pcfx_events_view(&self) -> Result<PcfxEventsView, DebugError> {
        Err(DebugError::Unsupported)
    }

    /// # Errors
    /// Returns an error if the rule is unsupported or refused.
    fn set_rule(&mut self, rule: Rule) -> Result<RuleId, DebugError>;
    /// Replace a rule atomically and return its fresh ID and hit history.
    /// # Errors
    /// Invalid or refused replacements leave the old rule armed.
    fn replace_rule(&mut self, _id: RuleId, _rule: Rule) -> Result<RuleId, DebugError> {
        Err(DebugError::Unsupported)
    }
    /// # Errors
    /// Returns an error for an unknown rule or refused operation.
    fn clear_rule(&mut self, id: RuleId) -> Result<(), DebugError>;
    /// Arms one step and returns its rule id. The runs that follow report
    /// its completion as a `DebugStop` with that id. While `run_frame`
    /// returns `FrameDone`, or a stop with `step_pending` set, the step
    /// is still armed. `clear_rule` cancels it. MD `Over`, `Out` and `RunTo` resume
    /// on Continue after a breakpoint or watchpoint. Pause, replacement,
    /// load or rewind cancel them. They expire after 60 field ends.
    ///
    /// # Errors
    /// Returns an error for an unsupported or refused step.
    fn step(&mut self, unit: StepUnit) -> Result<RuleId, DebugError>;
    /// # Errors
    /// Returns an error if pause is refused.
    fn pause(&mut self) -> Result<Time, DebugError>;
    /// Copies `out.len()` bytes from `address` with no side effect. In a
    /// physical view, `address` is a zero-based byte offset into storage.
    /// A refused peek leaves `out` untouched.
    ///
    /// # Errors
    /// Returns an error for unavailable or destructive-only views.
    fn peek(&self, space: AddressSpace, address: u64, out: &mut [u8]) -> Result<(), DebugError>;
    /// # Errors
    /// Returns an error if the master or view is unavailable.
    fn registers(&self, master: SourceId) -> Result<Vec<Register>, DebugError>;
    /// Whether this probe supports last-writer tracking and whether it is enabled.
    fn last_writer_tracking(&self) -> Option<bool> {
        None
    }
    /// # Errors
    /// Returns an error if tracking is unsupported or admission is refused.
    fn set_last_writer_tracking(&mut self, _enabled: bool) -> Result<(), DebugError> {
        Err(DebugError::Unsupported)
    }
    /// Address of the active PC Engine guest print rule.
    fn pce_print_address(&self) -> Option<PceCodeAddress> {
        None
    }
    /// Observe writes at this logical or physical address as console bytes.
    ///
    /// # Errors
    /// The target is invalid or the probe does not support this feature.
    fn set_pce_print_address(
        &mut self,
        _address: Option<PceCodeAddress>,
    ) -> Result<(), DebugError> {
        Err(DebugError::Unsupported)
    }
    /// An owned view of the retained `KDebug` console, if supported.
    fn kdebug_console(&self) -> Option<ConsoleView> {
        None
    }
    /// # Errors
    /// Returns an error if the `KDebug` console is unsupported or admission is refused.
    fn set_kdebug_console(&mut self, _enabled: bool) -> Result<(), DebugError> {
        Err(DebugError::Unsupported)
    }
    /// # Errors
    /// Returns an error if the `KDebug` console is unavailable or admission is refused.
    fn clear_kdebug_console(&mut self) -> Result<(), DebugError> {
        Err(DebugError::Unsupported)
    }
    /// Active Game Boy homebrew debug console configuration, if supported.
    fn gb_console_config(&self) -> Option<GbConsoleConfig> {
        None
    }
    /// Configure opt-in Game Boy homebrew debug hooks (`ld b,b` breakpoints and
    /// `ld d,d` debug messages). Disabling both clears retained console history
    /// and restores zero-cost execution.
    ///
    /// # Errors
    /// Returns `Unsupported` on other probes or `Refused` when detached or under
    /// an integrity claim.
    fn set_gb_console(&mut self, _config: GbConsoleConfig) -> Result<(), DebugError> {
        Err(DebugError::Unsupported)
    }
    /// Resolve a byte in a debugger memory view to its last-writer query key.
    fn last_writer_storage(
        &self,
        _space: AddressSpace,
        _address: u64,
    ) -> Option<(AddressSpace, u64)> {
        None
    }
    /// # Errors
    /// Returns an error if the query or view is unavailable.
    fn last_writer(&self, storage: AddressSpace, offset: u64) -> Result<LastWriter, DebugError>;
    /// Whether this probe supports DMA/FIFO telemetry and whether it is enabled.
    fn dma_fifo_tracking(&self) -> Option<bool> {
        None
    }
    /// Enable or disable opt-in VDP DMA/FIFO telemetry (M4-1). Disabling
    /// clears retained records and restores zero-cost execution.
    /// # Errors
    /// Returns `Unsupported` when unsupported (such as PBC), `Refused` in integrity mode.
    fn set_dma_fifo_tracking(&mut self, _enabled: bool) -> Result<(), DebugError> {
        Err(DebugError::Unsupported)
    }
    /// Owned snapshot of the DMA/FIFO telemetry view.
    /// # Errors
    /// Returns `Unsupported` when unsupported or `Refused` in integrity mode,
    /// `Unavailable` when telemetry is disabled.
    fn dma_fifo_view(&self) -> Result<DmaFifoView, DebugError> {
        Err(DebugError::Unsupported)
    }
    /// Clear retained DMA/FIFO records, bumping the discontinuity epoch
    /// without disabling telemetry.
    /// # Errors
    /// Returns `Unsupported` when unsupported, `Refused` in integrity mode,
    /// or `Unavailable` when telemetry is disabled.
    fn clear_dma_fifo_history(&mut self) -> Result<(), DebugError> {
        Err(DebugError::Unsupported)
    }
    /// Whether this probe supports bus-contention/IRQ telemetry (M4-2) and
    /// whether it is enabled.
    fn bus_irq_telemetry(&self) -> Option<bool> {
        None
    }
    /// Enable or disable opt-in bus-contention/IRQ telemetry (M4-2).
    /// Disabling clears retained records and restores zero-cost execution.
    /// # Errors
    /// Returns `Unsupported` when unsupported (such as PBC), `Refused` in integrity mode.
    fn set_bus_irq_telemetry(&mut self, _enabled: bool) -> Result<(), DebugError> {
        Err(DebugError::Unsupported)
    }
    /// Owned snapshot of the bus-contention/IRQ telemetry view.
    /// # Errors
    /// Returns `Unsupported` when unsupported or `Refused` in integrity mode,
    /// `Unavailable` when telemetry is disabled.
    fn bus_irq_view(&self) -> Result<BusIrqView, DebugError> {
        Err(DebugError::Unsupported)
    }
    /// Clear retained bus/IRQ records and totals, bumping the discontinuity
    /// epoch without disabling telemetry.
    /// # Errors
    /// Returns `Unsupported` when unsupported, `Refused` in integrity mode,
    /// or `Unavailable` when telemetry is disabled.
    fn clear_bus_irq_history(&mut self) -> Result<(), DebugError> {
        Err(DebugError::Unsupported)
    }
    /// Whether this probe supports stand-alone MD sprite/raster capture and
    /// whether capture is enabled.
    fn vdp_raster_tracking(&self) -> Option<bool> {
        None
    }
    /// Enable or disable opt-in raster capture. Disabling releases history.
    /// # Errors
    /// Returns `Unsupported` for other compositions or PBC, or `Refused`
    /// if integrity mode denies access.
    fn set_vdp_raster_tracking(&mut self, _enabled: bool) -> Result<(), DebugError> {
        Err(DebugError::Unsupported)
    }
    /// Read the retained raster history, including any stopped partial field.
    /// # Errors
    /// Returns `Unsupported` for other compositions or PBC, `Refused` in
    /// integrity mode, or `Unavailable` when capture is disabled.
    fn vdp_raster_view(&self) -> Result<VdpRasterView, DebugError> {
        Err(DebugError::Unsupported)
    }
    /// Clear raster history and start a new capture epoch.
    /// # Errors
    /// Returns `Unsupported` for other compositions or PBC, `Refused` in
    /// integrity mode, or `Unavailable` when capture is disabled.
    fn clear_vdp_raster_history(&mut self) -> Result<(), DebugError> {
        Err(DebugError::Unsupported)
    }
    /// Whether this probe supports the Neo Geo family bus and interrupt telemetry
    /// (T-NEO-DBG2) and whether it is enabled.
    fn neo_bus_tracking(&self) -> Option<bool> {
        None
    }
    /// Enable or disable the opt-in Neo family bus and interrupt telemetry.
    /// Disabling releases the history. While it is on, runs take the observed path.
    /// # Errors
    /// Returns `Unsupported` on other probes or `Refused` in integrity mode.
    fn set_neo_bus(&mut self, _enabled: bool) -> Result<(), DebugError> {
        Err(DebugError::Unsupported)
    }
    /// Owned snapshot of the Neo family bus and interrupt telemetry.
    /// # Errors
    /// Returns `Unsupported` on other probes, `Refused` in integrity mode or
    /// `Unavailable` when the telemetry is disabled.
    fn neo_bus_view(&self) -> Result<NeoBusView, DebugError> {
        Err(DebugError::Unsupported)
    }
    /// Clear the records and totals and start a new epoch without disabling.
    /// # Errors
    /// Returns `Unsupported` on other probes, `Refused` in integrity mode or
    /// `Unavailable` when the telemetry is disabled.
    fn clear_neo_bus(&mut self) -> Result<(), DebugError> {
        Err(DebugError::Unsupported)
    }
    /// Whether this probe supports the Neo Geo family guest-fault detectors
    /// (T-NEO-DBG7) and whether they are on.
    fn neo_faults_tracking(&self) -> Option<bool> {
        None
    }
    /// Turn the opt-in Neo family guest-fault detectors on or off. While they are on,
    /// runs take the observed path. Turning them off forgets what they found.
    /// # Errors
    /// Returns `Unsupported` on other probes or `Refused` in integrity mode.
    fn set_neo_faults(&mut self, _enabled: bool) -> Result<(), DebugError> {
        Err(DebugError::Unsupported)
    }
    /// What the detectors found so far.
    /// # Errors
    /// Returns `Unsupported` on other probes, `Refused` in integrity mode or
    /// `Unavailable` when the detectors are off.
    fn neo_faults_view(&self) -> Result<NeoFaultsView, DebugError> {
        Err(DebugError::Unsupported)
    }
    /// Forget the findings, so that each detector can report again.
    /// # Errors
    /// Returns `Unsupported` on other probes, `Refused` in integrity mode or
    /// `Unavailable` when the detectors are off.
    fn clear_neo_faults(&mut self) -> Result<(), DebugError> {
        Err(DebugError::Unsupported)
    }
    /// Whether this probe supports the Neo Geo family line × dot event viewer
    /// (T-NEO-DBG4) and whether it is enabled.
    fn neo_events_tracking(&self) -> Option<bool> {
        None
    }
    /// Enable or disable the opt-in Neo family event capture. Disabling releases the
    /// history. While it is on, runs take the observed path.
    /// # Errors
    /// Returns `Unsupported` on other probes or `Refused` in integrity mode.
    fn set_neo_events(&mut self, _enabled: bool) -> Result<(), DebugError> {
        Err(DebugError::Unsupported)
    }
    /// Owned snapshot of the Neo family event capture.
    /// # Errors
    /// Returns `Unsupported` on other probes, `Refused` in integrity mode or
    /// `Unavailable` when the capture is disabled.
    fn neo_events_view(&self) -> Result<NeoEventsView, DebugError> {
        Err(DebugError::Unsupported)
    }
    /// Clear the events and start a new epoch without disabling.
    /// # Errors
    /// Returns `Unsupported` on other probes, `Refused` in integrity mode or
    /// `Unavailable` when the capture is disabled.
    fn clear_neo_events(&mut self) -> Result<(), DebugError> {
        Err(DebugError::Unsupported)
    }
    /// Whether the Jaguar device pages are offered, and whether CD is fitted.
    fn jag_devices(&self) -> Option<bool> {
        None
    }

    /// Subscribe to committed audio or CD events for the open page.
    ///
    /// # Errors
    /// Unsupported when the corresponding device page is unavailable.
    fn set_jag_device_capture(
        &mut self,
        _page: Option<JagDeviceCapture>,
    ) -> Result<(), DebugError> {
        Err(DebugError::Unsupported)
    }

    fn jag_audio_view(&self) -> Option<JagAudioView> {
        None
    }

    fn jag_cd_view(&self) -> Option<JagCdView> {
        None
    }

    fn jag_save_view(&self, _device: JagSaveDevice) -> Option<JagSaveView> {
        None
    }

    fn jag_ports_view(&self) -> Option<JagPortsView> {
        None
    }

    /// Whether Jaguar guest-fault diagnostics are enabled, if supported.
    fn jag_faults_tracking(&self) -> Option<bool> {
        None
    }

    /// # Errors
    /// Returns `Unsupported` for other systems or `Refused` during an integrity claim.
    fn set_jag_faults(&mut self, _enabled: bool) -> Result<(), DebugError> {
        Err(DebugError::Unsupported)
    }

    /// # Errors
    /// Returns `Unavailable` while diagnostics are disabled.
    fn jag_faults_view(&self) -> Result<GuestFaultsView, DebugError> {
        Err(DebugError::Unavailable)
    }

    /// # Errors
    /// Returns `Unavailable` while diagnostics are disabled.
    fn clear_jag_faults(&mut self) -> Result<(), DebugError> {
        Err(DebugError::Unavailable)
    }

    /// `None` when the probe has no Jaguar video viewers; otherwise whether
    /// passes are being recorded.
    fn jag_video_tracking(&self) -> Option<bool> {
        None
    }
    /// Start or stop recording OP passes and Tom interrupts. Stopping drops
    /// the record. Never changes emulation.
    ///
    /// # Errors
    /// Returns `Unsupported` on other probes.
    fn set_jag_video(&mut self, _enabled: bool) -> Result<(), DebugError> {
        Err(DebugError::Unsupported)
    }
    /// Drop the record without stopping.
    ///
    /// # Errors
    /// Returns `Unsupported` on other probes or `Unavailable` when stopped.
    fn clear_jag_video(&mut self) -> Result<(), DebugError> {
        Err(DebugError::Unsupported)
    }
    /// Owned snapshot of the video hardware and the record. Every read is a
    /// peek, taken only while a viewer is open.
    ///
    /// # Errors
    /// Returns `Unsupported` on other probes.
    fn jag_video_view(&self, _request: JagVideoRequest) -> Result<JagVideoView, DebugError> {
        Err(DebugError::Unsupported)
    }
    /// Whether this probe has an LSPC the viewer can read. This does not copy VRAM.
    fn lspc_supported(&self) -> bool {
        false
    }
    /// Owned LSPC snapshot. `None` when the probe has no LSPC or debugger
    /// access is refused. The copy is taken only while the viewer is open.
    fn lspc(&self) -> Option<LspcView> {
        None
    }
    /// One sprite tile, `[row][column]` of 4-bit pens, through the board's fetch
    /// adapter. `None` when the tile is outside the store or the probe has no LSPC.
    fn lspc_sprite_tile(&self, _tile: u32) -> Option<[[u8; 16]; 16]> {
        None
    }
    /// One fix tile, `[row][column]` of 4-bit pens, through the board's fetch
    /// adapter. `bank` is the cell's bank; a board without banking ignores it.
    fn lspc_fix_tile(&self, _tile: u16, _bank: u8) -> Option<[[u8; 8]; 8]> {
        None
    }
    /// Whether this probe has a YM2610 audio panel, sound-command player and
    /// VGM capture (T-NEO-DBG5).
    fn ym2610_supported(&self) -> bool {
        false
    }
    /// Read-only snapshot of the YM2610, mix selection, sound-command player
    /// and VGM capture status.
    ///
    /// # Errors
    /// Returns `Unsupported` on other probes or `Refused` in integrity mode.
    fn ym2610_view(&self) -> Result<Ym2610Debug, DebugError> {
        Err(DebugError::Unsupported)
    }
    /// Set host-only presentation mute/solo for the YM2610. Never alters
    /// canonical PCM, chip state or savestate.
    ///
    /// # Errors
    /// Returns `Unsupported` on other probes or `Refused` in integrity mode.
    fn set_ym2610_mix(&mut self, _mix: Ym2610MixControl) -> Result<(), DebugError> {
        Err(DebugError::Unsupported)
    }
    /// Send a sound command byte directly to the Z80 command latch through the
    /// session gate (T-NEO-DBG5). Refused under any integrity claim.
    ///
    /// # Errors
    /// Returns `Unsupported` on other probes, `Refused` in integrity mode or
    /// `Unavailable` when the machine is not at a canonical cut.
    fn ym2610_send_sound_command(&mut self, _command: u8) -> Result<(), DebugError> {
        Err(DebugError::Unsupported)
    }
    /// Park or release the 68000 so Z80 sound commands can be auditioned
    /// without running the 68000, through the session gate (T-NEO-DBG5).
    ///
    /// # Errors
    /// Returns `Unsupported` on other probes, `Refused` in integrity mode or
    /// `Unavailable` when the machine is not at a canonical cut.
    fn ym2610_set_hold_68000(&mut self, _held: bool) -> Result<(), DebugError> {
        Err(DebugError::Unsupported)
    }
    /// Reset the Z80 and YM2610 without resetting the 68000, through the
    /// session gate (T-NEO-DBG5).
    ///
    /// # Errors
    /// Returns `Unsupported` on other probes, `Refused` in integrity mode or
    /// `Unavailable` when the machine is not at a canonical cut.
    fn ym2610_reset_sound(&mut self) -> Result<(), DebugError> {
        Err(DebugError::Unsupported)
    }
    /// Start or stop opt-in YM2610 VGM register capture (T-NEO-DBG5). Starting
    /// clears any previous capture; stopping retains it for export.
    ///
    /// # Errors
    /// Returns `Unsupported` on other probes or `Refused` in integrity mode.
    fn set_ym2610_vgm_capture(&mut self, _recording: bool) -> Result<(), DebugError> {
        Err(DebugError::Unsupported)
    }
    /// Discard the captured YM2610 VGM write log.
    ///
    /// # Errors
    /// Returns `Unsupported` on other probes or `Refused` in integrity mode.
    fn clear_ym2610_vgm_capture(&mut self) -> Result<(), DebugError> {
        Err(DebugError::Unsupported)
    }
    /// Take an owned snapshot of the captured YM2610 writes and ADPCM data
    /// blocks for VGM/VGZ encoding.
    ///
    /// # Errors
    /// Returns `Unsupported` on other probes, `Refused` in integrity mode or
    /// `Unavailable` when no capture has been started.
    fn ym2610_vgm_capture_take(&self) -> Result<Ym2610VgmCapture, DebugError> {
        Err(DebugError::Unsupported)
    }
    /// Whether this probe has a Neo Geo cartridge system panel (T-NEO-DBG6).
    fn neogeo_system_supported(&self) -> bool {
        false
    }
    /// Read-only snapshot for the Neo Geo cartridge system panel (DIPs, backup
    /// RAM, RTC, memory card, banks, generic protection state and Debug DIPs).
    ///
    /// # Errors
    /// Returns `Unsupported` on other probes or `Refused` in integrity mode.
    fn neogeo_system_view(&self) -> Result<NeoSystemDebug, DebugError> {
        Err(DebugError::Unsupported)
    }
    /// Update only the live-class hard DIP bits (bits 6 and 7: free play and
    /// freeze) via a timestamped host input (S-NG-MVS quirk 2, U-2450).
    ///
    /// # Errors
    /// Returns `Unsupported` on non-MVS probes, `Refused` in integrity mode or
    /// `InvalidTarget` when the request tries to alter boot-class bits.
    fn neogeo_set_live_dips(&mut self, _dips: u8) -> Result<(), DebugError> {
        Err(DebugError::Unsupported)
    }
    /// Write the two "Debug DIP" bytes in 68000 work RAM at cartridge header
    /// pointer `$00010E` through the session gate (S-NG-SYS, U-2412).
    ///
    /// # Errors
    /// Returns `Unsupported` on other probes, `Refused` in integrity mode or
    /// `Unavailable` when the machine is not at a canonical cut or lacks a
    /// valid work-RAM pointer.
    fn neogeo_write_debug_dips(&mut self, _values: [u8; 2]) -> Result<(), DebugError> {
        Err(DebugError::Unsupported)
    }
    /// Whether this probe supports the Atari 2600 event viewer and whether
    /// capture is enabled.
    fn a2600_events_tracking(&self) -> Option<bool> {
        None
    }
    /// Enable or disable the opt-in event and cycle-budget capture. Disabling
    /// releases the history. While it is on, runs take the observed path.
    /// # Errors
    /// Returns `Unsupported` on other probes or `Refused` in integrity mode.
    fn set_a2600_events(&mut self, _enabled: bool) -> Result<(), DebugError> {
        Err(DebugError::Unsupported)
    }
    /// Read the retained fields, including any stopped partial field.
    /// # Errors
    /// Returns `Unsupported` on other probes, `Refused` in integrity mode or
    /// `Unavailable` when capture is disabled.
    fn a2600_events_view(&self) -> Result<A2600EventsView, DebugError> {
        Err(DebugError::Unsupported)
    }
    /// Clear the history and start a new capture epoch.
    /// # Errors
    /// Returns `Unsupported` on other probes, `Refused` in integrity mode or
    /// `Unavailable` when capture is disabled.
    fn clear_a2600_events(&mut self) -> Result<(), DebugError> {
        Err(DebugError::Unsupported)
    }
    /// Whether this probe supports the SNES event viewer and whether it is enabled.
    fn snes_events_tracking(&self) -> Option<bool> {
        None
    }
    /// Enable or disable passive SNES event capture.
    ///
    /// # Errors
    /// Returns `Unsupported` on other probes or `Refused` when debugging is unavailable.
    fn set_snes_events(&mut self, _enabled: bool) -> Result<(), DebugError> {
        Err(DebugError::Unsupported)
    }
    /// Owned SNES event history at the current cut.
    ///
    /// # Errors
    /// Returns `Unsupported` on other probes, `Refused` when debugging is unavailable,
    /// or `Unavailable` while capture is disabled.
    fn snes_events_view(&self) -> Result<SnesEventsView, DebugError> {
        Err(DebugError::Unsupported)
    }
    /// Clear SNES capture history.
    ///
    /// # Errors
    /// Returns `Unsupported` on other probes, `Refused` when debugging is unavailable,
    /// or `Unavailable` while capture is disabled.
    fn clear_snes_events(&mut self) -> Result<(), DebugError> {
        Err(DebugError::Unsupported)
    }

    /// Whether Atari 5200 guest detectors are supported and enabled.
    fn a5200_faults_tracking(&self) -> Option<bool> {
        None
    }

    /// # Errors
    /// Unsupported on other families or refused by the current session.
    fn set_a5200_faults(&mut self, _enabled: bool) -> Result<(), DebugError> {
        Err(DebugError::Unsupported)
    }

    /// # Errors
    /// Unavailable while the detectors are off, or unsupported.
    fn a5200_faults_view(&self) -> Result<GuestFaultsView, DebugError> {
        Err(DebugError::Unsupported)
    }

    /// # Errors
    /// Returns the same errors as [`Self::a5200_faults_view`].
    fn clear_a5200_faults(&mut self) -> Result<(), DebugError> {
        Err(DebugError::Unsupported)
    }

    /// Whether this probe supports the Game Boy / Game Boy Color 456 × 154
    /// event viewer and per-line PPU mode timeline (`#828`), and whether
    /// capture is enabled.
    fn gb_events_tracking(&self) -> Option<bool> {
        None
    }
    /// Enable or disable the opt-in Game Boy event and Mode-3 timeline capture.
    /// Disabling releases retained history and restores zero-overhead execution.
    /// # Errors
    /// Returns `Unsupported` on other probes or `Refused` when detached or in integrity mode.
    fn set_gb_events(&mut self, _enabled: bool) -> Result<(), DebugError> {
        Err(DebugError::Unsupported)
    }
    /// Owned snapshot of the retained Game Boy event frames and per-line PPU mode timelines.
    /// # Errors
    /// Returns `Unsupported` on other probes, `Refused` when detached or in integrity mode,
    /// or `Unavailable` when capture is disabled.
    fn gb_events_view(&self) -> Result<GbEventsView, DebugError> {
        Err(DebugError::Unsupported)
    }
    /// Clear captured Game Boy event frames and bump the capture epoch without disabling.
    /// # Errors
    /// Returns `Unsupported` on other probes, `Refused` when detached or in integrity mode,
    /// or `Unavailable` when capture is disabled.
    fn clear_gb_events(&mut self) -> Result<(), DebugError> {
        Err(DebugError::Unsupported)
    }
    /// Whether this probe supports the Atari 2600 guest-fault detectors and whether
    /// they are on.
    fn a2600_faults_tracking(&self) -> Option<bool> {
        None
    }
    /// Turn the opt-in guest-fault detectors on or off. While they are on, runs take
    /// the observed path, and findings reach the host as guest diagnostics. Turning
    /// them off forgets what they found.
    /// # Errors
    /// Returns `Unsupported` on other probes or `Refused` in integrity mode.
    fn set_a2600_faults(&mut self, _enabled: bool) -> Result<(), DebugError> {
        Err(DebugError::Unsupported)
    }
    /// What the detectors found so far.
    /// # Errors
    /// Returns `Unsupported` on other probes, `Refused` in integrity mode or
    /// `Unavailable` when the detectors are off.
    fn a2600_faults_view(&self) -> Result<A2600FaultsView, DebugError> {
        Err(DebugError::Unsupported)
    }
    /// Forget the findings, so that each detector can report again.
    /// # Errors
    /// Returns `Unsupported` on other probes, `Refused` in integrity mode or
    /// `Unavailable` when the detectors are off.
    fn clear_a2600_faults(&mut self) -> Result<(), DebugError> {
        Err(DebugError::Unsupported)
    }
    /// Whether this probe supports Game Boy diagnostics and whether they are enabled.
    fn gb_faults_tracking(&self) -> Option<bool> {
        None
    }

    /// Start or stop passive Game Boy diagnostics.
    ///
    /// # Errors
    /// Returns `Unsupported` on other probes or `Refused` when debugging is unavailable.
    fn set_gb_faults(&mut self, _enabled: bool) -> Result<(), DebugError> {
        Err(DebugError::Unsupported)
    }

    /// Read the retained Game Boy fault history.
    ///
    /// # Errors
    /// Returns `Unsupported` on other probes, `Refused` when debugging is unavailable
    /// or `Unavailable` when the detectors are off.
    fn gb_faults_view(&self) -> Result<GbFaultsView, DebugError> {
        Err(DebugError::Unsupported)
    }

    /// Clear the findings so each Game Boy detector can report again.
    ///
    /// # Errors
    /// Returns the same admission errors as [`Self::gb_faults_view`].
    fn clear_gb_faults(&mut self) -> Result<(), DebugError> {
        Err(DebugError::Unsupported)
    }

    /// Whether this probe supports Lynx guest faults, and whether collection is active.
    fn lynx_faults_tracking(&self) -> Option<bool> {
        None
    }

    /// Start or stop passive Lynx diagnostics.
    ///
    /// # Errors
    /// Returns `Unsupported` on other probes or `Refused` when debugging is unavailable.
    fn set_lynx_faults(&mut self, _enabled: bool) -> Result<(), DebugError> {
        Err(DebugError::Unsupported)
    }

    /// View retained findings from the active Lynx collector.
    ///
    /// # Errors
    /// Returns `Unsupported` on other probes, `Refused` under a claim,
    /// or `Unavailable` with the detectors off.
    fn lynx_faults_view(&self) -> Result<GuestFaultsView, DebugError> {
        Err(DebugError::Unsupported)
    }

    /// Allow each Lynx detector to report again while retaining write history.
    ///
    /// # Errors
    /// Returns the same admission errors as [`Self::lynx_faults_view`].
    fn clear_lynx_faults(&mut self) -> Result<(), DebugError> {
        Err(DebugError::Unsupported)
    }

    /// Whether the PC-FX timing collector is supported and active.
    fn pcfx_timing_tracking(&self) -> Option<bool> {
        None
    }

    /// # Errors
    /// Returns `Unsupported` on other probes or `Refused` when debugging is unavailable.
    fn set_pcfx_timing(&mut self, _enabled: bool) -> Result<(), DebugError> {
        Err(DebugError::Unsupported)
    }

    /// # Errors
    /// Returns `Unsupported` on other probes, `Refused` when debugging is unavailable,
    /// or `Unavailable` with timing collection disabled.
    fn pcfx_timing_view(&self) -> Result<crate::pcfx_timing::PcfxTimingView, DebugError> {
        Err(DebugError::Unsupported)
    }

    /// # Errors
    /// Returns the same errors as [`Self::pcfx_timing_view`].
    fn clear_pcfx_timing(&mut self) -> Result<(), DebugError> {
        Err(DebugError::Unsupported)
    }

    /// Whether the V810 guest fault detector is supported and active.
    fn pcfx_faults_tracking(&self) -> Option<bool> {
        None
    }

    /// # Errors
    /// Returns `Unsupported` on other probes or `Refused` when debugging is unavailable.
    fn set_pcfx_faults(&mut self, _enabled: bool) -> Result<(), DebugError> {
        Err(DebugError::Unsupported)
    }

    /// # Errors
    /// Returns `Unsupported` on other probes, `Refused` when debugging is unavailable,
    /// or `Unavailable` with detection disabled.
    fn pcfx_faults_view(&self) -> Result<GuestFaultsView, DebugError> {
        Err(DebugError::Unsupported)
    }

    /// # Errors
    /// Returns the same errors as [`Self::pcfx_faults_view`].
    fn clear_pcfx_faults(&mut self) -> Result<(), DebugError> {
        Err(DebugError::Unsupported)
    }

    /// Whether this probe supports the Jaguar arbitration timeline.
    fn jag_bus_timeline_supported(&self) -> bool {
        false
    }

    /// Subscribe to committed bus events while the timeline is visible.
    ///
    /// # Errors
    ///
    /// Returns an error when this probe cannot change the subscription.
    fn set_jag_bus_timeline(&mut self, _enabled: bool) -> Result<(), DebugError> {
        Err(DebugError::Unsupported)
    }

    /// Read the latest completed field and optionally look up a physical DRAM byte.
    ///
    /// # Errors
    ///
    /// Returns an error when this probe cannot supply the timeline.
    fn jag_bus_timeline(&self, _address: Option<u32>) -> Result<JagBusView, DebugError> {
        Err(DebugError::Unsupported)
    }

    /// Whether the Jaguar bus load capture is running, when supported.
    fn jag_load_enabled(&self) -> Option<bool> {
        None
    }

    /// # Errors
    /// The session does not support Jaguar bus load capture.
    fn set_jag_load(&mut self, _enabled: bool) -> Result<(), DebugError> {
        Err(DebugError::Unsupported)
    }

    /// # Errors
    /// Capture is disabled or has yet to cover a complete field.
    fn jag_load_view(&self) -> Result<JagLoadView, DebugError> {
        Err(DebugError::Unsupported)
    }

    /// Whether this probe supports the generic per-CPU profiler and whether it is enabled.
    fn profiler_enabled(&self) -> Option<bool> {
        None
    }
    /// Enable or disable the generic per-CPU profiler. Disabling releases the capture.
    /// # Errors
    /// Returns `Unsupported` on other probes, or `Refused` if integrity mode denies access.
    fn set_profiler(&mut self, _enabled: bool) -> Result<(), DebugError> {
        Err(DebugError::Unsupported)
    }
    /// Read the retained generic profiling totals and bounded tables.
    /// # Errors
    /// Returns `Unsupported` on other probes, `Refused` in integrity mode, or
    /// `Unavailable` when profiling is disabled.
    fn profiler_view(&self) -> Result<ProfilerView, DebugError> {
        Err(DebugError::Unsupported)
    }
    /// Additional GBA bus costs, keyed by function entry.
    fn gba_wait_costs(&self) -> Vec<(u32, GbaWaitCost)> {
        Vec::new()
    }
    /// Clear generic profiler totals and start a new capture epoch.
    /// # Errors
    /// Returns `Unsupported` on other probes, `Refused` in integrity mode, or
    /// `Unavailable` when profiling is disabled.
    fn clear_profiler(&mut self) -> Result<(), DebugError> {
        Err(DebugError::Unsupported)
    }
    /// Interrupt handler costs from the Atari 5200 profiler.
    ///
    /// # Errors
    /// Returns `Unsupported` for another family, `Refused` under a claim,
    /// or `Unavailable` until profiling is enabled.
    fn a5200_interrupt_profile(&self) -> Result<Vec<A5200InterruptProfile>, DebugError> {
        Err(DebugError::Unsupported)
    }

    /// Whether this probe supports the two-CPU (68000 and Z80) profiler and whether it is
    /// enabled. Stand-alone MD and the Neo Geo family (T-NEO-DBG7) share this view.
    fn md_profiler_enabled(&self) -> Option<bool> {
        None
    }
    /// Enable or disable both CPUs' profiler. Disabling releases the capture.
    /// # Errors
    /// Returns `Unsupported` for other compositions or PBC, or `Refused`
    /// if integrity mode denies access.
    fn set_md_profiler(&mut self, _enabled: bool) -> Result<(), DebugError> {
        Err(DebugError::Unsupported)
    }
    /// Read the retained profiling totals and bounded tables.
    /// # Errors
    /// Returns `Unsupported` for other compositions or PBC, `Refused` in
    /// integrity mode, or `Unavailable` when profiling is disabled.
    fn md_profiler_view(&self) -> Result<MdProfilerView, DebugError> {
        Err(DebugError::Unsupported)
    }
    /// The Atari 2600 debug render options, on a probe that offers the render.
    fn a2600_render(&self) -> Option<A2600RenderOptions> {
        None
    }
    /// Turn the Atari 2600 debug render on or off and choose what it shows. The
    /// render is informed presentation: it is a parallel frame, never a TIA mode.
    /// # Errors
    /// Returns `Unsupported` on other probes and `Refused` in integrity mode.
    fn set_a2600_render(&mut self, _options: A2600RenderOptions) -> Result<(), DebugError> {
        Err(DebugError::Unsupported)
    }
    /// The debug frame of the last completed field.
    /// # Errors
    /// Returns `Unsupported` on other probes and `Unavailable` while the render is
    /// off or no field has completed since it was turned on.
    fn a2600_render_frame(&self) -> Result<A2600RenderFrame, DebugError> {
        Err(DebugError::Unsupported)
    }
    /// Whether this probe can treat each element of a TLCS-900/H block repeat as its own
    /// instruction event, and whether that switch is on.
    ///
    /// `None` on every machine except the Neo Geo Pocket. The switch is off in a new
    /// session: a block repeat is one instruction, one trace entry and one step. Turning
    /// it on reports each element that continues, and discards the retained stop history
    /// because the same run would stop at different places. The shared surface is this
    /// probe, which is what a desktop workspace calls; [`DebugCpu`] only names the CPU.
    fn ngp_iterations(&self) -> Option<bool> {
        None
    }

    /// Turn the Pocket block-repeat switch on or off.
    ///
    /// # Errors
    /// Returns `Unsupported` on other probes.
    fn set_ngp_iterations(&mut self, _enabled: bool) -> Result<(), DebugError> {
        Err(DebugError::Unsupported)
    }

    /// Whether this CPU can step a branch together with its delay slot.
    fn steps_branch_delay_slot(&self, _master: SourceId) -> bool {
        false
    }

    /// Whether Step field is a real command on this probe. The Pocket steps by instruction.
    fn steps_fields(&self) -> bool {
        true
    }

    /// Whether this probe supports Pocket profiling and whether it is enabled.
    fn ngp_profiler_enabled(&self) -> Option<bool> {
        None
    }
    /// Enable or disable the TLCS-900/H profiler. Disabling releases the capture.
    /// # Errors
    /// Returns `Unsupported` on other probes.
    fn set_ngp_profiler(&mut self, _enabled: bool) -> Result<(), DebugError> {
        Err(DebugError::Unsupported)
    }
    /// Read the retained Pocket profiling totals and bounded tables.
    /// # Errors
    /// Returns `Unsupported` on other probes or `Unavailable` when profiling is disabled.
    fn ngp_profiler_view(&self) -> Result<NgpProfilerView, DebugError> {
        Err(DebugError::Unsupported)
    }
    /// Clear totals and start a new capture epoch.
    /// # Errors
    /// Returns `Unsupported` on other probes or `Unavailable` when profiling is disabled.
    fn clear_ngp_profiler(&mut self) -> Result<(), DebugError> {
        Err(DebugError::Unsupported)
    }
    /// Whether this probe provides the Game Boy PPU viewers.
    fn gb_ppu_supported(&self) -> bool {
        false
    }

    /// Read the Game Boy PPU memory and registers at the current cut.
    ///
    /// # Errors
    /// Returns `Unsupported` on other probes or `Refused` when debugging is unavailable.
    fn gb_ppu_view(&self) -> Result<GbPpuView, DebugError> {
        Err(DebugError::Unsupported)
    }

    /// Whether SNES register and audio inspection is available.
    fn snes_hw_supported(&self) -> bool {
        false
    }

    /// # Errors
    /// Returns an error when the SNES register view is unavailable.
    fn snes_register_view(&self) -> Result<SnesRegisterView, DebugError> {
        Err(DebugError::Unsupported)
    }

    /// # Errors
    /// Returns an error when the S-DSP view is unavailable.
    fn snes_audio_view(&self) -> Result<SnesAudioView, DebugError> {
        Err(DebugError::Unsupported)
    }

    /// # Errors
    /// Returns an error when voice monitoring is unavailable.
    fn set_snes_voice_mix(&mut self, _mix: SnesVoiceMix) -> Result<(), DebugError> {
        Err(DebugError::Unsupported)
    }

    /// # Errors
    /// Returns an error when the BRR directory is unavailable.
    fn snes_brr_sample(&self, _source: u8) -> Result<SnesBrrSample, DebugError> {
        Err(DebugError::Unsupported)
    }

    /// Arm one capture at the next supported cut, or clear the request and its result.
    ///
    /// # Errors
    /// Returns an error when armed capture is unavailable.
    fn set_snes_spc_capture(&mut self, _tags: Option<SnesSpcTags>) -> Result<(), DebugError> {
        Err(DebugError::Unsupported)
    }

    /// # Errors
    /// Returns an error if no armed capture has completed.
    fn snes_spc_download(&self) -> Result<Vec<u8>, DebugError> {
        Err(DebugError::Unsupported)
    }

    /// # Errors
    /// Refuses cuts outside the supported capture window.
    fn snes_capture_spc(&self, _tags: &SnesSpcTags) -> Result<Vec<u8>, DebugError> {
        Err(DebugError::Unsupported)
    }

    /// Whether this probe provides the PC Engine video viewers (`#597`).
    fn pce_video_supported(&self) -> bool {
        false
    }

    /// Read VDC `chip` (0 or 1), the VCE and the VPC at the cut.
    ///
    /// # Errors
    /// Returns `Unsupported` on other probes or `InvalidTarget` for a VDC that
    /// is not fitted.
    fn pce_video_view(&self, _chip: u8) -> Result<PceVideoDebug, DebugError> {
        Err(DebugError::Unsupported)
    }

    /// Whether the PC Engine per-line raster log is recording, or `None`
    /// without one.
    fn pce_raster_tracking(&self) -> Option<bool> {
        None
    }

    /// Start or stop the raster log. Stopping releases it.
    ///
    /// # Errors
    /// Returns `Unsupported` on other probes.
    fn set_pce_raster_tracking(&mut self, _enabled: bool) -> Result<(), DebugError> {
        Err(DebugError::Unsupported)
    }

    /// Drop the recorded lines and keep recording.
    ///
    /// # Errors
    /// Returns `Unsupported` on other probes.
    fn clear_pce_raster_history(&mut self) -> Result<(), DebugError> {
        Err(DebugError::Unsupported)
    }

    /// The recorded lines, while the log is recording.
    ///
    /// # Errors
    /// Returns `Unsupported` on other probes or `Refused` while off.
    fn pce_raster_log(&self) -> Result<PceRasterLog, DebugError> {
        Err(DebugError::Unsupported)
    }

    /// Whether this probe provides the SNES PPU viewers (`#959`).
    fn snes_ppu_supported(&self) -> bool {
        false
    }

    /// Read a complete, side-effect-free SNES PPU viewer snapshot at the current cut.
    ///
    /// # Errors
    /// Returns `Unsupported` on other probes or `Refused` when debugging is unavailable.
    fn snes_ppu_view(&self) -> Result<SnesPpuView, DebugError> {
        Err(DebugError::Unsupported)
    }

    /// Current presentation-only SNES PPU layer visibility mask, if supported.
    fn snes_ppu_layer_mask(&self) -> Option<SnesPpuLayerMask> {
        None
    }

    /// Update the presentation-only SNES PPU layer visibility mask.
    ///
    /// Presentation-only: never alters emulation state, savestates, or `VID2` digests.
    ///
    /// # Errors
    /// Returns `Unsupported` on other probes or `Refused` when debugging is unavailable.
    fn set_snes_ppu_layer_mask(&mut self, _mask: SnesPpuLayerMask) -> Result<(), DebugError> {
        Err(DebugError::Unsupported)
    }

    /// Admit a 15-bit BGR555 CGRAM palette edit (`index` in `0..=255`) through
    /// the debug mutation contract (`docs/debug-mutation.md`).
    ///
    /// # Errors
    /// Returns `Unsupported` on other probes, `Refused` under an integrity claim,
    /// `Unavailable` on a provisional cut, or `InvalidTarget` if out of range.
    fn snes_ppu_edit_cgram(&mut self, _index: u8, _bgr555: u16) -> Result<(), DebugError> {
        Err(DebugError::Unsupported)
    }

    /// Whether this probe provides the Atari Lynx `160 × 102` 4-bpp buffer viewers (`#419`).
    fn lynx_buffers_supported(&self) -> bool {
        false
    }

    /// Read a side-effect-free `160 × 102` 4-bpp Atari Lynx buffer snapshot at the current cut.
    ///
    /// # Errors
    /// Returns `Unsupported` on other probes or `Refused` in integrity mode.
    fn lynx_buffer_view(&self, _mode: LynxBufferFollowMode) -> Result<LynxBufferView, DebugError> {
        Err(DebugError::Unsupported)
    }

    /// Whether this probe supports Atari Lynx frame-by-frame double-buffer flip tracking
    /// (`DISPADR`, `VIDBAS`, `COLLBAS`) and whether tracking is currently enabled.
    fn lynx_buffer_flip_tracking(&self) -> Option<bool> {
        None
    }

    /// Enable or disable opt-in Atari Lynx frame-by-frame double-buffer flip tracking.
    /// Disabling clears retained flip history and restores zero-cost execution.
    ///
    /// # Errors
    /// Returns `Unsupported` on other probes or `Refused` in integrity mode.
    fn set_lynx_buffer_flip_tracking(&mut self, _enabled: bool) -> Result<(), DebugError> {
        Err(DebugError::Unsupported)
    }

    /// Owned snapshot of the retained Atari Lynx buffer-flip history and per-register state.
    ///
    /// # Errors
    /// Returns `Unsupported` on other probes, `Refused` in integrity mode, or
    /// `Unavailable` when flip tracking is disabled.
    fn lynx_buffer_flips(&self) -> Result<LynxBufferFlipLog, DebugError> {
        Err(DebugError::Unsupported)
    }

    /// Clear retained Atari Lynx buffer-flip events and bump the discontinuity epoch
    /// without disabling tracking.
    ///
    /// # Errors
    /// Returns `Unsupported` on other probes, `Refused` in integrity mode, or
    /// `Unavailable` when flip tracking is disabled.
    fn clear_lynx_buffer_flips(&mut self) -> Result<(), DebugError> {
        Err(DebugError::Unsupported)
    }

    /// Whether this probe supports the Atari Lynx event viewer and frame-budget
    /// collector (`#424`), and whether capture is currently enabled.
    fn lynx_events_tracking(&self) -> Option<bool> {
        None
    }

    /// Enable or disable opt-in Atari Lynx event viewer and frame-budget capture.
    /// Disabling releases retained history and restores zero-overhead `Play` execution.
    ///
    /// # Errors
    /// Returns `Unsupported` on other probes or `Refused` in integrity mode.
    fn set_lynx_events(&mut self, _enabled: bool) -> Result<(), DebugError> {
        Err(DebugError::Unsupported)
    }

    /// Owned snapshot of the retained Atari Lynx event frames, bus-ownership timelines,
    /// and 16 MHz frame budget.
    ///
    /// # Errors
    /// Returns `Unsupported` on other probes, `Refused` in integrity mode, or
    /// `Unavailable` when capture is disabled.
    fn lynx_events_view(&self) -> Result<LynxEventsView, DebugError> {
        Err(DebugError::Unsupported)
    }

    /// Clear captured Atari Lynx event frames and bump the capture epoch without disabling.
    ///
    /// # Errors
    /// Returns `Unsupported` on other probes, `Refused` in integrity mode, or
    /// `Unavailable` when capture is disabled.
    fn clear_lynx_events(&mut self) -> Result<(), DebugError> {
        Err(DebugError::Unsupported)
    }

    /// Whether this probe has the Pocket hardware viewers.
    ///
    /// This is the cheap check the panel list uses. [`Self::ngp_view`] copies the chips.
    fn ngp_hardware(&self) -> bool {
        false
    }
    /// The Neo Geo Pocket hardware viewers at the current cut: the graphics chip, the
    /// TMP95C061 peripherals, the sound chip and the cartridge flash. A view reads nothing
    /// through a bus, so taking one never changes the machine.
    /// # Errors
    /// Returns `Unsupported` on other probes.
    fn ngp_view(&self) -> Result<NgpHardwareView, DebugError> {
        Err(DebugError::Unsupported)
    }
    /// Whether this probe supports the Pocket BIOS-call log and whether it is on.
    fn ngp_bios_log_tracking(&self) -> Option<bool> {
        None
    }
    /// Start or stop logging BIOS system calls. Stopping releases the log. While it is on every
    /// run takes the observed path.
    /// # Errors
    /// Returns `Unsupported` on other probes.
    fn set_ngp_bios_log(&mut self, _enabled: bool) -> Result<(), DebugError> {
        Err(DebugError::Unsupported)
    }
    /// The retained BIOS system calls with their arguments and, once they return, results.
    /// # Errors
    /// Returns `Unsupported` on other probes or `Unavailable` when the log is off.
    fn ngp_bios_log_view(&self) -> Result<NgpBiosLogView, DebugError> {
        Err(DebugError::Unsupported)
    }
    /// Drop the logged calls and start a new epoch.
    /// # Errors
    /// Returns `Unsupported` on other probes or `Unavailable` when the log is off.
    fn clear_ngp_bios_log(&mut self) -> Result<(), DebugError> {
        Err(DebugError::Unsupported)
    }
    /// Whether this probe supports Atari 2600 profiling and whether it is enabled.
    fn a2600_profiler_enabled(&self) -> Option<bool> {
        None
    }
    /// Enable or disable the 6507 profiler. Disabling releases the capture.
    /// # Errors
    /// Returns `Unsupported` on other probes or `Refused` in integrity mode.
    fn set_a2600_profiler(&mut self, _enabled: bool) -> Result<(), DebugError> {
        Err(DebugError::Unsupported)
    }
    /// Read the retained 6507 profiling totals and bounded tables.
    /// # Errors
    /// Returns `Unsupported` on other probes, `Refused` in integrity mode or
    /// `Unavailable` when profiling is disabled.
    fn a2600_profiler_view(&self) -> Result<A2600ProfilerView, DebugError> {
        Err(DebugError::Unsupported)
    }
    /// Clear totals and start a new capture epoch.
    /// # Errors
    /// Returns `Unsupported` on other probes, `Refused` in integrity mode or
    /// `Unavailable` when profiling is disabled.
    fn clear_a2600_profiler(&mut self) -> Result<(), DebugError> {
        Err(DebugError::Unsupported)
    }
    /// Clear totals and start a new capture epoch.
    /// # Errors
    /// Returns `Unsupported` for other compositions or PBC, `Refused` in
    /// integrity mode, or `Unavailable` when profiling is disabled.
    fn clear_md_profiler(&mut self) -> Result<(), DebugError> {
        Err(DebugError::Unsupported)
    }
    /// # Errors
    /// Returns an error if admission fails or the write is unsupported.
    fn write(
        &mut self,
        space: AddressSpace,
        address: u64,
        lanes: u8,
        value: u64,
        at: Time,
    ) -> Result<(), DebugError>;

    /// Admit one atomic multi-byte GDB memory write at the canonical cut
    /// `at` (A0-mut §5.3, §7.4). Succeeds iff `at` equals the current cut
    /// exactly, applying all bytes as a single `GdbWrite` transaction or
    /// refusing atomically without modifying storage.
    ///
    /// # Errors
    /// Returns `Refused` when integrity-gated, `at < cut`, or the target
    /// space/address is refused; `InvalidTarget` when `at.domain != cut.domain`,
    /// `at > cut`, or the write exceeds transaction bounds; `Unavailable`
    /// when storage is absent or unreadable; `Unsupported` when unsupported.
    fn write_bytes(
        &mut self,
        _space: AddressSpace,
        _address: u64,
        _bytes: &[u8],
        _at: Time,
    ) -> Result<(), DebugError> {
        Err(DebugError::Unsupported)
    }

    /// Admit one memory-edit transaction between runs (A0-mut §2/§3).
    /// A transaction whose post-masking image equals storage is an
    /// `Ok` no-op: no epoch, outside-write or transcript movement.
    ///
    /// # Errors
    /// Returns the §2 refusal for a gated, non-canonical, oversized or
    /// inadmissible target, applying nothing.
    fn edit_memory(
        &mut self,
        _space: AddressSpace,
        _address: u64,
        _bytes: &[u8],
    ) -> Result<(), DebugError> {
        Err(DebugError::Unsupported)
    }

    /// Undo the newest changing entry, at the same cut and epoch, after
    /// an exact value-match check (A0-mut §5.2). The undo is itself a
    /// recorded transaction.
    ///
    /// # Errors
    /// Returns `Unavailable` when no head may be undone or the stored
    /// image has drifted, applying nothing.
    fn undo_mutation(&mut self) -> Result<(), DebugError> {
        Err(DebugError::Unsupported)
    }

    /// Redo an entry produced by an undo, under the same head, cut,
    /// epoch and value-match rules as [`Self::undo_mutation`].
    ///
    /// # Errors
    /// Returns `Unavailable` when no redo head exists or the stored
    /// image has drifted, applying nothing.
    fn redo_mutation(&mut self) -> Result<(), DebugError> {
        Err(DebugError::Unsupported)
    }

    /// The bounded mutation transcript, when this probe keeps one.
    fn mutation_transcript(&self) -> Option<TranscriptView> {
        None
    }

    /// Atomically poke a batch of architectural registers between runs
    /// (A0-mut §4). The whole batch is validated first — admissibility
    /// table, value ranges, 68000 PC prefetch window — and a refusal
    /// applies nothing. A batch whose post-masking image equals the
    /// current registers is an `Ok` no-op: no epoch, outside-write or
    /// transcript movement. Combined `SR`+`A7`/`USP`/`SSP` batches apply
    /// in the §4.1 pinned order.
    ///
    /// # Errors
    /// Returns the §2/§4 refusal (`Refused`, `Unavailable`,
    /// `InvalidTarget`, `Unsupported`) applying nothing.
    fn poke_registers(&mut self, _pokes: &[RegisterPoke]) -> Result<(), DebugError> {
        Err(DebugError::Unsupported)
    }

    /// Poke one register; see [`Self::poke_registers`].
    ///
    /// # Errors
    /// Returns the §2/§4 refusal, applying nothing.
    fn poke_register(&mut self, poke: RegisterPoke) -> Result<(), DebugError> {
        self.poke_registers(&[poke])
    }

    /// Register a general freeze over a physical writable range
    /// (A0-mut §6), capturing its current masked image. Admission
    /// changes no machine storage, epoch or outside-write count.
    /// Returns the freeze id. The table holds at most 256 entries and
    /// 64 KiB of frozen bytes across freezes and palette locks.
    ///
    /// # Errors
    /// `Refused` in integrity mode or for ROM/logical spaces,
    /// `Unavailable` for absent SRAM, `InvalidTarget` for a bad range,
    /// `QueueFull` when a bound would be exceeded.
    fn add_freeze(
        &mut self,
        _space: AddressSpace,
        _address: u64,
        _len: u64,
    ) -> Result<u64, DebugError> {
        Err(DebugError::Unsupported)
    }

    /// Remove one freeze by id; other freezes and palette locks stay.
    ///
    /// # Errors
    /// Returns `InvalidTarget` for an unknown id.
    fn remove_freeze(&mut self, _id: u64) -> Result<(), DebugError> {
        Err(DebugError::Unsupported)
    }

    /// The registered general freezes, oldest first.
    fn freezes(&self) -> Vec<FreezeEntry> {
        Vec::new()
    }

    /// Remove every general freeze. Palette locks are untouched;
    /// `PaletteEdit::ResetLocks` removes those.
    ///
    /// # Errors
    /// Returns `Unsupported` when the probe keeps no freezes.
    fn clear_freezes(&mut self) -> Result<(), DebugError> {
        Err(DebugError::Unsupported)
    }

    /// CPU families available for instruction tracing on this probe.
    fn trace_cpus(&self) -> TraceCpuMask {
        TraceCpuMask::NONE
    }

    /// Named single-CPU trace and CDL selections supported by this probe, in UI order.
    /// Defaults to matching the known mask bits against [`Self::trace_cpus`] and pairing
    /// any custom high bits (`4..8`) with [`Self::cpus`] entries starting at index 0;
    /// probes mixing known and custom bits should override this method.
    fn trace_cpu_choices(&self) -> Vec<(TraceCpuMask, &'static str)> {
        let supported = self.trace_cpus();
        let mut out = Vec::new();
        for (mask, name) in [
            (TraceCpuMask::M68K, "68000"),
            (TraceCpuMask::TLCS900H, "TLCS-900/H"),
            (TraceCpuMask::M6507, "6507"),
            (TraceCpuMask::Z80, "Z80"),
        ] {
            if supported.contains(mask) {
                out.push((mask, name));
            }
        }
        let custom = supported.bits() & !0x0f;
        if custom != 0 {
            let mut cpu_iter = self.cpus().iter();
            for bit in 4..8 {
                let mask = TraceCpuMask::from_bits(1 << bit);
                if supported.contains(mask) {
                    let name = cpu_iter.next().map_or("CPU", |cpu| cpu.name);
                    out.push((mask, name));
                }
            }
        }
        out
    }

    /// Default instruction trace configuration for this probe, when supported.
    fn default_trace_config(&self) -> Option<TraceConfig> {
        let cpus = self.trace_cpus();
        (!cpus.is_empty()).then_some(TraceConfig::for_cpus(cpus))
    }

    /// Active instruction trace logger configuration, or `None` when disabled or unsupported.
    fn trace_config(&self) -> Option<TraceConfig> {
        None
    }

    /// Enable (`Some(config)`) or disable (`None`) bounded instruction trace logging.
    /// Disabling clears the ring buffer and restores zero-cost execution.
    ///
    /// # Errors
    /// Returns `Unsupported` when unsupported (such as PBC), `Refused` in integrity mode,
    /// or `InvalidTarget` when `capacity == 0`, `capacity > MAX_TRACE_CAPACITY`, or the CPU mask is invalid.
    fn set_trace_logging(&mut self, _config: Option<TraceConfig>) -> Result<(), DebugError> {
        Err(DebugError::Unsupported)
    }

    /// Owned snapshot of the retained bounded instruction trace log.
    ///
    /// # Errors
    /// Returns `Unsupported` when unsupported or `Refused` in integrity mode.
    fn trace_log(&self) -> Result<TraceLogView, DebugError> {
        Err(DebugError::Unsupported)
    }

    /// Clear retained trace entries and bump the discontinuity epoch without disabling logging.
    ///
    /// # Errors
    /// Returns `Unsupported` when unsupported, `Refused` in integrity mode,
    /// or `Unavailable` when trace logging is disabled.
    fn clear_trace_log(&mut self) -> Result<(), DebugError> {
        Err(DebugError::Unsupported)
    }

    /// Active Code/Data Logger configuration, or `None` when disabled or unsupported.
    fn cdl_config(&self) -> Option<CdlConfig> {
        None
    }

    /// Enable (`Some(config)`) or disable (`None`) bounded Code/Data Logging.
    /// Disabling drops CDL tables and restores zero-cost execution.
    ///
    /// # Errors
    /// Returns `Unsupported` when unsupported (such as PBC), `Refused` in integrity mode,
    /// or `InvalidTarget` when the CPU mask is invalid.
    fn set_cdl_logging(&mut self, _config: Option<CdlConfig>) -> Result<(), DebugError> {
        Err(DebugError::Unsupported)
    }

    /// Read a slice of retained [`CdlFlags`] bytes from a physical CDL space
    /// (`ROM`, `WORK_RAM`, `SOUND_RAM`, or `SRAM`).
    ///
    /// # Errors
    /// Returns `Unsupported` when unsupported, `Refused` in integrity mode,
    /// `Unavailable` when CDL is disabled, or `InvalidTarget` for an unsupported space
    /// or out-of-range `offset`/`len`.
    fn cdl_read(
        &self,
        _space: AddressSpace,
        _offset: u64,
        _len: usize,
    ) -> Result<Vec<CdlFlags>, DebugError> {
        Err(DebugError::Unsupported)
    }

    /// Owned summary snapshot of the bounded Code/Data Logger.
    ///
    /// # Errors
    /// Returns `Unsupported` when unsupported or `Refused` in integrity mode.
    fn cdl_summary(&self) -> Result<CdlSummary, DebugError> {
        Err(DebugError::Unsupported)
    }

    /// Clear retained CDL byte flags and `ram_code_writes`, bumping the discontinuity epoch
    /// without disabling logging.
    ///
    /// # Errors
    /// Returns `Unsupported` when unsupported, `Refused` in integrity mode,
    /// or `Unavailable` when CDL is disabled.
    fn clear_cdl(&mut self) -> Result<(), DebugError> {
        Err(DebugError::Unsupported)
    }

    /// Whether this probe has a Game Boy cartridge mapper panel (`#832`).
    fn gb_mapper_supported(&self) -> bool {
        false
    }

    /// Read-only snapshot of the Game Boy cartridge mapper panel via `CartInspect` (`#832`).
    ///
    /// # Errors
    /// Returns `Unsupported` on other probes or `Refused` when detached or under an integrity claim.
    fn gb_mapper_view(&self) -> Result<GbMapperDebug, DebugError> {
        Err(DebugError::Unsupported)
    }

    /// The program as assembler source, guided by the retained Code/Data Logger
    /// coverage: executed bytes are instructions, the rest is data. A system
    /// that supports it names the dialect in its documentation (the Atari 2600
    /// writes DASM source that assembles back into the same image). A host
    /// saves or copies the text.
    ///
    /// # Errors
    /// Returns `Unsupported` when unsupported, `Refused` in integrity mode,
    /// `Unavailable` when CDL is disabled, or `InvalidTarget` when the image
    /// cannot be exported.
    fn cdl_export_source(&self) -> Result<String, DebugError> {
        Err(DebugError::Unsupported)
    }

    /// The Atari 5200 cartridge payload as MADS source.
    ///
    /// # Errors
    /// The same availability and integrity checks as [`Self::cdl_export_source`].
    fn a5200_cdl_export_mads(&self) -> Result<String, DebugError> {
        Err(DebugError::Unsupported)
    }
}

/// S-CPU, SPC700 and Super FX sources, address spaces, and CPU masks of the native SNES probe.
pub mod snes {
    use super::{AddressSpace, SourceId, TraceCpuMask};
    pub const CPU: SourceId = SourceId(0);
    pub const SMP: SourceId = SourceId(1);
    pub const LOGICAL: AddressSpace = AddressSpace(0);
    pub const WRAM: AddressSpace = AddressSpace(1);
    pub const SRAM: AddressSpace = AddressSpace(2);
    pub const ROM: AddressSpace = AddressSpace(3);
    pub const ARAM: AddressSpace = AddressSpace(4);
    pub const SMP_LOGICAL: AddressSpace = AddressSpace(5);
    pub const DSP: AddressSpace = AddressSpace(6);
    pub const VRAM: AddressSpace = AddressSpace(7);
    pub const CGRAM: AddressSpace = AddressSpace(8);
    pub const OAM: AddressSpace = AddressSpace(9);
    /// PPU write-port strobes, indexed from register $2100.
    pub const PPU_PORTS: AddressSpace = AddressSpace(10);
    pub const MDMA_CHANNELS: [SourceId; 8] = [
        SourceId(2),
        SourceId(3),
        SourceId(4),
        SourceId(5),
        SourceId(6),
        SourceId(7),
        SourceId(8),
        SourceId(9),
    ];
    pub const HDMA_CHANNELS: [SourceId; 8] = [
        SourceId(10),
        SourceId(11),
        SourceId(12),
        SourceId(13),
        SourceId(14),
        SourceId(15),
        SourceId(16),
        SourceId(17),
    ];
    pub const DEBUGGER: SourceId = SourceId(18);
    pub const SDSP: SourceId = SourceId(19);
    pub const SA1: SourceId = SourceId(20);
    pub const SA1_LOGICAL: AddressSpace = AddressSpace(11);
    pub const SA1_IRAM: AddressSpace = AddressSpace(12);
    pub const SA1_BWRAM: AddressSpace = AddressSpace(13);
    pub const NEC_DSP: SourceId = SourceId(21);
    pub const NEC_PRAM: AddressSpace = AddressSpace(14);
    pub const NEC_DRAM: AddressSpace = AddressSpace(15);
    pub const NEC_DATA_ROM: AddressSpace = AddressSpace(16);
    pub const GSU: SourceId = SourceId(22);
    pub const GSU_LOGICAL: AddressSpace = AddressSpace(17);
    pub const GSU_CACHE: AddressSpace = AddressSpace(18);
    pub const GSU_RAM: AddressSpace = AddressSpace(19);
    pub const CX4: SourceId = SourceId(23);
    pub const CX4_PRAM: AddressSpace = AddressSpace(20);
    pub const CX4_RAM: AddressSpace = AddressSpace(21);
    pub const CX4_DATA_ROM: AddressSpace = AddressSpace(22);
    pub const BSX_PSRAM: AddressSpace = AddressSpace(26);
    pub const BSX_FLASH: AddressSpace = AddressSpace(27);
    pub const ST_SLOT_A_ROM: AddressSpace = AddressSpace(28);
    pub const ST_SLOT_A_SRAM: AddressSpace = AddressSpace(29);
    pub const ST_SLOT_B_ROM: AddressSpace = AddressSpace(30);
    pub const ST_SLOT_B_SRAM: AddressSpace = AddressSpace(31);
    pub const ST018: SourceId = SourceId(25);
    pub const ST018_PROG_ROM: AddressSpace = AddressSpace(32);
    pub const ST018_DATA_ROM: AddressSpace = AddressSpace(33);
    pub const ST018_RAM: AddressSpace = AddressSpace(34);
    pub const ST018_LOGICAL: AddressSpace = AddressSpace(35);
    pub const XBAND_ROM: AddressSpace = AddressSpace(36);
    pub const XBAND_SRAM: AddressSpace = AddressSpace(37);
    pub const SGB: SourceId = SourceId(26);
    pub const SGB_LOGICAL: AddressSpace = AddressSpace(38);
    pub const SGB_ROM: AddressSpace = AddressSpace(39);
    pub const SGB_WRAM: AddressSpace = AddressSpace(40);
    pub const SGB_HRAM: AddressSpace = AddressSpace(41);
    pub const SGB_VRAM: AddressSpace = AddressSpace(42);
    pub const SGB_OAM: AddressSpace = AddressSpace(43);
    pub const SGB_CART_RAM: AddressSpace = AddressSpace(44);
    pub const CPU_MASK: TraceCpuMask = TraceCpuMask::from_bits(1 << 4);
    pub const SMP_MASK: TraceCpuMask = TraceCpuMask::from_bits(1 << 5);
    pub const SA1_MASK: TraceCpuMask = TraceCpuMask::from_bits(1 << 6);
}

/// 65SC02, Suzy, and Mikey sources, address spaces, and CPU masks of the native Atari Lynx probe (`#414`).
pub mod lynx {
    use super::{AddressSpace, SourceId, TraceCpuMask};

    /// 65SC02 CPU inside Mikey (`master == 0`).
    pub const CPU: SourceId = SourceId(0);
    /// Suzy sprite blitter and math coprocessor (`master == 1`).
    pub const SUZY: SourceId = SourceId(1);
    /// Mikey timers, LCD DMA, audio, and `ComLynx` UART.
    pub const MIKEY: SourceId = SourceId(2);

    /// Logical 16-bit 65SC02 bus mapped through `MAPCTL` (side-effect-free).
    pub const BUS: AddressSpace = AddressSpace(0);
    /// Physical 64 KiB DRAM (`$0000..=$FFFF`), bypassing `MAPCTL` overlays.
    pub const DRAM: AddressSpace = AddressSpace(1);
    /// Direct Mikey MMIO register space (`$FD00..=$FDFF`, side-effect-free).
    pub const MIKEY_REGS: AddressSpace = AddressSpace(2);
    /// Direct Suzy MMIO register space (`$FC00..=$FCFF`, side-effect-free).
    pub const SUZY_REGS: AddressSpace = AddressSpace(3);
    /// 512-byte boot ROM image (`$FE00..=$FFFF`), when mounted.
    pub const BOOT_ROM: AddressSpace = AddressSpace(4);
    /// Raw cartridge ROM payload bytes (side-effect-free).
    pub const CART_ROM: AddressSpace = AddressSpace(5);
    /// Cartridge Bank-1 NVRAM / `LNX2` persistent RAM bytes.
    pub const CART_NVRAM: AddressSpace = AddressSpace(6);
    /// Serial Microwire `93Cxx` EEPROM bytes (side-effect-free).
    pub const EEPROM: AddressSpace = AddressSpace(7);

    /// Trace CPU mask selecting the Lynx 65SC02 CPU.
    pub const CPU_MASK: TraceCpuMask = TraceCpuMask::from_bits(1 << 4);
}
