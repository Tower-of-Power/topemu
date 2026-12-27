// SPDX-License-Identifier: MPL-2.0
//! # Dreamcast SH-4 register, FPU bank, TLB and breakpoint inspection (DBG-01)
//!
//! ## Overview
//!
//! Snapshots the SH7750 core register banks, control and system registers,
//! dual FPU banks and both TLB arrays at the session's current cut without
//! advancing time, touching bus state or changing TLB replacement order.
//! Host-side execution breakpoints and stepping live outside machine state and
//! never change canonical hashes, savestates or uninterrupted field output.
//!
//! ## Register and array map
//!
//! | Group | Registers / entries |
//! |---|---|
//! | General | `R0..R15`, `R0_BANK0..R7_BANK0`, `R0_BANK1..R7_BANK1` |
//! | Control | `SR`, `GBR`, `VBR`, `SSR`, `SPC`, `SGR`, `DBR` |
//! | System | `MACH`, `MACL`, `PR`, `PC`, `FPUL`, `FPSCR` |
//! | FPU banks | `FR0..FR15`, `XF0..XF15` (paired as `DR0..DR7`, `XD0..XD7`) |
//! | Core causes | `TEA`, `TRA`, `EXPEVT`, `INTEVT` |
//! | MMU control | `PTEH`, `PTEL`, `PTEA`, `TTB`, `MMUCR` |
//! | TLB arrays | 4-entry ITLB (`0..4`), 64-entry UTLB (`0..64`) |
//!
//! `Probe::registers(DC_SH4)` emits the 77 32-bit architectural registers
//! (live `R0..R15`, both `R0..R7` banks, control/system registers and
//! `FR0..FR15`/`XF0..XF15`); `DR`/`XD` pairs, core cause registers and the MMU
//! arrays are exposed through `DcProbeExt::{dc_sh4, dc_mmu}`.
//!
//! ## Behaviour and quirks
//!
//! 1. **General register banks.** Instructions see bank 1 only when `SR.MD`
//!    and `SR.RB` are both set; otherwise bank 0 is active and `Rn_BANK`
//!    reaches bank 1 (official \[1] §2, high). `DcSh4View::r_bank` always
//!    reports `[bank0, bank1]` in physical bank order alongside live `r`.
//! 2. **Dual FPU banks.** `FPSCR.FR` swaps which physical bank is mapped as
//!    `FR0..FR15` vs `XF0..XF15` (official \[1] FPU chapter, high). Both raw
//!    32-bit IEEE 754 bit arrays are exposed directly with no host float math.
//! 3. **ITLB and UTLB.** ITLB entries store no `D`, `WT` or `PR[0]` bits
//!    (official \[2] §3, high). `DcTlbEntry` reports raw `PTEH`/`PTEL`/`PTEA`
//!    words alongside page-size-aligned `vpn`/`ppn` bases and decoded flags.
//! 4. **Breakpoints and stepping.** Rules match before an SH-4 instruction
//!    starts at an instruction boundary (`!mid_step` and `!asleep`). Continuing
//!    from a stop skips only rules already reported at that exact cut; a later
//!    visit to the same PC triggers again. Replacing a rule or restoring a
//!    state resets `RuleStatus`, so a rule at the current PC fires again on
//!    continue. `DC_MAIN_RAM` execute rules resolve the current PC passively
//!    through the MMU without touching ITLB/UTLB state and do not match a
//!    faulting fetch; logical PC and `DC_SH4_BUS` rules fire before fetch
//!    faults. Media and unimplemented-instruction faults take precedence over
//!    breakpoints. A delayed branch and its delay slot are one atomic SH-4
//!    step; stepping with a pending interrupt or while sleeping stops after
//!    interrupt entry before the handler's first instruction executes.
//!    (model \[3], high)
//!
//! ## Known unknowns
//!
//! U-5200 (blocked exception state), U-5204 (step cycle timing) and U-5210
//! (TLB replacement details) follow the current SH7750 machine model.
//!
//! ## References
//!
//! 1. Hitachi/Renesas, *SH-4 Software Manual*, §2 (programming model) and FPU
//!    chapter.
//! 2. Renesas, *SH7750, SH7750S, SH7750R Group User's Manual: Hardware*,
//!    R01UH0456EJ0702, §3 (MMU).
//! 3. `TopEmu` at `4344f57a7`,
//!    `crates/top-sh7750/src/regs.rs:116–275`,
//!    `crates/top-sh7750/src/mmu.rs:114–420`,
//!    `crates/top-sh7750/src/cpu.rs:84–290`,
//!    `crates/top-sh7750/src/chip.rs:384–418`,
//!    `crates/top-machine-dc/src/inspect.rs:56–76`,
//!    `crates/top-machine-dc/src/machine.rs:480–640`,
//!    `crates/top-machine-dc/src/run.rs:340–425`.

