// SPDX-License-Identifier: MPL-2.0
//! Passive snapshots of the PC-FX `SoundBox` and KING CD interface.

use alloc::vec::Vec;

use super::{PceAudioView, PceCdPhase, PceCdPlayback, PceCdTrack};
use crate::Time;

/// Activity since the panel opened or the debugger changed timeline.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct PcfxAudioCdCounters {
    pub adpcm_words: u64,
    pub cdda_pairs: u64,
    pub cdda_nonzero_pairs: u64,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PcfxAdpcmChannel {
    pub predictor: i16,
    pub dac_code: u16,
    pub step_index: u8,
    pub word: Option<u16>,
    pub nibble: u8,
    pub pending: (i16, u8),
    pub volume: [u8; 2],
    pub level: [i16; 2],
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PcfxAudioView {
    pub psg: PceAudioView,
    pub control: u8,
    pub channels: [PcfxAdpcmChannel; 2],
    pub line_volume: [u8; 2],
    pub line: [i16; 2],
    pub countdown: u8,
    pub next_due_half: u64,
    pub counters: Option<PcfxAudioCdCounters>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PcfxCdView {
    pub cut: Time,
    pub phase: PceCdPhase,
    pub playback: PceCdPlayback,
    pub disc: Option<u8>,
    pub tray_open: bool,
    pub scsi_lines: u8,
    pub subcode: u8,
    pub registers: [(u8, u32); 12],
    pub status: u8,
    pub sense: [u8; 3],
    pub cdb: [u8; 12],
    pub cdb_len: u8,
    pub command_name: Option<&'static str>,
    pub next_read_lba: u32,
    pub sectors_remaining: u32,
    pub read_timer: u32,
    pub fifo_bytes: u32,
    pub next_audio_lba: u32,
    pub sample_index: u16,
    pub lead_out: Option<u32>,
    pub tracks: Vec<PceCdTrack>,
    pub counters: Option<PcfxAudioCdCounters>,
}
