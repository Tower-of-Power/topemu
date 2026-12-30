// SPDX-License-Identifier: MPL-2.0
//! Trace, code/data logger, profiler and guest-fault detectors of the Neo Geo family
//! (T-NEO-DBG7).
//!
//! The family debugger ([`super::neo`]) already follows both CPUs. This module adds the
//! analysis tools of the Mega Drive on top of the same observer and the same host
//! views, instead of a second copy of them: the trace is a ring of
//! [`top_host_api::TraceEntry`], the logger fills [`top_host_api::CdlFlags`] tables, the
//! profiler is the Mega Drive's [`super::profiler::Log`] with a bank policy for the
//! board, and the detectors keep their findings for [`top_host_api::NeoFaultsView`].
//!
//! # Collection
//!
//! Everything is opt-in, host-only session metadata. Nothing is serialized, and nothing
//! reaches a savestate, a digest or the identity witness. While any tool is on, runs take
//! the observed path, as they do for a rule. The observer stages *facts* for the pass in
//! progress ([`Stage`]); a pass that the scheduler withdraws rewinds them with the rest of
//! the observer (ADR-0013), and the facts of the retained prefix are folded once, after
//! the run, by [`Analysis::finish`]. A fact at or after the cut is dropped, and the next run
//! stages it again when it replays that edge.
//! Observation reads and writes no machine state: the same run ends in the same state,
//! digests and PCM with every tool on or off (rule C of M-NG, NGCD-BASE0).
//!
//! # Instruction bytes
//!
//! Neo Geo trace rows open at the instruction probe. The CPU decode
//! callbacks fill them with consumed bytes, even across a retained cut.
//! The first byte carries the sampled mapping. Only the legacy logger uses
//! the fetch cache and a best-effort peek at the cut.
//!
//! # Trace
//!
//! One [`TraceEntry`] per retained instruction of the selected CPUs, newest last, in a
//! ring of the configured capacity. The entry's `cut` is the board's tick at instruction
//! start. When [`TraceConfig::capture_registers`] is enabled, the observer requests the
//! starting architectural register file (`D0`–`D7`, `A0`–`A7`, `SR` for the 68000; full
//! Z80 register set for the Z80) right before each selected instruction starts and stores
//! it on the entry. When register capture is off, the CPU engines skip sampling entirely.
//! A pass too large to stage drops the instructions it could not hold, and counts them in
//! `dropped` with the entries the ring evicted.
//!
//! # Code/data logger
//!
//! One byte of flags per byte of each physical block the board lists
//! ([`NeoBoard::CDL_SPACES`]), keyed by the **physical offset** and never by the logical
//! address, so every window, mirror or bank that reaches a byte sets the same flags. The
//! first byte of an instruction sets `CODE` and the rest `OPERAND`, with the CPU's bit. A
//! data read or write sets `DATA_READ` or `DATA_WRITE`, and a write over a writable byte
//! that already has `CODE` or `OPERAND` sets `MODIFIED_CODE`. Opcode fetches never set
//! `DATA_READ`, and neither do the operand reads of an instruction: the Z80 reads its
//! operands as ordinary memory reads, so the logger removes the first read of each operand
//! byte of the running instruction, and the 68000 prefetches words from the instruction's
//! own window, which the bus does not tell from a data read of the same words. A word read
//! of the bytes at or just after the running instruction is therefore never a data read. Reads and writes of a device port have no physical
//! byte and set nothing.
//!
//! **Cartridge extension point.** The cartridge board names its P ROM and M1 ROM blocks in
//! `CDL_SPACES` and resolves a logical address to the physical byte in
//! [`NeoBoard::cdl_target`], with its bank latch and NEO-ZMC windows applied at the time of
//! the access. A board whose mapping changes between the access and the cut reports the
//! mapped bank on the cycle (the core's `Observer::cycle_backing`) and resolves from that
//! instead. The NGCD has no ROM cartridge: it logs its program RAM, its system ROM and the
//! Z80 RAM, which are fixed maps.
//!
//! The export ([`NeoCdl::export`]) lists, per block, every run of classified bytes with its
//! flags and a readable listing at logged instruction starts. Only physical offsets
//! survive in the log. PC-relative operands are unresolved, even if a window happens
//! to map the byte at its physical offset at export time.
//! `ram_code_writes` counts writes, including repeats to one byte.
//!
//! # Profiler
//!
//! The shared profiler receives the same boundaries as the call history.
//! A banked board resolves a call at the callee's first retained start.
//! The stack callback carries no mapping. The cartridge adapter joins
//! opcode consumption to its fetch. Missing evidence stays unqualified.
//!
//! # Guest-fault detectors
//!
//! Seven passive checks, each with the spec statement it rests on
//! ([`top_host_api::NeoFaultKind::evidence`]). A detector reports what the evidence
//! supports and nothing else; where the evidence is open the point is an unknown.
//!
//! 1. **VRAM access spacing.** SNK recommends at least 16 CPU cycles from an address
//!    change to a data read, 16 from a data write to an address write that crosses the A15
//!    zone, and 12 from a data write to the next data write or same-zone address write
//!    (LSPC §1.1, SNK Hardware pp. 7–8, official). The emulated LSPC has no spacing, so
//!    a program that ignores the minimum works here and may not on hardware. The detector
//!    follows the 68000's word accesses to the LSPC ports, models the address register and
//!    the modulo as §1 describes them, and measures from the completion of one access to
//!    the completion of the next. Both are word cycles of the same length, so that equals
//!    the start-to-start interval, which is the larger of the two readings of SNK's
//!    interval: a finding is made only when even that is short. U-2438.
//! 2. **Watchdog about to expire.** The armed watchdog resets the machine
//!    3,244,030 master clocks after its last kick (S-NG-SYS quirk 14, consensus of MAME and
//!    Geolith, U-2407). The detector reports a kick that came after more than 7/8 of that
//!    period, and a run that ends with more than 7/8 elapsed since the last kick. The 7/8
//!    is the debugger's policy, not a hardware figure. The two reports count separately: a
//!    late kick is one occurrence, and the run that ends with the *next* interval past 7/8
//!    is another. A program that waits for the reset
//!    on purpose (a protection spin) is reported too, as it should be told.
//! 3. **More than 96 sprites on a line.** The chip evaluates sprites 1 to 381 and keeps
//!    the first 96 that cover a line (LSPC §2.4, SNK Hardware pp. 4 and 18, official).
//!    At the end of each field the detector counts the eligible sprites of every displayed
//!    line on the sprite list as it stands ([`NeoBoard::sprite_lines`]). A list that is
//!    rewritten during the field is seen only as it ends.
//! 4. **Z80 command with the NMI disabled.** The 68000's command write raises the Z80 NMI
//!    only when the Z80 has enabled it (S-NG-SYS quirk 10, consensus; level or pulse is
//!    U-2405). The detector reports a command posted while the gate was known to be closed.
//!    The gate is unknown from the start of a capture and after a reset (U-2439), and an
//!    unknown gate reports nothing.
//! 5. **Byte write to the low half of an LSPC register.** The chip ignores a byte write to
//!    an odd address in its window, and copies one to an even address into both halves
//!    (S-NG-SYS quirk 8, LSPC §1, consensus). The detector reports the ignored write with
//!    its address. The even write takes effect, so it is not reported.
//! 6. **Palette access in the picture.** A 68000 access to the palette RAM takes the colour
//!    output bus, and the wiki reports that the accessed colour shows for a moment on the
//!    screen (LSPC §4, visibility contract, single-source). The emulated LSPC does not draw
//!    it. The detector reports a read or a write that completes in the active
//!    rectangle of the board's grid (LSPC §§5.1, 9.7). The exact window is U-0734. Palette DMA of
//!    the Neo Geo CD is not a 68000 access and is not reported.
//! 7. **Read of an address nothing drives.** The references disagree on the value: MAME
//!    returns the next instruction word, Geolith and `FBNeo` all ones (S-NG-SYS quirk 19,
//!    U-2401), so a program that depends on it works in one emulator only. The detector
//!    takes the open status the board puts on the cycle. Opcode fetches are not
//!    reported, and neither are the memory card and battery RAM windows, which some boards
//!    lack and programs probe.
//!
//! Each detector keeps one finding per capture and counts the rest.

use alloc::{
    collections::{BTreeMap, VecDeque},
    string::String,
    vec,
    vec::Vec,
};
use core::mem;
use top_core::{
    CycleKind, NeoBusEvent, NeoResetCause,
    observe::{InputKind, InstructionStart, RegisterSample, StackBoundary},
};
use top_host_api::{
    AddressSpace, CdlConfig, CdlFlags, CdlSpaceSummary, CdlSummary, DebugError, MAX_TRACE_BYTES,
    MdProfilerView, NeoBeamGrid, NeoFaultKind, NeoFaultsView, NeoFinding, NeoSpacingRule, SourceId,
    Time, TraceConfig, TraceCpuMask, TraceLogView, TraceRegisters,
    evidence::{InstructionMapping, MappedStart},
};
use top_probe::{listing, symbols::Symbols};

