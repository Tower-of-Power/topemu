// SPDX-License-Identifier: MPL-2.0
//! Optical drive mechanism for Mattel `HyperScan`, composing `top-disc` media
//! and [`Lid`] actions with the SPG290A CD servo interface.
//!
//! # Used in
//!
//! Mattel `HyperScan` K4386 main board, BA5901 motor driver and optical pickup
//! connected to U7 (SPG290A) \[1].
//!
//! # Overview
//!
//! [`CdDrive`] owns only guest-visible mechanical state: [`Lid`] position and
//! selected disc index, spindle phase, optical head timeline cursor, speed
//! multiplier (`1x`/`2x`/`4x`/`8x`), deterministic seek countdown, and active
//! CD-DA 44.1 kHz playback framing. Immutable disc media ([`DiscSet`]) stays
//! outside the board state and is borrowed on each step. Host provider errors
//! propagate directly as [`MediaFault`], distinct from guest-visible damaged
//! sectors, invalid Q subchannels, out-of-bounds seeks, and lid-open aborts.
//!
//! # Behaviour and quirks
//!
//! 1. **Exact integer sector and CD-DA periods.** On the 127.008 GHz board
//!    grid, 1x/2x/4x/8x CD sectors span `1,693,440,000`, `846,720,000`,
//!    `423,360,000` and `211,680,000` ticks, and one 44.1 kHz CD-DA stereo
//!    sample pair spans `2,880,000` ticks (`588 * 2,880,000 = 1x` sector
//!    exactly) \[2].
//! 2. **Lead-in TOC and lead-out Q synthesis.** While the head scans the
//!    provisional 7,500-sector lead-in (`single-source` \[3]), Q subchannels
//!    cycle through ECMA-130 TOC points `0xA0`, `0xA1`, `0xA2` and track start
//!    entries `0x01..=N`, sealed with genuine ECMA-130 CRC-16 via
//!    [`SubQ::sealed`]. Program-area frames unpack the media's real subcode
//!    via [`SubQ::unpack`] and drop Q readiness if CRC-16 fails.
//! 3. **Seek timing, same-tick ordering and lid-open during seek.** Seeking
//!    transitions the drive into [`DrivePhase::Seeking`] for a deterministic
//!    distance-dependent duration (`1..=15` 1x sector periods, ~13.3–200 ms,
//!    provisional Q5). On a tick where both a CPU command and a sector boundary
//!    occur, the drive drains the CPU command before delivering a due sector so
//!    a fresh `SEEK`/`STOP` supersedes a stale arrival without subtracting
//!    prior ticks from the new seek timer. Opening the lid via
//!    [`LidAction::Open`] immediately stops the motor, mutes CD-DA, and
//!    notifies [`Spg290::set_cd_drive_status`], aborting any active seek
//!    (`SEEK_LOST` + `IRQ_LID_OPEN | IRQ_ERROR`) or in-flight DMA.
//! 4. **CD-DA 44.1 kHz playback.** At 1x speed in CD-DA mode (`SYNC = 1`) on
//!    an audio track (`SectorKind::Audio`), each arriving 2,352-byte sector
//!    streams both through SPG290A CD DMA and as 588 stereo 16-bit PCM pairs
//!    paced at `CDDA_SAMPLE_TICKS` into the board's canonical 48 kHz resampler.
//!
//! # Known unknowns
//!
//! No ledger range allocated. Q5 \[1] tracks physical spindle spin-up time,
//! seek profile, lead-in/lead-out lengths, free-running head behavior during
//! `PAUSE`/`STOP`, warm `Reset::System` recovery (provisionally returning a
//! closed seated disc directly to `Tracking` at 1x without re-running spin-up),
//! legal speed switches, retry policy and CD-DA analogue routing. All
//! mechanical timings here are provisional integer constants aligned to the
//! 127.008 GHz board grid.
//!
//! # References
//!
//! 1. `docs/research/hyperscan/README.md:274–308,459`.
//! 2. `docs/research/hyperscan/plan.md:68,85–126,283`.
//! 3. [MAME](https://github.com/mamedev/mame/tree/72764c31cd48f12e82bc86fbd8f92a33972a5dbd),
//!    `src/devices/machine/spg290_cdservo.cpp:13–14,350–415`.

