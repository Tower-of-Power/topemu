// SPDX-License-Identifier: MPL-2.0
//! End-to-end verification of the generalized debugger workspace against a synthetic
//! 32-bit big-endian dual-CPU (`RISC32` + `DSPP`) `Probe` mock with custom physical spaces.
//!
//! `TOP_UI_DUMP=<dir>` writes the flame graph test's frame there as a PNG, for a
//! person who wants to look at it.

use egui::{
    Role,
    accesskit::{Action, ActionRequest, Node, NodeId, TreeId, TreeUpdate},
};
use top_gfx::{GfxBackend, PresentRequest, ReadTarget, SurfaceConfig, Vsync, reference::Reference};
use top_host_api::{
    AddressSpace, AppliedWrite, CdlConfig, CdlFlags, CdlSummary, DebugCpu, DebugError, FreezeEntry,
    LastWriter, ListingLine, Location, MAX_TRACE_BYTES, MemorySearchPage, MemorySearchRefinement,
    MemorySearchRequest, MemorySearchRevision, MemorySearchSummary, MutationChange, MutationOrigin,
    OdysseyLatches, OdysseyLevel, OdysseyProbeExt, OdysseySignalView, OdysseySpot, OdysseySpotView,
    Probe, ProfileAddress, ProfileCallNode, ProfileCallTree, ProfileCost, ProfileCpu,
    ProfileFunction, ProfileLoss, ProfilePc, ProfilerView, Register, RegisterPoke, Rule, RuleId,
    RuleSelector, SourceId, StepUnit, Time, TraceConfig, TraceCpuMask, TraceEntry, TraceLogView,
    TranscriptEntry, TranscriptView, WorkspaceCommand, WriterOrigin,
};
use top_session::{PhysicalCdl, PhysicalCdlSpace, PhysicalMemorySearch, PhysicalWriters};
use top_ui::{
    Key, Modifiers, Painter, UiBridge, UiEvent, UiInput,
    debugger::{Command, Debugger},
};

const SIZE: [u32; 2] = [1280, 800];

const RISC32: SourceId = SourceId(10);
const DSPP: SourceId = SourceId(11);
const MADAM: SourceId = SourceId(12);

const RISC32_SPACE: AddressSpace = AddressSpace(30);
const DSPP_SPACE: AddressSpace = AddressSpace(31);
const DRAM: AddressSpace = AddressSpace(40);
const VRAM: AddressSpace = AddressSpace(41);
const ROM: AddressSpace = AddressSpace(42);

const TRACE_RISC32: TraceCpuMask = TraceCpuMask::from_bits(1 << 4);
const TRACE_DSPP: TraceCpuMask = TraceCpuMask::from_bits(1 << 5);
const TRACE_BOTH: TraceCpuMask = TraceCpuMask::from_bits((1 << 4) | (1 << 5));

const CPUS: [DebugCpu; 2] = [
    DebugCpu {
        source: RISC32,
        name: "RISC32",
        address_digits: 8,
        space: RISC32_SPACE,
        ram_start: 0x8000_0000,
    },
    DebugCpu {
        source: DSPP,
        name: "DSPP",
        address_digits: 4,
        space: DSPP_SPACE,
        ram_start: 0x0100,
    },
];

const SOURCES: [(SourceId, &str); 3] = [(RISC32, "RISC32"), (DSPP, "DSPP"), (MADAM, "MADAM")];

const SPACES: [(AddressSpace, &str); 5] = [
    (RISC32_SPACE, "RISC32 bus"),
    (DSPP_SPACE, "DSPP bus"),
    (DRAM, "DRAM"),
    (VRAM, "VRAM"),
    (ROM, "Boot ROM"),
];

struct SyntheticRiscProbe {
    cpus: &'static [DebugCpu],
    odyssey: Option<OdysseySignalView>,
    dram: Vec<u8>,
    vram: Vec<u8>,
    rom: Vec<u8>,
    r0: u32,
    r1: u32,
    sp: u32,
    lr: u32,
    pc: u32,
    cpsr: u32,
    dspp_acc: u16,
    dspp_pc: u16,
    rules: Vec<(RuleId, Rule)>,
    next_rule_id: RuleId,
    freezes: Vec<FreezeEntry>,
    next_freeze_id: u64,
    transcript: Vec<TranscriptEntry>,
    next_seq: u64,
    undone: Option<TranscriptEntry>,
    search: Option<PhysicalMemorySearch>,
    writers: Option<PhysicalWriters>,
    trace: Option<TraceConfig>,
    trace_epoch: u64,
    cdl: Option<PhysicalCdl>,
    cdl_epoch: u64,
    profiler_on: bool,
    profiler_epoch: u64,
    cut: Time,
}

impl SyntheticRiscProbe {
    fn new() -> Self {
        let mut dram = vec![0u8; 256];
        dram[0x10..0x14].copy_from_slice(&0xdead_beef_u32.to_be_bytes());
        let mut vram = vec![0u8; 128];
        vram[0x04] = 0xad;
        let mut rom = vec![0u8; 64];
        // Three big-endian 32-bit synthetic instructions at $80001000..$8000100C.
        rom[0..4].copy_from_slice(&[0xe3, 0xa0, 0x00, 0x01]);
        rom[4..8].copy_from_slice(&[0xe2, 0x80, 0x00, 0x02]);
        rom[8..12].copy_from_slice(&[0xe5, 0x81, 0x00, 0x00]);
        // Two 16-bit DSPP instructions at offset 0x20.
        rom[0x20..0x22].copy_from_slice(&[0x00, 0x01]);
        rom[0x22..0x24].copy_from_slice(&[0x00, 0x00]);

        let mut writers = PhysicalWriters::new(Time::md(10), &[(DRAM, 256), (VRAM, 128)]);
        writers.record_bytes(
            DRAM,
            0x10,
            &[0xde, 0xad, 0xbe, 0xef],
            AppliedWrite {
                origin: WriterOrigin::Instruction { pc: 0x8000_1008 },
                source: RISC32,
                lanes: 0,
                value: 0,
                at: Time::md(50),
            },
        );
        writers.record_byte(
            VRAM,
            0x04,
            AppliedWrite {
                origin: WriterOrigin::Dma { beat: 7 },
                source: MADAM,
                lanes: 0,
                value: 0xad,
                at: Time::md(60),
            },
        );
        writers.retain(Time::md(65));

        Self {
            cpus: &CPUS,
            odyssey: None,
            dram,
            vram,
            rom,
            r0: 0x1234_5678,
            r1: 0x8000_0010,
            sp: 0x8000_00fc,
            lr: 0x8000_100c,
            pc: 0x8000_1000,
            cpsr: 0x0000_00d3,
            dspp_acc: 0xbeef,
            dspp_pc: 0x0200,
            rules: Vec::new(),
            next_rule_id: 1,
            freezes: Vec::new(),
            next_freeze_id: 1,
            transcript: Vec::new(),
            next_seq: 1,
            undone: None,
            search: None,
            writers: Some(writers),
            trace: None,
            trace_epoch: 1,
            cdl: None,
            cdl_epoch: 1,
            profiler_on: false,
            profiler_epoch: 1,
            cut: Time::md(65),
        }
    }

