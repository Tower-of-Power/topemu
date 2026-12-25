// SPDX-License-Identifier: MPL-2.0
//! PC-FX CD target, profile and mounted disc index.
//!
//! Uses the shared [`top_scsi_cdrom::CdDrive`] with the PC-FX NEC drive
//! profile: inquiry text, vendor commands (`$0D`, `$34`, `$49`/`$A9`, `$D2`,
//! `$D8`–`$DE`), PC-FX sense codes, 2× sector timing, 44.1 kHz CD-DA pitch /
//! de-emphasis / subcode delivery, and mode pages (`$28`–`$2B`, `$0E` and
//! legacy page `$00`). KING owns the initiator and observes its bus and
//! subcode.

use alloc::{boxed::Box, vec::Vec};

use top_scsi::{
    bus::ScsiBus,
    cd::{self, Track, set_length},
    command::{address, allocation as long_allocation, count},
    position::{LEAD_IN_FRAMES, bcd, bcd_frames, bcd_msf, unbcd},
    sense::{CONDITION_MET, Sense, fixed},
};
use top_scsi_cdrom::{
    Audio, AudioSample, CdDrive, Cdb, Format, Page, Profile, Reply,
    SECTOR_CLOCKS as DRIVE_SECTOR_CLOCKS, SectorRead, State as ScsiState, Timing, Unit, Window,
    standard,
};
use top_state::{MemBlock, MemId, Pod, StateError, file::Schema};

use crate::{CdMedia, MediaFault};

/// Scalar drive continuation chunk, owned by the PC-FX board on `top-scsi-cdrom`.
pub const SCHEMA: Schema<DriveState> = Schema {
    tag: *b"CD00",
    version: 2,
    previous: None,
};
/// FIFO and staged CD-DA main channel and subcode.
pub const BUFFER_ID: MemId = MemId {
    path: *b"CD00",
    key: 1,
};

/// Exact rational conversion from PC-FX master/KING clocks
/// (`236_250_000 / 11 Hz`) to [`top_scsi_cdrom::CLOCK_HZ`] (`16_934_400 Hz`):
/// `16_934_400 / (236_250_000 / 11) = 2_464 / 3_125`.
const DRIVE_NUM: u32 = 2_464;
const DRIVE_DEN: u32 = 3_125;
const DRIVE_DEN_U16: u16 = 3_125;
/// Exact 2× data sector duration in drive clocks (`16_934_400 / 150`).
const PCFX_DRIVE_SECTOR_CLOCKS: u32 = DRIVE_SECTOR_CLOCKS / 2;
/// KING clocks from a `READ` command to its first 2× data sector deadline.
pub const SECTOR_CLOCKS: u32 = 143_182;
const _: () = assert!(
    (PCFX_DRIVE_SECTOR_CLOCKS as u64 * DRIVE_DEN as u64).div_ceil(DRIVE_NUM as u64)
        == SECTOR_CLOCKS as u64
);
const _: () = assert!(top_scsi_cdrom::BUFFER_BYTES == 65_536);

/// Denominator for PC-FX CD-DA sample pacing: `1232 * (100 + pitch) / 60_000_000`
/// samples per KING clock (`44_100 Hz` at pitch 0).
const SAMPLE_PERIOD: u32 = 60_000_000;

const UNSUPPORTED: Sense = [5, 0x20, 0];
const ADDRESS: Sense = [5, 0x21, 0];
const INVALID: Sense = [5, 0x22, 0];
const END: Sense = [5, 0x25, 0];
const REJECTED: Sense = [5, 0x27, 0];

const INQUIRY: &[u8; 36] = b"\x05\x80\x02\x00\x1f\0\0\0NEC     CD-ROM DRIVE:FX 1.0 ";

/// NEC PC-FX CD-ROM drive profile (KING specification notes 9–12).
pub(crate) static PROFILE: Profile = Profile {
    vendor: pcfx_vendor,
    pages: &[
        Page {
            code: 0x28,
            default: &[0; 4],
            changeable: &[0xFF; 4],
        },
        Page {
            code: 0x29,
            default: &[0],
            changeable: &[0xFF],
        },
        Page {
            code: 0x2A,
            default: &[0, 0x11],
            changeable: &[0xFF, 0xFF],
        },
        Page {
            code: 0x2B,
            default: &[0],
            changeable: &[0xFF],
        },
        Page {
            code: 0x0E,
            default: &[4, 0, 0, 0, 0, 0, 1, 0xFF, 2, 0xFF, 0, 0, 0, 0],
            changeable: &[4, 0, 0, 1, 0, 0, 3, 0, 3, 0, 0, 0, 0, 0],
        },
    ],
    mode_header: [0, 0],
    formats: &[
        Format {
            density: 0x00,
            length: 2048,
            window: Window::User,
        },
        Format {
            density: 0x81,
            length: 2048,
            window: Window::Raw(24),
        },
        Format {
            density: 0x81,
            length: 2056,
            window: Window::Raw(16),
        },
        Format {
            density: 0x81,
            length: 2324,
            window: Window::Raw(24),
        },
        Format {
            density: 0x81,
            length: 2332,
            window: Window::Raw(16),
        },
        Format {
            density: 0x00,
            length: 2336,
            window: Window::Raw(16),
        },
        Format {
            density: 0x81,
            length: 2336,
            window: Window::Raw(16),
        },
        Format {
            density: 0x00,
            length: 2340,
            window: Window::Raw(12),
        },
        Format {
            density: 0x81,
            length: 2340,
            window: Window::Raw(12),
        },
    ],
    buffer: 65_536,
    timing: Timing {
        command: 0,
        sector: PCFX_DRIVE_SECTOR_CLOCKS,
        short_seek: 0,
        long_seek: 0,
        start: 0,
    },
    no_medium: [2, 0x0B, 0],
    tray_open: Some([2, 0x0D, 0]),
    changed: [6, 0x28, 0],
    reset: [0, 0, 0],
    check_lun: false,
    stop_audio_on_data: false,
    keep_sense: true,
    ..standard(INQUIRY, 2)
};

/// Outputs at this V810 clock. PCM is held by the consumer between events.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct DriveOutput {
    pub pcm: Option<[i16; 2]>,
    pub subcode: Option<u8>,
}

