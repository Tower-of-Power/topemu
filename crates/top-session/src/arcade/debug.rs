// SPDX-License-Identifier: MPL-2.0
//! Read-only inspection of the synthetic board's master and battery.
use super::ArcadeSession;
use alloc::{vec, vec::Vec};
use top_host_api::{
    AddressSpace, DebugError, LastWriter, Probe, Register, Rule, RuleId, SourceId, StepUnit, Time,
};

impl Probe for ArcadeSession {
    fn set_rule(&mut self, _: Rule) -> Result<RuleId, DebugError> {
        Err(DebugError::Unsupported)
    }
    fn clear_rule(&mut self, _: RuleId) -> Result<(), DebugError> {
        Err(DebugError::UnknownRule)
    }
    fn step(&mut self, _: StepUnit) -> Result<RuleId, DebugError> {
        Err(DebugError::Unsupported)
    }
    fn pause(&mut self) -> Result<Time, DebugError> {
        Ok(self.cut())
    }
    fn peek(&self, space: AddressSpace, address: u64, out: &mut [u8]) -> Result<(), DebugError> {
        if space != AddressSpace(0) {
            return Err(DebugError::InvalidTarget);
        }
        let start = usize::try_from(address).map_err(|_| DebugError::InvalidTarget)?;
        let bytes = self
            .system
            .machine()
            .nvram()
            .get(start..)
            .and_then(|tail| tail.get(..out.len()))
            .ok_or(DebugError::InvalidTarget)?;
        out.copy_from_slice(bytes);
        Ok(())
    }
    fn registers(&self, source: SourceId) -> Result<Vec<Register>, DebugError> {
        if source != SourceId(0) {
            return Err(DebugError::InvalidTarget);
        }
        Ok(vec![
            Register {
                name: "tick",
                value: self.cut().edge,
                bits: 64,
            },
            Register {
                name: "switches",
                value: u64::from(self.system.machine().inputs().switches.bits),
                bits: 8,
            },
        ])
    }
    fn last_writer(&self, _: AddressSpace, _: u64) -> Result<LastWriter, DebugError> {
        Err(DebugError::Unsupported)
    }
    fn write(&mut self, _: AddressSpace, _: u64, _: u8, _: u64, _: Time) -> Result<(), DebugError> {
        Err(DebugError::Unsupported)
    }
}
