// SPDX-License-Identifier: MPL-2.0
//! Allocation-free physical evidence (ADR-0084) and MD observation vocabulary.
pub mod neo_video;
pub use super::{CycleKind, CycleReq, CycleStatus, InputKind};
use top_time::{DomainId, Time};

/// Address interval and selector sampled with a fetch, before clipping to
/// the actual store and its mirrors. The following cycle supplies the span.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct FetchWindow {
    pub first: u32,
    pub end: u32,
    pub bank: Option<u32>,
    pub slot: u8,
}

/// Decode associations delivered by the existing instruction-byte callback.
/// Adapter-local, never part of CPU or transaction state (ADR-0084).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DecodeEvent {
    /// IR immediately after Insn, then IRC as seen by dispatch. Several
    /// phases may see the same IRC, including lookahead past the instruction.
    M68kWord { address: u32, word: u16 },
    /// A program byte immediately before the corresponding After. The
    /// adapter supplies the sequence from the returning cycle or finish.
    Z80Byte { seq: u32, address: u32, value: u8 },
}

/// Stable composition-local dictionary keys. Two CPUs of one ISA and an
/// independent DMA engine each have their own producer.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub struct ProducerId(pub u16);

/// One physical storage instance, shared across aliases and producers.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub struct StoreId(pub u16);

/// A producer numbers all its events at an edge before filtering. The
/// journal restores this counter on withdrawal, including same-tick ties.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct EvidenceKey {
    pub producer: ProducerId,
    pub at: Time,
    pub ordinal: u32,
}

/// Byte position in the original transfer or instruction, in address order.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct EvidencePart {
    pub event: EvidenceKey,
    pub byte: u32,
}

/// A nonempty half-open range of physical bytes in one store.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PhysicalSpan {
    pub store: StoreId,
    pub start: u64,
    pub end: u64,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum EvidenceBacking {
    /// Bytes actually sampled, consumed or committed.
    Physical(PhysicalSpan),
    /// No storage behind the access, e.g. a device port.
    Unbacked,
    /// The target discarded the write. Never marks storage modified.
    IgnoredWrite,
    /// No proof of the mapping, e.g. on attach with a populated queue.
    Unknown,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum EvidenceKind {
    Cycle {
        kind: CycleKind,
        status: CycleStatus,
        role: super::CycleRole,
    },
    /// Bytes consumed at execution, with the original fetch position when
    /// known. A speculative fetch alone never implies execution.
    Instruction { fetch: Option<EvidencePart> },
}

/// One contiguous fragment. Split at every window, lane or disposition
/// change. Repeat the original logical address (PC for instructions) in
/// producer units. Pack bytes in address order regardless of CPU endianness,
/// first byte in the low bits, unused upper bits cleared.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct EvidenceRecord {
    pub part: EvidencePart,
    pub logical: u64,
    pub kind: EvidenceKind,
    pub backing: EvidenceBacking,
    pub size: super::Size,
    pub data: u32,
}

/// Keep all resolution, copying and record construction inside `build`.
#[inline]
pub fn emit_evidence<O: super::Observer>(observer: &mut O, build: impl FnOnce() -> EvidenceRecord) {
    if O::ENABLED && O::PHYSICAL_EVIDENCE && observer.wants_physical_evidence() {
        observer.record_evidence(&build());
    }
}

/// One selected MD bus lane. Offsets are physical bytes, before any
/// debugger table limit. Only banked program storage supplies a trace bank.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum MdCartByte {
    Program {
        offset: u32,
        bank: Option<u16>,
    },
    Sram(u32),
    /// Keep the cartridge origin distinct from the adapter vector ROM.
    /// Both local store dictionaries use ID 13 on the combined board.
    CdBackup(u32),
    /// A non-cartridge byte on an expanded MD board.
    Storage(StoreId, u32),
    IgnoredWrite,
    Unbacked,
    Unknown,
}

/// Physical stores shared by the Mega CD bus and its observer.
pub mod mcd {
    use super::StoreId;
    pub const WORK: StoreId = StoreId(3);
    pub const ZRAM: StoreId = StoreId(4);
    pub const BIOS: StoreId = StoreId(9);
    pub const PRG: StoreId = StoreId(10);
    pub const BRAM: StoreId = StoreId(11);
    pub const PCM: StoreId = StoreId(12);
    pub const BACKUP: StoreId = StoreId(13);
    pub const WORD: StoreId = StoreId(14);

