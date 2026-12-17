// SPDX-License-Identifier: MPL-2.0
//! Host debugger facet for headless Pocket execution.

use alloc::{string::String, vec::Vec};
use core::convert::Infallible;
use top_core::{
    Apply, Event, Flow, Observer, Play, ProbeEvent, Rewind, RunOutcome, Slot, System, Time,
    ngp::{InstructionByte, Machine, Ngp, TraceObserver, disassemble},
};
use top_host_api::{
    AddressSpace, DebugCpu, DebugError, LastWriter, ListingLine, Location, MAX_TRACE_BYTES, Probe,
    Register, Rule, RuleId, SourceId, StepUnit, TraceConfig, TraceCpuMask, TraceEntry,
    TraceLogView, TraceRegisters,
};

use super::trace::TraceBuffer;

pub const TLCS900H: SourceId = SourceId(1);
pub const TLCS900H_SPACE: AddressSpace = AddressSpace(0);
const CPU_NAME: &str = "TLCS-900/H";
const ADDRESS_MASK: u32 = 0xff_ffff;

/// Read views and opt-in main-CPU tracing for a system driven to explicit cuts.
pub struct NgpDebugSession {
    system: System<Ngp>,
    recovery: Slot<Machine>,
    trace: Option<TraceBuffer>,
    epoch: u64,
    next_seq: u64,
}

impl NgpDebugSession {
    #[must_use]
    pub fn new(system: System<Ngp>) -> Self {
        let recovery = system.slot();
        Self {
            system,
            recovery,
            trace: None,
            epoch: 0,
            next_seq: 0,
        }
    }

    #[must_use]
    pub const fn cut(&self) -> Time {
        self.system.cut()
    }

    /// Drive the system to an exclusive target and publish only retained trace bytes.
    pub fn run_until(&mut self, target: Time) -> RunOutcome<Infallible> {
        let Some(log) = self.trace.as_mut() else {
            return self.system.run_until(&mut Play, target, &mut self.recovery);
        };
        let mut observer = TracePass {
            entries: TraceBuffer::new(log.config(), 0, log.next_seq()),
            carry: log.entries.back().copied(),
        };
        let outcome = self
            .system
            .run_ngp_traced(&mut observer, target, &mut self.recovery);
        if matches!(
            outcome,
            RunOutcome::Reached(_) | RunOutcome::UnknownHardware { .. }
        ) {
            if let (Some(last), Some(carry)) = (log.entries.back_mut(), observer.carry) {
                *last = carry;
            }
            log.append(observer.entries);
        }
        outcome
    }

    fn decode(&self, pc: u32) -> (Vec<u8>, String, bool) {
        let bytes: [u8; MAX_TRACE_BYTES] = core::array::from_fn(|offset| {
            self.system
                .ngp_peek(pc + u32::try_from(offset).expect("bounded instruction length"))
        });
        let mut text = String::new();
        let len = disassemble(pc, &bytes, &mut text).expect("formatting into String");
        (bytes[..len.max(1)].to_vec(), text, len != 0)
    }
}

impl Probe for NgpDebugSession {
    fn cpus(&self) -> &[DebugCpu] {
        &[DebugCpu {
            source: TLCS900H,
            name: CPU_NAME,
            address_digits: 6,
            space: TLCS900H_SPACE,
            ram_start: 0x4000,
        }]
    }

