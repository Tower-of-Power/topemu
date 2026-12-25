// SPDX-License-Identifier: MPL-2.0
//! What each packet does. The packet table is in [`crate::packet`].

use top_disc::{CdMedia, Frame, MediaFault, SectorKind};

use crate::drive::{GdRom, Moving, Phase};
use crate::modes::MODE_LEN;
use crate::packet::{
    AUDIO_ENDED, AUDIO_FAILED, AUDIO_NONE, AUDIO_PAUSED, AUDIO_PLAYING, PacketCommand, address,
    field16, field24, toc_selects_high_density,
};
use crate::regs::{DiscFormat, DriveStatus, sector_number};
use crate::reply::{position, session, subcode_q, toc};
use crate::sector::SECTOR_LEN;
use crate::sense::Sense;
use crate::{FAD_OFFSET, packet::PACKET_LEN};

/// The repeat count that never ends.
const ENDLESS: u8 = 15;
/// Length of the reply that ends the disc check.
const CHECK_REPLY_LEN: usize = 1012;
/// Length of the first record in the disc check reply (quirk 17).
const CHECK_RECORD_LEN: u8 = 3;
/// Result byte for a disc the boot ROM may start: bits 0..=4 set, including
/// bit 4 (`0x10`) tested by the boot ROM (quirk 17, U-5260).
const CHECK_PASSED: u8 = 0x1F;
/// The error block starts with this byte.
const ERROR_BLOCK: u8 = 0xF0;

/// The first `len` bytes of `block` from `start`.
fn part(block: &[u8], start: u8, len: usize) -> Result<&[u8], Sense> {
    if start & 1 != 0 {
        return Err(Sense::INVALID_PARAMETER);
    }
    let rest = block.get(usize::from(start)..).unwrap_or(&[]);
    Ok(&rest[..len.min(rest.len())])
}

/// A position a packet may name: inside the program area.
fn checked(media: &CdMedia, fad: Option<u32>) -> Result<u32, Sense> {
    let fad = fad.ok_or(Sense::INVALID_PARAMETER)?;
    if (FAD_OFFSET..media.lead_out()).contains(&fad) {
        Ok(fad)
    } else {
        Err(Sense::INVALID_ADDRESS)
    }
}

impl GdRom {
    /// Runs the packet that was received.
    pub(crate) fn execute(&mut self, media: Option<&CdMedia>) -> Result<(), MediaFault> {
        let packet = self.s.regs.packet;
        let command = PacketCommand::from_byte(packet[0]);
        // The only packet that needs a frame at once. Read before anything
        // changes, so that the owner can repeat the call after a fault.
        let mut frame = Frame::default();
        if let (Some(PacketCommand::GetSubcode), Some(media)) = (command, media)
            && packet[1].trailing_zeros() >= 4
            && media.contains_frame(self.s.mechanism.head)
        {
            media.read_normalized(self.s.mechanism.head, &mut frame)?;
        }
        self.latch_transfer();
        let sense = (self.s.sense, self.s.sense_fad);
        (self.s.sense, self.s.sense_fad) = (Sense::NONE, 0);
        let result = match command {
            None => Err(Sense::UNSUPPORTED),
            Some(PacketCommand::RequestError) => {
                self.request_error(sense, packet[4]);
                Ok(())
            }
            Some(PacketCommand::RequestStatus) => self.request_status(&packet, media),
            Some(PacketCommand::RequestMode) => {
                let block = self.s.mode.block(&self.identity);
                part(&block, packet[2], packet[4].into()).map(|data| self.answer(data))
            }
            Some(PacketCommand::SetMode) => self.receive_mode(&packet),
            Some(PacketCommand::OpenTray) => {
                self.open_tray();
                Ok(())
            }
            Some(command) => self
                .ready_disc(media)
                .and_then(|media| self.disc_command(command, &packet, media, &frame)),
        };
        if let Err(sense) = result {
            self.finish(Err(sense));
        }
        Ok(())
    }

