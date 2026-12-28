// SPDX-License-Identifier: MPL-2.0
//! Mega Drive YM2612 and Sega VDP PSG feed to the canonical audio grid.
//!
//! The caller advances to each port strobe's MD reference tick before issuing
//! the write. Chip clocks consume ticks up to that edge and the feed emits
//! grid points strictly before it. At a grid tie, pending chip clocks have
//! run when the strobe is issued, and the frame is projected on the next
//! advance past the edge. A strobe only changes the chip input at that edge.
//!
//! See `top-opn2`, `top-psg` and ADR-0005 §4 for register, timing and
//! projection details. The default profile uses the VA3 gains documented in
//! [`MdAudioMix::VA3`].
//!
//! # Board output and compatibility
//!
//! Sessions select the matching [board low-pass](filter) by default
//! (Model 1 VA3 at 3240 Hz). The board switch selects either the measured
//! response and its compensated PSG gain or bypass and the original gain.
//! Custom copies the selected board and current gains. Changing its filter
//! leaves those gains alone. Expansion inputs join after this stage.
//!
//! The bare machine starts in bypass. Field 16 of the Mega Drive clock
//! block (`MACH` 8, native 9) stores the board, seed flag and 13 history
//! values. Versions 1–7 migrate to unseeded bypass with their original
//! projection. A session reapplies its preference after restoring a cut.
//! Selecting the same board preserves its history. Under ADR-0005 §4
//! the board and history affect PCM and saved bytes only. State hashes,
//! movie headers and netplay handshakes exclude them.

pub mod filter;

use top_opn2::Opn2;
use top_psg::Psg;

use crate::{
    FmReconstruction, MdAudioMix, MdMixer, MdOutputFilter, MdProjection, PsgFilter, StemHistory,
};

pub const FM_CONFIG: top_opn2::Config = top_opn2::Config::YM2612;
pub const PSG_CONFIG: top_psg::PsgConfig = top_psg::PsgConfig {
    variant: top_psg::Variant::SegaVdp,
};
pub const POWER_ON_PROJECTION: MdProjection = MdProjection::Reference;

/// One reference tick is a third of an MCLK period (ADR-0002 §2).
#[must_use]
pub const fn ticks_per_second(pal: bool) -> u64 {
    top_time::md_ticks_per_second(pal)
}

/// Optional profiling boundaries for a host driving the feed.
#[derive(Clone, Copy)]
pub enum MdAudioStage {
    Mix,
    Fm,
    Psg,
}

pub trait MdAudioHooks: Copy {
    type Guard;

    fn scope(self, stage: MdAudioStage) -> Self::Guard;
    fn work(self, stage: MdAudioStage, count: u64);
}

impl MdAudioHooks for () {
    type Guard = ();

    fn scope(self, _: MdAudioStage) {}
    fn work(self, _: MdAudioStage, _: u64) {}
}

/// Borrows the chip and projection histories from a host. Each host can keep
/// its own storage and codec for those histories.
pub struct MdAudioFrontEnd<'a> {
    pub fm: &'a mut Opn2,
    pub psg: &'a mut Psg,
    pub mixer: &'a mut MdMixer,
    pub filter: &'a mut PsgFilter,
    pub stems: &'a mut StemHistory,
    pub reconstruction: &'a mut FmReconstruction,
    pub projection: MdProjection,
    /// The board output filter and its saved history ([`filter`]).
    pub board_filter: &'a mut MdOutputFilter,
    /// History for the audible sum while a channel mute is active. It is
    /// host presentation: keep it outside the saved state and unseed it
    /// after a load.
    pub audible_filter: &'a mut MdOutputFilter,
    /// The Power Base Converter disconnects FM. Its full PSG signal is
    /// still a complete source for the saved filter history.
    pub fm_connected: bool,
    pub mix: MdAudioMix,
    /// Cache of `mixer.next_tick(hz)`. Refresh it if the mixer is restored.
    pub next_tick: &'a mut u64,
    pub hz: u64,
}

