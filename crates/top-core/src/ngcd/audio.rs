// SPDX-License-Identifier: MPL-2.0
//! Timed connection between the OPNB, PCM RAM, CD-DA and canonical mix.
use crate::profile::{Hooks, Stage};
use alloc::vec::Vec;
use top_audio::NgcdMixer;
use top_opnb::Opnb;
#[cfg(test)]
use top_time::NgcdTimebase as Grid;

pub(super) struct Audio {
    pub chip: Opnb,
    pub mixer: NgcdMixer,
    pub output: Option<Capture>,
    /// Decoder-directed Play on audio media (the NGCD drive spec (`crates/top-core/src/ngcd/drive.rs`) §1.4).
    pub muted_read: bool,
    #[cfg(test)]
    pub pairs: &'static [[i16; 2]],
}

pub(super) struct Capture {
    pub first: u64,
    pub frames: Vec<[i16; 2]>,
}

impl Audio {
    pub(super) const fn new() -> Self {
        Self {
            chip: Opnb::power_on(0),
            mixer: NgcdMixer::power_on(),
            output: None,
            muted_read: false,
            #[cfg(test)]
            pairs: &[],
        }
    }

    pub(super) fn next(&self) -> u64 {
        self.chip.next().min(self.mixer.next())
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

    pub(super) fn service(&mut self, at: u64, pcm: &[u8], hooks: impl Hooks) {
        if at != self.next() {
            return;
        }
        let _mix = hooks.scope(Stage::NgcdMix);
        self.mixer.advance(at);
        let stems = {
            let _scope = (at == self.chip.next()).then(|| hooks.scope(Stage::Ym2610));
            self.chip.service(at, pcm)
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
    }

    pub(super) fn set_cdda(&mut self, at: u64, sample: [i16; 2]) {
        self.mixer.advance(at);
        self.mixer.set_cdda(sample);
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
    }
}
