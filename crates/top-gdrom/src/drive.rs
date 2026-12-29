// SPDX-License-Identifier: MPL-2.0
//! The drive: ATA commands, the phases of a packet and the data transfer.
//!
//! The drive holds no clock and no disc. Its owner passes the disc to each
//! call that needs one, asks [`GdRom::wait`] what the electronics are busy
//! with and [`GdRom::motion`] what the mechanism is doing, decides how long
//! that takes (U-5261), and reports the end with [`GdRom::elapse`] and
//! [`GdRom::settle`].

use top_disc::{CdMedia, Frame, MediaFault};
use top_state::{StateError, pod_enum, pod_struct};

use crate::modes::{Identity, Mode};
use crate::packet::PACKET_LEN;
use crate::regs::{
    AtaCommand, DiscFormat, DriveStatus, ERROR_ABRT, FEATURES_DMA, GdRomState, REASON_COD,
    REASON_IO, Register, STATUS_BSY, STATUS_CHECK, STATUS_DRDY, STATUS_DRQ, STATUS_DSC,
    sector_number,
};
use crate::reply::{disc_format, start_position};
use crate::sector::{SECTOR_LEN, select};
use crate::sense::Sense;
use crate::{FAD_OFFSET, IDENTIFY_LEN};

/// The features value that sets a transfer mode.
const FEATURE_TRANSFER_MODE: u8 = 0x83;

/// Command activity caused by one task file write. A packet is reported
/// separately from the ATA command that requested it.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Submission {
    Ata { opcode: u8, accepted: bool },
    Packet([u8; PACKET_LEN]),
}

/// What the electronics are doing.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
#[repr(u8)]
pub(crate) enum Phase {
    /// Ready for a command.
    #[default]
    Idle = 0,
    /// Resetting.
    Reset = 1,
    /// An ATA command was accepted.
    Command = 2,
    /// The host may write the packet.
    Packet = 3,
    /// A whole packet was received.
    Execute = 4,
    /// The host may read the data register.
    DataIn = 5,
    /// Another block of the buffer follows.
    Block = 6,
    /// The next sector is on its way.
    Sector = 7,
    /// The host may write the data register.
    DataOut = 8,
    /// The buffer waits for DMA.
    Dma = 9,
    /// The data has moved; the final status follows.
    Status = 10,
}

pod_enum!(Phase: u8 {
    Idle = 0, Reset = 1, Command = 2, Packet = 3, Execute = 4, DataIn = 5, Block = 6,
    Sector = 7, DataOut = 8, Dma = 9, Status = 10,
});

/// Work of the electronics that takes time. The status register shows busy
/// meanwhile.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Wait {
    /// The reset sequence.
    Reset,
    /// From an ATA command to its result, or to the request for the packet.
    Command,
    /// From the last byte of a packet to its first answer.
    Packet,
    /// Between two blocks of one transfer.
    Block,
    /// Until a sector is in the buffer.
    Sector {
        /// Where the head is.
        from: u32,
        /// The sector to read. Equal to `from` when the read goes on.
        to: u32,
        /// The disc has to spin up first.
        spin_up: bool,
    },
    /// From the end of the data to the final status.
    Status,
}

/// Work of the mechanism, beside what the electronics do.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Motion {
    /// The disc spins up and its table of contents is read.
    Load,
    /// The head moves.
    Seek {
        /// Where the head is.
        from: u32,
        /// Where it goes.
        to: u32,
        /// The disc has to spin up first.
        spin_up: bool,
    },
    /// The disc stops after this many seconds of pause (quirk 9).
    Idle {
        /// The standby time of the mode block.
        seconds: u16,
    },
}

/// What the mechanism is moving towards.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
#[repr(u8)]
pub(crate) enum Moving {
    #[default]
    Still = 0,
    Loading = 1,
    ToPause = 2,
    ToPlay = 3,
    /// An open tray packet: the drive waits for the user to open the lid.
    Opening = 4,
}

