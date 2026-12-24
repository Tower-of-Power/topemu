// SPDX-License-Identifier: MPL-2.0
//! 6522 versatile interface adapter (VIA).
//!
//! # Used in
//!
//! A library chip that knows no board: the owner wires the pins and calls
//! [`Via::clock`] or [`Via::run`] at the rate of the `PHI2` input.
//!
//! # Overview
//!
//! Two 8-bit ports with direction registers and input latches, two control
//! lines per port, a 16-bit timer with a full latch (T1), a 16-bit timer
//! with a low latch that can also count pulses (T2), an 8-bit shift register
//! on `CB1` and `CB2`, and one interrupt output. (Official \[1], \[2].)
//!
//! # Register map
//!
//! Sixteen registers selected by `RS3..RS0`.
//!
//! ```text
//! 0 ORB/IRB  port B data          8 T2C-L  timer 2 (write: low latch)
//! 1 ORA/IRA  port A data          9 T2C-H  timer 2 high (write: start)
//! 2 DDRB     port B direction     A SR     shift register
//! 3 DDRA     port A direction     B ACR    auxiliary control
//! 4 T1C-L    timer 1 (write: low latch)
//! 5 T1C-H    timer 1 high (write: start)
//! 6 T1L-L    timer 1 low latch    C PCR    peripheral control
//! 7 T1L-H    timer 1 high latch   D IFR    interrupt flags
//! F ORA/IRA  as 1, no handshake   E IER    interrupt enable
//!
//! ACR  7 T1 on PB7  6 T1 free-run  5 T2 counts PB6  4-2 shift mode  1 latch B  0 latch A
//! PCR  7-5 CB2 mode  4 CB1 edge  3-1 CA2 mode  0 CA1 edge
//! IFR  7 any  6 T1  5 T2  4 CB1  3 CB2  2 SR  1 CA1  0 CA2
//! IER  7 set/clear, then as IFR
//! ```
//!
//! # Behaviour and quirks
//!
//! 1. A direction bit of 1 makes the pin an output. A read of port A
//!    returns the pin levels. A read of port B returns the output register
//!    for output pins and the pin level for the others. (Official \[1].)
//! 2. With `ACR` bit 7 set, timer 1 drives `PB7` whatever the direction bit
//!    says (official \[1]), and a read of port B returns that level
//!    (reference \[3]).
//! 3. With latching enabled a port read returns the levels at the last
//!    active edge of `CA1` or `CB1`. (Official \[2].) Enabling the latch
//!    takes the present levels. (Reference \[3].)
//! 4. A write to `T1C-H` or `T2C-H` loads the counter, clears the flag and
//!    arms the timer. The counter shows `N` in the next clock, counts to
//!    zero and then to all ones, and the flag rises with all ones: `N + 2`
//!    clocks after the write. (Official \[1] figures 5 and 6, which draw the
//!    interrupt line half a clock earlier.)
//! 5. Timer 1 loads its latch in the clock after all ones, so the free-run
//!    period is `N + 2`. (Official \[1].) It does so in one-shot mode as
//!    well, where only the first time-out raises the flag. (Reference
//!    \[3]; the data sheets say that it goes on counting down.)
//! 6. Timer 1 on `PB7`: a write to `T1C-H` takes the pin low and each
//!    time-out that raises the flag inverts it. (Official \[1].)
//! 7. Timer 2 goes on counting after its time-out and raises the flag only
//!    once per load. (Official \[1].)
//! 8. With `ACR` bit 5 set timer 2 counts falling edges of `PB6`, sampled
//!    once per clock. The flag rises when the counter reaches zero, with the
//!    `N`th edge. (Official \[1] figure 7, \[2]; the reference raises it one
//!    edge later.)
//! 9. In the shift modes clocked by timer 2 its low byte reloads from the
//!    low latch after passing zero, with a period of `N + 2`, and the high
//!    byte counts those passes. (Reference \[3].)
//! 10. The shift register sends bit 7 first and copies it to bit 0; it
//!     receives into bit 0. A new bit leaves at the falling edge of the
//!     shift clock and enters at the rising edge. (Official \[1].)
//! 11. With an internal clock, reading or writing the shift register starts
//!     eight pulses on `CB1`. Mode 4 never stops and never raises the flag.
//!     (Official \[1].) At the `PHI2` rate the first edge comes two clocks
//!     after the access and the others in each clock after it. The flag
//!     rises with the last rising edge when sending and one clock after it
//!     when receiving. (Reference \[3].)
//! 12. With an external clock the shift register never stops; the flag rises
//!     at every eighth bit, in the same instant as the edge: rising when
//!     receiving, falling when sending. An access to the register clears the
//!     flag and restarts the count of eight. (Official \[1] for the count,
//!     reference \[3] for the instant.)
//! 13. In mode 0 `CB1` still shifts bits in, without a flag. (Reference
//!     \[3]; the data sheets call the register disabled.)
//! 14. After a transfer `CB2` keeps the last bit sent for as long as a send
//!     mode is selected. (Official \[2]; \[1] says that `PCR` decides.)
//! 15. `CA1`, `CA2`, `CB1` and `CB2` raise their flags on the edge that
//!     `PCR` selects. The `CB1` flag also answers to the chip's own shift
//!     clock. (Official \[1].)
//! 16. An access to port A clears the flags of `CA1` and `CA2`, one to port
//!     B those of `CB1` and `CB2`; in the two independent input modes the
//!     second flag stays. Register 15 clears nothing and starts no
//!     handshake. (Official \[1].)
//! 17. Handshake output: `CA2` falls at an access to port A and rises at the
//!     active edge of `CA1`; `CB2` does so for writes to port B only. Pulse
//!     output: the line is low for one clock. (Official \[1].)
//! 18. Writing ones to `IFR` clears flags. `IER` sets the written ones when
//!     bit 7 is 1 and clears them when it is 0; it reads with bit 7 set.
//!     (Official \[2]; the preliminary sheet \[1] has bit 7 read as zero.)
//! 19. Reset clears the ports, the control registers, the flags and the
//!     enables. It leaves timers, latches and the shift register alone.
//!     (Official \[2].)
//!
//! # Known unknowns
//!
//! - `U-5028`: where the sources differ (quirks 5, 8, 13 and 14) and what
//!   happens within single clocks around an access.
//!
//! Loads that hold an output pin at the other level are not modelled.
//!
//! # References
//!
//! - \[1] MOS Technology, *MCS6522 Versatile Interface Adapter*,
//!   preliminary data sheet, November 1977.
//! - \[2] Western Design Center, *W65C22 Versatile Interface Adapter* data
//!   sheet, sections 2.1 to 2.14.
//! - \[3] MAME, `src/devices/machine/6522via.cpp`, revision `43299ee9`:
//!   counters 118-300, shift register 520-690, registers 760-1210, control
//!   lines 1230-1370.
//!
//! Research provenance: the manufacturers' sheets first; the reference was
//! read for what they leave open.
#![no_std]
#![forbid(unsafe_code)]
#![deny(clippy::float_arithmetic)]

