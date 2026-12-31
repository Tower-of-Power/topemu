// SPDX-License-Identifier: MPL-2.0
//! NEO-COMA, the communications microcontroller of a linked cartridge
//! (S-NG-MVS quirks 24 to 27, I-NG-LINK2 #1065).
//!
//! # Used in
//!
//! Riding Hero (NGH 006) and League Bowling (NGH 019), whose PROG-HERO boards
//! carry the same production part (K78). Thrash Rally (NGH 038) carries another
//! part (M58) with a different command set, which this module does not model.
//!
//! # Overview
//!
//! The part is a Hitachi HD6301V1 with a mask ROM. The 68000 sends it single
//! command bytes, and it exchanges 14-byte packets with up to three other
//! cartridges over one shared serial wire. [`CommMcu`] is a behavioural model
//! at the pins of that part: what the 68000 reads and writes and what the wire
//! carries, on the microcontroller's own cycle counter. It executes no
//! microcontroller instructions and needs no image of the mask ROM.
//!
//! A single cabinet does not use it. Without a cable the window stays
//! [`crate::cart_link`].
//!
//! # Register / port map
//!
//! ```text
//! 200001  write  latch a command byte (also the low lane of a word write)
//! 200001  read   the answer byte
//! 200000  read   D0  0 = the last command was refused
//!                D1  0 = the last buffer write failed its check
//!                D2  0 = a serial framing error was seen (until command B)
//!                D3  flips once per accepted byte: the completion signal
//!                D4-D7 not driven
//! 200000  write  no effect
//! ```
//!
//! # Commands
//!
//! Outside a transfer the upper nibble selects the command and the lower one
//! is `n`.
//!
//! ```text
//! 0  nothing                         8  answer: count of framing errors
//! 1  become member n (0-3)           9  start again from power-on
//! 2  answer: own member, FF = none   A  as 3
//! 3  write n bytes, then the check   B  clear the framing error
//! 4  read n bytes, then the check    C  5, then write 13 bytes
//! 5  open member n's buffer          D  refused
//! 6  position = the command byte     E  refused
//! 7  answer: mask of members heard   F  refused
//! ```
//!
//! # Behaviour and quirks
//!
//! 1. **Wire.** One bus joins every cartridge: 62,500 baud, one start bit, eight
//!    data bits with the least significant first, one stop bit, idle high. Each
//!    cartridge has an RS-485 driver that the program enables for its own bytes
//!    and a receiver that is always on, so a sender hears itself.
//!    `single-source (wiki)` for the wiring and speed, `single-source
//!    (disassembly)` for the driver enable. \[1]\[2]
//! 2. **Clock.** 62,500 baud is one bit per 16 E cycles, which makes E 1 MHz.
//!    `derived`. On an AES the same division of its faster crystal gives about
//!    62,937 baud. That this clock comes from the cartridge connector and not from
//!    a crystal is an assumption (U-2427).
//! 3. **Buffers.** The part holds one 13-byte buffer per member. The own buffer
//!    is written by the 68000, the others by packets. `single-source
//!    (disassembly)`. \[2]
//! 4. **Write transfer.** Each byte is stored at the position and answered with
//!    the byte that stood one position further. The byte after the last must be
//!    the complement of the last. Then the 13 bytes become the own buffer and
//!    are due for sending. A wrong check, or no member chosen, sets the write
//!    failure and drops the data. After command C the bytes that come back are
//!    therefore the other member's buffer, and the answer to the check is the
//!    complement of its last byte. `single-source (disassembly)`; it matches the
//!    68000 side measured in #1064. \[2]\[3]
//! 5. **Read transfer.** As a write that stores nothing and has no check of its
//!    own: any byte steps it. `single-source (disassembly)`. \[2]
//! 6. **Answer byte.** Commands 0, 1, 3, 4, 5, 6, A, B and C and refusals leave
//!    the previous answer standing. `single-source (disassembly)`. \[2]
//! 7. **Packet.** The member number, then its 13-byte buffer. A sender puts a
//!    byte on the wire only after it heard its previous one, and then waits a
//!    fixed number of program passes. `single-source (disassembly)`. \[2]
//! 8. **Turns.** Members send in ascending order, and only with fresh data. A
//!    received packet makes the turn the one after its sender. Forty passes of
//!    silence hand the turn on; ten missed turns take a member out of the mask
//!    of command 7. `single-source (disassembly)`. \[2]
//! 9. **Interrupted packet.** Silence resets the position but not the packet in
//!    progress: it is sent again from its first byte, whoever's turn it is, but
//!    not before some byte was heard since the last one sent. A framing error
//!    drops it. `single-source (disassembly)`. \[2]
//! 10. **Slot select.** On a multi-slot board the program idles while its slot
//!     is not selected. It keeps the chosen member and the buffers, and forgets
//!     the transfer, the packet in progress and data that was due.
//!     `single-source (disassembly)`. \[2]
//! 11. **Command 6.** The whole command byte becomes the position, 96 to 111, not
//!     its lower nibble. All of them lie outside the work area, so the command
//!     has no known use. `single-source (disassembly)`. \[2]
//!
//! # Approximations
//!
//! - A pass of the program acts in one cycle and is then followed by its length.
//!   [`PASS_CYCLES`] and the costs beside it are counted by hand from the listing
//!   and rounded, not measured.
//! - Transfer positions past the 14-byte work area read `FF` and drop writes.
//!   Commands 3, 4 and 6 can reach there; the measured games do not. What the
//!   real part reads there is not known.
//! - A cable that nobody drives reads high, and one cartridge that drives low wins
//!   over one that drives high.
//!
//! # Known unknowns
//!
//! - `U-2427`: exact pass lengths, the source of the clock and collisions
//! - `U-2429`: neither production ROM is dumped. The listing is of the program in a
//!   prototype Riding Hero cartridge and may differ from the K78 part.
//!
//! # References
//!
//! 1. `NeoGeo` Development Wiki, `HD6301V1` (revision of 2019-03-02) and
//!    `Multiplayer`: pins, port use, bus, connectors, speed and framing.
//! 2. `neogeodev/COM-HD6301@716d3e79:RHCOM.ASM`: annotated listing of the
//!    prototype program (`:58-101` start-up, `:102-124` slot selection, `:126-255`
//!    68000 byte and transfers, `:262-358` reception, `:359-391` silence,
//!    `:392-471` transmission, `:473-676` commands and interrupts).
//! 3. S-NG-MVS ([`crate::mvs`]) quirks 25 and 26 and reference 15: the 68000 side
//!    traced in #1064.
//!
//! Provenance. The listing was read to write the description above, under
//! `docs/process/CLEAN-ROOM.md`. No code, name or comment of it is used here, and
//! the repository holds no part of the image.

