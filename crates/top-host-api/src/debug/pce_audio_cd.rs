// SPDX-License-Identifier: MPL-2.0
//! Read-only PC Engine audio and CD debugger snapshots.

use alloc::vec::Vec;

use crate::Time;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PcePsgVoice {
    pub frequency: u16,
    pub enabled: bool,
    pub dda_mode: bool,
    pub volume: u8,
    pub balance: u8,
    pub wave_address: u8,
    pub dda_latch: u8,
    pub counter: u32,
    pub sample: u8,
    pub period: u32,
    pub noise: Option<PcePsgNoise>,
    pub wave: [u8; 32],
    pub output: [i32; 2],
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PcePsgNoise {
    pub enabled: bool,
    pub data: u8,
    pub lfsr: u32,
    pub counter: u16,
    pub output: bool,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PceAudioView {
    pub cut: Time,
    pub selected: u8,
    pub global_volume: u8,
    pub lfo_frequency: u8,
    pub lfo_control: u8,
    pub stem: [i16; 2],
    pub voices: [PcePsgVoice; 6],
    pub muted: [bool; 6],
    pub adpcm: Option<PceAdpcmView>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PceAdpcmView {
    pub address: u16,
    pub read_pointer: u16,
    pub write_pointer: u16,
    pub length: u32,
    pub control: u8,
    pub rate: u8,
    pub divider_minus_one: u8,
    pub flags: u8,
    pub playing: bool,
    pub low_nibble: bool,
    pub predictor: i16,
    pub step_index: u8,
    pub read_buffer: u8,
    pub write_buffer: u8,
    pub read_at: Option<u64>,
    pub write_at: Option<u64>,
    pub dma_control: u8,
    pub dma_at: Option<u64>,
    pub phase_at: Option<u64>,
    pub phase: u64,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PceCdPhase {
    BusFree,
    Command,
    Busy,
    DataIn,
    Status,
    MessageIn,
    DataOut,
    MessageOut,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PceCdPlayback {
    Playing,
    Inactive,
    Paused,
    Stopped,
    Scanning,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PceCdCommand {
    pub at: u64,
    pub bytes: [u8; 10],
    pub len: u8,
    pub name: Option<&'static str>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PceCdSector {
    pub at: u64,
    pub lba: u32,
    pub readable: bool,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PceCdTrack {
    pub index_one: u32,
    pub data: bool,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PceArcadePort {
    pub base: u32,
    pub offset: u16,
    pub increment: u16,
    pub control: u8,
    pub address: u32,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PceArcadeView {
    pub ports: [PceArcadePort; 4],
    pub alu: u32,
    pub shift: u8,
    pub rotate: u8,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PceCdView {
    pub cut: Time,
    pub phase: PceCdPhase,
    pub registers: [u8; 16],
    pub playback: PceCdPlayback,
    pub lba: u32,
    pub frame: u16,
    pub subcode_symbol: u8,
    pub tray_open: bool,
    pub disc: Option<u8>,
    pub bram_locked: bool,
    pub next_lba: u32,
    pub sectors_remaining: u16,
    pub sector_deadline: Option<u64>,
    pub fifo_bytes: u16,
    pub fader: u8,
    pub fade_left: u64,
    pub lead_out: Option<u32>,
    pub tracks: Vec<PceCdTrack>,
    pub tracing: bool,
    pub commands: Vec<PceCdCommand>,
    pub phases: Vec<(u64, PceCdPhase)>,
    pub sectors: Vec<PceCdSector>,
    pub arcade: Option<PceArcadeView>,
}
