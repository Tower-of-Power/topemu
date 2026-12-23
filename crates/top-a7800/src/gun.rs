// SPDX-License-Identifier: MPL-2.0
//! XG-1 light gun: the trigger wire and the digital optical model of
//! `io.rs` §4 (quirks 12-19, U-1843).
//!
//! The sensor level at dot `d` reports the pixel emitted at dot `d - 56`, so
//! the only state is one lit bit per dot still in flight. The board feeds it
//! from emulated video, whether or not the host captures a picture.

use top_maria::{ACTIVE_DOT, Beam, ColourCode};
use top_state::Pod;

/// Dots from pixel emission to the sensor level: 56 MARIA clocks (quirk 12).
const LATENCY: u32 = 56;
/// The newest dot and the `LATENCY` dots before it.
const HISTORY: u64 = (1 << (LATENCY + 1)) - 1;
/// The sensor sees a pixel strictly inside this radius (quirk 13).
const RADIUS: i32 = 8;

#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod)]
pub struct Gun {
    /// Aim column in the 160-wide picture.
    #[id(1)]
    x: u16,
    /// Aim line, an absolute native beam line.
    #[id(2)]
    y: u16,
    /// Clear while the gun points off screen, as at power-on.
    #[id(3)]
    aimed: bool,
    #[id(4)]
    trigger: bool,
    /// Bit `n` is set when the pixel `n` dots before the newest one was lit
    /// and inside the window.
    #[id(5)]
    history: u64,
    /// The sensor output: true while it sees light and pin 6 is low.
    #[id(6)]
    lit: bool,
}

impl Gun {
    /// A gun just plugged in, before its first host sample.
    pub const COLD: Self = Self {
        // Off screen, for which `input` keeps the aim at zero.
        x: 0,
        y: 0,
        aimed: false,
        trigger: false,
        // No lit pixel is in flight, so the sensor sees no light.
        history: 0,
        lit: false,
    };

    /// Apply a host sample. Pixels already in flight keep the aim they were
    /// emitted under.
    pub fn input(&mut self, x: u16, y: u16, offscreen: bool, trigger: bool) {
        (self.x, self.y) = if offscreen { (0, 0) } else { (x, y) };
        self.aimed = !offscreen;
        self.trigger = trigger;
    }

    /// Pins 1 to 4 in bits 0 to 3. Pin 1 is the trigger, high while pulled;
    /// the rest are open.
    pub fn pins(self) -> u8 {
        0x0e | u8::from(self.trigger)
    }

    /// The pin 6 level, low while the sensor sees light.
    pub const fn pin6_high(self) -> bool {
        !self.lit
    }

    /// Move the sensor output to the current dot edge, before anything reads
    /// it. Returns true when pin 6 changes.
    pub fn settle(&mut self) -> bool {
        let lit = (self.history >> (LATENCY - 1)) & 1 != 0;
        let changed = lit != self.lit;
        self.lit = lit;
        changed
    }

    /// Record the pixel emitted at this dot edge. `shown` is false when the
    /// console is not displaying MARIA's picture.
    pub fn see(&mut self, beam: Beam, code: ColourCode, shown: bool) {
        let column = (i32::from(beam.dot) - i32::from(ACTIVE_DOT)).div_euclid(2);
        let lit = shown && !code.blank && code.dac != 0 && self.window(column, beam.line);
        self.push(lit);
    }

    pub fn see_tia(&mut self, x: u16, line: u16, code: top_bus::av::PixelCode, selected: bool) {
        let column = i32::from(x) - i32::from(top_tia::HBLANK_CLOCKS);
        let lit = selected
            && code.0 & top_bus::av::PixelCode::SOURCE_BLANK == 0
            && code.0 & 0x7f != 0
            && self.window(column, line);
        self.push(lit);
    }

    pub fn repeat(&mut self) {
        self.push(self.history & 1 != 0);
    }

    fn push(&mut self, lit: bool) {
        self.history = ((self.history << 1) | u64::from(lit)) & HISTORY;
    }

    /// Border dots left of the picture have negative columns and count.
    fn window(self, column: i32, line: u16) -> bool {
        let dx = column - i32::from(self.x);
        let dy = i32::from(line) - i32::from(self.y);
        // The bounds first: a far-off aim would overflow the squares.
        self.aimed && dx.abs() < RADIUS && dy.abs() < RADIUS && dx * dx + dy * dy < RADIUS * RADIUS
    }

    /// Whether a saved gun is reachable. Between whole dot edges the output is
    /// the oldest bit in flight.
    pub const fn valid(self) -> bool {
        self.history <= HISTORY
            && self.lit == ((self.history >> LATENCY) != 0)
            && (self.aimed || (self.x == 0 && self.y == 0))
    }
}