use top_state::{pod_enum, pod_struct};

/// Revision of the behaviour of [`CommMcu`], part of a linked machine's law.
/// Raise it with every change that can move a byte or an edge.
pub const REVISION: u32 = 1;
/// Cartridges that one cable can join.
pub const MEMBERS: usize = 4;
/// Bytes of one member's buffer.
pub const PAYLOAD: usize = 13;
/// Master clocks of the console per E cycle: 24 MHz to 1 MHz (quirk 2).
pub const MASTER_PER_CYCLE: u64 = 24;
/// E cycles of one bit on the wire (quirk 1).
pub const BIT_CYCLES: u64 = 16;
/// E cycles of a program pass that finds nothing to do.
pub const PASS_CYCLES: u64 = 80;

/// The member number before command 1, and the answer that reports it.
const NOBODY: u8 = 0xff;
/// A packet: the member number and its buffer.
const PACKET: u8 = 14;
/// Extra E cycles of a pass that handles a 68000 byte.
const COMMAND_CYCLES: u64 = 70;
/// Extra E cycles of a pass that copies a buffer.
const COPY_CYCLES: u64 = 90;
/// E cycles from reset to the first pass.
const POWER_ON_CYCLES: u64 = 1_250;
/// E cycles from command 9 to the first pass.
const RESTART_CYCLES: u64 = 2_400;
/// Passes between a byte that was heard and the next one of a packet.
const GAP_PASSES: u8 = 15;
/// Passes of silence that end a turn.
const SILENCE_PASSES: u8 = 40;
/// Missed turns after which a member counts as gone.
const MISSED_TURNS: u8 = 10;
/// Bits of a serial byte with its start and stop bit.
const FRAME_BITS: u8 = 10;

/// Conditions behind the status byte. The pins carry their complement.
const REFUSED: u8 = 1;
const WRITE_FAILED: u8 = 2;
const FRAMING: u8 = 4;
const ACCEPTED: u8 = 8;

/// What the next 68000 byte means.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Transfer {
    /// A command.
    Closed = 0,
    Write = 1,
    Read = 2,
}

pod_enum!(Transfer: u8 { Closed = 0, Write = 1, Read = 2 });

/// The serial unit: one holding register and a shifter each way.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct Serial {
    holding: Option<u8>,
    /// Frame bits still to send, the one on the pin lowest.
    shifter: u16,
    bits: u8,
    /// The line was high since the last frame, so a low level starts one.
    armed: bool,
    /// Next bit to sample: 0 is none, 1 the start bit, 10 the stop bit.
    sample: u8,
    /// Cycle of that sample. Zero without one.
    due: u64,
    data: u8,
}

