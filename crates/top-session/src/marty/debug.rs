// SPDX-License-Identifier: MPL-2.0
//! FM Towns Marty debugger probe and family extension (DBG1–DBG5).
//!
//! Covers processor register/mode/segment/debug-register views,
//! side-effect-free memory and port peeks, linear-to-physical translation,
//! disassembly listing, single-step (`StepUnit::Instruction` and
//! `StepUnit::RunTo`), segmented/linear/physical execute breakpoints, memory
//! watchpoints, and 16-bit I/O port watchpoints. [`tables`] inspects the
//! processor's system tables and task state. [`video`] inspects the display
//! controller, layers, palettes and sprites. [`sound`] inspects FM, PCM,
//! wave memory and the mixer. [`io`] inspects the drives, timers, DMA and
//! interrupt controllers.
//!
//! Host breakpoint and step state lives strictly outside the machine state and
//! never alters canonical digests, savestates, or execution timing.

use alloc::{
    string::{String, ToString},
    vec,
    vec::Vec,
};

use top_core::marty::{
    AccessEvent, BACKUP_RAM_SIZE, Cpu, CpuEvent, CpuMode, CpuRegisters, DebugObserver, Machine,
    Purpose, SETTINGS_RAM_SIZE, Seg, Segment,
    cpu_regs::{CR0_PG, gpr},
    disassemble,
};
use top_host_api::{
    AccessKind, AccessPhase, AccessSpace, AddressSpace, DebugCpu, DebugError, DebugStop,
    LastWriter, ListingLine, Location, MARTY_BACKUP_RAM, MARTY_BUS, MARTY_BUS_BYTES, MARTY_CPU,
    MARTY_LINEAR, MARTY_MAIN_RAM, MARTY_PORT_COUNT, MARTY_PORTS, MARTY_SETTINGS_RAM,
    MARTY_SPRITE_RAM, MARTY_VRAM, MARTY_WAVE_RAM, MartyAddress, MartyBreakpointKind,
    MartyBreakpointView, MartyCpuMode, MartyCpuView, MartyDebugRegsView, MartyDescriptorView,
    MartyInterruptView, MartyIoView, MartyPageWalkView, MartyPalettesView, MartyProbeExt,
    MartySegmentView, MartySoundView, MartySpriteView, MartyStopEvent, MartyTableRegisterView,
    MartyTaskStateView, MartyTranslationView, MartyVideoView, MartyWatchTarget, Probe, Register,
    RegisterFlag, Rule, RuleAction, RuleId, RuleSelector, SourceId, StepUnit, StopDetail,
    StopReason, Time, marty_linear_address, marty_physical_mask,
};

use super::MartySession;

mod io;
mod sound;
mod tables;
mod video;

const SPRITE_RAM_SIZE: u64 = 0x2_0000;
const VRAM_SIZE: u64 = 0x8_0000;
const WAVE_RAM_SIZE: u64 = 0x1_0000;
const LINEAR_BYTES: u64 = 0x1_0000_0000;
const MAX_INSTRUCTION_BYTES: usize = 15;
const MAX_LISTING_ROWS: usize = 1024;

const CPUS: &[DebugCpu] = &[DebugCpu {
    source: MARTY_CPU,
    name: "i386SX",
    address_digits: 6,
    space: MARTY_BUS,
    ram_start: 0,
}];

const SOURCES: &[(SourceId, &str)] = &[(MARTY_CPU, "i386SX")];

const SPACES: &[(AddressSpace, &str)] = &[
    (MARTY_BUS, "Processor bus"),
    (MARTY_MAIN_RAM, "Main RAM"),
    (MARTY_VRAM, "Video RAM"),
    (MARTY_SPRITE_RAM, "Sprite RAM"),
    (MARTY_SETTINGS_RAM, "Settings RAM"),
    (MARTY_BACKUP_RAM, "Backup RAM"),
    (MARTY_WAVE_RAM, "PCM wave RAM"),
    (MARTY_PORTS, "I/O ports"),
    (MARTY_LINEAR, "Linear memory"),
];

const EFLAGS_BITS: &[RegisterFlag] = &[
    RegisterFlag {
        name: "VM",
        bit: 17,
    },
    RegisterFlag {
        name: "RF",
        bit: 16,
    },
    RegisterFlag {
        name: "NT",
        bit: 14,
    },
    RegisterFlag {
        name: "OF",
        bit: 11,
    },
    RegisterFlag {
        name: "DF",
        bit: 10,
    },
    RegisterFlag { name: "IF", bit: 9 },
    RegisterFlag { name: "TF", bit: 8 },
    RegisterFlag { name: "SF", bit: 7 },
    RegisterFlag { name: "ZF", bit: 6 },
    RegisterFlag { name: "AF", bit: 4 },
    RegisterFlag { name: "PF", bit: 2 },
    RegisterFlag { name: "CF", bit: 0 },
];

/// Host-side debugger state (never serialized into savestates or hashed).
#[derive(Clone, Debug)]
pub(super) struct MartyDebugger {
    next_id: RuleId,
    rules: Vec<MartyBreakpointView>,
    pending_step: Option<PendingStep>,
    /// Skip checking execute breakpoints on the very first instruction after an
    /// execute breakpoint stop so continuing advances past it.
    skip_first_exec_bp: bool,
    /// Watchpoint hit captured while parking a preceding execute/step stop at
    /// a posted-write boundary; delivered before advancing on the next run.
    deferred_hit: Option<PendingHit>,
    last_hit: Option<MartyStopEvent>,
}