use super::{
    neo::{NeoBoard, NeoCpu},
    profiler::{Banking, Log, Pass, PassMark},
    trace::MappedTrace,
};

/// Facts one pass may stage before it drops the rest.
pub(crate) const MAX_FACTS: usize = 1 << 19;
/// Bytes after an instruction's start that its own reads may reach.
const INSTRUCTION_WINDOW: u32 = 10;
/// Bytes each CPU's fetch cache holds.
const FETCH_CACHE: usize = 64;
/// Sprites per line the chip keeps (LSPC §2.4).
pub(crate) const SPRITE_LIMIT: u16 = 96;
/// The watchdog warns at this fraction of its period (numerator over denominator).
const WATCHDOG_WARN: (u64, u64) = (7, 8);
/// SNK's minimum intervals in 68000 cycles (LSPC §1.1).
const ADDRESS_TO_READ: u64 = 16;
const DATA_TO_CROSSING_ADDRESS: u64 = 16;
const DATA_TO_NEXT: u64 = 12;
/// Both broadcast standards use the same horizontal window (LSPC §§5.1, 9.7).
const PICTURE_DOTS: core::ops::Range<u32> = 28..348;

/// Whether a 68000 address selects the palette RAM. Both boards mirror it over this range.
const fn is_palette(addr: u32) -> bool {
    matches!(addr, 0x40_0000..=0x7f_ffff)
}

/// Whether a 68000 address belongs to a device that only some boards have: the memory card
/// and the battery RAM.
const fn is_optional(addr: u32) -> bool {
    matches!(addr, 0x80_0000..=0xbf_ffff | 0xd0_0000..=0xdf_ffff)
}

/// What a board contributes to the detectors.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct NeoFaultProfile {
    /// Ticks of the board's grid in one 68000 clock.
    pub(crate) cpu_cycle_ticks: u64,
    /// The 68000 address of the LSPC's eight word ports, when the board decodes them as
    /// the console does.
    pub(crate) lspc_ports: Option<u32>,
    /// Raster grid and visible physical lines for the selected video standard.
    pub(crate) picture: Option<(NeoBeamGrid, core::ops::Range<u32>)>,
}

impl NeoFaultProfile {
    /// A board that offers no detector input.
    pub(crate) const NONE: Self = Self {
        cpu_cycle_ticks: 0,
        lspc_ports: None,
        picture: None,
    };
}

/// What the observer stages for the tools that are on.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Capture {
    pub(crate) time: fn(u64) -> Time,
    /// Selected CPUs for instruction records (trace and/or code/data logger).
    pub(crate) insn: TraceCpuMask,
    trace: TraceCpuMask,
    /// Selected CPUs requesting register snapshots at instruction start.
    pub(crate) regs: TraceCpuMask,
    /// Every data access, for the logger.
    pub(crate) data: bool,
    /// Instruction starts and stack boundaries, for the profiler.
    pub(crate) profile: bool,
    /// The LSPC ports' base, for the detectors, which then also get the palette accesses.
    pub(crate) lspc: Option<u32>,
}

/// One staged fact of the pass in progress.
#[derive(Clone, Copy, Debug)]
pub(crate) enum Fact {
    Decoded {
        cpu: NeoCpu,
        start: u64,
        at: u64,
        offset: u8,
        data: [u8; 2],
    },
    Insn {
        cpu: NeoCpu,
        pc: u32,
        at: u64,
        /// Zero until the instruction ends.
        len: u8,
        bytes: [u8; MAX_TRACE_BYTES],
        registers: Option<TraceRegisters>,
    },
    Access {
        cpu: NeoCpu,
        addr: u32,
        size: u8,
        data: u32,
        write: bool,
        at: u64,
        pc: Option<u32>,
    },
    /// The 68000 read an address that no device drove.
    OpenRead { addr: u32, at: u64, pc: Option<u32> },
}

impl Fact {
    const fn at(&self) -> u64 {
        match *self {
            Self::Decoded { at, .. }
            | Self::Insn { at, .. }
            | Self::Access { at, .. }
            | Self::OpenRead { at, .. } => at,
        }
    }
}

/// A position of the stage, to return to when a pass is withdrawn.
#[derive(Clone)]
pub(crate) struct StageMark {
    facts: usize,
    mappings: usize,
    ring: [VecDeque<(u32, u8)>; 2],
    unfinished: [Option<Fact>; 2],
    open: [Option<usize>; 2],
    pending_regs: [Option<TraceRegisters>; 2],
    lost: u64,
    prof: PassMark,
}

/// The pass-local half of the tools: what the observer saw since the run began.
#[derive(Default)]
pub(crate) struct Stage {
    pub(crate) cap: Option<Capture>,
    facts: Vec<Fact>,
    /// Sparse, keyed by fact index. At most one mapping per staged start.
    mappings: Vec<(usize, InstructionMapping)>,
    /// The staged instruction of each CPU that has not ended.
    open: [Option<usize>; 2],
    /// Register sample captured right before the next `ProbeEvent::Insn` of each CPU.
    pending_regs: [Option<TraceRegisters>; 2],
    ring: [VecDeque<(u32, u8)>; 2],
    lost: u64,
    pub(crate) prof: Pass,
}

fn offset(base: u32, n: usize, mask: u32) -> u32 {
    base.wrapping_add(u32::try_from(n).unwrap_or(0)) & mask
}

/// The length of the instruction at the start of `bytes`, or what the bytes allow when
/// they decode to nothing.
fn instruction_len(cpu: NeoCpu, pc: u32, bytes: &[u8]) -> u8 {
    let fallback = match cpu {
        NeoCpu::M68k => 2,
        NeoCpu::Z80 => 1,
    };
    let len = listing::decode(cpu.listing(), pc, bytes)
        .map_or_else(|| bytes.len().min(fallback), |row| row.bytes.len());
    u8::try_from(len.min(MAX_TRACE_BYTES)).unwrap_or(0)
}

impl Stage {
    pub(crate) fn mark(&self) -> StageMark {
        StageMark {
            facts: self.facts.len(),
            mappings: self.mappings.len(),
            ring: self.ring.clone(),
            unfinished: self.open.map(|index| index.map(|i| self.facts[i])),
            open: self.open,
            pending_regs: self.pending_regs,
            lost: self.lost,
            prof: self.prof.mark(),
        }
    }

    pub(crate) fn rewind(&mut self, mark: &StageMark) {
        self.facts.truncate(mark.facts);
        self.mappings.truncate(mark.mappings);
        self.ring.clone_from(&mark.ring);
        for (index, fact) in mark.open.into_iter().zip(mark.unfinished) {
            if let (Some(index), Some(fact)) = (index, fact) {
                self.facts[index] = fact;
            }
        }
        self.open = mark.open;
        self.pending_regs = mark.pending_regs;
        self.lost = mark.lost;
        self.prof.rewind(&mark.prof);
    }

    /// Forget everything staged, for a load or a rewound timeline.
    pub(crate) fn clear(&mut self) {
        self.facts.clear();
        self.mappings.clear();
        self.prof = Pass::default();
        self.open = [None; 2];
        self.pending_regs = [None; 2];
        self.lost = 0;
        for ring in &mut self.ring {
            ring.clear();
        }
    }

    /// Whether the active trace requests an architectural register snapshot for
    /// `master` right before its next instruction starts.
    pub(crate) fn wants_registers(&self, master: u8) -> bool {
        let Some(cap) = self.cap else {
            return false;
        };
        match master {
            0 => cap.regs.contains(TraceCpuMask::M68K),
            1 => cap.regs.contains(TraceCpuMask::Z80),
            _ => false,
        }
    }

    /// Buffer a register snapshot delivered right before `ProbeEvent::Insn`.
    pub(crate) fn registers(&mut self, sample: RegisterSample) {
        let slot = match sample {
            RegisterSample::M68k { .. } => 0,
            RegisterSample::Z80(_) => 1,
        };
        self.pending_regs[slot] = Some(super::trace::convert_registers(sample));
    }

    /// Seed a CPU's fetch cache with the bytes at its program counter, so the first
    /// instruction of an observed run has its opcode.
    pub(crate) fn seed(&mut self, cpu: NeoCpu, pc: u32, bytes: &[u8]) {
        let ring = &mut self.ring[usize::from(cpu.master())];
        ring.clear();
        for (n, &byte) in bytes.iter().enumerate() {
            ring.push_back((offset(pc, n, cpu.mask()), byte));
        }
    }

    fn remember(&mut self, cpu: NeoCpu, addr: u32, size: u8, data: u32) {
        let ring = &mut self.ring[usize::from(cpu.master())];
        for index in 0..size {
            let shift = 8 * u32::from(size - 1 - index);
            let byte = u8::try_from((data >> shift) & 0xff).unwrap_or(0);
            ring.push_back((addr.wrapping_add(u32::from(index)) & cpu.mask(), byte));
            if ring.len() > FETCH_CACHE {
                ring.pop_front();
            }
        }
    }