/// The target's CD-DA transport mode.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Playback {
    Stopped,
    Playing,
    Paused,
    Scanning,
}

/// Passive target status for a debugger read at the current cut.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct DriveView {
    pub phase: top_scsi::bus::ScsiPhase,
    pub status: u8,
    pub sense: [u8; 3],
    pub tray_open: bool,
    pub cdb: [u8; 12],
    pub cdb_len: u8,
    pub next_read_lba: u32,
    pub sectors_remaining: u32,
    pub read_timer: u32,
    pub fifo_bytes: u32,
    pub playback: Playback,
    pub next_audio_lba: u32,
    pub sample_index: u16,
}

/// Scalar continuation for the PC-FX CD drive (`CD00` v2).
#[derive(Clone, Copy, Pod)]
pub struct DriveState {
    #[id(1)]
    pub scsi: ScsiState,
    #[id(2)]
    pub data_acc: u16,
    #[id(3)]
    pub audio_acc: u32,
    #[id(4)]
    pub filter_in: [i16; 2],
    #[id(5)]
    pub filter_out: [i32; 2],
    #[id(6)]
    pub mute_pending: bool,
}

impl DriveState {
    /// # Errors
    /// Rejects inconsistent SCSI drive state or out-of-range clock accumulators.
    pub const fn validate(self) -> Result<(), StateError> {
        if !self.scsi.is_valid(&PROFILE)
            || self.data_acc >= DRIVE_DEN_U16
            || self.audio_acc >= SAMPLE_PERIOD
        {
            return Err(StateError::InvalidScalar);
        }
        Ok(())
    }

    /// Whether the physical tray is open.
    #[must_use]
    pub const fn tray_open(self) -> bool {
        self.scsi.tray_open()
    }
}

pub(super) struct Drive {
    pub chip: CdDrive,
    pub discs: Box<[CdMedia]>,
    pub mounted: Option<u8>,
    data_acc: u16,
    audio_acc: u32,
    filter_in: [i16; 2],
    filter_out: [i32; 2],
    mute_pending: bool,
}

impl Drive {
    pub fn new(discs: Box<[CdMedia]>) -> Self {
        let mounted = (!discs.is_empty()).then_some(0);
        Self {
            chip: CdDrive::new_sole(&PROFILE, BUFFER_ID),
            discs,
            mounted,
            data_acc: 0,
            audio_acc: 0,
            filter_in: [0; 2],
            filter_out: [0; 2],
            mute_pending: false,
        }
    }

    pub const fn state(&self) -> DriveState {
        DriveState {
            scsi: self.chip.state(),
            data_acc: self.data_acc,
            audio_acc: self.audio_acc,
            filter_in: self.filter_in,
            filter_out: self.filter_out,
            mute_pending: self.mute_pending,
        }
    }

    pub fn load_state(&mut self, state: DriveState) -> Result<(), StateError> {
        state.validate()?;
        self.chip.load_state(state.scsi)?;
        self.data_acc = state.data_acc;
        self.audio_acc = state.audio_acc;
        self.filter_in = state.filter_in;
        self.filter_out = state.filter_out;
        self.mute_pending = state.mute_pending;
        Ok(())
    }

    pub fn buffer(&self) -> &[u8] {
        self.chip.buffer().bytes()
    }

    pub const fn buffer_block(&self) -> &MemBlock {
        self.chip.buffer()
    }

    pub const fn buffer_block_mut(&mut self) -> &mut MemBlock {
        self.chip.buffer_mut()
    }

    pub fn reset(&mut self) {
        let was_active = self.audio_active();
        self.chip.reset();
        let _ = self
            .chip
            .buffer_mut()
            .fill(0, top_scsi_cdrom::MEMORY_BYTES, 0);
        self.data_acc = 0;
        self.audio_acc = 0;
        self.filter_in = [0; 2];
        self.filter_out = [0; 2];
        self.mute_pending = was_active;
    }

    pub fn selection_changes(&self, disc: Option<u8>) -> bool {
        self.mounted != disc || self.chip.tray_open() != disc.is_none()
    }

    pub fn select(&mut self, disc: Option<u8>) -> bool {
        if self.selection_changes(disc) {
            self.mute_pending |= self.audio_active();
            self.mounted = disc;
            self.chip.set_tray_open(disc.is_none());
            self.chip.media_changed();
            self.data_acc = 0;
            self.audio_acc = 0;
            return true;
        }
        false
    }

    pub const fn bus(&mut self) -> &mut impl ScsiBus {
        &mut self.chip
    }

    /// Runs any zero-delay command queued by the last bus handshake and tracks
    /// audio start/stop transitions for SoundBox muting and filter reset.
    pub fn settle_command(&mut self, was_active: bool, was_playing_sector: Option<u32>) {
        let disc = self
            .mounted
            .and_then(|index| self.discs.get(usize::from(index)));
        self.chip.run_command(disc);
        let view = self.chip.view();
        let now_active = matches!(view.audio, Audio::Playing | Audio::Scanning);
        if was_active && !now_active {
            self.mute_pending = true;
        }
        // A fresh play start resets the sample accumulator and de-emphasis filter.
        if now_active
            && (!was_active
                || (view.sample_index == 588 && was_playing_sector != Some(view.audio_sector)))
        {
            self.audio_acc = 0;
            self.filter_in = [0; 2];
            self.filter_out = [0; 2];
        }
        if self.chip.clocks_to_job().is_none() {
            self.data_acc = 0;
        }
    }

    pub fn audio_active(&self) -> bool {
        matches!(self.chip.view().audio, Audio::Playing | Audio::Scanning)
    }

    pub fn audio_sector(&self) -> Option<u32> {
        let view = self.chip.view();
        matches!(view.audio, Audio::Playing | Audio::Scanning).then_some(view.audio_sector)
    }

    pub fn debug_view(&self) -> DriveView {
        let view = self.chip.view();
        DriveView {
            phase: view.phase,
            status: view.status,
            sense: view.sense,
            tray_open: view.tray_open,
            cdb: view.cdb,
            cdb_len: view.cdb_len,
            next_read_lba: view.next_block,
            sectors_remaining: view.blocks_left,
            read_timer: view.timer,
            fifo_bytes: view.buffered,
            playback: match view.audio {
                Audio::Playing => Playback::Playing,
                Audio::Paused => Playback::Paused,
                Audio::Scanning => Playback::Scanning,
                Audio::Stopped | Audio::Completed | Audio::Failed => Playback::Stopped,
            },
            next_audio_lba: view.audio_sector,
            sample_index: view.sample_index,
        }
    }

