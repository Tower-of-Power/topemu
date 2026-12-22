// SPDX-License-Identifier: MPL-2.0
//! Game Boy Advance adapter for the shared debugger workspace.

use alloc::{format, string::String, vec::Vec};

use top_core::gba::{
    Arm7Instruction, GbaDebugView, GbaDebugWrite, GbaRegion, GbaSnapshot, Size, Thumb,
};
use top_host_api::{
    AccessKind, AccessPhase, AccessSpace, AddressSpace, CallHistory, CdlConfig, CdlFlags,
    CdlSummary, DebugCpu, DebugError, GBA_ARM, GBA_ARM_BUS, GbaSwiLog, GbaWatch, LastWriter,
    ListingLine, Location, Probe, Register, RegisterPoke, Rule, RuleAction, RuleId, RuleSelector,
    SourceId, StepUnit, Time,
};

use super::{GbaSession, Goal, HostRule, ReturnSite, Selector, Step, T, cdl};

const NAME: &str = "ARM7TDMI";
const CPU: DebugCpu = DebugCpu {
    source: GBA_ARM,
    name: NAME,
    address_digits: 8,
    space: GBA_ARM_BUS,
    ram_start: 0x0200_0000,
};
pub(super) const REGISTERS: [&str; 16] = [
    "r0", "r1", "r2", "r3", "r4", "r5", "r6", "r7", "r8", "r9", "r10", "r11", "r12", "r13", "r14",
    "r15",
];

fn address(value: u64) -> Result<u32, DebugError> {
    u32::try_from(value).map_err(|_| DebugError::InvalidTarget)
}

fn selector(rule: &Rule) -> Result<Selector, DebugError> {
    if rule.source != GBA_ARM {
        return Err(DebugError::InvalidTarget);
    }
    match &rule.selector {
        RuleSelector::Instruction { pc } if pc & 1 == 0 => Ok(Selector::Pc(*pc)),
        RuleSelector::GbaWatch(watch)
            if !watch.addresses.is_empty()
                && (watch.kind != AccessKind::Execute || watch.width != Some(Size::Byte)) =>
        {
            Ok(Selector::Watch(watch.clone(), 0))
        }
        RuleSelector::Instruction { .. } | RuleSelector::GbaWatch(_) => {
            Err(DebugError::InvalidTarget)
        }
        RuleSelector::Access {
            space: AccessSpace::Architectural(GBA_ARM_BUS),
            addresses,
            kind,
            lanes,
            phase,
            value,
            status: None,
            action: RuleAction::Stop,
        } if !addresses.is_empty()
            && *lanes <= 15
            && matches!(
                (kind, phase),
                (AccessKind::Execute, AccessPhase::Pre)
                    | (AccessKind::Read | AccessKind::Write, AccessPhase::Post)
            ) =>
        {
            Ok(Selector::Watch(
                GbaWatch {
                    addresses: address(*addresses.start())?..=address(*addresses.end())?,
                    kind: *kind,
                    width: None,
                    value: value.map(address).transpose()?,
                },
                *lanes,
            ))
        }
        _ => Err(DebugError::Unsupported),
    }
}

fn register(name: &'static str, value: u32) -> Register {
    Register {
        name,
        value: u64::from(value),
        bits: 32,
    }
}

