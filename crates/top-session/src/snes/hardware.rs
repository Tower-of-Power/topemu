// SPDX-License-Identifier: MPL-2.0
//! Desktop probe for the SNES register, PPU, and audio tools.

use alloc::{boxed::Box, vec::Vec};

use top_core::snes::{Memory, SnesDebugExt, SnesRunExt};
use top_host_api::{
    AddressSpace, DebugCpu, DebugError, LastWriter, Probe, Register, Rule, RuleId,
    SnesPpuLayerMask, SnesPpuView, SourceId, StepUnit, Time,
    snes::{ARAM, CPU, LOGICAL, SMP, SMP_LOGICAL, WRAM},
};

use crate::debug::{
    snes::{SA1_CPUS, cpu_registers, spc_registers},
    snes_events::SnesEventsLog,
    snes_hw::{self, AudioTools},
    snes_ppu,
};

use super::SnesSession;

#[derive(Default)]
pub(super) struct Tools {
    pub(super) audio: AudioTools,
    pub(super) events: Option<Box<SnesEventsLog>>,
    pub(super) ppu_layer_mask: SnesPpuLayerMask,
    pub(super) next_rule: u64,
    pub(super) field_step: Option<RuleId>,
}

impl Tools {
    pub(super) fn clear_timeline(&mut self) {
        self.audio.clear_capture();
        self.field_step = None;
        if let Some(events) = &mut self.events {
            events.clear();
        }
    }
}

impl Probe for SnesSession {
    fn snes_hw_supported(&self) -> bool {
        true
    }

    fn snes_ppu_supported(&self) -> bool {
        true
    }

    fn snes_ppu_view(&self) -> Result<SnesPpuView, DebugError> {
        Ok(snes_ppu::snapshot(
            &self.system,
            self.hardware.ppu_layer_mask,
        ))
    }

    fn snes_ppu_layer_mask(&self) -> Option<SnesPpuLayerMask> {
        Some(self.hardware.ppu_layer_mask)
    }

    fn set_snes_ppu_layer_mask(&mut self, mask: SnesPpuLayerMask) -> Result<(), DebugError> {
        self.hardware.ppu_layer_mask = mask.normalized();
        Ok(())
    }

    fn snes_register_view(&self) -> Result<top_host_api::SnesRegisterView, DebugError> {
        Ok(snes_hw::registers(
            &self.system,
            self.hardware.events.as_deref(),
        ))
    }

    fn snes_audio_view(&self) -> Result<top_host_api::SnesAudioView, DebugError> {
        Ok(snes_hw::audio(
            &self.system,
            self.hardware.events.as_deref(),
            &self.hardware.audio,
        ))
    }

    fn set_snes_voice_mix(&mut self, mix: top_host_api::SnesVoiceMix) -> Result<(), DebugError> {
        self.hardware.audio.mix = mix;
        Ok(())
    }

    fn snes_brr_sample(&self, source: u8) -> Result<top_host_api::SnesBrrSample, DebugError> {
        Ok(snes_hw::brr(&self.system, source))
    }

    fn snes_capture_spc(&self, tags: &top_host_api::SnesSpcTags) -> Result<Vec<u8>, DebugError> {
        snes_hw::spc(&self.system, tags)
    }

    fn set_snes_spc_capture(
        &mut self,
        tags: Option<top_host_api::SnesSpcTags>,
    ) -> Result<(), DebugError> {
        self.hardware.audio.set_capture(&self.system, tags);
        Ok(())
    }

    fn snes_spc_download(&self) -> Result<Vec<u8>, DebugError> {
        self.hardware.audio.download()
    }

    fn snes_events_tracking(&self) -> Option<bool> {
        Some(self.hardware.events.is_some())
    }

    fn set_snes_events(&mut self, enabled: bool) -> Result<(), DebugError> {
        if enabled {
            self.hardware.events.get_or_insert_with(Box::default);
        } else {
            self.hardware.events = None;
        }
        Ok(())
    }

    fn snes_events_view(&self) -> Result<top_host_api::SnesEventsView, DebugError> {
        self.hardware
            .events
            .as_ref()
            .map(|events| events.view(self.cut(), self.system.snes_at_field_boundary()))
            .ok_or(DebugError::Unavailable)
    }