    #[derive(Clone, Copy, Debug, Eq, PartialEq)]
    pub enum WordView {
        Linear,
        Packed,
        Cell,
        Dot,
        Stamp,
        Dma,
    }

    /// One accepted CPU byte or device lane. Both dot lanes can select
    /// the same packed byte, with independent priority decisions.
    #[derive(Clone, Copy, Debug)]
    pub struct WordLane {
        pub offset: u32,
        pub mask: u8,
        pub packed: u8,
    }

    /// Actual Word RAM effect. Keep the CPU request in its original space
    /// even if the bridge supplied a different address to the gate.
    #[derive(Clone, Copy, Debug)]
    pub struct WordAccess {
        pub req: super::CycleReq,
        pub at: super::Time,
        pub data: u32,
        pub view: WordView,
        pub bank: Option<u8>,
        pub priority: u8,
        pub lanes: [Option<WordLane>; 2],
    }

    /// One step of the CDC data path, in execution order: serial input to
    /// the 16 KiB ring, ring to FIFO, FIFO to a gate destination. Ring
    /// addresses are physical (14 bits).
    #[derive(Clone, Copy, Debug, Eq, PartialEq)]
    pub enum CdcEvent {
        /// The decoder stored raw byte `index` (0..2352) of a disc sector.
        Store {
            at: super::Time,
            lba: i32,
            /// Raw offset of the sector's 2,048 bytes of user data. `None` in
            /// a format without them.
            user: Option<u16>,
            index: u16,
            ring: u16,
        },
        /// The decoder finished the block that starts at `ring`. With P/Q
        /// correction it is the sector before the one on the serial input.
        Block {
            at: super::Time,
            ring: u16,
            header: [u8; 4],
            subheader: [u8; 4],
            status: [u8; 4],
            control: [u8; 2],
        },
        /// DTTRG armed a transfer of `length` bytes from ring address `ring`.
        Trigger {
            at: super::Time,
            destination: u8,
            ring: u16,
            length: u32,
        },
        /// A destination select, DOUTEN clear or CDC reset emptied the FIFO.
        Abort { at: super::Time },
        /// One output strobe. It took `fetched` bytes into the FIFO from
        /// ring address `fetch`, behind the `buffered` ones already there,
        /// and put out the oldest.
        Strobe {
            at: super::Time,
            destination: u8,
            fetch: u16,
            fetched: u8,
            buffered: u8,
            /// The gate now holds a complete byte (PCM) or word.
            latched: bool,
        },
        /// The gate committed the staged byte (PCM) or word.
        Commit {
            at: super::Time,
            store: StoreId,
            offset: u32,
            /// Word RAM is split (1M), so successive words are four physical
            /// bytes apart.
            interleaved: bool,
        },
        /// The selected CPU took the latched host word.
        HostRead { at: super::Time, main: bool },
    }
}

/// Store keys shared by the cartridge adapter and its observer.
pub mod mars {
    use super::StoreId;
    pub const PROGRAM: StoreId = StoreId(2);
    pub const WORK: StoreId = StoreId(3);
    pub const SOUND: StoreId = StoreId(4);
    pub const SRAM: StoreId = StoreId(8);
    pub const SDRAM: StoreId = StoreId(9);
    pub const PAGE: [StoreId; 2] = [StoreId(10), StoreId(11)];
    pub const PALETTE: StoreId = StoreId(12);
    pub const VECTOR: StoreId = StoreId(13);
    pub const BOOT: [StoreId; 2] = [StoreId(14), StoreId(15)];
    pub const ARRAY: [StoreId; 2] = [StoreId(16), StoreId(17)];
    pub const FIFO: StoreId = StoreId(18);
    pub const COMM: StoreId = StoreId(19);
}

/// Selected SH-2 DMAC channel and the controls latched for this unit.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct MarsDmaUnit {
    pub channel: u8,
    pub control: u16,
    pub request: u8,
}

/// Words committed by one 32X autofill, including a replaced fill's prefix.
/// Only the low byte of the word address increments.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct MarsFill {
    pub at: u64,
    pub page: bool,
    pub start: u16,
    pub words: u64,
    pub data: u16,
}

/// One physical 32X bus strobe. A long video access has two word strobes
/// with the same request sequence. Offset and address start at lane zero.
#[derive(Clone, Copy, Debug)]
pub struct MarsTransfer {
    pub at: u64,
    /// Physical commit edge, later than admission for buffered page writes.
    pub commit: u64,
    pub master: u8,
    pub seq: u32,
    pub address: u32,
    pub store: StoreId,
    pub offset: u32,
    pub size: super::Size,
    pub lanes: u8,
    pub write: bool,
    pub data: u32,
    /// Absent for processor accesses and abandoned requests.
    pub unit: Option<MarsDmaUnit>,
}

