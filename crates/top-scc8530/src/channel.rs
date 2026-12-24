// SPDX-License-Identifier: MPL-2.0
//! One channel: registers, receiver, transmitter and external conditions.

use top_state::pod_struct;

use crate::{
    IP_EXTERNAL, IP_RECEIVE, IP_TRANSMIT, RR0_BREAK, RR0_CTS, RR0_DCD, RR0_RX_AVAILABLE,
    RR0_SYNC_HUNT, RR0_TX_EMPTY, RR0_UNDERRUN, RR0_ZERO_COUNT, RR1_ALL_SENT, RR1_END_OF_FRAME,
    RR1_FRAMING, RR1_OVERRUN, RR1_PARITY,
};

/// `WR15` bits that name a condition of `RR0`.
const ENABLES: u8 = RR0_BREAK | RR0_UNDERRUN | RR0_CTS | RR0_SYNC_HUNT | RR0_DCD | RR0_ZERO_COUNT;

/// Transmitter phase: nothing on the line.
pub(crate) const PHASE_IDLE: u8 = 0;
/// Transmitter phase: a character.
pub(crate) const PHASE_DATA: u8 = 1;
/// Transmitter phase: the check sum.
pub(crate) const PHASE_CHECK: u8 = 2;
/// Transmitter phase: an abort sequence.
pub(crate) const PHASE_ABORT: u8 = 3;

/// The receiver.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Receiver {
    /// Characters, oldest first.
    pub data: [u8; 3],
    /// Errors of each character, in the bits of `RR1`.
    pub errors: [u8; 3],
    /// Characters held.
    pub count: u8,
    /// Overrun and parity errors that stay (quirk 8).
    pub latched: u8,
    /// The buffer is locked (quirk 9).
    pub locked: bool,
    /// The next character interrupts in the mode "first character".
    pub armed: bool,
    /// The receiver searches for a sync character.
    pub hunt: bool,
}

pod_struct!(Receiver {
    1 => data: [u8; 3],
    2 => errors: [u8; 3],
    3 => count: u8 => 0..4,
    4 => latched: u8,
    5 => locked: bool,
    6 => armed: bool,
    7 => hunt: bool,
});

/// The transmitter.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Transmitter {
    /// Transmit buffer.
    pub buffer: u8,
    /// The buffer holds a character.
    pub full: bool,
    /// The buffer became empty (quirk 4).
    pub pending: bool,
    /// The underrun bit of `RR0`.
    pub underrun: bool,
    /// What is on the line: 0 nothing, 1 a character, 2 the check sum, 3 an
    /// abort.
    pub phase: u8,
    /// The character on the line.
    pub shift: u8,
    /// Transmit clocks until it has left, zero when nothing is there.
    pub left: u32,
}

pod_struct!(Transmitter {
    1 => buffer: u8,
    2 => full: bool,
    3 => pending: bool,
    4 => underrun: bool,
    5 => phase: u8 => 0..4,
    6 => shift: u8,
    7 => left: u32,
});

/// The external conditions and their latch (quirk 5).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct External {
    /// Active lines, in the bits of `RR0`.
    pub lines: u8,
    /// Conditions when the latch closed.
    pub stored: u8,
    /// The latch is closed.
    pub closed: bool,
    /// A break changed while the latch was closed.
    pub again: bool,
}

pod_struct!(External {
    1 => lines: u8,
    2 => stored: u8,
    3 => closed: bool,
    4 => again: bool,
});

/// The baud rate generator.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct BaudRate {
    /// Clocks until the counter loads the constant.
    pub left: u32,
    /// Output level.
    pub high: bool,
}

pod_struct!(BaudRate {
    1 => left: u32 => 1..0x1_0002,
    2 => high: bool,
});

/// The digital phase-locked loop, as far as it gives a transmit clock.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PhaseLoop {
    /// Running.
    pub enabled: bool,
    /// Clocked by the baud rate generator, else by `RTxC`.
    pub from_baud: bool,
    /// FM mode: 16 clocks per bit, else 32.
    pub fm: bool,
}

pod_struct!(PhaseLoop {
    1 => enabled: bool,
    2 => from_baud: bool,
    3 => fm: bool,
});

