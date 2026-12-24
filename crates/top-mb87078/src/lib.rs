// SPDX-License-Identifier: MPL-2.0
//! # MB87078 electronic volume
//!
//! ## Used in
//!
//! Fujitsu FM Towns Marty. Not wired into a machine yet.
//!
//! ## Overview
//!
//! A digitally controlled volume for four analog channels. Each channel is
//! set in steps of 0.5 dB from 0 dB down to −31.5 dB by a 6-bit code, and
//! has three switches: enable, a fixed 0 dB and a fixed −32 dB. The host
//! reaches the part through six data pins D0–D5 and a select input DSEL
//! that chooses between a data register and a control register. Official
//! \[1] p1, p3, p4.
//!
//! The crate gives each channel's gain as a linear integer in Q1.15
//! ([`UNITY`] is 0 dB) and can scale a sample by it.
//!
//! ## Register map
//!
//! DSEL low is [`Register::Data`], DSEL high is [`Register::Control`].
//! Official \[1] p4 "Digital I/O Setting", p6 Figure 1, p7 Figure 2.
//!
//! | Register | D5 | D4 | D3 | D2 | D1 | D0 |
//! |---|---|---|---|---|---|---|
//! | data, write and read | GD5 | GD4 | GD3 | GD2 | GD1 | GD0 |
//! | control, write | ignored | C32 | C0 | EN | DSC2 | DSC1 |
//! | control, read | low (inferred, quirk 5) | C32 | C0 | EN | DSC2 | DSC1 |
//!
//! Channel selection (official \[1] p4 "Channel Setting"):
//!
//! | DSC2 | DSC1 | Channel |
//! |---|---|---|
//! | 0 | 0 | 0 |
//! | 0 | 1 | 1 |
//! | 1 | 0 | 2 |
//! | 1 | 1 | 3 |
//!
//! Gain of a channel (official \[1] p4 "Electrical Volume Setting"; X is
//! don't care):
//!
//! | EN | C0 | C32 | GD5–GD0 | Gain |
//! |---|---|---|---|---|
//! | 0 | X | X | X | off (−∞) |
//! | 1 | 1 | X | X | 0 dB (inferred for C32 = 1, quirk 3) |
//! | 1 | 0 | 1 | X | −32 dB |
//! | 1 | 0 | 0 | `n` | −(63 − `n`) × 0.5 dB |
//!
//! ## Behaviour and quirks
//!
//! 1. **Two-step setting.** A control write stores the channel number and
//!    the three switches in an internal register. The data write that
//!    follows latches the code together with those switches into the
//!    selected channel; until then no gain changes. Read from the caption of
//!    a low-resolution timing figure and the block diagram \[1] p6 Figure 1,
//!    p2. Inferred.
//! 2. **Channels are independent.** A write reaches only the selected
//!    channel. Official \[1] p2.
//! 3. **Priority.** EN = 0 silences the channel whatever the rest says; with
//!    EN = 1, C0 gives 0 dB; with C0 = 0, C32 gives −32 dB; otherwise the
//!    code counts. Official \[1] p4. That C0 wins when C32 is also 1 rests on
//!    a barely legible "don't care" cell. Inferred.
//! 4. **Reset.** The reset input sets every channel to 0 dB: code `111111`,
//!    EN = 1, C0 = 0, C32 = 0. Official \[1] p3 (RESET), p4 footnote. The
//!    internal register and the channel number take channel 0 with the same
//!    switches. Inferred.
//! 5. **Read-back.** A data read returns the latched code of the selected
//!    channel. A control read returns the channel number and the latched
//!    switches of that channel. Official \[1] p4, p7 Figure 2. That the
//!    switches come from the channel latch and not from the internal register
//!    is read from the block diagram \[1] p2: inferred. That D5 reads low
//!    rests on a poorly legible cell (p4) and a flat trace (p7): inferred.
//! 6. **Bits above D5.** The part has no D6 or D7. [`Mb87078::read`] returns
//!    them as 1 and writes ignore them. Inferred.
//! 7. **Gain values.** The linear gain of an attenuation of `a` dB is
//!    10^(−`a`/20). The sheet states the steps in dB \[1] p4; its analog
//!    tolerances (p9) are not modelled. The table holds
//!    32768 × 10^(−`k`/40) for `k` half-dB steps, rounded to the nearest
//!    integer, halves upward. It was computed once with 60-digit decimal
//!    arithmetic and is checked in the tests with exact integer arithmetic.
//! 8. **Scaling a sample.** [`Mb87078::apply`] multiplies by the gain and
//!    divides by [`UNITY`], rounding toward zero so that positive and
//!    negative samples are treated alike. This is a choice of the crate: the
//!    part is analog and rounds nothing.
//! 9. **Not modelled.** The CE, TC, WR and PD pins as signals (a call to
//!    [`Mb87078::write`] or [`Mb87078::read`] is a completed access), the
//!    power-down mode, bus timing and the analog characteristics
//!    \[1] p3, p5, p9–p11.
//!
//! ## Known unknowns
//!
//! - Whether a control write alone changes the gain of the selected channel
//!   (quirk 1).
//! - The C32 cell of the 0 dB row (quirk 3).
//! - Channel number and internal register after reset (quirk 4).
//! - Whether a control read shows the latched switches or the last written
//!   ones, and the level of D5 (quirk 5).
//! - What a system reads on the bus bits above D5 (quirk 6).
//!
//! ## References
//!
//! - \[1] Fujitsu, *MB87078: 6-bit, 4-channel Electronic Volume Controller*,
//!   data sheet, edition 2.