pod_struct!(Serial {
    1 => holding: Option<u8>,
    2 => shifter: u16,
    3 => bits: u8,
    4 => armed: bool,
    5 => sample: u8,
    6 => due: u64,
    7 => data: u8,
});

impl Serial {
    const IDLE: Self = Self {
        holding: None,
        shifter: 0,
        bits: 0,
        armed: false,
        sample: 0,
        due: 0,
        data: 0,
    };

    const fn sending(&self) -> bool {
        self.bits != 0 || self.holding.is_some()
    }

    const fn output(&self) -> bool {
        self.bits == 0 || self.shifter & 1 != 0
    }

    /// A bit boundary of the transmitter.
    fn shift(&mut self) {
        if self.bits != 0 {
            self.bits -= 1;
            self.shifter >>= 1;
        }
        if self.bits != 0 {
            return;
        }
        if let Some(byte) = self.holding.take() {
            self.shifter = (1 << 9) | (u16::from(byte) << 1);
            self.bits = FRAME_BITS;
        }
    }

    /// Whether [`Self::watch`] would act on this level.
    const fn notices(&self, line: bool) -> bool {
        self.sample == 0 && self.armed != line
    }

    /// Look for a start bit between frames.
    fn watch(&mut self, line: bool, at: u64) {
        if !self.notices(line) {
            return;
        }
        self.armed = line;
        if !line {
            self.sample = 1;
            self.due = at + BIT_CYCLES / 2;
        }
    }

    /// Take one sample. Returns the byte and whether its stop bit was high.
    fn take_sample(&mut self, line: bool) -> Option<(u8, bool)> {
        let stop = self.sample == FRAME_BITS;
        if stop || self.sample == 1 && line {
            let data = self.data;
            self.sample = 0;
            self.due = 0;
            self.data = 0;
            return stop.then_some((data, line));
        }
        if self.sample != 1 {
            self.data = (self.data >> 1) | (u8::from(line) << 7);
        }
        self.sample += 1;
        self.due += BIT_CYCLES;
        None
    }

    const fn valid(&self, clock: u64) -> bool {
        self.bits <= FRAME_BITS
            && self.shifter >> self.bits == 0
            && self.sample <= FRAME_BITS
            && if self.sample == 0 {
                self.due == 0 && self.data == 0
            } else {
                !self.armed && self.due >= clock && self.due - clock <= BIT_CYCLES
            }
    }
}

/// What the program keeps between passes. Start-up clears all of it.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct Program {
    /// Conditions behind the status pins.
    flags: u8,
    /// RS-485 driver enable.
    driving: bool,
    /// The byte of the 68000 that the next pass takes.
    command: Option<u8>,
    transfer: Transfer,
    position: u8,
    length: u8,
    /// Bytes under transfer. A buffer opens at offset 1.
    work: [u8; 14],
    member: u8,
    heard: u8,
    missed: [u8; MEMBERS],
    buffers: [[u8; PAYLOAD]; MEMBERS],
    /// Members whose buffer the 68000 wrote since it was last sent.
    fresh: [bool; MEMBERS],
    turn: u8,
    /// Passes since the last serial byte or silence.
    quiet: u8,
    /// The serial byte that the next pass takes, and whether it was framed.
    arrived: Option<u8>,
    framed: bool,
    received: [u8; 14],
    received_len: u8,
    /// A byte was heard since the last one was sent.
    echoed: bool,
    /// The packet in progress: its member, its data and the bytes sent.
    sender: u8,
    outgoing: [u8; PAYLOAD],
    sent: u8,
    framing_errors: u8,
}

pod_struct!(Program {
    1 => flags: u8,
    2 => driving: bool,
    3 => command: Option<u8>,
    4 => transfer: Transfer,
    5 => position: u8,
    6 => length: u8,
    7 => work: [u8; 14],
    8 => member: u8,
    9 => heard: u8,
    10 => missed: [u8; MEMBERS],
    11 => buffers: [[u8; PAYLOAD]; MEMBERS],
    12 => fresh: [bool; MEMBERS],
    13 => turn: u8,
    14 => quiet: u8,
    15 => arrived: Option<u8>,
    16 => framed: bool,
    17 => received: [u8; 14],
    18 => received_len: u8,
    19 => echoed: bool,
    20 => sender: u8,
    21 => outgoing: [u8; PAYLOAD],
    22 => sent: u8,
    23 => framing_errors: u8,
});

