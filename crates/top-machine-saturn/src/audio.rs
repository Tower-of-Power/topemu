// SPDX-License-Identifier: MPL-2.0
//! Saturn stereo capture at the field cut.
//!
//! 1. The SCSP supplies a signed left/right pair every 512 sound clocks
//!    (44,100 Hz). Take the high 16 bits in either DAC mode. The normal
//!    width is official, the two padding bits in wide mode are a model
//!    choice (U-4845) \[1].
//! 2. Presentation rule \[2]: host frame n is the mean of the held DAC
//!    signal over the period ending at n / 48,000 seconds, truncated toward
//!    zero. Start in silence. A new pair takes effect at its crystal edge
//!    and stays until the next pair, including across SCSP register resets.
//!    The analogue filter remains outside this digital reconstruction.
//! 3. Field cuts are half-open. Even a run without capture keeps the DAC
//!    history. Devices can lead a cut by up to two lines \[3]. Files from
//!    before SABD v8 start with silent history.
//!
//! # References
//!
//! 1. `crates/top-scsp/src/lib.rs:15–24,214–229`, rules 13–14.
//! 2. ADR-0005 §4 and ADR-0056 §2, output and clock grids.
//! 3. `crates/top-machine-saturn/src/machine.rs:23–36`, rules 6–7.

use alloc::vec::Vec;

use top_bus::av::PcmBatch;
use top_scsp::DacSample;
use top_time::{SaturnStandard, SaturnTimebase};

use crate::machine::ROOM;
use crate::state::BoardScalars;

// Two words for the interval plus up to six edges ahead of the cut.
pub(crate) const HISTORY: usize = 8;
const MASK: usize = HISTORY - 1;
const _: () = assert!(HISTORY.is_power_of_two());
const fn fits(time: SaturnTimebase) -> bool {
    (ROOM * time.line()).div_ceil(time.sound_sample()) + 2 <= HISTORY as u64
}
const _: () = assert!(fits(SaturnTimebase::new(SaturnStandard::Ntsc)));
const _: () = assert!(fits(SaturnTimebase::new(SaturnStandard::Pal)));

fn position(index: u64) -> usize {
    usize::try_from(index & MASK as u64).expect("bounded DAC history")
}

impl BoardScalars {
    pub(crate) fn latch(&mut self, index: u64, sample: DacSample) {
        self.dac[position(index)] = match sample {
            DacSample::Bits16(pair) => pair,
            DacSample::Bits18(pair) => {
                pair.map(|word| i16::try_from(word >> 2).expect("signed 18-bit DAC word"))
            }
        };
    }

    fn frame(&self, index: u64) -> [i16; 2] {
        // 147 native periods equal 160 host periods. In units of
        // 1/(160 * 44100) second, each host interval spans at most one
        // transition. Even the last live index times 147 fits in u64.
        let end = index * 147;
        let slot = position(end / 160);
        let covered = (end % 160).min(147) as i32;
        let current = self.dac[slot];
        let previous = self.dac[slot.wrapping_sub(1) & MASK];
        core::array::from_fn(|side| {
            let area =
                i32::from(current[side]) * covered + i32::from(previous[side]) * (147 - covered);
            i16::try_from(area / 147).expect("weighted mean of two signed words")
        })
    }
}

/// Session-owned storage, detached from the machine between fields.
#[derive(Default)]
pub(crate) struct Audio {
    frames: Vec<[i16; 2]>,
    first: u64,
    limit: u64,
    period: u64,
}

impl Audio {
    pub(crate) fn new(capacity: usize) -> Self {
        Self {
            frames: Vec::with_capacity(capacity),
            ..Self::default()
        }
    }

    pub(crate) fn begin(&mut self, time: SaturnTimebase, start: u64, end: u64) {
        self.frames.clear();
        self.period = time.host_sample();
        self.first = start.div_ceil(self.period);
        self.limit = end.div_ceil(self.period);
    }

    /// Drain the old signal before a new DAC word can overwrite history.
    pub(crate) fn until(&mut self, board: &BoardScalars, tick: u64) {
        let start = self.first + self.frames.len() as u64;
        let end = self.limit.min(tick.div_ceil(self.period));
        self.frames.extend((start..end).map(|n| board.frame(n)));
    }