type PendingHit = (RuleId, u64, bool, StopDetail, Option<MartyStopEvent>);

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum PendingStep {
    Instruction { id: RuleId },
    RunTo { id: RuleId, pc: u32 },
}

impl PendingStep {
    const fn id(self) -> RuleId {
        match self {
            Self::Instruction { id } | Self::RunTo { id, .. } => id,
        }
    }
}

impl MartyDebugger {
    pub(super) const fn new() -> Self {
        Self {
            next_id: 1,
            rules: Vec::new(),
            pending_step: None,
            skip_first_exec_bp: false,
            deferred_hit: None,
            last_hit: None,
        }
    }

    pub(super) fn is_active(&self) -> bool {
        !self.rules.is_empty() || self.pending_step.is_some() || self.deferred_hit.is_some()
    }

    pub(super) fn clear_all(&mut self) {
        self.clear_rules();
        self.pending_step = None;
        self.skip_first_exec_bp = false;
        self.deferred_hit = None;
        self.last_hit = None;
    }

    /// Deliver a watchpoint hit captured during a preceding `park_stop`, if any.
    pub(super) fn take_deferred_hit(
        &mut self,
        cut: Time,
        field_target: Time,
    ) -> Option<StopReason> {
        let (rule_id, at_tick, pending, detail, hit) = self.deferred_hit.take()?;
        if let Some(event) = hit {
            self.last_hit = Some(event);
        }
        Some(StopReason {
            cut,
            stops: vec![DebugStop {
                source: MARTY_CPU,
                at: Time::marty(at_tick),
                occurrence: 0,
                rule_id,
                pending,
                detail,
                location: None,
                activity: None,
            }],
            device_errors: Vec::new(),
            step_pending: self.pending_step.is_some(),
            field_target,
            field_finalized: false,
        })
    }

    /// Forget transient hit/step state after a state load or reset while
    /// keeping installed breakpoints and watchpoints.
    pub(super) fn after_restore(&mut self) {
        self.pending_step = None;
        self.skip_first_exec_bp = false;
        self.deferred_hit = None;
        self.last_hit = None;
    }

    fn alloc_id(&mut self) -> RuleId {
        let id = self.next_id;
        self.next_id = self.next_id.saturating_add(1).max(1);
        id
    }

    fn add_rule(&mut self, target: MartyWatchTarget, kind: MartyBreakpointKind, len: u8) -> RuleId {
        let id = self.alloc_id();
        self.rules.push(MartyBreakpointView {
            id,
            target,
            kind,
            len,
        });
        id
    }

    fn remove_rule(&mut self, id: RuleId) -> Result<(), DebugError> {
        if let Some(pos) = self.rules.iter().position(|rule| rule.id == id) {
            self.rules.remove(pos);
            self.skip_first_exec_bp = false;
            return Ok(());
        }
        if self.pending_step.is_some_and(|step| step.id() == id) {
            self.pending_step = None;
            return Ok(());
        }
        Err(DebugError::UnknownRule)
    }

    fn clear_rules(&mut self) {
        self.rules.clear();
        self.skip_first_exec_bp = false;
    }
}

/// Per-run observer passed into `Machine::run_observed`.
pub(super) struct RunObserver<'a> {
    dbg: &'a mut MartyDebugger,
    /// Snapshot of `(selector, base)` for the six segment registers at the
    /// current instruction boundary, used to resolve segmented data watchpoints.
    segments: [(u16, u32); 6],
    mode: CpuMode,
    paging: bool,
    hit_detail: Option<(RuleId, u64, bool, StopDetail, Option<MartyStopEvent>)>,
}

impl<'a> RunObserver<'a> {
    pub(super) fn new(dbg: &'a mut MartyDebugger, machine: &Machine) -> Self {
        let r = &machine.processor().registers;
        Self {
            dbg,
            segments: segment_pairs(r),
            mode: r.mode(),
            paging: r.cr0 & CR0_PG != 0,
            hit_detail: None,
        }
    }

    #[cfg(test)]
    pub(super) const fn set_paging_for_test(&mut self, paging: bool) {
        self.paging = paging;
    }

    pub(super) fn finish(self, cut: Time, field_target: Time, is_open: bool) -> Option<StopReason> {
        let (rule_id, at_tick, pending, detail, hit) = self.hit_detail?;
        if is_open {
            // When parked open on the hit instruction, resuming skips before_step
            // automatically; clear skip_first_exec_bp so the next instruction is
            // still checked.
            self.dbg.skip_first_exec_bp = false;
        }
        if let Some(event) = hit {
            self.dbg.last_hit = Some(event);
        }
        Some(StopReason {
            cut,
            stops: vec![DebugStop {
                source: MARTY_CPU,
                at: Time::marty(at_tick),
                occurrence: 0,
                rule_id,
                pending,
                detail,
                location: None,
                activity: None,
            }],
            device_errors: Vec::new(),
            step_pending: self.dbg.pending_step.is_some(),
            field_target,
            field_finalized: false,
        })
    }

