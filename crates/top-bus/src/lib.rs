// SPDX-License-Identifier: MPL-2.0
//! Master, transaction, line and observation contracts (ADR-0002 and ADR-0004).
//!
//! ## Shared ARM bus contract
//!
//! M-GBA (#480) defines the shared [ARM bus extension](arm) for little-endian
//! GBA and big-endian M-3DO (#573).
//!
//! 1. ARM requests encode their pins in the existing [`CycleReq::fc`] byte.
//!    Bit 0 is `SEQ`, bit 1 is `nTRANS` (set for privileged access), and bit 2
//!    is `nMREQ` (set for internal work). The encoding covers non-sequential,
//!    sequential and internal cycles (N/S/I). Encodings 5 and 7 (`nMREQ = 1`,
//!    `SEQ = 1`, the coprocessor combination) are reserved by the ARM extension. The request's wire validator still accepts 0–7.
//! 2. The little- and big-endian lane helpers return active-high nibbles
//!    ordered `[D31:24, D23:16, D15:8, D7:0]`. Requests preserve the unmasked
//!    address and carry right-justified data. The [beat-routing helpers](arm)
//!    replicate narrow writes, extract reads from an aligned 32-bit beat,
//!    and mask or merge the enabled lanes. The CPU handles unaligned rotation
//!    and sign extension.
//! 3. [`arm::ArmInternalWork`] retains the remaining nominal I cycles, the
//!    broadcast next address and privilege across a cut. Each legal phase
//!    charges one nominal clock through [`Bus::charge`]. Memory cycles keep
//!    the usual posted retry and grant/sample/effect/end contracts, including
//!    [`CycleStatus::BusError`] for faults.
//! 4. [`CycleReq::strobes`] retains its 16-bit bus behavior. Neither existing
//!    wire layout ([`CycleReq`] or [`Transaction`]) nor any existing standalone
//!    identity changes. The ARM helpers interpret the fields for ARM masters.
//!
//! ### References
//!
//! - `docs/adr/0026-3do-family.md:223`, Shared ARM bus contract.
//! - `crates/top-arm/src/armv3.rs:506`, note 13, lane decoding and payloads.
//! - `crates/top-arm/src/armv4t.rs:144` and `crates/top-arm/src/bus.rs:59`,
//!   cycle timing and the CPU-facing transfer contract.
#![no_std]
#![forbid(unsafe_code)]

extern crate alloc;

pub mod a5200;
pub mod a7800;
pub mod arbiter;
pub mod arbitration;
pub mod arm;
pub mod av;
mod device;
pub mod diagnostic;
pub mod fault;
pub mod guest;
mod line;
pub mod observe;
mod path;
pub mod pce_observe;
pub mod pcfx_events;
mod record;
pub mod serial;
pub mod slot;
pub mod sync;
pub mod tdo_observe;
pub mod telemetry;
pub mod work;

pub use device::{DeviceError, HackSet};
pub use line::{EdgeRule, Filter, Received, Receiver, Receiving};
pub use path::DevicePath;
pub use record::{Cost, RecordPhase, Transaction};

use top_state::{pod_enum, pod_struct};
use top_time::Time;

pub type MasterId = u8;
pub type LineId = u16;
pub type ResourceId = u16;
pub type TargetId = u16;

/// Board-local Atari Lynx target IDs for [`SourceId::Device`].
pub mod lynx_target {
    use super::TargetId;

    pub const MIKEY: TargetId = 0;
    pub const SUZY: TargetId = 1;
    pub const CARTRIDGE: TargetId = 2;
}

/// Stable IDs from the hardware hypothesis registry.
#[derive(Debug, Clone, Copy, Eq, PartialEq)]
#[repr(u16)]
pub enum HackId {
    H32Phase = 1,
    NtscV30 = 2,
    FirstBlankSchedule = 3,
    DisplayTransition = 4,
    LineZeroPrefetch = 5,
    OddSatWrite = 6,
    H32SpriteMask = 7,
    WindowSliver = 8,
    DebugForcing = 9,
    SvpCartridgeBoot = 10,
    DebugUnresolved = 11,
    PbcMode4SlotPhase = 12,
    NativeMode4Timing = 13,
    GgRxErrorClear = 14,
    GgLinkModel = 15,
    /// Replaced by the TI slot model. The ID stays reserved.
    TiVdpAccessPhase = 16,
    ScBusRead = 17,
    X32PreEnableComm = 18,
    X32ResetEnable = 19,
    SvpClockMultiplier = 21,
    XbandOffline = 22,
    NgcdAtomicDma = 23,
    NgcdImmediateVram = 24,
    /// Reserved: HACK-0025 was replaced by the model and never fires.
    NgcdPaletteByteLane = 25,
    NgcdProtectionBypass = 26,
    X32FastCartridgeRom = 27,
    NgMslugxSerialWorkRam = 28,
    LynxBllDirectLoad = 29,
    JagIdleLoopSkip = 30,
}

/// Which of the three HACK-0026 protection-compatibility paths fired (ADR-0016).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum NgcdProtectionReason {
    Recognition = 1,
    PositionIndex = 2,
    BootRecordOverlay = 3,
}

/// Which evidence layer was missing during a Protection-On probe (ADR-0016).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum NgcdProtectionLayer {
    PhysicalRecognition = 1,
    RawMainChannelParity = 2,
    SubcodeQ = 3,
    DecoderFeature = 4,
}

/// The captured state of an asynchronous input, read as a start (ADR-0007 §5).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct AsyncIn {
    pub level: u8,
    pub edge_id: u64,
    pub since: u64,
    pub released: Option<u64>,
}

pod_struct!(AsyncIn { 1 => level: u8, 2 => edge_id: u64, 3 => since: u64, 4 => released: Option<u64> });

/// What a master asks of a bus. Only kinds that reach `Bus::cycle` are
/// listed: internal time goes through `Bus::charge`, and a 68000 address
/// error never starts a cycle (ADR-0004 §3.1).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[repr(u8)]
pub enum CycleKind {
    #[default]
    Read = 0,
    Write = 1,
    /// An opcode fetch: a 68000 program read, a Z80 M1.
    Fetch = 2,
    IoRead = 3,
    IoWrite = 4,
    /// Interrupt acknowledge. The vector, if any, is the cycle's data.
    Iack = 5,
    /// The two halves of an indivisible read-modify-write (68000 `TAS`).
    /// The arbiter holds the bus between them (ADR-0004 §3.3).
    RmwRead = 6,
    RmwWrite = 7,
    /// A routed output pin change with no bus occupancy.
    Pin = 8,
}

pod_enum!(CycleKind: u8 {
    Read = 0, Write = 1, Fetch = 2, IoRead = 3, IoWrite = 4, Iack = 5,
    RmwRead = 6, RmwWrite = 7, Pin = 8,
});

impl CycleKind {
    /// Whether the master drives the data bus.
    #[must_use]
    pub const fn is_write(self) -> bool {
        matches!(self, Self::Write | Self::IoWrite | Self::RmwWrite)
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[repr(u8)]
pub enum Size {
    #[default]
    Byte = 1,
    Word = 2,
    Long = 4,
}

pod_enum!(Size: u8 { Byte = 1, Word = 2, Long = 4 });

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[repr(u8)]
pub enum CycleStatus {
    #[default]
    Ok = 0,
    BusError = 1,
    OpenBus = 2,
}

pod_enum!(CycleStatus: u8 { Ok = 0, BusError = 1, OpenBus = 2 });

/// A request on the board clock, as held by a [`Transaction`].
pub type CycleReq = StampedCycle<Time>;

/// One bus cycle as its master issues it (ADR-0002 §4.2). The record
/// latches it at grant, and a reissue must be equal field for field.
///
/// The last three fields are what a master drives beyond address and data.
/// They ride on the request so that a posted cycle keeps them, decode can
/// read them, and an observer sees what the pins showed.
///
/// A master on an independent clock uses its own stamp until the board
/// converts the request to a [`CycleReq`] with [`Self::map_time`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct StampedCycle<T> {
    pub master: MasterId,
    /// One per cycle: the retry token. Only equality matters.
    pub seq: u32,
    pub kind: CycleKind,
    /// The address of the first byte accessed. A 68000 byte access to an
    /// odd address carries the odd address; `strobes` gives the lanes.
    pub addr: u32,
    pub size: Size,
    /// The value written, in the low `size` bytes whatever lane carries
    /// it. `Cycle::data` returns a read the same way.
    pub data: u32,
    /// The edge of the request, on the master's own clock.
    pub request: T,
    /// Function code `FC2–0` of a 68000. Zero for a master that has none.
    pub fc: u8,
    /// The address a Z80 drives in the refresh half of an opcode fetch.
    pub refresh: Option<u16>,
    /// Clocks the master's own micro-program adds to the nominal length
    /// the composition's table gives this kind (ADR-0004 §4). They are
    /// charged and scaled with the cycle; a wait is never requested here.
    pub extra_clocks: u16,
}

pod_struct!([T: top_state::Pod] StampedCycle<T> {
    1 => master: u8, 2 => seq: u32, 3 => kind: CycleKind, 4 => addr: u32,
    5 => size: Size, 6 => data: u32, 7 => request: T, 8 => fc: u8 => 0..8,
    9 => refresh: Option<u16>, 10 => extra_clocks: u16,
});

impl<T> StampedCycle<T> {
    /// Translate the issue edge at a clock boundary. All pins and the retry
    /// token stay as the master drove them.
    #[must_use]
    #[inline]
    pub fn map_time<U>(self, stamp: impl FnOnce(T) -> U) -> StampedCycle<U> {
        StampedCycle {
            master: self.master,
            seq: self.seq,
            kind: self.kind,
            addr: self.addr,
            size: self.size,
            data: self.data,
            request: stamp(self.request),
            fc: self.fc,
            refresh: self.refresh,
            extra_clocks: self.extra_clocks,
        }
    }
}

impl CycleReq {
    /// The data strobes of a 16-bit bus, `(upper, lower)`: `/UDS` and
    /// `/LDS` of a 68000. They follow from size and address, so the
    /// request does not carry them.
    #[must_use]
    pub const fn strobes(&self) -> (bool, bool) {
        if matches!(self.kind, CycleKind::Pin) {
            return (false, false);
        }
        match self.size {
            Size::Byte => (self.addr & 1 == 0, self.addr & 1 != 0),
            Size::Word | Size::Long => (true, true),
        }
    }

