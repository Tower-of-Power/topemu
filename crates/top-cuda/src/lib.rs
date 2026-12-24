// SPDX-License-Identifier: MPL-2.0
//! Cuda: the microcontroller that owns the desktop bus, the clock, the
//! parameter memory and the power switch of a Macintosh board.
//!
//! # Used in
//!
//! A library part that knows no machine. The host reaches it through the
//! shift register and three port lines of a 6522; the owner implements
//! [`Board`] to join the lines and to carry the desktop bus and the I²C
//! wires.
//!
//! # Overview
//!
//! The part is a 68HC05 with a program in mask ROM. This model does not run
//! that program. It speaks the protocol at the pins: every bit of a transfer
//! is a clock edge, and packets have the documented contents.
//!
//! One clock of the model is one clock of the processor inside, 2,097,152 Hz
//! ([`CLOCK_HZ`]), half of 128 times the 32,768 Hz crystal (reference \[3]).
//!
//! # Lines
//!
//! All three handshake lines are active low. (Official \[1], reference \[3].)
//!
//! ```text
//! TIP      host to Cuda   transaction in progress
//! BYTEACK  host to Cuda   each change acknowledges one byte
//! TREQ     Cuda to host   Cuda has something to send
//! clock    Cuda to host   shift clock; eight pulses move one byte
//! data     both           most significant bit first
//! ```
//!
//! # Transactions
//!
//! (Official \[1] for the order the host follows; secondary \[2].)
//!
//! ```text
//! command    host lowers TIP with the first byte in the shift register;
//!            Cuda clocks it in; the host changes BYTEACK for each further
//!            byte and raises both lines after the last
//! attention  Cuda lowers TREQ and clocks one meaningless byte
//! response   host lowers TIP; Cuda clocks one byte out, and one more after
//!            each change of BYTEACK; TREQ rises before the last byte; the
//!            host raises both lines; Cuda clocks one meaningless byte
//! sync       host lowers BYTEACK alone; Cuda lowers TREQ and clocks a byte;
//!            the host raises BYTEACK; Cuda raises TREQ and clocks a byte
//! ```
//!
//! # Packets
//!
//! ```text
//! 0  desktop bus   to Cuda:   0, command, data
//!                  from Cuda: 0, status, command, data
//! 1  pseudo        to Cuda:   1, command, parameters
//!                  from Cuda: 1, 0, command, data
//! 2  error         from Cuda: 2, code, type, command
//! 3  tick          from Cuda: 3
//!
//! status  $80 response   $40 from polling   $02 no answer
//!         $01 another device asks for service
//! error   1 packet type   2 command   3 size   4 parameter   5 I²C
//! ```
//!
//! (Official \[1] for types, status and header lengths; reference \[4] for
//! the error codes.)
//!
//! # Pseudo commands
//!
//! ```text
//! $00 warm start: stops polling and ticks     $01 polling on or off
//! $02 read memory (address)                   $03 read clock
//! $07 read parameter memory (address)         $08 write memory (address, data)
//! $09 set clock                               $0A power off
//! $0B set power-up time                       $0C write parameter memory
//! $11 restart                                 $13 file server flag
//! $14 set poll period in milliseconds         $16 read it
//! $19 set device map                          $1A read it
//! $1B one-second mode                         $22 I²C transfer
//! $25 I²C transfer with a register address
//! ```
//!
//! (Official \[1] for the numbers; reference \[4] for the parameters.) `$0D`,
//! `$21`, `$23`, `$24` and `$26` are acknowledged without an effect.
//!
//! # Behaviour and quirks
//!
//! 1. A host that lowers TIP to send while Cuda lowers TREQ sees TREQ low
//!    after the first byte and raises TIP. Cuda then asks for attention
//!    again and sends the same packet from the start. If TIP rises while a
//!    further byte is under way, the end of that byte is the call.
//!    (Official \[1]; the last sentence is assumed, `U-5031`.)
//! 2. The answers to the memory, parameter memory and I²C reads have no end:
//!    TREQ stays low and bytes follow until the host raises TIP. (Official
//!    \[1], reference \[4].)
//! 3. The memory address space has the parameter memory at `$0100` and the
//!    clock at `$00AB` (reference \[3]). The program starts at `$0F00` with an
//!    empty string, a word and the version (reference \[4]); the version here
//!    is [`VERSION`], of the part on the boards in question (reference
//!    \[3]). Everything else reads as zero.
//! 4. The power off and restart commands have no answer. (Reference \[4].)
//! 5. Polling sends Talk register 0 to the device that answered last. When
//!    nobody answers and a device asks for service, the next address in the
//!    device map follows. An empty map allows all addresses
//!    but 0.
//! 6. One-second mode 1 sends the clock, mode 2 a header, mode 3 a tick. The
//!    first packet after a change, a packet after a missed one, and every
//!    fourth carry the clock in every mode. (Reference \[4].)
//! 7. The controller does one thing at a time: a desktop bus transfer delays
//!    everything else by its duration.
//! 8. The clock counts seconds since the start of 1904 (secondary \[2]) in 32
//!    bits, so it starts again from zero in 2040. The owner sets it; the
//!    model never asks for the time of day.
//!
//! # Known unknowns
//!
//! - `U-5031`: times between the handshake lines and the shift clock, the
//!   state after a reset, and the commands without an effect.
//!
//! # References
//!
//! - \[1] Apple, `AppleCuda` driver, `AppleCudaHW.h`, `AppleCudaCommands.h`
//!   and `AppleCuda.cpp`: line and status constants, packet types, commands,
//!   the start-up sequence and the interrupt states.
//! - \[2] Linux 6.6, `drivers/macintosh/via-cuda.c`: line table,
//!   `cuda_init_via`, `cuda_interrupt`, `cuda_get_time`.
//! - \[3] MAME, `src/mame/apple/cuda.cpp`: header comment, clock, `pc_w`.
//! - \[4] `DingusPPC`, `devices/common/viacuda.cpp` and `.h`: error codes,
//!   command parameters, one-second modes, byte times.
//!
//! Research provenance: the behaviour was described from these sources and
//! written new; no code was taken over.
#![no_std]
#![forbid(unsafe_code)]
#![deny(clippy::float_arithmetic)]

