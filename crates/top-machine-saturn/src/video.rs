// SPDX-License-Identifier: MPL-2.0
//! Saturn field capture (ADR-0056 §5, ADR-0005 §2.1, ADR-0063 §§4–5).
//!
//! 1. Predict the next rise of V-blank, before the SCU interrupt. The first
//!    interval starts at power-on and is short. A mode change can move the
//!    edge, but the cut already chosen stays put.
//! 2. A raster starts at horizontal sync, where VDP2 steps the line counter.
//!    At dot zero sample both chips, before VDP1 erases the row. The next sync
//!    closes the row. Blanking has the dot period too. A driven black border
//!    is distinct from blanking. Raster zero is the first top border line
//!    as of the opening cut. A height write can move the live V-blank edge
//!    but cannot renumber part of the interval.
//! 3. Parity describes the picture after vertical sync. VDP2's odd field
//!    occupies the upper rows. Its skipped counter value falls in blanking.
//! 4. Only the session owns the picture. The board borrows its storage for
//!    one ordinary kernel run. A missing line prefix after a mid-line load,
//!    an interrupted raster or a clock transition off the dot grid makes
//!    that capture incomplete. None of these changes the machine.
//!
//! The line model and its limits are in top-vdp2, quirks 2, 3, 8, 9 and 20.
//! Back screen and border colour selection await the back screen table.
//! The existing mixer takes black behind the layers. An exclusive monitor
//! mode or a picture needing rotation or colour calculation has no digest.

use alloc::vec::Vec;
use core::{convert::Infallible, mem};

use top_bus::av::{
    Aperture, Field, FieldInfo, Parity, PixelCode, SourceId, SourceLine, SourceSpan, VideoStandard,
};
use top_core::{Play, RunOutcome, System};
use top_saturn::timing::{CLOCKS_PER_DOT, CLOCKS_PER_DOT_HIGH};
use top_state::Slot;
use top_time::{SaturnClock, SaturnStandard, SaturnTimebase, Time};
use top_vdp1::{FrameShape, Vdp1};
use top_vdp2::{
    Colour, FIELD_LINES_PAL, Interlace, LINE_DOTS_320, LINE_DOTS_352, LINE_WIDTH, Layer, LineKind,
    Vdp2, Vertical,
};

use crate::audio::Audio;
use crate::devices::Hardware;
use crate::machine::Machine;
use crate::processor::LocalTime;
use crate::run::{Saturn, owner};

const SOURCE: SourceId = SourceId::SaturnVdp2;
const BLANK: PixelCode = PixelCode::rgb888(SOURCE, None);
const BLACK: PixelCode = PixelCode::rgb888(SOURCE, Some([0; 3]));
const DOT: u64 = CLOCKS_PER_DOT as u64;

// The standard and the SMPC clock are independent of TVMD. Bound the longest
// interval (slow clock, wide lines) divided by the shortest possible line.
const fn longest_line(time: SaturnTimebase) -> u64 {
    DOT * LINE_DOTS_352 as u64 * time.system_clock(SaturnClock::Dots320)
}

const fn bound(time: SaturnTimebase) -> u64 {
    let shortest = DOT * LINE_DOTS_320 as u64 * time.system_clock(SaturnClock::Dots352);
    (FIELD_LINES_PAL as u64 + 1) * longest_line(time) / shortest + 2
}

const LINES: usize = 360;
const _: () = assert!(bound(SaturnTimebase::new(SaturnStandard::Pal)) <= LINES as u64);
const _: () = assert!(bound(SaturnTimebase::new(SaturnStandard::Ntsc)) <= LINES as u64);
const DOTS: usize = 2 * LINE_DOTS_352 as usize;

const fn audio_bound(time: SaturnTimebase) -> u64 {
    ((FIELD_LINES_PAL as u64 + 1) * longest_line(time)).div_ceil(time.host_sample())
}
const FRAMES: usize = 1_056;
const _: () = assert!(audio_bound(SaturnTimebase::new(SaturnStandard::Pal)) <= FRAMES as u64);
const _: () = assert!(audio_bound(SaturnTimebase::new(SaturnStandard::Ntsc)) <= FRAMES as u64);

/// Reusable session storage for one native field and its stereo samples. Allocate once at launch.
pub struct Video {
    storage: Storage,
}

#[derive(Default)]
struct Storage {
    lines: Vec<SourceLine>,
    spans: Vec<SourceSpan>,
    codes: Vec<PixelCode>,
    audio: Audio,
}

impl Default for Video {
    fn default() -> Self {
        Self {
            storage: Storage {
                lines: Vec::with_capacity(LINES),
                spans: Vec::with_capacity(LINES),
                codes: Vec::with_capacity(LINES * DOTS),
                audio: Audio::new(FRAMES),
            },
        }
    }
}

impl Video {
    /// Stereo from the last successful field, even for an incomplete picture.
    #[must_use]
    pub fn pcm(&self) -> top_bus::av::PcmBatch<'_> {
        self.storage.audio.batch()
    }
}