use alloc::vec::Vec;

use top_disc::subchannel::SubQ;
use top_disc::{CdMedia, DiscSet, Frame, Lid, LidAction, LidError, MediaFault, SectorKind};
use top_spg290::cd::{DriveStatus, RAW_SECTOR_BYTES, SectorArrival, SectorError, ServoCommand};
use top_spg290::{Spg290, TICKS_PER_SECOND};

/// Exact board grid ticks per 1x CD sector (75 Hz: `1,693,440,000`).
pub const CD_SECTOR_1X_TICKS: u64 = TICKS_PER_SECOND / 75;
/// Exact board grid ticks per 44.1 kHz CD-DA stereo sample pair (`2,880,000`).
pub const CDDA_SAMPLE_TICKS: u64 = TICKS_PER_SECOND / 44_100;
/// Provisional deterministic spin-up and TOC focus period (2 sectors at 1x).
pub const SPIN_UP_TICKS: u64 = 2 * CD_SECTOR_1X_TICKS;
/// Provisional minimum seek duration (1 sector at 1x, ~13.33 ms).
pub const SEEK_BASE_TICKS: u64 = CD_SECTOR_1X_TICKS;
/// Provisional maximum seek duration (15 sectors at 1x, 200 ms).
pub const SEEK_MAX_TICKS: u64 = 15 * CD_SECTOR_1X_TICKS;

const LEADIN_SECTORS: u32 = 7_500;
const LEADOUT_SECTORS: u32 = 6_750;
const CDDA_PAIRS_PER_SECTOR: usize = RAW_SECTOR_BYTES / 4;

const _: () = assert!(TICKS_PER_SECOND % (75 * 8) == 0);
const _: () = assert!(TICKS_PER_SECOND % 44_100 == 0);
const _: () = assert!(CDDA_PAIRS_PER_SECTOR as u64 * CDDA_SAMPLE_TICKS == CD_SECTOR_1X_TICKS);

/// Mechanical state of the optical drive.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum DrivePhase {
    /// Lid open; motor halted, no focus or subcode.
    LidOpen,
    /// Lid closed with no disc seated.
    #[default]
    NoDisc,
    /// Lid closed with a disc; spinning up and acquiring focus.
    SpinUp { remaining: u64 },
    /// Focused and tracking at the current speed multiplier.
    Tracking,
    /// Seeking to an absolute 75 Hz program frame (including the 150-frame bias).
    Seeking { target: u32, remaining: u64 },
}

/// Guest-visible optical drive mechanics attached to [`Spg290`].
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct CdDrive {
    pub(crate) lid: Lid,
    pub(crate) phase: DrivePhase,
    pub(crate) speed: u8,
    pub(crate) head_pos: u32,
    pub(crate) sector_remaining: u64,
    pub(crate) cdda_samples: Vec<[i16; 2]>,
    pub(crate) cdda_cursor: u16,
    pub(crate) cdda_remaining: u64,
    pub(crate) cdda_held: [i16; 2],
}

impl Default for CdDrive {
    fn default() -> Self {
        Self {
            lid: Lid::default(),
            phase: DrivePhase::NoDisc,
            speed: 1,
            head_pos: 0,
            sector_remaining: 0,
            cdda_samples: Vec::new(),
            cdda_cursor: 0,
            cdda_remaining: 0,
            cdda_held: [0, 0],
        }
    }
}

const fn sector_period(speed: u8) -> u64 {
    match speed {
        2 => CD_SECTOR_1X_TICKS / 2,
        4 => CD_SECTOR_1X_TICKS / 4,
        8 => CD_SECTOR_1X_TICKS / 8,
        _ => CD_SECTOR_1X_TICKS,
    }
}