impl Program {
    const START: Self = Self {
        flags: 0,
        driving: false,
        command: None,
        transfer: Transfer::Closed,
        position: 0,
        length: 0,
        work: [0; 14],
        member: NOBODY,
        heard: 0,
        missed: [0; MEMBERS],
        buffers: [[0; PAYLOAD]; MEMBERS],
        fresh: [false; MEMBERS],
        turn: 0,
        quiet: 0,
        arrived: None,
        framed: false,
        received: [0; 14],
        received_len: 0,
        echoed: false,
        sender: NOBODY,
        outgoing: [0; PAYLOAD],
        sent: 0,
        framing_errors: 0,
    };

    fn flag(&mut self, flag: u8, on: bool) {
        self.flags &= !flag;
        if on {
            self.flags |= flag;
        }
    }

    fn work_at(&self, position: u8) -> u8 {
        self.work
            .get(usize::from(position))
            .copied()
            .unwrap_or(0xff)
    }

    /// Quirk 10: what a deselected slot forgets.
    fn park(&mut self) {
        *self = Self {
            work: self.work,
            member: self.member,
            heard: self.heard,
            missed: self.missed,
            buffers: self.buffers,
            turn: self.turn,
            quiet: self.quiet,
            received: self.received,
            outgoing: self.outgoing,
            ..Self::START
        };
    }

    /// Handle a 68000 byte that is not a restart. Returns the extra cycles.
    fn accept(&mut self, byte: u8, answer: &mut u8) -> u64 {
        self.flags ^= ACCEPTED;
        let copied = match self.transfer {
            Transfer::Closed => self.command(byte, answer),
            Transfer::Write => Some(self.write(byte, answer)),
            Transfer::Read => {
                self.read(answer);
                Some(false)
            }
        };
        self.flag(REFUSED, copied.is_none());
        COMMAND_CYCLES + if copied == Some(true) { COPY_CYCLES } else { 0 }
    }

    /// Returns whether a buffer was copied, or `None` for a refusal.
    fn command(&mut self, byte: u8, answer: &mut u8) -> Option<bool> {
        let n = byte & 15;
        match byte >> 4 {
            0 => {}
            1 => {
                if usize::from(n) >= MEMBERS {
                    return None;
                }
                self.heard |= 1 << n;
                self.member = n;
            }
            2 => *answer = self.member,
            3 | 10 => self.open_write(n)?,
            4 => {
                self.transfer = Transfer::Read;
                self.length = n;
            }
            5 => {
                self.open_buffer(n)?;
                return Some(true);
            }
            // Quirk 11: not `n`.
            6 => self.position = byte,
            7 => *answer = self.heard,
            8 => *answer = self.framing_errors,
            11 => self.flag(FRAMING, false),
            12 => {
                if self.member == NOBODY {
                    return None;
                }
                self.open_buffer(n)?;
                self.open_write(13)?;
                return Some(true);
            }
            _ => return None,
        }
        Some(false)
    }

    fn open_write(&mut self, length: u8) -> Option<()> {
        if self.member == NOBODY {
            return None;
        }
        self.transfer = Transfer::Write;
        self.length = length;
        Some(())
    }

    fn open_buffer(&mut self, member: u8) -> Option<()> {
        let buffer = self.buffers.get(usize::from(member))?;
        self.work[1..].copy_from_slice(buffer);
        self.position = 0;
        Some(())
    }

    /// Quirk 4. Returns whether the bytes became the own buffer.
    fn write(&mut self, byte: u8, answer: &mut u8) -> bool {
        if self.position != self.length {
            if let Some(cell) = self.work.get_mut(usize::from(self.position)) {
                *cell = byte;
            }
            self.position = self.position.wrapping_add(1);
            *answer = self.work_at(self.position);
            return false;
        }
        let last = match self.length {
            0 => self.received[PAYLOAD],
            n => self.work_at(n - 1),
        };
        let next = self.work_at(self.length);
        self.transfer = Transfer::Closed;
        self.position = 0;
        *answer = !next;
        let intact = byte == !last;
        if intact {
            if let Some(own) = self.buffers.get_mut(usize::from(self.member)) {
                own.copy_from_slice(&self.work[..PAYLOAD]);
                self.fresh[usize::from(self.member)] = true;
                self.flag(WRITE_FAILED, false);
                return true;
            }
            *answer = next;
        }
        self.flag(WRITE_FAILED, true);
        false
    }

    fn read(&mut self, answer: &mut u8) {
        if self.position == self.length {
            *answer = !self.work_at(self.position);
            self.transfer = Transfer::Closed;
            self.position = 0;
        } else {
            self.position = self.position.wrapping_add(1);
            *answer = self.work_at(self.position);
        }
    }