    /// Active-high byte lanes on a little-endian 32-bit bus.
    #[must_use]
    pub const fn lanes_le(&self) -> u8 {
        if matches!(self.kind, CycleKind::Pin) {
            return 0;
        }
        match self.size {
            Size::Byte => 0x1 << (self.addr & 3),
            Size::Word => 0x3 << (self.addr & 2),
            Size::Long => 0xF,
        }
    }

    /// Active-high byte lanes on a big-endian 32-bit bus.
    #[must_use]
    pub const fn lanes_be(&self) -> u8 {
        if matches!(self.kind, CycleKind::Pin) {
            return 0;
        }
        match self.size {
            Size::Byte => 0x8 >> (self.addr & 3),
            Size::Word => 0xC >> (self.addr & 2),
            Size::Long => 0xF,
        }
    }

    /// Active-high byte lanes in the board's byte order.
    #[must_use]
    pub const fn lanes(&self, endian: arm::ArmEndian) -> u8 {
        match endian {
            arm::ArmEndian::Little => self.lanes_le(),
            arm::ArmEndian::Big => self.lanes_be(),
        }
    }

    /// Interpret `fc` as ARM metadata. The caller must know the master is ARM.
    #[must_use]
    pub const fn arm_meta(&self) -> Option<arm::ArmMeta> {
        arm::ArmMeta::from_fc(self.fc)
    }

    /// Set the ARM metadata in `fc`.
    #[must_use]
    pub const fn with_arm_meta(self, meta: arm::ArmMeta) -> Self {
        Self {
            fc: meta.to_fc(),
            ..self
        }
    }
}

/// The timing of an in-cycle sample of the calling master (ADR-0002 §4.2).
/// `Open`: its edge depends on an `end` that an open wait has not fixed.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SampleAt {
    #[default]
    None,
    At(u64),
    Open,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Timing {
    pub grant: u64,
    pub sample: SampleAt,
    pub effect: Option<u64>,
    pub end: Option<u64>,
}

impl Timing {
    /// Whether the effect precedes any outstanding sample or shares its edge.
    #[must_use]
    pub const fn result_first(self) -> bool {
        match (self.effect, self.sample) {
            (Some(effect), SampleAt::At(sample)) => effect <= sample,
            (Some(_), SampleAt::None) => true,
            _ => false,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Cycle {
    pub grant: u64,
    pub sample: SampleAt,
    pub effect: u64,
    pub end: u64,
    /// The value read. With [`CycleStatus::BusError`] the processor defines
    /// it, and one that does not say so ignores it. For the SCC68070, bit 0 is
    /// set if its MMU raised the error, and the rest is 0.
    pub data: u32,
    pub status: CycleStatus,
}

/// What `Bus::cycle` returns (ADR-0002 §4.2). `Done`: complete, and the
/// record is idle. `Granted`: the bus is occupied from `grant` and the
/// target is unchanged; call `finish`. `Posted`: published, with nothing
/// occupied, applied or charged.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Access {
    Done(Cycle),
    Granted(Timing),
    Posted,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Finish {
    Done(Cycle),
    Pending,
}

/// What a wait loop does at an address in each pass ([`Bus::holds_until`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Hold {
    /// Read it.
    Read,
    /// Read it once, add a constant and write it back once.
    Count,
}

/// The composition's bus as one master sees it (ADR-0002 §4.2).
///
/// Units: every edge here and in `Timing`, `Cycle`, `Limit` and
/// `Master::now` is an absolute edge count of the master's clock domain (a
/// tick on the Mega Drive side), always on that master's own clock grid.
/// `charge` counts clocks: a core advances by the clocks it returns times
/// its `ClockDef::period`.
pub trait Bus<T = Time> {
    /// Enable richer ARM7TDMI observations on the shared GBA debug path.
    fn wants_arm_debug(&self) -> bool {
        false
    }

    fn arm_debug(&mut self, _at: u64, _event: arm::ArmDebugEvent) {}

    /// Request committed ARM software-interrupt observations.
    fn wants_arm_swi(&self) -> bool {
        false
    }

    /// A condition-passing ARM SWI at exception entry, before changing modes.
    fn arm_swi(&mut self, _commit: u64, _pc: u32, _opcode: u32, _args: [u32; 4], _r12: u32) {}

    /// A guest instruction retired normally, at its instruction boundary.
    fn instruction_retired(&mut self, _at: u64) {}

    /// Enable the ARM60 unaligned word-load observation.
    const ARM60_ROTATION: bool = false;

    /// A successful LDR or word SWP rotated the aligned value.
    fn arm60_rotation(&mut self, _at: u64, _pc: u32, _address: u32, _value: u32) {}
    /// Whether `probe` does anything. Every hook site in a core is
    /// `if B::OBSERVED { bus.probe(&..) }` (ADR-0004 §9).
    const OBSERVED: bool = false;

    /// Record one spent stop point. Implementations that do not collect
    /// execution counters compile the call sites away.
    const COUNT_STEPS: bool = false;
    /// Keep a future retirement receipt for attachment without a probe observer.
    const BOUNDARY_RECEIPTS: bool = false;
    /// Before/After/AddressError can change the horizon only when subscribed.
    const ACCESS_PROBES: bool = Self::OBSERVED;
    /// Include the result status in completed bus probes.
    const ACCESS_PROBE_STATUS: bool = false;
    /// Report a data read that an on-chip cache answers without a bus cycle.
    const CACHED_READS: bool = false;
    /// Such a read, as the [`ProbeEvent::After`] a bus cycle would give.
    fn cached_read(&mut self, _: &ProbeEvent) {}
    /// Logical execution and operand observations, independent of watchpoints.
    const SH2_TRACE: bool = false;
    fn sh2_origin(&mut self, _master: u8, _build: impl FnOnce() -> observe::Sh2Origin) {}
    fn sh2_trace(&mut self, _master: u8, _build: impl FnOnce() -> observe::Sh2TraceEvent) {}
    /// An observed adapter opts in only with its observer's static physical
    /// evidence gate. Forward the runtime gate too, independently of tracing.
    const DECODE_EVIDENCE: bool = false;
    fn wants_decode_evidence(&self) -> bool {
        false
    }
    /// Sequence of the Z80 result just delivered through cycle or finish.
    fn decode_sequence(&self) -> Option<u32> {
        None
    }
    fn decode_evidence(&mut self, _event: observe::DecodeEvent) {}
    const INSTRUCTION_BYTES: bool = Self::DECODE_EVIDENCE;
    const MD_RAM_WRITES: bool = false;
    fn md_ram_write(&mut self, _: MdRamWrite) {}
    const STACK_BOUNDARIES: bool = false;
    fn stack_boundary(&mut self, _: observe::StackBoundary) {}
    const RULE_REGISTERS: bool = false;
    fn wants_pc_registers(&self, _master: u8, _pc: u32) -> bool {
        false
    }
    fn pc_registers(&mut self, _: observe::RegisterSample) {}
    /// The ordinary register sample carries only the active A7. Adapters
    /// that also need the inactive stack can consume both at the same edge.
    fn m68k_pc_registers(&mut self, sample: observe::RegisterSample, _usp: u32, _ssp: u32) {
        self.pc_registers(sample);
    }
    fn instruction_bytes(&mut self, address: u32, bytes: &[u8]) {
        self.associate_decode(address, bytes);
    }
    /// For 68000/Z80 adapters also overriding `instruction_bytes` for trace,
    /// call this alongside the trace callback with both subscriptions armed
    /// independently. A missing result sequence cannot qualify a data read.
    fn associate_decode(&mut self, address: u32, bytes: &[u8]) {
        if Self::OBSERVED && Self::DECODE_EVIDENCE && self.wants_decode_evidence() {
            match *bytes {
                [hi, lo] => self.decode_evidence(observe::DecodeEvent::M68kWord {
                    address,
                    word: u16::from_be_bytes([hi, lo]),
                }),
                [value] => {
                    if let Some(seq) = self.decode_sequence() {
                        self.decode_evidence(observe::DecodeEvent::Z80Byte {
                            seq,
                            address,
                            value,
                        });
                    }
                }
                _ => {}
            }
        }
    }
    fn step(&mut self) {}
    /// Timestamped observation on the normal (including folded) execution path.
    /// Unlike `COUNT_STEPS` this does not request individually dispatched steps.
    fn phase_step(&mut self, _: u64) {}

    /// Set ARM's live execution context before the leading fetch. A board
    /// can use the architectural PC for BIOS protection and the executing
    /// address for attribution, including on an interrupt's discarded fetch.
    fn arm_execute(&mut self, _master: MasterId, _at: u64, _execute: u32, _pc: u32) {}

    /// Trace a nominal ARM internal clock alongside any concurrent DMA.
    /// This carries the CPU's broadcast pins without a memory access.
    fn arm_internal(&mut self, _master: MasterId, _at: u64, _work: arm::ArmInternalWork) {}

    /// Starts one access, or returns where its record stands. Calling
    /// again with the same `seq` never starts a second cycle. The result
    /// is inline if the grant and effect are legal at the call, even if
    /// occupancy continues beyond the bound.
    fn cycle(&mut self, req: &StampedCycle<T>) -> Access;
    /// SH cache-line reads can capture all four longs on the initial beat.
    fn fill_cycle(&mut self, req: &StampedCycle<T>, _beat: Option<u8>) -> Access {
        self.cycle(req)
    }
    /// Retires the record and returns the result as soon as the effect
    /// has been applied, regardless of the bound or the cycle's end.
    /// Call whenever a closed result is the next phase, including at or
    /// after the caller’s bound. Take any earlier sample and decide any
    /// due asynchronous capture first. The result carries any sample still
    /// owed. An early `Pending` leaves the record and all streams intact.
    fn finish(&mut self, master: MasterId, seq: u32) -> Finish;
    /// Accepts a reset at `at`, revokes the calling master's transaction,
    /// releases its holds and returns its pins to their reset levels.
    /// Returns the later of `at` and any committed occupancy (ADR-0007 §5).
    fn abandon(&mut self, master: MasterId, at: u64) -> u64;

    /// Records the caller's decision to dismiss the reset capture at `at`.
    /// Its release must already have been captured.
    /// The transaction, holds, occupancy and pins are unaffected.
    fn dismiss(&mut self, master: MasterId, at: u64);

    /// Commits the caller's exit from reset at the later of its free edge
    /// and the release capture (ADR-0007 §5).
    fn exit_reset(&mut self, _master: MasterId, _at: u64) {}

    /// Whether this retry token already has a grant or an unretired result.
    /// The query cannot publish, grant, ready or consume a transaction.
    fn granted(&self, master: MasterId, seq: u32) -> bool;
    /// The calling master’s exclusive start, sample and decision bound.
    /// The bus gates closed results through `finish` (ADR-0008 §4).
    /// A bus call may lower this bound, so the core reads it again after each.
    fn until(&self) -> u64;
    /// Internal work of the calling master: nominal clocks in, scaled
    /// clocks out, at least one (ADR-0002 §9). A core never charges a bus
    /// cycle; the composition debits that once, at grant.
    fn charge(&mut self, nominal: u16) -> u32;
    /// Permit a counted pre-phase and start in one dispatch. Both steps
    /// retain their own budget, probes, and counter updates.
    fn fold_start(&self) -> bool {
        false
    }

    /// An ordinary call only needs boundary receipts that outlive its horizon.
    fn boundary_horizon(&self) -> u64 {
        u64::MAX
    }

    /// For how long the accesses of a wait loop repeat. `at` is the time of
    /// the asking master, `addr` the physical address and `hold` what the loop
    /// does there. The question has no effect. The default refuses, and a
    /// wrapper of another bus has to forward the call.
    ///
    /// An answer above `at` promises all of this from `at` until that edge, on
    /// condition that the master makes no accesses but those it asks about:
    ///
    /// - [`Hold::Read`]: a read returns the same value and changes nothing.
    /// - [`Hold::Count`]: `addr` is plain memory that no other master reads
    ///   or writes. The value of a write changes nothing else.
    /// - The bus is free at `at`, with the idle clocks after the last access
    ///   counted, and no other master takes it.
    /// - Accesses at the same distances from each other take the same time
    ///   wherever they start. A phase such as a refresh ends the promise.
    /// - `charge` returns its argument.
    ///
    /// Answer 0 for a mirror, so that two addresses with an answer are two
    /// places.
    fn holds_until(&self, _at: u64, _addr: u32, _size: Size, _hold: Hold) -> u64 {
        0
    }

    /// Handle a CPU boundary. Accepted history can outlive an ordinary call
    /// even when the bus has no observer.
    fn boundary(&mut self, master: MasterId, at: u64, handler_pc: Option<u32>, commit: u64) {
        if at > self.boundary_horizon() {
            self.retain_boundary(master, at, handler_pc);
        }
        if Self::OBSERVED {
            let event = match handler_pc {
                Some(pc) => ProbeEvent::HandlerEntry { master, pc, at },
                None => ProbeEvent::InsnEnd { master, at },
            };
            self.probe_boundary(&event, commit);
        }
    }

    fn retain_boundary(&mut self, _master: MasterId, _at: u64, _handler_pc: Option<u32>) {}

    /// Track the acceptance associated with a later handler receipt.
    fn interrupt_at(&mut self, _accepted: Option<u64>) {}

    /// Record the level latched by the accepting CPU, even if the input
    /// changed after polling. Other buses only need the acceptance edge.
    fn interrupt_accepted(&mut self, at: u64, _level: u8) {
        self.interrupt_at(Some(at));
    }

    /// The Z80 entered the NMI path for the edge sampled at `sample`.
    /// Separate from maskable interrupt acceptance and reset bookkeeping.
    fn z80_nmi_accepted(&mut self, _sample: u64, _edge: u64) {}

    /// The master committed a micro-operation at this edge. Subsequent
    /// probes at the same edge must include the commit in their stop cut.
    fn committed(&mut self, _at: u64) {}

    /// Deliver a completed bus probe. Boards can opt into the bus outcome.
    fn completed_probe(&mut self, event: ProbeEvent, _: CycleStatus) {
        if Self::OBSERVED {
            self.probe(&event);
        }
    }

    /// An observation hook. It cannot change the machine.
    fn probe(&mut self, _event: &ProbeEvent) {}

    /// Report the acceptance edge of a reset and the edge at which its
    /// abandoned occupancy is free. The observer sees the decision edge.
    fn probe_reset(&mut self, master: MasterId, decision: u64, _free: u64) {
        if Self::OBSERVED {
            self.probe(&ProbeEvent::Accept {
                master,
                kind: InputKind::Reset,
                at: decision,
            });
        }
    }

    /// A boundary announced by its last commit. The next-phase edge in
    /// the event can coincide with the commit that makes it observable.
    fn probe_boundary(&mut self, event: &ProbeEvent, _commit: u64) {
        if Self::OBSERVED {
            self.probe(event);
        }
    }
}

/// How far one `run` may go: starts, samples and decisions before `until`, and at
/// most `steps` stop points (ADR-0007 §6). Each sample, accepted start,
/// deferred result, asynchronous decision and internal charge spends one
/// unit. An inline result shares its start's unit, and a commit shares
/// its last phase's unit. A refused phase spends nothing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Limit {
    pub until: u64,
    pub steps: u32,
}

/// Why `run` returned. `Blocked` is a `Posted` cycle or a due or open `finish` that is pending.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stop {
    Bound,
    Blocked,
    Dormant,
}

/// A CPU core, or any other source of bus cycles (ADR-0002 §5).
pub trait Master<T = Time> {
    /// One `Received` per input line: what a sample reads at any edge
    /// before the bound.
    /// Asynchronous lines use an `AsyncIn` read as a start.
    type Inputs;
    /// The edge of this master's next phase.
    fn now(&self) -> u64;
    /// Runs to the limit, stopping before every phase it may not execute.
    /// A refused early result returns `Bound` without spending a phase.
    /// Every return is a legal savestate point.
    fn run<B: Bus<T>>(&mut self, bus: &mut B, inputs: &Self::Inputs, limit: Limit) -> Stop;
    /// Dormant states only: the closed form of `edge - now` idle clocks.
    fn skip_to(&mut self, edge: u64);
}

/// Where a sample stands (ADR-0004 §2.3). It is machine state: a sample
/// that is `Taken` is never read again.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[repr(u8)]
pub enum SampleState {
    #[default]
    None = 0,
    Due = 1,
    Taken = 2,
}

pod_enum!(SampleState: u8 { None = 0, Due = 1, Taken = 2 });

/// One sample of a core's inputs: its state, its edge once that is known,
/// and what it read. `I` is the core's `Master::Inputs`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Sampled<I> {
    pub state: SampleState,
    pub edge: u64,
    pub seen: I,
}

