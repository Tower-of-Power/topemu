// SPDX-License-Identifier: MPL-2.0
//! Timing-only fixture profile for the PC-FX encoder (ADR-0037 §§3–4).
//! The full chip can replace this instance when the video paths are mounted.

use top_bus::av::{FrameSink, Parity, Span, pcfx::PcfxSample};
use top_state::{Pod, pod_enum};
use top_time::PcfxTimebase;
use top_v810::Width;

use super::{
    ACTIVE_CLOCKS, CR_DOT_CLOCK_7MHZ, HSYNC_END_5MHZ, HSYNC_END_7MHZ, LINE_CLOCKS,
    LONG_FIELD_LINES, RASTER_STEP_CLOCK, SHORT_FIELD_LINES, SPBL_RESET, VSYNC_END_RASTER,
};

const CLOCK: u64 = PcfxTimebase::CLOCK;
const LINE: u64 = PcfxTimebase::LINE;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(in crate::pcfx) enum Edge {
    Latch = 0,
    Mix = 1,
    Raster = 2,
    Release = 3,
}

pod_enum!(Edge: u8 { Latch = 0, Mix = 1, Raster = 2, Release = 3 });

/// CORE1 timing and CPU-visible timing controls. Palette and plane composition
/// are installed by #682. Its lower VDC input is supplied at the line boundary.
#[derive(Clone, Copy, Pod)]
pub(in crate::pcfx) struct Timing {
    #[id(1)]
    reset: u64,
    #[id(2)]
    next: u64,
    #[id(3)]
    edge: Edge,
    #[id(4)]
    ar: u8,
    #[id(5)]
    control: u16,
    #[id(6)]
    fast: bool,
    #[id(7)]
    pub raster: u16,
    #[id(8)]
    odd: bool,
    #[id(9)]
    interlace: bool,
    #[id(10)]
    pub index: u64,
    #[id(11)]
    pub wrap: u64,
    #[id(12)]
    pub opened: u64,
}

impl Timing {
    pub const fn new(at: u64, index: u64) -> Self {
        Self {
            reset: at,
            next: at + CLOCK,
            edge: Edge::Raster,
            ar: 0,
            control: 0,
            fast: false,
            raster: 0,
            odd: false,
            interlace: false,
            index,
            wrap: at + ((LONG_FIELD_LINES - 1) as u64 * LINE) + CLOCK,
            opened: at,
        }
    }

    pub const fn next_edge(self) -> u64 {
        self.next
    }

    pub const fn edge(self) -> Edge {
        self.edge
    }

    pub fn sync(self) -> (bool, bool) {
        let horizontal = matches!(self.edge, Edge::Raster | Edge::Release);
        let vertical = self.opened != self.reset && u32::from(self.raster) < VSYNC_END_RASTER;
        (horizontal, vertical)
    }

    pub const fn reset_edge(self) -> u64 {
        self.reset
    }

    pub fn next_field_ticks(self) -> u64 {
        let short = match self.parity_after_wrap() {
            Parity::Progressive => self.control & 1 != 0,
            Parity::Odd => true,
            Parity::Even => false,
        };
        u64::from(if short {
            SHORT_FIELD_LINES
        } else {
            LONG_FIELD_LINES
        }) * LINE
    }

    pub const fn parity(self) -> Parity {
        if self.interlace {
            if self.odd { Parity::Odd } else { Parity::Even }
        } else {
            Parity::Progressive
        }
    }

    pub const fn parity_after_wrap(self) -> Parity {
        if self.control & 2 == 0 {
            Parity::Progressive
        } else if !self.interlace || !self.odd {
            Parity::Odd
        } else {
            Parity::Even
        }
    }

    const fn release_clock(self) -> u64 {
        if self.fast {
            HSYNC_END_7MHZ as u64
        } else {
            HSYNC_END_5MHZ as u64
        }
    }

    pub fn position(self, at: u64) -> u16 {
        let clocks = (at - self.reset) / CLOCK;
        let position = (clocks + u64::from(RASTER_STEP_CLOCK - 1)) % u64::from(LINE_CLOCKS);
        u16::try_from(position).expect("position fits a scanline")
    }

    pub const fn long_field(self) -> bool {
        !self.odd
    }

