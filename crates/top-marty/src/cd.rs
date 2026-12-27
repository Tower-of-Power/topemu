// SPDX-License-Identifier: MPL-2.0
//! CD controller \[1, section 9.1]: ports `04C0h`-`04CDh`, the command and its
//! parameters, the queue of answer packets, the reads with their two kinds of
//! transfer, interrupt 9, the table of contents, and the play of audio with
//! its position (quirks 23-26, 40-43, 67-73 and 75).

use top_disc::{CdMedia, Frame, MediaFault, SectorKind, mode2, subchannel::bcd_frames};
use top_state::{Pod, StateError, pod_enum};

use crate::clock::{CD_SECTOR, MICROSECOND};
use crate::enhance::CdSpeed;

mod deemphasis;
mod drive;
mod inspect;
mod play;
mod subcode;

use drive::{ENTRY_SPIN_UP_TIME, LONGEST_ACCESS, PLAY_SPIN_UP_TIME, SPIN_UP_TIME};
pub use inspect::{AudioPeek, CdPeek, SectorPeek};
use play::Play;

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

const SEEK: u8 = 0x00;
const READ_MODE_2: u8 = 0x01;
const READ_MODE_1: u8 = 0x02;
const READ_RAW: u8 = 0x03;
const PLAY: u8 = 0x04;
const TABLE_OF_CONTENTS: u8 = 0x05;
const POSITION: u8 = 0x06;
const DISC_QUERY: u8 = 0x1f;
const DRIVE_STATE: u8 = 0x80;
const AUDIO_SETTING: u8 = 0x81;
const STOP: u8 = 0x84;
const PAUSE: u8 = 0x85;
const PLAY_QUERY: u8 = 0x86;
const RESUME: u8 = 0x87;

/// First byte of a packet: accepted, refused, and the end of a seek, a read, a
/// play, a stop and a pause.
const ACCEPTED: u8 = 0x00;
const REFUSED: u8 = 0x01;
const SEEK_FINISHED: u8 = 0x04;
const READ_FINISHED: u8 = 0x06;
const PLAY_FINISHED: u8 = 0x07;
const STOPPED: u8 = 0x11;
const PAUSED: u8 = 0x12;
/// The two packets of an entry in the table of contents.
const ENTRY: u8 = 0x16;
const ENTRY_VALUE: u8 = 0x17;
/// The packets of a position. The second kind comes twice.
const POSITION_TRACK: u8 = 0x18;
const POSITION_TIME: u8 = 0x19;
const POSITION_FRAME: u8 = 0x20;
/// An error, and a sector that is ready.
const ERROR: u8 = 0x21;
const SECTOR_READY: u8 = 0x22;
/// Second byte of an error: the disc was changed, a sector was not taken in
/// time, a sector cannot be read.
const DISC_CHANGED: u8 = 0x08;
const DATA_LOST: u8 = 0x0f;
const UNREADABLE: u8 = 0x80;
/// State of a drive that nothing moved yet, that waits, that reads, that plays,
/// whose disc does not turn, and that has no disc.
const IDLE: u8 = 0x00;
const HOLDS: u8 = 0x01;
const READS: u8 = 0x02;
const PLAYS: u8 = 0x03;
const STANDS: u8 = 0x05;
const NO_DISC: u8 = 0x09;

const PARAMETERS: usize = 8;
const PACKET: u16 = 4;
/// Bytes of the queue, 256 packets, `single-source (Geartowns)`.
const QUEUE: u16 = 1024;

/// Time from the last byte of a command to its answer (quirk 24).
const ANSWER_TIME: u64 = 2000 * MICROSECOND;
const SHORT_ANSWER_TIME: u64 = 1500 * MICROSECOND;

/// After a stop, the time from one entry of the table of contents to the next.
const ENTRY_TIME: u64 = 40_000 * MICROSECOND;
/// Time that a stop takes, also of a disc that does not turn, and a pause.
const STOP_TIME: u64 = 850_000 * MICROSECOND;
const STOP_AGAIN_TIME: u64 = 150_000 * MICROSECOND;
const PAUSE_TIME: u64 = 77_000 * MICROSECOND;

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

