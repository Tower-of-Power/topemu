// SPDX-License-Identifier: MPL-2.0
//! Register file, beam, and CPU-facing pins.

use top_state::{Pod, pod_enum};

use crate::{
    dma::{DMA_DOT, Dma, DmaBus, Phase},
    raster::{ColourCode, LINE_CELLS, LineRam, PackedLineRam, RasterSpan},
};

/// Native MARIA dots per line in either region (quirk 2).
pub const LINE_DOTS: u16 = 454;
const FIRST_ACTIVE_LINE: u16 = 16;

/// Stock hardware timing profile.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Region {
    /// 263 lines, with VBLANK rising on line 258.
    Ntsc = 0,
    /// 313 lines, with VBLANK rising on line 308.
    Pal = 1,
}

pod_enum!(Region: u8 { Ntsc = 0, Pal = 1 });

impl Region {
    /// Full line count, including vertical blanking.
    #[must_use]
    pub const fn field_lines(self) -> u16 {
        match self {
            Self::Ntsc => 263,
            Self::Pal => 313,
        }
    }

    /// The line at which the VBLANK comparator asserts.
    #[must_use]
    pub const fn vblank_line(self) -> u16 {
        self.field_lines() - 5
    }
}

/// Zero-based raster coordinate.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Beam {
    /// Native dot within the line.
    pub dot: u16,
    /// Line within the field.
    pub line: u16,
}

/// The latched display list and live zone countdown.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod)]
pub struct Zone {
    /// Address of the current DLL entry.
    #[id(1)]
    pub dll: u16,
    /// The DL address used to start each pass in this zone.
    #[id(2)]
    pub list: u16,
    /// Remaining row offset.
    #[id(3)]
    pub offset: u8,
    /// H16 pattern suppression.
    #[id(4)]
    pub hole_16: bool,
    /// H8 pattern suppression.
    #[id(5)]
    pub hole_8: bool,
}

impl Zone {
    /// Live DLL state of the reference reset (note 11). Silicon contents are
    /// not known (U-1816).
    pub(crate) const COLD: Self = Self {
        dll: 0,
        list: 0,
        offset: 0,
        hole_16: false,
        hole_8: false,
    };
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod)]
struct CpuPins {
    #[id(1)]
    board_enabled: bool,
    #[id(2)]
    wsync_deadline: Option<u64>,
    #[id(3)]
    dli_pending: bool,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod)]
pub(crate) struct Raster {
    #[id(1)]
    region: Region,
    #[id(2)]
    next_dot: u64,
    #[id(3)]
    dot_started: bool,
    #[id(4)]
    pub(crate) display_bank: bool,
}

/// Scalar chip continuation. Encode with [`Pod`]; save [`LineRam`] as
/// a separate block. The board owns the exact bus grant timestamp.
///
/// Call [`Self::begin_dot`] at a due edge before applying CPU write effects,
/// then [`Self::emit_dot`]. Between edges, CPU accesses see the pins from the
/// last started dot. The board arbitrates DMA after an in-flight CPU access
/// completes. A granted logical pass runs at that single board timestamp.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod)]
pub struct Maria {
    #[id(1)]
    pub(crate) raster: Raster,
    #[id(2)]
    pub(crate) colours: [u8; 32],
    #[id(3)]
    pub(crate) ctrl: u8,
    #[id(4)]
    pub(crate) charbase: u8,
    #[id(5)]
    dpp: u16,
    #[id(6)]
    dma_enabled: bool,
    #[id(7)]
    pub(crate) zone: Zone,
    #[id(8)]
    pub(crate) wide_cells: bool,
    #[id(9)]
    pub(crate) dma: Dma,
    #[id(10)]
    pins: CpuPins,
}

impl Maria {
    /// Cold chip with cleared registers. Pair with zero-filled line RAM.
    /// The external DMA gate starts open for standalone use.
    #[must_use]
    pub fn new(region: Region) -> Self {
        Self {
            raster: Raster {
                region,
                next_dot: 0,
                dot_started: false,
                display_bank: false,
            },
            colours: [0; 32],
            ctrl: 0,
            charbase: 0,
            dpp: 0,
            dma_enabled: false,
            zone: Zone::COLD,
            wide_cells: false,
            dma: Dma::IDLE,
            pins: CpuPins {
                board_enabled: true,
                wsync_deadline: None,
                dli_pending: false,
            },
        }
    }

    /// Region stored with the continuation.
    #[must_use]
    pub const fn region(&self) -> Region {
        self.raster.region
    }

    /// Absolute dot timestamp of the next un-emitted sample.
    #[must_use]
    pub const fn next_dot(&self) -> u64 {
        self.raster.next_dot
    }