fn registers(snapshot: &GbaSnapshot) -> Vec<Register> {
    let state = snapshot.architecture;
    let mut r = state.r;
    r[15] = snapshot.execute_address;
    let mut result: Vec<_> = REGISTERS
        .into_iter()
        .zip(r)
        .map(|(name, value)| register(name, value))
        .collect();
    result.push(register("cpsr", state.cpsr));
    if let Some(value) = snapshot.active_spsr {
        result.push(register("spsr", value));
    }
    let fiq = if state.slot == 1 {
        [r[8], r[9], r[10], r[11], r[12]]
    } else {
        state.fiq_hi
    };
    for (name, value) in [
        ("r8_usr", snapshot.user_hi[0]),
        ("r9_usr", snapshot.user_hi[1]),
        ("r10_usr", snapshot.user_hi[2]),
        ("r11_usr", snapshot.user_hi[3]),
        ("r12_usr", snapshot.user_hi[4]),
        ("r8_fiq", fiq[0]),
        ("r9_fiq", fiq[1]),
        ("r10_fiq", fiq[2]),
        ("r11_fiq", fiq[3]),
        ("r12_fiq", fiq[4]),
    ] {
        result.push(register(name, value));
    }
    let banks = [
        ("sp_usr", "lr_usr"),
        ("sp_fiq", "lr_fiq"),
        ("sp_irq", "lr_irq"),
        ("sp_svc", "lr_svc"),
        ("sp_abt", "lr_abt"),
        ("sp_und", "lr_und"),
    ];
    for (index, ((sp, lr), saved)) in banks.into_iter().zip(state.bank).enumerate() {
        let [r13, r14] = if usize::from(state.slot) == index {
            [r[13], r[14]]
        } else {
            saved
        };
        result.extend([register(sp, r13), register(lr, r14)]);
    }
    result.extend(
        ["spsr_fiq", "spsr_svc", "spsr_abt", "spsr_irq", "spsr_und"]
            .into_iter()
            .zip(state.spsr)
            .map(|(name, value)| register(name, value)),
    );
    result
}

fn decode(thumb: bool, pc: u32, bytes: &[u8]) -> Option<String> {
    if thumb {
        let opcode = u16::from_le_bytes(bytes.get(..2)?.try_into().ok()?);
        Some(format!(
            "{}",
            Thumb {
                opcode,
                address: pc
            }
        ))
    } else {
        let opcode = u32::from_le_bytes(bytes.get(..4)?.try_into().ok()?);
        Some(format!(
            "{}",
            Arm7Instruction {
                opcode,
                address: pc
            }
        ))
    }
}

impl GbaSession {
    fn permit_debug(&self) -> Result<(), DebugError> {
        if self.debugger_permitted() {
            Ok(())
        } else {
            Err(DebugError::Refused)
        }
    }

    fn thumb_at(&self) -> bool {
        self.debug_cpu().architecture.cpsr & T != 0
    }

    fn instruction(&self, snapshot: &GbaSnapshot, pc: u32) -> Result<Vec<u8>, DebugError> {
        let width = if snapshot.architecture.cpsr & T == 0 {
            4
        } else {
            2
        };
        if snapshot.at_dispatch && pc == snapshot.execute_address {
            return Ok(snapshot.opcode.to_le_bytes()[..width].into());
        }
        if let GbaDebugView::Raw(bios) = self.debug_view(GbaRegion::Bios)
            && let Some(bytes) = usize::try_from(pc)
                .ok()
                .and_then(|offset| bios.get(offset..offset.checked_add(width)?))
        {
            return Ok(bytes.into());
        }
        let mut bytes = [0; 4];
        self.peek(GBA_ARM_BUS, u64::from(pc), &mut bytes[..width])?;
        Ok(bytes[..width].into())
    }

    fn step_goal(&self, unit: StepUnit) -> Result<Goal, DebugError> {
        let snapshot = self.debug_cpu();
        let state = snapshot.architecture;
        let pc = snapshot.execute_address;
        let thumb = state.cpsr & T != 0;
        match unit {
            StepUnit::Instruction { master: GBA_ARM } => Ok(Goal::Retire),
            StepUnit::RunTo {
                master: GBA_ARM,
                pc,
            } if pc & 1 == 0 => Ok(Goal::Pc(pc)),
            StepUnit::Out { master: GBA_ARM } => {
                let site = self
                    .debugger
                    .as_ref()
                    .and_then(|mux| mux.flow.return_site());
                let lr = state.r[14];
                Ok(Goal::Return(site.unwrap_or(ReturnSite {
                    pc: lr & !1,
                    mode: (state.cpsr & 0x1f) | ((lr & 1) << 5),
                    sp: None,
                })))
            }
            StepUnit::Over { master: GBA_ARM } => {
                if !snapshot.at_dispatch {
                    return Ok(Goal::Retire);
                }
                let op = snapshot.opcode;
                let width = if thumb {
                    match op & 0xf800 {
                        0xf000 if state.pipe[1] & 0xf800 == 0xf800 => 4,
                        0xf800 => 2,
                        _ if op & 0xff00 == 0xdf00 => 2,
                        _ => 0,
                    }
                } else if op >> 28 != 15 && matches!((op >> 24) & 15, 11 | 15) {
                    4
                } else {
                    0
                };
                if width == 0 {
                    Ok(Goal::Retire)
                } else {
                    Ok(Goal::Return(ReturnSite {
                        pc: pc.wrapping_add(width),
                        mode: state.cpsr & 0x3f,
                        sp: Some(state.r[13]),
                    }))
                }
            }
            _ => Err(DebugError::Unsupported),
        }
    }
}

