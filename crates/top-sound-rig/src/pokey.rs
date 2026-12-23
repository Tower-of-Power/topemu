// SPDX-License-Identifier: MPL-2.0
//! Effect-time playback of the Atari POKEY's audio registers.
//!
//! The rig wraps one [`top_pokey::Pokey`] with no board around it: no CPU, no
//! keyboard, no pots and no serial traffic. A log of AUDF, AUDC and AUDCTL
//! strobes therefore reproduces the pin level a program gets when it writes
//! the same registers on the same input clocks. A tick is one POKEY input
//! clock, which on every Atari board is one CPU Φ2 cycle of whatever length
//! (`top-pokey`, *Overview*; `top-a7800::sound` quirk 9). Time zero is the
//! input clock on which the replay routine leaves INIT by writing SKCTL = 3.
//!
//! The rig emits the chip's [`AudioOutput`] for every half clock, because the
//! high-pass latch moves on the half clock (`top-pokey` quirk 6). It has no
//! 48 kHz projection yet: the board coupling of the Atari 7800 cartridge and
//! of the 5200 differ, and each board owns its own.
//!
//! # Write timing
//!
//! A strobe at tick `t` is applied at the input-clock boundary `t`, after the
//! chip's scheduled events of that boundary and before the level held until
//! the next half clock is sampled, the way [`Pokey::write`] dates a bus write.
//! Strobes that share a tick are applied in `seq` order.

use core::borrow::Borrow;

use top_pokey::Pokey;
pub use top_pokey::{AudioOutput, Channel, Distortion, DividerClock, channel};

use crate::EventLog;

/// Nominal input clock of an NTSC Atari 7800, 5200 or 8-bit board, in hertz.
pub const NTSC_INPUT_HZ: u32 = 1_789_772;
/// Nominal input clock of a PAL Atari 7800 or 8-bit board, in hertz.
pub const PAL_INPUT_HZ: u32 = 1_773_447;
/// Offset of SKCTL from the chip's base address.
pub const SKCTL: u8 = 15;

/// One of the nine audio write registers, in address order from AUDF1.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub enum PokeyRegister {
    Audf1,
    Audc1,
    Audf2,
    Audc2,
    Audf3,
    Audc3,
    Audf4,
    Audc4,
    Audctl,
}

impl PokeyRegister {
    pub const ALL: [Self; 9] = [
        Self::Audf1,
        Self::Audc1,
        Self::Audf2,
        Self::Audc2,
        Self::Audf3,
        Self::Audc3,
        Self::Audf4,
        Self::Audc4,
        Self::Audctl,
    ];

    /// Offset from the chip's base address, which the replay stream stores.
    #[must_use]
    pub const fn index(self) -> u8 {
        self as u8
    }

    #[must_use]
    pub const fn from_index(index: u8) -> Option<Self> {
        if index < 9 {
            Some(Self::ALL[index as usize])
        } else {
            None
        }
    }

    /// The divider register of channel `channel` (0..=3).
    #[must_use]
    pub const fn audf(channel: usize) -> Self {
        Self::ALL[(channel & 3) * 2]
    }

    /// The control register of channel `channel` (0..=3).
    #[must_use]
    pub const fn audc(channel: usize) -> Self {
        Self::ALL[(channel & 3) * 2 + 1]
    }
}

/// A timed write to an audio register.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PokeyWrite {
    pub register: PokeyRegister,
    pub value: u8,
}

/// A POKEY that has just left INIT, driven by a log of register writes.
pub struct PokeyRig<L> {
    log: L,
    chip: Pokey,
    /// Input clock up to which the rig has advanced.
    cut: u64,
}

impl<L: Borrow<EventLog<PokeyWrite>>> PokeyRig<L> {
    /// A cold chip whose SKCTL was written to 3 at time zero, as the replay
    /// routine's `ts_init` does. The audio registers are zero.
    #[must_use]
    pub fn new(log: L) -> Self {
        let mut chip = Pokey::new();
        chip.write(SKCTL, 3);
        Self { log, chip, cut: 0 }
    }

    /// The input clock up to which the rig has advanced.
    #[must_use]
    pub const fn cut(&self) -> u64 {
        self.cut
    }

    /// Advance to the exclusive input clock `end`. `emit` receives every half
    /// clock from power-on and the output held during it.
    ///
    /// # Panics
    /// Panics if the cut runs backwards.
    pub fn render_until(&mut self, end: u64, mut emit: impl FnMut(u64, AudioOutput)) {
        assert!(self.cut <= end);
        let Self { log, chip, cut } = self;
        let writes = (*log).borrow().window(*cut..end);
        let mut next = 0;
        for clock in *cut..end {
            while let Some(event) = writes.get(next).filter(|event| event.tick == clock) {
                chip.write(event.write.register.index(), event.write.value);
                next += 1;
            }
            emit(2 * clock, chip.audio());
            chip.clock_half(|_| (false, false));
            emit(2 * clock + 1, chip.audio());
            chip.clock_half(|_| (false, false));
        }
        *cut = end;
    }
}