    /// The disc, if the drive can use it (quirk 6).
    fn ready_disc<'a>(&mut self, media: Option<&'a CdMedia>) -> Result<&'a CdMedia, Sense> {
        let status = self.s.mechanism.status;
        if status == DriveStatus::Busy {
            return Err(Sense::BUSY);
        }
        let attention = core::mem::take(&mut self.s.attention);
        if attention != Sense::NONE {
            return Err(attention);
        }
        media
            .filter(|_| !matches!(status, DriveStatus::Open | DriveStatus::NoDisc))
            .ok_or(Sense::NO_DISC)
    }

    fn disc_command(
        &mut self,
        command: PacketCommand,
        packet: &[u8; PACKET_LEN],
        media: &CdMedia,
        frame: &Frame,
    ) -> Result<(), Sense> {
        match command {
            PacketCommand::GetToc => {
                let high = toc_selects_high_density(packet);
                let block = toc(media, high).ok_or(Sense::WRONG_MEDIA)?;
                self.answer(part(&block, 0, field16(packet, 3).into())?);
            }
            PacketCommand::RequestSession => {
                let body = session(media, packet[2]).ok_or(Sense::INVALID_PARAMETER)?;
                let mut block = [0; 6];
                block[0] = self.s.mechanism.status as u8;
                block[2..].copy_from_slice(&body);
                self.answer(part(&block, 0, packet[4].into())?);
            }
            PacketCommand::Play => self.play(packet, media)?,
            PacketCommand::Seek => self.seek_packet(packet, media)?,
            PacketCommand::Scan => self.scan(packet)?,
            PacketCommand::Read => {
                let msf = packet[1] & 1 != 0;
                let fad = checked(media, address(packet, 2, msf))?;
                self.start_read(fad, field24(packet, 8), packet[1], 0);
            }
            PacketCommand::Read2 => {
                let msf = packet[1] & 1 != 0;
                let fad = checked(media, address(packet, 2, msf))?;
                let next = checked(media, address(packet, 8, msf))?;
                self.start_read(fad, field16(packet, 6).into(), packet[1], next);
            }
            PacketCommand::GetSubcode => self.subcode(packet, media, frame)?,
            PacketCommand::CheckResult => {
                // Quirk 17.
                let allowed = matches!(
                    self.s.mechanism.format,
                    DiscFormat::GdRom | DiscFormat::CdRomXa
                );
                if !allowed {
                    self.stop();
                }
                let mut reply = [0; CHECK_REPLY_LEN];
                reply[1] = CHECK_RECORD_LEN;
                if allowed {
                    reply[usize::from(CHECK_RECORD_LEN) - 1] = CHECK_PASSED;
                }
                self.answer(&reply);
            }
            // Test unit and the start of the check: the drive is ready.
            _ => self.finish(Ok(())),
        }
        Ok(())
    }

    fn request_error(&mut self, (sense, fad): (Sense, u32), len: u8) {
        let [f3, f2, f1, f0] = fad.to_be_bytes();
        let block = [
            ERROR_BLOCK,
            0,
            sense.key,
            0,
            f3,
            f2,
            f1,
            f0,
            sense.code,
            sense.qualifier,
        ];
        self.answer(&block[..usize::from(len).min(block.len())]);
    }

    fn request_status(
        &mut self,
        packet: &[u8; PACKET_LEN],
        media: Option<&CdMedia>,
    ) -> Result<(), Sense> {
        let mechanism = &self.s.mechanism;
        let at = media.map_or_else(Default::default, |media| position(media, mechanism.head));
        let [_, f2, f1, f0] = mechanism.head.to_be_bytes();
        let block = [
            mechanism.status as u8,
            sector_number(DriveStatus::Busy, mechanism.format) | mechanism.repeat,
            at.control,
            at.track,
            at.index,
            f2,
            f1,
            f0,
            0,
            0,
        ];
        self.answer(part(&block, packet[2], packet[4].into())?);
        Ok(())
    }

    fn receive_mode(&mut self, packet: &[u8; PACKET_LEN]) -> Result<(), Sense> {
        let len = part(&[0; MODE_LEN], packet[2], packet[4].into())?.len();
        if len == 0 {
            self.finish(Ok(()));
        } else {
            self.s.transfer.offset = packet[2];
            self.request(u16::try_from(len).unwrap_or(0));
        }
        Ok(())
    }

    /// Takes the bytes of a set mode packet. A bad one changes nothing.
    pub(crate) fn set_mode(&mut self) -> Result<(), Sense> {
        let transfer = &self.s.transfer;
        let data = &transfer.buffer[..usize::from(transfer.len)];
        self.s.mode = self.s.mode.with(transfer.offset.into(), data)?;
        Ok(())
    }

    /// The read speed the host asked for: 0 the fastest, 1 to 7 standard
    /// speed and 2, 4, 6, 8, 10 and 12 times it.
    #[must_use]
    pub const fn read_speed(&self) -> u8 {
        self.s.mode.speed()
    }

    /// The lid is opened by hand: the drive stops and waits (quirk 7).
    fn open_tray(&mut self) {
        if self.s.mechanism.status != DriveStatus::Open {
            self.stop();
            self.s.mechanism.status = DriveStatus::Busy;
            self.s.mechanism.moving = Moving::Opening;
        }
        self.finish(Ok(()));
    }

    fn play(&mut self, packet: &[u8; PACKET_LEN], media: &CdMedia) -> Result<(), Sense> {
        let kind = packet[1] & 7;
        if kind == 7 {
            self.can_continue()?;
            let head = self.s.mechanism.head;
            self.seek(head, Moving::ToPlay);
        } else {
            let msf = match kind {
                1 => false,
                2 => true,
                _ => return Err(Sense::INVALID_PARAMETER),
            };
            let mut start = checked(media, address(packet, 2, msf))?;
            if media
                .layout()
                .is_some_and(|layout| layout.track_at(start).is_none())
            {
                // Between two sessions: the next program area.
                let next = media.tracks().iter().find(|track| track.index_one > start);
                start = next.ok_or(Sense::INVALID_ADDRESS)?.index_one;
            }
            let end = address(packet, 8, msf).ok_or(Sense::INVALID_PARAMETER)?;
            let end = match end {
                0 => media.lead_out(),
                end => end.min(media.lead_out()),
            };
            if end <= start {
                return Err(Sense::INVALID_PARAMETER);
            }
            let mechanism = &mut self.s.mechanism;
            mechanism.start = start;
            mechanism.end = end;
            mechanism.repeat = packet[6] & 15;
            mechanism.playable = true;
            self.seek(start, Moving::ToPlay);
        }
        self.s.mechanism.audio = AUDIO_PLAYING;
        self.finish(Ok(()));
        Ok(())
    }

    /// Playing can go on, and a scan can start, only after a play packet.
    const fn can_continue(&self) -> Result<(), Sense> {
        let mechanism = &self.s.mechanism;
        let state = matches!(
            mechanism.status,
            DriveStatus::Play | DriveStatus::Pause | DriveStatus::Scan
        );
        if mechanism.playable && state {
            Ok(())
        } else {
            Err(Sense::INVALID_FIELD)
        }
    }

    fn seek_packet(&mut self, packet: &[u8; PACKET_LEN], media: &CdMedia) -> Result<(), Sense> {
        let kind = packet[1] & 7;
        match kind {
            1 | 2 => {
                let target = checked(media, address(packet, 2, kind == 2))?;
                self.s.mechanism.playable = false;
                self.s.mechanism.audio = AUDIO_NONE;
                self.seek(target, Moving::ToPause);
            }
            3 => {
                self.stop();
                self.s.mechanism.audio = AUDIO_NONE;
            }
            4 => {
                let mechanism = &mut self.s.mechanism;
                if mechanism.audio == AUDIO_PLAYING {
                    mechanism.audio = AUDIO_PAUSED;
                }
                if mechanism.spinning {
                    mechanism.status = DriveStatus::Pause;
                    mechanism.moving = Moving::Still;
                } else {
                    let head = mechanism.head;
                    self.seek(head, Moving::ToPause);
                }
            }
            _ => return Err(Sense::INVALID_PARAMETER),
        }
        self.finish(Ok(()));
        Ok(())
    }

    fn scan(&mut self, packet: &[u8; PACKET_LEN]) -> Result<(), Sense> {
        self.can_continue()?;
        let mechanism = &mut self.s.mechanism;
        mechanism.status = DriveStatus::Scan;
        mechanism.audio = AUDIO_PLAYING;
        mechanism.backwards = packet[2] & 1 != 0;
        mechanism.speed = match packet[3] {
            0..=2 => 2,
            3..=5 => 5,
            6..=9 => 9,
            _ => 16,
        };
        self.finish(Ok(()));
        Ok(())
    }

    fn subcode(
        &mut self,
        packet: &[u8; PACKET_LEN],
        media: &CdMedia,
        frame: &Frame,
    ) -> Result<(), Sense> {
        let format = packet[1] & 15;
        let audio = self.s.mechanism.audio;
        let mut block = [0; 100];
        block[1] = audio;
        let used = match format {
            0 => {
                block[4..].copy_from_slice(&frame.subcode);
                100
            }
            1 => {
                block[..14].copy_from_slice(&subcode_q(media, self.s.mechanism.head, audio));
                14
            }
            // Catalogue number and recording code, both "not found".
            2 | 3 => {
                block[4] = format;
                24
            }
            _ => return Err(Sense::INVALID_PARAMETER),
        };
        block[3] = used;
        if matches!(audio, AUDIO_ENDED | AUDIO_FAILED) {
            self.s.mechanism.audio = AUDIO_NONE;
        }
        let block = &block[..usize::from(used)];
        self.answer(part(block, 0, field16(packet, 3).into())?);
        Ok(())
    }

    /// Whether the head is following an audio range. The owner then takes
    /// one frame every 1/75 second with [`Self::play_frame`].
    #[must_use]
    pub fn is_playing(&self) -> bool {
        matches!(
            self.s.mechanism.status,
            DriveStatus::Play | DriveStatus::Scan
        )
    }

    /// Puts the 588 stereo samples under the head in `out` and moves on. A
    /// data sector is silent. Nothing to play gives silence too.
    ///
    /// # Errors
    /// The host could not supply the frame. Nothing has changed and the call
    /// can be repeated.
    pub fn play_frame(
        &mut self,
        media: Option<&CdMedia>,
        out: &mut [u8; SECTOR_LEN],
    ) -> Result<(), MediaFault> {
        out.fill(0);
        let head = self.s.mechanism.head;
        let Some(media) = media.filter(|_| self.is_playing()) else {
            return Ok(());
        };
        if !media.contains_frame(head) {
            // The lead-out of a session that is not the last one.
            self.halt(AUDIO_ENDED);
            return Ok(());
        }
        let mut frame = Frame::default();
        media.read_normalized(head, &mut frame)?;
        if frame.kind == SectorKind::Audio {
            *out = frame.raw;
        }
        if self.s.mechanism.status == DriveStatus::Scan {
            self.scan_on(media.lead_out());
        } else {
            self.play_on(media.lead_out());
        }
        Ok(())
    }

    fn halt(&mut self, audio: u8) {
        self.s.mechanism.status = DriveStatus::Pause;
        self.s.mechanism.audio = audio;
    }

    fn play_on(&mut self, lead_out: u32) {
        let mechanism = &mut self.s.mechanism;
        mechanism.head += 1;
        if mechanism.head < mechanism.end && mechanism.head < lead_out {
            return;
        }
        if mechanism.repeat == 0 || mechanism.head >= lead_out {
            mechanism.head -= 1;
            return self.halt(AUDIO_ENDED);
        }
        if mechanism.repeat != ENDLESS {
            mechanism.repeat -= 1;
        }
        let start = mechanism.start;
        self.seek(start, Moving::ToPlay);
    }

    fn scan_on(&mut self, lead_out: u32) {
        let mechanism = &mut self.s.mechanism;
        let step = u32::from(mechanism.speed);
        let head = if mechanism.backwards {
            mechanism.head.saturating_sub(step)
        } else {
            mechanism.head + step
        };
        mechanism.head = head.clamp(FAD_OFFSET, lead_out - 1);
        if mechanism.head != head {
            self.halt(AUDIO_PAUSED);
        }
    }

    /// Whether the drive is between two packets with nothing to do.
    #[must_use]
    pub fn is_idle(&self) -> bool {
        self.s.phase == Phase::Idle
    }
}
