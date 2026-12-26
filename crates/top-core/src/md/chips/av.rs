// SPDX-License-Identifier: MPL-2.0
//! Picture and sound on the way from the console to the last mixer: the
//! capture arena, the expansion stems and the frames that wait for a stem
//! which settles later. The A/V cable of the 32X is the far end of this path.
//!
//! The expansion filter travels with the console clock. The unit that
//! drives each stem saves its source history. A load clears staged frames.
use alloc::{boxed::Box, collections::VecDeque, vec::Vec};

use top_audio::PcmInput;
use top_bus::av::{PixelCode, Span};
use top_time::Epoch;

use crate::md::machine::VideoHackFirings;
use crate::x32::pwm::Integration;

#[derive(Default)]
#[allow(clippy::struct_excessive_bools)] // Independent capture options and observed effects.
/// Reusable capture staging, lent to the MD only while it runs.
pub struct MdOutput {
    pub(crate) palette: Option<Vec<PixelCode>>,
    pub(crate) ld: Option<Box<crate::mld::Tracks>>,
    pub(in crate::md) md_transparency: bool,
    pub(crate) spans: Vec<(Span, usize)>,
    pub(crate) codes: Vec<PixelCode>,
    pub(in crate::md) audio: Vec<[i16; 2]>,
    pub(in crate::md) first: u64,
    pub(in crate::md) compare_backdrop: bool,
    pub(in crate::md) non_backdrop: bool,
    pub(in crate::md) sram_written: bool,
    pub(in crate::md) video_hack_firings: VideoHackFirings,
    /// The 68000 read the 32X identification and no adapter answered.
    pub(in crate::md) x32_sought: bool,
}

// The existing expansion-source dispatch also owns MD+ audio. Silent/plain
// compositions take the CDDA arm without probing cartridge PCM state.
pub(in crate::md) enum Expansion {
    Cdda,
    Pwm(Integration),
    MegaSd(crate::CdToc),
}

/// CD-DA and MD+ are mutually exclusive. Both feed the same canonical FIR.
/// Keep source admission separate from cursor advancement and sink delivery.
#[derive(Clone, Copy)]
pub(in crate::md) struct ExpansionAudio {
    pub filter: top_audio::CdResampler,
    pub megasd_position: Option<u64>,
    cdda_pending: bool,
}
top_state::pod_struct!(ExpansionAudio {
    1 => filter: top_audio::CdResampler,
    2 => megasd_position: Option<u64>,
    3 => cdda_pending: bool,
});

impl ExpansionAudio {
    pub(in crate::md) const SILENT: Self = Self {
        filter: top_audio::CdResampler::SILENT,
        megasd_position: None,
        cdda_pending: false,
    };

    fn publish(&mut self, input: &mut PcmInput, edge: u64, epoch: Epoch, pair: [i16; 2]) {
        input.change(edge, epoch, pair);
        self.cdda_pending = true;
    }

    pub(super) fn cdda_sample(
        &mut self,
        input: &mut PcmInput,
        tick: u64,
        epoch: Epoch,
    ) -> [i32; 2] {
        // At most one 44.1 kHz pair fits between grid edges. A mute in the
        // same interval supersedes it. Keep the exact clock/hold for File
        // validation and for ordering a drive edge tied with the MD grid.
        if self.cdda_pending && input.published_before(tick) {
            self.filter.push(input.held());
            self.cdda_pending = false;
        }
        let _ = input.sample(tick, epoch);
        self.filter.pull()
    }
}

#[derive(Clone, Copy)]
pub(in crate::md) struct PendingCdAudio {
    pub(in crate::md) tick: u64,
    pub(in crate::md) index: u64,
    pub(in crate::md) base: [i64; 2],
    pub(in crate::md) pcm: Option<[i32; 2]>,
    pub(in crate::md) cdda: Option<[i32; 2]>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::md) enum CdMixMode {
    Immediate,
    Deferred,
    /// CD and 32X producers settle independently of the MD audio cursor.
    Combined,
}