use alloc::{collections::VecDeque, vec::Vec};

use top_core::dc::{
    Machine, SH4_ITLB_ENTRIES, SH4_UTLB_ENTRIES, Sh4Registers, Sh4TlbEntry, sh4_ccn,
};
use top_host_api::{
    AccessKind, AccessPhase, AccessSpace, DC_ARM, DC_ITLB_ENTRIES, DC_MAIN_RAM, DC_SH4, DC_SH4_BUS,
    DC_UTLB_ENTRIES, DcMmuView, DcPageSize, DcSh4View, DcTlbEntry, DebugError, DebugStop, Location,
    Register, RegisterFlag, Rule, RuleAction, RuleHit, RuleHitCategory, RuleId, RuleOptions,
    RuleSelector, RuleStatus, RuleTrigger, SourceId, StepUnit, StopDetail, StopReason, Time,
};

use crate::system::stopped;

const _: () = assert!(SH4_ITLB_ENTRIES == DC_ITLB_ENTRIES);
const _: () = assert!(SH4_UTLB_ENTRIES == DC_UTLB_ENTRIES);

const MAX_HITS: usize = 128;
const BUS_BYTES: u64 = 1 << 32;
const MAIN_RAM_BYTES: u64 = 1 << 24;

const GENERAL: [&str; 16] = [
    "r0", "r1", "r2", "r3", "r4", "r5", "r6", "r7", "r8", "r9", "r10", "r11", "r12", "r13", "r14",
    "r15",
];
const BANK0: [&str; 8] = [
    "r0_bank0", "r1_bank0", "r2_bank0", "r3_bank0", "r4_bank0", "r5_bank0", "r6_bank0", "r7_bank0",
];
const BANK1: [&str; 8] = [
    "r0_bank1", "r1_bank1", "r2_bank1", "r3_bank1", "r4_bank1", "r5_bank1", "r6_bank1", "r7_bank1",
];
const FR_NAMES: [&str; 16] = [
    "fr0", "fr1", "fr2", "fr3", "fr4", "fr5", "fr6", "fr7", "fr8", "fr9", "fr10", "fr11", "fr12",
    "fr13", "fr14", "fr15",
];
const XF_NAMES: [&str; 16] = [
    "xf0", "xf1", "xf2", "xf3", "xf4", "xf5", "xf6", "xf7", "xf8", "xf9", "xf10", "xf11", "xf12",
    "xf13", "xf14", "xf15",
];

/// Named bits of `SR`, most significant bit first.
const SR_FLAGS: &[RegisterFlag] = &[
    RegisterFlag {
        name: "MD",
        bit: 30,
    },
    RegisterFlag {
        name: "RB",
        bit: 29,
    },
    RegisterFlag {
        name: "BL",
        bit: 28,
    },
    RegisterFlag {
        name: "FD",
        bit: 15,
    },
    RegisterFlag { name: "M", bit: 9 },
    RegisterFlag { name: "Q", bit: 8 },
    RegisterFlag { name: "S", bit: 1 },
    RegisterFlag { name: "T", bit: 0 },
];