    fn match_execute(
        &self,
        r: &CpuRegisters,
        physical_pc: Option<u32>,
    ) -> Option<(RuleId, MartyWatchTarget)> {
        let cs = r.seg[Seg::Cs as usize];
        let linear_pc = marty_linear_address(cs.base, r.eip);
        let protected = r.mode() == CpuMode::Protected;
        for rule in &self.dbg.rules {
            if rule.kind != MartyBreakpointKind::Execute {
                continue;
            }
            let matched = match rule.target {
                MartyWatchTarget::Segmented { selector, offset } => {
                    if protected {
                        cs.selector == selector && r.eip == offset
                    } else {
                        let target_linear = (u32::from(selector) << 4).wrapping_add(offset);
                        linear_pc == target_linear
                    }
                }
                MartyWatchTarget::Linear(addr) => linear_pc == addr,
                MartyWatchTarget::Physical(addr) => physical_pc == Some(marty_physical_mask(addr)),
                MartyWatchTarget::Port(_) => false,
            };
            if matched {
                return Some((rule.id, rule.target));
            }
        }
        None
    }

    pub(super) fn rule_matches_access(
        &self,
        rule: &MartyBreakpointView,
        access: DecodedAccess,
    ) -> bool {
        let kind_ok = if access.is_write {
            rule.kind.matches_write()
        } else {
            rule.kind.matches_read()
        };
        if !kind_ok {
            return false;
        }
        let access_bytes = if access.word { 2u32 } else { 1u32 };
        if access.is_port {
            return match rule.target {
                MartyWatchTarget::Port(port) => {
                    let port_addr = u16::try_from(access.address).unwrap_or(0);
                    let port_len = if access.word { 2 } else { 1 };
                    port_ranges_overlap(port_addr, port_len, port, 1)
                }
                _ => false,
            };
        }
        let len = u32::from(rule.len.max(1));
        match rule.target {
            MartyWatchTarget::Physical(target) => {
                physical_ranges_overlap(access.address, access_bytes, target, len)
            }
            MartyWatchTarget::Linear(target) => {
                let Some(effective_linear) = self.effective_linear(access) else {
                    return false;
                };
                linear_ranges_overlap(effective_linear, access_bytes, target, len)
            }
            MartyWatchTarget::Segmented { selector, offset } => {
                let Some(effective_linear) = self.effective_linear(access) else {
                    return false;
                };
                if self.mode == CpuMode::Protected {
                    self.segments.iter().any(|&(sel, base)| {
                        sel == selector
                            && linear_ranges_overlap(
                                effective_linear,
                                access_bytes,
                                marty_linear_address(base, offset),
                                len,
                            )
                    })
                } else {
                    let target_linear = (u32::from(selector) << 4).wrapping_add(offset);
                    linear_ranges_overlap(effective_linear, access_bytes, target_linear, len)
                }
            }
            MartyWatchTarget::Port(_) => false,
        }
    }

    /// Resolve the linear address of a memory cycle for watchpoint matching.
    /// When paging is active, cycles without a source linear address (such as
    /// physical page-table walks) never match linear or segmented watchpoints.
    fn effective_linear(&self, access: DecodedAccess) -> Option<u32> {
        if self.paging {
            access.linear
        } else {
            Some(access.linear.unwrap_or(access.address))
        }
    }

    fn match_access(&mut self, event: AccessEvent) -> bool {
        let Some(access) = decode_access_event(event) else {
            return false;
        };
        let lanes = if access.word { 0b11 } else { 0b01 };
        let Some(rule) = self
            .dbg
            .rules
            .iter()
            .find(|rule| self.rule_matches_access(rule, access))
        else {
            return false;
        };
        let space = if access.is_port {
            AccessSpace::Architectural(MARTY_PORTS)
        } else {
            AccessSpace::Architectural(MARTY_BUS)
        };
        let access_kind = if access.is_write {
            AccessKind::Write
        } else {
            AccessKind::Read
        };
        let detail = StopDetail::Access {
            space,
            address: u64::from(access.address),
            kind: access_kind,
            lanes,
            phase: AccessPhase::Post,
            value: Some(u64::from(access.value)),
            status: None,
        };
        let physical_address = (!access.is_port).then_some(access.address);
        let hit = MartyStopEvent {
            id: rule.id,
            target: rule.target,
            kind: rule.kind,
            at: access.at,
            address: access.address,
            physical_address,
            value: Some(access.value),
            word: access.word,
        };
        if self.hit_detail.is_none() {
            self.hit_detail = Some((rule.id, access.at, false, detail, Some(hit)));
        } else if self.dbg.deferred_hit.is_none() {
            self.dbg.deferred_hit = Some((rule.id, access.at, false, detail, Some(hit)));
        }
        true
    }
}

#[derive(Clone, Copy)]
pub(super) struct DecodedAccess {
    pub(super) is_port: bool,
    pub(super) is_write: bool,
    pub(super) address: u32,
    pub(super) linear: Option<u32>,
    pub(super) word: bool,
    pub(super) value: u16,
    pub(super) at: u64,
}

fn decode_access_event(event: AccessEvent) -> Option<DecodedAccess> {
    match event {
        AccessEvent::Read {
            purpose: Purpose::Fetch,
            ..
        } => None,
        AccessEvent::Read {
            address,
            linear,
            word,
            value,
            at,
            ..
        } => Some(DecodedAccess {
            is_port: false,
            is_write: false,
            address: marty_physical_mask(address),
            linear,
            word,
            value,
            at,
        }),
        AccessEvent::Write {
            address,
            linear,
            word,
            value,
            at,
            ..
        } => Some(DecodedAccess {
            is_port: false,
            is_write: true,
            address: marty_physical_mask(address),
            linear,
            word,
            value,
            at,
        }),
        AccessEvent::PortIn {
            port,
            word,
            value,
            at,
        } => Some(DecodedAccess {
            is_port: true,
            is_write: false,
            address: u32::from(port),
            linear: None,
            word,
            value,
            at,
        }),
        AccessEvent::PortOut {
            port,
            word,
            value,
            at,
        } => Some(DecodedAccess {
            is_port: true,
            is_write: true,
            address: u32::from(port),
            linear: None,
            word,
            value,
            at,
        }),
    }
}

