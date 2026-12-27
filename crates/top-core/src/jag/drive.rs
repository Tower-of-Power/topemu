// SPDX-License-Identifier: MPL-2.0
//! Philips mechanism boundary for the Jaguar CD (ADR-0035 and the Butch
//! header, notes 2–4 and 6–8). Drive addresses are absolute 75 Hz frames.
//! One sector interval bounds the provisional spin-up and seek, and one
//! emulated millisecond separates DSA transactions (U-2861). Media changes
//! fence pending drive, DSA and FIFO work at the host cut (U-2863).
//!
//! Data mode delivers the complete BIN stream, preserving sync words, headers,
//! payload and the last serial bit across sector boundaries. The guest BIOS
//! locates the sync and boot header and owns every subsequent boot decision
//! (Butch notes 7 and 9). Stored INDEX 00 data is read at its absolute address.
//! Declared virtual gaps use the media provider's normalized bytes. An
//! unavailable physical pregap fails the read in either mode, even when the
//! normalized view has placeholder bytes (ADR-0035, U-2869). A failed read
//! ends the stream after clocking out the preceding pair's last bit if needed
//! (provisional error handling, U-2862/U-2867).
//!
//! Dumps without the two-second pause before a session's first track leave
//! those frames outside every session. The BIOS starts its boot read six
//! frames before that track, so the drive accepts a seek there and plays
//! the pause as the digital silence the CD standard requires (U-2869).
//!
//! A fixed host override changes data serialization at the same sector
//! boundary as a guest speed change, using the latched guest mode to
//! distinguish data from CD-DA. DSA replies, seeking, and CD-DA retain
//! stock timing. Butch's FIFO accepts pairs while its feed is enabled and
//! space is available. The spindle and Jerry route run without FIFO
//! backpressure: at capacity the newest FIFO pair is dropped and unread
//! pairs stay ordered. The existing threshold IRQ behavior remains in
//! effect. Retail FIFO/BIOS qualification is open under U-2860; the
//! fixed overrides are covered by the authored transport fixture.
//!
//! A powered mechanism clocks zero words at 44.1 kHz between media pairs,
//! including while stopped, paused, seeking or empty (single-source \[3]).
//! The next real pair starts on a frame boundary. The last loaded pair
//! finishes on its original clock, including the right word's last bit
//! after word select changes. Idle clocks leave the FIFO, subcode and
//! sector status alone. The scheduler visits every edge only when the
//! serial route feeds slave Jerry. Internally clocked Jerry reads the
//! current CD data level at its own edges. Clock switching and the exact
//! hardware phase of these transitions remain open under U-2867.
//!
//! [1] `docs/adr/0035-atari-jaguar-family.md:99–147,336–341`.
//! [2] `crates/top-butch/src/lib.rs:164–182`, FIFO and IRQ contract.
//! [3] `crates/top-butch/src/lib.rs:191–210`, note 6, external serial clock.

use alloc::sync::Arc;
use top_butch::Butch;
use top_jerry::{SerialInput, SerialRun};
use top_state::{MemBlock, MemClass, MemId, Pod};
use top_time::JagTimebase;

use crate::{CdLayout, CdMedia, CdRawStatus, CdSession, Frame, SectorKind};

use super::cdunit::DRIVE_CHUNK;
use super::debug::{Capture, DebugEvent};

const PAIRS: u16 = 588;
const HALF_EDGES: u64 = 64;
/// Frames of the standard pause before a session's first program frame.
const SESSION_PAUSE: u32 = 150;
const NO_DISC: u16 = 0x0402;
const NO_TOC: u16 = 0x0408;
const BAD_COMMAND: u16 = 0x0401;
const OK: u16 = 0x0400;
const SECTOR: usize = 2352;

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Pod)]
#[repr(u8)]
enum SeekCompletion {
    #[default]
    Stopped = 0,
    Playback = 1,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod)]