/// Named bits of `FPSCR`, most significant bit first.
const FPSCR_FLAGS: &[RegisterFlag] = &[
    RegisterFlag {
        name: "FR",
        bit: 21,
    },
    RegisterFlag {
        name: "SZ",
        bit: 20,
    },
    RegisterFlag {
        name: "PR",
        bit: 19,
    },
    RegisterFlag {
        name: "DN",
        bit: 18,
    },
    RegisterFlag {
        name: "CE",
        bit: 17,
    },
    RegisterFlag {
        name: "CV",
        bit: 16,
    },
    RegisterFlag {
        name: "CZ",
        bit: 15,
    },
    RegisterFlag {
        name: "CO",
        bit: 14,
    },
    RegisterFlag {
        name: "CU",
        bit: 13,
    },
    RegisterFlag {
        name: "CI",
        bit: 12,
    },
    RegisterFlag {
        name: "EV",
        bit: 11,
    },
    RegisterFlag {
        name: "EZ",
        bit: 10,
    },
    RegisterFlag { name: "EO", bit: 9 },
    RegisterFlag { name: "EU", bit: 8 },
    RegisterFlag { name: "EI", bit: 7 },
    RegisterFlag { name: "FV", bit: 6 },
    RegisterFlag { name: "FZ", bit: 5 },
    RegisterFlag { name: "FO", bit: 4 },
    RegisterFlag { name: "FU", bit: 3 },
    RegisterFlag { name: "FI", bit: 2 },
];

pub(super) fn view(machine: &Machine) -> DcSh4View {
    let cpu = &machine.processor().cpu;
    let regs = &cpu.regs;
    let visible: [u32; 8] = core::array::from_fn(|i| regs.r[i]);
    let r_bank = if Sh4Registers::bank1_visible(regs.sr) {
        [regs.r_bank, visible]
    } else {
        [visible, regs.r_bank]
    };
    DcSh4View {
        r: regs.r,
        r_bank,
        sr: regs.sr,
        gbr: regs.gbr,
        vbr: regs.vbr,
        ssr: regs.ssr,
        spc: regs.spc,
        sgr: regs.sgr,
        dbr: regs.dbr,
        mach: regs.mach,
        macl: regs.macl,
        pr: regs.pr,
        pc: regs.pc,
        fpul: regs.fpul,
        fpscr: regs.fpscr,
        fr: regs.fr,
        xf: regs.xf,
        tea: cpu.tea,
        tra: cpu.tra,
        expevt: cpu.expevt,
        intevt: cpu.intevt,
        asleep: cpu.asleep(),
        mid_step: cpu.mid_step(),
    }
}

const fn page_size(ptel: u32) -> DcPageSize {
    match (ptel & (1 << 7) != 0, ptel & (1 << 4) != 0) {
        (false, false) => DcPageSize::Size1K,
        (false, true) => DcPageSize::Size4K,
        (true, false) => DcPageSize::Size64K,
        (true, true) => DcPageSize::Size1M,
    }
}

const fn tlb_entry(entry: Sh4TlbEntry) -> DcTlbEntry {
    let offset = entry.offset_mask();
    DcTlbEntry {
        pteh: entry.pteh,
        ptel: entry.ptel,
        ptea: entry.ptea,
        vpn: entry.pteh & sh4_ccn::PTEH_VPN & !offset,
        ppn: entry.ptel & sh4_ccn::PTEL_PPN & !offset,
        asid: (entry.pteh & sh4_ccn::PTEH_ASID).to_le_bytes()[0],
        size: page_size(entry.ptel),
        protection: ((entry.ptel & sh4_ccn::PTEL_PR) >> 5).to_le_bytes()[0],
        valid: entry.ptel & sh4_ccn::PTEL_V != 0,
        dirty: entry.ptel & sh4_ccn::PTEL_D != 0,
        shared: entry.ptel & sh4_ccn::PTEL_SH != 0,
    }
}