    pub fn peek(self, port: u32, width: Width, _at: u64) -> u16 {
        let data = if port & 4 == 0 {
            u16::from(self.ar)
                | (self.raster << 5)
                | (u16::from(self.odd) << 14)
                | (u16::from(matches!(self.edge, Edge::Mix) && (22..262).contains(&self.raster))
                    << 15)
        } else {
            match self.ar {
                0 => self.control,
                0x0f => SPBL_RESET,
                _ => 0,
            }
        };
        if width == Width::Byte {
            data & 0xff
        } else {
            data
        }
    }

    pub const fn write(&mut self, port: u32, data: u16) {
        if port & 4 == 0 {
            self.ar = data.to_le_bytes()[0] & 31;
        } else if self.ar == 0 {
            self.control = data;
        }
    }

    fn mix(self, at: u64, sink: &mut impl FrameSink) {
        if !(22..262).contains(&self.raster) || !sink.wants_pixels() {
            return;
        }
        let (period, count) = if self.fast {
            (CLOCK, 1024)
        } else {
            (4 * CLOCK, 256)
        };
        let blank = [PcfxSample::Blank.encode(); 1024];
        sink.span(
            Span {
                raster: self.raster,
                start: at - u64::from(ACTIVE_CLOCKS) * CLOCK,
                period,
            },
            &blank[..count],
        );
    }

    /// Calls the stage at the next exact line edge, leaving the VDC dot,
    /// Rainbow and KING line sources on the board side of the timing generator.
    pub fn service(&mut self, at: u64, _lower_vdc: Option<&[u16]>, sink: &mut impl FrameSink) {
        let (edge, clocks) = match self.edge {
            Edge::Latch => {
                self.fast = self.control & CR_DOT_CLOCK_7MHZ != 0;
                (Edge::Mix, u64::from(ACTIVE_CLOCKS))
            }
            Edge::Mix => {
                self.mix(at, sink);
                (Edge::Raster, u64::from(RASTER_STEP_CLOCK - ACTIVE_CLOCKS))
            }
            Edge::Raster => {
                if at == self.wrap {
                    let period = self.next_field_ticks();
                    let next_parity = self.parity_after_wrap();
                    self.odd = match next_parity {
                        Parity::Progressive => self.control & 1 != 0,
                        Parity::Odd => true,
                        Parity::Even => false,
                    };
                    self.interlace = next_parity != Parity::Progressive;
                    self.raster = 0;
                    self.index += 1;
                    self.opened = at;
                    self.wrap = at + period;
                } else {
                    self.raster += 1;
                }
                (
                    Edge::Release,
                    self.release_clock() - u64::from(RASTER_STEP_CLOCK),
                )
            }
            Edge::Release => (Edge::Latch, u64::from(LINE_CLOCKS) - self.release_clock()),
        };
        self.edge = edge;
        self.next = at + clocks * CLOCK;
    }

    pub fn valid(self, cut: u64) -> bool {
        let expected_position = match self.edge {
            Edge::Latch => 0,
            Edge::Mix => u64::from(ACTIVE_CLOCKS),
            Edge::Raster => u64::from(RASTER_STEP_CLOCK),
            Edge::Release => self.release_clock(),
        };
        if self.reset > self.opened
            || self.opened > cut
            || self.ar >= 32
            || self.index > cut / (u64::from(SHORT_FIELD_LINES) * LINE) + 1
            || self.reset % CLOCK != 0
            || self.opened % CLOCK != 0
            || !crate::pcfx::valid_clock_deadline(self.next, cut, LINE)
            || !crate::pcfx::valid_clock_deadline(
                self.wrap,
                cut,
                u64::from(LONG_FIELD_LINES) * LINE,
            )
            || u64::from(self.position(self.next)) != expected_position
        {
            return false;
        }
        if self.opened == self.reset {
            let increments = (cut - self.reset).saturating_add(LINE - CLOCK - 1) / LINE;
            self.wrap == self.reset + u64::from(LONG_FIELD_LINES - 1) * LINE + CLOCK
                && !self.odd
                && !self.interlace
                && u64::from(self.raster) == increments
        } else {
            let lines = if self.odd {
                SHORT_FIELD_LINES
            } else {
                LONG_FIELD_LINES
            };
            let increments = (cut - self.opened).saturating_sub(1) / LINE;
            self.wrap == self.opened + u64::from(lines) * LINE
                && u64::from(self.raster) == increments
        }
    }
}
