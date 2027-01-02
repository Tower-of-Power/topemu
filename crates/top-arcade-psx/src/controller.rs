// SPDX-License-Identifier: MPL-2.0
//! Input controller of the Sony ZN motherboards.
//!
//! # Used in
//! - Sony ZN-1 and ZN-2: an NEC `µPD78081` that reports the operator switches,
//!   the analog inputs and the trackballs over serial interface 0.
//!
//! # Overview
//! No dump of its program exists, so that this is a model of the traffic and
//! not of the processor (U-6000). The controller answers like a pad of the
//! console: it pulls the acknowledge line down when a byte is ready, and then
//! the main processor clocks the byte out.
//!
//! # Register / port map
//! A report, lowest bit first \[1]:
//!
//! ```text
//! byte 0     D7..4 bytes that follow, D3..0 operator switches
//! digital    1 byte, never filled in (U-6006)
//! analog     8 bytes, one for each input
//! trackball  6 bytes, four distances of 12 bits, two in three bytes:
//!            a7..0, b11..8 a11..8, b7..0
//! ```
//!
//! # Behaviour and quirks
//! Single-source \[1].
//! 1. 50 µs after the controller is selected, it takes the inputs, builds the
//!    report and pulls the acknowledge line down for 5 µs.
//! 2. It does so again 50 µs after each byte, except after the last one. Only
//!    the first time takes new inputs.
//! 3. The data output changes on the falling edge. Main processor data is
//!    ignored.
//! 4. Analog wins when both kinds are requested. The requests are read when
//!    the report is built.
//! 5. A trackball distance counts from the report before. It wraps at 16 bits
//!    and is cut to 12.
//! 6. Deselecting the controller raises both lines and drops the report. The
//!    next selection starts a new one.
//! 7. A main processor that does not wait for the first acknowledge gets the
//!    old report. Bytes after the end are zero.
//!
//! # Known unknowns
//! U-6000 covers the selection, the two delays and what happens to a byte
//! that is broken off. U-6006 covers the byte after the switches.
//!
//! # References
//! - \[1] MAME 7713cf7196a5f412c206117ce2c0d01320e5379f,
//!   `src/mame/sony/znmcu.cpp:43–140`.

use top_state::pod_struct;

/// Bytes of the longest report.
const LONGEST: usize = 9;
const ANALOG: u8 = 8;
const TRACKBALL: u8 = 6;
const DIGITAL: u8 = 1;

const STOPPED: u8 = 0;
const PREPARING: u8 = 1;
const ACKNOWLEDGING: u8 = 2;

/// The two delays of the controller, in clocks of the caller.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Delays {
    prepare: u32,
    acknowledge: u32,
}

impl Delays {
    /// Delays for a clock of this many hertz, rounded to the nearest clock.
    #[must_use]
    pub const fn at(hertz: u32) -> Self {
        Self {
            prepare: (hertz + 10_000) / 20_000,
            acknowledge: (hertz + 100_000) / 200_000,
        }
    }
}

/// What is wired to the controller, as electric levels.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Panel {
    /// Operator switches 1 to 4 in D3..0. A closed switch reads zero.
    pub switches: u8,
    /// Analog inputs.
    pub analog: [u8; 8],
    /// Positions of the trackballs, two for each.
    pub trackball: [u16; 4],
}

impl Default for Panel {
    /// Open switches and nothing else connected.
    fn default() -> Self {
        Self {
            switches: 0x0f,
            analog: [0xff; 8],
            trackball: [0; 4],
        }
    }
}

/// The kinds of report that the routing register requests.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Requests {
    pub analog: bool,
    pub trackball: bool,
}

/// State of the controller.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct InputController {
    selected: bool,
    output: bool,
    acknowledge: bool,
    bit: u8,
    byte: u8,
    /// Bytes after the first one in this report.
    length: u8,
    phase: u8,
    /// Clocks until the phase ends.
    left: u32,
    report: [u8; LONGEST],
    position: [u16; 4],
}

