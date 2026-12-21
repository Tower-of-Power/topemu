// SPDX-License-Identifier: MPL-2.0
//! Exact cross-clock coordinates for canonical S-DSP audio (ADR-0028 §§1, 6).
//!
//! 1. Board rows yield 2/3 or 267/400 native samples per output interval.
//! 2. Boundaries close from the old hold, including at a tied sample/reset.
//! 3. Reset changes the hold without restarting the power-on output grid.
//!
//! The mixer keeps only bounded interval differences in its signed sums.
//! Gaussian interpolation and native voice/echo stems belong to the S-DSP.
//! See `top-sdsp/src/lib.rs` and ADR-0028 §6 (projection revision 1).

use super::Board;
use top_audio::{SnesMixer, SnesSample};
use top_time::{DomainId, Time};

#[derive(Clone, Copy)]
pub(super) struct AudioClock {
    pub(super) master: u64,
    pub(super) apu: u64,
    width: u64,
    denominator: u64,
}

impl AudioClock {
    // The reduced APU/master ratio and the APU ticks per 48 kHz interval.
    pub(super) const fn new(board: Board) -> Self {
        let (master, apu, numerator, denominator) = match board {
            Board::Ntsc3Chip21332040 => (125_312, 109_375, 12_816, 25),
            Board::Pal3Chip21332040 => (820_224, 709_379, 12_816, 25),
            Board::Pal3Chip213 | Board::Pal1Chip213 => (819_200, 709_379, 512, 1),
            _ => (45_056, 39_375, 512, 1),
        };
        Self {
            master,
            apu,
            width: apu * numerator,
            denominator,
        }
    }

    pub(super) const fn width(self) -> u64 {
        self.width
    }

    pub(super) const fn denominator(self) -> u64 {
        self.denominator
    }

    pub(super) fn position(self, at: Time) -> u128 {
        let factor = if at.domain == DomainId::SnesApu {
            self.apu
        } else {
            self.master
        };
        u128::from(at.edge) * u128::from(factor * self.denominator)
    }

    pub(super) fn start(self, mixer: SnesMixer) -> u128 {
        u128::from(mixer.index()) * u128::from(self.width)
    }

    pub(super) fn publish(
        self,
        mixer: &mut SnesMixer,
        at: Time,
        include_boundary: bool,
        sink: &mut impl FnMut(SnesSample),
    ) {
        let position = self.position(at);
        loop {
            let end = self.start(*mixer) + u128::from(self.width);
            if end > position || end == position && !include_boundary {
                break;
            }
            sink(mixer.close(self.width));
        }
    }

    pub(super) fn change(self, mixer: &mut SnesMixer, at: Time, pair: [i16; 2]) {
        let elapsed = self.position(at).saturating_sub(self.start(*mixer));
        mixer.change(u64::try_from(elapsed).unwrap_or_default(), pair);
    }

    pub(super) fn valid(self, mixer: SnesMixer, cut: Time) -> bool {
        let start = self.start(mixer);
        let position = self.position(cut);
        mixer.valid(self.width)
            && (mixer.index() == 0 || start < position)
            && start + u128::from(mixer.elapsed()) <= position
            && position <= start + u128::from(self.width)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exclusive_grid_boundary_and_signed_area() {
        let clock = AudioClock::new(Board::Ntsc3Chip213);
        let mut mixer = SnesMixer::default();
        let mut output = alloc::vec::Vec::new();
        clock.change(&mut mixer, Time::snes_apu(128), [7, -7]);
        clock.publish(&mut mixer, Time::snes_apu(512), false, &mut |sample| {
            output.push(sample);
        });
        assert!(output.is_empty());
        clock.publish(&mut mixer, Time::snes_apu(512), true, &mut |sample| {
            output.push(sample);
        });
        clock.change(&mut mixer, Time::snes_apu(512), [3, -3]);
        clock.publish(&mut mixer, Time::snes_apu(1025), false, &mut |sample| {
            output.push(sample);
        });
        assert_eq!(
            output
                .as_slice()
                .iter()
                .map(|sample| sample.stereo)
                .collect::<alloc::vec::Vec<_>>(),
            [[5, -5], [3, -3]]
        );
    }
}