fn seek_duration(current_frame: u32, target_frame: u32) -> u64 {
    let distance = u64::from(current_frame.abs_diff(target_frame));
    let extra_sectors = (distance / 1_000).min(14);
    SEEK_BASE_TICKS
        .saturating_add(extra_sectors.saturating_mul(CD_SECTOR_1X_TICKS))
        .min(SEEK_MAX_TICKS)
}

fn to_bcd(value: u32) -> u8 {
    let clamped = value.min(99);
    let hi = u8::try_from(clamped / 10).unwrap_or(9);
    let lo = u8::try_from(clamped % 10).unwrap_or(9);
    (hi << 4) | lo
}

fn frames_to_bcd_msf(frame: u32) -> [u8; 3] {
    let total_seconds = frame / 75;
    let minutes = total_seconds / 60;
    let seconds = total_seconds % 60;
    let frames = frame % 75;
    [to_bcd(minutes), to_bcd(seconds), to_bcd(frames)]
}

fn leadin_subq(media: &CdMedia, leadin_index: u32) -> [u8; 12] {
    let tracks = media.tracks();
    let count = u32::try_from(tracks.len()).unwrap_or(1);
    let cycle = count + 3;
    let slot = leadin_index % cycle;
    let running = frames_to_bcd_msf(leadin_index);
    let first_ctrl = media.control(0).unwrap_or(4);
    let (control, point, value) = match slot {
        0 => (first_ctrl, 0xa0, [0x01, 0x00, 0x00]),
        1 => (first_ctrl, 0xa1, [to_bcd(count), 0x00, 0x00]),
        2 => (first_ctrl, 0xa2, frames_to_bcd_msf(media.lead_out())),
        _ => {
            let idx = usize::try_from(slot - 3).unwrap_or(0);
            let ctrl = media.control(idx).unwrap_or(4);
            let start = tracks.get(idx).map_or(150, |track| track.index_one);
            (ctrl, to_bcd(slot - 2), frames_to_bcd_msf(start))
        }
    };
    let q0 = (control << 4) | 1;
    SubQ::sealed([
        q0, 0x00, point, running[0], running[1], running[2], 0x00, value[0], value[1], value[2],
    ])
    .0
}

fn leadout_subq(media: &CdMedia, abs_frame: u32) -> [u8; 12] {
    let last_idx = media.tracks().len().saturating_sub(1);
    let control = media.control(last_idx).unwrap_or(4);
    let q0 = (control << 4) | 1;
    let rel = frames_to_bcd_msf(abs_frame.saturating_sub(media.lead_out()));
    let abs = frames_to_bcd_msf(abs_frame);
    SubQ::sealed([
        q0, 0xaa, 0x01, rel[0], rel[1], rel[2], 0x00, abs[0], abs[1], abs[2],
    ])
    .0
}

fn decode_cdda_sector(raw: &[u8; RAW_SECTOR_BYTES]) -> Vec<[i16; 2]> {
    let mut pairs = Vec::with_capacity(CDDA_PAIRS_PER_SECTOR);
    for chunk in raw.chunks_exact(4) {
        let left = i16::from_le_bytes([chunk[0], chunk[1]]);
        let right = i16::from_le_bytes([chunk[2], chunk[3]]);
        pairs.push([left, right]);
    }
    pairs
}

impl CdDrive {
    #[must_use]
    pub const fn lid(&self) -> Lid {
        self.lid
    }

    #[must_use]
    pub const fn phase(&self) -> DrivePhase {
        self.phase
    }

    #[must_use]
    pub const fn speed(&self) -> u8 {
        self.speed
    }

    /// Current optical head timeline position (frames `0..7500` are lead-in;
    /// `7500 + abs_frame` addresses program frame `abs_frame`).
    #[must_use]
    pub const fn head_position(&self) -> u32 {
        self.head_pos
    }

    /// Current held 44.1 kHz CD-DA stereo sample pair (`[0, 0]` when silent).
    #[must_use]
    pub const fn audio_output(&self) -> [i16; 2] {
        self.cdda_held
    }