    fn pitch(&self) -> i8 {
        self.chip
            .mode_page(0x2B)
            .and_then(|page| page.first().copied())
            .map_or(0, |byte| i8::from_ne_bytes([byte]).clamp(-32, 32))
    }

    fn sample_step(&self) -> Option<u32> {
        self.audio_active().then(|| {
            let rate = i32::from(self.pitch()) + 100;
            1_232 * u32::try_from(rate).unwrap_or_default()
        })
    }

    /// KING clocks that only advance the sector and audio accumulators.
    #[must_use]
    pub fn quiet_clocks(&self) -> u32 {
        let data = match self.chip.clocks_to_job() {
            None => u32::MAX,
            Some(0) => 0,
            Some(due) => {
                let numer = u64::from(due) * u64::from(DRIVE_DEN) - 1 - u64::from(self.data_acc);
                u32::try_from(numer / u64::from(DRIVE_NUM)).unwrap_or(u32::MAX)
            }
        };
        let audio = match self.sample_step() {
            Some(step) => (SAMPLE_PERIOD - 1 - self.audio_acc) / step.max(1),
            None if self.mute_pending => 0,
            None => u32::MAX,
        };
        data.min(audio)
    }

    /// Pass `clocks` KING clocks, at most [`Drive::quiet_clocks`].
    pub fn coast(&mut self, clocks: u32) {
        if self.chip.clocks_to_job().is_some() {
            let total = u64::from(self.data_acc) + u64::from(clocks) * u64::from(DRIVE_NUM);
            let drive_clocks = u32::try_from(total / u64::from(DRIVE_DEN)).unwrap_or(u32::MAX);
            self.data_acc = u16::try_from(total % u64::from(DRIVE_DEN)).unwrap_or_default();
            self.chip.coast_jobs(drive_clocks);
        } else {
            self.data_acc = 0;
        }
        if let Some(step) = self.sample_step() {
            self.audio_acc = self.audio_acc.saturating_add(clocks.saturating_mul(step));
        }
    }

    pub fn clock(
        &mut self,
        mut observe: Option<&mut impl FnMut(SectorRead)>,
    ) -> Result<DriveOutput, MediaFault> {
        let mut emit = |read: SectorRead| {
            if let Some(sink) = observe.as_deref_mut() {
                sink(read);
            }
        };
        let prior_state = self.state();

        // Advance data/command jobs at exact 2464 / 3125 drive clocks per KING clock.
        if self.chip.clocks_to_job().is_some() {
            let total = u32::from(self.data_acc) + DRIVE_NUM;
            let drive_clocks = total / DRIVE_DEN;
            let next_acc = u16::try_from(total % DRIVE_DEN).unwrap_or_default();
            let disc = self
                .mounted
                .and_then(|index| self.discs.get(usize::from(index)));
            if drive_clocks != 0 || self.chip.clocks_to_job() == Some(0) {
                self.chip
                    .run_jobs(drive_clocks, disc, &mut emit)
                    .inspect_err(|_| {
                        let _ = self.load_state(prior_state);
                    })?;
            }
            self.data_acc = if self.chip.clocks_to_job().is_some() {
                next_acc
            } else {
                0
            };
        } else {
            self.data_acc = 0;
        }

        // Advance CD-DA audio at 1232 * (100 + pitch) / 60_000_000 samples per KING clock.
        let output = self.clock_audio(&mut emit).inspect_err(|_| {
            let _ = self.load_state(prior_state);
        })?;
        Ok(output)
    }

    fn clock_audio(
        &mut self,
        observe: &mut impl FnMut(SectorRead),
    ) -> Result<DriveOutput, MediaFault> {
        let Some(step) = self.sample_step() else {
            let pcm = core::mem::take(&mut self.mute_pending).then_some([0; 2]);
            return Ok(DriveOutput { pcm, subcode: None });
        };
        let acc = self.audio_acc + step;
        if acc < SAMPLE_PERIOD {
            self.audio_acc = acc;
            return Ok(DriveOutput::default());
        }
        let disc = self
            .mounted
            .and_then(|index| self.discs.get(usize::from(index)));
        let Some(AudioSample {
            pcm: raw_pcm,
            subcode,
            ..
        }) = self.chip.step_audio_sample(disc, observe)?
        else {
            self.audio_acc = 0;
            self.mute_pending = false;
            return Ok(DriveOutput {
                pcm: Some([0; 2]),
                subcode: None,
            });
        };
        self.mute_pending = false;
        self.audio_acc = acc - SAMPLE_PERIOD;
        let pcm = self.filter_and_route(raw_pcm);
        Ok(DriveOutput {
            pcm: Some(pcm),
            subcode,
        })
    }

    fn filter_and_route(&mut self, mut pair: [i16; 2]) -> [i16; 2] {
        let preemphasis = self.chip.q_subcode()[0] & 0x10 != 0;
        for (channel, sample) in pair.iter_mut().enumerate() {
            if preemphasis {
                // Bilinear transform of (1 + 15 us s)/(1 + 50 us s) at 44.1 kHz, Q8 state.
                let input = i32::from(*sample);
                let old = i32::from(self.filter_in[channel]);
                let value = (2_323 * i64::from(input) - 323 * i64::from(old)) * 256
                    + 3_410 * i64::from(self.filter_out[channel]);
                let filtered = i32::try_from(value / 5_410).unwrap_or_default();
                self.filter_in[channel] = *sample;
                self.filter_out[channel] = filtered;
                *sample =
                    i16::try_from((filtered / 256).clamp(-32_768, 32_767)).unwrap_or_default();
            } else {
                self.filter_in[channel] = *sample;
                self.filter_out[channel] = i32::from(*sample) * 256;
            }
        }
        let ports = self
            .chip
            .mode_page(0x0E)
            .filter(|page| page.len() >= 9)
            .map_or([1, 2], |page| [page[6], page[8]]);
        ports.map(|port| {
            if port & 1 != 0 {
                pair[0]
            } else if port & 2 != 0 {
                pair[1]
            } else {
                0
            }
        })
    }
}

