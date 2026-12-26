// SPDX-License-Identifier: MPL-2.0
//! Inspection at the current cut. A stopped VR4300 does not stop the field.

use alloc::vec::Vec;

use top_core::n64::{PifFailure, Request, Stopped, rcp_registers};
use top_host_api::{
    AddressSpace, DebugCpu, DebugError, LastWriter, Location, N64ProbeExt, N64Request, N64Stop,
    N64StopCause, Probe, Register, Rule, RuleId, SourceId, StepUnit, Time,
};

use super::N64Session;

const CPU: SourceId = SourceId(0);

impl N64ProbeExt for N64Session {
    fn n64_stop(&self) -> Option<N64Stop> {
        let machine = self.system.machine();
        let mut program_counter = machine.cpu().registers.pc;
        let cause = match machine.stop()? {
            Stopped::Request(stop) => {
                // A bus request records its own PC, even if the CPU moved on.
                program_counter = stop.program_counter;
                let kind = match stop.request()? {
                    Request::Read => N64Request::Read,
                    Request::WideRead => N64Request::WideRead,
                    Request::Write => N64Request::Write,
                    Request::LineRead => N64Request::LineRead,
                    Request::LineWrite => N64Request::LineWrite,
                };
                N64StopCause::Request {
                    kind,
                    address: stop.address,
                }
            }
            Stopped::Pif(PifFailure::NoChip) => N64StopCause::PifNoChip,
            Stopped::Pif(PifFailure::WrongBootCode) => N64StopCause::PifWrongBootCode,
            Stopped::Pif(PifFailure::BootTimeout) => N64StopCause::PifBootTimeout,
            Stopped::Instruction(word) => N64StopCause::Instruction(word),
        };
        Some(N64Stop {
            program_counter,
            cause,
        })
    }

    fn n64_rcp_registers(&self) -> Vec<Register> {
        self.rcp_words().collect()
    }
}

impl N64Session {
    fn rcp_words(&self) -> impl Iterator<Item = Register> {
        rcp_registers(&self.system)
            .into_iter()
            .map(|(name, value)| word(name, value))
    }

    fn debug_pc(&self, source: SourceId) -> Result<(u64, Option<N64Stop>), DebugError> {
        if source != CPU {
            return Err(DebugError::InvalidTarget);
        }
        let stop = self.n64_stop();
        let pc = self.system.machine().cpu().registers.pc;
        Ok((stop.map_or(pc, |s| s.program_counter), stop))
    }
}

fn word(name: &'static str, value: u32) -> Register {
    Register {
        name,
        value: u64::from(value),
        bits: 32,
    }
}

/// Show the cause in the shared register panel beside the full instruction PC.
/// The value is the unanswered address, unsupported word or PIF stop PC.
fn stop_register(stop: N64Stop) -> Register {
    let name = match stop.cause {
        N64StopCause::Request { kind, address } => {
            let name = match kind {
                N64Request::Read => "STOP_READ",
                N64Request::WideRead => "STOP_WIDE_READ",
                N64Request::Write => "STOP_WRITE",
                N64Request::LineRead => "STOP_LINE_READ",
                N64Request::LineWrite => "STOP_LINE_WRITE",
            };
            return word(name, address);
        }
        N64StopCause::Instruction(value) => return word("STOP_UNSUPPORTED", value),
        N64StopCause::PifNoChip => "STOP_PIF_NO_CHIP",
        N64StopCause::PifWrongBootCode => "STOP_PIF_WRONG_BOOT_CODE",
        N64StopCause::PifBootTimeout => "STOP_PIF_BOOT_TIMEOUT",
    };
    Register {
        name,
        value: stop.program_counter,
        bits: 64,
    }
}

impl Probe for N64Session {
    fn n64_ext(&self) -> Option<&dyn N64ProbeExt> {
        Some(self)
    }

    fn n64_ext_mut(&mut self) -> Option<&mut dyn N64ProbeExt> {
        Some(self)
    }

    fn cpus(&self) -> &[DebugCpu] {
        &[DebugCpu {
            source: CPU,
            name: "VR4300",
            address_digits: 8,
            space: AddressSpace(0),
            ram_start: 0x8000_0000,
        }]
    }

    fn sources(&self) -> &[(SourceId, &'static str)] {
        &[(CPU, "VR4300")]
    }

    fn location(&self, source: SourceId) -> Result<Location, DebugError> {
        let (address, stop) = self.debug_pc(source)?;
        // Location holds a 32-bit address. Accept zero or sign extension
        // only, keeping the full address in the register view in all modes.
        let pc = u32::try_from(address & u64::from(u32::MAX)).unwrap_or_default();
        if address != u64::from(pc) && address != (0xffff_ffff_8000_0000 | u64::from(pc)) {
            return Err(DebugError::Unavailable);
        }
        let bytes = match stop.map(|s| s.cause) {
            Some(N64StopCause::Instruction(value)) => value.to_be_bytes().to_vec(),
            _ => Vec::new(),
        };
        Ok(Location {
            pc,
            complete: !bytes.is_empty(),
            bytes,
            label: None,
        })
    }

    fn registers(&self, source: SourceId) -> Result<Vec<Register>, DebugError> {
        let (pc, stop) = self.debug_pc(source)?;
        let mut registers = Vec::new();
        registers.push(Register {
            name: "PC",
            value: pc,
            bits: 64,
        });
        registers.extend(stop.map(stop_register));
        registers.extend(self.rcp_words());
        Ok(registers)
    }

    fn pause(&mut self) -> Result<Time, DebugError> {
        Ok(self.cut())
    }

    fn set_rule(&mut self, _: Rule) -> Result<RuleId, DebugError> {
        Err(DebugError::Unsupported)
    }

    fn clear_rule(&mut self, _: RuleId) -> Result<(), DebugError> {
        Err(DebugError::UnknownRule)
    }

    fn step(&mut self, _: StepUnit) -> Result<RuleId, DebugError> {
        Err(DebugError::Unsupported)
    }

    fn peek(&self, _: AddressSpace, _: u64, _: &mut [u8]) -> Result<(), DebugError> {
        Err(DebugError::Unsupported)
    }

    fn last_writer(&self, _: AddressSpace, _: u64) -> Result<LastWriter, DebugError> {
        Err(DebugError::Unsupported)
    }

    fn write(&mut self, _: AddressSpace, _: u64, _: u8, _: u64, _: Time) -> Result<(), DebugError> {
        Err(DebugError::Unsupported)
    }
}