    /// Handle a byte from the wire. Returns the extra cycles.
    fn receive(&mut self, byte: u8) -> u64 {
        if !self.framed {
            self.received_len = 0;
            self.received[0] = NOBODY;
            self.sent = 0;
            self.sender = NOBODY;
            self.framing_errors = self.framing_errors.wrapping_add(1);
            self.flag(FRAMING, true);
            self.driving = false;
            return 0;
        }
        self.framed = false;
        self.received[usize::from(self.received_len)] = byte;
        self.received_len += 1;
        if self.received_len < PACKET {
            self.echoed = true;
            return 0;
        }
        // The packet is complete. An own packet only confirms the sender.
        self.driving = false;
        self.received_len = 0;
        self.sent = 0;
        self.sender = NOBODY;
        let from = self.received[0] & 3;
        let slot = usize::from(from);
        self.received[0] = NOBODY;
        self.heard |= 1 << from;
        self.missed[slot] = 0;
        if from == self.member {
            return 0;
        }
        self.turn = (from + 1) & 3;
        self.buffers[slot].copy_from_slice(&self.received[1..]);
        COPY_CYCLES
    }

    /// Quirk 8: nobody spoke for a whole turn.
    fn pass_turn(&mut self) {
        let missed = &mut self.missed[usize::from(self.turn)];
        *missed += 1;
        if *missed == MISSED_TURNS {
            *missed = 0;
            self.heard &= !(1 << self.turn);
        }
        self.turn = (self.turn + 1) & 3;
        self.received_len = 0;
        self.sent = 0;
        self.quiet = 0;
        self.driving = false;
    }

    /// Start or continue a packet if the transmitter can take a byte. Returns
    /// the extra cycles.
    fn send(&mut self, serial: &mut Serial) -> u64 {
        if serial.holding.is_some() {
            return 0;
        }
        if self.sender == NOBODY {
            let own = usize::from(self.member);
            if self.fresh.get(own) != Some(&true)
                || self.turn != self.member
                || self.sent != 0
                || self.received_len != 0
            {
                return 0;
            }
            self.outgoing = self.buffers[own];
            self.fresh[own] = false;
            self.sender = self.member;
            self.turn = (self.turn + 1) & 3;
            self.put(serial);
            return COPY_CYCLES;
        }
        if self.echoed && self.quiet >= GAP_PASSES && self.sent != PACKET {
            self.put(serial);
        }
        0
    }

    /// Hand the next byte of the packet to the transmitter.
    fn put(&mut self, serial: &mut Serial) {
        serial.holding = Some(match self.sent {
            0 => self.sender,
            n => self.outgoing[usize::from(n) - 1],
        });
        self.sent += 1;
        self.driving = true;
        self.echoed = false;
    }

    fn valid(&self) -> bool {
        let member = |id: u8| id == NOBODY || usize::from(id) < MEMBERS;
        self.flags < 16
            && self.length < 16
            && member(self.member)
            && member(self.sender)
            && self.heard < 16
            && self.missed.iter().all(|&count| count < MISSED_TURNS)
            && usize::from(self.turn) < MEMBERS
            && self.quiet < SILENCE_PASSES
            && (self.arrived.is_some() || !self.framed)
            && self.received_len < PACKET
            && self.sent <= PACKET
    }
}

/// The communications microcontroller of one cartridge, at its pins.
///
/// All times are its own E cycles since power-on.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct CommMcu {
    /// Cycles that have run.
    clock: u64,
    /// Cycle of the next program pass, or of the end of start-up.
    pass: u64,
    starting: bool,
    /// The answer port. Command 9 leaves it alone.
    answer: u8,
    /// What the other cartridges put on the wire.
    others: bool,
    /// What this cartridge last put on the wire.
    level: bool,
    serial: Serial,
    program: Program,
}

pod_struct!(CommMcu {
    1 => clock: u64,
    2 => pass: u64,
    3 => starting: bool,
    4 => answer: u8,
    5 => others: bool,
    6 => level: bool,
    7 => serial: Serial,
    8 => program: Program,
});

impl CommMcu {
    #[must_use]
    pub const fn power_on() -> Self {
        Self {
            clock: 0,
            pass: POWER_ON_CYCLES,
            starting: true,
            answer: 0xff,
            others: true,
            level: true,
            serial: Serial::IDLE,
            program: Program::START,
        }
    }

    /// The reset line of the board. The wire is released at the next cycle.
    pub const fn reset(&mut self) {
        *self = Self {
            clock: self.clock,
            pass: self.clock + POWER_ON_CYCLES,
            others: self.others,
            level: self.level,
            ..Self::power_on()
        };
    }

    /// Cycles that have run.
    #[must_use]
    pub const fn clock(&self) -> u64 {
        self.clock
    }

    /// Whether a packet of this cartridge is in progress.
    #[must_use]
    pub const fn sending(&self) -> bool {
        self.program.sender != NOBODY
    }