use top_state::pod_struct;

#[cfg(test)]
mod tests;

mod access;
mod run;

/// Port index of port A.
pub const PORT_A: usize = 0;
/// Port index of port B.
pub const PORT_B: usize = 1;

/// Auxiliary control: port A latching.
pub const ACR_LATCH_A: u8 = 0x01;
/// Auxiliary control: port B latching.
pub const ACR_LATCH_B: u8 = 0x02;
/// Auxiliary control: the three shift mode bits.
pub const ACR_SHIFT: u8 = 0x1C;
/// Auxiliary control: timer 2 counts falling edges of `PB6`.
pub const ACR_T2_PULSES: u8 = 0x20;
/// Auxiliary control: timer 1 runs freely.
pub const ACR_T1_FREE_RUN: u8 = 0x40;
/// Auxiliary control: timer 1 drives `PB7`.
pub const ACR_T1_PB7: u8 = 0x80;

/// Interrupt flag: active edge on `CA2`.
pub const IFR_CA2: u8 = 0x01;
/// Interrupt flag: active edge on `CA1`.
pub const IFR_CA1: u8 = 0x02;
/// Interrupt flag: eight bits shifted.
pub const IFR_SHIFT: u8 = 0x04;
/// Interrupt flag: active edge on `CB2`.
pub const IFR_CB2: u8 = 0x08;
/// Interrupt flag: active edge on `CB1`.
pub const IFR_CB1: u8 = 0x10;
/// Interrupt flag: timer 2 time-out.
pub const IFR_T2: u8 = 0x20;
/// Interrupt flag: timer 1 time-out.
pub const IFR_T1: u8 = 0x40;
/// Read of the flags: an enabled flag is set. Write to the enables: set (1)
/// or clear (0).
pub const IFR_ANY: u8 = 0x80;