pod_struct!([I: top_state::Pod] Sampled<I> {
    1 => state: SampleState, 2 => edge: u64, 3 => seen: I,
});

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InputKind {
    Interrupt,
    Reset,
    Dormant,
    Halted,
    Wake,
    CostChange,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProbeEvent {
    Insn {
        master: MasterId,
        pc: u32,
        at: u64,
    },
    /// Interrupt entry has completed, and the handler has yet to start.
    HandlerEntry {
        master: MasterId,
        pc: u32,
        at: u64,
    },
    /// The instruction and any synchronous exception have finished.
    InsnEnd {
        master: MasterId,
        at: u64,
    },
    Before {
        master: MasterId,
        addr: u32,
        kind: CycleKind,
        at: u64,
    },
    After {
        master: MasterId,
        addr: u32,
        size: Size,
        /// Originating instruction when known, before the CPU commits the result.
        pc: Option<u32>,
        /// Write payload or read result, right-justified as in the request.
        data: u32,
        kind: CycleKind,
        at: u64,
    },
    /// A 68000 word or long access to an odd address. No cycle starts
    /// (ADR-0004 §3.1), so this is the only place the access is visible:
    /// `attempted` is the request the core would have issued, and `clocks`
    /// what it charges for the faulted access.
    AddressError {
        attempted: CycleReq,
        clocks: u16,
    },
    Accept {
        master: MasterId,
        kind: InputKind,
        at: u64,
    },
    /// A completed MD transfer with its bus outcome.
    AfterWithStatus {
        master: MasterId,
        addr: u32,
        size: Size,
        pc: Option<u32>,
        data: u32,
        status: CycleStatus,
        kind: CycleKind,
        at: u64,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum DreqChannel {
    Dreq0,
    Dreq1,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AdapterObservation {
    BusRequest(bool),
    ResetPin(bool),
    RvHole,
    DreqReset,
    DreqMask,
    DreqStatus,
    DreqCount,
    DreqSignal,
    VdpWidth,
    VdpPhase,
    VdpLatch,
    VdpAccess,
    VdpTiming,
    PwmRegister,
    PwmTiming,
    PwmGain,
    DreqPin { channel: DreqChannel, level: bool },
    HighWindowRefresh { cm: bool },
    IrqLatch,
    VresCartridge,
    WatchdogReset,
    ShSaveLane,
    ShMinimumWait,
    Z80WriteLockup,
    Z80PostPsg { bank: u16 },
}

impl AdapterObservation {
    /// Repository path to the physical uncertainty behind this diagnostic.
    #[must_use]
    pub const fn ledger(self) -> &'static str {
        match self {
            Self::PwmRegister => "docs/unknowns/U-0204-x32-pwm-mono-status-byte-latch.md",
            Self::PwmTiming
            | Self::DreqPin {
                channel: DreqChannel::Dreq1,
                ..
            } => "docs/unknowns/U-0054-x32-pwm-exact-timing.md",
            Self::PwmGain => "docs/unknowns/U-0007-md-analog-audio-per-board.md",
            Self::VdpPhase => "docs/unknowns/U-0051-x32-pixel-switch-delay-h32-mixing.md",
            Self::VdpLatch => "docs/unknowns/U-0270-x32-vdp-register-latch-point.md",
            Self::VdpAccess => "docs/unknowns/U-0050-x32-framebuffer-access-fen-pen.md",
            Self::VdpTiming => "docs/unknowns/U-0055-x32-vdp-internals-framebuffer-timing.md",
            Self::IrqLatch => "docs/unknowns/U-0202-x32-irq-latch-hint-counter.md",
            Self::VresCartridge => "docs/unknowns/U-0320-x32-vres-straddling-rom-cycle.md",
            Self::DreqReset | Self::WatchdogReset => {
                "docs/unknowns/U-0205-x32-reset-domain-retention.md"
            }
            Self::BusRequest(_) => "docs/unknowns/U-0053-x32-z80-busreq-through-32x.md",
            Self::ResetPin(_) => "docs/unknowns/U-0322-x32-m68k-reset-instruction-pin.md",
            Self::DreqStatus => "docs/unknowns/U-0200-x32-sh2-dreq-status-bits.md",
            Self::DreqCount => "docs/unknowns/U-0203-x32-dreq-count-edge-abort.md",
            Self::DreqPin {
                channel: DreqChannel::Dreq0,
                ..
            }
            | Self::DreqSignal => "docs/unknowns/U-0056-x32-dreq-fifo-dmac-failure-conditions.md",
            Self::VdpWidth | Self::DreqMask | Self::RvHole => {
                "docs/unknowns/U-0201-x32-system-decode-masks-holes.md"
            }
            Self::HighWindowRefresh { .. } => "docs/unknowns/U-0323-x32-high-window-refresh.md",
            Self::ShSaveLane => "docs/unknowns/U-0262-md-32x-side-save-access.md",
            Self::ShMinimumWait => "docs/unknowns/U-0049-x32-bus-contention-exact-cycles.md",
            Self::Z80WriteLockup | Self::Z80PostPsg { .. } => {
                "docs/unknowns/U-0206-x32-z80-writes-adapter-windows.md"
            }
        }
    }
    /// Physical edge tracked by this observation in the unknowns ledger.
    #[must_use]
    pub const fn unknown(self) -> u16 {
        match self {
            Self::BusRequest(_) => 53,
            Self::ResetPin(_) => 322,
            Self::VdpWidth | Self::DreqMask | Self::RvHole => 201,
            Self::DreqCount => 203,
            Self::DreqStatus => 200,
            Self::DreqPin {
                channel: DreqChannel::Dreq0,
                ..
            }
            | Self::DreqSignal => 56,
            Self::HighWindowRefresh { .. } => 323,
            Self::VdpPhase => 51,
            Self::VdpLatch => 270,
            Self::VdpAccess => 50,
            Self::VdpTiming => 55,
            Self::IrqLatch => 202,
            Self::PwmRegister => 204,
            Self::PwmTiming
            | Self::DreqPin {
                channel: DreqChannel::Dreq1,
                ..
            } => 54,
            Self::PwmGain => 7,
            Self::VresCartridge => 320,
            Self::DreqReset | Self::WatchdogReset => 205,
            Self::ShSaveLane => 262,
            Self::ShMinimumWait => 49,
            Self::Z80WriteLockup | Self::Z80PostPsg { .. } => 206,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Event {
    Pce(pce_observe::PceObservation),
    PwmPulse {
        widths: [Option<u16>; 2],
        at: u64,
    },
    Adapter {
        /// Stop a strict run on this occurrence. All occurrences remain observable.
        strict: bool,
        observation: AdapterObservation,
        addr: u32,
        at: u64,
    },
    Cycle {
        seq: u32,
        target: TargetId,
        kind: CycleKind,
        addr: u32,
        data: u32,
        status: CycleStatus,
        request: u64,
        grant: u64,
        effect: u64,
        end: u64,
    },
    HostInput {
        port: u8,
        payload: [u8; 16],
        at: u64,
        order: u8,
    },
    VideoObservation {
        hacks: u16,
        dma_source_hazard: bool,
        copy_cd4_clear: bool,
        at: u64,
    },
    /// An enabled hardware hypothesis fired on the reporting master/seat.
    HardwareHypothesis {
        id: HackId,
        at: u64,
    },
    NgcdResponse {
        at: u64,
        packet: [u8; 10],
    },
    NgcdSector {
        at: u64,
        lba: u32,
    },
    NgcdAudioSector {
        at: u64,
        lba: u32,
    },
    NgcdCommunication {
        at: u64,
    },
    NgcdCdda {
        at: u64,
        lba: u32,
        pair: u16,
        sample: [i16; 2],
    },
    NgcdDmaRejected {
        at: u64,
        addresses: [u32; 2],
        fill: [u16; 2],
        count: u32,
        program: [u16; 9],
    },
    NgcdProtectionSubstitution {
        at: u64,
        reason: NgcdProtectionReason,
        disc: [u8; 32],
        lba: u32,
        request: u8,
    },
    NgcdProtectionEvidenceUnavailable {
        at: u64,
        layer: NgcdProtectionLayer,
        disc: [u8; 32],
        lba: u32,
        query: u8,
    },
    Seen {
        line: LineId,
        level: u8,
        edge_id: u64,
        at: u64,
    },
    Input {
        kind: InputKind,
        at: u64,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SourceId {
    Master(MasterId),
    Device(TargetId),
    Stage(LineId),
    Host,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Class {
    Sample,
    Change,
    Start,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Apply {
    pub source: SourceId,
    pub class: Class,
    pub at: Time,
    pub order: u8,
    pub addr: u32,
    pub written: u32,
    pub sampled: u32,
    pub status: CycleStatus,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Flow<R> {
    Continue,
    Stop(R),
}

/// One physical bus reservation made by a grant. A bridge can publish
/// two reservations with the same grant and different ends.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Reservation {
    pub master: MasterId,
    pub seq: u32,
    pub grant: Time,
    pub end: Option<Time>,
}

/// Independently reconstructable expansion audio sources, before final mixing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AudioStem {
    McdPcm,
    McdCdda,
}

/// A stand-alone MD RAM mutation, in the board's application order.
#[derive(Clone, Copy)]
pub struct MdRamWrite {
    pub master: MasterId,
    pub storage: MdRam,
    pub address: u32,
    pub offset: u16,
    /// Work RAM uses the 68000's upper/lower bits; Z80 RAM has one lane.
    pub lanes: u8,
    /// Right-justified byte or big-endian word payload.
    pub value: u16,
    pub at: Time,
}

#[derive(Clone, Copy)]
pub enum MdRam {
    Work,
    Sound,
}

/// Compile-time subscriptions to MD CPU bus probes.
pub mod bus_probes {
    pub const NONE: u8 = 0;
    pub const WRITE: u8 = 1;
    pub const READ: u8 = 2;
    pub const RMW_WRITE: u8 = 4;
    /// Before/address errors and all completed cycles, including fetches.
    pub const ALL: u8 = 8;
}

/// Physical VDP storage a FIFO pop or internal DMA beat writes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum VdpSpace {
    Vram,
    Cram,
    Vsram,
}

/// Which VDP DMA operation a telemetry event belongs to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum VdpDmaKind {
    Bus,
    Fill,
    Copy,
}

/// One opt-in VDP FIFO/DMA telemetry event (M4-1). Emitted only when the
/// observer chain compiles in `VDP_DMA_FIFO`; carries physical, lane-level
/// facts in application order. Host-only: never serialized.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum VdpFifoEvent {
    /// A word entered the FIFO. `master` is the CPU master for CPU writes
    /// (0 = 68000, 1 = Z80) and 2 for a bus-DMA beat. `source` is the bus
    /// source address for bus beats. `fifo_count` is the count after push.
    Enqueue {
        master: u8,
        source: Option<u32>,
        dest_space: Option<VdpSpace>,
        dest_address: u32,
        code: u8,
        value: u16,
        fifo_count: u8,
        at: Time,
    },
    /// A FIFO entry committed physically (one byte or one word).
    /// `entry_complete` is false for the first byte of a 64 KiB VRAM word.
    /// `space` is `None` for an invalid write or a suppressed VSRAM store:
    /// no byte changes, but the entry still retires in order.
    Pop {
        /// Live VDP register file immediately before this commit slot.
        registers: [u8; 24],
        space: Option<VdpSpace>,
        offset: u32,
        lanes: u8,
        value: u16,
        entry_complete: bool,
        fifo_count: u8,
        at: Time,
    },
    /// The one outstanding 68000-bus DMA word sampled its backing.
    DmaSample {
        address: u32,
        work_offset: Option<u16>,
        cart: [observe::MdCartByte; 2],
        at: Time,
    },
    /// A VRAM copy latched a byte, before its separate write slot.
    CopyRead { address: u32, offset: u32, at: Time },
    /// A DMA operation was armed by a command word.
    DmaStart {
        master: u8,
        kind: VdpDmaKind,
        source: u32,
        dest_space: Option<VdpSpace>,
        dest_address: u32,
        length_beats: u32,
        increment: u8,
        at: Time,
    },
    /// A DMA operation finished (`completed`) or was aborted/reset.
    DmaEnd {
        kind: VdpDmaKind,
        completed: bool,
        at: Time,
    },
    /// One internal fill/copy beat committed (or was suppressed past the
    /// populated VSRAM words, `suppressed`).
    InternalCommit {
        kind: VdpDmaKind,
        /// Live VDP register file immediately before this commit slot.
        registers: [u8; 24],
        space: Option<VdpSpace>,
        offset: u32,
        lanes: u8,
        value: u16,
        suppressed: bool,
        at: Time,
    },
    /// A CPU write waited on a full FIFO; `ticks` is the wait duration in
    /// master ticks from grant to the ready edge.
    FifoWait { master: u8, ticks: u64, at: Time },
    /// The bus-DMA hold on the 68000 bus was taken (`held`) or released.
    BusHold { held: bool, at: Time },
}

/// Why a master waited for a bus (M4-2). Host-only classification of a
/// `BusIrqEvent::Wait`; never serialized.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[repr(u8)]
pub enum BusWaitCategory {
    /// Blocked while VDP bus DMA held the main bus.
    DmaHold = 0,
    /// Z80 accesses to the `$8000-$FFFF` main-bus bank window, and the
    /// 68000 bank-stolen clocks those accesses impose.
    #[default]
    Z80Bank = 1,
    /// Blocked while `$A11100` BUSREQ held the Z80, or bridging to the
    /// sound bus behind it.
    BusReq = 2,
    /// A data-port write stalled on a full VDP FIFO.
    VdpFifo = 3,
    /// External/work DRAM refresh penalty added to a cycle.
    Refresh = 4,
    /// Remaining arbitration delay not attributed above.
    Arbitration = 5,
}

/// Which interrupt source asserted (M4-2).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum IrqSource {
    /// 68000 level 6 (VINT).
    M68kVint = 6,
    /// 68000 level 4 (HINT).
    M68kHint = 4,
    /// 68000 level 2 (EXT).
    M68kExt = 2,
    /// Z80 INT from the VDP.
    Z80Int = 1,
}

impl IrqSource {
    /// The 68000 IPL level for a main-CPU source, or 1 for the Z80.
    #[must_use]
    pub const fn level(self) -> u8 {
        self as u8
    }

    /// The source for a 68000 IPL transition level (6/4, otherwise EXT).
    #[must_use]
    pub const fn m68k(level: u8) -> Self {
        match level {
            6 => Self::M68kVint,
            4 => Self::M68kHint,
            _ => Self::M68kExt,
        }
    }
}

/// One opt-in bus-contention / IRQ-latency telemetry event (M4-2). Emitted
/// only when the observer chain compiles in `BUS_IRQ_TELEMETRY`; Play
/// erases every call site. Host-only: never serialized. Edges are master
/// ticks in the MD reference domain.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BusIrqEvent {
    /// Pre-grant waits span request to grant. FIFO waits span grant to
    /// ready. Refresh penalties are attributed at the grant edge.
    Wait {
        master: u8,
        category: BusWaitCategory,
        ticks: u64,
        request: u64,
        grant: u64,
        at: Time,
    },
    /// The VDP bus-DMA hold on the main bus was taken or released.
    DmaHold { held: bool, at: Time },
    /// `$A11100` BUSREQ asserted (Z80 halted) or was released.
    BusReq { asserted: bool, at: Time },
    /// Z80 bank-stolen clocks applied to 68000 execution, in master ticks.
    BankStolen { ticks: u64, at: Time },
    /// An interrupt line asserted. `masked` is the CPU mask sampled at the
    /// assertion edge (68000 `level <= SR` mask, or Z80 `!IFF1 || EI delay`).
    IrqAssert {
        source: IrqSource,
        level: u8,
        masked: bool,
        at: Time,
    },
    /// The CPU acknowledged the interrupt (its IACK/accept edge).
    IrqAck {
        source: IrqSource,
        level: u8,
        at: Time,
    },
    /// The line deasserted before acknowledgement.
    IrqDeassert {
        source: IrqSource,
        level: u8,
        at: Time,
    },
}

/// Bit meaning of the `sources` mask of [`NeoBusEvent::Ipl`]: which interrupt requests are
/// pending behind the level the 68000 sees. The meaning is the request's kind, not its level,
/// because the Neo Geo CD and the cartridge boards wire the same requests to different
/// levels (NGCD: vertical blank 1, CD 2, timer 3; cartridge: vertical blank 1, raster 2,
/// power-on 3).
pub mod neo_irq {
    /// The vertical-blank request of the LSPC.
    pub const VBLANK: u8 = 0x01;
    /// The raster (timer) request of the LSPC.
    pub const TIMER: u8 = 0x02;
    /// The cold power-on request. Cartridge boards only.
    pub const POWER_ON: u8 = 0x04;
    /// The CD drive communication request. Neo Geo CD only.
    pub const COMMUNICATION: u8 = 0x10;
    /// The CD decoder request. Neo Geo CD only.
    pub const DECODER: u8 = 0x20;
}

/// Why a master of a Neo Geo family board waited (T-NEO-DBG2).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum NeoWaitCause {
    /// The 68000 had a cycle parked while the program DMA held the main bus.
    DmaHold,
    /// The Z80 was held while the 68000 owned the sound bus (the sound-bus request latch).
    SoundBusHold,
}

/// Where a program DMA of a Neo Geo family board stores its words (T-NEO-DBG4).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum NeoDmaTarget {
    /// The 68000's program RAM.
    Program,
    /// The palette aperture, in the bank the board has selected.
    Palette,
    /// The sprite upload window.
    Sprite,
    /// The ADPCM sample upload window.
    Pcm,
    /// The fix layer upload window.
    Fix,
    /// The Z80's RAM upload window.
    SoundRam,
}

/// What a Neo Geo CD program DMA does with each of its iterations (T-NGCD-DMA). The
/// names follow the observable word flow, not the controller's microprogram.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum NeoDmaMode {
    /// One fill word per iteration.
    Fill,
    /// One program-RAM word, copied forward.
    Copy,
    /// One program-RAM word, stored byte-swapped and then as read.
    Expand,
    /// One decoder-buffer word, stored as read.
    DecoderCopy,
    /// One decoder-buffer word, stored as its high byte and then as read.
    DecoderExpand,
    /// The current destination address, as two words.
    AddressWords,
    /// The current destination address, as four byte-spread words.
    AddressBytes,
}

impl NeoDmaMode {
    /// Words stored per iteration.
    #[must_use]
    pub const fn stores(self) -> u8 {
        match self {
            Self::Fill | Self::Copy | Self::DecoderCopy => 1,
            Self::Expand | Self::DecoderExpand | Self::AddressWords => 2,
            Self::AddressBytes => 4,
        }
    }
}

/// Where a Neo Geo CD program DMA reads its words (T-NGCD-DMA).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NeoDmaSource {
    /// The controller makes the words (a fill operand or the destination address).
    Generated,
    /// Program RAM, from the programmed source address `address`.
    Memory { address: u32 },
    /// The CD decoder's buffer. `dac` is the buffer address the transfer starts at and
    /// `dbc` the byte count the decoder had armed, both as the decoder held them.
    Decoder { dac: u16, dbc: u16 },
}