    /// Raster coordinate of the next un-emitted sample.
    #[must_use]
    pub fn beam(&self) -> Beam {
        self.beam_at(self.raster.next_dot)
    }

    fn beam_at(&self, dot: u64) -> Beam {
        let line_dots = u64::from(LINE_DOTS);
        Beam {
            dot: u16::try_from(dot % line_dots).unwrap_or_default(),
            line: u16::try_from((dot / line_dots) % u64::from(self.raster.region.field_lines()))
                .unwrap_or_default(),
        }
    }

    fn pin_dot(&self) -> u64 {
        if self.raster.dot_started {
            self.raster.next_dot
        } else {
            self.raster.next_dot.saturating_sub(1)
        }
    }

    /// Copies the current DLL address, display list address and offset.
    #[must_use]
    pub const fn zone(&self) -> Zone {
        self.zone
    }

    /// The write mode latched by the last long header. Passive.
    #[must_use]
    pub const fn wide_cells(&self) -> bool {
        self.wide_cells
    }

    /// The physical Line RAM bank now scanned out. Passive.
    #[must_use]
    pub const fn display_bank(&self) -> u8 {
        self.raster.display_bank as u8
    }

    /// Applies dot-edge pin events before same-timestamp CPU accesses.
    /// This is idempotent until the dot is emitted. A due DLI is available
    /// via [`Self::take_dli`] after same-edge board gating.
    pub fn begin_dot(&mut self) {
        if self.raster.dot_started || self.dma_bus() == DmaBus::Granted {
            return;
        }
        self.raster.dot_started = true;
        if self.pins.wsync_deadline == Some(self.raster.next_dot) {
            self.pins.wsync_deadline = None;
        }
        if self.dma.phase == Phase::Hold && self.dma.release == self.raster.next_dot {
            self.pins.dli_pending |= self.dma.dli;
            self.dma = Dma::IDLE;
        }
    }

    /// Reads a selected register, using the low five address bits.
    /// Call [`Self::begin_dot`] first when the strobe is exactly on a dot.
    #[must_use]
    pub fn read_register(&self, address: u16) -> u8 {
        if address & 31 == 8 {
            let line = self.beam_at(self.pin_dot()).line;
            if self.vblank(line) { 0x80 } else { 0 }
        } else {
            0
        }
    }

    /// Passive view of implemented live registers and write latches.
    #[must_use]
    pub fn inspect_register(&self, register: u16) -> Option<u8> {
        match register {
            4 | 24 | 32..=u16::MAX => None,
            8 => Some(self.read_register(register)),
            12 => Some(self.dpp.to_be_bytes()[0]),
            16 => Some(self.dpp.to_be_bytes()[1]),
            20 => Some(self.charbase),
            28 => Some(self.ctrl),
            _ => Some(self.colours[usize::from(register)]),
        }
    }

    /// Writes a selected register, using the low five address bits.
    /// Call [`Self::begin_dot`] first when the strobe is exactly on a dot.
    pub fn write_register(&mut self, address: u16, value: u8) {
        let register = address & 31;
        match register {
            0 => self.colours[0] = value,
            4 => {
                let now = self.pin_dot();
                let line_dots = u64::from(LINE_DOTS);
                self.pins.wsync_deadline = Some(now - now % line_dots + line_dots);
            }
            8 | 24 => {}
            12 => self.dpp = u16::from_be_bytes([value, self.dpp.to_be_bytes()[1]]),
            16 => self.dpp = u16::from_be_bytes([self.dpp.to_be_bytes()[0], value]),
            20 => self.charbase = value,
            28 => {
                self.ctrl = value;
                match value & 0x60 {
                    0x40 => self.dma_enabled = true,
                    0x60 => self.dma_enabled = false,
                    _ => {}
                }
            }
            _ => self.colours[usize::from(register)] = value,
        }
    }

    /// Applies the board's external DMA and NMI gate (INPTCTRL bit 1).
    /// Disabling cancels an outstanding pass or undelivered DLI. The board
    /// handles its video mux and any CPU NMI edge it has already latched.
    pub fn set_board_enabled(&mut self, enabled: bool) {
        self.pins.board_enabled = enabled;
        if !enabled {
            self.dma = Dma::IDLE;
            self.pins.dli_pending = false;
        }
    }

    /// Whether CTRL and the board gate currently allow display DMA.
    #[must_use]
    pub const fn display_dma(&self) -> bool {
        self.pins.board_enabled && self.dma_enabled
    }