pub(super) fn mmu(machine: &Machine) -> DcMmuView {
    let mmu = &machine.processor().on_chip.mmu;
    let pteh = mmu.pteh();
    let mmucr = mmu.mmucr();
    DcMmuView {
        pteh,
        ptel: mmu.ptel(),
        ptea: mmu.ptea(),
        ttb: mmu.ttb(),
        mmucr,
        enabled: mmu.on(),
        single_virtual: mmucr & sh4_ccn::MMUCR_SV != 0,
        store_queues_privileged: mmu.queues_privileged(),
        asid: (pteh & sh4_ccn::PTEH_ASID).to_le_bytes()[0],
        urc: ((mmucr >> sh4_ccn::MMUCR_URC_SHIFT) & 0x3F).to_le_bytes()[0],
        urb: ((mmucr >> sh4_ccn::MMUCR_URB_SHIFT) & 0x3F).to_le_bytes()[0],
        lrui: ((mmucr >> sh4_ccn::MMUCR_LRUI_SHIFT) & 0x3F).to_le_bytes()[0],
        itlb: mmu.instruction().map(tlb_entry),
        utlb: mmu.unified().map(tlb_entry),
    }
}

pub(super) fn registers(machine: &Machine) -> Vec<Register> {
    let sh4 = view(machine);
    let mut rows = Vec::with_capacity(77);
    let mut push = |name: &'static str, value: u32| {
        rows.push(Register {
            name,
            value: u64::from(value),
            bits: 32,
        });
    };
    for (name, value) in GENERAL.into_iter().zip(sh4.r) {
        push(name, value);
    }
    for (name, value) in [
        ("pc", sh4.pc),
        ("pr", sh4.pr),
        ("sr", sh4.sr),
        ("gbr", sh4.gbr),
        ("vbr", sh4.vbr),
        ("ssr", sh4.ssr),
        ("spc", sh4.spc),
        ("sgr", sh4.sgr),
        ("dbr", sh4.dbr),
        ("mach", sh4.mach),
        ("macl", sh4.macl),
        ("fpul", sh4.fpul),
        ("fpscr", sh4.fpscr),
    ] {
        push(name, value);
    }
    for (name, value) in BANK0.into_iter().zip(sh4.r_bank[0]) {
        push(name, value);
    }
    for (name, value) in BANK1.into_iter().zip(sh4.r_bank[1]) {
        push(name, value);
    }
    for (name, value) in FR_NAMES.into_iter().zip(sh4.fr) {
        push(name, value);
    }
    for (name, value) in XF_NAMES.into_iter().zip(sh4.xf) {
        push(name, value);
    }
    rows
}

pub(super) fn register_flags(name: &str) -> &'static [RegisterFlag] {
    match name {
        "sr" => SR_FLAGS,
        "fpscr" => FPSCR_FLAGS,
        _ => &[],
    }
}

pub(super) fn location(machine: &Machine) -> Location {
    let pc = machine.processor().cpu.regs.pc;
    let word = machine
        .processor()
        .pending_opcode()
        .or_else(|| machine.sh4_opcode(pc));
    Location {
        pc,
        bytes: word.map_or_else(Vec::new, |value| value.to_le_bytes().to_vec()),
        complete: word.is_some(),
        label: None,
    }
}

const fn check_sh4_source(source: SourceId) -> Result<(), DebugError> {
    if source.0 == DC_SH4.0 {
        Ok(())
    } else if source.0 == DC_ARM.0 {
        Err(DebugError::Unsupported)
    } else {
        Err(DebugError::InvalidTarget)
    }
}

const fn check_pc(pc: u32) -> Result<(), DebugError> {
    if pc & 1 == 0 {
        Ok(())
    } else {
        Err(DebugError::InvalidTarget)
    }
}

fn validate_options(options: &RuleOptions) -> Result<bool, DebugError> {
    if options.condition.is_some() || options.every.is_some() || options.action != RuleAction::Stop
    {
        return Err(DebugError::Unsupported);
    }
    Ok(options.once)
}