pod_enum!(Moving: u8 { Still = 0, Loading = 1, ToPause = 2, ToPlay = 3, Opening = 4 });

/// The mechanism and what it plays.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct Mechanism {
    pub status: DriveStatus,
    pub format: DiscFormat,
    pub moving: Moving,
    pub spinning: bool,
    /// Head position and, while it moves, where to.
    pub head: u32,
    pub target: u32,
    /// The range being played and the repeats left; 15 is endless.
    pub start: u32,
    pub end: u32,
    pub repeat: u8,
    /// A range was given and playing can go on from a pause.
    pub playable: bool,
    /// Frames per frame while scanning, and the direction.
    pub speed: u8,
    pub backwards: bool,
    /// The audio status byte of the subcode replies.
    pub audio: u8,
}

impl Mechanism {
    /// The value before anything has happened.
    const fn blank() -> Self {
        Self {
            status: DriveStatus::NoDisc,
            format: DiscFormat::CdDa,
            moving: Moving::Still,
            spinning: false,
            head: 0,
            target: 0,
            start: 0,
            end: 0,
            repeat: 0,
            playable: false,
            speed: 0,
            backwards: false,
            audio: 0,
        }
    }
}

impl Default for Mechanism {
    fn default() -> Self {
        Self::blank()
    }
}

pod_struct!(Mechanism {
    1 => status: DriveStatus, 2 => format: DiscFormat, 3 => moving: Moving, 4 => spinning: bool,
    5 => head: u32, 6 => target: u32, 7 => start: u32, 8 => end: u32, 9 => repeat: u8 => 0..16,
    10 => playable: bool, 11 => speed: u8 => 0..17, 12 => backwards: bool, 13 => audio: u8,
});

/// The data on its way between drive and host.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct Transfer {
    pub buffer: [u8; SECTOR_LEN],
    /// Bytes in the buffer, the next one, and the end of this block.
    pub len: u16,
    pub at: u16,
    pub block_end: u16,
    /// Most bytes in one block, from the byte count register; 0 is no limit.
    pub limit: u16,
    pub dma: bool,
    /// Sectors still to read, the next one, and byte 1 of the packet.
    pub sectors: u32,
    pub fad: u32,
    pub select: u8,
    /// Where the head goes after the read; 0 is nowhere.
    pub next: u32,
    /// First mode byte of a set mode packet.
    pub offset: u8,
}

pod_struct!(Transfer {
    1 => buffer: [u8; SECTOR_LEN], 2 => len: u16 => 0..2353, 3 => at: u16 => 0..2353,
    4 => block_end: u16 => 0..2353, 5 => limit: u16, 6 => dma: bool, 7 => sectors: u32,
    8 => fad: u32, 9 => select: u8, 10 => next: u32, 11 => offset: u8 => 0..32,
});

impl Transfer {
    const NONE: Self = Self {
        buffer: [0; SECTOR_LEN],
        len: 0,
        at: 0,
        block_end: 0,
        limit: 0,
        dma: false,
        sectors: 0,
        fad: 0,
        select: 0,
        next: 0,
        offset: 0,
    };
}

/// Everything the drive remembers.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct DriveState {
    /// The task file.
    pub regs: GdRomState,
    pub(crate) phase: Phase,
    pub(crate) command: u8,
    pub(crate) mechanism: Mechanism,
    pub(crate) transfer: Transfer,
    pub(crate) mode: Mode,
    /// Error of the last packet, and the address where it happened.
    pub(crate) sense: Sense,
    pub(crate) sense_fad: u32,
    /// A reset or a closed lid that no packet has reported yet.
    pub(crate) attention: Sense,
    /// Transfer modes chosen with set features, for PIO and for DMA.
    pub(crate) transfer_modes: [u8; 2],
}

pod_struct!(DriveState {
    1 => regs: GdRomState, 2 => phase: Phase, 3 => command: u8, 4 => mechanism: Mechanism,
    5 => transfer: Transfer, 6 => mode: Mode, 7 => sense: Sense, 8 => sense_fad: u32,
    9 => attention: Sense, 10 => transfer_modes: [u8; 2],
});

