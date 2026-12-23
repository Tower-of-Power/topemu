// SPDX-License-Identifier: MPL-2.0
use alloc::{string::String, vec::Vec};
use top_core::{S32xCd, S32xCdProfile, Time};
use top_host_api::{
    AddressSpace, DebugCpu, DebugError, LastWriter, ListingLine, Location, MdProbeExt, Probe,
    Register, Rule, RuleId, SourceId, StepUnit, TraceConfig, TraceCpuMask, TraceLogView,
};
use top_probe::listing::{self, Cpu};

use crate::{
    NativeSession, SH_MASTER, SH_SLAVE, SUB_68K, WORD_RAM_SPACE,
    debug::{M68K, M68K_SPACE, Z80, Z80_SPACE, decode_location, m68k_registers, z80_registers},
    mars_debug::{self, MarsDebugger, sh_listing, sh_registers},
    mdcd::SUB_CPU,
};

const CPUS: [DebugCpu; 5] = [
    DebugCpu {
        source: M68K,
        name: "Main 68000",
        space: M68K_SPACE,
        address_digits: 6,
        ram_start: 0xff_0000,
    },
    DebugCpu {
        source: Z80,
        name: "Z80",
        space: Z80_SPACE,
        address_digits: 4,
        ram_start: 0,
    },
    mars_debug::CPUS[0],
    mars_debug::CPUS[1],
    SUB_CPU,
];

pub(super) fn source(master: u8) -> Option<SourceId> {
    S32xCd::debugger_source(master).map(|id| SourceId(u32::from(id)))
}

fn master(source: SourceId) -> Result<u8, DebugError> {
    match source {
        M68K => Ok(0),
        Z80 => Ok(1),
        SH_MASTER | SH_SLAVE => mars_debug::chip(source),
        SUB_68K => Ok(7),
        _ => Err(DebugError::Unsupported),
    }
}

impl NativeSession<S32xCd> {
    /// Attach only to an Exact machine. Attachment has no effect on a live cut.
    ///
    /// # Errors
    /// Refuses Play and integrity mode.
    pub fn attach_x32cd_debugger(&mut self) -> Result<&mut dyn Probe, DebugError> {
        self.admit_x32cd_debugger()?;
        Ok(self)
    }

    fn admit_x32cd_debugger(&self) -> Result<(), DebugError> {
        if self.system.x32cd_profile() != S32xCdProfile::Exact || self.integrity_mode() {
            return Err(DebugError::Refused);
        }
        Ok(())
    }

    fn location_at(&self, source: SourceId, pc: u32) -> Result<Location, DebugError> {
        let master = master(source)?;
        let peek = |address| self.system.debug_cpu_byte(master, address);
        if matches!(source, SH_MASTER | SH_SLAVE) {
            let bytes = (0..2)
                .map_while(|i| peek(pc.checked_add(i)?))
                .collect::<Vec<_>>();
            return Ok(Location {
                pc,
                complete: bytes.len() == 2,
                bytes,
                label: None,
            });
        }
        let cpu = if source == Z80 { Cpu::Z80 } else { Cpu::M68k };
        Ok(decode_location(cpu, pc, peek))
    }

    pub(super) fn fill_stop_locations(&self, reason: &mut top_host_api::StopReason) {
        use top_host_api::StopDetail;
        for stop in &mut reason.stops {
            stop.location = match stop.detail {
                StopDetail::Instruction { pc } | StopDetail::HandlerEntry { pc, .. } => {
                    self.location_at(stop.source, pc).ok()
                }
                StopDetail::Step(StepUnit::Instruction { master }) => self.location(master).ok(),
                _ => None,
            };
        }
    }
}

impl MdProbeExt for NativeSession<S32xCd> {
    fn md_raster_line(&self) -> Option<u16> {
        None
    }

    fn md_read_watch_note(&self, source: SourceId) -> Option<&'static str> {
        mars_debug::read_watch_note(source)
    }
}

impl Probe for NativeSession<S32xCd> {
    fn md_ext(&self) -> Option<&dyn MdProbeExt> {
        Some(self)
    }

    fn md_ext_mut(&mut self) -> Option<&mut dyn MdProbeExt> {
        Some(self)
    }

