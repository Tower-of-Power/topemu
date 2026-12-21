// SPDX-License-Identifier: MPL-2.0
//! SNES listing and logical watch matching at the debugger boundary.

use alloc::{string::ToString, vec::Vec};
use core::ops::RangeInclusive;
use top_core::{
    ProbeEvent, System, Time,
    snes::{
        BusBeat, CX4_MAX_LOGICAL_PC, CpuCycleProposal, CpuDormant, CpuRegisters, CpuWidthFlags,
        Cx4Registers, DebugObserver, NecRegisters, PixelCode, SampleStems, Snes, SnesSample, Span,
        SpcCycle, SpcCycleRole, SpcHalt, SpcRegisters, nec_pack_program_word,
    },
};

pub struct Decoded {
    pub pc: u32,
    pub next: u32,
    pub bytes: Vec<u8>,
    pub text: alloc::string::String,
    pub target: Option<u32>,
}

/// Decode one row at a 24-bit address using live `E`/`M`/`X` widths, wrapping
/// its next PC in the same bank.
#[must_use]
pub fn decode(system: &System<Snes>, pc: u32) -> Option<Decoded> {
    let flags = CpuWidthFlags::from_registers(system.snes_registers());
    decode_with_flags(system, pc, flags)
}

/// Decode one S-CPU row at a 24-bit address with explicit `E`/`M`/`X` widths
/// (for example from a Code/Data Logger width hint on an off-PC address).
#[must_use]
pub fn decode_with_flags(system: &System<Snes>, pc: u32, flags: CpuWidthFlags) -> Option<Decoded> {
    decode_816(pc, system.snes_disassemble_with_flags(pc, flags)?)
}

/// Decode one SA-1 row from the coprocessor bus.
#[must_use]
pub fn decode_sa1(system: &System<Snes>, pc: u32) -> Option<Decoded> {
    decode_816(pc, system.snes_sa1_disassemble(pc)?)
}

fn decode_816(
    pc: u32,
    (instruction, bytes): (top_core::snes::CpuInstruction, [u8; 4]),
) -> Option<Decoded> {
    let len = instruction.byte_len();
    let next = (pc & 0xff_0000) | (pc.wrapping_add(u32::from(len)) & 0xffff);
    Some(Decoded {
        pc,
        next,
        bytes: bytes.get(..usize::from(len))?.to_vec(),
        text: instruction.to_string(),
        target: instruction.branch_target(),
    })
}

/// Decode the mapped SPC700 bytes, including wrapped operands and IPL.
#[must_use]
pub fn decode_spc(system: &System<Snes>, pc: u32) -> Option<Decoded> {
    let pc = u16::try_from(pc).ok()?;
    let bytes = [0, 1, 2].map(|offset| system.snes_spc_peek(pc.wrapping_add(offset)));
    let (len, text) = system.snes_spc_disassemble_bytes(pc, &bytes)?;
    Some(Decoded {
        pc: u32::from(pc),
        next: u32::from(pc.wrapping_add(u16::from(len))),
        bytes: bytes.get(..usize::from(len))?.to_vec(),
        text,
        target: None,
    })
}

/// Decode one NEC DSP 24-bit instruction word at `pc`, wrapping by part width.
#[must_use]
pub fn decode_nec(system: &System<Snes>, pc: u32) -> Option<Decoded> {
    let variant = system.snes_nec_variant()?;
    let mask = variant.prog_mask();
    let word_pc = u16::try_from(pc).ok()?;
    if word_pc > mask {
        return None;
    }
    let (word, text) = system.snes_nec_disassemble(word_pc)?;
    let next = u32::from(word_pc.wrapping_add(1) & mask);
    Some(Decoded {
        pc: u32::from(word_pc),
        next,
        bytes: nec_pack_program_word(word).to_vec(),
        text,
        target: None,
    })
}