pub(super) struct DriveState {
    #[id(1)]
    pub disc: Option<u16>,
    #[id(2)]
    pub open: bool,
    #[id(3)]
    generation: u64,
    #[id(4)]
    ready_at: Option<u64>,
    #[id(5)]
    seek_at: Option<u64>,
    #[id(6)]
    seek_frame: u32,
    #[id(7)]
    seek_reply: u16,
    #[id(8)]
    seek_completion: SeekCompletion,
    #[id(9)]
    msf: [u8; 2],
    #[id(10)]
    mode: u8,
    #[id(11)]
    volume: u8,
    #[id(12)]
    format: u8,
    #[id(13)]
    next: Option<u64>,
    #[id(14)]
    paused: bool,
    #[id(15)]
    frame: u32,
    #[id(16)]
    end: u32,
    #[id(18)]
    pair: u16,
    // Phase 1 means the phase-zero edge at serial_at latched a media pair.
    // Phase 0 denotes the initial idle clock, before the first media pair.
    #[id(19)]
    phase: u8,
    #[id(20)]
    words: [u16; 2],
    #[id(21)]
    tail: bool,
    #[id(22)]
    q: [u8; 12],
    #[id(23)]
    sector_mode: u8,
    #[id(25)]
    seek_end: u32,
    #[id(26)]
    serial_at: u64,
}

impl Default for DriveState {
    fn default() -> Self {
        Self {
            disc: None,
            open: false,
            generation: 0,
            ready_at: None,
            seek_at: None,
            seek_frame: 0,
            seek_end: 0,
            seek_reply: 0,
            seek_completion: SeekCompletion::Stopped,
            msf: [0; 2],
            mode: 2,
            volume: 255,
            format: 0,
            next: None,
            paused: false,
            frame: 0,
            end: 0,
            pair: 0,
            phase: 0,
            words: [0; 2],
            tail: false,
            q: [0; 12],
            sector_mode: 2,
            serial_at: 0,
        }
    }
}

/// State of the mechanism, independent of the last requested BIOS operation.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum Transport {
    Reset,
    TrayOpen,
    #[default]
    NoDisc,
    SpinUp,
    Stopped,
    Seeking,
    Playing,
    Paused,
}

impl DriveState {
    /// Read the mechanism and the Q block already staged for the current
    /// sector. A completed seek can precede the first pair by a full DSA turn.
    pub(super) fn debug_playback(&self, held: bool) -> (Transport, u8, Option<[u8; 12]>) {
        let transport = if held {
            Transport::Reset
        } else if self.open {
            Transport::TrayOpen
        } else if self.disc.is_none() {
            Transport::NoDisc
        } else if self.ready_at.is_some() {
            Transport::SpinUp
        } else if self.seeking() {
            Transport::Seeking
        } else if self.paused {
            Transport::Paused
        } else if self.next.is_some() {
            Transport::Playing
        } else {
            Transport::Stopped
        };
        (transport, self.volume, (self.pair != 0).then_some(self.q))
    }

    pub fn seeking(&self) -> bool {
        self.seek_at.is_some()
    }

    pub fn valid_at(&self, media: &[CdMedia], grid: JagTimebase, cut: u64, held: bool) -> bool {
        let disc = self.disc.and_then(|index| media.get(usize::from(index)));
        let present = disc.is_some() && !self.open && !held;
        let period = grid.sector_period(false);
        let deadlines = [self.ready_at, self.seek_at, self.next];
        self.disc.is_none() == disc.is_none()
            && (present || deadlines.iter().all(Option::is_none) && !self.paused)
            && (self.ready_at.is_none() || self.seek_at.is_none() && self.next.is_none())
            && (self.seek_at.is_none()
                || disc.is_some_and(|d| {
                    self.seek_frame < self.seek_end && self.seek_end <= d.lead_out()
                }) && self.next.is_none()
                    && !self.paused
                    && matches!(self.seek_reply, 0x0100..=0x0163))
            && (!self.paused || self.next.is_none())
            && (self.next.is_none() && !self.paused
                || disc.is_some_and(|d| self.frame <= self.end && self.end <= d.lead_out()))
            && self.pair <= PAIRS
            && (self.next.is_some() || self.paused || self.pair == 0)
            && (self.phase != 0 || self.pair == 0)
            && (self.next.is_none() && !self.paused || self.frame < self.end)
            && match self.phase {
                0 => self.serial_at <= cut && self.words == [0; 2] && !self.tail,
                1 => !held && self.serial_at < cut,
                _ => false,
            }
            && matches!(self.mode & 7, 1 | 2)
            && matches!(self.sector_mode & 7, 1 | 2)
            && deadlines
                .into_iter()
                .flatten()
                .all(|at| at >= cut && at - cut <= period)
    }
}

pub(super) struct Drive {
    pub state: DriveState,
    pub sector: MemBlock,
    media: Arc<[CdMedia]>,
    grid: JagTimebase,
    speed: super::CdSpeed,
}