fn first_lba(unit: &Unit<'_>) -> u32 {
    unit.track(1).map_or(0, |track| track.lba)
}

fn track_at(unit: &Unit<'_>, lba: u32) -> Option<Track> {
    (1..=unit.last_track())
        .rev()
        .filter_map(|number| unit.track(number))
        .find(|track| track.lba <= lba)
}

fn track_address(unit: &Unit<'_>, number: u8) -> Result<u32, Sense> {
    let lead_out = unit.lead_out().ok_or(END)?;
    if number == unit.last_track() + 1 {
        Ok(lead_out)
    } else if number == 0 {
        Err(INVALID)
    } else {
        unit.track(number).map(|track| track.lba).ok_or(END)
    }
}

fn nec_address(unit: &Unit<'_>, cdb: &Cdb) -> Result<u32, Sense> {
    match cdb[9] >> 6 {
        0 => Ok(u32::from_be_bytes([0, cdb[3], cdb[4], cdb[5]])),
        1 => bcd_frames([cdb[2], cdb[3], cdb[4]])
            .ok_or(INVALID)?
            .checked_sub(LEAD_IN_FRAMES)
            .ok_or(END),
        2 => track_address(unit, unbcd(cdb[2]).ok_or(INVALID)?),
        _ => Err(INVALID),
    }
}

fn pcfx_vendor(unit: &mut Unit<'_>, cdb: &Cdb, list: Option<&[u8]>) -> Option<Reply> {
    match (cdb[0], list) {
        // Non-medium commands with PC-FX-specific answers.
        (0x01 | 0x0D, None) => Some(Reply::Done),
        (0x03, None) => Some(Reply::Data(fixed(unit.take_sense()).to_vec())),
        (0x16 | 0x17 | 0x1D, None) => Some(Reply::Error(UNSUPPORTED)),
        (0x1E, None) => Some(Reply::Error(REJECTED)),
        // MODE SELECT(6): zero allocation resets modes; PF=0 10-byte legacy vendor form.
        (0x15, None) if cdb[4] == 0 => {
            unit.reset_modes();
            Some(Reply::Done)
        }
        (0x15, Some(bytes)) if cdb[1] & 16 == 0 && bytes.len() == 10 => {
            Some(pcfx_legacy_mode_select(unit, bytes))
        }
        // MODE SENSE(6): page 0 returns the 10-byte NEC vendor block.
        (0x1A, None) if cdb[2] & 0x3F == 0 => Some(pcfx_legacy_mode_sense(unit, cdb)),
        // START/STOP UNIT: PC-FX accepts without ejecting or spinning down.
        (0x1B, None) => Some(match unit.ready() {
            Ok(_) => Reply::Done,
            Err(sense) => Reply::Error(sense),
        }),
        // READ CAPACITY with PMI support.
        (0x25, None) => Some(pcfx_capacity(unit, cdb)),
        // PRE-FETCH returns CONDITION MET below lead-out.
        (0x34, None) => Some(match unit.ready() {
            Ok(_) => {
                let lba = address(cdb);
                if lba >= unit.lead_out().unwrap_or(0) {
                    Reply::Error(END)
                } else {
                    Reply::Status(CONDITION_MET)
                }
            }
            Err(sense) => Reply::Error(sense),
        }),
        // READ SUB-CHANNEL using cached ADR=1 Q subcode.
        (0x42, None) => Some(pcfx_subchannel(unit, cdb)),
        // READ HEADER with zero allocation stops audio and replies GOOD at once.
        (0x44, None) if long_allocation(cdb) == 0 => Some(match unit.ready() {
            Ok(_) => {
                unit.stop_audio();
                Reply::Done
            }
            Err(sense) => Reply::Error(sense),
        }),
        // PLAY AUDIO TRACK RELATIVE (10 / 12).
        (0x49 | 0xA9, None) => Some(pcfx_play_relative(unit, cdb)),
        // NEC audio and TOC vendor commands ($D2, $D8–$DE).
        (0xD2, None) => Some(pcfx_scan(unit, cdb)),
        (0xD8, None) => Some(pcfx_search(unit, cdb)),
        (0xD9, None) => Some(pcfx_play_end(unit, cdb)),
        (0xDA, None) => Some(match unit.ready() {
            Ok(_) => match unit.pause_audio(false) {
                Ok(()) => Reply::Done,
                Err(sense) => Reply::Error(sense),
            },
            Err(sense) => Reply::Error(sense),
        }),
        (0xDB, None) => Some(match unit.ready() {
            Ok(_) => Reply::Done,
            Err(sense) => Reply::Error(sense),
        }),
        (0xDC, None) => Some(match unit.ready() {
            Ok(_) => Reply::Error(REJECTED),
            Err(sense) => Reply::Error(sense),
        }),
        (0xDD, None) => Some(pcfx_read_subq(unit, cdb)),
        (0xDE, None) => Some(pcfx_directory(unit, cdb)),
        _ => None,
    }
}

fn pcfx_legacy_mode_select(unit: &mut Unit<'_>, bytes: &[u8]) -> Reply {
    let vendor = bytes[4];
    let retries = bytes[9] & 15;
    let format = match (vendor & 3, vendor & 0xC0) {
        (2, _) => {
            if vendor & 0x80 == 0 {
                5
            } else {
                6
            }
        }
        (3, _) => {
            if vendor & 0x80 == 0 {
                7
            } else {
                8
            }
        }
        (_, 0x80) => 2,
        (_, 0xC0) => 1,
        _ => 0,
    };
    let _ = unit.set_format(format);
    let stored = unit.vendor_bytes_mut();
    stored[0] = vendor;
    stored[1] = retries;
    stored[2] = 1;
    Reply::Done
}

fn pcfx_legacy_mode_sense(unit: &Unit<'_>, cdb: &Cdb) -> Reply {
    let allocation = usize::from(cdb[4]);
    if allocation == 0 {
        return Reply::Done;
    }
    let dbd = cdb[1] & 8 != 0;
    let control = cdb[2] >> 6;
    if dbd || control != 0 {
        return Reply::Error(INVALID);
    }
    let stored = *unit.vendor_bytes();
    let retries = if stored[2] != 0 { stored[1] } else { 15 };
    let mut reply = Vec::from([9, 0, 0x80, 0, stored[0], 0, 0, 0, 0, retries]);
    reply.truncate(allocation);
    Reply::Data(reply)
}

