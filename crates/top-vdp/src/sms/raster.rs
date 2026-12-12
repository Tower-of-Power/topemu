// SPDX-License-Identifier: MPL-2.0
use top_state::pod_struct;

use super::legacy::Mode;
use super::render::{FIRST_X_DOT, SOURCE_WIDTH, VideoSample};
use super::{FrameIrq, Revision, Scalars, Vdp};

pub const DOT_TICKS: u64 = 30;
pub const DOTS_PER_LINE: u16 = 342;
pub const LINES_PER_FIELD: u16 = 262;
pub const PAL_LINES_PER_FIELD: u16 = 313;
pub const FIELD_TICKS: u64 = DOTS_PER_LINE as u64 * LINES_PER_FIELD as u64 * DOT_TICKS;

const SYNC_SLOT_DOT: u16 = 295;
const SYNC_SLOT: u16 = 14;
const FRAME_IRQ_DOT: u16 = 316;
pub(super) const LINE_EVENT_DOT: u16 = 317;
pub(super) const V_ADVANCE_DOT: u16 = 318;
pub(super) const STATUS_DOT: u16 = 320;
const MAX_DOT: u64 = u64::MAX / DOT_TICKS;

impl Revision {
    pub(super) const fn line_event_dot(self) -> u16 {
        match self {
            Self::Sms1 | Self::Sms2 => LINE_EVENT_DOT,
            Self::GameGear3155377 => V_ADVANCE_DOT,
        }
    }
}

#[derive(Clone, Copy, Default)]
pub(super) struct Raster {
    pub(super) next_dot: u64,
    line_counter: u8,
}

pod_struct!(Raster { 1 => next_dot: u64, 2 => line_counter: u8 });

impl Raster {
    pub(super) const fn new(line_counter: u8) -> Self {
        Self {
            next_dot: 0,
            line_counter,
        }
    }

    pub(super) const fn valid(self) -> bool {
        self.next_dot <= MAX_DOT + 1
    }
}

impl Vdp {
    /// The next dot start in MD ticks. An exclusive cut leaves this dot due
    /// when its deadline is equal to the cut.
    #[must_use]
    pub const fn next_deadline(&self) -> u64 {
        self.state.next_deadline()
    }

    /// Process one due dot, before any CPU effect at the same tick.
    /// Returns the dot coordinate for tracing when a raster event or
    /// pending CPU transfer ran.
    pub fn advance_dot(&mut self) -> Option<u16> {
        self.advance_dot_with_video(|_| {})
    }

    /// Process one due dot, passing its native colour or blanking sample to the
    /// caller when it is in the source window. A field buffer assembled from
    /// these samples belongs to the caller, including any prefix at a cut.
    pub fn advance_dot_with_video(&mut self, emit: impl FnOnce(VideoSample)) -> Option<u16> {
        let ordinal = self.state.raster.next_dot;
        if ordinal > MAX_DOT {
            return None;
        }
        let lines = self.config.lines_per_field();
        let (line, dot) = position(ordinal, lines);
        self.state.raster.next_dot += 1;

        if dot == 0 {
            self.start_picture_line(ordinal == 0);
        }
        let mode4 = self.state.legacy.mode == Mode::Mode4;
        let height = self.height();
        // U-0400: provisionally grant every two-dot slot during forced blank
        // and VBlank. Display-enabled active and pre-active lines use 19 slots.
        let display_enabled = self.state.registers[1] & 0x40 != 0;
        let restricted = mode4 && display_enabled && (line < height || line == lines - 1);
        let slot = raster_slot(dot);
        let old_sprite_status = self.state.sprite_status;
        self.step_legacy(line, dot);
        self.step_picture(line, dot, slot, height);
        let sprite_event = old_sprite_status != self.state.sprite_status;
        // Fetch VRAM before the slot's CPU commit. Colour output below
        // samples CRAM after that commit.
        let serviced =
            slot.is_some_and(|slot| !restricted || is_cpu_slot(slot)) && self.service_transfer();
        let raster_event = match self.config.revision {
            Revision::Sms1 | Revision::Sms2 => self.step_sms2_timing(line, dot, height),
            Revision::GameGear3155377 => self.step_gg_timing(line, dot, height),
        };
        if let Some(x) = source_x(dot) {
            emit(VideoSample {
                tick: ordinal * DOT_TICKS,
                line,
                x,
                signal: if mode4 {
                    self.video_signal(line, x, height)
                } else {
                    self.legacy_signal(line, x)
                },
            });
        }
        (raster_event || serviced || sprite_event).then_some(dot)
    }