/// One channel.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Channel {
    /// Written registers. Those of the whole chip and the buffers have
    /// their own place, and their entries stay zero.
    pub registers: [u8; 16],
    /// Receiver.
    pub receiver: Receiver,
    /// Transmitter.
    pub transmitter: Transmitter,
    /// External conditions.
    pub external: External,
    /// Baud rate generator.
    pub baud: BaudRate,
    /// Phase-locked loop.
    pub phase_loop: PhaseLoop,
}

pod_struct!(Channel {
    1 => registers: [u8; 16],
    2 => receiver: Receiver,
    3 => transmitter: Transmitter,
    4 => external: External,
    5 => baud: BaudRate,
    6 => phase_loop: PhaseLoop,
});

impl Channel {
    pub(crate) const fn new() -> Self {
        let mut channel = Self {
            registers: [0; 16],
            receiver: Receiver {
                data: [0; 3],
                errors: [0; 3],
                count: 0,
                latched: 0,
                locked: false,
                armed: false,
                hunt: false,
            },
            transmitter: Transmitter {
                buffer: 0,
                full: false,
                pending: false,
                underrun: true,
                phase: PHASE_IDLE,
                shift: 0,
                left: 0,
            },
            external: External {
                lines: 0,
                stored: 0,
                closed: false,
                again: false,
            },
            baud: BaudRate {
                left: 1,
                high: false,
            },
            phase_loop: PhaseLoop {
                enabled: false,
                from_baud: false,
                fm: false,
            },
        };
        channel.reset(true);
        channel
    }

    /// A reset of this channel, or of the chip (`hardware`).
    pub(crate) const fn reset(&mut self, hardware: bool) {
        let wr = &mut self.registers;
        wr[0] = 0;
        wr[1] &= 0x24;
        wr[3] &= 0xFE;
        wr[4] |= 0x04;
        wr[5] &= 0x61;
        wr[15] = 0xF8;
        if hardware {
            wr[10] = 0;
            wr[11] = 0x08;
            wr[14] = 0;
        } else {
            wr[10] &= 0x60;
            wr[14] &= 0x03;
        }
        self.receiver.count = 0;
        self.receiver.latched = 0;
        self.receiver.locked = false;
        self.receiver.armed = false;
        self.receiver.hunt = false;
        self.transmitter.full = false;
        self.transmitter.pending = false;
        self.transmitter.underrun = true;
        self.transmitter.phase = PHASE_IDLE;
        self.transmitter.left = 0;
        self.external.closed = false;
        self.external.again = false;
        self.phase_loop = PhaseLoop {
            enabled: false,
            from_baud: false,
            fm: false,
        };
    }

    pub(crate) const fn synchronous(&self) -> bool {
        self.registers[4] & 0x0C == 0
    }

    pub(crate) const fn loops_back(&self) -> bool {
        self.registers[14] & 0x10 != 0
    }

    pub(crate) const fn rts(&self) -> bool {
        // With auto enables the pin waits for the transmitter.
        let waits = self.registers[3] & 0x20 != 0 && !self.synchronous() && !self.all_sent();
        self.registers[5] & 0x02 != 0 || waits
    }

    pub(crate) const fn dtr(&self) -> bool {
        if self.registers[14] & 0x04 != 0 {
            !self.transmitter.full
        } else {
            self.registers[5] & 0x80 != 0
        }
    }

    pub(crate) const fn request(&self) -> bool {
        match self.registers[1] & 0xE0 {
            0xC0 => !self.transmitter.full,
            0xE0 => self.receiver.count > 0 && !self.receiver.locked,
            _ => false,
        }
    }

    const fn all_sent(&self) -> bool {
        !self.transmitter.full && self.transmitter.phase == PHASE_IDLE
    }

    // ----- External conditions -----

    /// The present conditions, in the bits of `RR0`.
    const fn conditions(&self) -> u8 {
        let mut now = self.external.lines & (RR0_CTS | RR0_DCD | RR0_BREAK);
        let sync = if self.synchronous() {
            self.receiver.hunt
        } else {
            // The pin belongs to the crystal when that is selected.
            self.registers[11] & 0x80 == 0 && self.external.lines & RR0_SYNC_HUNT != 0
        };
        if sync {
            now |= RR0_SYNC_HUNT;
        }
        if self.transmitter.underrun {
            now |= RR0_UNDERRUN;
        }
        now
    }