    /// Whether a byte is on its way out of the serial unit.
    #[must_use]
    pub const fn transmitting(&self) -> bool {
        self.serial.sending()
    }

    /// What this cartridge last put on the wire, high when released.
    #[must_use]
    pub const fn level(&self) -> bool {
        self.level
    }

    /// The four driven bits of the status byte.
    #[must_use]
    pub const fn status(&self) -> u8 {
        !self.program.flags & 15
    }

    #[must_use]
    pub const fn answer(&self) -> u8 {
        self.answer
    }

    /// A 68000 write of the command byte. A byte sent during start-up is lost.
    pub const fn write(&mut self, byte: u8) {
        if !self.starting {
            self.program.command = Some(byte);
        }
    }

    /// The level the other cartridges put on the wire from the next cycle on.
    pub const fn set_others(&mut self, high: bool) {
        self.others = high;
    }

    const fn output(&self) -> bool {
        !self.program.driving || self.serial.output()
    }

    const fn line(&self) -> bool {
        self.others && self.output()
    }

    /// The next cycle at which anything can change.
    fn next(&self) -> u64 {
        if self.output() != self.level || self.serial.notices(self.line()) {
            return self.clock;
        }
        let mut next = self.pass;
        if self.serial.sending() {
            next = next.min(self.clock.next_multiple_of(BIT_CYCLES));
        }
        if self.serial.sample != 0 {
            next = next.min(self.serial.due);
        }
        next
    }

    /// Run the cycles before `until`. `selected` is the slot select, stable over
    /// that time. Reports every change of the own level with its cycle, at most
    /// one per cycle.
    pub fn advance(&mut self, until: u64, selected: bool, mut drive: impl FnMut(u64, bool)) {
        loop {
            let at = self.next();
            if at >= until {
                break;
            }
            self.clock = at;
            self.cycle(selected);
            let level = self.output();
            if level != self.level {
                self.level = level;
                drive(at, level);
            }
            self.clock = at + 1;
        }
        self.clock = self.clock.max(until);
    }

    fn cycle(&mut self, selected: bool) {
        let at = self.clock;
        if at % BIT_CYCLES == 0 {
            self.serial.shift();
        }
        self.serial.watch(self.line(), at);
        let sampled = if self.serial.sample != 0 && self.serial.due == at {
            self.serial.take_sample(self.line())
        } else {
            None
        };
        if let Some((byte, framed)) = sampled {
            self.program.arrived = Some(byte);
            self.program.framed = framed;
            self.program.quiet = 0;
        }
        if self.pass == at {
            self.pass = at + self.run_pass(selected);
        }
        self.serial.watch(self.line(), at);
    }

    /// One pass of the main loop. Returns its length.
    fn run_pass(&mut self, selected: bool) -> u64 {
        if self.starting {
            self.starting = false;
            self.program = Program::START;
            return PASS_CYCLES;
        }
        let program = &mut self.program;
        if !selected {
            program.park();
            return PASS_CYCLES;
        }
        let mut cycles = PASS_CYCLES;
        program.quiet += 1;
        if let Some(byte) = program.command.take() {
            if program.transfer == Transfer::Closed && byte >> 4 == 9 {
                program.quiet = 0;
                self.starting = true;
                return RESTART_CYCLES;
            }
            cycles += program.accept(byte, &mut self.answer);
        }
        if let Some(byte) = program.arrived.take() {
            cycles += program.receive(byte);
        }
        if program.quiet >= SILENCE_PASSES {
            program.pass_turn();
        }
        cycles + program.send(&mut self.serial)
    }

