// SPDX-License-Identifier: MPL-2.0
//! Board raster lattice and CPU port dispatch (ADR-0033 §§1–4).
//!
//! CORE1 retains the cold VCE geometry. Fitted video clocks the VCE and
//! each installed VDC together on the board master lattice.

mod single;
pub mod supergrafx;

use alloc::boxed::Box;
use top_bus::av::{FrameSink, PceLdLine, PixelCode, SourceId, Span};
use top_huc6280::{Access, Direction, Target};
use top_state::Pod;
use top_time::PceTimebase as Grid;

use crate::port::{PortRead, PortWrite};
pub use single::{
    Clock, Fitted, PALETTE, SATB, Saved, VCE_PATH, VDC_PATH, VRAM, VceImage, VdcImage,
};

pub use supergrafx::{SATB1, SavedSecondary, VDC1_PATH, VPC_PATH, VRAM1};

pub const PATH: [u8; 4] = *b"VIDT";
pub const CHUNK: [u8; 4] = *b"PCVT";
pub const LINES: u16 = 262;
const DOT: u64 = Grid::DOT[0];
const DOTS: u16 = 341;
const _: () = {
    assert!(DOTS as u64 == Grid::LINE / DOT);
    assert!(LINES as u64 * Grid::LINE == Grid::FIELD);
};

pub const PCE_BLANK: PixelCode = PixelCode(SourceId::PceVce.pixel_tag() | PixelCode::SOURCE_BLANK);

#[derive(Clone, Copy)]
pub enum Port {
    Vdc(u8),
    Vce(u8),
    St(u8),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Pod)]
pub struct Raster {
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

impl Default for Raster {
    fn default() -> Self {
        Self::START
    }
}

impl Raster {
    /// Tick 0 is dot 0 of line 0 of field 0 and is still to be served, as
    /// [`Raster::at_cut`] gives for cut 0. Fitted video saves this value.
    const START: Self = Self {
        field: 0,
        field_start: 0,
        line_start: 0,
        line: 0,
        dot: 0,
        next_dot: 0,
    };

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

pub enum Video {
    Blank(Raster),
    Fitted(Box<Fitted>),
}

/// Which video edges a run stops at.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Pace {
    /// Every master edge.
    Every,
    /// Edges with work, each at its own time.
    Active,
    /// Only edges that can reach the CPU. The others wait for [`Video::sync`].
    Lazy,
}

impl Video {
    pub fn fitted(supergrafx: bool) -> Self {
        Self::Fitted(Box::new(Fitted::new(supergrafx)))
    }

    pub fn next_edge(&self) -> u64 {
        match self {
            Self::Blank(raster) => raster.next_dot,
            Self::Fitted(chips) => chips.next_edge(),
        }
    }

    /// The next edge to service. An observed run sees every edge.
    pub fn next_due(&self, pace: Pace) -> u64 {
        match (self, pace) {
            (Self::Fitted(chips), Pace::Active) => chips.next_active(),
            (Self::Fitted(chips), Pace::Lazy) => chips.horizon(),
            _ => self.next_edge(),
        }
    }

    /// Clock the edges before `cut` that a run has put off.
    pub fn sync(&mut self, cut: u64, sink: &mut dyn FrameSink) {
        if let Self::Fitted(chips) = self {
            chips.sync(cut, sink);
        }
    }

    pub fn chips(&self) -> Option<&Fitted> {
        match self {
            Self::Blank(_) => None,
            Self::Fitted(chips) => Some(chips),
        }
    }

    pub fn chips_mut(&mut self) -> Option<&mut Fitted> {
        match self {
            Self::Blank(_) => None,
            Self::Fitted(chips) => Some(chips),
        }
    }

    pub fn save(&self) -> Raster {
        match self {
            Self::Blank(raster) => *raster,
            Self::Fitted(_) => Raster::default(),
        }
    }

    pub fn reset(&mut self, at: u64) {
        match self {
            Self::Blank(_) => {}
            Self::Fitted(chips) => chips.reset(at),
        }
    }

    pub fn peek(&self, port: Port) -> PortRead {
        match self {
            Self::Fitted(chips) => chips.peek(port),
            Self::Blank(_) => match port {
                Port::Vdc(_) | Port::St(0 | 2 | 3) | Port::Vce(4) => PortRead::driven(0),
                Port::Vce(5) => PortRead::driven(0xfe),
                _ => PortRead::OPEN,
            },
        }
    }

    pub fn read(&mut self, port: Port, at: u64) -> PortRead {
        if let Self::Fitted(chips) = self {
            chips.read(port, at)
        } else {
            self.peek(port)
        }
    }

    pub fn write(&mut self, port: Port, data: u8, at: u64) -> PortWrite {
        match self {
            Self::Blank(_) => PortWrite::IGNORED,
            Self::Fitted(chips) => chips.write(port, data, at),
        }
    }

    pub fn irq_level(&self) -> bool {
        match self {
            Self::Blank(_) => false,
            Self::Fitted(chips) => chips
                .vdcs()
                .into_iter()
                .flatten()
                .any(top_huc6270::Vdc::irq),
        }
    }

    pub fn contends(&self, access: Access) -> bool {
        let Self::Fitted(chips) = self else {
            return false;
        };
        let port = match access.target {
            Target::Mapped {
                physical: physical @ 0x1f_e000..=0x1f_e3ff,
                ..
            } => Port::Vdc(physical.to_le_bytes()[0] & 31),
            Target::VdcPort(lane) => Port::St(lane),
            Target::Mapped { .. } => return false,
        };
        let direction = match access.direction {
            Direction::Read => top_huc6270::Access::Read,
            Direction::Write(_) => top_huc6270::Access::Write,
        };
        !chips.ready(port, direction)
    }

    /// Take the video edge at `at`. A fitted `LaserActive` picture supplies `ld`,
    /// which is asked for the mix of each line at its first edge.
    pub fn service_raster(
        &mut self,
        at: u64,
        sink: &mut dyn FrameSink,
        observe: bool,
        ld: Option<impl FnOnce(u16) -> PceLdLine>,
    ) -> (Option<(u64, u16)>, [u8; 2]) {
        let raster = match self {
            Self::Blank(raster) => raster,
            Self::Fitted(chips) => return chips.edge(at, sink, observe, ld),
        };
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
        (line, [0; 2])
    }
}
