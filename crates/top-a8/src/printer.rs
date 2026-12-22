// SPDX-License-Identifier: MPL-2.0
//! The `P1:` printer capture unit on the SIO connector (ADR-0039 §4).
//!
//! Behaviour, timing, vectors and sources are in the `top_sio` header, quirks
//! 42-45 and U-3330; framing is quirks 1-5 and 8. The unit prints nothing: it
//! keeps the raw payload of a write for the host, which drains it with
//! [`Printer::take_capture`] after any [`Printer::receive`] and confirms it as
//! an effect. Text and pictures are host presentation.

use top_sio::bus::{DataDrive, HostLines, Receiver, RxByte, Transmitter, checksum};
use top_state::{MemBlock, MemClass, MemId, StateError, pod_enum, pod_struct};

const DEVICE: u8 = 0x40;
const ACK: u8 = 0x41;
const NAK: u8 = 0x4e;
const COMPLETE: u8 = 0x43;
const STATUS_COMMAND: u8 = 0x53;
const WRITE_COMMAND: u8 = 0x57;
const STATUS: [u8; 4] = [0, 0, 0x10, 0];
/// AUX1 orientations and the bytes of their lines.
const NORMAL: u8 = 0x4e;
const SIDEWAYS: u8 = 0x53;
const NORMAL_BYTES: u8 = 40;
const SIDEWAYS_BYTES: u8 = 29;
const END_OF_LINE: u8 = 0x9b;

/// Transmit cell, byte period and receive cell, in slots.
const T: u64 = 93;
const B: u64 = 932;
const RX_CELL: u64 = 94;
const DATA_ACK_DELAY: u64 = 1530;
/// ACK slot or data ACK slot to Complete.
const COMPLETE_DELAY: u64 = 450;

/// The longest data frame and its checksum.
pub const INBOX_BYTES: usize = NORMAL_BYTES as usize + 1;

/// What the printer does at its next step.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum PrinterPhase {
    /// Listening for a command frame.
    #[default]
    Idle,
    /// The command ACK or NAK slot is scheduled.
    Ack,
    /// The command ACK slot is on the line.
    AckSlot,
    /// Waiting for the data frame, with no deadline.
    AwaitData,
    /// The data ACK or NAK slot is scheduled.
    DataAck,
    /// The data ACK slot is on the line.
    DataAckSlot,
    /// The Complete slot is scheduled.
    Reply,
    /// The next status byte is scheduled.
    Data,
    /// The last slot of the command is on the line.
    Tail,
}

pod_enum!(PrinterPhase: u8 {
    Idle = 0,
    Ack = 1,
    AckSlot = 2,
    AwaitData = 3,
    DataAck = 4,
    DataAckSlot = 5,
    Reply = 6,
    Data = 7,
    Tail = 8,
});

/// Every scalar of the printer. The data frame is its block.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
#[allow(clippy::struct_excessive_bools)]
pub struct PrinterState {
    phase: PrinterPhase,
    /// Tick of the phase's step.
    at: u64,
    rx: Receiver,
    tx: Transmitter,
    /// COMMAND was asserted at the last observation.
    asserted: bool,
    collecting: bool,
    negated: bool,
    frame: [u8; 5],
    count: u8,
    /// End of the fifth byte's last data cell.
    frame_end: u64,
    negated_at: u64,
    command: u8,
    orientation: u8,
    reply: u8,
    index: u8,
    /// Bytes of the inbound data frame, its checksum included.
    expected: u8,
    /// Length of the capture the host has not taken, 0 for none.
    captured: u8,
}

pod_struct!(PrinterState {
    1 => phase: PrinterPhase,
    2 => at: u64,
    3 => rx: Receiver,
    4 => tx: Transmitter,
    5 => asserted: bool,
    6 => collecting: bool,
    7 => negated: bool,
    8 => frame: [u8; 5],
    9 => count: u8 => 0..6,
    10 => frame_end: u64,
    11 => negated_at: u64,
    12 => command: u8,
    13 => orientation: u8,
    14 => reply: u8,
    15 => index: u8 => 0..42,
    16 => expected: u8 => 0..42,
    17 => captured: u8 => 0..41,
});

/// One line the computer printed.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PrintCapture<'a> {
    /// AUX1: `$4E` normal or `$53` sideways.
    pub orientation: u8,
    /// The payload up to and including the first `$9B`, or all of it.
    pub bytes: &'a [u8],
}