impl Hardware {
    /// Pending edges use the four-clock grid of `Devices::next_due`.
    fn vblank_edges(&self) -> [u64; 2] {
        let clock = self.board.clock.origin();
        let base = self.board.now.clocks() / DOT;
        self.vdp2.vblank_in_dots().map(|dots| {
            let at = LocalTime::from_clocks((base + u64::from(dots)).saturating_mul(DOT));
            clock.time_of(at).edge
        })
    }

    fn at_vblank_in(&self, tick: u64) -> bool {
        if self.vblank_edges()[0] == tick {
            return true;
        }
        // A bus access may have already served the edge at this cut.
        // The SMPC saw the rise at LineStep. The following HBlankStart
        // records blank_from, which stays set until V-blank-out. Thus only
        // the first sync in V-blank can qualify, even if TVMD changed.
        if !self.smpc.state().blank || self.board.blank_from.is_some() || !self.vdp2.vblank_out() {
            return false;
        }
        let Some(age) = self.vdp2.horizontal_sync_age() else {
            return false;
        };
        let dot = self.board.now.clocks() / DOT;
        dot.checked_sub(u64::from(age)).is_some_and(|then| {
            let at = LocalTime::from_clocks(then * DOT);
            self.board.clock.origin().time_of(at).edge == tick
        })
    }
}

/// The next predicted field cut. The kernel checks the horizon on admission.
pub(crate) fn next_cut(system: &System<Saturn>) -> Time {
    let devices = &system.machine().devices;
    let start = system.cut().edge;
    let longest = longest_line(devices.time);
    let limit = start.saturating_add((u64::from(devices.hw.vdp2.field_lines()) + 1) * longest);
    let edges = devices.hw.vblank_edges();
    Time::saturn(
        edges
            .into_iter()
            .find(|&at| at > start)
            .unwrap_or(limit)
            .min(limit),
    )
}

/// The open row, sampled at dot zero. The active dots are already in the
/// arena, so a change of DISP can blacken the suffix without rereading VRAM.
struct Row {
    /// Tick and code index both start at active dot zero, after the porch.
    dot_zero: u64,
    first_pixel: usize,
    period: u64,
}

/// Present only while the host is collecting a field.
pub(crate) struct Capture {
    storage: Storage,
    info: FieldInfo,
    window: Vertical,
    origin: u64,
    row: Option<Row>,
}

impl Capture {
    fn begin(system: &System<Saturn>, index: u64, end: Time, mut storage: Storage) -> Self {
        storage.lines.clear();
        storage.spans.clear();
        storage.codes.clear();
        let devices = &system.machine().devices;
        let hw = &devices.hw;
        let start = system.cut().edge;
        storage.audio.begin(devices.time, start, end.edge);
        let aligned = hw.at_vblank_in(start);
        let pal = devices.time.standard() == SaturnStandard::Pal;
        let mut capture = Self {
            storage,
            window: hw.vdp2.state().registers.vertical(pal),
            info: FieldInfo {
                index,
                complete: aligned || start == 0,
                aperture: Aperture::FullRaster,
                standard: match devices.time.standard() {
                    SaturnStandard::Ntsc => VideoStandard::Ntsc,
                    SaturnStandard::Pal => VideoStandard::Pal,
                },
                start,
                end: end.edge,
                parity: Parity::Progressive,
                aligned,
                start_cut: None,
            },
            origin: start,
            row: None,
        };
        // Power-on starts at dot zero without a preceding sync event.
        if start == 0 {
            capture.line(
                0,
                hw.board.clock.origin().ticks_per_clock(),
                &hw.vdp1,
                &hw.vdp2,
            );
        }
        capture
    }

    pub(crate) fn audio(&mut self) -> &mut Audio {
        &mut self.storage.audio
    }

    pub(crate) fn interrupt(&mut self) {
        self.info.complete = false;
        self.info.aligned = false;
    }

    pub(crate) fn display_off(&mut self, tick: u64) {
        if let Some(row) = &self.row {
            let count = tick.saturating_sub(row.dot_zero).div_ceil(row.period);
            let pixels = &mut self.storage.codes[row.first_pixel..];
            let keep = usize::try_from(count)
                .unwrap_or(pixels.len())
                .min(pixels.len());
            pixels[keep..].fill(BLACK);
        }
    }

