// SPDX-License-Identifier: MPL-2.0
//! What differs from one drive to the next.

use alloc::vec::Vec;

use top_disc::CdMedia;
use top_scsi::{cd::Track, position::LEAD_IN_FRAMES, sense::Sense};

use crate::{Audio, BUFFER_BYTES, CLOCK_HZ, Cdb, PAGE_BYTES, PAGES, SECTOR_CLOCKS, State, command};

/// A drive model.
pub struct Profile {
    /// The whole reply to INQUIRY.
    pub inquiry: &'static [u8],
    /// Commands of the maker. The first call has no list. An answer of
    /// [`Reply::Receive`] brings a second one with the bytes the host sent.
    /// `None` leaves the command to the standard table.
    pub vendor: fn(&mut Unit<'_>, &Cdb, Option<&[u8]>) -> Option<Reply>,
    /// Mode pages in the order of "all pages".
    pub pages: &'static [Page],
    /// Medium type and device parameter in the header of MODE SENSE.
    pub mode_header: [u8; 2],
    /// Block formats that MODE SELECT accepts. The first one is the default.
    pub formats: &'static [Format],
    /// Bytes read ahead of the host at most.
    pub buffer: u32,
    pub timing: Timing,
    /// Sense data without a disc.
    pub no_medium: Sense,
    /// Sense data while the physical tray is open; falls back to `no_medium`.
    pub tray_open: Option<Sense>,
    /// Unit attention after a change of the disc.
    pub changed: Sense,
    /// Unit attention after a reset; `[0; 3]` suppresses reset attention.
    pub reset: Sense,
    /// Enforce non-zero LUN rejection from IDENTIFY or CDB byte 1.
    pub check_lun: bool,
    /// Stop audio playback with an error when playback reaches a data sector.
    pub stop_audio_on_data: bool,
    /// Keep pending sense across commands until REQUEST SENSE or a new error.
    pub keep_sense: bool,
}

/// A mode page. Parameters stand without the code and length bytes.
pub struct Page {
    pub code: u8,
    pub default: &'static [u8],
    /// Bits that MODE SELECT can change, as many bytes as `default`.
    pub changeable: &'static [u8],
}

/// A block format of the mode block descriptor.
pub struct Format {
    pub density: u8,
    pub length: u16,
    pub window: Window,
}

/// Which bytes of a sector its blocks hold.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Window {
    /// The 2048 bytes of user data, whatever the sector's mode. The block
    /// length divides them.
    User,
    /// Raw bytes from this offset, one block per sector, without a check.
    Raw(u16),
}

/// Times in clocks of [`CLOCK_HZ`].
pub struct Timing {
    /// From the last byte of a command or a parameter list to its effect.
    pub command: u32,
    /// Per sector while reading.
    pub sector: u32,
    /// Seek to a sector close by, and across a whole disc. Seeks between
    /// them are interpolated by distance.
    pub short_seek: u32,
    pub long_seek: u32,
    /// Until a stopped disc turns at speed.
    pub start: u32,
}

/// Sectors of the longest disc, for the interpolation of seeks.
const LONGEST: u32 = 360_000;

impl Timing {
    /// Clocks to move the head. A sector in sequence needs no seek.
    pub(crate) fn seek(&self, from: u32, to: u32) -> u32 {
        if from == to {
            return 0;
        }
        let range = u64::from(self.long_seek.saturating_sub(self.short_seek));
        let part = range * u64::from(from.abs_diff(to).min(LONGEST)) / u64::from(LONGEST);
        self.short_seek
            .saturating_add(u32::try_from(part).unwrap_or(u32::MAX))
    }
}

impl Profile {
    pub(crate) fn fits(&self) -> bool {
        self.pages.len() <= PAGES
            && self.pages.iter().all(|page| {
                page.default.len() <= PAGE_BYTES && page.changeable.len() == page.default.len()
            })
            && !self.formats.is_empty()
            && self.formats.iter().all(|format| match format.window {
                Window::User => format.length != 0 && 2048 % format.length == 0,
                Window::Raw(offset) => format.length != 0 && offset + format.length <= 2352,
            })
            && (2352..=BUFFER_BYTES).contains(&(self.buffer as usize))
    }
}

/// The answer to a command.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Reply {
    /// Good status without data.
    Done,
    /// Explicit SCSI status byte without data (for example CONDITION MET).
    Status(u8),
    /// Data for the host. The drive does not cut it to the allocation length.
    Data(Vec<u8>),
    /// The drive expects this many bytes from the host, at least one.
    Receive(u8),
    /// Check condition with this sense data.
    Error(Sense),
}

/// What a vendor command can see and do.
pub struct Unit<'a> {
    pub(crate) profile: &'a Profile,
    pub(crate) state: &'a mut State,
    pub(crate) disc: Option<&'a CdMedia>,
}