    /// The program counter of the instruction in progress on `cpu`.
    fn open_pc(&self, cpu: NeoCpu) -> Option<u32> {
        let index = self.open[usize::from(cpu.master())]?;
        match self.facts.get(index) {
            Some(&Fact::Insn { pc, .. }) => Some(pc),
            _ => None,
        }
    }

    // Keep the original trace order and register sample. A
    // profile starts only when decode confirms the opcode, possibly in the
    // next pass. Charge from the original Insn tick in either case.
    pub(crate) fn decoded_start(&mut self, cpu: NeoCpu, pc: u32, at: u64) -> bool {
        let Some(cap) = self.cap else {
            return false;
        };
        self.stage_start(cpu, pc, at, None, cap);
        cap.profile
    }

    pub(crate) fn decoded(&mut self, at: Time, part: &crate::neogeo::mapping::Decoded) {
        let Some(cap) = self.cap else {
            return;
        };
        let cpu = if part.master == 0 {
            NeoCpu::M68k
        } else {
            NeoCpu::Z80
        };
        if part.offset == 0 && cap.profile && part.profile {
            self.prof.start(
                part.master,
                MappedStart {
                    start: InstructionStart {
                        at: (cap.time)(part.start),
                        pc: part.origin.pc,
                        bank: None,
                    },
                    mapping: part.origin.mapping,
                },
            );
        }
        if !wants_cpu(cap.trace, cpu) || part.offset as usize >= MAX_TRACE_BYTES {
            return;
        }
        if self.facts.len() == MAX_FACTS {
            self.lost = self.lost.saturating_add(1);
            return;
        }
        if let (0, Some(mapping)) = (part.offset, part.origin.mapping) {
            self.mappings.push((self.facts.len(), mapping));
        }
        self.facts.push(Fact::Decoded {
            cpu,
            start: part.start,
            at: at.edge,
            offset: u8::try_from(part.offset).expect("bounded trace"),
            data: part.data,
        });
    }

    /// Only after withdrawal can a CD opcode have a published occurrence.
    pub(crate) fn qualify(&mut self, lookup: impl Fn(usize, u64) -> Option<InstructionMapping>) {
        self.prof.qualify(&lookup);
        for (index, fact) in self.facts.iter().enumerate() {
            let Fact::Decoded {
                cpu,
                start,
                offset: 0,
                ..
            } = *fact
            else {
                continue;
            };
            let Err(position) = self.mappings.binary_search_by_key(&index, |row| row.0) else {
                continue;
            };
            if let Some(mapping) = lookup(usize::from(cpu.master()), start) {
                self.mappings.insert(position, (index, mapping));
            }
        }
    }

    /// An instruction starts on `cpu`.
    pub(crate) fn insn(
        &mut self,
        cpu: NeoCpu,
        pc: u32,
        at: u64,
        mapping: Option<InstructionMapping>,
    ) {
        let Some(cap) = self.cap else {
            return;
        };
        if cap.profile {
            self.prof.start(
                cpu.master(),
                MappedStart {
                    start: InstructionStart {
                        at: (cap.time)(at),
                        pc,
                        bank: None,
                    },
                    mapping,
                },
            );
        }
        self.stage_start(cpu, pc, at, mapping, cap);
    }

    fn stage_start(
        &mut self,
        cpu: NeoCpu,
        pc: u32,
        at: u64,
        mapping: Option<InstructionMapping>,
        cap: Capture,
    ) {
        let master = usize::from(cpu.master());
        let registers = self.pending_regs[master].take();
        if !wants_cpu(cap.insn, cpu) {
            return;
        }
        if self.facts.len() < MAX_FACTS {
            if let Some(mapping) = mapping {
                self.mappings.push((self.facts.len(), mapping));
            }
            self.open[master] = Some(self.facts.len());
            self.facts.push(Fact::Insn {
                cpu,
                pc,
                at,
                len: 0,
                bytes: [0; MAX_TRACE_BYTES],
                registers: registers.filter(|_| wants_cpu(cap.regs, cpu)),
            });
        } else {
            self.open[master] = None;
            self.lost = self.lost.saturating_add(1);
        }
    }

    /// The instruction in progress on `cpu` ended: find its bytes.
    pub(crate) fn insn_end(&mut self, cpu: NeoCpu) {
        let master = usize::from(cpu.master());
        let Some(index) = self.open[master].take() else {
            return;
        };
        let Some(&Fact::Insn { pc, .. }) = self.facts.get(index) else {
            return;
        };
        let mut bytes = [0_u8; MAX_TRACE_BYTES];
        let mut found = 0;
        for (n, slot) in bytes.iter_mut().enumerate() {
            let address = offset(pc, n, cpu.mask());
            let Some(&(_, byte)) = self.ring[master].iter().rev().find(|&&(a, _)| a == address)
            else {
                break;
            };
            *slot = byte;
            found = n + 1;
        }
        let len = instruction_len(cpu, pc, &bytes[..found]);
        if let Some(Fact::Insn {
            len: stored_len,
            bytes: stored,
            ..
        }) = self.facts.get_mut(index)
        {
            *stored_len = len;
            *stored = bytes;
        }
    }

    /// A completed bus cycle of `cpu`.
    #[allow(clippy::too_many_arguments)] // The fields of one probe event.
    pub(crate) fn access(
        &mut self,
        cpu: NeoCpu,
        addr: u32,
        size: u8,
        data: u32,
        kind: CycleKind,
        at: u64,
        pc: Option<u32>,
    ) {
        let Some(cap) = self.cap else {
            return;
        };
        let addr = addr & cpu.mask();
        // The opcode fetch is its own kind. A Z80 operand and a 68000 extension word are
        // plain reads, so they count as program bytes while their instruction runs.
        let program = kind == CycleKind::Fetch
            || (kind == CycleKind::Read
                && (cpu == NeoCpu::Z80
                    || self.open_pc(cpu).is_some_and(|pc| {
                        addr.wrapping_sub(pc) & cpu.mask() < INSTRUCTION_WINDOW
                    })));
        if wants_cpu(cap.insn, cpu) && program {
            self.remember(cpu, addr, size, data);
        }
        let data_cycle = matches!(
            kind,
            CycleKind::Read | CycleKind::Write | CycleKind::RmwRead | CycleKind::RmwWrite
        );
        let port = cap.lspc.is_some_and(|base| {
            cpu == NeoCpu::M68k && (addr & 0xff_fff0 == base || is_palette(addr))
        });
        if data_cycle && (cap.data || port) {
            if self.facts.len() < MAX_FACTS {
                self.facts.push(Fact::Access {
                    cpu,
                    addr,
                    size,
                    data,
                    write: kind.is_write(),
                    at,
                    pc,
                });
            } else {
                self.lost = self.lost.saturating_add(1);
            }
        }
    }

    /// The 68000 completed a data read that no device drove.
    pub(crate) fn open_read(&mut self, addr: u32, at: u64, pc: Option<u32>) {
        let addr = addr & NeoCpu::M68k.mask();
        // The detectors are on when their ports are known.
        if self.cap.is_none_or(|cap| cap.lspc.is_none()) || is_optional(addr) {
            return;
        }
        if self.facts.len() < MAX_FACTS {
            self.facts.push(Fact::OpenRead { addr, at, pc });
        } else {
            self.lost = self.lost.saturating_add(1);
        }
    }

    /// A stack boundary was committed.
    pub(crate) fn boundary(
        &mut self,
        master: u8,
        boundary: StackBoundary,
        return_mapping: Option<InstructionMapping>,
    ) {
        if self.cap.is_some_and(|cap| cap.profile) {
            self.prof.boundary(master, boundary, return_mapping);
        }
    }

    /// `master` accepted a reset or halted.
    pub(crate) fn accept(&mut self, master: u8, kind: InputKind, at: u64) {
        if self.cap.is_some_and(|cap| cap.profile) {
            self.prof.accept(master, kind, at);
        }
    }
}

// ----- code/data logger -----

struct CdlTable {
    space: AddressSpace,
    flags: Vec<CdlFlags>,
    writable: bool,
}

/// The code/data logger over the board's physical blocks.
pub(crate) struct NeoCdl {
    config: CdlConfig,
    epoch: u64,
    tables: Vec<CdlTable>,
    ram_code_writes: u64,
}

const fn cpu_flag(cpu: NeoCpu) -> CdlFlags {
    match cpu {
        NeoCpu::M68k => CdlFlags::M68K,
        NeoCpu::Z80 => CdlFlags::Z80,
    }
}

fn wants_cpu(mask: TraceCpuMask, cpu: NeoCpu) -> bool {
    mask.contains(match cpu {
        NeoCpu::M68k => TraceCpuMask::M68K,
        NeoCpu::Z80 => TraceCpuMask::Z80,
    })
}