    /// Watchpoints and the trace cover the SH-2s only.
    fn ram_write_watch(&self, source: SourceId) -> Option<(core::ops::RangeInclusive<u64>, u8)> {
        mars_debug::watch_range(source)
    }

    fn trace_cpus(&self) -> TraceCpuMask {
        if self.admit_x32cd_debugger().is_ok() {
            mars_debug::TRACE_CPUS
        } else {
            TraceCpuMask::NONE
        }
    }

    fn trace_cpu_choices(&self) -> Vec<(TraceCpuMask, &'static str)> {
        if self.trace_cpus().is_empty() {
            Vec::new()
        } else {
            mars_debug::trace_cpu_choices()
        }
    }

    fn trace_config(&self) -> Option<TraceConfig> {
        self.staging.debugger.as_ref()?.trace_config()
    }

    fn set_trace_logging(&mut self, config: Option<TraceConfig>) -> Result<(), DebugError> {
        self.admit_x32cd_debugger()?;
        self.staging
            .debugger
            .as_mut()
            .unwrap()
            .set_trace_logging(config)
    }

    fn trace_log(&self) -> Result<TraceLogView, DebugError> {
        self.admit_x32cd_debugger()?;
        Ok(self.staging.debugger.as_ref().unwrap().trace_log())
    }

    fn clear_trace_log(&mut self) -> Result<(), DebugError> {
        self.admit_x32cd_debugger()?;
        self.staging.debugger.as_mut().unwrap().clear_trace()
    }

    fn disassemble(&self, source: SourceId, pc: u32, bytes: &[u8]) -> Option<String> {
        mars_debug::disassemble(source, pc, bytes)
    }