    fn clear_snes_events(&mut self) -> Result<(), DebugError> {
        self.hardware
            .events
            .as_mut()
            .ok_or(DebugError::Unavailable)?
            .clear();
        Ok(())
    }

    fn cpus(&self) -> &[DebugCpu] {
        &SA1_CPUS[..2]
    }

    fn address_spaces(&self) -> &[(AddressSpace, &'static str)] {
        &[
            (LOGICAL, "S-CPU"),
            (SMP_LOGICAL, "SPC700"),
            (WRAM, "WRAM"),
            (ARAM, "ARAM"),
        ]
    }

    fn memory_len(&self, space: AddressSpace) -> Option<u64> {
        match space {
            LOGICAL => Some(0x100_0000),
            SMP_LOGICAL | ARAM => Some(0x1_0000),
            WRAM => Some(0x2_0000),
            _ => None,
        }
    }

    fn registers(&self, master: SourceId) -> Result<Vec<Register>, DebugError> {
        match master {
            CPU => Ok(cpu_registers(
                self.system.snes_registers(),
                Some(self.system.snes_beam()),
            )),
            SMP => Ok(spc_registers(&self.system)),
            _ => Err(DebugError::InvalidTarget),
        }
    }

    fn peek(&self, space: AddressSpace, address: u64, out: &mut [u8]) -> Result<(), DebugError> {
        let len = u64::try_from(out.len()).map_err(|_| DebugError::InvalidTarget)?;
        let end = address
            .checked_add(len)
            .filter(|end| self.memory_len(space).is_some_and(|size| *end <= size))
            .ok_or(DebugError::InvalidTarget)?;
        match space {
            ARAM | WRAM => {
                let region = if space == ARAM {
                    Memory::Aram
                } else {
                    Memory::Wram
                };
                let (start, end) = (
                    usize::try_from(address).map_err(|_| DebugError::InvalidTarget)?,
                    usize::try_from(end).map_err(|_| DebugError::InvalidTarget)?,
                );
                let bytes = self
                    .system
                    .snes_memory(region)
                    .get(start..end)
                    .ok_or(DebugError::InvalidTarget)?;
                out.copy_from_slice(bytes);
            }
            SMP_LOGICAL => {
                for (offset, byte) in (address..end).zip(out) {
                    let offset = u16::try_from(offset).map_err(|_| DebugError::InvalidTarget)?;
                    *byte = self.system.snes_spc_peek(offset);
                }
            }
            LOGICAL => {
                let bytes: Option<Vec<_>> = (address..end)
                    .map(|offset| self.system.snes_peek(u32::try_from(offset).ok()?))
                    .collect();
                out.copy_from_slice(&bytes.ok_or(DebugError::Unavailable)?);
            }
            _ => return Err(DebugError::Unsupported),
        }
        Ok(())
    }

    fn write(
        &mut self,
        _space: AddressSpace,
        _address: u64,
        _lanes: u8,
        _value: u64,
        _at: Time,
    ) -> Result<(), DebugError> {
        Err(DebugError::Unsupported)
    }

    fn pause(&mut self) -> Result<Time, DebugError> {
        Ok(self.cut())
    }

    fn set_rule(&mut self, _rule: Rule) -> Result<RuleId, DebugError> {
        Err(DebugError::Unsupported)
    }

    fn clear_rule(&mut self, id: RuleId) -> Result<(), DebugError> {
        if self.hardware.field_step == Some(id) {
            self.hardware.field_step = None;
            Ok(())
        } else {
            Err(DebugError::UnknownRule)
        }
    }

    fn step(&mut self, unit: StepUnit) -> Result<RuleId, DebugError> {
        if self.claim.is_some() {
            return Err(DebugError::Refused);
        }
        if unit != StepUnit::Field {
            return Err(DebugError::Unsupported);
        }
        self.hardware.next_rule = self.hardware.next_rule.wrapping_add(1);
        let id = self.hardware.next_rule;
        self.hardware.field_step = Some(id);
        Ok(id)
    }

    fn last_writer(&self, _space: AddressSpace, _offset: u64) -> Result<LastWriter, DebugError> {
        Err(DebugError::Unsupported)
    }
}
