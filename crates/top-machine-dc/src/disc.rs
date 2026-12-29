// SPDX-License-Identifier: MPL-2.0
//! The lid of the drive, the disc under it, and the music on its way to the
//! sound chip.

use alloc::boxed::Box;

use top_disc::{CdMedia, DiscSet, Lid, LidAction, LidError, MediaFault};
use top_gdrom::sector::SECTOR_LEN;
use top_gdrom::{GdRom, Identity, Wait};
use top_state::Pod;

use crate::console::Console;

/// Stereo samples of an audio frame.
const SAMPLES: u16 = 588;

/// What the user did to the drive, and the audio frame that is playing.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod)]
pub struct Disc {
    #[id(1)]
    open: bool,
    /// Position in the set, whether the lid is open or not.
    #[id(2)]
    inside: Option<u8>,
    #[id(3)]
    block: [u8; SECTOR_LEN],
    /// Next sample of the block; its length when nothing is left.
    #[id(4)]
    #[range(0..589)]
    at: u16,
}

impl Disc {
    /// The first disc of the set under a closed lid.
    pub fn new(discs: &DiscSet) -> Self {
        Self {
            open: false,
            inside: (!discs.discs().is_empty()).then_some(0),
            block: [0; SECTOR_LEN],
            at: SAMPLES,
        }
    }

    pub const fn is_open(&self) -> bool {
        self.open
    }

    pub const fn inside(&self) -> Option<u8> {
        self.inside
    }

    #[cfg(test)]
    pub const fn put_in(&mut self, disc: u8) {
        self.inside = Some(disc);
    }

    /// Whether a set of `discs` discs can have this.
    pub fn is_valid(&self, discs: usize) -> bool {
        self.inside.is_none_or(|disc| usize::from(disc) < discs)
    }

    /// Forgets the music that has not been heard.
    pub const fn silence(&mut self) {
        self.at = SAMPLES;
    }

    const fn is_spent(&self) -> bool {
        self.at == SAMPLES
    }

    fn play(&mut self, block: &[u8; SECTOR_LEN]) {
        self.block = *block;
        self.at = 0;
    }

    /// The next sample, left and right.
    pub fn sample(&mut self) -> [i16; 2] {
        let at = 4 * usize::from(self.at);
        let Some(&[a, b, c, d]) = self
            .block
            .as_slice()
            .get(at..)
            .and_then(<[u8]>::first_chunk)
        else {
            return [0; 2];
        };
        self.at += 1;
        [i16::from_le_bytes([a, b]), i16::from_le_bytes([c, d])]
    }

    /// The disc that the drive can read.
    fn under_lid<'a>(&self, discs: &'a DiscSet) -> Option<&'a CdMedia> {
        discs.disc(self.inside.filter(|_| !self.open)?)
    }

    /// The drive after power on, with what is in it.
    pub fn drive(&self, discs: &DiscSet) -> GdRom {
        let mut drive = GdRom::new(Identity::RETAIL, self.under_lid(discs));
        if self.open {
            drive.open_lid();
        }
        drive
    }
}

/// What the drive has done at a tick, before the machine takes it.
pub struct Read {
    pub drive: GdRom,
    /// The audio frame that starts.
    block: Option<Box<[u8; SECTOR_LEN]>>,
}

impl Console {
    /// Lets the drive do its work of `tick`, music first. Only here can the
    /// host fail, and then nothing has changed.
    pub fn read_disc(&self, tick: u64) -> Result<Option<Read>, MediaFault> {
        let schedule = &self.schedule;
        let music =
            schedule.sample == tick && self.disc.is_spent() && self.board.drive.is_playing();
        let work = schedule.drive_wait == Some(tick);
        if !(music || work) {
            return Ok(None);
        }
        let media = self.disc.under_lid(&self.discs);
        let mut drive = self.board.drive.clone();
        let mut block = None;
        if music {
            let mut frame = Box::new([0; SECTOR_LEN]);
            drive.play_frame(media, &mut frame)?;
            block = Some(frame);
        }
        if work {
            drive.elapse(media)?;
        }
        Ok(Some(Read { drive, block }))
    }

    /// The sample that the drive gives the sound chip now.
    pub fn disc_sample(&mut self, read: Option<&Read>) -> [i16; 2] {
        if let Some(block) = read.and_then(|read| read.block.as_deref()) {
            self.disc.play(block);
        }
        self.disc.sample()
    }

    /// Ends the motion of the drive's mechanism.
    pub fn settle_drive(&mut self) {
        let media = self.disc.under_lid(&self.discs);
        self.board.with_drive(|drive| drive.settle(media));
    }

    /// One thing that the user does to the drive.
    pub fn move_lid(&mut self, action: LidAction) -> Result<(), LidError> {
        let before = self.disc.open;
        let mut lid = Lid::from_parts(&self.discs, before, self.disc.inside).unwrap_or_default();
        lid.apply(&self.discs, action)?;
        self.disc.open = lid.is_open();
        self.disc.inside = lid.disc();
        if before != lid.is_open() {
            self.disc.silence();
            self.board.with_drive(|drive| {
                if before {
                    drive.close_lid(lid.disc().is_some());
                } else {
                    drive.open_lid();
                }
            });
            if lid.is_open() && matches!(self.board.drive.wait(), Some(Wait::Sector { .. })) {
                self.schedule.drive_wait = None;
            }
        }
        Ok(())
    }

    /// Puts the lid and the disc as they are in `other`, with a drive that
    /// was just switched on.
    pub fn take_disc(&mut self, other: &Disc) {
        self.disc.open = other.open;
        self.disc.inside = other.inside;
        let drive = self.disc.drive(&self.discs);
        self.board.with_drive(|slot| *slot = drive);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_block_has_588_samples_and_then_there_is_silence() {
        let mut disc = Disc::new(&DiscSet::default());
        assert_eq!((disc.inside(), disc.sample()), (None, [0; 2]));
        let mut block = [0; SECTOR_LEN];
        for (n, bytes) in (0_u16..).zip(block.chunks_exact_mut(2)) {
            bytes.copy_from_slice(&0xFF00_u16.wrapping_add(n).to_le_bytes());
        }
        disc.play(&block);
        for n in 0..588_i16 {
            assert_eq!(disc.sample(), [-256 + 2 * n, -255 + 2 * n]);
        }
        assert!(disc.is_spent());
        assert_eq!(disc.sample(), [0; 2]);
        assert!(disc.is_spent());
    }
}