    pub(crate) fn batch(&self) -> PcmBatch<'_> {
        PcmBatch {
            first: self.first,
            rate: 48_000,
            frames: &self.frames,
        }
    }
}

#[cfg(test)]
mod tests {
    use core::num::NonZeroU64;

    use top_core::{Play, RunOutcome, System};
    use top_smpc::Area;
    use top_state::Synced;
    use top_time::Time;

    use super::*;
    use crate::machine_tests::{machine_in, reset_button_rom};
    use crate::{Saturn, SaturnExt, Video};

    fn playing(area: Area, wide: bool) -> System<Saturn> {
        let mut machine = machine_in(area, &reset_button_rom(false));
        let chip = &mut machine.devices.hw.scsp;
        chip.write(0x400, if wide { 0x10F } else { 15 });
        for (base, sample, pan) in [(0, 14_700_i16, 0xFF00), (32, -7350, 0xEF00)] {
            assert!(chip.write_sound_ram(base, &sample.to_be_bytes()));
            assert!(chip.write_sound_ram(base + 2, &(-sample).to_be_bytes()));
            chip.write(base + 2, u16::try_from(base).unwrap());
            chip.write(base + 6, 2);
            chip.write(base + 0x0C, 0x100);
            chip.write(base + 0x16, pan);
            chip.write(base, 0x1820);
        }
        let params = machine.params.detached();
        let mut synced = Synced::new(machine, NonZeroU64::MIN, &params.identity()).unwrap();
        synced.set_cut(Time::saturn(0));
        System::from_synced(synced)
    }

    // Independently integrate an alternating wave over actual board ticks.
    fn expected(time: SaturnTimebase, n: u64) -> [i16; 2] {
        let end = n * time.host_sample();
        let mut at = end.saturating_sub(time.host_sample());
        let mut area = 0_i64;
        while at < end {
            let slot = at / time.sound_sample();
            let next = end.min((slot + 1) * time.sound_sample());
            if slot != 0 {
                let sign = if slot % 2 == 1 { 1 } else { -1 };
                area += sign * i64::try_from(next - at).unwrap();
            }
            at = next;
        }
        [14_700, -7350].map(|value| {
            i16::try_from(value * area / i64::try_from(time.host_sample()).unwrap()).unwrap()
        })
    }

    #[test]
    fn stereo_tracks_both_crystals_across_cuts_and_restore() {
        for (area, wide) in [(Area::Japan, false), (Area::EuropePal, true)] {
            let mut system = playing(area, wide);
            let mut recovery = system.slot();
            let mut saved = system.slot();
            let time = system.machine().timebase();
            let mut video = Video::default();
            let mut start = 0;
            for index in 0..3 {
                let end = system.saturn_next_field_cut().edge;
                system.save(&mut saved).unwrap();
                system
                    .run_saturn_field(index, &mut video, &mut recovery)
                    .unwrap();
                let pcm = video.pcm();
                assert_eq!(pcm.rate, 48_000);
                assert_eq!(pcm.first, start);
                assert_eq!(
                    start + pcm.frames.len() as u64,
                    end.div_ceil(time.host_sample())
                );
                for (n, &frame) in (start..).zip(pcm.frames) {
                    assert_eq!(frame, expected(time, n), "host frame {n}");
                }
                let frames = pcm.frames.to_vec();
                system.load(&mut saved).unwrap();
                // Plain kernel runs do not attach a capture. Resume on and
                // either side of a common native/host sample edge.
                let common = 147 * time.sound_sample();
                let edge = (system.cut().edge / common + 1) * common;
                let cut = Time::saturn(edge - 1 + index);
                assert_eq!(
                    system.run_until(&mut Play, cut, &mut recovery),
                    RunOutcome::Reached(cut)
                );
                system
                    .run_saturn_field(index, &mut video, &mut recovery)
                    .unwrap();
                let tail = video.pcm();
                assert_eq!(tail.first, cut.edge.div_ceil(time.host_sample()));
                assert_eq!(
                    tail.frames,
                    &frames[usize::try_from(tail.first - start).unwrap()..]
                );
                start = end.div_ceil(time.host_sample());
            }
        }
    }
}
