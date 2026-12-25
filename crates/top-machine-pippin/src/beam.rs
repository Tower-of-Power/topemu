// SPDX-License-Identifier: MPL-2.0
//! The position of the raster inside its frame (crate notes 12 and 13).

use top_pippin::{clock::PixelClock, video::Timing};
use top_state::Pod;
use top_time::PippinTimebase;

/// The raster. It changes at the end of a line, at a write that starts, stops
/// or reshapes the frame, and when the pixel clock changes. Between those it
/// stands for any tick of the line.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod)]
pub struct Beam {
    /// The output is on. The rest has no meaning otherwise, but for the
    /// number of frames.
    #[id(1)]
    running: bool,
    #[id(2)]
    timing: Timing,
    #[id(3)]
    line: u16,
    /// The pixel that starts at `anchor`: 0, or the first with the present
    /// clock if it changed inside the line.
    #[id(4)]
    column: u16,
    /// Tick at which that pixel starts, rounded down, and what the rounding
    /// left, in parts of a tick. The clock says how many make a tick.
    #[id(5)]
    anchor: u64,
    #[id(6)]
    remainder: u64,
    /// Tick at which the line started.
    #[id(7)]
    origin: u64,
    /// Tick at which the line ends.
    #[id(8)]
    end: u64,
    /// Tick at which the frame started.
    #[id(9)]
    start: u64,
    /// Tick at which the frame before it started. Equal to `start` when
    /// there is none.
    #[id(10)]
    last: u64,
    /// Frames that have ended since power on.
    #[id(11)]
    fields: u64,
}

/// Ticks of a pixel, as numerator and denominator.
const fn period(clock: PixelClock) -> (u64, u64) {
    (
        PippinTimebase::TICKS_PER_SECOND * clock.divider,
        clock.hertz,
    )
}

impl Beam {
    pub(crate) const fn new() -> Self {
        Self {
            running: false,
            timing: Timing {
                pixels: 0,
                lines: 0,
                left: 0,
                right: 0,
                top: 0,
                bottom: 0,
            },
            line: 0,
            column: 0,
            anchor: 0,
            remainder: 0,
            origin: 0,
            end: 0,
            start: 0,
            last: 0,
            fields: 0,
        }
    }

    /// Whether the output is on.
    #[must_use]
    pub const fn is_running(&self) -> bool {
        self.running
    }

    /// The frame that runs.
    #[must_use]
    pub const fn timing(&self) -> &Timing {
        &self.timing
    }

    #[must_use]
    pub const fn line(&self) -> u16 {
        self.line
    }

    /// Frames that have ended since power on.
    #[must_use]
    pub const fn fields(&self) -> u64 {
        self.fields
    }

    /// Whether the raster is in a line without a picture. It is not while the
    /// output is off.
    #[must_use]
    pub const fn in_vertical_blank(&self) -> bool {
        self.running && !self.timing.shows(self.line)
    }

    /// First tick of the line and the first after it.
    pub(crate) const fn line_ticks(&self) -> (u64, u64) {
        (self.origin, self.end)
    }

    /// First tick of the last frame that ended and the first after it.
    pub(crate) fn last_frame(&self) -> Option<(u64, u64)> {
        (self.last != self.start).then_some((self.last, self.start))
    }

    pub(crate) const fn line_ends_by(&self, now: u64) -> bool {
        self.running && self.end <= now
    }

    /// Ticks and parts from the anchor to the end of the line.
    fn rest(&self, clock: PixelClock) -> (u64, u64) {
        let (ticks, parts) = period(clock);
        let left = u64::from(self.timing.pixels - self.column);
        let total = left * ticks + self.remainder;
        (total / parts, total % parts)
    }

    /// Passes the end of the line.
    pub(crate) fn next_line(&mut self, clock: PixelClock) {
        (_, self.remainder) = self.rest(clock);
        self.anchor = self.end;
        self.column = 0;
        self.origin = self.end;
        self.line += 1;
        if self.line == self.timing.lines {
            self.line = 0;
            self.fields += 1;
            self.last = self.start;
            self.start = self.end;
        }
        self.end = self.anchor + self.rest(clock).0;
    }

    /// Follows a write of the control register at tick `now`. Returns whether
    /// the picture starts or stops there. The frame that is cut short does
    /// not count, and the one that ended last is forgotten.
    pub(crate) fn program(&mut self, now: u64, timing: Option<Timing>, clock: PixelClock) -> bool {
        let present = self.running.then_some(self.timing);
        if present == timing {
            return false;
        }
        *self = Self {
            fields: self.fields,
            ..Self::new()
        };
        if let Some(timing) = timing {
            self.running = true;
            self.timing = timing;
            (self.anchor, self.origin) = (now, now);
            (self.start, self.last) = (now, now);
            self.end = now + self.rest(clock).0;
        }
        true
    }

    /// Changes the pixel clock at tick `now`, which is inside the line. The
    /// new one starts at the next pixel edge, without a remainder.
    pub(crate) fn retime(&mut self, now: u64, before: PixelClock, after: PixelClock) {
        if !self.running {
            return;
        }
        let (ticks, parts) = period(before);
        let passed = (now.saturating_sub(self.anchor) * parts).saturating_sub(self.remainder);
        let pixels = passed.div_ceil(ticks);
        self.anchor += (pixels * ticks + self.remainder) / parts;
        self.column += pixels as u16;
        self.remainder = 0;
        self.end = self.anchor + self.rest(after).0;
    }