/// The generic printer at `P1:`.
///
/// The caller runs it in tick order like a drive: [`Printer::transmit`], then
/// [`Printer::receive`] with the computer's lines, at every
/// [`Printer::deadline`] and line change. A savestate holds [`Printer::state`]
/// and [`Printer::block`].
pub struct Printer {
    /// Ticks per slot.
    slot: u64,
    st: PrinterState,
    inbox: MemBlock,
}

impl Printer {
    /// An idle printer with a slot of `slot` ticks and the machine's path for
    /// its frame buffer.
    #[must_use]
    pub fn new(slot: u64, path: [u8; 4]) -> Self {
        Self {
            slot,
            st: PrinterState::default(),
            inbox: MemBlock::new(MemId { path, key: 1 }, MemClass::Volatile, INBOX_BYTES),
        }
    }

    /// What the printer does to DATA IN.
    #[must_use]
    pub const fn output(&self) -> DataDrive {
        self.st.tx.drive()
    }

    /// The next tick at which the printer has something to do.
    #[must_use]
    pub fn deadline(&self) -> Option<u64> {
        [
            self.st.tx.deadline(),
            self.step_deadline(),
            self.st.rx.deadline(),
        ]
        .into_iter()
        .flatten()
        .min()
    }

    /// Runs everything before `now` and the steps and transmit edges at `now`.
    pub fn transmit(&mut self, now: u64) {
        self.run(now);
    }

    /// Observes the computer's lines at `now`, after its bus access.
    pub fn receive(&mut self, now: u64, lines: HostLines) {
        self.run(now);
        let asserted = !lines.command;
        if asserted && !self.st.asserted && self.st.phase == PrinterPhase::Idle {
            self.st.collecting = true;
            self.st.negated = false;
            self.st.count = 0;
        }
        self.st.rx.line(now, lines.sod, RX_CELL * self.slot);
        while self.st.rx.deadline().is_some_and(|due| due <= now) {
            if let Some(byte) = self.st.rx.fire() {
                self.admit(byte);
            }
        }
        if !asserted && self.st.asserted {
            self.negate_command(now);
        }
        self.st.asserted = asserted;
        // The ACK may start at `t0`, which is this tick.
        self.run(now);
    }