#[cfg(test)]
mod tests;

mod command;
mod link;
mod packet;

use top_state::pod_struct;
use top_time::civil::CivilTime;

use link::PHASES;
use packet::SOURCES;

/// Clocks per second.
pub const CLOCK_HZ: u32 = 1 << 21;
/// Version the program reports: major and minor word.
pub const VERSION: [u16; 2] = [0x0002, 0x0028];

/// Desktop bus status: another device asks for service.
pub const STATUS_SERVICE: u8 = 1;
/// Desktop bus status: no device answered.
pub const STATUS_NO_ANSWER: u8 = 1 << 1;
/// Desktop bus status: the data comes from polling.
pub const STATUS_POLLED: u8 = 1 << 6;
/// Desktop bus status: response packet.
pub const STATUS_RESPONSE: u8 = 1 << 7;

/// Converts microseconds into clocks, rounded up.
#[must_use]
pub const fn clocks_from_us(us: u32) -> u32 {
    let clocks = (us as u64 * CLOCK_HZ as u64).div_ceil(1_000_000);
    if clocks > u32::MAX as u64 {
        u32::MAX
    } else {
        #[expect(clippy::cast_possible_truncation, reason = "checked above")]
        let clocks = clocks as u32;
        clocks
    }
}

/// Levels of the lines Cuda drives.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Pins {
    /// Transfer request, active low.
    pub treq: bool,
    /// Shift clock.
    pub clock: bool,
    /// Data line; high when Cuda does not drive it.
    pub data: bool,
}

pod_struct!(Pins {
    1 => treq: bool,
    2 => clock: bool,
    3 => data: bool,
});

/// What a desktop bus transaction brought.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Answer {
    /// Data of the device.
    pub data: [u8; 8],
    /// Valid bytes in `data`; zero when nobody answered.
    pub length: u8,
    /// A device asked for service.
    pub service: bool,
    /// Duration in clocks.
    pub clocks: u32,
}