/// A register, in select order.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Register {
    /// Port B data.
    PortB,
    /// Port A data, with handshake.
    PortA,
    /// Port B direction.
    DirectionB,
    /// Port A direction.
    DirectionA,
    /// Timer 1 counter low; a write goes to the latch.
    T1CounterLow,
    /// Timer 1 counter high; a write starts the timer.
    T1CounterHigh,
    /// Timer 1 latch low.
    T1LatchLow,
    /// Timer 1 latch high.
    T1LatchHigh,
    /// Timer 2 counter low; a write goes to the latch.
    T2CounterLow,
    /// Timer 2 counter high; a write starts the timer.
    T2CounterHigh,
    /// Shift register.
    Shift,
    /// Auxiliary control.
    Auxiliary,
    /// Peripheral control.
    Peripheral,
    /// Interrupt flags.
    Flags,
    /// Interrupt enables.
    Enables,
    /// Port A data, without handshake.
    PortAQuiet,
}

impl Register {
    /// The register `RS3..RS0` selects; higher bits are ignored.
    #[must_use]
    pub const fn from_select(select: u8) -> Self {
        match select & 0x0F {
            0x0 => Self::PortB,
            0x1 => Self::PortA,
            0x2 => Self::DirectionB,
            0x3 => Self::DirectionA,
            0x4 => Self::T1CounterLow,
            0x5 => Self::T1CounterHigh,
            0x6 => Self::T1LatchLow,
            0x7 => Self::T1LatchHigh,
            0x8 => Self::T2CounterLow,
            0x9 => Self::T2CounterHigh,
            0xA => Self::Shift,
            0xB => Self::Auxiliary,
            0xC => Self::Peripheral,
            0xD => Self::Flags,
            0xE => Self::Enables,
            _ => Self::PortAQuiet,
        }
    }
}

/// What the shift register does (quirks 10 to 13).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ShiftMode {
    /// Mode 0: no transfer.
    Disabled,
    /// Mode 1: receive at the timer 2 rate.
    InTimer,
    /// Mode 2: receive at the clock rate.
    InClock,
    /// Mode 3: receive at the rate of `CB1`.
    InExternal,
    /// Mode 4: send without end at the timer 2 rate.
    OutFreeRun,
    /// Mode 5: send at the timer 2 rate.
    OutTimer,
    /// Mode 6: send at the clock rate.
    OutClock,
    /// Mode 7: send at the rate of `CB1`.
    OutExternal,
}

impl ShiftMode {
    /// The mode that auxiliary control selects.
    #[must_use]
    pub const fn from_control(acr: u8) -> Self {
        match (acr & ACR_SHIFT) >> 2 {
            0 => Self::Disabled,
            1 => Self::InTimer,
            2 => Self::InClock,
            3 => Self::InExternal,
            4 => Self::OutFreeRun,
            5 => Self::OutTimer,
            6 => Self::OutClock,
            _ => Self::OutExternal,
        }
    }

