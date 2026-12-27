// SPDX-License-Identifier: MPL-2.0
//! The audio path after the CDIC (note 17 of the crate header): de-emphasis
//! (`top_audio::cdi`), conversion to 44.1 kHz (`top_xa_adpcm`), the Green Book
//! attenuator and mixer (`top_cdi::audio`), and canonical 48 kHz stereo output
//! through `top_audio::cdi::CdiOutput`.

extern crate alloc;

use alloc::vec::Vec;

use top_audio::cdi::{CdiOutput, Deemphasis, FilterMemory, SOURCE_PERIOD};
use top_cdi::audio::Attenuator;
use top_cdic::{AudioSector, CDDA_FRAMES, MAX_FRAMES, Sector};
use top_state::{MemBlock, MemClass, MemId, Pod};
use top_time::CdiTimebase;
use top_xa_adpcm::resample::{MAX_OUTPUTS, Resampler};

pub(crate) const AUDIO_PATH: [u8; 4] = [7, 0, 0, 0];
const SAMPLES: MemId = MemId {
    path: AUDIO_PATH,
    key: 1,
};
/// Two channels of 16 bits.
const PAIR: usize = 4;
const _: () = assert!(CDDA_FRAMES as u64 * SOURCE_PERIOD == CdiTimebase::DISC_SECTOR);

/// What the path remembers beside the samples of the sector that plays.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod)]
pub struct SoundState {
    #[id(1)]
    pub(crate) attenuator: Attenuator,
    /// Pairs of the sector that plays, and how many of them are gone.
    #[id(2)]
    pub(crate) frames: u16,
    #[id(3)]
    pub(crate) played: u16,
    /// They are CD audio at 44.1 kHz. Otherwise they are ADPCM.
    #[id(4)]
    pub(crate) disc: bool,
    #[id(5)]
    low_rate: bool,
    #[id(6)]
    pub(crate) emphasis: bool,
    #[id(7)]
    filters: [FilterMemory; 2],
    #[id(8)]
    adpcm: Resampler,
    /// Results of the last ADPCM pair that are still to come.
    #[id(9)]
    ready: [[i32; 2]; MAX_OUTPUTS],
    #[id(10)]
    pub(crate) waiting: u8,
    /// Canonical 44.1 kHz to 48 kHz output projection (`top-audio`).
    #[id(11)]
    pub(crate) output: CdiOutput,
}

impl SoundState {
    const POWER_ON: Self = Self {
        attenuator: Attenuator::RESET,
        frames: 0,
        played: 0,
        disc: false,
        low_rate: false,
        emphasis: false,
        filters: [FilterMemory::SILENT; 2],
        adpcm: Resampler::SILENT,
        ready: [[0; 2]; MAX_OUTPUTS],
        waiting: 0,
        output: CdiOutput::POWER_ON,
    };

    /// Whether every sample before an exclusive cut is made, and no other.
    pub(crate) const fn is_valid(&self, cut: u64) -> bool {
        self.frames as usize <= MAX_FRAMES
            && (!self.disc || self.frames as usize == CDDA_FRAMES)
            && self.played <= self.frames
            && self.waiting as usize <= MAX_OUTPUTS
            && self.adpcm.valid()
            && self.output.valid_at(cut)
    }
}

/// The next pair of the sector that plays, after de-emphasis if requested.
/// Silence after its end.
fn take_sample(
    samples: &MemBlock,
    frames: u16,
    played: &mut u16,
    disc: bool,
    low_rate: bool,
    emphasis: bool,
    filters: &mut [FilterMemory; 2],
) -> [i16; 2] {
    let mut pair = [0; 2];
    let mut filter = None;
    if *played < frames {
        let at = usize::from(*played) * PAIR;
        if let &[a, b, c, d] = &samples.bytes()[at..at + PAIR] {
            pair = [i16::from_le_bytes([a, b]), i16::from_le_bytes([c, d])];
        }
        *played += 1;
        filter = emphasis.then_some(match (disc, low_rate) {
            (true, _) => &Deemphasis::DISC,
            (_, false) => &Deemphasis::ADPCM_HIGH,
            (_, true) => &Deemphasis::ADPCM_LOW,
        });
    }
    let [left, right] = filters;
    [left.step(pair[0], filter), right.step(pair[1], filter)]
}