/// Decode one Cx4 16-bit instruction word at 23-bit logical word PC `pc`.
#[must_use]
pub fn decode_cx4(system: &System<Snes>, pc: u32) -> Option<Decoded> {
    if pc > CX4_MAX_LOGICAL_PC {
        return None;
    }
    let (word, text) = system.snes_cx4_disassemble(pc)?;
    let next = pc.wrapping_add(1) & CX4_MAX_LOGICAL_PC;
    Some(Decoded {
        pc,
        next,
        bytes: word.to_le_bytes().to_vec(),
        text,
        target: None,
    })
}

/// Decode one ST018 ARMv3 instruction at an aligned logical byte address.
#[must_use]
pub fn decode_st018(system: &System<Snes>, pc: u32) -> Option<Decoded> {
    let instruction = system.snes_st018_disassemble(pc)?;
    Some(Decoded {
        pc,
        next: pc.wrapping_add(4),
        bytes: instruction.opcode.to_le_bytes().to_vec(),
        text: instruction.to_string(),
        target: instruction.branch_target(),
    })
}

/// Match an execute-range breakpoint against a 24-bit S-CPU or 16-bit SPC700 PC.
#[must_use]
pub fn matches_execute(pc: u32, range: &RangeInclusive<u64>) -> bool {
    range.contains(&u64::from(pc))
}

/// Match only a logical S-CPU event. Physical DMA/HDMA strobes use a different input.
#[must_use]
pub fn matches_access(
    event: &ProbeEvent,
    range: &RangeInclusive<u64>,
    write: bool,
    value: Option<u64>,
) -> bool {
    let ProbeEvent::After {
        addr, data, kind, ..
    } = *event
    else {
        return false;
    };
    (if write {
        kind.is_write()
    } else {
        kind == top_core::CycleKind::Read
    }) && range.contains(&u64::from(addr))
        && value.is_none_or(|value| value == u64::from(data))
}

/// Match a logical SPC700 data read or write against an address range and optional
/// byte value filter. Opcode fetches, operand fetches, dummy reads and internal
/// cycles never match data watches.
#[must_use]
pub fn matches_spc_access(
    cycle: SpcCycle,
    role: SpcCycleRole,
    range: &RangeInclusive<u64>,
    write: bool,
    value: Option<u64>,
) -> bool {
    let (addr, data) = match (write, role, cycle) {
        (true, SpcCycleRole::DataWrite, SpcCycle::Write(addr, data))
        | (false, SpcCycleRole::DataRead, SpcCycle::Read(addr, data)) => (addr, data),
        _ => return false,
    };
    range.contains(&u64::from(addr)) && value.is_none_or(|expected| expected == u64::from(data))
}

/// Tap physical strobes while the shared debugger handles logical CPU watches.
pub struct BusObserver<'debugger, 'strobe> {
    pub debugger: &'debugger mut dyn DebugObserver,
    pub strobe: &'strobe mut dyn FnMut(BusBeat),
}

impl DebugObserver for BusObserver<'_, '_> {
    fn wants_raster_events(&self) -> bool {
        self.debugger.wants_raster_events()
    }

    fn raster_event(&mut self, event: top_core::snes::RasterEvent) {
        self.debugger.raster_event(event);
    }

    fn edge(&mut self, edge: Time) {
        self.debugger.edge(edge);
    }

    fn bus(&mut self, beat: BusBeat) {
        self.debugger.bus(beat);
        (self.strobe)(beat);
    }

    fn fault(&mut self, event: top_core::snes::FaultEvent) {
        self.debugger.fault(event);
    }

    fn apu_cycle(&mut self, at: Time, cycle: SpcCycle) {
        self.debugger.apu_cycle(at, cycle);
    }

    fn wants_echo_writes(&self) -> bool {
        self.debugger.wants_echo_writes()
    }

    fn echo_write(&mut self, at: Time, address: u16, value: u8) {
        self.debugger.echo_write(at, address, value);
    }

    fn apu_sample(&mut self, at: Time, stems: SampleStems) {
        self.debugger.apu_sample(at, stems);
    }

    fn audio_voice_mask(&self) -> u8 {
        self.debugger.audio_voice_mask()
    }

    fn monitor_pcm(&mut self, sample: SnesSample) {
        self.debugger.monitor_pcm(sample);
    }