/// How a Neo Geo CD program DMA start ended (T-NGCD-DMA).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NeoDmaOutcome {
    /// The words were stored and the 68000's bus is held until the release edge.
    Applied,
    /// A decoder-sourced program started while no decoder transfer was armed. Nothing
    /// was stored and the board is idle again.
    Unarmed,
    /// The first program word or an address did not resolve. Nothing was stored.
    Unsupported,
    /// The count was zero. Nothing was stored and the board stays busy.
    ZeroCount,
}

/// One opt-in bus and interrupt telemetry fact of a Neo Geo family board (T-NEO-DBG2).
///
/// Emitted only to an observer that compiles in [`Observer::NEO_BUS_TELEMETRY`] and
/// answers [`Observer::wants_neo_bus`]. Every fact is read from state the board has
/// already committed. Emitting one reads state and writes none, so Play, digests and
/// savestates are the same with or without an observer. Host-only: never serialized,
/// and never part of the `Debug` trace digest of [`Event`]. Edges are ticks of the
/// board's own grid. A board names the requests behind a level with [`neo_irq`] bits.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NeoBusEvent {
    /// A master's cycle waited from `request` until `grant`.
    Wait {
        master: MasterId,
        cause: NeoWaitCause,
        request: u64,
        grant: u64,
    },
    /// The Z80's bus was taken by the 68000 (`held`) or given back.
    SoundBus { held: bool, at: u64 },
    /// The interrupt level the 68000 sees changed to `level` (0 is none). `sources` is
    /// the [`neo_irq`] mask of requests pending at that edge.
    Ipl { level: u8, sources: u8, at: u64 },
    /// The 68000 ran an interrupt-acknowledge cycle for `level`. `vector` is the byte the
    /// board supplied, or `None` when no request was pending at that level.
    IrqAccept {
        level: u8,
        vector: Option<u8>,
        at: u64,
    },
    /// The 68000 wrote the sound command latch. `nmi` is whether that raised a Z80 NMI.
    CommandPost { value: u8, nmi: bool, at: u64 },
    /// The sound link raised an edge, including a late cartridge gate enable.
    NmiRaised { edge: u64, at: u64 },
    /// The Z80 accepted this NMI edge at an instruction boundary.
    NmiAccepted { edge: u64, sample: u64, at: u64 },
    /// An output strobe discarded the command without consuming it.
    CommandClear { port: u8, at: u64 },
    /// A slot switch or CD sound reset strobe restarted the sound CPU.
    SoundReset { enabled: bool, at: u64 },
    /// The Z80 read the sound command latch.
    CommandRead { value: u8, at: u64 },
    /// The Z80 wrote the reply latch.
    ReplyPost { value: u8, at: u64 },
    /// The 68000 read the reply latch.
    ReplyRead { value: u8, at: u64 },
    /// The Z80 enabled or disabled the command NMI.
    NmiGate { enabled: bool, at: u64 },
    /// The 68000 kicked the watchdog.
    WatchdogKick { at: u64 },
    /// The watchdog was armed or disarmed.
    WatchdogArm { armed: bool, at: u64 },
    /// The board was reset. A reset drops the interrupt level, the sound-bus request and
    /// both mailbox latches, so a collector closes what it holds open.
    Reset { cause: NeoResetCause, at: u64 },
    /// The 68000 wrote an LSPC port (T-NEO-DBG4). `port` is the byte offset inside the
    /// port window (`0` to `14`, even) and `value` the 16 bits the chip took.
    LspcWrite { port: u8, value: u16, at: u64 },
    /// The 68000 wrote the palette aperture (T-NEO-DBG4). `offset` is the byte offset
    /// inside the aperture. `lanes` is `0b11` when both halves are stored (a word, or
    /// a byte the board replicates) and `0b10` or `0b01` for the high or low byte
    /// of `value`.
    PaletteWrite {
        offset: u32,
        value: u16,
        lanes: u8,
        at: u64,
    },
    /// The Z80 wrote the sound chip (T-NEO-DBG4). `port` is the chip's address line pair
    /// (`0` to `3`).
    YmWrite { port: u8, value: u8, at: u64 },
    /// A program DMA programmed for `words` words into `target` (T-NEO-DBG4). `words` is
    /// the count the board was asked for (after the decoder's length limit); a transfer
    /// that laps its destination stores fewer. The transfer is applied at `at`; the
    /// 68000's bus stays held until `release`. `from_decoder` is
    /// whether the words came from the CD decoder's buffer.
    Dma {
        target: NeoDmaTarget,
        from_decoder: bool,
        words: u32,
        release: u64,
        at: u64,
    },
    /// The 68000 started a Neo Geo CD program DMA (T-NGCD-DMA). `programmed` is the count
    /// the guest wrote and `words` the count the transfer used after the decoder's length
    /// limit (0 when nothing was stored). `destination` is the address the first store
    /// goes to, as programmed. The transfer is applied at `at`; the 68000's bus stays held
    /// until `release` (equal to `at` when nothing was stored). `mode` and `target` are
    /// `None` when the first program word or the address did not resolve.
    CdDma {
        outcome: NeoDmaOutcome,
        mode: Option<NeoDmaMode>,
        target: Option<NeoDmaTarget>,
        source: NeoDmaSource,
        destination: u32,
        programmed: u32,
        words: u32,
        release: u64,
        at: u64,
    },
    /// The CD decoder published one sector into its buffer (T-NGCD-DMA). `position` is the
    /// buffer address of the sector's header, where the guest finds it through the decoder's
    /// pointer register. The 12 bytes before it are the sync pattern. `lba` counts from the
    /// first program sector for a Mode 1 data sector and is `None` for a CD-DA block.
    CdSectorBuffered {
        lba: Option<u32>,
        position: u16,
        at: u64,
    },
    /// The CD decoder took one data sector (`lba` counts from the first program sector)
    /// (T-NEO-DBG4). Neo Geo CD only.
    CdSector { lba: u32, at: u64 },
}