impl Unit<'_> {
    /// The disc in the drive.
    #[must_use]
    pub const fn disc(&self) -> Option<&CdMedia> {
        self.disc
    }

    /// Requires a closed tray with a non-empty disc.
    ///
    /// # Errors
    /// Returns the profile's tray-open or no-medium sense data.
    pub fn ready(&self) -> Result<&CdMedia, Sense> {
        if self.state.tray_open {
            return Err(self.profile.tray_open.unwrap_or(self.profile.no_medium));
        }
        self.disc
            .filter(|disc| last_track(disc) != 0)
            .ok_or(self.profile.no_medium)
    }

    /// Consumes pending sense data, falling back to unit attention.
    pub fn take_sense(&mut self) -> Sense {
        let mut sense = core::mem::take(&mut self.state.sense);
        if sense == [0; 3] {
            sense = core::mem::take(&mut self.state.attention);
        }
        self.state.has_information = false;
        sense
    }

    /// Number of the last track; 0 without a disc.
    #[must_use]
    pub fn last_track(&self) -> u8 {
        self.disc.map_or(0, last_track)
    }

    /// Start and flags of a track.
    #[must_use]
    pub fn track(&self, number: u8) -> Option<Track> {
        track(self.disc?, number)
    }

    /// Sector where the lead-out starts.
    #[must_use]
    pub fn lead_out(&self) -> Option<u32> {
        self.disc.map(lead_out)
    }

    /// Active audio transport state.
    #[must_use]
    pub const fn audio(&self) -> Audio {
        self.state.audio()
    }

    /// Last CRC-valid ADR=1 Q subchannel record.
    #[must_use]
    pub const fn q_subcode(&self) -> [u8; 12] {
        self.state.q_adr1
    }

    /// Selected block length in bytes.
    #[must_use]
    pub const fn block_length(&self) -> u16 {
        self.profile.formats[self.state.format as usize].length
    }

    /// Index of the selected block format in [`Profile::formats`].
    #[must_use]
    pub const fn format_index(&self) -> u8 {
        self.state.format
    }

    /// Selects a block format by index into [`Profile::formats`].
    pub const fn set_format(&mut self, index: u8) -> bool {
        if (index as usize) < self.profile.formats.len() {
            self.state.format = index;
            true
        } else {
            false
        }
    }

    /// Current parameters of mode page `code`.
    #[must_use]
    pub fn mode_page(&self, code: u8) -> Option<&[u8]> {
        let (page, current) = self
            .profile
            .pages
            .iter()
            .zip(&self.state.pages)
            .find(|(page, _)| page.code == code)?;
        Some(&current[..page.default.len()])
    }

    /// Mutable parameters of mode page `code`.
    pub fn mode_page_mut(&mut self, code: u8) -> Option<&mut [u8]> {
        let (page, current) = self
            .profile
            .pages
            .iter()
            .zip(&mut self.state.pages)
            .find(|(page, _)| page.code == code)?;
        Some(&mut current[..page.default.len()])
    }

    /// Restores the default block format, mode pages and vendor mode bytes.
    pub fn reset_modes(&mut self) {
        self.state.format = 0;
        self.state.pages = [[0; PAGE_BYTES]; PAGES];
        for (page, model) in self.state.pages.iter_mut().zip(self.profile.pages) {
            for (byte, default) in page.iter_mut().zip(model.default) {
                *byte = *default;
            }
        }
        self.state.vendor = [0; 4];
    }

    /// Profile-defined persistent mode bytes.
    #[must_use]
    pub const fn vendor_bytes(&self) -> &[u8; 4] {
        &self.state.vendor
    }

    /// Mutable profile-defined persistent mode bytes.
    pub const fn vendor_bytes_mut(&mut self) -> &mut [u8; 4] {
        &mut self.state.vendor
    }

    /// Stops any active audio playback.
    pub const fn stop_audio(&mut self) {
        self.state.end_audio(Audio::Stopped);
    }

    /// Starts or seeks audio playback over `start..end`. Does nothing when
    /// `start == end`.
    ///
    /// # Errors
    /// Returns [`command::ADDRESS_RANGE`] if `start > end`.
    pub fn start_audio(&mut self, start: u32, end: u32, paused: bool) -> Result<(), Sense> {
        if start > end {
            return Err(command::ADDRESS_RANGE);
        }
        if start == end {
            return Ok(());
        }
        let timing = &self.profile.timing;
        let seek = timing.seek(self.state.head, start);
        let spin = if self.state.spinning { 0 } else { timing.start };
        let state = &mut *self.state;
        state.end_audio(Audio::Stopped);
        state.spinning = true;
        state.head = start;
        state.audio = if paused {
            Audio::Paused
        } else {
            Audio::Playing
        } as u8;
        state.audio_timer = seek.saturating_add(spin);
        state.audio_start = start;
        state.audio_sector = start;
        state.audio_end = end;
        Ok(())
    }

    /// Updates the playback endpoint and loop/mute flags of active audio.
    ///
    /// # Errors
    /// Fails with sequence error `[5, 0x2C, 0]` when audio is stopped.
    pub const fn set_audio_end(
        &mut self,
        end: u32,
        loop_play: bool,
        muted: bool,
    ) -> Result<(), Sense> {
        if !matches!(
            self.state.audio(),
            Audio::Playing | Audio::Paused | Audio::Scanning
        ) {
            return Err([5, 0x2C, 0]);
        }
        self.state.audio_scan_step = 0;
        self.state.audio_scan_end = 0;
        self.state.audio_loop = loop_play;
        self.state.audio_mute = muted;
        if end <= self.state.audio_sector {
            if self.state.audio_loaded {
                // Finish the staged sector, then stop or loop at its end.
                self.state.audio_end = self.state.audio_sector.saturating_add(1);
                self.state.audio = Audio::Playing as u8;
            } else if loop_play && self.state.audio_start < end {
                self.state.audio_sector = self.state.audio_start;
                self.state.audio_end = end;
                self.state.audio = Audio::Playing as u8;
            } else {
                self.state.end_audio(Audio::Completed);
            }
        } else {
            self.state.audio_end = end;
            self.state.audio = Audio::Playing as u8;
        }
        Ok(())
    }

    /// Switches active audio into forward or reverse sector scan.
    pub const fn scan_audio(&mut self, end: u32, step: i16) {
        if step != 0
            && matches!(
                self.state.audio(),
                Audio::Playing | Audio::Paused | Audio::Scanning
            )
        {
            self.state.audio_scan_end = end;
            self.state.audio_scan_step = step;
            self.state.audio = Audio::Scanning as u8;
        }
    }

    /// Pauses or resumes active audio.
    ///
    /// # Errors
    /// Fails with sequence error `[5, 0x2C, 0]` when audio is stopped.
    pub const fn pause_audio(&mut self, resume: bool) -> Result<(), Sense> {
        if !matches!(
            self.state.audio(),
            Audio::Playing | Audio::Paused | Audio::Scanning
        ) {
            return Err([5, 0x2C, 0]);
        }
        if resume {
            self.state.audio = if self.state.audio_scan_step != 0 {
                Audio::Scanning
            } else {
                Audio::Playing
            } as u8;
        } else {
            self.state.audio_scan_step = 0;
            self.state.audio_scan_end = 0;
            if self.state.audio_sector >= self.state.audio_end {
                self.state.audio_end = self.state.audio_sector.saturating_add(1);
            }
            self.state.audio = Audio::Paused as u8;
        }
        Ok(())
    }

    /// Asks the owner to eject the disc.
    ///
    /// # Errors
    /// Refuses with the standard sense data while the guest has locked it.
    pub const fn eject(&mut self) -> Result<(), Sense> {
        if self.state.locked {
            return Err(command::LOCKED);
        }
        self.state.end_audio(Audio::Stopped);
        self.state.eject = true;
        self.state.spinning = false;
        Ok(())
    }
}

