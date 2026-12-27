// SPDX-License-Identifier: MPL-2.0
//! Dreamcast sound debugger. Both views are snapshots at the session's cut.
//! Reading a slot leaves the guest's monitor selection and loop flag intact.

use crate::{AddressSpace, DebugError, Probe, SourceId};

/// ARM7DI in the AICA. The low ID zero is reserved for the SH-4.
pub const DC_ARM: SourceId = SourceId(0x4443_0001);
/// Logical ARM7DI byte addresses, including AICA register readback.
pub const DC_ARM_BUS: AddressSpace = AddressSpace(0x4443_0001);
/// Physical wave RAM, before address mirroring and bus inhibits.
pub const DC_WAVE_RAM: AddressSpace = AddressSpace(0x4443_0002);
/// Slots numbered 0 through 63.
pub const DC_AICA_SLOTS: usize = 64;

/// ARM7DI register banks, instruction pipeline and input lines.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct DcArmView {
    /// Live R0–R15. R15 is the fetch address. The generic
    /// [`Probe::registers`] view reports the instruction address when known.
    pub r: [u32; 16],
    pub cpsr: u32,
    /// Saved status in FIQ, SVC, ABT, IRQ, UND order.
    pub spsr: [u32; 5],
    /// R8–R12, first the shared registers and then the FIQ bank.
    pub r8_r12: [[u32; 5]; 2],
    /// R13 and R14 in USR, FIQ, IRQ, SVC, ABT, UND order.
    pub sp_lr: [[u32; 2]; 6],
    /// Instruction address, absent while the processor is held in reset.
    pub pc: Option<u32>,
    /// Prefetched instruction at a boundary, absent during reset or refill.
    pub opcode: Option<u32>,
    pub reset: bool,
    /// Latched AICA request level driving FIQ, zero when inactive.
    pub fiq_level: u8,
}

/// Sample coding selected by a slot's format bits.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DcSampleFormat {
    Pcm16,
    Pcm8,
    Adpcm,
    AdpcmStream,
}

/// Programmed sample source. The key bit can differ from live playback
/// before a key execute, during release or after the sample ends.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct DcSampleSource {
    pub key_on: bool,
    pub noise: bool,
    pub format: DcSampleFormat,
    /// Byte address in wave memory.
    pub address: u32,
    pub looping: bool,
    /// Loop points in samples.
    pub loop_start: u16,
    pub loop_end: u16,
}

/// AICA amplitude or filter envelope at the last synthesised sample.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct DcEnvelope {
    /// Attack, decay 1, decay 2 or release (0 through 3).
    pub stage: u8,
    /// Ten-bit attenuation for amplitude, 13-bit cutoff for the filter.
    pub level: u16,
}

/// The registers and live voice of one AICA slot.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct DcAicaSlotView {
    /// All 18 stored register words, indexed by byte offset divided by four.
    pub raw: [u16; 18],
    pub source: DcSampleSource,
    pub octave: i8,
    pub frequency_number: u16,
    pub pan: u16,
    pub direct_level: u16,
    pub dsp_input: u16,
    pub dsp_level: u16,
    pub total_level: u16,
    pub active: bool,
    /// Current sample index relative to the source address.
    pub position: u32,
    /// Latched until the guest reads the selected envelope.
    pub loop_end_seen: bool,
    pub amplitude: DcEnvelope,
    pub filter: DcEnvelope,
    /// Effective bypass, including the pass-through coefficient settings.
    pub filter_bypassed: bool,
}

/// Passive views of the Dreamcast sound hardware.
pub trait DcProbeExt: Probe {
    fn dc_arm(&self) -> DcArmView;

    /// Inspect any voice without switching the hardware monitor.
    ///
    /// # Errors
    /// Returns [`DebugError::InvalidTarget`] outside `0..DC_AICA_SLOTS`.
    fn dc_aica_slot(&self, slot: usize) -> Result<DcAicaSlotView, DebugError>;
}

/// Sound inspection has no mutating commands.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum DcCommand {}

impl DcCommand {
    #[must_use]
    pub const fn requires_pause(&self) -> bool {
        match *self {}
    }

    /// Apply a Dreamcast debugger command.
    ///
    /// # Errors
    /// Forwards the session's admission errors.
    pub fn apply(self, _probe: &mut dyn DcProbeExt) -> Result<(), DebugError> {
        match self {}
    }
}