/// The parts around Cuda.
pub trait Board {
    /// The lines changed. Returns the level of the data line, which the host
    /// drives while it sends.
    fn link(&mut self, pins: Pins) -> bool;
    /// Runs one desktop bus transaction.
    fn desktop_bus(&mut self, command: u8, data: &[u8]) -> Answer;
    /// Start condition and address byte; true when a device acknowledged.
    fn i2c_start(&mut self, address: u8) -> bool;
    /// Sends one byte; true when the device acknowledged.
    fn i2c_write(&mut self, data: u8) -> bool;
    /// Reads one byte and acknowledges it.
    fn i2c_read(&mut self) -> u8;
    /// Stop condition.
    fn i2c_stop(&mut self);
}

/// What the host asked the power switch to do.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Power {
    /// Power off.
    Off,
    /// Reset the machine.
    Restart,
}

/// Lines of the host, active low.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct Host {
    tip: bool,
    byteack: bool,
}

pod_struct!(Host {
    1 => tip: bool,
    2 => byteack: bool,
});

/// State of the byte transfers.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct Link {
    /// One of the constants of `link`.
    phase: u8,
    /// Clocks to the next action; zero while waiting for the host.
    wait: u32,
    /// Next action of a byte: 0 sets the lines, 1 to 16 are clock edges.
    step: u8,
    /// Shift register of this side.
    shift: u8,
    host: Host,
    /// The host line changed (`BYTEACK`) or rose (`TIP`) since the last byte.
    acknowledged: bool,
    ended: bool,
    pins: Pins,
}

pod_struct!(Link {
    1 => phase: u8 => 0..PHASES,
    2 => wait: u32,
    3 => step: u8 => 0..17,
    4 => shift: u8,
    5 => host: Host,
    6 => acknowledged: bool,
    7 => ended: bool,
    8 => pins: Pins,
});

/// The packet that waits for the host or is on its way.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct Reply {
    bytes: [u8; 16],
    length: u8,
    /// Bytes sent, at most 17 (all, and one more of an endless answer).
    sent: u8,
    /// Where an endless answer continues.
    source: u8,
    address: u16,
}

pod_struct!(Reply {
    1 => bytes: [u8; 16],
    2 => length: u8 => 0..17,
    3 => sent: u8 => 0..18,
    4 => source: u8 => 0..SOURCES,
    5 => address: u16,
});

/// Desktop bus polling.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct Polling {
    enabled: bool,
    /// Milliseconds between two polls.
    period: u8,
    /// Clocks to the next poll.
    left: u32,
    /// Address that answered last.
    address: u8,
    map: u16,
}

pod_struct!(Polling {
    1 => enabled: bool,
    2 => period: u8,
    3 => left: u32,
    4 => address: u8 => 0..16,
    5 => map: u16,
});

/// The clock and its packets.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct Seconds {
    now: u32,
    /// Clocks to the next second.
    left: u32,
    alarm: u32,
    mode: u8,
    /// A packet is due.
    due: bool,
    /// The next packet carries the clock in every mode.
    whole: bool,
    /// Times that the host set the clock.
    writes: u64,
}

/// One more than the largest count within a second.
const SECOND_END: u32 = CLOCK_HZ + 1;

pod_struct!(Seconds {
    1 => now: u32,
    2 => left: u32 => 1..SECOND_END,
    3 => alarm: u32,
    4 => mode: u8,
    5 => due: bool,
    6 => whole: bool,
    7 => writes: u64,
});

/// What the battery keeps while the machine is off.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Kept {
    /// The parameter memory.
    pub parameters: [u8; 256],
    /// Seconds since the start of 1904.
    pub seconds: u32,
}

/// Seconds from the start of 1904 to the start of 1970: 66 years with 17
/// leap days.
const EPOCH: u64 = (66 * 365 + 17) * 86_400;

/// Longest packet from the host: two header bytes, an address, one page.
const COMMAND_LIMIT: usize = 260;

/// One Cuda.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Cuda {
    link: Link,
    command: [u8; COMMAND_LIMIT],
    command_length: u16,
    reply: Reply,
    polling: Polling,
    seconds: Seconds,
    parameters: [u8; 256],
    file_server: bool,
    /// 0 nothing, 1 off, 2 restart.
    power: u8,
}