impl DebugObserver for RunObserver<'_> {
    fn wants_physical_pc(&self) -> bool {
        self.dbg.is_active()
    }

    fn before_step(
        &mut self,
        cpu: &Cpu,
        boundary: u64,
        physical_pc: Option<u32>,
        reset_pending: bool,
    ) -> bool {
        let r = &cpu.registers;
        self.segments = segment_pairs(r);
        self.mode = r.mode();
        self.paging = r.cr0 & CR0_PG != 0;

        if reset_pending || cpu.is_halted() || cpu.is_shutdown() {
            return false;
        }
        if let Some(PendingStep::Instruction { .. }) = self.dbg.pending_step {
            self.dbg.skip_first_exec_bp = false;
            return false;
        }
        if let Some(PendingStep::RunTo { id, pc }) = self.dbg.pending_step
            && physical_pc == Some(pc)
        {
            self.dbg.pending_step = None;
            self.dbg.skip_first_exec_bp = true;
            let hit = MartyStopEvent {
                id,
                target: MartyWatchTarget::Physical(pc),
                kind: MartyBreakpointKind::Execute,
                at: boundary,
                address: pc,
                physical_address: Some(pc),
                value: None,
                word: false,
            };
            self.hit_detail = Some((
                id,
                boundary,
                true,
                StopDetail::Step(StepUnit::RunTo {
                    master: MARTY_CPU,
                    pc,
                }),
                Some(hit),
            ));
            return true;
        }
        if self.dbg.skip_first_exec_bp {
            self.dbg.skip_first_exec_bp = false;
            return false;
        }
        if let Some((id, target)) = self.match_execute(r, physical_pc) {
            self.dbg.skip_first_exec_bp = true;
            let linear_pc = marty_linear_address(r.seg[Seg::Cs as usize].base, r.eip);
            let address = physical_pc.unwrap_or(linear_pc);
            let hit = MartyStopEvent {
                id,
                target,
                kind: MartyBreakpointKind::Execute,
                at: boundary,
                address,
                physical_address: physical_pc,
                value: None,
                word: false,
            };
            let detail = StopDetail::Instruction { pc: address };
            self.hit_detail = Some((id, boundary, true, detail, Some(hit)));
            return true;
        }
        false
    }

    fn on_access(&mut self, event: AccessEvent) -> bool {
        self.match_access(event)
    }

    fn after_step(
        &mut self,
        cpu: &Cpu,
        event: CpuEvent,
        boundary: u64,
        physical_pc: Option<u32>,
    ) -> bool {
        if !matches!(event, CpuEvent::Instruction | CpuEvent::Interrupt(_)) {
            return false;
        }
        if let Some(PendingStep::Instruction { id }) = self.dbg.pending_step {
            self.dbg.pending_step = None;
            if self.hit_detail.is_some() {
                return false;
            }
            let r = &cpu.registers;
            let linear = marty_linear_address(r.seg[Seg::Cs as usize].base, r.eip);
            let address = physical_pc.unwrap_or(linear);
            let hit = MartyStopEvent {
                id,
                target: MartyWatchTarget::Segmented {
                    selector: r.seg[Seg::Cs as usize].selector,
                    offset: r.eip,
                },
                kind: MartyBreakpointKind::Execute,
                at: boundary,
                address,
                physical_address: physical_pc,
                value: None,
                word: false,
            };
            self.hit_detail = Some((
                id,
                boundary,
                true,
                StopDetail::Step(StepUnit::Instruction { master: MARTY_CPU }),
                Some(hit),
            ));
            return true;
        }
        false
    }
}

pub(super) fn physical_ranges_overlap(
    first_start: u32,
    first_len: u32,
    second_start: u32,
    second_len: u32,
) -> bool {
    (0..first_len).any(|first_delta| {
        let first_byte = marty_physical_mask(first_start.wrapping_add(first_delta));
        (0..second_len).any(|second_delta| {
            first_byte == marty_physical_mask(second_start.wrapping_add(second_delta))
        })
    })
}

pub(super) fn linear_ranges_overlap(
    first_start: u32,
    first_len: u32,
    second_start: u32,
    second_len: u32,
) -> bool {
    (0..first_len).any(|first_delta| {
        let first_byte = first_start.wrapping_add(first_delta);
        (0..second_len).any(|second_delta| first_byte == second_start.wrapping_add(second_delta))
    })
}

pub(super) fn port_ranges_overlap(
    first_start: u16,
    first_len: u16,
    second_start: u16,
    second_len: u16,
) -> bool {
    (0..first_len).any(|first_delta| {
        let first_port = first_start.wrapping_add(first_delta);
        (0..second_len).any(|second_delta| first_port == second_start.wrapping_add(second_delta))
    })
}