    fn step_sms2_timing(&mut self, line: u16, dot: u16, height: u16) -> bool {
        // U-0401: /INT can precede readable D7. A status read in between
        // acknowledges the early request and prevents its flag from reappearing.
        match dot {
            FRAME_IRQ_DOT if (height != 240 || self.config.pal) && line == height => {
                if matches!(self.state.frame_irq, FrameIrq::Clear) {
                    self.state.frame_irq = FrameIrq::Asserted;
                }
                true
            }
            LINE_EVENT_DOT => {
                self.clock_line_counter(
                    line < height || self.config.revision == Revision::Sms2 && line == height,
                );
                true
            }
            V_ADVANCE_DOT => {
                // U-0402: the NTSC 240 selection requests IRQ on the V wrap.
                if !self.config.pal && height == 240 && line == LINES_PER_FIELD - 1 {
                    self.state.frame_irq = FrameIrq::Visible;
                }
                true
            }
            STATUS_DOT if matches!(self.state.frame_irq, FrameIrq::Asserted) => {
                self.state.frame_irq = FrameIrq::Visible;
                true
            }
            _ => false,
        }
    }

    fn step_gg_timing(&mut self, line: u16, dot: u16, height: u16) -> bool {
        if dot != V_ADVANCE_DOT {
            return false;
        }
        // The last physical line is internal line 511. At direct boot the
        // first event is on line 0, with no preceding line-511 clock.
        self.clock_line_counter(line < height || line == LINES_PER_FIELD - 1);
        if height != 240 && line + 1 == height {
            self.state.frame_irq = FrameIrq::Visible;
        }
        true
    }

    fn clock_line_counter(&mut self, eligible: bool) {
        let s = &mut self.state;
        if eligible && s.raster.line_counter != 0 {
            s.raster.line_counter -= 1;
        } else {
            s.raster.line_counter = s.registers[10];
            s.line_pending |= eligible;
        }
    }

    /// Live $7E sample from the last processed dot.
    #[must_use]
    pub fn read_v_counter(&self) -> u8 {
        let lines = self.config.lines_per_field();
        let (line, dot) = position(self.state.raster.next_dot.saturating_sub(1), lines);
        encoded_v(
            (line + u16::from(dot >= V_ADVANCE_DOT)) % lines,
            self.height(),
            self.config.pal,
        )
    }

    /// Capture the advanced encoded H on a resolved rising TH edge.
    pub fn latch_h_counter(&mut self) {
        let (_, dot) = position(
            self.state.raster.next_dot.saturating_sub(1),
            self.config.lines_per_field(),
        );
        self.state.h_latch = h_counter(dot);
    }

    #[must_use]
    pub const fn read_h_counter(&self) -> u8 {
        self.state.h_latch
    }

    /// Number of active lines selected by the video mode.
    #[must_use]
    pub fn height(&self) -> u16 {
        if self.config.revision == Revision::Sms1 || self.state.legacy.mode != Mode::Mode4 {
            return 192;
        }
        // U-0408: extended height requires Mode 4 and its documented M bits.
        match self.mode4_bits() {
            0b011 => 224,
            0b110 => 240,
            _ => 192,
        }
    }
}

impl Scalars {
    /// The next dot deadline relative to the VDP reset tick.
    #[must_use]
    pub const fn next_deadline(&self) -> u64 {
        self.raster.next_dot.saturating_mul(DOT_TICKS)
    }
}

pub(super) fn position(ordinal: u64, lines: u16) -> (u16, u16) {
    let line = (ordinal / u64::from(DOTS_PER_LINE)) % u64::from(lines);
    let dot = ordinal % u64::from(DOTS_PER_LINE);
    // Both values are already reduced to less than 512.
    (u16::try_from(line).unwrap(), u16::try_from(dot).unwrap())
}

pub(super) fn encoded_v(line: u16, height: u16, pal: bool) -> u8 {
    let counter = match (pal, height) {
        (true, 192) if line >= 243 => line - 57,
        (true, 224) if line >= 259 => line - 57,
        (true, 240) if line >= 267 => line - 57,
        (false, 192) if line >= 219 => line - 6,
        (false, 224) if line >= 235 => line - 6,
        _ => line,
    };
    counter.to_le_bytes()[0]
}

// U-0400: slots start two dots apart, with slot 14 at the falling sync
// edge. For lines outside the Mode 4 fetch schedule, expose each slot start.
fn raster_slot(dot: u16) -> Option<u16> {
    let from_slot_zero = (dot + DOTS_PER_LINE + 2 * SYNC_SLOT - SYNC_SLOT_DOT) % DOTS_PER_LINE;
    (from_slot_zero % 2 == 0).then_some(from_slot_zero / 2)
}

fn is_cpu_slot(slot: u16) -> bool {
    matches!(slot, 12..=16 | 29..=30 | 167..=170)
        || (40..=152).contains(&slot) && (slot - 40) % 16 == 0
}

const fn h_counter(dot: u16) -> u8 {
    if dot < 296 {
        (dot / 2).to_le_bytes()[0]
    } else {
        (0xe9 + (dot - 296) / 2).to_le_bytes()[0]
    }
}

/// Visible source X for the native H phase (U-0401).
#[must_use]
pub const fn source_x(dot: u16) -> Option<u16> {
    if dot >= FIRST_X_DOT && dot < FIRST_X_DOT + SOURCE_WIDTH {
        Some(dot - FIRST_X_DOT)
    } else {
        None
    }
}
