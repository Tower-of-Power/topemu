// SPDX-License-Identifier: MPL-2.0
use alloc::vec::Vec;
use top_host_api::{
    AddressSpace, DebugError, LastWriter, Probe, Register, Rule, RuleId, SourceId, StepUnit, Time,
};

use super::JagSession;

const DRAM: AddressSpace = AddressSpace(u32::from_be_bytes(*b"DRAM"));

impl Probe for JagSession {
    fn address_spaces(&self) -> &[(AddressSpace, &'static str)] {
        &[(DRAM, "DRAM")]
    }

    fn memory_len(&self, space: AddressSpace) -> Option<u64> {
        (space == DRAM).then(|| self.system.jag_dram().len() as u64)
    }

    fn editable_spaces(&self) -> Vec<AddressSpace> {
        Vec::new()
    }

    fn pause(&mut self) -> Result<Time, DebugError> {
        let _ = self.pause.take_debug_pause();
        let _ = self.pause.take_field_pause();
        Ok(self.cut())
    }

    fn peek(&self, space: AddressSpace, address: u64, out: &mut [u8]) -> Result<(), DebugError> {
        if space != DRAM {
            return Err(DebugError::Unsupported);
        }
        let start = usize::try_from(address).map_err(|_| DebugError::InvalidTarget)?;
        let bytes = self
            .system
            .jag_dram()
            .get(start..)
            .and_then(|bytes| bytes.get(..out.len()))
            .ok_or(DebugError::InvalidTarget)?;
        out.copy_from_slice(bytes);
        Ok(())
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

    fn registers(&self, _: SourceId) -> Result<Vec<Register>, DebugError> {
        Err(DebugError::Unsupported)
    }

    fn last_writer(&self, _: AddressSpace, _: u64) -> Result<LastWriter, DebugError> {
        Err(DebugError::Unsupported)
    }

    fn write(&mut self, _: AddressSpace, _: u64, _: u8, _: u64, _: Time) -> Result<(), DebugError> {
        Err(DebugError::Unsupported)
    }
}