    /// Whether a MARIA WSYNC strobe currently asserts the RDY wait.
    #[must_use]
    pub const fn wsync_wait(&self) -> bool {
        self.pins.wsync_deadline.is_some()
    }

    /// The absolute dot when the current WSYNC wait will expire.
    #[must_use]
    pub const fn wsync_release_dot(&self) -> Option<u64> {
        self.pins.wsync_deadline
    }

    /// Consumes a due DLI once, regardless of the current WSYNC wait.
    pub fn take_dli(&mut self) -> bool {
        core::mem::take(&mut self.pins.dli_pending)
    }

    /// Next dot with a pin or line RAM event. The board may advance a
    /// quiet prefix up to, but excluding, this dot without calling
    /// `begin_dot` or `emit_dot` for each sample.
    #[must_use]
    pub fn next_event_dot(&self) -> u64 {
        let next = self.next_dot();
        let x = next % u64::from(LINE_DOTS);
        let swap = next - x
            + u64::from(DMA_DOT)
            + if x > u64::from(DMA_DOT) {
                u64::from(LINE_DOTS)
            } else {
                0
            };
        swap.min(self.pins.wsync_deadline.unwrap_or(u64::MAX))
            .min(self.dma_release_dot().unwrap_or(u64::MAX))
    }

    /// Advance across a quiet prefix with no display consumer.
    /// `end` must be in `next_dot()..=next_event_dot()`, with no granted DMA.
    pub fn skip_quiet(&mut self, end: u64) {
        debug_assert!(self.next_dot() <= end && end <= self.next_event_dot());
        debug_assert_ne!(self.dma_bus(), DmaBus::Granted);
        if self.raster.next_dot != end {
            self.raster.next_dot = end;
            self.raster.dot_started = false;
        }
    }

    /// Samples one dot after CPU effects. At dot 28 this swaps the buffers
    /// and requests DMA if eligible. The board grants the walk separately.
    /// Every sample is a one-dot span in the full raster. Returns `None`
    /// while a granted logical DMA transaction still has work at this tick.
    pub fn emit_dot(&mut self, ram: &mut LineRam) -> Option<RasterSpan> {
        // The layout is two adjacent byte arrays with identical alignment.
        // Flattening the fixed-size pair needs no temporary buffer.
        self.emit_dot_in(ram.as_flattened_mut().try_into().ok()?)
    }

    /// As [`Self::emit_dot`], for a board with contiguous line RAM.
    pub fn emit_dot_in(&mut self, ram: &mut PackedLineRam) -> Option<RasterSpan> {
        if self.dma_bus() == DmaBus::Granted {
            return None;
        }
        self.begin_dot();
        let beam = self.beam();
        let blank = self.vblank(beam.line);
        if beam.dot == DMA_DOT {
            self.raster.display_bank = !self.raster.display_bank;
            if !blank {
                if beam.line == FIRST_ACTIVE_LINE {
                    ram.fill(0);
                } else {
                    let build = usize::from(!self.raster.display_bank) * LINE_CELLS;
                    ram[build..build + LINE_CELLS].fill(0);
                }
                if self.pins.board_enabled && self.dma_enabled {
                    let lead_in = beam.line == FIRST_ACTIVE_LINE;
                    if lead_in {
                        self.zone.dll = self.dpp;
                    }
                    self.dma = Dma::requested(self.raster.next_dot, lead_in);
                }
            }
        }
        let span = RasterSpan {
            start_dot: self.raster.next_dot,
            beam,
            dots: 1,
            code: if blank {
                ColourCode::BLANK
            } else {
                self.scan_out(ram, beam.dot)
            },
        };
        self.raster.next_dot += 1;
        self.raster.dot_started = false;
        Some(span)
    }

    pub(crate) fn vblank(&self, line: u16) -> bool {
        !(FIRST_ACTIVE_LINE..self.raster.region.vblank_line()).contains(&line)
    }

    /// Validates decoded chip state and line RAM before the board installs it.
    /// The board also checks the configured region and matching grant/timeline.
    #[must_use]
    pub fn valid(&self, ram: &LineRam) -> bool {
        let now = self.pin_dot();
        let line_dots = u64::from(LINE_DOTS);
        self.raster.next_dot <= u64::MAX - 2 * line_dots
            && self.zone.offset < 16
            && ram.iter().flatten().all(|&cell| cell < 32)
            && self
                .pins
                .wsync_deadline
                .is_none_or(|d| d == now - now % line_dots + line_dots)
            && (self.pins.board_enabled
                || (self.dma.phase == Phase::Idle && !self.pins.dli_pending))
            && self.dma.valid(
                self.raster.next_dot,
                self.raster.dot_started,
                self.raster.region,
            )
    }
}