impl Probe for GbaSession {
    fn cpus(&self) -> &[DebugCpu] {
        if self.debugger_permitted() {
            &[CPU]
        } else {
            &[]
        }
    }

    fn sources(&self) -> &[(SourceId, &'static str)] {
        &[(GBA_ARM, NAME)]
    }

    fn address_spaces(&self) -> &[(AddressSpace, &'static str)] {
        &[(GBA_ARM_BUS, "ARM bus")]
    }

    fn memory_len(&self, space: AddressSpace) -> Option<u64> {
        (space == GBA_ARM_BUS).then_some(cdl::ADDRESS_LEN)
    }

    fn location(&self, master: SourceId) -> Result<Location, DebugError> {
        self.permit_debug()?;
        if master != GBA_ARM {
            return Err(DebugError::InvalidTarget);
        }
        let snapshot = self.debug_cpu();
        let pc = snapshot.execute_address;
        Ok(Location {
            pc,
            bytes: self.instruction(&snapshot, pc)?,
            complete: true,
            label: None,
        })
    }

    fn listing(
        &self,
        master: SourceId,
        pc: u32,
        rows: usize,
    ) -> Result<Vec<ListingLine>, DebugError> {
        self.permit_debug()?;
        if master != GBA_ARM {
            return Err(DebugError::InvalidTarget);
        }
        let snapshot = self.debug_cpu();
        // This is a linear view in the live instruction set. Following an
        // executed BX refreshes the window with the resulting CPSR-T.
        let thumb = snapshot.architecture.cpsr & T != 0;
        let width = if thumb { 2 } else { 4 };
        let mut cursor = pc & !(width - 1);
        let mut listing = Vec::new();
        for _ in 0..rows.min(4096) {
            let bytes = self.instruction(&snapshot, cursor)?;
            let mut text = decode(thumb, cursor, &bytes).ok_or(DebugError::Unavailable)?;
            let flags = self
                .debugger
                .as_ref()
                .map_or(CdlFlags::NONE, |mux| mux.cdl.flags(cursor));
            if flags.contains(CdlFlags::MODIFIED_CODE) {
                text.push_str(" · modified code");
            } else if !flags.contains(CdlFlags::CODE)
                && flags.intersects(CdlFlags::DATA_READ.union(CdlFlags::DATA_WRITE))
            {
                text.push_str(" · observed data");
            }
            listing.push(ListingLine {
                pc: cursor,
                bytes,
                text,
                label: None,
                target: None,
            });
            let Some(next) = cursor.checked_add(width) else {
                break;
            };
            cursor = next;
        }
        Ok(listing)
    }

    fn disassemble(&self, master: SourceId, pc: u32, bytes: &[u8]) -> Option<String> {
        (master == GBA_ARM && self.debugger_permitted())
            .then(|| decode(self.thumb_at(), pc, bytes))
            .flatten()
    }

    fn registers(&self, master: SourceId) -> Result<Vec<Register>, DebugError> {
        self.permit_debug()?;
        if master != GBA_ARM {
            return Err(DebugError::InvalidTarget);
        }
        Ok(registers(&self.debug_cpu()))
    }

    fn call_history(&self, master: SourceId) -> Option<CallHistory> {
        (master == GBA_ARM && self.debugger_permitted()).then(|| {
            self.debugger
                .as_ref()
                .map_or_else(CallHistory::default, |mux| mux.flow.history())
        })
    }

    fn armed(&self) -> bool {
        self.debugger.as_ref().is_some_and(|mux| {
            mux.step.is_some()
                || !mux.rules.is_empty()
                || !mux.host_rules.is_empty()
                || mux.irq
                || mux.exception
        })
    }

    fn rules(&self) -> Vec<(RuleId, Rule)> {
        self.debugger.as_ref().map_or_else(Vec::new, |mux| {
            mux.host_rules
                .iter()
                .map(|rule| (rule.id, rule.rule.clone()))
                .collect()
        })
    }

    fn set_rule(&mut self, rule: Rule) -> Result<RuleId, DebugError> {
        self.permit_debug()?;
        let selector = selector(&rule)?;
        let mux = self.debugger().map_err(|_| DebugError::Refused)?;
        let id = mux.id()?;
        mux.host_rules.push(HostRule { id, rule, selector });
        mux.revision = mux.revision.wrapping_add(1);
        Ok(id)
    }

    fn replace_rule(&mut self, id: RuleId, rule: Rule) -> Result<RuleId, DebugError> {
        self.permit_debug()?;
        let selector = selector(&rule)?;
        let mux = self.debugger.as_mut().ok_or(DebugError::UnknownRule)?;
        let index = mux
            .host_rules
            .iter()
            .position(|old| old.id == id)
            .ok_or(DebugError::UnknownRule)?;
        mux.host_rules[index] = HostRule { id, rule, selector };
        mux.revision = mux.revision.wrapping_add(1);
        Ok(id)
    }

    fn clear_rule(&mut self, id: RuleId) -> Result<(), DebugError> {
        self.permit_debug()?;
        let mux = self.debugger.as_mut().ok_or(DebugError::UnknownRule)?;
        if mux.step.is_some_and(|step| step.id == id) {
            mux.step = None;
            return Ok(());
        }
        let index = mux
            .host_rules
            .iter()
            .position(|rule| rule.id == id)
            .ok_or(DebugError::UnknownRule)?;
        mux.host_rules.remove(index);
        mux.revision = mux.revision.wrapping_add(1);
        Ok(())
    }

    fn step(&mut self, unit: StepUnit) -> Result<RuleId, DebugError> {
        self.permit_debug()?;
        let goal = self.step_goal(unit)?;
        let mux = self.debugger().map_err(|_| DebugError::Refused)?;
        let id = mux.id()?;
        mux.step = Some(Step {
            id,
            unit,
            goal,
            fields: 0,
        });
        Ok(id)
    }

    fn pause(&mut self) -> Result<Time, DebugError> {
        let mux = self.debugger().map_err(|_| DebugError::Refused)?;
        mux.step = None;
        let cut = self.cut();
        self.system
            .debug_pause(cut)
            .map_err(|_| DebugError::Unavailable)?;
        Ok(cut.into())
    }

    fn peek(&self, space: AddressSpace, start: u64, out: &mut [u8]) -> Result<(), DebugError> {
        self.permit_debug()?;
        if space != GBA_ARM_BUS
            || start
                .checked_add(out.len() as u64)
                .is_none_or(|end| end > cdl::ADDRESS_LEN)
        {
            return Err(DebugError::InvalidTarget);
        }
        let cut = self.cut();
        for (i, byte) in out.iter_mut().enumerate() {
            let value = self
                .debug_peek(cut, address(start + i as u64)?, Size::Byte)
                .map_err(|_| DebugError::Unavailable)?;
            *byte = value.to_le_bytes()[0];
        }
        Ok(())
    }

    fn last_writer(&self, _space: AddressSpace, _offset: u64) -> Result<LastWriter, DebugError> {
        Err(DebugError::Unsupported)
    }

    fn write(
        &mut self,
        space: AddressSpace,
        addr: u64,
        lanes: u8,
        value: u64,
        at: Time,
    ) -> Result<(), DebugError> {
        self.permit_debug()?;
        if space != GBA_ARM_BUS || at != self.cut().into() {
            return Err(DebugError::InvalidTarget);
        }
        let size = match lanes {
            1 => Size::Byte,
            3 if addr & 1 == 0 => Size::Word,
            15 if addr.trailing_zeros() >= 2 => Size::Long,
            _ => return Err(DebugError::InvalidTarget),
        };
        self.debug_write(
            self.cut(),
            GbaDebugWrite {
                address: address(addr)?,
                size,
                value: address(value)?,
            },
        )
        .map_err(|_| DebugError::Refused)
    }

    fn poke_registers(&mut self, pokes: &[RegisterPoke]) -> Result<(), DebugError> {
        self.permit_debug()?;
        let mut values = [None; 17];
        for poke in pokes {
            if poke.master != GBA_ARM {
                return Err(DebugError::InvalidTarget);
            }
            let index = if poke.name == "cpsr" {
                16
            } else {
                REGISTERS
                    .iter()
                    .position(|name| *name == poke.name)
                    .ok_or(DebugError::InvalidTarget)?
            };
            values[index] = Some(address(poke.value)?);
        }
        if pokes.is_empty() {
            return Ok(());
        }
        if let Some(pc) = values[15].filter(|pc| pc & 1 != 0) {
            let cpsr = values[16].unwrap_or(self.debug_cpu().architecture.cpsr | T);
            if cpsr & T == 0 {
                return Err(DebugError::InvalidTarget);
            }
            values[15] = Some(pc & !1);
            values[16] = Some(cpsr);
        }
        let cut = self.cut();
        self.system
            .debug_poke_arm(cut, &values)
            .map_err(|_| DebugError::Refused)?;
        self.gate.record_outside_write();
        if let Some(mux) = &mut self.debugger {
            mux.clear_history();
        }
        Ok(())
    }

    fn write_bytes(
        &mut self,
        space: AddressSpace,
        addr: u64,
        bytes: &[u8],
        at: Time,
    ) -> Result<(), DebugError> {
        self.permit_debug()?;
        let mut value = [0; 4];
        let lanes = match bytes.len() {
            1 => 1,
            2 => 3,
            4 => 15,
            _ => return Err(DebugError::Unsupported),
        };
        value[..bytes.len()].copy_from_slice(bytes);
        self.write(space, addr, lanes, u64::from(u32::from_le_bytes(value)), at)
    }

    fn cdl_config(&self) -> Option<CdlConfig> {
        self.debugger.as_ref().and_then(|mux| mux.cdl.config)
    }

    fn set_cdl_logging(&mut self, config: Option<CdlConfig>) -> Result<(), DebugError> {
        let mux = self.debugger().map_err(|_| DebugError::Refused)?;
        mux.cdl.clear();
        mux.cdl.config = config;
        Ok(())
    }

    fn cdl_read(
        &self,
        space: AddressSpace,
        offset: u64,
        len: usize,
    ) -> Result<Vec<CdlFlags>, DebugError> {
        self.permit_debug()?;
        if space != GBA_ARM_BUS {
            return Err(DebugError::InvalidTarget);
        }
        self.debugger
            .as_ref()
            .ok_or(DebugError::Unavailable)?
            .cdl
            .read(offset, len)
    }

    fn cdl_summary(&self) -> Result<CdlSummary, DebugError> {
        self.permit_debug()?;
        Ok(self
            .debugger
            .as_ref()
            .map_or_else(CdlSummary::default, |mux| mux.cdl.summary()))
    }

    fn clear_cdl(&mut self) -> Result<(), DebugError> {
        self.permit_debug()?;
        let mux = self
            .debugger
            .as_mut()
            .filter(|mux| mux.cdl.config.is_some())
            .ok_or(DebugError::Unavailable)?;
        mux.cdl.clear();
        Ok(())
    }

    fn gba_panels_supported(&self) -> bool {
        self.debugger_permitted()
    }

    fn gba_graphics_view(
        &self,
        request: top_host_api::GbaGraphicsRequest,
    ) -> Result<top_host_api::GbaGraphicsView, DebugError> {
        self.permit_debug()?;
        Ok(self.graphics_panel(request))
    }

    fn gba_io_panel(&self) -> Result<top_host_api::GbaIoPanel, DebugError> {
        self.permit_debug()?;
        Ok(self.io_panel())
    }

    fn gba_audio_view(&self) -> Result<top_host_api::GbaAudioView, DebugError> {
        self.permit_debug()?;
        Ok(self.audio_panel())
    }

    fn gba_events_enabled(&self) -> bool {
        self.debugger_permitted() && self.debugger.as_ref().is_some_and(|mux| mux.raster.enabled)
    }

    fn gba_events_view(&self) -> Result<top_host_api::GbaEventsView, DebugError> {
        self.permit_debug()?;
        self.debugger
            .as_ref()
            .filter(|mux| mux.raster.enabled)
            .map(|mux| mux.raster.view())
            .ok_or(DebugError::Unavailable)
    }

    fn set_gba_events(&mut self, enabled: bool) -> Result<(), DebugError> {
        self.permit_debug()?;
        let mux = self.debugger().map_err(|_| DebugError::Refused)?;
        if mux.raster.enabled != enabled {
            mux.raster.clear();
            mux.raster.enabled = enabled;
        }
        Ok(())
    }

    fn clear_gba_events(&mut self) -> Result<(), DebugError> {
        self.permit_debug()?;
        self.debugger()
            .map_err(|_| DebugError::Refused)?
            .raster
            .clear();
        Ok(())
    }

    fn gba_edit_palette(&mut self, index: u16, value: u16) -> Result<(), DebugError> {
        if index >= 512 {
            return Err(DebugError::InvalidTarget);
        }
        self.write(
            GBA_ARM_BUS,
            0x0500_0000 + 2 * u64::from(index),
            3,
            u64::from(value),
            self.cut().into(),
        )
    }

    fn gba_edit_video(
        &mut self,
        region: top_host_api::GbaVideoRegion,
        offset: u32,
        value: u16,
    ) -> Result<(), DebugError> {
        let base = match region {
            top_host_api::GbaVideoRegion::Vram => 0x0600_0000,
            top_host_api::GbaVideoRegion::Oam => 0x0700_0000,
        };
        if !region.contains_halfword(offset) {
            return Err(DebugError::InvalidTarget);
        }
        self.write(
            GBA_ARM_BUS,
            base + u64::from(offset),
            3,
            u64::from(value),
            self.cut().into(),
        )
    }

    fn set_gba_audio_mix(&mut self, muted: u8, solo: u8) -> Result<(), DebugError> {
        self.permit_debug()?;
        self.debugger()
            .map_err(|_| DebugError::Refused)?
            .monitor
            .configure(muted, solo);
        Ok(())
    }

    fn gba_swi_tracking(&self) -> Option<bool> {
        self.debugger_permitted().then(|| {
            self.debugger
                .as_ref()
                .is_some_and(|mux| mux.flow.swi_enabled)
        })
    }

    fn set_gba_swi_tracking(&mut self, enabled: bool) -> Result<(), DebugError> {
        let mux = self.debugger().map_err(|_| DebugError::Refused)?;
        if mux.flow.swi_enabled != enabled {
            mux.flow.clear_swi();
            mux.flow.swi_enabled = enabled;
        }
        Ok(())
    }

    fn clear_gba_swi_log(&mut self) -> Result<(), DebugError> {
        self.permit_debug()?;
        let mux = self
            .debugger
            .as_mut()
            .filter(|mux| mux.flow.swi_enabled)
            .ok_or(DebugError::Unavailable)?;
        mux.flow.clear_swi();
        Ok(())
    }

    fn gba_swi_log(&self) -> Result<GbaSwiLog, DebugError> {
        self.permit_debug()?;
        let mux = self
            .debugger
            .as_ref()
            .filter(|mux| mux.flow.swi_enabled)
            .ok_or(DebugError::Unavailable)?;
        Ok(mux.flow.swi_log())
    }

    fn gba_exception_stops(&self) -> Option<(bool, bool)> {
        self.debugger_permitted().then(|| {
            self.debugger
                .as_ref()
                .map_or((false, false), |mux| (mux.irq, mux.exception))
        })
    }

    fn set_gba_exception_stops(&mut self, irq: bool, exception: bool) -> Result<(), DebugError> {
        let mux = self.debugger().map_err(|_| DebugError::Refused)?;
        if (mux.irq, mux.exception) != (irq, exception) {
            mux.irq = irq;
            mux.exception = exception;
            mux.revision = mux.revision.wrapping_add(1);
        }
        Ok(())
    }
}
