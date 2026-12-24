// SPDX-License-Identifier: MPL-2.0
//! CD controller \[1, section 9.1]: ports `04C0h`-`04CDh`, the command and its
//! parameters, the queue of answer packets, the reads with their two kinds of
//! transfer, and interrupt 9 (quirks 23-26 and 40-43).
//!
//! Seeks, the table of contents, sub-Q, play and stop are refused, like an
//! unknown command.

use top_disc::{CdMedia, Frame, MediaFault, SectorKind, mode2, subchannel::bcd_frames};
use top_state::{Pod, StateError, pod_enum};

use crate::clock::{CD_SECTOR, MICROSECOND};

/// Status bit: the controller takes a command.
const READY: u8 = 0x01;
/// Status bit: an answer waits.
const ANSWER: u8 = 0x02;
/// Status bit: a DMA transfer runs.
const DMA: u8 = 0x10;
/// Status bit: a processor transfer runs.
const PROCESSOR: u8 = 0x20;
/// Status bit, and the control bit that clears it: a DMA transfer ended.
const DMA_END: u8 = 0x40;
/// Status bit, and the control bit that clears it: an answer came.
const REQUEST: u8 = 0x80;
/// Control bit: reset the controller.
const RESET: u8 = 0x04;
/// Control bit: the request of an answer reaches the interrupt line.
const REQUEST_ENABLE: u8 = 0x02;
/// Control bit: the end of a DMA transfer reaches the interrupt line.
const DMA_END_ENABLE: u8 = 0x01;
/// Control bits that keep their value: the enables of the two interrupts.
const ENABLES: u8 = 0x03;

/// Bits of port `04C6h` that start a transfer.
const START_DMA: u8 = 0x10;
const START_PROCESSOR: u8 = 0x08;

/// Command bit: raise the interrupt with the answer.
const WITH_INTERRUPT: u8 = 0x40;
/// Command bit: answer with packets.
const WITH_ANSWER: u8 = 0x20;
/// The other bits of a command.
const CODE: u8 = 0x9f;

const READ_MODE_2: u8 = 0x01;
const READ_MODE_1: u8 = 0x02;
const READ_RAW: u8 = 0x03;
const TABLE_OF_CONTENTS: u8 = 0x05;
const DISC_QUERY: u8 = 0x1f;
const DRIVE_STATE: u8 = 0x80;
const AUDIO_SETTING: u8 = 0x81;
const PAUSE: u8 = 0x85;
const PLAY_QUERY: u8 = 0x86;
const RESUME: u8 = 0x87;

/// First byte of a packet: accepted, refused, read finished, error, sector
/// ready.
const ACCEPTED: u8 = 0x00;
const REFUSED: u8 = 0x01;
const READ_FINISHED: u8 = 0x06;
const ERROR: u8 = 0x21;
const SECTOR_READY: u8 = 0x22;
/// Second byte of an error: the disc was changed, a sector was not taken in
/// time, a sector cannot be read.
const DISC_CHANGED: u8 = 0x08;
const DATA_LOST: u8 = 0x0f;
const UNREADABLE: u8 = 0x80;
/// State of a drive that nothing moved yet, that waits, that reads, and that
/// has no disc.
const IDLE: u8 = 0x00;
const HOLDS: u8 = 0x01;
const READS: u8 = 0x02;
const NO_DISC: u8 = 0x09;

const PARAMETERS: usize = 8;
const PACKET: u16 = 4;
/// Bytes of the queue, 256 packets, `single-source (Geartowns)`.
const QUEUE: u16 = 1024;

/// Time from the last byte of a command to its answer (quirk 24).
const ANSWER_TIME: u64 = 2000 * MICROSECOND;
const SHORT_ANSWER_TIME: u64 = 1500 * MICROSECOND;

/// Time from the answer of a read to its first sector. A stand-in for the
/// drive model of U-4708: this is the shortest time of the reference emulator.
const FIRST_SECTOR_TIME: u64 = 96_000 * MICROSECOND;
/// One turn of the disc near its centre, where a disc of the console starts.
/// The other stand-in of U-4708.
const TURN: u64 = 129_000 * MICROSECOND;

/// Whole sectors in the 8 KiB buffer of the drive (quirk 41).
const BUFFERED: u32 = 3;
/// Shortest time from the end of a transfer to the next packet.
const NEXT_PACKET_TIME: u64 = 1000 * MICROSECOND;
/// Time from the packet of the last sector to the end of the read.
const FINISH_TIME: u64 = 800 * MICROSECOND;
/// Time that software has to start the transfer of a sector.
const TRANSFER_TIME: u64 = 100_000 * MICROSECOND;
/// Time until a read that starts after the last track fails.
const LEAD_OUT_TIME: u64 = 2_650_000 * MICROSECOND;