struct Breakpoint {
    id: RuleId,
    rule: Rule,
    once: bool,
    status: RuleStatus,
}

impl Breakpoint {
    fn validate(rule: &Rule) -> Result<bool, DebugError> {
        check_sh4_source(rule.source)?;
        match &rule.selector {
            RuleSelector::Instruction { pc } => {
                check_pc(*pc)?;
                Ok(false)
            }
            RuleSelector::Conditional {
                trigger: RuleTrigger::Pc(pc),
                options,
            } => {
                check_pc(*pc)?;
                validate_options(options)
            }
            RuleSelector::Access {
                space: AccessSpace::Architectural(space),
                addresses,
                kind: AccessKind::Execute,
                lanes: 0,
                phase: AccessPhase::Pre,
                value: None,
                status: None,
                action: RuleAction::Stop,
            } => {
                let limit = match *space {
                    DC_SH4_BUS => BUS_BYTES,
                    DC_MAIN_RAM => MAIN_RAM_BYTES,
                    _ => return Err(DebugError::Unsupported),
                };
                if addresses.is_empty() || *addresses.end() >= limit {
                    return Err(DebugError::InvalidTarget);
                }
                if addresses.start().next_multiple_of(2) > *addresses.end() {
                    return Err(DebugError::InvalidTarget);
                }
                Ok(false)
            }
            _ => Err(DebugError::Unsupported),
        }
    }

    fn detail(&self, machine: &Machine) -> Option<StopDetail> {
        if self.status.disabled {
            return None;
        }
        // Continuing from a stop skips only rules already reported at this cut.
        // Returning to the same PC later has a strictly greater tick.
        if self.status.last.is_some_and(|hit| hit.at == machine.now()) {
            return None;
        }
        let pc = machine.processor().cpu.regs.pc;
        match &self.rule.selector {
            RuleSelector::Instruction { pc: at }
            | RuleSelector::Conditional {
                trigger: RuleTrigger::Pc(at),
                ..
            } if *at == pc => Some(StopDetail::Instruction { pc }),
            RuleSelector::Access {
                space, addresses, ..
            } => {
                let address = if *space == AccessSpace::Architectural(DC_MAIN_RAM) {
                    machine.sh4_main_ram_pc(pc)?
                } else {
                    pc
                };
                let address = u64::from(address);
                addresses.contains(&address).then_some(StopDetail::Access {
                    space: *space,
                    address,
                    kind: AccessKind::Execute,
                    lanes: 0,
                    phase: AccessPhase::Pre,
                    value: None,
                    status: None,
                })
            }
            _ => None,
        }
    }
}

#[derive(Clone, Copy)]
struct Step {
    id: RuleId,
    unit: StepUnit,
    start: u64,
    was_asleep: bool,
}

impl Step {
    fn reached(self, machine: &Machine) -> bool {
        let cpu = &machine.processor().cpu;
        match self.unit {
            StepUnit::Instruction { .. } => {
                machine.now().edge > self.start && (!self.was_asleep || !cpu.asleep())
            }
            StepUnit::RunTo { pc, .. } => {
                machine.now().edge > self.start && !cpu.asleep() && cpu.regs.pc == pc
            }
            _ => false,
        }
    }
}

/// Host-only SH-4 breakpoints and stepping, outside machine state.
#[derive(Default)]
pub(crate) struct Debugger {
    last_id: RuleId,
    rules: Vec<Breakpoint>,
    step: Option<Step>,
    hits: VecDeque<RuleHit>,
}

impl Debugger {
    pub(crate) fn armed(&self) -> bool {
        self.step.is_some() || self.rules.iter().any(|point| !point.status.disabled)
    }

    fn next_id(&mut self) -> Result<RuleId, DebugError> {
        self.last_id = self.last_id.checked_add(1).ok_or(DebugError::QueueFull)?;
        Ok(self.last_id)
    }

    fn index(&self, id: RuleId) -> Result<usize, DebugError> {
        self.rules
            .iter()
            .position(|point| point.id == id)
            .ok_or(DebugError::UnknownRule)
    }