/// One sample byte the YM2610 of a Neo Geo board fetched (RE-NG-22b).
///
/// Emitted only to an observer that compiles in [`Observer::NEO_BUS_TELEMETRY`] and
/// answers [`Observer::wants_neo_pcm`]. The chip has already received the byte, so
/// this fact cannot change it. Host-only and never serialized, like [`NeoBusEvent`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NeoPcmRead {
    /// The ADPCM-A voice (0 to 5). `None` is the ADPCM-B voice.
    pub voice: Option<u8>,
    /// The 24-bit address on that engine's sample bus.
    pub address: u32,
    /// The physical store that supplied the byte, at the same offset. `None` when
    /// the address is past the end of the region and the board returned zero.
    pub store: Option<observe::StoreId>,
    /// The tick of the fetch. A register write or DMA at the same tick comes later.
    pub at: u64,
}

/// What reset a Neo Geo family board (T-NEO-DBG2).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NeoResetCause {
    /// The watchdog expired.
    Watchdog,
    /// The host asked for it.
    Host,
}

impl NeoBusEvent {
    /// The edge this fact belongs to: the grant edge of a wait.
    #[must_use]
    pub const fn at(&self) -> u64 {
        match *self {
            Self::Wait { grant, .. } => grant,
            Self::SoundBus { at, .. }
            | Self::Ipl { at, .. }
            | Self::IrqAccept { at, .. }
            | Self::CommandPost { at, .. }
            | Self::NmiRaised { at, .. }
            | Self::NmiAccepted { at, .. }
            | Self::SoundReset { at, .. }
            | Self::CommandClear { at, .. }
            | Self::CommandRead { at, .. }
            | Self::ReplyPost { at, .. }
            | Self::ReplyRead { at, .. }
            | Self::NmiGate { at, .. }
            | Self::WatchdogKick { at }
            | Self::WatchdogArm { at, .. }
            | Self::Reset { at, .. }
            | Self::CdDma { at, .. }
            | Self::CdSectorBuffered { at, .. }
            | Self::LspcWrite { at, .. }
            | Self::PaletteWrite { at, .. }
            | Self::YmWrite { at, .. }
            | Self::Dma { at, .. }
            | Self::CdSector { at, .. } => at,
        }
    }