impl NeoCdl {
    fn new<B: NeoBoard>(config: CdlConfig, board: &B, epoch: u64) -> Self {
        let tables = B::CDL_SPACES
            .iter()
            .map(|&space| CdlTable {
                space,
                flags: vec![CdlFlags::NONE; board.storage(space).map_or(0, <[u8]>::len)],
                writable: B::FREEZABLE.contains(&space),
            })
            .collect();
        Self {
            config,
            epoch,
            tables,
            ram_code_writes: 0,
        }
    }

    fn mark(&mut self, space: AddressSpace, offset: u64, flags: CdlFlags, write: bool) {
        let Some(table) = self.tables.iter_mut().find(|table| table.space == space) else {
            return;
        };
        let Some(slot) = usize::try_from(offset)
            .ok()
            .and_then(|index| table.flags.get_mut(index))
        else {
            return;
        };
        let executed = slot.intersects(CdlFlags::CODE | CdlFlags::OPERAND);
        *slot |= flags;
        if write && table.writable && executed {
            *slot |= CdlFlags::MODIFIED_CODE;
            self.ram_code_writes = self.ram_code_writes.saturating_add(1);
        }
    }

    fn instruction<B: NeoBoard>(&mut self, board: &B, cpu: NeoCpu, pc: u32, len: u8) {
        if !wants_cpu(self.config.cpus, cpu) {
            return;
        }
        for n in 0..usize::from(len) {
            if let Some((space, at)) = board.cdl_target(cpu, offset(pc, n, cpu.mask())) {
                let kind = if n == 0 {
                    CdlFlags::CODE
                } else {
                    CdlFlags::OPERAND
                };
                self.mark(space, at, kind | cpu_flag(cpu), false);
            }
        }
    }

    fn access<B: NeoBoard>(
        &mut self,
        board: &B,
        cpu: NeoCpu,
        (addr, size): (u32, u8),
        write: bool,
    ) {
        if !wants_cpu(self.config.cpus, cpu) {
            return;
        }
        let kind = if write {
            CdlFlags::DATA_WRITE
        } else {
            CdlFlags::DATA_READ
        };
        for n in 0..usize::from(size) {
            if let Some((space, at)) = board.cdl_target(cpu, offset(addr, n, cpu.mask())) {
                self.mark(space, at, kind | cpu_flag(cpu), write);
            }
        }
    }

    pub(crate) fn read(
        &self,
        space: AddressSpace,
        offset: u64,
        len: usize,
    ) -> Result<Vec<CdlFlags>, DebugError> {
        let table = self
            .tables
            .iter()
            .find(|table| table.space == space)
            .ok_or(DebugError::InvalidTarget)?;
        let start = usize::try_from(offset).map_err(|_| DebugError::InvalidTarget)?;
        let end = start.checked_add(len).ok_or(DebugError::InvalidTarget)?;
        table
            .flags
            .get(start..end)
            .map(<[CdlFlags]>::to_vec)
            .ok_or(DebugError::InvalidTarget)
    }

    fn summary(&self) -> CdlSummary {
        let spaces = self
            .tables
            .iter()
            .map(|table| {
                let count = |flag: CdlFlags| {
                    table.flags.iter().filter(|f| f.intersects(flag)).count() as u64
                };
                CdlSpaceSummary {
                    space: table.space,
                    total_bytes: table.flags.len() as u64,
                    code_bytes: count(CdlFlags::CODE),
                    operand_bytes: count(CdlFlags::OPERAND),
                    data_read_bytes: count(CdlFlags::DATA_READ),
                    data_write_bytes: count(CdlFlags::DATA_WRITE),
                    modified_code_bytes: count(CdlFlags::MODIFIED_CODE),
                    unclassified_bytes: table.flags.iter().filter(|f| f.is_empty()).count() as u64,
                }
            })
            .collect();
        CdlSummary {
            config: Some(self.config),
            epoch: self.epoch,
            ram_code_writes: self.ram_code_writes,
            spaces,
        }
    }

    fn clear(&mut self, epoch: u64) {
        for table in &mut self.tables {
            table.flags.fill(CdlFlags::NONE);
        }
        self.ram_code_writes = 0;
        self.epoch = epoch;
    }

    /// The coverage as text: per block, every run of bytes with the same flags, and for a
    /// run of executed code its disassembly. Offsets are physical.
    pub(crate) fn export<B: NeoBoard>(&self, board: &B) -> String {
        use core::fmt::Write;
        let mut out = String::new();
        let _ = writeln!(
            out,
            "; TopEmu code/data log export ({}). This listing does not assemble.",
            board.bus_profile().board
        );
        let _ = writeln!(
            out,
            "; Ranges and instruction positions are physical byte offsets into each block.\n\
             ; Logical PCs are unknown. PC-relative operands are unresolved.\n\
             ; Flags: C code, O operand, \
             R data read, W data write, M modified code, 6 68000, Z Z80"
        );
        for table in &self.tables {
            let name = B::SPACES
                .iter()
                .find(|&&(space, _)| space == table.space)
                .map_or("block", |&(_, name)| name);
            let _ = writeln!(
                out,
                "\n; block {} {name}, {} bytes",
                table.space.0,
                table.flags.len()
            );
            let bytes = board.storage(table.space).unwrap_or(&[]);
            let mut start = 0;
            while start < table.flags.len() {
                let flags = table.flags[start];
                let mut end = start + 1;
                while end < table.flags.len() && table.flags[end] == flags {
                    end += 1;
                }
                if !flags.is_empty() {
                    let _ = writeln!(out, "${start:06X}-${:06X} {}", end - 1, flag_letters(flags));
                    if flags.intersects(CdlFlags::CODE) {
                        for at in start..end {
                            disassemble(&mut out, &table.flags, bytes, at);
                        }
                    }
                }
                start = end;
            }
        }
        out
    }
}

fn flag_letters(flags: CdlFlags) -> String {
    [
        (CdlFlags::CODE, 'C'),
        (CdlFlags::OPERAND, 'O'),
        (CdlFlags::DATA_READ, 'R'),
        (CdlFlags::DATA_WRITE, 'W'),
        (CdlFlags::MODIFIED_CODE, 'M'),
        (CdlFlags::M68K, '6'),
        (CdlFlags::Z80, 'Z'),
    ]
    .into_iter()
    .filter(|&(flag, _)| flags.intersects(flag))
    .map(|(_, letter)| letter)
    .collect()
}

/// A CODE byte and its OPERAND bytes occupy different flag runs. Never start a
/// second instruction in an operand or complete one with unlogged bytes.
fn disassemble(out: &mut String, flags: &[CdlFlags], bytes: &[u8], at: usize) {
    use core::fmt::Write;
    let cpu = if flags[at].intersects(CdlFlags::M68K) {
        NeoCpu::M68k
    } else {
        NeoCpu::Z80
    };
    let operand = CdlFlags::OPERAND | cpu_flag(cpu);
    let len = 1 + flags[at + 1..]
        .iter()
        .take(MAX_TRACE_BYTES - 1)
        .take_while(|flag| flag.contains(operand))
        .count();
    // Zero is a placeholder for decoding only. Discard every operand whose
    // rendering depends on this PC, including 68000 PC-indexed addresses.
    let Some(row) = bytes
        .get(at..at + len)
        .and_then(|window| listing::decode(cpu.listing(), 0, window))
    else {
        return;
    };
    let mut hex = String::new();
    for byte in row.bytes {
        let _ = write!(hex, "{byte:02X}");
    }
    if row.relative_target.is_some() {
        let mnemonic = row.instruction.split_whitespace().next().unwrap_or("?");
        let _ = writeln!(
            out,
            "    ${at:06X}  {hex:<20} {mnemonic} <PC-relative unresolved>"
        );
    } else {
        let _ = writeln!(out, "    ${at:06X}  {hex:<20} {}", row.instruction);
    }
}

// ----- guest-fault detectors -----

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum LastAccess {
    AddressWrite,
    DataWrite,
    Other,
}

#[derive(Clone, Copy, Debug, Default)]
struct Vram {
    /// The address register, once a program wrote it.
    address: Option<u16>,
    modulo: u16,
    last: Option<(LastAccess, u64)>,
}

/// The detectors' state and findings.
pub(crate) struct NeoFaults {
    profile: NeoFaultProfile,
    watchdog_ticks: u64,
    time: fn(u64) -> Time,
    found: BTreeMap<NeoFaultKind, NeoFinding>,
    gaps: u64,
    epoch: u64,
    anchored: bool,
    vram: Vram,
    last_kick: Option<u64>,
    armed: Option<bool>,
    /// The kick time a warning was already made for.
    warned_for: Option<u64>,
    nmi_enabled: Option<bool>,
}

impl NeoFaults {
    fn new<B: NeoBoard>(board: &B, epoch: u64) -> Self {
        Self {
            profile: board.fault_profile(),
            watchdog_ticks: board.bus_profile().watchdog_period_ticks,
            time: board.bus_time(),
            found: BTreeMap::new(),
            gaps: 0,
            epoch,
            anchored: false,
            vram: Vram::default(),
            last_kick: None,
            armed: None,
            warned_for: None,
            nmi_enabled: None,
        }
    }

