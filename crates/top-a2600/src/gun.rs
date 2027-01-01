// SPDX-License-Identifier: MPL-2.0
//! XG-1 light gun: the trigger wire and the digital optical model. The Atari
//! 2600 and the Atari 7800 plug in the same gun, so both boards use this
//! module. The specification is §4 (quirks 12-19) of `top-a7800/src/io.rs`.
//! What the 2600 adds is §15 of `io.rs` (U-1843, U-6600).
//!
//! The model counts in dots, the 7.16 MHz clock of the 7800: two dots are one
//! TIA colour clock. The sensor level at dot `d` reports the pixel emitted at
//! dot `d - 56`, so the only state is one lit bit per dot still in flight. The
//! board feeds it from emulated video, whether or not the host captures a
//! picture.

use top_bus::av::PixelCode;
use top_state::Pod;

/// Dots from pixel emission to the sensor level: 56 dots (quirk 12).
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
    /// Aim line, an absolute beam line of the picture chip.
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

/// Blank target for decoding a fitted gun, which overwrites every field.
impl Default for Gun {
    fn default() -> Self {
        Self::COLD
    }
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

    /// Forget the light still in flight, for a board whose picture restarts.
    /// The aim and the trigger belong to the hand and stay.
    pub const fn dark(&mut self) {
        self.history = 0;
        self.lit = false;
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

    /// Record the pixel emitted at this dot edge: the picture `column` and
    /// beam `line` it lands on, and whether it gives light at all.
    pub fn see(&mut self, column: i32, line: u16, lit: bool) {
        let lit = lit && self.window(column, line);
        self.push(lit);
    }

    /// Record a TIA pixel at its first dot. `x` is the clock of the line. The
    /// colour code `$00` and both blanks give no light (quirk 14).
    pub fn see_tia(&mut self, x: u16, line: u16, code: PixelCode, selected: bool) {
        self.see(
            i32::from(x) - i32::from(top_tia::HBLANK_CLOCKS),
            line,
            selected && code.0 & PixelCode::SOURCE_BLANK == 0 && code.0 & 0x7f != 0,
        );
    }

    /// Record the second dot of a pixel that is two dots wide.
    pub fn repeat(&mut self) {
        self.push(self.history & 1 != 0);
    }

    /// Run one whole TIA colour clock, the two dots of one pixel. True when
    /// the sensor saw light, and so pulled pin 6 low, in either dot. Both dots
    /// settle at the start of the clock. No CPU access can tell: the 6507
    /// strobe is the last tick of the third clock of its cycle.
    pub fn colour_clock(&mut self, x: u16, line: u16, code: PixelCode) -> bool {
        self.settle();
        let first = self.lit;
        self.see_tia(x, line, code, true);
        self.settle();
        self.repeat();
        first || self.lit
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

#[cfg(test)]
mod tests {
    use super::*;

    /// The code of COLUBK `$2E`, without its unconnected low bit.
    const LIT: PixelCode = PixelCode(0x2e >> 1);

    /// The clock of the line that emits picture column `column`.
    const fn clock(column: u16) -> u16 {
        top_tia::HBLANK_CLOCKS + column
    }

    /// The first clock of a lit line that pulls pin 6 low, and the first one
    /// after it with the pin high again.
    fn pulse(gun: &mut Gun, line: u16, code: PixelCode) -> Option<(u16, u16)> {
        let mut low = None;
        for x in 0..228 {
            let code = if x < top_tia::HBLANK_CLOCKS {
                PixelCode(PixelCode::SOURCE_BLANK)
            } else {
                code
            };
            let seen = gun.colour_clock(x, line, code);
            assert!(gun.valid(), "clock {x}");
            match low {
                None if seen => low = Some(x),
                Some(first) if !seen => return Some((first, x)),
                _ => {}
            }
        }
        assert_eq!(low, None, "the pulse ends inside the line");
        None
    }

    fn aimed(x: u16, y: u16) -> Gun {
        let mut gun = Gun::COLD;
        gun.input(x, y, false, false);
        gun
    }

    #[test]
    fn the_sensor_answers_28_colour_clocks_after_the_pixel() {
        // On the aim line the disc spans columns 73 to 87.
        let (low, high) = pulse(&mut aimed(80, 100), 100, LIT).unwrap();
        assert_eq!((low, high), (clock(73) + 28, clock(88) + 28));
        // Seven lines away only the middle columns are left.
        let (low, high) = pulse(&mut aimed(80, 100), 107, LIT).unwrap();
        assert_eq!((low, high), (clock(77) + 28, clock(84) + 28));
        assert_eq!(pulse(&mut aimed(80, 100), 108, LIT), None);
    }

    #[test]
    fn black_blank_and_an_aim_off_screen_give_no_light() {
        assert_eq!(pulse(&mut aimed(80, 100), 100, PixelCode(0)), None);
        let blank = PixelCode(PixelCode::SOURCE_BLANK | LIT.0);
        assert_eq!(pulse(&mut aimed(80, 100), 100, blank), None);
        let mut gun = aimed(80, 100);
        gun.input(80, 100, true, true);
        assert_eq!(pulse(&mut gun, 100, LIT), None);
        assert!(gun.valid(), "an off-screen aim is stored as zero");
        assert_eq!(gun.pins(), 0x0f, "the trigger is high while pulled");
    }
}