    /// Whether the "Bus / IRQ" collector folds this fact (T-NEO-DBG2). An observer that
    /// serves only the event viewer need not keep the rest.
    #[must_use]
    pub const fn feeds_bus(&self) -> bool {
        !matches!(
            self,
            Self::NmiRaised { .. }
                | Self::NmiAccepted { .. }
                | Self::SoundReset { .. }
                | Self::CommandClear { .. }
                | Self::LspcWrite { .. }
                | Self::PaletteWrite { .. }
                | Self::YmWrite { .. }
                | Self::Dma { .. }
                | Self::CdSector { .. }
        )
    }

    /// Whether the line × dot event viewer shows this fact (T-NEO-DBG4). Waits, the
    /// sound-bus request, the NMI gate and the watchdog are the bus panel's, and so are the
    /// CD DMA provenance and the decoder's buffer positions (T-NGCD-DMA): the viewer has the
    /// `Dma` and `CdSector` facts for those.
    #[must_use]
    pub const fn feeds_events(&self) -> bool {
        !matches!(
            self,
            Self::NmiRaised { .. }
                | Self::NmiAccepted { .. }
                | Self::SoundReset { .. }
                | Self::CommandClear { .. }
                | Self::Wait { .. }
                | Self::SoundBus { .. }
                | Self::NmiGate { .. }
                | Self::WatchdogKick { .. }
                | Self::WatchdogArm { .. }
                | Self::CdDma { .. }
                | Self::CdSectorBuffered { .. }
        )
    }
}

/// The storage behind one bus cycle of a single-CPU board, in the board's own numbering
/// of `space`. `bank` is the cartridge bank the byte belongs to, or zero.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct CycleBacking {
    pub space: u8,
    pub offset: u32,
    pub bank: u16,
}

/// A fact about a bus cycle that the bus does not show, known to the chip or the board.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CycleFact {
    /// The cycle reads the Atari 2600 RIOT's INTIM in the cycle where the counter wraps
    /// from `$00` to `$FF`.
    TimerWrap,
    /// The cycle changed which cartridge banks are mapped.
    BankSwitch,
}

/// What a bus cycle of a single-CPU board does for its instruction.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CycleRole {
    /// The opcode fetch.
    Opcode,
    /// An operand byte, in instruction order.
    Operand,
    /// A data or stack access the program asked for, or a vector read.
    Data,
    /// A dummy cycle, which the bus sees and the program does not ask for.
    Dummy,
}

/// A borrowed view of the V810 at a PC-FX probe site. Peeks sample the same
/// scheduler edge as the event and leave device state untouched.
pub struct PcfxProbeContext<'a> {
    pub pc: u32,
    pub registers: &'a [u32; 32],
    pub system_register: &'a dyn Fn(u8) -> u32,
    pub peek: &'a dyn Fn(bool, u32) -> Option<u8>,
    pub size: Option<Size>,
    pub value: Option<u32>,
}

/// Decoded PC-FX target classes, including memory aliases of device ports.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub enum PcfxBusRegion {
    Dram,
    DramHole,
    Bios,
    InternalBackup,
    FxBmp,
    ChipIo,
    ControlIo,
    UnmappedIo,
    ApertureRead,
    ApertureWrite,
    Expansion,
    Open,
}

/// A completed V810 instruction, including the actual words used by the CPU.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PcfxRetirement {
    pub pc: u32,
    pub next_pc: u32,
    pub first: u16,
    pub extension: Option<u16>,
    pub sp: u32,
    pub at: Time,
    /// Physical byte addresses of the opcode and extension, when requested.
    /// Undriven lanes and device registers have no backing.
    pub backing: [Option<(PcfxBusRegion, u32)>; 4],
}

/// Byte-addressable PC-FX storage writable on the console.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PcfxStorage {
    Dram,
    InternalBackup,
    FxBmp,
}

/// A completed physical write, including a split bus beat or the low byte
/// written to a backup cell. `pc` is absent for timed host writes.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PcfxStorageWrite {
    pub storage: PcfxStorage,
    pub offset: u32,
    pub size: Size,
    pub value: u32,
    pub pc: Option<u32>,
    pub at: Time,
}

pub trait Observer {
    type Reason;
    const ENABLED: bool;
    /// Subscribe to PC Engine architectural context for CPU probes.
    const PCE_DEBUG: bool = false;