    fn register_flags(
        &self,
        master: SourceId,
        register: &str,
    ) -> &'static [top_host_api::RegisterFlag] {
        crate::debug::register_flags(master, register)
    }

    fn cpus(&self) -> &[DebugCpu] {
        &CPUS
    }

    fn address_spaces(&self) -> &[(AddressSpace, &'static str)] {
        &[(WORD_RAM_SPACE, "Word RAM (physical)")]
    }

    fn memory_len(&self, space: AddressSpace) -> Option<u64> {
        (space == WORD_RAM_SPACE).then_some(0x40000)
    }

    fn armed(&self) -> bool {
        self.staging
            .debugger
            .as_ref()
            .is_some_and(MarsDebugger::armed)
    }

    fn rules(&self) -> Vec<(RuleId, Rule)> {
        self.staging
            .debugger
            .as_ref()
            .map_or_else(Vec::new, MarsDebugger::rules)
    }

    fn set_rule(&mut self, rule: Rule) -> Result<RuleId, DebugError> {
        self.admit_x32cd_debugger()?;
        master(rule.source)?;
        self.staging.debugger.as_mut().unwrap().set_rule(rule)
    }

    fn replace_rule(&mut self, id: RuleId, rule: Rule) -> Result<RuleId, DebugError> {
        self.admit_x32cd_debugger()?;
        master(rule.source)?;
        self.staging
            .debugger
            .as_mut()
            .unwrap()
            .replace_rule(id, rule)
    }

    fn clear_rule(&mut self, id: RuleId) -> Result<(), DebugError> {
        self.admit_x32cd_debugger()?;
        self.staging.debugger.as_mut().unwrap().clear_rule(id)
    }

    fn step(&mut self, unit: StepUnit) -> Result<RuleId, DebugError> {
        self.admit_x32cd_debugger()?;
        match unit {
            StepUnit::Instruction { master: source } => {
                master(source)?;
            }
            StepUnit::Field => (),
            _ => return Err(DebugError::Unsupported),
        }
        Ok(self.staging.debugger.as_mut().unwrap().step(unit))
    }

    fn pause(&mut self) -> Result<Time, DebugError> {
        self.admit_x32cd_debugger()?;
        Ok(self.cut())
    }

    fn registers(&self, source: SourceId) -> Result<Vec<Register>, DebugError> {
        self.admit_x32cd_debugger()?;
        match source {
            M68K | SUB_68K => {
                let (regs, location, pc) = self.system.debug_68k(source == SUB_68K);
                Ok(m68k_registers(regs, location.map(|_| pc)))
            }
            Z80 => Ok(z80_registers(self.system.debug_z80().0)),
            SH_MASTER | SH_SLAVE => {
                let chip = usize::from(source == SH_SLAVE);
                Ok(sh_registers(
                    self.system.debug_sh_registers()[chip].regs,
                    None,
                ))
            }
            _ => Err(DebugError::Unsupported),
        }
    }

    fn peek(&self, space: AddressSpace, address: u64, out: &mut [u8]) -> Result<(), DebugError> {
        self.admit_x32cd_debugger()?;
        let source = if space == WORD_RAM_SPACE {
            None
        } else {
            Some(master(
                CPUS.iter()
                    .find(|cpu| cpu.space == space)
                    .ok_or(DebugError::Unsupported)?
                    .source,
            )?)
        };
        let address = u32::try_from(address).map_err(|_| DebugError::InvalidTarget)?;
        let bytes = (0..out.len())
            .map(|i| {
                let addr = address.checked_add(u32::try_from(i).ok()?)?;
                match source {
                    Some(master) => self.system.debug_cpu_byte(master, addr),
                    None => self.system.debug_word_byte(addr as usize),
                }
            })
            .collect::<Option<Vec<_>>>()
            .ok_or(DebugError::Unavailable)?;
        out.copy_from_slice(&bytes);
        Ok(())
    }

    fn location(&self, source: SourceId) -> Result<Location, DebugError> {
        self.admit_x32cd_debugger()?;
        let pc = match source {
            M68K | SUB_68K => self.system.debug_68k(source == SUB_68K).1,
            Z80 => self.system.debug_z80().1,
            SH_MASTER | SH_SLAVE => Some(
                self.system.debug_sh_registers()[usize::from(source == SH_SLAVE)]
                    .regs
                    .pc,
            ),
            _ => return Err(DebugError::Unsupported),
        };
        self.location_at(source, pc.ok_or(DebugError::Unavailable)?)
    }

    fn listing(
        &self,
        source: SourceId,
        mut pc: u32,
        rows: usize,
    ) -> Result<Vec<ListingLine>, DebugError> {
        self.admit_x32cd_debugger()?;
        let master = master(source)?;
        if matches!(source, SH_MASTER | SH_SLAVE) {
            return Ok(sh_listing(pc, rows, |at| {
                self.system.debug_cpu_byte(master, at)
            }));
        }
        let (cpu, mask) = if source == Z80 {
            (Cpu::Z80, 0xffff)
        } else {
            (Cpu::M68k, 0xff_ffff)
        };
        let mut lines = Vec::new();
        for _ in 0..rows {
            let location = self.location_at(source, pc)?;
            let Some(row) = listing::decode(cpu, location.pc, &location.bytes) else {
                break;
            };
            pc = (location.pc + u32::try_from(row.bytes.len()).unwrap()) & mask;
            let text = row.instruction;
            lines.push(ListingLine {
                pc: location.pc,
                bytes: location.bytes,
                text,
                label: None,
                target: None,
            });
        }
        Ok(lines)
    }

    fn last_writer(&self, space: AddressSpace, offset: u64) -> Result<LastWriter, DebugError> {
        self.admit_x32cd_debugger()?;
        if space != WORD_RAM_SPACE {
            return Err(DebugError::Unsupported);
        }
        if offset >= 0x40000 {
            return Err(DebugError::InvalidTarget);
        }
        let cut = self.cut();
        Ok(self
            .staging
            .debugger
            .as_ref()
            .unwrap()
            .exec
            .obs
            .writers
            .as_ref()
            .map_or(
                LastWriter::UnknownBeforeCoverage {
                    from: cut,
                    through: cut,
                },
                |writers| writers.last_writer(u32::try_from(offset).unwrap(), cut),
            ))
    }

    fn write(&mut self, _: AddressSpace, _: u64, _: u8, _: u64, _: Time) -> Result<(), DebugError> {
        self.admit_x32cd_debugger()?;
        Err(DebugError::Unsupported)
    }

    fn field(&self) -> Option<top_host_api::Field<'_>> {
        self.capture.field()
    }
}
