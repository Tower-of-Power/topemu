// SPDX-License-Identifier: MPL-2.0
//! Serial port of the Bandai 2003 in front of the shared Seiko S-3511A clock
//! ([`top_s3511a::S3511a`]).
//!
//! All calendar, register,
//! voltage-detector and interrupt behaviour lives in `top-s3511a`, following
//! the Seiko datasheet. This module owns only the Bandai 2003 serial transport
//! (ports `0xCA`/`0xCB`, byte timing, busy/ready bits) and its observed
//! mapper-level command 9 quirk.
//!
//! ## Register map
//!
//! | Port | Read | Write |
//! |---|---|---|
//! | `0xCA` | bit 7 ready, bit 4 busy, bits 3..0 command | bits 4..0 command |
//! | `0xCB` | byte from the chip | byte for the chip |
//!
//! The commands are [`RtcCommand`]. Writing `0x10 + n` to port `0xCA` sends
//! `0x60 | n` MSB-first to [`S3511a`]; payload bytes transfer LSB-first.
//! The date is seven bytes in the order of [`crate::cart::rtc_field`], BCD
//! except the weekday.
//!
//! ## Behaviour and quirks
//!
//! 1. **Transaction.** A command starts eight bits of command and then the
//!    payload, at one bit per cartridge clock (384 kHz). Ready comes after
//!    every byte and at the end. The next byte moves only after port `0xCB`
//!    was written or read, and that access clears ready. The first byte to
//!    send is taken from the port when the command has gone out \[1].
//!    `single-source (WSdev)`; that nothing pauses between two bytes is
//!    `inferred`.
//! 2. **Invalid commands** end the transaction and drop CS; bit 4 then reads
//!    as written \[1]. `single-source (WSdev)`.
//! 3. **No chip.** Every byte reads `0xFF` \[1]. `single-source (WSdev)`.
//! 4. **Command 9.** Reading `0x19` returns two `0xFF` bytes from the idle
//!    line and then writes `0xFFFF` to the alarm register \[2] (U-4384).
//!    Because the S-3511A datasheet does not define a read of the write-only
//!    INT register, this wrapper replays `0x68, 0xFF, 0xFF` when `0x19`
//!    completes. `single-source (WSdev)`.
//! 5. **Time base.** The second is 3 072 000 processor clocks, although the
//!    chip has its own crystal, so a run repeats exactly. `top-s3511a` keeps
//!    the running divider phase continuous across writes and reset (U-3541).
//! 6. **Datasheet divergences from WSdev.** Clearing the `POWER` latch,
//!    exact alarm-byte matching on minute carry, avoiding immediate triggers
//!    on register writes, and interrupt mode-transition clearing follow
//!    `top-s3511a` (datasheet authority). See U-4384.
//!
//! ## Known unknowns
//!
//! - U-3541: divider phase, serial transition timing and mode-change edges
//!   on the S-3511A itself.
//! - U-4381: WonderSwan-side divider bits, divider reset and mode changes
//!   (superseded in part by `top-s3511a` and U-3541).
//! - U-4384: WSdev observations that diverge from the S-3511A datasheet
//!   (`POWER` clear delay, command 9 alarm overwrite, alarm hour bit-6 mask,
//!   immediate trigger on register writes, and mode-transition latch).
//!
//! ## References
//!
//! 1. `WSdev` wiki, "Bandai 2003", <https://ws.nesdev.org/wiki/Bandai_2003>
//! 2. `WSdev` wiki, "Real-Time Clock",
//!    <https://ws.nesdev.org/wiki/Real-Time_Clock>

use core::num::NonZeroU32;

use top_s3511a::BitOrder;
use top_state::Pod;

use crate::cart::RtcCommand;

pub use top_s3511a::S3511a;