const fn segment_pairs(r: &CpuRegisters) -> [(u16, u32); 6] {
    [
        (r.seg[0].selector, r.seg[0].base),
        (r.seg[1].selector, r.seg[1].base),
        (r.seg[2].selector, r.seg[2].base),
        (r.seg[3].selector, r.seg[3].base),
        (r.seg[4].selector, r.seg[4].base),
        (r.seg[5].selector, r.seg[5].base),
    ]
}

const fn check_cpu(master: SourceId) -> Result<(), DebugError> {
    if master.0 == MARTY_CPU.0 {
        Ok(())
    } else {
        Err(DebugError::InvalidTarget)
    }
}

const fn map_mode(mode: CpuMode) -> MartyCpuMode {
    match mode {
        CpuMode::Real => MartyCpuMode::Real,
        CpuMode::Protected => MartyCpuMode::Protected,
        CpuMode::Virtual8086 => MartyCpuMode::Virtual8086,
    }
}

const fn map_segment(segment: Segment) -> MartySegmentView {
    MartySegmentView {
        selector: segment.selector,
        base: segment.base,
        limit: segment.limit,
        access: segment.access,
        big: segment.big,
    }
}

fn cpu_view(machine: &Machine) -> MartyCpuView {
    let cpu = machine.processor();
    let r = &cpu.registers;
    let cs = r.seg[Seg::Cs as usize];
    let linear_pc = marty_linear_address(cs.base, r.eip);
    let physical_pc = machine.peek_translate(linear_pc).physical;
    MartyCpuView {
        eax: r.gpr[gpr::EAX],
        ecx: r.gpr[gpr::ECX],
        edx: r.gpr[gpr::EDX],
        ebx: r.gpr[gpr::EBX],
        esp: r.gpr[gpr::ESP],
        ebp: r.gpr[gpr::EBP],
        esi: r.gpr[gpr::ESI],
        edi: r.gpr[gpr::EDI],
        eip: r.eip,
        eflags: r.eflags,
        mode: map_mode(r.mode()),
        cpl: r.cpl(),
        iopl: r.iopl(),
        paging: r.cr0 & CR0_PG != 0,
        es: map_segment(r.seg[Seg::Es as usize]),
        cs: map_segment(cs),
        ss: map_segment(r.seg[Seg::Ss as usize]),
        ds: map_segment(r.seg[Seg::Ds as usize]),
        fs: map_segment(r.seg[Seg::Fs as usize]),
        gs: map_segment(r.seg[Seg::Gs as usize]),
        ldtr: map_segment(r.ldtr),
        tr: map_segment(r.tr),
        gdtr: MartyTableRegisterView {
            base: r.gdtr.base,
            limit: r.gdtr.limit,
        },
        idtr: MartyTableRegisterView {
            base: r.idtr.base,
            limit: r.idtr.limit,
        },
        cr0: r.cr0,
        cr2: r.cr2,
        cr3: r.cr3,
        debug: MartyDebugRegsView {
            dr: r.breakpoint,
            dr6: r.dr6,
            dr7: r.dr7,
        },
        tr6: r.tr6,
        tr7: r.tr7,
        linear_pc,
        physical_pc,
        halted: cpu.is_halted(),
        shutdown: cpu.is_shutdown(),
        nmi_pending: cpu.nmi_pending(),
        in_nmi: cpu.in_nmi(),
        open_step: machine.is_open_step(),
        trap_pending: cpu.trap_pending(),
        tick: machine.time(),
    }
}

fn check_range(address: u64, len: usize, limit: u64) -> Result<u64, DebugError> {
    let end = address
        .checked_add(len as u64)
        .ok_or(DebugError::InvalidTarget)?;
    if end > limit {
        return Err(DebugError::InvalidTarget);
    }
    Ok(address)
}

fn copy_slice(bytes: &[u8], address: u64, out: &mut [u8]) -> Result<(), DebugError> {
    let start = check_range(address, out.len(), bytes.len() as u64)?;
    let start = usize::try_from(start).map_err(|_| DebugError::InvalidTarget)?;
    let end = start
        .checked_add(out.len())
        .ok_or(DebugError::InvalidTarget)?;
    let src = bytes.get(start..end).ok_or(DebugError::InvalidTarget)?;
    out.copy_from_slice(src);
    Ok(())
}

fn valid_watch_len(kind: MartyBreakpointKind, len: u8) -> Result<u8, DebugError> {
    match (kind, len) {
        (MartyBreakpointKind::Execute, 0 | 1) => Ok(1),
        (
            MartyBreakpointKind::Read | MartyBreakpointKind::Write | MartyBreakpointKind::ReadWrite,
            1 | 2 | 4,
        ) => Ok(len),
        _ => Err(DebugError::InvalidTarget),
    }
}

impl MartyProbeExt for MartySession {
    fn marty_cpu(&self) -> Result<MartyCpuView, DebugError> {
        Ok(cpu_view(self.system().machine()))
    }

    fn marty_translate(&self, linear: u32) -> Result<MartyTranslationView, DebugError> {
        let translated = self.system().machine().peek_translate(linear);
        Ok(MartyTranslationView {
            linear,
            physical: translated.physical,
            paging_enabled: translated.paging_enabled,
            from_tlb: translated.from_tlb,
            user_allowed: translated.user_allowed,
            writable: translated.writable,
            dirty: translated.dirty,
        })
    }

    fn marty_descriptor(&self, selector: u16) -> Result<MartyDescriptorView, DebugError> {
        tables::descriptor(self.system().machine(), selector)
    }

    fn marty_interrupt(&self, vector: u8) -> Result<MartyInterruptView, DebugError> {
        tables::interrupt(self.system().machine(), vector)
    }