    pub(super) fn install(
        &mut self,
        replace: Option<RuleId>,
        rule: Rule,
    ) -> Result<RuleId, DebugError> {
        let once = Breakpoint::validate(&rule)?;
        let index = replace.map(|id| self.index(id)).transpose()?;
        let id = self.next_id()?;
        let point = Breakpoint {
            id,
            rule,
            once,
            status: RuleStatus::default(),
        };
        if let Some(index) = index {
            self.rules[index] = point;
        } else {
            self.rules.push(point);
        }
        Ok(id)
    }

    pub(super) fn clear(&mut self, id: RuleId) -> Result<(), DebugError> {
        if self.step.is_some_and(|step| step.id == id) {
            self.cancel_step();
        } else {
            self.rules.remove(self.index(id)?);
        }
        Ok(())
    }

    pub(super) fn rules(&self) -> Vec<(RuleId, Rule)> {
        self.rules
            .iter()
            .map(|point| (point.id, point.rule.clone()))
            .collect()
    }

    pub(super) fn status(&self, id: RuleId) -> Option<RuleStatus> {
        Some(self.rules[self.index(id).ok()?].status)
    }

    pub(super) fn hits(&self) -> Vec<RuleHit> {
        self.hits.iter().copied().collect()
    }

    pub(super) fn step(&mut self, unit: StepUnit, machine: &Machine) -> Result<RuleId, DebugError> {
        match unit {
            StepUnit::Instruction { master } => check_sh4_source(master)?,
            StepUnit::RunTo { master, pc } => {
                check_sh4_source(master)?;
                check_pc(pc)?;
            }
            _ => return Err(DebugError::Unsupported),
        }
        let id = self.next_id()?;
        self.step = Some(Step {
            id,
            unit,
            start: machine.now().edge,
            was_asleep: machine.processor().cpu.asleep(),
        });
        Ok(id)
    }

    pub(crate) const fn cancel_step(&mut self) {
        self.step = None;
    }

    pub(crate) fn after_restore(&mut self) {
        self.cancel_step();
        self.hits.clear();
        for point in &mut self.rules {
            point.status = RuleStatus::default();
        }
    }

    pub(crate) fn matches(&self, machine: &Machine) -> bool {
        let asleep = machine.processor().cpu.asleep();
        self.step.is_some_and(|step| step.reached(machine))
            || (!asleep
                && self
                    .rules
                    .iter()
                    .any(|point| point.detail(machine).is_some()))
    }

    pub(crate) fn finish(&mut self, machine: &Machine, target: Time) -> StopReason {
        let cut = machine.now();
        let mut reason = stopped(cut, target);
        let here = location(machine);
        let mut report = |rule_id, occurrence, detail| {
            reason.stops.push(DebugStop {
                source: DC_SH4,
                at: cut,
                occurrence,
                rule_id,
                pending: !matches!(detail, StopDetail::Step(_)),
                detail,
                location: Some(here.clone()),
                activity: None,
            });
        };
        if let Some(step) = self.step.filter(|step| step.reached(machine)) {
            report(step.id, 1, StopDetail::Step(step.unit));
            self.cancel_step();
        }
        if !machine.processor().cpu.asleep() {
            for point in &mut self.rules {
                if let Some(detail) = point.detail(machine) {
                    let status = &mut point.status;
                    status.matches = status.matches.saturating_add(1);
                    status.actions = status.matches;
                    let hit = RuleHit {
                        rule_id: point.id,
                        source: 0,
                        at: cut,
                        occurrence: status.matches,
                        category: RuleHitCategory::Stop,
                    };
                    status.last = Some(hit);
                    if point.once {
                        status.disabled = true;
                    }
                    if self.hits.len() == MAX_HITS {
                        self.hits.pop_front();
                    }
                    self.hits.push_back(hit);
                    report(point.id, status.matches, detail);
                }
            }
        }
        reason.step_pending = self.step.is_some();
        reason
    }
}