/// First frame that a read can deliver, 00:02:00.
const FIRST_FRAME: u32 = 150;
/// Frames up to 99:59:74.
const FRAMES: u32 = 450_000;
/// Bytes of a sector after its sync pattern.
const SECTOR: usize = mode2::SECTOR_BYTES - mode2::SYNC_BYTES;
/// Place of the data after the four bytes of the header.
const DATA: u16 = (mode2::SUBHEADER_OFFSET - mode2::HEADER_OFFSET) as u16;
const MODE_1_BYTES: u16 = 2048;

/// What the drive does next in a read.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
enum Event {
    /// Deliver a sector, or end the read after the last one.
    Sector = 1,
    /// Give up a sector whose transfer did not start.
    Lose = 2,
    /// End the read, whether the last sector was taken or not.
    Finish = 3,
    /// Report a sector that cannot be read.
    Fail = 4,
}
pod_enum!(Event: u8 { Sector = 1, Lose = 2, Finish = 3, Fail = 4 });

/// State of the sector that the controller hands out.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
enum Transfer {
    None = 1,
    /// The packet of the sector went out.
    Ready = 2,
    Dma = 3,
    Processor = 4,
}
pod_enum!(Transfer: u8 { None = 1, Ready = 2, Dma = 3, Processor = 4 });

/// The controller.
///
/// Times are grid ticks since power-on. The owner calls [`Self::advance`]
/// before every access, at [`Self::next_event`] and before it saves the state,
/// and copies [`Self::interrupt`] and [`Self::dma_request`] to their lines
/// afterwards.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Pod)]
pub struct Cd {
    /// Time up to which the controller ran.
    #[id(1)]
    now: u64,
    /// Interrupt enables, control bits 1 and 0.
    #[id(2)]
    enables: u8,
    /// An answer came and nobody cleared its request.
    #[id(3)]
    request: bool,
    /// That request also goes to the interrupt line.
    #[id(4)]
    request_interrupts: bool,
    /// A DMA transfer ended and nobody cleared that.
    #[id(5)]
    dma_ended: bool,
    /// Last byte written to the command port.
    #[id(6)]
    command: u8,
    /// That byte still waits for its parameters.
    #[id(7)]
    pending: bool,
    /// Parameter window, the oldest byte first.
    #[id(8)]
    parameters: [u8; PARAMETERS],
    #[id(9)]
    parameter_count: u8,
    /// Command that the drive took last, and its parameters.
    #[id(10)]
    active: u8,
    #[id(11)]
    active_parameters: [u8; PARAMETERS],
    /// When the drive answers it.
    #[id(12)]
    answer_at: Option<u64>,
    /// Packets in a ring. A packet never wraps.
    #[id(13)]
    queue: [u8; QUEUE as usize],
    /// Position of the next byte to read.
    #[id(14)]
    head: u16,
    /// Bytes that wait.
    #[id(15)]
    waiting: u16,
    /// The disc changed and no answer said so yet.
    #[id(16)]
    changed: bool,
    /// State of the drive with a disc.
    #[id(17)]
    state: u8,
    /// After a read, when the drive goes from reading to waiting.
    #[id(18)]
    holds_at: Option<u64>,
    /// The last read command.
    #[id(19)]
    read_command: u8,
    #[id(20)]
    event: Event,
    /// When the event comes. None: the drive does nothing.
    #[id(21)]
    event_at: Option<u64>,
    /// Frame of the sector to hand out, and the last one of the read.
    #[id(22)]
    frame: u32,
    #[id(23)]
    last_frame: u32,
    /// Frame that the pickup reads next into the buffer, and when it has it.
    #[id(24)]
    pickup: u32,
    #[id(25)]
    pickup_at: u64,
    #[id(26)]
    transfer: Transfer,
    /// The read ended before its last sector was taken.
    #[id(27)]
    finished: bool,
    /// The request of that end waits for the transfer.
    #[id(28)]
    finish_waits: bool,
    /// The sector, from its header on.
    #[id(29)]
    sector: [u8; SECTOR],
    /// Next byte to transfer, and the end of the bytes to transfer.
    #[id(30)]
    offset: u16,
    #[id(31)]
    end: u16,
}