fn pcfx_capacity(unit: &mut Unit<'_>, cdb: &Cdb) -> Reply {
    if let Err(sense) = unit.ready() {
        return Reply::Error(sense);
    }
    let lba = address(cdb);
    if lba > 0x05_FF69 {
        return Reply::Error(END);
    }
    let mut end = unit.lead_out().unwrap_or(0);
    if cdb[8] & 1 != 0 {
        if let Some(track) = track_at(unit, lba) {
            end = (1..=unit.last_track())
                .filter_map(|number| unit.track(number))
                .find(|next| next.lba > lba && next.data() != track.data())
                .map_or(end, |next| next.lba);
        } else {
            end = first_lba(unit);
        }
    }
    let reply = cd::capacity(end.wrapping_sub(1), u32::from(unit.block_length()));
    unit.stop_audio();
    Reply::Data(reply.to_vec())
}

fn pcfx_subchannel(unit: &mut Unit<'_>, cdb: &Cdb) -> Reply {
    if let Err(sense) = unit.ready() {
        return Reply::Error(sense);
    }
    let allocation = usize::from(long_allocation(cdb));
    if allocation == 0 {
        return Reply::Done;
    }
    let q = unit.q_subcode();
    let status = match unit.audio() {
        Audio::Playing | Audio::Scanning => 0x11,
        Audio::Paused => 0x12,
        Audio::Stopped | Audio::Completed | Audio::Failed => 0x13,
    };
    let mut bytes = Vec::new();
    if cdb[2] & 0x40 != 0 {
        let format = cdb[3];
        let control_adr = q[0].rotate_left(4);
        match format {
            0 | 1 => {
                let rel = [q[3], q[4], q[5]];
                let abs = [q[7], q[8], q[9]];
                let [abs, rel] = if cdb[1] & 2 != 0 {
                    [abs, rel].map(|stamp| {
                        let [m, s, f] = stamp.map(|x| unbcd(x).unwrap_or_default());
                        [0, m, s, f]
                    })
                } else {
                    let [abs, rel] = [abs, rel].map(|stamp| bcd_frames(stamp).unwrap_or_default());
                    [abs.wrapping_sub(LEAD_IN_FRAMES), rel].map(u32::to_be_bytes)
                };
                let id = [control_adr, q[1], q[2]];
                bytes.extend_from_slice(&cd::current_position(format, id, abs, rel));
                if format == 0 {
                    bytes.extend_from_slice(&[0; 32]);
                }
            }
            2 => {
                bytes.extend_from_slice(&[2, 0, 0, 0]);
                bytes.extend_from_slice(&[0; 16]);
            }
            3 if unit.track(cdb[6]).is_some() => {
                bytes.extend_from_slice(&[3, control_adr, cdb[6], 0]);
                bytes.extend_from_slice(&[0; 16]);
            }
            _ => return Reply::Error(INVALID),
        }
    }
    let mut reply = cd::subchannel(status, &bytes);
    reply.truncate(allocation);
    Reply::Data(reply)
}

fn pcfx_play_relative(unit: &mut Unit<'_>, cdb: &Cdb) -> Reply {
    if let Err(sense) = unit.ready() {
        return Reply::Error(sense);
    }
    let lead_out = unit.lead_out().unwrap_or(0);
    let track_num = cdb[if cdb[0] == 0x49 { 6 } else { 10 }];
    let relative = i32::from_be_bytes([cdb[2], cdb[3], cdb[4], cdb[5]]);
    let Some(anchor) = unit.track(track_num) else {
        return Reply::Error(END);
    };
    let Some(start) = anchor.lba.checked_add_signed(relative) else {
        return Reply::Error(END);
    };
    if start >= lead_out || start < first_lba(unit) {
        return Reply::Error(END);
    }
    let end = start.saturating_add(count(cdb));
    if start != end && track_at(unit, start).is_some_and(Track::data) {
        return Reply::Error([3, 0x1C, 0]);
    }
    match unit.start_audio(start, end, false) {
        Ok(()) => Reply::Done,
        Err(sense) => Reply::Error(sense),
    }
}

fn pcfx_scan(unit: &mut Unit<'_>, cdb: &Cdb) -> Reply {
    if let Err(sense) = unit.ready() {
        return Reply::Error(sense);
    }
    if cdb[1] & 3 != 0
        && matches!(
            unit.audio(),
            Audio::Playing | Audio::Paused | Audio::Scanning
        )
    {
        let end = nec_address(unit, cdb).unwrap_or_default();
        let step = if cdb[1] & 1 != 0 { -24 } else { 24 };
        unit.scan_audio(end, step);
    }
    Reply::Done
}

fn pcfx_search(unit: &mut Unit<'_>, cdb: &Cdb) -> Reply {
    if let Err(sense) = unit.ready() {
        return Reply::Error(sense);
    }
    let start = match nec_address(unit, cdb) {
        Ok(start) => start,
        Err(sense) => return Reply::Error(sense),
    };
    let lead_out = unit.lead_out().unwrap_or(0);
    if start > lead_out || start < first_lba(unit) {
        return Reply::Error(END);
    }
    if start != lead_out && track_at(unit, start).is_some_and(Track::data) {
        return Reply::Error([3, 0x1C, 0]);
    }
    let paused = cdb[1] & 1 == 0;
    match unit.start_audio(start, lead_out, paused) {
        Ok(()) => Reply::Done,
        Err(sense) => Reply::Error(sense),
    }
}

fn pcfx_play_end(unit: &mut Unit<'_>, cdb: &Cdb) -> Reply {
    if let Err(sense) = unit.ready() {
        return Reply::Error(sense);
    }
    let end = match nec_address(unit, cdb) {
        Ok(end) => end,
        Err(sense) => return Reply::Error(sense),
    };
    let mode = cdb[1] & 7;
    match unit.set_audio_end(end, mode == 4, mode == 0) {
        Ok(()) => Reply::Done,
        Err(sense) => Reply::Error(sense),
    }
}