/// SH instruction queue movements and physical accesses. These callbacks
/// carry no state across a cut. The observer owns the corresponding shadow.
#[derive(Clone, Copy, Debug)]
pub enum Sh2Origin {
    Cycle {
        address: u32,
        kind: CycleKind,
        size: super::Size,
        data: u32,
        at: u64,
        lanes: [MdCartByte; 4],
        status: CycleStatus,
    },
    Array {
        address: u32,
        kind: CycleKind,
        size: super::Size,
        data: u32,
        at: u64,
        index: usize,
    },
    /// A completed serial IF installs a pair in one of three latches.
    Latch {
        address: u32,
        destination: Sh2Latch,
    },
    Select {
        older: bool,
        pending: bool,
    },
    Redirect {
        slot: bool,
    },
    Flush,
}

/// Destination selected by the serial instruction fetch stage.
#[derive(Clone, Copy, Debug)]
pub enum Sh2Latch {
    Current,
    Target,
    Prefetch { discard: bool, shift: bool },
}

impl Sh2Origin {
    #[must_use]
    pub fn cycle(req: &CycleReq, at: u64, data: u32, lanes: [MdCartByte; 4]) -> Self {
        Self::Cycle {
            address: req.addr,
            kind: req.kind,
            size: req.size,
            data: if req.kind.is_write() { req.data } else { data },
            at,
            lanes,
            status: CycleStatus::Ok,
        }
    }
}

/// Physical byte stores and granted words of the SVP cartridge.
pub mod svp {
    use super::StoreId;
    pub const IRAM: StoreId = StoreId(20);
    pub const IROM: StoreId = StoreId(21);
    pub const RAM0: StoreId = StoreId(22);
    pub const RAM1: StoreId = StoreId(23);
    pub const DRAM: StoreId = StoreId(24);
    pub const PROGRAM: StoreId = StoreId(2);

    #[derive(Clone, Copy, Debug, Eq, PartialEq)]
    pub enum Access {
        Opcode,
        Extension,
        Read,
        Write,
    }

    /// The logical address counts words. Physical offsets count bytes.
    /// A synthetic bootstrap constant has no backing store.
    #[derive(Clone, Copy, Debug)]
    pub struct Word {
        pub access: Access,
        pub address: u32,
        pub store: Option<StoreId>,
        pub offset: u32,
        pub data: u16,
    }
}

/// Inputs to the MD observer's private fetch shadow. A transaction sequence
/// identifies a receipt only until that CPU's next bus operation.
#[derive(Clone, Copy, Debug)]
pub enum MdOrigin {
    SvpStart {
        at: u64,
        pc: u16,
    },
    SvpWord {
        at: u64,
        word: svp::Word,
    },
    /// A sampled CPU beat. Mega CD also uses this lane protocol for
    /// on-board storage, retaining the issuing CPU's logical address.
    Cartridge {
        req: CycleReq,
        at: u64,
        data: u32,
        status: CycleStatus,
        lanes: [MdCartByte; 2],
    },
    /// Advance the two-word queue even when a fetch selected another target.
    OtherFetch,
    /// The 68000 reports latched instruction bytes at the current phase.
    MainByte {
        at: u64,
    },
    /// A Z80 result is delivered to its CPU. Only an instruction byte
    /// callback between this receipt and completion makes it a fetch.
    SoundReceipt {
        at: u64,
        seq: u32,
    },
    SoundByte,
    SoundEnd,
}

/// Logical SH-2 observations. The producer's clock is in local ticks (MD
/// reference ticks on both 32X boards). These make no physical backing claim.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Sh2TraceEvent {
    pub master: u8,
    pub at: u64,
    pub pc: u32,
    /// Destination latched by the preceding transfer, only in its delay slot.
    pub slot_target: Option<u32>,
    pub kind: Sh2TraceKind,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Sh2TraceKind {
    /// The word consumed by EX. Missing bytes must stay missing.
    Instruction { word: Option<u16> },
    /// One completed operand in CPU byte order, including the original alias.
    /// No instruction fetch, DMA, reset vector or cache-fill beats.
    Operand {
        address: u32,
        size: super::Size,
        kind: CycleKind,
        data: u32,
    },
}