/// Entries of the table of contents ahead of the tracks.
const HEAD_ENTRIES: u8 = 3;
const TRACKS: u8 = 99;

/// What the drive does next in a read, a table of contents or a seek.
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
    /// Give an entry of the table of contents.
    Entry = 5,
    /// The pickup of a seek arrives.
    Arrive = 6,
}
pod_enum!(Event: u8 { Sector = 1, Lose = 2, Finish = 3, Fail = 4, Entry = 5, Arrive = 6 });

/// What ends with a packet of its own, some time after its answer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
enum Ending {
    Stop = 1,
    Pause = 2,
}
pod_enum!(Ending: u8 { Stop = 1, Pause = 2 });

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

/// A step of [`Cd::advance`].
#[derive(Clone, Copy)]
enum Step {
    Play,
    Event,
    Answer,
    End,
}

/// The controller.
///
/// Times are grid ticks since power-on. The owner calls [`Self::advance`]
/// before every access, at [`Self::next_event`] and before it saves the state,
/// and copies [`Self::interrupt`] and [`Self::dma_request`] to their lines
/// afterwards. It also calls [`Self::sound`] up to the same time, ahead of
/// [`Self::advance`].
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
    /// The last command that reads sectors or the table of contents, or seeks.
    #[id(19)]
    drive_command: u8,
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
    /// Frame that the pickup reads next into the buffer, and when it has it. The
    /// two also tell how the disc lies under the pickup from then on.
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
    /// Next entry of the table of contents.
    #[id(32)]
    entry: u8,
    /// A stop or a pause that runs, and when it ends.
    #[id(33)]
    ending: Ending,
    #[id(34)]
    ends_at: Option<u64>,
    #[id(35)]
    play: Play,
    /// Frame where the next move of the pickup starts.
    #[id(36)]
    place: u32,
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
            drive_command: 0,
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
            entry: 0,
            ending: Ending::Stop,
            ends_at: None,
            play: Play::new(),
            place: FIRST_FRAME,
        }
    }

    /// The disc was changed or taken out. A read or a play stops without an
    /// answer. The owner calls this when the lid opens, and gives no disc until
    /// it closes; then it calls this again, also for the same disc.
    pub fn change_disc(&mut self) {
        self.changed = true;
        self.state = IDLE;
        self.holds_at = None;
        self.stop_transfer();
        self.play.stop(self.now);
        self.place = FIRST_FRAME;
        if !matches!(self.event, Event::Fail | Event::Entry | Event::Arrive) {
            self.event_at = None;
        }
    }

    /// Run up to `now` with the disc in the drive.
    ///
    /// # Errors
    /// The host could not read the disc. The controller stays before that
    /// sector, so the same call can be tried again.
    pub fn advance(&mut self, now: u64, disc: Option<&CdMedia>) -> Result<(), MediaFault> {
        self.advance_with_speed(now, disc, CdSpeed::X1)
    }

    /// Run up to `now` with the disc in the drive using the opt-in `speed`
    /// multiplier for seek, spin-up, TOC, and data-sector timing. CD-DA audio
    /// playback remains at stock 1× timing.
    ///
    /// # Errors
    /// The host could not read the disc. The controller stays before that
    /// sector, so the same call can be tried again.
    pub fn advance_with_speed(
        &mut self,
        now: u64,
        disc: Option<&CdMedia>,
        speed: CdSpeed,
    ) -> Result<(), MediaFault> {
        while let Some((time, step)) = self.next_step().filter(|(time, _)| *time <= now) {
            self.now = time;
            match step {
                Step::Play => {
                    let ended = self.play.run_event(disc)?;
                    self.place = self.play.position().unwrap_or(self.place);
                    if ended {
                        self.state = HOLDS;
                        self.push(PLAY_FINISHED, HOLDS);
                        self.request();
                    }
                }
                Step::Event => self.run_event(disc, speed)?,
                Step::Answer => {
                    self.answer_at = None;
                    self.execute(disc, speed);
                }
                Step::End => {
                    self.ends_at = None;
                    self.end(self.ending);
                }
            }
        }
        self.now = now;
        Ok(())
    }

    /// Time of the next change that no access causes.
    #[must_use]
    pub fn next_event(&self) -> Option<u64> {
        self.next_step().map(|(time, _)| time)
    }

    /// The next step. Of two at the same time the first in this list is first:
    /// a command that waited for the end of a stop or a pause runs ahead of it.
    fn next_step(&self) -> Option<(u64, Step)> {
        let steps = [
            (self.play.next_event(), Step::Play),
            (self.event_at, Step::Event),
            (self.answer_at, Step::Answer),
            (self.ends_at, Step::End),
        ];
        steps
            .into_iter()
            .filter_map(|(time, step)| Some((time?, step)))
            .min_by_key(|(time, _)| *time)
    }

    /// Give each new level of the audio up to `until` to `out`, left and right,
    /// with its time; it holds from then on. The first level repeats the one
    /// that already holds. The owner calls this up to [`Self::next_event`] or
    /// less, and only then [`Self::advance`] to the same time.
    pub fn sound(&mut self, until: u64, out: impl FnMut(u64, [i16; 2])) {
        self.play.sound(until, out);
    }

    /// Time up to which [`Self::sound`] gave the levels out.
    #[must_use]
    pub const fn heard(&self) -> u64 {
        self.play.heard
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
        self.dma_read_with_speed(word, CdSpeed::X1)
    }

    /// Like [`Self::dma_read`], scheduling the next data sector at `speed`.
    pub fn dma_read_with_speed(&mut self, word: bool, speed: CdSpeed) -> u16 {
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
            self.end_sector(speed);
        }
        u16::from_le_bytes([low, high])
    }

    /// The DMA channel reached its count. The rest of the sector is lost.
    pub fn dma_terminal_count(&mut self) {
        self.dma_terminal_count_with_speed(CdSpeed::X1);
    }

    /// Like [`Self::dma_terminal_count`], scheduling the next data sector at
    /// `speed`.
    pub fn dma_terminal_count_with_speed(&mut self, speed: CdSpeed) {
        if self.transfer == Transfer::Dma {
            self.end_sector(speed);
        }
    }

    /// Read a port. A read of `04C2h` takes a byte from the queue, one of
    /// `04C4h` a byte of the sector, and one of `04CDh` a symbol of the subcode.
    pub fn read(&mut self, port: u16) -> u8 {
        self.read_with_speed(port, CdSpeed::X1)
    }

    /// Like [`Self::read`], scheduling the next data sector at `speed`.
    pub fn read_with_speed(&mut self, port: u16, speed: CdSpeed) -> u8 {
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
                self.end_sector(speed);
            }
        } else if port == 0x04cd {
            self.play.take_subcode(self.now);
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
            0x04cc => self.play.subcode_status(self.now),
            0x04cd => self.play.subcode_symbol(self.now),
            // No data.
            0x04c4 | 0x04c6 => 0,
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
    /// drive and the change of the disc stay. A play stops, and a stop is over.
    fn reset(&mut self) {
        if self.ends_at.is_some() && self.ending == Ending::Stop {
            self.state = STANDS;
        }
        if self.play.stop(self.now) {
            self.state = HOLDS;
        }
        *self = Self {
            now: self.now,
            enables: self.enables,
            dma_ended: self.dma_ended,
            changed: self.changed,
            state: self.state,
            holds_at: self.holds_at,
            play: self.play,
            frame: self.frame,
            last_frame: self.last_frame,
            pickup: self.pickup,
            pickup_at: self.pickup_at,
            place: self.place,
            ..Self::new()
        };
    }

    /// The drive takes a command with its eighth parameter, in either order.
    /// The table of contents needs none. A command that still waited for its
    /// answer is dropped, and every command but the one for the state stops
    /// a read. A stop, a pause and the start of a play end before the drive
    /// takes another command, and a seek ends before the answer for the state.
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
        self.answer_at = Some(self.after(time)).max(self.busy_until());
    }

    /// When the drive takes the next command.
    fn busy_until(&self) -> Option<u64> {
        let arrives = self.event_at.filter(|_| self.event == Event::Arrive);
        self.ends_at.max(self.play.begins_at()).max(arrives)
    }

    fn execute(&mut self, disc: Option<&CdMedia>, speed: CdSpeed) {
        let code = self.active & CODE;
        if code != DRIVE_STATE {
            self.stop_transfer();
        }
        if self.state == READS && self.holds_at.is_some_and(|time| time <= self.now) {
            self.state = HOLDS;
        }
        // A stop or a pause that ends right now changes the state ahead of the
        // command, and gives its packet after it.
        let ended = self.ends_at.is_some_and(|time| time <= self.now);
        if ended {
            self.ends_at = None;
            if self.ending == Ending::Stop {
                self.state = STANDS;
            }
        }
        let ending = self.ending;
        self.run_command(code, disc, speed);
        if ended && !(ending == Ending::Stop && code <= TABLE_OF_CONTENTS) {
            self.end(ending);
        }
    }

    fn run_command(&mut self, code: u8, disc: Option<&CdMedia>, speed: CdSpeed) {
        match code {
            SEEK => return self.start_seek(disc, speed),
            READ_MODE_2 | READ_MODE_1 | READ_RAW => return self.start_read(disc, speed),
            TABLE_OF_CONTENTS => return self.start_entries(disc, speed),
            PLAY => return self.start_play(disc),
            POSITION => return self.report_position(disc),
            STOP => return self.stop(disc),
            _ => {}
        }
        let state = self.state_with(disc);
        // A pause and its end work without an answer.
        let halts = match code {
            PAUSE if self.state == READS => {
                self.state = HOLDS;
                true
            }
            PAUSE => self.play.pause(self.now),
            RESUME => self.play.resume(self.now),
            _ => false,
        };
        if self.active & WITH_ANSWER == 0 {
            return;
        }
        match code {
            DISC_QUERY | DRIVE_STATE | AUDIO_SETTING | PLAY_QUERY => {
                if !self.report_disc(disc) {
                    self.push(ACCEPTED, state);
                }
            }
            PAUSE => {
                if !self.report_disc(disc) {
                    self.push(ACCEPTED, state);
                    if halts {
                        self.end_after(Ending::Pause, PAUSE_TIME);
                    }
                }
            }
            RESUME => {
                if !self.report_disc(disc) {
                    self.push(if halts { ACCEPTED } else { REFUSED }, state);
                }
            }
            _ => self.push(REFUSED, state),
        }
        self.request();
    }

    /// Set the request if the last command asked for the interrupt.
    const fn request(&mut self) {
        if self.active & WITH_INTERRUPT != 0 {
            self.raise(true);
        }
    }

    fn end_after(&mut self, ending: Ending, time: u64) {
        self.ending = ending;
        self.ends_at = Some(self.after(time));
    }

    /// Packet for the end of a stop or a pause.
    fn end(&mut self, ending: Ending) {
        match ending {
            Ending::Stop => {
                self.state = STANDS;
                self.push(STOPPED, STANDS);
            }
            Ending::Pause => self.push(PAUSED, HOLDS),
        }
        self.request();
    }

    /// Command `84h`. It answers even if bit 5 does not ask for it.
    fn stop(&mut self, disc: Option<&CdMedia>) {
        let state = self.state_with(disc);
        self.clear_queue();
        self.play.stop(self.now);
        if !self.report_disc(disc) {
            self.push(ACCEPTED, state);
            let time = if self.state == STANDS {
                STOP_AGAIN_TIME
            } else {
                STOP_TIME
            };
            self.end_after(Ending::Stop, time);
        }
        self.request();
    }

    /// Command `04h` (quirk 67).
    fn start_play(&mut self, disc: Option<&CdMedia>) {
        let state = self.state_with(disc);
        let range = self.range();
        self.clear_queue();
        if let Some((disc, (first, end))) = disc.zip(range) {
            let first = first.max(FIRST_FRAME);
            let end = end.min(disc.lead_out());
            self.play.stop(self.now);
            let spin_up = self.spin_up(PLAY_SPIN_UP_TIME);
            self.state = IDLE;
            let track = disc.track(first).checked_sub(1);
            let data = track.is_some_and(|index| disc.tracks()[index].data);
            if data && first < disc.lead_out() {
                self.state = HOLDS;
            } else if first < end {
                let repeat = self.active_parameters[6] == 1;
                let from = self.place;
                let read = self.first_sector(from, first, self.now, spin_up);
                self.move_pickup(first, read);
                // The way back takes the same time in each round.
                let finish = read.saturating_add(u64::from(end - first - 1) * CD_SECTOR);
                let again = self.first_sector(end, first, finish, 0);
                let back = (again - finish).saturating_sub(CD_SECTOR);
                // At the end of the clock the time of the sector is cut short.
                let sounds = (read - CD_SECTOR).max(self.now);
                self.play.start(first, end, repeat, sounds, back);
            }
        }
        if self.active & WITH_ANSWER == 0 {
            return;
        }
        if !self.report_disc(disc) {
            let kind = if range.is_some() { ACCEPTED } else { REFUSED };
            self.push(kind, state);
        }
        self.raise(self.active & WITH_INTERRUPT != 0);
    }

    /// Command `06h` (quirk 69).
    fn report_position(&mut self, disc: Option<&CdMedia>) {
        let position = self.play.position().and_then(|frame| {
            let index = disc?.track(frame).checked_sub(1)?;
            Some((frame, index, disc?.tracks().get(index)?))
        });
        let position = position.filter(|_| self.active_parameters[0] == 1);
        if position.is_some() && self.active & WITH_ANSWER == 0 {
            return;
        }
        let state = self.state_with(disc);
        if self.report_disc(disc) {
            // That is the whole answer.
        } else if let Some((frame, number, track)) = position {
            let [m, s, f] = decimal_frames(frame.abs_diff(track.index_one));
            let [disc_m, disc_s, disc_f] = decimal_frames(frame);
            let index = u8::from(frame >= track.index_one);
            self.push(ACCEPTED, state);
            self.push_all([
                POSITION_TRACK,
                control(disc, number),
                decimal(number as u32 + 1),
                index,
            ]);
            self.push_all([POSITION_TIME, m, s, f]);
            self.push_all([POSITION_TIME, 0, disc_m, disc_s]);
            self.push_all([POSITION_FRAME, disc_f, 0, 0]);
        } else {
            self.push(REFUSED, state);
        }
        self.request();
    }

    /// Command `05h` (quirk 70).
    fn start_entries(&mut self, disc: Option<&CdMedia>, speed: CdSpeed) {
        self.clear_queue();
        self.drive_command = self.active;
        self.entry = 0;
        if self.active & WITH_ANSWER != 0 {
            let state = self.state_with(disc);
            // Such an answer comes without the interrupt.
            if self.report_disc(disc) {
                return;
            }
            self.push(ACCEPTED, state);
        }
        self.request();
        if self.state == STANDS {
            self.schedule(Event::Entry, self.after(speed.scale(ENTRY_SPIN_UP_TIME)));
        } else {
            while self.push_entry(disc) {}
        }
    }

    /// Give the next entry of the table of contents, and tell whether another
    /// one follows.
    fn push_entry(&mut self, disc: Option<&CdMedia>) -> bool {
        let Some(disc) = disc else {
            return false;
        };
        let tracks = disc.tracks();
        // The first three entries carry the control bits of the first track.
        let index = usize::from(self.entry.saturating_sub(HEAD_ENTRIES));
        let Some(track) = tracks.get(index) else {
            return false;
        };
        let (point, [a, b, c]) = match self.entry {
            0 => (0xa0, [1, 0, 0]),
            1 => (0xa1, [decimal(tracks.len() as u32), 0, 0]),
            2 => (0xa2, decimal_frames(disc.lead_out())),
            _ => (decimal(index as u32 + 1), decimal_frames(track.index_one)),
        };
        self.state = HOLDS;
        self.push_all([ENTRY, control(Some(disc), index), point, 0]);
        self.push_all([ENTRY_VALUE, a, b, c]);
        if self.drive_command & WITH_INTERRUPT != 0 {
            self.raise(true);
        }
        self.entry += 1;
        usize::from(self.entry) < usize::from(HEAD_ENTRIES) + tracks.len()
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
    fn state_with(&self, disc: Option<&CdMedia>) -> u8 {
        if disc.is_none() {
            NO_DISC
        } else if self.play.plays() {
            PLAYS
        } else if self.play.paused() {
            HOLDS
        } else {
            self.state
        }
    }

    /// The two positions in the parameters of a read or a play, or `None` if
    /// one is not a position.
    fn range(&self) -> Option<(u32, u32)> {
        let [m, s, f, last_m, last_s, last_f, ..] = self.active_parameters;
        bcd_frames([m, s, f]).zip(bcd_frames([last_m, last_s, last_f]))
    }

    /// Command `00h` (quirk 72). A position off the disc leaves the pickup
    /// where it is.
    fn start_seek(&mut self, disc: Option<&CdMedia>, speed: CdSpeed) {
        let state = self.state_with(disc);
        self.clear_queue();
        self.play.stop(self.now);
        self.drive_command = self.active;
        self.holds_at = None;
        // The answer for a missing or changed disc comes without the interrupt.
        if self.active & WITH_ANSWER != 0 && !self.report_disc(disc) {
            self.push(ACCEPTED, state);
            self.request();
        }
        let end = disc.map_or(0, CdMedia::lead_out);
        let target = self.range().map(|(first, _)| first);
        let target = target.filter(|first| (FIRST_FRAME..end).contains(first));
        let target = target.unwrap_or(self.place);
        let time =
            drive::seek_for(self.place, target, speed).max(self.spin_up(speed.scale(SPIN_UP_TIME)));
        // The pickup moves from the last byte of the command on.
        let time = self.after(time.saturating_sub(ANSWER_TIME));
        self.move_pickup(
            target,
            drive::pass_for(self.disc_phase(), target, time, speed),
        );
        self.state = HOLDS;
        self.schedule(Event::Arrive, time);
    }

    /// `time` if the disc has to turn first.
    fn spin_up(&self, time: u64) -> u64 {
        if self.state == STANDS { time } else { 0 }
    }

    /// A frame, and a time when the pickup had read it or would have.
    const fn disc_phase(&self) -> (u32, u64) {
        (self.pickup, self.pickup_at)
    }

    fn first_sector(&self, from: u32, frame: u32, now: u64, spin_up: u64) -> u64 {
        self.first_sector_for(from, frame, now, spin_up, CdSpeed::X1)
    }

    fn first_sector_for(
        &self,
        from: u32,
        frame: u32,
        now: u64,
        spin_up: u64,
        speed: CdSpeed,
    ) -> u64 {
        drive::first_sector_for(self.disc_phase(), from, frame, now, spin_up, speed)
    }

    /// Put the pickup on a frame that it has read at the time `at`.
    const fn move_pickup(&mut self, frame: u32, at: u64) {
        self.place = frame;
        self.frame = frame;
        self.last_frame = frame;
        self.pickup = frame;
        self.pickup_at = at;
    }

    /// Commands `01h`, `02h` and `03h` (quirk 40).
    fn start_read(&mut self, disc: Option<&CdMedia>, speed: CdSpeed) {
        let state = self.state_with(disc);
        self.play.stop(self.now);
        self.drop_play_finished();
        self.drive_command = self.active;
        self.finished = false;
        self.holds_at = None;
        let Some(disc) = disc else {
            self.push(ERROR, NO_DISC);
            return;
        };
        let Some((first, last)) = self.range().filter(|(first, last)| first <= last) else {
            self.push(REFUSED, self.state);
            return;
        };
        self.push(ACCEPTED, state);
        if self.enables & REQUEST_ENABLE != 0 {
            self.raise(true);
        }
        let spin_up = self.spin_up(speed.scale(SPIN_UP_TIME));
        self.state = READS;
        if first < FIRST_FRAME {
            return;
        }
        if first >= disc.lead_out() {
            self.schedule(Event::Fail, self.after(LEAD_OUT_TIME));
            return;
        }
        let time = self.first_sector_for(self.place, first, self.now, spin_up, speed);
        self.move_pickup(first, time);
        self.last_frame = last;
        self.schedule(Event::Sector, self.pickup_at);
    }

    fn run_event(&mut self, disc: Option<&CdMedia>, speed: CdSpeed) -> Result<(), MediaFault> {
        match self.event {
            Event::Sector if self.frame > self.last_frame => self.finish_read(speed),
            Event::Sector => return self.deliver(disc, speed),
            Event::Lose => {
                self.event_at = None;
                self.transfer = Transfer::None;
                self.dma_ended = false;
                self.request = false;
                self.clear_queue();
                self.push(ERROR, DATA_LOST);
                let both = WITH_ANSWER | WITH_INTERRUPT;
                if self.drive_command & both == both && self.enables & REQUEST_ENABLE != 0 {
                    self.raise(true);
                }
            }
            // The end waits for a transfer that the processor makes.
            Event::Finish if self.transfer == Transfer::Processor => self.event_at = None,
            Event::Finish => self.finish_read(speed),
            Event::Fail => {
                self.event_at = None;
                self.state = HOLDS;
                self.push(ERROR, UNREADABLE);
                if self.drive_command & WITH_ANSWER != 0 {
                    self.raise(self.drive_command & WITH_INTERRUPT != 0);
                }
            }
            Event::Arrive => {
                self.event_at = None;
                if self.drive_command & WITH_ANSWER != 0 {
                    self.push(SEEK_FINISHED, HOLDS);
                    if self.drive_command & WITH_INTERRUPT != 0 {
                        self.raise(true);
                    }
                }
            }
            Event::Entry => {
                self.event_at = None;
                if self.push_entry(disc) {
                    self.schedule(Event::Entry, self.after(speed.scale(ENTRY_TIME)));
                }
            }
        }
        Ok(())
    }

    /// Take a sector from the buffer and announce it.
    fn deliver(&mut self, disc: Option<&CdMedia>, speed: CdSpeed) -> Result<(), MediaFault> {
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
            self.schedule(
                Event::Fail,
                self.after(2 * drive::turn_for(self.frame, speed)),
            );
            return Ok(());
        }
        self.sector
            .copy_from_slice(&sector.raw[mode2::SYNC_BYTES..]);
        (self.offset, self.end) = match self.drive_command & CODE {
            READ_MODE_1 => (DATA, DATA + MODE_1_BYTES),
            READ_MODE_2 => (DATA, SECTOR as u16),
            _ => (0, SECTOR as u16),
        };
        self.transfer = Transfer::Ready;
        self.place = self.frame + 1;
        self.push(SECTOR_READY, READS);
        let both = WITH_ANSWER | WITH_INTERRUPT;
        self.raise(self.drive_command & both == both);
        if self.frame == self.last_frame {
            self.schedule(Event::Finish, self.after(speed.scale(FINISH_TIME)));
        } else {
            self.schedule(Event::Lose, self.after(TRANSFER_TIME));
        }
        Ok(())
    }

    fn finish_read(&mut self, speed: CdSpeed) {
        self.event_at = None;
        self.finished = true;
        self.holds_at = Some(self.after(drive::turn_for(self.last_frame, speed)));
        self.push(READ_FINISHED, READS);
        if self.drive_command & WITH_ANSWER == 0 {
            self.request = false;
        } else if self.transfer == Transfer::None {
            self.raise(self.drive_command & WITH_INTERRUPT != 0);
        } else {
            self.finish_waits = true;
        }
    }

    /// The transfer of a sector ended. Its place in the buffer is free.
    fn end_sector(&mut self, speed: CdSpeed) {
        let sector = speed.sector_time();
        self.dma_ended |= self.transfer == Transfer::Dma;
        self.transfer = Transfer::None;
        if self.finish_waits {
            self.finish_waits = false;
            self.raise(self.drive_command & WITH_INTERRUPT != 0);
        }
        // The pickup went on, and stopped if it filled the buffer.
        while self.pickup_at <= self.now && self.pickup - self.frame < BUFFERED {
            self.pickup += 1;
            self.pickup_at = self.pickup_at.saturating_add(sector);
        }
        if self.pickup - self.frame == BUFFERED {
            self.pickup_at = self.pickup_at.max(self.after(sector));
        }
        self.frame += 1;
        let replaced = self.answer_at.is_some() && self.active & CODE != DRIVE_STATE;
        if replaced || self.finished {
            return;
        }
        let mut next = self.after(speed.scale(NEXT_PACKET_TIME));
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

    /// Queue a packet of two bytes and two zeros.
    fn push(&mut self, kind: u8, value: u8) {
        self.push_all([kind, value, 0, 0]);
    }

    /// Queue a packet. A full queue loses it, `single-source (Geartowns)`.
    fn push_all(&mut self, packet: [u8; PACKET as usize]) {
        if self.waiting + PACKET > QUEUE {
            return;
        }
        let tail = usize::from((self.head + self.waiting) % QUEUE);
        self.queue[tail..tail + packet.len()].copy_from_slice(&packet);
        self.waiting += PACKET;
    }

    /// Bytes left of a packet that software began to read.
    const fn begun_bytes(&self) -> u16 {
        (PACKET - self.head % PACKET) % PACKET
    }

    /// Drop the packets, but not the rest of one that software began to read.
    fn clear_queue(&mut self) {
        self.waiting = self.waiting.min(self.begun_bytes());
    }

    /// A read takes the packets for the end of a play out of the queue.
    fn drop_play_finished(&mut self) {
        let end = self.waiting;
        self.clear_queue();
        for from in (self.begun_bytes()..end).step_by(usize::from(PACKET)) {
            let start = usize::from((self.head + from) % QUEUE);
            let packet = core::array::from_fn(|byte| self.queue[start + byte]);
            if packet[0] != PLAY_FINISHED {
                self.push_all(packet);
            }
        }
    }

    /// Check a loaded state against the time of the machine that owns it, which
    /// advanced the controller to that time before it saved.
    ///
    /// # Errors
    /// No sequence of accesses leads to the state.
    pub fn validate(&self, now: u64) -> Result<(), StateError> {
        // After a media fault a step is still due at the present time.
        let within =
            |at: Option<u64>, limit| at.is_none_or(|time| time >= now && time - now <= limit);
        // A command can wait for the end of a stop, a pause or a seek, or for the
        // start of a play. It keeps its time if another disc ends that play.
        let waits = self.answer_at == self.busy_until()
            || self.changed && within(self.answer_at, LONGEST_ACCESS)
            || within(self.answer_at, ANSWER_TIME);
        let times = waits
            && within(self.event_at, LEAD_OUT_TIME.max(ENTRY_SPIN_UP_TIME))
            && within(self.ends_at, STOP_TIME)
            && self
                .holds_at
                .is_none_or(|time| time <= self.after(drive::turn(FRAMES)));
        let queue =
            self.head < QUEUE && self.waiting <= QUEUE && (self.head + self.waiting) % PACKET == 0;
        let waits_for_command = !self.pending || usize::from(self.parameter_count) < PARAMETERS;
        let transfers = match self.transfer {
            Transfer::None => !self.finish_waits,
            _ => {
                self.offset < self.end
                    && usize::from(self.end) <= SECTOR
                    && !self.play.plays()
                    && !self.play.paused()
            }
        };
        let event = self.event_at.is_none()
            || match self.event {
                Event::Sector => {
                    self.transfer == Transfer::None && !self.play.plays() && !self.play.paused()
                }
                Event::Fail | Event::Entry | Event::Arrive => self.transfer == Transfer::None,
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
            && matches!(self.state, IDLE | HOLDS | READS | STANDS)
            && self.place <= FRAMES
            && self.entry <= HEAD_ENTRIES + TRACKS
            && usize::from(self.parameter_count) <= PARAMETERS
            && self.enables & !ENABLES == 0
        {
            self.play.validate(now)
        } else {
            Err(StateError::InvalidScalar)
        }
    }
}

/// Two decimal digits.
const fn decimal(value: u32) -> u8 {
    (value / 10 * 16 + value % 10) as u8
}

/// Minute, second and frame in decimal digits.
fn decimal_frames(frame: u32) -> [u8; 3] {
    [frame / 4500, frame / 75 % 60, frame % 75].map(decimal)
}

/// Control and address of a track as its subcode has them.
fn control(disc: Option<&CdMedia>, index: usize) -> u8 {
    disc.and_then(|disc| disc.control(index)).unwrap_or(0) << 4 | 1
}

#[cfg(test)]
mod tests;