    /// The tick at which the frame ends if nothing changes.
    pub(crate) fn frame_end(&self, clock: PixelClock) -> Option<u64> {
        if !self.running {
            return None;
        }
        let (ticks, parts) = period(clock);
        let pixels = u32::from(self.timing.pixels);
        let lines = u32::from(self.timing.lines - 1 - self.line);
        let left = pixels - u32::from(self.column) + lines * pixels;
        let total = u128::from(left) * u128::from(ticks) + u128::from(self.remainder);
        let ticks = u64::try_from(total / u128::from(parts)).ok()?;
        self.anchor.checked_add(ticks)
    }

    /// Whether a raster can be here at tick `now`. The caller has checked the
    /// clock.
    pub(crate) fn is_valid(&self, now: u64, clock: PixelClock) -> bool {
        // A frame is longer than a tick.
        if self.fields > now {
            return false;
        }
        if !self.running {
            let off = Self {
                fields: self.fields,
                ..Self::new()
            };
            return *self == off;
        }
        self.timing.is_valid()
            && self.line < self.timing.lines
            && self.column <= self.timing.pixels
            && self.remainder < period(clock).1
            && self.last <= self.start
            && (self.fields != 0 || self.last == self.start)
            && self.start <= self.origin
            && self.origin <= now
            && self.origin <= self.anchor
            && self.anchor.checked_add(self.rest(clock).0) == Some(self.end)
            && self.origin < self.end
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const VGA: Timing = Timing {
        pixels: 800,
        lines: 525,
        left: 144,
        right: 784,
        top: 35,
        bottom: 515,
    };

    fn started(at: u64, clock: PixelClock) -> Beam {
        let mut beam = Beam::new();
        assert!(beam.program(at, Some(VGA), clock));
        beam
    }

    /// ADR-0058, acceptance tests: the exact number of pixels in a second,
    /// whatever the cuts.
    #[test]
    fn a_second_has_every_pixel_of_its_clock() {
        for (hertz, divider) in [(31_334_400, 1), (700_000_000, 28), (1_260_000_000, 4_032)] {
            let clock = PixelClock { hertz, divider };
            let mut beam = started(5, clock);
            let candidate = beam.frame_end(clock).unwrap();
            let end = 5 + PippinTimebase::TICKS_PER_SECOND;
            let mut lines = 0_u64;
            while beam.line_ends_by(end) {
                beam.next_line(clock);
                lines += 1;
                if lines == 525 {
                    assert_eq!(beam.last_frame(), Some((5, candidate)));
                    assert_eq!(beam.fields(), 1);
                }
                assert!(beam.is_valid(beam.origin, clock));
            }
            assert_eq!(lines, hertz / divider / 800);
            assert_eq!(beam.fields(), lines / 525);
        }
    }

    #[test]
    fn a_new_clock_starts_at_the_next_pixel() {
        // Neither pixel is a whole number of ticks.
        let slow = PixelClock {
            hertz: 14_692_579,
            divider: 1,
        };
        let fast = PixelClock {
            hertz: slow.hertz * 2,
            divider: 1,
        };
        let (ticks, parts) = period(slow);
        for now in [0, 1, 660, 661, 7_000, 500_000] {
            let mut beam = started(0, slow);
            beam.retime(now, slow, fast);
            let pixels = u64::from(beam.column);
            assert!(pixels * ticks >= now * parts);
            assert!(pixels == 0 || (pixels - 1) * ticks < now * parts);
            assert_eq!(beam.anchor, pixels * ticks / parts);
            let left = (800 - pixels) * period(fast).0 / period(fast).1;
            assert_eq!(beam.end, beam.anchor + left);
            assert!(beam.is_valid(now, fast));
        }
    }

    #[test]
    fn a_count_of_frames_that_cannot_be_is_refused() {
        let clock = PixelClock {
            hertz: 31_334_400,
            divider: 1,
        };
        let beam = started(10, clock);
        assert!(beam.is_valid(10, clock));
        // A frame before this one without a count, and more frames than ticks.
        assert!(!Beam { last: 5, ..beam }.is_valid(10, clock));
        let fields = u64::MAX;
        assert!(!Beam { fields, ..beam }.is_valid(10, clock));
        let off = Beam::new();
        assert!(off.is_valid(0, clock));
        assert!(!Beam { fields, ..off }.is_valid(10, clock));
    }

    #[test]
    fn the_same_frame_goes_on() {
        let clock = PixelClock {
            hertz: 31_334_400,
            divider: 1,
        };
        let mut beam = started(0, clock);
        beam.next_line(clock);
        let before = beam;
        assert!(!beam.program(400_000, Some(VGA), clock));
        assert_eq!(beam, before);
        let taller = Timing { lines: 600, ..VGA };
        assert!(beam.program(400_000, Some(taller), clock));
        assert_eq!((beam.line, beam.start), (0, 400_000));
        assert!(beam.program(500_000, None, clock) && !beam.in_vertical_blank());
        assert_eq!(beam, Beam::new());
    }
}