    /// The chip drives `CB1` with the shift clock.
    #[must_use]
    pub const fn drives_clock(self) -> bool {
        !matches!(self, Self::Disabled | Self::InExternal | Self::OutExternal)
    }

    /// The chip drives `CB2` with the shift data.
    #[must_use]
    pub const fn sends(self) -> bool {
        matches!(
            self,
            Self::OutFreeRun | Self::OutTimer | Self::OutClock | Self::OutExternal
        )
    }

    /// Timer 2 gives the shift clock.
    #[must_use]
    pub const fn uses_timer(self) -> bool {
        matches!(self, Self::InTimer | Self::OutFreeRun | Self::OutTimer)
    }

    /// The shift clock follows `PHI2`.
    #[must_use]
    pub const fn uses_clock(self) -> bool {
        matches!(self, Self::InClock | Self::OutClock)
    }
}

/// Levels on the control lines and the two special port B pins. `true` is
/// high.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Lines {
    /// `CA1` and `CB1` as the board drives them.
    pub first: [bool; 2],
    /// `CA2` and `CB2` as the board drives them.
    pub second: [bool; 2],
    /// `CA2` and `CB2` as `PCR` drives them.
    pub output: [bool; 2],
    /// `CA2` and `CB2` go back up at the next clock (quirk 17).
    pub pulse: [bool; 2],
    /// `PB6` as last sampled by timer 2 (quirk 8).
    pub pb6: bool,
    /// Timer 1 output for `PB7` (quirk 6).
    pub pb7: bool,
}

pod_struct!(Lines {
    1 => first: [bool; 2],
    2 => second: [bool; 2],
    3 => output: [bool; 2],
    4 => pulse: [bool; 2],
    5 => pb6: bool,
    6 => pb7: bool,
});

/// One timer. Timer 2 uses only the low byte of the latch.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Timer {
    /// The counter.
    pub counter: u16,
    /// The latch.
    pub latch: u16,
    /// The counter was loaded and stands still for one clock.
    pub hold: bool,
    /// The next count loads from the latch.
    pub reload: bool,
    /// The next time-out raises the flag.
    pub armed: bool,
}

pod_struct!(Timer {
    1 => counter: u16,
    2 => latch: u16,
    3 => hold: bool,
    4 => reload: bool,
    5 => armed: bool,
});

impl Timer {
    const POWER_ON: Self = Self {
        counter: 0xFFFF,
        latch: 0xFFFF,
        hold: false,
        reload: false,
        armed: false,
    };
}

/// The shift register.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Shifter {
    /// The register.
    pub data: u8,
    /// Bits left of the current eight.
    pub bits: u8,
    /// Clocks before the first edge in the modes at the clock rate.
    pub start: u8,
    /// Clocks before the flag rises after a received byte, 0 for none.
    pub flag: u8,
    /// A transfer with an internal clock is in progress.
    pub busy: bool,
    /// Level of the internal shift clock.
    pub clock: bool,
    /// Last bit sent.
    pub output: bool,
}

pod_struct!(Shifter {
    1 => data: u8,
    2 => bits: u8 => 0..9,
    3 => start: u8 => 0..3,
    4 => flag: u8 => 0..2,
    5 => busy: bool,
    6 => clock: bool,
    7 => output: bool,
});

/// One 6522. Two-element arrays are indexed by port, A first.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Via {
    /// Port output registers.
    pub output: [u8; 2],
    /// Port direction registers.
    pub direction: [u8; 2],
    /// Port levels as the board drives them.
    pub input: [u8; 2],
    /// Port levels held at the last active edge (quirk 3).
    pub latched: [u8; 2],
    /// Control lines.
    pub lines: Lines,
    /// Timer 1.
    pub timer1: Timer,
    /// Timer 2.
    pub timer2: Timer,
    /// Shift register.
    pub shifter: Shifter,
    /// Auxiliary control register.
    pub auxiliary: u8,
    /// Peripheral control register.
    pub peripheral: u8,
    /// Interrupt flags, without the summary bit.
    pub flags: u8,
    /// Interrupt enables.
    pub enables: u8,
}