    fn wants_spc_capture(&self) -> bool {
        self.debugger.wants_spc_capture()
    }

    fn spc_capture(&mut self, snapshot: top_core::snes::SpcSnapshot<'_>) {
        self.debugger.spc_capture(snapshot);
    }

    fn pcm(&mut self, sample: SnesSample) {
        self.debugger.pcm(sample);
    }

    fn video(&mut self, span: Span, codes: &[PixelCode]) {
        self.debugger.video(span, codes);
    }

    fn cpu_access(&mut self, beat: BusBeat) -> bool {
        self.debugger.cpu_access(beat)
    }

    fn wants_trace(&self) -> bool {
        self.debugger.wants_trace()
    }

    fn cpu_execute(&self, pc: u32) -> bool {
        self.debugger.cpu_execute(pc)
    }

    fn sa1_execute(&self, pc: u32) -> bool {
        self.debugger.sa1_execute(pc)
    }

    fn sa1_cycle(&mut self, at: Time, cycle: top_core::snes::Sa1Cycle) {
        self.debugger.sa1_cycle(at, cycle);
    }

    fn apu_execute(&self, pc: u16) -> bool {
        self.debugger.apu_execute(pc)
    }

    fn gsu_execute(&self, pc: u32) -> bool {
        self.debugger.gsu_execute(pc)
    }

    fn cpu_fetch(
        &mut self,
        at: Time,
        pc: u32,
        opcode: u8,
        pins: CpuCycleProposal,
        pre_regs: CpuRegisters,
    ) {
        self.debugger.cpu_fetch(at, pc, opcode, pins, pre_regs);
    }

    fn cpu_interrupt_start(&mut self, pre_pc: u32, pre_s: u16) {
        self.debugger.cpu_interrupt_start(pre_pc, pre_s);
    }

    fn cpu_retired(
        &mut self,
        at: Time,
        next_pc: u32,
        regs: CpuRegisters,
        dormant: CpuDormant,
    ) -> bool {
        self.debugger.cpu_retired(at, next_pc, regs, dormant)
    }

    fn cpu_interrupt(
        &mut self,
        at: Time,
        vector: u16,
        handler_pc: u32,
        regs: CpuRegisters,
    ) -> bool {
        self.debugger.cpu_interrupt(at, vector, handler_pc, regs)
    }

    fn cpu_wake(&mut self, at: Time, next_pc: u32, regs: CpuRegisters) -> bool {
        self.debugger.cpu_wake(at, next_pc, regs)
    }

    fn apu_access(
        &mut self,
        at: Time,
        cycle: SpcCycle,
        role: SpcCycleRole,
        ipl_enabled: bool,
        aram_writable: bool,
        pre_regs: SpcRegisters,
    ) -> bool {
        self.debugger
            .apu_access(at, cycle, role, ipl_enabled, aram_writable, pre_regs)
    }

    fn apu_retired(&mut self, at: Time, regs: SpcRegisters, halted: Option<SpcHalt>) -> bool {
        self.debugger.apu_retired(at, regs, halted)
    }

    fn apu_reset(&mut self, at: Time) {
        self.debugger.apu_reset(at);
    }

    fn nec_execute(&self, pc: u16) -> bool {
        self.debugger.nec_execute(pc)
    }

    fn nec_retired(&mut self, at: Time, pc: u16, regs: NecRegisters) -> bool {
        self.debugger.nec_retired(at, pc, regs)
    }

    fn st018_execute(&self, pc: u32) -> bool {
        self.debugger.st018_execute(pc)
    }

    fn st018_retired(&mut self, at: Time, pc: u32, regs: &top_core::snes::St018Registers) -> bool {
        self.debugger.st018_retired(at, pc, regs)
    }

    fn cx4_execute(&self, pc: u32) -> bool {
        self.debugger.cx4_execute(pc)
    }

    fn cx4_retired(&mut self, at: Time, pc: u32, regs: Cx4Registers) -> bool {
        self.debugger.cx4_retired(at, pc, regs)
    }
}