    /// Request backing storage on PC Engine instruction-start samples.
    fn wants_pce_instruction_storage(&self) -> bool {
        false
    }

    /// Called immediately before the corresponding generic probe. The borrowed
    /// reader exposes driven storage at that phase without issuing a bus cycle.
    fn pce_debug(
        &mut self,
        _: &ProbeEvent,
        _: pce_observe::CpuSample,
        _: Option<pce_observe::AccessSample>,
        _: &dyn Fn(bool, u32) -> Option<u8>,
    ) {
    }

    /// Subscribe to facts from retained PCE execution, including timing
    /// boundaries. Provisional stop discovery and endpoint ties are excluded.
    const PCE_CAPTURE: bool = false;
    fn wants_pce_capture(&self) -> bool {
        false
    }
    fn wants_pce_detail(&self, _: pce_observe::CaptureDetail) -> bool {
        self.wants_pce_capture()
    }
    fn pce_capture(&mut self, _: u8, _: pce_observe::PceObservation) {}

    /// Subscribe to 3DO system telemetry. Default off for existing observers.
    const TDO_SYSTEM: bool = false;
    fn tdo_system(&mut self, _: tdo_observe::TdoRasterStamp, _: tdo_observe::TdoSystemEvent) {}

    /// Whether this observer consumes VDP FIFO/DMA telemetry events
    /// (`md_vdp_fifo`). Default false: Play and shipping observers pay
    /// nothing and the deferred quiet-dot batching is preserved.
    const VDP_DMA_FIFO: bool = false;
    /// Runtime gate paired with [`Self::VDP_DMA_FIFO`]: lets the shared debug
    /// observer share one MD scheduler instantiation while skipping per-dot
    /// FIFO diffing when no DMA/FIFO collector is active.
    fn wants_vdp_fifo(&self) -> bool {
        Self::VDP_DMA_FIFO
    }
    fn md_vdp_fifo(&self, _event: VdpFifoEvent) {}
    /// Whether this observer consumes bus-contention/IRQ telemetry events
    /// (`md_bus_irq`, M4-2). Default false: Play erases every call site.
    const BUS_IRQ_TELEMETRY: bool = false;
    fn wants_bus_irq(&self) -> bool {
        Self::BUS_IRQ_TELEMETRY
    }
    fn md_bus_irq(&self, _event: BusIrqEvent) {}
    /// Whether this observer consumes the Neo Geo family bus and interrupt telemetry
    /// (`neo_bus`, T-NEO-DBG2). Default false: Play and shipping observers pay nothing and
    /// the board never reads the state behind a fact.
    const NEO_BUS_TELEMETRY: bool = false;
    /// Runtime gate paired with [`Self::NEO_BUS_TELEMETRY`]: false until the debugger
    /// turns the panel on.
    fn wants_neo_bus(&self) -> bool {
        false
    }
    fn neo_bus(&mut self, _event: NeoBusEvent) {}
    /// Also observe command edge IDs and acceptance by the Z80.
    fn wants_neo_sound(&self) -> bool {
        false
    }
    /// Observe each sample byte the YM2610 fetches (RE-NG-22b). Paired with
    /// [`Self::NEO_BUS_TELEMETRY`]; while false the board services the chip on
    /// its own bus, with no wrapper around it.
    fn wants_neo_pcm(&self) -> bool {
        false
    }
    fn neo_pcm_read(&mut self, _read: NeoPcmRead) {}
    /// Neo Geo instruction sample, immediately before the corresponding
    /// probe. Only conditional rules need to materialize the peer and mapper.
    fn neo_pc_registers(
        &mut self,
        sample: observe::RegisterSample,
        _context: impl FnOnce() -> observe::NeoPcContext,
    ) {
        self.md_registers(Some(sample));
    }
    /// Immediately precedes the matching After probe. Materialize the
    /// passive board sample only for a candidate conditional data watch.
    fn neo_access_registers(
        &mut self,
        _event: &ProbeEvent,
        _context: impl FnOnce() -> observe::NeoPcContext,
    ) {
    }

