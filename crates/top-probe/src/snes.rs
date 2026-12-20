// SPDX-License-Identifier: MPL-2.0
//! SNES listing and logical watch matching at the debugger boundary.

use alloc::{string::ToString, vec::Vec};
use core::ops::RangeInclusive;
use top_core::{
    ProbeEvent, System, Time,
    snes::{BusBeat, DebugObserver, SampleStems, Snes, SnesSample, SpcCycle},
};

pub struct Decoded {
    pub pc: u32,
    pub next: u32,
    pub bytes: Vec<u8>,
    pub text: alloc::string::String,
}

/// Decode one row at a 24-bit address, wrapping its next PC in the same bank.
#[must_use]
pub fn decode(system: &System<Snes>, pc: u32) -> Option<Decoded> {
    let (instruction, bytes) = system.snes_disassemble(pc)?;
    let len = instruction.byte_len();
    let next = (pc & 0xff_0000) | (pc.wrapping_add(u32::from(len)) & 0xffff);
    Some(Decoded {
        pc,
        next,
        bytes: bytes.get(..usize::from(len))?.to_vec(),
        text: instruction.to_string(),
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
    })
}

/// Match only a logical CPU event. Physical bus strobes use a different input.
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

/// Tap physical strobes while the shared debugger handles logical CPU watches.
pub struct BusObserver<'debugger, 'strobe> {
    pub debugger: &'debugger mut dyn DebugObserver,
    pub strobe: &'strobe mut dyn FnMut(BusBeat),
}

impl DebugObserver for BusObserver<'_, '_> {
    fn edge(&mut self, edge: Time) {
        self.debugger.edge(edge);
    }

    fn bus(&mut self, beat: BusBeat) {
        self.debugger.bus(beat);
        (self.strobe)(beat);
    }

    fn apu_cycle(&mut self, at: Time, cycle: SpcCycle) {
        self.debugger.apu_cycle(at, cycle);
    }

    fn apu_sample(&mut self, at: Time, stems: SampleStems) {
        self.debugger.apu_sample(at, stems);
    }

    fn pcm(&mut self, sample: SnesSample) {
        self.debugger.pcm(sample);
    }

    fn cpu_access(&mut self, beat: BusBeat) -> bool {
        self.debugger.cpu_access(beat)
    }
}
