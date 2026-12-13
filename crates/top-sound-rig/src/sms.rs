// SPDX-License-Identifier: MPL-2.0
//! Effect-time audio playback for the Master System, Game Gear and SG/SC.
use core::{borrow::Borrow, ops::Range};

use top_audio::{
    PsgMixer,
    sms::{Fm, SmsAudioFrontEnd, fm_enabled},
};
use top_psg::Psg;

use crate::EventLog;
pub use top_audio::sms::Board;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SmsWrite {
    PsgWrite { value: u8 },
    GgStereo { value: u8 },
    Ym2413Address { reg: u8 },
    Ym2413Data { value: u8 },
    FmControl { value: u8 },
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
}

impl<L: Borrow<EventLog<SmsWrite>>> SmsRig<L> {
    #[must_use]
    pub fn new(log: L, board: Board) -> Self {
        Self {
            log,
            board,
            psg: board.boot_psg(),
            fm: board.has_fm().then(Fm::default),
            mixer: PsgMixer::SILENT,
            gg_stereo: 0xff,
            fm_control: 0,
            cut: 0,
        }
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
    pub fn replay_window(&mut self, source: Range<u64>, mut emit: impl FnMut(u64, [i16; 2])) {
        let start = self.cut;
        let events = self.log.borrow().window(source.clone());
        let end = start
            .checked_add(source.end - source.start)
            .expect("rig tick overflow");
        if start == end {
            return;
        }
        let mut feed: SmsAudioFrontEnd<'_, ()> = SmsAudioFrontEnd {
            psg: &mut self.psg,
            fm: self.fm.as_mut(),
            mixer: &mut self.mixer,
            effects: None,
            hz: self.board.ticks_per_second(),
        };
        let board = self.board;
        let mut advance = |feed: &mut SmsAudioFrontEnd<'_, ()>, at, stereo, control| {
            feed.advance_through(
                at,
                board.psg_routes(stereo, control),
                fm_enabled(control),
                0,
                &mut emit,
            );
        };
        for event in events {
            advance(
                &mut feed,
                start + (event.tick - source.start),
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
