// SPDX-License-Identifier: MPL-2.0
//! SCSI CD-ROM drive.
//!
//! # Used in
//!
//! Any machine with a CD drive on a SCSI bus. What differs between drives is
//! a [`Profile`] that the owner passes in; nothing here names a machine or a
//! maker. The drive of the PC-FX is still a model of its own in
//! `top-huc6272`; moving it here is
//! <https://github.com/Tower-of-Power/topemu/issues/3901>.
//!
//! # Overview
//!
//! [`CdDrive`] is a target on [`ScsiBus`](top_scsi::bus::ScsiBus) and has a
//! clock of [`CLOCK_HZ`]. The bus side answers in the same instant and never
//! needs the disc. Commands, seeks and sectors take time, and all of them
//! happen in [`CdDrive::run`], to which the owner lends the disc.
//! [`CdDrive::clocks_to_event`] says when the drive has something to do.
//!
//! # Commands
//!
//! ```text
//! 00 TEST UNIT READY   12 INQUIRY           1D SEND DIAGNOSTIC (self-test)
//! 01 REZERO UNIT       15 MODE SELECT (6)   1E PREVENT/ALLOW REMOVAL
//! 03 REQUEST SENSE     16 RESERVE           25 READ CAPACITY
//! 08 READ (6)          17 RELEASE           28 READ (10)   A8 READ (12)
//! 0B SEEK (6)          1A MODE SENSE (6)    2B SEEK (10)
//!                      1B START STOP UNIT   43 READ TOC    44 READ HEADER
//! 42 READ SUB-CHANNEL  47 PLAY AUDIO MSF    45 PLAY AUDIO (10)
//! 4B PAUSE/RESUME      48 PLAY TRACK INDEX  A5 PLAY AUDIO (12)
//! ```
//!
//! A command that the profile's [`Profile::vendor`] accepts never reaches
//! this table.
//!
//! # Behaviour and quirks
//!
//! 1. The drive answers a selection when its bit is on the data lines. With
//!    ATN asserted it takes messages before the command. (Official \[1] 6.1.)
//! 2. IDENTIFY gives the logical unit; without it the command block does.
//!    Only unit 0 exists. INQUIRY says so in its first byte, REQUEST SENSE in
//!    its code, and other commands fail. (Official \[1] 7.5.3.)
//! 3. ABORT frees the bus; BUS DEVICE RESET also resets the drive. Every
//!    extended message is rejected, so transfers stay asynchronous, and the
//!    drive never disconnects. (Official \[1] 6.6 allows both.)
//! 4. After a reset or a change of the disc the next command fails with a
//!    unit attention. INQUIRY does not, and REQUEST SENSE reports it.
//!    (Official \[1] 7.9.)
//! 5. Sense data lasts until the next command. (Official \[1] 8.2.14.)
//! 6. A block shorter than 2048 bytes is a part of the sector's user data. A
//!    read may begin and end within a sector. (Official \[1] 14.1.)
//! 7. A read beyond the last block fails before the first byte. A bad sector
//!    or an audio track ends the read there: the host gets the blocks before
//!    it, then the status, and the sense data names the block. (Official
//!    \[1] 14.2.)
//! 8. The drive reads ahead of the host until the buffer is full, then waits
//!    with the head over the next sector.
//! 9. MODE SELECT changes only the bits that the profile calls changeable
//!    and ignores the others. (Recalled from drives; \[1] wants an error.)
//! 10. The table of contents gives data tracks CONTROL 4 and audio tracks 0.
//!     The other flags of a track are not part of the disc timeline.
//! 11. Audio plays while the host does other things. A command that moves the
//!     head or stops the disc ends it, and then there is no status of it.
//!     (Official \[1] 14.1.) [`CdDrive::output`] is the sample of the moment.
//! 12. A play command has its status at once, or at the end of the audio when
//!     mode page `0E` says so. That page also has the channel and the volume
//!     of each output; both channels on one output give their mean. A profile
//!     without the page answers at once and plays at full volume. (Official
//!     \[1] 14.3; the mean is a choice.)
//! 13. Audio that starts on a data track fails; audio that reaches one stops
//!     with the status of an error. The status of an end is told once.
//!     (Official \[1] 14.2.)
//! 14. Audio that ends beyond the lead-out plays up to it, except with a
//!     block count, which fails. A length of zero plays nothing and leaves
//!     what plays. (Official \[1] 14.2 for the length; the rest is a choice.)
//!
//! # Known unknowns
//!
//! - `U-5057`: seek, start-up and command times, the wait after a full
//!   buffer, and the bits of quirk 9.
//!
//! Not modelled: indices above 1, the catalogue number and the code of a track
//! in READ SUB-CHANNEL, which says that they are not there, and PLAY AUDIO
//! TRACK RELATIVE.
//!
//! # References
//!
//! - \[1] ANSI X3.131-1994, *Small Computer System Interface - 2*: bus phases
//!   and messages (6), commands and unit attention (7), commands for all
//!   devices (8.2), CD-ROM devices (14). Section numbers are recalled.
//! - \[2] MAME, `src/devices/bus/nscsi/cd.cpp`, revision `43299ee9`: command
//!   dispatch, media change and vendor commands (1202-1800), read to see what
//!   a profile must be able to change.
//!
//! Research provenance: the bus side follows the drive in `top-huc6272`; the
//! commands follow \[1].
#![no_std]
#![forbid(unsafe_code)]
#![deny(clippy::float_arithmetic)]