/// The GD-ROM drive.
#[derive(Clone, Debug)]
pub struct GdRom {
    pub(crate) identity: Identity,
    pub(crate) s: DriveState,
}

impl GdRom {
    /// The drive at power on. The owner calls [`Self::elapse`] when the
    /// reset sequence is over; a disc that is inside is then spun up.
    #[must_use]
    pub fn new(identity: Identity, media: Option<&CdMedia>) -> Self {
        let mut drive = Self {
            identity,
            s: DriveState {
                regs: GdRomState::reset(),
                phase: Phase::Reset,
                command: 0,
                mechanism: Mechanism {
                    head: FAD_OFFSET,
                    audio: crate::packet::AUDIO_NONE,
                    ..Mechanism::default()
                },
                transfer: Transfer::NONE,
                mode: Mode::DEFAULT,
                sense: Sense::NONE,
                sense_fad: 0,
                attention: if media.is_some() {
                    Sense::LID_CLOSED
                } else {
                    Sense::WAS_RESET
                },
                transfer_modes: [0; 2],
            },
        };
        drive.s.regs.status = STATUS_BSY;
        drive.load(media.is_some());
        drive
    }

    /// The state to save.
    #[must_use]
    pub const fn state(&self) -> &DriveState {
        &self.s
    }

    /// Takes a saved state.
    ///
    /// # Errors
    /// Refuses positions that do not fit the buffer.
    pub fn restore(&mut self, state: &DriveState) -> Result<(), StateError> {
        let transfer = &state.transfer;
        if transfer.at > transfer.block_end || transfer.block_end > transfer.len {
            return Err(StateError::InvalidScalar);
        }
        self.s = *state;
        Ok(())
    }

    /// Level of the interrupt line to the system chip.
    #[must_use]
    pub const fn interrupt(&self) -> bool {
        self.s.regs.interrupt_out()
    }

    /// What the electronics wait for.
    #[must_use]
    pub const fn wait(&self) -> Option<Wait> {
        Some(match self.s.phase {
            Phase::Reset => Wait::Reset,
            Phase::Command => Wait::Command,
            Phase::Execute => Wait::Packet,
            Phase::Block => Wait::Block,
            Phase::Sector => Wait::Sector {
                from: self.s.mechanism.head,
                to: self.s.transfer.fad,
                spin_up: !self.s.mechanism.spinning,
            },
            Phase::Status => Wait::Status,
            Phase::Idle | Phase::Packet | Phase::DataIn | Phase::DataOut | Phase::Dma => {
                return None;
            }
        })
    }

    /// What the mechanism does.
    #[must_use]
    pub const fn motion(&self) -> Option<Motion> {
        let mechanism = &self.s.mechanism;
        match mechanism.moving {
            Moving::Loading => Some(Motion::Load),
            Moving::Opening => None,
            Moving::ToPause | Moving::ToPlay => Some(Motion::Seek {
                from: mechanism.head,
                to: mechanism.target,
                spin_up: !mechanism.spinning,
            }),
            Moving::Still => match (mechanism.status, self.s.mode.standby()) {
                (DriveStatus::Pause, seconds) if seconds != 0 => Some(Motion::Idle { seconds }),
                _ => None,
            },
        }
    }

    /// Disc format detected on spin-up.
    #[must_use]
    pub const fn disc_format(&self) -> DiscFormat {
        self.s.mechanism.format
    }

    /// DMA transfer mode byte last chosen through `SetFeatures` (`0xEF`), or
    /// zero before any mode is selected.
    #[must_use]
    pub const fn dma_transfer_mode(&self) -> u8 {
        self.s.transfer_modes[1]
    }

