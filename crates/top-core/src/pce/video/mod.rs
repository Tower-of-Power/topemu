// SPDX-License-Identifier: MPL-2.0
//! Board raster lattice and CPU port dispatch (ADR-0033 §§1–4).
//!
//! CORE1 retains the cold VCE geometry and drives electrical blank. Later
//! topologies replace this device arm with the VCE/VDC slot and dot sources.

use top_bus::{
    arbitration::DmaChannel,
    av::{FrameSink, PixelCode, SourceId, Span},
};
use top_huc6280::Access;
use top_state::Pod;
use top_time::PceTimebase as Grid;

use super::decode::{PortRead, PortWrite};

pub(super) const PATH: [u8; 4] = *b"VIDT";
pub(super) const CHUNK: [u8; 4] = *b"PCVT";
pub(super) const LINES: u16 = 262;
const DOT: u64 = Grid::DOT[0];
const DOTS: u16 = 341;
const _: () = {
    assert!(DOTS as u64 == Grid::LINE / DOT);
    assert!(LINES as u64 * Grid::LINE == Grid::FIELD);
};

pub const PCE_BLANK: PixelCode = PixelCode(SourceId::PceVce.pixel_tag() | PixelCode::SOURCE_BLANK);

/// Which video resource supplies a device effect or contention check.
#[derive(Clone, Copy)]
pub(super) enum Channel {
    Satb,
    Vram,
}

#[derive(Clone, Copy)]
pub(super) enum Port {
    Vdc(u8),
    Vce(u8),
    St(u8),
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Pod)]
pub(super) struct Raster {
    #[id(1)]
    pub field: u64,
    #[id(2)]
    pub field_start: u64,
    #[id(3)]
    pub line_start: u64,
    #[id(4)]
    pub line: u16,
    #[id(5)]
    pub dot: u16,
    #[id(6)]
    pub next_dot: u64,
}

impl Raster {
    pub fn at_cut(cut: u64) -> Self {
        let mut line_start = cut / Grid::LINE * Grid::LINE;
        let dot = (cut - line_start).div_ceil(DOT);
        let dot = if dot >= u64::from(DOTS) {
            line_start += Grid::LINE;
            0
        } else {
            u16::try_from(dot).unwrap_or_default()
        };
        let field = line_start / Grid::FIELD;
        let field_start = field * Grid::FIELD;
        let line = u16::try_from((line_start - field_start) / Grid::LINE).unwrap_or_default();
        Self {
            field,
            field_start,
            line_start,
            line,
            dot,
            next_dot: line_start + u64::from(dot) * DOT,
        }
    }

    pub fn valid(self, cut: u64) -> bool {
        self == Self::at_cut(cut) && self.next_dot < Grid::HORIZON
    }
}

pub(super) enum Video {
    Blank(Raster),
}

impl Video {
    pub const fn next_edge(&self) -> u64 {
        self.save().next_dot
    }

    pub const fn save(&self) -> Raster {
        match self {
            Self::Blank(raster) => *raster,
        }
    }

    pub fn reset(&mut self, _at: u64) {
        match self {
            Self::Blank(_) => {}
        }
    }

    pub const fn peek(&self, port: Port) -> PortRead {
        match self {
            Self::Blank(_) => match port {
                Port::Vdc(0..=3) | Port::St(0 | 2 | 3) | Port::Vce(4) => PortRead::driven(0),
                Port::Vce(5) => PortRead::driven(0xfe),
                _ => PortRead::OPEN,
            },
        }
    }

    pub fn read(&mut self, port: Port, _at: u64) -> PortRead {
        self.peek(port)
    }

    pub fn write(&mut self, _port: Port, _data: u8, _at: u64) -> PortWrite {
        match self {
            Self::Blank(_) => PortWrite::IGNORED,
        }
    }

    pub const fn irq_level(&self) -> bool {
        match self {
            Self::Blank(_) => false,
        }
    }

    pub const fn contends(&self, _access: Access) -> bool {
        match self {
            Self::Blank(_) => false,
        }
    }

    pub const fn dma_edge(&self, _channel: DmaChannel<Channel>) -> Option<u64> {
        match self {
            Self::Blank(_) => None,
        }
    }

    pub fn service_slot(&mut self, _channel: DmaChannel<Channel>, _at: u64) {
        match self {
            Self::Blank(_) => {}
        }
    }

    pub fn service_raster(&mut self, at: u64, sink: &mut dyn FrameSink) -> Option<(u64, u16)> {
        let Self::Blank(raster) = self;
        if raster.next_dot != at {
            return None;
        }
        let line = (raster.dot == 0).then_some((raster.field, raster.line));
        if sink.wants_pixels() {
            sink.span(
                Span {
                    raster: raster.line,
                    start: at,
                    period: DOT,
                },
                &[PCE_BLANK],
            );
        }
        *raster = Raster::at_cut(at + 1);
        line
    }
}