    /// Whether a decoded state can occur.
    #[must_use]
    pub fn valid(&self) -> bool {
        self.pass >= self.clock
            && self.pass - self.clock <= RESTART_CYCLES
            && self.serial.valid(self.clock)
            && self.program.valid()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::vec::Vec;

    /// Cartridges on one cable that carries a level in one cycle.
    struct Bus {
        parts: Vec<CommMcu>,
        now: u64,
    }

    impl Bus {
        fn new(count: usize) -> Self {
            let mut bus = Self {
                parts: alloc::vec![CommMcu::power_on(); count],
                now: 0,
            };
            bus.run(2_000);
            bus
        }

        fn run(&mut self, cycles: u64) {
            for _ in 0..cycles {
                let levels: Vec<bool> = self.parts.iter().map(CommMcu::level).collect();
                self.now += 1;
                for (i, part) in self.parts.iter_mut().enumerate() {
                    part.set_others(levels.iter().enumerate().all(|(j, &high)| i == j || high));
                    part.advance(self.now, true, |_, _| {});
                }
            }
        }

        /// Send one byte and wait for its completion signal.
        fn say(&mut self, part: usize, byte: u8) -> u8 {
            let before = self.parts[part].status() & ACCEPTED;
            self.parts[part].write(byte);
            for _ in 0..1_000 {
                self.run(1);
                if self.parts[part].status() & ACCEPTED != before {
                    return self.parts[part].answer();
                }
            }
            panic!("no completion for {byte:02x}");
        }

        /// A whole write transfer after `open`. Returns what came back.
        fn exchange(&mut self, part: usize, open: u8, data: [u8; PAYLOAD]) -> ([u8; 13], u8) {
            self.say(part, open);
            let back = data.map(|byte| self.say(part, byte));
            (back, self.say(part, !data[PAYLOAD - 1]))
        }
    }

    fn payload(seed: u8) -> [u8; PAYLOAD] {
        core::array::from_fn(|i| seed.wrapping_add(u8::try_from(i).unwrap() * 17))
    }

    /// Contract: `single-source (disassembly)`, quirks 4 and 6.
    #[test]
    fn commands_answer_and_refuse_single_source_disassembly() {
        let mut bus = Bus::new(1);
        assert_eq!((bus.parts[0].status(), bus.parts[0].answer()), (15, 0xff));
        assert_eq!(bus.say(0, 0x20), NOBODY);
        for refused in [0x14, 0x31, 0xa5, 0xc0, 0x54, 0xd0, 0xe1, 0xf2] {
            bus.say(0, refused);
            assert_eq!(bus.parts[0].status() & REFUSED, 0, "{refused:02x}");
            bus.say(0, 0);
            assert_ne!(bus.parts[0].status() & REFUSED, 0);
        }
        bus.say(0, 0x12);
        assert_eq!(bus.say(0, 0x20), 2);
        assert_eq!(bus.say(0, 0x70), 1 << 2);
        // A command without an answer leaves the last one standing.
        assert_eq!(bus.say(0, 0x00), 1 << 2);
        assert_eq!(bus.say(0, 0x80), 0);
    }

    #[test]
    fn a_wrong_check_drops_the_buffer() {
        let mut bus = Bus::new(1);
        bus.say(0, 0x11);
        bus.exchange(0, 0xad, payload(3));
        assert_ne!(bus.parts[0].status() & WRITE_FAILED, 0);
        let kept = bus.parts[0].program.buffers[1];
        assert_eq!(kept, payload(3));
        bus.say(0, 0xad);
        for byte in payload(90) {
            bus.say(0, byte);
        }
        bus.say(0, 0);
        assert_eq!(bus.parts[0].status() & WRITE_FAILED, 0);
        assert_eq!(bus.parts[0].program.buffers[1], kept);
    }

    #[test]
    fn restart_forgets_the_member_and_keeps_the_answer() {
        let mut bus = Bus::new(1);
        bus.say(0, 0x13);
        assert_eq!(bus.say(0, 0x20), 3);
        bus.parts[0].write(0x90);
        bus.run(3_000);
        assert_eq!((bus.parts[0].status(), bus.parts[0].answer()), (15, 3));
        assert_eq!(bus.say(0, 0x20), NOBODY);
    }

    /// The pass that takes command 9 can also be the last one of a silence.
    #[test]
    fn a_restart_at_the_end_of_a_silence_is_a_valid_state() {
        let mut bus = Bus::new(1);
        while bus.parts[0].program.quiet != SILENCE_PASSES - 1 {
            bus.run(1);
        }
        bus.parts[0].write(0x90);
        while !bus.parts[0].starting {
            bus.run(1);
        }
        assert!(bus.parts[0].valid());
    }

    /// Contract: `single-source (disassembly)`, quirk 9.
    #[test]
    fn a_packet_without_an_echo_waits_for_any_byte_single_source_disassembly() {
        let mut serial = Serial::IDLE;
        let mut program = Program {
            member: 0,
            fresh: [true, false, false, false],
            ..Program::START
        };
        program.send(&mut serial);
        assert_eq!(serial.holding.take(), Some(0));
        program.pass_turn();
        program.quiet = GAP_PASSES;
        program.send(&mut serial);
        assert_eq!(serial.holding, None);
        program.framed = true;
        program.receive(0x55);
        assert_ne!(program.turn, program.member);
        program.send(&mut serial);
        assert_eq!(serial.holding, Some(0));
    }

    /// Contract: `single-source (disassembly)`, quirk 11.
    #[test]
    fn command_6_takes_the_whole_byte_single_source_disassembly() {
        let mut bus = Bus::new(1);
        bus.say(0, 0x63);
        assert_eq!(bus.parts[0].program.position, 0x63);
    }

    /// Every member's packet reaches every other one, and the answers of the
    /// next write carry it to the 68000.
    #[test]
    fn four_cartridges_exchange_their_buffers() {
        let mut bus = Bus::new(MEMBERS);
        for id in 0..MEMBERS {
            let n = u8::try_from(id).unwrap();
            bus.say(id, 0x10 | n);
            bus.exchange(id, 0xad, payload(n * 50));
        }
        bus.run(110_000);
        for reader in 0..MEMBERS {
            assert_eq!(bus.say(reader, 0x70), 15);
        }
        for reader in 0..MEMBERS {
            for from in (0..MEMBERS).filter(|&from| from != reader) {
                let n = u8::try_from(from).unwrap();
                bus.say(reader, 0x50 | n);
                bus.say(reader, 0x4d);
                let back: [u8; PAYLOAD] = core::array::from_fn(|_| bus.say(reader, 0));
                assert_eq!(back, payload(n * 50));
                assert_eq!(bus.say(reader, 0), !back[PAYLOAD - 1]);
            }
            assert_eq!(bus.parts[reader].status() | ACCEPTED, 15);
            assert_eq!(bus.say(reader, 0x80), 0);
        }
        let (back, check) = bus.exchange(0, 0xc3, payload(9));
        assert_eq!((back, check), (payload(150), !back[PAYLOAD - 1]));
    }

    #[test]
    fn a_silent_member_leaves_the_mask() {
        let mut bus = Bus::new(2);
        for id in 0..2 {
            let n = u8::try_from(id).unwrap();
            bus.say(id, 0x10 | n);
            bus.exchange(id, 0xad, payload(n));
        }
        bus.run(80_000);
        assert_eq!(bus.say(0, 0x70), 3);
        // Ten rounds of four silent turns.
        bus.run(10 * 4 * 40 * PASS_CYCLES + 10_000);
        assert_eq!(bus.say(0, 0x70), 0);
    }

    #[test]
    fn a_line_held_low_is_a_framing_error_until_it_is_cleared() {
        let mut part = CommMcu::power_on();
        part.advance(2_000, true, |_, _| {});
        part.set_others(false);
        part.advance(4_000, true, |_, _| {});
        assert_eq!(part.status() & FRAMING, 0);
        // One error, not one per frame time: the receiver waits for a high line.
        assert_eq!(part.program.framing_errors, 1);
        part.write(0xb0);
        part.advance(5_000, true, |_, _| {});
        assert_ne!(part.status() & FRAMING, 0);
    }

    #[test]
    fn a_deselected_slot_keeps_its_member_and_stays_off_the_wire() {
        let mut bus = Bus::new(1);
        bus.say(0, 0x10);
        bus.exchange(0, 0xad, payload(1));
        let part = &mut bus.parts[0];
        let start = part.clock();
        let mut changes = 0;
        // Until the next pass a packet may still leave.
        part.advance(start + 1_000, false, |_, _| {});
        part.advance(start + 100_000, false, |_, high| {
            changes += u32::from(!high);
        });
        assert_eq!((part.status(), changes, part.level()), (15, 0, true));
        assert_eq!(
            (part.program.member, part.program.buffers[0]),
            (0, payload(1))
        );
    }

    /// The model is a function of cycles, not of how they are cut into calls.
    #[test]
    fn any_cut_gives_the_same_wire() {
        let mut ready = Bus::new(1);
        ready.say(0, 0x10);
        ready.exchange(0, 0xad, payload(7));
        let start = ready.parts[0];
        let end = start.clock() + 60_000;
        let mut whole = (start, Vec::new());
        whole
            .0
            .advance(end, true, |at, high| whole.1.push((at, high)));
        assert!(whole.1.len() > 28);
        assert!(whole.1.is_sorted_by_key(|&(at, _)| at));
        for step in [1, 7, 16, 333] {
            let mut cut = (start, Vec::new());
            while cut.0.clock() < end {
                let until = (cut.0.clock() + step).min(end);
                cut.0
                    .advance(until, true, |at, high| cut.1.push((at, high)));
                assert!(cut.0.valid());
            }
            assert_eq!(cut, whole);
        }
    }

    #[test]
    fn reset_releases_the_wire_at_the_next_cycle() {
        let mut bus = Bus::new(1);
        bus.say(0, 0x10);
        bus.exchange(0, 0xad, payload(0));
        while bus.parts[0].level() {
            bus.run(1);
        }
        let part = &mut bus.parts[0];
        let at = part.clock();
        part.reset();
        assert!(part.valid());
        let mut changes = Vec::new();
        part.advance(at + 5_000, true, |cycle, high| changes.push((cycle, high)));
        assert_eq!(changes, [(at, true)]);
        assert_eq!(part.program.member, NOBODY);
    }
}