impl Drive {
    pub fn new(media: Arc<[CdMedia]>, grid: JagTimebase, speed: super::CdSpeed) -> Self {
        let mut drive = Self {
            state: DriveState {
                disc: (!media.is_empty()).then_some(0),
                ..DriveState::default()
            },
            sector: MemBlock::new(
                MemId {
                    path: DRIVE_CHUNK.1,
                    key: 16,
                },
                MemClass::Volatile,
                SECTOR,
            ),
            media,
            grid,
            speed,
        };
        drive.reset(0, false);
        drive
    }

    pub fn reset(&mut self, at: u64, held: bool) {
        self.state.serial_at = at;
        self.state.phase = 0;
        self.state.words = [0; 2];
        self.state.tail = false;
        self.state.sector_mode = DriveState::default().sector_mode;
        self.reset_transport(at, held);
    }

    fn reset_transport(&mut self, at: u64, held: bool) {
        self.state = DriveState {
            disc: self.state.disc,
            open: self.state.open,
            generation: self.state.generation.wrapping_add(1),
            serial_at: self.state.serial_at,
            phase: self.state.phase,
            words: self.state.words,
            tail: self.state.tail,
            sector_mode: self.state.sector_mode,
            ..DriveState::default()
        };
        self.clear_sector();
        if !held && !self.state.open && self.state.disc.is_some() {
            self.state.ready_at = Some(at.saturating_add(self.grid.sector_period(false)));
        }
    }

    pub fn set_tray(&mut self, open: bool, disc: Option<u16>, at: u64, held: bool) -> bool {
        if disc.is_some_and(|index| usize::from(index) >= self.media.len()) {
            return false;
        }
        self.state.open = open;
        self.state.disc = disc;
        self.reset_transport(at, held);
        true
    }

    pub fn turn(&self) -> u64 {
        self.grid.ticks_per_second() / 1000
    }

    pub fn deadline(&self, from: u64, listening: bool) -> Option<u64> {
        self.deadline_with_serial(listening.then(|| self.serial_edge(from)))
    }

    pub fn deadline_with_serial(&self, serial: Option<u64>) -> Option<u64> {
        [
            self.state.ready_at,
            self.state.seek_at,
            self.state.next,
            serial,
        ]
        .into_iter()
        .flatten()
        .min()
    }

    /// The quiet word body starting at the first external edge at or after `from`.
    /// The word-select transition and trailing receive edge use ordinary sampling.
    pub fn serial_run(&self, from: u64) -> Option<(u64, u64, SerialRun)> {
        let at = self.serial_edge(from);
        let idle_at = self.idle_at();
        let idle_half = self.grid.external_half_period(false);
        let (phase, words, period) =
            if self.state.phase != 0 && at < idle_at.saturating_add(2 * idle_half) {
                let half = self.half_period();
                (
                    at.saturating_sub(self.state.serial_at) / half,
                    self.state.words,
                    half,
                )
            } else {
                (
                    (at.saturating_sub(idle_at) / idle_half) % HALF_EDGES,
                    [0; 2],
                    idle_half,
                )
            };
        let (first, end, side) = match phase {
            2..=31 => (2, 32, 0),
            34..=63 => (34, 64, 1),
            _ => return None,
        };
        let run = SerialRun::new(
            words[side],
            side == 0,
            (phase - first).to_le_bytes()[0],
            (end - phase).to_le_bytes()[0],
        )?;
        Some((at, period, run))
    }

    pub(super) fn media(&self) -> Option<&CdMedia> {
        if self.state.open || self.state.ready_at.is_some() {
            return None;
        }
        self.media.get(usize::from(self.state.disc?))
    }

    pub(super) fn session(media: &CdMedia, index: u8) -> Option<CdSession> {
        if let Some(layout) = media.layout() {
            return layout.sessions().get(usize::from(index)).copied();
        }
        if index != 0 {
            return None;
        }
        Some(CdSession {
            first_track: 1,
            last_track: u8::try_from(media.tracks().len()).ok()?,
            start: media.tracks().first()?.start,
            lead_out: media.lead_out(),
        })
    }

    fn session_count(&self) -> u8 {
        self.media().map_or(0, |disc| {
            disc.layout()
                .map_or(u8::from(!disc.tracks().is_empty()), |layout| {
                    u8::try_from(layout.sessions().len()).unwrap_or_default()
                })
        })
    }

