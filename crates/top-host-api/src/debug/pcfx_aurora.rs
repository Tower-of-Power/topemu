// SPDX-License-Identifier: MPL-2.0
//! Owned debugger snapshots for the PC-FXGA graphics accelerator.

use alloc::vec::Vec;

use super::{DebugRgba, PcfxEvent};

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum PcfxAuroraRequest {
    #[default]
    Registers,
    Fifo,
    Display(u8),
    Depth,
    Texture(u8),
}

#[derive(Clone, Debug)]
pub struct PcfxAuroraImage {
    pub image: DebugRgba,
    pub words: Vec<u16>,
}

#[derive(Clone, Debug)]
pub struct PcfxAuroraView {
    pub request: PcfxAuroraRequest,
    pub registers: [u16; 64],
    pub mode: u16,
    pub line: u16,
    pub dot: u16,
    pub front: u8,
    pub irq: bool,
    pub banks: u8,
    pub texel_bits: u8,
    pub fifo: Vec<u16>,
    pub packet: Option<(u16, u8, u8)>,
    pub capture: Option<bool>,
    pub recent_commands: Vec<PcfxEvent>,
    pub image: Option<PcfxAuroraImage>,
}