impl MdAudioFrontEnd<'_> {
    /// Emit pre-expansion frames at grid points strictly before `at` and
    /// finish clocking both chips to `at`. The sink receives the grid tick,
    /// frame index and stereo base in PCM units before the final clamp.
    /// A host discarding PCM may skip PSG projection while keeping its history.
    ///
    /// The board output filter runs only on samples whose PCM is kept
    /// (`project_psg`). Its saved history follows the complete sources: it
    /// advances while no channel is muted and is dropped otherwise, when a
    /// second, unsaved history filters the audible sum. A discarded sample
    /// drops both, so it costs no filter work and no PSG projection.
    pub fn advance_before(
        &mut self,
        at: u64,
        project_psg: bool,
        hooks: impl MdAudioHooks,
        mut emit: impl FnMut(u64, u64, [i64; 2]),
    ) {
        let _mix = hooks.scope(MdAudioStage::Mix);
        let mut next = *self.next_tick;
        debug_assert_eq!(next, self.mixer.next_tick(self.hz));
        while next < at {
            hooks.work(MdAudioStage::Mix, 1);
            self.advance_sound(hooks, next);
            let frame_sum = self.reconstruction.finish(self.mix.fm_enabled);
            let fm_sum = if self.projection == MdProjection::RawSlots {
                self.stems
                    .finish_fm(self.mix.fm_enabled, self.mixer.fm_sum())
            } else {
                frame_sum
            };
            let psg_level = if project_psg {
                self.stems
                    .psg_level(next, self.mix.psg_enabled, self.filter)
            } else {
                0
            };
            let (index, base) = if project_psg && self.board_filter.active() {
                let complete = (!self.fm_connected
                    || self.mix.fm_enabled & MdAudioMix::VA3.fm_enabled
                        == MdAudioMix::VA3.fm_enabled)
                    && self.mix.psg_enabled & MdAudioMix::VA3.psg_enabled
                        == MdAudioMix::VA3.psg_enabled;
                let history = if complete {
                    self.audible_filter.unseed();
                    &mut *self.board_filter
                } else {
                    self.board_filter.unseed();
                    self.audible_filter.select(self.board_filter.board());
                    &mut *self.audible_filter
                };
                self.mixer.sample_filtered_base(
                    psg_level,
                    self.mix,
                    fm_sum,
                    self.projection,
                    history,
                )
            } else {
                self.board_filter.unseed();
                self.audible_filter.unseed();
                self.mixer
                    .sample_projected_base(psg_level, self.mix, fm_sum, self.projection)
            };
            emit(next, index, base);
            next = self.mixer.next_tick(self.hz);
        }
        *self.next_tick = next;
        self.advance_sound(hooks, at);
    }

    fn advance_sound(&mut self, hooks: impl MdAudioHooks, to: u64) {
        self.mixer.advance_to(to, |ticks, mixer| {
            let fm_scope = hooks.scope(MdAudioStage::Fm);
            self.fm.advance_channels(ticks, |source, pins| {
                hooks.work(MdAudioStage::Fm, 1);
                self.reconstruction.slot(source, pins);
                if self.projection == MdProjection::RawSlots {
                    self.stems.fm_slot(source, pins);
                    mixer.fm_slot(pins);
                } else {
                    mixer.fm_slot([0; 2]);
                }
            });
            drop(fm_scope);
            let mut sample_tick = mixer.at();
            let tail = self.filter.advance(mixer.at(), to, |step| {
                let _psg = hooks.scope(MdAudioStage::Psg);
                hooks.work(MdAudioStage::Psg, step);
                self.psg.advance_master_ticks(step);
                let levels = self.psg.channel_levels_milli();
                sample_tick += step;
                self.stems.psg_sample(sample_tick, levels);
                levels.into_iter().sum()
            });
            let _psg = hooks.scope(MdAudioStage::Psg);
            hooks.work(MdAudioStage::Psg, tail);
            self.psg.advance_master_ticks(tail);
        });
    }
}

#[cfg(test)]
mod board_filter_tests {
    extern crate std;
    use super::*;
    use crate::MdBoardFilter;
    use std::vec::Vec;

    /// The histories a host keeps for one front end.
    struct Bench {
        fm: Opn2,
        psg: Psg,
        mixer: MdMixer,
        filter: PsgFilter,
        stems: StemHistory,
        reconstruction: FmReconstruction,
        board: MdOutputFilter,
        audible: MdOutputFilter,
        mix: MdAudioMix,
        next_tick: u64,
    }

    /// About 1 ms: 48 grid samples.
    const MILLISECOND: u64 = ticks_per_second(false) / 1000;

    impl Bench {
        fn new(board: MdBoardFilter) -> Self {
            let mut psg = Psg::power_on(PSG_CONFIG);
            // Tone 0 at full level with a period long enough to pass the
            // PSG low-pass, so the PSG stem moves between samples.
            for byte in [0x90, 0x80, 0x10] {
                psg.write(byte);
            }
            Self {
                fm: Opn2::new(FM_CONFIG),
                psg,
                mixer: MdMixer::power_on(),
                filter: PsgFilter::SILENT,
                stems: StemHistory::EMPTY,
                reconstruction: FmReconstruction::POWER,
                board: MdOutputFilter::new(board),
                audible: MdOutputFilter::BYPASS,
                mix: MdAudioMix::VA3,
                next_tick: 0,
            }
        }