pub(in crate::md) struct AvStage {
    pub output: Option<MdOutput>,
    pub(in crate::md) video_hack_firings: VideoHackFirings,
    /// [`MdOutput::x32_sought`] of the last run.
    pub(in crate::md) x32_sought: bool,
    /// The next tick of the host's sample grid.
    pub(super) pcm_next: u64,
    pub(in crate::md) pwm_events: VecDeque<Pulse>,
    pub cdda: Option<(PcmInput, Epoch)>,
    pub pcm: Option<(PcmInput, Epoch)>,
    pub expansion: Expansion,
    pub expansion_audio: ExpansionAudio,
    /// Expansion audio staging between settled cuts: never saved or hashed.
    pub(in crate::md) cd_mix_mode: CdMixMode,
    pub(in crate::md) pending_cd_audio: Vec<PendingCdAudio>,
    /// Staged by the PAC dot sink, consumed at the next joint cut.
    pub(in crate::md) ld_zero: Option<u64>,
    /// Board output filter history for the audible sum while a channel mute
    /// is active: host presentation, never saved or hashed.
    pub(in crate::md) audible_filter: top_audio::MdOutputFilter,
}

impl AvStage {
    pub(super) fn new() -> Self {
        Self {
            output: None,
            video_hack_firings: VideoHackFirings::default(),
            x32_sought: false,
            pcm_next: 0,
            pwm_events: VecDeque::new(),
            cdda: None,
            pcm: None,
            expansion: Expansion::Cdda,
            expansion_audio: ExpansionAudio::SILENT,
            cd_mix_mode: CdMixMode::Immediate,
            pending_cd_audio: Vec::new(),
            ld_zero: None,
            audible_filter: top_audio::MdOutputFilter::BYPASS,
        }
    }

    /// Drops what was staged before a load.
    pub(super) fn restored(&mut self) {
        self.pending_cd_audio.clear();
        self.ld_zero = None;
        self.audible_filter.unseed();
        if self.cd_mix_mode == CdMixMode::Combined {
            self.pwm_events.clear();
        } else {
            self.cd_mix_mode = CdMixMode::Immediate;
        }
    }

    pub(in crate::md) fn stage_pulse(&mut self, pulse: Pulse) {
        self.pwm_events.push_back(pulse);
    }

    /// The adapter's stem. `previous` is the grid tick it starts from.
    pub(in crate::md) fn pwm_channel(&mut self, previous: u64) -> &mut Integration {
        if !matches!(self.expansion, Expansion::Pwm(_)) {
            self.expansion = Expansion::Pwm(Integration::new(previous));
        }
        let Expansion::Pwm(pwm) = &mut self.expansion else {
            unreachable!()
        };
        pwm
    }

    /// Changes the PCM level, closing the staged frames before the change.
    pub(in crate::md) fn change_pcm(&mut self, edge: u64, epoch: Epoch, held: [i16; 2]) {
        let at = epoch.md_ceiling(edge);
        let (pcm, _) = self.pcm.get_or_insert((PcmInput::SILENT, epoch));
        for slot in &mut self.pending_cd_audio {
            if slot.tick < at && slot.pcm.is_none() {
                slot.pcm = Some(pcm.sample(slot.tick, epoch));
            }
        }
        pcm.change(edge, epoch, held);
    }

    pub(in crate::md) fn skip_silent_pcm(&mut self, edge: u64, epoch: Epoch) {
        let at = epoch.md_ceiling(edge);
        let (pcm, _) = self.pcm.as_mut().expect("CD PCM input");
        for slot in &mut self.pending_cd_audio {
            if slot.tick < at && slot.pcm.is_none() {
                slot.pcm = Some(pcm.sample(slot.tick, epoch));
            }
        }
        pcm.skip_silent(edge, epoch);
    }

    /// Changes the CD-DA level, closing the staged frames before the change.
    pub(in crate::md) fn change_cdda(&mut self, edge: u64, epoch: Epoch, held: [i16; 2]) {
        let at = epoch.md_ceiling(edge);
        let (cdda, _) = self.cdda.as_mut().expect("CD-DA input");
        for slot in &mut self.pending_cd_audio {
            if slot.tick < at && slot.cdda.is_none() {
                slot.cdda = Some(self.expansion_audio.cdda_sample(cdda, slot.tick, epoch));
            }
        }
        self.expansion_audio.publish(cdda, edge, epoch, held);
    }