    /// What spans runs is lost: a state the detectors cannot follow across a gap.
    fn gap(&mut self) {
        if self.anchored {
            self.gaps = self.gaps.saturating_add(1);
        }
        self.anchored = true;
        self.forget();
    }

    /// Drop the state that spans runs.
    fn forget(&mut self) {
        self.vram = Vram::default();
        self.last_kick = None;
        self.armed = None;
        self.warned_for = None;
        self.nmi_enabled = None;
    }

    fn clear(&mut self, epoch: u64) {
        self.found.clear();
        self.epoch = epoch;
    }

    #[allow(clippy::too_many_arguments)] // The fields of one finding.
    fn record(
        &mut self,
        kind: NeoFaultKind,
        at: u64,
        source: Option<SourceId>,
        pc: Option<u32>,
        (measured, bound): (u64, u64),
        line: Option<u16>,
        rule: Option<NeoSpacingRule>,
    ) {
        let time = (self.time)(at);
        if let Some(found) = self.found.get_mut(&kind) {
            found.count = found.count.saturating_add(1);
            found.last = time;
            let worse = if kind == NeoFaultKind::VramSpacing {
                measured < found.worst
            } else {
                measured > found.worst
            };
            if worse {
                found.worst = measured;
                if kind == NeoFaultKind::SpriteOverflow {
                    found.line = line;
                }
            }
            return;
        }
        self.found.insert(
            kind,
            NeoFinding {
                kind,
                first: time,
                last: time,
                count: 1,
                source,
                pc,
                measured,
                bound,
                worst: measured,
                line,
                rule,
            },
        );
    }

    /// An access of the 68000 to one of the LSPC's ports. With the code/data log on, the
    /// facts also carry every other access of both CPUs.
    fn port(&mut self, fact: &Fact) {
        let Fact::Access {
            cpu: NeoCpu::M68k,
            addr,
            size,
            data,
            write,
            at,
            pc,
        } = *fact
        else {
            return;
        };
        if self.profile.lspc_ports != Some(addr & 0xff_fff0) {
            return;
        }
        if write && size == 1 && addr & 1 != 0 {
            self.record(
                NeoFaultKind::LspcLowByteWrite,
                at,
                Some(NeoCpu::M68k.source()),
                pc,
                (u64::from(addr), 0),
                None,
                None,
            );
            return;
        }
        if size == 2 {
            self.spacing(addr, data, write, at, pc);
        }
    }

    /// An access of the 68000 to the palette RAM while the beam draws the picture.
    fn palette(&mut self, fact: &Fact) {
        let Fact::Access {
            cpu: NeoCpu::M68k,
            addr,
            at,
            pc,
            ..
        } = *fact
        else {
            return;
        };
        let Some((grid, lines)) = self.profile.picture.as_ref().filter(|_| is_palette(addr)) else {
            return;
        };
        let beam = grid.beam(at);
        if lines.contains(&beam.line) && PICTURE_DOTS.contains(&beam.dot) {
            self.record(
                NeoFaultKind::PaletteInPicture,
                at,
                Some(NeoCpu::M68k.source()),
                pc,
                (u64::from(addr), 0),
                u16::try_from(beam.line - lines.start).ok(),
                None,
            );
        }
    }

    /// A read that no device drove.
    fn open_read(&mut self, fact: &Fact) {
        if let Fact::OpenRead { addr, at, pc } = *fact {
            self.record(
                NeoFaultKind::OpenBusRead,
                at,
                Some(NeoCpu::M68k.source()),
                pc,
                (u64::from(addr), 0),
                None,
                None,
            );
        }
    }

    /// The minimum time between two word accesses of the 68000 to the VRAM ports.
    fn spacing(&mut self, addr: u32, data: u32, write: bool, at: u64, pc: Option<u32>) {
        let cycle = self.profile.cpu_cycle_ticks;
        if cycle == 0 {
            return;
        }
        let port = (addr >> 1) & 7;
        let value = u16::try_from(data & 0xffff).unwrap_or(0);
        let since = |last: Option<(LastAccess, u64)>, wanted: LastAccess| {
            last.filter(|&(kind, _)| kind == wanted)
                .map(|(_, then)| at.saturating_sub(then) / cycle)
        };
        let source = Some(NeoCpu::M68k.source());
        if write {
            match port {
                0 => {
                    if let (Some(cycles), Some(current)) = (
                        since(self.vram.last, LastAccess::DataWrite),
                        self.vram.address,
                    ) {
                        let crossing = (current ^ value) & 0x8000 != 0;
                        let (bound, rule) = if crossing {
                            (
                                DATA_TO_CROSSING_ADDRESS,
                                NeoSpacingRule::DataToCrossingAddress,
                            )
                        } else {
                            (DATA_TO_NEXT, NeoSpacingRule::DataToNext)
                        };
                        if cycles < bound {
                            self.record(
                                NeoFaultKind::VramSpacing,
                                at,
                                source,
                                pc,
                                (cycles, bound),
                                None,
                                Some(rule),
                            );
                        }
                    }
                    self.vram.address = Some(value);
                    self.vram.last = Some((LastAccess::AddressWrite, at));
                }
                1 => {
                    if let Some(cycles) = since(self.vram.last, LastAccess::DataWrite)
                        && cycles < DATA_TO_NEXT
                    {
                        self.record(
                            NeoFaultKind::VramSpacing,
                            at,
                            source,
                            pc,
                            (cycles, DATA_TO_NEXT),
                            None,
                            Some(NeoSpacingRule::DataToNext),
                        );
                    }
                    // The sum wraps within the zone and keeps its A15 (LSPC §1).
                    self.vram.address = self.vram.address.map(|current| {
                        (current & 0x8000) | (current.wrapping_add(self.vram.modulo) & 0x7fff)
                    });
                    self.vram.last = Some((LastAccess::DataWrite, at));
                }
                2 => self.vram.modulo = value,
                _ => {}
            }
        // Ports 0 and 1 read the VRAM word, and ports 4 and 5 ($3C0008, $3C000A) are their
        // read aliases (LSPC §1).
        } else if matches!(port, 0 | 1 | 4 | 5) {
            if let Some(cycles) = since(self.vram.last, LastAccess::AddressWrite)
                && cycles < ADDRESS_TO_READ
            {
                self.record(
                    NeoFaultKind::VramSpacing,
                    at,
                    source,
                    pc,
                    (cycles, ADDRESS_TO_READ),
                    None,
                    Some(NeoSpacingRule::AddressToRead),
                );
            }
            self.vram.last = Some((LastAccess::Other, at));
        }
    }

    fn warn_threshold(&self) -> Option<u64> {
        (self.watchdog_ticks != 0).then(|| self.watchdog_ticks / WATCHDOG_WARN.1 * WATCHDOG_WARN.0)
    }

    fn bus(&mut self, event: NeoBusEvent) {
        match event {
            NeoBusEvent::WatchdogKick { at } => {
                if let (Some(last), Some(warn)) = (self.last_kick, self.warn_threshold()) {
                    let elapsed = at.saturating_sub(last);
                    if elapsed >= warn {
                        self.record(
                            NeoFaultKind::WatchdogNearExpiry,
                            at,
                            Some(NeoCpu::M68k.source()),
                            None,
                            (elapsed, self.watchdog_ticks),
                            None,
                            None,
                        );
                    }
                }
                self.last_kick = Some(at);
            }
            NeoBusEvent::WatchdogArm { armed, at } => {
                if armed {
                    self.last_kick = Some(at);
                }
                self.armed = Some(armed);
            }
            NeoBusEvent::NmiGate { enabled, .. } => self.nmi_enabled = Some(enabled),
            NeoBusEvent::CommandPost { value, nmi, at } => {
                if self.nmi_enabled == Some(false) && !nmi {
                    self.record(
                        NeoFaultKind::CommandNmiDisabled,
                        at,
                        Some(NeoCpu::M68k.source()),
                        None,
                        (u64::from(value), 0),
                        None,
                        None,
                    );
                }
            }
            NeoBusEvent::Reset { cause, at } => {
                self.nmi_enabled = None;
                self.vram = Vram::default();
                self.last_kick = match cause {
                    NeoResetCause::Watchdog => Some(at),
                    NeoResetCause::Host => None,
                };
                self.warned_for = None;
            }
            _ => {}
        }
    }

    /// The run ended at `cut`: a watchdog that went unkicked for most of its period.
    fn run_end(&mut self, cut: u64) {
        let (Some(last), Some(warn), Some(true)) =
            (self.last_kick, self.warn_threshold(), self.armed)
        else {
            return;
        };
        let elapsed = cut.saturating_sub(last);
        if elapsed >= warn && self.warned_for != Some(last) {
            self.warned_for = Some(last);
            self.record(
                NeoFaultKind::WatchdogNearExpiry,
                cut,
                None,
                None,
                (elapsed, self.watchdog_ticks),
                None,
                None,
            );
        }
    }