    /// Duration in nanoseconds of the electronics wait reported by
    /// [`Self::wait`].
    ///
    /// A read invalidated by opening the lid completes in
    /// [`crate::timing::PHASE_HANDOFF_NS`] so [`Self::elapse`] reports
    /// [`Sense::NO_DISC`] without waiting for a cancelled seek or spin-up.
    #[must_use]
    pub const fn wait_duration_ns(&self) -> Option<u64> {
        let Some(wait) = self.wait() else {
            return None;
        };
        if matches!(wait, Wait::Sector { .. })
            && !(matches!(self.s.mechanism.status, DriveStatus::Busy)
                && matches!(self.s.mechanism.moving, Moving::Still))
        {
            return Some(crate::timing::PHASE_HANDOFF_NS);
        }
        Some(crate::timing::wait_duration_ns(
            wait,
            self.s.mechanism.format,
            self.s.mode.speed(),
        ))
    }

    /// Duration in nanoseconds of the mechanical motion reported by
    /// [`Self::motion`].
    #[must_use]
    pub const fn motion_duration_ns(&self) -> Option<u64> {
        let Some(motion) = self.motion() else {
            return None;
        };
        Some(crate::timing::motion_duration_ns(
            motion,
            self.s.mechanism.format,
        ))
    }

    /// Effective sector delivery rate in sectors per second at `fad` for the
    /// loaded disc format and configured mode speed.
    #[must_use]
    pub const fn sector_rate(&self, fad: u32) -> u32 {
        crate::timing::sectors_per_second(self.s.mechanism.format, fad, self.s.mode.speed())
    }

    /// Duration in nanoseconds of one 32-byte G1 DMA burst for the active DMA
    /// transfer mode.
    #[must_use]
    pub const fn dma_burst_ns(&self) -> u64 {
        crate::timing::dma_burst_ns(self.s.transfer_modes[1])
    }

    /// Reads a register. The data register gives 16 bits, the others 8.
    pub fn read(&mut self, register: Register) -> u16 {
        let regs = &mut self.s.regs;
        match register {
            Register::Data => self.read_data(),
            Register::StatusCommand => {
                regs.interrupt = false;
                regs.status.into()
            }
            Register::AlternateStatus => regs.status.into(),
            Register::ErrorFeatures => regs.error.into(),
            Register::ReasonCount => regs.reason.into(),
            Register::SectorNumber => {
                let mechanism = &self.s.mechanism;
                sector_number(mechanism.status, mechanism.format).into()
            }
            Register::ByteCountLow => regs.byte_count & 0xFF,
            Register::ByteCountHigh => regs.byte_count >> 8,
            Register::DriveSelect => regs.drive_select.into(),
        }
    }

    /// Writes a register. Only the data register uses the high byte.
    pub fn write(&mut self, register: Register, value: u16) {
        let _ = self.write_observed(register, value);
    }

    /// Performs the same write as [`Self::write`] and reports any command
    /// at the point where the drive decides whether to accept it.
    pub fn write_observed(&mut self, register: Register, value: u16) -> Option<Submission> {
        let [low, _] = value.to_le_bytes();
        let regs = &mut self.s.regs;
        match register {
            Register::Data => {
                let packet = self.s.phase == Phase::Packet;
                self.write_data(value);
                if packet && self.s.phase == Phase::Execute {
                    return Some(Submission::Packet(self.s.regs.packet));
                }
            }
            Register::StatusCommand => {
                return Some(Submission::Ata {
                    opcode: low,
                    accepted: self.write_command(low),
                });
            }
            Register::AlternateStatus => regs.control = low,
            Register::ErrorFeatures => regs.features = low,
            Register::ReasonCount => regs.sector_count = low,
            Register::SectorNumber => {}
            Register::ByteCountLow => regs.byte_count = regs.byte_count & 0xFF00 | u16::from(low),
            Register::ByteCountHigh => {
                regs.byte_count = regs.byte_count & 0x00FF | u16::from(low) << 8;
            }
            Register::DriveSelect => regs.drive_select = low,
        }
        None
    }

