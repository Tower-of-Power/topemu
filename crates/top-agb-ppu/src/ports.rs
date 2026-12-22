// SPDX-License-Identifier: MPL-2.0
//! Board-facing video ports and shared GBA MMIO types (ADR-0034).

use top_bus::Size;
use top_time::gba::MasterCycle;

/// Native-width I/O operation. Offsets are bytes from `0x0400_0000`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mmio {
    Read {
        offset: u16,
        size: Size,
    },
    /// The payload is right-justified.
    Write {
        offset: u16,
        size: Size,
        value: u32,
    },
}

/// Right-justified readback. The board supplies open bus on undecoded lanes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct MmioReply {
    pub value: u32,
    /// Bit zero corresponds to the first addressed byte.
    pub decoded_lanes: u8,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum VideoSpace {
    Palette,
    Vram,
    Oam,
}

/// One physical access to video memory. The PPU resolves aliases and banks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct VideoBeat {
    pub addr: u32,
    pub space: VideoSpace,
    /// Bit zero corresponds to the first addressed byte.
    pub lanes: u8,
    pub size: Size,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PortOp {
    Read,
    /// Right-justified payload of this beat.
    Write(u32),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PortGrant {
    Ready,
    /// Retry the beat one oscillator cycle later.
    Retry,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CaptureControl {
    SampleArm,
    EndField,
}

/// Edges emitted by a single PPU advance. IRQ bits use the board IF positions.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PpuSignals {
    pub irq_bits: u16,
    pub hblank: bool,
    /// DISPSTAT HBlank asserts on visible and nonvisible lines.
    pub hblank_start: bool,
    pub vblank: bool,
    pub capture_line: bool,
    pub capture_control: Option<CaptureControl>,
}

pub trait AgbPixelSink {
    /// Receive a pixel in emission order, with red in bits 0–4.
    fn pixel(&mut self, at: MasterCycle, x: u16, y: u16, bgr555: u16);
}
