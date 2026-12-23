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
                let complete = self.mix.fm_enabled & MdAudioMix::VA3.fm_enabled
                    == MdAudioMix::VA3.fm_enabled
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