    fn toc(&self, long: bool, index: u8, chip: &mut Butch, at: u64) -> Option<()> {
        let media = self.media()?;
        let session = Self::session(media, index)?;
        let turn = self.turn();
        let count = u16::from(session.last_track.checked_sub(session.first_track)? + 1);
        if chip.reply_space() < if long { 5 * count + 1 } else { 6 } {
            return None;
        }
        if long {
            for number in session.first_track..=session.last_track {
                let info = media.tracks().get(usize::from(number - 1))?;
                chip.queue_reply(tag(0x60, number), at, turn);
                // The baseline BIOS-facing dialect repeats the track number.
                chip.queue_reply(tag(0x61, number), at, turn);
                Self::queue_msf(chip, 0x62, info.index_one, at, turn);
            }
            chip.end_long_toc(at, turn);
        } else {
            chip.queue_reply(tag(0x20, session.first_track), at, turn);
            chip.queue_reply(tag(0x21, session.last_track), at, turn);
            Self::queue_msf(chip, 0x22, session.lead_out, at, turn);
            chip.queue_reply(OK, at, turn);
        }
        Some(())
    }

    fn queue_msf(chip: &mut Butch, base: u8, absolute: u32, at: u64, turn: u64) {
        let [m, s, f] = msf(absolute);
        for (code, value) in [(base, m), (base + 1, s), (base + 2, f)] {
            chip.queue_reply(tag(code, value), at, turn);
        }
    }

    pub fn command(&mut self, command: u16, at: u64, chip: &mut Butch) {
        let [op, arg] = command.to_be_bytes();
        let turn = self.turn();
        let reply = match op {
            0x01 | 0x12 => self.seek(op, arg, at, chip),
            0x02 if arg == 0 => {
                self.stop();
                self.state.seek_completion = SeekCompletion::Stopped;
                Some(0x0200)
            }
            0x03 | 0x14 => self
                .toc(op == 0x14, arg, chip, at)
                .is_none()
                .then_some(NO_TOC),
            0x04 if arg == 0 => {
                self.state.paused |= self.state.next.take().is_some();
                Some(OK)
            }
            0x05 if arg == 0 => {
                if core::mem::take(&mut self.state.paused) {
                    self.state.next = Some(self.next_frame(at.saturating_add(1)));
                }
                Some(OK)
            }
            0x10 | 0x11 => {
                self.state.msf[usize::from(op - 0x10)] = arg;
                None
            }
            0x15 => {
                if matches!(arg & 7, 1 | 2) {
                    self.state.mode = arg;
                }
                Some(tag(0x17, arg))
            }
            0x18 => Some(
                if self.media().and_then(|d| Self::session(d, arg)).is_some() {
                    0x0143
                } else {
                    NO_DISC
                },
            ),
            0x50 if arg == 0 => Some(tag(0x03, self.session_count())),
            0x51 => {
                self.state.volume = arg;
                Some(command)
            }
            0x54 if arg == 0 => Some(tag(0x54, self.session_count())),
            0x70 => {
                self.state.format = arg;
                Some(command)
            }
            _ => Some(BAD_COMMAND),
        };
        if let Some(word) = reply {
            chip.queue_reply(word, at, turn);
        }
    }

    fn target(&self, media: &CdMedia, op: u8, arg: u8) -> Option<(u32, u32)> {
        let absolute = if op == 0x01 {
            media
                .tracks()
                .get(usize::from(arg.checked_sub(1)?))?
                .index_one
        } else {
            let [minutes, seconds] = self.state.msf;
            if minutes >= 100 || seconds >= 60 || arg >= 75 {
                return None;
            }
            (u32::from(minutes) * 60 + u32::from(seconds)) * 75 + u32::from(arg)
        };
        let session = if let Some(layout) = media.layout() {
            layout
                .sessions()
                .iter()
                .find(|s| (s.start..s.lead_out).contains(&absolute))
                .or_else(|| undumped_pause(layout, absolute))
                .copied()
        } else {
            Self::session(media, 0).filter(|s| (s.start..s.lead_out).contains(&absolute))
        }?;
        Some((absolute, session.lead_out))
    }

    fn seek(&mut self, op: u8, arg: u8, at: u64, chip: &mut Butch) -> Option<u16> {
        let Some(media) = self.media() else {
            return Some(NO_DISC);
        };
        let Some((frame, end)) = self.target(media, op, arg) else {
            return Some(BAD_COMMAND);
        };
        let found = tag(0x01, if op == 0x01 { arg } else { 0 });
        if self.state.next.is_some() && self.state.frame == frame {
            return Some(found);
        }
        if self.state.seeking() || chip.reply_space() == 0 {
            return Some(BAD_COMMAND);
        }
        self.stop();
        chip.flush_fifo();
        self.state.seek_at = Some(at.saturating_add(self.grid.sector_period(false)));
        self.state.seek_frame = frame;
        self.state.seek_end = end;
        self.state.seek_reply = found;
        self.state.seek_completion = SeekCompletion::Playback;
        chip.queue_seek(at, self.turn());
        None
    }