    pub(crate) const fn status(&self) -> DriveStatus {
        match self.phase {
            DrivePhase::LidOpen => DriveStatus::LidOpen,
            DrivePhase::NoDisc => DriveStatus::NoDisc,
            DrivePhase::SpinUp { .. } => DriveStatus::SpinningUp,
            DrivePhase::Seeking { .. } => DriveStatus::Seeking,
            DrivePhase::Tracking => DriveStatus::Ready,
        }
    }

    fn silence_cdda(&mut self) {
        self.cdda_samples.clear();
        self.cdda_cursor = 0;
        self.cdda_remaining = 0;
        self.cdda_held = [0, 0];
    }

    fn start_cdda_sector(&mut self, samples: Vec<[i16; 2]>) {
        if let Some(&first) = samples.first() {
            self.cdda_samples = samples;
            self.cdda_held = first;
            self.cdda_cursor = 1;
            self.cdda_remaining = CDDA_SAMPLE_TICKS;
        } else {
            self.silence_cdda();
        }
    }

    /// Apply a user lid action (`Open`, `Insert`, `Remove`, `Close`) and update
    /// the SPG290A mechanical status pins immediately.
    ///
    /// # Errors
    /// Propagates [`LidError`] when attempting to change a disc with the lid
    /// closed or inserting a disc index absent from `discs`.
    pub fn move_lid(
        &mut self,
        soc: &mut Spg290,
        discs: &DiscSet,
        action: LidAction,
    ) -> Result<(), LidError> {
        let was_open = self.lid.is_open();
        self.lid.apply(discs, action)?;
        match action {
            LidAction::Open => {
                if was_open {
                    return Ok(());
                }
                self.phase = DrivePhase::LidOpen;
                self.sector_remaining = 0;
                self.silence_cdda();
            }
            LidAction::Insert(_) | LidAction::Remove => {
                self.phase = DrivePhase::LidOpen;
            }
            LidAction::Close => {
                if !was_open {
                    return Ok(());
                }
                self.silence_cdda();
                if self.lid.disc().is_some() {
                    self.phase = DrivePhase::SpinUp {
                        remaining: SPIN_UP_TICKS,
                    };
                    self.head_pos = 0;
                    self.sector_remaining = 0;
                } else {
                    self.phase = DrivePhase::NoDisc;
                    self.sector_remaining = 0;
                }
            }
        }
        soc.set_cd_drive_status(self.status());
        Ok(())
    }

    /// Reset drive command/seek/audio state on a console system reset while
    /// preserving physical lid and seated disc state.
    pub(crate) fn on_system_reset(&mut self, soc: &mut Spg290) {
        self.speed = 1;
        self.silence_cdda();
        self.phase = if self.lid.is_open() {
            DrivePhase::LidOpen
        } else if self.lid.disc().is_some() {
            self.sector_remaining = sector_period(self.speed);
            DrivePhase::Tracking
        } else {
            DrivePhase::NoDisc
        };
        soc.set_cd_drive_status(self.status());
    }

    /// Ticks until the next mechanical or CD-DA sample boundary, or `u64::MAX`
    /// when idle.
    #[must_use]
    pub(crate) fn next_deadline(&self) -> u64 {
        let mut deadline = match self.phase {
            DrivePhase::LidOpen | DrivePhase::NoDisc => u64::MAX,
            DrivePhase::SpinUp { remaining } | DrivePhase::Seeking { remaining, .. } => {
                remaining.max(1)
            }
            DrivePhase::Tracking => self.sector_remaining.max(1),
        };
        if self.cdda_remaining > 0 {
            deadline = deadline.min(self.cdda_remaining);
        }
        deadline
    }

    pub(crate) fn drain_commands(&mut self, soc: &mut Spg290, discs: Option<&DiscSet>) {
        while let Some(cmd) = soc.take_cd_command() {
            self.handle_command(soc, discs, cmd);
        }
    }