    const fn external_enables(&self) -> u8 {
        self.registers[15] & ENABLES
    }

    /// The changes between two states that count for the latch.
    const fn changes(&self, before: u8, now: u8) -> u8 {
        let falling_underrun = before & !now & RR0_UNDERRUN;
        (before ^ now) & !falling_underrun & self.external_enables()
    }

    const fn close_latch(&mut self) {
        self.external.closed = true;
        self.external.stored = self.conditions();
    }

    /// Runs after anything that can change a condition; `before` is
    /// [`Self::conditions`] from before it.
    const fn note_change(&mut self, before: u8) {
        let changes = self.changes(before, self.conditions());
        if changes == 0 {
            return;
        }
        if !self.external.closed {
            self.close_latch();
        } else if changes & RR0_BREAK != 0 {
            self.external.again = true;
        }
    }

    pub(crate) const fn set_line(&mut self, line: u8, active: bool) {
        let before = self.conditions();
        if active {
            self.external.lines |= line;
        } else {
            self.external.lines &= !line;
        }
        self.note_change(before);
        self.load_shift();
    }

    pub(crate) const fn zero_count(&mut self) {
        if self.registers[15] & RR0_ZERO_COUNT != 0 && !self.external.closed {
            self.close_latch();
        }
    }

    const fn reset_external(&mut self) {
        if !self.external.closed {
            return;
        }
        self.external.closed = false;
        let changes = self.changes(self.external.stored, self.conditions());
        if changes != 0 || self.external.again {
            self.close_latch();
        }
        self.external.again = false;
    }

    // ----- Receiver -----

    const fn receive_mode(&self) -> u8 {
        (self.registers[1] >> 3) & 3
    }

    const fn receiver_allowed(&self) -> bool {
        let carrier = self.registers[3] & 0x20 == 0
            || self.external.lines & RR0_DCD != 0
            || self.loops_back();
        self.registers[3] & 0x01 != 0 && carrier
    }

    /// The error bits that are a special condition.
    const fn special_mask(&self) -> u8 {
        let parity = if self.registers[1] & 0x04 != 0 {
            RR1_PARITY
        } else {
            0
        };
        RR1_OVERRUN | RR1_FRAMING | RR1_END_OF_FRAME | parity
    }

    /// The oldest character has a special condition, or one stayed.
    pub(crate) const fn special(&self) -> bool {
        let errors = if self.receiver.count > 0 {
            self.receiver.errors[0]
        } else {
            0
        };
        self.receiver.locked || (errors | self.receiver.latched) & self.special_mask() != 0
    }

    pub(crate) const fn arrive(&mut self, data: u8, errors: u8) {
        if !self.receiver_allowed() {
            return;
        }
        let before = self.conditions();
        self.receiver.hunt = false;
        self.note_change(before);

        let mut data = data;
        let mut errors = errors & (RR1_PARITY | RR1_FRAMING | RR1_END_OF_FRAME);
        let bits = character_bits(self.registers[3] >> 6);
        if bits < 8 && !self.synchronous() {
            let mask = (1_u8 << bits) - 1;
            data &= mask;
            let parity = if self.registers[4] & 1 == 0 {
                1
            } else {
                let even = data.count_ones() & 1 != 0;
                let wanted = even == (self.registers[4] & 2 != 0);
                (wanted != (errors & RR1_PARITY != 0)) as u8
            };
            data |= !mask << 1 | parity << bits;
        }
        if self.registers[4] & 1 == 0 {
            errors &= !RR1_PARITY;
        }

        let receiver = &mut self.receiver;
        let slot = if receiver.count < 3 {
            receiver.count += 1;
            receiver.count as usize - 1
        } else {
            errors |= RR1_OVERRUN;
            2
        };
        receiver.data[slot] = data;
        receiver.errors[slot] = errors;
    }

    const fn pop(&mut self) {
        let receiver = &mut self.receiver;
        if receiver.count == 0 {
            return;
        }
        receiver.latched |= receiver.errors[0] & (RR1_OVERRUN | RR1_PARITY);
        // The last character stays readable.
        if receiver.count > 1 {
            receiver.data = [receiver.data[1], receiver.data[2], receiver.data[2]];
        }
        receiver.errors = [receiver.errors[1], receiver.errors[2], 0];
        receiver.count -= 1;
    }