pod_struct!(Via {
    1 => output: [u8; 2],
    2 => direction: [u8; 2],
    3 => input: [u8; 2],
    4 => latched: [u8; 2],
    5 => lines: Lines,
    6 => timer1: Timer,
    7 => timer2: Timer,
    8 => shifter: Shifter,
    9 => auxiliary: u8,
    10 => peripheral: u8,
    11 => flags: u8 => 0..0x80,
    12 => enables: u8 => 0..0x80,
});

impl Default for Via {
    fn default() -> Self {
        Self::new()
    }
}

impl Via {
    /// The chip after power-on and reset, with every input high. The
    /// counters and latches, which reset leaves alone, start at all ones.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            output: [0; 2],
            direction: [0; 2],
            input: [0xFF; 2],
            latched: [0; 2],
            lines: Lines {
                first: [true; 2],
                second: [true; 2],
                output: [true; 2],
                pulse: [false; 2],
                pb6: true,
                pb7: true,
            },
            timer1: Timer::POWER_ON,
            timer2: Timer::POWER_ON,
            shifter: Shifter {
                data: 0,
                bits: 8,
                start: 0,
                flag: 0,
                busy: false,
                clock: true,
                output: true,
            },
            auxiliary: 0,
            peripheral: 0,
            flags: 0,
            enables: 0,
        }
    }

    /// The reset pin (quirk 19).
    pub const fn reset(&mut self) {
        let power_on = Self::new();
        self.output = power_on.output;
        self.direction = power_on.direction;
        self.latched = power_on.latched;
        self.lines.output = power_on.lines.output;
        self.lines.pulse = power_on.lines.pulse;
        self.lines.pb7 = power_on.lines.pb7;
        self.timer1.armed = false;
        self.timer2.armed = false;
        self.timer2.reload = false;
        self.shifter = Shifter {
            data: self.shifter.data,
            ..power_on.shifter
        };
        self.auxiliary = 0;
        self.peripheral = 0;
        self.flags = 0;
        self.enables = 0;
    }

    /// The selected shift mode.
    #[must_use]
    pub const fn shift_mode(&self) -> ShiftMode {
        ShiftMode::from_control(self.auxiliary)
    }

    /// True when the interrupt output is asserted.
    #[must_use]
    pub const fn interrupt(&self) -> bool {
        self.flags & self.enables != 0
    }

    /// The levels on the pins of a port: driven by the chip where it drives
    /// them, by the board elsewhere (quirks 1 and 2).
    #[must_use]
    pub const fn pins(&self, port: usize) -> u8 {
        let port = port & 1;
        let direction = self.direction[port];
        let pins = (self.output[port] & direction) | (self.input[port] & !direction);
        if port == PORT_B && self.auxiliary & ACR_T1_PB7 != 0 {
            (pins & 0x7F) | ((self.lines.pb7 as u8) << 7)
        } else {
            pins
        }
    }

    /// The pins of a port that the chip drives.
    #[must_use]
    pub const fn driven(&self, port: usize) -> u8 {
        let port = port & 1;
        if port == PORT_B && self.auxiliary & ACR_T1_PB7 != 0 {
            self.direction[port] | 0x80
        } else {
            self.direction[port]
        }
    }

    /// The level on `CA2` when the chip drives it.
    #[must_use]
    pub const fn ca2(&self) -> Option<bool> {
        if self.second_is_output(PORT_A) {
            Some(self.lines.output[PORT_A])
        } else {
            None
        }
    }

    /// The shift clock on `CB1` when the chip drives it.
    #[must_use]
    pub const fn cb1(&self) -> Option<bool> {
        if self.shift_mode().drives_clock() {
            Some(self.shifter.clock)
        } else {
            None
        }
    }

    /// The level on `CB2` when the chip drives it: the shift data in a send
    /// mode, else what `PCR` selects.
    #[must_use]
    pub const fn cb2(&self) -> Option<bool> {
        if self.shift_mode().sends() {
            Some(self.shifter.output)
        } else if self.second_is_output(PORT_B) {
            Some(self.lines.output[PORT_B])
        } else {
            None
        }
    }

    /// The board changes the levels of a port.
    pub const fn set_port(&mut self, port: usize, levels: u8) {
        self.input[port & 1] = levels;
    }

    /// The board changes `CA1`.
    pub const fn set_ca1(&mut self, level: bool) {
        if self.lines.first[PORT_A] != level {
            self.lines.first[PORT_A] = level;
            self.first_edge(PORT_A, level);
        }
    }

    /// The board changes `CA2`.
    pub const fn set_ca2(&mut self, level: bool) {
        self.set_second(PORT_A, level);
    }

    /// The board changes `CB1`. While the chip drives the line this only
    /// notes the level.
    pub const fn set_cb1(&mut self, level: bool) {
        if self.lines.first[PORT_B] == level {
            return;
        }
        self.lines.first[PORT_B] = level;
        let mode = self.shift_mode();
        if mode.drives_clock() {
            return;
        }
        self.first_edge(PORT_B, level);
        // Quirks 12 and 13.
        if mode.sends() {
            if !level {
                self.shift_out();
                if self.shifter.bits == 0 {
                    self.flags |= IFR_SHIFT;
                }
            }
        } else if level {
            self.shift_in();
            if self.shifter.bits == 0 && matches!(mode, ShiftMode::InExternal) {
                self.flags |= IFR_SHIFT;
            }
        }
    }

    /// The board changes `CB2`.
    pub const fn set_cb2(&mut self, level: bool) {
        self.set_second(PORT_B, level);
    }

    /// The three mode bits of `CA2` or `CB2` in `PCR`.
    const fn second_mode(&self, port: usize) -> u8 {
        let shift = if port == PORT_A { 1 } else { 5 };
        (self.peripheral >> shift) & 7
    }

    const fn second_is_output(&self, port: usize) -> bool {
        self.second_mode(port) & 4 != 0
    }

    /// An edge on the `CA1` or `CB1` pin (quirks 3, 15 and 17).
    const fn first_edge(&mut self, port: usize, level: bool) {
        let select = if port == PORT_A { 0x01 } else { 0x10 };
        let rising = self.peripheral & select != 0;
        if level != rising {
            return;
        }
        if self.auxiliary & (ACR_LATCH_A << port) != 0 {
            self.latched[port] = self.port_levels(port);
        }
        self.flags |= if port == PORT_A { IFR_CA1 } else { IFR_CB1 };
        if self.second_mode(port) == 4 {
            self.lines.output[port] = true;
        }
    }

    const fn set_second(&mut self, port: usize, level: bool) {
        if self.lines.second[port] == level {
            return;
        }
        self.lines.second[port] = level;
        let mode = self.second_mode(port);
        if mode & 4 == 0 && level == (mode & 2 != 0) {
            self.flags |= if port == PORT_A { IFR_CA2 } else { IFR_CB2 };
        }
    }

    /// What a read sees without latching. The model has no overloaded
    /// outputs, so the pins and the output register agree (quirk 1).
    const fn port_levels(&self, port: usize) -> u8 {
        self.pins(port)
    }

    const fn shift_out(&mut self) {
        self.shifter.output = self.shifter.data & 0x80 != 0;
        self.shifter.data = self.shifter.data.rotate_left(1);
        self.shifter.bits = self.shifter.bits.wrapping_sub(1) & 7;
    }

    const fn shift_in(&mut self) {
        self.shifter.data = (self.shifter.data << 1) | self.lines.second[PORT_B] as u8;
        self.shifter.bits = self.shifter.bits.wrapping_sub(1) & 7;
    }
}