    /// Fold one retained run. Accesses and bus facts are merged in order of their edge.
    fn fold(&mut self, facts: &[Fact], bus: &[NeoBusEvent], cut: u64) {
        let mut bus = bus.iter().filter(|event| event.at() < cut).peekable();
        for fact in facts.iter().filter(|fact| fact.at() < cut) {
            while let Some(event) = bus.next_if(|event| event.at() <= fact.at()) {
                self.bus(*event);
            }
            if matches!(fact, Fact::Access { .. }) {
                self.port(fact);
                self.palette(fact);
            }
            self.open_read(fact);
        }
        for event in bus {
            self.bus(*event);
        }
        self.run_end(cut);
    }

    /// The end of a field: count the sprites on each displayed line.
    fn field(&mut self, counts: &[u16], at: u64) {
        let worst = counts
            .iter()
            .enumerate()
            .max_by_key(|&(line, &count)| (count, core::cmp::Reverse(line)));
        if let Some((line, &count)) = worst
            && count > SPRITE_LIMIT
        {
            self.record(
                NeoFaultKind::SpriteOverflow,
                at,
                None,
                None,
                (u64::from(count), u64::from(SPRITE_LIMIT)),
                u16::try_from(line).ok(),
                None,
            );
        }
    }

    fn view(&self) -> NeoFaultsView {
        NeoFaultsView {
            found: NeoFaultKind::ALL
                .iter()
                .filter_map(|kind| self.found.get(kind).copied())
                .collect(),
            gaps: self.gaps,
            epoch: self.epoch,
        }
    }
}

// ----- the tools together -----

/// Trace, logger, profiler and detectors of one debugger.
#[derive(Default)]
pub(crate) struct Analysis {
    trace: Option<MappedTrace>,
    cdl: Option<NeoCdl>,
    profile: Option<Log>,
    faults: Option<NeoFaults>,
    symbols: Symbols,
    epoch: u64,
}

/// The bytes at a CPU's program counter, from storage at the cut.
fn peek<B: NeoBoard>(board: &B, cpu: NeoCpu, pc: u32) -> Vec<u8> {
    (0..MAX_TRACE_BYTES)
        .map_while(|n| {
            let address = offset(pc, n, cpu.mask());
            match cpu {
                NeoCpu::M68k => board.main_byte(address),
                NeoCpu::Z80 => board.sound_byte(u16::try_from(address).ok()?),
            }
        })
        .collect()
}

/// Operand reads share the data bus. Count a Z80 operand only once. The
/// 68000 also prefetches the next word, indistinguishable from a data read.
fn is_operand(cpu: NeoCpu, addr: u32, size: u8, (pc, len, seen): &mut (u32, u8, u16)) -> bool {
    let index = addr.wrapping_sub(*pc) & cpu.mask();
    match cpu {
        NeoCpu::M68k => size == 2 && index < u32::from(*len) + 2,
        NeoCpu::Z80 => {
            let hit = (1..u32::from(*len)).contains(&index) && *seen & (1_u16 << index) == 0;
            if hit {
                *seen |= 1_u16 << index;
            }
            hit
        }
    }
}

impl Analysis {
    fn next_epoch(&mut self) -> u64 {
        self.epoch = self.epoch.wrapping_add(1);
        self.epoch
    }

    /// Whether any tool is on, so the run must take the observed path.
    pub(crate) const fn active(&self) -> bool {
        self.trace.is_some()
            || self.cdl.is_some()
            || self.profile.is_some()
            || self.faults.is_some()
    }

    /// Whether the detectors need the board's bus facts.
    pub(crate) const fn wants_bus(&self) -> bool {
        self.faults.is_some()
    }

    fn capture<B: NeoBoard>(&self, board: &B) -> Option<Capture> {
        let trace_cpus = self
            .trace
            .as_ref()
            .map_or(TraceCpuMask::NONE, |trace| trace.config().cpus);
        let cdl_cpus = self
            .cdl
            .as_ref()
            .map_or(TraceCpuMask::NONE, |cdl| cdl.config.cpus);
        let regs = self
            .trace
            .as_ref()
            .filter(|trace| trace.config().capture_registers)
            .map_or(TraceCpuMask::NONE, |trace| trace.config().cpus);
        self.active().then(|| Capture {
            time: board.bus_time(),
            insn: trace_cpus | cdl_cpus,
            trace: trace_cpus,
            regs,
            data: self.cdl.is_some(),
            profile: self.profile.is_some(),
            lspc: self
                .faults
                .as_ref()
                .and_then(|faults| faults.profile.lspc_ports),
        })
    }

    /// Refresh what the observer stages after a tool was turned on or off.
    pub(crate) fn refresh<B: NeoBoard>(&self, board: &B, stage: &mut Stage) {
        stage.cap = self.capture(board);
        stage.clear();
    }

    // trace

    pub(crate) fn trace_config(&self) -> Option<TraceConfig> {
        self.trace.as_ref().map(MappedTrace::config)
    }

    pub(crate) fn set_trace(&mut self, config: Option<TraceConfig>) -> Result<(), DebugError> {
        let Some(config) = config else {
            self.trace = None;
            self.next_epoch();
            return Ok(());
        };
        if !config.is_valid_for(TraceCpuMask::BOTH) {
            return Err(DebugError::InvalidTarget);
        }
        let epoch = self.next_epoch();
        self.trace = Some(MappedTrace::new(config, epoch));
        Ok(())
    }

    pub(crate) fn trace_view(&self) -> TraceLogView {
        self.trace
            .as_ref()
            .map_or_else(TraceLogView::default, MappedTrace::view)
    }

    pub(crate) fn clear_trace(&mut self) -> Result<(), DebugError> {
        let epoch = self.next_epoch();
        self.trace
            .as_mut()
            .ok_or(DebugError::Unavailable)?
            .clear(epoch);
        Ok(())
    }

    // code/data logger

    pub(crate) fn cdl_config(&self) -> Option<CdlConfig> {
        self.cdl.as_ref().map(|cdl| cdl.config)
    }

    pub(crate) fn set_cdl<B: NeoBoard>(
        &mut self,
        board: &B,
        config: Option<CdlConfig>,
    ) -> Result<(), DebugError> {
        let Some(config) = config else {
            self.cdl = None;
            self.next_epoch();
            return Ok(());
        };
        if !config.cpus.is_valid_for(TraceCpuMask::BOTH) {
            return Err(DebugError::InvalidTarget);
        }
        let epoch = self.next_epoch();
        self.cdl = Some(NeoCdl::new(config, board, epoch));
        Ok(())
    }

    pub(crate) fn cdl(&self) -> Result<&NeoCdl, DebugError> {
        self.cdl.as_ref().ok_or(DebugError::Unavailable)
    }

    pub(crate) fn cdl_summary(&self) -> CdlSummary {
        self.cdl
            .as_ref()
            .map_or_else(CdlSummary::default, NeoCdl::summary)
    }

    pub(crate) fn clear_cdl(&mut self) -> Result<(), DebugError> {
        let epoch = self.next_epoch();
        self.cdl
            .as_mut()
            .ok_or(DebugError::Unavailable)?
            .clear(epoch);
        Ok(())
    }

    // profiler

    pub(crate) const fn profiler_enabled(&self) -> bool {
        self.profile.is_some()
    }

    pub(crate) fn set_profiler<B: NeoBoard>(&mut self, enabled: bool) {
        if enabled == self.profile.is_some() {
            return;
        }
        let epoch = self.next_epoch();
        self.profile = enabled.then(|| {
            Log::with_banking(
                epoch,
                if B::BANKED {
                    Banking::Reported
                } else {
                    Banking::None
                },
            )
        });
    }

    pub(crate) fn profiler_view(&self) -> Result<MdProfilerView, DebugError> {
        self.profile
            .as_ref()
            .map(|log| log.view(&self.symbols))
            .ok_or(DebugError::Unavailable)
    }

    pub(crate) fn clear_profiler<B: NeoBoard>(&mut self) -> Result<(), DebugError> {
        if self.profile.is_none() {
            return Err(DebugError::Unavailable);
        }
        self.profile = None;
        self.set_profiler::<B>(true);
        Ok(())
    }

    // detectors

    pub(crate) const fn faults_enabled(&self) -> bool {
        self.faults.is_some()
    }

    pub(crate) fn set_faults<B: NeoBoard>(&mut self, board: &B, enabled: bool) {
        if enabled == self.faults.is_some() {
            return;
        }
        let epoch = self.next_epoch();
        self.faults = enabled.then(|| NeoFaults::new(board, epoch));
    }

    pub(crate) fn faults_view(&self) -> Result<NeoFaultsView, DebugError> {
        self.faults
            .as_ref()
            .map(NeoFaults::view)
            .ok_or(DebugError::Unavailable)
    }

    pub(crate) fn clear_faults(&mut self) -> Result<(), DebugError> {
        let epoch = self.next_epoch();
        self.faults
            .as_mut()
            .ok_or(DebugError::Unavailable)?
            .clear(epoch);
        Ok(())
    }

    /// Turn every tool off, for an integrity claim.
    pub(crate) fn off(&mut self) {
        self.trace = None;
        self.cdl = None;
        self.profile = None;
        self.faults = None;
        self.next_epoch();
    }