    fn physical_slice(&self, space: AddressSpace) -> Result<&[u8], DebugError> {
        match space {
            DRAM => Ok(&self.dram),
            VRAM => Ok(&self.vram),
            ROM => Ok(&self.rom),
            _ => Err(DebugError::InvalidTarget),
        }
    }

    fn physical_slice_mut(&mut self, space: AddressSpace) -> Result<&mut [u8], DebugError> {
        match space {
            DRAM => Ok(&mut self.dram),
            VRAM => Ok(&mut self.vram),
            ROM => Err(DebugError::Refused),
            _ => Err(DebugError::InvalidTarget),
        }
    }

    fn decode_word(master: SourceId, bytes: &[u8]) -> Option<String> {
        match master {
            RISC32 if bytes.len() == 4 => {
                let word = u32::from_be_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]);
                Some(
                    match word {
                        0xe3a0_0001 => "MOV R0, #1",
                        0xe280_0002 => "ADD R0, R0, #2",
                        0xe581_0000 => "STR R0, [R1]",
                        _ => return Some(format!("DCD ${word:08X}")),
                    }
                    .into(),
                )
            }
            DSPP if bytes.len() == 2 => {
                let word = u16::from_be_bytes([bytes[0], bytes[1]]);
                Some(
                    match word {
                        0x0001 => "MAC R0, R1",
                        0x0000 => "NOP",
                        _ => return Some(format!("DCW ${word:04X}")),
                    }
                    .into(),
                )
            }
            _ => None,
        }
    }
}

impl Probe for SyntheticRiscProbe {
    fn cpus(&self) -> &[DebugCpu] {
        self.cpus
    }

    fn odyssey_ext(&self) -> Option<&dyn OdysseyProbeExt> {
        self.odyssey.as_ref().map(|_| self as &dyn OdysseyProbeExt)
    }