pub const CAPTURED_BYTES: usize = 32;
pub const SOURCE_M68000: u16 = 0x0001;
pub const SOURCE_Z80: u16 = 0x0002;
pub const SOURCE_VDP: u16 = 0x0100;
pub const SOURCE_IO_HL: u16 = 0x0101;
pub const SOURCE_Z80_OWNERSHIP: u16 = 0x0102;
pub const SOURCE_YM2612: u16 = 0x0103;
pub const SOURCE_PSG: u16 = 0x0104;
pub const SOURCE_HOST: u16 = 0x0200;

pub const SOURCES: [u16; 8] = [
    SOURCE_M68000,
    SOURCE_Z80,
    SOURCE_VDP,
    SOURCE_IO_HL,
    SOURCE_Z80_OWNERSHIP,
    SOURCE_YM2612,
    SOURCE_PSG,
    SOURCE_HOST,
];

pub const KIND_VDP_DATA: u16 = 0x0001;
pub const KIND_VDP_CONTROL: u16 = 0x0002;
pub const KIND_PBC_VDP_SLOT: u16 = 0x0003;
pub const KIND_IRQ_PENDING: u16 = 0x0010;
pub const KIND_IRQ_LINE: u16 = 0x0011;
pub const KIND_IRQ_ACK: u16 = 0x0012;
pub const KIND_IRQ_ACCEPT: u16 = 0x0013;
pub const KIND_HANDLER_ENTRY: u16 = 0x0014;
pub const KIND_YM_PORT: u16 = 0x0020;
pub const KIND_PSG_PORT: u16 = 0x0021;
pub const KIND_LINE_START: u16 = 0x0030;
pub const KIND_VBLANK_START: u16 = 0x0031;
pub const KIND_Z80_BUS_REQUEST: u16 = 0x0040;
pub const KIND_Z80_BUS_GRANT: u16 = 0x0041;

/// Observation kinds in the native Mega Drive journal fixture.
pub const KINDS: [u16; 13] = [
    KIND_VDP_DATA,
    KIND_VDP_CONTROL,
    KIND_IRQ_PENDING,
    KIND_IRQ_LINE,
    KIND_IRQ_ACK,
    KIND_IRQ_ACCEPT,
    KIND_HANDLER_ENTRY,
    KIND_YM_PORT,
    KIND_PSG_PORT,
    KIND_LINE_START,
    KIND_VBLANK_START,
    KIND_Z80_BUS_REQUEST,
    KIND_Z80_BUS_GRANT,
];

pub const SLOT_LINE_START: u16 = 0;
pub const SLOT_VBLANK_START: u16 = 1;
pub const SLOT_EXT_PENDING: u16 = 2;
pub const SLOT_HINT_PENDING: u16 = 3;
pub const SLOT_VINT_PENDING: u16 = 4;
/// Encoded 68000 IPL only. Shared by every cause of that pin.
pub const SLOT_IPL: u16 = 5;
/// Z80 INT pulse only. Same dot as [`SLOT_IPL`] does not alias it.
pub const SLOT_Z80_INT: u16 = 6;

pub const CLAIM_VDP_DATA: &str = "DBG-VDP-DATA";
pub const CLAIM_VDP_CONTROL: &str = "DBG-VDP-CONTROL";
pub const CLAIM_PBC_VDP_SLOT: &str = "DBG-PBC-VDP-SLOT";
pub const CLAIM_IRQ_HINT: &str = "DBG-IRQ-HINT";
pub const CLAIM_IRQ_VINT: &str = "DBG-IRQ-VINT";
pub const CLAIM_IRQ_EXT: &str = "DBG-IRQ-EXT";
pub const CLAIM_IRQ_ACK: &str = "DBG-IRQ-ACK";
pub const CLAIM_IRQ_ACCEPT: &str = "DBG-IRQ-ACCEPT";
pub const CLAIM_IRQ_Z80: &str = "DBG-IRQ-Z80";
pub const CLAIM_YM_PORT: &str = "DBG-YM-PORT";
pub const CLAIM_PSG_PORT: &str = "DBG-PSG-PORT";
pub const CLAIM_RASTER_LINE: &str = "DBG-RASTER-LINE";
pub const CLAIM_RASTER_VBLANK: &str = "DBG-RASTER-VBLANK";
pub const CLAIM_Z80_REQUEST: &str = "DBG-Z80-REQUEST";
pub const CLAIM_Z80_GRANT: &str = "DBG-Z80-GRANT";