    fn sources(&self) -> &[(SourceId, &'static str)] {
        &[(TLCS900H, CPU_NAME)]
    }

    fn address_spaces(&self) -> &[(AddressSpace, &'static str)] {
        &[(TLCS900H_SPACE, CPU_NAME)]
    }

    fn peek(&self, space: AddressSpace, address: u64, out: &mut [u8]) -> Result<(), DebugError> {
        if space != TLCS900H_SPACE
            || address.saturating_add(out.len() as u64) > u64::from(ADDRESS_MASK) + 1
        {
            return Err(DebugError::InvalidTarget);
        }
        let base = u32::try_from(address).expect("bounded logical address");
        for (addr, byte) in (base..).zip(out) {
            *byte = self.system.ngp_peek(addr);
        }
        Ok(())
    }

    fn registers(&self, master: SourceId) -> Result<Vec<Register>, DebugError> {
        const BANKS: [[&str; 4]; 4] = [
            ["XWA.0", "XBC.0", "XDE.0", "XHL.0"],
            ["XWA.1", "XBC.1", "XDE.1", "XHL.1"],
            ["XWA.2", "XBC.2", "XDE.2", "XHL.2"],
            ["XWA.3", "XBC.3", "XDE.3", "XHL.3"],
        ];
        if master != TLCS900H {
            return Err(DebugError::InvalidTarget);
        }
        let regs = self.system.ngp_registers();
        let reg = |name, value, bits| Register { name, value, bits };
        let mut out = alloc::vec![
            reg("PC", u64::from(regs.pc & ADDRESS_MASK), 24),
            reg("SR", regs.sr.into(), 16),
            reg("F'", regs.f_alt.into(), 8),
            reg("RFP", regs.bank().into(), 2),
        ];
        out.extend(
            BANKS
                .into_iter()
                .flatten()
                .chain(["XIX", "XIY", "XIZ", "XSP"])
                .zip(regs.banks.into_iter().flatten().chain(regs.index))
                .map(|(name, value)| reg(name, value.into(), 32)),
        );
        Ok(out)
    }

    fn location(&self, master: SourceId) -> Result<Location, DebugError> {
        if master != TLCS900H {
            return Err(DebugError::InvalidTarget);
        }
        let pc = self.system.ngp_instruction_address();
        let (bytes, _, complete) = self.decode(pc);
        Ok(Location {
            pc,
            bytes,
            label: None,
            complete,
        })
    }

    fn listing(
        &self,
        master: SourceId,
        pc: u32,
        rows: usize,
    ) -> Result<Vec<ListingLine>, DebugError> {
        if master != TLCS900H {
            return Err(DebugError::InvalidTarget);
        }
        let mut pc = pc & ADDRESS_MASK;
        Ok((0..rows)
            .map(|_| {
                let (bytes, text, _) = self.decode(pc);
                let row = ListingLine {
                    pc,
                    bytes,
                    label: None,
                    text,
                    target: None,
                };
                let len = u32::try_from(row.bytes.len()).expect("bounded instruction length");
                pc = (pc + len) & ADDRESS_MASK;
                row
            })
            .collect())
    }

    fn trace_cpus(&self) -> TraceCpuMask {
        TraceCpuMask::TLCS900H
    }

    fn trace_config(&self) -> Option<TraceConfig> {
        self.trace.as_ref().map(TraceBuffer::config)
    }

    fn set_trace_logging(&mut self, config: Option<TraceConfig>) -> Result<(), DebugError> {
        match config {
            Some(config) if !config.is_valid_for(self.trace_cpus()) => {
                Err(DebugError::InvalidTarget)
            }
            Some(config) => {
                if let Some(log) = &mut self.trace {
                    let epoch = self.epoch.wrapping_add(1);
                    if log.reconfigure(config, epoch) {
                        self.epoch = epoch;
                    }
                } else {
                    self.trace = Some(TraceBuffer::new(config, self.epoch, self.next_seq));
                }
                Ok(())
            }
            None => {
                if let Some(log) = self.trace.take() {
                    self.next_seq = log.next_seq();
                    self.epoch = self.epoch.wrapping_add(1);
                }
                Ok(())
            }
        }
    }

    fn trace_log(&self) -> Result<TraceLogView, DebugError> {
        Ok(self.trace.as_ref().map_or_else(
            || TraceLogView {
                epoch: self.epoch,
                ..TraceLogView::default()
            },
            TraceBuffer::view,
        ))
    }

    fn clear_trace_log(&mut self) -> Result<(), DebugError> {
        let log = self.trace.as_mut().ok_or(DebugError::Unavailable)?;
        self.epoch = self.epoch.wrapping_add(1);
        log.clear(self.epoch);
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

    fn pause(&mut self) -> Result<Time, DebugError> {
        Ok(self.cut())
    }

    fn last_writer(&self, _: AddressSpace, _: u64) -> Result<LastWriter, DebugError> {
        Err(DebugError::Unsupported)
    }

    fn write(&mut self, _: AddressSpace, _: u64, _: u8, _: u64, _: Time) -> Result<(), DebugError> {
        Err(DebugError::Unsupported)
    }
}

struct TracePass {
    entries: TraceBuffer,
    carry: Option<TraceEntry>,
}

impl Observer for TracePass {
    type Reason = Infallible;
    const ENABLED: bool = true;
    const BUS_STREAMS: bool = false;

    fn event(&mut self, _: u8, _: &Event) {}
    fn apply(&mut self, _: u16, _: &Apply) {}
    fn probe(&mut self, _: &ProbeEvent, _: bool) -> Flow<Self::Reason> {
        Flow::Continue
    }
}

impl Rewind for TracePass {
    type Mark = (u64, Option<TraceEntry>);

    fn mark(&mut self) -> Self::Mark {
        // The ordinary retained-cut runner marks only at command entry.
        (self.entries.next_seq(), self.carry)
    }

    fn rewind(&mut self, &(seq, carry): &Self::Mark) {
        self.entries = TraceBuffer::new(self.entries.config(), 0, seq);
        self.carry = carry;
    }
}

impl TraceObserver for TracePass {
    fn instruction_byte(&mut self, event: InstructionByte<'_>) {
        if event.offset == 0 {
            let regs = event.registers;
            let registers =
                self.entries
                    .config()
                    .capture_registers
                    .then_some(TraceRegisters::Tlcs900h {
                        banks: regs.banks,
                        index: regs.index,
                        sr: regs.sr,
                        f_alt: regs.f_alt,
                    });
            let mut bytes = [0; MAX_TRACE_BYTES];
            bytes[0] = event.byte;
            self.entries.record(TraceEntry {
                seq: 0,
                cut: event.at,
                source: TLCS900H,
                pc: event.pc,
                bytes,
                len: 1,
                registers,
            });
        } else if let Some(entry) = self.entries.entries.back_mut().or(self.carry.as_mut())
            && entry.pc == event.pc
            && entry.len == event.offset
            && let Some(byte) = entry.bytes.get_mut(usize::from(event.offset))
        {
            *byte = event.byte;
            entry.len += 1;
        }
    }
}