    fn stop(&mut self) {
        self.state.next = None;
        self.state.paused = false;
        self.clear_sector();
    }

    fn clear_sector(&mut self) {
        self.state.pair = 0;
        self.state.q = [0; 12];
        let written = self.sector.write(0, &[0; SECTOR]);
        debug_assert!(written);
    }

    pub fn sample(
        &mut self,
        at: u64,
        chip: &mut Butch,
        listening: bool,
        debug: &mut impl Capture,
    ) -> Option<SerialInput> {
        if self.state.ready_at == Some(at) {
            self.state.ready_at = None;
        }
        if self.state.seek_at == Some(at) {
            self.state.seek_at = None;
            self.state.frame = self.state.seek_frame;
            self.state.end = self.state.seek_end;
            chip.complete_seek(self.state.seek_reply, at, self.turn());
            if core::mem::take(&mut self.state.seek_completion) == SeekCompletion::Playback {
                self.state.next = Some(self.next_frame(at.saturating_add(self.turn())));
            }
        }
        if self.state.next == Some(at) {
            self.advance_pair(at, chip, debug);
        }
        (listening && self.serial_edge(at) == at).then(|| self.serial_pins(at))
    }

    pub fn serial_half_period(&self, at: u64) -> u64 {
        if self.state.phase != 0 && at <= self.idle_at().saturating_add(self.half_period()) {
            self.half_period()
        } else {
            self.grid.external_half_period(false)
        }
    }

    fn half_period(&self) -> u64 {
        self.grid
            .external_half_period(self.speed.double_data(self.state.sector_mode))
    }

    fn idle_at(&self) -> u64 {
        self.state
            .serial_at
            .saturating_add(u64::from(self.state.phase) * HALF_EDGES * self.half_period())
    }

    fn next_frame(&self, from: u64) -> u64 {
        align(self.idle_at(), from, self.grid.serial_pair_period(false))
    }

    pub(super) fn serial_edge(&self, from: u64) -> u64 {
        let idle_at = self.idle_at();
        let idle_half = self.grid.external_half_period(false);
        if self.state.phase != 0 {
            let half = self.half_period();
            let at = align(self.state.serial_at, from, half);
            if at <= idle_at.saturating_add(half) {
                return at;
            }
            // The last real word owns the first bit time of the new frame.
            return align(
                idle_at,
                from.max(idle_at.saturating_add(2 * idle_half)),
                idle_half,
            );
        }
        align(idle_at, from, idle_half)
    }

    /// The CD's pin levels at an arbitrary clock, including between its edges.
    pub fn serial_pins(&self, at: u64) -> SerialInput {
        let idle_at = self.idle_at();
        let idle_half = self.grid.external_half_period(false);
        let (phase, data) = if self.state.phase != 0 && at < idle_at.saturating_add(2 * idle_half) {
            let edge =
                (at.saturating_sub(self.state.serial_at) / self.half_period()).min(HALF_EDGES + 1);
            let phase = edge % HALF_EDGES;
            let data = match phase / 2 {
                0 if edge >= HALF_EDGES => self.state.words[1] & 1 != 0,
                0 => self.state.tail,
                bit @ 1..=16 => self.state.words[0] & (1 << (16 - bit)) != 0,
                bit => self.state.words[1] & (1 << (32 - bit)) != 0,
            };
            (phase, data)
        } else {
            ((at.saturating_sub(idle_at) / idle_half) % HALF_EDGES, false)
        };
        SerialInput {
            clock: phase & 1 != 0,
            word_select: phase < 32,
            data,
        }
    }

    fn advance_pair(&mut self, at: u64, chip: &mut Butch, debug: &mut impl Capture) {
        if self.state.pair == PAIRS {
            self.state.frame += 1;
            self.state.pair = 0;
        }
        if self.state.frame == self.state.end {
            self.stop();
            return;
        }
        let tail = self.state.phase != 0 && at == self.idle_at() && self.state.words[1] & 1 != 0;
        if self.state.pair == 0 {
            let readable = self.stage(chip);
            if debug.cd_enabled() {
                debug.push(DebugEvent::CdSector {
                    disc: self.state.disc,
                    frame: self.state.frame,
                    readable,
                });
            }
            if !readable {
                chip.media_error();
                self.stop();
                return;
            }
            self.state.sector_mode = self.state.mode;
        }
        self.publish_pair(chip);
        if debug.audio_enabled() && chip.route_serial() && self.state.sector_mode & 8 == 0 {
            debug.push(DebugEvent::CdAudio(
                self.state
                    .words
                    .map(|word| i16::from_be_bytes(word.to_be_bytes())),
            ));
        }
        self.state.serial_at = at;
        self.state.phase = 1;
        self.state.tail = tail;
        self.state.pair += 1;
        self.state.next = Some(self.idle_at());
    }

