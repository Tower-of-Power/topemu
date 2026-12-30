// SPDX-License-Identifier: MPL-2.0
//! Timed connection between the OPNB, the cartridge sample buses and the canonical mix.

use super::Board;
use crate::profile::{Hooks, Stage};
use alloc::vec::Vec;
use top_audio::NeoGeoMixer;
use top_opnb::{CartOpnb, PcmFetch, StemMask, YmClock};

pub(super) struct Audio {
    pub chip: CartOpnb,
    pub mixer: NeoGeoMixer,
    pub output: Option<Capture>,
    pub preview: Option<AudioPreview>,
}

pub(super) struct Capture {
    pub first: u64,
    pub frames: Vec<[i16; 2]>,
}

/// Host-only parallel presentation mixer for YM2610 mute/solo (T-NEO-DBG5).
/// Never serialized and never alters canonical chip state, mixer state or PCM.
pub(super) struct AudioPreview {
    pub mask: StemMask,
    pub mixer: NeoGeoMixer,
    pub anchor: Option<NeoGeoMixer>,
    pub first: u64,
    pub frames: Vec<[i16; 2]>,
}

impl Audio {
    pub(super) const fn new(board: Board) -> Self {
        Self {
            chip: CartOpnb::power_on_with(board.ym_clock(), 0),
            mixer: NeoGeoMixer::power_on(board.grid().output_pair()),
            output: None,
            preview: None,
        }
    }

    pub(super) fn next(&self) -> u64 {
        self.chip.next().min(self.mixer.next())
    }

    pub(super) fn set_preview_mix(&mut self, mask: StemMask) {
        if mask.is_all() {
            self.preview = None;
            return;
        }
        if let Some(preview) = &mut self.preview {
            preview.mask = mask;
            preview.mixer.set_dac([0; 2]);
            preview.mixer.set_ssg([0; 3]);
        } else {
            self.preview = Some(AudioPreview {
                mask,
                mixer: NeoGeoMixer::silent_at(
                    self.mixer.period(),
                    self.mixer.at(),
                    self.mixer.index(),
                ),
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

    pub(super) fn service(
        &mut self,
        at: u64,
        clock: YmClock,
        pcm: impl PcmFetch,
        hooks: impl Hooks,
    ) {
        if at != self.next() {
            return;
        }
        let _mix = hooks.scope(Stage::NgcdMix);
        self.mixer.advance(at);
        if let Some(preview) = &mut self.preview {
            preview.mixer.advance(at);
            let (stems, preview_stems) = {
                let _scope = (at == self.chip.next()).then(|| hooks.scope(Stage::Ym2610));
                self.chip.service_with_preview(clock, at, pcm, preview.mask)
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
            self.chip.service_with(clock, at, pcm)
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

    pub(super) fn restore(&mut self, chip: &CartOpnb, mixer: NeoGeoMixer) {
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
                preview.mixer = NeoGeoMixer::silent_at(mixer.period(), mixer.at(), mixer.index());
            }
        }
    }
}
