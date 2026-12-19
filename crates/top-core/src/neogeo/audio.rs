// SPDX-License-Identifier: MPL-2.0
//! Timed connection between the OPNB, the cartridge sample buses and the canonical mix.

use super::Board;
use crate::profile::{Hooks, Stage};
use alloc::vec::Vec;
use top_audio::NeoGeoMixer;
use top_opnb::{CartOpnb, PcmBus, YmClock};

pub(super) struct Audio {
    pub chip: CartOpnb,
    pub mixer: NeoGeoMixer,
    pub output: Option<Capture>,
}

pub(super) struct Capture {
    pub first: u64,
    pub frames: Vec<[i16; 2]>,
}

impl Audio {
    pub(super) const fn new(board: Board) -> Self {
        Self {
            chip: CartOpnb::power_on_with(board.ym_clock(), 0),
            mixer: NeoGeoMixer::power_on(board.grid().output_pair()),
            output: None,
        }
    }

    pub(super) fn next(&self) -> u64 {
        self.chip.next().min(self.mixer.next())
    }

    pub(super) fn service(
        &mut self,
        at: u64,
        clock: YmClock,
        pcm: &impl PcmBus,
        hooks: impl Hooks,
    ) {
        if at != self.next() {
            return;
        }
        let _mix = hooks.scope(Stage::NgcdMix);
        self.mixer.advance(at);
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
    }
}