    /// The timeline was replaced (a load, a rewind): what spanned it is gone, the
    /// coverage the logger and the detectors found is kept.
    pub(crate) fn discontinuity(&mut self) {
        let epoch = self.next_epoch();
        if let Some(trace) = &mut self.trace {
            trace.clear(epoch);
        }
        if let Some(cdl) = &mut self.cdl {
            cdl.epoch = epoch;
        }
        if let Some(log) = self.profile.take() {
            let banking = log.banking();
            self.profile = Some(Log::with_banking(epoch, banking));
        }
        if let Some(faults) = &mut self.faults {
            faults.epoch = epoch;
            faults.anchored = false;
            faults.forget();
        }
    }

    /// A run starts at `cut`. `gap` is whether execution was unobserved before it.
    pub(crate) fn begin<B: NeoBoard>(
        &mut self,
        stage: &mut Stage,
        board: &B,
        cut: Time,
        gap: bool,
    ) {
        if !self.active() {
            stage.cap = None;
            return;
        }
        stage.cap = self.capture(board);
        if gap && self.trace.as_ref().is_some_and(MappedTrace::has_history) {
            let epoch = self.next_epoch();
            if let Some(trace) = &mut self.trace {
                trace.clear(epoch);
            }
        }
        if gap && let Some(faults) = &mut self.faults {
            faults.gap();
        }
        if let Some(log) = &mut self.profile {
            log.sync(cut, board.debug_epoch());
            stage.prof = log.begin();
        }
        if let Some(cap) = stage.cap.filter(|cap| !B::BANKED || cap.data) {
            for cpu in [NeoCpu::M68k, NeoCpu::Z80] {
                if !wants_cpu(cap.insn, cpu) {
                    continue;
                }
                match board.location_pc(cpu) {
                    Some(pc) => stage.seed(cpu, pc, &peek(board, cpu, pc)),
                    None => stage.seed(cpu, 0, &[]),
                }
            }
        }
    }

    /// Fold the run that ended at `cut`. `retained` is false for a run that left no
    /// prefix to keep.
    pub(crate) fn finish<B: NeoBoard>(
        &mut self,
        stage: &mut Stage,
        board: &B,
        cut: Time,
        retained: bool,
        bus: &[NeoBusEvent],
    ) {
        let facts = mem::take(&mut stage.facts);
        let mappings = mem::take(&mut stage.mappings);
        stage.open = [None; 2];
        stage.pending_regs = [None; 2];
        let lost = mem::take(&mut stage.lost);
        let pass = mem::take(&mut stage.prof);
        if let Some(log) = &mut self.profile {
            log.finish_at(pass, retained.then_some(cut), &self.symbols);
        }
        if !retained {
            if let Some(faults) = &mut self.faults {
                faults.gap();
            }
            return;
        }
        self.fold_instructions(board, cut, &facts, &mappings);
        if let Some(trace) = &mut self.trace {
            trace.lose(lost);
        }
        if let Some(faults) = &mut self.faults {
            if lost != 0 {
                faults.gap();
            }
            faults.fold(&facts, bus, cut.edge);
        }
    }

    fn fold_instructions<B: NeoBoard>(
        &mut self,
        board: &B,
        cut: Time,
        facts: &[Fact],
        mappings: &[(usize, InstructionMapping)],
    ) {
        let time = board.bus_time();
        let mut current: [Option<(u32, u8, u16)>; 2] = [None; 2];
        for (index, fact) in facts
            .iter()
            .enumerate()
            .filter(|(_, fact)| fact.at() < cut.edge)
        {
            let mapping = mappings
                .binary_search_by_key(&index, |row| row.0)
                .ok()
                .map(|i| mappings[i].1);
            match *fact {
                Fact::OpenRead { .. } => {}
                Fact::Decoded {
                    cpu,
                    start,
                    offset,
                    data,
                    ..
                } => {
                    if let Some(trace) = &mut self.trace {
                        let count = if cpu == NeoCpu::M68k { 2 } else { 1 };
                        trace.decoded(cpu.source(), time(start), offset, &data[..count], mapping);
                    }
                }
                Fact::Insn {
                    cpu,
                    pc,
                    at,
                    mut len,
                    registers,
                    ..
                } => {
                    if len == 0 && mapping.is_none() && self.cdl.is_some() {
                        // Only legacy rows permit a best-effort peek at the cut.
                        let seen = peek(board, cpu, pc);
                        len = instruction_len(cpu, pc, &seen);
                    }
                    current[usize::from(cpu.master())] = Some((pc, len, 0));
                    if let Some(trace) = self
                        .trace
                        .as_mut()
                        .filter(|log| wants_cpu(log.config().cpus, cpu))
                    {
                        let start = InstructionStart {
                            at: time(at),
                            pc,
                            bank: None,
                        };
                        // Both boards append only actual decode callbacks to
                        // trace rows. The fetch cache above serves v1 CDL.
                        let (bytes, len) = ([0; MAX_TRACE_BYTES], 0);
                        trace.record(
                            cpu.source(),
                            MappedStart { start, mapping },
                            bytes,
                            len,
                            registers,
                        );
                    }
                    if let Some(cdl) = &mut self.cdl {
                        cdl.instruction(board, cpu, pc, len);
                    }
                }
                Fact::Access {
                    cpu,
                    addr,
                    size,
                    write,
                    ..
                } => {
                    if let Some(cdl) = &mut self.cdl {
                        let operand = !write
                            && current[usize::from(cpu.master())]
                                .as_mut()
                                .is_some_and(|state| is_operand(cpu, addr, size, state));
                        if !operand {
                            cdl.access(board, cpu, (addr, size), write);
                        }
                    }
                }
            }
        }
    }

