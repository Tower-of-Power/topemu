// SPDX-License-Identifier: MPL-2.0
//! Effect-time audio playback for the Master System, Game Gear and SG/SC.
use core::{borrow::Borrow, ops::Range};

use top_audio::{
    PsgMixer,
    sms::{Fm, SmsAudioFrontEnd, fm_enabled},
};
use top_psg::Psg;

use crate::EventLog;
pub use top_audio::sms::{Board, OutputSource};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SmsWrite {
    PsgWrite { value: u8 },
    GgStereo { value: u8 },
    Ym2413Address { reg: u8 },
    Ym2413Data { value: u8 },
    FmControl { value: u8 },
}

/// Source tapped before the board mixer. Numbers are zero based.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SmsChannel {
    Psg(u8),
    Fm(OutputSource),
}

/// Power-on PSG and optional YM2413 with the selected board's routing.
pub struct SmsRig<L> {
    log: L,
    board: Board,
    psg: Psg,
    fm: Option<Fm>,
    mixer: PsgMixer,
    gg_stereo: u8,
    fm_control: u8,
    cut: u64,
    reset_at: u64,
    solo: Option<SmsChannel>,
}

impl<L: Borrow<EventLog<SmsWrite>>> SmsRig<L> {
    #[must_use]
    pub fn new(log: L, board: Board) -> Self {
        Self::with_reset_origin(log, board, 0)
    }

    /// Build a rig whose board's clock phase is anchored at the trace's boot tick.
    #[must_use]
    pub fn with_reset_origin(log: L, board: Board, reset_at: u64) -> Self {
        Self {
            log,
            board,
            psg: board.boot_psg(),
            fm: board.has_fm().then(Fm::default),
            mixer: PsgMixer::SILENT,
            gg_stereo: 0xff,
            fm_control: 0,
            cut: 0,
            reset_at,
            solo: None,
        }
    }

    /// Select a stem from power-on, retaining the board routing for that voice.
    pub fn solo(&mut self, source: Option<SmsChannel>) {
        self.solo = source;
    }

    /// Render to the exclusive board-local cut.
    ///
    /// # Panics
    /// Panics if the cut runs backwards.
    pub fn render_until(&mut self, end: u64, emit: impl FnMut(u64, [i16; 2])) {
        self.replay_window(self.cut..end, emit);
    }

    /// Replay a half-open source interval, retaining chip and grid phases.
    ///
    /// # Panics
    /// Panics for a backwards window or a destination tick overflow.
    pub fn replay_window(&mut self, source: Range<u64>, emit: impl FnMut(u64, [i16; 2])) {
        assert!(source.start <= source.end);
        self.advance(source.end - source.start, Some(source.start), emit);
    }

    /// Advance without reading more writes from the log.
    ///
    /// # Panics
    /// Panics on destination tick overflow.
    pub fn render_tail(&mut self, ticks: u64, emit: impl FnMut(u64, [i16; 2])) {
        self.advance(ticks, None, emit);
    }

    fn advance(&mut self, duration: u64, source: Option<u64>, mut emit: impl FnMut(u64, [i16; 2])) {
        let start = self.cut;
        let source_start = source.unwrap_or(0);
        let events = source.map_or(&[][..], |at| self.log.borrow().window(at..at + duration));
        let end = start.checked_add(duration).expect("rig tick overflow");
        if start == end {
            return;
        }
        let mut feed: SmsAudioFrontEnd<'_, ()> = SmsAudioFrontEnd {
            psg: &mut self.psg,
            fm: self.fm.as_mut(),
            fm_solo: match self.solo {
                Some(SmsChannel::Fm(source)) => Some(source),
                _ => None,
            },
            mixer: &mut self.mixer,
            effects: None,
            hz: self.board.ticks_per_second(),
        };
        let board = self.board;
        let (psg_mask, fm_audible) = match self.solo {
            Some(SmsChannel::Psg(channel)) => {
                (1u8.checked_shl(u32::from(channel)).unwrap_or(0), false)
            }
            Some(SmsChannel::Fm(_)) => (0, true),
            None => (0xf, true),
        };
        let mut advance = |feed: &mut SmsAudioFrontEnd<'_, ()>, at, stereo, control| {
            feed.advance_through(
                at,
                board
                    .psg_routes(stereo, control)
                    .map(|mask| mask & psg_mask),
                fm_audible && fm_enabled(control),
                self.reset_at,
                &mut emit,
            );
        };
        for event in events {
            advance(
                &mut feed,
                start + (event.tick - source_start),
                self.gg_stereo,
                self.fm_control,
            );
            match event.write {
                SmsWrite::PsgWrite { value } => feed.psg.write(value),
                SmsWrite::GgStereo { value } => self.gg_stereo = value,
                SmsWrite::FmControl { value } => self.fm_control = value & 3,
                SmsWrite::Ym2413Address { reg } => {
                    if let Some(fm) = &mut feed.fm {
                        fm.write(0, reg);
                    }
                }
                SmsWrite::Ym2413Data { value } => {
                    if let Some(fm) = &mut feed.fm {
                        fm.write(1, value);
                    }
                }
            }
        }
        advance(&mut feed, end - 1, self.gg_stereo, self.fm_control);
        self.cut = end;
    }
}