        /// Advance to `at` and return the frames of the grid points before it.
        fn run(&mut self, at: u64, keep: bool) -> Vec<[i64; 2]> {
            let mut frames = Vec::new();
            let mut audio = MdAudioFrontEnd {
                fm: &mut self.fm,
                psg: &mut self.psg,
                mixer: &mut self.mixer,
                filter: &mut self.filter,
                stems: &mut self.stems,
                reconstruction: &mut self.reconstruction,
                projection: POWER_ON_PROJECTION,
                board_filter: &mut self.board,
                audible_filter: &mut self.audible,
                fm_connected: true,
                mix: self.mix,
                next_tick: &mut self.next_tick,
                hz: ticks_per_second(false),
            };
            audio.advance_before(at, keep, (), |_, _, base| frames.push(base));
            frames
        }
    }

    #[test]
    fn the_bypass_keeps_both_histories_empty() {
        let mut bench = Bench::new(MdBoardFilter::Bypass);
        assert!(!bench.run(20 * MILLISECOND, true).is_empty());
        bench.run(40 * MILLISECOND, false);
        assert_eq!(bench.board, MdOutputFilter::BYPASS);
        assert_eq!(bench.audible, MdOutputFilter::BYPASS);
    }

    #[test]
    fn a_selected_board_changes_kept_samples_only_through_the_filter() {
        let mut plain = Bench::new(MdBoardFilter::Bypass);
        let mut filtered = Bench::new(MdBoardFilter::COMMON);
        let plain = plain.run(20 * MILLISECOND, true);
        let frames = filtered.run(20 * MILLISECOND, true);
        assert_eq!(plain.len(), frames.len());
        // The first kept sample seeds the history from its own input.
        assert_eq!(plain[0], frames[0]);
        assert_ne!(plain, frames);
        assert!(filtered.board.seeded() && filtered.board.valid());
        assert_eq!(filtered.audible, MdOutputFilter::BYPASS);
    }

    #[test]
    fn a_discarded_sample_drops_the_saved_history() {
        let mut bench = Bench::new(MdBoardFilter::COMMON);
        bench.run(20 * MILLISECOND, true);
        assert!(bench.board.seeded());
        bench.run(21 * MILLISECOND, false);
        assert_eq!(bench.board, MdOutputFilter::new(MdBoardFilter::COMMON));
        assert_eq!(bench.audible, MdOutputFilter::BYPASS);
        bench.run(40 * MILLISECOND, true);
        assert!(bench.board.seeded());
    }

    #[test]
    fn a_channel_mute_filters_with_the_unsaved_history() {
        let mut bench = Bench::new(MdBoardFilter::Model2Va3);
        bench.run(20 * MILLISECOND, true);
        assert!(bench.board.seeded());
        // Mute the PSG noise channel: the saved history must not follow
        // the muted sum.
        bench.mix.psg_enabled = 0b0111;
        bench.run(40 * MILLISECOND, true);
        assert_eq!(bench.board, MdOutputFilter::new(MdBoardFilter::Model2Va3));
        assert!(bench.audible.seeded());
        assert_eq!(bench.audible.board(), MdBoardFilter::Model2Va3);
        bench.mix.psg_enabled = MdAudioMix::VA3.psg_enabled;
        bench.run(60 * MILLISECOND, true);
        assert!(bench.board.seeded());
        assert_eq!(bench.audible, MdOutputFilter::new(MdBoardFilter::Model2Va3));
    }

    #[test]
    fn kept_runs_split_anywhere_give_the_same_frames_and_history() {
        for board in [MdBoardFilter::COMMON, MdBoardFilter::Model2Va1] {
            let mut whole = Bench::new(board);
            let expected = whole.run(40 * MILLISECOND, true);
            for cut in [1, MILLISECOND + 7, 13 * MILLISECOND, 40 * MILLISECOND - 1] {
                let mut split = Bench::new(board);
                let mut frames = split.run(cut, true);
                frames.extend(split.run(40 * MILLISECOND, true));
                assert_eq!(frames, expected, "{board:?} cut at {cut}");
                assert_eq!(split.board, whole.board, "{board:?} cut at {cut}");
            }
        }
    }
}