    /// A processor or DMA read of the data register. An empty buffer gives
    /// the last character again.
    pub(crate) const fn read_data(&mut self) -> u8 {
        let data = self.receiver.data[0];
        if self.receiver.count == 0 || self.receiver.locked {
            return data;
        }
        self.receiver.armed = false;
        if self.receive_mode() & 1 != 0 && self.special() {
            self.receiver.latched |= self.receiver.errors[0] & (RR1_OVERRUN | RR1_PARITY);
            self.receiver.locked = true;
        } else {
            self.pop();
        }
        data
    }

    const fn reset_errors(&mut self) {
        if self.receiver.locked || (self.receive_mode() & 1 != 0 && self.special()) {
            self.pop();
        }
        self.receiver.locked = false;
        self.receiver.latched = 0;
    }

    // ----- Transmitter -----

    const fn transmitter_allowed(&self) -> bool {
        // Loopback and echo ignore CTS.
        let clear = self.registers[3] & 0x20 == 0
            || self.external.lines & RR0_CTS != 0
            || self.registers[14] & 0x18 != 0;
        self.registers[5] & 0x08 != 0 && clear
    }

    pub(crate) const fn write_data(&mut self, data: u8) {
        self.transmitter.buffer = data;
        self.transmitter.full = true;
        self.transmitter.pending = false;
        self.load_shift();
    }

    /// Moves the buffered character to an idle line.
    const fn load_shift(&mut self) {
        if self.transmitter.phase != PHASE_IDLE
            || !self.transmitter.full
            || !self.transmitter_allowed()
        {
            return;
        }
        let bits = self.sent_bits();
        self.transmitter.shift = self.transmitter.buffer & (0xFF >> (8 - bits));
        self.transmitter.full = false;
        self.transmitter.phase = PHASE_DATA;
        self.transmitter.left = self.clocks_for(self.character_half_bits(bits));
        self.empty_buffer();
    }

    const fn empty_buffer(&mut self) {
        if self.registers[1] & 0x02 != 0 {
            self.transmitter.pending = true;
        }
    }

    /// Data bits of the buffered character. The mode for five bits sends
    /// fewer when the unused high bits are written in a pattern.
    const fn sent_bits(&self) -> u32 {
        let bits = character_bits(self.registers[5] >> 5);
        if bits > 5 {
            return bits;
        }
        match self.transmitter.buffer.leading_ones() {
            0 => 5,
            ones if ones < 4 => 5 - ones,
            _ => 1,
        }
    }

    /// Length of a character in half bits.
    const fn character_half_bits(&self, bits: u32) -> u32 {
        if self.synchronous() {
            return 2 * bits;
        }
        let parity = (self.registers[4] & 1) as u32;
        let stop = (self.registers[4] as u32 >> 2 & 3) + 1;
        2 * (1 + bits + parity) + stop
    }

    /// Transmit clocks for a number of half bits, at least one.
    const fn clocks_for(&self, half_bits: u32) -> u32 {
        let mode = if self.synchronous() {
            1
        } else {
            match self.registers[4] >> 6 {
                0 => 1,
                1 => 16,
                2 => 32,
                _ => 64,
            }
        };
        let recovery = if self.registers[11] & 0x18 != 0x18 {
            1
        } else if self.phase_loop.fm {
            16
        } else {
            32
        };
        half_bits * mode * recovery / 2
    }

    /// What was on the line has left (quirk 14).
    pub(crate) const fn finish_phase(&mut self) {
        let before = self.conditions();
        let phase = self.transmitter.phase;
        self.transmitter.phase = PHASE_IDLE;
        // Not what was left at the last call, which the caller chooses.
        self.transmitter.left = 0;
        if phase == PHASE_CHECK {
            self.empty_buffer();
        }
        self.load_shift();
        let underrun = phase == PHASE_DATA
            && self.transmitter.phase == PHASE_IDLE
            && self.synchronous()
            && !self.transmitter.underrun;
        if underrun {
            self.transmitter.underrun = true;
            self.transmitter.phase = PHASE_CHECK;
            self.transmitter.left = self.clocks_for(32);
        }
        self.note_change(before);
    }