#![no_std]
#![forbid(unsafe_code)]
#![deny(clippy::float_arithmetic)]

#[cfg(test)]
mod tests;

use top_state::{MemBlock, StateError, Stateful, pod_struct};

/// Number of channels.
pub const CHANNELS: usize = 4;

/// The gain of 0 dB: gains are unsigned Q1.15 fractions.
pub const UNITY: u16 = 0x8000;

/// Gain of the −32 dB switch.
pub const MINUS_32_DB: u16 = 823;

/// Gain by data code: code 63 is 0 dB and each step down is −0.5 dB
/// (quirk 7).
pub const GAIN_TABLE: [u16; 64] = [
    872, 924, 978, 1036, 1098, 1163, 1232, 1305, //
    1382, 1464, 1550, 1642, 1740, 1843, 1952, 2068, //
    2190, 2320, 2457, 2603, 2757, 2920, 3093, 3277, //
    3471, 3677, 3894, 4125, 4370, 4629, 4903, 5193, //
    5501, 5827, 6172, 6538, 6925, 7336, 7771, 8231, //
    8719, 9235, 9783, 10362, 10976, 11627, 12315, 13045, //
    13818, 14637, 15504, 16423, 17396, 18427, 19519, 20675, //
    21900, 23198, 24573, 26029, 27571, 29205, 30935, 32768,
];

/// The gain code bits of the data register.
pub const DATA_MASK: u8 = 0x3f;

/// Control register: the channel number, DSC2 and DSC1.
pub const CONTROL_SELECT: u8 = 0x03;
/// Control register: EN, the channel passes signal.
pub const CONTROL_ENABLE: u8 = 0x04;
/// Control register: C0, fixed 0 dB.
pub const CONTROL_ZERO_DB: u8 = 0x08;
/// Control register: C32, fixed −32 dB.
pub const CONTROL_MINUS_32_DB: u8 = 0x10;
/// The three switches of the control register.
pub const CONTROL_SWITCHES: u8 = CONTROL_ENABLE | CONTROL_ZERO_DB | CONTROL_MINUS_32_DB;

/// Value of the bits above D5 on a read (quirk 6).
pub const UNUSED_BITS: u8 = 0xc0;

/// The register that the DSEL input selects.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Register {
    /// The 6-bit gain code (DSEL low).
    Data,
    /// Channel number and switches (DSEL high).
    Control,
}

impl Register {
    /// The register selected by the level of the DSEL input.
    #[must_use]
    pub const fn from_dsel(high: bool) -> Self {
        if high { Self::Control } else { Self::Data }
    }
}

/// One of the four channels.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Channel {
    /// Analog input AI0, output AO0.
    Ch0,
    /// Analog input AI1, output AO1.
    Ch1,
    /// Analog input AI2, output AO2.
    Ch2,
    /// Analog input AI3, output AO3.
    Ch3,
}

impl Channel {
    /// All channels in number order.
    pub const ALL: [Self; CHANNELS] = [Self::Ch0, Self::Ch1, Self::Ch2, Self::Ch3];

    const fn index(self) -> usize {
        match self {
            Self::Ch0 => 0,
            Self::Ch1 => 1,
            Self::Ch2 => 2,
            Self::Ch3 => 3,
        }
    }
}