    /// The end of a field at `at`: the sprite count of every displayed line.
    pub(crate) fn field<B: NeoBoard>(&mut self, board: &B, at: Time) {
        if let Some(faults) = &mut self.faults
            && let Some(counts) = board.sprite_lines()
        {
            faults.field(&counts, at.edge);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn physical_listing_hides_relative_operands_on_both_cpus() {
        for (cpu, bytes, mnemonic) in [
            (CdlFlags::Z80, &[0x18, 0x10][..], "JR"),
            (CdlFlags::M68K, &[0x41, 0xfb, 0x00, 0x10], "LEA"),
        ] {
            let mut flags = vec![cpu | CdlFlags::OPERAND; bytes.len()];
            flags[0] = cpu | CdlFlags::CODE;
            let mut text = String::new();
            disassemble(&mut text, &flags, bytes, 0);
            assert!(
                text.contains(mnemonic) && text.trim_end().ends_with("<PC-relative unresolved>")
            );
            assert_eq!(text.matches('$').count(), 1);
        }
    }

    fn faults() -> NeoFaults {
        NeoFaults {
            profile: NeoFaultProfile {
                cpu_cycle_ticks: 10,
                lspc_ports: Some(0x3c_0000),
                picture: Some((NeoBeamGrid::new(10, 384, 264, 248), 24..248)),
            },
            watchdog_ticks: 8_000,
            time: Time::ngcd,
            found: BTreeMap::new(),
            gaps: 0,
            epoch: 0,
            anchored: true,
            vram: Vram::default(),
            last_kick: None,
            armed: None,
            warned_for: None,
            nmi_enabled: None,
        }
    }

    fn word(port: u32, data: u32, write: bool, at: u64) -> Fact {
        Fact::Access {
            cpu: NeoCpu::M68k,
            addr: 0x3c_0000 + 2 * port,
            size: 2,
            data,
            write,
            at,
            pc: Some(0x1000),
        }
    }

    #[test]
    fn spacing_below_the_minimum_is_found_and_enough_is_not() {
        let mut f = faults();
        // Address write, then a read 15 cycles later (150 ticks): short.
        f.port(&word(0, 0x0100, true, 1_000));
        f.port(&word(1, 0, false, 1_150));
        // Address write, then a read 16 cycles later: enough.
        f.port(&word(0, 0x0100, true, 2_000));
        f.port(&word(1, 0, false, 2_160));
        let view = f.view();
        assert_eq!(view.found.len(), 1);
        let found = view.found[0];
        assert_eq!(found.kind, NeoFaultKind::VramSpacing);
        assert_eq!(found.rule, Some(NeoSpacingRule::AddressToRead));
        assert_eq!((found.measured, found.bound, found.count), (15, 16, 1));
    }

    #[test]
    fn data_writes_use_twelve_cycles_and_a_zone_crossing_sixteen() {
        let mut f = faults();
        f.port(&word(0, 0x0100, true, 0));
        f.port(&word(2, 1, true, 5));
        f.port(&word(1, 7, true, 1_000));
        // 11 cycles to the next data write: short.
        f.port(&word(1, 8, true, 1_110));
        // 12 cycles later: enough.
        f.port(&word(1, 9, true, 1_230));
        // 15 cycles to an address write into the other zone: short for a crossing.
        f.port(&word(0, 0x8100, true, 1_380));
        let view = f.view();
        assert_eq!(view.found.len(), 1);
        assert_eq!(view.found[0].count, 2);
        assert_eq!(view.found[0].worst, 11);
        assert_eq!(view.found[0].rule, Some(NeoSpacingRule::DataToNext));
    }

    #[test]
    fn only_a_low_byte_write_is_ignored_by_the_chip() {
        let mut f = faults();
        let byte = |addr, write| Fact::Access {
            cpu: NeoCpu::M68k,
            addr,
            size: 1,
            data: 0x5a,
            write,
            at: 100,
            pc: Some(0x1000),
        };
        f.port(&byte(0x3c_0002, true));
        f.port(&byte(0x3c_0003, false));
        f.port(&word(1, 0x5a5a, true, 200));
        assert!(f.found.is_empty());
        f.port(&byte(0x3c_0003, true));
        f.port(&byte(0x3c_0001, true));
        let found = f.view().found[0];
        assert_eq!(found.kind, NeoFaultKind::LspcLowByteWrite);
        assert_eq!((found.measured, found.count), (0x3c_0003, 2));
        assert_eq!(found.pc, Some(0x1000));
    }

    #[test]
    fn a_palette_access_is_reported_only_while_the_picture_is_drawn() {
        // Ticks of a physical line and dot. The grid starts a field on line 248.
        let tick = |line: u64, dot: u64| ((line + 264 - 248) % 264 * 384 + dot) * 10;
        let access = |cpu, addr, write, at| Fact::Access {
            cpu,
            addr,
            size: 2,
            data: 0x7fff,
            write,
            at,
            pc: Some(0x1000),
        };
        let mut f = faults();
        // Blanking lines and the porches at both ends of the first picture line.
        for (line, dot) in [(23, 100), (248, 100), (24, 27), (24, 348)] {
            f.palette(&access(NeoCpu::M68k, 0x40_0000, true, tick(line, dot)));
        }
        // Another address, and the other CPU.
        f.palette(&access(NeoCpu::M68k, 0x3c_0002, true, tick(100, 100)));
        f.palette(&access(NeoCpu::Z80, 0x40_0000, true, tick(100, 100)));
        assert!(f.found.is_empty());
        f.palette(&access(NeoCpu::M68k, 0x40_0012, true, tick(24, 28)));
        f.palette(&access(NeoCpu::M68k, 0x40_2000, false, tick(247, 347)));
        let found = f.view().found[0];
        assert_eq!(found.kind, NeoFaultKind::PaletteInPicture);
        assert_eq!((found.measured, found.count), (0x40_0012, 2));
        assert_eq!((found.line, found.pc), (Some(0), Some(0x1000)));

        let mut pal = faults();
        pal.profile.picture = Some((NeoBeamGrid::new(10, 384, 312, 0), 56..312));
        for line in [55, 311, 56, 312] {
            let at = (line * 384 + 28) * 10;
            pal.palette(&access(NeoCpu::M68k, 0x40_0000, true, at));
        }
        let found = pal.view().found[0];
        assert_eq!((found.line, found.count), (Some(255), 2));
    }

    #[test]
    fn an_open_read_is_reported_and_a_probe_of_an_optional_device_is_not() {
        let mut stage = Stage {
            cap: Some(Capture {
                time: Time::ngcd,
                trace: TraceCpuMask::NONE,
                insn: TraceCpuMask::NONE,
                regs: TraceCpuMask::NONE,
                data: false,
                profile: false,
                lspc: Some(0x3c_0000),
            }),
            ..Stage::default()
        };
        for addr in [0x80_0000, 0xd0_0000, 0x36_0000, 0xe0_0000] {
            stage.open_read(addr, 100, Some(0x1000));
        }
        let mut f = faults();
        // The run ends after the reads.
        f.fold(&stage.facts, &[], 200);
        let found = f.view().found[0];
        assert_eq!(found.kind, NeoFaultKind::OpenBusRead);
        assert_eq!((found.measured, found.count), (0x36_0000, 2));
        assert_eq!(found.pc, Some(0x1000));
        // Without the detectors nothing is staged.
        let mut off = Stage::default();
        off.open_read(0x36_0000, 100, None);
        assert!(off.facts.is_empty());
    }

    #[test]
    fn accesses_outside_the_lspc_ports_are_not_its_accesses() {
        let mut f = faults();
        let access = |cpu, addr, size, at| Fact::Access {
            cpu,
            addr,
            size,
            data: 0,
            write: true,
            at,
            pc: None,
        };
        // A watchdog kick, and a Z80 store at an address with the same low bits.
        f.port(&access(NeoCpu::M68k, 0x30_0001, 1, 100));
        f.port(&access(NeoCpu::Z80, 0xf801, 1, 110));
        // Work RAM words one cycle apart, at offsets that would select the address and
        // data ports.
        f.port(&access(NeoCpu::M68k, 0x10_0000, 2, 120));
        f.port(&access(NeoCpu::M68k, 0x10_0002, 2, 130));
        f.port(&access(NeoCpu::M68k, 0x10_0000, 2, 140));
        assert!(f.found.is_empty());
    }

    #[test]
    fn a_kick_after_seven_eighths_and_an_unkicked_run_end_warn_once() {
        let mut f = faults();
        f.bus(NeoBusEvent::WatchdogArm { armed: true, at: 0 });
        f.bus(NeoBusEvent::WatchdogKick { at: 6_999 });
        assert!(f.found.is_empty());
        f.bus(NeoBusEvent::WatchdogKick { at: 6_999 + 7_000 });
        assert_eq!(f.found.len(), 1);
        f.run_end(6_999 + 7_000 + 7_000);
        f.run_end(6_999 + 7_000 + 7_500);
        let found = f.view().found[0];
        assert_eq!(found.kind, NeoFaultKind::WatchdogNearExpiry);
        assert_eq!(found.count, 2);
        assert_eq!(found.worst, 7_000);
    }

    #[test]
    fn a_command_is_reported_only_while_the_gate_is_known_closed() {
        let mut f = faults();
        let post = |at| NeoBusEvent::CommandPost {
            value: 3,
            nmi: false,
            at,
        };
        f.bus(post(1));
        assert!(f.found.is_empty(), "an unknown gate reports nothing");
        f.bus(NeoBusEvent::NmiGate {
            enabled: false,
            at: 2,
        });
        f.bus(post(3));
        assert_eq!(f.view().found.len(), 1);
        f.bus(NeoBusEvent::Reset {
            cause: NeoResetCause::Host,
            at: 4,
        });
        f.clear(1);
        f.bus(post(5));
        assert!(f.found.is_empty(), "a reset makes the gate unknown again");
    }

    #[test]
    fn sprite_counts_above_the_limit_name_the_worst_line() {
        let mut f = faults();
        let mut counts = [0_u16; 224];
        counts[10] = 96;
        f.field(&counts, 1);
        assert!(f.found.is_empty());
        counts[40] = 120;
        counts[41] = 120;
        f.field(&counts, 2);
        let found = f.view().found[0];
        assert_eq!(
            (found.measured, found.bound, found.line),
            (120, 96, Some(40))
        );
    }

    #[test]
    fn repeated_qualification_fills_only_missing_trace_mappings_in_order() {
        use crate::debug::profiler::mapping_tests::installation;

        let mut stage = Stage::default();
        for start in [4, 7] {
            stage.facts.push(Fact::Decoded {
                cpu: NeoCpu::M68k,
                start,
                at: start,
                offset: 0,
                data: [0x70, 1],
            });
        }
        let first = installation(0x400, 0x400, 2, 1);
        let second = installation(0x402, 0x402, 2, 2);
        stage.qualify(|_, tick| (tick == 7).then_some(second));
        stage.qualify(|_, tick| (tick == 4).then_some(first));
        stage.qualify(|_, _| Some(first));
        assert_eq!(stage.mappings, [(0, first), (1, second)]);
    }

    #[test]
    fn instruction_bytes_come_from_the_fetch_cache() {
        let mut stage = Stage {
            cap: Some(Capture {
                time: Time::ngcd,
                trace: TraceCpuMask::NONE,
                insn: TraceCpuMask::M68K,
                regs: TraceCpuMask::NONE,
                data: false,
                profile: false,
                lspc: None,
            }),
            ..Stage::default()
        };
        // `moveq #1,d0` fetched as one word before its instruction starts.
        stage.access(NeoCpu::M68k, 0x400, 2, 0x7001, CycleKind::Fetch, 5, None);
        stage.insn(NeoCpu::M68k, 0x400, 10, None);
        stage.insn_end(NeoCpu::M68k);
        let Some(&Fact::Insn { len, bytes, .. }) = stage.facts.first() else {
            panic!("an instruction was staged");
        };
        assert_eq!((len, &bytes[..2]), (2, &[0x70, 0x01][..]));
        let mark = stage.mark();
        stage.insn(NeoCpu::M68k, 0x402, 20, None);
        stage.rewind(&mark);
        assert_eq!(stage.facts.len(), 1);
    }
}