extern crate alloc;

use top_scsi::{bus::ScsiPhase, command::CDB_BYTES, sense::Sense};
use top_state::{MemBlock, MemClass, MemId, StateError, pod_struct};

mod audio;
mod command;
mod modes;
mod profile;
mod read;
mod target;
#[cfg(test)]
mod tests;

pub use audio::SECTOR_BYTES;
pub use profile::{Format, Page, Profile, Reply, Timing, Unit, Window, standard};

/// Clocks per second: 384 for each sample of a CD.
pub const CLOCK_HZ: u32 = 16_934_400;
/// Clocks per sector at the speed of an audio disc.
pub const SECTOR_CLOCKS: u32 = CLOCK_HZ / 75;
/// Bytes of the sector buffer.
pub const BUFFER_BYTES: usize = 65_536;
/// Bytes of the memory of the drive: the buffer and the sector that plays.
pub const MEMORY_BYTES: usize = BUFFER_BYTES + SECTOR_BYTES;
/// Most mode pages of a profile.
pub const PAGES: usize = 6;
/// Longest parameters of a mode page.
pub const PAGE_BYTES: usize = 24;

/// A command block.
pub type Cdb = [u8; CDB_BYTES];

const IDLE: u8 = 0;
/// A command or its parameter list is complete and waits for its turn.
const EXECUTE: u8 = 1;
/// The head moves for SEEK.
const SEEK: u8 = 2;
/// Sectors are on their way to the buffer.
const READ: u8 = 3;
/// The one sector of READ HEADER is on its way.
const HEADER: u8 = 4;
/// The status of a play command waits for the end of the audio.
const PLAY: u8 = 5;

/// What the audio part does.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Audio {
    Stopped,
    Playing,
    Paused,
    /// Played to the end, which nobody has asked about.
    Completed,
    /// Ended before its end, which nobody has asked about.
    Failed,
}

/// Everything of the drive that a saved state holds, except its memory.
#[derive(Clone, Copy)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "bus lines and independent latches"
)]
pub struct State {
    phase: u8,
    /// Phase to go on with after messages.
    resume: u8,
    req: bool,
    host_ack: bool,
    host_atn: bool,
    awaiting_ack_low: bool,
    selected: bool,
    rst: bool,
    db: u8,
    message: [u8; 3],
    message_pos: u16,
    cdb: Cdb,
    cdb_pos: u8,
    identified: bool,
    lun: u8,
    status: u8,
    sense: Sense,
    /// Block that the sense data names.
    information: u32,
    has_information: bool,
    /// Sense data of a pending unit attention; key 0 for none.
    attention: Sense,
    job: u8,
    timer: u32,
    /// Length of the parameter list the host sends.
    list: u8,
    list_done: bool,
    fifo_read: u16,
    fifo_len: u32,
    /// Next block, and blocks left.
    block: u32,
    blocks: u32,
    /// Sector under the head.
    head: u32,
    spinning: bool,
    locked: bool,
    eject: bool,
    format: u8,
    pages: [[u8; PAGE_BYTES]; PAGES],
    /// An [`Audio`].
    audio: u8,
    /// The sector that plays is in the memory; before that the head seeks.
    audio_loaded: bool,
    /// Clocks until the seek or the sector is over.
    audio_timer: u32,
    /// The sector that plays or will, and the first one that will not.
    audio_sector: u32,
    audio_end: u32,
}

pod_struct!(State {
    1 => phase: u8 => 0..9,
    2 => resume: u8 => 0..9,
    3 => req: bool,
    4 => host_ack: bool,
    5 => host_atn: bool,
    6 => awaiting_ack_low: bool,
    7 => selected: bool,
    8 => rst: bool,
    9 => db: u8,
    10 => message: [u8; 3],
    11 => message_pos: u16 => 0..259,
    12 => cdb: Cdb,
    13 => cdb_pos: u8 => 0..13,
    14 => lun: u8 => 0..8,
    15 => status: u8,
    16 => sense: Sense,
    17 => information: u32,
    18 => has_information: bool,
    19 => attention: Sense,
    20 => job: u8 => 0..6,
    21 => timer: u32,
    22 => list: u8,
    23 => list_done: bool,
    24 => fifo_read: u16,
    25 => fifo_len: u32 => 0..65_537,
    26 => block: u32,
    27 => blocks: u32,
    28 => head: u32,
    29 => spinning: bool,
    30 => locked: bool,
    31 => eject: bool,
    32 => format: u8,
    33 => pages: [[u8; PAGE_BYTES]; PAGES],
    34 => identified: bool,
    35 => audio: u8 => 0..5,
    36 => audio_loaded: bool,
    37 => audio_timer: u32,
    38 => audio_sector: u32,
    39 => audio_end: u32,
});