pod_struct!(InputController {
    1 => selected: bool,
    2 => output: bool,
    3 => acknowledge: bool,
    4 => bit: u8 => 0..8,
    5 => byte: u8 => 0..10,
    6 => length: u8 => 0..9,
    7 => phase: u8 => 0..3,
    8 => left: u32,
    9 => report: [u8; LONGEST],
    10 => position: [u16; 4],
});

impl Default for InputController {
    fn default() -> Self {
        Self::new()
    }
}

impl InputController {
    /// A controller that is not selected and has reported nothing.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            selected: false,
            output: true,
            acknowledge: false,
            bit: 0,
            byte: 0,
            length: 0,
            phase: STOPPED,
            left: 0,
            report: [0; LONGEST],
            position: [0; 4],
        }
    }

    /// Moves the select line. Only a change counts.
    pub const fn select(&mut self, selected: bool, delays: Delays) {
        if self.selected == selected {
            return;
        }
        self.selected = selected;
        if selected {
            self.bit = 0;
            self.byte = 0;
            self.prepare(delays);
        } else {
            self.output = true;
            self.acknowledge = false;
            self.phase = STOPPED;
            self.left = 0;
        }
    }

    const fn prepare(&mut self, delays: Delays) {
        self.phase = PREPARING;
        self.left = delays.prepare;
    }

    /// The clock falls. The rising edge means nothing to the controller.
    pub fn fall(&mut self, delays: Delays) {
        if !self.selected {
            return;
        }
        let byte = if self.byte <= self.length {
            self.report[usize::from(self.byte)]
        } else {
            0
        };
        self.output = (byte >> self.bit) & 1 != 0;
        if self.bit < 7 {
            self.bit += 1;
            return;
        }
        if self.byte < self.length {
            self.prepare(delays);
        }
        self.bit = 0;
        // The place after the longest report stands for all later bytes.
        self.byte = (self.byte + 1).min(ANALOG + 1);
    }

    /// Clocks until the acknowledge line changes, or `None` while nothing
    /// is on its way.
    #[must_use]
    pub const fn wait(&self) -> Option<u32> {
        if self.phase == STOPPED {
            None
        } else {
            Some(self.left)
        }
    }

    /// Lets time pass. A step must not be longer than
    /// [`InputController::wait`].
    pub fn step(&mut self, clocks: u32, delays: Delays, requests: Requests, panel: &Panel) {
        if self.phase == STOPPED {
            return;
        }
        self.left = self.left.saturating_sub(clocks);
        if self.left > 0 {
            return;
        }
        if self.phase == PREPARING {
            if self.byte == 0 {
                self.build(requests, panel);
            }
            self.acknowledge = true;
            self.phase = ACKNOWLEDGING;
            self.left = delays.acknowledge;
        } else {
            self.acknowledge = false;
            self.phase = STOPPED;
        }
    }

    fn build(&mut self, requests: Requests, panel: &Panel) {
        if requests.analog {
            self.length = ANALOG;
            self.report[1..].copy_from_slice(&panel.analog);
        } else if requests.trackball {
            self.length = TRACKBALL;
            let mut moved = [[0; 2]; 4];
            for (axis, distance) in moved.iter_mut().enumerate() {
                let now = panel.trackball[axis];
                *distance = now.wrapping_sub(self.position[axis]).to_le_bytes();
                self.position[axis] = now;
            }
            for ball in 0..2 {
                let [[low_a, high_a], [low_b, high_b]] = [moved[2 * ball], moved[2 * ball + 1]];
                let high = (high_a & 0x0f) | (high_b << 4);
                self.report[1 + 3 * ball..][..3].copy_from_slice(&[low_a, high, low_b]);
            }
        } else {
            self.length = DIGITAL;
        }
        self.report[0] = (self.length << 4) | (panel.switches & 0x0f);
    }

    /// Level of the data output.
    #[must_use]
    pub const fn output(&self) -> bool {
        self.output
    }

    /// Whether the controller pulls the acknowledge line down.
    #[must_use]
    pub const fn acknowledge(&self) -> bool {
        self.acknowledge
    }
}