#[cfg(test)]
mod tests {
    use alloc::vec::Vec;

    use super::*;
    use crate::TimedWrite;

    fn log(strobes: &[(u64, PokeyRegister, u8)]) -> EventLog<PokeyWrite> {
        EventLog::new(
            strobes
                .iter()
                .enumerate()
                .map(|(seq, &(tick, register, value))| TimedWrite {
                    tick,
                    seq: seq as u64,
                    write: PokeyWrite { register, value },
                })
                .collect(),
        )
        .unwrap()
    }

    /// Half clocks at which the DAC code of `channel` changes.
    fn edges(log: &EventLog<PokeyWrite>, channel: usize, clocks: u64) -> Vec<u64> {
        let mut rig = PokeyRig::new(log);
        let mut last = 0;
        let mut edges = Vec::new();
        rig.render_until(clocks, |half, output| {
            if output.stems[channel] != last {
                last = output.stems[channel];
                edges.push(half);
            }
        });
        edges
    }

    #[test]
    fn registers_follow_the_chip_offsets() {
        for (index, register) in PokeyRegister::ALL.into_iter().enumerate() {
            assert_eq!(usize::from(register.index()), index);
            assert_eq!(PokeyRegister::from_index(register.index()), Some(register));
        }
        assert_eq!(PokeyRegister::from_index(9), None);
        assert_eq!(PokeyRegister::audf(2), PokeyRegister::Audf3);
        assert_eq!(PokeyRegister::audc(3), PokeyRegister::Audc4);
    }

    #[test]
    fn silence_without_writes() {
        let empty = EventLog::<PokeyWrite>::default();
        let mut rig = PokeyRig::new(&empty);
        let mut halves = 0;
        rig.render_until(10_000, |half, output| {
            assert_eq!(half, halves);
            assert_eq!(output.stems, [0; 4]);
            halves += 1;
        });
        assert_eq!(halves, 20_000);
        assert_eq!(rig.cut(), 10_000);
    }

    /// A pure tone toggles once per divider pulse, so its edges are one
    /// decoded period apart on every clock selection.
    #[test]
    fn pure_tones_toggle_at_the_decoded_period() {
        for (audctl, index, reload) in [
            (0x00, 0, [72, 0, 0, 0]),
            (0x01, 3, [0, 0, 0, 7]),
            (0x40, 0, [200, 0, 0, 0]),
            (0x20, 2, [0, 0, 31, 0]),
            (0x50, 1, [0x40, 0x01, 0, 0]),
            (0x10, 1, [0x05, 0x01, 0, 0]),
            (0x28, 3, [0, 0, 0xEB, 0x07]),
        ] {
            let mut strobes = alloc::vec![(4, PokeyRegister::Audctl, audctl)];
            for (channel, &value) in reload.iter().enumerate() {
                strobes.push((5 + channel as u64, PokeyRegister::audf(channel), value));
            }
            strobes.push((9, PokeyRegister::audc(index), 0xAF));
            let log = log(&strobes);
            let period = channel(reload, [0xAF; 4], audctl, index)
                .period
                .expect("a channel with a period");
            let found = edges(&log, index, u64::from(period) * 12 + 2_000);
            assert!(found.len() >= 8, "{audctl:#04x}: {found:?}");
            // The first edges carry the phase of the registers' arrival.
            for pair in found[3..].windows(2) {
                assert_eq!(
                    pair[1] - pair[0],
                    2 * u64::from(period),
                    "{audctl:#04x} channel {index}: {found:?}"
                );
            }
        }
    }

    #[test]
    fn any_split_of_a_run_emits_the_same_levels() {
        let log = log(&[
            (0, PokeyRegister::Audf1, 40),
            (0, PokeyRegister::Audc1, 0xA8),
            (300, PokeyRegister::Audf2, 9),
            (301, PokeyRegister::Audc2, 0x86),
            (5_000, PokeyRegister::Audctl, 0x04),
            (9_999, PokeyRegister::Audc1, 0xA0),
        ]);
        let render = |cuts: &[u64]| {
            let mut rig = PokeyRig::new(&log);
            let mut out = Vec::new();
            for &cut in cuts {
                rig.render_until(cut, |half, output| out.push((half, output)));
            }
            out
        };
        let whole = render(&[12_000]);
        assert!(whole.iter().any(|(_, output)| output.stems != [0; 4]));
        let splits: [&[u64]; 3] = [
            &[1, 12_000],
            &[300, 301, 302, 12_000],
            &[4_999, 5_000, 5_001, 9_999, 10_000, 12_000],
        ];
        for cuts in splits {
            assert_eq!(render(cuts), whole, "{cuts:?}");
        }
    }
}