fn pcfx_read_subq(unit: &mut Unit<'_>, cdb: &Cdb) -> Reply {
    if let Err(sense) = unit.ready() {
        return Reply::Error(sense);
    }
    let status = match unit.audio() {
        Audio::Playing | Audio::Scanning => 0,
        Audio::Paused => 2,
        Audio::Stopped | Audio::Completed | Audio::Failed => 3,
    };
    let q = unit.q_subcode();
    let mut reply = Vec::from([status, q[0], q[1], q[2], q[3], q[4], q[5], q[7], q[8], q[9]]);
    reply.truncate(usize::from(cdb[1]));
    Reply::Data(reply)
}

fn pcfx_directory(unit: &mut Unit<'_>, cdb: &Cdb) -> Reply {
    if let Err(sense) = unit.ready() {
        return Reply::Error(sense);
    }
    let kind = cdb[1] & 3;
    let select = cdb[2];
    let last = unit.last_track();
    let lead_out = unit.lead_out().unwrap_or(0);
    let mut bytes = Vec::new();
    match kind {
        0 => bytes.extend_from_slice(&[1, bcd(u32::from(last)), 0, 0]),
        1 => {
            bytes.extend_from_slice(&bcd_msf(lead_out + LEAD_IN_FRAMES));
            bytes.push(0);
        }
        2 => {
            let Some(number) = unbcd(select) else {
                return Reply::Error(ADDRESS);
            };
            let Some(track) = unit.track(number) else {
                return Reply::Error(ADDRESS);
            };
            bytes.extend_from_slice(&bcd_msf(track.lba + LEAD_IN_FRAMES));
            bytes.push(track.control);
        }
        _ => match raw_toc(unit, select) {
            Ok(toc) => bytes = toc,
            Err(sense) => return Reply::Error(sense),
        },
    }
    Reply::Data(bytes)
}

fn raw_toc(unit: &Unit<'_>, select: u8) -> Result<Vec<u8>, Sense> {
    let last = unit.last_track();
    let lead_out = unit.lead_out().unwrap_or(0);
    let mut bytes = Vec::from([0, 0]);
    if select == 0xB0 {
        bytes.extend_from_slice(&[0; 20]);
    } else if matches!(select, 0 | 0xA0..=0xA2) {
        let flags = unit.track(1).map_or(0, |track| track.control);
        let mut frame = 0u32;
        let mut push = |control: u8, point: u8, [pm, ps, pf]: [u8; 3]| {
            let [m, s, f] = bcd_msf(frame);
            bytes.extend_from_slice(&[control << 4, 0, point, m, s, f, 0, pm, ps, pf]);
            frame += 1;
        };
        for (point, p) in [
            (0xA0, [1, 0, 0]),
            (0xA1, [bcd(u32::from(last)), 0, 0]),
            (0xA2, bcd_msf(lead_out + LEAD_IN_FRAMES)),
        ] {
            if select == 0 || select == point {
                push(flags, point, p);
            }
        }
        if select == 0 {
            for number in 1..=last {
                let track = unit.track(number).ok_or(ADDRESS)?;
                push(
                    track.control,
                    bcd(u32::from(number)),
                    bcd_msf(track.lba + LEAD_IN_FRAMES),
                );
            }
        }
    } else {
        return Err(ADDRESS);
    }
    set_length(&mut bytes, 0, 2);
    Ok(bytes)
}

#[cfg(test)]
mod tests {
    use alloc::{boxed::Box, vec, vec::Vec};
    use top_scsi::bus::{ScsiBus, ScsiInitiator, ScsiPhase, ScsiTarget};
    use top_state::Pod;

    use super::*;
    use crate::{CdSector, CdTrack};

