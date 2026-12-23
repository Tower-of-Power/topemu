// SPDX-License-Identifier: MPL-2.0
//! Read-only snapshots of Jaguar audio, CD transport, save devices and ports.

use alloc::vec::Vec;

use super::PceCdTrack;

/// The open page that needs a scheduler recorder.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum JagDeviceCapture {
    Audio,
    Cd,
    /// CD BIOS calls, with the drive traffic they cause.
    CdBios,
}

/// A bounded history in chronological order.
#[derive(Clone, Debug)]
pub struct JagHistory<T> {
    pub entries: Vec<T>,
    pub omitted: u64,
}

impl<T> Default for JagHistory<T> {
    fn default() -> Self {
        Self {
            entries: Vec::new(),
            omitted: 0,
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct JagAudioView {
    pub divider: u8,
    pub mode: u8,
    /// Effective SCLK in millihertz, absent when there is no clock source.
    pub sclk_millihz: Option<u64>,
    pub clock: Option<bool>,
    pub word_select: Option<bool>,
    pub data: bool,
    pub receive: [u16; 2],
    pub output: JagHistory<[i16; 2]>,
    pub cd_input: JagHistory<[i16; 2]>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum JagDsaWord {
    Command(u16),
    Response(u16),
}

#[derive(Clone, Copy, Debug, Default)]
pub struct JagSector {
    pub at: u64,
    pub disc: Option<u16>,
    /// Absolute disc frame, including the 150-frame lead-in offset.
    pub frame: u32,
    pub readable: bool,
}

#[derive(Clone, Debug, Default)]
pub struct JagCdSession {
    pub first_track: u8,
    pub lead_out: u32,
    pub tracks: Vec<PceCdTrack>,
}

#[derive(Clone, Debug, Default)]
pub struct JagCdView {
    pub open: bool,
    pub disc: Option<u16>,
    pub sessions: Vec<JagCdSession>,
    pub fifo: Vec<u32>,
    pub latched_low: Option<u16>,
    pub status: u32,
    pub dsa: JagHistory<(u64, JagDsaWord)>,
    pub sectors: JagHistory<JagSector>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum JagSaveDevice {
    #[default]
    Cartridge,
    CdUnit,
    MemoryTrack,
}

#[derive(Clone, Debug, Default)]
pub struct JagSaveView {
    pub generation: u64,
    pub bytes: Vec<u8>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum JagController {
    Empty,
    #[default]
    Pad,
    TeamTap,
    Rotary,
    RotaryId,
    MouseSt,
    MouseAmiga,
    MouseAmigaSt,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct JagControllerPort {
    pub device: JagController,
    pub sockets: u8,
    pub switches: [([u8; 4], u8); 4],
    pub buttons: u8,
    pub phase: [u8; 2],
    pub queued: [i8; 2],
}

#[derive(Clone, Copy, Debug, Default)]
pub struct JagPortsView {
    pub latch: u16,
    pub words: [u16; 2],
    pub ports: [JagControllerPort; 2],
}