    fn active_media<'a>(&self, discs: Option<&'a DiscSet>) -> Option<&'a CdMedia> {
        if self.lid.is_open() {
            return None;
        }
        let index = self.lid.disc()?;
        discs?.disc(index)
    }

    fn handle_command(&mut self, soc: &mut Spg290, discs: Option<&DiscSet>, cmd: ServoCommand) {
        match cmd {
            ServoCommand::SetSpeed(speed) => {
                self.speed = speed;
                let period = sector_period(speed);
                if self.sector_remaining > period {
                    self.sector_remaining = period;
                }
                if speed != 1 {
                    self.silence_cdda();
                }
            }
            ServoCommand::Skip(delta) => {
                let Some(media) = self.active_media(discs) else {
                    return;
                };
                let max_pos = LEADIN_SECTORS
                    .saturating_add(media.lead_out())
                    .saturating_add(LEADOUT_SECTORS)
                    .saturating_sub(1);
                let current = i64::from(self.head_pos);
                let next = (current + i64::from(delta)).clamp(0, i64::from(max_pos));
                self.head_pos = u32::try_from(next).unwrap_or(0);
            }
            ServoCommand::Seek(target) => {
                self.silence_cdda();
                if self.lid.is_open() {
                    soc.deliver_cd_sector(&SectorArrival {
                        frame: None,
                        audio: false,
                        subq: None,
                        data: Err(SectorError::LidOpen),
                        extra: [0; 16],
                    });
                    return;
                }
                let Some(media) = self.active_media(discs) else {
                    soc.deliver_cd_sector(&SectorArrival {
                        frame: None,
                        audio: false,
                        subq: None,
                        data: Err(SectorError::SeekLost),
                        extra: [0; 16],
                    });
                    return;
                };
                if target >= media.lead_out() {
                    soc.deliver_cd_sector(&SectorArrival {
                        frame: Some(target),
                        audio: false,
                        subq: None,
                        data: Err(SectorError::SeekLost),
                        extra: [0; 16],
                    });
                    return;
                }
                let current_frame = self.head_pos.saturating_sub(LEADIN_SECTORS);
                let spin_extra = match self.phase {
                    DrivePhase::SpinUp { remaining } => remaining,
                    _ => 0,
                };
                let remaining = spin_extra.saturating_add(seek_duration(current_frame, target));
                self.phase = DrivePhase::Seeking { target, remaining };
                self.sector_remaining = 0;
                soc.set_cd_drive_status(self.status());
            }
            ServoCommand::Pause | ServoCommand::Stop => {
                self.silence_cdda();
                if matches!(self.phase, DrivePhase::Seeking { .. })
                    && self.active_media(discs).is_some()
                {
                    self.phase = DrivePhase::Tracking;
                    self.sector_remaining = sector_period(self.speed);
                    soc.set_cd_drive_status(self.status());
                }
            }
            ServoCommand::Receive => {
                if self.active_media(discs).is_some()
                    && matches!(self.phase, DrivePhase::Tracking)
                    && self.sector_remaining == 0
                {
                    self.sector_remaining = sector_period(self.speed);
                }
            }
        }
    }

    pub(crate) fn step(
        &mut self,
        soc: &mut Spg290,
        discs: Option<&DiscSet>,
        elapsed: u64,
    ) -> Result<(), MediaFault> {
        if self.cdda_remaining > 0 {
            if elapsed >= self.cdda_remaining {
                self.cdda_remaining = 0;
                if self.lid.is_open() || !soc.cd_cdda_streaming() {
                    self.silence_cdda();
                } else if let Some(&pair) = self.cdda_samples.get(usize::from(self.cdda_cursor)) {
                    self.cdda_held = pair;
                    self.cdda_cursor += 1;
                    self.cdda_remaining = CDDA_SAMPLE_TICKS;
                } else {
                    self.silence_cdda();
                }
            } else {
                self.cdda_remaining -= elapsed;
            }
        }

        let mut deliver_due = false;
        match self.phase {
            DrivePhase::LidOpen | DrivePhase::NoDisc => {}
            DrivePhase::SpinUp { remaining } => {
                if elapsed >= remaining {
                    self.phase = DrivePhase::Tracking;
                    self.sector_remaining = sector_period(self.speed);
                    soc.set_cd_drive_status(self.status());
                } else {
                    self.phase = DrivePhase::SpinUp {
                        remaining: remaining - elapsed,
                    };
                }
            }
            DrivePhase::Seeking { target, remaining } => {
                if elapsed >= remaining {
                    self.phase = DrivePhase::Tracking;
                    self.head_pos = LEADIN_SECTORS.saturating_add(target);
                    self.sector_remaining = sector_period(self.speed);
                    soc.set_cd_drive_status(self.status());
                    deliver_due = true;
                } else {
                    self.phase = DrivePhase::Seeking {
                        target,
                        remaining: remaining - elapsed,
                    };
                }
            }
            DrivePhase::Tracking => {
                if self.sector_remaining == 0 {
                    self.sector_remaining = sector_period(self.speed);
                } else if elapsed >= self.sector_remaining {
                    self.sector_remaining = sector_period(self.speed);
                    deliver_due = true;
                } else {
                    self.sector_remaining -= elapsed;
                }
            }
        }

        // Drain any CPU commands emitted on this final tick before delivering
        // a Tracking/Seeking arrival so a same-tick SEEK/STOP supersedes a
        // stale lead-in or prior-target delivery without retroactively
        // subtracting `elapsed` from the newly queued seek timer.
        self.drain_commands(soc, discs);
        if deliver_due && matches!(self.phase, DrivePhase::Tracking) {
            self.deliver_head_sector(soc, discs)?;
            self.drain_commands(soc, discs);
        }
        Ok(())
    }

    fn deliver_head_sector(
        &mut self,
        soc: &mut Spg290,
        discs: Option<&DiscSet>,
    ) -> Result<(), MediaFault> {
        let Some(media) = self.active_media(discs) else {
            return Ok(());
        };
        let total_max = LEADIN_SECTORS
            .saturating_add(media.lead_out())
            .saturating_add(LEADOUT_SECTORS);

        if self.head_pos < LEADIN_SECTORS {
            let subq = leadin_subq(media, self.head_pos);
            self.head_pos = (self.head_pos + 1) % LEADIN_SECTORS;
            soc.deliver_cd_sector(&SectorArrival {
                frame: None,
                audio: false,
                subq: Some(subq),
                data: Err(SectorError::Unreadable),
                extra: [0; 16],
            });
            return Ok(());
        }

        let abs_frame = self.head_pos - LEADIN_SECTORS;
        if abs_frame < media.lead_out() {
            if !media.contains_frame(abs_frame) {
                self.head_pos = (self.head_pos + 1).min(total_max.saturating_sub(1));
                soc.deliver_cd_sector(&SectorArrival {
                    frame: Some(abs_frame),
                    audio: false,
                    subq: None,
                    data: Err(SectorError::Unreadable),
                    extra: [0; 16],
                });
                return Ok(());
            }
            let mut frame = Frame::default();
            media.read_normalized(abs_frame, &mut frame)?;
            let unpacked = SubQ::unpack(&frame.subcode);
            let subq = unpacked.is_valid().then_some(unpacked.0);
            let audio = frame.kind == SectorKind::Audio;
            let cdda_pairs = if audio && self.speed == 1 {
                Some(decode_cdda_sector(&frame.raw))
            } else {
                None
            };
            self.head_pos = (self.head_pos + 1).min(total_max.saturating_sub(1));
            soc.deliver_cd_sector(&SectorArrival {
                frame: Some(abs_frame),
                audio,
                subq,
                data: Ok(frame.raw),
                extra: [0; 16],
            });
            if let Some(pairs) = cdda_pairs.filter(|_| soc.cd_cdda_streaming()) {
                self.start_cdda_sector(pairs);
            }
            return Ok(());
        }

        let subq = leadout_subq(media, abs_frame);
        self.head_pos = (self.head_pos + 1).min(total_max.saturating_sub(1));
        soc.deliver_cd_sector(&SectorArrival {
            frame: Some(abs_frame),
            audio: false,
            subq: Some(subq),
            data: Err(SectorError::SeekLost),
            extra: [0; 16],
        });
        Ok(())
    }
}