/// Processor clocks of a second.
const SECOND: u64 = 3_072_000;
/// Clock grid for a running, battery-backed chip at session start.
pub const CLOCK_RATE: NonZeroU32 = match NonZeroU32::new(3_072_000) {
    Some(rate) => rate,
    None => unreachable!(),
};
/// Processor clocks of a byte on the serial line, eight cartridge clocks.
pub const BYTE_CLOCKS: u64 = 64;

/// A power-on S-3511A clock running on the WonderSwan processor clock grid.
#[must_use]
pub const fn new_clock() -> S3511a {
    S3511a::new(CLOCK_RATE)
}

/// Where a transaction stands. Its command is the one in the port.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Pod)]
#[repr(u8)]
enum Phase {
    #[default]
    Idle = 0,
    /// The command byte goes out.
    Command = 1,
    /// A payload byte moves.
    Payload = 2,
    /// Ready for the program's next access to the data port.
    Program = 3,
}

/// Ports `0xCA` and `0xCB` of the 2003. Times are processor clocks since
/// power-on and never go back.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Pod)]
pub struct Interface {
    /// The chip, if the board has one.
    #[id(1)]
    pub clock: Option<S3511a>,
    /// Command and busy bit.
    #[id(2)]
    command: u8,
    #[id(3)]
    ready: bool,
    #[id(4)]
    data: u8,
    #[id(5)]
    phase: Phase,
    /// When the byte that is moving is complete.
    #[id(6)]
    due: u64,
    #[id(7)]
    position: u8,
    #[id(8)]
    payload: [u8; 7],
    /// Processor clocks reached by the chip.
    #[id(9)]
    now: u64,
}

impl Default for Interface {
    fn default() -> Self {
        Self::POWER_ON
    }
}

impl Interface {
    /// No chip fitted and no transaction.
    pub const POWER_ON: Self = Self {
        clock: None,
        command: 0,
        ready: false,
        data: 0,
        phase: Phase::Idle,
        due: 0,
        position: 0,
        payload: [0; 7],
        now: 0,
    };
}

impl Interface {
    #[must_use]
    pub fn new(clock: Option<S3511a>) -> Self {
        Self {
            clock,
            ..Self::default()
        }
    }

    /// Whether the port can be in this state after [`Self::run`] at `time`.
    #[must_use]
    pub fn valid(&self, time: u64) -> bool {
        let moving = matches!(self.phase, Phase::Command | Phase::Payload);
        let transaction = RtcCommand::from_port(self.command).is_some_and(|command| {
            self.phase == Phase::Command || self.position < command.payload_bytes()
        });
        self.command < 0x20
            && (self.phase == Phase::Idle || transaction)
            && (!moving || self.due > time && self.due - time <= BYTE_CLOCKS)
            && self.now <= time
            && self
                .clock
                .is_none_or(|clock| clock.valid() && clock.ticks_per_second() == SECOND)
    }

    /// Lets the time up to `until` pass.
    pub fn run(&mut self, until: u64) {
        while matches!(self.phase, Phase::Command | Phase::Payload) && self.due <= until {
            let time = self.due;
            self.run_clock(time);
            self.byte_done();
        }
        self.run_clock(until);
    }

    fn run_clock(&mut self, until: u64) {
        let delta = until.saturating_sub(self.now);
        if delta > 0 {
            if let Some(clock) = &mut self.clock {
                clock.advance(delta);
            }
            self.now = until;
        }
    }