/// Claims in the native Mega Drive journal fixture.
pub const CLAIMS: [&str; 14] = [
    CLAIM_VDP_DATA,
    CLAIM_VDP_CONTROL,
    CLAIM_IRQ_HINT,
    CLAIM_IRQ_VINT,
    CLAIM_IRQ_EXT,
    CLAIM_IRQ_ACK,
    CLAIM_IRQ_ACCEPT,
    CLAIM_IRQ_Z80,
    CLAIM_YM_PORT,
    CLAIM_PSG_PORT,
    CLAIM_RASTER_LINE,
    CLAIM_RASTER_VBLANK,
    CLAIM_Z80_REQUEST,
    CLAIM_Z80_GRANT,
];

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(u8)]
pub enum Phase {
    Request = 0,
    Grant = 1,
    Sample = 2,
    Effect = 3,
    Device = 4,
    Accept = 5,
    Boundary = 6,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd)]
#[repr(u8)]
pub enum Stage {
    Sample = 0,
    HostChange = 1,
    BusackDrive = 2,
    BusEffect = 3,
    DeviceChange = 4,
    CpuDecision = 5,
}

impl Stage {
    #[must_use]
    pub const fn tag(self) -> u8 {
        match self {
            Self::Sample => 0,
            Self::HostChange => 1,
            Self::BusackDrive => 2,
            Self::BusEffect => 3,
            Self::DeviceChange => 4,
            Self::CpuDecision => 5,
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(u8)]
pub enum ByteTag {
    Unavailable = 0,
    Complete = 1,
    Truncated = 2,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct CapturedBytes {
    pub tag: ByteTag,
    pub len: u8,
    pub bytes: [u8; CAPTURED_BYTES],
}

impl Default for CapturedBytes {
    fn default() -> Self {
        Self {
            tag: ByteTag::Unavailable,
            len: 0,
            bytes: [0; CAPTURED_BYTES],
        }
    }
}

impl CapturedBytes {
    #[must_use]
    pub fn prefix(bytes: &[u8]) -> Self {
        if bytes.is_empty() {
            return Self::default();
        }
        let mut out = Self {
            tag: ByteTag::Complete,
            len: 0,
            bytes: [0; CAPTURED_BYTES],
        };
        let len = bytes.len().min(CAPTURED_BYTES);
        out.bytes[..len].copy_from_slice(&bytes[..len]);
        out.len = u8::try_from(len).unwrap_or(u8::MAX);
        if bytes.len() > CAPTURED_BYTES {
            out.tag = ByteTag::Truncated;
        }
        out
    }

    #[must_use]
    pub fn view(&self) -> &[u8] {
        let len = usize::from(self.len).min(CAPTURED_BYTES);
        &self.bytes[..len]
    }
}

/// What an owner learned from one cause. The owner assigns `subevent` before
/// calling the journal, including when the record will be filtered
/// or dropped.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ObservationFact {
    pub claim: &'static str,
    pub kind: u16,
    pub phase: Phase,
    pub source: u16,
    pub initiator: Option<u16>,
    pub receiver: Option<u16>,
    pub at: Time,
    pub stage: Stage,
    pub application_order: u8,
    pub slot: u16,
    pub subevent: u32,
    pub instruction: CapturedBytes,
    pub context: Context,
    pub peek: CapturedBytes,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Beat {
    pub request: CycleReq,
    pub route: u32,
    pub bank: Option<u16>,
    pub grant: u64,
    pub end: Option<u64>,
    pub status: CycleStatus,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Cause {
    Device,
    Host(u8),
    Bus { order: u8, beat: Beat },
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Command {
    pub address: u32,
    pub code: u8,
    pub second: bool,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Destination {
    Vram,
    Cram,
    Vsram,
    Invalid,
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PbcTransfer {
    Read { address: u16, value: u8 },
    Vram { address: u16, value: u8 },
    Cram { address: u16, value: u8 },
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ControlWrite {
    First,
    Command,
    Register { index: u8, value: u8 },
    Ignored,
    SourceHazard,
    CopyWithoutCd4,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Irq {
    pub pending: u8,
    pub enabled: u8,
    pub ipl: u8,
}
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct RasterPosition {
    pub v: u16,
    pub h: u16,
    pub odd: bool,
    pub blank: bool,
    pub mode: [u8; 3], // registers 0, 1, 12
}
/// Contributing transactions are indexed by CPU master. A retry token is
/// scoped by its request edge; two tied CPU beats remain distinguishable.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct TransactionId {
    pub request: u64,
    pub sequence: u32,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct IplCauses {
    /// Bit i denotes the claim at CLAIMS[i].
    pub claims: u16,
    pub transactions: [Option<TransactionId>; 2],
    pub host_order: Option<u8>,
}
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum Detail {
    #[default]
    Unavailable,
    Data {
        word: u16,
        command: Command,
        destination: Destination,
    },
    Control {
        word: u16,
        before: Command,
        after: Command,
        result: ControlWrite,
        irq: [Irq; 2],
    },
    PbcSlot {
        line: u16,
        dot: u16,
        slot: u16,
        transfer: Option<PbcTransfer>,
    },
    Ym {
        port: u8,
        byte: u8,
    },
    Psg {
        latch: u8,
        byte: u8,
    },
    Raster {
        before_v: u16,
        after: RasterPosition,
    },
    Interrupt {
        before: Irq,
        after: Irq,
        from: u8,
        to: u8,
    },
    Ipl {
        before: Irq,
        after: Irq,
        causes: IplCauses,
    },
    Acknowledge {
        level: u8,
        before: Irq,
        after: Irq,
    },
    Accepted,
    Handler {
        pc: u32,
        accepted_at: Option<Time>,
    },
    Ownership {
        asserted: bool,
        decision: Option<Time>,
    },
}
/// Effective native MD storage selects at a cut or just after a mapped effect.
/// The boot ROM select is independent of the TMSS VDP signature.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct MdLatches {
    pub z80_bank: u16,
    pub internal_boot: bool,
    pub sram_enabled: bool,
    pub sram_writable: bool,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct InstructionStart {
    pub at: Time,
    pub pc: u32,
    pub bank: Option<u16>,
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Anchor {
    pub sequence: u64,
    pub at: Time,
    pub position: RasterPosition,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Context {
    pub beat: Option<Beat>,
    pub start: Option<InstructionStart>,
    pub anchor: Option<Anchor>,
    pub detail: Detail,
}

impl ObservationFact {
    #[must_use]
    pub fn handler(source: u16, at: Time, pc: u32, accepted_at: Option<Time>) -> Self {
        let mut fact = Self::new(
            CLAIM_IRQ_ACCEPT,
            KIND_HANDLER_ENTRY,
            source,
            source,
            at,
            Cause::Device,
            Detail::Handler { pc, accepted_at },
        );
        fact.phase = Phase::Boundary;
        fact.stage = Stage::CpuDecision;
        fact
    }

    #[must_use]
    pub fn new(
        claim: &'static str,
        kind: u16,
        source: u16,
        receiver: u16,
        at: Time,
        cause: Cause,
        detail: Detail,
    ) -> Self {
        let (stage, application_order, beat) = match cause {
            Cause::Device => (Stage::DeviceChange, 0, None),
            Cause::Host(order) => (Stage::HostChange, order, None),
            Cause::Bus { order, beat } => (Stage::BusEffect, order, Some(beat)),
        };
        Self {
            claim,
            kind,
            source,
            receiver: Some(receiver),
            at,
            stage,
            application_order,
            phase: if stage == Stage::BusEffect {
                Phase::Effect
            } else {
                Phase::Device
            },
            initiator: match cause {
                Cause::Host(_) => Some(SOURCE_HOST),
                _ => beat.and_then(|b| cpu_source(b.request.master)),
            },
            slot: 0x100 + kind,
            subevent: 0,
            context: Context {
                beat,
                detail,
                start: None,
                anchor: None,
            },
            instruction: CapturedBytes::default(),
            peek: CapturedBytes::default(),
        }
    }
}

#[must_use]
pub const fn cpu_source(master: u8) -> Option<u16> {
    match master {
        0 => Some(SOURCE_M68000),
        1 => Some(SOURCE_Z80),
        _ => None,
    }
}

/// Architectural values lent by the CPU at an observed instruction or effect.
#[derive(Clone, Copy, Debug)]
pub enum RegisterSample {
    M68k {
        data: [u32; 8],
        address: [u32; 8],
        pc: Option<u32>,
        sr: u16,
    },
    Z80(Z80Sample),
}

#[derive(Clone, Copy, Debug)]
pub struct Z80Sample {
    pub pairs: [u16; 4],
    pub alternate: [u16; 4],
    pub ix: u16,
    pub iy: u16,
    pub pc: u16,
    pub sp: u16,
    pub i: u8,
    pub r: u8,
    pub iff1: bool,
    pub iff2: bool,
    pub im: u8,
}

/// Synchronous Neo Geo instruction or post-cycle sample. Never saved.
#[derive(Clone, Copy, Debug)]
pub struct NeoPcContext {
    pub main: RegisterSample,
    pub sound: RegisterSample,
    pub usp: u32,
    pub ssp: u32,
    pub board: NeoMapping,
    pub devices: NeoDevices,
    pub access: Option<NeoAccess>,
}

/// Mutually exclusive board latches. CD machines have no cartridge banks.
#[derive(Clone, Copy, Debug)]
pub enum NeoMapping {
    Cartridge {
        slot: u8,
        cartridge_vectors: bool,
        p_bank: u8,
        p_bank_base: usize,
        z80_banks: [u8; 4],
    },
    Cd {
        upload_area: u8,
        sprite_bank: u8,
        pcm_bank: u8,
        requests: u8,
        dma_mode: u16,
        dma_status: u16,
        dma_active: bool,
        irq_mask: u16,
        irq_pending: u8,
        irq_status: u8,
    },
}

#[derive(Clone, Copy, Debug, Default)]
pub struct NeoDevices {
    pub vram_addr: u16,
    pub vram_mod: u16,
    pub line: usize,
    pub animation: u8,
    pub animation_speed: u8,
    pub irq_control: u8,
    pub palette_bank: bool,
    pub ym_bank: u8,
    pub ym_reg: u8,
    pub sound_cmd: u8,
    pub sound_reply: u8,
}

#[derive(Clone, Copy, Debug)]
pub struct NeoAccess {
    pub address: u32,
    pub value: u32,
    pub width: u8,
    pub lanes: u8,
}

/// Publication order. The ordinal inside `occurrence` need not be consecutive.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd)]
pub struct SemanticKey {
    pub domain: u8,
    pub edge: u64,
    pub stage: Stage,
    pub application_order: u8,
    pub source: u16,
    pub slot: u16,
    pub subevent: u32,
}

impl SemanticKey {
    #[must_use]
    pub fn at(self) -> Option<Time> {
        Some(Time {
            domain: domain_from_u8(self.domain)?,
            edge: self.edge,
        })
    }
}

#[must_use]
pub const fn pack_occurrence(stage: u8, application_order: u8, slot: u16, subevent: u32) -> u64 {
    // Widening casts. `u64::from` is not const on the workspace's rustc.
    ((stage as u64) << 56)
        | ((application_order as u64) << 48)
        | ((slot as u64) << 32)
        | (subevent as u64)
}

#[must_use]
#[allow(clippy::cast_possible_truncation)] // Each field is isolated by its shift.
pub const fn unpack_occurrence(occurrence: u64) -> (u8, u8, u16, u32) {
    let stage = (occurrence >> 56) as u8;
    let order = (occurrence >> 48) as u8;
    let slot = (occurrence >> 32) as u16;
    let subevent = occurrence as u32;
    (stage, order, slot, subevent)
}

#[must_use]
pub fn claim_index(claim: &str) -> Option<u8> {
    CLAIMS
        .iter()
        .position(|known| *known == claim)
        .and_then(|index| u8::try_from(index).ok())
}

#[must_use]
pub fn claim_name(index: u8) -> Option<&'static str> {
    CLAIMS.get(usize::from(index)).copied()
}

#[must_use]
pub const fn domain_from_u8(raw: u8) -> Option<DomainId> {
    match raw {
        0 => Some(DomainId::Md),
        1 => Some(DomainId::Cd),
        2 => Some(DomainId::Drive),
        3 => Some(DomainId::Ngcd),
        4 => Some(DomainId::Ngp),
        5 => Some(DomainId::NgMvs),
        6 => Some(DomainId::NgAes),
        7 => Some(DomainId::Gb),
        8 => Some(DomainId::Tdo),
        9 => Some(DomainId::Lynx),
        10 => Some(DomainId::SnesMaster),
        11 => Some(DomainId::SnesApu),
        12 => Some(DomainId::Nes),
        13 => Some(DomainId::Pce),
        14 => Some(DomainId::Gba),
        15 => Some(DomainId::Jag),
        16 => Some(DomainId::Pcfx),
        17 => Some(DomainId::A7800),
        18 => Some(DomainId::Odyssey2),
        19 => Some(DomainId::Gamecom),
        20 => Some(DomainId::Psx),
        21 => Some(DomainId::Cdi),
        22 => Some(DomainId::Saturn),
        23 => Some(DomainId::Dc),
        24 => Some(DomainId::Cd32),
        25 => Some(DomainId::N64),
        26 => Some(DomainId::Pippin),
        27 => Some(DomainId::Marty),
        28 => Some(DomainId::Arcade),
        29 => Some(DomainId::HyperScan),
        30 => Some(DomainId::Zeebo),
        31 => Some(DomainId::Ngage),
        _ => None,
    }
}

#[must_use]
pub const fn domain_tag(domain: DomainId) -> u8 {
    domain as u8
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum RuleTrigger {
    Pc(u32),
    Event {
        kind: u16,
        claim: Option<&'static str>,
    },
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum RuleAction {
    #[default]
    Stop,
    Mark,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum RuleHitCategory {
    Stop,
    Mark,
    Unavailable { offset: usize, reason: &'static str },
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct RuleHit {
    pub rule_id: u64,
    pub source: u16,
    pub at: Time,
    pub occurrence: u64,
    pub category: RuleHitCategory,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct RuleStatus {
    pub disabled: bool,
    pub matches: u64,
    pub actions: u64,
    pub unavailable: u64,
    pub last: Option<RuleHit>,
}

#[must_use]
pub fn semantic_key(fact: &ObservationFact) -> SemanticKey {
    SemanticKey {
        domain: domain_tag(fact.at.domain),
        edge: fact.at.edge,
        stage: fact.stage,
        application_order: fact.application_order,
        source: fact.source,
        slot: fact.slot,
        subevent: fact.subevent,
    }
}

#[cfg(test)]
mod domain_tests {
    use super::*;

    #[test]
    fn observation_keys_round_trip_known_tags_and_reject_unknown_tags() {
        let mut key = SemanticKey {
            domain: 0,
            edge: 81,
            stage: Stage::DeviceChange,
            application_order: 0,
            source: 0,
            slot: 0,
            subevent: 0,
        };
        for (tag, domain) in [
            DomainId::Md,
            DomainId::Cd,
            DomainId::Drive,
            DomainId::Ngcd,
            DomainId::Ngp,
            DomainId::NgMvs,
            DomainId::NgAes,
            DomainId::Gb,
            DomainId::Tdo,
            DomainId::Lynx,
            DomainId::SnesMaster,
            DomainId::SnesApu,
            DomainId::Nes,
            DomainId::Pce,
            DomainId::Gba,
            DomainId::Jag,
            DomainId::Pcfx,
            DomainId::A7800,
            DomainId::Odyssey2,
        ]
        .into_iter()
        .enumerate()
        .chain([
            (20, DomainId::Psx),
            (21, DomainId::Cdi),
            (22, DomainId::Saturn),
            (23, DomainId::Dc),
            (24, DomainId::Cd32),
            (25, DomainId::N64),
            (26, DomainId::Pippin),
            (27, DomainId::Marty),
            (28, DomainId::Arcade),
            (29, DomainId::HyperScan),
            (30, DomainId::Zeebo),
            (31, DomainId::Ngage),
        ]) {
            key.domain = domain_tag(domain);
            assert_eq!(usize::from(key.domain), tag);
            assert_eq!(key.at(), Some(Time { domain, edge: 81 }));
        }
        key.domain = domain_tag(DomainId::Gamecom);
        assert_eq!(key.domain, 19);
        assert_eq!(key.at(), Some(Time::gamecom(81)));
        for tag in 32..=255 {
            key.domain = tag;
            assert_eq!(key.at(), None);
        }
    }
}

/// Active stack at an instruction boundary, before any same-edge work by
/// the next instruction. The Z80 has a single stack (supervisor = false).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct StackLevel {
    pub sp: u32,
    pub supervisor: bool,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum StackFlow {
    Ordinary,
    Call {
        return_pc: u32,
        caller: StackLevel,
    },
    /// Stack that was popped, which may now be inactive after RTE.
    Return {
        popped: StackLevel,
    },
    Exception {
        vector: u8,
        return_pc: u32,
        caller: StackLevel,
    },
    Interrupt,
}

/// Observed at commit, just before announcing retirement or handler entry.
/// No part of this receipt belongs to machine state.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct StackBoundary {
    pub at: u64,
    pub pc: u32,
    pub level: StackLevel,
    pub flow: StackFlow,
    /// Return PC and pre-entry stack for an interrupt that pushed a frame.
    pub interrupt_frame: Option<(u32, StackLevel)>,
}
