// SPDX-License-Identifier: MPL-2.0
//! Owned PC-FX debugger views. These describe the current cut and retained history.

use alloc::{boxed::Box, sync::Arc, vec::Vec};
use top_time::Time;

pub use top_bus::pcfx_events::{PcfxBeam, PcfxChip, PcfxDma, PcfxEvent, PcfxEventKind, PcfxSector};

#[derive(Clone, Debug)]
pub struct PcfxEventField {
    pub index: u64,
    pub start: u64,
    /// Capture began after the first raster, or reset cut the field short.
    pub partial: bool,
    pub closed: bool,
    pub lost: u32,
    pub events: Arc<Vec<PcfxEvent>>,
}

#[derive(Clone, Debug)]
pub struct PcfxEventsView {
    pub epoch: u64,
    pub cut: Time,
    pub last_dot: u32,
    pub aurora: bool,
    pub fields: Vec<PcfxEventField>,
}

use super::{DebugRgba, Huc6270Request, Huc6270View};

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum PcfxVideoRequest {
    #[default]
    Encoder,
    VdcA(Huc6270Request),
    VdcB(Huc6270Request),
    King {
        layer: u8,
    },
    Kram {
        start: u32,
    },
    Rainbow,
}

#[derive(Clone, Debug)]
pub enum PcfxVideoView {
    VdcA(Box<Huc6270View>),
    VdcB(Box<Huc6270View>),
    King(Box<PcfxKingView>),
    Kram(PcfxKramView),
    Rainbow(Box<PcfxRainbowView>),
    Encoder(Box<PcfxEncoderView>),
}

#[derive(Clone, Copy, Debug)]
pub struct PcfxKingLayer {
    pub mode: u8,
    pub priority: u8,
    pub scroll: [i16; 2],
    pub main_size: [u16; 2],
    pub sub_size: [u16; 2],
    pub main_bases: [u8; 2],
    pub sub_bases: [u8; 2],
    pub wraps: bool,
    pub affine: Option<PcfxAffine>,
}

#[derive(Clone, Copy, Debug)]
pub struct PcfxAffine {
    pub matrix: [i16; 4],
    pub center: [i16; 2],
}

#[derive(Clone, Debug)]
pub struct PcfxKingView {
    pub layer: u8,
    pub line: u16,
    pub clock: u16,
    pub status: u16,
    pub layers: [PcfxKingLayer; 4],
    pub program: Vec<u16>,
    pub image: DebugRgba,
}

#[derive(Clone, Debug)]
pub struct PcfxKramView {
    pub start: u32,
    pub end: u32,
    pub words: Vec<u16>,
}

#[derive(Clone, Debug)]
pub struct PcfxRainbowView {
    pub image: Option<DebugRgba>,
    pub registers: [u16; 6],
    pub phase: u8,
    pub window: u8,
    pub row: u8,
    pub marker: u8,
    pub remaining: u16,
    pub scanned: u16,
    pub rle_pixels: u16,
    pub jpeg: [u8; 3],
    pub no_header: bool,
    pub restarted: bool,
}

#[derive(Clone, Copy, Debug)]
pub struct PcfxPlaneView {
    pub plane: u8,
    pub enabled: bool,
    pub priority: u8,
    pub blend_pair: u8,
    pub palette_offset: u8,
}

#[derive(Clone, Debug)]
pub struct PcfxEncoderView {
    pub line: u16,
    pub clock: u32,
    pub status: u16,
    pub palette_address: u16,
    pub palette_latch: u16,
    pub planes: [PcfxPlaneView; 7],
    pub live: [u16; 19],
    pub latched: [u16; 19],
}