    fn byte_done(&mut self) {
        let Some(command) = RtcCommand::from_port(self.command) else {
            self.phase = Phase::Idle;
            return;
        };
        match self.phase {
            Phase::Command => {
                if let Some(clock) = &mut self.clock {
                    clock.set_pins(true, true, true);
                    let wire = 0x60 | (self.command & 0x0F);
                    let _ = clock.transfer_byte(wire, BitOrder::MostSignificantFirst);
                }
                if command.payload_bytes() == 0 {
                    self.finish(command);
                    return;
                }
                if !command.is_read() {
                    self.payload[0] = self.data;
                }
                self.position = 0;
                self.phase = Phase::Payload;
                self.due = self.now + BYTE_CLOCKS;
            }
            Phase::Payload => {
                if command.is_read() {
                    let byte = self.clock.as_mut().map_or(0xFF, |clock| {
                        clock.transfer_byte(0xFF, BitOrder::LeastSignificantFirst)
                    });
                    self.payload[usize::from(self.position)] = byte;
                    self.data = byte;
                } else if let Some(clock) = &mut self.clock {
                    let byte = self.payload[usize::from(self.position)];
                    let _ = clock.transfer_byte(byte, BitOrder::LeastSignificantFirst);
                }
                self.position += 1;
                self.ready = true;
                if self.position == command.payload_bytes() {
                    self.finish(command);
                } else {
                    self.phase = Phase::Program;
                }
            }
            Phase::Idle | Phase::Program => {}
        }
    }

    fn finish(&mut self, command: RtcCommand) {
        if let Some(clock) = &mut self.clock {
            clock.set_pins(false, true, true);
            // WSdev "Real-Time Clock": command 9 reads idle high bytes and
            // overwrites the alarm register with 0xFFFF (U-4384).
            if command == RtcCommand::Nonsense(9) {
                clock.set_pins(true, true, true);
                let _ = clock.transfer_byte(0x68, BitOrder::MostSignificantFirst);
                let _ = clock.transfer_byte(0xFF, BitOrder::LeastSignificantFirst);
                let _ = clock.transfer_byte(0xFF, BitOrder::LeastSignificantFirst);
                clock.set_pins(false, true, true);
            }
        }
        self.command &= 0x0F;
        self.ready = true;
        self.phase = Phase::Idle;
    }

    /// Reads port `0xCA`.
    pub fn read_status(&mut self, time: u64) -> u8 {
        self.run(time);
        self.command | u8::from(self.ready) << 7
    }

    /// Writes port `0xCA`.
    pub fn write_command(&mut self, value: u8, time: u64) {
        self.run(time);
        if let Some(clock) = &mut self.clock {
            clock.set_pins(false, true, true);
        }
        self.command = value & 0x1F;
        self.ready = false;
        self.due = time + BYTE_CLOCKS;
        self.phase = if RtcCommand::from_port(value).is_some() {
            Phase::Command
        } else {
            Phase::Idle
        };
    }

    /// Reads port `0xCB`.
    pub fn read_data(&mut self, time: u64) -> u8 {
        self.run(time);
        self.data_access(true, time);
        self.data
    }

    /// Writes port `0xCB`.
    pub fn write_data(&mut self, value: u8, time: u64) {
        self.run(time);
        self.data = value;
        self.data_access(false, time);
    }

    fn data_access(&mut self, read: bool, time: u64) {
        let direction = RtcCommand::from_port(self.command).map(RtcCommand::is_read);
        match self.phase {
            Phase::Idle => self.ready = false,
            Phase::Program if direction == Some(read) => {
                if !read {
                    self.payload[usize::from(self.position)] = self.data;
                }
                self.ready = false;
                self.due = time + BYTE_CLOCKS;
                self.phase = Phase::Payload;
            }
            _ => {}
        }
    }

    /// Level of the cartridge interrupt at `time`, which [`Self::run`] has
    /// reached.
    #[must_use]
    pub fn interrupt(&self, _time: u64) -> bool {
        self.clock.as_ref().is_some_and(S3511a::int_low)
    }

    /// Port `0xCA` status byte without advancing the clock or changing state.
    #[must_use]
    pub const fn peek_status(&self) -> u8 {
        self.command | ((self.ready as u8) << 7)
    }

    /// Port `0xCB` data latch without advancing the clock or clearing ready.
    #[must_use]
    pub const fn peek_data(&self) -> u8 {
        self.data
    }

    /// Whether a serial RTC transaction is currently in progress.
    #[must_use]
    pub const fn busy(&self) -> bool {
        !matches!(self.phase, Phase::Idle)
    }
}