pub(crate) struct Sound {
    pub(crate) state: SoundState,
    /// The pairs of the sector that plays, low byte first.
    pub(crate) samples: MemBlock,
    /// Finished 48 kHz stereo frames that the host has not taken. Not part of
    /// the state: a run hands them out before it ends.
    pub(crate) made: Vec<[i16; 2]>,
}

impl Sound {
    pub(crate) fn new() -> Self {
        Self {
            state: SoundState::POWER_ON,
            samples: MemBlock::new(SAMPLES, MemClass::Volatile, MAX_FRAMES * PAIR),
            made: Vec::new(),
        }
    }

    /// The reset line. The sector stops, and what the converters still hold
    /// is heard.
    pub(crate) const fn reset(&mut self) {
        self.state.attenuator = Attenuator::RESET;
        self.state.frames = 0;
        self.state.played = 0;
        self.state.disc = false;
        self.state.low_rate = false;
        self.state.emphasis = false;
    }

    fn start(&mut self, pairs: &[[i16; 2]]) {
        let mut bytes = [0; MAX_FRAMES * PAIR];
        for (cell, [left, right]) in bytes.chunks_exact_mut(PAIR).zip(pairs) {
            let ([a, b], [c, d]) = (left.to_le_bytes(), right.to_le_bytes());
            cell.copy_from_slice(&[a, b, c, d]);
        }
        let stored = self.samples.write(0, &bytes[..pairs.len() * PAIR]);
        debug_assert!(stored);
        self.state.frames = u16::try_from(pairs.len()).unwrap_or(0);
        self.state.played = 0;
    }

    /// An ADPCM sector starts to play, in place of what still does.
    pub(crate) fn start_adpcm(&mut self, audio: AudioSector, pairs: &[[i16; 2]]) {
        if audio.first_in_map {
            self.state.filters = [FilterMemory::SILENT; 2];
        }
        self.start(pairs);
        self.state.disc = false;
        self.state.low_rate = audio.coding.low_rate;
        self.state.emphasis = audio.coding.emphasis;
    }

    /// Latch the samples and their Q control together (note 26).
    pub(crate) fn start_disc(&mut self, sector: Sector<'_>) {
        self.start(&sector.cdda_samples());
        self.state.disc = true;
        self.state.low_rate = false;
        self.state.emphasis = sector.cdda_emphasis();
    }

    /// Mutes the remaining unplayed samples of the current sector while keeping
    /// the converter and resampler history intact so the output drains cleanly
    /// to silence without a click (note 27).
    pub(crate) const fn stop_playback(&mut self) {
        self.state.played = self.state.frames;
    }

    /// Makes the samples before `at` through [`CdiOutput`]. A 44.1 kHz source
    /// sample precedes a 48 kHz host sample on the same tick.
    pub(crate) fn advance(&mut self, at: u64) {
        let Self {
            state,
            samples,
            made,
        } = self;
        let SoundState {
            attenuator,
            frames,
            played,
            disc,
            low_rate,
            emphasis,
            filters,
            adpcm,
            ready,
            waiting,
            output,
        } = state;
        output.advance(
            at,
            || {
                let playing = *played < *frames;
                let cdda = if playing && *disc {
                    take_sample(
                        samples, *frames, played, *disc, *low_rate, *emphasis, filters,
                    )
                } else {
                    [0; 2]
                };
                if *waiting == 0 {
                    // While a disc plays, the converter still gives the end of
                    // the ADPCM sound before it, which is mixed in. To cut it
                    // off would make a click.
                    let (pair, is_low) = if playing && *disc {
                        ([0; 2], false)
                    } else {
                        (
                            take_sample(
                                samples, *frames, played, *disc, *low_rate, *emphasis, filters,
                            ),
                            playing && *low_rate,
                        )
                    };
                    let outputs = adpcm.push(pair, is_low);
                    let outputs = outputs.as_slice();
                    ready[..outputs.len()].copy_from_slice(outputs);
                    *waiting = u8::try_from(outputs.len()).unwrap_or_default();
                }
                let adpcm_pair = if *waiting != 0 {
                    let next = ready[0];
                    // Used up results are cleared, so that equal states are equal.
                    ready[0] = [0; 2];
                    ready.rotate_left(1);
                    *waiting -= 1;
                    next
                } else {
                    [0; 2]
                };
                attenuator.mix(adpcm_pair, cdda)
            },
            |_, pair| made.push(pair),
        );
    }
}