    fn write_command(&mut self, value: u8) -> bool {
        let command = AtaCommand::from_byte(value);
        if command == Some(AtaCommand::SoftReset) {
            self.soft_reset();
            return true;
        }
        let busy = self.s.regs.status & STATUS_BSY != 0;
        let taken = !busy || command == Some(AtaCommand::Nop) && self.s.phase != Phase::Reset;
        if !taken {
            return false;
        }
        self.abandon();
        self.s.command = value;
        self.busy(Phase::Command);
        self.s.regs.interrupt = false;
        true
    }

    /// Drops the transfer of a command that did not finish.
    fn abandon(&mut self) {
        self.rest();
        self.s.transfer = Transfer::NONE;
    }

    /// The head stays where a read left it.
    fn rest(&mut self) {
        if self.s.mechanism.status == DriveStatus::Busy && self.s.mechanism.moving == Moving::Still
        {
            self.s.mechanism.status = DriveStatus::Pause;
        }
    }

    /// Quirk 5: everything but the lid, the disc and the drive select.
    fn soft_reset(&mut self) {
        let select = self.s.regs.drive_select;
        let control = self.s.regs.control;
        self.s.regs = GdRomState::reset();
        self.s.regs.drive_select = select;
        self.s.regs.control = control;
        self.busy(Phase::Reset);
        self.s.transfer = Transfer::NONE;
        self.s.mode = Mode::DEFAULT;
        self.s.sense = Sense::NONE;
        self.s.attention = Sense::WAS_RESET;
        let status = self.s.mechanism.status;
        self.load(!matches!(status, DriveStatus::Open | DriveStatus::NoDisc));
        if status == DriveStatus::Open {
            self.s.mechanism.status = status;
        }
    }

    pub(crate) const fn busy(&mut self, phase: Phase) {
        self.s.phase = phase;
        self.s.regs.status = STATUS_BSY;
    }

    /// The status bits of a drive that waits for the host.
    const fn ready(&self) -> u8 {
        if matches!(self.s.mechanism.moving, Moving::Still) {
            STATUS_DRDY | STATUS_DSC
        } else {
            STATUS_DRDY
        }
    }

    /// Ends the wait that [`Self::wait`] reports.
    ///
    /// # Errors
    /// The host could not supply the frame. Nothing has changed and the call
    /// can be repeated.
    pub fn elapse(&mut self, media: Option<&CdMedia>) -> Result<(), MediaFault> {
        match self.s.phase {
            Phase::Reset => {
                self.s.phase = Phase::Idle;
                self.s.regs.status = 0;
            }
            Phase::Command => self.ata_command(),
            Phase::Execute => self.execute(media)?,
            Phase::Block => self.offer_block(),
            Phase::Sector => self.fetch(media)?,
            Phase::Status => self.finish(Ok(())),
            Phase::Idle | Phase::Packet | Phase::DataIn | Phase::DataOut | Phase::Dma => {}
        }
        Ok(())
    }

    fn ata_command(&mut self) {
        match AtaCommand::from_byte(self.s.command) {
            Some(AtaCommand::Packet) => {
                self.s.phase = Phase::Packet;
                self.s.regs.packet_fill = 0;
                self.s.regs.reason = REASON_COD;
                self.s.regs.status = self.ready() | STATUS_DRQ;
            }
            Some(AtaCommand::IdentifyDevice) => {
                let data = self.identity.device;
                self.s.transfer.buffer[..IDENTIFY_LEN].copy_from_slice(&data);
                self.s.transfer.len = u16::try_from(IDENTIFY_LEN).unwrap_or(0);
                self.offer_block();
            }
            Some(AtaCommand::ExecuteDiagnostic) => {
                // Table 3.4: 01 is the result without a fault.
                self.end(0x01, 0);
            }
            Some(AtaCommand::SetFeatures) => {
                let count = self.s.regs.sector_count;
                let slot = match count >> 3 {
                    0 | 1 => 0,
                    2 | 4 => 1,
                    _ => 2,
                };
                let modes = &mut self.s.transfer_modes;
                match modes.get_mut(slot) {
                    Some(mode) if self.s.regs.features == FEATURE_TRANSFER_MODE => {
                        *mode = count;
                        self.end(0, 0);
                    }
                    _ => self.end(ERROR_ABRT, STATUS_CHECK),
                }
            }
            Some(AtaCommand::Nop | AtaCommand::SoftReset) | None => {
                self.end(ERROR_ABRT, STATUS_CHECK);
            }
        }
    }

