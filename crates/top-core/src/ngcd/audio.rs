// SPDX-License-Identifier: MPL-2.0
//! Timed connection between the OPNB, PCM RAM, CD-DA and canonical mix.
use crate::profile::{Hooks, Stage};
use alloc::vec::Vec;
use top_audio::NgcdMixer;
use top_opnb::{Opnb, PcmBus, StemMask, YmClock};
#[cfg(test)]
use top_time::NgcdTimebase as Grid;

pub(super) struct Audio {
    pub chip: Opnb,
    pub mixer: NgcdMixer,
    pub output: Option<Capture>,
    pub preview: Option<AudioPreview>,
    /// Decoder-directed Play on audio media (the NGCD drive spec (`crates/top-core/src/ngcd/drive.rs`) §1.4).
    pub muted_read: bool,
    #[cfg(test)]
    pub pairs: &'static [[i16; 2]],
}

pub(super) struct Capture {
    pub first: u64,
    pub frames: Vec<[i16; 2]>,
}

/// Host-only parallel presentation mixer for YM2610 mute/solo (T-NEO-DBG5).
/// Never serialized and never alters canonical chip state, mixer state or PCM.
pub(super) struct AudioPreview {
    pub mask: StemMask,
    pub solo_active: bool,
    pub mixer: NgcdMixer,
    pub anchor: Option<NgcdMixer>,
    pub first: u64,
    pub frames: Vec<[i16; 2]>,
}

impl Audio {
    pub(super) const fn new() -> Self {
        Self {
            chip: Opnb::power_on(0),
            mixer: NgcdMixer::power_on(),
            output: None,
            preview: None,
            muted_read: false,
            #[cfg(test)]
            pairs: &[],
        }
    }

    pub(super) fn next(&self) -> u64 {
        self.chip.next().min(self.mixer.next())
    }

    pub(super) fn set_preview_mix(&mut self, mask: StemMask, solo_active: bool) {
        if mask.is_all() && !solo_active {
            self.preview = None;
            return;
        }
        let cdda = if solo_active {
            [0; 2]
        } else {
            self.mixer.cdda()
        };
        if let Some(preview) = &mut self.preview {
            preview.mask = mask;
            preview.solo_active = solo_active;
            preview.mixer.set_dac([0; 2]);
            preview.mixer.set_ssg([0; 3]);
            preview.mixer.set_cdda(cdda);
        } else {
            let mut mixer = NgcdMixer::silent_at(self.mixer.at(), self.mixer.index());
            mixer.set_cdda(cdda);
            self.preview = Some(AudioPreview {
                mask,
                solo_active,
                mixer,
                anchor: None,
                first: 0,
                frames: Vec::new(),
            });
        }
    }

    pub(super) fn begin_capture(&mut self, first: u64) {
        self.output = Some(Capture {
            first,
            frames: Vec::new(),
        });
        if let Some(preview) = &mut self.preview {
            preview.first = first;
            preview.frames.clear();
            preview.anchor = Some(preview.mixer);
        }
    }

    pub(super) fn finish_capture(&mut self, retained: u64) -> Option<Capture> {
        let len = usize::try_from(retained).unwrap_or(usize::MAX);
        if let Some(preview) = &mut self.preview {
            preview.frames.truncate(len);
            preview.anchor = None;
        }
        let mut capture = self.output.take()?;
        capture.frames.truncate(len);
        Some(capture)
    }

    pub(super) fn advance_to(&mut self, cut: u64) {
        self.mixer.advance(cut);
        if let Some(preview) = &mut self.preview {
            preview.mixer.advance(cut);
        }
    }

    #[cfg(test)]
    pub(super) fn fixture_pair(&self, from: u64) -> u64 {
        if !self.pairs.is_empty() {
            let edge = from.div_ceil(Grid::CDDA_PAIR).max(1);
            if edge <= self.pairs.len() as u64 + 1 {
                return edge.saturating_mul(Grid::CDDA_PAIR);
            }
        }
        u64::MAX
    }