    /// Under the physical evidence gate, sample the LSPC address before
    /// the port increments it and report only a committed word.
    fn wants_neo_writers(&self) -> bool {
        false
    }
    fn neo_vram_write(&mut self, _at: Time, _address: u16, _value: u16) {}
    /// After rendering, before coincident bus effects.
    fn neo_video_line(&mut self, _at: Time, _line: observe::neo_video::NeoVideoLine) {}
    /// A video-only subscriber can skip receipts for unrelated CD transfers.
    fn wants_ngcd_dma(&self, _target: NeoDmaTarget) -> bool {
        true
    }
    /// Compile-time gate for stand-alone MD sprite and raster observations.
    const VDP_RASTER: bool = false;
    fn wants_vdp_raster(&self) -> bool {
        Self::VDP_RASTER
    }
    fn md_vdp_raster(&self, _event: av::md_raster::MdRasterEvent) {}
    /// Whether this observer composes MD layers for presentation. It needs
    /// [`Self::VDP_DMA_FIFO`] too, since both share the scalar dot path.
    /// Default false: Play erases every call site.
    const VDP_LAYERS: bool = false;
    fn md_vdp_layer(&self, _event: av::md_layers::MdLayerEvent<'_>) {}
    /// Whether this observer follows Mega CD graphics operations.
    const MCD_STAMPS: bool = false;
    fn mcd_stamp(&mut self, _job: av::md_layers::StampJob<'_>) {}
    /// Whether this observer consumes the draw list of a machine that draws
    /// primitives into a framebuffer (ADR-0044). Default false: every
    /// producer erases its records, so Play has no draw-list code.
    const DRAW_LIST: bool = false;
    fn draw(&mut self, _record: av::draw::DrawRecord) {}
    /// The display read `codes` for a raster line. Same subscription as
    /// [`Self::draw`].
    fn scan(&mut self, _scan: av::draw::Scan, _codes: &[u8]) {}
    /// Whether this observer consumes the per-cycle bus streams
    /// (`event`/`apply`/`reserve`). Observers that only match CPU probes
    /// set this to `false` so the scheduler can skip constructing bus
    /// records and keep the deferred quiet-dot VDP batching. The default
    /// keeps every existing stream unchanged.
    const BUS_STREAMS: bool = true;
    /// MD CPU bus subscription from [`bus_probes`].
    const BUS_PROBES: u8 = bus_probes::ALL;
    /// Whether this observer wants the SH-2 data accesses that no bus event
    /// shows, as [`ProbeEvent::After`]: reads that the cache answers on the
    /// serial driver, and every data access on the turn interpreter, which has
    /// no bus events. Default false: other observers keep the stream they had,
    /// and no code is generated.
    const SH2_DATA: bool = false;
    /// Logical SH-2 trace. Check both gates before sampling the CPU latches.
    const SH2_TRACE: bool = false;
    fn wants_sh2_trace(&self, _master: u8) -> bool {
        Self::SH2_TRACE
    }
    fn sh2_trace(&mut self, _event: observe::Sh2TraceEvent) {}
    /// Observe the resulting selects, including changes made by a filtered CPU.
    const MD_LATCHES: bool = false;
    fn md_latches(&mut self, _: observe::MdLatches) {}

    /// Opt in to SSP1601 instruction probes in a stoppable MD pass.
    fn wants_svp_probes(&self) -> bool {
        false
    }
    const MD_RAM_WRITES: bool = false;
    fn md_ram_write(&mut self, _: MdRamWrite) {}
    const STACK_BOUNDARIES: bool = false;
    fn md_stack(&mut self, _: u8, _: observe::StackBoundary, _: u16) {}
    const MD_EVENTS: bool = false;
    const RULE_EVENTS: bool = false;
    const MD_BYTES: bool = Self::MD_EVENTS;
    fn wants_pc_registers(&self, _master: u8, _pc: u32) -> bool {
        false
    }
    fn md_registers(&mut self, _: Option<observe::RegisterSample>) {}
    /// Fold transient matches in semantic order. Return the exclusive retained
    /// horizon, and supply all event stops tied there. A shorter horizon
    /// without a stop requests another batch in the same host command.
    fn md_finish(
        &mut self,
        _from: Time,
        until: Time,
        _stop: impl FnMut(u16, Time, u64, u16, Self::Reason),
    ) -> Time {
        until
    }

    /// Whether this observer captures the standalone Lynx monitor's held audio levels.
    fn wants_lynx_audio(&self) -> bool {
        false
    }

    /// Held source level at an exact domain edge. Rewindable observers roll
    /// back these callbacks with the rest of their speculative output.
    fn audio_stem(&mut self, _stem: AudioStem, _at: Time, _level: [i16; 2]) {}
    fn md_fact(&self, _: observe::ObservationFact) {}
    /// Match a future handler already announced before this command.
    fn md_announced_handler(&self, _: &observe::ObservationFact) {}
    fn md_instruction(&self, _: u8, _: observe::InstructionStart) {}
    fn md_bytes(&self, _: u8, _: u32, _: &[u8]) {}
    /// Whether this observer wants the register file of a 6502-family CPU as each
    /// instruction starts. Off, the board never builds it.
    const CPU_REGISTERS: bool = false;
    /// `[pc, a, x, y, s, p]` of master `master`, with the registers the instruction at
    /// `pc` will see. Delivered just before its `ProbeEvent::Insn`.
    fn cpu_registers(&mut self, _master: MasterId, _pc: u32, _registers: [u16; 6]) {}
    /// Qualified cycles and instruction fragments (ADR-0084). Independent of
    /// single-CPU backing, MD stack boundaries and stop requests.
    const PHYSICAL_EVIDENCE: bool = false;
    fn wants_physical_evidence(&self) -> bool {
        Self::PHYSICAL_EVIDENCE
    }
    /// Stage in the observer's rewindable journal. Only the retained pass
    /// may publish. Producers call [`observe::emit_evidence`] for both gates.
    fn record_evidence(&mut self, _record: &observe::EvidenceRecord) {}
    /// Optional selector metadata immediately before a fetch's first fragment.
    fn physical_fetch_window(&mut self, _window: observe::FetchWindow) {}
    /// A complete effect, including masked lanes, for queue-aware observers.
    /// The caller checks both physical evidence gates before resolving it.
    fn physical_cycle(&mut self, seq: u32, parts: &[observe::EvidenceRecord]) {
        for part in parts {
            self.record_evidence(part);
        }
        self.physical_cycle_end(seq);
    }
    /// End of a sampled transfer after all its physical fragments, for
    /// adapters joining a later decode to this transaction.
    fn physical_cycle_end(&mut self, _seq: u32) {}
    /// A cycle-only subscriber needs no CPU decode callbacks.
    fn wants_physical_decode(&self) -> bool {
        false
    }
    /// Consumption on a CPU port whose bus effect precedes decode.
    fn physical_decode(&mut self, _at: Time, _event: observe::DecodeEvent) {}
    /// One NGCD DMA iteration. Each accepted fragment has a physical and
    /// logical source if copied. The first surviving iteration reports any
    /// overwritten prefix in words. A lost source means the sampled word
    /// was last written in that prefix. Gated like physical evidence.
    fn ngcd_dma(
        &mut self,
        parts: &[observe::EvidenceRecord],
        _sources: &[Option<(observe::PhysicalSpan, u64)>],
        _skipped: u64,
        _source_lost: bool,
    ) {
        for part in parts {
            self.record_evidence(part);
        }
    }
    /// Borrow program RAM at a requested NGCD 68000 instruction start.
    /// The slice is physical storage, with no vector overlay or port reads.
    fn ngcd_program(&mut self, _pc: u32, _a0: u32, _program: &[u8]) {}
    /// NGCD decoder buffer publication (header position and optional data
    /// LBA), or a full buffer clear. Gated like physical evidence.
    fn ngcd_buffer(&mut self, _at: Time, _sector: Option<(u16, Option<u32>)>) {}
    /// MD composition inputs, gated like physical evidence. The collector
    /// assigns event keys and joins queue receipts under its rewind mark.
    fn md_origin(&mut self, _: observe::MdOrigin) {}
    /// Track committed Word RAM writes independently of CPU coverage.
    fn wants_mcd_writers(&self) -> bool {
        false
    }
    /// Mega CD Word RAM after arbitration and pixel priority.
    fn mcd_word(&mut self, _: &observe::mcd::WordAccess) {}
    /// Enables the Mega CD CDC ring stream ([`Observer::mcd_cdc`]).
    fn wants_mcd_cdc(&self) -> bool {
        false
    }
    /// Observed passes rewind this stream along with the rest of the observer.
    fn mcd_cdc(&mut self, _: &observe::mcd::CdcEvent) {}
    /// The cartridge 32X also observes host RAM and the adapter ports.
    const MARS_ORIGINS: bool = false;
    fn sh2_origin(&mut self, _: u8, _: observe::Sh2Origin) {}
    fn mars_video(&mut self, _: &CycleReq, _: [observe::MdCartByte; 2]) {}
    /// Independent of CDL. Only the cartridge debugger enables this path.
    const MARS_TRANSFERS: bool = false;
    fn wants_mars_transfers(&self) -> bool {
        false
    }
    fn mars_transfer(&mut self, _: observe::MarsTransfer) {}
    fn mars_fill(&mut self, _: observe::MarsFill) {}

    /// Whether this observer wants the storage behind each bus cycle of a board that
    /// can say (`cycle_backing`). Default off, so Play and shipping observers pay nothing.
    const CYCLE_BACKING: bool = false;
    /// Runtime gate paired with [`Self::CYCLE_BACKING`].
    fn wants_backing(&self) -> bool {
        Self::CYCLE_BACKING
    }
    /// What a bus cycle was for and the storage it touched, delivered just before its
    /// `ProbeEvent::After`. `None` where nothing backs the address, such as a device
    /// register.
    fn cycle_backing(
        &mut self,
        _master: MasterId,
        _role: CycleRole,
        _backing: Option<CycleBacking>,
    ) {
    }
    /// Whether to sample the passive Atari Lynx guest diagnostic stream.
    fn wants_lynx_guest_facts(&self) -> bool {
        false
    }
    /// Whether this observer wants the facts about a bus cycle that no bus signal shows
    /// (`cycle_fact`). Default off, so Play and shipping observers pay nothing.
    const CYCLE_FACTS: bool = false;
    /// Runtime gate paired with [`Self::CYCLE_FACTS`].
    fn wants_cycle_facts(&self) -> bool {
        Self::CYCLE_FACTS
    }
    /// A fact about the bus cycle that follows (its `cycle_backing`, then its
    /// `ProbeEvent::After`).
    fn cycle_fact(&mut self, _master: MasterId, _fact: CycleFact) {}
    /// Optional PC-FX device-edge rule, evaluated after the application.
    fn pcfx_application(&mut self, _: ResourceId, _: &Apply) -> Flow<Self::Reason> {
        Flow::Continue
    }
    /// Enables the passive PC-FX field-event stream.
    fn wants_pcfx_events(&self) -> bool {
        false
    }
    /// Observed passes rewind this stream along with the rest of the observer.
    fn pcfx_event(&mut self, _: pcfx_events::PcfxEvent) {}
    fn wants_pcfx_probe_context(&self) -> bool {
        false
    }
    /// Delivered immediately before the corresponding `probe` callback.
    fn pcfx_probe_context(&mut self, _: &ProbeEvent, _: PcfxProbeContext<'_>) {}
    /// Delivered immediately before the corresponding `InsnEnd` probe.
    fn pcfx_retired(&mut self, _: PcfxRetirement) {}
    fn wants_pcfx_bus_detail(&self) -> bool {
        false
    }
    fn wants_pcfx_backing(&self) -> bool {
        false
    }
    /// Decoded region and optional data-read backing, immediately before the bus application.
    fn pcfx_bus_detail(&mut self, _: PcfxBusRegion, _: Option<(u32, Size)>, _: Time) {}
    fn wants_pcfx_cache_evictions(&self) -> bool {
        false
    }
    /// Valid sub-blocks displaced by a completed demand refill.
    fn pcfx_cache_eviction(&mut self, _: u8) {}
    fn wants_pcfx_storage_writes(&self) -> bool {
        false
    }
    fn pcfx_storage_write(&mut self, _: PcfxStorageWrite) {}
    fn event(&mut self, master: MasterId, event: &Event);
    fn apply(&mut self, resource: ResourceId, event: &Apply);
    fn reserve(&mut self, _resource: ResourceId, _reservation: &Reservation) {}
    /// Receive a physical Atari 5200 observation from the observed board loop.
    fn a5200_event(&mut self, _event: a5200::Event) {}

    /// The GTIA priority inputs of one colour clock, packed by
    /// `top_gtia::Signals`. Only the debug render listens.
    fn a5200_colour_clock(&mut self, _line: u16, _x: u8, _signals: u32) {}

    /// The POKEY DAC codes and the console speaker level at one audio edge,
    /// for a presentation mixer. It never feeds the canonical output.
    fn a5200_audio(&mut self, _at: Time, _stems: [u8; 4], _speaker: bool) {}

    /// Match an exclusive beam coordinate before its next colour clock.
    fn a5200_timing(
        &mut self,
        _position: a5200::Position,
        _clock: u16,
        _at: Time,
    ) -> Flow<Self::Reason> {
        Flow::Continue
    }

    /// Evaluate a SALLY probe with synchronous, side-effect-free operands.
    fn a5200_probe<P: Fn(u16) -> u8>(
        &mut self,
        event: &ProbeEvent,
        _context: &a5200::Context<P>,
        resumed: bool,
        _waived: &[u64],
    ) -> Flow<Self::Reason> {
        if Self::ENABLED {
            self.probe(event, resumed)
        } else {
            Flow::Continue
        }
    }

    fn probe(&mut self, event: &ProbeEvent, resumed: bool) -> Flow<Self::Reason>;
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BusTie {
    Table(u16),
    HolderThenRank,
    Rank,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WriteTie {
    Rank,
    Table(u16),
}

/// Same-instant tie configuration (ADR-0002 §8), as a view over the
/// composition's own fixed-size tables.
#[derive(Clone, Copy, Debug)]
pub struct TiePolicy<'a> {
    pub rank: &'a [u8],
    pub bus: &'a [BusTie],
    pub bus_order: &'a [u8],
    pub write: &'a [WriteTie],
    pub domain_phase: &'a [u64],
    pub clock_phase: &'a [u32],
    pub crossing_delay: &'a [u8],
}

pub trait Arbiter {
    fn earliest(&self, req: &CycleReq) -> Time;
    fn wins(&self, a: &CycleReq, b: &CycleReq, tie: &TiePolicy<'_>) -> bool;
    fn commit(&mut self, req: &CycleReq, grant: Time, ready: Option<Time>) -> Option<Time>;
    fn hold(&mut self, by: MasterId, from: Time);
    fn release(&mut self, by: MasterId, at: Time);
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Response {
    Timed { effect: Time, ready: Time },
    Open,
}

pub trait Target {
    fn respond(&self, req: &CycleReq, grant: Time) -> Response;
    fn sample(&self, req: &CycleReq, effect: Time) -> (u32, CycleStatus);
    fn change(&mut self, req: &CycleReq, effect: Time, out: &mut dyn LineSink);
}

pub trait LineSink {
    fn drive(&mut self, line: LineId, level: u8, at: Time);
}

pub trait Device: Target {
    fn advance(&mut self, to: Time, out: &mut dyn LineSink);
    fn next_output_change(&self) -> Time;
}