    const fn send_abort(&mut self) {
        let before = self.conditions();
        self.transmitter.full = false;
        self.transmitter.underrun = true;
        self.transmitter.phase = PHASE_ABORT;
        self.transmitter.left = self.clocks_for(16);
        self.note_change(before);
    }

    // ----- Registers -----

    /// The command part of a write to `WR0`, without "point high" and
    /// "reset highest", which belong to the chip.
    pub(crate) const fn command(&mut self, value: u8) {
        match (value >> 3) & 7 {
            2 => self.reset_external(),
            3 => self.send_abort(),
            4 => self.receiver.armed = true,
            5 => self.transmitter.pending = false,
            6 => self.reset_errors(),
            _ => {}
        }
        if value >> 6 == 3 && self.registers[5] & 0x08 != 0 {
            self.transmitter.underrun = false;
        }
    }

    /// A write to one of the registers of the channel.
    pub(crate) const fn write_register(&mut self, index: usize, value: u8) {
        let before = self.conditions();
        let old = self.registers[index];
        self.registers[index] = value;
        match index {
            1 => {
                if (value >> 3) & 3 == 1 && (old >> 3) & 3 != 1 {
                    self.receiver.armed = true;
                }
                if value & 0x02 == 0 {
                    self.transmitter.pending = false;
                }
            }
            3 => {
                let enabled = value & !old & 1 != 0;
                let disabled = old & !value & 1 != 0;
                if value & 0x10 != 0 || enabled || disabled {
                    self.receiver.hunt = true;
                }
                self.registers[3] = value & 0xEF;
            }
            14 => {
                self.loop_command(value >> 5);
                self.registers[14] = value & 0x1F;
            }
            15 => self.registers[15] = value & 0xFA,
            _ => {}
        }
        // Changing the enables themselves is not a change of a condition.
        if index != 15 {
            self.note_change(before);
        }
        self.load_shift();
    }

    const fn loop_command(&mut self, command: u8) {
        match command {
            1 => self.phase_loop.enabled = true,
            3 => self.phase_loop.enabled = false,
            4 => self.phase_loop.from_baud = true,
            5 => self.phase_loop.from_baud = false,
            6 => self.phase_loop.fm = true,
            7 => self.phase_loop.fm = false,
            _ => {}
        }
    }

    /// `RR0`.
    pub(crate) const fn status(&self) -> u8 {
        let held = if self.external.closed {
            self.external_enables() & !RR0_ZERO_COUNT
        } else {
            0
        };
        let mut status = (self.external.stored & held) | (self.conditions() & !held);
        if self.receiver.count > 0 {
            status |= RR0_RX_AVAILABLE;
        }
        if !self.transmitter.full && self.transmitter.phase != PHASE_CHECK {
            status |= RR0_TX_EMPTY;
        }
        let counts = self.registers[14] & 1 != 0 && self.registers[15] & RR0_ZERO_COUNT != 0;
        if counts && self.baud.left == 1 {
            status |= RR0_ZERO_COUNT;
        }
        status
    }

    /// `RR1`. The residue code is the one for whole characters.
    pub(crate) const fn errors(&self) -> u8 {
        let mut errors = 0x06 | self.receiver.latched;
        if self.receiver.count > 0 {
            errors |= self.receiver.errors[0];
        }
        if self.synchronous() || self.all_sent() {
            errors |= RR1_ALL_SENT;
        }
        errors
    }

    /// Pending interrupts, in the bits of channel B in `RR3`.
    pub(crate) const fn pending(&self) -> u8 {
        let mut pending = 0;
        if self.external.closed && self.registers[1] & 0x01 != 0 {
            pending |= IP_EXTERNAL;
        }
        if self.transmitter.pending {
            pending |= IP_TRANSMIT;
        }
        let available = self.receiver.count > 0;
        let receive = match self.receive_mode() {
            0 => false,
            1 => (self.receiver.armed && available) || self.receiver.locked,
            2 => available,
            _ => self.receiver.locked,
        };
        if receive {
            pending |= IP_RECEIVE;
        }
        pending
    }
}

/// Bits per character for the two-bit field of `WR3` and `WR5`.
const fn character_bits(field: u8) -> u32 {
    match field & 3 {
        0 => 5,
        1 => 7,
        2 => 6,
        _ => 8,
    }
}
