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

use super::{DmaChannel, Machine, Snes, SpcRegisters};
use crate::System;
use top_sppu::PpuPortLatches;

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

impl System<Snes> {
    /// Peek all DMA and HDMA channels without a transfer or bus read.
    #[must_use]
    pub fn snes_dma_channels(&self) -> [DmaChannel; 8] {
        self.machine.sys.state.dma.channels_view()
    }

    /// Peek the 5A22 arithmetic and timer state without acknowledging interrupts.
    #[must_use]
    pub fn snes_cpu_io_view(&self) -> CpuIoView {
        let state = &self.machine.sys.state;
        let math = state.math;
        let (dividing, busy_cycles) = math.busy_state();
        CpuIoView {
            factor: math.factor,
            dividend: math.dividend,
            quotient: math.quotient,
            product_or_remainder: math.product,
            dividing,
            busy_cycles,
            nmitimen: state.io.enable,
            htime: state.io.h_target,
            vtime: state.io.v_target,
            irq_pending: state.io.irq,
        }
    }

    /// Inspect the video port state without accessing the PPU bus.
    #[must_use]
    pub const fn snes_ppu_latches(&self) -> PpuPortLatches {
        self.machine.sys.state.ppu.port_latches()
    }

    /// Inspect the live directional port latches and any queued late writes.
    #[must_use]
    pub const fn snes_apu_ports(&self) -> ApuPorts {
        let (cpu_to_smp, smp_to_cpu, pending_cpu_to_smp) = self.machine.sys.apu.smp.port_latches();
        ApuPorts {
            cpu_to_smp,
            smp_to_cpu,
            pending_cpu_to_smp,
        }
    }

    /// Inspect the DSP envelope and decode state for all eight voices.
    #[must_use]
    pub fn snes_voice_views(&self) -> [super::VoiceView; 8] {
        self.machine.sys.apu.dsp.voice_views()
    }

    /// Borrow the data required by an SPC v0.30 exporter.
    ///
    /// # Errors
    /// Refuses cuts outside the quiet window described in this module.
    pub fn snes_spc_snapshot(&self) -> Result<SpcSnapshot<'_>, SpcCaptureError> {
        self.machine.sys.spc_snapshot()
    }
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