    /// Ends an ATA command with its interrupt.
    const fn end(&mut self, error: u8, check: u8) {
        self.s.phase = Phase::Idle;
        self.s.regs.error = error;
        self.s.regs.status = self.ready() | check;
        self.s.regs.interrupt = true;
    }

    /// Ends a packet: the final status of its last step.
    pub(crate) fn finish(&mut self, result: Result<(), Sense>) {
        if result.is_ok() && self.s.phase == Phase::Status {
            self.leave_read();
        }
        self.s.regs.reason = REASON_IO | REASON_COD;
        match result {
            Ok(()) => self.end(0, 0),
            Err(sense) => {
                self.s.sense = sense;
                self.end(sense.key << 4, STATUS_CHECK);
            }
        }
    }

    /// After a read the head pauses, or goes on to the pre-read position.
    fn leave_read(&mut self) {
        self.rest();
        let next = core::mem::take(&mut self.s.transfer.next);
        if next != 0 && self.s.mechanism.status == DriveStatus::Pause {
            self.seek(next, Moving::ToPause);
        }
    }

    /// Makes `len` bytes of the buffer the answer of the packet.
    pub(crate) fn answer(&mut self, data: &[u8]) {
        if data.is_empty() {
            return self.finish(Ok(()));
        }
        self.s.transfer.buffer[..data.len()].copy_from_slice(data);
        self.s.transfer.len = u16::try_from(data.len()).unwrap_or(0);
        self.s.transfer.at = 0;
        self.offer_block();
    }

    /// Offers the next block of the buffer to the host.
    fn offer_block(&mut self) {
        self.next_block();
        self.s.phase = Phase::DataIn;
        self.s.regs.reason = REASON_IO;
    }

    /// Asks the host for `len` bytes.
    pub(crate) fn request(&mut self, len: u16) {
        self.s.transfer.len = len;
        self.s.transfer.at = 0;
        self.next_block();
        self.s.phase = Phase::DataOut;
        self.s.regs.reason = 0;
    }

    fn next_block(&mut self) {
        let transfer = &mut self.s.transfer;
        // The register is 16 bits wide, so an odd limit is rounded down.
        let limit = match transfer.limit & !1 {
            0 => u16::MAX,
            limit => limit,
        };
        let size = (transfer.len - transfer.at).min(limit);
        transfer.block_end = transfer.at + size;
        self.s.regs.byte_count = size;
        self.s.regs.status = self.ready() | STATUS_DRQ;
        self.s.regs.interrupt = true;
    }

    fn read_data(&mut self) -> u16 {
        if self.s.phase != Phase::DataIn {
            return 0;
        }
        let low = self.take_byte();
        let high = self.take_byte();
        self.block_done();
        u16::from_le_bytes([low, high])
    }

    /// The next byte of the block; past its end, zero.
    fn take_byte(&mut self) -> u8 {
        let transfer = &mut self.s.transfer;
        if transfer.at == transfer.block_end {
            return 0;
        }
        transfer.at += 1;
        transfer.buffer[usize::from(transfer.at) - 1]
    }