impl State {
    /// Whether a drive of this profile can be in the state.
    #[must_use]
    pub const fn is_valid(&self, profile: &Profile) -> bool {
        !matches!(self.phase, 4 | 5)
            && !matches!(self.resume, 4 | 5)
            && (self.format as usize) < profile.formats.len()
            && self.audio_is_valid()
            && !match self.phase() {
                ScsiPhase::DataIn => self.req && self.fifo_len == 0,
                ScsiPhase::DataOut => self.fifo_len > self.list as u32,
                ScsiPhase::MessageOut => self.awaiting_ack_low && self.message_pos == 0,
                ScsiPhase::BusFree => self.req,
                _ => false,
            }
    }
}

/// The drive as a debugger sees it.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct View {
    pub phase: ScsiPhase,
    pub cdb: Cdb,
    pub status: u8,
    pub sense: Sense,
    pub next_block: u32,
    pub blocks_left: u32,
    pub buffered: u32,
    pub head: u32,
    pub locked: bool,
    pub audio: Audio,
    /// The sector that plays, or zero.
    pub audio_sector: u32,
}

/// A CD-ROM drive.
pub struct CdDrive {
    profile: &'static Profile,
    /// The drive's bit on the data lines during selection.
    select: u8,
    state: State,
    buffer: MemBlock,
}

impl CdDrive {
    /// A drive after power-on, with SCSI number `id`. The owner names the
    /// memory of the sector buffer and the audio.
    ///
    /// # Panics
    /// Panics if the number is above 7 or the profile does not fit: too many
    /// or too long mode pages, no block format, or a buffer larger than
    /// [`BUFFER_BYTES`] or smaller than a sector.
    #[must_use]
    pub fn new(profile: &'static Profile, id: u8, memory: MemId) -> Self {
        assert!(id < 8 && profile.fits(), "drive number or profile");
        Self {
            profile,
            select: 1 << id,
            state: State::after_reset(profile),
            buffer: MemBlock::new(memory, MemClass::Volatile, MEMORY_BYTES),
        }
    }

    /// Returns to the state after power-on. The lock and a request to eject
    /// go away; the disc stays where it is.
    pub fn reset(&mut self) {
        self.state = State {
            rst: self.state.rst,
            host_ack: self.state.host_ack,
            host_atn: self.state.host_atn,
            ..State::after_reset(self.profile)
        };
    }

    /// The owner put another disc in, or took it out. Call once per change,
    /// also when the disc of the next [`CdDrive::run`] is the first one.
    pub fn media_changed(&mut self) {
        if matches!(self.state.job, READ | HEADER | SEEK | PLAY) {
            self.stop(self.profile.changed);
            self.offer();
        } else {
            self.state.attention = self.profile.changed;
        }
        let state = &mut self.state;
        state.end_audio(Audio::Stopped);
        state.spinning = false;
        state.head = 0;
    }

    /// Whether the guest asked to eject the disc since the last call. The
    /// owner removes it and calls [`CdDrive::media_changed`].
    pub const fn take_eject(&mut self) -> bool {
        let eject = self.state.eject;
        self.state.eject = false;
        eject
    }

    /// Whether the guest keeps the disc from being removed.
    #[must_use]
    pub const fn locked(&self) -> bool {
        self.state.locked
    }

    /// The state for a snapshot.
    #[must_use]
    pub const fn state(&self) -> State {
        self.state
    }

    /// Takes a state back.
    ///
    /// # Errors
    /// Refuses values that this drive cannot reach.
    pub fn load_state(&mut self, state: State) -> Result<(), StateError> {
        if !state.is_valid(self.profile) {
            return Err(StateError::InvalidScalar);
        }
        self.state = state;
        Ok(())
    }

    /// The memory of the drive, for the owner's state.
    #[must_use]
    pub const fn buffer(&self) -> &MemBlock {
        &self.buffer
    }

    /// The memory of the drive, for the owner's state.
    pub const fn buffer_mut(&mut self) -> &mut MemBlock {
        &mut self.buffer
    }

    /// What a debugger shows. It changes nothing.
    #[must_use]
    pub const fn view(&self) -> View {
        let state = &self.state;
        View {
            phase: state.phase(),
            cdb: state.cdb,
            status: state.status,
            sense: state.sense,
            next_block: state.block,
            blocks_left: state.blocks,
            buffered: state.fifo_len,
            head: state.head,
            locked: state.locked,
            audio: state.audio(),
            audio_sector: state.audio_sector,
        }
    }
}
