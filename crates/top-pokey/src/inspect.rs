// SPDX-License-Identifier: MPL-2.0
//! Read-only inspection and register decoding for debuggers.
//!
//! Nothing here clocks the chip, touches a latch or adds saved state.
//! Periods and pitches follow quirks 2 and 3 of the crate documentation.

use crate::Pokey;

/// IRQEN / IRQST sources from bit 0 to bit 7.
pub const IRQ_NAMES: [&str; 8] = [
    "TIMER1", "TIMER2", "TIMER4", "SEROC", "SEROR", "SERIN", "KEY", "BREAK",
];

/// Registers and latches at the current cut.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Inspection {
    pub audf: [u8; 4],
    pub audc: [u8; 4],
    pub audctl: u8,
    pub skctl: u8,
    pub irqen: u8,
    pub irqst: u8,
    pub skstat: u8,
    pub kbcode: u8,
    /// The next keyboard scan code.
    pub scan: u8,
    /// The current divider bytes.
    pub counters: [u8; 4],
    pub allpot: u8,
    /// Gated DAC codes, 0..=15.
    pub stems: [u8; 4],
    /// The mixed pin level.
    pub mixed: i16,
}

/// What a channel's waveform latch follows, from `AUDC` bits 7-5.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Distortion {
    /// A square wave at half the pulse rate.
    PureTone,
    /// A square wave whose edges pass the poly5 gate.
    GatedTone,
    /// Samples of poly9 or poly17, gated by poly5 when `gated`.
    Long { gated: bool },
    /// Samples of poly4, gated by poly5 when `gated`.
    Poly4 { gated: bool },
}

/// The clock that advances a channel's divider.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DividerClock {
    /// One visit per input clock.
    Input,
    /// The ÷28 prescaler.
    Div28,
    /// The ÷114 prescaler.
    Div114,
    /// The borrow of the paired low channel.
    Linked,
}

/// One channel's decoded control and divider.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Channel {
    pub distortion: Distortion,
    pub volume_only: bool,
    pub volume: u8,
    pub clock: DividerClock,
    /// This channel is the low byte of a linked pair. Its pulses are
    /// unevenly spaced, so it has no period of its own.
    pub low_of_pair: bool,
    /// Input clocks between pulses.
    pub period: Option<u32>,
}

impl Channel {
    /// The pitch of a pure tone at `input_hz`, in thousandths of a hertz.
    #[must_use]
    pub fn pitch_millihz(&self, input_hz: u32) -> Option<u64> {
        let period = self.period.filter(|&period| period != 0)?;
        (self.distortion == Distortion::PureTone && !self.volume_only)
            .then(|| u64::from(input_hz) * 1000 / (2 * u64::from(period)))
    }
}

/// Decode channel `index` (0..=3) from the written registers.
#[must_use]
pub fn channel(reload: [u8; 4], control: [u8; 4], audctl: u8, index: usize) -> Channel {
    let index = index & 3;
    let control = control[index];
    let gated = control & 0x80 == 0;
    let distortion = match (control & 0x20 != 0, control & 0x40 != 0) {
        (true, _) if gated => Distortion::GatedTone,
        (true, _) => Distortion::PureTone,
        (false, false) => Distortion::Long { gated },
        (false, true) => Distortion::Poly4 { gated },
    };
    let pair = index / 2;
    let linked = audctl & (0x10 >> pair) != 0;
    let fast = audctl & (0x40 >> pair) != 0;
    let (slow, divisor) = if audctl & 1 != 0 {
        (DividerClock::Div114, 114)
    } else {
        (DividerClock::Div28, 28)
    };
    let low = index & 1 == 0;
    let (clock, period) = match (linked, low) {
        (true, true) => (if fast { DividerClock::Input } else { slow }, None),
        (true, false) => {
            let pair_value = u32::from(reload[index - 1]) | u32::from(reload[index]) << 8;
            let period = if fast {
                pair_value + 7
            } else {
                (pair_value + 1) * divisor
            };
            (DividerClock::Linked, Some(period))
        }
        (false, true) if fast => (DividerClock::Input, Some(u32::from(reload[index]) + 4)),
        (false, _) => (slow, Some((u32::from(reload[index]) + 1) * divisor)),
    };
    Channel {
        distortion,
        volume_only: control & 0x10 != 0,
        volume: control & 15,
        clock,
        low_of_pair: linked && low,
        period,
    }
}

impl Pokey {
    /// Registers and latches without any side effect.
    #[must_use]
    pub fn inspect(&self) -> Inspection {
        let audio = self.audio();
        let state = &self.state;
        Inspection {
            audf: state.timers.audf,
            audc: state.audio.audc,
            audctl: state.audctl,
            skctl: state.skctl,
            irqen: state.irqen,
            irqst: state.irqst,
            skstat: state.skstat,
            kbcode: state.keyboard.kbcode,
            scan: state.keyboard.code,
            counters: state.timers.counters,
            allpot: state.pots.tracking,
            stems: audio.stems,
            mixed: audio.mixed,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unlinked_periods_follow_the_selected_clock() {
        let audf = [0x3F, 0, 0x10, 0xFF];
        let slow = channel(audf, [0xA8; 4], 0, 0);
        assert_eq!(
            (slow.clock, slow.period),
            (DividerClock::Div28, Some(64 * 28))
        );
        let wide = channel(audf, [0xA8; 4], 1, 3);
        assert_eq!(
            (wide.clock, wide.period),
            (DividerClock::Div114, Some(256 * 114))
        );
        let fast = channel(audf, [0xA8; 4], 0x40, 0);
        assert_eq!(
            (fast.clock, fast.period),
            (DividerClock::Input, Some(0x3F + 4))
        );
        assert_eq!(slow.pitch_millihz(1_789_772), Some(499_377));
    }

    #[test]
    fn a_linked_pair_has_one_period_on_the_high_channel() {
        let audf = [0x40, 0x01, 0, 0];
        let low = channel(audf, [0xA0; 4], 0x50, 0);
        assert!(low.low_of_pair);
        assert_eq!(low.period, None);
        let high = channel(audf, [0xA0; 4], 0x50, 1);
        assert_eq!(
            (high.clock, high.period),
            (DividerClock::Linked, Some(0x140 + 7))
        );
        let slow = channel(audf, [0xA0; 4], 0x10, 1);
        assert_eq!(slow.period, Some(0x141 * 28));
    }

    #[test]
    fn control_bits_select_the_distortion() {
        for (audc, expected) in [
            (0xA0, Distortion::PureTone),
            (0x20, Distortion::GatedTone),
            (0x00, Distortion::Long { gated: true }),
            (0x80, Distortion::Long { gated: false }),
            (0x40, Distortion::Poly4 { gated: true }),
            (0xC0, Distortion::Poly4 { gated: false }),
        ] {
            assert_eq!(channel([0; 4], [audc; 4], 0, 0).distortion, expected);
        }
        assert_eq!(channel([0; 4], [0xB5; 4], 0, 0).pitch_millihz(1_000), None);
    }

    #[test]
    fn inspection_reads_written_registers_without_clocking() {
        let mut pokey = Pokey::new();
        pokey.write(0, 0x12);
        pokey.write(1, 0xA7);
        let before = pokey.half_clock();
        let seen = pokey.inspect();
        assert_eq!((seen.audf[0], seen.audc[0]), (0x12, 0xA7));
        assert_eq!(pokey.half_clock(), before);
    }
}