    fn write_data(&mut self, value: u16) {
        let bytes = value.to_le_bytes();
        match self.s.phase {
            Phase::Packet => {
                let regs = &mut self.s.regs;
                let at = usize::from(regs.packet_fill);
                if let Some(pair) = regs.packet.get_mut(at..at + 2) {
                    pair.copy_from_slice(&bytes);
                    regs.packet_fill += 2;
                }
                if usize::from(regs.packet_fill) >= PACKET_LEN {
                    self.busy(Phase::Execute);
                }
            }
            Phase::DataOut => {
                let transfer = &mut self.s.transfer;
                for byte in bytes {
                    if transfer.at < transfer.block_end {
                        transfer.buffer[usize::from(transfer.at)] = byte;
                        transfer.at += 1;
                    }
                }
                self.block_done();
            }
            _ => {}
        }
    }

    /// Goes on after the last word of a block.
    fn block_done(&mut self) {
        if self.s.transfer.at < self.s.transfer.block_end {
            return;
        }
        if self.s.phase == Phase::DataOut {
            if self.s.transfer.at < self.s.transfer.len {
                self.request_more();
            } else {
                let result = self.set_mode();
                self.busy(Phase::Status);
                if let Err(sense) = result {
                    self.finish(Err(sense));
                }
            }
        } else if self.s.transfer.at < self.s.transfer.len {
            self.busy(Phase::Block);
        } else if self.s.command == 0xA1 {
            // Identify ends with its last word, without another interrupt.
            self.s.phase = Phase::Idle;
            self.s.regs.status = self.ready();
        } else {
            self.buffer_done();
        }
    }

    fn request_more(&mut self) {
        self.next_block();
        self.s.regs.reason = 0;
    }

    fn buffer_done(&mut self) {
        self.busy(if self.s.transfer.sectors == 0 {
            Phase::Status
        } else {
            Phase::Sector
        });
    }

    /// Bytes ready for DMA.
    #[must_use]
    pub const fn dma_ready(&self) -> usize {
        match self.s.phase {
            Phase::Dma => (self.s.transfer.len - self.s.transfer.at) as usize,
            _ => 0,
        }
    }

    /// Moves bytes to the DMA channel and returns how many there were.
    pub fn dma_read(&mut self, out: &mut [u8]) -> usize {
        let count = self.dma_ready().min(out.len());
        if count == 0 {
            return 0;
        }
        let transfer = &mut self.s.transfer;
        let at = usize::from(transfer.at);
        out[..count].copy_from_slice(&transfer.buffer[at..at + count]);
        transfer.at += u16::try_from(count).unwrap_or(0);
        if transfer.at == transfer.len {
            self.buffer_done();
        }
        count
    }

    /// Notes how the host wants the data of this packet (quirk 3).
    pub(crate) const fn latch_transfer(&mut self) {
        self.s.transfer = Transfer {
            limit: self.s.regs.byte_count,
            dma: self.s.regs.features & FEATURES_DMA != 0,
            ..Transfer::NONE
        };
    }

    /// Starts a read. The addresses were checked.
    pub(crate) fn start_read(&mut self, fad: u32, sectors: u32, select: u8, next: u32) {
        let transfer = &mut self.s.transfer;
        transfer.fad = fad;
        transfer.sectors = sectors;
        transfer.select = select;
        transfer.next = next;
        if sectors == 0 {
            return self.finish(Ok(()));
        }
        let mechanism = &mut self.s.mechanism;
        mechanism.status = DriveStatus::Busy;
        mechanism.moving = Moving::Still;
        mechanism.playable = false;
        mechanism.audio = crate::packet::AUDIO_NONE;
        self.busy(Phase::Sector);
    }