    fn marty_task_state(&self) -> Result<MartyTaskStateView, DebugError> {
        tables::task_state(self.system().machine())
    }

    fn marty_page_walk(&self, linear: u32) -> Result<MartyPageWalkView, DebugError> {
        tables::page_walk(self.system().machine(), linear)
    }

    fn marty_video(&self) -> Result<MartyVideoView, DebugError> {
        Ok(video::snapshot(self.system().machine()))
    }

    fn marty_palettes(&self) -> Result<MartyPalettesView, DebugError> {
        Ok(video::palettes(self.system().machine()))
    }

    fn marty_sprite(&self, index: u16) -> Result<MartySpriteView, DebugError> {
        video::sprite(self.system().machine(), index)
    }

    fn marty_sound(&self) -> Result<MartySoundView, DebugError> {
        Ok(sound::snapshot(self.system().machine()))
    }

    fn marty_io(&self) -> Result<MartyIoView, DebugError> {
        Ok(io::snapshot(self.system().machine()))
    }

    fn marty_breakpoints(&self) -> Result<Vec<MartyBreakpointView>, DebugError> {
        Ok(self.debugger.rules.clone())
    }

    fn marty_add_breakpoint(
        &mut self,
        address: MartyAddress,
        kind: MartyBreakpointKind,
        len: u8,
    ) -> Result<RuleId, DebugError> {
        if self.integrity_mode() {
            return Err(DebugError::Refused);
        }
        let len = valid_watch_len(kind, len)?;
        let target = match address {
            MartyAddress::Segmented { selector, offset } => {
                MartyWatchTarget::Segmented { selector, offset }
            }
            MartyAddress::Linear(addr) => MartyWatchTarget::Linear(addr),
            MartyAddress::Physical(addr) => MartyWatchTarget::Physical(marty_physical_mask(addr)),
        };
        Ok(self.debugger.add_rule(target, kind, len))
    }

    fn marty_add_port_watch(
        &mut self,
        port: u16,
        kind: MartyBreakpointKind,
    ) -> Result<RuleId, DebugError> {
        if self.integrity_mode() {
            return Err(DebugError::Refused);
        }
        if kind == MartyBreakpointKind::Execute {
            return Err(DebugError::InvalidTarget);
        }
        Ok(self
            .debugger
            .add_rule(MartyWatchTarget::Port(port), kind, 1))
    }

    fn marty_remove_breakpoint(&mut self, id: RuleId) -> Result<(), DebugError> {
        self.debugger.remove_rule(id)
    }

    fn marty_clear_breakpoints(&mut self) -> Result<(), DebugError> {
        self.debugger.clear_rules();
        Ok(())
    }

    fn marty_last_hit(&self) -> Option<MartyStopEvent> {
        self.debugger.last_hit
    }
}

impl Probe for MartySession {
    fn marty_ext(&self) -> Option<&dyn MartyProbeExt> {
        Some(self)
    }

    fn marty_ext_mut(&mut self) -> Option<&mut dyn MartyProbeExt> {
        Some(self)
    }

    fn cpus(&self) -> &[DebugCpu] {
        CPUS
    }