    pub(crate) fn line(&mut self, start: u64, clock: u64, vdp1: &Vdp1, vdp2: &Vdp2) {
        if start >= self.info.end {
            return;
        }
        let state = vdp2.state();
        let registers = &state.registers;
        self.info.complete &=
            !registers.exclusive_monitor() && registers.interlace() != Interlace::Undefined;
        if state.line == 0 {
            self.info.parity = match (registers.interlace(), state.odd_field) {
                (Interlace::None, _) => Parity::Progressive,
                (_, true) => Parity::Even,
                (_, false) => Parity::Odd,
            };
        }
        let period = clock
            * if registers.high_resolution() {
                u64::from(CLOCKS_PER_DOT_HIGH)
            } else {
                DOT
            };
        let Some(before) = start.checked_sub(self.origin) else {
            self.interrupt();
            return;
        };
        let width = registers.width() as usize;
        let prefix = usize::try_from(before / period).unwrap_or(usize::MAX);
        let storage = &mut self.storage;
        if before % period != 0 || prefix > DOTS - width || storage.lines.len() == LINES {
            self.interrupt();
            return;
        }
        let raster = (state.line + self.window.total - self.window.top_border) % self.window.total;
        let first = storage.codes.len();
        storage.codes.resize(first + prefix, BLANK);
        let picture = storage.codes.len();
        storage.codes.resize(picture + width, BLANK);
        let pixels = &mut storage.codes[picture..];
        let kind = vdp2.line_kind();
        match kind {
            LineKind::Active => self.info.complete &= compose(vdp1, vdp2, pixels),
            LineKind::Border => pixels.fill(BLACK),
            LineKind::Blank => {}
        }
        storage.lines.push(SourceLine {
            raster,
            origin: self.origin,
            first_span: u32::try_from(storage.spans.len()).expect("bounded field"),
            span_count: 1,
        });
        storage.spans.push(SourceSpan {
            start: 0,
            period,
            first: u32::try_from(first).expect("bounded field"),
            count: 0,
        });
        self.row = Some(Row {
            dot_zero: start,
            period,
            first_pixel: if kind == LineKind::Active {
                picture
            } else {
                storage.codes.len()
            },
        });
    }

    pub(crate) fn sync(&mut self, tick: u64) {
        let end = tick.clamp(self.origin, self.info.end);
        if let Some(row) = self.row.take() {
            let duration = end - self.origin;
            let dots = duration.div_ceil(row.period);
            let span = self.storage.spans.last_mut().expect("an open row");
            span.count = u16::try_from(dots.min(DOTS as u64)).expect("one line");
            let length = span.first as usize + usize::from(span.count);
            self.storage.codes.resize(length, BLANK);
            if dots > DOTS as u64 {
                self.interrupt();
            }
        } else if end > self.origin {
            // The interval opened or closed in the porch before dot zero.
            self.info.complete = false;
        }
        self.origin = end;
    }

    fn finish<'a>(mut self, hw: &Hardware, video: &'a mut Video) -> Field<'a> {
        self.storage.audio.until(&hw.board, self.info.end);
        self.sync(self.info.end);
        self.info.aligned &= hw.at_vblank_in(self.info.end);
        video.storage = self.storage;
        Field {
            info: self.info,
            source: SOURCE,
            lines: &video.storage.lines,
            spans: &video.storage.spans,
            codes: &video.storage.codes,
            select: &[],
        }
    }
}

/// False when the requested picture needs more than the front-layer mixer.
fn compose(vdp1: &Vdp1, vdp2: &Vdp2, pixels: &mut [PixelCode]) -> bool {
    let registers = &vdp2.state().registers;
    if registers.colour_calculation_enabled()
        || registers.enabled(Layer::Rbg0)
        || registers.enabled(Layer::Rbg1)
    {
        return false;
    }
    let bytes = match FrameShape::from_tvmr(vdp1.state().tvmr) {
        FrameShape::Normal => false,
        FrameShape::HighResolution => true,
        _ => return false,
    };
    // VDP1 already selects the parity and halves Y when drawing in double
    // interlace (top-vdp1, draw rule 8). Read the field row in either case.
    let mut sprites = [0; LINE_WIDTH / 2];
    let row = vdp1.display_line(u32::from(vdp2.state().line));
    for (word, pair) in sprites.iter_mut().zip(row.chunks_exact(2)) {
        *word = u16::from_be_bytes([pair[0], pair[1]]);
    }
    let mut colours = [Colour::default(); LINE_WIDTH];
    vdp2.draw_line(&sprites, bytes, Colour::default(), &mut colours);
    for (pixel, colour) in pixels.iter_mut().zip(colours) {
        *pixel = PixelCode::rgb888(SOURCE, Some([colour.red, colour.green, colour.blue]));
    }
    true
}

pub(crate) fn run<'a>(
    system: &mut System<Saturn>,
    index: u64,
    video: &'a mut Video,
    recovery: &mut Slot<Machine>,
) -> Result<Field<'a>, RunOutcome<Infallible>> {
    let end = next_cut(system);
    let capture = Capture::begin(system, index, end, mem::take(&mut video.storage));
    system.access(&owner::KEY).with_auxiliary(|machine| {
        machine.devices.hw.capture = Some(capture);
    });
    let outcome = system.run_until(&mut Play, end, recovery);
    let capture = system
        .access(&owner::KEY)
        .with_auxiliary(|machine| machine.devices.hw.capture.take().expect("capture attached"));
    if outcome != RunOutcome::Reached(end) {
        video.storage = capture.storage;
        video
            .storage
            .audio
            .begin(system.machine().timebase(), end.edge, end.edge);
        return Err(outcome);
    }
    Ok(capture.finish(&system.machine().devices.hw, video))
}

#[cfg(test)]
#[path = "video_tests.rs"]
mod tests;