    /// Puts the sector under the head in the buffer.
    fn fetch(&mut self, media: Option<&CdMedia>) -> Result<(), MediaFault> {
        let fad = self.s.transfer.fad;
        // The lid may have been opened, and closed again, since the packet.
        let mechanism = &self.s.mechanism;
        let reading = mechanism.status == DriveStatus::Busy && mechanism.moving == Moving::Still;
        let media = media.filter(|_| reading);
        let part = match media {
            None => Err(Sense::NO_DISC),
            Some(media) if fad >= media.lead_out() => Err(Sense::INVALID_ADDRESS),
            Some(media) if !media.contains_frame(fad) => Err(Sense::NOT_LOCATED),
            Some(media) => {
                let mut frame = Frame::default();
                media.read_normalized(fad, &mut frame)?;
                let xa = self.s.mechanism.format == DiscFormat::CdRomXa;
                select(&frame, self.s.transfer.select, xa).map(|range| {
                    let transfer = &mut self.s.transfer;
                    let data = &frame.raw[range];
                    transfer.buffer[..data.len()].copy_from_slice(data);
                    transfer.len = u16::try_from(data.len()).unwrap_or(0);
                })
            }
        };
        if let Err(sense) = part {
            self.s.sense_fad = fad;
            self.rest();
            self.finish(Err(sense));
            return Ok(());
        }
        self.s.mechanism.spinning = true;
        self.s.mechanism.head = fad + 1;
        let transfer = &mut self.s.transfer;
        transfer.at = 0;
        transfer.sectors -= 1;
        transfer.fad = fad + 1;
        if transfer.dma {
            transfer.block_end = transfer.len;
            self.s.phase = Phase::Dma;
        } else {
            self.offer_block();
        }
        Ok(())
    }

    /// Ends the motion that [`Self::motion`] reports.
    pub fn settle(&mut self, media: Option<&CdMedia>) {
        let mechanism = &mut self.s.mechanism;
        match (mechanism.moving, media) {
            (Moving::Loading, Some(media)) => {
                mechanism.format = disc_format(media);
                mechanism.head = start_position(mechanism.format);
                mechanism.status = DriveStatus::Pause;
            }
            (Moving::Loading, None) => {
                mechanism.status = DriveStatus::NoDisc;
            }
            (Moving::ToPause | Moving::ToPlay, _) => {
                mechanism.status = if mechanism.moving == Moving::ToPlay {
                    DriveStatus::Play
                } else {
                    DriveStatus::Pause
                };
                mechanism.head = mechanism.target;
            }
            (Moving::Opening, _) => return,
            (Moving::Still, _) => {
                if mechanism.status == DriveStatus::Pause && self.s.mode.standby() != 0 {
                    self.stop();
                }
                return;
            }
        }
        mechanism.spinning = mechanism.status != DriveStatus::NoDisc;
        mechanism.moving = Moving::Still;
        if self.s.regs.status & (STATUS_BSY | STATUS_DRDY) == STATUS_DRDY {
            self.s.regs.status |= STATUS_DSC;
        }
    }

    /// Home position, disc stopped.
    pub(crate) const fn stop(&mut self) {
        let mechanism = &mut self.s.mechanism;
        mechanism.status = DriveStatus::Standby;
        mechanism.moving = Moving::Still;
        mechanism.spinning = false;
        mechanism.playable = false;
        mechanism.head = FAD_OFFSET;
    }

    /// Sends the head to a position, to pause or to play there.
    pub(crate) const fn seek(&mut self, target: u32, then: Moving) {
        let mechanism = &mut self.s.mechanism;
        mechanism.status = DriveStatus::Seek;
        mechanism.moving = then;
        mechanism.target = target;
    }

    /// Forgets the disc and spins up the one inside, if any.
    fn load(&mut self, disc: bool) {
        self.s.mechanism = Mechanism {
            head: FAD_OFFSET,
            audio: crate::packet::AUDIO_NONE,
            status: if disc {
                DriveStatus::Busy
            } else {
                DriveStatus::NoDisc
            },
            moving: if disc { Moving::Loading } else { Moving::Still },
            ..Mechanism::default()
        };
    }

    /// The user opened the lid. A read in progress fails at its next sector.
    pub fn open_lid(&mut self) {
        self.load(false);
        self.s.mechanism.status = DriveStatus::Open;
    }

    /// The user closed the lid, with or without a disc inside.
    pub fn close_lid(&mut self, disc: bool) {
        self.load(disc);
        self.s.attention = Sense::LID_CLOSED;
    }
}