/// The latches of the part.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct State {
    /// Selected channel, 0–3.
    pub select: u8,
    /// Switches held from the last control write, in control register bits.
    pub held: u8,
    /// Latched gain code of each channel.
    pub code: [u8; CHANNELS],
    /// Latched switches of each channel, in control register bits.
    pub switches: [u8; CHANNELS],
}

pod_struct!(State {
    1 => select: u8 => 0..4,
    2 => held: u8,
    3 => code: [u8; CHANNELS],
    4 => switches: [u8; CHANNELS],
});

impl State {
    /// The state the reset input leaves (quirk 4).
    pub const RESET: Self = Self {
        select: 0,
        held: CONTROL_ENABLE,
        code: [DATA_MASK; CHANNELS],
        switches: [CONTROL_ENABLE; CHANNELS],
    };

    /// Whether the part can hold this state. A machine that embeds the state
    /// calls it when it loads a snapshot.
    #[must_use]
    pub fn valid(&self) -> bool {
        let switches_ok = |bits: &u8| bits & !CONTROL_SWITCHES == 0;
        self.select <= CONTROL_SELECT
            && switches_ok(&self.held)
            && self.switches.iter().all(switches_ok)
            && self.code.iter().all(|code| code & !DATA_MASK == 0)
    }
}

impl Default for State {
    fn default() -> Self {
        Self::RESET
    }
}

/// The electronic volume.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct Mb87078 {
    state: State,
}

impl Mb87078 {
    /// A part that has been reset.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            state: State::RESET,
        }
    }

    /// Pulse the reset input: every channel goes to 0 dB (quirk 4).
    pub fn reset(&mut self) {
        self.state = State::RESET;
    }

    /// Write a register (quirks 1, 2 and 6).
    pub fn write(&mut self, register: Register, value: u8) {
        match register {
            Register::Control => {
                self.state.select = value & CONTROL_SELECT;
                self.state.held = value & CONTROL_SWITCHES;
            }
            Register::Data => {
                let channel = usize::from(self.state.select & CONTROL_SELECT);
                self.state.code[channel] = value & DATA_MASK;
                self.state.switches[channel] = self.state.held;
            }
        }
    }

    /// Read a register of the selected channel (quirks 5 and 6).
    #[must_use]
    pub fn read(&self, register: Register) -> u8 {
        let channel = usize::from(self.state.select & CONTROL_SELECT);
        UNUSED_BITS
            | match register {
                Register::Data => self.state.code[channel],
                Register::Control => self.state.select | self.state.switches[channel],
            }
    }

    /// The linear gain of a channel in Q1.15: 0 is off, [`UNITY`] is 0 dB
    /// (quirk 3).
    #[must_use]
    pub fn gain(&self, channel: Channel) -> u16 {
        let switches = self.state.switches[channel.index()];
        if switches & CONTROL_ENABLE == 0 {
            0
        } else if switches & CONTROL_ZERO_DB != 0 {
            UNITY
        } else if switches & CONTROL_MINUS_32_DB != 0 {
            MINUS_32_DB
        } else {
            GAIN_TABLE[usize::from(self.state.code[channel.index()] & DATA_MASK)]
        }
    }

    /// Scale a sample by the gain of a channel, rounding toward zero
    /// (quirk 8). The result is never larger in magnitude than the sample.
    #[must_use]
    pub fn apply(&self, channel: Channel, sample: i32) -> i32 {
        let scaled = i64::from(sample) * i64::from(self.gain(channel)) / i64::from(UNITY);
        // The gain is at most unity, so the quotient always fits.
        i32::try_from(scaled).unwrap_or(sample)
    }
}

impl Stateful for Mb87078 {
    type Scalars = State;
    type Config = ();
    const CHUNK: [u8; 4] = *b"M878";
    const VERSION: u16 = 1;

    fn config(&self) -> &Self::Config {
        &()
    }

    fn save_scalars(&self, out: &mut Self::Scalars) {
        *out = self.state;
    }

    fn load_scalars(&mut self, source: &Self::Scalars) {
        self.state = *source;
    }

    fn validate(st: &Self::Scalars, (): &Self::Config) -> Result<(), StateError> {
        if st.valid() {
            Ok(())
        } else {
            Err(StateError::InvalidScalar)
        }
    }

    // The part has no memory arrays.
    fn blocks<F: FnMut(&MemBlock)>(&self, _: F) {}
    fn blocks_mut<F: FnMut(&mut MemBlock)>(&mut self, _: F) {}
}