    fn sources(&self) -> &[(SourceId, &'static str)] {
        &SOURCES
    }

    fn address_spaces(&self) -> &[(AddressSpace, &'static str)] {
        &SPACES
    }

    fn memory_len(&self, space: AddressSpace) -> Option<u64> {
        self.physical_slice(space).ok().map(|s| s.len() as u64)
    }

    fn editable_spaces(&self) -> Vec<AddressSpace> {
        vec![DRAM, VRAM]
    }

    fn armed(&self) -> bool {
        !self.rules.is_empty()
    }

    fn rules(&self) -> Vec<(RuleId, Rule)> {
        self.rules.clone()
    }

    fn set_rule(&mut self, rule: Rule) -> Result<RuleId, DebugError> {
        let id = self.next_rule_id;
        self.next_rule_id += 1;
        self.rules.push((id, rule));
        Ok(id)
    }

    fn clear_rule(&mut self, id: RuleId) -> Result<(), DebugError> {
        let pos = self
            .rules
            .iter()
            .position(|(rule_id, _)| *rule_id == id)
            .ok_or(DebugError::UnknownRule)?;
        self.rules.remove(pos);
        Ok(())
    }

    fn step(&mut self, _: StepUnit) -> Result<RuleId, DebugError> {
        Err(DebugError::Unsupported)
    }

    fn pause(&mut self) -> Result<Time, DebugError> {
        Ok(self.cut)
    }

    fn peek(&self, space: AddressSpace, address: u64, out: &mut [u8]) -> Result<(), DebugError> {
        if let Ok(slice) = self.physical_slice(space) {
            let start = usize::try_from(address).map_err(|_| DebugError::InvalidTarget)?;
            let end = start
                .checked_add(out.len())
                .ok_or(DebugError::InvalidTarget)?;
            out.copy_from_slice(slice.get(start..end).ok_or(DebugError::InvalidTarget)?);
            return Ok(());
        }
        match space {
            RISC32_SPACE => {
                for (i, slot) in out.iter_mut().enumerate() {
                    let addr = address
                        .checked_add(i as u64)
                        .ok_or(DebugError::InvalidTarget)?;
                    if (0x8000_0000..0x8000_0100).contains(&addr) {
                        let off = usize::try_from(addr - 0x8000_0000)
                            .map_err(|_| DebugError::InvalidTarget)?;
                        *slot = self.dram[off];
                    } else if (0x8000_1000..0x8000_1040).contains(&addr) {
                        let off = usize::try_from(addr - 0x8000_1000)
                            .map_err(|_| DebugError::InvalidTarget)?;
                        *slot = self.rom[off];
                    } else {
                        return Err(DebugError::Unavailable);
                    }
                }
                Ok(())
            }
            DSPP_SPACE => {
                for (i, slot) in out.iter_mut().enumerate() {
                    let addr = address
                        .checked_add(i as u64)
                        .ok_or(DebugError::InvalidTarget)?;
                    if (0x0100..0x0180).contains(&addr) {
                        let off = usize::try_from(addr - 0x0100)
                            .map_err(|_| DebugError::InvalidTarget)?;
                        *slot = self.vram[off];
                    } else if (0x0200..0x0220).contains(&addr) {
                        let off = usize::try_from(addr - 0x0200 + 0x20)
                            .map_err(|_| DebugError::InvalidTarget)?;
                        *slot = self.rom[off];
                    } else {
                        return Err(DebugError::Unavailable);
                    }
                }
                Ok(())
            }
            _ => Err(DebugError::InvalidTarget),
        }
    }

    fn registers(&self, master: SourceId) -> Result<Vec<Register>, DebugError> {
        let reg = |name, value, bits| Register { name, value, bits };
        match master {
            RISC32 => Ok(vec![
                reg("R0", u64::from(self.r0), 32),
                reg("R1", u64::from(self.r1), 32),
                reg("SP", u64::from(self.sp), 32),
                reg("LR", u64::from(self.lr), 32),
                reg("PC", u64::from(self.pc), 32),
                reg("CPSR", u64::from(self.cpsr), 32),
            ]),
            DSPP => Ok(vec![
                reg("ACC", u64::from(self.dspp_acc), 16),
                reg("PC", u64::from(self.dspp_pc), 16),
            ]),
            _ => Err(DebugError::InvalidTarget),
        }
    }

    fn location(&self, master: SourceId) -> Result<Location, DebugError> {
        match master {
            RISC32 => {
                let mut bytes = [0u8; 4];
                self.peek(RISC32_SPACE, u64::from(self.pc), &mut bytes)?;
                Ok(Location {
                    pc: self.pc,
                    bytes: bytes.to_vec(),
                    complete: true,
                    label: self.symbol_at(RISC32, self.pc, None),
                })
            }
            DSPP => {
                let mut bytes = [0u8; 2];
                self.peek(DSPP_SPACE, u64::from(self.dspp_pc), &mut bytes)?;
                Ok(Location {
                    pc: u32::from(self.dspp_pc),
                    bytes: bytes.to_vec(),
                    complete: true,
                    label: self.symbol_at(DSPP, u32::from(self.dspp_pc), None),
                })
            }
            _ => Err(DebugError::InvalidTarget),
        }
    }

    fn listing(
        &self,
        master: SourceId,
        mut pc: u32,
        rows: usize,
    ) -> Result<Vec<ListingLine>, DebugError> {
        let (space, step) = match master {
            RISC32 => (RISC32_SPACE, 4u32),
            DSPP => (DSPP_SPACE, 2u32),
            _ => return Err(DebugError::InvalidTarget),
        };
        let mut out = Vec::new();
        for _ in 0..rows {
            let mut bytes = vec![0u8; step as usize];
            if self.peek(space, u64::from(pc), &mut bytes).is_err() {
                break;
            }
            let text = Self::decode_word(master, &bytes).unwrap_or_default();
            out.push(ListingLine {
                pc,
                bytes,
                label: self.symbol_at(master, pc, None),
                text,
                target: None,
            });
            pc = pc.wrapping_add(step);
        }
        Ok(out)
    }

    fn disassemble(&self, master: SourceId, _pc: u32, bytes: &[u8]) -> Option<String> {
        Self::decode_word(master, bytes)
    }

    fn symbol_at(&self, master: SourceId, pc: u32, _bank: Option<u16>) -> Option<(String, u32)> {
        match master {
            RISC32 if (0x8000_1000..0x8000_1010).contains(&pc) => {
                Some(("entry".into(), pc - 0x8000_1000))
            }
            DSPP if (0x0200..0x0210).contains(&pc) => Some(("mix_tick".into(), pc - 0x0200)),
            _ => None,
        }
    }

    fn space_symbol(&self, space: AddressSpace, offset: u64) -> Option<(String, u32)> {
        if space == DRAM && offset < 0x40 {
            return Some(("frame_buf".into(), u32::try_from(offset).ok()?));
        }
        None
    }

    fn last_writer_tracking(&self) -> Option<bool> {
        Some(self.writers.is_some())
    }

    fn set_last_writer_tracking(&mut self, enabled: bool) -> Result<(), DebugError> {
        self.writers = enabled.then(|| PhysicalWriters::new(self.cut, &[(DRAM, 256), (VRAM, 128)]));
        Ok(())
    }

    fn last_writer_storage(
        &self,
        space: AddressSpace,
        address: u64,
    ) -> Option<(AddressSpace, u64)> {
        match space {
            DRAM | VRAM => Some((space, address)),
            RISC32_SPACE if (0x8000_0000..0x8000_0100).contains(&address) => {
                Some((DRAM, address - 0x8000_0000))
            }
            _ => None,
        }
    }

    fn last_writer(&self, storage: AddressSpace, offset: u64) -> Result<LastWriter, DebugError> {
        let writers = self.writers.as_ref().ok_or(DebugError::Unavailable)?;
        writers.last_writer(storage, offset)
    }

    fn write(&mut self, _: AddressSpace, _: u64, _: u8, _: u64, _: Time) -> Result<(), DebugError> {
        Err(DebugError::Unsupported)
    }

    fn edit_memory(
        &mut self,
        space: AddressSpace,
        address: u64,
        bytes: &[u8],
    ) -> Result<(), DebugError> {
        let start = usize::try_from(address).map_err(|_| DebugError::InvalidTarget)?;
        let end = start
            .checked_add(bytes.len())
            .ok_or(DebugError::InvalidTarget)?;
        let before = {
            let slice = self.physical_slice_mut(space)?;
            let target = slice.get_mut(start..end).ok_or(DebugError::InvalidTarget)?;
            let before = target.to_vec();
            target.copy_from_slice(bytes);
            before
        };
        let seq = self.next_seq;
        self.next_seq += 1;
        self.undone = None;
        self.transcript.push(TranscriptEntry {
            seq,
            cut: self.cut,
            epoch: 1,
            origin: MutationOrigin::UserEdit,
            changes: vec![MutationChange::Memory {
                space,
                address,
                before,
                after: bytes.to_vec(),
            }],
        });
        Ok(())
    }

    fn poke_registers(&mut self, pokes: &[RegisterPoke]) -> Result<(), DebugError> {
        let mut changes = Vec::new();
        for poke in pokes {
            match (poke.master, poke.name) {
                (RISC32, "R0") => {
                    let before = u64::from(self.r0);
                    let after = u32::try_from(poke.value).map_err(|_| DebugError::InvalidTarget)?;
                    self.r0 = after;
                    changes.push(MutationChange::Register {
                        master: RISC32,
                        name: "R0",
                        before,
                        after: u64::from(after),
                    });
                }
                _ => return Err(DebugError::InvalidTarget),
            }
        }
        if !changes.is_empty() {
            let seq = self.next_seq;
            self.next_seq += 1;
            self.undone = None;
            self.transcript.push(TranscriptEntry {
                seq,
                cut: self.cut,
                epoch: 1,
                origin: MutationOrigin::RegisterPoke,
                changes,
            });
        }
        Ok(())
    }

    fn undo_mutation(&mut self) -> Result<(), DebugError> {
        let entry = self.transcript.pop().ok_or(DebugError::Unavailable)?;
        for change in &entry.changes {
            match change {
                MutationChange::Memory {
                    space,
                    address,
                    before,
                    ..
                } => {
                    let start = usize::try_from(*address).map_err(|_| DebugError::InvalidTarget)?;
                    let slice = self.physical_slice_mut(*space)?;
                    slice[start..start + before.len()].copy_from_slice(before);
                }
                MutationChange::Register {
                    master: RISC32,
                    name: "R0",
                    before,
                    ..
                } => {
                    self.r0 = u32::try_from(*before).map_err(|_| DebugError::InvalidTarget)?;
                }
                MutationChange::Register { .. } => return Err(DebugError::Unavailable),
            }
        }
        self.undone = Some(entry);
        Ok(())
    }

    fn redo_mutation(&mut self) -> Result<(), DebugError> {
        let entry = self.undone.take().ok_or(DebugError::Unavailable)?;
        for change in &entry.changes {
            match change {
                MutationChange::Memory {
                    space,
                    address,
                    after,
                    ..
                } => {
                    let start = usize::try_from(*address).map_err(|_| DebugError::InvalidTarget)?;
                    let slice = self.physical_slice_mut(*space)?;
                    slice[start..start + after.len()].copy_from_slice(after);
                }
                MutationChange::Register {
                    master: RISC32,
                    name: "R0",
                    after,
                    ..
                } => {
                    self.r0 = u32::try_from(*after).map_err(|_| DebugError::InvalidTarget)?;
                }
                MutationChange::Register { .. } => return Err(DebugError::Unavailable),
            }
        }
        self.transcript.push(entry);
        Ok(())
    }

    fn mutation_transcript(&self) -> Option<TranscriptView> {
        Some(TranscriptView {
            entries: self.transcript.clone(),
            lost_entries: 0,
            lost_bytes: 0,
            can_undo: !self.transcript.is_empty(),
            can_redo: self.undone.is_some(),
        })
    }

    fn add_freeze(
        &mut self,
        space: AddressSpace,
        address: u64,
        len: u64,
    ) -> Result<u64, DebugError> {
        if !matches!(space, DRAM | VRAM) {
            return Err(DebugError::Refused);
        }
        let start = usize::try_from(address).map_err(|_| DebugError::InvalidTarget)?;
        let count = usize::try_from(len).map_err(|_| DebugError::InvalidTarget)?;
        let slice = self.physical_slice(space)?;
        let bytes = slice
            .get(start..start.checked_add(count).ok_or(DebugError::InvalidTarget)?)
            .ok_or(DebugError::InvalidTarget)?
            .to_vec();
        let id = self.next_freeze_id;
        self.next_freeze_id += 1;
        self.freezes.push(FreezeEntry {
            id,
            space,
            address,
            bytes,
        });
        Ok(id)
    }

    fn remove_freeze(&mut self, id: u64) -> Result<(), DebugError> {
        let pos = self
            .freezes
            .iter()
            .position(|f| f.id == id)
            .ok_or(DebugError::InvalidTarget)?;
        self.freezes.remove(pos);
        Ok(())
    }

    fn freezes(&self) -> Vec<FreezeEntry> {
        self.freezes.clone()
    }

    fn clear_freezes(&mut self) -> Result<(), DebugError> {
        self.freezes.clear();
        Ok(())
    }

    fn memory_search_start(
        &mut self,
        request: MemorySearchRequest,
    ) -> Result<MemorySearchSummary, DebugError> {
        if !matches!(request.space, DRAM | VRAM) {
            return Err(DebugError::InvalidTarget);
        }
        let storage = self.physical_slice(request.space)?;
        let search = PhysicalMemorySearch::start(request, self.cut, storage)?;
        let summary = search.summary();
        self.search = Some(search);
        Ok(summary)
    }

    fn memory_search_refine(
        &mut self,
        refinement: MemorySearchRefinement,
    ) -> Result<MemorySearchSummary, DebugError> {
        let space = self.search.as_ref().ok_or(DebugError::Unavailable)?.space();
        let storage = self.physical_slice(space)?.to_vec();
        let search = self.search.as_mut().ok_or(DebugError::Unavailable)?;
        search.refine(refinement, self.cut, &storage)
    }

    fn memory_search_page(
        &self,
        offset: usize,
        limit: usize,
    ) -> Result<MemorySearchPage, DebugError> {
        self.search
            .as_ref()
            .ok_or(DebugError::Unavailable)?
            .page(offset, limit)
    }

    fn memory_search_clear(&mut self) -> Result<(), DebugError> {
        self.search = None;
        Ok(())
    }

    fn freeze_memory_search_result(
        &mut self,
        revision: &MemorySearchRevision,
        address: u64,
    ) -> Result<u64, DebugError> {
        let (space, width) = {
            let search = self.search.as_ref().ok_or(DebugError::Unavailable)?;
            let storage = self.physical_slice(search.space())?;
            let width = search.verify_freeze(revision, self.cut, address, storage)?;
            (search.space(), width)
        };
        self.add_freeze(space, address, width)
    }

    fn trace_cpus(&self) -> TraceCpuMask {
        TRACE_BOTH
    }

    fn trace_config(&self) -> Option<TraceConfig> {
        self.trace
    }

    fn set_trace_logging(&mut self, config: Option<TraceConfig>) -> Result<(), DebugError> {
        if let Some(cfg) = config
            && !cfg.is_valid_for(self.trace_cpus())
        {
            return Err(DebugError::InvalidTarget);
        }
        self.trace = config;
        self.trace_epoch += 1;
        Ok(())
    }

    fn trace_log(&self) -> Result<TraceLogView, DebugError> {
        let mut entries = Vec::new();
        if let Some(cfg) = self.trace {
            if cfg.cpus.contains(TRACE_RISC32) {
                let mut bytes = [0u8; MAX_TRACE_BYTES];
                bytes[..4].copy_from_slice(&[0xe3, 0xa0, 0x00, 0x01]);
                entries.push(TraceEntry {
                    context: None,
                    snes: None,
                    seq: 1,
                    cut: Time::md(10),
                    source: RISC32,
                    pc: 0x8000_1000,
                    bank: None,
                    bytes,
                    len: 4,
                    registers: None,
                });
            }
            if cfg.cpus.contains(TRACE_DSPP) {
                let mut bytes = [0u8; MAX_TRACE_BYTES];
                bytes[..2].copy_from_slice(&[0x00, 0x01]);
                entries.push(TraceEntry {
                    context: None,
                    snes: None,
                    seq: 2,
                    cut: Time::md(20),
                    source: DSPP,
                    pc: 0x0200,
                    bank: None,
                    bytes,
                    len: 2,
                    registers: None,
                });
            }
        }
        Ok(TraceLogView {
            contexts: top_host_api::evidence::ContextDictionary::default(),
            config: self.trace,
            total_recorded: entries.len() as u64,
            dropped: 0,
            epoch: self.trace_epoch,
            entries,
        })
    }

    fn clear_trace_log(&mut self) -> Result<(), DebugError> {
        self.trace_epoch += 1;
        Ok(())
    }

    fn cdl_config(&self) -> Option<CdlConfig> {
        self.cdl.as_ref().map(PhysicalCdl::config)
    }

    fn set_cdl_logging(&mut self, config: Option<CdlConfig>) -> Result<(), DebugError> {
        match config {
            Some(cfg) if !cfg.cpus.is_valid_for(self.trace_cpus()) => {
                Err(DebugError::InvalidTarget)
            }
            Some(cfg) => {
                self.cdl_epoch += 1;
                let mut cdl = PhysicalCdl::new(
                    cfg,
                    &[
                        PhysicalCdlSpace {
                            space: DRAM,
                            len: self.dram.len(),
                            writable: true,
                        },
                        PhysicalCdlSpace {
                            space: VRAM,
                            len: self.vram.len(),
                            writable: true,
                        },
                        PhysicalCdlSpace {
                            space: ROM,
                            len: self.rom.len(),
                            writable: false,
                        },
                    ],
                    self.cdl_epoch,
                );
                cdl.mark(DRAM, 0, CdlFlags::CODE, false);
                cdl.mark(DRAM, 1, CdlFlags::OPERAND, false);
                cdl.mark(DRAM, 0, CdlFlags::DATA_WRITE, true);
                self.cdl = Some(cdl);
                Ok(())
            }
            None => {
                self.cdl = None;
                self.cdl_epoch += 1;
                Ok(())
            }
        }
    }

    fn cdl_read(
        &self,
        space: AddressSpace,
        offset: u64,
        len: usize,
    ) -> Result<Vec<CdlFlags>, DebugError> {
        self.cdl
            .as_ref()
            .ok_or(DebugError::Unavailable)?
            .read(space, offset, len)
    }

    fn cdl_summary(&self) -> Result<CdlSummary, DebugError> {
        Ok(self.cdl.as_ref().map_or_else(
            || CdlSummary {
                epoch: self.cdl_epoch,
                ..CdlSummary::default()
            },
            PhysicalCdl::summary,
        ))
    }

    fn clear_cdl(&mut self) -> Result<(), DebugError> {
        self.cdl_epoch += 1;
        self.cdl
            .as_mut()
            .ok_or(DebugError::Unavailable)?
            .clear(self.cdl_epoch);
        Ok(())
    }

    fn profiler_enabled(&self) -> Option<bool> {
        Some(self.profiler_on)
    }

    fn set_profiler(&mut self, enabled: bool) -> Result<(), DebugError> {
        self.profiler_on = enabled;
        self.profiler_epoch += 1;
        Ok(())
    }

    fn profiler_view(&self) -> Result<ProfilerView, DebugError> {
        if !self.profiler_on {
            return Err(DebugError::Unavailable);
        }
        let risc_cpu = ProfileCpu {
            contexts: top_host_api::evidence::ContextDictionary::default(),
            total: ProfileCost {
                executions: 12,
                ticks: 96,
            },
            pcs: vec![ProfilePc {
                address: ProfileAddress {
                    context: None,
                    pc: 0x8000_1000,
                    bank: None,
                },
                cost: ProfileCost {
                    executions: 12,
                    ticks: 96,
                },
            }],
            functions: vec![ProfileFunction {
                entry: ProfileAddress {
                    context: None,
                    pc: 0x8000_1000,
                    bank: None,
                },
                symbol: Some("entry".into()),
                entries: 3,
                self_cost: ProfileCost {
                    executions: 12,
                    ticks: 96,
                },
                inclusive_cost: ProfileCost {
                    executions: 12,
                    ticks: 96,
                },
                approximate_self: ProfileCost::default(),
                approximate_inclusive: ProfileCost::default(),
            }],
            resets: 0,
            loss: ProfileLoss::default(),
            calls: call_tree(),
        };
        let dspp_cpu = ProfileCpu {
            total: ProfileCost {
                executions: 4,
                ticks: 32,
            },
            pcs: vec![ProfilePc {
                address: ProfileAddress {
                    context: None,
                    pc: 0x0200,
                    bank: None,
                },
                cost: ProfileCost {
                    executions: 4,
                    ticks: 32,
                },
            }],
            functions: vec![ProfileFunction {
                entry: ProfileAddress {
                    context: None,
                    pc: 0x0200,
                    bank: None,
                },
                symbol: Some("mix_tick".into()),
                entries: 1,
                self_cost: ProfileCost {
                    executions: 4,
                    ticks: 32,
                },
                inclusive_cost: ProfileCost {
                    executions: 4,
                    ticks: 32,
                },
                approximate_self: ProfileCost::default(),
                approximate_inclusive: ProfileCost::default(),
            }],
            resets: 0,
            loss: ProfileLoss::default(),
            ..ProfileCpu::default()
        };
        Ok(ProfilerView {
            epoch: self.profiler_epoch,
            through: Some(self.cut),
            gaps: 0,
            tick_label: "bus ticks",
            cpus: vec![(RISC32, risc_cpu), (DSPP, dspp_cpu)],
        })
    }

    fn clear_profiler(&mut self) -> Result<(), DebugError> {
        if !self.profiler_on {
            return Err(DebugError::Unavailable);
        }
        self.profiler_epoch += 1;
        Ok(())
    }
}

impl OdysseyProbeExt for SyntheticRiscProbe {
    fn odyssey_signals(&self) -> Result<OdysseySignalView, DebugError> {
        self.odyssey.clone().ok_or(DebugError::Unavailable)
    }
}

struct Tree {
    update: TreeUpdate,
}

impl Tree {
    fn texts(&self) -> Vec<(Role, Option<&str>, Option<&str>)> {
        self.update
            .nodes
            .iter()
            .map(|(_, n)| (n.role(), n.label(), n.value()))
            .collect()
    }

    fn contains_substring(&self, needle: &str) -> bool {
        self.update.nodes.iter().any(|(_, n)| {
            n.value().is_some_and(|v| v.contains(needle))
                || n.label().is_some_and(|l| l.contains(needle))
        })
    }

    fn find_clickable(&self, label: &str) -> (NodeId, &Node) {
        self.update
            .nodes
            .iter()
            .find(|(_, n)| n.label() == Some(label) && n.supports_action(Action::Click))
            .map_or_else(
                || panic!("missing clickable {label:?}: {:#?}", self.texts()),
                |(id, n)| (*id, n),
            )
    }

    fn find_role(&self, role: Role, label: &str) -> (NodeId, &Node) {
        self.update
            .nodes
            .iter()
            .find(|(_, n)| {
                n.role() == role
                    && (n.label() == Some(label)
                        || self.update.nodes.iter().any(|(id, l)| {
                            n.labelled_by().contains(id)
                                && (l.value() == Some(label) || l.label() == Some(label))
                        }))
            })
            .map_or_else(
                || panic!("missing {role:?} {label:?}: {:#?}", self.texts()),
                |(id, n)| (*id, n),
            )
    }

    fn click_event(id: NodeId) -> UiEvent {
        UiEvent::Accessibility(ActionRequest {
            action: Action::Click,
            target_node: id,
            target_tree: TreeId::ROOT,
            data: None,
        })
    }
}

/// `entry` calls `update` and `draw`; `draw` calls one function without a label.
fn call_tree() -> ProfileCallTree {
    let node = |parent, pc, symbol: Option<&str>, ticks| ProfileCallNode {
        parent,
        entry: ProfileAddress {
            context: None,
            pc,
            bank: None,
        },
        symbol: symbol.map(Into::into),
        entries: 1,
        self_cost: ProfileCost {
            executions: 1,
            ticks,
        },
    };
    ProfileCallTree {
        nodes: vec![
            node(None, 0x8000_1000, Some("entry"), 16),
            node(Some(0), 0x8000_2000, Some("update"), 24),
            node(Some(0), 0x8000_3000, Some("draw"), 8),
            node(Some(2), 0x8000_4000, None, 48),
        ],
        ..ProfileCallTree::default()
    }
}

/// Paints the frames of one test and keeps the last one. Font textures come as
/// changes, so every frame is painted.
#[derive(Default)]
struct Camera {
    painter: Painter,
    backend: Reference,
    shots: u32,
    pixels: Vec<u8>,
}

impl Camera {
    fn write(&self, dir: &std::path::Path, name: &str) {
        let file = std::fs::File::create(dir.join(name)).unwrap();
        let mut encoder = png::Encoder::new(std::io::BufWriter::new(file), SIZE[0], SIZE[1]);
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        let mut writer = encoder.write_header().unwrap();
        writer.write_image_data(&self.pixels).unwrap();
    }
}

#[derive(Default)]
struct Harness {
    bridge: UiBridge,
    workspace: Debugger,
    tick: u32,
    camera: Option<Camera>,
}

impl Harness {
    fn frame(&mut self, probe: &mut dyn Probe, events: impl IntoIterator<Item = UiEvent>) -> Tree {
        self.tick += 1;
        let mut view = self.workspace.view_request().capture(probe);
        self.workspace.accept_tools(&mut view);
        let mut command: Option<Command> = None;
        let mut out = self.bridge.run(
            UiInput {
                size: SIZE,
                scale: 1.,
                time: f64::from(self.tick) / 60.,
                focused: true,
            },
            events,
            |ui| {
                if let Some(cmd) = self.workspace.show(ui, &view) {
                    command = Some(cmd);
                }
            },
        );
        if let Some(camera) = &mut self.camera {
            if camera.shots == 0 {
                camera
                    .backend
                    .configure_surface(&SurfaceConfig { size: SIZE })
                    .unwrap();
            }
            camera.shots += 1;
            let mut frame = camera.backend.begin_frame().unwrap();
            camera
                .painter
                .paint(
                    &mut camera.backend,
                    &mut frame,
                    out.pixels_per_point,
                    std::mem::take(&mut out.textures),
                    &out.meshes,
                    |msg| panic!("{msg}"),
                )
                .unwrap();
            camera
                .backend
                .end_frame(frame, PresentRequest { vsync: Vsync::Off })
                .unwrap();
            camera.pixels = vec![0; SIZE[0] as usize * SIZE[1] as usize * 4];
            camera
                .backend
                .read_back(ReadTarget::Composed, &mut camera.pixels)
                .unwrap();
        }
        out.textures.clear();
        if let Some(cmd) = command {
            self.workspace.dispatch(probe, &cmd).unwrap();
        }
        Tree {
            update: out.accessibility.unwrap(),
        }
    }

    fn click(&mut self, probe: &mut dyn Probe, tree: &Tree, label: &str) -> Tree {
        let (id, _) = tree.find_clickable(label);
        self.frame(probe, [Tree::click_event(id)]);
        self.frame(probe, [])
    }

    fn memory_frame(
        &mut self,
        probe: &mut dyn Probe,
        events: impl IntoIterator<Item = UiEvent>,
    ) -> Tree {
        self.tick += 1;
        let view = self.workspace.memory_view_request().capture(probe);
        let mut out = self.bridge.run(
            UiInput {
                size: SIZE,
                scale: 1.,
                time: f64::from(self.tick) / 60.,
                focused: true,
            },
            events,
            |ui| {
                self.workspace.show_memory_windows(ui, &view);
                self.workspace.show_watch_overlay(ui, &view);
            },
        );
        out.textures.clear();
        Tree {
            update: out.accessibility.unwrap(),
        }
    }

    fn memory_click(
        &mut self,
        probe: &mut dyn Probe,
        tree: &Tree,
        role: Role,
        label: &str,
    ) -> Tree {
        let (id, _) = tree.find_role(role, label);
        self.memory_frame(probe, [Tree::click_event(id)]);
        self.memory_frame(probe, [])
    }
}

#[test]
fn default_editable_spaces_and_cpu_address_mask_have_no_md_hardcoding() {
    struct MinimalCustomProbe;
    impl Probe for MinimalCustomProbe {
        fn cpus(&self) -> &[DebugCpu] {
            &CPUS[..1]
        }
        fn address_spaces(&self) -> &[(AddressSpace, &'static str)] {
            &[(RISC32_SPACE, "RISC32 bus"), (DRAM, "DRAM"), (VRAM, "VRAM")]
        }
        fn memory_len(&self, space: AddressSpace) -> Option<u64> {
            match space {
                RISC32_SPACE => Some(0x1_0000_0000),
                DRAM => Some(0x20_0000),
                VRAM => Some(0x10_0000),
                _ => None,
            }
        }
        fn set_rule(&mut self, _: Rule) -> Result<RuleId, DebugError> {
            Err(DebugError::Unsupported)
        }
        fn clear_rule(&mut self, _: RuleId) -> Result<(), DebugError> {
            Err(DebugError::Unsupported)
        }
        fn step(&mut self, _: StepUnit) -> Result<RuleId, DebugError> {
            Err(DebugError::Unsupported)
        }
        fn pause(&mut self) -> Result<Time, DebugError> {
            Err(DebugError::Unsupported)
        }
        fn peek(&self, _: AddressSpace, _: u64, _: &mut [u8]) -> Result<(), DebugError> {
            Err(DebugError::Unsupported)
        }
        fn registers(&self, _: SourceId) -> Result<Vec<Register>, DebugError> {
            Err(DebugError::Unsupported)
        }
        fn last_writer(&self, _: AddressSpace, _: u64) -> Result<LastWriter, DebugError> {
            Err(DebugError::Unsupported)
        }
        fn write(
            &mut self,
            _: AddressSpace,
            _: u64,
            _: u8,
            _: u64,
            _: Time,
        ) -> Result<(), DebugError> {
            Err(DebugError::Unsupported)
        }
    }

    assert_eq!(CPUS[0].address_mask(), 0xffff_ffff);
    assert_eq!(CPUS[1].address_mask(), 0xffff);
    let probe = MinimalCustomProbe;
    // Default editable_spaces excludes the CPU's logical space and includes custom IDs 40 & 41.
    assert_eq!(probe.editable_spaces(), vec![DRAM, VRAM]);
}

#[test]
fn cpu_context_selector_registers_listing_and_32bit_breakpoints() {
    let mut probe = SyntheticRiscProbe::new();
    let mut harness = Harness::default();

    let state = harness.frame(&mut probe, []);
    // Both synthetic CPUs appear in the selector, with 32-bit PC, registers, and listing.
    assert!(state.contains_substring("RISC32 $80001000  entry  E3 A0 00 01"));
    assert!(state.contains_substring("R0   12345678"));
    assert!(state.contains_substring("PC   80001000"));
    assert!(state.contains_substring("80001000  entry  E3 A0 00 01  MOV R0, #1"));
    assert!(state.contains_substring("80001004  entry+$4  E2 80 00 02  ADD R0, R0, #2"));
    // Non-MD conditional rule panel does not offer Mega Drive hardware events.
    assert!(!state.contains_substring("VDP data write"));
    assert!(!state.contains_substring("YM port write"));

    // Click the second 32-bit listing row to install a breakpoint above $00FFFFFF.
    let state = harness.click(
        &mut probe,
        &state,
        "80001004  entry+$4  E2 80 00 02  ADD R0, R0, #2",
    );
    assert_eq!(
        probe.rules(),
        vec![(
            1,
            Rule {
                source: RISC32,
                selector: RuleSelector::Instruction { pc: 0x8000_1004 },
            }
        )]
    );
    assert!(state.contains_substring("RISC32 $80001004"));

    // Switch to the secondary coprocessor context and verify its metadata drives all panels.
    let dspp = harness.click(&mut probe, &state, "DSPP");
    assert_eq!(harness.workspace.selected_cpu(&probe), Some(DSPP));
    assert!(dspp.contains_substring("DSPP $0200  mix_tick  00 01"));
    assert!(dspp.contains_substring("ACC  BEEF"));
    assert!(dspp.contains_substring("0200  mix_tick  00 01  MAC R0, R1"));
}

#[test]
fn a_machine_without_a_processor_opens_the_debugger_and_its_memory() {
    let mut probe = SyntheticRiscProbe::new();
    probe.cpus = &[];
    let mut harness = Harness::default();
    harness.workspace.open_memory_window();
    harness.frame(&mut probe, []);
    let state = harness.frame(&mut probe, []);
    assert!(state.contains_substring("This machine has no processor."));
    assert_eq!(harness.workspace.selected_cpu(&probe), None);
    harness.memory_frame(&mut probe, []);
    let memory = harness.memory_frame(&mut probe, []);
    assert!(
        memory.contains_substring("Select byte at $0010, value $DE"),
        "{:#?}",
        memory.texts()
    );
}

#[test]
fn a_console_of_signals_shows_them_instead_of_a_processor() {
    let mut probe = SyntheticRiscProbe::new();
    probe.cpus = &[];
    let spot = OdysseySpotView {
        powered: true,
        horizontal_mv: 3_044,
        vertical_mv: 2_500,
        across: [4_000, 4_400],
        down: [204_760, 409_520],
        size: [400, 204_760],
        ..OdysseySpotView::default()
    };
    probe.odyssey = Some(OdysseySignalView {
        powered: true,
        line: 25,
        line_ticks: 10_238,
        ticks_per_second: 161_079_525,
        spots: [
            spot,
            OdysseySpotView { dark: true, ..spot },
            spot,
            OdysseySpotView::default(),
        ],
        levels: vec![
            (0, OdysseyLevel::Sync),
            (700, OdysseyLevel::Background),
            (4_000, OdysseyLevel::Spot),
            (4_400, OdysseyLevel::Background),
        ],
        contacts: vec![[OdysseySpot::Ball, OdysseySpot::Player1]],
        latches: OdysseyLatches {
            english_high: false,
            ball_high: true,
            crowbar: true,
        },
    });
    let mut harness = Harness::default();
    harness.frame(&mut probe, []);
    let state = harness.frame(&mut probe, []);
    for text in [
        "This machine has no processor.",
        "Signals on line 25",
        "Player 1",
        "3.044 V",
        "20-40",
        "Dark",
        "Not on this card",
        "Ball touches Player 1",
        "Ball flip-flop: high",
        "Crowbar: holds its shapes dark until RESET",
        "Step line",
    ] {
        assert!(
            state.contains_substring(text),
            "{text}: {:#?}",
            state.texts()
        );
    }

    probe.odyssey.as_mut().unwrap().powered = false;
    let state = harness.frame(&mut probe, []);
    assert!(state.contains_substring("the console has no power"));
    assert!(!state.contains_substring("Player 1"));
}

#[test]
fn the_debugger_of_the_odyssey_has_signals_and_neither_processor_nor_memory() {
    use top_core::odyssey::{Card, Config};
    use top_session::OdysseySession;

    let config = Config {
        links: Card::Card1.links(),
        ..Config::default()
    };
    let mut session = OdysseySession::boot(config, core::num::NonZeroU64::MIN).unwrap();
    let mut harness = Harness::default();
    harness.frame(&mut session, []);
    let state = harness.frame(&mut session, []);
    assert!(state.contains_substring("This machine has no processor."));
    assert!(state.contains_substring("Signals on line 0"));
    assert!(!session.armed());
    harness.click(&mut session, &state, "Step line");
    assert!(session.armed());

    harness.workspace.open_memory_window();
    harness.memory_frame(&mut session, []);
    let memory = harness.memory_frame(&mut session, []);
    assert!(
        memory.contains_substring("This machine has no memory."),
        "{:#?}",
        memory.texts()
    );
    assert!(!memory.contains_substring("Waiting for memory"));
}

#[test]
fn a_profile_that_runs_out_of_processors_shows_no_cost() {
    let mut probe = SyntheticRiscProbe::new();
    let mut harness = Harness::default();
    harness.frame(&mut probe, []);
    let state = harness.frame(&mut probe, []);
    let state = harness.click(&mut probe, &state, "Profiler");
    let state = harness.click(&mut probe, &state, "Start capture");
    assert!(state.contains_substring("RISC32 profile"));
    // The panel stays selected and the capture on when the list is empty.
    probe.cpus = &[];
    harness.frame(&mut probe, []);
    let state = harness.frame(&mut probe, []);
    assert!(state.contains_substring("This machine has no processor."));
    for text in ["profile", "instructions", "NaN", "inf"] {
        assert!(!state.contains_substring(text), "{:#?}", state.texts());
    }
}

#[test]
fn memory_window_shows_custom_spaces_and_32bit_and_dma_last_writers() {
    let mut probe = SyntheticRiscProbe::new();
    let mut harness = Harness::default();

    harness.workspace.open_memory_window();
    harness.memory_frame(&mut probe, []);
    let state = harness.memory_frame(&mut probe, []);

    // Switch to custom physical space DRAM and inspect a 32-bit RISC32 instruction write.
    let spaces = harness.memory_click(&mut probe, &state, Role::ComboBox, "Space");
    let dram = harness.memory_click(&mut probe, &spaces, Role::Button, "DRAM");
    let selected = harness.memory_click(
        &mut probe,
        &dram,
        Role::Button,
        "Select byte at $0010, value $DE",
    );
    assert!(
        selected.contains_substring(
            "Last written by RISC32 at PC $80001008 (entry+$8) value $DE at tick 50"
        ),
        "{:#?}",
        selected.texts()
    );

    // Switch to VRAM and inspect a non-CPU DMA engine write (MADAM).
    let spaces = harness.memory_click(&mut probe, &selected, Role::ComboBox, "Space");
    let vram = harness.memory_click(&mut probe, &spaces, Role::Button, "VRAM");
    let dma = harness.memory_click(
        &mut probe,
        &vram,
        Role::Button,
        "Select byte at $0004, value $AD",
    );
    assert!(
        dma.contains_substring("Last written by MADAM, beat 7, value $AD at tick 60"),
        "{:#?}",
        dma.texts()
    );
}

#[test]
fn search_and_edits_work_with_custom_spaces_and_cpus() {
    let mut probe = SyntheticRiscProbe::new();
    let mut harness = Harness::default();

    let initial = harness.frame(&mut probe, []);
    for tab in [
        "CPU",
        "Edit & freeze",
        "Search",
        "Trace",
        "Code / data",
        "Profiler",
    ] {
        assert!(initial.contains_substring(tab), "missing tab {tab}");
    }

    // Search defaults to DRAM (AddressSpace(40)) and freezes result $000010.
    let search = harness.click(&mut probe, &initial, "Search");
    assert!(search.contains_substring("DRAM"));
    let (start_id, _) = search.find_clickable("Start unknown");
    harness.frame(
        &mut probe,
        [UiEvent::Accessibility(ActionRequest {
            action: Action::Focus,
            target_node: start_id,
            target_tree: TreeId::ROOT,
            data: None,
        })],
    );
    harness.frame(
        &mut probe,
        [true, false].map(|pressed| UiEvent::Key {
            key: Key::Enter,
            physical_key: None,
            pressed,
            repeat: false,
            modifiers: Modifiers::NONE,
        }),
    );
    let results = harness.frame(&mut probe, []);
    let results = harness.click(&mut probe, &results, "Freeze $000010");
    assert_eq!(probe.freezes().len(), 1);
    assert_eq!(probe.freezes()[0].space, DRAM);
    assert_eq!(probe.freezes()[0].address, 0x10);

    // Edit & freeze shows custom space freeze and non-68000 register/memory transcript.
    WorkspaceCommand::Poke(RegisterPoke {
        master: RISC32,
        name: "R0",
        value: 0xcafe_babe,
    })
    .apply(&mut probe)
    .unwrap();
    WorkspaceCommand::Write(DRAM, 0x10, vec![0x55])
        .apply(&mut probe)
        .unwrap();
    let edits = harness.click(&mut probe, &results, "Edit & freeze");
    assert!(edits.contains_substring("DRAM $000010"));
    assert!(!edits.contains_substring("68000"));
    let edits = harness.click(
        &mut probe,
        &edits,
        "#1 · RegisterPoke · tick 65 · 1 changes",
    );
    assert!(edits.contains_substring("RISC32 R0   $12345678 → $CAFEBABE"));
    let edits = harness.click(&mut probe, &edits, "Undo");
    assert_eq!(probe.dram[0x10], 0xde);
    let _ = harness.click(&mut probe, &edits, "Redo");
    assert_eq!(probe.dram[0x10], 0x55);
}

#[test]
fn a_watched_address_takes_a_typed_value() {
    let mut probe = SyntheticRiscProbe::new();
    WorkspaceCommand::Search(MemorySearchRequest {
        space: DRAM,
        address: 0x10,
        len: 1,
        format: top_host_api::MemorySearchFormat {
            width: top_host_api::MemorySearchWidth::Byte,
            endian: top_host_api::MemorySearchEndian::Big,
            signedness: top_host_api::MemorySearchSignedness::Unsigned,
        },
        initial: top_host_api::MemorySearchInitial::Unknown,
    })
    .apply(&mut probe)
    .unwrap();
    let mut harness = Harness::default();
    let initial = harness.frame(&mut probe, []);
    let search = harness.click(&mut probe, &initial, "Search");
    let watch = harness.click(&mut probe, &search, "Watch $000010");
    let watch = harness.click(&mut probe, &watch, "Show watch $000010 in hexadecimal");
    assert!(watch.contains_substring("$DE"));

    let (field, _) = watch.find_clickable("New value of watch $000010");
    harness.frame(
        &mut probe,
        [UiEvent::Accessibility(ActionRequest {
            action: Action::Focus,
            target_node: field,
            target_tree: TreeId::ROOT,
            data: None,
        })],
    );
    harness.frame(&mut probe, [UiEvent::Text("$5A".into())]);
    let typed = harness.frame(&mut probe, []);
    let written = harness.click(&mut probe, &typed, "Write watch $000010");
    assert_eq!(probe.dram[0x10], 0x5a);
    assert!(written.contains_substring("was $DE"));

    // The values stay on screen, and follow the game, without the workspace.
    harness.click(&mut probe, &written, "Keep watch list on screen");
    probe.dram[0x10] = 0x5b;
    harness.memory_frame(&mut probe, []);
    let overlay = harness.memory_frame(&mut probe, []);
    assert!(overlay.contains_substring("$5B"));
    harness.workspace.close_watch_overlay();
    harness.memory_frame(&mut probe, []);
    let closed = harness.memory_frame(&mut probe, []);
    assert!(!closed.contains_substring("$5B"));
}

#[test]
fn trace_cdl_and_profiler_work_with_custom_spaces_and_cpus() {
    let mut probe = SyntheticRiscProbe::new();
    let mut harness = Harness::default();
    let initial = harness.frame(&mut probe, []);

    // Trace uses synthetic CPU choices, 8-digit PCs, and Probe::disassemble.
    let trace = harness.click(&mut probe, &initial, "Trace");
    assert!(trace.contains_substring("RISC32 only"));
    assert!(trace.contains_substring("DSPP only"));
    assert!(!trace.contains_substring("68000 only"));
    let trace = harness.click(&mut probe, &trace, "Start trace");
    assert!(trace.contains_substring("RISC32  $80001000  MOV R0, #1  entry"));
    assert!(trace.contains_substring("DSPP   $0200  MAC R0, R1  mix_tick"));

    // CDL auto-seeds synthetic CPU mask, defaults to DRAM (40), omits MD CPU legend.
    let cdl = harness.click(&mut probe, &trace, "Code / data");
    let cdl = harness.click(&mut probe, &cdl, "Start logging");
    assert!(probe.cdl_config().is_some());
    assert!(cdl.contains_substring("DRAM · 1 code · 1 operand"));
    assert!(cdl.contains_substring("DRAM · C code, O operand, R read, W write, M modified"));
    assert!(!cdl.contains_substring("6 68000"));
    assert!(cdl.contains_substring("$000000  C..WM .O..."));
    assert!(cdl.contains_substring("frame_buf"));

    // Generic ProfilerView shows 8-digit RISC32 profile and switches cleanly to DSPP.
    let profile = harness.click(&mut probe, &cdl, "Profiler");
    let profile = harness.click(&mut probe, &profile, "Start capture");
    assert!(profile.contains_substring("RISC32 profile"));
    assert!(profile.contains_substring("12 instructions · 96 bus ticks"));
    assert!(profile.contains_substring("$80001000  entry"));
    let dspp_profile = harness.click(&mut probe, &profile, "DSPP");
    assert!(dspp_profile.contains_substring("DSPP profile"));
    assert!(dspp_profile.contains_substring("4 instructions · 32 bus ticks"));
    assert!(dspp_profile.contains_substring("$0200  mix_tick"));
}

#[test]
fn the_call_tree_is_drawn_as_a_flame_graph_over_its_listing() {
    let mut probe = SyntheticRiscProbe::new();
    let dump = std::env::var_os("TOP_UI_DUMP");
    let mut harness = Harness {
        camera: dump.is_some().then(Camera::default),
        ..Harness::default()
    };
    let initial = harness.frame(&mut probe, []);
    let profile = harness.click(&mut probe, &initial, "Profiler");
    let profile = harness.click(&mut probe, &profile, "Start capture");
    let graph = "Flame graph of the call tree";
    assert!(
        !profile.contains_substring(graph),
        "the section starts closed"
    );
    let mut open = harness.click(&mut probe, &profile, "Call tree");
    // The section opens over a few frames.
    for _ in 0..30 {
        open = harness.frame(&mut probe, []);
    }
    let (_, image) = open.find_role(Role::Image, graph);
    // Three rows of bars: entry, then draw and update, then draw's callee.
    let bounds = image.bounds().unwrap();
    assert!((bounds.height() - 48.).abs() < 0.5, "{bounds:?}");
    assert!(bounds.width() > 400., "{bounds:?}");
    assert!(open.contains_substring("4 call paths"));
    assert!(open.contains_substring("update"));

    if let (Some(dir), Some(camera)) = (dump, &harness.camera) {
        camera.write(dir.as_ref(), "flame-graph.png");
    }
}