impl Default for Cd {
    fn default() -> Self {
        Self::new()
    }
}

impl Cd {
    /// The controller at power-on.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            now: 0,
            enables: 0,
            request: false,
            request_interrupts: false,
            dma_ended: false,
            command: 0,
            pending: false,
            parameters: [0; PARAMETERS],
            parameter_count: 0,
            active: 0,
            active_parameters: [0; PARAMETERS],
            answer_at: None,
            queue: [0; QUEUE as usize],
            head: 0,
            waiting: 0,
            changed: false,
            state: IDLE,
            holds_at: None,
            read_command: 0,
            event: Event::Sector,
            event_at: None,
            frame: 0,
            last_frame: 0,
            pickup: 0,
            pickup_at: 0,
            transfer: Transfer::None,
            finished: false,
            finish_waits: false,
            sector: [0; SECTOR],
            offset: 0,
            end: 0,
        }
    }

    /// The disc was changed or taken out. A read stops without an answer.
    pub fn change_disc(&mut self) {
        self.changed = true;
        self.state = IDLE;
        self.holds_at = None;
        self.stop_transfer();
        if self.event != Event::Fail {
            self.event_at = None;
        }
    }

    /// Run up to `now` with the disc in the drive.
    ///
    /// # Errors
    /// The host could not read the disc. The controller stays before that
    /// sector, so the same call can be tried again.
    pub fn advance(&mut self, now: u64, disc: Option<&CdMedia>) -> Result<(), MediaFault> {
        loop {
            let answer = self.answer_at.filter(|time| *time <= now);
            let event = self.event_at.filter(|time| *time <= now);
            match (answer, event) {
                (Some(time), event) if event.is_none_or(|event| time < event) => {
                    self.now = time;
                    self.answer_at = None;
                    self.execute(disc);
                }
                (_, Some(time)) => {
                    self.now = time;
                    self.run_event(disc)?;
                }
                _ => break,
            }
        }
        self.now = now;
        Ok(())
    }

    /// Time of the next change that no access causes.
    #[must_use]
    pub fn next_event(&self) -> Option<u64> {
        let times = [self.answer_at, self.event_at];
        times.into_iter().flatten().min()
    }

    /// Level of interrupt line 9.
    #[must_use]
    pub const fn interrupt(&self) -> bool {
        self.request && self.request_interrupts && self.enables & REQUEST_ENABLE != 0
            || self.dma_ended && self.enables & DMA_END_ENABLE != 0
    }

    /// Level of the request line of the DMA channel.
    #[must_use]
    pub fn dma_request(&self) -> bool {
        self.transfer == Transfer::Dma
    }

    /// A DMA cycle takes a byte or a word. Software can start the channel
    /// without a request: then nothing drives the bus, `choice`.
    pub fn dma_read(&mut self, word: bool) -> u16 {
        if self.transfer != Transfer::Dma {
            return 0xffff;
        }
        let low = self.sector[usize::from(self.offset)];
        self.offset += 1;
        let mut high = 0;
        if word && self.offset < self.end {
            high = self.sector[usize::from(self.offset)];
            self.offset += 1;
        }
        if self.offset == self.end {
            self.end_sector();
        }
        u16::from_le_bytes([low, high])
    }

    /// The DMA channel reached its count. The rest of the sector is lost.
    pub fn dma_terminal_count(&mut self) {
        if self.transfer == Transfer::Dma {
            self.end_sector();
        }
    }

    /// Read a port. A read of `04C2h` takes a byte from the queue, and one of
    /// `04C4h` a byte of the sector.
    pub fn read(&mut self, port: u16) -> u8 {
        let value = self.peek(port);
        if port == 0x04c2 && self.waiting != 0 {
            self.head = (self.head + 1) % QUEUE;
            self.waiting -= 1;
            // Each packet that is left requests the interrupt again.
            let whole = self.head % PACKET == 0;
            if whole && self.active & WITH_INTERRUPT != 0 && !self.finish_waits {
                self.raise(true);
            }
        } else if port == 0x04c4 && self.transfer == Transfer::Processor {
            self.offset += 1;
            if self.offset == self.end {
                self.end_sector();
            }
        }
        value
    }

    /// Value of a port without the effect of the read.
    #[must_use]
    pub fn peek(&self, port: u16) -> u8 {
        match port {
            0x04c0 => {
                let flags = [
                    (READY, self.answer_at.is_none()),
                    (ANSWER, self.waiting != 0),
                    (DMA, self.transfer == Transfer::Dma),
                    (PROCESSOR, self.transfer == Transfer::Processor),
                    (DMA_END, self.dma_ended),
                    (REQUEST, self.request),
                ];
                flags
                    .into_iter()
                    .filter_map(|(bit, set)| set.then_some(bit))
                    .sum()
            }
            0x04c2 if self.waiting != 0 => self.queue[usize::from(self.head)],
            0x04c4 if self.transfer == Transfer::Processor => self.sector[usize::from(self.offset)],
            // No data and no subcode.
            0x04c4 | 0x04c6 | 0x04cc | 0x04cd => 0,
            _ => 0xff,
        }
    }

    /// Write a port.
    pub fn write(&mut self, port: u16, value: u8) {
        match port {
            0x04c0 => {
                if value & REQUEST != 0 {
                    self.request = false;
                }
                if value & DMA_END != 0 {
                    self.dma_ended = false;
                }
                if value & RESET != 0 {
                    self.reset();
                }
                self.enables = value & ENABLES;
            }
            0x04c2 => {
                // Before the last request is cleared, its two bits stay.
                let kept = if self.request { self.command } else { 0 };
                self.command = value | kept & (WITH_INTERRUPT | WITH_ANSWER);
                self.pending = true;
                self.take_command();
            }
            0x04c4 => {
                let mut count = usize::from(self.parameter_count);
                if count == PARAMETERS {
                    self.parameters.copy_within(1.., 0);
                    count -= 1;
                }
                self.parameters[count] = value;
                self.parameter_count = count as u8 + 1;
                self.take_command();
            }
            0x04c6 if self.transfer == Transfer::Ready => {
                self.transfer = if value & START_DMA != 0 {
                    Transfer::Dma
                } else if value & START_PROCESSOR != 0 {
                    Transfer::Processor
                } else {
                    return;
                };
                if self.event == Event::Lose {
                    self.event_at = None;
                }
            }
            _ => {}
        }
    }

    /// Control bit 2. The enables, the end of a DMA transfer, the state of the
    /// drive and the change of the disc stay.
    const fn reset(&mut self) {
        *self = Self {
            now: self.now,
            enables: self.enables,
            dma_ended: self.dma_ended,
            changed: self.changed,
            state: self.state,
            holds_at: self.holds_at,
            ..Self::new()
        };
    }

    /// The drive takes a command with its eighth parameter, in either order.
    /// The table of contents needs none. A command that still waited for its
    /// answer is dropped, and every command but the one for the state stops
    /// a read.
    fn take_command(&mut self) {
        let code = self.command & CODE;
        let complete = usize::from(self.parameter_count) == PARAMETERS;
        if !self.pending || !(complete || code == TABLE_OF_CONTENTS) {
            return;
        }
        self.pending = false;
        self.parameter_count = 0;
        self.active = self.command;
        self.active_parameters = self.parameters;
        if code != DRIVE_STATE {
            self.event_at = None;
        }
        let time = match code {
            DRIVE_STATE | AUDIO_SETTING | PAUSE | RESUME => SHORT_ANSWER_TIME,
            _ => ANSWER_TIME,
        };
        self.answer_at = Some(self.after(time));
    }

    fn execute(&mut self, disc: Option<&CdMedia>) {
        let code = self.active & CODE;
        if code != DRIVE_STATE {
            self.stop_transfer();
        }
        if self.holds_at.is_some_and(|time| time <= self.now) {
            self.holds_at = None;
            self.state = HOLDS;
        }
        if matches!(code, READ_MODE_2 | READ_MODE_1 | READ_RAW) {
            self.start_read(disc);
            return;
        }
        if self.active & WITH_ANSWER == 0 {
            return;
        }
        let state = self.state_with(disc);
        match code {
            // Nothing plays, so there is nothing to pause.
            DISC_QUERY | DRIVE_STATE | AUDIO_SETTING | PLAY_QUERY | PAUSE => {
                if !self.report_disc(disc) {
                    self.push(ACCEPTED, state);
                }
            }
            // Nothing is paused.
            RESUME => {
                if !self.report_disc(disc) {
                    self.push(REFUSED, state);
                }
            }
            _ => self.push(REFUSED, state),
        }
        if self.active & WITH_INTERRUPT != 0 {
            self.raise(true);
        }
    }

    /// Answer for a missing disc, or once for a changed one.
    fn report_disc(&mut self, disc: Option<&CdMedia>) -> bool {
        if disc.is_none() {
            self.push(ACCEPTED, NO_DISC);
        } else if self.changed {
            self.changed = false;
            self.push(ERROR, DISC_CHANGED);
        } else {
            return false;
        }
        true
    }

    /// Second byte of most packets.
    const fn state_with(&self, disc: Option<&CdMedia>) -> u8 {
        if disc.is_some() { self.state } else { NO_DISC }
    }

    /// Commands `01h`, `02h` and `03h` (quirk 40).
    fn start_read(&mut self, disc: Option<&CdMedia>) {
        self.read_command = self.active;
        self.finished = false;
        self.holds_at = None;
        let Some(disc) = disc else {
            self.push(ERROR, NO_DISC);
            return;
        };
        let [m, s, f, last_m, last_s, last_f, ..] = self.active_parameters;
        let range = bcd_frames([m, s, f]).zip(bcd_frames([last_m, last_s, last_f]));
        let Some((first, last)) = range.filter(|(first, last)| first <= last) else {
            self.push(REFUSED, self.state);
            return;
        };
        self.push(ACCEPTED, self.state);
        if self.enables & REQUEST_ENABLE != 0 {
            self.raise(true);
        }
        self.state = READS;
        if first < FIRST_FRAME {
            return;
        }
        if first >= disc.lead_out() {
            self.schedule(Event::Fail, self.after(LEAD_OUT_TIME));
            return;
        }
        self.frame = first;
        self.last_frame = last;
        self.pickup = first;
        self.pickup_at = self.after(FIRST_SECTOR_TIME);
        self.schedule(Event::Sector, self.pickup_at);
    }

    fn run_event(&mut self, disc: Option<&CdMedia>) -> Result<(), MediaFault> {
        match self.event {
            Event::Sector if self.frame > self.last_frame => self.finish_read(),
            Event::Sector => return self.deliver(disc),
            Event::Lose => {
                self.event_at = None;
                self.transfer = Transfer::None;
                self.dma_ended = false;
                self.request = false;
                // The rest of a packet that software began to read stays.
                self.waiting = self.waiting.min((PACKET - self.head % PACKET) % PACKET);
                self.push(ERROR, DATA_LOST);
                let both = WITH_ANSWER | WITH_INTERRUPT;
                if self.read_command & both == both && self.enables & REQUEST_ENABLE != 0 {
                    self.raise(true);
                }
            }
            // The end waits for a transfer that the processor makes.
            Event::Finish if self.transfer == Transfer::Processor => self.event_at = None,
            Event::Finish => self.finish_read(),
            Event::Fail => {
                self.event_at = None;
                self.state = HOLDS;
                self.push(ERROR, UNREADABLE);
                if self.read_command & WITH_ANSWER != 0 {
                    self.raise(self.read_command & WITH_INTERRUPT != 0);
                }
            }
        }
        Ok(())
    }

    /// Take a sector from the buffer and announce it.
    fn deliver(&mut self, disc: Option<&CdMedia>) -> Result<(), MediaFault> {
        let mut sector = Frame::default();
        let readable = match disc {
            Some(disc) if self.frame < disc.lead_out() => {
                disc.read_normalized(self.frame, &mut sector)?;
                sector.kind != SectorKind::Audio
            }
            _ => false,
        };
        if !readable {
            // The drive tries again for two turns.
            self.schedule(Event::Fail, self.after(2 * TURN));
            return Ok(());
        }
        self.sector
            .copy_from_slice(&sector.raw[mode2::SYNC_BYTES..]);
        (self.offset, self.end) = match self.read_command & CODE {
            READ_MODE_1 => (DATA, DATA + MODE_1_BYTES),
            READ_MODE_2 => (DATA, SECTOR as u16),
            _ => (0, SECTOR as u16),
        };
        self.transfer = Transfer::Ready;
        self.push(SECTOR_READY, READS);
        let both = WITH_ANSWER | WITH_INTERRUPT;
        self.raise(self.read_command & both == both);
        if self.frame == self.last_frame {
            self.schedule(Event::Finish, self.after(FINISH_TIME));
        } else {
            self.schedule(Event::Lose, self.after(TRANSFER_TIME));
        }
        Ok(())
    }

    fn finish_read(&mut self) {
        self.event_at = None;
        self.finished = true;
        self.holds_at = Some(self.after(TURN));
        self.push(READ_FINISHED, READS);
        if self.read_command & WITH_ANSWER == 0 {
            self.request = false;
        } else if self.transfer == Transfer::None {
            self.raise(self.read_command & WITH_INTERRUPT != 0);
        } else {
            self.finish_waits = true;
        }
    }

    /// The transfer of a sector ended. Its place in the buffer is free.
    fn end_sector(&mut self) {
        self.dma_ended |= self.transfer == Transfer::Dma;
        self.transfer = Transfer::None;
        if self.finish_waits {
            self.finish_waits = false;
            self.raise(self.read_command & WITH_INTERRUPT != 0);
        }
        // The pickup went on, and stopped if it filled the buffer.
        while self.pickup_at <= self.now && self.pickup - self.frame < BUFFERED {
            self.pickup += 1;
            self.pickup_at = self.pickup_at.saturating_add(CD_SECTOR);
        }
        if self.pickup - self.frame == BUFFERED {
            self.pickup_at = self.pickup_at.max(self.after(CD_SECTOR));
        }
        self.frame += 1;
        let replaced = self.answer_at.is_some() && self.active & CODE != DRIVE_STATE;
        if replaced || self.finished {
            return;
        }
        let mut next = self.after(NEXT_PACKET_TIME);
        if self.frame == self.pickup && self.frame <= self.last_frame {
            next = next.max(self.pickup_at);
        }
        self.schedule(Event::Sector, next);
    }

    const fn stop_transfer(&mut self) {
        self.transfer = Transfer::None;
        self.finish_waits = false;
    }

    const fn after(&self, time: u64) -> u64 {
        self.now.saturating_add(time)
    }

    const fn schedule(&mut self, event: Event, time: u64) {
        self.event = event;
        self.event_at = Some(time);
    }

    /// Set the request for a packet that waits. Until software clears it, it
    /// stays on the interrupt line.
    const fn raise(&mut self, interrupts: bool) {
        if self.waiting != 0 {
            self.request_interrupts = self.request && self.request_interrupts || interrupts;
            self.request = true;
        }
    }

    /// Queue a packet. A full queue loses it, `single-source (Geartowns)`.
    fn push(&mut self, kind: u8, value: u8) {
        if self.waiting + PACKET > QUEUE {
            return;
        }
        let tail = usize::from((self.head + self.waiting) % QUEUE);
        self.queue[tail..tail + usize::from(PACKET)].copy_from_slice(&[kind, value, 0, 0]);
        self.waiting += PACKET;
    }

    /// Check a loaded state against the time of the machine that owns it, which
    /// advanced the controller to that time before it saved.
    ///
    /// # Errors
    /// No sequence of accesses leads to the state.
    pub fn validate(&self, now: u64) -> Result<(), StateError> {
        let within =
            |at: Option<u64>, limit| at.is_none_or(|time| time > now && time - now <= limit);
        let times = within(self.answer_at, ANSWER_TIME)
            && within(self.event_at, LEAD_OUT_TIME)
            && self.holds_at.is_none_or(|time| time <= self.after(TURN));
        let queue =
            self.head < QUEUE && self.waiting <= QUEUE && (self.head + self.waiting) % PACKET == 0;
        let waits_for_command = !self.pending || usize::from(self.parameter_count) < PARAMETERS;
        let transfers = match self.transfer {
            Transfer::None => !self.finish_waits,
            _ => self.offset < self.end && usize::from(self.end) <= SECTOR,
        };
        let event = self.event_at.is_none()
            || match self.event {
                Event::Sector | Event::Fail => self.transfer == Transfer::None,
                Event::Lose => self.transfer == Transfer::Ready,
                Event::Finish => self.transfer != Transfer::None,
            };
        // The pickup is still busy with the sector to hand out. Then nothing is
        // handed out before the pickup has it.
        let picks_up = self.pickup == self.frame && self.frame <= self.last_frame;
        let in_order = !picks_up
            || match (self.transfer, self.event, self.event_at) {
                (Transfer::None, Event::Sector, Some(time)) => time >= self.pickup_at,
                (Transfer::None, ..) => true,
                _ => self.pickup_at <= now,
            };
        let read = self.last_frame < FRAMES
            && self.frame <= self.last_frame + 1
            && self.pickup.wrapping_sub(self.frame) <= BUFFERED
            && in_order;
        if self.now == now
            && times
            && queue
            && waits_for_command
            && transfers
            && event
            && read
            && self.state <= READS
            && usize::from(self.parameter_count) <= PARAMETERS
            && self.enables & !ENABLES == 0
        {
            Ok(())
        } else {
            Err(StateError::InvalidScalar)
        }
    }
}

#[cfg(test)]
mod tests;