pod_struct!(Cuda {
    1 => link: Link,
    2 => command: [u8; COMMAND_LIMIT],
    3 => command_length: u16 => 0..261,
    4 => reply: Reply,
    5 => polling: Polling,
    6 => seconds: Seconds,
    7 => parameters: [u8; 256],
    8 => file_server: bool,
    9 => power: u8 => 0..3,
});

impl Default for Cuda {
    fn default() -> Self {
        Self::new()
    }
}

impl Cuda {
    /// A part with an empty parameter memory whose clock stands at zero.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            link: Link::new(),
            command: [0; COMMAND_LIMIT],
            command_length: 0,
            reply: Reply::EMPTY,
            polling: Polling {
                enabled: false,
                period: 11,
                left: 0,
                address: 3,
                map: 0,
            },
            seconds: Seconds {
                now: 0,
                left: CLOCK_HZ,
                alarm: 0,
                mode: 0,
                due: false,
                whole: true,
                writes: 0,
            },
            parameters: [0; 256],
            file_server: false,
            power: 0,
        }
    }

    /// The parameter memory, which the battery keeps.
    #[must_use]
    pub const fn parameters(&self) -> &[u8; 256] {
        &self.parameters
    }

    /// Seconds since the start of 1904.
    #[must_use]
    pub const fn seconds(&self) -> u32 {
        self.seconds.now
    }

    /// What the battery keeps.
    #[must_use]
    pub const fn kept(&self) -> Kept {
        Kept {
            parameters: self.parameters,
            seconds: self.seconds.now,
        }
    }

    /// Puts back what the battery kept.
    pub const fn restore(&mut self, kept: &Kept) {
        self.parameters = kept.parameters;
        self.seconds.now = kept.seconds;
    }

    /// Sets the clock to a date (quirk 8).
    #[expect(
        clippy::cast_possible_truncation,
        reason = "the counter has 32 bits and wraps"
    )]
    pub const fn set_date(&mut self, now: CivilTime) {
        self.seconds.now = (now.seconds() + EPOCH) as u32;
    }

    /// Lets the clock go on by whole seconds, as while the machine was off.
    #[expect(
        clippy::cast_possible_truncation,
        reason = "the counter has 32 bits and wraps"
    )]
    pub const fn advance(&mut self, seconds: u64) {
        self.seconds.now = self.seconds.now.wrapping_add(seconds as u32);
    }

    /// Times that the host set the clock. A session tells from it that the
    /// program changed the date (ADR-0069 K3).
    #[must_use]
    pub const fn date_writes(&self) -> u64 {
        self.seconds.writes
    }

    /// The time at which the host wants to be switched on; zero for never.
    #[must_use]
    pub const fn power_up_time(&self) -> u32 {
        self.seconds.alarm
    }

    /// Whether the host wants to start again after a power failure.
    #[must_use]
    pub const fn file_server(&self) -> bool {
        self.file_server
    }

    /// Takes the request to the power switch, if there is one.
    pub const fn take_power(&mut self) -> Option<Power> {
        let power = match self.power {
            1 => Some(Power::Off),
            2 => Some(Power::Restart),
            _ => None,
        };
        self.power = 0;
        power
    }

    /// Forgets the transaction and the settings of the host; the clock and
    /// the parameter memory stay. The owner calls it with the machine reset
    /// and then hands the levels of [`Self::pins`] to its 6522. The owner
    /// also resets its I²C devices, because a read under way gets no stop,
    /// and repeats the lines of the host with [`Self::set_host`], because a
    /// TIP that stays low starts a command only there.
    pub const fn reset(&mut self) {
        let old = *self;
        *self = Self::new();
        self.parameters = old.parameters;
        self.seconds.now = old.seconds.now;
        self.seconds.left = old.seconds.left;
        self.seconds.alarm = old.seconds.alarm;
        self.seconds.writes = old.seconds.writes;
        self.file_server = old.file_server;
        self.power = old.power;
        self.link.host = old.link.host;
    }
}