    fn sources(&self) -> &[(SourceId, &'static str)] {
        SOURCES
    }

    fn address_spaces(&self) -> &[(AddressSpace, &'static str)] {
        SPACES
    }

    fn io_space(&self, master: SourceId) -> Option<AddressSpace> {
        (master.0 == MARTY_CPU.0).then_some(MARTY_PORTS)
    }

    fn io_address_mask(&self, _master: SourceId) -> u64 {
        0xFFFF
    }

    fn memory_len(&self, space: AddressSpace) -> Option<u64> {
        match space {
            MARTY_BUS => Some(MARTY_BUS_BYTES),
            MARTY_MAIN_RAM => Some(self.system().machine().main_ram().len() as u64),
            MARTY_VRAM => Some(VRAM_SIZE),
            MARTY_SPRITE_RAM => Some(SPRITE_RAM_SIZE),
            MARTY_SETTINGS_RAM => Some(u64::from(SETTINGS_RAM_SIZE)),
            MARTY_BACKUP_RAM => Some(u64::from(BACKUP_RAM_SIZE)),
            MARTY_WAVE_RAM => Some(WAVE_RAM_SIZE),
            MARTY_PORTS => Some(MARTY_PORT_COUNT),
            MARTY_LINEAR => Some(LINEAR_BYTES),
            _ => None,
        }
    }

    fn editable_spaces(&self) -> Vec<AddressSpace> {
        Vec::new()
    }

    fn searchable_spaces(&self) -> Vec<AddressSpace> {
        vec![
            MARTY_MAIN_RAM,
            MARTY_VRAM,
            MARTY_SPRITE_RAM,
            MARTY_SETTINGS_RAM,
            MARTY_BACKUP_RAM,
            MARTY_WAVE_RAM,
        ]
    }

    fn location(&self, master: SourceId) -> Result<Location, DebugError> {
        check_cpu(master)?;
        let machine = self.system().machine();
        let r = &machine.processor().registers;
        let cs = r.seg[Seg::Cs as usize];
        let linear_pc = marty_linear_address(cs.base, r.eip);
        let mut buf = [0u8; MAX_INSTRUCTION_BYTES];
        let mut fetched = 0usize;
        for slot in &mut buf {
            let delta = u32::try_from(fetched).unwrap_or(0);
            let Some(byte) = machine.peek_linear(linear_pc.wrapping_add(delta)) else {
                break;
            };
            *slot = byte;
            fetched += 1;
        }
        let pc = machine
            .peek_translate(linear_pc)
            .physical
            .unwrap_or(marty_physical_mask(linear_pc));
        if let Some(line) = disassemble(&buf[..fetched], r.eip, cs.big) {
            let len = usize::from(line.length());
            Ok(Location {
                pc,
                bytes: buf[..len].to_vec(),
                complete: true,
                label: None,
            })
        } else {
            Ok(Location {
                pc,
                bytes: buf[..fetched].to_vec(),
                complete: false,
                label: None,
            })
        }
    }

    fn listing(
        &self,
        master: SourceId,
        pc: u32,
        rows: usize,
    ) -> Result<Vec<ListingLine>, DebugError> {
        check_cpu(master)?;
        if u64::from(pc) >= MARTY_BUS_BYTES {
            return Err(DebugError::InvalidTarget);
        }
        let machine = self.system().machine();
        let cs = machine.processor().registers.seg[Seg::Cs as usize];
        let cs_phys_base = marty_physical_mask(cs.base);
        let mut cursor = marty_physical_mask(pc);
        let mut out = Vec::with_capacity(rows.min(MAX_LISTING_ROWS));
        for _ in 0..rows.min(MAX_LISTING_ROWS) {
            let mut buf = [0u8; MAX_INSTRUCTION_BYTES];
            for (index, slot) in buf.iter_mut().enumerate() {
                let delta = u32::try_from(index).unwrap_or(0);
                *slot = machine.peek_memory(cursor.wrapping_add(delta));
            }
            // Listing addresses are 24-bit physical bus offsets; convert to
            // CS-relative EIP for relative branch formatting under the current D bit.
            let offset = cursor.wrapping_sub(cs_phys_base);
            let (len, text) = match disassemble(&buf, offset, cs.big) {
                Some(line) => (usize::from(line.length()), line.to_string()),
                None => (1, alloc::format!("db {:02x}h", buf[0])),
            };
            out.push(ListingLine {
                pc: cursor,
                bytes: buf[..len].to_vec(),
                label: None,
                text,
                target: None,
            });
            let step = u32::try_from(len).unwrap_or(1);
            cursor = marty_physical_mask(cursor.wrapping_add(step));
        }
        Ok(out)
    }

    fn disassemble(&self, master: SourceId, pc: u32, bytes: &[u8]) -> Option<String> {
        check_cpu(master).ok()?;
        let cs = self.system().machine().processor().registers.seg[Seg::Cs as usize];
        disassemble(bytes, pc, cs.big).map(|line| line.to_string())
    }

    fn registers(&self, master: SourceId) -> Result<Vec<Register>, DebugError> {
        check_cpu(master)?;
        let view = cpu_view(self.system().machine());
        let reg32 = |name: &'static str, value: u32| Register {
            name,
            value: u64::from(value),
            bits: 32,
        };
        let reg16 = |name: &'static str, value: u16| Register {
            name,
            value: u64::from(value),
            bits: 16,
        };
        let mut regs = vec![
            reg16("CS", view.cs.selector),
            reg32("EIP", view.eip),
            reg32("LIN_PC", view.linear_pc),
            Register {
                name: "PHYS_PC",
                value: u64::from(view.physical_pc.unwrap_or(0)),
                bits: 24,
            },
            reg32("EFLAGS", view.eflags),
            reg32("EAX", view.eax),
            reg32("ECX", view.ecx),
            reg32("EDX", view.edx),
            reg32("EBX", view.ebx),
            reg32("ESP", view.esp),
            reg32("EBP", view.ebp),
            reg32("ESI", view.esi),
            reg32("EDI", view.edi),
            reg16("ES", view.es.selector),
            reg16("SS", view.ss.selector),
            reg16("DS", view.ds.selector),
            reg16("FS", view.fs.selector),
            reg16("GS", view.gs.selector),
            reg16("LDTR", view.ldtr.selector),
            reg16("TR", view.tr.selector),
            reg32("GDTR_BASE", view.gdtr.base),
            reg16("GDTR_LIMIT", view.gdtr.limit),
            reg32("IDTR_BASE", view.idtr.base),
            reg16("IDTR_LIMIT", view.idtr.limit),
            reg32("CR0", view.cr0),
            reg32("CR2", view.cr2),
            reg32("CR3", view.cr3),
            reg32("DR0", view.debug.dr[0]),
            reg32("DR1", view.debug.dr[1]),
            reg32("DR2", view.debug.dr[2]),
            reg32("DR3", view.debug.dr[3]),
            reg32("DR6", view.debug.dr6),
            reg32("DR7", view.debug.dr7),
            reg32("TR6", view.tr6),
            reg32("TR7", view.tr7),
        ];
        if view.physical_pc.is_none() {
            regs[3].bits = 0;
        }
        Ok(regs)
    }

