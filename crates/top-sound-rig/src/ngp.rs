// SPDX-License-Identifier: MPL-2.0
//! Effect-time playback for the Neo Geo Pocket T6W28 and direct DACs.
//!
//! The rig owns a [`T6w28`] and the board mixer [`NgpMixer`]. A write at tick
//! `t` is applied after every visit and output deadline strictly before `t`,
//! which is the mixer's sample-before-change rule. Time zero is power-on on
//! the 12,288,000 Hz scheduler grid. The cold source is the DAC pair.

use alloc::vec::Vec;
use core::{borrow::Borrow, ops::Range};

use top_audio::ngp::NgpMixer;
pub use top_psg::t6w28::Port;
use top_psg::t6w28::T6w28;

use crate::EventLog;

/// Scheduler ticks per second. This is [`top_ngp::TICKS_PER_SECOND`].
pub const TICKS_PER_SECOND: u64 = top_ngp::TICKS_PER_SECOND;
/// Ticks in one music-driver field.
///
/// The reset raster is 204,970 ticks. A Z80 T-state is 4 ticks, so the field
/// is the largest multiple of 4 that fits in that raster.
pub const FIELD_TICKS: u64 = 204_968;

/// One scheduled write. Port names are the T6W28 attenuation sides.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum NgpWrite {
    /// A byte for one T6W28 port.
    Psg { port: Port, byte: u8 },
    /// A direct DAC code. Left is main-CPU `$A3` and right is `$A2`.
    Dac { port: Port, code: u8 },
    /// A `$B8` source byte. `$55` selects the PSG and `$AA` selects the DACs.
    Source(u8),
}

/// Power-on T6W28 and the canonical 48 kHz projection.
pub struct NgpRig<L> {
    log: L,
    psg: T6w28,
    mixer: NgpMixer,
    /// Tick up to which the rig has advanced.
    cut: u64,
}

impl<L: Borrow<EventLog<NgpWrite>>> NgpRig<L> {
    /// A rig at power-on. The source is the DAC pair and both holds are zero.
    #[must_use]
    pub const fn new(log: L) -> Self {
        Self {
            log,
            psg: T6w28::power_on(),
            mixer: NgpMixer::power_on(),
            cut: 0,
        }
    }

    /// Render to the exclusive cut.
    ///
    /// # Panics
    /// Panics if the cut runs backwards or a write precedes the frontier.
    pub fn render_until(&mut self, end: u64, emit: impl FnMut(u64, [i16; 2])) {
        self.replay_window(self.cut..end, emit);
    }

    /// Replay a half-open source interval, retaining the chip and the grid.
    ///
    /// # Panics
    /// Panics for a backwards window, a tick overflow, or a write that the
    /// mixer has already passed.
    pub fn replay_window(&mut self, source: Range<u64>, mut emit: impl FnMut(u64, [i16; 2])) {
        assert!(source.start <= source.end, "backwards window");
        let pending: Vec<(u64, NgpWrite)> = self
            .log
            .borrow()
            .window(source.clone())
            .iter()
            .map(|event| (event.tick, event.write))
            .collect();
        let origin = source.start;
        for (tick, write) in pending {
            let at = self.cut + (tick - origin);
            self.apply(at, write, &mut emit);
        }
        let end = self
            .cut
            .checked_add(source.end - source.start)
            .expect("rig tick overflow");
        self.finish(end, &mut emit);
    }

    /// Advance without reading more writes.
    ///
    /// # Panics
    /// Panics on tick overflow or a backwards step.
    pub fn render_tail(&mut self, ticks: u64, mut emit: impl FnMut(u64, [i16; 2])) {
        let end = self.cut.checked_add(ticks).expect("rig tick overflow");
        self.finish(end, &mut emit);
    }

    fn finish(&mut self, end: u64, emit: &mut impl FnMut(u64, [i16; 2])) {
        self.mixer
            .advance_to(&mut self.psg, end, emit)
            .expect("the mixer frontier is still inside the window");
        self.cut = end;
    }