    fn publish_pair(&mut self, chip: &mut Butch) {
        let offset = usize::from(self.state.pair) * 4;
        let [a, b, c, d] = self.sector.bytes()[offset..offset + 4] else {
            return;
        };
        let words = [u16::from_le_bytes([a, b]), u16::from_le_bytes([c, d])];
        // Butch note 7: a FIFO entry is a right word and the next left word.
        if self.state.pair != 0 || self.state.frame != self.state.seek_frame {
            chip.publish_pair([self.state.words[1], words[0]]);
        }
        self.state.words = if self.state.sector_mode & 8 == 0 && self.state.volume != 255 {
            words.map(|word| {
                let sample = i32::from(i16::from_ne_bytes(word.to_ne_bytes()));
                let scaled = sample * i32::from(self.state.volume) / 255;
                u16::from_ne_bytes(i16::try_from(scaled).unwrap_or_default().to_ne_bytes())
            })
        } else {
            words
        };
        let index = u8::try_from(self.state.pair / 49).unwrap_or_default();
        chip.publish_q(
            self.state.q[usize::from(index)],
            index,
            self.state.q.iter().any(|&byte| byte != 0),
        );
    }

    fn stage(&mut self, chip: &mut Butch) -> bool {
        let Some(media) = self.media() else {
            return false;
        };
        let mut frame = Frame::default();
        if media
            .layout()
            .is_some_and(|layout| undumped_pause(layout, self.state.frame).is_some())
        {
            // `frame` already holds silence without a Q channel.
        } else if self.state.mode & 8 != 0 {
            if !matches!(
                media.read_raw(self.state.frame, &mut frame),
                Ok(CdRawStatus::Stored | CdRawStatus::Synthesized)
            ) {
                return false;
            }
        } else {
            let at = self.state.frame;
            let missing_pregap = media
                .layout()
                .and_then(|layout| layout.track_at(at))
                .is_some_and(|(_, track)| {
                    // A missing physical pregap is represented by virtual
                    // time. Stored PCM can play even without exact BIN bytes.
                    at < track.stored_start && track.virtual_pregap == CdRawStatus::Unavailable
                });
            if missing_pregap
                || media.read_normalized(at, &mut frame).is_err()
                || frame.kind != SectorKind::Audio
            {
                return false;
            }
        }

        let written = self.sector.write(0, &frame.raw);
        debug_assert!(written);
        for (byte, symbols) in self.state.q.iter_mut().zip(frame.subcode.chunks_exact(8)) {
            *byte = symbols
                .iter()
                .fold(0, |byte, symbol| (byte << 1) | ((symbol >> 6) & 1));
        }
        let [m, s, f] = msf(self.state.frame).map(bcd);
        chip.frame(u32::from_be_bytes([0, m, s, f]));
        true
    }
}

fn align(origin: u64, from: u64, period: u64) -> u64 {
    let edges = from.saturating_sub(origin).div_ceil(period);
    origin.saturating_add(edges.saturating_mul(period))
}

/// The session whose undumped pause contains `absolute`.
fn undumped_pause(layout: &CdLayout, absolute: u32) -> Option<&CdSession> {
    if layout.track_at(absolute).is_some() {
        return None;
    }
    layout.sessions().iter().find(|session| {
        layout
            .tracks()
            .get(usize::from(session.first_track).saturating_sub(1))
            .is_some_and(|track| {
                (track.index_one.saturating_sub(SESSION_PAUSE)..session.start).contains(&absolute)
            })
    })
}

const fn tag(op: u8, payload: u8) -> u16 {
    u16::from_be_bytes([op, payload])
}

fn msf(absolute: u32) -> [u8; 3] {
    [absolute / 4500, absolute / 75 % 60, absolute % 75]
        .map(|part| u8::try_from(part).unwrap_or_default())
}

const fn bcd(byte: u8) -> u8 {
    ((byte / 10) << 4) | (byte % 10)
}