pub fn last_track(disc: &CdMedia) -> u8 {
    u8::try_from(disc.tracks().len()).unwrap_or_default()
}

pub fn track(disc: &CdMedia, number: u8) -> Option<Track> {
    let track = disc.tracks().get(usize::from(number.checked_sub(1)?))?;
    Some(Track {
        lba: track.index_one.saturating_sub(LEAD_IN_FRAMES),
        adr: 1,
        control: if track.data { 4 } else { 0 },
    })
}

pub const fn lead_out(disc: &CdMedia) -> u32 {
    disc.lead_out().saturating_sub(LEAD_IN_FRAMES)
}

fn no_vendor(_: &mut Unit<'_>, _: &Cdb, _: Option<&[u8]>) -> Option<Reply> {
    None
}

/// A plain drive of `speed` times the audio rate, as a start for a profile:
/// blocks of 2048 bytes, no mode pages, no vendor commands, and round times
/// that no drive was measured for (`U-5057`).
#[must_use]
pub const fn standard(inquiry: &'static [u8], speed: u32) -> Profile {
    Profile {
        inquiry,
        vendor: no_vendor,
        pages: &[],
        mode_header: [0, 0],
        formats: &[Format {
            density: 0,
            length: 2048,
            window: Window::User,
        }],
        buffer: 65_536,
        timing: Timing {
            command: CLOCK_HZ / 5_000,
            sector: SECTOR_CLOCKS / speed,
            short_seek: CLOCK_HZ / 50,
            long_seek: CLOCK_HZ * 2 / 5,
            start: CLOCK_HZ,
        },
        no_medium: [2, 0x3A, 0],
        tray_open: None,
        changed: [6, 0x28, 0],
        reset: [6, 0x29, 0],
        check_lun: true,
        stop_audio_on_data: true,
        keep_sense: false,
    }
}