    /// The line written since the last call, once.
    pub fn take_capture(&mut self) -> Option<PrintCapture<'_>> {
        let len = usize::from(core::mem::take(&mut self.st.captured));
        (len != 0).then(|| PrintCapture {
            orientation: self.st.orientation,
            bytes: &self.inbox.bytes()[..len],
        })
    }

    /// The scalar state, saved with [`Printer::block`].
    #[must_use]
    pub const fn state(&self) -> PrinterState {
        self.st
    }

    #[must_use]
    pub const fn block(&self) -> &MemBlock {
        &self.inbox
    }

    pub const fn block_mut(&mut self) -> &mut MemBlock {
        &mut self.inbox
    }

    /// Restores the scalars of a printer of the same clock.
    ///
    /// # Errors
    /// Rejects values the printer cannot execute, and leaves it unchanged.
    pub fn restore_state(&mut self, state: &PrinterState) -> Result<(), StateError> {
        const LATEST: u64 = 1 << 62;
        let times = [state.at, state.frame_end, state.negated_at];
        if !state.rx.valid()
            || !state.tx.valid()
            || times.into_iter().any(|time| time > LATEST)
            || (state.phase == PrinterPhase::AwaitData && state.index >= state.expected)
            || usize::from(state.expected) > INBOX_BYTES
        {
            return Err(StateError::InvalidScalar);
        }
        self.st = *state;
        Ok(())
    }

    fn step_deadline(&self) -> Option<u64> {
        (!matches!(self.st.phase, PrinterPhase::Idle | PrinterPhase::AwaitData))
            .then_some(self.st.at)
    }

    /// Transmit edges, then steps, then receiver samples before `now`.
    fn run(&mut self, now: u64) {
        loop {
            let edge = self.st.tx.deadline().filter(|&at| at <= now);
            let step = self.step_deadline().filter(|&at| at <= now);
            let sample = self.st.rx.deadline().filter(|&at| at < now);
            let Some(at) = [edge, step, sample].into_iter().flatten().min() else {
                return;
            };
            if edge == Some(at) {
                self.st.tx.fire();
            } else if step == Some(at) {
                self.step(at);
            } else if let Some(byte) = self.st.rx.fire() {
                self.admit(byte);
            }
        }
    }

    fn negate_command(&mut self, now: u64) {
        if !self.st.collecting {
            return;
        }
        if self.st.count == 0 {
            self.st.collecting = false;
            return;
        }
        self.st.negated = true;
        self.st.negated_at = now;
        if self.st.count == 5 {
            self.evaluate();
        }
    }

    fn admit(&mut self, byte: RxByte) {
        match self.st.phase {
            PrinterPhase::AwaitData => {
                let stored = self.inbox.set(usize::from(self.st.index), byte.byte);
                debug_assert!(stored);
                self.st.index += 1;
                if self.st.index == self.st.expected {
                    self.data_received(byte.stop_end);
                }
            }
            PrinterPhase::Idle if self.st.collecting && self.st.count < 5 => {
                self.st.frame[usize::from(self.st.count)] = byte.byte;
                self.st.count += 1;
                if self.st.count == 5 {
                    self.st.frame_end = byte.data_end;
                    if self.st.negated {
                        self.evaluate();
                    }
                }
            }
            _ => {}
        }
    }

    /// Acts on a complete frame at `t0`. Anything but a good status or write
    /// command for `P1:` is silence, except a bad orientation.
    fn evaluate(&mut self) {
        self.st.collecting = false;
        let [device, command, aux1, _, sum] = self.st.frame;
        if checksum(&self.st.frame[..4]) != sum
            || device != DEVICE
            || !matches!(command, STATUS_COMMAND | WRITE_COMMAND)
        {
            return;
        }
        self.st.command = command;
        self.st.reply = ACK;
        if command == WRITE_COMMAND {
            match aux1 {
                NORMAL | SIDEWAYS => {
                    self.st.orientation = aux1;
                }
                _ => self.st.reply = NAK,
            }
        }
        self.st.phase = PrinterPhase::Ack;
        self.st.at = self.st.frame_end.max(self.st.negated_at);
    }

    fn data_received(&mut self, stop_end: u64) {
        let len = usize::from(self.st.expected) - 1;
        let inbox = self.inbox.bytes();
        let good = checksum(&inbox[..len]) == inbox[len];
        if good {
            let line = inbox[..len]
                .iter()
                .position(|&byte| byte == END_OF_LINE)
                .map_or(len, |end| end + 1);
            self.st.captured = u8::try_from(line).unwrap_or(NORMAL_BYTES);
        }
        self.st.reply = if good { ACK } else { NAK };
        self.st.phase = PrinterPhase::DataAck;
        self.st.at = stop_end + DATA_ACK_DELAY * self.slot;
    }

    fn step(&mut self, now: u64) {
        match self.st.phase {
            PrinterPhase::Idle | PrinterPhase::AwaitData => {}
            PrinterPhase::Ack | PrinterPhase::DataAck => {
                self.send(now, self.st.reply);
                self.st.phase = match (self.st.phase, self.st.reply) {
                    (PrinterPhase::Ack, ACK) => PrinterPhase::AckSlot,
                    (PrinterPhase::DataAck, ACK) => PrinterPhase::DataAckSlot,
                    _ => PrinterPhase::Tail,
                };
                self.st.at = now + B * self.slot;
            }
            PrinterPhase::AckSlot => {
                if self.st.command == STATUS_COMMAND {
                    self.complete_after(now);
                } else {
                    let line = if self.st.orientation == NORMAL {
                        NORMAL_BYTES
                    } else {
                        SIDEWAYS_BYTES
                    };
                    // An untaken line is gone once the next one arrives.
                    self.st.captured = 0;
                    self.st.index = 0;
                    self.st.expected = line + 1;
                    self.st.phase = PrinterPhase::AwaitData;
                }
            }
            PrinterPhase::DataAckSlot => self.complete_after(now),
            PrinterPhase::Reply => {
                self.send(now, COMPLETE);
                self.st.at = now + B * self.slot;
                if self.st.command == STATUS_COMMAND {
                    self.st.index = 0;
                    self.st.phase = PrinterPhase::Data;
                } else {
                    self.st.phase = PrinterPhase::Tail;
                }
            }
            PrinterPhase::Data => {
                let index = usize::from(self.st.index);
                let byte = STATUS
                    .get(index)
                    .copied()
                    .unwrap_or_else(|| checksum(&STATUS));
                self.send(now, byte);
                self.st.index += 1;
                self.st.at = now + B * self.slot;
                if index >= STATUS.len() {
                    self.st.phase = PrinterPhase::Tail;
                }
            }
            PrinterPhase::Tail => self.st.phase = PrinterPhase::Idle,
        }
    }

    fn complete_after(&mut self, now: u64) {
        self.st.phase = PrinterPhase::Reply;
        self.st.at = now + COMPLETE_DELAY * self.slot;
    }

    fn send(&mut self, now: u64, byte: u8) {
        self.st.tx.send(now, byte, T * self.slot);
    }
}
