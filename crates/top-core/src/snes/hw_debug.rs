// SPDX-License-Identifier: MPL-2.0
//! Side-effect-free 5A22, S-PPU and APU debugger projections.
//!
//! The SPC v0.30 window requires an SPC700 instruction and bus boundary,
//! DSP T0 before its first ARAM slot, released voices with no key-on pending,
//! inactive echo/noise, disabled SMP timers and IPL, default TEST timing,
//! and cleared port latches with no staged write or sampled read. This
//! targets the quiet setup phase before a self-contained sound driver starts
//! playback. Later S-CPU dependencies cannot be inferred at the capture cut.
//! Legacy SPC players reconstruct hidden counters and DSP state on load.
//! Layout reference: <https://wiki.superfamicom.org/spc-and-rsn-file-format>

use super::{Machine, SpcRegisters};

/// 5A22 arithmetic and H/V timer state at the current cut.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct CpuIoView {
    pub factor: u8,
    pub dividend: u16,
    pub quotient: u16,
    pub product_or_remainder: u16,
    pub dividing: bool,
    pub busy_cycles: u8,
    pub nmitimen: u8,
    pub htime: u16,
    pub vtime: u16,
    pub irq_pending: bool,
}

/// Live port latches shared between the S-CPU and S-SMP.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ApuPorts {
    pub cpu_to_smp: [u8; 4],
    pub smp_to_cpu: [u8; 4],
    pub pending_cpu_to_smp: [Option<u8>; 4],
}

/// Which part of the SPC v0.30 capture window is unavailable.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SpcCaptureError {
    InstructionBoundary,
    DspWindow,
    SmpIo,
}

/// Borrowed physical storage and the representable SPC register image.
pub struct SpcSnapshot<'a> {
    pub cpu: SpcRegisters,
    pub aram: &'a [u8],
    pub io: [u8; 16],
    pub dsp: &'a [u8; 128],
}

impl Machine {
    pub(super) fn spc_snapshot(&self) -> Result<SpcSnapshot<'_>, SpcCaptureError> {
        let apu = &self.apu;
        let cpu = apu.smp.cpu();
        if !self.state.apu_phase.at_spc_boundary(self.state.apu)
            || !cpu.instruction_boundary()
            || cpu.halted().is_some()
        {
            return Err(SpcCaptureError::InstructionBoundary);
        }
        if !apu.smp.spc_io_quiescent() {
            return Err(SpcCaptureError::SmpIo);
        }
        if !apu.dsp.spc_quiescent() {
            return Err(SpcCaptureError::DspWindow);
        }
        Ok(SpcSnapshot {
            cpu: cpu.registers(),
            aram: apu.smp.aram(),
            io: apu.smp.spc_io_image(),
            dsp: apu.dsp.registers(),
        })
    }
}