    fn register_flags(&self, master: SourceId, register: &str) -> &'static [RegisterFlag] {
        if master.0 == MARTY_CPU.0 && register == "EFLAGS" {
            EFLAGS_BITS
        } else {
            &[]
        }
    }

    fn peek(&self, space: AddressSpace, address: u64, out: &mut [u8]) -> Result<(), DebugError> {
        let machine = self.system().machine();
        match space {
            MARTY_BUS => {
                let start = check_range(address, out.len(), MARTY_BUS_BYTES)?;
                for (offset, byte) in out.iter_mut().enumerate() {
                    let addr = u32::try_from(start + offset as u64)
                        .map_err(|_| DebugError::InvalidTarget)?;
                    *byte = machine.peek_memory(addr);
                }
                Ok(())
            }
            MARTY_LINEAR => {
                let start = check_range(address, out.len(), LINEAR_BYTES)?;
                let mut tmp = Vec::with_capacity(out.len());
                for offset in 0..out.len() {
                    let addr = u32::try_from(start + offset as u64)
                        .map_err(|_| DebugError::InvalidTarget)?;
                    tmp.push(machine.peek_linear(addr).ok_or(DebugError::Unavailable)?);
                }
                out.copy_from_slice(&tmp);
                Ok(())
            }
            MARTY_MAIN_RAM => copy_slice(machine.main_ram(), address, out),
            MARTY_VRAM => copy_slice(machine.vram(), address, out),
            MARTY_SPRITE_RAM => copy_slice(machine.sprite_ram(), address, out),
            MARTY_SETTINGS_RAM => copy_slice(machine.settings_ram(), address, out),
            MARTY_BACKUP_RAM => copy_slice(machine.backup_ram(), address, out),
            MARTY_WAVE_RAM => copy_slice(machine.wave_ram(), address, out),
            MARTY_PORTS => {
                let start = check_range(address, out.len(), MARTY_PORT_COUNT)?;
                for (offset, byte) in out.iter_mut().enumerate() {
                    let port = u16::try_from(start + offset as u64)
                        .map_err(|_| DebugError::InvalidTarget)?;
                    *byte = machine.peek_port(port);
                }
                Ok(())
            }
            _ => Err(DebugError::InvalidTarget),
        }
    }

    fn pause(&mut self) -> Result<Time, DebugError> {
        Ok(self.cut())
    }

    fn set_rule(&mut self, rule: Rule) -> Result<RuleId, DebugError> {
        if self.integrity_mode() {
            return Err(DebugError::Refused);
        }
        check_cpu(rule.source)?;
        match rule.selector {
            RuleSelector::Instruction { pc } => self.marty_add_breakpoint(
                MartyAddress::Physical(pc),
                MartyBreakpointKind::Execute,
                1,
            ),
            RuleSelector::Access {
                space: AccessSpace::Architectural(space),
                addresses,
                kind,
                lanes,
                phase,
                value,
                status,
                action,
            } => {
                if phase != AccessPhase::Post
                    || lanes != 0
                    || value.is_some()
                    || status.is_some()
                    || action != RuleAction::Stop
                {
                    return Err(DebugError::Unsupported);
                }
                let start = *addresses.start();
                let end = *addresses.end();
                if end < start {
                    return Err(DebugError::InvalidTarget);
                }
                let span = end.saturating_sub(start).saturating_add(1);
                let bp_kind = match kind {
                    AccessKind::Read => MartyBreakpointKind::Read,
                    AccessKind::Write => MartyBreakpointKind::Write,
                    AccessKind::Execute => MartyBreakpointKind::Execute,
                };
                match space {
                    MARTY_PORTS => {
                        let port = u16::try_from(start).map_err(|_| DebugError::InvalidTarget)?;
                        if span != 1 {
                            return Err(DebugError::Unsupported);
                        }
                        self.marty_add_port_watch(port, bp_kind)
                    }
                    MARTY_BUS => {
                        let addr = u32::try_from(start).map_err(|_| DebugError::InvalidTarget)?;
                        let len = u8::try_from(span).map_err(|_| DebugError::InvalidTarget)?;
                        self.marty_add_breakpoint(MartyAddress::Physical(addr), bp_kind, len)
                    }
                    MARTY_LINEAR => {
                        let addr = u32::try_from(start).map_err(|_| DebugError::InvalidTarget)?;
                        let len = u8::try_from(span).map_err(|_| DebugError::InvalidTarget)?;
                        self.marty_add_breakpoint(MartyAddress::Linear(addr), bp_kind, len)
                    }
                    _ => Err(DebugError::Unsupported),
                }
            }
            _ => Err(DebugError::Unsupported),
        }
    }

    fn clear_rule(&mut self, id: RuleId) -> Result<(), DebugError> {
        self.marty_remove_breakpoint(id)
    }

    fn step(&mut self, unit: StepUnit) -> Result<RuleId, DebugError> {
        if self.integrity_mode() {
            return Err(DebugError::Refused);
        }
        match unit {
            StepUnit::Instruction { master } => {
                check_cpu(master)?;
                let id = self.debugger.alloc_id();
                self.debugger.pending_step = Some(PendingStep::Instruction { id });
                Ok(id)
            }
            StepUnit::RunTo { master, pc } => {
                check_cpu(master)?;
                let id = self.debugger.alloc_id();
                self.debugger.pending_step = Some(PendingStep::RunTo {
                    id,
                    pc: marty_physical_mask(pc),
                });
                Ok(id)
            }
            _ => Err(DebugError::Unsupported),
        }
    }

    fn last_writer(&self, _: AddressSpace, _: u64) -> Result<LastWriter, DebugError> {
        Err(DebugError::Unsupported)
    }

    fn write(&mut self, _: AddressSpace, _: u64, _: u8, _: u64, _: Time) -> Result<(), DebugError> {
        Err(DebugError::Unsupported)
    }
}
