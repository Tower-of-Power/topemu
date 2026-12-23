// SPDX-License-Identifier: MPL-2.0
//! POKEY inspector and presentation mute/solo (`#549`).
//!
//! Mute and solo run a second board mixer over the audible DAC codes. The chip,
//! the canonical PCM and its digest never see the selection.

use alloc::vec::Vec;
use top_core::a5200::{
    chips::{Distortion, DividerClock, Mixer, PokeyInspection, channel, mix_dac},
    prelude::*,
};
use top_host_api::{
    DebugError, PokeyChannelView, PokeyClock, PokeyDistortion, PokeyMix, PokeyPotView, PokeyView,
};

use super::A5200Session;

/// The NTSC 5200 POKEY input clock.
const CLOCK_HZ: u32 = 1_789_772;

/// The host playback mixer, present only while a channel is silenced.
pub(super) struct Monitor {
    mix: PokeyMix,
    /// Seeded from the canonical mixer before the next run.
    mixer: Option<Mixer>,
    /// PCM index of `frames[0]`.
    first: u64,
    frames: Vec<[i16; 2]>,
}

#[derive(Clone, Copy)]
pub(super) struct MonitorMark {
    mixer: Option<Mixer>,
    len: usize,
}

fn push(first: &mut u64, frames: &mut Vec<[i16; 2]>, index: u64, pcm: [i16; 2]) {
    if frames.is_empty() {
        *first = index;
    }
    frames.push(pcm);
}

impl Monitor {
    pub(super) const fn new(mix: PokeyMix) -> Self {
        Self {
            mix,
            mixer: None,
            first: 0,
            frames: Vec::new(),
        }
    }

    pub(super) fn seed(&mut self, canonical: Mixer) {
        self.mixer.get_or_insert(canonical);
    }

    pub(super) fn edge(&mut self, at: u64, stems: [u8; 4], speaker: bool) {
        let Some(mixer) = &mut self.mixer else {
            return;
        };
        let audible = self.mix.audible();
        let heard = core::array::from_fn(|i| if audible[i] { stems[i] } else { 0 });
        mixer.set_speaker(speaker);
        mixer.clock(at, mix_dac(heard), |index, pcm| {
            push(&mut self.first, &mut self.frames, index, pcm);
        });
    }

    pub(super) fn finish(&mut self, cut: u64) {
        if let Some(mixer) = &mut self.mixer {
            mixer.finish(cut, |index, pcm| {
                push(&mut self.first, &mut self.frames, index, pcm);
            });
        }
    }

    pub(super) fn mark(&self) -> MonitorMark {
        MonitorMark {
            mixer: self.mixer,
            len: self.frames.len(),
        }
    }

    pub(super) fn rewind(&mut self, mark: MonitorMark) {
        self.mixer = mark.mixer;
        self.frames.truncate(mark.len);
    }

    pub(super) fn clear_field(&mut self) {
        self.frames.clear();
    }

    pub(super) fn clear_history(&mut self) {
        self.frames.clear();
        self.mixer = None;
    }

    /// The monitor's copy of the canonical batch, if it covers all of it.
    pub(super) fn remixed(&self, first: u64, len: usize) -> Option<&[[i16; 2]]> {
        let start = usize::try_from(first.checked_sub(self.first)?).ok()?;
        self.frames.get(start..start.checked_add(len)?)
    }
}

const fn distortion(value: Distortion) -> PokeyDistortion {
    match value {
        Distortion::PureTone => PokeyDistortion::PureTone,
        Distortion::GatedTone => PokeyDistortion::GatedTone,
        Distortion::Long { gated } => PokeyDistortion::Long { gated },
        Distortion::Poly4 { gated } => PokeyDistortion::Poly4 { gated },
    }
}

const fn clock(value: DividerClock) -> PokeyClock {
    match value {
        DividerClock::Input => PokeyClock::Input,
        DividerClock::Div28 => PokeyClock::Div28,
        DividerClock::Div114 => PokeyClock::Div114,
        DividerClock::Linked => PokeyClock::Linked,
    }
}

/// The inspector data of one chip clocked at `clock_hz`.
pub(crate) fn view(
    chip: &PokeyInspection,
    pots: [PokeyPotView; 8],
    clock_hz: u32,
    mix: PokeyMix,
) -> PokeyView {
    let channels = core::array::from_fn(|i| {
        let decoded = channel(chip.audf, chip.audc, chip.audctl, i);
        PokeyChannelView {
            audf: chip.audf[i],
            audc: chip.audc[i],
            distortion: distortion(decoded.distortion),
            volume_only: decoded.volume_only,
            volume: decoded.volume,
            clock: clock(decoded.clock),
            low_of_pair: decoded.low_of_pair,
            period: decoded.period,
            pitch_millihz: decoded.pitch_millihz(clock_hz),
            counter: chip.counters[i],
            level: chip.stems[i],
        }
    });
    PokeyView {
        clock_hz,
        channels,
        audctl: chip.audctl,
        skctl: chip.skctl,
        irqen: chip.irqen,
        irqst: chip.irqst,
        skstat: chip.skstat,
        kbcode: chip.kbcode,
        scan: chip.scan,
        allpot: chip.allpot,
        pots,
        mix,
    }
}

impl A5200Session {
    pub(super) fn pokey_snapshot(&self) -> Result<PokeyView, DebugError> {
        self.admit_debug()?;
        let pokey = self.system.a5200_pokey();
        let chip = pokey.inspect();
        let pots = pokey.pot_state().map(|pot| PokeyPotView {
            latch: pot.latch,
            tracking: pot.tracking,
            above_threshold: pot.above_threshold,
        });
        let mix = self
            .staging
            .inspect
            .as_ref()
            .and_then(|inspect| inspect.obs.monitor.as_ref())
            .map_or_else(PokeyMix::default, |monitor| monitor.mix);
        Ok(view(&chip, pots, CLOCK_HZ, mix))
    }

    pub(super) fn set_pokey_presentation(&mut self, mix: PokeyMix) -> Result<(), DebugError> {
        self.admit_debug()?;
        if mix.audible() != [true; 4] {
            match &mut self.debugger().obs.monitor {
                Some(monitor) => monitor.mix = mix,
                none => *none = Some(Monitor::new(mix)),
            }
        } else if let Some(inspect) = &mut self.staging.inspect {
            // A selection that silences nothing needs no second mixer.
            inspect.obs.monitor = None;
            self.detach_idle_observer();
        }
        Ok(())
    }
}
