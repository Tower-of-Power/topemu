// SPDX-License-Identifier: MPL-2.0
//! Wire types for the SNES register viewer, voice monitor and sample exports.

use alloc::{string::String, vec::Vec};

use super::SnesEvent;
use crate::Time;

/// One DMA channel's address and transfer state.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[allow(clippy::struct_excessive_bools)] // Independent channel signals.
pub struct SnesDmaView {
    pub registers: [u8; 12],
    pub mdma_enabled: bool,
    pub mdma_active: bool,
    pub hdma_enabled: bool,
    pub hdma_requested: bool,
    pub hdma_active: bool,
    pub hdma_terminated: bool,
    pub hdma_do_transfer: bool,
}

/// 5A22 arithmetic operands, intermediate results and interrupt timer settings.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct SnesCpuIoView {
    pub wrmpya: u8,
    /// Most recent $4203 strobe retained by event capture.
    pub wrmpyb: Option<u8>,
    pub wrdiv: u16,
    /// Most recent $4206 strobe retained by event capture.
    pub wrdivb: Option<u8>,
    pub rddiv: u16,
    pub rdmpy: u16,
    pub busy_cycles: u8,
    pub dividing: bool,
    pub nmitimen: u8,
    pub htime: u16,
    pub vtime: u16,
    pub irq_pending: bool,
}

/// Shared scroll latches and the state of the video memory write ports.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct SnesPpuPortView {
    pub bg_hofs: [u16; 4],
    pub bg_vofs: [u16; 4],
    pub bg_shared: u8,
    pub bg_horizontal: u8,
    pub mode7_select: u8,
    pub mode7: [i16; 8],
    pub mode7_shared: u8,
    pub cgram_address: u8,
    pub cgram_high_next: bool,
    pub cgram_latch: u8,
    pub oam_reload: u16,
    pub oam_address: u16,
    pub oam_latch: u8,
    pub oam_priority_rotation: bool,
    pub vram_address: u16,
    pub vram_control: u8,
    pub vram_read_buffer: u16,
    /// Last applied writes to $2100–$2133 in address order.
    pub last_writes: [Option<u8>; 52],
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SnesRegisterView {
    pub cut: Time,
    pub dma: [SnesDmaView; 8],
    pub io: SnesCpuIoView,
    pub ppu: SnesPpuPortView,
}

/// Host-only voice mix. A muted voice stays muted when also soloed.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct SnesVoiceMix {
    pub muted: u8,
    pub solo: u8,
}

impl SnesVoiceMix {
    #[must_use]
    pub const fn audible(self) -> u8 {
        (if self.solo == 0 { u8::MAX } else { self.solo }) & !self.muted
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SnesEnvelopeMode {
    Release,
    Attack,
    Decay,
    Sustain,
    DirectGain,
    LinearDecrease,
    ExponentialDecrease,
    LinearIncrease,
    BentIncrease,
}

/// One entry in the active sample directory.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct SnesBrrEntry {
    pub address: u16,
    pub start: u16,
    pub loop_point: u16,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[allow(clippy::struct_excessive_bools)] // Independent DSP register bits.
pub struct SnesVoiceView {
    pub pitch: u16,
    pub envelope: SnesEnvelopeMode,
    pub level: u16,
    pub adsr: [u8; 2],
    pub gain: u8,
    pub source: u8,
    pub directory: SnesBrrEntry,
    pub brr_address: u16,
    pub brr_offset: u16,
    pub key_delay: u8,
    pub key_on: bool,
    pub key_off: bool,
    pub echo: bool,
    pub noise: bool,
    pub pitch_mod: bool,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct SnesBrrBlock {
    pub address: u16,
    pub range: u8,
    pub filter: u8,
    pub end: bool,
    pub looping: bool,
}

/// One linear traversal of a sample. The END block terminates the preview,
/// including for samples whose END block jumps to the directory loop point.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SnesBrrSample {
    pub source: u8,
    pub entry: SnesBrrEntry,
    pub blocks: Vec<SnesBrrBlock>,
    pub pcm: Vec<i16>,
    pub complete: bool,
}

/// Signed 16-bit mono preview and WAV rate, at nominal unity pitch.
pub const SNES_BRR_PREVIEW_RATE: u32 = 32_000;

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SnesAudioView {
    pub cut: Time,
    pub voices: [SnesVoiceView; 8],
    pub mix: SnesVoiceMix,
    pub directory: Vec<SnesBrrEntry>,
    pub cpu_to_smp: [u8; 4],
    pub smp_to_cpu: [u8; 4],
    pub pending_cpu_to_smp: [Option<u8>; 4],
    /// Latest port access of each direction on either bus, in scheduler order.
    pub port_events: Vec<SnesEvent>,
    pub tracking: bool,
    pub spc_ready: Result<(), super::DebugError>,
    pub spc_status: SnesSpcStatus,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum SnesSpcStatus {
    #[default]
    Idle,
    Armed,
    Captured,
}

/// Text ID666 metadata. Export substitutes '?' for characters outside printable
/// ASCII and truncates to the field width. An empty date remains deterministic.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SnesSpcTags {
    pub song: String,
    pub game: String,
    pub dumper: String,
    pub comments: String,
    pub date: String,
    pub artist: String,
    pub seconds: u16,
    pub fade_ms: u32,
}

impl Default for SnesSpcTags {
    fn default() -> Self {
        Self {
            song: String::new(),
            game: String::new(),
            dumper: String::new(),
            comments: String::new(),
            date: String::new(),
            artist: String::new(),
            seconds: 180,
            fade_ms: 5000,
        }
    }
}

impl SnesBrrSample {
    /// Export signed 16-bit little-endian mono PCM.
    #[must_use]
    pub fn pcm_le(&self) -> Vec<u8> {
        self.pcm
            .iter()
            .flat_map(|sample| sample.to_le_bytes())
            .collect()
    }

    /// Export a RIFF/WAVE PCM file at the nominal S-DSP rate.
    ///
    /// # Errors
    /// Returns an error if the PCM size exceeds the RIFF size fields.
    pub fn wav(&self) -> Result<Vec<u8>, super::DebugError> {
        let len = u32::try_from(self.pcm.len())
            .ok()
            .and_then(|len| len.checked_mul(2))
            .ok_or(super::DebugError::InvalidTarget)?;
        let riff = len
            .checked_add(36)
            .ok_or(super::DebugError::InvalidTarget)?;
        let mut bytes = Vec::new();
        bytes.extend(b"RIFF");
        bytes.extend(riff.to_le_bytes());
        bytes.extend(b"WAVEfmt ");
        bytes.extend(16u32.to_le_bytes());
        bytes.extend(1u16.to_le_bytes()); // PCM
        bytes.extend(1u16.to_le_bytes()); // Mono
        bytes.extend(SNES_BRR_PREVIEW_RATE.to_le_bytes());
        bytes.extend((SNES_BRR_PREVIEW_RATE * 2).to_le_bytes());
        bytes.extend(2u16.to_le_bytes());
        bytes.extend(16u16.to_le_bytes());
        bytes.extend(b"data");
        bytes.extend(len.to_le_bytes());
        bytes.extend(self.pcm.iter().flat_map(|sample| sample.to_le_bytes()));
        Ok(bytes)
    }
}