    struct Writer<'a>(&'a mut Vec<u8>);
    impl top_state::Put for Writer<'_> {
        fn put(&mut self, data: &[u8]) {
            self.0.extend_from_slice(data);
        }
    }

    fn test_disc() -> CdMedia {
        // Position track 2, INDEX 01 at 00:02:03 with valid Q CRC.
        let q = [0x01, 0x02, 0x01, 0, 0, 0, 0, 0, 2, 3, 0x47, 0x0F];
        let mut subcode = [0u8; 96];
        for (i, symbol) in subcode.iter_mut().enumerate() {
            *symbol = ((q[i / 8] >> (7 - i % 8)) & 1) << 6;
        }
        let mut data_raw = [0u8; 2352];
        data_raw[1..11].fill(255);
        data_raw[15] = 2;
        data_raw[18] = 0x20;
        data_raw[22] = 0x20;
        data_raw[24] = 0x6D;
        let mut audio_raw = [0u8; 2352];
        for pair in audio_raw.chunks_exact_mut(4) {
            pair.copy_from_slice(&[0x34, 0x12, 0xCC, 0xED]);
        }
        let mut sectors = vec![
            CdSector {
                raw: [0; 2352],
                subcode,
            };
            155
        ];
        for sector in &mut sectors[150..153] {
            sector.raw = data_raw;
        }
        for sector in &mut sectors[153..155] {
            sector.raw = audio_raw;
        }
        CdMedia::try_new(
            Box::new([
                CdTrack {
                    start: 0,
                    index_one: 150,
                    data: true,
                },
                CdTrack {
                    start: 153,
                    index_one: 153,
                    data: false,
                },
            ]),
            155,
        )
        .unwrap()
        .with_sectors(sectors.into_boxed_slice())
        .unwrap()
    }

    fn lines(drive: &mut Drive, host: ScsiInitiator) -> ScsiTarget {
        let was_active = drive.audio_active();
        let was_sector = drive.audio_sector();
        drive.bus().drive(host);
        drive.settle_command(was_active, was_sector);
        let response = drive.bus().target();
        drive.bus().drive(host);
        assert_eq!(drive.bus().target(), response);
        response
    }

    fn target(drive: &mut Drive) -> ScsiTarget {
        drive.bus().target()
    }

    fn byte(drive: &mut Drive, data: Option<u8>) -> ScsiTarget {
        let offered = target(drive);
        assert!(offered.req);
        let accepted = lines(
            drive,
            ScsiInitiator {
                ack: true,
                data,
                ..ScsiInitiator::default()
            },
        );
        assert!(!accepted.req);
        assert_eq!(accepted.phase, offered.phase);
        lines(drive, ScsiInitiator::default());
        offered
    }

    fn begin(drive: &mut Drive, cdb: &[u8]) {
        // The console target enters COMMAND on SEL even without a driven ID.
        assert_eq!(
            lines(
                drive,
                ScsiInitiator {
                    sel: true,
                    ..ScsiInitiator::default()
                }
            )
            .phase,
            ScsiPhase::Command
        );
        assert!(lines(drive, ScsiInitiator::default()).req);
        for &command in cdb {
            assert_eq!(byte(drive, Some(command)).phase, ScsiPhase::Command);
        }
    }

    fn reply(drive: &mut Drive) -> (Vec<u8>, u8) {
        let mut data = Vec::new();
        while target(drive).phase == ScsiPhase::DataIn {
            data.push(byte(drive, None).data.unwrap());
        }
        let status = byte(drive, None);
        assert_eq!(status.phase, ScsiPhase::Status);
        let message = byte(drive, None);
        assert_eq!(message.phase, ScsiPhase::MessageIn);
        assert_eq!(message.data, Some(0));
        assert_eq!(target(drive).phase, ScsiPhase::BusFree);
        (data, status.data.unwrap())
    }

    fn command(drive: &mut Drive, cdb: &[u8]) -> (Vec<u8>, u8) {
        begin(drive, cdb);
        reply(drive)
    }

    #[test]
    fn inquiry_media_change_sense_and_toc() {
        let mut drive = Drive::new(Box::new([test_disc()]));
        drive.mounted = None;
        let (inquiry, status) = command(&mut drive, &[0x12, 0, 0, 0, 36, 0]);
        assert_eq!(status, 0);
        assert_eq!(&inquiry[8..], b"NEC     CD-ROM DRIVE:FX 1.0 ");
        assert_eq!(command(&mut drive, &[0; 6]).1, 2);
        drive.select(Some(0));
        assert_eq!(command(&mut drive, &[0; 6]).1, 2);
        let (sense, status) = command(&mut drive, &[3, 0, 0, 0, 1, 0]);
        assert_eq!(status, 0);
        assert_eq!(sense.len(), 18);
        assert_eq!([sense[2], sense[12]], [6, 0x28]);
        assert_eq!(command(&mut drive, &[0; 6]).1, 0);
        let (toc, status) = command(&mut drive, &[0x43, 2, 0, 0, 0, 0, 0, 0, 28, 0]);
        assert_eq!(status, 0);
        assert_eq!(&toc[..4], &[0, 26, 1, 2]);
        assert_eq!(&toc[12..20], &[0, 0x10, 2, 0, 0, 0, 2, 3]);
        assert_eq!(&toc[20..], &[0, 0x10, 0xAA, 0, 0, 0, 2, 5]);
    }

    #[test]
    fn paced_read_and_restore_with_ack_held_mid_sector() {
        let mut drive = Drive::new(Box::new([test_disc()]));
        begin(&mut drive, &[0x15, 16, 0, 0, 12, 0]);
        for data in [0, 0, 0, 8, 0x81, 0, 0, 0, 0, 0, 9, 20] {
            assert_eq!(byte(&mut drive, Some(data)).phase, ScsiPhase::DataOut);
        }
        assert_eq!(reply(&mut drive).1, 0);
        begin(&mut drive, &[8, 0, 0, 0, 1, 0]);
        for _ in 1..SECTOR_CLOCKS {
            drive.clock(None::<&mut fn(SectorRead)>).unwrap();
        }
        assert!(!target(&mut drive).req);
        drive.clock(None::<&mut fn(SectorRead)>).unwrap();
        assert_eq!(target(&mut drive).data, Some(0x6D));
        let ack = ScsiInitiator {
            ack: true,
            ..ScsiInitiator::default()
        };
        assert!(!lines(&mut drive, ack).req);

        let mut wire = Vec::new();
        drive.state().put(&mut Writer(&mut wire));
        let mut state = Drive::new(Box::new([])).state();
        state.get(&mut wire.as_slice()).unwrap();
        let mut restored = Drive::new(Box::new([test_disc()]));
        restored.load_state(state).unwrap();
        let _ = restored.buffer_block_mut().write(0, drive.buffer());
        assert_eq!(lines(&mut restored, ack), target(&mut drive));
        for dev in [&mut drive, &mut restored] {
            lines(dev, ScsiInitiator::default());
        }
        let expected = reply(&mut drive);
        assert_eq!(expected.0.len(), 2323);
        assert_eq!(expected.1, 0);
        assert_eq!(reply(&mut restored), expected);
    }

    #[test]
    fn audio_sample_subcode_pause_and_reset() {
        let mut drive = Drive::new(Box::new([test_disc()]));
        assert_eq!(command(&mut drive, &[0x45, 0, 0, 0, 0, 3, 0, 0, 1, 0]).1, 0);
        for _ in 0..487 {
            assert_eq!(
                drive.clock(None::<&mut fn(SectorRead)>).unwrap(),
                DriveOutput::default()
            );
        }
        let mut read = None;
        assert_eq!(
            drive
                .clock(Some(&mut |sector| read = Some(sector)))
                .unwrap(),
            DriveOutput {
                pcm: Some([0x1234, -0x1234]),
                subcode: Some(0)
            }
        );
        assert_eq!(read, Some(SectorRead::Audio(3)));
        let mut restored = Drive::new(Box::new([test_disc()]));
        restored.load_state(drive.state()).unwrap();
        let _ = restored.buffer_block_mut().write(0, drive.buffer());
        let mut symbols = Vec::new();
        for _ in 0..3500 {
            let output = drive.clock(None::<&mut fn(SectorRead)>).unwrap();
            assert_eq!(restored.clock(None::<&mut fn(SectorRead)>).unwrap(), output);
            if let Some(symbol) = output.subcode {
                symbols.push(symbol);
            }
        }
        assert_eq!(symbols, [0x80]);
        let (q, status) = command(&mut drive, &[0xDD, 10, 0, 0, 0, 0, 0, 0, 0, 0]);
        assert_eq!(status, 0);
        assert_eq!(q, [0, 1, 2, 1, 0, 0, 0, 0, 2, 3]);
        assert_eq!(command(&mut drive, &[0xDA, 0, 0, 0, 0, 0, 0, 0, 0, 0]).1, 0);
        assert_eq!(
            drive.clock(None::<&mut fn(SectorRead)>).unwrap().pcm,
            Some([0; 2])
        );
        assert_eq!(drive.clock(None::<&mut fn(SectorRead)>).unwrap().pcm, None);
        let reset = ScsiInitiator {
            rst: true,
            ..ScsiInitiator::default()
        };
        assert_eq!(lines(&mut drive, reset).phase, ScsiPhase::BusFree);
        let (q, _) = command(&mut drive, &[0xDD, 10, 0, 0, 0, 0, 0, 0, 0, 0]);
        assert_eq!(q, [3, 1, 2, 1, 0, 0, 0, 0, 2, 3]);
    }

    #[test]
    fn vendor_commands_capacity_directory_and_coast() {
        let mut drive = Drive::new(Box::new([test_disc()]));

        // $0D NOP, $1E PREVENT/ALLOW rejected, $DC EJECT rejected.
        assert_eq!(command(&mut drive, &[0x0D, 0, 0, 0, 0, 0]).1, 0);
        assert_eq!(command(&mut drive, &[0x1E, 0, 0, 0, 1, 0]).1, 2);
        assert_eq!(command(&mut drive, &[0xDC, 0, 0, 0, 0, 0, 0, 0, 0, 0]).1, 2);

        // $34 PRE-FETCH returns CONDITION MET (4) below lead-out, CHECK CONDITION at lead-out.
        assert_eq!(command(&mut drive, &[0x34, 0, 0, 0, 0, 2, 0, 0, 0, 0]).1, 4);
        assert_eq!(command(&mut drive, &[0x34, 0, 0, 0, 0, 5, 0, 0, 0, 0]).1, 2);

        // $25 READ CAPACITY with PMI=0 (lead-out - 1 = 4) and PMI=1 (end of track 1 = 2).
        let (cap, status) = command(&mut drive, &[0x25, 0, 0, 0, 0, 0, 0, 0, 0, 0]);
        assert_eq!(status, 0);
        assert_eq!(cap, [0, 0, 0, 4, 0, 0, 8, 0]);
        let (pmi, status) = command(&mut drive, &[0x25, 0, 0, 0, 0, 0, 0, 0, 1, 0]);
        assert_eq!(status, 0);
        assert_eq!(pmi, [0, 0, 0, 2, 0, 0, 8, 0]);

        // $DE NEC directory types 0, 1, 2 and raw TOC type 3.
        assert_eq!(
            command(&mut drive, &[0xDE, 0, 0, 0, 0, 0, 0, 0, 0, 0]),
            (vec![1, 2, 0, 0], 0)
        );
        assert_eq!(
            command(&mut drive, &[0xDE, 1, 0, 0, 0, 0, 0, 0, 0, 0]),
            (vec![0, 2, 5, 0], 0)
        );
        assert_eq!(
            command(&mut drive, &[0xDE, 2, 2, 0, 0, 0, 0, 0, 0, 0]),
            (vec![0, 2, 3, 0], 0)
        );
        let (raw_toc, status) = command(&mut drive, &[0xDE, 3, 0, 0, 0, 0, 0, 0, 0, 0]);
        assert_eq!(status, 0);
        assert_eq!(raw_toc.len(), 2 + 5 * 10);

        // Legacy PF=0 MODE SELECT (10 bytes) + MODE SENSE page 0 round trip.
        begin(&mut drive, &[0x15, 0, 0, 0, 10, 0]);
        for data in [0, 0, 0, 0, 0xC0, 0, 0, 0, 0, 7] {
            assert_eq!(byte(&mut drive, Some(data)).phase, ScsiPhase::DataOut);
        }
        assert_eq!(reply(&mut drive).1, 0);
        let (page0, status) = command(&mut drive, &[0x1A, 0, 0, 0, 10, 0]);
        assert_eq!(status, 0);
        assert_eq!(page0, [9, 0, 0x80, 0, 0xC0, 0, 0, 0, 0, 7]);
        assert_eq!(command(&mut drive, &[0x15, 0, 0, 0, 0, 0]).1, 0);

        // $D8 search paused + $D9 loop mode + $D2 scan.
        assert_eq!(
            command(&mut drive, &[0xD8, 0, 2, 0, 0, 0, 0, 0, 0, 0x80]).1,
            0
        );
        assert_eq!(drive.debug_view().playback, Playback::Paused);
        assert_eq!(
            command(&mut drive, &[0xD9, 4, 0, 0, 0, 5, 0, 0, 0, 0x00]).1,
            0
        );
        assert_eq!(drive.debug_view().playback, Playback::Playing);
        assert_eq!(
            command(&mut drive, &[0xD2, 2, 0, 0, 0, 5, 0, 0, 0, 0x00]).1,
            0
        );
        assert_eq!(drive.debug_view().playback, Playback::Scanning);

        // Coasting matches single-clock stepping for a paced data read.
        let mut stepped = Drive::new(Box::new([test_disc()]));
        let mut coasted = Drive::new(Box::new([test_disc()]));
        for d in [&mut stepped, &mut coasted] {
            begin(d, &[0x15, 16, 0, 0, 12, 0]);
            for data in [0, 0, 0, 8, 0x81, 0, 0, 0, 0, 0, 9, 20] {
                byte(d, Some(data));
            }
            assert_eq!(reply(d).1, 0);
            begin(d, &[8, 0, 0, 0, 1, 0]);
        }
        let quiet = coasted.quiet_clocks();
        assert_eq!(quiet, SECTOR_CLOCKS - 1);
        coasted.coast(quiet);
        for _ in 0..quiet {
            stepped.clock(None::<&mut fn(SectorRead)>).unwrap();
        }
        assert_eq!(coasted.quiet_clocks(), 0);
        assert_eq!(stepped.quiet_clocks(), 0);
        coasted.clock(None::<&mut fn(SectorRead)>).unwrap();
        stepped.clock(None::<&mut fn(SectorRead)>).unwrap();
        assert_eq!(target(&mut coasted), target(&mut stepped));
        assert_eq!(target(&mut coasted).data, Some(0x6D));
    }

    #[test]
    fn cd00_layout_is_locked() {
        let digest = top_state::file::layout::<DriveState>();
        top_state::file::assert_locked_layout(SCHEMA.tag, SCHEMA.version, digest);
    }
}