    /// See `MdMachine::join_ld_audio`.
    pub(in crate::md) fn join_ld(
        &mut self,
        inputs: &mut [PcmInput; 2],
        drive: Epoch,
        changes: impl Iterator<Item = (u64, Epoch, crate::mld::Levels)>,
    ) {
        let mut slots = self.pending_cd_audio.iter_mut().peekable();
        let cdda = &mut self.cdda.as_mut().unwrap().0;
        let mut close = |slot: &mut PendingCdAudio, inputs: &mut [PcmInput; 2]| {
            let _ = cdda.sample(slot.tick, drive);
            let d = inputs[0].sample(slot.tick, drive);
            let a = inputs[1].sample(slot.tick, drive);
            slot.cdda = Some([d[0] + a[0], d[1] + a[1]]);
        };
        for (edge, epoch, levels) in changes {
            let at = epoch.md_ceiling(edge);
            while slots.peek().is_some_and(|s| s.tick < at) {
                close(slots.next().unwrap(), inputs);
            }
            for (input, level) in inputs.iter_mut().zip(levels) {
                input.change(edge, epoch, level);
            }
        }
        for slot in slots {
            close(slot, inputs);
        }
    }

    /// Mixes the staged frames, which all lie before `through`.
    pub(in crate::md) fn flush(&mut self, through: u64, pal: bool) {
        let combined = self.cd_mix_mode == CdMixMode::Combined;
        let Self {
            pcm,
            cdda,
            output,
            pending_cd_audio,
            pwm_events,
            expansion,
            expansion_audio,
            ..
        } = self;
        let mut pwm = if combined {
            let Expansion::Pwm(pwm) = expansion else {
                unreachable!("32X CD requires PWM reconstruction");
            };
            Some(pwm)
        } else {
            None
        };
        for slot in pending_cd_audio.drain(..) {
            let pcm_v = slot.pcm.unwrap_or_else(|| {
                pcm.as_mut()
                    .map_or([0; 2], |(input, epoch)| input.sample(slot.tick, *epoch))
            });
            let cdda_v = slot.cdda.unwrap_or_else(|| {
                cdda.as_mut().map_or([0; 2], |(input, epoch)| {
                    expansion_audio.cdda_sample(input, slot.tick, *epoch)
                })
            });
            let sample = if let Some(pwm) = pwm.as_deref_mut() {
                Pulse::apply_through(pwm_events, pwm, slot.tick, pal);
                top_audio::MdMixer::mix_cd_pwm(slot.base, pcm_v, cdda_v, pwm.sample(slot.tick, pal))
            } else {
                top_audio::MdMixer::mix_expansion(
                    slot.base,
                    [cdda_v[0] + pcm_v[0], cdda_v[1] + pcm_v[1]],
                )
            };
            if let Some(out) = output.as_mut() {
                if out.audio.is_empty() {
                    out.first = slot.index;
                }
                out.audio.push(sample);
            }
        }
        if let Some(pwm) = pwm {
            // Apply the tail even if there were no grid ticks in the slice.
            Pulse::apply_through(pwm_events, pwm, through, pal);
            debug_assert!(pwm_events.is_empty());
        }
    }
}

#[derive(Clone, Copy)]
enum PulseAction {
    Frame,
    Configure(Option<u64>),
}
#[derive(Clone, Copy)]
pub(in crate::md) struct Pulse {
    pub at: u64,
    period: u16,
    source: [i16; 2],
    action: PulseAction,
}
impl Pulse {
    pub(in crate::md) const fn frame(at: u64, period: u16, source: [i16; 2]) -> Self {
        Self {
            at,
            period,
            source,
            action: PulseAction::Frame,
        }
    }

    pub(in crate::md) const fn configure(
        at: u64,
        period: u16,
        source: [i16; 2],
        next: Option<u64>,
    ) -> Self {
        Self {
            at,
            period,
            source,
            action: PulseAction::Configure(next),
        }
    }

    pub(super) fn apply(self, channel: &mut Integration, at: u64, pal: bool) {
        if let PulseAction::Configure(next) = self.action {
            channel.configure(at, self.period, self.source, next.filter(|t| *t >= at), pal);
        } else {
            channel.frame(at, self.period, self.source, pal);
        }
    }

    fn apply_through(
        events: &mut VecDeque<Self>,
        channel: &mut Integration,
        through: u64,
        pal: bool,
    ) {
        while events.front().is_some_and(|e| e.at <= through) {
            let e = events.pop_front().unwrap();
            debug_assert!(e.at >= channel.grid());
            e.apply(channel, e.at, pal);
        }
    }
}