    pub(super) fn service<P: PcmBus + ?Sized>(&mut self, at: u64, pcm: &P, hooks: impl Hooks) {
        if at != self.next() {
            return;
        }
        let _mix = hooks.scope(Stage::NgcdMix);
        self.mixer.advance(at);
        if let Some(preview) = &mut self.preview {
            preview.mixer.advance(at);
            let (stems, preview_stems) = {
                let _scope = (at == self.chip.next()).then(|| hooks.scope(Stage::Ym2610));
                self.chip
                    .service_with_preview(YmClock::NGCD, at, pcm, preview.mask)
            };
            if let Some(frame) = stems.dac {
                self.mixer.set_dac(frame);
            }
            if let Some(levels) = stems.ssg {
                self.mixer.set_ssg(levels);
            }
            if let Some(frame) = preview_stems.dac {
                preview.mixer.set_dac(frame);
            }
            if let Some(levels) = preview_stems.ssg {
                preview.mixer.set_ssg(levels);
            }
            if at == self.mixer.next() {
                hooks.work(Stage::NgcdMix, 1);
                let frame = self.mixer.sample();
                if let Some(capture) = &mut self.output {
                    capture.frames.push(frame);
                }
                let preview_frame = preview.mixer.sample();
                preview.frames.push(preview_frame);
            }
            return;
        }
        let stems = {
            let _scope = (at == self.chip.next()).then(|| hooks.scope(Stage::Ym2610));
            self.chip.service_with(YmClock::NGCD, at, pcm)
        };
        if let Some(frame) = stems.dac {
            self.mixer.set_dac(frame);
        }
        if let Some(levels) = stems.ssg {
            self.mixer.set_ssg(levels);
        }
        if at == self.mixer.next() {
            hooks.work(Stage::NgcdMix, 1);
            let frame = self.mixer.sample();
            if let Some(capture) = &mut self.output {
                capture.frames.push(frame);
            }
        }
    }

    #[cfg(test)]
    pub(super) fn deliver_fixture(&mut self, at: u64, open: bool) {
        if !open {
            let index = usize::try_from(at / Grid::CDDA_PAIR - 1).unwrap();
            self.set_cdda(at, self.pairs.get(index).copied().unwrap_or([0; 2]));
        }
    }

    pub(super) fn silence_chip(&mut self, at: u64) {
        self.mixer.advance(at);
        self.mixer.set_dac([0; 2]);
        self.mixer.set_ssg([0; 3]);
        if let Some(preview) = &mut self.preview {
            preview.mixer.advance(at);
            preview.mixer.set_dac([0; 2]);
            preview.mixer.set_ssg([0; 3]);
        }
    }

    pub(super) fn set_cdda(&mut self, at: u64, sample: [i16; 2]) {
        self.mixer.advance(at);
        self.mixer.set_cdda(sample);
        if let Some(preview) = &mut self.preview {
            preview.mixer.advance(at);
            if !preview.solo_active {
                preview.mixer.set_cdda(sample);
            }
        }
    }

    pub(super) fn restore(&mut self, chip: &Opnb, mixer: NgcdMixer) {
        self.chip = *chip;
        self.mixer = mixer;
        // An executor replay replaces the provisional PCM suffix.
        if let Some(capture) = &mut self.output {
            let retain = mixer.index().saturating_sub(capture.first);
            capture
                .frames
                .truncate(usize::try_from(retain).unwrap_or(usize::MAX));
        }
        if let Some(preview) = &mut self.preview {
            let retain = mixer.index().saturating_sub(preview.first);
            preview
                .frames
                .truncate(usize::try_from(retain).unwrap_or(usize::MAX));
            if let Some(anchor) = preview.anchor
                && anchor.at() == mixer.at()
                && anchor.index() == mixer.index()
            {
                preview.mixer = anchor;
            } else {
                let mut synced = NgcdMixer::silent_at(mixer.at(), mixer.index());
                if !preview.solo_active {
                    synced.set_cdda(mixer.cdda());
                }
                preview.mixer = synced;
            }
        }
    }
}