    fn apply(&mut self, at: u64, write: NgpWrite, emit: &mut impl FnMut(u64, [i16; 2])) {
        let result = match write {
            NgpWrite::Psg { port, byte } => {
                self.mixer.write_psg(&mut self.psg, at, port, byte, emit)
            }
            NgpWrite::Dac { port, code } => {
                self.mixer.write_dac(&mut self.psg, at, port, code, emit)
            }
            NgpWrite::Source(byte) => self.mixer.write_source(&mut self.psg, at, byte, emit),
        };
        result.expect("an NGP write is at or after the mixer frontier");
    }
}

#[cfg(test)]
mod tests {
    use alloc::vec;

    use super::*;
    use crate::TimedWrite;

    fn sample_log() -> EventLog<NgpWrite> {
        EventLog::new(vec![
            TimedWrite {
                tick: 256,
                seq: 0,
                write: NgpWrite::Source(0x55),
            },
            TimedWrite {
                tick: 448,
                seq: 1,
                write: NgpWrite::Psg {
                    port: Port::Left,
                    byte: 0x89,
                },
            },
            TimedWrite {
                tick: 640,
                seq: 2,
                write: NgpWrite::Psg {
                    port: Port::Left,
                    byte: 0x0D,
                },
            },
            TimedWrite {
                tick: 832,
                seq: 3,
                write: NgpWrite::Psg {
                    port: Port::Left,
                    byte: 0x90,
                },
            },
            TimedWrite {
                tick: 1024,
                seq: 4,
                write: NgpWrite::Psg {
                    port: Port::Right,
                    byte: 0x9F,
                },
            },
            TimedWrite {
                tick: 8192,
                seq: 5,
                write: NgpWrite::Source(0xAA),
            },
            TimedWrite {
                tick: 8384,
                seq: 6,
                write: NgpWrite::Dac {
                    port: Port::Left,
                    code: 200,
                },
            },
            TimedWrite {
                tick: 8576,
                seq: 7,
                write: NgpWrite::Dac {
                    port: Port::Right,
                    code: 64,
                },
            },
        ])
        .unwrap()
    }

    #[test]
    fn rig_matches_direct_t6w28_and_ngp_mixer_and_splits_identically() {
        let log = sample_log();
        let end = 16_384;

        let mut direct_psg = T6w28::power_on();
        let mut direct_mixer = NgpMixer::power_on();
        let mut expected = Vec::new();
        for event in log.as_slice() {
            match event.write {
                NgpWrite::Psg { port, byte } => direct_mixer
                    .write_psg(&mut direct_psg, event.tick, port, byte, |i, f| {
                        expected.push((i, f));
                    })
                    .unwrap(),
                NgpWrite::Dac { port, code } => direct_mixer
                    .write_dac(&mut direct_psg, event.tick, port, code, |i, f| {
                        expected.push((i, f));
                    })
                    .unwrap(),
                NgpWrite::Source(byte) => direct_mixer
                    .write_source(&mut direct_psg, event.tick, byte, |i, f| {
                        expected.push((i, f));
                    })
                    .unwrap(),
            }
        }
        direct_mixer
            .advance_to(&mut direct_psg, end, |i, f| expected.push((i, f)))
            .unwrap();

        let mut whole = NgpRig::new(&log);
        let mut got_whole = Vec::new();
        whole.render_until(end, |i, f| got_whole.push((i, f)));
        assert_eq!(got_whole, expected);

        // Left-only PSG produces left audio with right silent; DAC mode produces distinct L/R.
        let psg_frames: Vec<[i16; 2]> = got_whole
            .iter()
            .filter(|(idx, _)| *idx > 4 && *idx < 32)
            .map(|(_, f)| *f)
            .collect();
        assert!(psg_frames.iter().any(|f| f[0] > 0));
        assert!(psg_frames.iter().all(|f| f[1] == 0));
        let dac_last = got_whole.last().unwrap().1;
        assert!(dac_last[0] > dac_last[1] && dac_last[1] > 0);

        let mut split = NgpRig::new(&log);
        let mut got_split = Vec::new();
        for cut in [1000, 4096, 8192, 8400, end] {
            split.render_until(cut, |i, f| got_split.push((i, f)));
        }
        assert_eq!(got_split, expected);
    }
}
